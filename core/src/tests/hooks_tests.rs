//! Hooks that belong to every mode rather than to one, for what is not about
//! a kind of buffer, as the completion strip redrawing after a command: a
//! hook added to each mode would miss a mode made afterwards. And a function
//! that fails in a command hook, which is taken off it.
//!
//! Design: `doc/architettura-editor.typ, <modi>`.
#[cfg(test)]
mod tests {
    use crate::buffer::gap_buffer::GapBuffer;
    use crate::editor::{EditorState, create_global_env};
    use crate::input::{KeyCode, KeyEvent, KeyModifiers};
    use risp::{Env, EvalError, LispExp, Parser, eval};
    use std::sync::Arc;

    type Ctx = EditorState<GapBuffer>;

    fn eval_str(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> Result<LispExp<Ctx>, EvalError<Ctx>> {
        let ast = Parser::new(&format!("(progn {src})"))
            .next()
            .expect("test source must parse");
        eval(&ast, env.clone(), ctx)
    }

    fn run(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> LispExp<Ctx> {
        eval_str(src, env, ctx).unwrap_or_else(|why| panic!("evaluating {src}: {why:?}"))
    }

    fn editor() -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        env.set_variable("frame-width".into(), LispExp::number(80.0));
        env.set_variable("frame-height".into(), LispExp::number(24.0));
        (ctx, env)
    }

    fn press(ctx: &Ctx, env: &Arc<Env<Ctx>>, c: char) {
        ctx.handle_key_event(
            KeyEvent {
                code: KeyCode::Char(c),
                modifiers: KeyModifiers::default(),
            },
            env,
        );
    }

    #[test]
    fn a_hook_registered_with_nil_runs_in_the_current_mode() {
        let (ctx, env) = editor();
        run(
            r#"(setq *ran* 0)
               (defun count-it () (setq *ran* (+ *ran* 1)))
               (add-hook nil "post-command-hook" 'count-it)"#,
            &env,
            &ctx,
        );
        press(&ctx, &env, 'a');
        assert_eq!(run("*ran*", &env, &ctx), LispExp::number(1.0));
    }

    #[test]
    fn a_global_hook_runs_in_a_mode_defined_after_it_was_registered() {
        // The reason this exists at all. A hook registered in each mode
        // separately is correct until the next mode is defined, and then it is
        // quietly missing from that one.
        let (ctx, env) = editor();
        run(
            r#"(setq *ran* 0)
               (defun count-it () (setq *ran* (+ *ran* 1)))
               (add-hook nil "post-command-hook" 'count-it)
               (make-mode 'later-mode)
               (buffer-create "later" 'later-mode)
               (switch-to-buffer "later")"#,
            &env,
            &ctx,
        );
        press(&ctx, &env, 'a');
        assert_eq!(run("*ran*", &env, &ctx), LispExp::number(1.0));
    }

    #[test]
    fn a_modes_own_hook_runs_before_the_global_one() {
        // The specific statement about this buffer acts first; anything
        // general then reacts to the result.
        let (ctx, env) = editor();
        run(
            r#"(setq *order* nil)
               (defun mine () (setq *order* (append *order* (list "mode"))))
               (defun everyones () (setq *order* (append *order* (list "global"))))
               (add-hook 'fundamental-mode "post-command-hook" 'mine)
               (add-hook nil "post-command-hook" 'everyones)"#,
            &env,
            &ctx,
        );
        press(&ctx, &env, 'a');
        let order: Vec<String> = run("*order*", &env, &ctx)
            .iter()
            .map(|item| match item {
                LispExp::String(s) => s.to_string(),
                other => panic!("expected a string, got {other:?}"),
            })
            .collect();
        assert_eq!(order, vec!["mode", "global"]);
    }

    #[test]
    fn a_mode_hook_still_only_runs_in_its_own_mode() {
        let (ctx, env) = editor();
        run(
            r#"(setq *ran* 0)
               (defun count-it () (setq *ran* (+ *ran* 1)))
               (make-mode 'other-mode)
               (add-hook 'other-mode "post-command-hook" 'count-it)"#,
            &env,
            &ctx,
        );
        press(&ctx, &env, 'a');
        assert_eq!(run("*ran*", &env, &ctx), LispExp::number(0.0));
    }

    #[test]
    fn add_hook_for_an_unknown_mode_still_answers_nil() {
        // nil means "everywhere", so it must not be mistaken for the name of a
        // mode -- and a genuinely unknown mode must still be reported.
        let (ctx, env) = editor();
        assert!(
            run(
                r#"(add-hook 'no-such-mode "post-command-hook" 'ignore)"#,
                &env,
                &ctx
            )
            .is_nil()
        );
    }
    #[test]
    fn lifecycle_hooks_run_in_hidden_buffer_context_once_and_in_order() {
        let (ctx, env) = editor();
        run(
            r#"(make-mode 'code-mode)
               (setq events nil)
               (defun created ()
                 (buffer-put 'created-in (current-buffer))
                 (setq events (append events '(created))))
               (defun local-mode () (setq events (append events '(local))))
               (defun any-mode () (setq events (append events '(global))))
               (defun ready () (setq events (append events '(ready))))
               (add-hook nil "buffer-created-hook" 'created)
               (add-hook 'code-mode "major-mode-hook" 'local-mode)
               (add-hook nil "major-mode-hook" 'any-mode)
               (add-hook nil "after-change-major-mode-hook" 'ready)
               (buffer-create "hidden" 'code-mode)
               (buffer-create "hidden" 'fundamental-mode)"#,
            &env,
            &ctx,
        );
        assert_eq!(
            run("events", &env, &ctx),
            run("'(created local global ready)", &env, &ctx)
        );
        assert_eq!(
            run("(buffer-get 'created-in \"hidden\")", &env, &ctx),
            LispExp::string("hidden".into())
        );
        assert_eq!(ctx.get_current_buffer_name(), "*scratch*");
        assert_eq!(ctx.focused_window_buffer().as_deref(), Some("*scratch*"));
        run(
            r#"(switch-to-buffer "hidden") (switch-to-buffer "*scratch*")"#,
            &env,
            &ctx,
        );
        assert_eq!(run("(length events)", &env, &ctx), LispExp::number(4.0));
        run(
            r#"(with-current-buffer "hidden" (lambda ()
                 (set-major-mode 'fundamental-mode)
                 (set-major-mode 'fundamental-mode)))"#,
            &env,
            &ctx,
        );
        assert_eq!(
            run("events", &env, &ctx),
            run("'(created local global ready global ready)", &env, &ctx)
        );
        assert_eq!(ctx.get_current_buffer_name(), "*scratch*");
    }

    #[test]
    fn hook_registration_is_idempotent_and_removal_is_scoped() {
        let (ctx, env) = editor();
        run(
            r#"(setq ran 0)
               (defun count-hook () (setq ran (+ ran 1)))
               (add-hook nil "buffer-created-hook" 'count-hook)
               (add-hook nil "buffer-created-hook" 'count-hook)
               (add-hook 'fundamental-mode "buffer-created-hook" 'count-hook)
               (add-hook 'fundamental-mode "buffer-created-hook" 'count-hook)
               (buffer-create "first")"#,
            &env,
            &ctx,
        );
        assert_eq!(run("ran", &env, &ctx), LispExp::number(2.0));
        run(
            r#"(remove-hook 'fundamental-mode "buffer-created-hook" 'count-hook)
               (buffer-create "second")"#,
            &env,
            &ctx,
        );
        assert_eq!(run("ran", &env, &ctx), LispExp::number(3.0));
        run(
            r#"(remove-hook nil "buffer-created-hook" 'count-hook)
               (buffer-create "third")"#,
            &env,
            &ctx,
        );
        assert_eq!(run("ran", &env, &ctx), LispExp::number(3.0));
        assert!(
            run(
                r#"(remove-hook 'absent "buffer-created-hook" 'count-hook)"#,
                &env,
                &ctx
            )
            .is_nil()
        );
    }

    #[test]
    fn failed_creation_hook_does_not_block_later_hooks_or_strand_current_buffer() {
        let (ctx, env) = editor();
        run(
            r#"(defun broken-hook () (+ 1 "bad"))
               (defun working-hook () (buffer-put 'hook-ran t))
               (add-hook nil "buffer-created-hook" 'broken-hook)
               (add-hook nil "buffer-created-hook" 'working-hook)
               (buffer-create "hidden")"#,
            &env,
            &ctx,
        );
        assert_eq!(
            run("(buffer-get 'hook-ran \"hidden\")", &env, &ctx),
            LispExp::t()
        );
        assert_eq!(ctx.get_current_buffer_name(), "*scratch*");
        assert!(
            ctx.get_logs()
                .iter()
                .any(|line| line.contains("Hook buffer-created-hook"))
        );
    }

    #[test]
    fn file_hooks_see_text_path_and_major_mode_and_do_not_repeat_on_reopen() {
        let (ctx, env) = editor();
        let path =
            std::env::temp_dir().join(format!("rsedit-lifecycle-{}.hooktest", std::process::id()));
        std::fs::write(&path, "loaded text").unwrap();
        run(
            r#"(make-mode 'file-mode)
               (add-auto-mode "[.]hooktest$" 'file-mode)
               (setq visits 0)
               (defun file-hook ()
                 (setq visits (+ visits 1))
                 (buffer-put 'file-ready (list (major-mode) (buffer-file-name) (buffer-string))))
               (add-hook nil "find-file-hook" 'file-hook)"#,
            &env,
            &ctx,
        );
        run(
            &format!("(find-file {:?})", path.to_str().unwrap()),
            &env,
            &ctx,
        );
        assert_eq!(
            run("(car (buffer-get 'file-ready))", &env, &ctx),
            LispExp::symbol("file-mode".into())
        );
        assert_eq!(
            run("(nth 2 (buffer-get 'file-ready))", &env, &ctx),
            LispExp::string("loaded text".into())
        );
        assert_eq!(
            run("(nth 1 (buffer-get 'file-ready))", &env, &ctx),
            LispExp::string(path.to_str().unwrap().into())
        );
        run(
            &format!("(find-file {:?})", path.to_str().unwrap()),
            &env,
            &ctx,
        );
        assert_eq!(run("visits", &env, &ctx), LispExp::number(1.0));
        std::fs::remove_file(&path).unwrap();
        let new_path = path.with_extension("new.hooktest");
        run(
            &format!("(find-file {:?})", new_path.to_str().unwrap()),
            &env,
            &ctx,
        );
        assert_eq!(run("visits", &env, &ctx), LispExp::number(2.0));
        assert_eq!(
            run("(nth 2 (buffer-get 'file-ready))", &env, &ctx),
            LispExp::string("".into())
        );
    }

    #[test]
    fn write_file_runs_mode_hooks_after_rename_only_on_a_real_mode_change() {
        let (ctx, env) = editor();
        let path = std::env::temp_dir().join(format!(
            "rsedit-lifecycle-save-{}.hooktest",
            std::process::id()
        ));
        run(
            r#"(make-mode 'file-mode)
               (add-auto-mode "[.]hooktest$" 'file-mode)
               (setq mode-changes 0)
               (defun mode-hook ()
                 (setq mode-changes (+ mode-changes 1))
                 (buffer-put 'mode-name-seen (current-buffer)))
               (add-hook nil "after-change-major-mode-hook" 'mode-hook)"#,
            &env,
            &ctx,
        );
        run(
            &format!(
                "(write-file {:?}) (write-file {:?})",
                path.to_str().unwrap(),
                path.to_str().unwrap()
            ),
            &env,
            &ctx,
        );
        assert_eq!(run("mode-changes", &env, &ctx), LispExp::number(1.0));
        assert_eq!(
            run("(buffer-get 'mode-name-seen)", &env, &ctx),
            LispExp::string(path.file_name().unwrap().to_str().unwrap().into())
        );
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn closing_the_last_buffer_initializes_its_replacement() {
        let (ctx, env) = editor();
        run(
            r#"(defun scratch-hook () (buffer-put 'initialized t))
               (add-hook nil "buffer-created-hook" 'scratch-hook)
               (close-buffer "*scratch*")"#,
            &env,
            &ctx,
        );
        assert_eq!(run("(buffer-get 'initialized)", &env, &ctx), LispExp::t());
        assert_eq!(ctx.get_current_buffer_name(), "*scratch*");
    }

    /// What `add-hook` refuses, it names: a lambda where the function's name
    /// goes is reported as the function, and a symbol where the hook's name
    /// goes as the hook.
    #[test]
    fn add_hook_names_the_argument_it_refuses() {
        let (ctx, env) = editor();
        for mode in ["nil", "'fundamental-mode"] {
            let refused = eval_str(
                &format!(r#"(add-hook {mode} "post-command-hook" (lambda () nil))"#),
                &env,
                &ctx,
            );
            match refused {
                Err(EvalError::WrongArgumentType { expected, got }) => {
                    assert!(expected.contains("function"), "{mode}: {expected}");
                    assert!(matches!(got, LispExp::Lambda(_)), "{mode}: got {got:?}");
                }
                other => panic!("{mode}: a lambda should be refused, got {other:?}"),
            }
        }
        match eval_str("(add-hook nil 'post-command-hook 'ignore)", &env, &ctx) {
            Err(EvalError::WrongArgumentType { expected, got }) => {
                assert!(expected.contains("hook"), "{expected}");
                assert_eq!(got, LispExp::symbol("post-command-hook".into()));
            }
            other => panic!("a hook named by a symbol should be refused, got {other:?}"),
        }
        match eval_str(r#"(remove-hook nil "post-command-hook" "f")"#, &env, &ctx) {
            Err(EvalError::WrongArgumentType { expected, .. }) => {
                assert!(expected.contains("function"), "{expected}");
            }
            other => panic!("remove-hook should say so too, got {other:?}"),
        }
    }
    #[test]
    fn after_close_hook_is_told_the_closed_buffers_name_and_file() {
        let (ctx, env) = editor();
        let path =
            std::env::temp_dir().join(format!("rsedit-closed-{}.hooktest", std::process::id()));
        run(
            &format!(
                r#"(write-file {:?})
                   (setq expected-file (buffer-file-name))
                   (defun note-closed ()
                     (setq seen (cons (list closed-buffer-name closed-buffer-file) seen)))
                   (add-hook nil "after-close-hook" 'note-closed)
                   (setq seen nil)"#,
                path.to_str().unwrap()
            ),
            &env,
            &ctx,
        );
        let name = ctx.get_current_buffer_name();
        run(&format!("(close-buffer {name:?})"), &env, &ctx);
        assert_eq!(
            run("seen", &env, &ctx),
            run(&format!("(list (list {name:?} expected-file))"), &env, &ctx)
        );
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn closed_buffer_file_is_nil_for_a_buffer_visiting_none() {
        let (ctx, env) = editor();
        run(
            r#"(defvar seen nil)
               (defun note-closed ()
                 (setq seen (list closed-buffer-name closed-buffer-file)))
               (add-hook nil "after-close-hook" 'note-closed)
               (buffer-create "no-file")
               (close-buffer "no-file")"#,
            &env,
            &ctx,
        );
        assert_eq!(
            run("seen", &env, &ctx),
            run(r#"(list "no-file" nil)"#, &env, &ctx)
        );
    }

    #[test]
    fn closed_buffer_variables_are_nil_outside_after_close_hook() {
        let (ctx, env) = editor();
        assert_eq!(
            run("(list closed-buffer-name closed-buffer-file)", &env, &ctx),
            run("(list nil nil)", &env, &ctx)
        );
        run(
            r#"(defun note-closed () nil)
               (add-hook nil "after-close-hook" 'note-closed)
               (buffer-create "gone")
               (close-buffer "gone")"#,
            &env,
            &ctx,
        );
        assert_eq!(
            run("(list closed-buffer-name closed-buffer-file)", &env, &ctx),
            run("(list nil nil)", &env, &ctx)
        );
    }

    /// A buffer closed from inside the hook gets its own run, and the outer
    /// run still sees its own buffer afterwards.
    #[test]
    fn a_close_inside_after_close_hook_leaves_the_outer_buffers_name() {
        let (ctx, env) = editor();
        run(
            r#"(buffer-create "inner")
               (buffer-create "outer")
               (defvar seen nil)
               (defun note-closed ()
                 (if (equal closed-buffer-name "outer") (close-buffer "inner"))
                 (setq seen (cons closed-buffer-name seen)))
               (add-hook nil "after-close-hook" 'note-closed)
               (close-buffer "outer")"#,
            &env,
            &ctx,
        );
        assert_eq!(
            run("seen", &env, &ctx),
            run(r#"(list "outer" "inner")"#, &env, &ctx)
        );
    }

    // ---------------- renaming a buffer ----------------

    #[test]
    fn rename_buffer_renames_and_runs_after_rename_buffer_hook() {
        let (ctx, env) = editor();
        run(
            r#"(setq told nil)
               (defun note-rename ()
                 (setq told (list renamed-buffer-old-name (current-buffer))))
               (add-hook nil "after-rename-buffer-hook" 'note-rename)
               (buffer-create "*before*")
               (switch-to-buffer "*before*")"#,
            &env,
            &ctx,
        );

        assert_eq!(
            run(r#"(rename-buffer "*after*")"#, &env, &ctx),
            LispExp::string("*after*".to_string())
        );
        assert_eq!(ctx.get_current_buffer_name(), "*after*");
        assert!(!ctx.has_buffer("*before*"));
        assert_eq!(
            run("told", &env, &ctx),
            run(r#"(list "*before*" "*after*")"#, &env, &ctx)
        );
        // Told only while the hook runs.
        assert_eq!(run("renamed-buffer-old-name", &env, &ctx), LispExp::nil());
    }

    // ----------------------------------------------------------------
    // Before a buffer closes
    // ----------------------------------------------------------------

    #[test]
    fn before_close_hook_sees_the_buffer_current_and_whole_before_after_close_hook() {
        let (ctx, env) = editor();
        run(
            r#"(setq told nil)
               (defun probe-before ()
                 (setq told (append told (list (list 'before (current-buffer) (buffer-string))))))
               (defun probe-after ()
                 (setq told (append told (list (list 'after closed-buffer-name)))))
               (add-hook nil "before-close-hook" 'probe-before)
               (add-hook nil "after-close-hook" 'probe-after)
               (buffer-create "doomed")
               (with-current-buffer "doomed" (lambda () (insert "last words")))
               (close-buffer "doomed")"#,
            &env,
            &ctx,
        );
        assert_eq!(
            run("told", &env, &ctx),
            run(
                r#"'((before "doomed" "last words") (after "doomed"))"#,
                &env,
                &ctx
            )
        );
        assert_ne!(
            run("(current-buffer)", &env, &ctx),
            LispExp::string("doomed".to_string())
        );
    }

    #[test]
    fn a_query_function_that_answers_nil_keeps_the_buffer_open() {
        let (ctx, env) = editor();
        run(
            r#"(setq asked nil)
               (make-mode 'precious-mode)
               (defun probe-keep () (setq asked (cons (current-buffer) asked)) nil)
               (defun probe-before () (setq asked (cons 'before asked)))
               (add-hook 'precious-mode "close-buffer-query-functions" 'probe-keep)
               (add-hook nil "before-close-hook" 'probe-before)
               (buffer-create "precious" 'precious-mode)
               (buffer-create "plain")"#,
            &env,
            &ctx,
        );
        assert_eq!(
            run(r#"(close-buffer "precious")"#, &env, &ctx),
            LispExp::nil()
        );
        assert!(run(r#"(member "precious" (all-buffer-names))"#, &env, &ctx).is_truthy());
        assert_eq!(
            run("asked", &env, &ctx),
            run(r#"'("precious")"#, &env, &ctx)
        );
        // The mode's function only: another buffer closes.
        run(r#"(close-buffer "plain")"#, &env, &ctx);
        assert!(run(r#"(member "plain" (all-buffer-names))"#, &env, &ctx).is_nil());
    }

    #[test]
    fn a_query_function_that_asks_leaves_its_question_current_to_be_answered() {
        // As eshell's does while its shell runs: the keys typed next are the
        // answer, and must reach the prompt, not the buffer that was current
        // before the close; and the prompt, closing, goes back to that one,
        // not to the buffer it asked about.
        let (ctx, env) = editor();
        run(
            r#"(make-mode 'guarded-mode)
               (defun guarded-ask ()
                 (yes-or-no "Close guarded?"
                            (lambda () (kill-buffer-without-saving "guarded")))
                 nil)
               (add-hook 'guarded-mode "close-buffer-query-functions" 'guarded-ask)
               (buffer-create "guarded" 'guarded-mode)
               (buffer-create "here")
               (switch-to-buffer "here")
               (close-buffer "guarded")"#,
            &env,
            &ctx,
        );
        assert!(ctx.minibuffer_is_open());
        assert_eq!(
            ctx.get_current_buffer_name(),
            crate::feature::minibuffer::PROMPT_BUFFER
        );
        for c in "no".chars() {
            press(&ctx, &env, c);
        }
        ctx.handle_key_event(
            KeyEvent {
                code: KeyCode::Enter,
                modifiers: KeyModifiers::default(),
            },
            &env,
        );
        assert!(!ctx.minibuffer_is_open(), "answered");
        assert!(ctx.has_buffer("guarded"), "no keeps it");
        assert_eq!(ctx.get_current_buffer_name(), "here");
        assert_eq!(ctx.focused_window_buffer().as_deref(), Some("here"));
        // And yes closes it.
        run(r#"(close-buffer "guarded")"#, &env, &ctx);
        for c in "yes".chars() {
            press(&ctx, &env, c);
        }
        ctx.handle_key_event(
            KeyEvent {
                code: KeyCode::Enter,
                modifiers: KeyModifiers::default(),
            },
            &env,
        );
        assert!(!ctx.has_buffer("guarded"));
        assert_eq!(ctx.focused_window_buffer().as_deref(), Some("here"));
    }

    #[test]
    fn a_hook_that_closes_its_own_buffer_does_not_ask_for_ever() {
        let (ctx, env) = editor();
        run(
            r#"(setq asked 0)
               (defun probe-again ()
                 (setq asked (+ asked 1))
                 (close-buffer (current-buffer)))
               (add-hook nil "before-close-hook" 'probe-again)
               (buffer-create "loop")
               (close-buffer "loop")"#,
            &env,
            &ctx,
        );
        assert_eq!(run("asked", &env, &ctx), LispExp::number(1.0));
        assert!(run(r#"(member "loop" (all-buffer-names))"#, &env, &ctx).is_nil());
    }

    // ----------------------------------------------------------------
    // A prompt opening and closing
    // ----------------------------------------------------------------

    #[test]
    fn a_prompt_runs_its_mode_hooks_and_not_buffer_created_hook() {
        let (ctx, env) = editor();
        run(
            r#"(setq made nil)
               (setq moded nil)
               (defun probe-made () (setq made (cons (current-buffer) made)))
               (defun probe-moded () (setq moded (cons (current-buffer) moded)))
               (add-hook nil "buffer-created-hook" 'probe-made)
               (add-hook nil "after-change-major-mode-hook" 'probe-moded)
               (buffer-create "edited")
               (minibuffer-read "Name: " (lambda (answer) nil))
               (minibuffer-cancel)"#,
            &env,
            &ctx,
        );
        assert_eq!(run("made", &env, &ctx), run(r#"'("edited")"#, &env, &ctx));
        assert_eq!(
            run("moded", &env, &ctx),
            run(r#"'("*Minibuffer*" "edited")"#, &env, &ctx)
        );
    }

    #[test]
    fn a_prompt_runs_its_setup_hook_open_and_its_exit_hook_still_there() {
        let (ctx, env) = editor();
        run(
            r#"(setq told nil)
               (defun probe-setup ()
                 (setq told (append told (list (list 'setup (current-buffer) (buffer-string))))))
               (defun probe-exit ()
                 (setq told (append told (list (list 'exit (current-buffer))))))
               (defun probe-mode-only () (setq told (append told '(mode))))
               (add-hook nil "minibuffer-setup-hook" 'probe-setup)
               (add-hook 'minibuffer-mode "minibuffer-setup-hook" 'probe-mode-only)
               (add-hook nil "minibuffer-exit-hook" 'probe-exit)
               (minibuffer-read "Name: " (lambda (answer) nil) nil nil nil nil :initial "ann")"#,
            &env,
            &ctx,
        );
        assert_eq!(
            run("told", &env, &ctx),
            run(r#"'(mode (setup "*Minibuffer*" "ann"))"#, &env, &ctx)
        );
        run("(minibuffer-confirm)", &env, &ctx);
        run(
            r#"(minibuffer-read "Again: " (lambda (answer) nil))
               (minibuffer-cancel)"#,
            &env,
            &ctx,
        );
        assert_eq!(
            run("told", &env, &ctx),
            run(
                r#"'(mode (setup "*Minibuffer*" "ann") (exit "*Minibuffer*")
                     mode (setup "*Minibuffer*" "") (exit "*Minibuffer*"))"#,
                &env,
                &ctx
            )
        );
    }

    // ----------------------------------------------------------------
    // A command hook that fails
    // ----------------------------------------------------------------

    #[test]
    fn a_function_that_fails_in_post_command_hook_is_taken_off_it() {
        let (ctx, env) = editor();
        run(
            r#"(setq tried 0)
               (defun probe-broken () (setq tried (+ tried 1)) (car 5))
               (add-hook nil "post-command-hook" 'probe-broken)"#,
            &env,
            &ctx,
        );
        press(&ctx, &env, 'a');
        assert!(
            ctx.get_echo_message()
                .contains("Error in post-command-hook (probe-broken)"),
            "the echo area says {:?}",
            ctx.get_echo_message()
        );
        assert!(
            ctx.get_logs()
                .iter()
                .any(|line| line.contains("probe-broken") && line.contains("taken off"))
        );
        press(&ctx, &env, 'b');
        assert_eq!(run("tried", &env, &ctx), LispExp::number(1.0));
        assert_eq!(
            run(
                r#"(let ((found nil))
                     (dolist (entry (hook-functions "post-command-hook"))
                       (when (member 'probe-broken entry) (setq found t)))
                     found)"#,
                &env,
                &ctx
            ),
            LispExp::nil()
        );
    }

    #[test]
    fn a_function_that_fails_in_pre_command_hook_leaves_the_others_and_the_command() {
        let (ctx, env) = editor();
        run(
            r#"(setq counted 0)
               (defun probe-broken () (car 5))
               (defun probe-count () (setq counted (+ counted 1)))
               (make-mode 'probe-mode)
               (add-hook 'probe-mode "pre-command-hook" 'probe-broken)
               (add-hook 'probe-mode "pre-command-hook" 'probe-count)
               (add-hook nil "pre-command-hook" 'probe-broken)
               (buffer-create "*probe*" 'probe-mode)
               (switch-to-buffer "*probe*")"#,
            &env,
            &ctx,
        );
        press(&ctx, &env, 'a');
        press(&ctx, &env, 'b');
        assert_eq!(run("counted", &env, &ctx), LispExp::number(2.0));
        // The command ran both times.
        assert_eq!(
            run("(buffer-string)", &env, &ctx),
            LispExp::string("ab".to_string())
        );
        // Taken off where it was added, the mode's and the one for every
        // mode alike, and nothing else with it.
        assert_eq!(
            run(r#"(hook-functions "pre-command-hook")"#, &env, &ctx),
            run("(list (list 'probe-mode 'probe-count))", &env, &ctx)
        );
    }

    #[test]
    fn a_function_that_fails_in_another_hook_stays_on_it() {
        let (ctx, env) = editor();
        run(
            r#"(defun probe-broken () (car 5))
               (add-hook nil "probe-hook" 'probe-broken)
               (run-hooks "probe-hook")"#,
            &env,
            &ctx,
        );
        assert_eq!(
            run(r#"(hook-functions "probe-hook")"#, &env, &ctx),
            run("(list (list nil 'probe-broken))", &env, &ctx)
        );
    }

    #[test]
    fn rename_buffer_to_a_name_in_use_is_refused_unless_unique() {
        let (ctx, env) = editor();
        run(
            r#"(buffer-create "*taken*") (buffer-create "*mine*") (switch-to-buffer "*mine*")"#,
            &env,
            &ctx,
        );

        assert!(eval_str(r#"(rename-buffer "*taken*")"#, &env, &ctx).is_err());
        assert_eq!(ctx.get_current_buffer_name(), "*mine*");
        assert_eq!(
            run(r#"(rename-buffer "*taken*" t)"#, &env, &ctx),
            LispExp::string("*taken*<2>".to_string())
        );
        assert_eq!(ctx.get_current_buffer_name(), "*taken*<2>");
    }
}
