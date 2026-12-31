//! The prompt `minibuffer-read` opens, confirmed, cancelled and completed in,
//! and `M-:` and the other evaluation commands from `risp.lisp`.
//!
//! Design: `doc/architettura-editor.typ, <minibuffer>`.
#[cfg(test)]
mod tests {
    use crate::buffer::gap_buffer::GapBuffer;
    use crate::editor::{EditorState, create_global_env};
    use crate::input::{KeyCode, KeyEvent, KeyModifiers};
    use risp::{Env, EvalError, LispExp, Parser, eval};
    use std::sync::Arc;

    fn eval_str(
        source: &str,
        env: &Arc<Env<EditorState<GapBuffer>>>,
        ctx: &EditorState<GapBuffer>,
    ) -> Result<LispExp<EditorState<GapBuffer>>, EvalError<EditorState<GapBuffer>>> {
        let wrapped = format!("(progn {})", source);
        let mut parser = Parser::new(&wrapped);
        let ast = parser.next().expect("failed to parse test script");
        eval(&ast, env.clone(), ctx)
    }

    /// Load the bindings with their real dependencies and the optional
    /// floating prompt from the source tree, with a frame as in the UI.
    fn setup() -> (EditorState<GapBuffer>, Arc<Env<EditorState<GapBuffer>>>) {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("create_global_env failed");
        env.set_variable("frame-width".into(), LispExp::number(80.0));
        env.set_variable("frame-height".into(), LispExp::number(24.0));
        let base = concat!(env!("CARGO_MANIFEST_DIR"), "/lisp/base");
        env.set_variable(
            "lisp-path".into(),
            LispExp::proper_list(vec![LispExp::string(base.into())]),
        );
        eval_str(
            "(require 'common-keymaps) (require 'minibuffer)",
            &env,
            &ctx,
        )
        .unwrap();
        assert!(
            eval_str("(featurep 'risp)", &env, &ctx)
                .unwrap()
                .is_truthy()
        );
        (ctx, env)
    }

    /// How many minibuffer windows the frame has.
    fn prompt_windows(ctx: &EditorState<GapBuffer>) -> usize {
        ctx.windows(|windows| {
            windows
                .root()
                .window_ids()
                .into_iter()
                .filter(|id| windows.is_prompt(*id))
                .count()
        })
    }

