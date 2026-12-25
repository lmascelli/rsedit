//! What is kept from one run to the next: the session file's lines, read back
//! as they were written; the recent files and the places, each path once and
//! newest first; the values kept by name; the tabs; and two editors, one
//! quitting and one starting, sharing a state directory.
//!
//! Design: `doc/architettura-editor.typ, <memoria>`.
#[cfg(test)]
mod tests {
    use crate::buffer::{BufferTrait, gap_buffer::GapBuffer};
    use crate::editor::session::{SESSION_FILE, Session};
    use crate::editor::{EditorState, create_global_env};
    use crate::managers::{History, PLACES_LIMIT, Visits};
    use crate::paths::DirError;
    use risp::{Env, EvalError, LispExp, Parser, eval};
    use std::path::PathBuf;
    use std::sync::Arc;

    type Ctx = EditorState<GapBuffer>;

    /// A directory of the test's own, holding the files it opens and, under
    /// `state`, the state directory.
    struct Sandbox(PathBuf);

    impl Sandbox {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("rsedit-session-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(dir.join("state")).expect("creating the sandbox");
            Sandbox(dir)
        }

        fn file(&self, name: &str, contents: &str) -> String {
            let path = self.0.join(name);
            std::fs::write(&path, contents).expect("writing a file");
            path.display().to_string()
        }

        fn state(&self) -> Result<PathBuf, DirError> {
            Ok(self.0.join("state"))
        }

        fn session_file(&self) -> PathBuf {
            self.0.join("state").join(SESSION_FILE)
        }
    }

    impl Drop for Sandbox {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn editor() -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        env.set_variable("frame-width".into(), LispExp::number(80.0));
        env.set_variable("frame-height".into(), LispExp::number(24.0));
        (ctx, env)
    }

