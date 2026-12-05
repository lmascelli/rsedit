//! Listing directories, narrowing a list, and completing a file name at a
//! command's `f` argument.
//!
//! Design: `doc/architettura-editor.typ, <nomi-file>`.
#[cfg(test)]
mod tests {
    use crate::buffer::gap_buffer::GapBuffer;
    use crate::editor::{EditorState, create_global_env};
    use crate::input::{KeyCode, KeyEvent, KeyModifiers};
    use crate::host::local::file_completions;
    use crate::paths::{expand_path_from_start, split_for_completion};
    use crate::tests::home_guard::guard::HomeAs;
    use risp::{Env, EvalError, LispExp, Parser, eval};
    use std::path::PathBuf;
    use std::sync::Arc;

    type Ctx = EditorState<GapBuffer>;

    fn eval_str(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> Result<LispExp<Ctx>, EvalError<Ctx>> {
        let ast = Parser::new(&format!("(progn {src})"))
            .next()
            .expect("test source must parse");
        eval(&ast, env.clone(), ctx)
    }

    fn setup() -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        env.set_variable("frame-width".into(), LispExp::number(80.0));
        env.set_variable("frame-height".into(), LispExp::number(24.0));
        for source in [
            include_str!("../../lisp/base/debug.lisp"),
            include_str!("../../lisp/base/minibuffer.lisp"),
            include_str!("../../lisp/base/commands.lisp"),
        ] {
            eval_str(source, &env, &ctx).expect("loading the shipped lisp");
        }
        (ctx, env)
    }

    /// A directory of our own, named after the test that asked for it so two
    /// running at once cannot see each other's files.
    struct Sandbox(PathBuf);

