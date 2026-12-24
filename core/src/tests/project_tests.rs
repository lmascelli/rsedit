//! The `project` module: which directory is a file's root, by the markers
//! above it or by a root declared by hand; the projects it remembers in the
//! session; the C-x p commands, each working at the root; and the tabs of
//! the projects.
//!
//! Design: `doc/architettura-editor.typ, <mod-project>`.
#[cfg(test)]
mod tests {
    use crate::buffer::{BufferTrait, gap_buffer::GapBuffer};
    use crate::editor::{EditorState, create_global_env};
    use crate::input::{KeyCode, KeyEvent, KeyModifiers};
    use risp::{Env, LispExp, Parser, eval};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    type Ctx = EditorState<GapBuffer>;

    fn run(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> LispExp<Ctx> {
        let ast = Parser::new(&format!("(progn {src})"))
            .next()
            .expect("the test must parse");
        eval(&ast, env.clone(), ctx).unwrap_or_else(|why| panic!("evaluating {src}: {why:?}"))
    }

    fn editor() -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        env.set_variable("frame-width".into(), LispExp::number(80.0));
        env.set_variable("frame-height".into(), LispExp::number(24.0));
        for source in [
            include_str!("../../lisp/base/commands.lisp"),
            include_str!("../../lisp/base/debug.lisp"),
            include_str!("../../lisp/features/dired.lisp"),
            include_str!("../../lisp/features/dired-details.lisp"),
            include_str!("../../lisp/features/dired-icons.lisp"),
            include_str!("../../lisp/features/occur.lisp"),
            include_str!("../../lisp/features/shell.lisp"),
            include_str!("../../lisp/features/compile.lisp"),
            include_str!("../../lisp/features/completion-at-point.lisp"),
            include_str!("../../lisp/features/eshell.lisp"),
            include_str!("../../lisp/features/findings.lisp"),
            include_str!("../../lisp/features/project.lisp"),
        ] {
            run(source, &env, &ctx);
        }
        (ctx, env)
    }

    /// A directory tree built for one test and removed after it.
    struct Sandbox(std::path::PathBuf);

    impl Sandbox {
        fn new(name: &str) -> Self {
            let root = std::env::temp_dir().join(format!(
                "rsedit-project-{}-{name}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(&root).expect("sandbox");
            Sandbox(root)
        }

        fn file(&self, relative: &str, contents: &str) -> &Self {
            let path = self.0.join(relative);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).expect("sandbox subdirectory");
            }
            std::fs::write(path, contents).expect("sandbox file");
            self
        }

        fn dir(&self, relative: &str) -> &Self {
            std::fs::create_dir_all(self.0.join(relative)).expect("sandbox subdirectory");
            self
        }

        /// RELATIVE under the sandbox, ending in a separator, as roots are
        /// written.
        fn root(&self, relative: &str) -> String {
            let path = if relative.is_empty() {
                self.0.clone()
            } else {
                self.0.join(relative)
            };
            format!("{}{}", path.display(), std::path::MAIN_SEPARATOR)
        }

        fn path(&self, relative: &str) -> String {
            self.0.join(relative).display().to_string()
        }
    }

    impl Drop for Sandbox {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn string(value: LispExp<Ctx>) -> String {
        match value {
            LispExp::String(text) => text.to_string(),
            other => panic!("expected a string, got {other:?}"),
        }
    }

    fn strings(value: &LispExp<Ctx>) -> Vec<String> {
        value
            .iter()
            .map(|item| match item {
                LispExp::String(text) => text.to_string(),
                other => panic!("expected a string, got {other:?}"),
            })
            .collect()
    }

