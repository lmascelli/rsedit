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

    /// The text of the `hooks' page.
    fn hooks_page() -> String {
        man_pages()
            .into_iter()
            .find(|(name, _)| name == "hooks")
            .map(|(_, text)| text)
            .expect("the manual has a page of the hooks")
    }

    /// Whether TEXT names HOOK as a word of its own, not as part of a longer
    /// name.
    fn names_hook(text: &str, hook: &str) -> bool {
        text.match_indices(hook).any(|(at, _)| {
            let part = |c: char| c.is_ascii_alphanumeric() || c == '-';
            !text[..at].ends_with(part) && !text[at + hook.len()..].starts_with(part)
        })
    }

    #[test]
    fn every_hook_declared_is_on_the_page_of_the_hooks() {
        // The editor's, and those the modules shipped declare: the page
        // lists them all, so that one is not missed for being a module's.
        let page = hooks_page();
        let mut declared: Vec<String> = HOOKS.iter().map(|hook| hook.name.to_string()).collect();
        for (_, module) in shipped_modules() {
            declared.extend(module_hooks(&module_source(&module)));
        }
        assert!(declared.len() > HOOKS.len(), "no module declares a hook");
        let absent: Vec<&String> = declared
            .iter()
            .filter(|name| !names_hook(&page, name))
            .collect();
        assert!(absent.is_empty(), "the hooks page does not name {absent:?}");
    }

    /// The code of the example the hooks page introduces with INTRO: the
    /// lines indented under it, up to the next line that is not.
    fn example(intro: &str) -> String {
        let page = hooks_page();
        let start = page
            .find(intro)
            .unwrap_or_else(|| panic!("the hooks page has no example {intro:?}"));
        let mut code = Vec::new();
        for line in page[start..].lines().skip(1) {
            match line.strip_prefix("        ") {
                Some(text) => code.push(text),
                // The rest of the sentence that introduces it.
                None if code.is_empty() => continue,
                None if line.is_empty() => code.push(""),
                None => break,
            }
        }
        code.join("\n")
    }

    #[test]
    fn the_examples_of_the_hooks_page_work_as_written() {
        let (ctx, env) = editor();
        load_default_modules(&env, &ctx);

        let opened = example("Say which file has been opened");
        assert!(opened.contains("remove-hook"), "{opened}");
        run(&opened, &env, &ctx);
        // Gone, whatever the modules keep there.
        assert!(
            run(
                r#"(memq 'my-opened (car (hook-functions "find-file-hook")))"#,
                &env,
                &ctx
            )
            .is_nil()
        );

        run(
            &example("Wrap the long lines of Markdown files"),
            &env,
            &ctx,
        );
        run(
            r#"(buffer-create "notes.md" :mode 'markdown-mode)"#,
            &env,
            &ctx,
        );
        assert!(run(r#"(minor-mode-p 'visual-line-mode "notes.md")"#, &env, &ctx).is_truthy());
        run(
            r#"(buffer-create "plain" :mode 'fundamental-mode)"#,
            &env,
            &ctx,
        );
        assert!(run(r#"(minor-mode-p 'visual-line-mode "plain")"#, &env, &ctx).is_nil());

        run(&example("Say how a command of M-! ended"), &env, &ctx);
        run(
            r#"(my-command-ended "*Shell Output*" '(exit 0))"#,
            &env,
            &ctx,
        );
        assert!(!ctx.get_echo_message().contains("ended"));
        run(
            r#"(my-command-ended "*Shell Output*" '(exit 2))"#,
            &env,
            &ctx,
        );
        assert!(
            ctx.get_echo_message()
                .contains("*Shell Output* ended: (exit 2)"),
            "{}",
            ctx.get_echo_message()
        );

        run(
            &example("Say when a connection to another machine is lost"),
            &env,
            &ctx,
        );
        run(r#"(my-connection "/ssh:dev:" 'lost)"#, &env, &ctx);
        assert_eq!(ctx.get_echo_message(), "Lost /ssh:dev:");

        run(
            &example("Say which file a closed buffer was visiting"),
            &env,
            &ctx,
        );
        run(&example("Tell a process started with"), &env, &ctx);
        run(
            &example("Write in the log every hook somebody is on"),
            &env,
            &ctx,
        );
        // Each line names a hook and who is on it, the modules' functions too.
        assert!(logged(
            &ctx,
            "remote-connection-functions: ((nil my-connection))"
        ));
        assert!(ctx.get_logs().iter().any(
            |line| line.starts_with("kill-editor-hook: ((nil") && line.contains("my-repl-bye")
        ));
        assert!(
            ctx.get_logs()
                .iter()
                .any(|line| line.starts_with("after-close-hook: ((nil")
                    && line.contains("my-closed"))
        );
        assert!(!logged(&ctx, "add-hook:"), "{:?}", ctx.get_logs());
    }

    #[test]
    fn the_query_of_the_hooks_page_asks_and_closes_on_yes() {
        let (ctx, env) = editor();
        load_default_modules(&env, &ctx);
        // Asked in the minibuffer, which is answered below: the modules turn
        // the mouse on, and the question would have buttons.
        run("(setq use-dialog-box nil)", &env, &ctx);
        let query = example("as M-x eshell does when a buffer whose shell still");
        assert!(query.contains("close-buffer-query-functions"), "{query}");
        run("(make-mode 'my-mode)", &env, &ctx);
        run(&query, &env, &ctx);
        run(r#"(buffer-create "kept" :mode 'my-mode)"#, &env, &ctx);
        let there = || run(r#"(member "kept" (all-buffer-names))"#, &env, &ctx).is_truthy();
        run(r#"(close-buffer "kept")"#, &env, &ctx);
        assert!(there(), "the query keeps it open while it asks");
        run(r#"(insert "no") (minibuffer-confirm)"#, &env, &ctx);
        assert!(there(), "no keeps it");
        run(r#"(close-buffer "kept")"#, &env, &ctx);
        run(r#"(insert "yes") (minibuffer-confirm)"#, &env, &ctx);
        assert!(!there(), "yes closes it");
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
    fn the_files_of_the_command_line_are_read_where_the_editor_was_started() {
        // Neither a `cd` of init.lisp nor the folder of the file opened before
        // moves them. The tests start in the crate's directory, whose files
        // these are, but the last, which is not there.
        let start = std::env::current_dir().expect("a directory");
        let names = ["src/lib.rs", "Cargo.toml", "src/no-such-file.txt"];
        let (ctx, env) = editor();
        run(
            r#"(setq told nil)
               (cd "/" t)
               (defun probe-startup () (setq told t))
               (add-hook nil "editor-startup-hook" 'probe-startup)"#,
            &env,
            &ctx,
        );
        ctx.finish_startup(&env, &names.map(String::from));
        tick_until("told", &env, &ctx);
        let absolute = names.map(|name| start.join(name).display().to_string());
        assert_eq!(
            run(
                "(mapcar 'buffer-file-name '(\"lib.rs\" \"Cargo.toml\" \"no-such-file.txt\"))",
                &env,
                &ctx
            ),
            LispExp::proper_list(absolute.iter().cloned().map(LispExp::string).collect())
        );
        assert_eq!(
            run("startup-files", &env, &ctx),
            LispExp::proper_list(absolute.into_iter().map(LispExp::string).collect())
        );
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

    // ----------------------------------------------------------------
    // A buffer's directory, the session, the focus
    // ----------------------------------------------------------------

    #[test]
    fn a_buffer_moved_to_another_directory_runs_its_hook_once() {
        let here = std::env::temp_dir().display().to_string();
        let (ctx, env) = editor();
        run(
            &format!(
                r#"(setq moved nil)
                   (defun probe-moved () (setq moved (cons (buffer-directory) moved)))
                   (add-hook nil "after-set-buffer-directory-hook" 'probe-moved)
                   (set-buffer-directory "{here}")
                   (set-buffer-directory "{here}")
                   (with-directory "{here}" (lambda () (cd "/")))"#
            ),
            &env,
            &ctx,
        );
        // Once: set again to the same, and moved inside `with-directory`,
        // the buffer's own did not change.
        assert_eq!(run("(length moved)", &env, &ctx), LispExp::number(1.0));
        run(r#"(cd "/")"#, &env, &ctx);
        assert_eq!(run("(length moved)", &env, &ctx), LispExp::number(2.0));
    }

    #[test]
    fn a_value_set_before_the_session_is_saved_is_in_the_file() {
        let dir = std::env::temp_dir().join(format!("rsedit-session-hook-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("state directory");
        let (ctx, env) = editor();
        run(
            r#"(setq saves 0)
               (defun probe-keep ()
                 (setq saves (+ saves 1))
                 (set-session-value 'probe-kept saves))
               (add-hook nil "before-session-save-hook" 'probe-keep)"#,
            &env,
            &ctx,
        );
        assert!(ctx.save_session(&env, Ok(dir.clone())));
        let written = std::fs::read_to_string(dir.join("session")).expect("the session file");
        assert!(written.contains("probe-kept"), "{written}");
        assert_eq!(run("saves", &env, &ctx), LispExp::number(1.0));
        // The saver's turns run it too, on the editor's thread.
        ctx.start_session_saver(&env, Ok(dir.clone()));
        run("(session--save)", &env, &ctx);
        assert_eq!(run("saves", &env, &ctx), LispExp::number(2.0));
        ctx.shutdown(std::time::Duration::from_secs(2));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_focus_is_told_when_it_changes() {
        let (ctx, env) = editor();
        run(
            r#"(setq told nil)
               (defun probe-focus (focused) (setq told (append told (list focused))))
               (add-hook nil "after-focus-change-functions" 'probe-focus)"#,
            &env,
            &ctx,
        );
        ctx.focus_changed(false, &env);
        ctx.focus_changed(false, &env);
        ctx.focus_changed(true, &env);
        assert_eq!(run("told", &env, &ctx), run("'(nil t)", &env, &ctx));
    }

    // ----------------------------------------------------------------
    // The signal of track-changes
    // ----------------------------------------------------------------

    #[test]
    fn a_signal_is_called_once_after_a_change_until_begun_again() {
        let (ctx, env) = editor();
        run(
            r#"(setq told nil)
               (defun probe-changed (buffer key) (setq told (append told (list (list buffer key)))))
               (buffer-create "watched")
               (with-current-buffer "watched" (lambda () (track-changes-begin 'probe 'probe-changed)))"#,
            &env,
            &ctx,
        );
        ctx.tick(&env);
        assert_eq!(
            run("told", &env, &ctx),
            LispExp::nil(),
            "nothing changed yet"
        );
        run(
            r#"(with-current-buffer "watched" (lambda () (insert "a")))"#,
            &env,
            &ctx,
        );
        ctx.tick(&env);
        run(
            r#"(with-current-buffer "watched" (lambda () (insert "b")))"#,
            &env,
            &ctx,
        );
        ctx.tick(&env);
        assert_eq!(
            run("told", &env, &ctx),
            run(r#"'(("watched" probe))"#, &env, &ctx)
        );
        // Begun again, it is told again; ended, never.
        run(
            r#"(with-current-buffer "watched" (lambda () (track-changes-begin 'probe 'probe-changed)))
               (with-current-buffer "watched" (lambda () (insert "c")))"#,
            &env,
            &ctx,
        );
        ctx.tick(&env);
        assert_eq!(run("(length told)", &env, &ctx), LispExp::number(2.0));
        run(
            r#"(with-current-buffer "watched" (lambda () (track-changes-begin 'probe 'probe-changed)))
               (with-current-buffer "watched" (lambda () (track-changes-end 'probe) (insert "d")))"#,
            &env,
            &ctx,
        );
        ctx.tick(&env);
        assert_eq!(run("(length told)", &env, &ctx), LispExp::number(2.0));
    }

    #[test]
    fn a_signal_of_a_buffer_closed_is_dropped() {
        let (ctx, env) = editor();
        run(
            r#"(setq told nil)
               (defun probe-changed (buffer key) (setq told t))
               (buffer-create "gone")
               (with-current-buffer "gone" (lambda () (track-changes-begin nil 'probe-changed)))
               (kill-buffer-without-saving "gone")"#,
            &env,
            &ctx,
        );
        ctx.tick(&env);
        assert_eq!(run("told", &env, &ctx), LispExp::nil());
        assert!(eval_str("(track-changes-begin 'probe 42)", &env, &ctx).is_err());
    }

    // ----------------------------------------------------------------
    // The minor ones
    // ----------------------------------------------------------------

    #[test]
    fn the_first_change_of_a_saved_buffer_is_told_once() {
        let (ctx, env) = editor();
        run(
            r#"(setq told nil)
               (defun probe-first () (setq told (cons (current-buffer) told)))
               (add-hook nil "first-change-hook" 'probe-first)
               (buffer-create "notes")"#,
            &env,
            &ctx,
        );
        ctx.tick(&env);
        for _ in 0..2 {
            run(
                r#"(with-current-buffer "notes" (lambda () (insert "a")))"#,
                &env,
                &ctx,
            );
            ctx.tick(&env);
        }
        assert_eq!(run("told", &env, &ctx), run(r#"'("notes")"#, &env, &ctx));
        // Saved, as far as it knows, and changed again.
        run(
            r#"(with-current-buffer "notes" (lambda () (set-buffer-modified-p nil)))"#,
            &env,
            &ctx,
        );
        ctx.tick(&env);
        run(
            r#"(with-current-buffer "notes" (lambda () (insert "b")))"#,
            &env,
            &ctx,
        );
        ctx.tick(&env);
        assert_eq!(run("(length told)", &env, &ctx), LispExp::number(2.0));
    }

    #[test]
    fn the_mark_turned_on_and_off_is_told_after_the_command() {
        let (ctx, env) = editor();
        run(
            r#"(setq told nil)
               (defun probe-on () (setq told (append told '(on))))
               (defun probe-off () (setq told (append told '(off))))
               (add-hook nil "activate-mark-hook" 'probe-on)
               (add-hook nil "deactivate-mark-hook" 'probe-off)"#,
            &env,
            &ctx,
        );
        ctx.run_named_command("set-mark", &env);
        ctx.run_named_command("forward-char", &env);
        ctx.run_named_command("deactivate-mark", &env);
        assert_eq!(run("told", &env, &ctx), run("'(on off)", &env, &ctx));
    }

    #[test]
    fn an_incremental_search_tells_when_it_begins_and_ends_in_the_buffer_searched() {
        let (ctx, env) = editor();
        run(
            r#"(setq told nil)
               (defun probe-begin () (setq told (append told (list (list 'begin (current-buffer))))))
               (defun probe-end () (setq told (append told (list (list 'end (current-buffer))))))
               (add-hook nil "isearch-mode-hook" 'probe-begin)
               (add-hook nil "isearch-mode-end-hook" 'probe-end)
               (buffer-create "text")
               (switch-to-buffer "text")
               (insert "one two")
               (isearch-forward)"#,
            &env,
            &ctx,
        );
        run("(minibuffer-cancel)", &env, &ctx);
        assert_eq!(
            run("told", &env, &ctx),
            run(r#"'((begin "text") (end "text"))"#, &env, &ctx)
        );
    }

    #[test]
    fn findings_said_again_or_forgotten_are_told_with_their_producer_and_file() {
        let (ctx, env) = editor();
        let file = std::env::temp_dir().join("probe.c").display().to_string();
        run(
            &format!(
                r#"(setq told nil)
                   (defun probe-findings (producer file)
                     (setq told (append told (list (list producer file)))))
                   (add-hook nil "findings-changed-functions" 'probe-findings)
                   (finding-set 'probe "{file}" nil)
                   (finding-clear 'probe)"#
            ),
            &env,
            &ctx,
        );
        assert_eq!(
            run("told", &env, &ctx),
            run(&format!(r#"'((probe "{file}") (probe nil))"#), &env, &ctx)
        );
    }

    #[test]
    fn a_tab_renamed_is_told_with_its_old_name() {
        let (ctx, env) = editor();
        run(
            r#"(setq told nil)
               (defun probe-renamed (tab old) (setq told (list tab old)))
               (add-hook nil "after-rename-tab-functions" 'probe-renamed)
               (tab-rename "first")"#,
            &env,
            &ctx,
        );
        let tab = run("(car told)", &env, &ctx);
        assert!(matches!(tab, LispExp::Number(_)), "{tab:?}");
        assert_eq!(
            run("(nth 1 told)", &env, &ctx),
            LispExp::string("1".to_string())
        );
        // The same name again is no rename.
        run("(setq told nil) (tab-rename \"first\")", &env, &ctx);
        assert_eq!(run("told", &env, &ctx), LispExp::nil());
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
