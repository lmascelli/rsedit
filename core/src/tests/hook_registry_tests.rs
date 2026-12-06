//! The registry of the hooks: every hook the editor runs is declared and in
//! the manual, a module declares those it runs, and runs them with arguments
//! or until a function answers, and `add-hook` says in the log when a hook
//! is not declared or a mode is given to a global one.
//!
//! Design: `doc/architettura-editor.typ, <hook>`.
#[cfg(test)]
mod tests {
    use crate::buffer::gap_buffer::GapBuffer;
    use crate::editor::{EditorState, HOOKS, create_global_env};
    use crate::tests::shipped::{load_default_modules, man_pages, module_source, shipped_modules};
    use risp::{Env, EvalError, LispExp, Parser, eval};
    use std::collections::BTreeSet;
    use std::path::Path;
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

    fn logged(ctx: &Ctx, needle: &str) -> bool {
        ctx.get_logs().iter().any(|line| line.contains(needle))
    }

    /// Every string literal in TEXT that names a hook by its form: a word of
    /// lowercase letters, digits and dashes that ends in -hook or -functions.
    fn hook_literals(text: &str) -> Vec<String> {
        let mut found = Vec::new();
        for (start, _) in text.match_indices('"') {
            let rest = &text[start + 1..];
            let end = rest
                .find(|c: char| !(c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'))
                .unwrap_or(rest.len());
            let word = &rest[..end];
            if rest[end..].starts_with('"')
                && word.starts_with(|c: char| c.is_ascii_lowercase())
                && (word.ends_with("-hook") || word.ends_with("-functions"))
            {
                found.push(word.to_string());
            }
        }
        found
    }

    /// The hooks the module SOURCE declares, by the literal after each
    /// `(define-hook`.
    fn module_hooks(source: &str) -> Vec<String> {
        source
            .match_indices("(define-hook \"")
            .filter_map(|(start, opening)| {
                let rest = &source[start + opening.len()..];
                rest.find('"').map(|end| rest[..end].to_string())
            })
            .collect()
    }

    /// The Rust sources of the editor under DIR, the tests left out: they
    /// make hooks of their own up.
    fn rust_sources(dir: &Path, into: &mut Vec<(String, String)>) {
        for entry in std::fs::read_dir(dir).unwrap_or_else(|why| panic!("{}: {why}", dir.display()))
        {
            let path = entry.expect("a directory entry").path();
            if path.is_dir() {
                if path.file_name().is_some_and(|name| name != "tests") {
                    rust_sources(&path, into);
                }
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                let text = std::fs::read_to_string(&path)
                    .unwrap_or_else(|why| panic!("{}: {why}", path.display()));
                into.push((path.display().to_string(), text));
            }
        }
    }

    // ----------------------------------------------------------------
    // What the editor declares
    // ----------------------------------------------------------------

    #[test]
    fn every_hook_the_editor_runs_is_declared() {
        let (ctx, env) = editor();
        let declared: BTreeSet<String> = run("(all-hooks)", &env, &ctx)
            .iter()
            .map(|name| match name {
                LispExp::String(name) => name.to_string(),
                other => panic!("all-hooks gave {other:?}"),
            })
            .collect();
        for hook in HOOKS {
            assert!(
                declared.contains(hook.name),
                "{} is not declared",
                hook.name
            );
        }
        // A literal that looks like a hook and names no function or variable
        // of the editor is a hook something runs or adds to: one of the
        // editor's, or one a module declares where it runs it.
        let mut sources = Vec::new();
        rust_sources(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
            &mut sources,
        );
        let mut declared = declared;
        for (_, name) in shipped_modules() {
            let source = module_source(&name);
            declared.extend(module_hooks(&source));
            sources.push((format!("{name}.lisp"), source));
        }
        let named: BTreeSet<String> = env
            .function_names()
            .into_iter()
            .chain(env.variable_names())
            .collect();
        let mut missing = Vec::new();
        for (file, text) in &sources {
            for name in hook_literals(text) {
                if !named.contains(&name) && !declared.contains(&name) {
                    missing.push(format!("{file}: {name}"));
                }
            }
        }
        assert!(
            missing.is_empty(),
            "these hooks are run or added to and not declared:\n{}",
            missing.join("\n")
        );
    }

    #[test]
    fn a_module_loaded_has_declared_the_hooks_it_runs() {
        let (ctx, env) = editor();
        load_default_modules(&env, &ctx);
        let mut checked = 0;
        for (_, module) in shipped_modules() {
            if !run(&format!("(featurep '{module})"), &env, &ctx).is_truthy() {
                continue;
            }
            for hook in module_hooks(&module_source(&module)) {
                let info = run(&format!(r#"(hook-info "{hook}")"#), &env, &ctx);
                assert!(info.is_truthy(), "{module} does not declare {hook}");
                checked += 1;
            }
        }
        assert!(checked > 0, "no module loaded declares a hook");
    }

    #[test]
    fn every_hook_the_editor_declares_is_in_the_manual() {
        let pages = man_pages();
        let absent: Vec<&str> = HOOKS
            .iter()
            .map(|hook| hook.name)
            .filter(|name| !pages.iter().any(|(_, text)| text.contains(name)))
            .collect();
        assert!(absent.is_empty(), "no page of the manual names {absent:?}");
    }

    #[test]
    fn hook_info_says_what_a_hook_is_for_its_arguments_and_its_scope() {
        let (ctx, env) = editor();
        assert_eq!(
            run(
                r#"(let ((doc (car (hook-info "after-save-hook"))))
                     (and (stringp doc) (> (length doc) 0)))"#,
                &env,
                &ctx
            ),
            LispExp::t()
        );
        assert_eq!(
            run(r#"(nth 1 (hook-info "after-save-hook"))"#, &env, &ctx),
            LispExp::nil()
        );
        assert_eq!(
            run(r#"(nth 2 (hook-info "after-save-hook"))"#, &env, &ctx),
            LispExp::symbol("buffer".into())
        );
        assert_eq!(
            run(r#"(nth 2 (hook-info "kill-editor-hook"))"#, &env, &ctx),
            LispExp::symbol("global".into())
        );
        assert_eq!(
            run(r#"(hook-info "no-such-hook")"#, &env, &ctx),
            LispExp::nil()
        );
    }

    // ----------------------------------------------------------------
    // What a module declares
    // ----------------------------------------------------------------

    #[test]
    fn a_module_declares_a_hook_with_its_arguments_and_scope() {
        let (ctx, env) = editor();
        assert_eq!(
            run(
                r#"(define-hook "probe-done-functions" "Run when the probe ends."
                                :arguments '(buffer status) :scope 'global)"#,
                &env,
                &ctx
            ),
            LispExp::string("probe-done-functions".to_string())
        );
        assert_eq!(
            run(r#"(hook-info "probe-done-functions")"#, &env, &ctx),
            run(
                r#"(list "Run when the probe ends." '(buffer status) 'global)"#,
                &env,
                &ctx
            )
        );
        assert_eq!(
            run(
                r#"(not (null (member "probe-done-functions" (all-hooks))))"#,
                &env,
                &ctx
            ),
            LispExp::t()
        );
        // Loaded again, the module declares it again, and the new one holds.
        run(
            r#"(define-hook "probe-done-functions" "Changed.")"#,
            &env,
            &ctx,
        );
        assert_eq!(
            run(r#"(hook-info "probe-done-functions")"#, &env, &ctx),
            run(r#"(list "Changed." nil 'buffer)"#, &env, &ctx)
        );
    }

    #[test]
    fn define_hook_refuses_a_name_that_does_not_say_its_arguments() {
        let (ctx, env) = editor();
        assert!(
            eval_str(
                r#"(define-hook "probe-hook" "Takes one." :arguments '(buffer))"#,
                &env,
                &ctx
            )
            .is_err()
        );
        assert!(
            eval_str(
                r#"(define-hook "probe-things" "Ends otherwise.")"#,
                &env,
                &ctx
            )
            .is_err()
        );
        assert!(
            eval_str(
                r#"(define-hook "probe-hook" "Fine." :scope 'window)"#,
                &env,
                &ctx
            )
            .is_err()
        );
        assert_eq!(
            run(r#"(hook-info "probe-hook")"#, &env, &ctx),
            LispExp::nil()
        );
        // Both forms are fine.
        run(r#"(define-hook "probe-hook" "No arguments.")"#, &env, &ctx);
        run(
            r#"(define-hook "probe-functions" "No arguments either.")"#,
            &env,
            &ctx,
        );
    }

    #[test]
    fn define_hook_refuses_a_hook_of_the_editor() {
        let (ctx, env) = editor();
        let before = run(r#"(hook-info "after-save-hook")"#, &env, &ctx);
        assert!(eval_str(r#"(define-hook "after-save-hook" "Mine now.")"#, &env, &ctx).is_err());
        assert_eq!(run(r#"(hook-info "after-save-hook")"#, &env, &ctx), before);
    }

    // ----------------------------------------------------------------
    // Who is on one
    // ----------------------------------------------------------------

    #[test]
    fn hook_functions_lists_those_for_every_mode_then_each_mode() {
        let (ctx, env) = editor();
        assert_eq!(
            run(r#"(hook-functions "find-file-hook")"#, &env, &ctx),
            LispExp::nil()
        );
        run(
            r#"(make-mode 'probe-mode)
               (defun probe-one () nil)
               (defun probe-two () nil)
               (add-hook 'probe-mode "find-file-hook" 'probe-two)
               (add-hook nil "find-file-hook" 'probe-one)"#,
            &env,
            &ctx,
        );
        assert_eq!(
            run(r#"(hook-functions "find-file-hook")"#, &env, &ctx),
            run(
                r#"(list (list nil 'probe-one) (list 'probe-mode 'probe-two))"#,
                &env,
                &ctx
            )
        );
    }

    // ----------------------------------------------------------------
    // Running one
    // ----------------------------------------------------------------

    #[test]
    fn run_hooks_runs_the_modes_then_those_for_every_mode_in_the_current_buffer() {
        let (ctx, env) = editor();
        run(
            r#"(setq told nil)
               (defun probe-say (what) (setq told (append told (list what))))
               (defun probe-major () (probe-say 'major))
               (defun probe-minor () (probe-say 'minor))
               (defun probe-every () (probe-say 'every))
               (defun probe-other () (probe-say 'other))
               (make-mode 'probe-mode)
               (make-mode 'other-mode)
               (make-minor-mode 'probe-minor-mode " P")
               (add-hook nil "probe-hook" 'probe-every)
               (add-hook 'probe-minor-mode "probe-hook" 'probe-minor)
               (add-hook 'probe-mode "probe-hook" 'probe-major)
               (add-hook 'other-mode "probe-hook" 'probe-other)
               (add-hook nil "probe-again-hook" 'probe-every)
               (buffer-create "*probe*" 'probe-mode)
               (switch-to-buffer "*probe*")
               (minor-mode-on 'probe-minor-mode)
               (run-hooks "probe-hook" "probe-again-hook")"#,
            &env,
            &ctx,
        );
        assert_eq!(
            run("told", &env, &ctx),
            run("'(major minor every every)", &env, &ctx)
        );
    }

    #[test]
    fn run_hooks_runs_those_for_every_mode_alone_for_a_global_hook() {
        let (ctx, env) = editor();
        run(
            r#"(setq told nil)
               (defun probe-major () (setq told (cons 'major told)))
               (defun probe-every () (setq told (cons 'every told)))
               (define-hook "probe-hook" "Global." :scope 'global)
               (make-mode 'probe-mode)
               (add-hook 'probe-mode "probe-hook" 'probe-major)
               (add-hook nil "probe-hook" 'probe-every)
               (buffer-create "*probe*" 'probe-mode)
               (switch-to-buffer "*probe*")
               (run-hooks "probe-hook")"#,
            &env,
            &ctx,
        );
        assert_eq!(run("told", &env, &ctx), run("'(every)", &env, &ctx));
    }

    #[test]
    fn run_hook_with_args_passes_values_as_they_are() {
        let (ctx, env) = editor();
        let answer = run(
            r#"(setq told nil)
               (defun probe-take (name things) (setq told (list name things)))
               (add-hook nil "probe-functions" 'probe-take)
               (run-hook-with-args "probe-functions" 'a-symbol '(+ 1 2))"#,
            &env,
            &ctx,
        );
        assert_eq!(answer, LispExp::nil());
        // Neither evaluated again: the symbol is not looked up, the list is
        // not called.
        assert_eq!(
            run("told", &env, &ctx),
            run("'(a-symbol (+ 1 2))", &env, &ctx)
        );
    }

    #[test]
    fn until_success_stops_at_the_first_answer_and_returns_it() {
        let (ctx, env) = editor();
        run(
            r#"(setq asked nil)
               (defun probe-no (x) (setq asked (cons 'no asked)) nil)
               (defun probe-yes (x) (setq asked (cons 'yes asked)) (* x 2))
               (defun probe-late (x) (setq asked (cons 'late asked)) 'late)
               (add-hook nil "probe-functions" 'probe-no)
               (add-hook nil "probe-functions" 'probe-yes)
               (add-hook nil "probe-functions" 'probe-late)"#,
            &env,
            &ctx,
        );
        assert_eq!(
            run(
                r#"(run-hook-with-args-until-success "probe-functions" 21)"#,
                &env,
                &ctx
            ),
            LispExp::number(42.0)
        );
        assert_eq!(run("asked", &env, &ctx), run("'(yes no)", &env, &ctx));
        assert_eq!(
            run(
                r#"(run-hook-with-args-until-success "nobody-functions" 1)"#,
                &env,
                &ctx
            ),
            LispExp::nil()
        );
    }

    #[test]
    fn until_failure_stops_at_the_first_nil() {
        let (ctx, env) = editor();
        run(
            r#"(setq asked nil)
               (defun probe-fine (x) (setq asked (cons 'fine asked)) t)
               (defun probe-refuse (x) (setq asked (cons 'refuse asked)) nil)
               (defun probe-late (x) (setq asked (cons 'late asked)) t)
               (add-hook nil "probe-functions" 'probe-fine)
               (add-hook nil "probe-functions" 'probe-refuse)
               (add-hook nil "probe-functions" 'probe-late)"#,
            &env,
            &ctx,
        );
        assert_eq!(
            run(
                r#"(run-hook-with-args-until-failure "probe-functions" 1)"#,
                &env,
                &ctx
            ),
            LispExp::nil()
        );
        assert_eq!(run("asked", &env, &ctx), run("'(refuse fine)", &env, &ctx));
        // Nobody refuses when nobody is asked.
        assert_eq!(
            run(
                r#"(run-hook-with-args-until-failure "nobody-functions" 1)"#,
                &env,
                &ctx
            ),
            LispExp::t()
        );
    }

    #[test]
    fn a_function_that_fails_is_logged_and_passed_over() {
        let (ctx, env) = editor();
        run(
            r#"(defun probe-broken (x) (car x))
               (defun probe-fine (x) 'fine)
               (add-hook nil "probe-functions" 'probe-broken)
               (add-hook nil "probe-functions" 'probe-fine)"#,
            &env,
            &ctx,
        );
        // Neither an answer nor a refusal.
        assert_eq!(
            run(
                r#"(run-hook-with-args-until-success "probe-functions" 7)"#,
                &env,
                &ctx
            ),
            LispExp::symbol("fine".into())
        );
        assert!(logged(&ctx, "Hook probe-functions"));
        assert_eq!(
            run(
                r#"(run-hook-with-args-until-failure "probe-functions" 7)"#,
                &env,
                &ctx
            ),
            LispExp::t()
        );
    }

    #[test]
    fn a_resize_runs_window_size_change_functions_with_the_new_size() {
        let (ctx, env) = editor();
        run(
            r#"(setq told nil)
               (defun probe-size (width height)
                 (setq told (list width height frame-width frame-height)))
               (add-hook nil "window-size-change-functions" 'probe-size)"#,
            &env,
            &ctx,
        );
        ctx.resize(env.clone(), 120, 40);
        assert_eq!(run("told", &env, &ctx), run("'(120 40 120 40)", &env, &ctx));
        // The variable it replaces is gone.
        assert_eq!(
            run("(boundp 'after-resize-hook)", &env, &ctx),
            LispExp::nil()
        );
    }

    // ----------------------------------------------------------------
    // Startup
    // ----------------------------------------------------------------

    /// Ticks the editor until FORM is true, or panics after ten seconds.
    fn tick_until(form: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !run(form, env, ctx).is_truthy() {
            assert!(std::time::Instant::now() < deadline, "never true: {form}");
            if !ctx.tick(env) {
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        }
    }

    #[test]
    fn startup_runs_after_init_hook_then_opens_the_files_then_editor_startup_hook() {
        let dir = std::env::temp_dir().join(format!("rsedit-startup-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub")).expect("sandbox");
        std::fs::write(dir.join("one.txt"), "one\n").expect("one.txt");
        let one = dir.join("one.txt").display().to_string();
        let missing = dir.join("new.txt").display().to_string();
        // A directory opens no buffer: its callback says nil, and the next
        // file is opened all the same.
        let sub = dir.join("sub").display().to_string();
        let (ctx, env) = editor();
        run(
            &format!(
                r#"(setq told nil)
                   (defun probe-visits (file)
                     (let ((found nil))
                       (dolist (name (all-buffer-names))
                         (if (equal (buffer-file-name name) file) (setq found t)))
                       found))
                   (defun probe-init ()
                     (setq told (append told (list (list 'init (probe-visits "{one}"))))))
                   (defun probe-startup ()
                     (setq told (append told (list (list 'startup (probe-visits "{one}")
                                                         (probe-visits "{missing}"))))))
                   (add-hook nil "after-init-hook" 'probe-init)
                   (add-hook nil "editor-startup-hook" 'probe-startup)"#
            ),
            &env,
            &ctx,
        );
        ctx.finish_startup(&env, &[one.clone(), sub, missing.clone()]);
        assert_eq!(run("told", &env, &ctx), run("'((init nil))", &env, &ctx));
        tick_until("(= (length told) 2)", &env, &ctx);
        assert_eq!(
            run("told", &env, &ctx),
            run("'((init nil) (startup t t))", &env, &ctx)
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn startup_with_no_files_runs_both_hooks_at_once() {
        let (ctx, env) = editor();
        run(
            r#"(setq told nil)
               (defun probe-init () (setq told (append told '(init))))
               (defun probe-startup () (setq told (append told '(startup))))
               (add-hook nil "editor-startup-hook" 'probe-startup)
               (add-hook nil "after-init-hook" 'probe-init)"#,
            &env,
            &ctx,
        );
        ctx.finish_startup(&env, &[]);
        assert_eq!(run("told", &env, &ctx), run("'(init startup)", &env, &ctx));
    }

    // ----------------------------------------------------------------
    // The windows
    // ----------------------------------------------------------------

    /// An editor whose three window hooks record each call in `told`, oldest
    /// first, with the windows as numbers.
    fn watching_windows() -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = editor();
        run(
            r#"(setq told nil)
               (defun probe-buffer (window) (setq told (append told (list (list 'buffer window)))))
               (defun probe-selected (window previous)
                 (setq told (append told (list (list 'selected window previous)))))
               (defun probe-layout () (setq told (append told (list 'layout))))
               (add-hook nil "window-buffer-change-functions" 'probe-buffer)
               (add-hook nil "window-selection-change-functions" 'probe-selected)
               (add-hook nil "window-configuration-change-hook" 'probe-layout)"#,
            &env,
            &ctx,
        );
        (ctx, env)
    }

    #[test]
    fn nothing_changed_runs_no_window_hook() {
        let (ctx, env) = watching_windows();
        ctx.tick(&env);
        ctx.run_named_command("forward-char", &env);
        ctx.tick(&env);
        assert_eq!(run("told", &env, &ctx), LispExp::nil());
    }

    #[test]
    fn a_split_is_a_new_window_and_a_new_layout_and_keeps_the_selection() {
        let (ctx, env) = watching_windows();
        let first = run("(selected-window)", &env, &ctx);
        ctx.run_named_command("split-window-below", &env);
        let second = run("(window-list)", &env, &ctx)
            .iter()
            .find(|window| *window != first)
            .expect("a second window");
        assert_eq!(run("(selected-window)", &env, &ctx), first);
        assert_eq!(
            run("told", &env, &ctx),
            run(
                &format!("(list (list 'buffer {second:?}) 'layout)"),
                &env,
                &ctx
            )
        );
    }

    #[test]
    fn another_buffer_in_a_window_is_told_with_that_window_alone() {
        let (ctx, env) = watching_windows();
        run(
            r#"(split-window-below) (buffer-create "other")"#,
            &env,
            &ctx,
        );
        ctx.tick(&env);
        run("(setq told nil)", &env, &ctx);
        let here = run("(selected-window)", &env, &ctx);
        run(r#"(switch-to-buffer "other")"#, &env, &ctx);
        ctx.tick(&env);
        assert_eq!(
            run("told", &env, &ctx),
            run(&format!("(list (list 'buffer {here:?}))"), &env, &ctx)
        );
    }

    #[test]
    fn another_window_selected_is_told_with_the_one_before() {
        let (ctx, env) = watching_windows();
        run("(split-window-right)", &env, &ctx);
        ctx.tick(&env);
        run("(setq told nil)", &env, &ctx);
        let before = run("(selected-window)", &env, &ctx);
        ctx.run_named_command("other-window", &env);
        let after = run("(selected-window)", &env, &ctx);
        assert_ne!(before, after);
        assert_eq!(
            run("told", &env, &ctx),
            run(
                &format!("(list (list 'selected {after:?} {before:?}))"),
                &env,
                &ctx
            )
        );
    }

    #[test]
    fn a_prompt_taking_the_focus_is_not_another_window_selected() {
        let (ctx, env) = watching_windows();
        run(
            r#"(minibuffer-read "Name: " (lambda (answer) nil))"#,
            &env,
            &ctx,
        );
        ctx.tick(&env);
        run("(minibuffer-cancel)", &env, &ctx);
        ctx.tick(&env);
        let told = run("told", &env, &ctx);
        let selected = LispExp::symbol("selected".into());
        assert!(
            !told
                .iter()
                .any(|entry| entry.iter().next().is_some_and(|head| head == selected)),
            "{told:?}"
        );
    }

    #[test]
    fn run_hooks_takes_hooks_by_their_names_as_strings() {
        let (ctx, env) = editor();
        assert!(eval_str("(run-hooks 'probe-hook)", &env, &ctx).is_err());
        assert!(eval_str("(run-hook-with-args)", &env, &ctx).is_err());
        assert_eq!(run("(run-hooks)", &env, &ctx), LispExp::nil());
    }

    // ----------------------------------------------------------------
    // What add-hook says
    // ----------------------------------------------------------------

    #[test]
    fn add_hook_says_when_no_hook_of_that_name_is_declared() {
        let (ctx, env) = editor();
        run(
            r#"(defun probe () nil)
               (add-hook nil "after-sav-hook" 'probe)"#,
            &env,
            &ctx,
        );
        assert!(logged(&ctx, "no hook called after-sav-hook is declared"));
        // Added all the same: a module may add to a hook another declares.
        assert_eq!(
            run(r#"(hook-functions "after-sav-hook")"#, &env, &ctx),
            run(r#"(list (list nil 'probe))"#, &env, &ctx)
        );
    }

    #[test]
    fn add_hook_says_when_a_global_hook_is_given_a_mode() {
        let (ctx, env) = editor();
        run(
            r#"(make-mode 'probe-mode)
               (defun probe () nil)
               (add-hook 'probe-mode "kill-editor-hook" 'probe)"#,
            &env,
            &ctx,
        );
        assert!(logged(
            &ctx,
            "kill-editor-hook runs only the functions added for every mode"
        ));
    }

    #[test]
    fn add_hook_says_nothing_of_a_declared_hook_used_as_declared() {
        let (ctx, env) = editor();
        run(
            r#"(make-mode 'probe-mode)
               (defun probe () nil)
               (add-hook 'probe-mode "after-save-hook" 'probe)
               (add-hook nil "kill-editor-hook" 'probe)"#,
            &env,
            &ctx,
        );
        assert!(!logged(&ctx, "add-hook:"));
    }
}
