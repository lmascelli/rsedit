//! A key sequence typed part-way: when `prefix-hint-function` is asked about
//! it, what the echo area shows of the answer, and when that goes; and
//! `which-key`, the module that answers with the keys that can come next.
//!
//! Design: `doc/architettura-editor.typ, <suggerimento-prefisso>`.
#[cfg(test)]
mod tests {
    use crate::buffer::gap_buffer::GapBuffer;
    use crate::editor::{EditorState, create_global_env};
    use crate::input::{KeyCode, KeyEvent, KeyModifiers};
    use risp::{Env, LispExp, Parser, eval};
    use std::sync::Arc;
    use std::time::Duration;

    type Ctx = EditorState<GapBuffer>;

    const COMMANDS: &str = include_str!("../../lisp/base/commands.lisp");
    const DEBUG: &str = include_str!("../../lisp/base/debug.lisp");
    const WHICH_KEY: &str = include_str!("../../lisp/features/which-key.lisp");

    /// An editor whose messages stay, with a sequence of its own under `C-c w`
    /// and a hint function that says which keys it was asked about.
    fn editor() -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        env.set_variable("frame-width".into(), LispExp::number(80.0));
        env.set_variable("frame-height".into(), LispExp::number(24.0));
        run(
            "(setq echo-message-timeout nil asked nil ran nil)\n\
             (defun note-hint (keys columns rows)\n\
               (setq asked (cons keys asked))\n\
               (format \"hint for %s\" keys))\n\
             (setq prefix-hint-function 'note-hint)\n\
             (define-key nil \"C-c w a\" (lambda () (setq ran t)))\n\
             (define-key nil \"C-c w b c\" (lambda () (setq ran t)))",
            &env,
            &ctx,
        );
        // The greeting would stand where the tests look for nothing.
        ctx.set_echo_message("");
        (ctx, env)
    }

    fn load(ctx: &Ctx, env: &Arc<Env<Ctx>>) {
        for source in [COMMANDS, DEBUG, WHICH_KEY] {
            run(source, env, ctx);
        }
    }

    fn run(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> LispExp<Ctx> {
        let ast = Parser::new(&format!("(progn {src})"))
            .next()
            .expect("the test must parse");
        eval(&ast, env.clone(), ctx).unwrap_or_else(|why| panic!("evaluating {src}: {why:?}"))
    }

    fn text(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> String {
        match run(src, env, ctx) {
            LispExp::String(text) => text.to_string(),
            other => panic!("expected a string from {src}, got {other:?}"),
        }
    }

    fn press(ch: char, ctrl: bool, ctx: &Ctx, env: &Arc<Env<Ctx>>) {
        ctx.handle_key_event(
            KeyEvent {
                code: KeyCode::Char(ch),
                modifiers: KeyModifiers {
                    ctrl,
                    ..KeyModifiers::default()
                },
            },
            env,
        );
    }

    /// The echo area of the frame as it would be drawn now.
    fn echo_area(ctx: &Ctx, env: &Arc<Env<Ctx>>) -> String {
        ctx.snapshot(env, 80, 24).echo_area.join("\n")
    }

    /// Waits as a host would: asks when to come back, lets that much time
    /// pass, and ticks.
    fn wait(ctx: &Ctx, env: &Arc<Env<Ctx>>) -> Option<Duration> {
        let frame = ctx.snapshot(env, 80, 24);
        let due = ctx.next_redraw_in(env, &frame);
        if let Some(due) = due {
            ctx.work().advance(due);
            ctx.tick(env);
        }
        due
    }

    // ----------------------------------------------------------------
    // The hint
    // ----------------------------------------------------------------

    #[test]
    fn a_sequence_that_waits_the_delay_is_asked_about_and_the_answer_shown() {
        let (ctx, env) = editor();
        run("(setq prefix-hint-delay 0.5)", &env, &ctx);
        press('c', true, &ctx, &env);
        assert!(!echo_area(&ctx, &env).contains("hint for"));
        assert_eq!(wait(&ctx, &env), Some(Duration::from_millis(500)));
        assert_eq!(echo_area(&ctx, &env), "hint for C-c");
        assert_eq!(text("(car asked)", &env, &ctx), "C-c");
        // Answered: nothing more to wait for.
        assert_eq!(wait(&ctx, &env), None);
        assert_eq!(run("(length asked)", &env, &ctx), LispExp::number(1.0));
    }

    #[test]
    fn input_activity_without_another_key_does_not_postpone_the_hint() {
        let (ctx, env) = editor();
        press('c', true, &ctx, &env);
        ctx.work().advance(Duration::from_millis(600));
        ctx.note_input_activity();

        let frame = ctx.snapshot(&env, 80, 24);
        assert_eq!(
            ctx.next_redraw_in(&env, &frame),
            Some(Duration::from_millis(400))
        );

        ctx.work().advance(Duration::from_millis(399));
        ctx.tick(&env);
        assert_eq!(echo_area(&ctx, &env), "");

        ctx.note_input_activity();
        ctx.work().advance(Duration::from_millis(1));
        ctx.tick(&env);
        assert_eq!(echo_area(&ctx, &env), "hint for C-c");
    }

    #[test]
    fn the_function_is_given_the_columns_and_the_rows_the_echo_area_has() {
        let (ctx, env) = editor();
        run(
            "(setq max-echo-area-height 6)\n\
             (defun note-hint (keys columns rows) (format \"%s %s\" columns rows))",
            &env,
            &ctx,
        );
        press('c', true, &ctx, &env);
        wait(&ctx, &env);
        assert_eq!(echo_area(&ctx, &env), "80 6");
    }

    #[test]
    fn the_hint_goes_with_the_sequence_and_a_new_one_waits_again() {
        let (ctx, env) = editor();
        press('c', true, &ctx, &env);
        wait(&ctx, &env);
        press('w', false, &ctx, &env);
        press('a', false, &ctx, &env);
        assert!(run("ran", &env, &ctx).is_truthy());
        assert_eq!(echo_area(&ctx, &env), "");
        // The same prefix again is a new sequence: its hint is not the old
        // one, shown at once, but asked for after the wait.
        press('c', true, &ctx, &env);
        assert_eq!(echo_area(&ctx, &env), "");
        assert_eq!(wait(&ctx, &env), Some(Duration::from_secs(1)));
        assert_eq!(echo_area(&ctx, &env), "hint for C-c");
    }

    #[test]
    fn a_hint_on_screen_follows_the_sequence_as_it_grows_at_once() {
        let (ctx, env) = editor();
        press('c', true, &ctx, &env);
        wait(&ctx, &env);
        press('w', false, &ctx, &env);
        // No wait and no tick: the frame after the key has the new hint.
        assert_eq!(echo_area(&ctx, &env), "hint for C-c w");
        press('b', false, &ctx, &env);
        assert_eq!(echo_area(&ctx, &env), "hint for C-c w b");
    }

    #[test]
    fn a_sequence_grown_before_the_hint_came_waits_from_its_last_key() {
        let (ctx, env) = editor();
        press('c', true, &ctx, &env);
        ctx.snapshot(&env, 80, 24);
        ctx.next_redraw_in(&env, &ctx.snapshot(&env, 80, 24));
        ctx.work().advance(Duration::from_millis(600));
        press('w', false, &ctx, &env);
        assert_eq!(echo_area(&ctx, &env), "");
        assert_eq!(wait(&ctx, &env), Some(Duration::from_secs(1)));
        assert_eq!(echo_area(&ctx, &env), "hint for C-c w");
        assert_eq!(run("(length asked)", &env, &ctx), LispExp::number(1.0));
    }

    #[test]
    fn a_mistyped_key_ends_the_hint_and_says_the_sequence_is_undefined() {
        let (ctx, env) = editor();
        press('c', true, &ctx, &env);
        wait(&ctx, &env);
        press('w', false, &ctx, &env);
        press('z', false, &ctx, &env);
        assert_eq!(echo_area(&ctx, &env), "C-c w z is undefined");
    }

    #[test]
    fn with_no_function_a_sequence_is_not_waited_on() {
        let (ctx, env) = editor();
        run("(setq prefix-hint-function nil)", &env, &ctx);
        press('c', true, &ctx, &env);
        assert_eq!(wait(&ctx, &env), None);
        assert!(run("asked", &env, &ctx).is_nil());
    }

    #[test]
    fn a_function_that_fails_is_logged_once_and_shows_nothing() {
        let (ctx, env) = editor();
        run(
            "(defun note-hint (keys columns rows) (signal 'error (list \"no hint today\")))",
            &env,
            &ctx,
        );
        press('c', true, &ctx, &env);
        wait(&ctx, &env);
        assert_eq!(echo_area(&ctx, &env), "");
        let failures = ctx
            .get_logs()
            .iter()
            .filter(|line| line.contains("prefix-hint-function") && line.contains("no hint today"))
            .count();
        assert_eq!(failures, 1);
        assert_eq!(wait(&ctx, &env), None);
    }

    #[test]
    fn a_question_in_the_echo_area_comes_before_the_hint() {
        let (ctx, env) = editor();
        press('c', true, &ctx, &env);
        wait(&ctx, &env);
        run(
            "(set-transient-keymap (list (cons \"C-c w a\" 'clear-transient-keymap)) \"Sure?\" t)",
            &env,
            &ctx,
        );
        assert_eq!(echo_area(&ctx, &env), "Sure?");
    }

    // ----------------------------------------------------------------
    // which-key
    // ----------------------------------------------------------------

    #[test]
    fn which_key_lists_each_next_key_once_with_its_command_or_prefix() {
        let (ctx, env) = editor();
        load(&ctx, &env);
        run(
            "(define-key nil \"C-c w d\" 'forward-char)\n\
             (define-key nil \"C-c w b e\" 'backward-char)",
            &env,
            &ctx,
        );
        let hint = text("(which-key-hint \"C-c w\" 80 6)", &env, &ctx);
        assert!(hint.contains("a → lambda"), "{hint}");
        assert!(hint.contains("b → +prefix"), "{hint}");
        assert!(hint.contains("d → forward-char"), "{hint}");
        assert_eq!(hint.matches("b →").count(), 1, "{hint}");
        assert!(run("(which-key-hint \"C-c w a\" 80 6)", &env, &ctx).is_nil());
    }

    #[test]
    fn which_key_fills_its_columns_one_after_the_other() {
        let (ctx, env) = editor();
        load(&ctx, &env);
        run(
            "(dolist (key '(\"d\" \"e\" \"f\" \"g\"))\n\
               (define-key nil (concat \"C-c w \" key) 'forward-char))",
            &env,
            &ctx,
        );
        // Six entries, each 16 columns wide with the gap: two columns in 40,
        // three rows, the first column a to d.
        let hint = text("(which-key-hint \"C-c w\" 40 6)", &env, &ctx);
        let rows: Vec<&str> = hint.lines().collect();
        assert_eq!(rows.len(), 3, "{hint}");
        assert!(rows[0].starts_with("a → lambda"), "{hint}");
        assert!(rows[0].contains("e → forward-char"), "{hint}");
        assert!(rows[2].starts_with("d → forward-char"), "{hint}");
        assert!(rows.iter().all(|row| row.chars().count() <= 40), "{hint}");
    }

    #[test]
    fn a_list_too_long_for_its_rows_says_how_many_keys_it_left_out() {
        let (ctx, env) = editor();
        load(&ctx, &env);
        run(
            "(dolist (key '(\"d\" \"e\" \"f\" \"g\" \"h\" \"i\" \"j\" \"k\"))\n\
               (define-key nil (concat \"C-c w \" key) 'forward-char))",
            &env,
            &ctx,
        );
        // Ten entries in one column of three rows: two shown, and the line
        // that says what is missing.
        let hint = text("(which-key-hint \"C-c w\" 20 3)", &env, &ctx);
        let rows: Vec<&str> = hint.lines().collect();
        assert_eq!(rows.len(), 3, "{hint}");
        assert_eq!(rows[2], "… and 8 more", "{hint}");
        // One row is room for that line alone.
        assert_eq!(text("(which-key-hint \"C-c w\" 20 1)", &env, &ctx), "… and 10 more");
        // With help, the line says how to see them all.
        run("(defun describe-prefix-keys (prefix) nil)", &env, &ctx);
        let hint = text("(which-key-hint \"C-c w\" 20 3)", &env, &ctx);
        assert!(hint.ends_with("… and 8 more: C-c w C-h lists them all"), "{hint}");
    }

    #[test]
    fn a_long_command_name_is_cut_to_its_column() {
        let (ctx, env) = editor();
        load(&ctx, &env);
        run(
            "(setq which-key-max-description-length 8)\n\
             (define-key nil \"C-c w d\" 'a-command-with-a-long-name)",
            &env,
            &ctx,
        );
        let hint = text("(which-key-hint \"C-c w\" 80 6)", &env, &ctx);
        assert!(hint.contains("d → a-comma…"), "{hint}");
    }

    #[test]
    fn which_key_mode_names_its_function_and_leaves_another_alone() {
        let (ctx, env) = editor();
        load(&ctx, &env);
        run("(which-key-mode 1)", &env, &ctx);
        assert_eq!(
            run("prefix-hint-function", &env, &ctx),
            LispExp::symbol("which-key-hint".into())
        );
        run("(which-key-mode -1)", &env, &ctx);
        assert!(run("prefix-hint-function", &env, &ctx).is_nil());
        run("(setq prefix-hint-function 'note-hint) (which-key-mode -1)", &env, &ctx);
        assert_eq!(
            run("prefix-hint-function", &env, &ctx),
            LispExp::symbol("note-hint".into())
        );
    }

    #[test]
    fn which_key_shows_the_keys_after_a_prefix_that_waited() {
        let (ctx, env) = editor();
        load(&ctx, &env);
        run("(which-key-mode 1)", &env, &ctx);
        press('c', true, &ctx, &env);
        press('w', false, &ctx, &env);
        wait(&ctx, &env);
        let shown = echo_area(&ctx, &env);
        assert!(shown.contains("a → lambda"), "{shown}");
        assert!(shown.contains("b → +prefix"), "{shown}");
    }

    #[test]
    fn named_prefixes_show_the_map_at_the_next_step_even_after_remapping() {
        let (ctx, env) = editor();
        load(&ctx, &env);
        run(
            r#"(make-keymap 'tools) (make-keymap 'files)
               (define-prefix nil "C-c t" 'tools)
               (define-prefix 'tools "f" 'files)
               (define-map-key 'files "o" 'find-file)
               (remap-prefix 'tools "f" "s")"#,
            &env,
            &ctx,
        );
        let hint = text(r#"(which-key-hint "C-c" 100 6)"#, &env, &ctx);
        assert!(hint.contains("t → +tools"), "{hint}");
        assert!(hint.contains("w → +prefix"), "{hint}");
        assert_eq!(
            text(r#"(which-key-hint "C-c t" 80 6)"#, &env, &ctx),
            "s → +files"
        );
    }

    #[test]
    fn module_hints_follow_the_delay_and_leave_dispatch_alone() {
        let (ctx, env) = editor();
        run(
            r#"(define-key nil "a" '(set-prefix-hint "a" '(("b" . "more"))))
               (define-key nil "b" '(set-prefix-hint "a b" '(("q" . quit))))
               (define-key nil "q" '(setq ran t))"#,
            &env,
            &ctx,
        );
        press('a', false, &ctx, &env);
        assert_eq!(wait(&ctx, &env), Some(Duration::from_secs(1)));
        assert_eq!(echo_area(&ctx, &env), "hint for a");
        press('b', false, &ctx, &env);
        assert_eq!(echo_area(&ctx, &env), "hint for a b");
        assert_eq!(
            text(r#"(cdar (prefix-hint-entries "a b"))"#, &env, &ctx),
            "quit"
        );
        press('q', false, &ctx, &env);
        assert!(run("ran", &env, &ctx).is_truthy());
        assert!(run(r#"(prefix-hint-entries "a b")"#, &env, &ctx).is_nil());
        assert!(!echo_area(&ctx, &env).contains("hint for"));
    }
}
