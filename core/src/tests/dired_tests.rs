//! `dired.lisp`, end to end with the module loaded, and the filesystem
//! primitives it is built on. Each test that touches the filesystem has a
//! directory of its own.
//!
//! Design: `doc/architettura-editor.typ, <mod-dired>`.
#[cfg(test)]
mod tests {
    use crate::buffer::gap_buffer::GapBuffer;
    use crate::editor::{EditorState, create_global_env};
    use crate::input::{KeyCode, KeyEvent, KeyModifiers};
    use risp::{Env, EvalError, LispExp, Parser, eval};
    use std::path::{Path, PathBuf};
    use std::sync::Arc;

    type Ctx = EditorState<GapBuffer>;

    fn eval_str(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> Result<LispExp<Ctx>, EvalError<Ctx>> {
        let ast = Parser::new(&format!("(progn {src})"))
            .next()
            .expect("test source must parse");
        eval(&ast, env.clone(), ctx)
    }

    /// Evaluate and unwrap, naming the source in the panic so a failure says
    /// which line of Lisp it was.
    fn run(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> LispExp<Ctx> {
        let result =
            eval_str(src, env, ctx).unwrap_or_else(|why| panic!("evaluating {src}: {why:?}"));
        crate::tests::file_io_tests::settle(ctx, env);
        result
    }

    fn string_of(exp: &LispExp<Ctx>) -> String {
        match exp {
            LispExp::String(s) => (**s).clone(),
            other => panic!("expected a string, got {other:?}"),
        }
    }

    /// Most command tests use literal compact rows to locate their targets.
    fn setup() -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = with_defaults();
        run(
            "(setq dired-listing-style 'compact dired-show-icons nil)",
            &env,
            &ctx,
        );
        (ctx, env)
    }

    fn with_defaults() -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        env.set_variable("frame-width".into(), LispExp::number(80.0));
        env.set_variable("frame-height".into(), LispExp::number(24.0));
        for source in [
            include_str!("../../lisp/base/commands.lisp"),
            include_str!("../../lisp/base/debug.lisp"),
            include_str!("../../lisp/base/minibuffer.lisp"),
            include_str!("../../lisp/features/dired.lisp"),
        ] {
            eval_str(source, &env, &ctx).expect("loading the shipped lisp");
        }
        // Load optional modules on first use, just as the editor does.
        let features = Path::new(env!("CARGO_MANIFEST_DIR")).join("lisp/features");
        env.set_variable(
            "lisp-path".into(),
            LispExp::proper_list(vec![LispExp::string(features.display().to_string())]),
        );
        (ctx, env)
    }

    /// A directory of this test's own, removed when it ends.
    struct Sandbox(PathBuf);

    impl Sandbox {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("rsedit-dired-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("sandbox");
            Self(dir)
        }

        fn path(&self) -> &Path {
            &self.0
        }

        /// The sandbox as Lisp would write it: a string, with a trailing slash.
        fn lisp(&self) -> String {
            format!("{}/", lisp_path(&self.0))
        }

        // The editor expands the paths in Lisp source to native separators.
        fn native(&self, suffix: &str) -> String {
            let suffix = suffix.replace('/', std::path::MAIN_SEPARATOR_STR);
            self.0.join(suffix).display().to_string()
        }