    #[test]
    fn the_prompt_is_a_split_at_the_bottom_and_goes_when_answered() {
        let (ctx, env) = setup();
        let before = ctx.get_focused_window_id();
        eval_str(r#"(minibuffer-read "Test:" nil nil nil)"#, &env, &ctx).unwrap();
        assert_eq!(prompt_windows(&ctx), 1);
        assert_eq!(ctx.windows(|windows| windows.floating().len()), 0);
        // Not counted, as Emacs does not count the minibuffer.
        assert_eq!(
            eval_str("(count-windows)", &env, &ctx).unwrap(),
            LispExp::number(1.0)
        );

        eval_str("(minibuffer-confirm)", &env, &ctx).unwrap();
        assert_eq!(prompt_windows(&ctx), 0, "the split closes with the prompt");
        assert_eq!(ctx.get_focused_window_id(), before, "and focus is back");
        assert_eq!(ctx.get_current_buffer_name(), "*scratch*");
    }

    #[test]
    fn the_minibuffer_window_cannot_be_deleted_split_or_left_alone() {
        let (ctx, env) = setup();
        eval_str(r#"(minibuffer-read "Test:" nil nil nil)"#, &env, &ctx).unwrap();
        // Focus is in the prompt.
        assert!(eval_str("(delete-window)", &env, &ctx).is_err());
        assert_eq!(
            eval_str("(split-window-below)", &env, &ctx).unwrap(),
            LispExp::nil()
        );
        assert_eq!(
            eval_str("(delete-other-windows)", &env, &ctx).unwrap(),
            LispExp::nil()
        );
        assert_eq!(prompt_windows(&ctx), 1);
        // From the window above: the last ordinary window stays, and C-x 1
        // keeps the minibuffer.
        eval_str("(other-window 1)", &env, &ctx).unwrap();
        assert!(eval_str("(delete-window)", &env, &ctx).is_err());
        eval_str("(split-window-below)", &env, &ctx).unwrap();
        eval_str("(delete-other-windows)", &env, &ctx).unwrap();
        assert_eq!(prompt_windows(&ctx), 1);
        assert_eq!(
            eval_str("(count-windows)", &env, &ctx).unwrap(),
            LispExp::number(1.0)
        );
        eval_str("(minibuffer-cancel)", &env, &ctx).unwrap();
        assert_eq!(prompt_windows(&ctx), 0);
    }

    #[test]
    fn the_floating_prompt_of_minibuffer_lisp_answers_as_the_split_does() {
        let (ctx, env) = setup();
        eval_str(
            r#"
            (toggle-floating-minibuffer)
            (setq *test-result* nil)
            (minibuffer-read "Float:" (lambda (input) (setq *test-result* input)) nil nil)
            "#,
            &env,
            &ctx,
        )
        .unwrap();
        assert_eq!(prompt_windows(&ctx), 0);
        assert_eq!(ctx.windows(|windows| windows.floating().len()), 1);
        assert_eq!(ctx.get_current_buffer_name(), "*Minibuffer*");
        // A second is refused, as the editor's own refuses one.
        assert!(eval_str(r#"(minibuffer-read "Two" nil nil nil)"#, &env, &ctx).is_err());

        eval_str(r#"(self-insert "o") (self-insert "k")"#, &env, &ctx).unwrap();
        eval_str("(minibuffer-confirm)", &env, &ctx).unwrap();
        assert_eq!(
            eval_str("*test-result*", &env, &ctx).unwrap(),
            LispExp::string("ok".into())
        );
        assert_eq!(ctx.windows(|windows| windows.floating().len()), 0);
        assert_eq!(ctx.get_current_buffer_name(), "*scratch*");
        // Remembered in the history under its question, as the split's are.
        assert_eq!(
            eval_str(r#"(car (minibuffer-history "Float:"))"#, &env, &ctx).unwrap(),
            LispExp::string("ok".into())
        );

        eval_str("(toggle-floating-minibuffer)", &env, &ctx).unwrap();
        assert_eq!(
            eval_str("*minibuffer-read-function*", &env, &ctx).unwrap(),
            LispExp::symbol("default-minibuffer-prompt".into())
        );
    }

    #[test]
    fn confirm_flow_captures_input_and_restores_the_previous_buffer() {
        let (ctx, env) = setup();

        eval_str(
            r#"
            (setq *test-result* nil)
            (minibuffer-read "Test"
                (lambda (input) (setq *test-result* input))
                nil nil)
            "#,
            &env,
            &ctx,
        )
        .unwrap();
        assert_eq!(ctx.get_current_buffer_name(), "*Minibuffer*");

        eval_str(r#"(self-insert "h") (self-insert "i")"#, &env, &ctx).unwrap();
        eval_str("(minibuffer-confirm)", &env, &ctx).unwrap();

        assert_eq!(
            eval_str("*test-result*", &env, &ctx).unwrap(),
            LispExp::string("hi".into())
        );
        assert_eq!(ctx.get_current_buffer_name(), "*scratch*");
        assert!(!ctx.has_buffer("*Minibuffer*"));
    }

    #[test]
    fn a_second_prompt_is_refused_while_one_is_open() {
        let (ctx, env) = setup();

        eval_str(
            r#"
            (setq *first* nil)
            (setq *second* nil)
            (minibuffer-read "One" (lambda (input) (setq *first* input)) nil nil)
            (self-insert "a")
            "#,
            &env,
            &ctx,
        )
        .unwrap();
        // Refused, and the first prompt keeps its text, its callback and
        // its window.
        assert!(
            eval_str(
                r#"(minibuffer-read "Two" (lambda (input) (setq *second* t)) nil nil)"#,
                &env,
                &ctx,
            )
            .is_err()
        );
        assert_eq!(prompt_windows(&ctx), 1);
        eval_str("(minibuffer-confirm)", &env, &ctx).unwrap();

        assert_eq!(
            eval_str("*first*", &env, &ctx).unwrap(),
            LispExp::string("a".into())
        );
        assert_eq!(eval_str("*second*", &env, &ctx).unwrap(), LispExp::nil());
        assert!(ctx.windows(|windows| windows.floating().is_empty()));
        assert_eq!(ctx.get_current_buffer_name(), "*scratch*");
    }

    #[test]
    fn cancel_flow_calls_on_cancel_without_touching_on_confirm() {
        let (ctx, env) = setup();

        eval_str(
            r#"
            (setq *confirmed* nil)
            (setq *cancelled* nil)
            (minibuffer-read "Test"
                (lambda (input) (setq *confirmed* t))
                nil
                (lambda () (setq *cancelled* t)))
            "#,
            &env,
            &ctx,
        )
        .unwrap();
        eval_str("(minibuffer-cancel)", &env, &ctx).unwrap();

        assert_eq!(eval_str("*cancelled*", &env, &ctx).unwrap(), LispExp::t());
        assert_eq!(eval_str("*confirmed*", &env, &ctx).unwrap(), LispExp::nil());
        assert_eq!(ctx.get_current_buffer_name(), "*scratch*");
    }

    #[test]
    fn tab_cycles_through_completion_candidates_and_wraps_around() {
        let (ctx, env) = setup();

        eval_str(
            r#"(minibuffer-read "Test" nil (lambda (input) (list "alpha" "beta" "gamma")) nil)"#,
            &env,
            &ctx,
        )
        .unwrap();

        for expected in ["alpha", "beta", "gamma", "alpha"] {
            eval_str("(minibuffer-complete)", &env, &ctx).unwrap();
            assert_eq!(
                eval_str("(buffer-string)", &env, &ctx).unwrap(),
                LispExp::string(expected.into())
            );
        }
    }

    #[test]
    fn tab_completes_unicode_names_for_char_from_name() {
        let (ctx, env) = setup();
        for name in ["commands", "characters"] {
            eval_str(&crate::tests::shipped::module_source(name), &env, &ctx).unwrap();
        }
        let result = eval_str(
            r#"(setq *chosen-code* nil)
               (minibuffer-read "Character"
                   (lambda (name) (setq *chosen-code* (char-from-name name)))
                   (char-from-name) nil)
               (insert "snowm")
               (minibuffer-complete)
               (minibuffer-confirm)
               *chosen-code*"#,
            &env,
            &ctx,
        )
        .unwrap();
        assert_eq!(result, LispExp::number(9731.0));
    }

    #[test]
    fn typing_after_a_completion_starts_a_fresh_completion_request() {
        let (ctx, env) = setup();

        eval_str(
            r#"(minibuffer-read "Test" nil (lambda (input) (list "alpha" "beta")) nil)"#,
            &env,
            &ctx,
        )
        .unwrap();

        eval_str("(minibuffer-complete)", &env, &ctx).unwrap(); // -> "alpha"
        // Typing invalidates the mid-cycle state (buffer no longer equals
        // the last-shown candidate), so the next Tab must ask for fresh
        // candidates from scratch rather than advancing the old cycle.
        eval_str(r#"(self-insert "!")"#, &env, &ctx).unwrap(); // -> "alpha!"
        eval_str("(minibuffer-complete)", &env, &ctx).unwrap();
        assert_eq!(
            eval_str("(buffer-string)", &env, &ctx).unwrap(),
            LispExp::string("alpha".into())
        );
    }

    #[test]
    fn closing_does_not_leak_completion_state_into_the_next_prompt() {
        let (ctx, env) = setup();

        eval_str(
            r#"(minibuffer-read "First" nil (lambda (input) (list "x" "y")) nil)"#,
            &env,
            &ctx,
        )
        .unwrap();
        eval_str("(minibuffer-complete)", &env, &ctx).unwrap();
        eval_str("(minibuffer-cancel)", &env, &ctx).unwrap();

        // Reopen with no on-change callback this time; Tab must be a
        // harmless no-op rather than acting on the previous prompt's
        // stale candidate list.
        eval_str(r#"(minibuffer-read "Second" nil nil nil)"#, &env, &ctx).unwrap();
        eval_str("(minibuffer-complete)", &env, &ctx).unwrap();
        assert_eq!(
            eval_str("(buffer-string)", &env, &ctx).unwrap(),
            LispExp::string("".into())
        );
    }

    #[test]
    fn meta_colon_opens_an_eval_minibuffer_that_evaluates_its_input() {
        let (ctx, env) = setup();

        eval_str("(setq probe nil)", &env, &ctx).unwrap();

        // Drive the actual M-: key binding rather than calling
        // `eval-expression-prompt` directly, so the test also proves the
        // global keymap entry is wired up.
        ctx.handle_key_event(
            KeyEvent {
                code: KeyCode::Char(':'),
                modifiers: KeyModifiers {
                    alt: true,
                    ..Default::default()
                },
            },
            &env,
        );
        assert_eq!(ctx.get_current_buffer_name(), "*Minibuffer*");

        for c in "(setq probe 42)".chars() {
            eval_str(&format!(r#"(self-insert "{c}")"#), &env, &ctx).unwrap();
        }
        eval_str("(minibuffer-confirm)", &env, &ctx).unwrap();

        assert_eq!(ctx.get_current_buffer_name(), "*scratch*");
        assert!(!ctx.has_buffer("*Minibuffer*"));
        assert_eq!(
            eval_str("probe", &env, &ctx).unwrap(),
            LispExp::number(42.0)
        );
        // The result is shown in the echo area, not just logged where it's
        // easy to miss -- see the debug-system work this test accompanies.
        assert_eq!(ctx.get_echo_message(), "(setq probe 42) => 42");
    }

    /// Type SOURCE at M-: and press Return.
    fn evaluate_at_meta_colon(
        source: &str,
        env: &Arc<Env<EditorState<GapBuffer>>>,
        ctx: &EditorState<GapBuffer>,
    ) {
        eval_str("(eval-expression-prompt)", env, ctx).unwrap();
        for c in source.chars() {
            eval_str(&format!(r#"(self-insert "{c}")"#), env, ctx).unwrap();
        }
        eval_str("(minibuffer-confirm)", env, ctx).unwrap();
    }

    #[test]
    fn what_meta_colon_defines_outlives_the_expression() {
        // At the top level, not inside `eval-expression-confirm`, where a
        // defun would be that function's own and go when it returned.
        let (ctx, env) = setup();
        eval_str("(defun probe-old () 1)", &env, &ctx).unwrap();
        evaluate_at_meta_colon("(defun probe-new () 7)", &env, &ctx);
        evaluate_at_meta_colon("(defvar probe-var 5)", &env, &ctx);
        evaluate_at_meta_colon("(setq probe-fresh 6)", &env, &ctx);
        evaluate_at_meta_colon("(defun probe-old () 2)", &env, &ctx);
        assert_eq!(
            eval_str("(probe-new)", &env, &ctx).unwrap(),
            LispExp::number(7.0)
        );
        assert_eq!(
            eval_str("probe-var", &env, &ctx).unwrap(),
            LispExp::number(5.0)
        );
        assert_eq!(
            eval_str("probe-fresh", &env, &ctx).unwrap(),
            LispExp::number(6.0)
        );
        assert_eq!(
            eval_str("(probe-old)", &env, &ctx).unwrap(),
            LispExp::number(2.0)
        );
    }

    #[test]
    fn a_command_defined_at_meta_colon_runs_from_m_x() {
        // Defined as well as registered, so that M-x runs it rather than
        // failing with UndefinedFunction.
        let (ctx, env) = setup();
        eval_str("(setq probe-ran nil)", &env, &ctx).unwrap();
        evaluate_at_meta_colon(
            "(defcommand probe-cmd () nil (setq probe-ran t))",
            &env,
            &ctx,
        );
        eval_str(r#"(execute-extended-command "probe-cmd")"#, &env, &ctx).unwrap();
        assert!(eval_str("probe-ran", &env, &ctx).unwrap().is_truthy());
    }

    #[test]
    fn the_command_m_colon_runs_is_one_m_x_reaches_too() {
        let (ctx, env) = setup();
        assert!(
            eval_str("(commandp 'eval-expression-prompt)", &env, &ctx)
                .unwrap()
                .is_truthy()
        );
        eval_str(
            r#"(execute-extended-command "eval-expression-prompt")"#,
            &env,
            &ctx,
        )
        .unwrap();
        assert_eq!(ctx.get_current_buffer_name(), "*Minibuffer*");
    }

    #[test]
    fn eval_expression_by_name_uses_the_meta_colon_prompt() {
        let (ctx, env) = setup();
        eval_str(
            r#"(execute-extended-command "eval-expression")"#,
            &env,
            &ctx,
        )
        .unwrap();
        assert_eq!(ctx.get_current_buffer_name(), "*Minibuffer*");
        eval_str(r#"(insert "(+ 2 3)") (minibuffer-confirm)"#, &env, &ctx).unwrap();
        assert_eq!(ctx.get_echo_message(), "(+ 2 3) => 5");
    }

    #[test]
    fn control_x_control_e_evaluates_only_the_last_expression_in_place() {
        let (ctx, env) = setup();
        eval_str(
            r#"(setq probe nil)
               (insert "é (setq probe t) (+ 2 (* 4 10))  ")
               (setq here (point))
               (insert "(setq probe t)")
               (goto-char here)
               (setq before (buffer-string))
               (call-interactively (car (nth 1 (key-binding "C-x C-e"))))"#,
            &env,
            &ctx,
        )
        .unwrap();
        assert_eq!(ctx.get_echo_message(), "42");
        assert!(
            eval_str(
                "(and (null probe) (= here (point)) (string= before (buffer-string)))",
                &env,
                &ctx
            )
            .unwrap()
            .is_truthy()
        );
    }

    #[test]
    fn eval_last_sexp_keeps_quotes_comments_and_lisp_names_in_scratch() {
        let (ctx, env) = setup();
        eval_str(
            r#"(setq probe nil)
               (insert "' ; quoted\n(setq probe t) ; ignored ()\n")
               (eval-last-sexp)"#,
            &env,
            &ctx,
        )
        .unwrap();
        assert!(eval_str("probe", &env, &ctx).unwrap().is_nil());
        assert_eq!(ctx.get_echo_message(), "(setq probe t)");
        eval_str(
            r#"(insert "(defun probe-value () 7)") (eval-last-sexp)"#,
            &env,
            &ctx,
        )
        .unwrap();
        assert_eq!(
            eval_str("(probe-value)", &env, &ctx).unwrap(),
            LispExp::number(7.0)
        );
        eval_str(
            r#"(setq my-value -1.5) (insert " (list my-value") (eval-last-sexp)"#,
            &env,
            &ctx,
        )
        .unwrap();
        assert_eq!(ctx.get_echo_message(), "-1.5");
    }

    #[test]
    fn eval_last_sexp_inserts_only_on_success_with_a_prefix() {
        let (ctx, env) = setup();
        eval_str(
            r#"(insert "(+ 1 2)") (execute-extended-command "eval-last-sexp" '(4))"#,
            &env,
            &ctx,
        )
        .unwrap();
        assert_eq!(
            eval_str("(buffer-string)", &env, &ctx).unwrap(),
            LispExp::string("(+ 1 2)3".into())
        );
        eval_str(r#"(insert "(1 2)") (eval-last-sexp t)"#, &env, &ctx).unwrap();
        assert!(ctx.get_echo_message().starts_with("!! "));
        assert_eq!(
            eval_str("(buffer-string)", &env, &ctx).unwrap(),
            LispExp::string("(+ 1 2)3(1 2)".into())
        );
    }

    #[test]
    fn eval_last_sexp_does_not_run_an_earlier_form_from_a_string_or_comment() {
        let (ctx, env) = setup();
        eval_str("(eval-last-sexp)", &env, &ctx).unwrap();
        assert_eq!(ctx.get_echo_message(), "No expression before point");
        for tail in [r#"\"unfinished"#, "; comment", "("] {
            eval_str(&format!(r#"(clear-buffer) (setq probe nil) (insert "(setq probe t) {tail}") (eval-last-sexp)"#), &env, &ctx).unwrap();
            assert!(eval_str("probe", &env, &ctx).unwrap().is_nil());
            assert_eq!(ctx.get_echo_message(), "No expression before point");
        }
    }

    #[test]
    fn eval_region_reads_only_the_selection_and_keeps_definitions() {
        let (ctx, env) = setup();
        eval_str(
            r#"(insert "é (defun probe () 40)\n(+ (probe) 2) ; end\n")
               (setq end (point))
               (insert "(probe)")
               (set-mark end)
               (goto-char 2)
               (setq before (buffer-string))
               (execute-extended-command "eval-region")"#,
            &env,
            &ctx,
        )
        .unwrap();
        assert_eq!(ctx.get_echo_message(), "=> 42");
        assert_eq!(
            eval_str("(probe)", &env, &ctx).unwrap(),
            LispExp::number(40.0)
        );
        assert!(
            eval_str("(string= before (buffer-string))", &env, &ctx)
                .unwrap()
                .is_truthy()
        );
        assert_eq!(
            eval_str("(point)", &env, &ctx).unwrap(),
            LispExp::number(2.0)
        );
    }

    #[test]
    fn eval_region_stops_at_runtime_and_reader_errors() {
        for bad in ["(1 2 3)", "("] {
            let (ctx, env) = setup();
            eval_str(
                &format!(
                    r#"(insert "(setq probe 1) {bad} (setq probe 2)") (set-mark 0) (eval-region)"#
                ),
                &env,
                &ctx,
            )
            .unwrap();
            assert!(ctx.get_echo_message().starts_with("!! "));
            assert_eq!(eval_str("probe", &env, &ctx).unwrap(), LispExp::number(1.0));
            assert!(eval_str("(backtrace)", &env, &ctx).unwrap().is_nil());
        }
    }

    #[test]
    fn eval_region_ignores_an_inactive_mark() {
        let (ctx, env) = setup();
        eval_str(
            r#"(setq probe nil) (insert "(setq probe t)") (set-mark 0)
               (deactivate-mark) (eval-region)"#,
            &env,
            &ctx,
        )
        .unwrap();
        assert_eq!(ctx.get_echo_message(), "No active region");
        assert!(eval_str("probe", &env, &ctx).unwrap().is_nil());
    }

    #[test]
    fn eval_expression_of_an_invalid_form_does_not_abort_the_confirm_flow() {
        // An expression that does not evaluate, as `(1 2 3)`, whose head is
        // no function, is reported with what was typed: the failure is caught
        // by `eval-string-top-level`, and does not end `minibuffer-confirm`.
        let (ctx, env) = setup();

        eval_str("(eval-expression-prompt)", &env, &ctx).unwrap();
        for c in "(1 2 3)".chars() {
            eval_str(&format!(r#"(self-insert "{c}")"#), &env, &ctx).unwrap();
        }

        // Must not error.
        eval_str("(minibuffer-confirm)", &env, &ctx).unwrap();

        // The minibuffer still closes and hands focus back cleanly, exactly
        // as it does for a valid expression, and the echo area explains
        // what happened instead of staying silent.
        assert_eq!(ctx.get_current_buffer_name(), "*scratch*");
        assert!(!ctx.has_buffer("*Minibuffer*"));
        assert_eq!(ctx.get_echo_message(), "(1 2 3) !! UnvalidFunctionCall");
    }
}