    fn root_of(path: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> LispExp<Ctx> {
        run(&format!("(project-root {path:?})"), env, ctx)
    }

    /// Type TEXT into the open prompt and press Return.
    fn answer(text: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        assert!(ctx.minibuffer_is_open(), "no prompt is open");
        ctx.with_current_buffer_mut(|buf| {
            for c in text.chars() {
                buf.text.insert(c);
            }
        });
        run("(minibuffer-confirm)", env, ctx);
    }

    /// A directory as the editor gives it back, without the separator a
    /// root ends in.
    fn bare(directory: &str) -> &str {
        directory.trim_end_matches(std::path::MAIN_SEPARATOR)
    }

    fn settle(ctx: &Ctx) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while ctx.shell_commands_running() > 0 {
            assert!(Instant::now() < deadline, "a command did not finish");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    // -----------------------------------------------------------------------
    // The root
    // -----------------------------------------------------------------------

    #[test]
    fn a_repository_wins_over_a_nearer_marker() {
        let sandbox = Sandbox::new("git-wins");
        sandbox.dir(".git").file("crate/Cargo.toml", "").dir("crate/src");
        let (ctx, env) = editor();
        assert_eq!(
            string(root_of(&sandbox.path("crate/src"), &env, &ctx)),
            sandbox.root("")
        );
    }

    #[test]
    fn without_a_repository_the_nearest_marker_wins() {
        let sandbox = Sandbox::new("nearest");
        sandbox
            .file("Makefile", "")
            .file("crate/Cargo.toml", "")
            .dir("crate/src");
        let (ctx, env) = editor();
        assert_eq!(
            string(root_of(&sandbox.path("crate/src"), &env, &ctx)),
            sandbox.root("crate")
        );
    }

    #[test]
    fn a_git_file_marks_a_root_as_a_git_directory_does() {
        // A worktree or a submodule has a .git file, not a directory.
        let sandbox = Sandbox::new("git-file");
        sandbox.file(".git", "gitdir: elsewhere\n").dir("src");
        let (ctx, env) = editor();
        assert_eq!(
            string(root_of(&sandbox.path("src"), &env, &ctx)),
            sandbox.root("")
        );
    }

    #[test]
    fn the_markers_are_a_setting() {
        let sandbox = Sandbox::new("setting");
        sandbox.dir(".git").file("app/WORKSPACE", "").dir("app/lib");
        let (ctx, env) = editor();
        run(r#"(setq project-markers '("WORKSPACE" ".git"))"#, &env, &ctx);
        assert_eq!(
            string(root_of(&sandbox.path("app/lib"), &env, &ctx)),
            sandbox.root("app")
        );
    }

    #[test]
    fn a_directory_with_no_marker_above_has_no_root() {
        let sandbox = Sandbox::new("none");
        sandbox.dir("lone");
        let (ctx, env) = editor();
        run("(setq project-markers '(\"NO-SUCH-MARKER\"))", &env, &ctx);
        assert_eq!(root_of(&sandbox.path("lone"), &env, &ctx), LispExp::nil());
    }

    #[test]
    fn a_root_declared_in_project_roots_wins_over_every_marker() {
        let sandbox = Sandbox::new("declared-var");
        sandbox.dir(".git").dir("mono/lib/src");
        let (ctx, env) = editor();
        run(
            &format!("(setq project-roots (list {:?}))", sandbox.path("mono")),
            &env,
            &ctx,
        );
        assert_eq!(
            string(root_of(&sandbox.path("mono/lib/src"), &env, &ctx)),
            sandbox.root("mono")
        );
        // Outside it, the markers decide again.
        assert_eq!(
            string(root_of(&sandbox.path("mono"), &env, &ctx)),
            sandbox.root("mono")
        );
        assert_eq!(string(root_of(&sandbox.path(""), &env, &ctx)), sandbox.root(""));
    }

    #[test]
    fn the_nearest_declared_root_wins_over_one_further_up() {
        let sandbox = Sandbox::new("declared-nearest");
        sandbox.dir("outer/inner/src");
        let (ctx, env) = editor();
        run(
            &format!(
                "(setq project-roots (list {:?} {:?}))",
                sandbox.path("outer"),
                sandbox.path("outer/inner")
            ),
            &env,
            &ctx,
        );
        assert_eq!(
            string(root_of(&sandbox.path("outer/inner/src"), &env, &ctx)),
            sandbox.root("outer/inner")
        );
    }

    #[test]
    fn a_declared_root_is_a_directory_not_a_prefix_of_names() {
        // ~/src/app is no root of ~/src/apple.
        let sandbox = Sandbox::new("declared-prefix");
        sandbox.dir("app").dir("apple");
        let (ctx, env) = editor();
        run("(setq project-markers nil)", &env, &ctx);
        run(
            &format!("(setq project-roots (list {:?}))", sandbox.path("app")),
            &env,
            &ctx,
        );
        assert_eq!(root_of(&sandbox.path("apple"), &env, &ctx), LispExp::nil());
    }

    #[test]
    fn the_root_is_found_from_the_current_buffer_s_file() {
        let sandbox = Sandbox::new("buffer-file");
        sandbox.dir(".git").file("src/main.rs", "fn main() {}\n");
        let (ctx, env) = editor();
        run(
            &format!("(find-file {:?})", sandbox.path("src/main.rs")),
            &env,
            &ctx,
        );
        assert_eq!(string(run("(project-root)", &env, &ctx)), sandbox.root(""));
    }

    #[test]
    fn declaring_a_root_keeps_it_in_the_session_and_makes_it_known() {
        let sandbox = Sandbox::new("declare");
        sandbox.dir(".git").dir("tool/src");
        let (ctx, env) = editor();
        run(
            &format!("(project-declare-root {:?})", sandbox.path("tool")),
            &env,
            &ctx,
        );
        assert_eq!(
            strings(&run("(session-value 'project-declared-roots)", &env, &ctx)),
            vec![sandbox.root("tool")]
        );
        assert_eq!(
            string(root_of(&sandbox.path("tool/src"), &env, &ctx)),
            sandbox.root("tool")
        );
        assert_eq!(
            strings(&run("(project-known-projects)", &env, &ctx)),
            vec![sandbox.root("tool")]
        );
    }

    #[test]
    fn declaring_what_is_not_a_directory_is_refused() {
        let sandbox = Sandbox::new("declare-refused");
        sandbox.file("plain", "");
        let (ctx, env) = editor();
        run(
            &format!("(project-declare-root {:?})", sandbox.path("plain")),
            &env,
            &ctx,
        );
        assert!(ctx.get_echo_message().ends_with("is not a directory"));
        assert_eq!(
            run("(session-value 'project-declared-roots)", &env, &ctx),
            LispExp::nil()
        );
    }

    // -----------------------------------------------------------------------
    // The projects known
    // -----------------------------------------------------------------------

    #[test]
    fn a_command_outside_any_project_says_so_and_asks_nothing() {
        let sandbox = Sandbox::new("outside");
        let (ctx, env) = editor();
        run("(setq project-markers '(\"NO-SUCH-MARKER\"))", &env, &ctx);
        run(&format!("(cd {:?})", sandbox.path("")), &env, &ctx);
        for command in ["project-find-file", "project-grep", "project-compile"] {
            run(&format!("({command})"), &env, &ctx);
            assert!(
                ctx.get_echo_message().starts_with("Not in a project"),
                "{command}: {}",
                ctx.get_echo_message()
            );
            assert!(!ctx.minibuffer_is_open());
        }
        assert_eq!(run("(project-known-projects)", &env, &ctx), LispExp::nil());
    }

    #[test]
    fn a_project_command_makes_its_project_known_newest_first_and_once() {
        let one = Sandbox::new("known-one");
        let two = Sandbox::new("known-two");
        one.dir(".git");
        two.dir(".git");
        let (ctx, env) = editor();
        for sandbox in [&one, &two, &one] {
            run(&format!("(cd {:?})", sandbox.path("")), &env, &ctx);
            run("(project-grep)", &env, &ctx);
            run("(minibuffer-cancel)", &env, &ctx);
        }
        assert_eq!(
            strings(&run("(session-value 'project-known)", &env, &ctx)),
            vec![one.root(""), two.root("")]
        );
    }

    #[test]
    fn forgetting_a_project_takes_it_out_of_the_known_and_the_declared() {
        let sandbox = Sandbox::new("forget");
        sandbox.dir("tool");
        let (ctx, env) = editor();
        run(
            &format!("(project-declare-root {:?})", sandbox.path("tool")),
            &env,
            &ctx,
        );
        run("(project-forget)", &env, &ctx);
        answer(&sandbox.root("tool"), &env, &ctx);
        assert_eq!(run("(project-known-projects)", &env, &ctx), LispExp::nil());
        assert_eq!(
            run("(session-value 'project-declared-roots)", &env, &ctx),
            LispExp::nil()
        );
    }

    // -----------------------------------------------------------------------
    // The commands
    // -----------------------------------------------------------------------

    /// The files `project-find-file' offers for ROOT, asked again until the
    /// walk of the tree has ended.
    fn offered(root: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> Vec<String> {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let index = run(&format!("(project--index {root:?})"), env, ctx);
            let walking = matches!(index.iter().next(), Some(LispExp::Symbol(s)) if s.as_ref() == "walking");
            if !walking && ctx.file_index_walks() == 0 {
                return strings(&run("(project-find-file--candidates \"\")", env, ctx));
            }
            assert!(Instant::now() < deadline, "the walk did not end");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn project_find_file_offers_the_root_s_files_and_opens_the_one_chosen() {
        let sandbox = Sandbox::new("find-file");
        sandbox
            .dir(".git")
            .file(".git/config", "")
            .file(".gitignore", "build/\n")
            .file("build/out.o", "")
            .file("crate/Cargo.toml", "")
            .file("crate/src/main.rs", "fn main() {}\n");
        let (ctx, env) = editor();
        run(
            &format!("(find-file {:?})", sandbox.path("crate/Cargo.toml")),
            &env,
            &ctx,
        );
        run("(project-find-file)", &env, &ctx);
        assert!(ctx.minibuffer_is_open());
        let mut found = offered(&sandbox.root(""), &env, &ctx);
        found.sort();
        assert_eq!(
            found,
            vec![".gitignore", "crate/Cargo.toml", "crate/src/main.rs"]
        );
        answer("crate/src/main.rs", &env, &ctx);
        crate::tests::file_io_tests::settle(&ctx, &env);
        assert_eq!(ctx.get_current_buffer_name(), "main.rs");
    }

    #[test]
    fn nested_cmake_files_keep_the_opening_project_until_recomputed() {
        let sandbox = Sandbox::new("cmake");
        sandbox
            .file("CMakeLists.txt", "project(app)")
            .file("lib/CMakeLists.txt", "add_subdirectory(sub)")
            .file("lib/main.cpp", "")
            .file("lib/sub/CMakeLists.txt", "add_library(sub inner.cpp)")
            .file("lib/sub/inner.cpp", "");
        let (ctx, env) = editor();
        let ask = |code: &str| run(code, &env, &ctx);
        ask(r#"(setq project-markers '("CMakeLists.txt"))"#);
        visit(&sandbox, "lib/main.cpp", &env, &ctx);
        let file = sandbox.path("lib/sub/inner.cpp");
        let parent = sandbox.root("lib");
        let child = sandbox
            .root("lib/sub")
            .replace('/', std::path::MAIN_SEPARATOR_STR);
        assert_eq!(string(root_of(&file, &env, &ctx)), child);
        ask(r#"(setq announced nil)
               (defun note-project (root) (setq announced root))
               (add-hook nil "project-file-functions" 'note-project)
               (project-find-file)"#);
        answer("sub/inner.cpp", &env, &ctx);
        crate::tests::file_io_tests::settle(&ctx, &env);
        assert_eq!(string(ask("(buffer-get 'mode-line-project)")), "[lib ↑]");
        for query in ["announced", "(project-root)", "(project-of-buffer)"] {
            assert_eq!(string(ask(query)), parent);
        }
        ask(r#"(switch-to-buffer "main.cpp")"#);
        assert_eq!(string(root_of(&file, &env, &ctx)), parent);
        assert!(ask(&format!("(project-file-p {file:?})")).is_truthy());
        assert!(ask(r#"(project-buffer-p "inner.cpp")"#).is_truthy());
        ask(r#"(switch-to-buffer "inner.cpp")"#);
        assert_eq!(string(ask("(project-root)")), parent);
        ask("(setq project-root-strategy 'nearest)");
        assert_eq!(string(ask("(project-of-buffer)")), child);
        ask("(setq project-root-strategy 'topmost)");
        assert_eq!(string(ask("(project-of-buffer)")), sandbox.root(""));
        ask("(setq project-root-strategy 'inherit)");
        assert_eq!(string(ask("(project-of-buffer)")), parent);
        ask("(project-recompute-root)");
        assert_eq!(string(ask("(project-of-buffer)")), child);
        assert_eq!(string(ask("(buffer-get 'mode-line-project)")), "[sub]");
        // Reopening an existing buffer also updates the origin.
        ask(r#"(switch-to-buffer "main.cpp") (project-find-recent-file)"#);
        answer("sub/inner.cpp", &env, &ctx);
        assert_eq!(string(ask("(project-of-buffer)")), parent);
        ask(&format!("(setq project-roots (list {child:?}))"));
        assert_eq!(string(ask("(project-of-buffer)")), child);
        assert_eq!(string(root_of(&file, &env, &ctx)), child);
    }

    #[test]
    fn project_tabs_keep_the_requesting_tab_and_respect_nested_git_and_siblings() {
        let sandbox = Sandbox::new("tab-origin");
        sandbox
            .file("app/CMakeLists.txt", "")
            .file("app/lib/CMakeLists.txt", "")
            .file("app/lib/sync.cpp", "")
            .file("app/lib/async.cpp", "")
            .file("app/vendor/.git", "gitdir: elsewhere")
            .file("app/vendor/file.cpp", "")
            .file("app2/CMakeLists.txt", "")
            .file("app2/file.cpp", "");
        let (ctx, env) = editor();
        let ask = |code: &str| run(code, &env, &ctx);
        let root = sandbox.root("app");
        ask(&format!(
            r#"(setq project-markers '("CMakeLists.txt"))
               (project-tab-mode 1) (tab-put 'project-root {root:?})"#
        ));
        visit(&sandbox, "app/lib/sync.cpp", &env, &ctx);
        assert_eq!(string(ask("(project-root)")), root);
        visit(&sandbox, "app/vendor/file.cpp", &env, &ctx);
        assert_eq!(
            string(ask("(project-root)")),
            sandbox
                .root("app/vendor")
                .replace('/', std::path::MAIN_SEPARATOR_STR)
        );
        visit(&sandbox, "app2/file.cpp", &env, &ctx);
        assert_eq!(string(ask("(project-root)")), sandbox.root("app2"));
        let file = sandbox.path("app/lib/async.cpp");
        ask(&format!(
            r#"(setq project-tab-new-tab nil) (find-file-async {file:?}) (tab-new "other")"#
        ));
        crate::tests::file_io_tests::settle(&ctx, &env);
        assert!(ask("(project-tab-root)").is_nil());
        assert_eq!(string(root_of(&file, &env, &ctx)), root);
        assert_eq!(string(ask(r#"(project-of-buffer "sync.cpp")"#)), root);
    }

    #[test]
    fn project_grep_searches_under_the_root() {
        let sandbox = Sandbox::new("grep");
        sandbox
            .dir(".git")
            .file("top.txt", "a needle at the top\n")
            .file("sub/deep.txt", "a needle below\n")
            .dir("sub/here");
        let (ctx, env) = editor();
        run(&format!("(cd {:?})", sandbox.path("sub/here")), &env, &ctx);
        run("(project-grep)", &env, &ctx);
        answer("needle", &env, &ctx);
        let buffer = ctx.get_current_buffer_name();
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let state = run(&format!("(results-state {buffer:?})"), &env, &ctx);
            if state.iter().nth(3).is_some_and(|done| !done.is_nil()) {
                break;
            }
            assert!(Instant::now() < deadline, "the search did not finish");
            std::thread::sleep(Duration::from_millis(5));
        }
        let listing = ctx
            .with_buffer(&buffer, |buf| buf.text.to_string())
            .expect("the list");
        assert!(listing.contains("top.txt:1: a needle at the top"), "{listing}");
        assert!(listing.contains("deep.txt:1: a needle below"), "{listing}");
        assert_eq!(bare(&ctx.directory_of("*scratch*")), bare(&sandbox.path("sub/here")));
    }

    #[cfg(unix)]
    #[test]
    fn project_compile_runs_at_the_root_and_its_output_keeps_it() {
        let sandbox = Sandbox::new("compile");
        sandbox.dir(".git").dir("src");
        let (ctx, env) = editor();
        run(&format!("(cd {:?})", sandbox.path("src")), &env, &ctx);
        run("(project-compile)", &env, &ctx);
        answer("true", &env, &ctx);
        let output = string(run("compilation--buffer", &env, &ctx));
        settle(&ctx);
        assert_eq!(bare(&ctx.directory_of(&output)), bare(&sandbox.root("")));
        assert_eq!(bare(&ctx.directory_of("*scratch*")), bare(&sandbox.path("src")));
    }

    #[cfg(unix)]
    #[test]
    fn project_shell_command_runs_at_the_root() {
        let sandbox = Sandbox::new("shell");
        sandbox.dir(".git").dir("src");
        let (ctx, env) = editor();
        run(&format!("(cd {:?})", sandbox.path("src")), &env, &ctx);
        run("(project-shell-command)", &env, &ctx);
        answer("true", &env, &ctx);
        settle(&ctx);
        // Into the project's own output, which it claims.
        let name = sandbox.0.file_name().expect("a name").to_string_lossy();
        let output = format!("*{name}-shell*");
        assert_eq!(bare(&ctx.directory_of(&output)), bare(&sandbox.root("")));
        assert_eq!(
            string(run(
                &format!("(buffer-get 'project-root {output:?})"),
                &env,
                &ctx
            )),
            sandbox.root("")
        );
        assert!(
            !strings(&run("(all-buffer-names)", &env, &ctx)).contains(&"*Shell Output*".into())
        );
    }

    #[test]
    fn project_switch_with_none_known_says_so() {
        let (ctx, env) = editor();
        run("(project-switch)", &env, &ctx);
        assert!(ctx.get_echo_message().starts_with("No projects known"));
        assert!(!ctx.minibuffer_is_open());
    }

    #[test]
    fn project_switch_offers_the_projects_known_and_finds_a_file_in_the_one_chosen() {
        let sandbox = Sandbox::new("switch");
        sandbox.file("tool/README", "");
        let (ctx, env) = editor();
        run(
            &format!("(project-declare-root {:?})", sandbox.path("tool")),
            &env,
            &ctx,
        );
        run("(project-switch)", &env, &ctx);
        assert_eq!(
            strings(&run("(project--known-candidates \"tool\")", &env, &ctx)),
            vec![sandbox.root("tool")]
        );
        answer(&sandbox.root("tool"), &env, &ctx);
        // A key is asked for, every command offered on one line.
        assert!(!ctx.minibuffer_is_open());
        assert!(ctx.transient_keymap_active(), "a key should be asked for");
        let offer = ctx.transient_message();
        assert!(offer.starts_with("tool:"), "{offer}");
        assert!(offer.contains("f find file") && offer.contains("e eshell"), "{offer}");
        press('f', &env, &ctx);
        assert!(!ctx.transient_keymap_active());
        assert!(ctx.minibuffer_is_open(), "the file prompt should be open");
        assert_eq!(
            string(run("project--find-root", &env, &ctx)),
            sandbox.root("tool")
        );
        assert_eq!(offered(&sandbox.root("tool"), &env, &ctx), vec!["README"]);
    }

    /// Declares SANDBOX's RELATIVE a root, opens C-x p p and chooses it.
    fn switch_to(sandbox: &Sandbox, relative: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        run(
            &format!("(project-declare-root {:?})", sandbox.path(relative)),
            env,
            ctx,
        );
        run("(project-switch)", env, ctx);
        answer(&sandbox.root(relative), env, ctx);
    }

    #[test]
    fn project_switch_runs_the_command_of_the_key_in_the_project_chosen() {
        let sandbox = Sandbox::new("switch-key");
        sandbox.file("tool/README", "").dir("elsewhere");
        let (ctx, env) = editor();
        run(&format!("(cd {:?})", sandbox.path("elsewhere")), &env, &ctx);
        switch_to(&sandbox, "tool", &env, &ctx);
        press('d', &env, &ctx);
        // The root is listed, though the buffer C-x p p ran in is elsewhere.
        assert_eq!(
            bare(&ctx.directory_of(&ctx.get_current_buffer_name())),
            bare(&sandbox.path("tool"))
        );
        // And nothing is left forced once the command has run.
        assert_eq!(run("project--forced-root", &env, &ctx), LispExp::nil());
    }

    #[test]
    fn project_switch_is_cancelled_by_c_g_and_no_other_key_runs_anything() {
        let sandbox = Sandbox::new("switch-quit");
        sandbox.file("tool/README", "");
        let (ctx, env) = editor();
        let before = ctx.get_current_buffer_name();
        switch_to(&sandbox, "tool", &env, &ctx);
        // A key no entry names: the question stays up.
        press('z', &env, &ctx);
        assert!(ctx.transient_keymap_active());
        ctx.handle_key_event(
            KeyEvent {
                code: KeyCode::Char('g'),
                modifiers: KeyModifiers {
                    ctrl: true,
                    ..KeyModifiers::default()
                },
            },
            &env,
        );
        assert!(!ctx.transient_keymap_active());
        assert!(!ctx.minibuffer_is_open());
        assert_eq!(ctx.get_current_buffer_name(), before);
        assert_eq!(run("project--switch-root", &env, &ctx), LispExp::nil());
    }

    #[test]
    fn project_switch_commands_may_be_one_command_run_without_asking() {
        let sandbox = Sandbox::new("switch-one");
        sandbox.file("tool/README", "");
        let (ctx, env) = editor();
        run("(setq project-switch-commands 'project-find-file)", &env, &ctx);
        switch_to(&sandbox, "tool", &env, &ctx);
        assert!(!ctx.transient_keymap_active());
        assert!(ctx.minibuffer_is_open(), "the file prompt should be open");
        assert_eq!(
            string(run("project--find-root", &env, &ctx)),
            sandbox.root("tool")
        );
    }

    #[test]
    fn project_with_root_makes_root_the_current_project_while_it_runs() {
        let sandbox = Sandbox::new("with-root");
        sandbox.dir("app/.git").dir("other");
        let (ctx, env) = editor();
        run(&format!("(cd {:?})", sandbox.path("other")), &env, &ctx);
        let outside = run("(project-root)", &env, &ctx);
        run(
            &format!(
                "(setq seen (project-with-root {:?} (lambda () (list (project-root) (working-directory)))))",
                sandbox.path("app")
            ),
            &env,
            &ctx,
        );
        assert_eq!(string(run("(car seen)", &env, &ctx)), sandbox.root("app"));
        assert_eq!(
            bare(&string(run("(nth 1 seen)", &env, &ctx))),
            bare(&sandbox.path("app"))
        );
        assert_eq!(run("(project-root)", &env, &ctx), outside);
        // A failure inside gives the current project back too.
        run(
            &format!(
                "(condition-case nil (project-with-root {:?} (lambda () (error \"boom\"))) (error nil))",
                sandbox.path("app")
            ),
            &env,
            &ctx,
        );
        assert_eq!(run("project--forced-root", &env, &ctx), LispExp::nil());
        assert_eq!(run("(project-root)", &env, &ctx), outside);
    }

    #[test]
    fn project_find_recent_file_offers_the_recent_files_under_the_root() {
        let sandbox = Sandbox::new("recent");
        sandbox
            .dir("app/.git")
            .file("app/src/main.rs", "")
            .file("app/README", "")
            .file("other/notes.txt", "");
        let (ctx, env) = editor();
        run("(clear-recent-files)", &env, &ctx);
        visit(&sandbox, "other/notes.txt", &env, &ctx);
        visit(&sandbox, "app/README", &env, &ctx);
        visit(&sandbox, "app/src/main.rs", &env, &ctx);
        run("(project-find-recent-file)", &env, &ctx);
        assert!(ctx.minibuffer_is_open(), "the prompt should be open");
        let separator = std::path::MAIN_SEPARATOR;
        assert_eq!(
            strings(&run("project--offered-recent", &env, &ctx)),
            vec![format!("src{separator}main.rs"), "README".to_string()]
        );
    }

    #[test]
    fn project_find_recent_file_with_none_under_the_root_says_so() {
        let sandbox = Sandbox::new("recent-none");
        sandbox.dir("app/.git").file("app/README", "").file("other/notes.txt", "");
        let (ctx, env) = editor();
        run("(clear-recent-files)", &env, &ctx);
        visit(&sandbox, "other/notes.txt", &env, &ctx);
        run("(switch-to-buffer \"*scratch*\")", &env, &ctx);
        run(&format!("(cd {:?})", sandbox.path("app")), &env, &ctx);
        run("(project-find-recent-file)", &env, &ctx);
        assert!(!ctx.minibuffer_is_open());
        assert_eq!(ctx.get_echo_message(), "No recent files in app");
    }

    #[test]
    fn project_findings_lists_those_under_the_root_named_from_it() {
        let sandbox = Sandbox::new("findings");
        sandbox.dir(".git").dir("sub/here");
        let (ctx, env) = editor();
        run(&format!("(cd {:?})", sandbox.path("sub/here")), &env, &ctx);
        run("(project-findings)", &env, &ctx);
        assert_eq!(
            run("(car (buffer-get 'findings-what \"*Findings*\"))", &env, &ctx),
            run("'under", &env, &ctx)
        );
        let under = run("(cdr (buffer-get 'findings-what \"*Findings*\"))", &env, &ctx);
        assert_eq!(bare(&string(under)), bare(&sandbox.path("")));
        let base = run("(buffer-get 'findings-directory \"*Findings*\")", &env, &ctx);
        assert_eq!(bare(&string(base)), bare(&sandbox.path("")));
    }

    #[test]
    fn project_grep_regexp_searches_under_the_root() {
        let sandbox = Sandbox::new("grep-regexp");
        sandbox
            .dir(".git")
            .file("top.txt", "a neeedle at the top\n")
            .file("sub/deep.txt", "nothing here\n")
            .dir("sub/here");
        let (ctx, env) = editor();
        run(&format!("(cd {:?})", sandbox.path("sub/here")), &env, &ctx);
        run("(project-grep-regexp)", &env, &ctx);
        answer("ne+dle", &env, &ctx);
        let buffer = ctx.get_current_buffer_name();
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let state = run(&format!("(results-state {buffer:?})"), &env, &ctx);
            if state.iter().nth(3).is_some_and(|done| !done.is_nil()) {
                break;
            }
            assert!(Instant::now() < deadline, "the search did not finish");
            std::thread::sleep(Duration::from_millis(5));
        }
        let listing = ctx
            .with_buffer(&buffer, |buf| buf.text.to_string())
            .expect("the list");
        assert!(listing.contains("top.txt:1: a neeedle at the top"), "{listing}");
        assert!(!listing.contains("deep.txt"), "{listing}");
    }

    // -----------------------------------------------------------------------
    // The buffers of a project
    // -----------------------------------------------------------------------

    /// Opens RELATIVE under SANDBOX and returns its buffer's name.
    fn visit(sandbox: &Sandbox, relative: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> String {
        string(run(
            &format!("(find-file {:?})", sandbox.path(relative)),
            env,
            ctx,
        ))
    }

    fn press(ch: char, env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        ctx.handle_key_event(
            KeyEvent {
                code: KeyCode::Char(ch),
                modifiers: KeyModifiers::default(),
            },
            env,
        );
    }

    #[test]
    fn a_project_s_buffers_are_those_whose_file_or_directory_is_in_it() {
        let sandbox = Sandbox::new("buffers");
        sandbox
            .dir("app/.git")
            .file("app/src/main.rs", "")
            .file("app/README", "")
            .file("other/notes.txt", "");
        let (ctx, env) = editor();
        let outside = visit(&sandbox, "other/notes.txt", &env, &ctx);
        let readme = visit(&sandbox, "app/README", &env, &ctx);
        let main = visit(&sandbox, "app/src/main.rs", &env, &ctx);
        // Made from main.rs, with no file: it starts in src/, in the project.
        run(r#"(buffer-create "*made-in-src*")"#, &env, &ctx);
        // A listing of the root.
        run(&format!("(dired {:?})", sandbox.path("app")), &env, &ctx);

        let mut found = strings(&run(
            &format!("(project-buffers {:?})", sandbox.root("app")),
            &env,
            &ctx,
        ));
        found.sort();
        let mut expected = vec![
            readme,
            main,
            "*made-in-src*".to_string(),
            "*dired*".to_string(),
        ];
        expected.sort();
        assert_eq!(found, expected);
        assert_eq!(
            run(
                &format!("(project-buffer-p {outside:?} {:?})", sandbox.root("app")),
                &env,
                &ctx
            ),
            LispExp::nil()
        );
        // The editor's own buffers belong to no project.
        assert_eq!(
            run(
                &format!("(project-buffer-p \"*scratch*\" {:?})", sandbox.root("app")),
                &env,
                &ctx
            ),
            LispExp::nil()
        );
    }

    /// The names `project-buffers` gives for the root RELATIVE, sorted.
    fn buffers_of(
        sandbox: &Sandbox,
        relative: &str,
        env: &Arc<Env<Ctx>>,
        ctx: &Ctx,
    ) -> Vec<String> {
        sorted(strings(&run(
            &format!("(project-buffers {:?})", sandbox.root(relative)),
            env,
            ctx,
        )))
    }

    #[test]
    fn the_root_of_a_buffer_is_kept_and_found_again_when_its_place_changes() {
        let sandbox = Sandbox::new("kept-roots");
        sandbox
            .dir("app/.git")
            .dir("lib/.git")
            .file("app/a.txt", "")
            .file("lib/b.txt", "");
        let (ctx, env) = editor();
        let a = visit(&sandbox, "app/a.txt", &env, &ctx);
        run(r#"(buffer-create "*notes*")"#, &env, &ctx);
        assert_eq!(
            buffers_of(&sandbox, "app", &env, &ctx),
            sorted(vec![a.clone(), "*notes*".into()])
        );
        // The answer is kept in the buffer's data.
        assert_ne!(
            run(&format!("(buffer-get 'project--found {a:?})"), &env, &ctx),
            LispExp::nil()
        );

        // A buffer with no file goes with its directory.
        run(
            &format!(
                r#"(with-current-buffer "*notes*" (lambda () (set-buffer-directory {:?})))"#,
                sandbox.path("lib")
            ),
            &env,
            &ctx,
        );
        assert_eq!(buffers_of(&sandbox, "app", &env, &ctx), vec![a.clone()]);
        assert_eq!(
            buffers_of(&sandbox, "lib", &env, &ctx),
            vec!["*notes*".to_string()]
        );

        // A file written elsewhere goes with its new file.
        let written = string(run(
            &format!(
                "(with-current-buffer {a:?} (lambda () (write-file {:?}) (current-buffer)))",
                sandbox.path("lib/a.txt")
            ),
            &env,
            &ctx,
        ));
        assert_eq!(
            buffers_of(&sandbox, "app", &env, &ctx),
            Vec::<String>::new()
        );
        assert_eq!(
            buffers_of(&sandbox, "lib", &env, &ctx),
            sorted(vec![written, "*notes*".into()])
        );

        // So does a buffer claimed by hand.
        run(
            &format!(
                "(project-claim-buffer {:?} \"*notes*\")",
                sandbox.root("app")
            ),
            &env,
            &ctx,
        );
        assert_eq!(
            buffers_of(&sandbox, "app", &env, &ctx),
            vec!["*notes*".to_string()]
        );
    }

    #[test]
    fn the_roots_kept_follow_the_settings_and_the_disk_s_answers() {
        let sandbox = Sandbox::new("kept-roots-settings");
        sandbox.dir("app/.git").file("app/sub/x.txt", "");
        let (ctx, env) = editor();
        let x = visit(&sandbox, "app/sub/x.txt", &env, &ctx);
        assert_eq!(buffers_of(&sandbox, "app", &env, &ctx), vec![x.clone()]);

        // A root declared by hand.
        run(
            &format!("(project-declare-root {:?})", sandbox.path("app/sub")),
            &env,
            &ctx,
        );
        assert_eq!(
            buffers_of(&sandbox, "app", &env, &ctx),
            Vec::<String>::new()
        );
        assert_eq!(buffers_of(&sandbox, "app/sub", &env, &ctx), vec![x.clone()]);
        run(
            "(set-session-value 'project-declared-roots nil)",
            &env,
            &ctx,
        );
        assert_eq!(buffers_of(&sandbox, "app", &env, &ctx), vec![x.clone()]);

        // A marker made on the disk counts once the answers are forgotten,
        // as for `project-root'.
        sandbox.file("app/sub/Makefile", "");
        run(
            "(setq project-markers '(\"Makefile\" \".git\"))",
            &env,
            &ctx,
        );
        assert_eq!(buffers_of(&sandbox, "app/sub", &env, &ctx), vec![x.clone()]);
        run("(setq project-markers '(\".git\"))", &env, &ctx);
        assert_eq!(buffers_of(&sandbox, "app", &env, &ctx), vec![x.clone()]);
        sandbox.dir("app/sub/.git");
        assert_eq!(buffers_of(&sandbox, "app", &env, &ctx), vec![x.clone()]);
        run("(locate-dominating-file-forget)", &env, &ctx);
        assert_eq!(
            buffers_of(&sandbox, "app", &env, &ctx),
            Vec::<String>::new()
        );
        assert_eq!(buffers_of(&sandbox, "app/sub", &env, &ctx), vec![x.clone()]);

        // A name `project-buffer-ignore' comes to name.
        run(
            &format!(
                "(setq project-buffer-ignore (cons {:?} project-buffer-ignore))",
                format!("^{}$", x.replace('.', "[.]"))
            ),
            &env,
            &ctx,
        );
        assert_eq!(
            buffers_of(&sandbox, "app/sub", &env, &ctx),
            Vec::<String>::new()
        );
    }

    #[test]
    fn a_buffer_named_by_a_rule_is_claimed_at_the_root_and_stays_claimed() {
        let sandbox = Sandbox::new("claimed");
        sandbox.dir("app/.git").file("app/src/main.rs", "");
        let elsewhere = Sandbox::new("claimed-elsewhere");
        let (ctx, env) = editor();
        run("(project-claim-mode 1)", &env, &ctx);
        visit(&sandbox, "app/src/main.rs", &env, &ctx);
        let name = format!("*{}-notes*", "app");

        run(&format!("(buffer-create {name:?})"), &env, &ctx);

        assert_eq!(bare(&ctx.directory_of(&name)), bare(&sandbox.root("app")));
        // A cd elsewhere does not take it out of the project.
        run(
            &format!(
                "(with-current-buffer {name:?} (lambda () (cd {:?})))",
                elsewhere.path("")
            ),
            &env,
            &ctx,
        );
        assert_eq!(bare(&ctx.directory_of(&name)), bare(&elsewhere.path("")));
        assert_eq!(
            run(
                &format!("(project-buffer-p {name:?} {:?})", sandbox.root("app")),
                &env,
                &ctx
            ),
            LispExp::t()
        );
        assert_eq!(
            string(run(
                &format!("(with-current-buffer {name:?} (lambda () (project-root)))"),
                &env,
                &ctx
            )),
            sandbox.root("app")
        );
    }

    #[test]
    fn with_no_rules_a_new_buffer_keeps_the_directory_it_was_made_in() {
        let sandbox = Sandbox::new("no-rules");
        sandbox.dir("app/.git").file("app/src/main.rs", "");
        let (ctx, env) = editor();
        run("(setq project-buffer-name-rules nil)", &env, &ctx);
        visit(&sandbox, "app/src/main.rs", &env, &ctx);

        run(r#"(buffer-create "*app-notes*")"#, &env, &ctx);

        assert_eq!(ctx.directory_of("*app-notes*"), sandbox.path("app/src"));
        assert_eq!(
            run(r#"(buffer-get 'project-root "*app-notes*")"#, &env, &ctx),
            LispExp::nil()
        );
    }

    #[test]
    fn project_switch_to_buffer_offers_the_project_s_other_buffers() {
        let sandbox = Sandbox::new("switch-buffer");
        sandbox
            .dir("app/.git")
            .file("app/a.txt", "")
            .file("app/b.txt", "")
            .file("other/c.txt", "");
        let (ctx, env) = editor();
        visit(&sandbox, "other/c.txt", &env, &ctx);
        let a = visit(&sandbox, "app/a.txt", &env, &ctx);
        let b = visit(&sandbox, "app/b.txt", &env, &ctx);

        run("(project-switch-to-buffer)", &env, &ctx);
        assert_eq!(
            strings(&run(
                "(project-switch-to-buffer--candidates \"\")",
                &env,
                &ctx
            )),
            vec![a.clone()]
        );
        answer(&a, &env, &ctx);
        assert_eq!(ctx.get_current_buffer_name(), a);
        assert_ne!(a, b);
    }

    #[test]
    fn project_kill_buffers_kills_the_project_s_and_leaves_the_others() {
        let sandbox = Sandbox::new("kill");
        sandbox
            .dir("app/.git")
            .file("app/a.txt", "")
            .file("app/b.txt", "")
            .file("other/c.txt", "");
        let (ctx, env) = editor();
        let c = visit(&sandbox, "other/c.txt", &env, &ctx);
        let a = visit(&sandbox, "app/a.txt", &env, &ctx);
        let b = visit(&sandbox, "app/b.txt", &env, &ctx);

        run("(project-kill-buffers)", &env, &ctx);
        press('y', &env, &ctx);

        let all = strings(&run("(all-buffer-names)", &env, &ctx));
        assert!(!all.contains(&a) && !all.contains(&b), "{all:?}");
        assert!(all.contains(&c), "{all:?}");
        assert!(ctx.get_echo_message().starts_with("Killed 2 buffers"));
    }

    #[test]
    fn project_dired_lists_the_root() {
        let sandbox = Sandbox::new("dired");
        sandbox.dir("app/.git").file("app/src/main.rs", "");
        let (ctx, env) = editor();
        visit(&sandbox, "app/src/main.rs", &env, &ctx);

        run("(project-dired)", &env, &ctx);

        assert_eq!(ctx.get_current_buffer_name(), "*dired*");
        assert_eq!(
            bare(&ctx.directory_of("*dired*")),
            bare(&sandbox.root("app"))
        );
    }

    #[cfg(unix)]
    #[test]
    fn project_eshell_starts_the_project_s_shell_at_the_root() {
        let sandbox = Sandbox::new("eshell");
        sandbox.dir("app/.git").file("app/src/main.rs", "");
        let (ctx, env) = editor();
        run("(setq eshell-history-save nil)", &env, &ctx);
        visit(&sandbox, "app/src/main.rs", &env, &ctx);

        run("(project-eshell)", &env, &ctx);

        assert_eq!(ctx.get_current_buffer_name(), "*app-eshell*");
        assert_eq!(
            bare(&ctx.directory_of("*app-eshell*")),
            bare(&sandbox.root("app"))
        );
        assert_eq!(
            string(run(
                r#"(buffer-get 'project-root "*app-eshell*")"#,
                &env,
                &ctx
            )),
            sandbox.root("app")
        );
        // Asked again, it goes back to the same shell.
        visit(&sandbox, "app/src/main.rs", &env, &ctx);
        run("(project-eshell)", &env, &ctx);
        assert_eq!(ctx.get_current_buffer_name(), "*app-eshell*");
        assert_eq!(
            strings(&run("(all-buffer-names)", &env, &ctx))
                .iter()
                .filter(|name| name.contains("eshell"))
                .count(),
            1
        );
        run(r#"(kill-buffer-without-saving "*app-eshell*")"#, &env, &ctx);
    }

    #[test]
    fn claiming_by_name_is_off_until_project_claim_mode_turns_it_on() {
        let sandbox = Sandbox::new("claim-off");
        sandbox.dir("app/.git").file("app/src/main.rs", "");
        let (ctx, env) = editor();
        visit(&sandbox, "app/src/main.rs", &env, &ctx);

        run(r#"(buffer-create "*app-first*")"#, &env, &ctx);
        assert_eq!(ctx.directory_of("*app-first*"), sandbox.path("app/src"));
        assert_eq!(
            run(r#"(buffer-get 'project-root "*app-first*")"#, &env, &ctx),
            LispExp::nil()
        );

        run("(project-claim-mode 1)", &env, &ctx);
        run(r#"(buffer-create "*app-second*")"#, &env, &ctx);
        assert_eq!(
            bare(&ctx.directory_of("*app-second*")),
            bare(&sandbox.root("app"))
        );

        run("(project-claim-mode 0)", &env, &ctx);
        run(r#"(buffer-create "*app-third*")"#, &env, &ctx);
        assert_eq!(ctx.directory_of("*app-third*"), sandbox.path("app/src"));
    }

    #[test]
    fn a_buffer_renamed_to_a_project_s_name_is_claimed() {
        let sandbox = Sandbox::new("claim-rename");
        sandbox.dir("app/.git").file("app/src/main.rs", "");
        let (ctx, env) = editor();
        run("(project-claim-mode 1)", &env, &ctx);
        visit(&sandbox, "app/src/main.rs", &env, &ctx);
        run(
            r#"(buffer-create "*scribble*") (switch-to-buffer "*scribble*")"#,
            &env,
            &ctx,
        );
        assert_eq!(ctx.directory_of("*scribble*"), sandbox.path("app/src"));

        run(r#"(rename-buffer "*app-scribble*")"#, &env, &ctx);

        assert_eq!(
            bare(&ctx.directory_of("*app-scribble*")),
            bare(&sandbox.root("app"))
        );
        assert_eq!(
            string(run(
                r#"(buffer-get 'project-root "*app-scribble*")"#,
                &env,
                &ctx
            )),
            sandbox.root("app")
        );
    }

    #[test]
    fn only_a_name_a_rule_could_match_is_looked_up() {
        let (ctx, env) = editor();
        for (name, could) in [
            ("*app-notes*", true),
            ("*Help*", false),
            ("*Occur*", false),
            ("notes.txt", false),
        ] {
            assert_eq!(
                run(&format!("(project--could-be-named-p {name:?})"), &env, &ctx).is_truthy(),
                could,
                "{name}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn each_project_builds_into_its_own_output() {
        let first = Sandbox::new("build-first");
        first.dir("app/.git");
        let second = Sandbox::new("build-second");
        second.dir("lib/.git");
        let (ctx, env) = editor();
        run("(setq results-reuse-buffer t)", &env, &ctx);

        run(&format!("(cd {:?})", first.path("app")), &env, &ctx);
        run(r#"(project-compile-command "true")"#, &env, &ctx);
        settle(&ctx);
        run(r#"(switch-to-buffer "*scratch*")"#, &env, &ctx);
        run(&format!("(cd {:?})", second.path("lib")), &env, &ctx);
        run(r#"(project-compile-command "true")"#, &env, &ctx);
        settle(&ctx);

        assert!(ctx.has_buffer("*app-compile*"));
        assert!(ctx.has_buffer("*lib-compile*"));
        assert_eq!(
            bare(&ctx.directory_of("*app-compile*")),
            bare(&first.root("app"))
        );
        assert_eq!(
            string(run(
                r#"(buffer-get 'project-root "*lib-compile*")"#,
                &env,
                &ctx
            )),
            second.root("lib")
        );

        // Built again, the first project's output is used again, not the
        // newest build's.
        run(r#"(switch-to-buffer "*scratch*")"#, &env, &ctx);
        run(&format!("(cd {:?})", first.path("app")), &env, &ctx);
        run(r#"(project-compile-command "true")"#, &env, &ctx);
        settle(&ctx);
        let builds: Vec<String> = strings(&run("(all-buffer-names)", &env, &ctx))
            .into_iter()
            .filter(|name| name.ends_with("-compile*") || name.contains("-compile*<"))
            .collect();
        assert_eq!(builds.len(), 2, "{builds:?}");
    }

    #[cfg(unix)]
    #[test]
    fn g_in_a_project_s_build_runs_it_again_in_the_same_output() {
        let sandbox = Sandbox::new("rebuild");
        sandbox.dir("app/.git");
        let (ctx, env) = editor();
        run("(setq results-reuse-buffer t)", &env, &ctx);
        run(&format!("(cd {:?})", sandbox.path("app")), &env, &ctx);
        run(r#"(project-compile-command "true")"#, &env, &ctx);
        settle(&ctx);

        run(
            r#"(with-current-buffer "*app-compile*" (lambda () (compilation-recompile)))"#,
            &env,
            &ctx,
        );
        settle(&ctx);

        assert_eq!(
            string(run("compilation--buffer", &env, &ctx)),
            "*app-compile*"
        );
        assert!(!ctx.has_buffer("*Shell Output*"));
    }

    // -----------------------------------------------------------------------
    // Which project a file is in, and when that is known
    // -----------------------------------------------------------------------

    #[test]
    fn a_buffer_s_project_is_the_root_it_is_in_and_none_for_the_editor_s_own() {
        let sandbox = Sandbox::new("of-buffer");
        sandbox
            .file("app/Makefile", "")
            .file("app/src/main.c", "")
            .file("lone/notes.txt", "");
        let (ctx, env) = editor();
        run(r#"(setq project-markers '("Makefile"))"#, &env, &ctx);
        let main = visit(&sandbox, "app/src/main.c", &env, &ctx);
        let notes = visit(&sandbox, "lone/notes.txt", &env, &ctx);
        assert_eq!(
            string(run(&format!("(project-of-buffer {main:?})"), &env, &ctx)),
            sandbox.root("app")
        );
        // The current buffer by default.
        assert_eq!(
            string(run(
                &format!("(with-current-buffer {main:?} (lambda () (project-of-buffer)))"),
                &env,
                &ctx
            )),
            sandbox.root("app")
        );
        assert_eq!(
            run(&format!("(project-of-buffer {notes:?})"), &env, &ctx),
            LispExp::nil()
        );
        // The editor's own buffers belong to none, wherever they are.
        run(
            &format!(
                r#"(with-current-buffer "*scratch*"
                     (lambda () (set-buffer-directory {:?})))"#,
                sandbox.path("app")
            ),
            &env,
            &ctx,
        );
        assert_eq!(
            run(r#"(project-of-buffer "*scratch*")"#, &env, &ctx),
            LispExp::nil()
        );
        assert_eq!(
            run(r#"(project-of-buffer "no such buffer")"#, &env, &ctx),
            LispExp::nil()
        );
    }

    /// The headings of the buffer list, grouped by project.
    fn headings(env: &Arc<Env<Ctx>>, ctx: &Ctx) -> Vec<String> {
        let text = string(run(
            r#"(buffer-list)
               (with-current-buffer "*Buffer List*" (lambda () (buffer-string)))"#,
            env,
            ctx,
        ));
        text.lines()
            .filter(|line| line.starts_with("[-] ") || line.starts_with("[+] "))
            .map(str::to_string)
            .collect()
    }

    #[test]
    fn the_buffer_list_calls_the_group_of_a_project_by_its_name() {
        let sandbox = Sandbox::new("list-names");
        sandbox
            .file("one/app/Makefile", "")
            .file("one/app/src/main.c", "")
            .file("one/app/src/util.c", "")
            .file("one/tool/Makefile", "")
            .file("one/tool/tool.c", "")
            .file("two/app/Makefile", "")
            .file("two/app/other.c", "")
            .file("lone/notes.txt", "");
        let (ctx, env) = editor();
        run(
            include_str!("../../lisp/features/buffer-list.lisp"),
            &env,
            &ctx,
        );
        run(
            r#"(setq project-markers '("Makefile")) (setq buffer-list-group-by 'project)"#,
            &env,
            &ctx,
        );
        for file in [
            "one/app/src/main.c",
            "one/app/src/util.c",
            "one/tool/tool.c",
            "lone/notes.txt",
        ] {
            visit(&sandbox, file, &env, &ctx);
        }
        let shown = headings(&env, &ctx);
        assert_eq!(shown[..2], ["[-] app (2)", "[-] tool (1)"], "{shown:?}");
        assert!(shown[2].starts_with("[-] No project ("), "{shown:?}");
        assert_eq!(shown.len(), 3, "{shown:?}");

        // Fold the first group, app: it is still that project's, folded, when
        // another of the same name comes, and each then says where it is.
        run("(goto-line 3) (buffer-list-toggle-group)", &env, &ctx);
        assert_eq!(headings(&env, &ctx)[0], "[+] app (2)");
        visit(&sandbox, "two/app/other.c", &env, &ctx);
        let shown = headings(&env, &ctx);
        assert_eq!(
            shown[..3],
            [
                format!("[+] app <{}> (2)", sandbox.root("one/app")),
                "[-] tool (1)".to_string(),
                format!("[-] app <{}> (1)", sandbox.root("two/app")),
            ],
            "{shown:?}"
        );
    }

    #[test]
    fn a_file_of_a_project_inside_another_is_in_the_inner_one() {
        let sandbox = Sandbox::new("file-p");
        sandbox
            .file("Makefile", "")
            .file("main.c", "")
            .file("lib/Cargo.toml", "")
            .file("lib/src/x.rs", "");
        let (ctx, env) = editor();
        let file_p = |file: &str, root: &str| {
            run(
                &format!(
                    "(project-file-p {:?} {:?})",
                    sandbox.path(file),
                    sandbox.path(root)
                ),
                &env,
                &ctx,
            )
        };
        assert_eq!(file_p("main.c", ""), LispExp::t());
        assert_eq!(file_p("lib/src/x.rs", ""), LispExp::nil());
        assert_eq!(file_p("lib/src/x.rs", "lib"), LispExp::t());
        assert_eq!(file_p("main.c", "lib"), LispExp::nil());
        // The current project by default.
        let x = visit(&sandbox, "lib/src/x.rs", &env, &ctx);
        assert_eq!(
            run(
                &format!(
                    "(with-current-buffer {x:?} (lambda () (project-file-p {:?})))",
                    sandbox.path("lib/Cargo.toml")
                ),
                &env,
                &ctx
            ),
            LispExp::t()
        );
    }

    /// The editor of the tests, with `told` recording each call of
    /// `project-file-functions' as (BUFFER ROOT) and of
    /// `project-change-functions' as (change ROOT PREVIOUS), oldest first.
    fn watching_projects() -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = editor();
        run(
            r#"(setq project-markers '(".git"))
               (setq told nil)
               (defun test-file (root)
                 (setq told (append told (list (list (current-buffer) root)))))
               (defun test-change (root previous)
                 (setq told (append told (list (list 'change root previous)))))
               (add-hook nil "project-file-functions" 'test-file)
               (add-hook nil "project-change-functions" 'test-change)"#,
            &env,
            &ctx,
        );
        (ctx, env)
    }

    fn told(env: &Arc<Env<Ctx>>, ctx: &Ctx) -> LispExp<Ctx> {
        let said = run("told", env, ctx);
        run("(setq told nil)", env, ctx);
        said
    }

    #[test]
    fn a_file_opened_or_written_elsewhere_tells_its_project() {
        let sandbox = Sandbox::new("file-functions");
        sandbox
            .dir("app/.git")
            .dir("lib/.git")
            .file("app/a.txt", "")
            .file("lone/b.txt", "");
        let (ctx, env) = watching_projects();
        let a = visit(&sandbox, "app/a.txt", &env, &ctx);
        let app = sandbox.root("app");
        let lib = sandbox.root("lib");
        assert_eq!(
            told(&env, &ctx),
            run(&format!("(list (list {a:?} {app:?}))"), &env, &ctx)
        );
        // Told nil in a file of no project.
        run(r#"(setq project-markers '("NO-SUCH-MARKER"))"#, &env, &ctx);
        let b = visit(&sandbox, "lone/b.txt", &env, &ctx);
        assert_eq!(
            told(&env, &ctx),
            run(&format!("(list (list {b:?} nil))"), &env, &ctx)
        );
        run(r#"(setq project-markers '(".git"))"#, &env, &ctx);
        // A buffer with no file is told nothing.
        run(r#"(buffer-create "*notes*")"#, &env, &ctx);
        assert_eq!(told(&env, &ctx), LispExp::nil());
        // A file written into another project tells it.
        let written = string(run(
            &format!(
                "(with-current-buffer {a:?} (lambda () (write-file {:?}) (current-buffer)))",
                sandbox.path("lib/a.txt")
            ),
            &env,
            &ctx,
        ));
        assert_eq!(
            told(&env, &ctx),
            run(&format!("(list (list {written:?} {lib:?}))"), &env, &ctx)
        );
        assert_eq!(
            string(run(&format!("(project-of-buffer {written:?})"), &env, &ctx)),
            lib
        );
    }

    #[test]
    fn a_file_whose_project_the_disk_does_not_say_is_told_after_a_later_command() {
        let sandbox = Sandbox::new("file-slow");
        sandbox.dir("app/.git").file("app/a.txt", "");
        let (ctx, env) = watching_projects();
        // A disk that does not answer until test-slow is nil.
        run(
            r#"(setq test-slow t)
               (defun project--marked-above (start)
                 (if test-slow 'timeout (locate-dominating-file start ".git")))"#,
            &env,
            &ctx,
        );
        let a = visit(&sandbox, "app/a.txt", &env, &ctx);
        assert_eq!(told(&env, &ctx), LispExp::nil());
        assert_eq!(
            run(&format!("(project-of-buffer {a:?})"), &env, &ctx),
            run("'timeout", &env, &ctx)
        );
        assert_eq!(
            run("project--waiting", &env, &ctx),
            run(&format!("(list {a:?})"), &env, &ctx)
        );
        // Still slow: still waiting, nothing told.
        run("(project--after-command)", &env, &ctx);
        assert_eq!(told(&env, &ctx), LispExp::nil());
        run("(setq test-slow nil)", &env, &ctx);
        run("(project--after-command)", &env, &ctx);
        assert_eq!(
            told(&env, &ctx),
            run(
                &format!("(list (list {a:?} {:?}))", sandbox.root("app")),
                &env,
                &ctx
            )
        );
        assert_eq!(run("project--waiting", &env, &ctx), LispExp::nil());
        // Told once.
        run("(project--after-command)", &env, &ctx);
        assert_eq!(told(&env, &ctx), LispExp::nil());

        // A buffer closed while it waits is forgotten.
        run("(setq test-slow t)", &env, &ctx);
        sandbox.file("app/c.txt", "");
        let c = visit(&sandbox, "app/c.txt", &env, &ctx);
        assert_eq!(
            run("project--waiting", &env, &ctx),
            run(&format!("(list {c:?})"), &env, &ctx)
        );
        run(&format!("(kill-buffer-without-saving {c:?})"), &env, &ctx);
        assert_eq!(run("project--waiting", &env, &ctx), LispExp::nil());
    }

    #[test]
    fn the_selected_window_coming_to_another_project_tells_it_and_the_one_before() {
        let sandbox = Sandbox::new("change-functions");
        sandbox
            .dir("app/.git")
            .dir("lib/.git")
            .file("app/a.txt", "")
            .file("app/c.txt", "")
            .file("lib/b.txt", "");
        let (ctx, env) = watching_projects();
        let app = sandbox.root("app");
        let lib = sandbox.root("lib");
        ctx.tick(&env);
        assert_eq!(told(&env, &ctx), LispExp::nil());

        let a = visit(&sandbox, "app/a.txt", &env, &ctx);
        run("(setq told nil)", &env, &ctx);
        ctx.tick(&env);
        assert_eq!(
            told(&env, &ctx),
            run(&format!("(list (list 'change {app:?} nil))"), &env, &ctx)
        );
        visit(&sandbox, "lib/b.txt", &env, &ctx);
        run("(setq told nil)", &env, &ctx);
        ctx.tick(&env);
        assert_eq!(
            told(&env, &ctx),
            run(
                &format!("(list (list 'change {lib:?} {app:?}))"),
                &env,
                &ctx
            )
        );
        // An editor's own buffer leaves the project where it was.
        run(r#"(switch-to-buffer "*scratch*")"#, &env, &ctx);
        ctx.tick(&env);
        assert_eq!(told(&env, &ctx), LispExp::nil());
        run(&format!("(switch-to-buffer {a:?})"), &env, &ctx);
        ctx.tick(&env);
        assert_eq!(
            told(&env, &ctx),
            run(
                &format!("(list (list 'change {app:?} {lib:?}))"),
                &env,
                &ctx
            )
        );
        // Another buffer of the same project tells nothing.
        visit(&sandbox, "app/c.txt", &env, &ctx);
        run("(setq told nil)", &env, &ctx);
        ctx.tick(&env);
        assert_eq!(told(&env, &ctx), LispExp::nil());
    }

    #[test]
    fn project_lsp_mode_is_refused_without_the_lsp_module() {
        let (ctx, env) = editor();
        assert_eq!(run("(project-lsp-mode 1)", &env, &ctx), LispExp::nil());
        assert_eq!(run("project-lsp-mode", &env, &ctx), LispExp::nil());
        assert_eq!(
            ctx.get_echo_message(),
            "project-lsp-mode: the lsp module is not loaded"
        );
        // Off is always allowed.
        assert_eq!(run("(project-lsp-mode 0)", &env, &ctx), LispExp::nil());
    }

    // -----------------------------------------------------------------------
    // The tabs of the projects
    // -----------------------------------------------------------------------

    fn ctrl(ch: char, env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        ctx.handle_key_event(
            KeyEvent {
                code: KeyCode::Char(ch),
                modifiers: KeyModifiers {
                    ctrl: true,
                    ..KeyModifiers::default()
                },
            },
            env,
        );
    }

    /// The editor of the tests, with the buffer list and the tab commands,
    /// and *scratch* in SANDBOX's root, in no project.
    fn tabs_editor(sandbox: &Sandbox) -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = editor();
        for source in [
            include_str!("../../lisp/features/buffer-list.lisp"),
            include_str!("../../lisp/features/tabs.lisp"),
        ] {
            run(source, &env, &ctx);
        }
        run("(setq eshell-history-save nil)", &env, &ctx);
        run(&format!("(cd {:?})", sandbox.path("")), &env, &ctx);
        (ctx, env)
    }

    /// The names of the tabs, in the order of the bar, the selected one
    /// between brackets.
    fn tabs(env: &Arc<Env<Ctx>>, ctx: &Ctx) -> String {
        strings(&run(
            "(mapcar (lambda (tab)
                       (if (equal tab (selected-tab))
                           (concat \"[\" (tab-name tab) \"]\")
                           (tab-name tab)))
                     (tab-list))",
            env,
            ctx,
        ))
        .join(" ")
    }

    fn sorted(mut names: Vec<String>) -> Vec<String> {
        names.sort();
        names
    }

    /// Two projects, app and lib, each opened by C-x p p in a tab of its own
    /// with `project-tab-mode` on, beside tab 1, where a file of neither is
    /// open: a.txt open in app's tab, b.txt in lib's, which is selected.
    struct TwoProjects {
        sandbox: Sandbox,
        ctx: Ctx,
        env: Arc<Env<Ctx>>,
        a: String,
        b: String,
        c: String,
    }

    impl TwoProjects {
        fn new(name: &str) -> Self {
            let sandbox = Sandbox::new(name);
            sandbox
                .dir("app/.git")
                .file("app/a.txt", "")
                .dir("lib/.git")
                .file("lib/b.txt", "")
                .file("other/c.txt", "");
            let (ctx, env) = tabs_editor(&sandbox);
            let c = visit(&sandbox, "other/c.txt", &env, &ctx);
            run("(project-tab-mode 1)", &env, &ctx);
            switch_to(&sandbox, "app", &env, &ctx);
            ctrl('g', &env, &ctx);
            let a = visit(&sandbox, "app/a.txt", &env, &ctx);
            switch_to(&sandbox, "lib", &env, &ctx);
            ctrl('g', &env, &ctx);
            let b = visit(&sandbox, "lib/b.txt", &env, &ctx);
            TwoProjects {
                sandbox,
                ctx,
                env,
                a,
                b,
                c,
            }
        }

        fn run(&self, src: &str) -> LispExp<Ctx> {
            run(src, &self.env, &self.ctx)
        }

        fn strings(&self, src: &str) -> Vec<String> {
            strings(&self.run(src))
        }

        fn tabs(&self) -> String {
            tabs(&self.env, &self.ctx)
        }

        fn select(&self, tab: &str) {
            self.run(&format!("(tab-select {tab:?})"));
        }

        /// A list for M-g n in a buffer of its own, NAME, made the one it
        /// walks.
        fn results_in(&self, name: &str) {
            self.run(&format!(
                r#"(buffer-create {name:?})
                   (results-put "x" "y" '(("file" "a.txt" 1)) {name:?})"#
            ));
        }

        fn results(&self) -> LispExp<Ctx> {
            self.run("(results-buffer)")
        }
    }

    #[test]
    fn c_x_p_p_opens_each_project_in_a_tab_of_its_own_named_after_it() {
        let two = TwoProjects::new("tabs-open");
        assert_eq!(two.tabs(), "1 app [lib]");
        assert_eq!(
            string(two.run("(project-tab-root)")),
            two.sandbox.root("lib")
        );
        assert_eq!(
            string(two.run(r#"(project-tab-root (tab-select "app"))"#)),
            two.sandbox.root("app")
        );
        assert!(two.run(r#"(project-tab-root (tab-select "1"))"#).is_nil());
    }

    #[test]
    fn c_x_p_p_selects_the_project_s_tab_and_asks_nothing_more() {
        let two = TwoProjects::new("tabs-again");
        two.select("1");
        switch_to(&two.sandbox, "app", &two.env, &two.ctx);
        assert_eq!(two.tabs(), "1 [app] lib");
        assert!(!two.ctx.transient_keymap_active(), "no key is asked for");
        assert_eq!(two.ctx.get_current_buffer_name(), two.a);
    }

    #[test]
    fn a_project_s_tab_takes_a_number_when_a_tab_has_its_name() {
        let sandbox = Sandbox::new("tabs-name");
        sandbox.dir("lib/.git");
        let (ctx, env) = tabs_editor(&sandbox);
        run(r#"(project-tab-mode 1) (tab-new "lib") (tab-select "1")"#, &env, &ctx);
        switch_to(&sandbox, "lib", &env, &ctx);
        ctrl('g', &env, &ctx);
        assert_eq!(tabs(&env, &ctx), "1 [lib<2>] lib");
        // The tab called lib is no project's: C-x p p goes to lib<2>.
        run(r#"(tab-select "lib")"#, &env, &ctx);
        switch_to(&sandbox, "lib", &env, &ctx);
        assert_eq!(tabs(&env, &ctx), "1 [lib<2>] lib");
    }

    #[test]
    fn in_a_tab_of_a_project_only_its_buffers_are_offered() {
        let two = TwoProjects::new("tabs-buffers");
        assert_eq!(two.strings("(listed-buffer-names)"), [two.b.clone()]);
        two.run("(switch-to-buffer-prompt)");
        let offered = two.strings(r#"(minibuffer-candidates "")"#);
        assert!(!offered.contains(&two.a) && !offered.contains(&two.c), "{offered:?}");
        two.run("(minibuffer-cancel)");
        // C-u C-x b offers every one.
        two.run("(switch-to-buffer-prompt t)");
        let every = two.strings(r#"(minibuffer-candidates "")"#);
        assert!(every.contains(&two.a) && every.contains(&two.c), "{every:?}");
        two.run("(minibuffer-cancel)");
        // C-x C-b.
        two.run("(buffer-list)");
        let listing = string(
            two.run(r#"(with-current-buffer "*Buffer List*" (lambda () (buffer-string)))"#),
        );
        assert!(listing.contains(&two.b), "{listing}");
        assert!(!listing.contains(&two.a) && !listing.contains(&two.c), "{listing}");

        two.select("app");
        assert_eq!(two.strings("(listed-buffer-names)"), [two.a.clone()]);
        // A tab of no project offers every buffer.
        two.select("1");
        assert_eq!(
            sorted(two.strings("(listed-buffer-names)")),
            sorted(two.strings("(all-buffer-names)"))
        );
        // Read at every use.
        two.select("lib");
        two.run("(setq project-tab-buffers nil)");
        assert_eq!(
            sorted(two.strings("(listed-buffer-names)")),
            sorted(two.strings("(all-buffer-names)"))
        );
    }

    #[test]
    fn a_tab_of_a_project_offers_after_its_buffers_those_its_windows_showed() {
        let two = TwoProjects::new("tabs-shown");
        // lib's tab was made from app's, showing a.txt: not shown here by
        // choice, it is not offered.
        assert_eq!(two.strings("(listed-buffer-names)"), [two.b.clone()]);
        // *Help* and a file of app shown in lib's tab, then left.
        two.run(r#"(buffer-create "*Help*") (switch-to-buffer "*Help*")"#);
        two.run(&format!("(switch-to-buffer {:?})", two.a));
        two.run(&format!("(switch-to-buffer {:?})", two.b));
        let listed = two.strings("(listed-buffer-names)");
        assert_eq!(listed[0], two.b, "the project's first: {listed:?}");
        assert_eq!(
            sorted(listed[1..].to_vec()),
            sorted(vec!["*Help*".to_string(), two.a.clone()])
        );
        two.run("(switch-to-buffer-prompt)");
        let offered = two.strings(r#"(minibuffer-candidates "")"#);
        assert!(
            offered.contains(&"*Help*".to_string()) && offered.contains(&two.a),
            "{offered:?}"
        );
        two.run("(minibuffer-cancel)");
        // A window of the tab showing one now is enough.
        two.run(&format!(
            "(split-window-right) (other-window 1) (switch-to-buffer {:?})",
            two.c
        ));
        assert!(two.strings("(listed-buffer-names)").contains(&two.c));
        // What lib's tab showed is not offered in app's.
        two.select("app");
        assert_eq!(two.strings("(listed-buffer-names)"), [two.a.clone()]);
        // C-x p b still offers the project's only.
        two.select("lib");
        assert!(
            two.strings("(project-buffers)")
                .iter()
                .all(|name| *name == two.b)
        );
    }

    #[test]
    fn in_a_tab_of_a_project_a_buffer_of_none_works_for_the_tab_s_project() {
        let two = TwoProjects::new("tabs-root");
        two.run(r#"(switch-to-buffer "*scratch*")"#);
        assert_eq!(string(two.run("(project-root)")), two.sandbox.root("lib"));
        // A file of another project stays that project's.
        two.run(&format!("(switch-to-buffer {:?})", two.a));
        assert_eq!(string(two.run("(project-root)")), two.sandbox.root("app"));
        // In a tab of no project, a buffer of none has none.
        two.select("1");
        two.run(r#"(switch-to-buffer "*scratch*")"#);
        assert!(two.run("(project-root)").is_nil());
    }

    #[cfg(unix)]
    #[test]
    fn in_a_tab_of_a_project_the_shell_and_the_build_are_the_project_s() {
        let two = TwoProjects::new("tabs-shell");
        two.run("(setq results-reuse-buffer t)");
        two.run(r#"(switch-to-buffer "*scratch*")"#);
        assert_eq!(string(two.run(r#"(compile "true")"#)), "*lib-compile*");
        settle(&two.ctx);
        assert_eq!(
            bare(&two.ctx.directory_of("*lib-compile*")),
            bare(&two.sandbox.root("lib"))
        );
        two.run("(eshell)");
        assert_eq!(two.ctx.get_current_buffer_name(), "*lib-eshell*");
        assert_eq!(
            bare(&two.ctx.directory_of("*lib-eshell*")),
            bare(&two.sandbox.root("lib"))
        );
        two.run(r#"(kill-buffer-without-saving "*lib-eshell*")"#);

        // M-! runs at the root, in the project's output.
        assert_eq!(string(two.run(r#"(shell-command "true")"#)), "*lib-shell*");
        settle(&two.ctx);
        assert_eq!(
            bare(&two.ctx.directory_of("*lib-shell*")),
            bare(&two.sandbox.root("lib"))
        );

        two.select("app");
        assert_eq!(string(two.run(r#"(compile "true")"#)), "*app-compile*");
        assert_eq!(string(two.run(r#"(shell-command "true")"#)), "*app-shell*");
        settle(&two.ctx);
        // In a tab of no project, nothing is taken over.
        two.select("1");
        assert!(
            two.run(r#"(run-hook-with-args-until-success "eshell-open-functions")"#)
                .is_nil()
        );
        assert!(
            two.run(r#"(run-hook-with-args-until-success "compile-run-functions" "true")"#)
                .is_nil()
        );
        assert!(
            two.run(r#"(run-hook-with-args-until-success "shell-command-run-functions" "true")"#)
                .is_nil()
        );
        assert_eq!(
            string(two.run(r#"(shell-command "true")"#)),
            "*Shell Output*"
        );
        settle(&two.ctx);
        // Read at every use.
        two.select("lib");
        two.run("(setq project-tab-shells nil)");
        assert!(
            two.run(r#"(run-hook-with-args-until-success "eshell-open-functions")"#)
                .is_nil()
        );
        assert!(
            two.run(r#"(run-hook-with-args-until-success "shell-command-run-functions" "true")"#)
                .is_nil()
        );
    }

    #[test]
    fn each_tab_of_a_project_has_its_own_list_for_m_g_n() {
        let two = TwoProjects::new("tabs-results");
        two.results_in("*lib-list*");
        two.select("app");
        assert!(two.results().is_nil());
        two.results_in("*app-list*");
        two.select("1");
        assert!(two.results().is_nil());
        two.results_in("*shared-list*");
        two.select("lib");
        assert_eq!(string(two.results()), "*lib-list*");
        two.select("app");
        assert_eq!(string(two.results()), "*app-list*");
        two.select("1");
        assert_eq!(string(two.results()), "*shared-list*");
        // A list whose buffer has gone is none.
        two.run(r#"(kill-buffer-without-saving "*app-list*")"#);
        two.select("app");
        assert!(two.results().is_nil());
    }

    #[test]
    fn c_x_t_2_in_a_tab_of_a_project_makes_another_of_the_same_project() {
        let two = TwoProjects::new("tabs-new");
        two.results_in("*lib-list*");
        two.run("(tab-new)");
        assert_eq!(two.tabs(), "1 app lib [lib<2>]");
        assert_eq!(
            string(two.run("(project-tab-root)")),
            two.sandbox.root("lib")
        );
        // The list was made in lib's tab, and is lib's.
        assert_eq!(
            sorted(two.strings("(listed-buffer-names)")),
            sorted(vec![two.b.clone(), "*lib-list*".into()])
        );
        assert_eq!(string(two.results()), "*lib-list*");
        // Made with a name, it keeps it.
        two.run(r#"(tab-new "notes")"#);
        assert_eq!(two.tabs(), "1 app lib lib<2> [notes]");
        assert_eq!(
            string(two.run("(project-tab-root)")),
            two.sandbox.root("lib")
        );
        // With project-tab-new-tab nil, a tab of no project.
        two.select("app");
        two.run("(setq project-tab-new-tab nil)");
        two.run("(tab-new)");
        assert!(two.run("(project-tab-root)").is_nil());
        let name = string(two.run("(tab-name)"));
        assert!(name.chars().all(|c| c.is_ascii_digit()), "{name}");
    }

    #[test]
    fn closing_the_last_tab_of_a_project_asks_to_kill_its_buffers() {
        let two = TwoProjects::new("tabs-close");
        two.run("(tab-new)");
        // lib has another tab: nothing is asked.
        two.run(r#"(tab-close "lib<2>")"#);
        assert!(!two.ctx.transient_keymap_active());
        two.run(r#"(tab-close "lib")"#);
        assert_eq!(two.tabs(), "1 [app]");
        assert!(two.ctx.transient_keymap_active(), "the buffers should be asked about");
        assert!(
            two.ctx.transient_message().starts_with("Kill 1 buffers of lib?"),
            "{}",
            two.ctx.transient_message()
        );
        press('y', &two.env, &two.ctx);
        let all = two.strings("(all-buffer-names)");
        assert!(!all.contains(&two.b), "{all:?}");
        assert!(all.contains(&two.a) && all.contains(&two.c), "{all:?}");

        // With project-tab-kill-buffers nil, they stay.
        two.run("(setq project-tab-kill-buffers nil)");
        two.run(r#"(tab-close "app")"#);
        assert_eq!(two.tabs(), "[1]");
        assert!(!two.ctx.transient_keymap_active());
        assert!(two.strings("(all-buffer-names)").contains(&two.a));
    }

    #[test]
    fn turned_off_midway_the_tabs_of_the_projects_are_tabs_like_the_others() {
        let two = TwoProjects::new("tabs-off");
        two.results_in("*lib-list*");
        two.select("app");
        two.run("(project-tab-mode 0)");

        // The buffers, the root, the shell, the build: as without tabs.
        assert_eq!(
            sorted(two.strings("(listed-buffer-names)")),
            sorted(two.strings("(all-buffer-names)"))
        );
        assert!(two.run("(project-tab-root)").is_nil());
        two.run(r#"(switch-to-buffer "*scratch*")"#);
        assert!(two.run("(project-root)").is_nil());
        assert!(
            two.run(r#"(run-hook-with-args-until-success "eshell-open-functions")"#)
                .is_nil()
        );
        assert!(
            two.run(r#"(run-hook-with-args-until-success "compile-run-functions" "true")"#)
                .is_nil()
        );
        // One list for every tab.
        two.select("lib");
        assert!(two.results().is_nil());
        // C-x t 2 makes a tab of no project.
        two.run("(tab-new)");
        assert!(two.run("(tab-get 'project-root)").is_nil());
        // C-x p p asks for a key where it is, and makes no tab.
        let before = two.tabs();
        switch_to(&two.sandbox, "app", &two.env, &two.ctx);
        assert!(two.ctx.transient_keymap_active());
        ctrl('g', &two.env, &two.ctx);
        assert_eq!(two.tabs(), before);
        // Closing the last tab of a project asks nothing.
        two.run(r#"(tab-close "app")"#);
        assert!(!two.ctx.transient_keymap_active());

        // Turned on again, lib's tab is lib's.
        two.run("(project-tab-mode 1)");
        two.select("lib");
        assert_eq!(
            sorted(two.strings("(listed-buffer-names)")),
            sorted(vec![two.b.clone(), "*lib-list*".into()])
        );
        assert_eq!(
            string(two.run("(project-tab-root)")),
            two.sandbox.root("lib")
        );
    }

    // -----------------------------------------------------------------------
    // On another machine
    // -----------------------------------------------------------------------

    /// `/ssh:dev:`, this machine through an agent served in the test's own
    /// process: the markers are looked for over there, in one `Locate`.
    #[cfg(unix)]
    mod remote {
        use super::*;
        use crate::host::remote::connection::{Body, Connection};
        use crate::serve_agent;
        use crate::work::Stop;

        /// How long the agent may take to say hello, at most.
        const DEADLINE: Duration = Duration::from_secs(60);

        /// The connection to the agent, closed when it goes.
        struct Dev(Arc<Connection>);

        impl Drop for Dev {
            fn drop(&mut self) {
                self.0.close();
            }
        }

        fn spawn(name: &str, body: Body) -> bool {
            std::thread::Builder::new()
                .name(name.to_string())
                .spawn(move || body(&Stop::default()))
                .is_ok()
        }

        /// Serves an agent in a thread and connects CTX's `/ssh:dev:` to it
        /// once it has said hello.
        fn connect(ctx: &Ctx) -> Dev {
            let (agent_in, output) = std::io::pipe().expect("a pipe");
            let (input, agent_out) = std::io::pipe().expect("a pipe");
            std::thread::spawn(move || serve_agent(agent_in, agent_out));
            let connection = Connection::over(
                "ssh dev",
                input,
                output,
                std::io::empty(),
                || {},
                &spawn,
                |_| {},
            )
            .expect("a connection");
            connection.ready(DEADLINE).expect("a hello");
            let connection = Arc::new(connection);
            ctx.connected("/ssh:dev:", connection.clone());
            Dev(connection)
        }

        #[test]
        fn the_root_of_a_remote_directory_is_found_over_there_and_keeps_its_prefix() {
            let sandbox = Sandbox::new("remote-root");
            sandbox
                .dir(".git")
                .file("crate/Cargo.toml", "")
                .file("lone/README", "")
                .dir("crate/src");
            let (ctx, env) = editor();
            let _dev = connect(&ctx);
            // The wait is the setting's, and a loaded machine is no reason
            // for a test to fail.
            run("(setq locate-dominating-file-timeout 30)", &env, &ctx);
            let there = format!(
                "/ssh:dev:{}",
                sandbox.0.canonicalize().expect("a directory").display()
            );

            assert_eq!(
                string(root_of(&format!("{there}/crate/src"), &env, &ctx)),
                format!("{there}/")
            );
            run(r#"(setq project-markers '("Cargo.toml"))"#, &env, &ctx);
            assert_eq!(
                string(root_of(&format!("{there}/crate/src"), &env, &ctx)),
                format!("{there}/crate/")
            );
            assert_eq!(
                root_of(&format!("{there}/lone"), &env, &ctx),
                LispExp::nil()
            );
        }
    }
}