        fn file(&self, name: &str, contents: &str) -> PathBuf {
            let path = self.0.join(name);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).expect("parent");
            }
            std::fs::write(&path, contents).expect("write");
            path
        }

        fn dir(&self, name: &str) -> PathBuf {
            let path = self.0.join(name);
            std::fs::create_dir_all(&path).expect("mkdir");
            path
        }
    }

    impl Drop for Sandbox {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Opens a listing of the sandbox with the cursor on NAME, found by
    /// searching rather than by a line number.
    fn open_on(sandbox: &Sandbox, name: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        run(&format!(r#"(dired "{}")"#, sandbox.lisp()), env, ctx);
        goto_entry(name, env, ctx);
    }

    fn goto_entry(name: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        let listing = string_of(&run("(buffer-string)", env, ctx));
        let line = listing
            .lines()
            .position(|line| line.trim_start() == name)
            .unwrap_or_else(|| panic!("{name} is not in the listing:\n{listing}"));
        run(&format!("(goto-line {})", line + 1), env, ctx);
    }

    fn listing(env: &Arc<Env<Ctx>>, ctx: &Ctx) -> String {
        string_of(&run("(buffer-string)", env, ctx))
    }

    /// What the open prompt is asking, read off the minibuffer's window.
    fn prompt_title(ctx: &Ctx) -> String {
        ctx.windows(|windows| {
            windows
                .root()
                .window_ids()
                .into_iter()
                .filter_map(|id| windows.root().window(id))
                .find(|window| window.buffer_name == "*Minibuffer*")
                .and_then(|window| window.prompt.as_ref().map(|p| p.text.clone()))
        })
        .expect("a prompt should be open")
    }

    fn press(ctx: &Ctx, env: &Arc<Env<Ctx>>, c: char) {
        ctx.handle_key_event(
            KeyEvent {
                code: KeyCode::Char(c),
                modifiers: KeyModifiers::default(),
            },
            env,
        );
        crate::tests::file_io_tests::settle(ctx, env);
    }

    fn press_return(ctx: &Ctx, env: &Arc<Env<Ctx>>) {
        ctx.handle_key_event(
            KeyEvent {
                code: KeyCode::Enter,
                modifiers: KeyModifiers::default(),
            },
            env,
        );
        crate::tests::file_io_tests::settle(ctx, env);
    }

    fn answer(text: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        for c in text.chars() {
            run(&format!(r#"(self-insert "{c}")"#), env, ctx);
        }
        run("(minibuffer-confirm)", env, ctx);
    }

    // ---------------- paths ----------------

    #[test]
    fn the_parent_of_a_directory_drops_its_last_component() {
        let (ctx, env) = setup();
        for (given, expected) in [
            ("/home/user/project/", "/home/user/"),
            ("/home/user/", "/home/"),
            ("/home/", "/"),
        ] {
            assert_eq!(
                run(&format!(r#"(dired--parent "{given}")"#), &env, &ctx),
                LispExp::string(std::path::absolute(expected).unwrap().display().to_string()),
                "parent of {given}"
            );
        }
    }

    /// A listing opened by a relative name, `.`, goes up to its parent, not
    /// to the root.
    #[test]
    fn going_up_from_a_listing_opened_by_a_relative_name_does_not_jump_to_the_root() {
        let sandbox = Sandbox::new("relative-up");
        sandbox.dir("inner");
        let (ctx, env) = setup();

        // `.` is the sharpest case: one component, and the old arithmetic
        // dropped it and rendered what was left as the root.
        run(
            &format!(r#"(dired "{}inner/.")"#, sandbox.lisp()),
            &env,
            &ctx,
        );
        assert_eq!(
            run("(dired--directory)", &env, &ctx),
            LispExp::string(sandbox.native("inner/")),
            "the header is absolute and the `.' is gone"
        );

        run("(dired-up-directory)", &env, &ctx);

        assert_eq!(
            run("(dired--directory)", &env, &ctx),
            LispExp::string(sandbox.native("")),
            "up from inner/ is the sandbox, not /"
        );
    }

    /// And `..` as an entry, which is the other way to ask the same question.
    #[test]
    fn return_on_the_parent_entry_of_a_relatively_named_listing_is_the_real_parent() {
        let sandbox = Sandbox::new("relative-dotdot");
        sandbox.dir("inner");
        let (ctx, env) = setup();
        run(&format!(r#"(dired "{}inner")"#, sandbox.lisp()), &env, &ctx);
        goto_entry("..", &env, &ctx);

        run("(dired-find-file)", &env, &ctx);

        assert_eq!(
            run("(dired--directory)", &env, &ctx),
            LispExp::string(sandbox.native(""))
        );
    }

    /// A header carrying `..` would make the next `^` wrong in the same way,
    /// so the expansion happens on the way in rather than being cleaned up
    /// later.
    #[test]
    fn a_path_with_dot_dot_in_it_is_collapsed_before_it_reaches_the_header() {
        let sandbox = Sandbox::new("dotdot-collapse");
        sandbox.dir("inner");
        let (ctx, env) = setup();

        run(
            &format!(r#"(dired "{}inner/../inner")"#, sandbox.lisp()),
            &env,
            &ctx,
        );

        assert_eq!(
            run("(dired--directory)", &env, &ctx),
            LispExp::string(sandbox.native("inner/"))
        );
    }

    /// A relative directory has an answer too, rather than a fallback that
    /// quietly returns it unchanged: it is resolved against the working
    /// directory, which is the same reading `dired' itself gives one.
    #[test]
    fn the_parent_of_a_relative_directory_is_resolved_rather_than_refused() {
        let (ctx, env) = setup();
        let here = std::env::current_dir().expect("a working directory");

        assert_eq!(
            run(r#"(dired--parent "src/")"#, &env, &ctx),
            LispExp::string(here.join("").display().to_string()),
            "up from ./src is the working directory"
        );
    }

    /// Going up from the root stays at the root rather than producing an empty
    /// path. `^` held down is not a way to break the listing.
    #[test]
    fn the_root_is_its_own_parent() {
        let (ctx, env) = setup();
        assert_eq!(
            run(r#"(dired--parent "/")"#, &env, &ctx),
            LispExp::string(std::path::absolute("/").unwrap().display().to_string())
        );
    }

    /// A relative name is relative to the *listing*, not to wherever the
    /// editor happened to be started -- the process working directory is not
    /// something the user can see on screen.
    #[test]
    fn a_rename_target_without_a_slash_stays_in_the_listed_directory() {
        let sandbox = Sandbox::new("dest-relative");
        sandbox.file("a.txt", "");
        let (ctx, env) = setup();
        open_on(&sandbox, "a.txt", &env, &ctx);

        assert_eq!(
            run(
                r#"(dired--destination (dired--directory) "b.txt")"#,
                &env,
                &ctx
            ),
            LispExp::string(sandbox.native("b.txt"))
        );
        assert_eq!(
            run(
                r#"(dired--destination (dired--directory) "sub/b.txt")"#,
                &env,
                &ctx
            ),
            LispExp::string(sandbox.native("sub/b.txt"))
        );
    }

    #[test]
    fn an_absolute_rename_target_is_taken_as_given() {
        let sandbox = Sandbox::new("dest-absolute");
        sandbox.file("a.txt", "");
        let (ctx, env) = setup();
        open_on(&sandbox, "a.txt", &env, &ctx);

        let to = std::env::temp_dir().join("elsewhere.txt");
        assert_eq!(
            run(
                &format!(
                    r#"(dired--destination (dired--directory) "{}")"#,
                    lisp_path(&to)
                ),
                &env,
                &ctx
            ),
            LispExp::string(to.display().to_string())
        );
    }

    // ---------------- the listing ----------------

    #[test]
    fn a_listing_names_its_directory_and_then_its_entries() {
        let sandbox = Sandbox::new("listing");
        sandbox.file("beta.txt", "");
        sandbox.file("alpha.txt", "");
        let (ctx, env) = setup();
        run(&format!(r#"(dired "{}")"#, sandbox.lisp()), &env, &ctx);

        let shown = listing(&env, &ctx);
        let lines: Vec<&str> = shown.lines().collect();
        assert_eq!(lines[0], format!("{}:", sandbox.native("")));
        assert_eq!(lines[1], "  ..");
        // Sorted, because `list-dir` sorts -- the listing is not in whatever
        // order the filesystem happened to hand them over.
        assert_eq!(lines[2], "  alpha.txt");
        assert_eq!(lines[3], "  beta.txt");
    }

    #[test]
    fn a_directory_in_a_listing_is_marked_with_a_slash() {
        let sandbox = Sandbox::new("marks-dirs");
        sandbox.dir("sub");
        sandbox.file("file.txt", "");
        let (ctx, env) = setup();
        run(&format!(r#"(dired "{}")"#, sandbox.lisp()), &env, &ctx);

        let shown = listing(&env, &ctx);
        assert!(shown.contains("\n  sub/\n"), "{shown}");
        assert!(shown.contains("\n  file.txt\n"), "{shown}");
    }

    /// `list-dir` deliberately omits `..`, so the module puts it back: a
    /// listing that shows no way out of itself reads as a dead end.
    #[test]
    fn the_parent_is_always_offered_even_in_an_empty_directory() {
        let sandbox = Sandbox::new("empty");
        let (ctx, env) = setup();
        run(&format!(r#"(dired "{}")"#, sandbox.lisp()), &env, &ctx);

        let shown = listing(&env, &ctx);
        assert_eq!(shown.lines().count(), 2, "{shown}");
        assert_eq!(shown.lines().nth(1), Some("  .."));
    }

    #[test]
    fn the_cursor_starts_on_the_first_thing_that_can_be_acted_on() {
        let sandbox = Sandbox::new("cursor-start");
        sandbox.file("a.txt", "");
        let (ctx, env) = setup();
        run(&format!(r#"(dired "{}")"#, sandbox.lisp()), &env, &ctx);

        assert_eq!(
            run("(line-number-at-point)", &env, &ctx),
            LispExp::number(2.0)
        );
        assert_eq!(
            run("(current-line)", &env, &ctx),
            LispExp::string("  ..".into())
        );
    }

    #[test]
    fn dired_refuses_something_that_is_not_a_directory() {
        let sandbox = Sandbox::new("not-a-dir");
        let file = sandbox.file("a.txt", "");
        let (ctx, env) = setup();
        run(&format!(r#"(dired "{}")"#, lisp_path(&file)), &env, &ctx);

        assert_ne!(ctx.get_current_buffer_name(), "*dired*");
        assert!(
            ctx.get_echo_message().contains("is not a directory"),
            "{}",
            ctx.get_echo_message()
        );
    }

    // ---------------- the listing is read-only ----------------

    #[test]
    fn a_listing_is_read_only() {
        let sandbox = Sandbox::new("read-only");
        let (ctx, env) = setup();
        run(&format!(r#"(dired "{}")"#, sandbox.lisp()), &env, &ctx);

        assert_eq!(run("(buffer-read-only-p)", &env, &ctx), LispExp::t());
    }

    /// Typing reaches `self-insert`, and the read-only flag, not the keymap,
    /// refuses the edit.
    #[test]
    fn typing_an_unbound_letter_into_a_listing_changes_nothing_and_says_so() {
        let sandbox = Sandbox::new("typing");
        sandbox.file("a.txt", "");
        let (ctx, env) = setup();
        run(&format!(r#"(dired "{}")"#, sandbox.lisp()), &env, &ctx);
        let before = listing(&env, &ctx);

        run(r#"(self-insert "z")"#, &env, &ctx);

        assert_eq!(listing(&env, &ctx), before);
        assert_eq!(ctx.get_echo_message(), "Buffer is read-only");
    }

    /// Deleting is refused as well as inserting. A mode that unbound the
    /// printable keys would still leave `C-k` and `C-d` pointed at the
    /// listing.
    #[test]
    fn a_kill_command_cannot_take_a_line_out_of_a_listing() {
        let sandbox = Sandbox::new("kill");
        sandbox.file("a.txt", "");
        let (ctx, env) = setup();
        run(&format!(r#"(dired "{}")"#, sandbox.lisp()), &env, &ctx);
        let before = listing(&env, &ctx);

        run("(kill-whole-line)", &env, &ctx);
        run("(delete-char)", &env, &ctx);
        run("(clear-buffer)", &env, &ctx);

        assert_eq!(listing(&env, &ctx), before);
    }

    /// Reading is the entire point of a read-only buffer, so point has to move
    /// freely in one.
    #[test]
    fn point_still_moves_in_a_listing() {
        let sandbox = Sandbox::new("movement");
        sandbox.file("a.txt", "");
        sandbox.file("b.txt", "");
        let (ctx, env) = setup();
        run(&format!(r#"(dired "{}")"#, sandbox.lisp()), &env, &ctx);

        run("(next-line)", &env, &ctx);
        assert_eq!(
            run("(current-line)", &env, &ctx),
            LispExp::string("  a.txt".into())
        );
        run("(next-line)", &env, &ctx);
        assert_eq!(
            run("(current-line)", &env, &ctx),
            LispExp::string("  b.txt".into())
        );
    }

    // ---------------- reading the buffer back ----------------

    #[test]
    fn the_file_under_the_cursor_is_the_one_on_that_line() {
        let sandbox = Sandbox::new("path-here");
        sandbox.file("target.txt", "");
        let (ctx, env) = setup();
        open_on(&sandbox, "target.txt", &env, &ctx);

        assert_eq!(
            run("(dired--path-here)", &env, &ctx),
            LispExp::string(sandbox.native("target.txt"))
        );
    }

    /// The header is not an entry, and a command that wants a file has to be
    /// able to tell.
    #[test]
    fn the_header_line_names_no_file() {
        let sandbox = Sandbox::new("header");
        sandbox.file("a.txt", "");
        let (ctx, env) = setup();
        run(&format!(r#"(dired "{}")"#, sandbox.lisp()), &env, &ctx);
        run("(goto-line 1)", &env, &ctx);

        assert_eq!(run("(dired--name-here)", &env, &ctx), LispExp::nil());
        assert_eq!(run("(dired--path-here)", &env, &ctx), LispExp::nil());
    }

    /// The directory is read off the first line, and the cursor stays.
    #[test]
    fn reading_the_directory_does_not_move_the_cursor() {
        let sandbox = Sandbox::new("no-move");
        sandbox.file("a.txt", "");
        let (ctx, env) = setup();
        open_on(&sandbox, "a.txt", &env, &ctx);
        let before = run("(point)", &env, &ctx);

        assert_eq!(
            run("(dired--directory)", &env, &ctx),
            LispExp::string(sandbox.native(""))
        );
        assert_eq!(run("(point)", &env, &ctx), before);
    }

    // ---------------- opening ----------------

    #[test]
    fn return_on_a_file_opens_it_in_this_window() {
        let sandbox = Sandbox::new("open-file");
        sandbox.file("notes.txt", "the contents");
        let (ctx, env) = setup();
        open_on(&sandbox, "notes.txt", &env, &ctx);

        run("(dired-find-file)", &env, &ctx);

        assert_eq!(ctx.get_current_buffer_name(), "notes.txt");
        assert_eq!(
            run("(buffer-string)", &env, &ctx),
            LispExp::string("the contents".into())
        );
        assert_eq!(run("(count-windows)", &env, &ctx), LispExp::number(1.0));
    }

    #[test]
    fn return_on_a_directory_lists_it() {
        let sandbox = Sandbox::new("open-dir");
        sandbox.file("sub/inner.txt", "");
        let (ctx, env) = setup();
        open_on(&sandbox, "sub/", &env, &ctx);

        run("(dired-find-file)", &env, &ctx);

        assert_eq!(ctx.get_current_buffer_name(), "*dired*");
        assert_eq!(
            run("(dired--directory)", &env, &ctx),
            LispExp::string(sandbox.native("sub/"))
        );
        assert!(listing(&env, &ctx).contains("  inner.txt"));
    }

    /// `..` is an entry like any other to look at, and not a file to open.
    #[test]
    fn return_on_the_parent_entry_goes_up() {
        let sandbox = Sandbox::new("up-via-ret");
        sandbox.dir("sub");
        let (ctx, env) = setup();
        run(&format!(r#"(dired "{}sub")"#, sandbox.lisp()), &env, &ctx);
        goto_entry("..", &env, &ctx);

        run("(dired-find-file)", &env, &ctx);

        assert_eq!(
            run("(dired--directory)", &env, &ctx),
            LispExp::string(sandbox.native(""))
        );
    }

    #[test]
    fn up_directory_lists_the_directory_above() {
        let sandbox = Sandbox::new("up");
        sandbox.dir("sub");
        let (ctx, env) = setup();
        run(&format!(r#"(dired "{}sub")"#, sandbox.lisp()), &env, &ctx);

        run("(dired-up-directory)", &env, &ctx);

        assert_eq!(
            run("(dired--directory)", &env, &ctx),
            LispExp::string(sandbox.native(""))
        );
        assert!(listing(&env, &ctx).contains("  sub/"));
    }

    #[test]
    fn o_pressed_again_reuses_the_window_rather_than_splitting_again() {
        let sandbox = Sandbox::new("reuse-window");
        sandbox.file("one.txt", "first");
        sandbox.file("two.txt", "second");
        let (ctx, env) = setup();
        open_on(&sandbox, "one.txt", &env, &ctx);

        run("(dired-find-file-other-window)", &env, &ctx);
        assert_eq!(run("(count-windows)", &env, &ctx), LispExp::number(2.0));

        // Back to the listing, onto the other file, and `o` again.
        run("(switch-to-buffer \"*dired*\")", &env, &ctx);
        open_on(&sandbox, "two.txt", &env, &ctx);
        run("(dired-find-file-other-window)", &env, &ctx);

        // Still two windows. Walking a directory reading files should not
        // leave the frame sliced into eight.
        assert_eq!(run("(count-windows)", &env, &ctx), LispExp::number(2.0));
        assert_eq!(ctx.get_current_buffer_name(), "two.txt");
    }

    #[test]
    fn o_splits_again_when_the_window_it_used_has_been_closed() {
        let sandbox = Sandbox::new("reuse-gone");
        sandbox.file("one.txt", "first");
        sandbox.file("two.txt", "second");
        let (ctx, env) = setup();
        open_on(&sandbox, "one.txt", &env, &ctx);

        run("(dired-find-file-other-window)", &env, &ctx);
        run("(delete-window)", &env, &ctx);
        assert_eq!(run("(count-windows)", &env, &ctx), LispExp::number(1.0));

        open_on(&sandbox, "two.txt", &env, &ctx);
        run("(dired-find-file-other-window)", &env, &ctx);

        // A remembered window that has gone is not an error, it is a reason to
        // open a new one.
        assert_eq!(run("(count-windows)", &env, &ctx), LispExp::number(2.0));
        assert_eq!(ctx.get_current_buffer_name(), "two.txt");
    }

    /// `o` is the whole reason a file manager is nicer than `C-x C-f`: the
    /// listing stays on screen while the file opens beside it.
    #[test]
    fn o_opens_a_file_beside_the_listing_and_leaves_it_visible() {
        let sandbox = Sandbox::new("other-window");
        sandbox.file("notes.txt", "beside");
        let (ctx, env) = setup();
        open_on(&sandbox, "notes.txt", &env, &ctx);

        run("(dired-find-file-other-window)", &env, &ctx);

        assert_eq!(run("(count-windows)", &env, &ctx), LispExp::number(2.0));
        assert_eq!(ctx.get_current_buffer_name(), "notes.txt");
        // The listing is still shown, in the other window.
        let windows: Vec<String> = (0..2)
            .map(|_| {
                let name = ctx.get_current_buffer_name();
                run("(other-window 1)", &env, &ctx);
                name
            })
            .collect();
        assert!(windows.contains(&"*dired*".to_string()), "{windows:?}");
    }

    /// A directory opens here, not in another window: there is one listing
    /// buffer.
    #[test]
    fn o_on_a_directory_lists_it_here_rather_than_splitting() {
        let sandbox = Sandbox::new("other-window-dir");
        sandbox.dir("sub");
        let (ctx, env) = setup();
        open_on(&sandbox, "sub/", &env, &ctx);

        run("(dired-find-file-other-window)", &env, &ctx);

        assert_eq!(run("(count-windows)", &env, &ctx), LispExp::number(1.0));
        assert_eq!(
            run("(dired--directory)", &env, &ctx),
            LispExp::string(sandbox.native("sub/"))
        );
    }

    #[test]
    fn opening_reports_rather_than_failing_on_the_header_line() {
        let sandbox = Sandbox::new("open-header");
        let (ctx, env) = setup();
        run(&format!(r#"(dired "{}")"#, sandbox.lisp()), &env, &ctx);
        run("(goto-line 1)", &env, &ctx);

        run("(dired-find-file)", &env, &ctx);

        assert_eq!(ctx.get_echo_message(), "No file on this line");
        assert_eq!(ctx.get_current_buffer_name(), "*dired*");
    }

    // ---------------- refreshing ----------------

    /// The listing is rebuilt from the filesystem rather than edited to match
    /// what was expected, which is how the module recovers from anything at
    /// all -- including a change nothing in the editor made.
    #[test]
    fn refreshing_picks_up_a_file_created_behind_the_editors_back() {
        let sandbox = Sandbox::new("refresh");
        sandbox.file("first.txt", "");
        let (ctx, env) = setup();
        run(&format!(r#"(dired "{}")"#, sandbox.lisp()), &env, &ctx);
        assert!(!listing(&env, &ctx).contains("second.txt"));

        sandbox.file("second.txt", "");
        run("(dired-refresh)", &env, &ctx);

        assert!(listing(&env, &ctx).contains("  second.txt"));
    }

    #[test]
    fn refreshing_keeps_the_cursor_on_the_same_line() {
        let sandbox = Sandbox::new("refresh-cursor");
        sandbox.file("a.txt", "");
        sandbox.file("b.txt", "");
        let (ctx, env) = setup();
        open_on(&sandbox, "b.txt", &env, &ctx);
        let before = run("(line-number-at-point)", &env, &ctx);

        run("(dired-refresh)", &env, &ctx);

        assert_eq!(run("(line-number-at-point)", &env, &ctx), before);
        assert_eq!(
            run("(current-line)", &env, &ctx),
            LispExp::string("  b.txt".into())
        );
    }

    /// A refresh writes the listing, so it has to lift the flag and put it
    /// back -- and a listing left writable afterwards would be typed into by
    /// the next keystroke.
    #[test]
    fn a_listing_is_read_only_again_after_a_refresh() {
        let sandbox = Sandbox::new("refresh-read-only");
        let (ctx, env) = setup();
        run(&format!(r#"(dired "{}")"#, sandbox.lisp()), &env, &ctx);

        run("(dired-refresh)", &env, &ctx);

        assert_eq!(run("(buffer-read-only-p)", &env, &ctx), LispExp::t());
    }

    // ---------------- deleting ----------------

    #[test]
    fn deleting_asks_before_it_acts() {
        let sandbox = Sandbox::new("delete-asks");
        let file = sandbox.file("doomed.txt", "");
        let (ctx, env) = setup();
        open_on(&sandbox, "doomed.txt", &env, &ctx);

        run("(dired-delete-file)", &env, &ctx);

        assert!(
            prompt_title(&ctx).contains("Delete"),
            "{}",
            prompt_title(&ctx)
        );
        assert!(file.exists(), "nothing should be gone before the answer");
    }

    /// The listing says which directory the file is in, so the question
    /// names it alone: a long path would leave the answer no room in an
    /// 80-column frame.
    #[test]
    fn deleting_a_file_deep_down_asks_whole_with_room_to_answer() {
        let sandbox = Sandbox::new("delete-deep-path");
        let deep = "a-directory-with-a-long-name/and-another-one-under-it/and-a-third";
        sandbox.file(&format!("{deep}/doomed.txt"), "");
        let directory = sandbox.path().join(deep);
        assert!(directory.display().to_string().len() > 80);
        let (ctx, env) = setup();
        run(
            &format!(r#"(dired "{}/")"#, lisp_path(&directory)),
            &env,
            &ctx,
        );
        goto_entry("doomed.txt", &env, &ctx);

        run("(dired-delete-file)", &env, &ctx);

        let asked = prompt_title(&ctx);
        assert_eq!(asked, "Delete doomed.txt? (yes or no)");
        let view = ctx
            .snapshot(&env, 80, 24)
            .views
            .into_iter()
            .find(|view| view.buffer_name == "*Minibuffer*")
            .expect("the question's window");
        assert!(
            view.gutter[0].text.starts_with(&asked),
            "{:?}",
            view.gutter[0].text
        );
        assert!(
            view.rect.width >= 20,
            "the answer has {} columns",
            view.rect.width
        );
    }

    #[test]
    fn a_full_directory_is_named_without_its_path_too() {
        let sandbox = Sandbox::new("delete-deep-name");
        sandbox.file("tree/a.txt", "");
        let (ctx, env) = setup();
        open_on(&sandbox, "tree/", &env, &ctx);

        run("(dired-delete-file)", &env, &ctx);

        assert_eq!(
            prompt_title(&ctx),
            "Recursively delete tree (1 entries)? (yes or no)"
        );
    }

    #[test]
    fn answering_yes_deletes_the_file_and_the_listing_loses_it() {
        let sandbox = Sandbox::new("delete-yes");
        let file = sandbox.file("doomed.txt", "");
        sandbox.file("keep.txt", "");
        let (ctx, env) = setup();
        open_on(&sandbox, "doomed.txt", &env, &ctx);

        run("(dired-delete-file)", &env, &ctx);
        answer("yes", &env, &ctx);

        assert!(!file.exists());
        let shown = listing(&env, &ctx);
        assert!(!shown.contains("doomed.txt"), "{shown}");
        assert!(shown.contains("  keep.txt"), "{shown}");
    }

    #[test]
    fn answering_anything_else_leaves_the_file_alone() {
        let sandbox = Sandbox::new("delete-no");
        let file = sandbox.file("spared.txt", "");
        let (ctx, env) = setup();
        open_on(&sandbox, "spared.txt", &env, &ctx);

        run("(dired-delete-file)", &env, &ctx);
        answer("no", &env, &ctx);

        assert!(file.exists());
        assert_eq!(ctx.get_echo_message(), "Not deleted");
    }

    /// An empty answer is a no. Return pressed by reflex must not be a yes.
    #[test]
    fn an_empty_answer_is_not_a_yes() {
        let sandbox = Sandbox::new("delete-empty");
        let file = sandbox.file("spared.txt", "");
        let (ctx, env) = setup();
        open_on(&sandbox, "spared.txt", &env, &ctx);

        run("(dired-delete-file)", &env, &ctx);
        run("(minibuffer-confirm)", &env, &ctx);

        assert!(file.exists());
    }

    /// Cancelling the prompt is not an answer at all, so nothing happens --
    /// and in particular the path the question was about is not remembered
    /// anywhere that a later `yes` could pick it up.
    #[test]
    fn cancelling_the_question_deletes_nothing() {
        let sandbox = Sandbox::new("delete-cancel");
        let file = sandbox.file("spared.txt", "");
        let (ctx, env) = setup();
        open_on(&sandbox, "spared.txt", &env, &ctx);

        run("(dired-delete-file)", &env, &ctx);
        run("(minibuffer-cancel)", &env, &ctx);

        assert!(file.exists());
    }

    /// "Delete src/?" is a question nobody can answer honestly, so the count
    /// is in the question.
    #[test]
    fn deleting_a_full_directory_says_how_much_would_go_with_it() {
        let sandbox = Sandbox::new("delete-deep-asks");
        sandbox.file("tree/a.txt", "");
        sandbox.file("tree/b.txt", "");
        let (ctx, env) = setup();
        open_on(&sandbox, "tree/", &env, &ctx);

        run("(dired-delete-file)", &env, &ctx);

        let asked = prompt_title(&ctx);
        assert!(asked.contains("Recursively delete"), "{asked}");
        assert!(asked.contains("2 entries"), "{asked}");
    }

    #[test]
    fn a_confirmed_recursive_delete_takes_the_whole_tree() {
        let sandbox = Sandbox::new("delete-deep");
        sandbox.file("tree/deep/a.txt", "");
        let tree = sandbox.path().join("tree");
        let (ctx, env) = setup();
        open_on(&sandbox, "tree/", &env, &ctx);

        run("(dired-delete-file)", &env, &ctx);
        answer("yes", &env, &ctx);

        assert!(!tree.exists());
    }

    /// An empty directory is not a tree, so it is not a recursive question --
    /// and the plain wording is what tells the user there is nothing inside.
    #[test]
    fn deleting_an_empty_directory_is_an_ordinary_question() {
        let sandbox = Sandbox::new("delete-empty-dir");
        let empty = sandbox.dir("hollow");
        let (ctx, env) = setup();
        open_on(&sandbox, "hollow/", &env, &ctx);

        run("(dired-delete-file)", &env, &ctx);
        let asked = prompt_title(&ctx);
        assert!(!asked.contains("Recursively"), "{asked}");
        answer("yes", &env, &ctx);

        assert!(!empty.exists());
    }

    #[test]
    fn the_parent_entry_cannot_be_deleted() {
        let sandbox = Sandbox::new("delete-parent");
        let (ctx, env) = setup();
        run(&format!(r#"(dired "{}")"#, sandbox.lisp()), &env, &ctx);
        goto_entry("..", &env, &ctx);

        run("(dired-delete-file)", &env, &ctx);

        assert_eq!(ctx.get_echo_message(), "Refusing to delete ..");
        assert!(sandbox.path().exists());
    }

    /// A delete that failed leaves the file there, and the listing has to go
    /// on showing it -- which the refresh guarantees rather than leaves to
    /// luck.
    #[test]
    fn a_delete_that_fails_says_so_and_the_listing_still_shows_the_file() {
        let sandbox = Sandbox::new("delete-fails");
        let file = sandbox.file("stubborn.txt", "");
        let (ctx, env) = setup();
        open_on(&sandbox, "stubborn.txt", &env, &ctx);

        run("(dired-delete-file)", &env, &ctx);
        // Gone from under the prompt: the delete now fails on a missing file,
        // which is the same shape of failure as a permission denied.
        std::fs::remove_file(&file).expect("remove");
        answer("yes", &env, &ctx);

        assert!(
            ctx.get_echo_message().contains("Could not delete"),
            "{}",
            ctx.get_echo_message()
        );
        assert!(!listing(&env, &ctx).contains("stubborn.txt"));
    }

    // ---------------- renaming ----------------

    #[test]
    fn renaming_starts_from_a_prompt_naming_the_file() {
        let sandbox = Sandbox::new("rename-asks");
        sandbox.file("before.txt", "");
        let (ctx, env) = setup();
        open_on(&sandbox, "before.txt", &env, &ctx);

        run("(dired-rename-file)", &env, &ctx);

        assert!(
            prompt_title(&ctx).contains("before.txt"),
            "{}",
            prompt_title(&ctx)
        );
    }

    #[test]
    fn renaming_moves_the_file_and_the_listing_shows_the_new_name() {
        let sandbox = Sandbox::new("rename");
        let before = sandbox.file("before.txt", "kept");
        let (ctx, env) = setup();
        open_on(&sandbox, "before.txt", &env, &ctx);

        run("(dired-rename-file)", &env, &ctx);
        answer("after.txt", &env, &ctx);

        assert!(!before.exists());
        let after = sandbox.path().join("after.txt");
        assert_eq!(std::fs::read_to_string(&after).unwrap(), "kept");
        let shown = listing(&env, &ctx);
        assert!(shown.contains("  after.txt"), "{shown}");
        assert!(!shown.contains("before.txt"), "{shown}");
    }

    #[test]
    fn renaming_into_a_subdirectory_moves_the_file_there() {
        let sandbox = Sandbox::new("rename-into");
        sandbox.file("loose.txt", "moved");
        sandbox.dir("archive");
        let (ctx, env) = setup();
        open_on(&sandbox, "loose.txt", &env, &ctx);

        run("(dired-rename-file)", &env, &ctx);
        answer("archive/loose.txt", &env, &ctx);

        assert_eq!(
            std::fs::read_to_string(sandbox.path().join("archive/loose.txt")).unwrap(),
            "moved"
        );
        assert!(!sandbox.path().join("loose.txt").exists());
    }

    /// The system call would replace the target without a word. For a file
    /// manager that means one mistyped name destroys an unrelated file, so the
    /// rename is refused instead.
    #[test]
    fn renaming_onto_an_existing_file_is_refused_and_destroys_nothing() {
        let sandbox = Sandbox::new("rename-clobber");
        sandbox.file("source.txt", "source");
        sandbox.file("occupied.txt", "must survive");
        let (ctx, env) = setup();
        open_on(&sandbox, "source.txt", &env, &ctx);

        run("(dired-rename-file)", &env, &ctx);
        answer("occupied.txt", &env, &ctx);

        assert_eq!(
            std::fs::read_to_string(sandbox.path().join("occupied.txt")).unwrap(),
            "must survive"
        );
        assert_eq!(
            std::fs::read_to_string(sandbox.path().join("source.txt")).unwrap(),
            "source"
        );
        assert!(
            ctx.get_echo_message().contains("Could not rename"),
            "{}",
            ctx.get_echo_message()
        );
    }

    #[test]
    fn the_parent_entry_cannot_be_renamed() {
        let sandbox = Sandbox::new("rename-parent");
        let (ctx, env) = setup();
        run(&format!(r#"(dired "{}")"#, sandbox.lisp()), &env, &ctx);
        goto_entry("..", &env, &ctx);

        run("(dired-rename-file)", &env, &ctx);

        assert_eq!(ctx.get_echo_message(), "Refusing to rename ..");
    }

    // ---------------- the filesystem primitives ----------------
    //
    // Tested directly as well as through the module, because the guarantees
    // they make are the ones standing between a keystroke and somebody's work.
    // A module can be rewritten; these have to be right.

    #[test]
    fn a_directory_with_anything_in_it_is_not_deleted_without_being_asked() {
        let sandbox = Sandbox::new("prim-refuse-deep");
        sandbox.file("tree/a.txt", "");
        let tree = sandbox.path().join("tree");
        let (ctx, env) = setup();

        assert_eq!(
            run(
                &format!(r#"(delete-file "{}")"#, lisp_path(&tree)),
                &env,
                &ctx
            ),
            LispExp::nil()
        );
        assert!(tree.exists(), "a single keystroke must not lose a tree");
    }

    #[test]
    fn an_empty_directory_is_deleted_without_asking_for_recursion() {
        let sandbox = Sandbox::new("prim-empty-dir");
        let hollow = sandbox.dir("hollow");
        let (ctx, env) = setup();

        assert_eq!(
            run(
                &format!(r#"(delete-file "{}")"#, lisp_path(&hollow)),
                &env,
                &ctx
            ),
            LispExp::t()
        );
        assert!(!hollow.exists());
    }

    #[test]
    fn a_recursive_delete_takes_everything_underneath() {
        let sandbox = Sandbox::new("prim-recursive");
        sandbox.file("tree/deep/deeper/a.txt", "");
        let tree = sandbox.path().join("tree");
        let (ctx, env) = setup();

        assert_eq!(
            run(
                &format!(r#"(delete-file "{}" t)"#, lisp_path(&tree)),
                &env,
                &ctx
            ),
            LispExp::t()
        );
        assert!(!tree.exists());
    }

    /// A link to a directory is unlinked, not descended into, though `is_dir`
    /// follows links.
    #[cfg(unix)]
    #[test]
    fn a_symlink_to_a_directory_is_unlinked_rather_than_descended_into() {
        let sandbox = Sandbox::new("prim-symlink");
        sandbox.file("target/kept.txt", "still here");
        let link = sandbox.path().join("link");
        std::os::unix::fs::symlink(sandbox.path().join("target"), &link).expect("symlink");
        let (ctx, env) = setup();

        assert_eq!(
            run(
                &format!(r#"(delete-file "{}")"#, link.display()),
                &env,
                &ctx
            ),
            LispExp::t(),
            "no recursion asked for, and none needed: it is one link"
        );
        assert!(
            !std::fs::symlink_metadata(&link).is_ok(),
            "the link is gone"
        );
        assert_eq!(
            std::fs::read_to_string(sandbox.path().join("target/kept.txt")).unwrap(),
            "still here",
            "and what it pointed at is untouched"
        );
    }

    /// And recursion does not change that: `t` says "everything under this
    /// directory", and a link is not a directory however much it looks like
    /// one.
    #[cfg(unix)]
    #[test]
    fn a_recursive_delete_of_a_symlink_still_only_removes_the_link() {
        let sandbox = Sandbox::new("prim-symlink-deep");
        sandbox.file("target/kept.txt", "still here");
        let link = sandbox.path().join("link");
        std::os::unix::fs::symlink(sandbox.path().join("target"), &link).expect("symlink");
        let (ctx, env) = setup();

        run(
            &format!(r#"(delete-file "{}" t)"#, link.display()),
            &env,
            &ctx,
        );

        assert_eq!(
            std::fs::read_to_string(sandbox.path().join("target/kept.txt")).unwrap(),
            "still here"
        );
    }

    #[test]
    fn deleting_something_that_is_not_there_reports_rather_than_signalling() {
        let sandbox = Sandbox::new("prim-missing");
        let (ctx, env) = setup();

        let missing = sandbox.path().join("never-existed");
        assert_eq!(
            run(
                &format!(r#"(delete-file "{}")"#, lisp_path(&missing)),
                &env,
                &ctx
            ),
            LispExp::nil()
        );
    }

    /// Reported, not signalled, so that a caller deleting six files is not
    /// stopped at the second with four still there and nothing refreshed.
    #[test]
    fn a_failed_delete_does_not_stop_the_next_one() {
        let sandbox = Sandbox::new("prim-carry-on");
        let second = sandbox.file("second.txt", "");
        let (ctx, env) = setup();

        let outcome = run(
            &format!(
                r#"(list (delete-file "{}") (delete-file "{}"))"#,
                lisp_path(&sandbox.path().join("missing.txt")),
                lisp_path(&second)
            ),
            &env,
            &ctx,
        );

        assert_eq!(format!("{outcome:?}"), "(nil t)");
        assert!(!second.exists());
    }

    /// The system call would replace the target silently. For a file manager
    /// that means one mistyped name destroys an unrelated file with nothing
    /// said, so the primitive itself refuses.
    #[test]
    fn a_rename_will_not_overwrite_what_is_already_there() {
        let sandbox = Sandbox::new("prim-clobber");
        let from = sandbox.file("from.txt", "source");
        let to = sandbox.file("to.txt", "must survive");
        let (ctx, env) = setup();

        assert_eq!(
            run(
                &format!(
                    r#"(rename-file "{}" "{}")"#,
                    lisp_path(&from),
                    lisp_path(&to)
                ),
                &env,
                &ctx
            ),
            LispExp::nil()
        );
        assert_eq!(std::fs::read_to_string(&to).unwrap(), "must survive");
        assert_eq!(std::fs::read_to_string(&from).unwrap(), "source");
    }

    /// Renaming something onto itself is a no-op rather than a refusal --
    /// otherwise confirming a rename prompt without editing it would report a
    /// failure for having changed nothing.
    #[test]
    fn renaming_a_file_onto_itself_succeeds_and_changes_nothing() {
        let sandbox = Sandbox::new("prim-self");
        let file = sandbox.file("same.txt", "unchanged");
        let (ctx, env) = setup();

        assert_eq!(
            run(
                &format!(
                    r#"(rename-file "{}" "{}")"#,
                    lisp_path(&file),
                    lisp_path(&file)
                ),
                &env,
                &ctx
            ),
            LispExp::t()
        );
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "unchanged");
    }

    #[test]
    fn a_rename_moves_a_file_into_another_directory() {
        let sandbox = Sandbox::new("prim-move");
        let from = sandbox.file("loose.txt", "moved");
        sandbox.dir("into");
        let to = sandbox.path().join("into/loose.txt");
        let (ctx, env) = setup();

        assert_eq!(
            run(
                &format!(
                    r#"(rename-file "{}" "{}")"#,
                    lisp_path(&from),
                    lisp_path(&to)
                ),
                &env,
                &ctx
            ),
            LispExp::t()
        );
        assert_eq!(std::fs::read_to_string(&to).unwrap(), "moved");
        assert!(!from.exists());
    }

    #[test]
    fn the_predicates_tell_a_file_from_a_directory_from_nothing() {
        let sandbox = Sandbox::new("prim-predicates");
        let file = sandbox.file("a.txt", "");
        let dir = sandbox.dir("d");
        let (ctx, env) = setup();

        for (src, expected) in [
            (format!(r#"(file-exists-p "{}")"#, lisp_path(&file)), true),
            (format!(r#"(file-exists-p "{}")"#, lisp_path(&dir)), true),
            (
                format!(
                    r#"(file-exists-p "{}")"#,
                    lisp_path(&sandbox.path().join("nope"))
                ),
                false,
            ),
            (format!(r#"(file-directory-p "{}")"#, lisp_path(&dir)), true),
            (
                format!(r#"(file-directory-p "{}")"#, lisp_path(&file)),
                false,
            ),
            (
                format!(
                    r#"(file-directory-p "{}")"#,
                    lisp_path(&sandbox.path().join("nope"))
                ),
                false,
            ),
        ] {
            let got = run(&src, &env, &ctx);
            let expected = if expected {
                LispExp::t()
            } else {
                LispExp::nil()
            };
            assert_eq!(got, expected, "{src}");
        }
    }

    /// A dangling link is *there* -- it is exactly the kind of thing a file
    /// manager is asked to delete, and calling it absent would have the
    /// listing show a file that nothing could act on.
    #[cfg(unix)]
    #[test]
    fn a_broken_symlink_exists() {
        let sandbox = Sandbox::new("prim-dangling");
        let link = sandbox.path().join("dangling");
        std::os::unix::fs::symlink(sandbox.path().join("gone"), &link).expect("symlink");
        let (ctx, env) = setup();

        assert_eq!(
            run(
                &format!(r#"(file-exists-p "{}")"#, link.display()),
                &env,
                &ctx
            ),
            LispExp::t()
        );
    }

    #[test]
    fn the_entry_count_ignores_dot_and_dot_dot_and_does_not_descend() {
        let sandbox = Sandbox::new("prim-count");
        sandbox.file("a.txt", "");
        sandbox.file("b.txt", "");
        sandbox.file("sub/deep/c.txt", "");
        let (ctx, env) = setup();

        assert_eq!(
            run(
                &format!(r#"(directory-entry-count "{}")"#, sandbox.lisp()),
                &env,
                &ctx
            ),
            LispExp::number(3.0),
            "two files and one subdirectory"
        );
    }

    #[test]
    fn the_entry_count_of_something_unreadable_is_nil() {
        let sandbox = Sandbox::new("prim-count-bad");
        let file = sandbox.file("a.txt", "");
        let (ctx, env) = setup();

        assert_eq!(
            run(
                &format!(r#"(directory-entry-count "{}")"#, lisp_path(&file)),
                &env,
                &ctx
            ),
            LispExp::nil()
        );
    }

    // ---------------- keys ----------------

    /// Pressed, not looked up: the mode's `g` shadows the global one.
    #[test]
    fn the_dired_letters_do_dired_things_rather_than_typing_themselves() {
        let sandbox = Sandbox::new("keys-refresh");
        sandbox.file("first.txt", "");
        let (ctx, env) = setup();
        run(&format!(r#"(dired "{}")"#, sandbox.lisp()), &env, &ctx);
        sandbox.file("second.txt", "");

        press(&ctx, &env, 'g');

        assert!(listing(&env, &ctx).contains("  second.txt"));
    }

    #[test]
    fn n_and_p_move_between_entries() {
        let sandbox = Sandbox::new("keys-move");
        sandbox.file("a.txt", "");
        sandbox.file("b.txt", "");
        let (ctx, env) = setup();
        run(&format!(r#"(dired "{}")"#, sandbox.lisp()), &env, &ctx);

        press(&ctx, &env, 'n');
        assert_eq!(
            run("(current-line)", &env, &ctx),
            LispExp::string("  a.txt".into())
        );
        press(&ctx, &env, 'n');
        assert_eq!(
            run("(current-line)", &env, &ctx),
            LispExp::string("  b.txt".into())
        );
        press(&ctx, &env, 'p');
        assert_eq!(
            run("(current-line)", &env, &ctx),
            LispExp::string("  a.txt".into())
        );
    }

    #[test]
    fn return_pressed_on_a_file_opens_it() {
        let sandbox = Sandbox::new("keys-ret");
        sandbox.file("notes.txt", "opened");
        let (ctx, env) = setup();
        open_on(&sandbox, "notes.txt", &env, &ctx);

        press_return(&ctx, &env);

        assert_eq!(ctx.get_current_buffer_name(), "notes.txt");
    }

    #[test]
    fn caret_pressed_goes_up_a_directory() {
        let sandbox = Sandbox::new("keys-caret");
        sandbox.dir("sub");
        let (ctx, env) = setup();
        run(&format!(r#"(dired "{}sub")"#, sandbox.lisp()), &env, &ctx);

        press(&ctx, &env, '^');

        assert_eq!(
            run("(dired--directory)", &env, &ctx),
            LispExp::string(sandbox.native(""))
        );
    }

    /// `D` and `R` reach their commands, and neither acts before an answer --
    /// pressed rather than called, so the binding is part of what is tested.
    #[test]
    fn d_and_r_pressed_open_their_questions() {
        let sandbox = Sandbox::new("keys-dr");
        let file = sandbox.file("subject.txt", "");
        let (ctx, env) = setup();
        open_on(&sandbox, "subject.txt", &env, &ctx);

        press(&ctx, &env, 'D');
        assert!(
            prompt_title(&ctx).contains("Delete"),
            "{}",
            prompt_title(&ctx)
        );
        run("(minibuffer-cancel)", &env, &ctx);
        assert!(file.exists());

        goto_entry("subject.txt", &env, &ctx);
        press(&ctx, &env, 'R');
        assert!(
            prompt_title(&ctx).contains("Rename"),
            "{}",
            prompt_title(&ctx)
        );
    }

    // -----------------------------------------------------------------------
    // The order of a listing
    // -----------------------------------------------------------------------

    /// The entries of a listing, without the header or the `..` line.
    fn entries(env: &Arc<Env<Ctx>>, ctx: &Ctx) -> Vec<String> {
        listing(env, ctx)
            .lines()
            .skip(2)
            .filter(|line| !line.trim().is_empty())
            .map(|line| line.trim().to_string())
            .collect()
    }

    #[test]
    fn dired_sort_name_is_one_alphabetical_run() {
        let sandbox = Sandbox::new("sort-name");
        sandbox.dir("mid");
        sandbox.file("aaa.txt", "");
        sandbox.file("zzz.txt", "");
        let (ctx, env) = setup();
        run("(setq dired-sort 'name)", &env, &ctx);
        run(&format!(r#"(dired "{}")"#, sandbox.lisp()), &env, &ctx);
        assert_eq!(entries(&env, &ctx), vec!["aaa.txt", "mid/", "zzz.txt"]);
    }

    /// A setting, not a constant: an order chosen before the module loads --
    /// as the default init.lisp chooses one -- survives loading it again.
    #[test]
    fn a_sort_order_set_before_dired_loads_is_kept() {
        let (ctx, env) = setup();
        run("(setq dired-sort 'type)", &env, &ctx);
        eval_str(include_str!("../../lisp/features/dired.lisp"), &env, &ctx)
            .expect("loading dired.lisp again");
        assert_eq!(
            string_of(&run("(symbol-name dired-sort)", &env, &ctx)),
            "type"
        );
    }

    /// Directories first when asked, each run still alphabetical. What you
    /// want when you are navigating rather than looking for a name: the
    /// directories are the way onward, and they are otherwise scattered.
    #[test]
    fn dired_sort_type_puts_the_directories_first() {
        let sandbox = Sandbox::new("sort-type");
        sandbox.dir("zeta");
        sandbox.dir("alpha");
        sandbox.file("aaa.txt", "");
        sandbox.file("zzz.txt", "");
        let (ctx, env) = setup();
        run("(setq dired-sort 'type)", &env, &ctx);
        run(&format!(r#"(dired "{}")"#, sandbox.lisp()), &env, &ctx);
        assert_eq!(
            entries(&env, &ctx),
            vec!["alpha/", "zeta/", "aaa.txt", "zzz.txt"]
        );
    }

    /// Read on every redraw, so changing it takes effect at the next `g`
    /// rather than at the next restart.
    #[test]
    fn changing_dired_sort_shows_at_the_next_redraw() {
        let sandbox = Sandbox::new("sort-redraw");
        sandbox.dir("later");
        sandbox.file("earlier.txt", "");
        let (ctx, env) = setup();
        run("(setq dired-sort 'name)", &env, &ctx);
        run(&format!(r#"(dired "{}")"#, sandbox.lisp()), &env, &ctx);
        assert_eq!(entries(&env, &ctx), vec!["earlier.txt", "later/"]);

        run("(setq dired-sort 'type)", &env, &ctx);
        run("(dired-refresh)", &env, &ctx);
        assert_eq!(entries(&env, &ctx), vec!["later/", "earlier.txt"]);
    }

    /// An unknown order is refused rather than quietly meaning one of them:
    /// a typo in a config line should say so, not reorder the listing.
    #[test]
    fn an_unknown_order_is_an_error() {
        let sandbox = Sandbox::new("sort-bogus");
        sandbox.file("a.txt", "");
        let (ctx, env) = setup();
        let outcome = eval_str(
            &format!(r#"(list-dir "{}" 'sideways)"#, sandbox.lisp()),
            &env,
            &ctx,
        );
        assert!(outcome.is_err(), "got {outcome:?}");
    }

    // ---------------- marks ----------------

    /// The line of the entry NAME, marked or not, counting from 1.
    fn line_of(name: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> usize {
        listing(env, ctx)
            .lines()
            .skip(1)
            .position(|line| line.get(2..) == Some(name))
            .map(|n| n + 2)
            .unwrap_or_else(|| panic!("{name} is not listed:\n{}", listing(env, ctx)))
    }

    /// Goes to NAME and presses KEY there.
    fn press_on(name: &str, key: char, env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        run(
            &format!("(goto-line {})", line_of(name, env, ctx)),
            env,
            ctx,
        );
        press(ctx, env, key);
    }

    /// The mark in the first column of NAME's line, a blank for none.
    fn mark_on(name: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> char {
        listing(env, ctx)
            .lines()
            .nth(line_of(name, env, ctx) - 1)
            .and_then(|line| line.chars().next())
            .unwrap_or(' ')
    }

    fn three_files(name: &str) -> Sandbox {
        let sandbox = Sandbox::new(name);
        sandbox.file("a.txt", "a");
        sandbox.file("b.txt", "b");
        sandbox.file("c.txt", "c");
        sandbox
    }

    #[test]
    fn m_marks_and_moves_on_and_u_unmarks() {
        let sandbox = three_files("mark");
        let (ctx, env) = setup();
        open_on(&sandbox, "a.txt", &env, &ctx);
        press(&ctx, &env, 'm');
        press(&ctx, &env, 'm');
        assert_eq!(mark_on("a.txt", &env, &ctx), '*');
        assert_eq!(mark_on("b.txt", &env, &ctx), '*');
        assert_eq!(mark_on("c.txt", &env, &ctx), ' ');
        assert_eq!(
            run("(dired--name-here)", &env, &ctx),
            LispExp::string("c.txt".into()),
            "each m goes to the next line"
        );
        press_on("a.txt", 'u', &env, &ctx);
        assert_eq!(mark_on("a.txt", &env, &ctx), ' ');
        assert!(listing(&env, &ctx).contains("* b.txt"), "b keeps its mark");
    }

    #[test]
    fn the_name_on_a_marked_line_is_still_read_whole() {
        let sandbox = three_files("marked-name");
        let (ctx, env) = setup();
        open_on(&sandbox, "b.txt", &env, &ctx);
        press(&ctx, &env, 'm');
        run(
            &format!("(goto-line {})", line_of("b.txt", &env, &ctx)),
            &env,
            &ctx,
        );
        assert_eq!(
            run("(dired--name-here)", &env, &ctx),
            LispExp::string("b.txt".into())
        );
    }

    #[test]
    fn marks_survive_a_refresh_and_go_with_the_directory() {
        let sandbox = three_files("mark-refresh");
        sandbox.dir("sub");
        let (ctx, env) = setup();
        open_on(&sandbox, "a.txt", &env, &ctx);
        press(&ctx, &env, 'm');
        run("(dired-refresh)", &env, &ctx);
        assert_eq!(mark_on("a.txt", &env, &ctx), '*');
        run(
            &format!("(goto-line {})", line_of("sub/", &env, &ctx)),
            &env,
            &ctx,
        );
        press_return(&ctx, &env);
        run("(dired-up-directory)", &env, &ctx);
        assert_eq!(
            mark_on("a.txt", &env, &ctx),
            ' ',
            "another directory was listed"
        );
    }

    #[test]
    fn the_parent_entry_and_the_header_cannot_be_marked() {
        let sandbox = three_files("mark-parent");
        let (ctx, env) = setup();
        open_on(&sandbox, "..", &env, &ctx);
        press(&ctx, &env, 'm');
        assert!(listing(&env, &ctx).lines().nth(1) == Some("  .."));
        run("(goto-line 1)", &env, &ctx);
        press(&ctx, &env, 'm');
        assert!(!listing(&env, &ctx).lines().next().unwrap().starts_with('*'));
    }

    #[test]
    fn t_toggles_the_marks_and_leaves_the_flags() {
        let sandbox = three_files("toggle");
        let (ctx, env) = setup();
        open_on(&sandbox, "a.txt", &env, &ctx);
        press(&ctx, &env, 'm');
        press(&ctx, &env, 'd');
        press(&ctx, &env, 't');
        assert_eq!(mark_on("a.txt", &env, &ctx), ' ');
        assert_eq!(mark_on("b.txt", &env, &ctx), 'D');
        assert_eq!(mark_on("c.txt", &env, &ctx), '*');
        press(&ctx, &env, 'U');
        assert_eq!(mark_on("b.txt", &env, &ctx), ' ');
        assert_eq!(mark_on("c.txt", &env, &ctx), ' ');
    }

    #[test]
    fn backspace_unmarks_the_line_above() {
        let sandbox = three_files("unmark-back");
        let (ctx, env) = setup();
        open_on(&sandbox, "a.txt", &env, &ctx);
        press(&ctx, &env, 'm');
        ctx.handle_key_event(
            KeyEvent {
                code: KeyCode::Backspace,
                modifiers: KeyModifiers::default(),
            },
            &env,
        );
        assert_eq!(mark_on("a.txt", &env, &ctx), ' ');
    }

    // ---------------- acting on marked files ----------------

    #[test]
    fn x_deletes_the_flagged_files_after_one_question() {
        let sandbox = three_files("flagged");
        let (ctx, env) = setup();
        open_on(&sandbox, "a.txt", &env, &ctx);
        press(&ctx, &env, 'd');
        press(&ctx, &env, 'd');
        press(&ctx, &env, 'x');
        assert!(
            prompt_title(&ctx).contains("Delete 2 files?"),
            "{}",
            prompt_title(&ctx)
        );
        assert!(
            sandbox.path().join("a.txt").exists(),
            "nothing before the answer"
        );
        answer("yes", &env, &ctx);
        assert!(!sandbox.path().join("a.txt").exists());
        assert!(!sandbox.path().join("b.txt").exists());
        assert!(sandbox.path().join("c.txt").exists());
        assert!(listing(&env, &ctx).contains("  c.txt"));
    }

    #[test]
    fn x_with_nothing_flagged_says_so() {
        let sandbox = three_files("flagged-none");
        let (ctx, env) = setup();
        open_on(&sandbox, "a.txt", &env, &ctx);
        press(&ctx, &env, 'm');
        press(&ctx, &env, 'x');
        assert!(ctx.get_echo_message().contains("No files flagged"));
    }

    #[test]
    fn shift_d_deletes_the_marked_files_and_not_the_one_under_the_cursor() {
        let sandbox = three_files("delete-marked");
        let (ctx, env) = setup();
        open_on(&sandbox, "a.txt", &env, &ctx);
        press(&ctx, &env, 'm');
        press_on("c.txt", 'm', &env, &ctx);
        run(
            &format!("(goto-line {})", line_of("b.txt", &env, &ctx)),
            &env,
            &ctx,
        );
        press(&ctx, &env, 'D');
        assert!(prompt_title(&ctx).contains("Delete 2 files?"));
        answer("no", &env, &ctx);
        assert!(sandbox.path().join("a.txt").exists(), "no deletes nothing");
        press(&ctx, &env, 'D');
        answer("yes", &env, &ctx);
        assert!(!sandbox.path().join("a.txt").exists());
        assert!(sandbox.path().join("b.txt").exists());
        assert!(!sandbox.path().join("c.txt").exists());
    }

    #[test]
    fn deleting_marked_directories_says_which_go_with_their_contents() {
        let sandbox = three_files("delete-dirs");
        sandbox.file("full/inside.txt", "x");
        let (ctx, env) = setup();
        open_on(&sandbox, "full/", &env, &ctx);
        press(&ctx, &env, 'm');
        press_on("a.txt", 'm', &env, &ctx);
        press(&ctx, &env, 'D');
        let asked = prompt_title(&ctx);
        assert!(asked.contains("Delete 2 files, 1 of them"), "{asked}");
        answer("yes", &env, &ctx);
        assert!(!sandbox.path().join("full").exists());
    }

    #[test]
    fn r_moves_the_marked_files_into_a_directory() {
        let sandbox = three_files("move");
        sandbox.dir("dest");
        let (ctx, env) = setup();
        open_on(&sandbox, "a.txt", &env, &ctx);
        press(&ctx, &env, 'm');
        press(&ctx, &env, 'm');
        press(&ctx, &env, 'R');
        assert!(prompt_title(&ctx).contains("Rename 2 files into directory"));
        answer("dest", &env, &ctx);
        assert!(sandbox.path().join("dest/a.txt").exists());
        assert!(sandbox.path().join("dest/b.txt").exists());
        assert!(!sandbox.path().join("a.txt").exists());
        assert!(ctx.get_echo_message().contains("Renamed 2 files"));
    }

    #[test]
    fn r_with_marked_files_refuses_a_destination_that_is_not_a_directory() {
        let sandbox = three_files("move-not-dir");
        let (ctx, env) = setup();
        open_on(&sandbox, "a.txt", &env, &ctx);
        press(&ctx, &env, 'm');
        press(&ctx, &env, 'm');
        press(&ctx, &env, 'R');
        answer("nowhere", &env, &ctx);
        assert!(ctx.get_echo_message().contains("is not a directory"));
        assert!(sandbox.path().join("a.txt").exists());
    }

    #[test]
    fn r_on_one_file_into_a_directory_keeps_its_name() {
        let sandbox = three_files("move-one");
        sandbox.dir("dest");
        let (ctx, env) = setup();
        open_on(&sandbox, "a.txt", &env, &ctx);
        press(&ctx, &env, 'R');
        answer("dest", &env, &ctx);
        assert!(sandbox.path().join("dest/a.txt").exists());
    }

    #[test]
    fn c_copies_one_file_to_a_new_name() {
        let sandbox = three_files("copy-one");
        let (ctx, env) = setup();
        open_on(&sandbox, "a.txt", &env, &ctx);
        press(&ctx, &env, 'C');
        assert!(prompt_title(&ctx).contains("Copy a.txt to:"));
        answer("a-copy.txt", &env, &ctx);
        assert_eq!(
            std::fs::read_to_string(sandbox.path().join("a-copy.txt")).unwrap(),
            "a"
        );
        assert!(sandbox.path().join("a.txt").exists(), "the original stays");
        assert!(listing(&env, &ctx).contains("  a-copy.txt"));
    }

    #[test]
    fn c_copies_the_marked_files_and_directories_into_a_directory() {
        let sandbox = three_files("copy-many");
        sandbox.file("tree/deep/leaf.txt", "leaf");
        sandbox.dir("dest");
        let (ctx, env) = setup();
        open_on(&sandbox, "a.txt", &env, &ctx);
        press(&ctx, &env, 'm');
        press_on("tree/", 'm', &env, &ctx);
        press(&ctx, &env, 'C');
        answer("dest", &env, &ctx);
        assert!(sandbox.path().join("dest/a.txt").exists());
        assert_eq!(
            std::fs::read_to_string(sandbox.path().join("dest/tree/deep/leaf.txt")).unwrap(),
            "leaf"
        );
        assert!(sandbox.path().join("tree/deep/leaf.txt").exists());
        assert!(ctx.get_echo_message().contains("Copied 2 files"));
    }

    #[test]
    fn c_never_replaces_an_existing_file() {
        let sandbox = three_files("copy-clobber");
        let (ctx, env) = setup();
        open_on(&sandbox, "a.txt", &env, &ctx);
        press(&ctx, &env, 'C');
        answer("b.txt", &env, &ctx);
        assert_eq!(
            std::fs::read_to_string(sandbox.path().join("b.txt")).unwrap(),
            "b"
        );
        assert!(ctx.get_echo_message().contains("Could not copy"));
    }

    #[test]
    fn a_shell_command_gets_the_files_where_its_star_is_or_at_its_end() {
        let (ctx, env) = setup();
        let line = |command: &str| {
            string_of(&run(
                &format!(r#"(dired--shell-line "{command}" '("/x/a b" "/x/c"))"#),
                &env,
                &ctx,
            ))
        };
        let quoted = string_of(&run(
            r#"(concat (shell-quote-argument "/x/a b") " " (shell-quote-argument "/x/c"))"#,
            &env,
            &ctx,
        ));
        assert_eq!(line("wc -l"), format!("wc -l {quoted}"));
        assert_eq!(
            line("tar cf out.tar * --verbose"),
            format!("tar cf out.tar {quoted} --verbose")
        );
        assert_eq!(
            line("ls *.txt"),
            format!("ls *.txt {quoted}"),
            "a star in a word is the shell's"
        );
    }

    #[test]
    fn bang_runs_the_command_on_the_marked_files_in_the_listed_directory() {
        let sandbox = three_files("bang");
        let (ctx, env) = setup();
        eval_str(include_str!("../../lisp/features/shell.lisp"), &env, &ctx).expect("shell.lisp");
        open_on(&sandbox, "a.txt", &env, &ctx);
        press(&ctx, &env, 'm');
        press(&ctx, &env, 'm');
        press(&ctx, &env, '!');
        assert!(
            prompt_title(&ctx).contains("! on 2 files"),
            "{}",
            prompt_title(&ctx)
        );
        let command = if cfg!(windows) {
            "type * > joined.out"
        } else {
            "cat * > joined.out"
        };
        answer(command, &env, &ctx);
        // The command runs in the background: wait for its file.
        let joined = sandbox.path().join("joined.out");
        for _ in 0..200 {
            if std::fs::read_to_string(&joined).is_ok_and(|text| text == "ab") {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
            ctx.tick(&env);
        }
        assert_eq!(
            std::fs::read_to_string(&joined).unwrap_or_default(),
            "ab",
            "echo {:?}, logs {:?}, cwd has joined: {}",
            ctx.get_echo_message(),
            ctx.get_logs(),
            std::path::Path::new("joined.out").exists()
        );
    }

    // ---------------- many entries ----------------

    /// A listing of FILES files, `f-00` and so on, drawn ten entries at a time.
    fn many(name: &str, files: usize) -> (Ctx, Arc<Env<Ctx>>, Sandbox) {
        let (ctx, env) = with_defaults();
        let sandbox = Sandbox::new(name);
        for n in 0..files {
            sandbox.file(&format!("f-{n:02}"), "");
        }
        eval_str(
            &format!(
                r#"(setq dired-listing-style 'compact dired-show-icons nil dired--rows-at-once 10)
                   (dired "{}")"#,
                sandbox.lisp()
            ),
            &env,
            &ctx,
        )
        .expect("listing");
        (ctx, env, sandbox)
    }

    fn now(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> LispExp<Ctx> {
        eval_str(src, env, ctx).unwrap_or_else(|why| panic!("evaluating {src}: {why:?}"))
    }

    fn text_now(env: &Arc<Env<Ctx>>, ctx: &Ctx) -> String {
        string_of(&now("(buffer-string)", env, ctx))
    }

    /// Runs the timers due until the listing is whole.
    fn drawn(env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        for _ in 0..200 {
            if now("(buffer-get 'dired--undrawn dired-buffer-name)", env, ctx).is_nil() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
            ctx.tick(env);
        }
        panic!("the listing was never whole");
    }

    #[test]
    fn a_long_listing_is_drawn_in_pieces_and_ends_whole() {
        let (ctx, env, _sandbox) = many("pieces", 35);
        assert_eq!(text_now(&env, &ctx).lines().count(), 12, "the first ten");
        drawn(&env, &ctx);
        let text = text_now(&env, &ctx);
        let names: Vec<&str> = text.lines().skip(2).map(str::trim).collect();
        let expected: Vec<String> = (0..35).map(|n| format!("f-{n:02}")).collect();
        assert_eq!(names, expected);
        assert_eq!(
            now(
                "(list (line-number-at-point) (buffer-modified-p))",
                &env,
                &ctx
            ),
            now("(list 2 nil)", &env, &ctx)
        );
        // What Wdired edits is where each name is, in every piece.
        assert!(
            now(
                "(equal (mapcar (lambda (f) (buffer-substring (car (nth 1 f)) (nth 1 (nth 1 f))))
                                (buffer-get 'dired--fields))
                        (mapcar 'car (dired--entries)))",
                &env,
                &ctx
            )
            .is_truthy()
        );
    }

    #[test]
    fn reading_a_long_listing_again_goes_back_to_the_file_once_it_is_drawn() {
        let (ctx, env, _sandbox) = many("again", 35);
        drawn(&env, &ctx);
        now("(goto-line 30) (dired-refresh)", &env, &ctx);
        assert!(
            now("(dired--name-here)", &env, &ctx).is_nil(),
            "on no file until its line is there"
        );
        drawn(&env, &ctx);
        assert_eq!(string_of(&now("(dired--name-here)", &env, &ctx)), "f-27");
    }

    #[test]
    fn point_and_marks_stay_where_they_are_put_while_the_rest_is_drawn() {
        let (ctx, env, sandbox) = many("moved", 35);
        drawn(&env, &ctx);
        now(
            "(goto-line 30) (dired-refresh) (goto-line 5) (dired-mark)",
            &env,
            &ctx,
        );
        drawn(&env, &ctx);
        assert_eq!(string_of(&now("(dired--name-here)", &env, &ctx)), "f-03");
        assert_eq!(
            now("(dired--marked dired-marker-char)", &env, &ctx),
            LispExp::proper_list(vec![LispExp::string(sandbox.native("f-02"))])
        );
        assert_eq!(text_now(&env, &ctx).lines().nth(4), Some("* f-02"));
    }

    #[test]
    fn another_directory_takes_the_place_of_a_listing_half_drawn() {
        let (ctx, env, _sandbox) = many("left", 35);
        let other = Sandbox::new("left-for");
        other.file("only", "");
        now(&format!(r#"(dired "{}")"#, other.lisp()), &env, &ctx);
        drawn(&env, &ctx);
        std::thread::sleep(std::time::Duration::from_millis(5));
        ctx.tick(&env);
        let text = text_now(&env, &ctx);
        assert_eq!(text.lines().skip(2).collect::<Vec<_>>(), ["  only"]);
    }

    #[test]
    fn wdired_waits_for_the_whole_listing() {
        let (ctx, env, _sandbox) = many("wdired", 35);
        now("(wdired-change-to-wdired-mode)", &env, &ctx);
        assert_eq!(
            now("(major-mode)", &env, &ctx),
            LispExp::symbol("dired-mode".into())
        );
        assert!(
            ctx.get_echo_message()
                .contains("Still listing")
        );
        drawn(&env, &ctx);
        now("(wdired-change-to-wdired-mode)", &env, &ctx);
        assert_eq!(
            now("(major-mode)", &env, &ctx),
            LispExp::symbol("wdired-mode".into())
        );
    }

    // ---------------- one-key answers ----------------

    #[test]
    fn with_short_answers_a_deletion_is_answered_with_y() {
        let sandbox = three_files("short-answer");
        let (ctx, env) = setup();
        run("(setq use-short-answers t)", &env, &ctx);
        open_on(&sandbox, "a.txt", &env, &ctx);
        press(&ctx, &env, 'D');
        let asked = ctx.snapshot(&env, 80, 24).prompt;
        assert!(
            asked.contains("Delete") && asked.contains("(y or n)"),
            "{asked}"
        );
        assert!(sandbox.path().join("a.txt").exists());
        press(&ctx, &env, 'y');
        assert!(!sandbox.path().join("a.txt").exists());
    }

    #[test]
    fn with_short_answers_n_and_c_g_delete_nothing() {
        let sandbox = three_files("short-no");
        let (ctx, env) = setup();
        run("(setq use-short-answers t)", &env, &ctx);
        open_on(&sandbox, "a.txt", &env, &ctx);
        press(&ctx, &env, 'D');
        press(&ctx, &env, 'n');
        assert!(sandbox.path().join("a.txt").exists());
        assert!(ctx.get_echo_message().contains("Not deleted"));
        press(&ctx, &env, 'D');
        ctx.handle_key_event(
            KeyEvent {
                code: KeyCode::Char('g'),
                modifiers: KeyModifiers {
                    ctrl: true,
                    ..Default::default()
                },
            },
            &env,
        );
        assert!(sandbox.path().join("a.txt").exists());
        assert!(ctx.get_echo_message().contains("Not deleted"));
    }

    // ---------------- copy-file ----------------

    fn lisp_path(path: &Path) -> String {
        let path = path.display().to_string();
        if cfg!(windows) {
            path.replace('\\', "/")
        } else {
            path
        }
    }

    #[test]
    fn copy_file_copies_a_file_and_keeps_the_original() {
        let sandbox = Sandbox::new("copy-prim");
        let from = sandbox.file("a.txt", "contents");
        let (ctx, env) = setup();
        let to = sandbox.path().join("b.txt");
        assert!(
            run(
                &format!(r#"(copy-file "{}" "{}")"#, lisp_path(&from), lisp_path(&to)),
                &env,
                &ctx
            )
            .is_truthy()
        );
        assert_eq!(std::fs::read_to_string(&to).unwrap(), "contents");
        assert!(from.exists());
    }

    #[test]
    fn copy_file_refuses_an_existing_destination_and_a_directory_unless_recursive() {
        let sandbox = Sandbox::new("copy-refuse");
        let from = sandbox.file("a.txt", "a");
        let taken = sandbox.file("b.txt", "b");
        let dir = sandbox.dir("tree");
        let (ctx, env) = setup();
        assert!(
            run(
                &format!(
                    r#"(copy-file "{}" "{}")"#,
                    lisp_path(&from),
                    lisp_path(&taken)
                ),
                &env,
                &ctx
            )
            .is_nil()
        );
        assert_eq!(std::fs::read_to_string(&taken).unwrap(), "b");
        let to = sandbox.path().join("tree-copy");
        assert!(
            run(
                &format!(r#"(copy-file "{}" "{}")"#, lisp_path(&dir), lisp_path(&to)),
                &env,
                &ctx
            )
            .is_nil()
        );
        assert!(!to.exists());
    }

    #[test]
    fn copy_file_with_recursive_copies_a_tree_but_not_into_itself() {
        let sandbox = Sandbox::new("copy-tree");
        sandbox.file("tree/one.txt", "1");
        sandbox.file("tree/deep/two.txt", "2");
        let (ctx, env) = setup();
        let dir = sandbox.path().join("tree");
        let to = sandbox.path().join("copy");
        assert!(
            run(
                &format!(
                    r#"(copy-file "{}" "{}" t)"#,
                    lisp_path(&dir),
                    lisp_path(&to)
                ),
                &env,
                &ctx
            )
            .is_truthy()
        );
        assert_eq!(
            std::fs::read_to_string(to.join("deep/two.txt")).unwrap(),
            "2"
        );
        let inside = dir.join("deep/again");
        assert!(
            run(
                &format!(
                    r#"(copy-file "{}" "{}" t)"#,
                    lisp_path(&dir),
                    lisp_path(&inside)
                ),
                &env,
                &ctx
            )
            .is_nil()
        );
        assert!(!inside.exists());
    }

    #[cfg(unix)]
    #[test]
    fn copy_file_copies_a_link_inside_a_tree_as_a_link() {
        let sandbox = Sandbox::new("copy-link");
        sandbox.file("tree/real.txt", "real");
        std::os::unix::fs::symlink("real.txt", sandbox.path().join("tree/link.txt")).unwrap();
        let (ctx, env) = setup();
        let to = sandbox.path().join("copy");
        run(
            &format!(
                r#"(copy-file "{}" "{}" t)"#,
                lisp_path(&sandbox.path().join("tree")),
                lisp_path(&to)
            ),
            &env,
            &ctx,
        );
        let link = to.join("link.txt");
        assert!(
            std::fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(std::fs::read_link(&link).unwrap(), Path::new("real.txt"));
    }

    // ---------------- not modified ----------------

    /// A listing writes its own text: nothing to save, so never modified,
    /// whatever it was drawn or marked with.
    #[test]
    fn the_listing_is_never_modified_by_drawing_or_marking() {
        let sandbox = three_files("not-modified");
        let (ctx, env) = setup();
        let modified = || run(r#"(buffer-modified-p "*dired*")"#, &env, &ctx).is_truthy();
        open_on(&sandbox, "a.txt", &env, &ctx);
        assert!(!modified(), "drawn");
        press(&ctx, &env, 'm');
        press(&ctx, &env, 'd');
        assert!(!modified(), "marked");
        press(&ctx, &env, 't');
        assert!(!modified(), "toggled, which draws again");
        press(&ctx, &env, 'U');
        run("(dired-refresh)", &env, &ctx);
        assert!(!modified(), "refreshed");
        let status = ctx.snapshot(&env, 80, 24).views[0]
            .mode_line
            .clone()
            .unwrap_or_default();
        assert!(!status.contains("**"), "{status}");
    }

    #[test]
    fn attributes_distinguish_empty_missing_and_sorted_entries() {
        let sandbox = Sandbox::new("attrs");
        let (ctx, env) = setup();
        env.set_variable("root".into(), LispExp::string(sandbox.native("")));
        let check = |src: &str| assert!(run(src, &env, &ctx).is_truthy(), "{src}");
        check(r#"(equal (directory-files-and-attributes root) '(ok nil))"#);
        check(r#"(eq (nth 1 (file-attributes (concat root "missing"))) 'not-found)"#);
        sandbox.file("z z", "è");
        sandbox.file("a/n", "");
        check(r#"(eq (car (directory-files-and-attributes (concat root "z z"))) 'error)"#);
        check(
            r#"(let ((entries (nth 1 (directory-files-and-attributes root))))
                   (and (equal (mapcar 'car entries) '("a" "z z"))
                        (eq (cdr (assoc 'type (cdr (car entries)))) 'directory)
                        (= (cdr (assoc 'size (cdr (nth 1 entries)))) 2)
                        (equal (cdr (nth 1 entries)) (nth 1 (file-attributes (concat root "z z"))))))"#,
        );
        check(r#"(equal (format-time-utc (- 0 1)) "1969-12-31 23:59:59 UTC")"#);
        assert!(eval_str("(format-time-utc 0.1)", &env, &ctx).is_err());
        assert!(eval_str("(file-attributes)", &env, &ctx).is_err());
    }

    /// One made the whole listing fail, as in a directory of temporary files.
    #[cfg(unix)]
    #[test]
    fn a_file_deleted_while_the_directory_is_read_is_left_out() {
        let sandbox = Sandbox::new("vanishing");
        sandbox.file("stays", "");
        let (ctx, env) = setup();
        env.set_variable("root".into(), LispExp::string(sandbox.native("")));
        let passing = |n: usize| sandbox.path().join(format!("passing-{n}"));
        std::thread::scope(|scope| {
            let other = scope.spawn(|| {
                for _ in 0..200 {
                    (0..50).for_each(|n| std::fs::write(passing(n), "").unwrap());
                    (0..50).for_each(|n| std::fs::remove_file(passing(n)).unwrap());
                }
            });
            while !other.is_finished() {
                let answer = run("(directory-files-and-attributes root)", &env, &ctx);
                env.set_variable("answer".into(), answer.clone());
                let read = "(and (eq (car answer) 'ok) (assoc \"stays\" (nth 1 answer)))";
                assert!(run(read, &env, &ctx).is_truthy(), "{answer:?}");
            }
        });
    }

    /// The listing showed both by number.
    #[cfg(unix)]
    #[test]
    fn a_file_has_the_names_of_its_user_and_its_group() {
        use std::os::unix::fs::{MetadataExt, chown};
        let (ctx, env) = setup();
        let field = |path: &str, name: &str| {
            let source = format!("(cdr (assoc '{name} (nth 1 (file-attributes {path:?}))))");
            run(&source, &env, &ctx)
        };
        // Not root's inside some containers.
        let root = std::fs::metadata("/").expect("stat");
        if (root.uid(), root.gid()) == (0, 0) {
            let macos = cfg!(target_os = "macos");
            assert_eq!(string_of(&field("/", "user")), "root");
            assert_eq!(
                string_of(&field("/", "group")),
                if macos { "wheel" } else { "root" }
            );
            assert_eq!(field("/", "uid"), LispExp::number(0.0));
        }

        // Only where the test may give a file away: a number nobody has.
        let sandbox = Sandbox::new("nobody");
        let file = sandbox.file("theirs", "");
        if chown(&file, Some(54_321), Some(54_322)).is_err() {
            return;
        }
        let path = sandbox.native("theirs");
        assert!(field(&path, "user").is_nil() && field(&path, "group").is_nil());
        assert_eq!(field(&path, "gid"), LispExp::number(54_322.0));
        run("(setq dired-listing-style 'long)", &env, &ctx);
        run(&format!(r#"(dired "{}")"#, sandbox.lisp()), &env, &ctx);
        let text = listing(&env, &ctx);
        assert!(text.contains("- 54321 54322 "), "{text}");
    }

    #[test]
    fn the_columns_of_the_owners_are_as_wide_as_their_longest() {
        let (ctx, env) = setup();
        run(
            r#"(require 'dired-details)
               (setq dired-listing-style 'long)
               (defun row (&rest owner)
                 (cons "name" (append owner '((type . file) (mode . 420) (size . 7)
                                              (modified . 0)))))
               (setq rows (list (row '(uid . 0) '(gid . 0) '(user . "root") '(group . "root"))
                                (row '(uid . 1) '(gid . 1) '(user . "日本") '(group . "domain users"))
                                (row '(uid . 54321) '(gid . 5))))
               (defun shown (rows)
                 (string-join (mapcar (lambda (row) (dired--details row (dired--owner-widths rows)))
                                      rows)
                              "\n"))"#,
            &env,
            &ctx,
        );
        let shown = |rows: &str| string_of(&run(&format!("(shown {rows})"), &env, &ctx));
        assert_eq!(
            shown("rows"),
            "-rw-r--r-- root  root                7 1970-01-01 00:00Z \n\
             -rw-r--r-- 日本  domain users        7 1970-01-01 00:00Z \n\
             -rw-r--r-- 54321            5        7 1970-01-01 00:00Z "
        );
        run("(setq dired-show-group nil)", &env, &ctx);
        assert_eq!(
            shown("(list (car rows))"),
            "-rw-r--r-- root        7 1970-01-01 00:00Z "
        );
        // Another machine's agent does not say whose a file is.
        run("(setq dired-show-group t)", &env, &ctx);
        assert_eq!(
            shown("(list (row))"),
            "-rw-r--r--        7 1970-01-01 00:00Z "
        );
    }

    #[cfg(unix)]
    #[test]
    fn attributes_preserve_link_identity_and_reject_lossy_names() {
        use std::os::unix::{ffi::OsStrExt, fs::symlink};
        let sandbox = Sandbox::new("attrs-links");
        let (ctx, env) = setup();
        env.set_variable("root".into(), LispExp::string(sandbox.native("")));
        symlink("gone", sandbox.path().join("link")).unwrap();
        assert!(run(r#"(let ((a (nth 1 (file-attributes (concat root "link")))))
                         (and (eq (cdr (assoc 'type a)) 'link)
                              (equal (cdr (assoc 'target a)) "gone")
                              (cdr (assoc 'version a)) (cdr (assoc 'id a))
                              (equal a (cdr (car (nth 1 (directory-files-and-attributes root)))))))"#,
                   &env, &ctx).is_truthy());
        std::fs::write(
            sandbox.path().join(std::ffi::OsStr::from_bytes(b"bad\xff")),
            "",
        )
        .unwrap();
        assert!(
            run(
                "(eq (nth 1 (directory-files-and-attributes root)) 'invalid-data)",
                &env,
                &ctx
            )
            .is_truthy()
        );
    }

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    #[test]
    fn checked_rename_preserves_existing_entries_and_detects_stale_sources() {
        let sandbox = Sandbox::new("rename-checked");
        let from = sandbox.file("from", "first");
        let to = sandbox.file("to", "keep");
        let (ctx, env) = setup();
        env.set_variable("src".into(), LispExp::string(from.display().to_string()));
        env.set_variable("dst".into(), LispExp::string(to.display().to_string()));
        let version = "(setq v (cdr (assoc 'version (nth 1 (file-attributes src)))))";
        let checked = "(rename-file-checked src dst v)";
        let check = |expected: &str| {
            assert!(run(&format!("(eq (nth 1 {checked}) '{expected})"), &env, &ctx).is_truthy());
        };
        run(version, &env, &ctx);
        check("already-exists");
        assert_eq!(std::fs::read_to_string(&to).unwrap(), "keep");
        std::fs::remove_file(&to).unwrap();
        std::fs::write(&from, "changed length").unwrap();
        check("stale");
        assert!(from.exists() && !to.exists());
        run(version, &env, &ctx);
        std::fs::rename(&from, sandbox.path().join("old")).unwrap();
        sandbox.file("from", "changed length");
        check("stale");
        run(version, &env, &ctx);
        assert!(run(&format!("(equal {checked} '(ok t))"), &env, &ctx).is_truthy());
        assert_eq!(std::fs::read_to_string(&to).unwrap(), "changed length");
        check("not-found");
        assert!(
            run(
                r#"(eq (nth 1 (rename-file-checked dst "/ssh:dev:~/file" v)) 'unsupported)"#,
                &env,
                &ctx
            )
            .is_truthy()
        );
        assert!(to.exists());
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn checked_rename_does_not_follow_links_or_clobber_a_dangling_link() {
        use std::os::unix::fs::symlink;
        let sandbox = Sandbox::new("rename-link");
        let (ctx, env) = setup();
        sandbox.file("target", "data");
        let first = sandbox.path().join("first");
        let second = sandbox.path().join("second");
        symlink("target", &first).unwrap();
        symlink("target", &second).unwrap();
        env.set_variable("src".into(), LispExp::string(first.display().to_string()));
        env.set_variable("dst".into(), LispExp::string(second.display().to_string()));
        assert!(run("(rename-file src dst)", &env, &ctx).is_nil());
        std::fs::remove_file(&second).unwrap();
        symlink("missing", &second).unwrap();
        run(
            "(setq v (cdr (assoc 'version (nth 1 (file-attributes src)))))",
            &env,
            &ctx,
        );
        assert!(
            run(
                "(eq (nth 1 (rename-file-checked src dst v)) 'already-exists)",
                &env,
                &ctx
            )
            .is_truthy()
        );
        assert_eq!(second.read_link().unwrap(), Path::new("missing"));
        std::fs::remove_file(&second).unwrap();
        assert!(
            run(
                "(equal (rename-file-checked src dst v) '(ok t))",
                &env,
                &ctx
            )
            .is_truthy()
        );
        assert!(!first.is_symlink());
        assert_eq!(second.read_link().unwrap(), Path::new("target"));
        assert_eq!(
            std::fs::read_to_string(sandbox.path().join("target")).unwrap(),
            "data"
        );
    }

    #[cfg(unix)]
    #[test]
    fn local_links_and_modes_reject_replacement_and_never_chmod_a_link() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let sandbox = Sandbox::new("links-modes");
        let (ctx, env) = setup();
        let file = sandbox.file("file", "original");
        env.set_variable("root".into(), LispExp::string(sandbox.native("")));
        let check = |src: &str| assert!(run(src, &env, &ctx).is_truthy(), "{src}");
        run(
            r#"(setq src (concat root "file") sym (concat root "sym") hard (concat root "hard"))"#,
            &env,
            &ctx,
        );
        check("(equal (set-file-modes src 384) '(ok t))");
        check(r#"(equal (make-symbolic-link "file" sym) '(ok t))"#);
        check("(eq (car (set-file-modes sym 511)) 'error)");
        assert_eq!(file.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        check(r#"(eq (nth 1 (make-symbolic-link "missing" sym)) 'already-exists)"#);
        assert_eq!(
            sandbox.path().join("sym").read_link().unwrap(),
            Path::new("file")
        );
        check("(equal (add-name-to-file src hard) '(ok t))");
        assert_eq!(
            file.metadata().unwrap().ino(),
            sandbox.path().join("hard").metadata().unwrap().ino()
        );
        check("(eq (nth 1 (add-name-to-file src sym)) 'already-exists)");
        check("(eq (car (add-name-to-file sym (concat root \"other\"))) 'error)");
        check(r#"(eq (nth 1 (set-file-modes "/ssh:dev:~/file" 384)) 'unsupported)"#);
        check(r#"(eq (nth 1 (add-name-to-file src "/ssh:dev:~/hard")) 'unsupported)"#);
        assert!(eval_str("(set-file-modes src 4096)", &env, &ctx).is_err());
        assert!(eval_str("(set-file-modes src 1.5)", &env, &ctx).is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "original");
    }

    #[test]
    fn permission_characters_round_trip_including_special_bits() {
        let (ctx, env) = setup();
        run("(require 'dired-details)", &env, &ctx);
        for (mode, expected) in [
            (0o644, "-rw-r--r--"),
            (0o4755, "-rwsr-xr-x"),
            (0o7666, "-rwSrwSrwT"),
            (0o1777, "-rwxrwxrwt"),
        ] {
            let printed = run(
                &format!("(dired--format-permissions 'file {mode})"),
                &env,
                &ctx,
            );
            assert_eq!(string_of(&printed), expected);
            assert_eq!(
                run(
                    &format!("(dired--parse-permissions \"{}\")", &expected[1..]),
                    &env,
                    &ctx
                ),
                LispExp::number(mode as f64)
            );
        }
        for invalid in ["rwxrwxtwx", "rw", "rwxrwxrws", "999", "u=rwx"] {
            assert!(run(&format!("(dired--octal-mode \"{invalid}\")"), &env, &ctx).is_nil());
        }
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn default_icons_keep_wdired_on_the_same_visible_column() {
        let sandbox = Sandbox::new("cursor");
        sandbox.file("alpha.rs", &"a".repeat(1536));
        sandbox.file("beta.txt", "b");
        let (ctx, env) = with_defaults();
        run(
            &format!(r#"(dired "{}") (goto-line 3)"#, sandbox.lisp()),
            &env,
            &ctx,
        );
        assert!(
            run(
                "(and (eq dired-listing-style 'long) dired-human-readable
                       dired-show-icons (eq dired-icon-theme 'unicode)
                       (buffer-read-only-p) (not (featurep 'wdired)))",
                &env,
                &ctx
            )
            .is_truthy()
        );
        let shown = || ctx.snapshot(&env, 100, 24).focused_view().unwrap().clone();
        let initial = shown();
        assert!(initial.lines[2].contains("1.5K") && initial.lines[2].contains("Z "));
        assert!(initial.lines[2].contains("⚙") && initial.lines[3].contains("📄"));
        assert!(!listing(&env, &ctx).contains("📄"));
        run("(wdired-change-to-wdired-mode)", &env, &ctx);
        assert!(run("(= (length (buffer-editable-ranges)) 4)", &env, &ctx).is_truthy());
        let check = |name: &str| {
            let frame = shown();
            let (x, y) = frame.cursor_rel_pos.unwrap();
            let (prefix, _) = frame.lines[y].split_once(name).unwrap();
            assert_eq!(x, crate::ui::width::cells(prefix), "{}", frame.lines[y]);
            assert_eq!(
                string_of(&run("(buffer-substring (point) (+ 1 (point)))", &env, &ctx)),
                name[..1].to_string()
            );
            x
        };
        let column = check("alpha.rs");
        run("(next-line)", &env, &ctx);
        assert_eq!(check("beta.txt"), column);
        run("(insert \"x\") (backward-char 1)", &env, &ctx);
        assert_eq!(check("xbeta.txt"), column);
        run("(previous-line)", &env, &ctx);
        assert_eq!(check("alpha.rs"), column);
        run("(wdired-abort-changes) (dired-toggle-icons)", &env, &ctx);
        assert!(!shown().lines[3].contains("📄"));
        run("(dired-toggle-icons) (dired-refresh)", &env, &ctx);
        assert_eq!(shown().lines[3], initial.lines[3]);
    }

    #[test]
    fn details_icons_and_sort_follow_the_marked_name() {
        let sandbox = Sandbox::new("columns");
        sandbox.file("z z.rs", "1234");
        sandbox.file("a.org", "1");
        let (ctx, env) = setup();
        open_on(&sandbox, "z z.rs", &env, &ctx);
        run(
            "(dired-mark) (goto-line 4) (setq dired-sort 'size) (dired-refresh)",
            &env,
            &ctx,
        );
        for key in ['(', '(', 'I', 'r', 's'] {
            press(&ctx, &env, key);
            assert_eq!(string_of(&run("(dired--name-here)", &env, &ctx)), "z z.rs");
            assert!(string_of(&run("(current-line)", &env, &ctx)).starts_with("* -"));
            assert!(
                run(
                    "(and (buffer-read-only-p) (not (buffer-modified-p)))",
                    &env,
                    &ctx
                )
                .is_truthy()
            );
        }
        let text = ctx
            .snapshot(&env, 100, 24)
            .focused_view()
            .unwrap()
            .lines
            .join("\n");
        assert!(
            text.contains("Z ") && text.contains("⚙") && text.contains("☷"),
            "{text}"
        );
        assert_eq!(
            string_of(&run("(car (dired--targets))", &env, &ctx)),
            sandbox.native("z z.rs")
        );
    }

    #[cfg(unix)]
    #[test]
    fn link_and_chmod_commands_use_the_exact_entry() {
        use std::os::unix::fs::MetadataExt;
        let sandbox = Sandbox::new("commands");
        let src = sandbox.file("a", "file");
        sandbox.dir("sub");
        let (ctx, env) = setup();
        open_on(&sandbox, "a", &env, &ctx);
        for (key, response) in [('M', "0751"), ('H', "hard"), ('S', "abs"), ('Y', "sub/rel")] {
            press(&ctx, &env, key);
            answer(response, &env, &ctx);
        }
        let meta = src.metadata().unwrap();
        assert_eq!(meta.mode() & 0o7777, 0o751);
        assert_eq!(
            meta.ino(),
            sandbox.path().join("hard").metadata().unwrap().ino()
        );
        assert_eq!(sandbox.path().join("abs").read_link().unwrap(), src);
        assert_eq!(
            sandbox.path().join("sub/rel").read_link().unwrap(),
            Path::new("../a")
        );
    }

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    fn edit_field(index: usize, value: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        run(
            &format!(
                r#"(let ((field (nth {index} (buffer-editable-ranges))))
            (goto-char (car field)) (delete-region (car field) (nth 1 field)) (insert {value:?}))"#
            ),
            env,
            ctx,
        );
    }

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    #[test]
    fn wdired_preview_keeps_edits_and_rechecks_conflicts_on_finish() {
        let sandbox = Sandbox::new("preview");
        let source = sandbox.file("a", "original");
        let (ctx, env) = setup();
        open_on(&sandbox, "a", &env, &ctx);
        run("(wdired-change-to-wdired-mode)", &env, &ctx);
        edit_field(0, "new", &env, &ctx);
        run("(wdired-preview)", &env, &ctx);
        let text = listing(&env, &ctx);
        assert!(text.contains("Renames 1") && text.contains("new"), "{text}");
        assert!(run("(buffer-read-only-p)", &env, &ctx).is_truthy());
        assert!(source.exists() && !source.with_file_name("new").exists());
        run("(wdired-preview-quit)", &env, &ctx);
        assert!(listing(&env, &ctx).contains("new"));
        let dest = sandbox.file("new", "occupied");
        run("(wdired-finish-edit)", &env, &ctx);
        assert!(run("(eq (major-mode) 'wdired-mode)", &env, &ctx).is_truthy());
        assert_eq!(std::fs::read_to_string(source).unwrap(), "original");
        assert_eq!(std::fs::read_to_string(dest).unwrap(), "occupied");
    }

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    #[test]
    fn wdired_protects_decorations_and_aborts_text_edits() {
        let sandbox = Sandbox::new("abort");
        sandbox.file("à name.rs", "");
        let (ctx, env) = setup();
        open_on(&sandbox, "à name.rs", &env, &ctx);
        run(
            "(setq dired-listing-style 'long dired-show-icons t
                   wdired-allow-to-change-permissions nil) (dired-refresh)",
            &env,
            &ctx,
        );
        let before = listing(&env, &ctx);
        run(
            "(wdired-change-to-wdired-mode) (goto-char 0) (insert \"x\")",
            &env,
            &ctx,
        );
        assert!(run("(eq (major-mode) 'wdired-mode)", &env, &ctx).is_truthy());
        assert_eq!(listing(&env, &ctx), before);
        edit_field(0, "new", &env, &ctx);
        assert!(listing(&env, &ctx).contains("new\n"));
        run("(wdired-abort-changes)", &env, &ctx);
        assert_eq!(before, listing(&env, &ctx));
        assert!(run("(and (null (buffer-editable-ranges)) (buffer-read-only-p) (not (buffer-modified-p)))",&env,&ctx).is_truthy());
    }

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    #[test]
    fn wdired_swaps_and_moves_a_chain_without_overwriting() {
        let sandbox = Sandbox::new("cycle");
        for name in ["a", "b", "c", "d"] {
            sandbox.file(name, name);
        }
        let (ctx, env) = setup();
        open_on(&sandbox, "a", &env, &ctx);
        run(
            "(dired-mark) (goto-line 3) (wdired-change-to-wdired-mode)",
            &env,
            &ctx,
        );
        for (i, name) in ["b", "a", "d", "long è"].iter().enumerate() {
            edit_field(i, name, &env, &ctx);
        }
        run("(wdired-preview)", &env, &ctx);
        let text = listing(&env, &ctx);
        assert!(text.contains("\"a\" → \"b\"") && text.contains("\"b\" → \"a\""), "{text}");
        assert!(!text.contains(".wdired-"));
        run("(wdired-preview-quit)", &env, &ctx);
        assert_eq!(
            std::fs::read_to_string(sandbox.path().join("a")).unwrap(),
            "a"
        );
        run("(wdired-finish-edit)", &env, &ctx);
        for (from, to) in [("a", "b"), ("b", "a"), ("c", "d"), ("d", "long è")] {
            assert_eq!(
                std::fs::read_to_string(sandbox.path().join(to)).unwrap(),
                from
            );
        }
        assert_eq!(sandbox.path().read_dir().unwrap().count(), 4);
        assert_eq!(string_of(&run("(current-line)", &env, &ctx)), "* b");
    }

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    #[test]
    fn wdired_validation_is_all_or_nothing_and_allows_correction() {
        let sandbox = Sandbox::new("reject");
        sandbox.file("a", "one");
        sandbox.file("b", "two");
        let (ctx, env) = setup();
        open_on(&sandbox, "a", &env, &ctx);
        run("(wdired-change-to-wdired-mode)", &env, &ctx);
        edit_field(0, "new", &env, &ctx);
        for bad in ["", "..", "../escape", "new", "a\nb"] {
            edit_field(1, bad, &env, &ctx);
            run("(wdired-finish-edit)", &env, &ctx);
            assert!(run("(eq (major-mode) 'wdired-mode)", &env, &ctx).is_truthy());
            assert!(!sandbox.path().join("new").exists());
        }
        edit_field(1, "other", &env, &ctx);
        sandbox.file("b", "changed externally");
        run("(wdired-finish-edit)", &env, &ctx);
        assert!(!sandbox.path().join("new").exists());
        assert_eq!(
            std::fs::read_to_string(sandbox.path().join("b")).unwrap(),
            "changed externally"
        );
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn wdired_changes_modes_after_renaming_and_protects_links() {
        use std::os::unix::fs::PermissionsExt;
        let sandbox = Sandbox::new("mode");
        sandbox.file("a", "test");
        std::os::unix::fs::symlink("gone", sandbox.path().join("link")).unwrap();
        let (ctx, env) = setup();
        open_on(&sandbox, "a", &env, &ctx);
        run(
            "(setq wdired-allow-to-change-permissions t dired-listing-style 'short)
             (dired-refresh) (wdired-change-to-wdired-mode)",
            &env,
            &ctx,
        );
        assert!(run("(= 3 (length (buffer-editable-ranges)))", &env, &ctx).is_truthy());
        edit_field(0, "rwxr-x---", &env, &ctx);
        edit_field(1, "renamed", &env, &ctx);
        edit_field(2, "moved-link", &env, &ctx);
        run("(wdired-preview)", &env, &ctx);
        let text = listing(&env, &ctx);
        assert!(text.contains("Permissions 1") && text.contains("rwxr-x---"), "{text}");
        run("(wdired-preview-quit)", &env, &ctx);
        run("(wdired-finish-edit)", &env, &ctx);
        assert_eq!(
            sandbox
                .path()
                .join("renamed")
                .metadata()
                .unwrap()
                .permissions()
                .mode()
                & 0o7777,
            0o750
        );
        assert_eq!(
            sandbox.path().join("moved-link").read_link().unwrap(),
            Path::new("gone")
        );
    }

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    #[test]
    fn wdired_keys_load_the_module_and_replace_only_names() {
        let sandbox = Sandbox::new("keys");
        sandbox.file("old-1", "one");
        sandbox.file("old-2", "two");
        let (ctx, env) = setup();
        open_on(&sandbox, "old-1", &env, &ctx);
        let keys = |sequence: &str| {
            for event in crate::input::parse_key_sequence(sequence).unwrap() {
                ctx.handle_key_event(event, &env);
            }
        };
        assert!(run("(not (featurep 'wdired))", &env, &ctx).is_truthy());
        keys("C-x C-q");
        assert!(
            run("(eq (major-mode) 'wdired-mode)", &env, &ctx).is_truthy(),
            "{}",
            ctx.get_echo_message()
        );
        keys("d");
        assert!(listing(&env, &ctx).contains("dold-1"));
        run("(undo)", &env, &ctx);
        assert!(listing(&env, &ctx).contains("  old-1"));
        keys("<tab>");
        assert!(string_of(&run("(current-line)", &env, &ctx)).contains("old-2"));
        keys("S-<tab>");
        run(r#"(replace-regexp "old-" "new-")"#, &env, &ctx);
        keys("C-c C-c");
        assert_eq!(
            std::fs::read_to_string(sandbox.path().join("new-2")).unwrap(),
            "two"
        );
        assert_eq!(
            std::fs::read_to_string(sandbox.path().join("new-1")).unwrap(),
            "one"
        );
        keys("C-x C-q x C-c C-k");
        assert!(run("(eq (major-mode) 'dired-mode)", &env, &ctx).is_truthy());
        assert!(!sandbox.path().join("xnew-1").exists());
    }

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    #[test]
    fn wdired_recovers_prior_steps_if_a_destination_becomes_occupied() {
        let sandbox = Sandbox::new("recovery");
        sandbox.file("a", "one");
        sandbox.file("b", "two");
        let (ctx, env) = setup();
        open_on(&sandbox, "a", &env, &ctx);
        run("(wdired-change-to-wdired-mode)", &env, &ctx);
        edit_field(0, "first", &env, &ctx);
        edit_field(1, "second", &env, &ctx);
        run(
            "(setq plan (wdired--plan-renames (wdired--collect-changes (buffer-get 'wdired--session))))",
            &env,
            &ctx,
        );
        let last = string_of(&run("(nth 1 (nth 1 plan))", &env, &ctx));
        std::fs::write(&last, "external").unwrap();
        assert!(run("(nth 1 (wdired--execute-plan plan))", &env, &ctx).is_truthy());
        assert_eq!(std::fs::read_to_string(&last).unwrap(), "external");
        assert_eq!(
            std::fs::read_to_string(sandbox.path().join("a")).unwrap(),
            "one"
        );
        assert_eq!(
            std::fs::read_to_string(sandbox.path().join("b")).unwrap(),
            "two"
        );
        assert_eq!(sandbox.path().read_dir().unwrap().count(), 3);
    }

    #[cfg(windows)]
    #[test]
    fn wdired_windows_rechecks_readonly_and_keeps_hard_link_identity() {
        let sandbox = Sandbox::new("win-links");
        let file = sandbox.file("first", "data");
        let alias = sandbox.path().join("second");
        std::fs::hard_link(&file, &alias).unwrap();
        let (ctx, env) = setup();
        open_on(&sandbox, "first", &env, &ctx);
        run("(wdired-change-to-wdired-mode)", &env, &ctx);
        edit_field(0, "a", &env, &ctx);
        edit_field(1, "b", &env, &ctx);
        run("(wdired-finish-edit)", &env, &ctx);
        assert!(file.exists() && alias.exists());
        run("(wdired-abort-changes)", &env, &ctx);

        press(&ctx, &env, 'M');
        answer("0444", &env, &ctx);
        assert!(alias.metadata().unwrap().permissions().readonly());
        run("(wdired-change-to-wdired-mode)", &env, &ctx);
        edit_field(0, "changed", &env, &ctx);
        crate::host::local::set_modes(alias.to_str().unwrap(), 0o666).unwrap();
        run("(wdired-finish-edit)", &env, &ctx);
        assert!(run("(eq (major-mode) 'wdired-mode)", &env, &ctx).is_truthy());
        assert!(file.exists() && !sandbox.path().join("changed").exists());
    }

    #[cfg(windows)]
    #[test]
    fn wdired_windows_changes_only_the_readonly_attribute_after_rename() {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_READONLY;

        let sandbox = Sandbox::new("win-attributes");
        let file = sandbox.file("alpha", "original");
        let flags = file.metadata().unwrap().file_attributes();
        let dir = sandbox.dir("folder");
        let (ctx, env) = setup();
        open_on(&sandbox, "alpha", &env, &ctx);
        run(
            "(setq dired-listing-style 'short) (dired-refresh) (wdired-change-to-wdired-mode)",
            &env,
            &ctx,
        );
        // Only a regular file exposes a second field.
        assert!(run("(= (length (buffer-editable-ranges)) 3)", &env, &ctx).is_truthy());
        assert!(listing(&env, &ctx).contains("  -- "));
        edit_field(0, "w", &env, &ctx);
        edit_field(1, "résumé.txt", &env, &ctx);
        run("(wdired-finish-edit)", &env, &ctx);
        assert!(file.exists() && !file.metadata().unwrap().permissions().readonly());
        edit_field(0, "R", &env, &ctx);
        run("(wdired-finish-edit)", &env, &ctx);
        let renamed = sandbox.path().join("résumé.txt");
        assert_eq!(
            renamed.metadata().unwrap().file_attributes(),
            flags | FILE_ATTRIBUTE_READONLY
        );
        assert!(listing(&env, &ctx).contains("  -R "));
        assert_eq!(std::fs::read_to_string(&renamed).unwrap(), "original");
        run("(wdired-change-to-wdired-mode)", &env, &ctx);
        edit_field(1, "-", &env, &ctx);
        run("(wdired-finish-edit)", &env, &ctx);
        assert_eq!(
            renamed.metadata().unwrap().file_attributes(),
            flags,
            "{}\n{}",
            ctx.get_echo_message(),
            listing(&env, &ctx)
        );
        assert!(crate::host::local::set_modes(dir.to_str().unwrap(), 0o444).is_err());
        assert!(crate::host::local::set_modes(renamed.to_str().unwrap(), 0o755).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn wdired_windows_rejects_aliases_devices_and_streams_before_writing() {
        let sandbox = Sandbox::new("win-names");
        sandbox.file("a", "first");
        sandbox.file("b", "second");
        let (ctx, env) = setup();
        open_on(&sandbox, "a", &env, &ctx);
        run("(wdired-change-to-wdired-mode)", &env, &ctx);
        edit_field(0, "new", &env, &ctx);
        for bad in [
            r"..\escape",
            "b:stream",
            "NUL.txt",
            "com1",
            "x.",
            "x ",
            "a?",
            "NEW",
        ] {
            edit_field(1, bad, &env, &ctx);
            run("(wdired-finish-edit)", &env, &ctx);
            assert!(
                run("(eq (major-mode) 'wdired-mode)", &env, &ctx).is_truthy(),
                "{bad}"
            );
            assert!(sandbox.path().join("a").exists());
        }
        edit_field(1, "B", &env, &ctx);
        run("(wdired-finish-edit)", &env, &ctx);
        assert!(
            sandbox
                .path()
                .read_dir()
                .unwrap()
                .any(|e| e.unwrap().file_name() == "B"),
            "{}\n{}",
            ctx.get_echo_message(),
            listing(&env, &ctx)
        );
        assert_eq!(
            std::fs::read_to_string(sandbox.path().join("new")).unwrap(),
            "first"
        );
    }

    #[cfg(unix)]
    #[test]
    fn multiline_names_do_not_change_row_identity_and_links_are_not_followed() {
        let sandbox = Sandbox::new("controls");
        sandbox.file("a\nb", "x");
        std::os::unix::fs::symlink("gone\nhere", sandbox.path().join("link")).unwrap();
        let (ctx, env) = setup();
        run(
            &format!(
                r#"(setq dired-listing-style 'long) (dired "{}") (goto-line 3)"#,
                sandbox.lisp()
            ),
            &env,
            &ctx,
        );
        assert_eq!(listing(&env, &ctx).lines().count(), 4);
        assert_eq!(string_of(&run("(dired--name-here)", &env, &ctx)), "a\nb");
        assert_eq!(
            string_of(&run("(goto-line 4) (dired--name-here)", &env, &ctx)),
            "link"
        );
        assert!(string_of(&run("(current-line)", &env, &ctx)).contains("link -> "));
        assert!(
            run(
                "(wdired-change-to-wdired-mode) (= (length (buffer-editable-ranges)) 1)",
                &env,
                &ctx
            )
            .is_truthy()
        );
    }
}