    fn try_run(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> Result<LispExp<Ctx>, EvalError<Ctx>> {
        let ast = Parser::new(&format!("(progn {src})"))
            .next()
            .expect("the test must parse");
        eval(&ast, env.clone(), ctx)
    }

    fn run(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> LispExp<Ctx> {
        try_run(src, env, ctx).unwrap_or_else(|why| panic!("evaluating {src}: {why:?}"))
    }

    fn strings(values: &LispExp<Ctx>) -> Vec<String> {
        values
            .iter()
            .filter_map(|item| match item {
                LispExp::String(text) => Some(text.to_string()),
                _ => None,
            })
            .collect()
    }

    fn point(ctx: &Ctx) -> usize {
        ctx.with_current_buffer(|buf| buf.text.cursor_pos_1d())
    }

    fn open(path: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        run(&format!("(find-file {path:?})"), env, ctx);
    }

    fn load_registers(env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        run(include_str!("../../lisp/base/commands.lisp"), env, ctx);
        run(include_str!("../../lisp/base/debug.lisp"), env, ctx);
        run(&crate::tests::shipped::module_source("registers"), env, ctx);
    }

    #[test]
    fn registers_take_one_key_and_leave_the_kill_ring_alone() {
        let (ctx, env) = editor();
        load_registers(&env, &ctx);
        run(
            r#"(insert "α界β") (set-mark 1) (kill-new "kept")"#,
            &env,
            &ctx,
        );
        let keys = |text| {
            for event in crate::input::parse_key_sequence(text).unwrap() {
                ctx.handle_key_event(event, &env);
            }
        };
        keys("C-x r s a C-x r i a");
        assert!(
            run(r#"(equal (buffer-string) "α界β界β")"#, &env, &ctx).is_truthy(),
            "{}",
            ctx.get_echo_message()
        );
        assert!(run(r#"(equal (current-kill) "kept")"#, &env, &ctx).is_truthy());
        keys("C-x r i C-g");
        run(
            r#"(number-to-register 40 "A") (increment-register 2 "A") (insert-register "A")"#,
            &env,
            &ctx,
        );
        assert!(run(r#"(equal (buffer-string) "α界β界β42")"#, &env, &ctx).is_truthy());
        run("(list-registers)", &env, &ctx);
        assert!(run("(buffer-read-only-p)", &env, &ctx).is_truthy());
    }

    #[test]
    fn registers_rectangles_do_not_replace_the_killed_block() {
        let (ctx, env) = editor();
        load_registers(&env, &ctx);
        run(
            r#"(insert "abcd\nefgh") (set-mark 0) (goto-char 6) (copy-rectangle-as-kill)
            (set-mark 1) (goto-char 8) (copy-rectangle-to-register "r")
            (goto-char 0) (insert-register "r")"#,
            &env,
            &ctx,
        );
        assert!(run(r#"(equal (buffer-string) "bcabcd\nfgefgh")"#, &env, &ctx).is_truthy());
        assert!(run(r#"(equal (killed-rectangle) '("a" "e"))"#, &env, &ctx).is_truthy());
    }

    #[test]
    fn registers_and_bookmarks_follow_edits_and_renames_and_free_old_markers() {
        let (ctx, env) = editor();
        load_registers(&env, &ctx);
        run(
            r#"(buffer-create "notes") (switch-to-buffer "notes") (insert "abcd")
            (goto-char 2) (point-to-register "b") (bookmark-set "a b")
            (setq previous (nth 3 (car registers--slots)))
            (goto-char 0) (insert "α") (rename-buffer "later")
            (switch-to-buffer "*scratch*") (jump-to-register "b")"#,
            &env,
            &ctx,
        );
        assert_eq!(ctx.get_current_buffer_name(), "later");
        assert_eq!(point(&ctx), 3);
        run(
            r#"(number-to-register 7 "b") (bookmark-rename "a b" "with space")
            (list-bookmarks) (registers--visit)"#,
            &env,
            &ctx,
        );
        assert_eq!(ctx.get_current_buffer_name(), "later");
        assert_eq!(point(&ctx), 3);
        assert!(run("(marker-position previous)", &env, &ctx).is_nil());
        run(r#"(bookmark-delete "with space")"#, &env, &ctx);
        assert!(run("registers--bookmarks", &env, &ctx).is_nil());
    }

    #[test]
    fn bookmarks_can_be_set_and_visited_from_the_keyboard_with_completion() {
        let (ctx, env) = editor();
        load_registers(&env, &ctx);
        run(
            &crate::tests::shipped::module_source("completion"),
            &env,
            &ctx,
        );
        run(
            r#"(insert "abc") (bookmark-set "other") (goto-char 1)"#,
            &env,
            &ctx,
        );
        let keys = |text| {
            for event in crate::input::parse_key_sequence(text).unwrap() {
                ctx.handle_key_event(event, &env);
            }
        };
        keys("C-x r m");
        run(r#"(insert "here") (minibuffer-confirm)"#, &env, &ctx);
        run("(goto-char 0)", &env, &ctx);
        keys("C-x r b <tab> <ret> <ret>");
        assert_eq!(ctx.get_current_buffer_name(), "*scratch*");
        assert_eq!(point(&ctx), 1, "{}", ctx.get_echo_message());
    }

    #[test]
    fn registers_cannot_overwrite_an_unrelated_buffer_and_respect_read_only() {
        let (ctx, env) = editor();
        load_registers(&env, &ctx);
        run(
            r#"(buffer-create "*Registers*") (switch-to-buffer "*Registers*")
                 (insert "personal") (number-to-register 17 "a")
                 (set-buffer-read-only t) (insert-register "a")"#,
            &env,
            &ctx,
        );
        assert!(try_run("(list-registers)", &env, &ctx).is_err());
        assert!(run(r#"(equal (buffer-string) "personal")"#, &env, &ctx).is_truthy());
    }

    #[test]
    fn bookmarks_reopen_files_and_do_not_create_a_missing_target() {
        let sandbox = Sandbox::new("bookmark-reopen");
        let file = sandbox.file("old.txt", "12345");
        let (ctx, env) = editor();
        load_registers(&env, &ctx);
        open(&file, &env, &ctx);
        run(
            r#"(goto-char 4) (bookmark-set "here") (goto-char 0)
              (kill-buffer "old.txt") (bookmark-jump "here")"#,
            &env,
            &ctx,
        );
        crate::tests::file_io_tests::settle(&ctx, &env);
        assert_eq!(ctx.get_current_buffer_name(), "old.txt");
        assert_eq!(point(&ctx), 4);
        run(r#"(kill-buffer "old.txt")"#, &env, &ctx);
        std::fs::remove_file(&file).unwrap();
        run(r#"(bookmark-jump "here")"#, &env, &ctx);
        assert!(!ctx.has_buffer("old.txt"));
        assert!(ctx.get_echo_message().contains("no longer exists"));
    }

    #[test]
    fn bookmarks_round_trip_through_the_session_but_register_text_does_not() {
        let sandbox = Sandbox::new("bookmarks");
        let file = sandbox.file("note.txt", "一二三四");
        let (ctx, env) = editor();
        load_registers(&env, &ctx);
        open(&file, &env, &ctx);
        run(
            r#"(goto-char 2) (bookmark-set "spot") (goto-char 0) (insert "A")
            (set-mark 0) (copy-to-register "k") (goto-char 0)"#,
            &env,
            &ctx,
        );
        assert!(ctx.save_session(&env, sandbox.state()));
        let (ctx, env) = editor();
        load_registers(&env, &ctx);
        assert!(ctx.load_session(&env, sandbox.state()));
        open(&file, &env, &ctx);
        run(r#"(goto-char 0) (bookmark-jump "spot")"#, &env, &ctx);
        assert_eq!(point(&ctx), 3);
        assert!(run("registers--slots", &env, &ctx).is_nil());
        run(r#"(bookmark-delete "spot")"#, &env, &ctx);
        assert!(run("(session-value 'registers-bookmarks)", &env, &ctx).is_nil());
    }

    /// Open a prompt, type TEXT into it, and press Return.
    fn answer(prompt: &str, text: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        run(
            &format!(r#"(minibuffer-read "{prompt}" nil nil nil)"#),
            env,
            ctx,
        );
        ctx.with_current_buffer_mut(|buf| {
            for c in text.chars() {
                buf.text.insert(c);
            }
        });
        run("(minibuffer-confirm)", env, ctx);
    }

    fn logged(ctx: &Ctx, needle: &str) -> bool {
        ctx.get_logs().iter().any(|line| line.contains(needle))
    }

    // ----------------------------------------------------------------
    // The file's lines
    // ----------------------------------------------------------------

    #[test]
    fn what_is_written_reads_back_the_same_even_with_tabs_newlines_and_backslashes() {
        let session = Session {
            history: vec![
                ("M-x".into(), vec!["find-file".into(), "grep".into()]),
                (
                    "Eval: ".into(),
                    vec!["(insert \"a\\tb\")".into(), "line one\nline two\r".into()],
                ),
                ("key\twith a tab".into(), vec!["C:\\path\\".into()]),
            ],
            recent: vec!["/home/me/a file.txt".into(), "/tmp/b\\c".into()],
            places: vec![("/home/me/a file.txt".into(), 42)],
            values: [
                ("my-sort".into(), "date".into()),
                ("my\tnotes".into(), "(\"a\\tb\" \"line\\none\")".into()),
            ]
            .into(),
        };
        let text = session.render();
        assert_eq!(
            text.lines().count(),
            1 + 5 + 2 + 1 + 2,
            "a header, then one line per answer, file, place and value:\n{text}"
        );
        assert_eq!(Session::parse(&text), Some((session, 0)));
    }

    #[test]
    fn a_file_without_the_header_is_not_read() {
        assert_eq!(Session::parse(""), None);
        assert_eq!(Session::parse("recent\t/a\n"), None);
        assert_eq!(Session::parse("rsedit-session 2\nrecent\t/a\n"), None);
    }

    #[test]
    fn lines_not_understood_are_counted_and_left_out() {
        let text = "rsedit-session 1\n\
                    recent\t/a\n\
                    place\t/a\tnot-a-number\n\
                    something-newer\tx\n\
                    \n\
                    history\tM-x\n\
                    value\tmy-sort\n\
                    place\t/a\t7\r\n";
        let (session, skipped) = Session::parse(text).expect("the header is right");
        assert_eq!(
            skipped, 4,
            "the bad place, the unknown kind, the short history, the value without one"
        );
        assert!(session.values.is_empty());
        assert_eq!(session.recent, vec!["/a".to_string()]);
        assert_eq!(session.places, vec![("/a".to_string(), 7)]);
        assert!(session.history.is_empty());
    }

    // ----------------------------------------------------------------
    // The compartments
    // ----------------------------------------------------------------

    #[test]
    fn answers_read_back_come_after_those_given_in_this_run() {
        let mut history = History::default();
        history.remember("M-x", "typed-now", 100);
        history.restore("M-x", vec!["older".into(), "".into(), "oldest".into()], 3);
        assert_eq!(
            history.entries("M-x"),
            vec!["typed-now", "older", "oldest"],
            "the empty answer is left out, as a prompt leaves it out"
        );
        history.restore("Find file: ", vec!["a".into(), "b".into()], 1);
        assert_eq!(
            history.entries("Find file: "),
            vec!["a"],
            "capped at the limit"
        );
        history.restore("never", vec!["x".into()], 0);
        assert!(history.rings().iter().all(|(key, _)| key != "never"));
    }

    #[test]
    fn the_rings_are_listed_in_the_order_of_their_keys() {
        let mut history = History::default();
        history.remember("b", "1", 10);
        history.remember("a", "2", 10);
        let keys: Vec<String> = history.rings().into_iter().map(|(key, _)| key).collect();
        assert_eq!(keys, vec!["a", "b"]);
    }

    #[test]
    fn a_file_visited_again_moves_to_the_front_and_is_listed_once() {
        let mut visits = Visits::default();
        visits.visited("/a", 3);
        visits.visited("/b", 3);
        visits.visited("/a", 3);
        assert_eq!(visits.recent(), vec!["/a", "/b"]);
        visits.visited("/c", 3);
        visits.visited("/d", 3);
        assert_eq!(visits.recent(), vec!["/d", "/c", "/a"], "the oldest goes");
    }

    #[test]
    fn a_place_at_the_start_is_forgotten_rather_than_kept() {
        let mut visits = Visits::default();
        visits.left_at("/a", 10);
        assert_eq!(visits.place("/a"), Some(10));
        visits.left_at("/a", 0);
        assert_eq!(visits.place("/a"), None);
    }

    #[test]
    fn the_places_are_capped_the_oldest_going_first() {
        let mut visits = Visits::default();
        for n in 0..=PLACES_LIMIT {
            visits.left_at(&format!("/{n}"), 1);
        }
        assert_eq!(visits.places().len(), PLACES_LIMIT);
        assert_eq!(visits.place("/0"), None);
        assert_eq!(visits.place(&format!("/{PLACES_LIMIT}")), Some(1));
    }

    #[test]
    fn what_is_read_back_does_not_replace_what_this_run_knows() {
        let mut visits = Visits::default();
        visits.visited("/now", 10);
        visits.left_at("/now", 5);
        visits.restore(
            vec!["/old".into(), "/now".into()],
            vec![("/now".into(), 99), ("/old".into(), 3)],
            10,
        );
        assert_eq!(visits.recent(), vec!["/now", "/old"]);
        assert_eq!(visits.place("/now"), Some(5));
        assert_eq!(visits.place("/old"), Some(3));
    }

    #[test]
    fn a_value_is_news_only_when_another_editor_changed_it_and_this_one_did_not() {
        let session = |values: &[(&str, &str)]| Session {
            values: values
                .iter()
                .map(|(name, text)| (name.to_string(), text.to_string()))
                .collect(),
            ..Session::default()
        };
        let base = session(&[("kept", "1"), ("changed-there", "1"), ("changed-both", "1")]);
        let ours = session(&[("kept", "1"), ("changed-there", "1"), ("changed-both", "3")]);
        let theirs = session(&[
            ("kept", "1"),
            ("changed-there", "2"),
            ("changed-both", "2"),
            ("added-there", "4"),
        ]);
        assert_eq!(
            Session::news(&theirs, &base, &ours).values,
            session(&[("added-there", "4"), ("changed-there", "2")]).values
        );
        let forgotten_here = session(&[]);
        assert!(
            Session::news(&base, &base, &forgotten_here).is_empty(),
            "a value forgotten here does not come back from the file as it was"
        );
    }

    // ----------------------------------------------------------------
    // Within one run
    // ----------------------------------------------------------------

    #[test]
    fn a_value_kept_is_read_back_unevaluated() {
        let (ctx, env) = editor();
        let kept = run(
            r#"(set-session-value 'my-list '(a (+ 1 2) "b\"c" [1 2.5]))"#,
            &env,
            &ctx,
        );
        assert_eq!(kept.iter().count(), 4, "the value itself comes back");
        assert!(
            run(
                r#"(equal (session-value 'my-list) '(a (+ 1 2) "b\"c" [1 2.5]))"#,
                &env,
                &ctx
            )
            .is_truthy()
        );
        assert!(
            run("(eq (car (session-value \"my-list\")) 'a)", &env, &ctx).is_truthy(),
            "a string names what the symbol names"
        );
    }

    #[test]
    fn a_name_with_no_value_gives_the_default_and_nil_forgets_one() {
        let (ctx, env) = editor();
        assert!(run("(session-value 'my-missing)", &env, &ctx).is_nil());
        assert!(run("(eq (session-value 'my-missing 'none) 'none)", &env, &ctx).is_truthy());
        run("(set-session-value 'my-count 3)", &env, &ctx);
        assert!(run("(= (session-value 'my-count 0) 3)", &env, &ctx).is_truthy());
        assert!(run("(set-session-value 'my-count nil)", &env, &ctx).is_nil());
        assert!(run("(eq (session-value 'my-count 'none) 'none)", &env, &ctx).is_truthy());
    }

    #[test]
    fn a_value_with_no_read_syntax_is_refused_and_what_was_kept_stays() {
        let (ctx, env) = editor();
        run("(set-session-value 'my-hook 1)", &env, &ctx);
        match try_run(
            "(set-session-value 'my-hook (list 1 (lambda () 2)))",
            &env,
            &ctx,
        ) {
            Err(EvalError::Signal { symbol, data }) => {
                assert!(matches!(symbol, LispExp::Symbol(name) if &*name == "wrong-type-argument"));
                assert!(
                    matches!(data.iter().next(), Some(LispExp::Symbol(name)) if &*name == "readablep")
                );
            }
            other => panic!("expected wrong-type-argument, got {other:?}"),
        }
        assert!(run("(= (session-value 'my-hook) 1)", &env, &ctx).is_truthy());
        assert!(
            run(
                "(condition-case nil (set-session-value 'my-hook (lambda () 2)) \
                 (wrong-type-argument 'refused))",
                &env,
                &ctx
            )
            .is_truthy()
        );
    }

    #[test]
    fn recent_files_lists_what_was_opened_newest_first() {
        let sandbox = Sandbox::new("recent");
        let a = sandbox.file("a.txt", "a");
        let b = sandbox.file("b.txt", "b");
        let (ctx, env) = editor();
        open(&a, &env, &ctx);
        open(&b, &env, &ctx);
        assert_eq!(
            strings(&run("(recent-files)", &env, &ctx)),
            vec![b.clone(), a.clone()]
        );
        open(&a, &env, &ctx);
        assert_eq!(
            strings(&run("(recent-files)", &env, &ctx)),
            vec![a, b],
            "going back to a file open already counts as a visit"
        );
    }

    #[test]
    fn a_new_file_and_one_written_under_a_new_name_are_recent_files_too() {
        let sandbox = Sandbox::new("written");
        let new = sandbox.0.join("new.txt").display().to_string();
        let copy = sandbox.0.join("copy.txt").display().to_string();
        let (ctx, env) = editor();
        open(&new, &env, &ctx);
        run(&format!("(write-file {copy:?})"), &env, &ctx);
        assert_eq!(strings(&run("(recent-files)", &env, &ctx)), vec![copy, new]);
    }

    #[test]
    fn recent_files_length_caps_the_list() {
        let sandbox = Sandbox::new("length");
        let a = sandbox.file("a.txt", "a");
        let b = sandbox.file("b.txt", "b");
        let (ctx, env) = editor();
        run("(setq recent-files-length 1)", &env, &ctx);
        open(&a, &env, &ctx);
        open(&b, &env, &ctx);
        assert_eq!(strings(&run("(recent-files)", &env, &ctx)), vec![b]);
    }

    #[test]
    fn clear_recent_files_forgets_the_list_and_says_whether_there_was_one() {
        let sandbox = Sandbox::new("clear");
        let a = sandbox.file("a.txt", "a");
        let (ctx, env) = editor();
        open(&a, &env, &ctx);
        assert!(run("(clear-recent-files)", &env, &ctx).is_truthy());
        assert!(run("(recent-files)", &env, &ctx).is_nil());
        assert!(run("(clear-recent-files)", &env, &ctx).is_nil());
    }

    #[test]
    fn a_file_closed_and_opened_again_opens_where_point_was() {
        let sandbox = Sandbox::new("closed");
        let a = sandbox.file("a.txt", "one\ntwo\nthree\n");
        let (ctx, env) = editor();
        open(&a, &env, &ctx);
        run("(goto-char 6)", &env, &ctx);
        run(r#"(close-buffer "a.txt")"#, &env, &ctx);
        open(&a, &env, &ctx);
        assert_eq!(point(&ctx), 6);
    }

    #[test]
    fn the_window_shows_the_line_point_was_put_back_on() {
        let sandbox = Sandbox::new("shown");
        let text: String = (1..=200).map(|n| format!("line {n}\n")).collect();
        let a = sandbox.file("a.txt", &text);
        let (ctx, env) = editor();
        open(&a, &env, &ctx);
        run("(goto-line 150)", &env, &ctx);
        run(r#"(close-buffer "a.txt")"#, &env, &ctx);
        open(&a, &env, &ctx);
        let shown = ctx.snapshot(&env, 80, 24).views[0].lines.clone();
        assert!(
            shown.iter().any(|line| line.trim_end() == "line 150"),
            "{shown:?}"
        );
    }

    #[test]
    fn with_save_place_off_a_file_opens_at_its_start() {
        let sandbox = Sandbox::new("no-place");
        let a = sandbox.file("a.txt", "one\ntwo\nthree\n");
        let (ctx, env) = editor();
        run("(setq save-place nil)", &env, &ctx);
        open(&a, &env, &ctx);
        run("(goto-char 6)", &env, &ctx);
        run(r#"(close-buffer "a.txt")"#, &env, &ctx);
        open(&a, &env, &ctx);
        assert_eq!(point(&ctx), 0);
    }

    #[test]
    fn find_file_hook_sees_point_where_the_file_was_left() {
        let sandbox = Sandbox::new("hook");
        let a = sandbox.file("a.txt", "one\ntwo\nthree\n");
        let (ctx, env) = editor();
        open(&a, &env, &ctx);
        run("(goto-char 6)", &env, &ctx);
        run(r#"(close-buffer "a.txt")"#, &env, &ctx);
        run(
            r#"(defvar seen nil)
               (defun note-point () (setq seen (point)))
               (add-hook nil "find-file-hook" 'note-point)"#,
            &env,
            &ctx,
        );
        open(&a, &env, &ctx);
        assert_eq!(run("seen", &env, &ctx), LispExp::number(6.0));
    }

    // ----------------------------------------------------------------
    // From one run to the next
    // ----------------------------------------------------------------

    #[test]
    fn the_next_run_has_the_answers_the_recent_files_and_the_places() {
        let sandbox = Sandbox::new("next-run");
        let a = sandbox.file("a.txt", "one\ntwo\nthree\n");
        let b = sandbox.file("b.txt", "bee\n");
        {
            let (ctx, env) = editor();
            answer("Colour:", "blue", &env, &ctx);
            answer("Colour:", "green", &env, &ctx);
            open(&a, &env, &ctx);
            run("(goto-char 8)", &env, &ctx);
            open(&b, &env, &ctx);
            assert!(ctx.save_session(&env, sandbox.state()));
        }
        let (ctx, env) = editor();
        assert!(ctx.load_session(&env, sandbox.state()));
        assert_eq!(
            strings(&run(r#"(minibuffer-history "Colour:")"#, &env, &ctx)),
            vec!["green", "blue"]
        );
        assert_eq!(
            strings(&run("(recent-files)", &env, &ctx)),
            vec![b, a.clone()]
        );
        open(&a, &env, &ctx);
        assert_eq!(
            point(&ctx),
            8,
            "a buffer still open at exit has its place kept"
        );
    }

    #[test]
    fn the_next_run_has_the_values_kept() {
        let sandbox = Sandbox::new("values");
        {
            let (ctx, env) = editor();
            run(
                r#"(set-session-value 'my-roots '("/a dir/with\ttab" "/b\nline" "q\"uote"))
                   (set-session-value "my-sort" 'date)
                   (set-session-value 'my-gone 1)
                   (set-session-value 'my-gone nil)"#,
                &env,
                &ctx,
            );
            assert!(ctx.save_session(&env, sandbox.state()));
        }
        let written = std::fs::read_to_string(sandbox.session_file()).unwrap_or_default();
        assert!(written.contains("value\tmy-sort\tdate\n"), "{written:?}");
        assert!(!written.contains("my-gone"), "{written:?}");
        let (ctx, env) = editor();
        assert!(ctx.load_session(&env, sandbox.state()));
        assert!(
            run(
                r#"(equal (session-value 'my-roots) '("/a dir/with\ttab" "/b\nline" "q\"uote"))"#,
                &env,
                &ctx
            )
            .is_truthy()
        );
        assert!(run("(eq (session-value 'my-sort) 'date)", &env, &ctx).is_truthy());
    }

    /// The tabs, in the order of the bar, the selected one between brackets.
    fn tab_bar(env: &Arc<Env<Ctx>>, ctx: &Ctx) -> String {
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

    fn desktop(sandbox: &Sandbox) -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = editor();
        load_registers(&env, &ctx);
        for module in ["winner", "desktop"] {
            run(&crate::tests::shipped::module_source(module), &env, &ctx);
        }
        ctx.load_session(&env, sandbox.state());
        ctx.start_session_saver(&env, sandbox.state());
        (ctx, env)
    }

    #[test]
    fn desktop_manual_tabs_retain_order_metadata_selection_and_hidden_trees() {
        let sandbox = Sandbox::new("desk-tabs");
        {
            let (ctx, env) = desktop(&sandbox);
            run(
                r#"(tab-new "app") (tab-put 'project-root "/src/app/")
                   (tab-put 'note '(1 "two" three))
                   (tab-put 'unreadable (lambda () 1))
                   (tab-new "lib") (tab-move -2) (split-window-below)
                   (tab-select "app") (split-window-right 27) (other-window)
                   (desktop-save "work") (tab-rename "changed") (desktop-save)"#,
                &env,
                &ctx,
            );
            assert!(ctx.save_session(&env, sandbox.state()));
            assert!(
                !std::fs::read_to_string(sandbox.session_file())
                    .unwrap()
                    .contains("value\ttabs\t")
            );
        }
        let (ctx, env) = desktop(&sandbox);
        assert_eq!(tab_bar(&env, &ctx), "[1]");
        assert!(run(r#"(desktop-read "work")"#, &env, &ctx).is_truthy());
        assert_eq!(tab_bar(&env, &ctx), "lib 1 [app]");
        assert_eq!(ctx.window_count(), 2);
        assert!(
            run(
                "(equal (selected-window) (nth 1 (window-list)))",
                &env,
                &ctx
            )
            .is_truthy()
        );
        assert_eq!(
            run("(tab-get 'project-root)", &env, &ctx),
            LispExp::string("/src/app/".into())
        );
        assert!(run(r#"(equal (tab-get 'note) '(1 "two" three))"#, &env, &ctx).is_truthy());
        assert!(run("(tab-get 'unreadable)", &env, &ctx).is_nil());
        assert!(run("(winner-undo)", &env, &ctx).is_nil());
        run(r#"(tab-select "lib")"#, &env, &ctx);
        assert_eq!(ctx.window_count(), 2);
        let (next, e) = desktop(&sandbox);
        run("(desktop-read)", &e, &next);
        assert_eq!(tab_bar(&e, &next), "lib 1 [changed]");
    }

    #[test]
    fn a_desktop_file_read_while_a_prompt_is_open_is_found_at_its_place() {
        // The window behind the prompt gets its file, and the prompt keeps the
        // keyboard; closed, it leaves point where the desktop had it.
        let sandbox = Sandbox::new("desk-prompt");
        let a = sandbox.file("a.txt", "one\ntwo\nthree\n");
        {
            let (ctx, env) = desktop(&sandbox);
            open(&a, &env, &ctx);
            run("(goto-char 8) (desktop-save)", &env, &ctx);
        }
        let (ctx, env) = desktop(&sandbox);
        run("(setq save-place nil) (desktop-read)", &env, &ctx);
        assert!(ctx.get_current_buffer_name().starts_with("*Desktop "));
        run(r#"(minibuffer-read "P:" nil nil nil)"#, &env, &ctx);
        crate::tests::file_io_tests::settle(&ctx, &env);
        assert_eq!(ctx.get_current_buffer_name(), "*Minibuffer*");

        run("(minibuffer-cancel)", &env, &ctx);
        assert_eq!(ctx.get_current_buffer_name(), "a.txt");
        assert_eq!(point(&ctx), 8);
    }

    #[test]
    fn desktop_confirmation_and_legacy_import_preserve_modified_buffers() {
        let sandbox = Sandbox::new("desk-legacy");
        std::fs::write(
            sandbox.session_file(),
            "rsedit-session 1\nvalue\ttabs\t((\"old\" t nil))\n",
        )
        .unwrap();
        let (ctx, env) = desktop(&sandbox);
        assert_eq!(tab_bar(&env, &ctx), "[1]");
        run(
            r#"(tab-new "mine") (insert "personal") (desktop-import-tabs)"#,
            &env,
            &ctx,
        );
        let key = |key| {
            ctx.handle_key_event(
                crate::input::parse_key_sequence(key).unwrap()[0].clone(),
                &env,
            )
        };
        key("C-g");
        assert_eq!(tab_bar(&env, &ctx), "1 [mine]");
        run("(desktop-import-tabs)", &env, &ctx);
        key("y");
        assert_eq!(tab_bar(&env, &ctx), "[old]");
        assert!(run(r#"(equal (buffer-string) "personal")"#, &env, &ctx).is_truthy());
        assert!(ctx.with_current_buffer(|b| b.is_modified));
    }

    #[test]
    fn desktop_rejects_unknown_versions_bad_names_and_invalid_layouts_before_changes() {
        let sandbox = Sandbox::new("desk-invalid");
        let (ctx, env) = desktop(&sandbox);
        run("(desktop-save)", &env, &ctx);
        let path = sandbox.0.join("state/desktops/default");
        for text in [
            "rsedit-desktop 99\nnil",
            "rsedit-desktop 1\n((bad) nil)",
            "rsedit-desktop 1\n(",
        ] {
            std::fs::write(&path, text).unwrap();
            assert!(try_run("(desktop-read)", &env, &ctx).is_err());
            assert_eq!(tab_bar(&env, &ctx), "[1]");
            assert_eq!(ctx.window_count(), 1);
        }
        assert!(try_run(r#"(desktop-save "../session")"#, &env, &ctx).is_err());
    }

    #[test]
    fn desktop_views_reopen_independent_of_place_and_defer_hidden_files() {
        let sandbox = Sandbox::new("desk-views");
        let a = sandbox.file("main.rs", "αβγδεζηθ");
        let b = sandbox.file("later.txt", "deferred");
        {
            let (ctx, env) = desktop(&sandbox);
            open(&b, &env, &ctx);
            open(&a, &env, &ctx);
            run("(goto-char 2) (split-window-right)", &env, &ctx);
            ctx.snapshot(&env, 80, 24);
            run("(other-window) (goto-char 6) (desktop-save)", &env, &ctx);
        }
        let (ctx, env) = desktop(&sandbox);
        run("(setq save-place nil) (desktop-read)", &env, &ctx);
        crate::tests::file_io_tests::settle(&ctx, &env);
        assert_eq!(
            ctx.get_current_buffer_name(),
            "main.rs",
            "{:?}",
            ctx.get_logs()
        );
        assert_eq!(point(&ctx), 6);
        run("(other-window)", &env, &ctx);
        assert_eq!(point(&ctx), 2);
        assert!(!ctx.has_buffer("later.txt"));
        ctx.next_redraw_in(&env, &ctx.snapshot(&env, 80, 24));
        wait(&ctx, &env, std::time::Duration::from_millis(200));
        assert!(ctx.has_buffer("later.txt"), "{:?}", ctx.get_logs());
        assert_eq!(ctx.get_current_buffer_name(), "main.rs");
    }

    #[test]
    fn desktop_missing_files_can_be_retried_without_stealing_focus() {
        let sandbox = Sandbox::new("desk-missing");
        let file = sandbox.file("absent.txt", "abc");
        {
            let (ctx, env) = desktop(&sandbox);
            open(&file, &env, &ctx);
            run("(desktop-save)", &env, &ctx);
        }
        std::fs::remove_file(&file).unwrap();
        let (ctx, env) = desktop(&sandbox);
        run("(desktop-read)", &env, &ctx);
        crate::tests::file_io_tests::settle(&ctx, &env);
        assert!(!ctx.has_buffer("absent.txt"));
        assert!(!std::path::Path::new(&file).exists());
        assert!(
            run("desktop--failed", &env, &ctx).is_truthy(),
            "{:?}",
            ctx.get_logs()
        );
        sandbox.file("absent.txt", "abc");
        run(
            r#"(desktop-retry) (switch-to-buffer "*scratch*") (insert "mine")"#,
            &env,
            &ctx,
        );
        crate::tests::file_io_tests::settle(&ctx, &env);
        assert_eq!(ctx.get_current_buffer_name(), "*scratch*");
        assert!(ctx.has_buffer("absent.txt"));
        assert!(run(r#"(equal (buffer-string) "mine")"#, &env, &ctx).is_truthy());
    }

    #[test]
    fn desktop_hooks_are_independent_and_a_cancelled_read_protects_the_previous_save() {
        let sandbox = Sandbox::new("desk-hooks");
        let (ctx, env) = desktop(&sandbox);
        // Both hooks may be enabled before the first desktop exists.
        run(
            r#"(add-hook nil "editor-startup-hook" 'desktop-read)"#,
            &env,
            &ctx,
        );
        ctx.finish_startup(&env, &[]);
        assert!(run("(desktop-read)", &env, &ctx).is_nil());
        run(
            r#"(tab-new "source") (add-hook nil "kill-editor-hook" 'desktop-save)"#,
            &env,
            &ctx,
        );
        let path = sandbox.0.join("state/desktops/default");
        assert!(!path.exists());
        ctx.exit(&env, std::time::Duration::from_secs(1));
        let before = std::fs::read(&path).unwrap();
        let (next, e) = desktop(&sandbox);
        run(
            r#"(add-hook nil "editor-startup-hook" 'desktop-read)"#,
            &e,
            &next,
        );
        next.finish_startup(&e, &[]);
        assert_eq!(tab_bar(&e, &next), "1 [source]");
        run(
            r#"(tab-rename "edited") (add-hook nil "kill-editor-hook" 'desktop-save)
               (desktop-read)"#,
            &e,
            &next,
        );
        next.handle_key_event(
            crate::input::parse_key_sequence("n").unwrap()[0].clone(),
            &e,
        );
        assert_eq!(tab_bar(&e, &next), "1 [edited]");
        next.exit(&e, std::time::Duration::from_secs(1));
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }

    #[test]
    fn desktop_winner_history_is_bounded_and_can_be_disabled() {
        let sandbox = Sandbox::new("desk-winner");
        let (ctx, env) = desktop(&sandbox);
        run(
            "(setq winner-history-size 1) (split-window-below) (split-window-right)",
            &env,
            &ctx,
        );
        assert!(run("(winner-undo)", &env, &ctx).is_truthy());
        assert_eq!(ctx.window_count(), 2);
        assert!(run("(winner-undo)", &env, &ctx).is_nil());
        run(
            "(winner-mode -1) (delete-other-windows) (winner-mode 1)",
            &env,
            &ctx,
        );
        assert!(run("(winner-undo)", &env, &ctx).is_nil());
        assert!(run("(winner-redo)", &env, &ctx).is_nil());
    }

    #[test]
    fn desktop_restores_window_scroll_after_resize_and_skips_temporary_windows() {
        let sandbox = Sandbox::new("desk-scroll");
        let (ctx, env) = desktop(&sandbox);
        run(
            "(split-window-right) (other-window) (split-window-below)",
            &env,
            &ctx,
        );
        let id = ctx.get_focused_window_id();
        ctx.windows_mut(|ws| {
            let w = ws.root_mut().window_mut(id).unwrap();
            w.scroll_x = 12;
            w.scroll_y = 33;
        });
        run(
            r#"(buffer-create "strip") (display-buffer-at-bottom "strip" 2)
               (setq saved (window-state-get)) (delete-window (nth 3 (window-list)))
               (delete-other-windows)"#,
            &env,
            &ctx,
        );
        ctx.snapshot(&env, 110, 30);
        assert!(run("(window-state-put saved)", &env, &ctx).is_truthy());
        assert_eq!(ctx.window_count(), 3);
        ctx.windows(|ws| {
            let w = ws.root().window(ws.focused()).unwrap();
            assert_eq!((w.scroll_x, w.scroll_y), (12, 33));
        });
        assert!(run("(equal saved (window-state-get))", &env, &ctx).is_truthy());
    }

    #[test]
    fn desktop_loading_an_existing_file_preserves_its_modified_buffer() {
        let sandbox = Sandbox::new("desk-edits");
        let file = sandbox.file("data.txt", "a");
        let (ctx, env) = desktop(&sandbox);
        open(&file, &env, &ctx);
        run(
            r#"(desktop-save) (insert "extra") (split-window-below) (desktop-read)"#,
            &env,
            &ctx,
        );
        ctx.handle_key_event(
            crate::input::parse_key_sequence("y").unwrap()[0].clone(),
            &env,
        );
        assert_eq!(ctx.window_count(), 1);
        assert!(ctx.with_current_buffer(|b| b.is_modified));
        assert!(run(r#"(equal (buffer-string) "extraa")"#, &env, &ctx).is_truthy());
        assert_eq!(std::fs::read_to_string(file).unwrap(), "a");
    }

    #[test]
    fn desktop_session_switches_cover_all_sixteen_combinations() {
        for mask in 0..16 {
            let sandbox = Sandbox::new(&format!("flags-{mask}"));
            let file = sandbox.file("note.txt", "abcde");
            let (ctx, env) = editor();
            load_registers(&env, &ctx);
            for (bit, key) in [
                "save-history",
                "save-recent-files",
                "save-place",
                "save-bookmarks",
            ]
            .iter()
            .enumerate()
            {
                env.set_variable((*key).into(), LispExp::boolean(mask & (1 << bit) != 0));
            }
            answer("Colour:", "violet", &env, &ctx);
            open(&file, &env, &ctx);
            run(r#"(goto-char 3) (bookmark-set "spot")"#, &env, &ctx);
            assert!(ctx.save_session(&env, sandbox.state()));
            let saved = Session::parse(&std::fs::read_to_string(sandbox.session_file()).unwrap())
                .unwrap()
                .0;
            assert_eq!(!saved.history.is_empty(), mask & 1 != 0);
            assert_eq!(!saved.recent.is_empty(), mask & 2 != 0);
            assert_eq!(!saved.places.is_empty(), mask & 4 != 0);
            assert_eq!(
                saved.values.contains_key("registers-bookmarks"),
                mask & 8 != 0
            );
            assert!(run("(recent-files)", &env, &ctx).is_truthy());
            assert!(run("registers--bookmarks", &env, &ctx).is_truthy());
        }
    }

    #[test]
    fn desktop_window_registers_follow_renames_and_reject_reused_names() {
        let sandbox = Sandbox::new("desk-registers");
        let (ctx, env) = desktop(&sandbox);
        run(
            r#"(buffer-create "a") (switch-to-buffer "a") (split-window-right)
               (window-configuration-to-register "w") (rename-buffer "later")
               (delete-other-windows) (jump-to-register "w")"#,
            &env,
            &ctx,
        );
        assert_eq!(ctx.window_count(), 2);
        assert_eq!(ctx.get_current_buffer_name(), "later");
        run(
            r#"(kill-buffer "later") (buffer-create "later") (delete-other-windows) (jump-to-register "w")"#,
            &env,
            &ctx,
        );
        assert_eq!(ctx.window_count(), 1);
        assert_eq!(ctx.get_current_buffer_name(), "*scratch*");
    }

    #[test]
    fn desktop_writable_state_round_trips_and_rejects_invalid_trees() {
        let sandbox = Sandbox::new("desk-state");
        let (ctx, env) = desktop(&sandbox);
        run(
            "(split-window-right 17) (other-window) (split-window-below) (setq state (window-state-get)) (delete-other-windows)",
            &env,
            &ctx,
        );
        assert!(
            run(
                "(window-state-put (read (prin1-to-string state)))",
                &env,
                &ctx
            )
            .is_truthy()
        );
        assert_eq!(ctx.window_count(), 3);
        assert!(run("(equal state (window-state-get))", &env, &ctx).is_truthy());
        assert!(
            run(
                r#"(window-state-put '("rows" "ratio" 1.5 nil nil))"#,
                &env,
                &ctx
            )
            .is_nil()
        );
        assert!(run("(equal state (window-state-get))", &env, &ctx).is_truthy());
    }

    #[test]
    fn a_value_the_file_keeps_replaces_one_given_before_the_session_is_read() {
        let sandbox = Sandbox::new("values-before");
        std::fs::write(
            sandbox.session_file(),
            "rsedit-session 1\nvalue\tmy-sort\tdate\n",
        )
        .expect("writing the session");
        let (ctx, env) = editor();
        run(
            "(set-session-value 'my-sort 'name) (set-session-value 'my-new 1)",
            &env,
            &ctx,
        );
        assert!(ctx.load_session(&env, sandbox.state()));
        assert!(run("(eq (session-value 'my-sort) 'date)", &env, &ctx).is_truthy());
        assert!(run("(= (session-value 'my-new) 1)", &env, &ctx).is_truthy());
    }

    #[test]
    fn a_value_that_does_not_read_gives_the_default_and_the_log_says_so() {
        let sandbox = Sandbox::new("values-bad");
        std::fs::write(
            sandbox.session_file(),
            "rsedit-session 1\nvalue\tmy-sort\t(date\nvalue\tmy-two\ta b\n",
        )
        .expect("writing the session");
        let (ctx, env) = editor();
        assert!(ctx.load_session(&env, sandbox.state()));
        assert!(run("(eq (session-value 'my-sort 'name) 'name)", &env, &ctx).is_truthy());
        assert!(run("(session-value 'my-two)", &env, &ctx).is_nil());
        assert!(
            logged(&ctx, "my-sort does not read"),
            "{:?}",
            ctx.get_logs()
        );
    }

    #[test]
    fn a_place_past_the_end_of_a_file_that_shrank_is_its_end() {
        let sandbox = Sandbox::new("shrank");
        let a = sandbox.file("a.txt", "a longer text than it will be");
        {
            let (ctx, env) = editor();
            open(&a, &env, &ctx);
            run("(goto-char 20)", &env, &ctx);
            assert!(ctx.save_session(&env, sandbox.state()));
        }
        sandbox.file("a.txt", "short");
        let (ctx, env) = editor();
        ctx.load_session(&env, sandbox.state());
        open(&a, &env, &ctx);
        assert_eq!(point(&ctx), 5);
    }

    #[test]
    fn with_save_history_off_no_answer_is_written_or_read() {
        let sandbox = Sandbox::new("no-history");
        {
            let (ctx, env) = editor();
            run("(setq save-history nil)", &env, &ctx);
            answer("Colour:", "blue", &env, &ctx);
            assert!(ctx.save_session(&env, sandbox.state()));
        }
        let text = std::fs::read_to_string(sandbox.session_file()).expect("written");
        assert!(!text.contains("blue"), "{text}");

        {
            let (ctx, env) = editor();
            answer("Colour:", "red", &env, &ctx);
            assert!(ctx.save_session(&env, sandbox.state()));
        }
        let (ctx, env) = editor();
        run("(setq save-history nil)", &env, &ctx);
        ctx.load_session(&env, sandbox.state());
        assert!(run(r#"(minibuffer-history "Colour:")"#, &env, &ctx).is_nil());
    }

    #[cfg(unix)]
    #[test]
    fn a_new_session_file_is_readable_by_its_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let sandbox = Sandbox::new("mode");
        let (ctx, env) = editor();
        assert!(ctx.save_session(&env, sandbox.state()));
        let mode = std::fs::metadata(sandbox.session_file())
            .expect("written")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn the_first_run_reads_nothing_and_says_nothing() {
        let sandbox = Sandbox::new("first-run");
        let (ctx, env) = editor();
        assert!(!ctx.load_session(&env, sandbox.state()));
        assert!(!ctx.load_session(&env, Err(DirError::NotFound(sandbox.0.join("missing")))));
        assert!(!logged(&ctx, "session"), "{:?}", ctx.get_logs());
    }

    #[test]
    fn a_file_of_another_kind_is_not_read_and_the_log_says_so() {
        let sandbox = Sandbox::new("other-kind");
        std::fs::write(sandbox.session_file(), "something else\n").expect("writing");
        let (ctx, env) = editor();
        assert!(!ctx.load_session(&env, sandbox.state()));
        assert!(
            logged(&ctx, "is not a session file"),
            "{:?}",
            ctx.get_logs()
        );
    }

    // ----------------------------------------------------------------
    // Two editors, and one file
    // ----------------------------------------------------------------

    #[test]
    fn two_editors_open_together_each_keep_what_the_other_learned() {
        let sandbox = Sandbox::new("two");
        let a = sandbox.file("a.txt", "one\ntwo\nthree\n");
        let b = sandbox.file("b.txt", "bee and more\n");
        let (first, first_env) = editor();
        let (second, second_env) = editor();
        first.load_session(&first_env, sandbox.state());
        second.load_session(&second_env, sandbox.state());

        answer("Colour:", "blue", &first_env, &first);
        open(&a, &first_env, &first);
        run("(goto-char 8)", &first_env, &first);
        answer("Colour:", "green", &second_env, &second);
        open(&b, &second_env, &second);
        run("(goto-char 3)", &second_env, &second);
        assert!(first.save_session(&first_env, sandbox.state()));
        assert!(second.save_session(&second_env, sandbox.state()));

        let (ctx, env) = editor();
        assert!(ctx.load_session(&env, sandbox.state()));
        assert_eq!(
            strings(&run(r#"(minibuffer-history "Colour:")"#, &env, &ctx)),
            vec!["green", "blue"],
            "the one that wrote last has its own first"
        );
        assert_eq!(
            strings(&run("(recent-files)", &env, &ctx)),
            vec![b.clone(), a.clone()]
        );
        open(&a, &env, &ctx);
        assert_eq!(point(&ctx), 8);
        open(&b, &env, &ctx);
        assert_eq!(point(&ctx), 3);
    }

    #[test]
    fn what_another_editor_wrote_is_known_here_once_this_one_has_written() {
        let sandbox = Sandbox::new("known-here");
        let (first, first_env) = editor();
        let (second, second_env) = editor();
        answer("Colour:", "blue", &first_env, &first);
        answer("Colour:", "green", &second_env, &second);
        first.save_session(&first_env, sandbox.state());
        second.save_session(&second_env, sandbox.state());
        assert_eq!(
            strings(&run(
                r#"(minibuffer-history "Colour:")"#,
                &second_env,
                &second
            )),
            vec!["green", "blue"]
        );
    }

    #[test]
    fn writing_again_and_again_lists_nothing_twice() {
        let sandbox = Sandbox::new("again");
        let a = sandbox.file("a.txt", "one\n");
        let (first, first_env) = editor();
        let (second, second_env) = editor();
        answer("Colour:", "blue", &first_env, &first);
        open(&a, &first_env, &first);
        answer("Colour:", "green", &second_env, &second);
        for _ in 0..3 {
            first.save_session(&first_env, sandbox.state());
            second.save_session(&second_env, sandbox.state());
        }
        let (ctx, env) = editor();
        ctx.load_session(&env, sandbox.state());
        assert_eq!(
            strings(&run(r#"(minibuffer-history "Colour:")"#, &env, &ctx)),
            vec!["green", "blue"]
        );
        assert_eq!(strings(&run("(recent-files)", &env, &ctx)), vec![a]);
    }

    #[test]
    fn what_this_editor_forgot_is_not_brought_back_by_its_own_file() {
        let sandbox = Sandbox::new("forgot");
        let a = sandbox.file("a.txt", "one\ntwo\nthree\n");
        let (ctx, env) = editor();
        open(&a, &env, &ctx);
        run("(goto-char 8)", &env, &ctx);
        ctx.save_session(&env, sandbox.state());

        run("(clear-recent-files) (goto-char 0)", &env, &ctx);
        ctx.save_session(&env, sandbox.state());

        let (next, next_env) = editor();
        next.load_session(&next_env, sandbox.state());
        assert!(run("(recent-files)", &next_env, &next).is_nil());
        open(&a, &next_env, &next);
        assert_eq!(point(&next), 0, "a place given up stays given up");
    }

    #[test]
    fn a_value_changed_in_one_editor_reaches_the_other_and_the_last_change_wins() {
        let sandbox = Sandbox::new("values-two");
        let (first, first_env) = editor();
        let (second, second_env) = editor();
        let value = |ctx: &Ctx, env: &Arc<Env<Ctx>>| match run("(session-value 'my-n)", env, ctx) {
            LispExp::Number(n) => n,
            other => panic!("expected a number, got {other:?}"),
        };
        run("(set-session-value 'my-n 1)", &first_env, &first);
        first.save_session(&first_env, sandbox.state());
        second.save_session(&second_env, sandbox.state());
        assert_eq!(value(&second, &second_env), 1.0, "a value added there");

        run("(set-session-value 'my-n 2)", &second_env, &second);
        second.save_session(&second_env, sandbox.state());
        first.save_session(&first_env, sandbox.state());
        assert_eq!(
            value(&first, &first_env),
            2.0,
            "changed there and not here: the other editor's"
        );

        run("(set-session-value 'my-n 3)", &first_env, &first);
        run("(set-session-value 'my-n 4)", &second_env, &second);
        second.save_session(&second_env, sandbox.state());
        first.save_session(&first_env, sandbox.state());
        assert_eq!(
            value(&first, &first_env),
            3.0,
            "changed in both: this one's"
        );
        second.save_session(&second_env, sandbox.state());
        assert_eq!(
            value(&second, &second_env),
            3.0,
            "and then the last one written"
        );

        let (next, next_env) = editor();
        next.load_session(&next_env, sandbox.state());
        assert_eq!(value(&next, &next_env), 3.0);
    }

    #[test]
    fn a_session_that_has_not_changed_is_not_written_again() {
        let sandbox = Sandbox::new("unchanged");
        let (ctx, env) = editor();
        answer("Colour:", "blue", &env, &ctx);
        assert_eq!(ctx.write_session(&env, sandbox.state()), Ok(true));
        assert_eq!(ctx.write_session(&env, sandbox.state()), Ok(false));
        answer("Colour:", "green", &env, &ctx);
        assert_eq!(ctx.write_session(&env, sandbox.state()), Ok(true));
    }

    // ----------------------------------------------------------------
    // Written while the editor runs
    // ----------------------------------------------------------------

    /// Lets the jobs run for SPAN, and the writes they started finish.
    fn wait(ctx: &Ctx, env: &Arc<Env<Ctx>>, span: std::time::Duration) {
        ctx.work().run_for(ctx, span);
        // The saver's turn is a call owed to the editor's thread, which runs
        // before-session-save-hook and starts the write: as a host's tick.
        ctx.tick(env);
        crate::tests::file_io_tests::settle(ctx, env);
    }

    #[test]
    fn the_session_is_written_every_interval_while_the_editor_runs() {
        let sandbox = Sandbox::new("interval");
        let (ctx, env) = editor();
        run("(setq session-save-interval 1)", &env, &ctx);
        ctx.start_session_saver(&env, sandbox.state());
        answer("Colour:", "blue", &env, &ctx);

        wait(&ctx, &env, std::time::Duration::from_secs(3));
        let written = std::fs::read_to_string(sandbox.session_file()).unwrap_or_default();
        assert!(written.contains("history\tColour:\tblue"), "{written:?}");
    }

    #[test]
    fn with_no_interval_the_session_is_written_only_at_exit() {
        let sandbox = Sandbox::new("no-interval");
        let (ctx, env) = editor();
        run("(setq session-save-interval nil)", &env, &ctx);
        ctx.start_session_saver(&env, sandbox.state());
        answer("Colour:", "blue", &env, &ctx);

        wait(&ctx, &env, std::time::Duration::from_secs(2));
        assert!(!sandbox.session_file().exists());
        assert!(ctx.save_session(&env, sandbox.state()));
        assert!(sandbox.session_file().exists());
    }

    #[test]
    fn no_state_directory_means_no_session_written_and_the_log_says_why() {
        let (ctx, env) = editor();
        let undetermined = Err(DirError::Undetermined(crate::paths::AppDir::State));
        assert!(!ctx.save_session(&env, undetermined));
        assert!(logged(&ctx, "No session written"), "{:?}", ctx.get_logs());
    }

    // ----------------------------------------------------------------
    // recent-files.lisp
    // ----------------------------------------------------------------

    fn with_recent_files_module(env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        for source in [
            include_str!("../../lisp/base/commands.lisp"),
            include_str!("../../lisp/base/debug.lisp"),
            include_str!("../../lisp/features/recent-files.lisp"),
        ] {
            try_run(source, env, ctx).expect("loading the shipped lisp");
        }
    }

    #[test]
    fn find_recent_file_with_none_says_so_and_opens_no_prompt() {
        let (ctx, env) = editor();
        with_recent_files_module(&env, &ctx);
        run("(find-recent-file)", &env, &ctx);
        assert_eq!(ctx.get_echo_message(), "No recent files");
        assert!(!ctx.minibuffer_is_open());
    }

    #[test]
    fn find_recent_file_opens_the_file_chosen() {
        let sandbox = Sandbox::new("chosen");
        let a = sandbox.file("a.txt", "a");
        let b = sandbox.file("b.txt", "b");
        let (ctx, env) = editor();
        with_recent_files_module(&env, &ctx);
        open(&a, &env, &ctx);
        open(&b, &env, &ctx);
        assert_eq!(
            strings(&run(
                r#"(find-recent-file--candidates "a.txt")"#,
                &env,
                &ctx
            ))
            .first(),
            Some(&a)
        );
        run("(find-recent-file)", &env, &ctx);
        assert!(ctx.minibuffer_is_open());
        ctx.with_current_buffer_mut(|buf| {
            for c in a.chars() {
                buf.text.insert(c);
            }
        });
        run("(minibuffer-confirm)", &env, &ctx);
        assert_eq!(ctx.get_current_buffer_name(), "a.txt");
    }
    #[test]
    fn state_files_are_private_data_independent_of_any_feature() {
        let sandbox = Sandbox::new("generic-state");
        let (ctx, env) = editor();
        ctx.start_session_saver(&env, sandbox.state());
        run(
            r#"(setq mark-test 0)
              (state-file-write "example" "one" "example 2" '(setq mark-test 1))"#,
            &env,
            &ctx,
        );
        assert!(
            run(
                r#"(equal (state-file-read "example" "one")
                             '("example 2" (setq mark-test 1)))"#,
                &env,
                &ctx
            )
            .is_truthy()
        );
        assert!(run("(= mark-test 0)", &env, &ctx).is_truthy());
        assert!(
            run(
                r#"(equal (state-file-list "example") '("one"))"#,
                &env,
                &ctx
            )
            .is_truthy()
        );
        assert!(try_run(r#"(state-file-write ".." "one" "v" nil)"#, &env, &ctx).is_err());
        assert!(
            try_run(
                r#"(state-file-write "example" "one" "v" (lambda () 1))"#,
                &env,
                &ctx
            )
            .is_err()
        );
        assert_eq!(
            std::fs::read_to_string(sandbox.0.join("state/example/one")).unwrap(),
            "example 2\n(setq mark-test 1)\n"
        );
    }

    #[test]
    fn desktop_reads_version_one_without_winner_or_registers() {
        let sandbox = Sandbox::new("desk-version-one");
        let (ctx, env) = editor();
        ctx.start_session_saver(&env, sandbox.state());
        for module in ["commands", "debug", "desktop"] {
            run(&crate::tests::shipped::module_source(module), &env, &ctx);
        }
        run("(desktop-save)", &env, &ctx);
        let path = sandbox.0.join("state/desktops/default");
        std::fs::write(
            &path,
            r#"rsedit-desktop 1
((("old" t (("project" . "demo")) ("cols" "ratio" 0.5
 ("buffer" "*scratch*" 0 0 0 t nil) ("file" "/ssh:dev:/x" 9 2 3 nil nil))))
 ("/ssh:dev:/x"))
"#,
        )
        .unwrap();
        run(
            "(setq desktop-include-remote nil) (desktop-read)",
            &env,
            &ctx,
        );
        assert_eq!(tab_bar(&env, &ctx), "[old]");
        assert_eq!(ctx.window_count(), 2);
        assert!(run(r#"(equal (tab-get 'project) "demo")"#, &env, &ctx).is_truthy());
        assert!(
            run(
                "(and (null desktop--queue) (null desktop--later))",
                &env,
                &ctx
            )
            .is_truthy()
        );
        run("(desktop-save)", &env, &ctx);
        assert!(!std::fs::read_to_string(path).unwrap().contains("/ssh:"));
    }

    #[test]
    fn transient_values_are_filtered_even_after_merging_another_session() {
        let sandbox = Sandbox::new("temporary-values");
        let (ctx, env) = editor();
        let (other, second) = editor();
        run("(session-set-transient 'example t)", &env, &ctx);
        run(
            "(set-session-value 'example 17) (set-session-value 'keep 1)",
            &second,
            &other,
        );
        assert!(other.save_session(&second, sandbox.state()));
        ctx.save_session(&env, sandbox.state());
        let saved = std::fs::read_to_string(sandbox.session_file()).unwrap();
        assert!(!saved.contains("example"));
        assert!(saved.contains("keep"));
        assert!(run("(= (session-value 'example) 17)", &env, &ctx).is_truthy());
    }
}
