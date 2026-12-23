//! Commands: the registry, `call-interactively` and M-x, through the real
//! flow of keys into `handle_key_event`, text typed in the prompt and Return:
//! a command that takes arguments finishes several events after the key that
//! started it.
//!
//! Design: `doc/architettura-editor.typ, <comandi>`.
#[cfg(test)]
mod tests {
    use crate::buffer::{BufferTrait, gap_buffer::GapBuffer};
    use crate::editor::{EditorState, create_global_env};
    use crate::input::{KeyCode, KeyEvent, KeyModifiers};
    use risp::{Env, EvalError, LispExp, Parser, eval};
    use std::sync::Arc;

    type Ctx = EditorState<GapBuffer>;

    fn eval_str(
        source: &str,
        env: &Arc<Env<Ctx>>,
        ctx: &Ctx,
    ) -> Result<LispExp<Ctx>, EvalError<Ctx>> {
        let ast = Parser::new(&format!("(progn {source})"))
            .next()
            .expect("test source must parse");
        eval(&ast, env.clone(), ctx)
    }

    /// A booted editor with no `.lisp` file loaded at all.
    ///
    /// Everything the command system needs is in Rust, so this is the harness
    /// most tests here use -- if a command test needs a `.lisp` file to pass,
    /// that is the bug.
    fn bare() -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("create_global_env failed");
        env.set_variable("frame-width".into(), LispExp::number(80.0));
        env.set_variable("frame-height".into(), LispExp::number(24.0));
        (ctx, env)
    }

    /// A booted editor with the standard Lisp layers loaded, in the order
    /// `init.lisp` uses them. Only needed by tests that use `defcommand`,
    /// which is sugar defined in `commands.lisp`.
    fn setup() -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("create_global_env failed");
        env.set_variable("frame-width".into(), LispExp::number(80.0));
        env.set_variable("frame-height".into(), LispExp::number(24.0));
        for (name, source) in [
            ("debug.lisp", include_str!("../../lisp/base/debug.lisp")),
            (
                "minibuffer.lisp",
                include_str!("../../lisp/base/minibuffer.lisp"),
            ),
            (
                "commands.lisp",
                include_str!("../../lisp/base/commands.lisp"),
            ),
        ] {
            eval_str(source, &env, &ctx).unwrap_or_else(|e| panic!("loading {name} failed: {e:?}"));
        }
        (ctx, env)
    }

    fn key(c: char) -> KeyEvent {
        KeyEvent {
            code: KeyCode::Char(c),
            modifiers: KeyModifiers::default(),
        }
    }

    fn plain(code: KeyCode) -> KeyEvent {
        KeyEvent {
            code,
            modifiers: KeyModifiers::default(),
        }
    }

    fn meta(c: char) -> KeyEvent {
        KeyEvent {
            code: KeyCode::Char(c),
            modifiers: KeyModifiers {
                alt: true,
                ..Default::default()
            },
        }
    }

    /// Type SOURCE into the open minibuffer and press Return.
    fn type_and_confirm(ctx: &Ctx, env: &Arc<Env<Ctx>>, text: &str) {
        for c in text.chars() {
            ctx.handle_key_event(key(c), env);
        }
        ctx.handle_key_event(plain(KeyCode::Enter), env);
    }

    fn current_buffer(ctx: &Ctx) -> String {
        ctx.get_current_buffer_name()
    }

    // ---------------------------------------------------------------
    // The registry
    // ---------------------------------------------------------------

    /// Built-in commands are registered from Rust, next to the primitive they
    /// name, so they cannot be missed by a `.lisp` file failing to load.
    #[test]
    fn built_in_commands_are_registered_from_rust() {
        let (ctx, env) = setup();
        for name in ["find-file", "save-buffer", "next-line", "quit"] {
            assert_eq!(
                eval_str(&format!("(commandp '{name})"), &env, &ctx).expect("commandp"),
                LispExp::t(),
                "{name} should be a command"
            );
        }
        // An ordinary function is not a command just by existing.
        assert!(
            eval_str("(commandp 'car)", &env, &ctx)
                .expect("commandp")
                .is_nil()
        );
    }

    /// `find-file` takes a path, so it declares one file argument. This is the
    /// binding that was impossible before: a keystroke has no path to give.
    #[test]
    fn a_command_reports_the_arguments_the_editor_will_collect() {
        let (ctx, env) = setup();
        let specs = eval_str("(command-args 'find-file)", &env, &ctx).expect("command-args");
        assert_eq!(
            format!("{specs:?}"),
            "((file \"Find file: \"))",
            "find-file should declare one file argument"
        );
        assert!(
            eval_str("(command-args 'save-buffer)", &env, &ctx)
                .expect("command-args")
                .is_nil(),
            "save-buffer takes no arguments"
        );
    }

    /// `defcommand` defines an ordinary function *and* registers it. Calling it
    /// from Lisp is a plain call -- no prompting, no ceremony.
    #[test]
    fn defcommand_defines_a_normal_function_and_registers_it() {
        let (ctx, env) = setup();
        eval_str(
            r#"(defcommand greet (who) ("sGreet whom: ") (concat "hello " who))"#,
            &env,
            &ctx,
        )
        .expect("defcommand");

        assert_eq!(
            eval_str("(greet \"world\")", &env, &ctx).expect("direct call"),
            LispExp::string("hello world".into()),
            "a command called directly from Lisp is just a function call"
        );
        assert_eq!(
            eval_str("(commandp 'greet)", &env, &ctx).expect("commandp"),
            LispExp::t()
        );
    }

    /// Specs and parameters cannot drift apart: the mismatch is an error when
    /// the command is defined, not a `WrongNumberOfArguments` the first time
    /// somebody runs it.
    #[test]
    fn a_spec_list_that_disagrees_with_the_parameters_is_rejected_at_definition() {
        let (ctx, env) = setup();
        let err = eval_str(
            r#"(defcommand two-args (a b) ("sOne: ") (list a b))"#,
            &env,
            &ctx,
        )
        .expect_err("registering 1 spec for 2 parameters must fail");
        assert!(
            format!("{err:?}").contains("argument spec"),
            "unhelpful error for a spec/parameter mismatch: {err:?}"
        );
    }

    /// A bad spec code is caught when the command is defined, too.
    #[test]
    fn an_unknown_argument_code_is_rejected() {
        let (ctx, env) = setup();
        let err = eval_str(r#"(register-command 'nope '("zBad: "))"#, &env, &ctx)
            .expect_err("an unknown spec code must fail");
        assert!(
            format!("{err:?}").contains('z'),
            "the error should name the offending code: {err:?}"
        );
    }

    /// A prompt is everything after the code's one character, so a spec
    /// written "s:Face: " asks ":Face: ".
    #[test]
    fn no_command_asks_with_a_colon_in_front_of_its_prompt() {
        let (ctx, env) = bare();
        crate::tests::shipped::load_default_modules(&env, &ctx);
        let names = eval_str("(all-commands)", &env, &ctx).expect("all-commands");
        let mut wrong = Vec::new();
        for name in names.iter() {
            let LispExp::String(name) = name else {
                panic!("a command's name, not {name:?}");
            };
            let specs = eval_str(&format!("(command-specs {:?})", name.as_str()), &env, &ctx)
                .expect("command-specs");
            for spec in specs.iter() {
                let LispExp::String(spec) = spec else {
                    panic!("{name}: a spec is a string, not {spec:?}");
                };
                if spec.chars().nth(1) == Some(':') {
                    wrong.push(format!("{name}: {spec:?}"));
                }
            }
        }
        assert!(
            wrong.is_empty(),
            "prompts that begin with a colon:\n{}",
            wrong.join("\n")
        );
    }

    // ---------------------------------------------------------------
    // Key dispatch
    // ---------------------------------------------------------------

    /// The gap this whole feature exists to close. A key bound to a command
    /// that needs an argument now prompts for it, which is why `find-file`
    /// could not be bound to a key before.
    #[test]
    fn a_key_bound_to_a_command_with_an_argument_prompts_for_it() {
        let (ctx, env) = setup();
        eval_str(
            r#"(progn
                 (setq probe nil)
                 (defcommand probe-cmd (text) ("sSay: ") (setq probe text))
                 (define-key nil "C-t" 'probe-cmd))"#,
            &env,
            &ctx,
        )
        .expect("setup");

        ctx.handle_key_event(
            KeyEvent {
                code: KeyCode::Char('t'),
                modifiers: KeyModifiers {
                    ctrl: true,
                    ..Default::default()
                },
            },
            &env,
        );
        assert_eq!(
            current_buffer(&ctx),
            "*Minibuffer*",
            "pressing the key should have opened a prompt for the argument"
        );

        type_and_confirm(&ctx, &env, "hi");
        assert_eq!(
            env.get_variable("probe").expect("probe must be bound"),
            LispExp::string("hi".into()),
            "the command should have run with the text read from the minibuffer"
        );
    }

    /// Cancelling a prompt must abort the command rather than run it with a
    /// half-collected argument list.
    #[test]
    fn cancelling_a_prompt_abandons_the_command() {
        let (ctx, env) = setup();
        eval_str(
            r#"(progn
                 (setq probe 'untouched)
                 (defcommand probe-cmd (text) ("sSay: ") (setq probe text))
                 (define-key nil "C-t" 'probe-cmd))"#,
            &env,
            &ctx,
        )
        .expect("setup");

        ctx.handle_key_event(
            KeyEvent {
                code: KeyCode::Char('t'),
                modifiers: KeyModifiers {
                    ctrl: true,
                    ..Default::default()
                },
            },
            &env,
        );
        ctx.handle_key_event(plain(KeyCode::Esc), &env);

        assert_eq!(
            env.get_variable("probe").expect("probe must be bound"),
            LispExp::symbol("untouched".into()),
            "escaping the prompt must not run the command"
        );
    }

    /// Typing is bound as `(self-insert "a")` -- arguments already supplied --
    /// so it keeps its old path and is not routed through `call-interactively`.
    #[test]
    fn ordinary_typing_still_reaches_the_buffer() {
        let (ctx, env) = setup();
        let length = || {
            ctx.with_buffer("*scratch*", |b| b.text.len())
                .expect("*scratch*")
        };
        let before = length();
        for c in "abc".chars() {
            ctx.handle_key_event(key(c), &env);
        }
        assert_eq!(length() - before, 3);
    }

    /// Return in a prompt confirms it. `install_minibuffer` binds Enter,
    /// Escape and Tab to bare symbols, which the key path has to run as calls
    /// rather than read as variables; a test that evaluates
    /// `(minibuffer-confirm)` itself would not see it.
    #[test]
    fn pressing_return_in_the_minibuffer_confirms_it() {
        let (ctx, env) = setup();
        eval_str(
            r#"(progn (setq got nil)
                      (minibuffer-read "P" (lambda (i) (setq got i)) nil nil))"#,
            &env,
            &ctx,
        )
        .expect("opening the prompt");
        assert_eq!(current_buffer(&ctx), "*Minibuffer*");

        type_and_confirm(&ctx, &env, "typed");
        assert_eq!(
            env.get_variable("got").expect("got must be bound"),
            LispExp::string("typed".into()),
            "Return in the minibuffer must run minibuffer-confirm"
        );
        assert_ne!(
            current_buffer(&ctx),
            "*Minibuffer*",
            "confirming should have closed the minibuffer"
        );
    }

    /// The same for Escape, which was broken in exactly the same way.
    #[test]
    fn pressing_escape_in_the_minibuffer_cancels_it() {
        let (ctx, env) = setup();
        eval_str(
            r#"(progn (setq cancelled nil)
                      (minibuffer-read "P" nil nil (lambda () (setq cancelled t))))"#,
            &env,
            &ctx,
        )
        .expect("opening the prompt");

        ctx.handle_key_event(plain(KeyCode::Esc), &env);
        assert_eq!(
            env.get_variable("cancelled")
                .expect("cancelled must be bound"),
            LispExp::t(),
            "Escape in the minibuffer must run minibuffer-cancel"
        );
    }

    /// And for `C-g`, Emacs' way out of a question: in a prompt it cancels,
    /// although the global map binds it to `keyboard-quit`, which knows
    /// nothing of prompts.
    #[test]
    fn pressing_c_g_in_the_minibuffer_cancels_it() {
        let (ctx, env) = setup();
        eval_str(
            include_str!("../../lisp/base/common-keymaps.lisp"),
            &env,
            &ctx,
        )
        .expect("common-keymaps.lisp must load");
        eval_str(
            r#"(progn (setq cancelled nil)
                      (minibuffer-read "P" nil nil (lambda () (setq cancelled t))))"#,
            &env,
            &ctx,
        )
        .expect("opening the prompt");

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
        assert_eq!(
            env.get_variable("cancelled")
                .expect("cancelled must be bound"),
            LispExp::t(),
            "C-g in the minibuffer must run minibuffer-cancel"
        );
        assert!(!ctx.has_buffer("*Minibuffer*"), "and the prompt is closed");
    }

    // ---------------------------------------------------------------
    // Prompt titles
    // ---------------------------------------------------------------

    /// The minibuffer's border label, as the renderer would draw it.
    fn prompt_title(ctx: &Ctx, env: &Arc<Env<Ctx>>) -> String {
        let frame = ctx.snapshot(env, 80, 24);
        frame
            .views
            .iter()
            .find(|v| v.buffer_name == "*Minibuffer*")
            .expect("a minibuffer must be open")
            .title
            .clone()
            .expect("the minibuffer must be titled with its prompt")
    }

    /// A prompt says what it asks, and no more: the name of the command that
    /// asked would take columns from the answer.
    #[test]
    fn an_argument_prompt_is_the_argument_s_own() {
        let (ctx, env) = bare();
        eval_str(
            r#"(progn (defun probe-cmd (p) p)
                      (register-command 'probe-cmd '("fFind file: ")))"#,
            &env,
            &ctx,
        )
        .expect("setup");

        ctx.handle_key_event(meta('x'), &env);
        assert_eq!(prompt_title(&ctx, &env), "M-x", "M-x labels itself");

        type_and_confirm(&ctx, &env, "probe-cmd");
        assert_eq!(prompt_title(&ctx, &env), "Find file: ");
    }

    /// With more than one argument the prompt also says which one, so two
    /// questions in a row cannot be mistaken for each other.
    #[test]
    fn a_multi_argument_prompt_says_which_argument_it_is_on() {
        let (ctx, env) = bare();
        eval_str(
            r#"(progn (defun probe-cmd (a b) (list a b))
                      (register-command 'probe-cmd '("sReplace: " "sWith: ")))"#,
            &env,
            &ctx,
        )
        .expect("setup");

        ctx.handle_key_event(meta('x'), &env);
        type_and_confirm(&ctx, &env, "probe-cmd");
        assert_eq!(prompt_title(&ctx, &env), "(1/2) Replace: ");

        type_and_confirm(&ctx, &env, "x");
        assert_eq!(prompt_title(&ctx, &env), "(2/2) With: ");
    }

    /// `minibuffer-read` called straight from Lisp -- as M-: does -- has no
    /// command behind it, so its prompt is shown exactly as given.
    #[test]
    fn a_prompt_with_no_command_behind_it_is_left_alone() {
        let (ctx, env) = bare();
        eval_str(r#"(minibuffer-read "Eval:" nil nil nil)"#, &env, &ctx).expect("prompt");
        assert_eq!(prompt_title(&ctx, &env), "Eval:");
    }

    // ---------------------------------------------------------------
    // M-x
    // ---------------------------------------------------------------

    #[test]
    fn m_x_runs_a_command_by_name() {
        let (ctx, env) = setup();
        eval_str(
            r#"(progn (setq probe nil)
                      (defcommand probe-cmd () nil (setq probe 'ran)))"#,
            &env,
            &ctx,
        )
        .expect("setup");

        ctx.handle_key_event(meta('x'), &env);
        assert_eq!(current_buffer(&ctx), "*Minibuffer*", "M-x should prompt");

        type_and_confirm(&ctx, &env, "probe-cmd");
        assert_eq!(
            env.get_variable("probe").expect("probe must be bound"),
            LispExp::symbol("ran".into())
        );
    }

    /// C-u after the first key of a sequence is a key of it, not an argument.
    #[test]
    fn c_u_after_a_prefix_key_completes_the_sequence() {
        let (ctx, env) = bare();
        eval_str(
            r#"(progn (setq probe nil)
                      (defun probe-sequence (arg) (setq probe (list 'ran arg)))
                      (register-command 'probe-sequence '("P"))
                      (define-key nil "C-c C-u" 'probe-sequence))"#,
            &env,
            &ctx,
        )
        .expect("setup");
        ctx.handle_key_event(key_with('c', true), &env);
        ctx.handle_key_event(key_with('u', true), &env);
        assert_eq!(
            env.get_variable("probe").expect("probe must be bound"),
            LispExp::proper_list(vec![LispExp::symbol("ran".into()), LispExp::nil()])
        );
        // Before a sequence, it is still the argument.
        ctx.handle_key_event(key_with('u', true), &env);
        ctx.handle_key_event(key_with('c', true), &env);
        ctx.handle_key_event(key_with('u', true), &env);
        assert_eq!(
            env.get_variable("probe").expect("probe must be bound"),
            LispExp::proper_list(vec![
                LispExp::symbol("ran".into()),
                LispExp::proper_list(vec![LispExp::number(4.0)])
            ])
        );
    }

    /// The prefix argument typed before M-x is the command's, as in Emacs,
    /// though M-x's own key has finished by the time the name is read.
    #[test]
    fn m_x_hands_the_prefix_argument_to_the_command_it_runs() {
        let (ctx, env) = bare();
        eval_str(
            r#"(progn (setq probe nil)
                      (defun probe-count (n) (setq probe n))
                      (register-command 'probe-count '("p"))
                      (defun probe-raw (arg) (setq probe arg))
                      (register-command 'probe-raw '("P")))"#,
            &env,
            &ctx,
        )
        .expect("setup");
        let probe = || env.get_variable("probe").expect("probe must be bound");

        ctx.handle_key_event(key_with('u', true), &env);
        ctx.handle_key_event(key('3'), &env);
        ctx.handle_key_event(meta('x'), &env);
        type_and_confirm(&ctx, &env, "probe-count");
        assert_eq!(probe(), LispExp::number(3.0));

        ctx.handle_key_event(key_with('u', true), &env);
        ctx.handle_key_event(key('-'), &env);
        ctx.handle_key_event(meta('x'), &env);
        type_and_confirm(&ctx, &env, "probe-raw");
        assert_eq!(probe(), LispExp::symbol("-".into()));

        // The argument belongs to that one command: the next M-x has none.
        ctx.handle_key_event(meta('x'), &env);
        type_and_confirm(&ctx, &env, "probe-raw");
        assert!(probe().is_nil());

        eval_str(
            r#"(execute-extended-command "probe-raw" '(16))"#,
            &env,
            &ctx,
        )
        .expect("a prefix from Lisp");
        assert_eq!(probe(), LispExp::proper_list(vec![LispExp::number(16.0)]));
        assert!(eval_str(r#"(execute-extended-command "probe-raw" "x")"#, &env, &ctx).is_err());
    }

    /// A command reached through M-x collects its arguments the same way one
    /// reached by a key does -- a second prompt opens after the first closes.
    #[test]
    fn m_x_prompts_for_a_commands_arguments_too() {
        let (ctx, env) = setup();
        eval_str(
            r#"(progn (setq probe nil)
                      (defcommand probe-cmd (text) ("sSay: ") (setq probe text)))"#,
            &env,
            &ctx,
        )
        .expect("setup");

        ctx.handle_key_event(meta('x'), &env);
        type_and_confirm(&ctx, &env, "probe-cmd");
        assert_eq!(
            current_buffer(&ctx),
            "*Minibuffer*",
            "a second prompt should have opened for the command's argument"
        );

        type_and_confirm(&ctx, &env, "chained");
        assert_eq!(
            env.get_variable("probe").expect("probe must be bound"),
            LispExp::string("chained".into())
        );
    }

    /// Two arguments means two prompts in sequence, which is the whole reason
    /// argument collection is a continuation chain rather than a loop.
    #[test]
    fn a_two_argument_command_prompts_twice_and_keeps_the_order() {
        let (ctx, env) = setup();
        eval_str(
            r#"(progn (setq probe nil)
                      (defcommand probe-cmd (from to) ("sFrom: " "sTo: ")
                        (setq probe (concat from "->" to))))"#,
            &env,
            &ctx,
        )
        .expect("setup");

        ctx.handle_key_event(meta('x'), &env);
        type_and_confirm(&ctx, &env, "probe-cmd");
        type_and_confirm(&ctx, &env, "a");
        assert_eq!(
            current_buffer(&ctx),
            "*Minibuffer*",
            "the second argument should still be being prompted for"
        );
        type_and_confirm(&ctx, &env, "b");

        assert_eq!(
            env.get_variable("probe").expect("probe must be bound"),
            LispExp::string("a->b".into()),
            "arguments must reach the command in the order they were prompted"
        );
    }

    /// The command system is mandatory functionality, so it must work with no
    /// `.lisp` file loaded at all -- registry, M-x, its keybinding, argument
    /// collection and completion are all in Rust. `commands.lisp` adds only
    /// `defcommand` sugar.
    ///
    /// This is the test that keeps that true: it boots bare, registers a
    /// command with `register-command` alone, and drives the whole flow from
    /// the M-x keystroke to the command running with a prompted argument.
    #[test]
    fn the_command_system_works_with_no_lisp_files_loaded() {
        let (ctx, env) = bare();
        eval_str(
            r#"(progn (setq probe nil)
                      (defun probe-cmd (text) (setq probe text))
                      (register-command 'probe-cmd '("sSay: ")))"#,
            &env,
            &ctx,
        )
        .expect("registering without commands.lisp");

        ctx.handle_key_event(meta('x'), &env);
        assert_eq!(
            current_buffer(&ctx),
            "*Minibuffer*",
            "M-x must be bound and functional with no .lisp file loaded"
        );

        type_and_confirm(&ctx, &env, "probe-cmd");
        assert_eq!(
            current_buffer(&ctx),
            "*Minibuffer*",
            "the command's argument must still be prompted for"
        );

        type_and_confirm(&ctx, &env, "bare");
        assert_eq!(
            env.get_variable("probe").expect("probe must be bound"),
            LispExp::string("bare".into()),
            "the command must have run with the argument collected in Rust"
        );
    }

    /// Buffer-name arguments complete over the live buffers, with no Lisp
    /// involved.
    #[test]
    fn a_buffer_argument_completes_over_live_buffers() {
        let (ctx, env) = bare();
        eval_str(
            r#"(progn (setq probe nil)
                      (defun probe-cmd (b) (setq probe b))
                      (register-command 'probe-cmd '("bBuffer: ")))"#,
            &env,
            &ctx,
        )
        .expect("setup");

        ctx.handle_key_event(meta('x'), &env);
        type_and_confirm(&ctx, &env, "probe-cmd");
        // Tab completes the buffer name from its first character.
        ctx.handle_key_event(key('*'), &env);
        ctx.handle_key_event(plain(KeyCode::Tab), &env);
        ctx.handle_key_event(plain(KeyCode::Enter), &env);

        assert_eq!(
            env.get_variable("probe").expect("probe must be bound"),
            LispExp::string("*scratch*".into()),
            "Tab should have completed the only matching buffer name"
        );
    }

    /// A numeric argument reaches the command as a number, not the string the
    /// user typed.
    #[test]
    fn a_numeric_argument_is_converted_before_the_command_sees_it() {
        let (ctx, env) = bare();
        eval_str(
            r#"(progn (setq probe nil)
                      (defun probe-cmd (n) (setq probe (+ n 1)))
                      (register-command 'probe-cmd '("nHow many: ")))"#,
            &env,
            &ctx,
        )
        .expect("setup");

        ctx.handle_key_event(meta('x'), &env);
        type_and_confirm(&ctx, &env, "probe-cmd");
        type_and_confirm(&ctx, &env, "41");

        assert_eq!(
            env.get_variable("probe").expect("probe must be bound"),
            LispExp::number(42.0),
            "a number spec must hand the command a number"
        );
    }

    /// An answer that is not a number is asked for again, with the reason in
    /// the echo area, rather than reaching the command as 0; so is no answer.
    #[test]
    fn a_numeric_argument_that_is_no_number_is_asked_for_again() {
        let (ctx, env) = bare();
        eval_str(
            r#"(progn (setq probe nil)
                      (defun probe-cmd (n) (setq probe n))
                      (register-command 'probe-cmd '("nHow many: ")))"#,
            &env,
            &ctx,
        )
        .expect("setup");

        ctx.handle_key_event(meta('x'), &env);
        type_and_confirm(&ctx, &env, "probe-cmd");
        type_and_confirm(&ctx, &env, "abc");
        assert!(env.get_variable("probe").expect("bound").is_nil());
        assert_eq!(ctx.get_echo_message(), "Please enter a number");
        assert_eq!(ctx.get_current_buffer_name(), "*Minibuffer*");

        type_and_confirm(&ctx, &env, "");
        assert!(env.get_variable("probe").expect("bound").is_nil());
        assert_eq!(ctx.get_current_buffer_name(), "*Minibuffer*");

        type_and_confirm(&ctx, &env, "7");
        assert_eq!(
            env.get_variable("probe").expect("bound"),
            LispExp::number(7.0)
        );
        assert_eq!(ctx.get_current_buffer_name(), "*scratch*");
    }

    /// A prompt closed by neither confirm nor cancel abandons its command; the
    /// next one must still collect its own argument and run normally.
    ///
    /// Note what this does *not* cover. `call-interactively` also clears the
    /// pending stack when it starts with no minibuffer open, and that guard is
    /// defensive hygiene rather than a fix for a reachable bug: because the
    /// stack is a stack, a new command is pushed above any orphan and pops
    /// itself off, so an orphan leaks memory but cannot steal input. Removing
    /// the guard does not fail this test, and it is not claimed to.
    #[test]
    fn an_abandoned_prompt_does_not_disturb_the_next_command() {
        let (ctx, env) = bare();
        eval_str(
            r#"(progn (setq first-arg nil) (setq second-arg nil)
                      (defun first-cmd (t1) (setq first-arg t1))
                      (defun second-cmd (t2) (setq second-arg t2))
                      (register-command 'first-cmd '("sOne: "))
                      (register-command 'second-cmd '("sTwo: ")))"#,
            &env,
            &ctx,
        )
        .expect("setup");

        // Start the first command, then close its prompt behind its back --
        // neither Return nor Escape, so no callback fires and its pending
        // entry is orphaned.
        eval_str("(call-interactively 'first-cmd)", &env, &ctx).expect("first prompt");
        assert_eq!(current_buffer(&ctx), "*Minibuffer*");
        eval_str("(close-buffer \"*Minibuffer*\")", &env, &ctx).expect("closing behind its back");

        // The second command must collect its own argument, not inherit the
        // abandoned one.
        eval_str("(call-interactively 'second-cmd)", &env, &ctx).expect("second prompt");
        type_and_confirm(&ctx, &env, "mine");

        assert_eq!(
            env.get_variable("second-arg").expect("second-arg bound"),
            LispExp::string("mine".into()),
            "the second command should have received its own input"
        );
        assert!(
            env.get_variable("first-arg")
                .expect("first-arg bound")
                .is_nil(),
            "the abandoned command must never run"
        );
    }

    #[test]
    fn m_x_reports_an_unknown_command_instead_of_failing() {
        let (ctx, env) = bare();
        // At the prompt, which takes only a command and stays open.
        ctx.handle_key_event(meta('x'), &env);
        type_and_confirm(&ctx, &env, "no-such-command");
        assert_eq!(ctx.get_echo_message(), "[No match]");
        assert!(ctx.minibuffer_is_open(), "M-x closed on no command");
        eval_str("(minibuffer-cancel)", &env, &ctx).expect("cancel");
        // And from Lisp, which has no prompt to keep.
        eval_str(
            r#"(execute-extended-command "no-such-command")"#,
            &env,
            &ctx,
        )
        .expect("run");
        assert!(
            ctx.get_echo_message().contains("No such command"),
            "expected a message about the unknown command, got {:?}",
            ctx.get_echo_message()
        );
    }

    #[test]
    fn m_x_completion_offers_only_matching_commands() {
        let (ctx, env) = bare();
        let matches = eval_str("(command-completions \"save-\")", &env, &ctx).expect("completion");
        let rendered = format!("{matches:?}");
        assert!(
            rendered.contains("save-buffer"),
            "save-buffer should complete from \"save-\": {rendered}"
        );
        assert!(
            !rendered.contains("next-line"),
            "completion should not offer non-matching commands: {rendered}"
        );
    }

    // ---------------- the string helpers commands.lisp ships ----------------
    //
    // Small enough to look obviously right and wrong often enough to be worth
    // pinning: both are written with `substring`, which is happy to be asked
    // for a range that is not there.

    #[test]
    fn string_prefix_and_suffix_recognise_their_own_ends() {
        let (ctx, env) = setup();
        for (src, expected) in [
            (r#"(string-prefix-p "ab" "abc")"#, true),
            (r#"(string-prefix-p "bc" "abc")"#, false),
            (r#"(string-prefix-p "" "abc")"#, true),
            (r#"(string-prefix-p "abc" "abc")"#, true),
            (r#"(string-suffix-p "bc" "abc")"#, true),
            (r#"(string-suffix-p "ab" "abc")"#, false),
            (r#"(string-suffix-p "" "abc")"#, true),
            (r#"(string-suffix-p "abc" "abc")"#, true),
        ] {
            let got = eval_str(src, &env, &ctx).unwrap_or_else(|e| panic!("{src}: {e:?}"));
            let want = if expected {
                LispExp::t()
            } else {
                LispExp::nil()
            };
            assert_eq!(got, want, "{src}");
        }
    }

    /// A needle longer than the haystack is a no, not a range error. This is
    /// what the length test in each of them is for: without it the `substring`
    /// is asked for a negative start, or for more characters than there are.
    #[test]
    fn a_prefix_or_suffix_longer_than_the_string_is_simply_absent() {
        let (ctx, env) = setup();
        for src in [
            r#"(string-prefix-p "abcd" "abc")"#,
            r#"(string-suffix-p "abcd" "abc")"#,
            r#"(string-prefix-p "/" "")"#,
            r#"(string-suffix-p "/" "")"#,
        ] {
            assert_eq!(
                eval_str(src, &env, &ctx).unwrap_or_else(|e| panic!("{src}: {e:?}")),
                LispExp::nil(),
                "{src}"
            );
        }
    }

    /// The manual's own example, `(string-suffix-p ".rs" (buffer-file-name))`,
    /// is nil in a buffer visiting no file. The primitives of the same names
    /// in risp signal an error there, which is why these are not left to them.
    #[test]
    fn a_nil_string_begins_and_ends_with_nothing() {
        let (ctx, env) = setup();
        for src in [
            r#"(string-prefix-p "/" nil)"#,
            r#"(string-suffix-p ".rs" nil)"#,
        ] {
            assert_eq!(
                eval_str(src, &env, &ctx).unwrap_or_else(|e| panic!("{src}: {e:?}")),
                LispExp::nil(),
                "{src}"
            );
        }
    }

    // ---------------- kill-buffer, and the bindings that went ----------------

    #[test]
    fn kill_buffer_is_reachable_by_name() {
        let (ctx, env) = setup();
        eval_str(r#"(buffer-create "doomed")"#, &env, &ctx).expect("a buffer");
        assert!(ctx.has_buffer("doomed"));

        eval_str(r#"(kill-buffer "doomed")"#, &env, &ctx).expect("kill");

        assert!(!ctx.has_buffer("doomed"));
    }

    /// Reachable from `M-x`, which `close-buffer` never was -- it is a plain
    /// function, so the registry did not know about it.
    #[test]
    fn kill_buffer_is_a_command_and_close_buffer_is_not() {
        let (ctx, env) = setup();

        assert_eq!(
            eval_str("(commandp 'kill-buffer)", &env, &ctx).expect("commandp"),
            LispExp::t()
        );
        assert_eq!(
            eval_str("(commandp 'close-buffer)", &env, &ctx).expect("commandp"),
            LispExp::nil(),
            "one command, under the name an Emacs user would look for"
        );
    }

    /// It prompts for a buffer name, with completion over the live ones.
    #[test]
    fn m_x_kill_buffer_prompts_for_which_one() {
        let (ctx, env) = setup();
        eval_str(r#"(buffer-create "doomed")"#, &env, &ctx).expect("a buffer");

        eval_str("(execute-extended-command \"kill-buffer\")", &env, &ctx).expect("M-x");
        for c in "doomed".chars() {
            eval_str(&format!(r#"(self-insert "{c}")"#), &env, &ctx).expect("type");
        }
        eval_str("(minibuffer-confirm)", &env, &ctx).expect("confirm");

        assert!(!ctx.has_buffer("doomed"));
    }

    /// Answering the prompt with nothing kills the buffer you are in, which is
    /// what the key is reached for nine times in ten.
    #[test]
    fn an_empty_answer_kills_the_current_buffer() {
        let (ctx, env) = setup();
        eval_str(
            r#"(buffer-create "here")(switch-to-buffer "here")"#,
            &env,
            &ctx,
        )
        .expect("a buffer to be in");

        eval_str("(execute-extended-command \"kill-buffer\")", &env, &ctx).expect("M-x");
        eval_str("(minibuffer-confirm)", &env, &ctx).expect("confirm");

        assert!(!ctx.has_buffer("here"));
    }

    #[test]
    fn c_x_k_kills_a_buffer() {
        let (ctx, env) = setup();
        eval_str(
            include_str!("../../lisp/base/common-keymaps.lisp"),
            &env,
            &ctx,
        )
        .expect("common-keymaps.lisp must load");
        eval_str(
            r#"(buffer-create "here")(switch-to-buffer "here")"#,
            &env,
            &ctx,
        )
        .expect("a buffer to be in");

        ctx.handle_key_event(key_with('x', true), &env);
        ctx.handle_key_event(key('k'), &env);
        eval_str("(minibuffer-confirm)", &env, &ctx).expect("take the default");

        assert!(!ctx.has_buffer("here"));
    }

    /// `C-q` is `quoted-insert` in Emacs and `C-s` is `isearch-forward`, so
    /// the keymap Rust fills binds neither: a binding there is one no
    /// configuration could take back.
    #[test]
    fn the_keys_emacs_gives_other_commands_no_longer_quit_or_save() {
        let (ctx, _env) = bare();
        for c in ['q', 's'] {
            assert!(
                ctx.modes(|modes| modes.global_keymap().get(&[key_with(c, true)]).is_none()),
                "C-{c} should not be bound by default"
            );
        }
    }

    fn key_with(c: char, ctrl: bool) -> KeyEvent {
        KeyEvent {
            code: KeyCode::Char(c),
            modifiers: KeyModifiers {
                ctrl,
                ..Default::default()
            },
        }
    }
}
