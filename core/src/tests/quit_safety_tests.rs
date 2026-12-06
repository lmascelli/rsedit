//! Leaving the editor, and the questions asked on the way out. Every failure
//! here is silent and permanent, so these check the shape of the questions:
//! which buffers and processes are asked about, what each key does and what
//! the others do, what a module can veto, and that the editor is still
//! running wherever it should be.
//!
//! Design: `doc/architettura-editor.typ, <uscire>`.
#[cfg(test)]
mod tests {
    use crate::buffer::{BufferTrait, gap_buffer::GapBuffer};
    use crate::editor::{EditorState, create_global_env};
    use crate::input::{KeyCode, KeyEvent, KeyModifiers};
    use risp::{Env, EvalError, LispExp, Parser, eval};
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    type Ctx = EditorState<GapBuffer>;

    /// A directory of this test's own, removed when it goes.
    struct Sandbox(PathBuf);

    impl Sandbox {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("rsedit-quit-{name}"));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("creating the sandbox");
            Sandbox(dir)
        }

        /// A file with CONTENTS, and its path as a string.
        fn file(&self, name: &str, contents: &str) -> String {
            let path = self.0.join(name);
            std::fs::write(&path, contents).expect("writing a file");
            path.display().to_string()
        }

        fn read(&self, name: &str) -> String {
            std::fs::read_to_string(self.0.join(name)).unwrap_or_default()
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

    /// Open PATH and change its text, so it is a modified file buffer.
    fn open_and_dirty(path: &str, text: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> String {
        let name = match run(&format!(r#"(find-file "{path}")"#), env, ctx) {
            LispExp::String(name) => name.to_string(),
            other => panic!("find-file answered {other:?}"),
        };
        ctx.with_buffer_mut(&name, |buf| {
            for c in text.chars() {
                buf.text.insert(c);
            }
            buf.is_modified = true;
        });
        name
    }

    fn press(ch: char, ctx: &Ctx, env: &Arc<Env<Ctx>>) {
        ctx.handle_key_event(
            KeyEvent {
                code: KeyCode::Char(ch),
                modifiers: KeyModifiers::default(),
            },
            env,
        );
    }

    /// Returns C-CH.
    fn ctrl(ch: char) -> KeyEvent {
        KeyEvent {
            code: KeyCode::Char(ch),
            modifiers: KeyModifiers {
                ctrl: true,
                ..Default::default()
            },
        }
    }

    /// The two keys that close any question: C-g and Escape.
    fn quit_keys() -> [KeyEvent; 2] {
        [ctrl('g'), KeyEvent::new(KeyCode::Esc)]
    }

    /// What the one-key question on screen says, or empty when none is up.
    ///
    /// A transient keymap's message, which is a different channel from a
    /// prompt: it reports what is *true right now* rather than something that
    /// happened, so it does not expire.
    fn question(ctx: &Ctx, env: &Arc<Env<Ctx>>) -> String {
        ctx.snapshot(env, 80, 24).prompt
    }

    /// What the typed question asks, or empty when none is open.
    ///
    /// `yes-or-no` goes through the minibuffer, so its question is the
    /// floating window's title rather than the transient message above. Two
    /// helpers because they really are two mechanisms, and a test that
    /// confused them would pass while checking nothing.
    fn typed_question(ctx: &Ctx, env: &Arc<Env<Ctx>>) -> String {
        ctx.snapshot(env, 80, 24)
            .views
            .iter()
            .find_map(|view| view.title.clone())
            .unwrap_or_default()
    }

    /// Type TEXT into whatever prompt is open and press Return.
    fn answer(text: &str, ctx: &Ctx, env: &Arc<Env<Ctx>>) {
        ctx.with_current_buffer_mut(|buf| {
            for c in text.chars() {
                buf.text.insert(c);
            }
        });
        run("(minibuffer-confirm)", env, ctx);
    }

    // ----------------------------------------------------------------
    // Quitting with nothing at stake
    // ----------------------------------------------------------------

    #[test]
    fn quitting_with_nothing_modified_asks_nothing() {
        // A confirmation that fires when there is nothing to lose is worse
        // than none: it is the one that teaches people to answer without
        // reading.
        let (ctx, env) = editor();
        run("(quit)", &env, &ctx);
        assert!(!ctx.is_running());
        assert_eq!(question(&ctx, &env), "");
    }

    #[test]
    fn a_modified_buffer_with_no_file_does_not_hold_the_quit_up() {
        // Typing in *scratch* marks it modified and there is nowhere to put
        // it, so asking would be a question whose answer cannot help. Without
        // this the editor could never be quit without a prompt.
        let (ctx, env) = editor();
        ctx.with_current_buffer_mut(|buf| {
            buf.text.insert('x');
            buf.is_modified = true;
        });
        run("(quit)", &env, &ctx);
        assert!(!ctx.is_running());
    }

    // ----------------------------------------------------------------
    // The per-buffer offer
    // ----------------------------------------------------------------

    #[test]
    fn quitting_with_a_modified_file_asks_before_it_goes() {
        // The whole point: `C-x C-c` must not throw the work away and say
        // nothing.
        let sandbox = Sandbox::new("asks");
        let path = sandbox.file("a.txt", "original");
        let (ctx, env) = editor();
        open_and_dirty(&path, "NEW ", &env, &ctx);

        run("(quit)", &env, &ctx);
        assert!(ctx.is_running(), "it must not have quit yet");
        assert!(
            question(&ctx, &env).contains("Save"),
            "a question is on screen: {:?}",
            question(&ctx, &env)
        );
    }

    #[test]
    fn y_saves_the_buffer_and_n_leaves_it() {
        let sandbox = Sandbox::new("y-and-n");
        let kept = sandbox.file("kept.txt", "original");
        let left = sandbox.file("left.txt", "original");
        let (ctx, env) = editor();
        open_and_dirty(&kept, "SAVED ", &env, &ctx);
        open_and_dirty(&left, "UNSAVED ", &env, &ctx);

        run("(save-some-buffers)", &env, &ctx);
        // The order the buffers are offered in is not fixed, so answer each
        // question by what it names rather than by position.
        for _ in 0..2 {
            let asking = question(&ctx, &env);
            if asking.contains("kept.txt") {
                press('y', &ctx, &env);
            } else {
                press('n', &ctx, &env);
            }
        }
        assert_eq!(sandbox.read("kept.txt"), "SAVED original");
        assert_eq!(sandbox.read("left.txt"), "original");
    }

    #[test]
    fn any_other_key_leaves_the_question_standing() {
        // `OnUnbound::Refuse`, and the reason for it: a question that a stray
        // key can answer is a question that gets answered by accident, and
        // one of the two answers here throws work away.
        let sandbox = Sandbox::new("stray");
        let path = sandbox.file("a.txt", "original");
        let (ctx, env) = editor();
        open_and_dirty(&path, "NEW ", &env, &ctx);

        run("(save-some-buffers)", &env, &ctx);
        let asked = question(&ctx, &env);
        for stray in ['z', 'Y', '1', ' '] {
            press(stray, &ctx, &env);
            assert_eq!(
                question(&ctx, &env),
                asked,
                "{stray:?} answered a question it should not have"
            );
        }
        assert_eq!(sandbox.read("a.txt"), "original", "and nothing was written");
    }

    #[test]
    fn bang_saves_everything_left_without_asking_again() {
        let sandbox = Sandbox::new("bang");
        let one = sandbox.file("one.txt", "original");
        let two = sandbox.file("two.txt", "original");
        let (ctx, env) = editor();
        open_and_dirty(&one, "A ", &env, &ctx);
        open_and_dirty(&two, "B ", &env, &ctx);

        run("(save-some-buffers)", &env, &ctx);
        press('!', &ctx, &env);
        assert_eq!(question(&ctx, &env), "", "no question is left");
        assert_eq!(sandbox.read("one.txt"), "A original");
        assert_eq!(sandbox.read("two.txt"), "B original");
    }

    #[test]
    fn q_stops_asking_and_saves_nothing_more() {
        let sandbox = Sandbox::new("stop");
        let one = sandbox.file("one.txt", "original");
        let two = sandbox.file("two.txt", "original");
        let (ctx, env) = editor();
        open_and_dirty(&one, "A ", &env, &ctx);
        open_and_dirty(&two, "B ", &env, &ctx);

        run("(save-some-buffers)", &env, &ctx);
        press('q', &ctx, &env);
        assert_eq!(question(&ctx, &env), "");
        assert_eq!(sandbox.read("one.txt"), "original");
        assert_eq!(sandbox.read("two.txt"), "original");
    }

    #[test]
    fn c_g_and_escape_stop_save_some_buffers_and_what_comes_after() {
        // Unlike q, which goes on to AFTER: C-g stops everything.
        let sandbox = Sandbox::new("c-g-after");
        let path = sandbox.file("a.txt", "original");
        let (ctx, env) = editor();
        open_and_dirty(&path, "NEW ", &env, &ctx);
        for key in quit_keys() {
            run("(setq after-ran nil)", &env, &ctx);
            run("(save-some-buffers (lambda () (setq after-ran t)))", &env, &ctx);
            assert!(question(&ctx, &env).contains("Save"));
            ctx.handle_key_event(key.clone(), &env);
            assert_eq!(question(&ctx, &env), "", "{key:?} took the question down");
            assert!(run("after-ran", &env, &ctx).is_nil(), "{key:?} ran AFTER");
            assert_eq!(ctx.get_echo_message(), "Quit");
        }
        assert_eq!(sandbox.read("a.txt"), "original", "and nothing was written");
    }

    #[test]
    fn c_g_and_escape_at_the_questions_of_c_x_c_c_stay_in_the_editor() {
        // As in Emacs: C-g after C-x C-c quits the quitting, and asks for no
        // typed confirmation on the way out of it.
        let sandbox = Sandbox::new("c-g-quit");
        let one = sandbox.file("one.txt", "original");
        let two = sandbox.file("two.txt", "original");
        let (ctx, env) = editor();
        run("(define-key nil \"C-x C-c\" 'quit)", &env, &ctx);
        open_and_dirty(&one, "A ", &env, &ctx);
        open_and_dirty(&two, "B ", &env, &ctx);
        for key in quit_keys() {
            ctx.handle_key_event(ctrl('x'), &env);
            ctx.handle_key_event(ctrl('c'), &env);
            assert!(
                question(&ctx, &env).contains("Save"),
                "C-x C-c asks: {:?}",
                question(&ctx, &env)
            );
            ctx.handle_key_event(key.clone(), &env);
            assert!(ctx.is_running(), "{key:?} quit the editor");
            assert_eq!(question(&ctx, &env), "", "{key:?} left a question up");
            assert!(
                !ctx.minibuffer_is_open(),
                "{key:?} went on to {:?}",
                typed_question(&ctx, &env)
            );
            assert_eq!(ctx.get_echo_message(), "Quit");
        }
        assert_eq!(sandbox.read("one.txt"), "original");
        assert_eq!(sandbox.read("two.txt"), "original");
    }

    // ----------------------------------------------------------------
    // The confirmation that guards the irreversible step
    // ----------------------------------------------------------------

    #[test]
    fn declining_to_save_then_needs_a_typed_yes_to_quit() {
        // Single keys for the offers, a whole word for the act that cannot be
        // taken back. The budget for care is spent where the loss happens.
        let sandbox = Sandbox::new("typed");
        let path = sandbox.file("a.txt", "original");
        let (ctx, env) = editor();
        open_and_dirty(&path, "NEW ", &env, &ctx);

        run("(quit)", &env, &ctx);
        press('n', &ctx, &env);
        assert!(
            ctx.is_running(),
            "declining to save is not declining to stay"
        );
        assert!(
            typed_question(&ctx, &env).contains("unsaved"),
            "the confirmation is up: {:?}",
            typed_question(&ctx, &env)
        );

        answer("yes", &ctx, &env);
        assert!(!ctx.is_running());
    }

    #[test]
    fn with_short_answers_the_confirmation_is_one_key() {
        // The user's choice, as Emacs' use-short-answers: the same question,
        // answered with y.
        let sandbox = Sandbox::new("short");
        let path = sandbox.file("a.txt", "original");
        let (ctx, env) = editor();
        run("(setq use-short-answers t)", &env, &ctx);
        open_and_dirty(&path, "NEW ", &env, &ctx);

        run("(quit)", &env, &ctx);
        press('n', &ctx, &env);
        assert!(ctx.is_running());
        assert!(
            ctx.snapshot(&env, 80, 24)
                .prompt
                .contains("Quit anyway? (y or n)"),
            "{:?}",
            ctx.snapshot(&env, 80, 24).prompt
        );
        press('y', &ctx, &env);
        assert!(!ctx.is_running());
    }

    #[test]
    fn answering_no_to_the_confirmation_keeps_the_editor_running() {
        let sandbox = Sandbox::new("stay");
        let path = sandbox.file("a.txt", "original");
        let (ctx, env) = editor();
        open_and_dirty(&path, "NEW ", &env, &ctx);

        run("(quit)", &env, &ctx);
        press('n', &ctx, &env);
        answer("no", &ctx, &env);
        assert!(ctx.is_running());
        assert_eq!(sandbox.read("a.txt"), "original", "and nothing was written");
    }

    #[test]
    fn a_half_word_is_refused_and_the_question_asked_again() {
        // The point of spelling it: `y` is not an answer here, and neither is
        // anything else that is not the word. Guessing which was meant is the
        // whole thing being avoided.
        let sandbox = Sandbox::new("halfword");
        let path = sandbox.file("a.txt", "original");
        let (ctx, env) = editor();
        open_and_dirty(&path, "NEW ", &env, &ctx);

        run("(quit)", &env, &ctx);
        press('n', &ctx, &env);
        answer("y", &ctx, &env);
        assert!(ctx.is_running(), "`y' did not answer it");
        assert!(
            typed_question(&ctx, &env).contains("unsaved"),
            "and it is being asked again: {:?}",
            typed_question(&ctx, &env)
        );

        answer("yes", &ctx, &env);
        assert!(!ctx.is_running());
    }

    #[test]
    fn saving_everything_quits_with_no_confirmation() {
        // Nothing is at stake once it is all on disk, so there is nothing to
        // confirm.
        let sandbox = Sandbox::new("allsaved");
        let path = sandbox.file("a.txt", "original");
        let (ctx, env) = editor();
        open_and_dirty(&path, "NEW ", &env, &ctx);

        run("(quit)", &env, &ctx);
        press('y', &ctx, &env);
        assert!(!ctx.is_running());
        assert_eq!(sandbox.read("a.txt"), "NEW original");
    }

    // ----------------------------------------------------------------
    // The processes still running, and the modules' last word
    // ----------------------------------------------------------------

    /// Starts `sleep 30` as the process NAME, asked about on the way out
    /// unless QUERY is nil.
    #[cfg(unix)]
    fn sleeper(name: &str, query: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        run(
            &format!(
                r#"(process-start '{name} "sleep" (list "30") (lambda (name kind value) nil)
                                 nil :query {query})"#
            ),
            env,
            ctx,
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_process_still_running_needs_a_typed_yes_to_quit() {
        let (ctx, env) = editor();
        sleeper("build", "t", &env, &ctx);
        run("(quit)", &env, &ctx);
        assert!(ctx.is_running(), "a running process is worth a question");
        assert!(
            typed_question(&ctx, &env).contains("build is still running"),
            "{:?}",
            typed_question(&ctx, &env)
        );
        answer("no", &ctx, &env);
        assert!(ctx.is_running());

        run("(quit)", &env, &ctx);
        answer("yes", &ctx, &env);
        assert!(!ctx.is_running());
        ctx.shutdown(Duration::from_millis(100));
    }

    #[cfg(unix)]
    #[test]
    fn a_process_started_with_query_nil_is_not_asked_about() {
        // As a language server: the editor's own, started again next time.
        let (ctx, env) = editor();
        sleeper("server", "nil", &env, &ctx);
        run("(quit)", &env, &ctx);
        assert!(!ctx.is_running());
        ctx.shutdown(Duration::from_millis(100));
    }

    #[cfg(unix)]
    #[test]
    fn confirm_kill_processes_nil_asks_about_none() {
        let (ctx, env) = editor();
        run("(setq confirm-kill-processes nil)", &env, &ctx);
        sleeper("build", "t", &env, &ctx);
        run("(quit)", &env, &ctx);
        assert!(!ctx.is_running());
        ctx.shutdown(Duration::from_millis(100));
    }

    #[cfg(unix)]
    #[test]
    fn a_shell_command_still_running_is_asked_about_by_its_output() {
        let (ctx, env) = editor();
        run(
            r#"(shell-command-start "sleep 30" nil nil "*slow*")
               (shell-command-start "sleep 30" nil nil "*quiet*" nil :query nil)"#,
            &env,
            &ctx,
        );
        assert_eq!(
            run("(shell-command-running-p)", &env, &ctx),
            LispExp::number(2.0)
        );
        run("(quit)", &env, &ctx);
        let asked = typed_question(&ctx, &env);
        assert!(asked.contains("*slow* is still running"), "{asked:?}");
        answer("no", &ctx, &env);
        run(r#"(stop-worker "*slow*")"#, &env, &ctx);
        let deadline = Instant::now() + Duration::from_secs(10);
        while run("(shell-command-running-p)", &env, &ctx) != LispExp::number(1.0) {
            assert!(Instant::now() < deadline, "the command did not stop");
            std::thread::sleep(Duration::from_millis(5));
        }
        // Once it has ended, nothing is left to ask about.
        run("(quit)", &env, &ctx);
        assert!(!ctx.is_running());
        ctx.shutdown(Duration::from_millis(100));
    }

    #[test]
    fn a_function_on_kill_editor_query_functions_keeps_the_editor_open() {
        let (ctx, env) = editor();
        run(
            r#"(setq asked nil)
               (defun my-agrees () (setq asked (cons 'agrees asked)) t)
               (defun my-refuses () (setq asked (cons 'refuses asked)) nil)
               (defun my-late () (setq asked (cons 'late asked)) t)
               (add-hook nil "kill-editor-query-functions" 'my-agrees)
               (add-hook nil "kill-editor-query-functions" 'my-refuses)
               (add-hook nil "kill-editor-query-functions" 'my-late)"#,
            &env,
            &ctx,
        );
        run("(quit)", &env, &ctx);
        assert!(ctx.is_running(), "a module said no");
        assert_eq!(
            run("asked", &env, &ctx),
            run("'(refuses agrees)", &env, &ctx)
        );

        // quit-without-saving asks nobody.
        run("(quit-without-saving)", &env, &ctx);
        assert!(!ctx.is_running());
    }

    #[test]
    fn the_modules_are_asked_after_the_buffers() {
        let sandbox = Sandbox::new("query-after");
        let path = sandbox.file("a.txt", "original");
        let (ctx, env) = editor();
        open_and_dirty(&path, "NEW ", &env, &ctx);
        run(
            r#"(setq asked 0)
               (defun my-count () (setq asked (+ asked 1)) t)
               (add-hook nil "kill-editor-query-functions" 'my-count)"#,
            &env,
            &ctx,
        );
        run("(quit)", &env, &ctx);
        press('n', &ctx, &env);
        answer("no", &ctx, &env);
        assert_eq!(run("asked", &env, &ctx), LispExp::number(0.0));
        assert!(ctx.is_running());

        run("(quit)", &env, &ctx);
        press('n', &ctx, &env);
        answer("yes", &ctx, &env);
        assert_eq!(run("asked", &env, &ctx), LispExp::number(1.0));
        assert!(!ctx.is_running());
    }

    #[test]
    fn quit_without_saving_asks_nothing_at_all() {
        let sandbox = Sandbox::new("force");
        let path = sandbox.file("a.txt", "original");
        let (ctx, env) = editor();
        open_and_dirty(&path, "NEW ", &env, &ctx);

        run("(quit-without-saving)", &env, &ctx);
        assert!(!ctx.is_running());
        assert_eq!(sandbox.read("a.txt"), "original");
    }

    // ----------------------------------------------------------------
    // The prompts on their own
    // ----------------------------------------------------------------

    #[test]
    fn y_or_n_runs_the_branch_the_key_names() {
        let (ctx, env) = editor();
        run("(setq answered nil)", &env, &ctx);
        run(
            "(y-or-n \"Well?\" (lambda () (setq answered 'yes)) (lambda () (setq answered 'no)))",
            &env,
            &ctx,
        );
        press('n', &ctx, &env);
        assert_eq!(run("answered", &env, &ctx), LispExp::symbol("no".into()));
        assert_eq!(question(&ctx, &env), "", "and the question is gone");
    }

    #[test]
    fn c_g_and_escape_answer_y_or_n_with_no() {
        let (ctx, env) = editor();
        for key in quit_keys() {
            run("(setq answered nil)", &env, &ctx);
            run(
                "(y-or-n \"Well?\" (lambda () (setq answered 'yes)) (lambda () (setq answered 'no)))",
                &env,
                &ctx,
            );
            ctx.handle_key_event(key.clone(), &env);
            assert_eq!(
                run("answered", &env, &ctx),
                LispExp::symbol("no".into()),
                "{key:?}"
            );
            assert_eq!(question(&ctx, &env), "", "{key:?} took the question down");
        }
    }

    #[test]
    fn yes_or_no_treats_cancelling_as_no() {
        // Backing out of a question about something irreversible means not
        // doing it. The other reading -- that an abandoned prompt consents --
        // is the one that loses work.
        let (ctx, env) = editor();
        run("(setq answered nil)", &env, &ctx);
        run(
            "(yes-or-no \"Well?\" (lambda () (setq answered 'yes)) (lambda () (setq answered 'no)))",
            &env,
            &ctx,
        );
        run("(minibuffer-cancel)", &env, &ctx);
        assert_eq!(run("answered", &env, &ctx), LispExp::symbol("no".into()));
    }

    // ----------------------------------------------------------------
    // Killing a buffer, which is the other way work goes missing
    // ----------------------------------------------------------------

    /// Whether a buffer of that name is still in the list.
    fn alive(name: &str, ctx: &Ctx, env: &Arc<Env<Ctx>>) -> bool {
        run("(all-buffer-names)", env, ctx)
            .iter()
            .any(|item| matches!(&item, LispExp::String(text) if text.as_str() == name))
    }

    #[test]
    fn killing_a_modified_file_buffer_asks_before_discarding_it() {
        // The hole this closes: `C-x k' on a file with unsaved changes used
        // to answer `t' and throw the work away, with the same keystroke that
        // closes a help buffer.
        let sandbox = Sandbox::new("kill-asks");
        let path = sandbox.file("notes.txt", "one\n");
        let (ctx, env) = editor();
        let name = open_and_dirty(&path, "more", &env, &ctx);

        assert_eq!(
            run("(kill-buffer)", &env, &ctx),
            LispExp::nil(),
            "nil, because the buffer is still there"
        );
        assert!(alive(&name, &ctx, &env), "the buffer should still exist");
        assert!(
            typed_question(&ctx, &env).contains("unsaved"),
            "the question should be up: {:?}",
            typed_question(&ctx, &env)
        );
    }

    #[test]
    fn answering_yes_kills_it_and_answering_no_keeps_it() {
        let sandbox = Sandbox::new("kill-answers");
        let (ctx, env) = editor();

        let path = sandbox.file("kept.txt", "one\n");
        let kept = open_and_dirty(&path, "more", &env, &ctx);
        run(&format!(r#"(kill-buffer "{kept}")"#), &env, &ctx);
        answer("no", &ctx, &env);
        assert!(alive(&kept, &ctx, &env), "`no' should keep the buffer");

        let path = sandbox.file("gone.txt", "one\n");
        let gone = open_and_dirty(&path, "more", &env, &ctx);
        run(&format!(r#"(kill-buffer "{gone}")"#), &env, &ctx);
        answer("yes", &ctx, &env);
        assert!(!alive(&gone, &ctx, &env), "`yes' should kill the buffer");
    }

    #[test]
    fn the_question_is_about_the_buffer_it_was_asked_about() {
        // The name rides in the callback, so asking about one buffer from
        // inside another cannot kill the wrong one -- which is what a note of
        // "the buffer being asked about" kept in a slot would risk.
        let sandbox = Sandbox::new("kill-elsewhere");
        let path = sandbox.file("elsewhere.txt", "one\n");
        let (ctx, env) = editor();
        let target = open_and_dirty(&path, "more", &env, &ctx);
        run(
            r#"(buffer-create "*here*") (switch-to-buffer "*here*")"#,
            &env,
            &ctx,
        );

        run(&format!(r#"(kill-buffer "{target}")"#), &env, &ctx);
        assert!(
            typed_question(&ctx, &env).contains(&target),
            "the question should name {target}: {:?}",
            typed_question(&ctx, &env)
        );
        answer("yes", &ctx, &env);
        assert!(!alive(&target, &ctx, &env));
        assert!(
            alive("*here*", &ctx, &env),
            "the other buffer should be untouched"
        );
    }

    #[test]
    fn a_saved_file_buffer_is_killed_without_a_question() {
        let sandbox = Sandbox::new("kill-saved");
        let path = sandbox.file("saved.txt", "one\n");
        let (ctx, env) = editor();
        let name = open_and_dirty(&path, "more", &env, &ctx);
        run("(save-buffer)", &env, &ctx);
        assert_eq!(run("(kill-buffer)", &env, &ctx), LispExp::t());
        assert!(!alive(&name, &ctx, &env));
    }

    #[test]
    fn a_save_says_in_the_echo_area_that_it_wrote() {
        let sandbox = Sandbox::new("save-said");
        let path = sandbox.file("said.txt", "one\n");
        let (ctx, env) = editor();
        open_and_dirty(&path, "more", &env, &ctx);
        run("(save-buffer)", &env, &ctx);
        assert_eq!(ctx.get_echo_message(), format!("Wrote {path}"));
    }

    #[test]
    fn a_disappeared_file_requires_confirmation_and_stays_modified() {
        // The directory goes from under the file: the write cannot land, and
        // the user must not come away believing it did.
        let sandbox = Sandbox::new("save-failed");
        let path = sandbox.file("lost.txt", "one\n");
        let (ctx, env) = editor();
        let name = open_and_dirty(&path, "more", &env, &ctx);
        std::fs::remove_dir_all(&sandbox.0).expect("removing the sandbox");

        run("(save-buffer)", &env, &ctx);
        assert!(
            ctx.minibuffer_is_open(),
            "recreating a disappeared file requires confirmation"
        );
        assert!(ctx.with_buffer(&name, |buf| buf.is_modified).unwrap());
    }

    #[test]
    fn saving_a_buffer_with_no_file_says_so_in_the_echo_area() {
        let (ctx, env) = editor();
        run(
            r#"(buffer-create "*notes*") (switch-to-buffer "*notes*") (insert "typed")"#,
            &env,
            &ctx,
        );
        run("(save-buffer)", &env, &ctx);
        assert_eq!(
            ctx.get_echo_message(),
            "No file associated with this buffer"
        );
    }

    #[test]
    fn a_buffer_with_nowhere_to_save_to_is_killed_without_a_question() {
        // `*scratch*`, every help page, every listing: modified constantly and
        // rescuable by nothing, so a question about them is the one that
        // teaches people to answer without reading.
        let (ctx, env) = editor();
        run(
            r#"(buffer-create "*notes*") (switch-to-buffer "*notes*") (insert "typed")"#,
            &env,
            &ctx,
        );
        assert_eq!(run(r#"(kill-buffer "*notes*")"#, &env, &ctx), LispExp::t());
        assert!(!alive("*notes*", &ctx, &env));
        assert_eq!(
            typed_question(&ctx, &env),
            "",
            "nothing should have been asked"
        );
    }

    #[test]
    fn a_read_only_buffer_is_killed_without_a_question() {
        // The change cannot have come from the user, so there is nothing of
        // theirs to lose.
        let sandbox = Sandbox::new("kill-read-only");
        let path = sandbox.file("locked.txt", "one\n");
        let (ctx, env) = editor();
        let name = open_and_dirty(&path, "more", &env, &ctx);
        run("(set-buffer-read-only t)", &env, &ctx);
        assert_eq!(run("(kill-buffer)", &env, &ctx), LispExp::t());
        assert!(!alive(&name, &ctx, &env));
    }

    #[test]
    fn the_escape_hatch_kills_without_asking_anything() {
        let sandbox = Sandbox::new("kill-forced");
        let path = sandbox.file("forced.txt", "one\n");
        let (ctx, env) = editor();
        let name = open_and_dirty(&path, "more", &env, &ctx);
        assert_eq!(
            run("(kill-buffer-without-saving)", &env, &ctx),
            LispExp::t()
        );
        assert!(!alive(&name, &ctx, &env));
        assert_eq!(
            typed_question(&ctx, &env),
            "",
            "nothing should have been asked"
        );
    }

    #[test]
    fn cancelling_the_question_keeps_the_buffer() {
        // Backing out of a question about something irreversible means not
        // doing it -- the same rule `yes-or-no' states.
        let sandbox = Sandbox::new("kill-cancelled");
        let path = sandbox.file("cancelled.txt", "one\n");
        let (ctx, env) = editor();
        let name = open_and_dirty(&path, "more", &env, &ctx);
        run("(kill-buffer)", &env, &ctx);
        run("(minibuffer-cancel)", &env, &ctx);
        assert!(alive(&name, &ctx, &env));
    }

    #[test]
    fn quitting_and_killing_agree_about_which_buffers_matter() {
        // One definition of "this work would be lost", shared. Two would
        // eventually disagree, and the disagreement would be invisible until
        // a buffer nobody was warned about went missing.
        let sandbox = Sandbox::new("kill-agrees");
        let path = sandbox.file("shared.txt", "one\n");
        let (ctx, env) = editor();
        let name = open_and_dirty(&path, "more", &env, &ctx);
        run(
            r#"(buffer-create "*ignored*") (switch-to-buffer "*ignored*") (insert "typed")"#,
            &env,
            &ctx,
        );

        // `quit` offers to save exactly the buffers `kill-buffer` asks about.
        run("(quit)", &env, &ctx);
        assert!(
            question(&ctx, &env).contains(&name),
            "quit should offer {name}: {:?}",
            question(&ctx, &env)
        );
        assert!(
            !question(&ctx, &env).contains("*ignored*"),
            "quit should not offer a buffer with no file"
        );
        press('n', &ctx, &env);
    }

    #[test]
    fn a_question_asked_from_inside_an_answer_does_not_disturb_the_first() {
        // The callbacks ride in the form the keymap is bound to, so nothing is
        // stored between asking and answering -- which is what lets one
        // question be asked from inside another's answer. `quit` does exactly
        // this: the confirmation is asked from the last offer's callback.
        let (ctx, env) = editor();
        run("(setq trail nil)", &env, &ctx);
        run(
            r#"(y-or-n "First?"
                 (lambda ()
                   (setq trail (append trail (list 'outer)))
                   (y-or-n "Second?" (lambda () (setq trail (append trail (list 'inner)))))))"#,
            &env,
            &ctx,
        );
        press('y', &ctx, &env);
        assert!(
            question(&ctx, &env).contains("Second"),
            "the second question is up: {:?}",
            question(&ctx, &env)
        );
        press('y', &ctx, &env);
        assert_eq!(
            run("trail", &env, &ctx),
            run("'(outer inner)", &env, &ctx),
            "both answers ran, in order"
        );
    }

    // ------------------------------------------------------------------
    // kill-editor-hook
    // ------------------------------------------------------------------

    /// Long enough for any machine to start and end a `cat`, so that a test
    /// that should not wait shows it by finishing well inside it.
    const ROOMY: Duration = Duration::from_secs(10);

    #[test]
    fn the_exit_runs_the_kill_editor_hook_in_order() {
        let (ctx, env) = editor();
        run(
            r#"(setq trail nil)
               (defun my-first () (setq trail (append trail (list 'first))))
               (defun my-second () (setq trail (append trail (list 'second))))
               (add-hook nil "kill-editor-hook" 'my-first)
               (add-hook nil "kill-editor-hook" 'my-second)"#,
            &env,
            &ctx,
        );
        ctx.exit(&env, Duration::from_millis(100));
        assert_eq!(run("trail", &env, &ctx), run("'(first second)", &env, &ctx));
    }

    #[test]
    fn a_failing_function_on_the_kill_editor_hook_does_not_stop_the_others() {
        let (ctx, env) = editor();
        run(
            r#"(setq trail nil)
               (defun my-broken () (car 1))
               (defun my-after () (setq trail 'ran))
               (add-hook nil "kill-editor-hook" 'my-broken)
               (add-hook nil "kill-editor-hook" 'my-after)"#,
            &env,
            &ctx,
        );
        ctx.run_exit_hook(&env, ROOMY);
        assert_eq!(run("trail", &env, &ctx), run("'ran", &env, &ctx));
    }

    #[test]
    fn the_functions_left_when_the_time_is_up_do_not_run() {
        // The time is looked at before each function: with none left, none
        // runs, however quick it would have been.
        let (ctx, env) = editor();
        run(
            r#"(setq trail nil)
               (defun my-late () (setq trail 'ran))
               (add-hook nil "kill-editor-hook" 'my-late)"#,
            &env,
            &ctx,
        );
        ctx.run_exit_hook(&env, Duration::ZERO);
        assert!(run("trail", &env, &ctx).is_nil());
    }

    #[cfg(unix)]
    #[test]
    fn the_exit_waits_for_a_process_told_to_finish_to_read_what_it_was_told() {
        let sandbox = Sandbox::new("exit-hook-finish");
        let path = sandbox.0.join("said.txt").display().to_string();
        let (ctx, env) = editor();
        run(
            &format!(
                r#"(process-start 'p "sh" (list "-c" "cat > {path}") (lambda (name kind value) nil))
                   (defun my-bye () (process-send 'p "bye\n") (process-close-input 'p))
                   (add-hook nil "kill-editor-hook" 'my-bye)"#
            ),
            &env,
            &ctx,
        );
        let started = Instant::now();
        ctx.run_exit_hook(&env, ROOMY);
        assert!(started.elapsed() < ROOMY, "the wait ended with the process");
        assert_eq!(sandbox.read("said.txt"), "bye\n");
        ctx.shutdown(Duration::from_millis(100));
    }

    #[cfg(unix)]
    #[test]
    fn a_process_not_told_to_finish_does_not_hold_the_exit_up() {
        let (ctx, env) = editor();
        run(
            r#"(process-start 'p "sleep" (list "30") (lambda (name kind value) nil))"#,
            &env,
            &ctx,
        );
        let started = Instant::now();
        ctx.run_exit_hook(&env, ROOMY);
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "the exit waited {:?} for a process whose input is open",
            started.elapsed()
        );
        ctx.shutdown(Duration::from_millis(100));
    }
}