    impl Sandbox {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("rsedit-completion-{name}"));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("creating the sandbox");
            Sandbox(dir)
        }

        fn file(&self, name: &str) -> &Self {
            std::fs::write(self.0.join(name), "contents").expect("writing a file");
            self
        }

        fn dir(&self, name: &str) -> &Self {
            std::fs::create_dir_all(self.0.join(name)).expect("creating a directory");
            self
        }

        /// The sandbox's path with a trailing separator, which is what a user
        /// part-way through typing a path inside it would have.
        fn inside(&self) -> String {
            format!("{}/", self.0.display())
        }
    }

    impl Drop for Sandbox {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn strings(exp: &LispExp<Ctx>) -> Vec<String> {
        exp.iter()
            .filter_map(|item| match item {
                LispExp::String(s) => Some(s.to_string()),
                _ => None,
            })
            .collect()
    }

    // -----------------------------------------------------------------------
    // list-dir
    // -----------------------------------------------------------------------

    #[test]
    fn list_dir_sorts_and_marks_directories() {
        let sandbox = Sandbox::new("list-dir");
        sandbox.file("zebra.txt").file("apple.txt").dir("sub");

        let (ctx, env) = setup();
        let listed = eval_str(
            &format!(r#"(list-dir "{}")"#, sandbox.0.display()),
            &env,
            &ctx,
        )
        .expect("list-dir");

        assert_eq!(
            strings(&listed),
            vec!["apple.txt", "sub/", "zebra.txt"],
            "sorted, with a separator marking the one that can be descended into"
        );
    }

    /// `.` and `..` are in every directory and are never what anyone is looking
    /// for, so they would only ever be two entries to scroll past.
    #[test]
    fn list_dir_omits_dot_and_dot_dot() {
        let sandbox = Sandbox::new("dots");
        sandbox.file("real");

        let (ctx, env) = setup();
        let listed = eval_str(
            &format!(r#"(list-dir "{}")"#, sandbox.0.display()),
            &env,
            &ctx,
        )
        .expect("list-dir");

        assert_eq!(strings(&listed), vec!["real"]);
    }

    #[test]
    fn list_dir_with_no_argument_lists_the_current_directory() {
        let (ctx, env) = setup();
        let listed = eval_str("(list-dir)", &env, &ctx).expect("list-dir");
        assert!(
            !strings(&listed).is_empty(),
            "the directory the tests run in is not empty"
        );
    }

    /// An unreadable directory is an ordinary outcome, not a reason to signal:
    /// completion asks about a directory the user is still typing the name of,
    /// and most of those do not exist yet.
    #[test]
    fn list_dir_returns_nil_for_a_directory_that_is_not_there() {
        let (ctx, env) = setup();
        assert_eq!(
            eval_str(r#"(list-dir "/no/such/place/at/all")"#, &env, &ctx).expect("list-dir"),
            LispExp::nil()
        );
        assert!(
            ctx.get_logs()
                .iter()
                .any(|line| line.contains("Cannot list")),
            "it should still be written down somewhere"
        );
    }

    // -----------------------------------------------------------------------
    // match-list
    // -----------------------------------------------------------------------

    #[test]
    fn match_list_keeps_what_contains_the_pattern() {
        let (ctx, env) = setup();
        let kept = eval_str(
            r#"(match-list '("alpha.conf" "beta.txt" "gamma.conf") ".conf")"#,
            &env,
            &ctx,
        )
        .expect("match-list");

        assert_eq!(strings(&kept), vec!["alpha.conf", "gamma.conf"]);
    }

    /// Containment, not prefix -- that is the question this answers, and it is
    /// a different one from completing.
    #[test]
    fn match_list_matches_anywhere_in_the_string() {
        let (ctx, env) = setup();
        let kept = eval_str(r#"(match-list '("readme" "unread") "read")"#, &env, &ctx)
            .expect("match-list");

        assert_eq!(strings(&kept), vec!["readme", "unread"]);
    }

    #[test]
    fn match_list_skips_what_is_not_a_string() {
        let (ctx, env) = setup();
        let kept = eval_str(r#"(match-list '("a" 1 "ba") "a")"#, &env, &ctx).expect("match-list");

        assert_eq!(
            strings(&kept),
            vec!["a", "ba"],
            "a list that is not all strings should narrow, not signal"
        );
    }

    #[test]
    fn match_list_composes_with_list_dir() {
        let sandbox = Sandbox::new("compose");
        sandbox.file("one.conf").file("two.txt").file("three.conf");

        let (ctx, env) = setup();
        let kept = eval_str(
            &format!(
                r#"(match-list (list-dir "{}") ".conf")"#,
                sandbox.0.display()
            ),
            &env,
            &ctx,
        )
        .expect("match-list");

        assert_eq!(strings(&kept), vec!["one.conf", "three.conf"]);
    }

    // -----------------------------------------------------------------------
    // Paths
    // -----------------------------------------------------------------------

    #[test]
    fn a_leading_tilde_expands_to_the_home_directory() {
        let sandbox = Sandbox::new("tilde");
        let _home = HomeAs::directory(&sandbox.0);
        let home = sandbox.0.display().to_string();

        assert_eq!(expand_path_from_start("~"), home);
        assert_eq!(
            expand_path_from_start("~/notes.txt"),
            format!("{home}/notes.txt")
        );
    }

    /// Expansion has to happen on the way *into* the filesystem, not just in
    /// the primitive that exposes it -- a listing of `~` that returned nothing
    /// would make completion inside the home directory silently useless.
    #[test]
    fn list_dir_expands_a_tilde() {
        let sandbox = Sandbox::new("tilde-list");
        sandbox.file("in-home.txt");
        let (ctx, env) = setup();
        let _home = HomeAs::directory(&sandbox.0);

        let listed = eval_str(r#"(list-dir "~")"#, &env, &ctx).expect("list-dir");

        assert_eq!(strings(&listed), vec!["in-home.txt"]);
    }

    /// Building an editor must not write anything into `HOME`. `HOME` is the
    /// process's, and the tests run on threads, so a boot that made its
    /// configuration directory would make it in another test's sandbox, and
    /// that test would be the one to fail. This redirects `HOME` and then
    /// boots, so that the guarantee is checked rather than the timing.
    #[test]
    fn building_an_editor_does_not_write_into_home() {
        let sandbox = Sandbox::new("home-untouched");
        sandbox.file("only-this.txt");
        let _home = HomeAs::directory(&sandbox.0);

        let (ctx, env) = setup();
        let listed = eval_str(r#"(list-dir "~")"#, &env, &ctx).expect("list-dir");

        assert_eq!(
            strings(&listed),
            vec!["only-this.txt"],
            "an editor built under a redirected HOME left something behind"
        );
    }

    #[test]
    fn file_completion_expands_a_tilde() {
        let sandbox = Sandbox::new("tilde-complete");
        sandbox.file("target.txt");
        let _home = HomeAs::directory(&sandbox.0);

        assert_eq!(
            file_completions("~/tar", ".", Vec::new),
            vec!["~/target.txt".to_string()],
            "the candidate stays written the way the user typed it"
        );
    }

    /// ... and the candidate `~/target.txt` has to be a path `find-file` can
    /// actually open, or completion would only ever lead to a failure.
    #[test]
    fn find_file_opens_a_tilde_path() {
        let sandbox = Sandbox::new("tilde-open");
        sandbox.file("target.txt");
        let (ctx, env) = setup();
        let _home = HomeAs::directory(&sandbox.0);

        assert_eq!(
            eval_str(r#"(find-file "~/target.txt")"#, &env, &ctx).expect("find-file"),
            LispExp::string("target.txt".into())
        );
        assert_eq!(ctx.get_current_buffer_name(), "target.txt");
    }

    /// `~other` is a different feature -- it needs the password database -- so
    /// the tilde in it is not touched. What is left is then an ordinary
    /// relative name, and gets resolved against the working directory like any
    /// other: a file really can be called `~other`, and the point of not
    /// expanding it is to be able to open *that file*.
    #[test]
    fn a_tilde_that_is_not_the_home_directory_is_not_a_home_directory() {
        let here = std::env::current_dir().expect("a working directory");
        assert_eq!(
            expand_path_from_start("~other/file"),
            here.join("~other/file").to_string_lossy()
        );
        // An absolute path keeps its tilde and needs no resolving at all.
        assert_eq!(expand_path_from_start("/tmp/~backup"), "/tmp/~backup");
    }

    #[test]
    fn expand_file_name_is_the_same_answer_from_lisp() {
        let sandbox = Sandbox::new("tilde-lisp");
        let (ctx, env) = setup();
        let _home = HomeAs::directory(&sandbox.0);

        assert_eq!(
            eval_str(r#"(expand-file-name "~/x")"#, &env, &ctx).expect("expand"),
            LispExp::string(format!("{}/x", sandbox.0.display()))
        );
    }

    /// The split decides which directory gets listed. Getting the root wrong is
    /// the case worth pinning: `/us` must list `/`, not the working directory.
    #[test]
    fn a_part_typed_path_splits_into_a_directory_and_a_name() {
        assert_eq!(split_for_completion("/etc/ho"), ("/etc/".into(), "ho"));
        assert_eq!(split_for_completion("/etc/"), ("/etc/".into(), ""));
        assert_eq!(split_for_completion("/us"), ("/".into(), "us"));
        assert_eq!(split_for_completion("ho"), (String::new(), "ho"));
        assert_eq!(split_for_completion(""), (String::new(), ""));
    }

    // -----------------------------------------------------------------------
    // Completing a file name
    // -----------------------------------------------------------------------

    /// Whole paths, not bare names: the minibuffer replaces its entire contents
    /// with the candidate it shows, so a bare `notes.txt` would turn
    /// `/tmp/x/no` into `notes.txt` and open the wrong file.
    #[test]
    fn file_completion_returns_whole_paths() {
        let sandbox = Sandbox::new("whole-paths");
        sandbox.file("notes.txt").file("nonsense.txt").file("other");

        let completions = file_completions(&format!("{}no", sandbox.inside()), ".", Vec::new);

        assert_eq!(
            completions,
            vec![
                format!("{}nonsense.txt", sandbox.inside()),
                format!("{}notes.txt", sandbox.inside()),
            ]
        );
    }

    #[test]
    fn a_directory_candidate_keeps_its_separator_so_completion_can_descend() {
        let sandbox = Sandbox::new("descend");
        sandbox.dir("project").file("project.txt");

        let completions = file_completions(&format!("{}proj", sandbox.inside()), ".", Vec::new);

        assert!(
            completions.contains(&format!("{}project/", sandbox.inside())),
            "the directory must come back ready to be typed into, got {completions:?}"
        );
        assert!(completions.contains(&format!("{}project.txt", sandbox.inside())));
    }

    /// Confirming a directory candidate and pressing Tab again has to list what
    /// is inside it. That only works because the candidate ended in a
    /// separator.
    #[test]
    fn completing_a_directory_candidate_lists_what_is_in_it() {
        let sandbox = Sandbox::new("into");
        sandbox.dir("sub");
        std::fs::write(sandbox.0.join("sub/inner.txt"), "x").expect("writing inside");

        let first = file_completions(&format!("{}s", sandbox.inside()), ".", Vec::new);
        let directory = first.first().expect("the directory must be offered");

        assert_eq!(
            file_completions(directory, ".", Vec::new),
            vec![format!("{directory}inner.txt")],
            "completing again from the directory candidate must descend into it"
        );
    }

    #[test]
    fn an_empty_name_offers_everything_in_the_directory() {
        let sandbox = Sandbox::new("everything");
        sandbox.file("a").file("b");

        assert_eq!(
            file_completions(&sandbox.inside(), ".", Vec::new),
            vec![
                format!("{}a", sandbox.inside()),
                format!("{}b", sandbox.inside()),
            ]
        );
    }

    /// Hidden files swamp a listing of a home directory, so they are offered
    /// only once the typed name says they are wanted -- the same rule every
    /// shell uses.
    #[test]
    fn hidden_files_are_offered_only_once_a_dot_is_typed() {
        let sandbox = Sandbox::new("hidden");
        sandbox.file(".hidden").file("visible");

        assert_eq!(
            file_completions(&sandbox.inside(), ".", Vec::new),
            vec![format!("{}visible", sandbox.inside())],
            "a bare listing must not be swamped by dotfiles"
        );
        assert_eq!(
            file_completions(&format!("{}.", sandbox.inside()), ".", Vec::new),
            vec![format!("{}.hidden", sandbox.inside())],
            "but typing a dot asks for exactly them"
        );
    }

    #[test]
    fn completing_inside_a_directory_that_is_not_there_offers_nothing() {
        assert!(file_completions("/no/such/place/at/all/x", ".", Vec::new).is_empty());
    }

    // -----------------------------------------------------------------------
    // ... from Lisp, as file-name-completions
    // -----------------------------------------------------------------------

    /// The same answer the `f` spec gives at Tab, for a prompt of any other
    /// kind: whole paths, filtered, the directories ready to descend into.
    #[test]
    fn file_name_completions_is_what_a_file_argument_offers() {
        let sandbox = Sandbox::new("lisp-whole");
        sandbox
            .file("notes.txt")
            .file("nonsense.txt")
            .file("other")
            .dir("nested");
        let (ctx, env) = setup();

        let offered = eval_str(
            &format!(r#"(file-name-completions "{}n")"#, sandbox.inside()),
            &env,
            &ctx,
        )
        .expect("file-name-completions");

        assert_eq!(
            strings(&offered),
            vec![
                format!("{}nested/", sandbox.inside()),
                format!("{}nonsense.txt", sandbox.inside()),
                format!("{}notes.txt", sandbox.inside()),
            ]
        );
        assert_eq!(
            strings(&offered),
            file_completions(&format!("{}n", sandbox.inside()), ".", Vec::new)
        );
    }

    /// A relative prefix is read in DIRECTORY, and stays relative: what comes
    /// back is what the prompt goes on with.
    #[test]
    fn file_name_completions_reads_a_relative_prefix_in_directory() {
        let sandbox = Sandbox::new("lisp-relative");
        sandbox.dir("src").file("top.txt");
        std::fs::write(sandbox.0.join("src/main.rs"), "x").expect("writing inside");
        std::fs::write(sandbox.0.join("src/.hidden"), "x").expect("writing inside");
        let (ctx, env) = setup();
        let directory = sandbox.0.display().to_string();

        let offered = |prefix: &str| {
            strings(
                &eval_str(
                    &format!(r#"(file-name-completions "{prefix}" "{directory}")"#),
                    &env,
                    &ctx,
                )
                .expect("file-name-completions"),
            )
        };

        assert_eq!(offered("src/"), vec!["src/main.rs".to_string()]);
        assert_eq!(offered("src/."), vec!["src/.hidden".to_string()]);
        assert_eq!(offered("t"), vec!["top.txt".to_string()]);
    }

    #[test]
    fn file_name_completions_of_a_directory_that_is_not_there_is_nil() {
        let (ctx, env) = setup();
        assert!(
            eval_str(
                r#"(file-name-completions "/no/such/place/at/all/x")"#,
                &env,
                &ctx
            )
            .expect("file-name-completions")
            .is_nil()
        );
    }

    #[test]
    fn file_name_completions_refuses_what_is_not_a_name() {
        let (ctx, env) = setup();
        assert!(eval_str("(file-name-completions 3)", &env, &ctx).is_err());
        assert!(eval_str(r#"(file-name-completions "a" 3)"#, &env, &ctx).is_err());
        assert!(eval_str("(file-name-completions)", &env, &ctx).is_err());
    }

    // -----------------------------------------------------------------------
    // ... and through the prompt that uses it
    // -----------------------------------------------------------------------

    fn press(ctx: &Ctx, env: &Arc<Env<Ctx>>, code: KeyCode) {
        ctx.handle_key_event(
            KeyEvent {
                code,
                modifiers: KeyModifiers::default(),
            },
            env,
        );
        crate::tests::file_io_tests::settle(ctx, env);
    }

    fn minibuffer_text(ctx: &Ctx) -> String {
        ctx.with_buffer("*Minibuffer*", |b| b.text.to_string())
            .expect("*Minibuffer*")
    }

    /// The whole point of the `f` spec: Tab at a command's file-name argument
    /// fills the name in. Driven through real keystrokes, because the
    /// completion primitive answers a question only the prompt machinery asks.
    #[test]
    fn tab_completes_a_file_name_argument() {
        let sandbox = Sandbox::new("tab");
        sandbox.file("unmistakable.txt");

        let (ctx, env) = setup();
        eval_str(r#"(call-interactively "find-file")"#, &env, &ctx).expect("start find-file");

        for c in format!("{}unmist", sandbox.inside()).chars() {
            ctx.handle_key_event(
                KeyEvent {
                    code: KeyCode::Char(c),
                    modifiers: KeyModifiers::default(),
                },
                &env,
            );
        }
        press(&ctx, &env, KeyCode::Tab);

        assert_eq!(
            minibuffer_text(&ctx),
            format!("{}unmistakable.txt", sandbox.inside()),
            "Tab must complete the path, not just the bare name"
        );
    }

    /// And confirming the completed candidate opens it -- which is the step
    /// that would break if completion handed back a bare name.
    #[test]
    fn the_completed_path_is_one_find_file_can_open() {
        let sandbox = Sandbox::new("open");
        sandbox.file("openable.txt");

        let (ctx, env) = setup();
        eval_str(r#"(call-interactively "find-file")"#, &env, &ctx).expect("start find-file");
        for c in format!("{}open", sandbox.inside()).chars() {
            ctx.handle_key_event(
                KeyEvent {
                    code: KeyCode::Char(c),
                    modifiers: KeyModifiers::default(),
                },
                &env,
            );
        }
        press(&ctx, &env, KeyCode::Tab);
        press(&ctx, &env, KeyCode::Enter);

        assert_eq!(ctx.get_current_buffer_name(), "openable.txt");
    }

    /// A buffer-name argument still completes over buffers. The file branch is
    /// an addition, not a replacement.
    #[test]
    fn a_buffer_argument_still_completes_over_buffers() {
        let (ctx, env) = setup();
        eval_str(
            r#"(progn (buffer-create "notes")
                      (defun take (b) b)
                      (register-command 'take '("bBuffer: "))
                      (call-interactively "take"))"#,
            &env,
            &ctx,
        )
        .expect("start the command");

        for c in "not".chars() {
            ctx.handle_key_event(
                KeyEvent {
                    code: KeyCode::Char(c),
                    modifiers: KeyModifiers::default(),
                },
                &env,
            );
        }
        press(&ctx, &env, KeyCode::Tab);

        assert_eq!(minibuffer_text(&ctx), "notes");
    }
}
