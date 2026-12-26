//! C-g while a command runs, asked from another thread as a front end's key
//! reader asks, and `command-fuel`, the budget a command starts with.
//!
//! Design: `doc/architettura-editor.typ, <interruzione>`.
#[cfg(test)]
mod tests {
    use crate::buffer::gap_buffer::GapBuffer;
    use crate::editor::{EditorState, create_global_env};
    use crate::input::{KeyCode, KeyEvent, KeyModifiers};
    use risp::{Env, EvalError, LispContext, LispExp, Parser, eval};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    type Ctx = EditorState<GapBuffer>;
    type Outcome = Result<LispExp<Ctx>, EvalError<Ctx>>;

    fn editor() -> (Ctx, Arc<Env<Ctx>>) {
        create_global_env::<GapBuffer>().expect("global env must build")
    }

    /// An editor with `defcommand`, and `report-error`, which says a failed
    /// command's error in the echo area.
    fn editor_with_commands() -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = editor();
        for source in [
            include_str!("../../lisp/base/debug.lisp"),
            include_str!("../../lisp/base/commands.lisp"),
        ] {
            eval_str(source, &env, &ctx).expect("the base Lisp must load");
        }
        (ctx, env)
    }

    fn eval_str(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> Outcome {
        let ast = Parser::new(&format!("(progn {src})"))
            .next()
            .expect("the test must parse");
        eval(&ast, env.clone(), ctx)
    }

    /// Evaluates SRC as a command does, in an entry of its own.
    fn command(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> Outcome {
        let _command = ctx.begin_command();
        eval_str(src, env, ctx)
    }

    fn variable(name: &str, env: &Arc<Env<Ctx>>) -> String {
        env.get_variable(name).map_or("void".to_string(), |value| {
            risp::write_readable(&value).expect("printable")
        })
    }

    fn is_quit(outcome: &Outcome) -> bool {
        matches!(outcome, Err(EvalError::Signal { symbol, data })
            if risp::lisp_display(symbol) == "quit" && data.is_nil())
    }

    /// Runs BODY while another thread presses C-g, as the terminal's reader
    /// does, every millisecond until BODY returns, once READY, a variable of
    /// ENV, is set, if one is given; returns what BODY answered and how long
    /// after the first press that stopped a command it came.
    fn while_pressing<T>(
        ctx: &Ctx,
        ready: Option<(&Arc<Env<Ctx>>, &'static str)>,
        body: impl FnOnce() -> T,
    ) -> (T, Option<Duration>) {
        let handle = ctx.quit_handle();
        let done = Arc::new(AtomicBool::new(false));
        let ready = ready.map(|(env, name)| (env.clone(), name));
        let presser = {
            let done = done.clone();
            std::thread::spawn(move || {
                let mut first = None;
                while !done.load(Ordering::Relaxed) {
                    let set = ready.as_ref().is_none_or(|(env, name)| {
                        env.get_variable(name)
                            .is_some_and(|value| value.is_truthy())
                    });
                    if set && handle.quit() && first.is_none() {
                        first = Some(Instant::now());
                    }
                    std::thread::sleep(Duration::from_millis(1));
                }
                first
            })
        };
        let answer = body();
        let ended = Instant::now();
        done.store(true, Ordering::Relaxed);
        let first = presser.join().expect("the presser must not panic");
        (
            answer,
            first.map(|pressed| ended.saturating_duration_since(pressed)),
        )
    }

    fn key(c: char, ctrl: bool) -> KeyEvent {
        KeyEvent {
            code: KeyCode::Char(c),
            modifiers: KeyModifiers {
                ctrl,
                ..KeyModifiers::default()
            },
        }
    }

    #[test]
    fn c_g_stops_a_loop_that_never_ends_at_once() {
        let (ctx, env) = editor();
        let (outcome, after) = while_pressing(&ctx, None, || command("(while t nil)", &env, &ctx));
        assert!(is_quit(&outcome), "{outcome:?}");
        let after = after.expect("a press must have found the command running");
        assert!(
            after < Duration::from_millis(50),
            "stopped {after:?} after C-g"
        );
    }

    #[test]
    fn a_handler_of_every_error_does_not_carry_the_command_on() {
        // `error` and `t` catch every condition here, `quit` too: the quit
        // holds until the command ends, so the handler cannot go on with it.
        let (ctx, env) = editor();
        let (outcome, after) = while_pressing(&ctx, Some((&env, "started")), || {
            command(
                "(condition-case nil (progn (setq started t) (while t nil)) (error 'caught)) \
                 (setq after t)",
                &env,
                &ctx,
            )
        });
        assert!(is_quit(&outcome), "{outcome:?}");
        assert!(after.is_some(), "a press must have found the loop running");
        assert_eq!(variable("after", &env), "void");
    }

    #[test]
    fn the_cleanups_of_unwind_protect_still_run_to_their_end() {
        let (ctx, env) = editor();
        let (outcome, after) = while_pressing(&ctx, Some((&env, "started")), || {
            command(
                "(unwind-protect (progn (setq started t) (while t nil)) \
                   (let ((i 0)) (while (< i 1000) (setq i (+ i 1))) (setq cleaned i)))",
                &env,
                &ctx,
            )
        });
        assert!(is_quit(&outcome), "{outcome:?}");
        assert!(after.is_some(), "a press must have found the loop running");
        assert_eq!(variable("cleaned", &env), "1000");
    }

    #[test]
    fn the_quit_holds_on_the_command_thread_until_its_command_ends() {
        let (ctx, env) = editor();
        let handle = ctx.quit_handle();
        assert!(!handle.quit(), "with nothing running, C-g is a key");
        assert_eq!(command("(+ 1 2)", &env, &ctx), Ok(LispExp::number(3.0)));

        let outer = ctx.begin_command();
        assert!(handle.quit(), "a command runs: the key is spent on it");
        assert!(handle.quit(), "and a second press too, until it ends");
        assert!(is_quit(&eval_str("(+ 1 2)", &env, &ctx)));
        assert!(
            is_quit(&command("(+ 1 2)", &env, &ctx)),
            "an entry inside the command is the command's"
        );

        // A job's step on a worker evaluates for the same editor and goes on.
        let worker = {
            let (ctx, env) = (ctx.clone(), env.clone());
            std::thread::spawn(move || {
                ctx.begin_thread_evaluation();
                eval_str(
                    "(let ((i 0)) (while (< i 1000) (setq i (+ i 1))) i)",
                    &env,
                    &ctx,
                )
            })
        };
        assert_eq!(
            worker.join().expect("the worker must not panic"),
            Ok(LispExp::number(1000.0))
        );

        drop(outer);
        assert_eq!(command("(+ 1 2)", &env, &ctx), Ok(LispExp::number(3.0)));
        assert!(!handle.quit(), "nothing runs again");
    }

    #[test]
    fn a_command_stopped_by_c_g_says_quit_as_emacs_does() {
        let (ctx, env) = editor_with_commands();
        eval_str(
            r#"(defcommand spin () () (while t nil))
               (define-key nil "C-c s" 'spin)"#,
            &env,
            &ctx,
        )
        .expect("setup");
        ctx.handle_key_event(key('c', true), &env);
        let ((), after) =
            while_pressing(&ctx, None, || ctx.handle_key_event(key('s', false), &env));
        assert!(
            after.is_some(),
            "a press must have found the command running"
        );
        assert_eq!(ctx.get_echo_message(), "Quit");
        assert_eq!(
            command("(+ 1 2)", &env, &ctx),
            Ok(LispExp::number(3.0)),
            "and the next command runs"
        );
    }

    #[test]
    fn c_g_stops_a_keyboard_macro_and_says_so() {
        // The command the macro plays fails inside the macro's own, which the
        // quit still holds: its report runs to its end all the same. Before
        // that command begins, C-g stops the macro's own, which says Quit.
        let (ctx, env) = editor_with_commands();
        eval_str(
            r#"(define-key nil "C-c s" '(progn (setq spinning t) (while t nil)))
               (define-kbd-macro 'spin-twice "C-c s C-c s")
               (define-key nil "C-c m" 'spin-twice)"#,
            &env,
            &ctx,
        )
        .expect("setup");
        ctx.handle_key_event(key('c', true), &env);
        let ((), after) = while_pressing(&ctx, Some((&env, "spinning")), || {
            ctx.handle_key_event(key('m', false), &env)
        });
        assert!(after.is_some(), "a press must have found the macro running");
        assert_eq!(
            ctx.get_echo_message(),
            "Macro stopped: a command in it failed",
            "the macro stopped at the first playing, as at any failure"
        );
        let logs = ctx.get_logs();
        assert!(
            !logs
                .iter()
                .any(|line| line.contains("report-error hook itself failed")),
            "the report of the quit ran: {logs:?}"
        );
        assert_eq!(command("(+ 1 2)", &env, &ctx), Ok(LispExp::number(3.0)));
    }

    #[test]
    fn command_fuel_is_the_budget_of_the_commands_that_start_after_it() {
        let (ctx, env) = editor_with_commands();
        eval_str(
            r#"(defcommand count-up () ()
                 (setq counted nil)
                 (let ((i 0)) (while (< i 100000) (setq i (+ i 1))))
                 (setq counted t))
               (defcommand lower-then-count () ()
                 (setq command-fuel 20000)
                 (count-up))
               (define-key nil "C-c u" 'count-up)
               (define-key nil "C-c l" 'lower-then-count)"#,
            &env,
            &ctx,
        )
        .expect("setup");
        let press = |c: char| {
            ctx.handle_key_event(key('c', true), &env);
            ctx.handle_key_event(key(c, false), &env);
        };

        press('u');
        assert_eq!(variable("counted", &env), "t", "the default lets it count");

        press('l');
        assert_eq!(
            variable("counted", &env),
            "t",
            "set inside a command, it waits for the next"
        );

        press('u');
        assert_eq!(variable("counted", &env), "nil", "20000 does not");
        assert_eq!(
            ctx.get_echo_message(),
            "The command ran too long, and was stopped"
        );

        eval_str(r#"(setq command-fuel "much")"#, &env, &ctx).expect("setq");
        press('u');
        assert_eq!(
            variable("counted", &env),
            "t",
            "anything but a number counts as the default"
        );
    }

    #[test]
    fn a_command_measured_costs_what_it_spends() {
        // Giving the meter the budget refills the thread's fuel: done at
        // every command, it was what a measurement of a keystroke counted.
        let (ctx, env) = editor_with_commands();
        let ((), spent) = risp::measure(&ctx.fuel_meter(), || {
            ctx.handle_key_event(key('a', false), &env)
        });
        assert!(spent > 0 && spent < 100_000, "a keystroke spent {spent}");
    }
}
