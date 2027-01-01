//! Loading a module once: `require` and `provide`, the cycle and the module
//! that provides nothing, a failure taking back what it loaded, a file of the
//! person's own in place of a shipped one, what waits with `eval-after-load`,
//! the plugins and their descriptors, `theme-path`, and the shipped modules
//! loaded the way the default init.lisp loads them.
//!
//! Design: `doc/architettura-editor.typ, <moduli-lisp>`.
#[cfg(test)]
mod tests {
    use crate::buffer::gap_buffer::GapBuffer;
    use crate::editor::boot::DEFAULT_INIT_LISP;
    use crate::editor::{EditorState, MODULE_KINDS, create_global_env};
    use crate::input::{KeyCode, KeyEvent, parse_key_sequence};
    use crate::tests::shipped::{default_modules, shipped_modules};
    use risp::{Env, EvalError, LispExp, Parser, eval};
    use std::path::{Path, PathBuf};
    use std::sync::Arc;

    type Ctx = EditorState<GapBuffer>;

    /// A directory of the test's own, gone when it is.
    struct Sandbox(PathBuf);

    impl Sandbox {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("rsedit-loading-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("creating the sandbox");
            Sandbox(dir)
        }

        /// Writes CONTENTS to the file NAME, a path under the sandbox, making
        /// its directories; returns the directory it is in.
        fn file(&self, name: &str, contents: &str) -> PathBuf {
            let path = self.0.join(name);
            let dir = path.parent().expect("a file has a directory").to_path_buf();
            std::fs::create_dir_all(&dir).expect("making the file's directory");
            std::fs::write(&path, contents).expect("writing a file");
            dir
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

    /// Sets the variable NAME to the list of DIRS.
    fn set_path(name: &str, dirs: &[&Path], env: &Arc<Env<Ctx>>) {
        env.set_variable(
            name.into(),
            LispExp::proper_list(
                dirs.iter()
                    .map(|dir| LispExp::string(dir.display().to_string()))
                    .collect(),
            ),
        );
    }

    fn number(exp: &LispExp<Ctx>) -> f64 {
        match exp {
            LispExp::Number(n) => *n,
            other => panic!("not a number: {other:?}"),
        }
    }

    /// Returns ITEM, a symbol or a string, as its text.
    fn text(item: &LispExp<Ctx>) -> String {
        match item {
            LispExp::Symbol(name) | LispExp::String(name) => name.to_string(),
            other => panic!("neither a symbol nor a string: {other:?}"),
        }
    }

    fn logged(ctx: &Ctx, part: &str) -> bool {
        ctx.get_logs().iter().any(|line| line.contains(part))
    }

    #[test]
    fn function_source_tracks_live_definitions_across_loads_and_errors() {
        let (ctx, env) = editor();
        let sandbox = Sandbox::new("source");
        let dir = sandbox.file("first.lisp", "(defun probe () 1)\n(provide 'first)");
        set_path("lisp-path", &[&dir], &env);
        run("(require 'first)", &env, &ctx);
        let source = || run("(function-source 'probe)", &env, &ctx);
        let location = |file: &str, line: f64| {
            LispExp::proper_list(vec![
                LispExp::string(dir.join(file).display().to_string()),
                LispExp::number(line),
                LispExp::number(1.0),
            ])
        };
        assert_eq!(source(), location("first.lisp", 1.0));
        sandbox.file(
            "skip.lisp",
            "'(defun probe () 2)\n(when nil (defun probe () 3))",
        );
        run(r#"(eval-file "skip")"#, &env, &ctx);
        assert_eq!(source(), location("first.lisp", 1.0));
        sandbox.file("second.lisp", "\n(defun probe () 4)\n(defun probe 5 6)");
        assert!(try_run(r#"(eval-file "second")"#, &env, &ctx).is_err());
        assert_eq!(source(), location("second.lisp", 2.0));
        assert_eq!(run("(probe)", &env, &ctx), LispExp::number(4.0));
        run("(defun probe () 5)", &env, &ctx);
        assert!(source().is_nil());
        assert!(run("(function-source 'car)", &env, &ctx).is_nil());
        assert!(run("(function-source 'absent)", &env, &ctx).is_nil());
    }

    #[test]
    fn a_source_entry_neither_retains_a_replaced_closure_nor_changes_call_fuel() {
        let (ctx, env) = editor();
        let sandbox = Sandbox::new("source-fuel");
        let body = "(defun probe (n) (+ 1 n))";
        let dir = sandbox.file("fuel.lisp", body);
        set_path("lisp-path", &[&dir], &env);
        run(r#"(eval-file "fuel")"#, &env, &ctx);
        let old = match env.get_function("probe").unwrap() {
            LispExp::Lambda(lambda) => Arc::downgrade(&lambda),
            _ => panic!("expected the loaded function"),
        };
        let call = || risp::measure(&ctx.fuel_meter(), || run("(probe 41)", &env, &ctx));
        let loaded = call();
        assert_eq!(loaded.0, LispExp::number(42.0));
        assert!(loaded.1 > 0);
        run(body, &env, &ctx);
        assert!(old.upgrade().is_none());
        assert_eq!(loaded, call());
    }

    #[test]
    fn function_source_follows_macro_precedence_and_mode_declarations() {
        let (ctx, env) = editor();
        let sandbox = Sandbox::new("source-macro");
        let dir = sandbox.file(
            "commands.lisp",
            include_str!("../../lisp/base/commands.lisp"),
        );
        sandbox.file(
            "forms.lisp",
            "(defmacro probe () 1)\n(defun probe () 2)\n\
            (define-minor-mode probe-mode \" Probe\" \"Test.\")\n\
            (define-globalized-minor-mode global-probe-mode probe-mode nil \"Global test.\")\n\
            (defkernel probe-kernel ((n number)) number (+ n 1))",
        );
        set_path("lisp-path", &[&dir], &env);
        run(r#"(require 'commands) (eval-file "forms")"#, &env, &ctx);
        for (name, line) in [
            ("probe", 1.0),
            ("probe-mode", 3.0),
            ("global-probe-mode", 4.0),
            ("probe-kernel", 5.0),
        ] {
            let at = run(&format!(r#"(function-source "{name}")"#), &env, &ctx);
            assert_eq!(at.iter().nth(1), Some(LispExp::number(line)), "{name}");
        }
    }

    // -- once ----------------------------------------------------------------

    #[test]
    fn a_feature_required_twice_is_loaded_once() {
        let (ctx, env) = editor();
        let sandbox = Sandbox::new("twice");
        let dir = sandbox.file(
            "counted.lisp",
            "(setq counted-loads (+ 1 (if (boundp 'counted-loads) counted-loads 0)))\n\
             (provide 'counted)",
        );
        set_path("lisp-path", &[&dir], &env);
        assert_eq!(
            run("(require 'counted)", &env, &ctx),
            LispExp::symbol("counted".into())
        );
        run("(require 'counted)", &env, &ctx);
        assert_eq!(number(&run("counted-loads", &env, &ctx)), 1.0);
        // `eval-file` is the one that loads again.
        run(r#"(eval-file "counted")"#, &env, &ctx);
        assert_eq!(number(&run("counted-loads", &env, &ctx)), 2.0);
    }

    #[test]
    fn what_is_loaded_is_listed_newest_first_with_its_file() {
        let (ctx, env) = editor();
        let sandbox = Sandbox::new("listed");
        let dir = sandbox.file("first.lisp", "(provide 'first)");
        sandbox.file("second.lisp", "(require 'first) (provide 'second)");
        set_path("lisp-path", &[&dir], &env);
        run("(require 'second)", &env, &ctx);
        let features: Vec<String> = run("(features)", &env, &ctx)
            .iter()
            .map(|item| text(&item))
            .collect();
        let at = |name: &str| features.iter().position(|item| item == name);
        assert!(at("second") < at("first"), "{features:?}");
        assert_eq!(
            run("(feature-file 'first)", &env, &ctx),
            LispExp::string(dir.join("first.lisp").display().to_string())
        );
        assert_eq!(
            run(
                "(list (featurep 'second) (feature-status 'second))",
                &env,
                &ctx
            ),
            run("'(t loaded)", &env, &ctx)
        );
        assert!(run("(featurep 'third)", &env, &ctx).is_nil());
        assert!(run("(feature-status 'third)", &env, &ctx).is_nil());
    }

    #[test]
    fn a_feature_with_no_file_is_logged_and_answered_nil() {
        let (ctx, env) = editor();
        let sandbox = Sandbox::new("missing");
        set_path("lisp-path", &[&sandbox.0], &env);
        assert!(run("(require 'nowhere)", &env, &ctx).is_nil());
        assert!(logged(&ctx, "require nowhere"));
        assert!(run("(feature-status 'nowhere)", &env, &ctx).is_nil());
    }

    #[test]
    fn a_file_named_outright_is_loaded_for_the_feature() {
        let (ctx, env) = editor();
        let sandbox = Sandbox::new("named");
        let dir = sandbox.file("elsewhere.lisp", "(provide 'here)");
        let file = dir.join("elsewhere.lisp").display().to_string();
        run(&format!("(require 'here {file:?})"), &env, &ctx);
        assert!(!run("(featurep 'here)", &env, &ctx).is_nil());
    }

    // -- failures ------------------------------------------------------------

    #[test]
    fn a_file_that_requires_itself_is_an_error() {
        let (ctx, env) = editor();
        let sandbox = Sandbox::new("cycle");
        let dir = sandbox.file("ping.lisp", "(require 'pong) (provide 'ping)");
        sandbox.file("pong.lisp", "(require 'ping) (provide 'pong)");
        set_path("lisp-path", &[&dir], &env);
        let why = format!("{:?}", try_run("(require 'ping)", &env, &ctx).unwrap_err());
        assert!(why.contains("ping -> pong -> ping"), "{why}");
        assert_eq!(
            run(
                "(list (feature-status 'ping) (feature-status 'pong))",
                &env,
                &ctx
            ),
            run("'(failed failed)", &env, &ctx)
        );
    }

    #[test]
    fn a_file_that_does_not_provide_its_feature_is_an_error() {
        let (ctx, env) = editor();
        let sandbox = Sandbox::new("unprovided");
        let dir = sandbox.file("silent.lisp", "(setq silent-loaded t)");
        set_path("lisp-path", &[&dir], &env);
        let why = format!(
            "{:?}",
            try_run("(require 'silent)", &env, &ctx).unwrap_err()
        );
        assert!(why.contains("did not provide silent"), "{why}");
        assert_eq!(
            run("(feature-status 'silent)", &env, &ctx),
            LispExp::symbol("failed".into())
        );
    }

    #[test]
    fn a_string_over_several_lines_has_no_cr_in_a_file_with_the_line_ends_of_windows() {
        let (ctx, env) = editor();
        let sandbox = Sandbox::new("crlf");
        let dir = sandbox.file(
            "script.lisp",
            "(setq script \"one\r\ntwo\\r\")\r\n(provide 'script)\r\n",
        );
        set_path("lisp-path", &[&dir], &env);
        run("(require 'script)", &env, &ctx);
        // The one asked for with an escape is kept.
        assert_eq!(text(&run("script", &env, &ctx)), "one\ntwo\r");
    }

    #[test]
    fn a_file_that_does_not_parse_says_so() {
        let (ctx, env) = editor();
        let sandbox = Sandbox::new("unparsed");
        let dir = sandbox.file("broken.lisp", "(provide 'broken");
        set_path("lisp-path", &[&dir], &env);
        let why = format!(
            "{:?}",
            try_run("(require 'broken)", &env, &ctx).unwrap_err()
        );
        assert!(why.contains("does not parse"), "{why}");
    }

    #[test]
    fn a_failed_load_takes_back_what_it_loaded_on_its_way() {
        let (ctx, env) = editor();
        let sandbox = Sandbox::new("rollback");
        let dir = sandbox.file("helper.lisp", "(provide 'helper)");
        sandbox.file(
            "fragile.lisp",
            "(require 'helper) (no-such-function) (provide 'fragile)",
        );
        set_path("lisp-path", &[&dir], &env);
        assert!(try_run("(require 'fragile)", &env, &ctx).is_err());
        assert!(run("(featurep 'helper)", &env, &ctx).is_nil());
        assert!(run("(featurep 'fragile)", &env, &ctx).is_nil());
        // Fixed, it loads at the next asking.
        sandbox.file("fragile.lisp", "(require 'helper) (provide 'fragile)");
        run("(require 'fragile)", &env, &ctx);
        assert!(!run("(featurep 'helper)", &env, &ctx).is_nil());
    }

    // -- where -----------------------------------------------------------------

    #[test]
    fn a_file_in_an_earlier_directory_shadows_one_later_and_the_log_says_so() {
        let (ctx, env) = editor();
        let sandbox = Sandbox::new("shadow");
        let mine = sandbox.file("mine/thing.lisp", "(setq thing 'mine) (provide 'thing)");
        let shipped = sandbox.file(
            "shipped/thing.lisp",
            "(setq thing 'shipped) (provide 'thing)",
        );
        set_path("lisp-path", &[&mine, &shipped], &env);
        run("(require 'thing)", &env, &ctx);
        assert_eq!(run("thing", &env, &ctx), LispExp::symbol("mine".into()));
        assert!(logged(&ctx, "shadows"));
    }

    #[test]
    fn eval_file_still_finds_a_module_by_its_bare_name() {
        // What an init.lisp written before `require` says.
        let (ctx, env) = editor();
        let shipped = crate::paths::shipped_data_dir()
            .expect("the suite's data directory")
            .join("lisp");
        let dirs: Vec<PathBuf> = MODULE_KINDS.iter().map(|kind| shipped.join(kind)).collect();
        let dirs: Vec<&Path> = dirs.iter().map(PathBuf::as_path).collect();
        set_path("lisp-path", &dirs, &env);
        run(r#"(eval-file "commands") (eval-file "debug")"#, &env, &ctx);
        assert!(env.get_macro("defcommand").is_some());
        assert!(!run("(featurep 'debug)", &env, &ctx).is_nil());
    }

    // -- waiting -----------------------------------------------------------

    #[test]
    fn what_waits_for_a_feature_runs_when_it_is_provided_or_at_once() {
        let (ctx, env) = editor();
        run(
            "(setq waited nil)
             (eval-after-load 'later (lambda () (setq waited (cons 'first waited))))
             (eval-after-load 'later (lambda () (setq waited (cons 'second waited))))",
            &env,
            &ctx,
        );
        assert!(run("waited", &env, &ctx).is_nil(), "nothing until it is");
        run("(provide 'later)", &env, &ctx);
        assert_eq!(
            run("waited", &env, &ctx),
            run("'(second first)", &env, &ctx)
        );
        assert_eq!(
            run("(eval-after-load 'later (lambda () 'now))", &env, &ctx),
            LispExp::symbol("now".into())
        );
    }

    #[test]
    fn with_eval_after_load_waits_with_a_body() {
        let (ctx, env) = editor();
        run(include_str!("../../lisp/base/commands.lisp"), &env, &ctx);
        run(
            "(setq waited nil) (with-eval-after-load 'soon (setq waited 'done))",
            &env,
            &ctx,
        );
        run("(provide 'soon)", &env, &ctx);
        assert_eq!(run("waited", &env, &ctx), LispExp::symbol("done".into()));
    }

    fn use_package_editor(sandbox: &Sandbox) -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = editor();
        let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("lisp/base");
        set_path("lisp-path", &[&sandbox.0, &base], &env);
        run("(require 'use-package)", &env, &ctx);
        (ctx, env)
    }

    #[test]
    fn use_package_runs_preface_init_load_and_config_in_order() {
        let sandbox = Sandbox::new("use-package-order");
        let extra = sandbox.file(
            "extra/probe.lisp",
            "(defvar probe-setting 0) (setq trace (cons probe-setting trace)) (provide 'probe)",
        );
        let (ctx, env) = use_package_editor(&sandbox);
        let declaration = format!(
            "(setq trace nil)\n\
             (use-package probe\n\
               :config (setq trace (cons 'configured trace))\n\
               :init (setq trace (cons 'initialized trace))\n\
               :preface (setq trace (cons 'prefaced trace))\n\
               :custom (probe-setting 7)\n\
               :load-path {:?})\n\
             (reverse trace)",
            extra.to_str().unwrap(),
        );
        assert_eq!(
            run(&declaration, &env, &ctx),
            run("'(prefaced initialized 7 configured)", &env, &ctx)
        );
    }

    #[test]
    fn use_package_after_waits_for_nested_dependencies_and_runs_once() {
        let sandbox = Sandbox::new("use-package-after");
        sandbox.file("probe.lisp", "(provide 'probe)");
        let (ctx, env) = use_package_editor(&sandbox);
        run(
            "(setq configurations 0)\n\
             (use-package probe\n\
               :after (:all base (:any first second))\n\
               :config (setq configurations (+ configurations 1)))\n\
             (provide 'second)",
            &env,
            &ctx,
        );
        assert!(run("(featurep 'probe)", &env, &ctx).is_nil());
        run("(provide 'base) (provide 'first)", &env, &ctx);
        assert_eq!(run("(featurep 'probe)", &env, &ctx), LispExp::t());
        assert_eq!(number(&run("configurations", &env, &ctx)), 1.0);
    }

    #[test]
    fn use_package_defer_t_waits_for_an_explicit_load_even_with_demand() {
        let sandbox = Sandbox::new("use-package-defer");
        sandbox.file("probe.lisp", "(provide 'probe)");
        let (ctx, env) = use_package_editor(&sandbox);
        run(
            "(setq trace nil)\n\
             (let ((value 'configured))\n\
               (use-package probe :defer t :demand t\n\
                 :init (setq trace '(initialized))\n\
                 :config (setq trace (cons value trace))))",
            &env,
            &ctx,
        );
        assert!(run("(featurep 'probe)", &env, &ctx).is_nil());
        assert_eq!(run("trace", &env, &ctx), run("'(initialized)", &env, &ctx));
        run("(require 'probe) (require 'probe)", &env, &ctx);
        assert_eq!(
            run("trace", &env, &ctx),
            run("'(configured initialized)", &env, &ctx)
        );
    }

    #[test]
    fn use_package_numeric_defer_counts_idle_time_after_a_prefix_key() {
        use crate::input::parse_key_sequence;
        use std::time::Duration;

        let sandbox = Sandbox::new("use-package-idle");
        sandbox.file("probe.lisp", "(provide 'probe)");
        let (ctx, env) = use_package_editor(&sandbox);
        run(
            r#"(setq echo-message-timeout nil trace nil)
               (define-key nil "C-x a" 'ignore)
               (use-package probe :defer 5
                 :init (setq trace '(initialized))
                 :config (setq trace (cons 'configured trace)))"#,
            &env,
            &ctx,
        );
        ctx.work().advance(Duration::from_secs(30));
        ctx.tick(&env);
        assert!(run("(featurep 'probe)", &env, &ctx).is_nil());
        assert_eq!(run("trace", &env, &ctx), run("'(initialized)", &env, &ctx));
        let frame = ctx.snapshot(&env, 80, 24);
        assert_eq!(
            ctx.next_redraw_in(&env, &frame),
            Some(Duration::from_secs(5))
        );

        ctx.work().advance(Duration::from_secs(4));
        let prefix = parse_key_sequence("C-x").unwrap().remove(0);
        ctx.handle_key_event(prefix, &env);
        let frame = ctx.snapshot(&env, 80, 24);
        assert_eq!(frame.pending_input, "C-x-");
        assert_eq!(
            ctx.next_redraw_in(&env, &frame),
            Some(Duration::from_secs(5))
        );
        ctx.work().advance(Duration::from_millis(4999));
        ctx.tick(&env);
        assert!(run("(featurep 'probe)", &env, &ctx).is_nil());
        ctx.work().advance(Duration::from_millis(1));
        ctx.tick(&env);
        assert_eq!(run("(featurep 'probe)", &env, &ctx), LispExp::t());
        assert_eq!(
            run("trace", &env, &ctx),
            run("'(configured initialized)", &env, &ctx)
        );
    }

    #[test]
    fn use_package_command_can_load_before_the_idle_timer_without_reconfiguring() {
        use std::time::Duration;

        let sandbox = Sandbox::new("use-package-idle-command");
        sandbox.file(
            "probe.lisp",
            "(defcommand probe-command () nil 'ran) (provide 'probe)",
        );
        let (ctx, env) = use_package_editor(&sandbox);
        run(
            "(setq configurations 0)\n\
             (use-package probe :defer 5 :demand t :commands probe-command\n\
               :config (setq configurations (+ configurations 1)))",
            &env,
            &ctx,
        );
        assert!(run("(featurep 'probe)", &env, &ctx).is_nil());
        let frame = ctx.snapshot(&env, 80, 24);
        ctx.next_redraw_in(&env, &frame);
        ctx.work().advance(Duration::from_secs(1));
        assert_eq!(
            run(r#"(execute-extended-command "probe-command")"#, &env, &ctx),
            LispExp::symbol("ran".into())
        );
        assert_eq!(number(&run("configurations", &env, &ctx)), 1.0);
        ctx.work().advance(Duration::from_secs(5));
        ctx.tick(&env);
        assert_eq!(number(&run("configurations", &env, &ctx)), 1.0);
    }

    #[test]
    fn use_package_prompts_on_first_use_from_a_key_or_m_x() {
        use crate::input::{KeyCode, KeyEvent, parse_key_sequence};

        for from_key in [true, false] {
            let sandbox = Sandbox::new("use-package-command");
            sandbox.file(
                "probe.lisp",
                "(defcommand probe-command (text) (\"sSay: \") (setq answer text))\n\
                 (provide 'probe)",
            );
            let (ctx, env) = use_package_editor(&sandbox);
            run("(setq answer nil)", &env, &ctx);
            if from_key {
                run(
                    r#"(use-package probe :bind ("C-t" . probe-command))"#,
                    &env,
                    &ctx,
                );
            } else {
                run("(use-package probe :commands probe-command)", &env, &ctx);
            }
            assert!(run("(featurep 'probe)", &env, &ctx).is_nil());
            assert_eq!(run("(commandp 'probe-command)", &env, &ctx), LispExp::t());
            if from_key {
                for key in parse_key_sequence("C-t").unwrap() {
                    ctx.handle_key_event(key, &env);
                }
            } else {
                run(r#"(execute-extended-command "probe-command")"#, &env, &ctx);
            }
            assert!(ctx.minibuffer_is_open());
            for code in [KeyCode::Char('x'), KeyCode::Enter] {
                ctx.handle_key_event(
                    KeyEvent {
                        code,
                        modifiers: Default::default(),
                    },
                    &env,
                );
            }
            assert_eq!(
                run("answer", &env, &ctx),
                LispExp::string("x".into()),
                "from key: {from_key}, log: {:?}",
                ctx.get_logs()
            );
        }
    }

    #[test]
    fn use_package_autoload_passes_lisp_arguments_without_prompting() {
        let sandbox = Sandbox::new("use-package-autoload");
        sandbox.file("probe.lisp", "(defun twice (n) (* n 2)) (provide 'probe)");
        let (ctx, env) = use_package_editor(&sandbox);
        run(
            "(use-package probe :after gate :autoload twice) (provide 'gate)",
            &env,
            &ctx,
        );
        assert!(run("(featurep 'probe)", &env, &ctx).is_nil());
        assert_eq!(number(&run("(twice 9)", &env, &ctx)), 18.0);
        assert!(run("(commandp 'twice)", &env, &ctx).is_nil());
        assert!(!ctx.minibuffer_is_open());
    }

    #[test]
    fn use_package_autoload_can_retry_a_missing_file_and_reports_an_undefined_command() {
        let sandbox = Sandbox::new("use-package-missing-command");
        let (ctx, env) = use_package_editor(&sandbox);
        run("(use-package probe :commands probe-command)", &env, &ctx);
        let call = "(call-interactively 'probe-command)";
        let why = message_of(try_run(call, &env, &ctx).unwrap_err());
        assert!(why.contains("cannot load probe for probe-command"), "{why}");
        sandbox.file("probe.lisp", "(provide 'probe)");
        let why = message_of(try_run(call, &env, &ctx).unwrap_err());
        assert!(why.contains("probe did not define probe-command"), "{why}");
    }

    #[test]
    fn use_package_hook_loads_when_entering_a_mode_defined_later() {
        let sandbox = Sandbox::new("use-package-hook");
        sandbox.file(
            "probe.lisp",
            "(defun note-mode () (setq noted (major-mode))) (provide 'probe)",
        );
        let (ctx, env) = use_package_editor(&sandbox);
        run(
            "(use-package probe :hook ((foo-mode bar-mode) . note-mode))\n\
             (make-mode 'bar-mode)",
            &env,
            &ctx,
        );
        assert!(run("(featurep 'probe)", &env, &ctx).is_nil());
        run("(set-major-mode 'bar-mode)", &env, &ctx);
        assert_eq!(text(&run("noted", &env, &ctx)), "bar-mode");
    }

    #[test]
    fn use_package_mode_loads_before_the_first_file_buffers_hooks() {
        for opener in ["find-file", "find-file-async"] {
            let sandbox = Sandbox::new("use-package-mode-open");
            sandbox.file(
                "probe-mode.lisp",
                r#"(make-mode 'probe-mode)
                   (defun note-created () (setq trace (cons 'created trace)))
                   (defun note-mode () (setq trace (cons 'major trace)))
                   (add-hook 'probe-mode "buffer-created-hook" 'note-created)
                   (add-hook 'probe-mode "major-mode-hook" 'note-mode)
                   (setq trace (cons 'loaded trace))
                   (provide 'probe-mode)"#,
            );
            for existing in [true, false] {
                let path = if existing {
                    sandbox.file("first.probe", "first").join("first.probe")
                } else {
                    sandbox.0.join("new.alt")
                };
                let (ctx, env) = use_package_editor(&sandbox);
                run(
                    r#"(setq trace nil reopened nil)
                       (use-package probe-mode
                         :mode ("\\.probe$" "\\.alt$")
                         :config (setq trace (cons 'configured trace)
                                       reopened (find-file (buffer-file-name))))"#,
                    &env,
                    &ctx,
                );
                assert!(run("(featurep 'probe-mode)", &env, &ctx).is_nil());
                run(&format!("({opener} {path:?})"), &env, &ctx);
                crate::tests::file_io_tests::settle(&ctx, &env);
                assert_eq!(text(&run("(major-mode)", &env, &ctx)), "probe-mode");
                assert_eq!(
                    run("reopened", &env, &ctx),
                    run("(current-buffer)", &env, &ctx)
                );
                assert_eq!(
                    run("(reverse trace)", &env, &ctx),
                    run("'(loaded configured created major)", &env, &ctx),
                    "{opener}, existing={existing}"
                );
            }
        }
    }

    #[test]
    fn use_package_mode_loads_before_the_first_save_as_runs_mode_hooks() {
        for writer in ["write-file", "write-file-async"] {
            let sandbox = Sandbox::new("use-package-mode-save-as");
            let source = sandbox.file("source.txt", "saved text").join("source.txt");
            let destination = sandbox.0.join("destination.probe");
            sandbox.file(
                "probe.lisp",
                r#"(make-mode 'probe-mode)
                   (defun note-mode () (setq entered (list (buffer-file-name) (major-mode))))
                   (add-hook 'probe-mode "major-mode-hook" 'note-mode)
                   (provide 'probe)"#,
            );
            let (ctx, env) = use_package_editor(&sandbox);
            run(
                &format!(
                    r#"(setq entered nil)
                       (use-package probe :mode ("\\.probe$" . probe-mode))
                       (find-file {source:?})"#,
                ),
                &env,
                &ctx,
            );
            assert!(run("(featurep 'probe)", &env, &ctx).is_nil());
            run(&format!("({writer} {destination:?})"), &env, &ctx);
            crate::tests::file_io_tests::settle(&ctx, &env);
            assert_eq!(
                run("entered", &env, &ctx),
                run(&format!("(list {destination:?} 'probe-mode)"), &env, &ctx),
                "{writer}"
            );
            assert_eq!(std::fs::read_to_string(destination).unwrap(), "saved text");
        }
    }

    #[test]
    fn use_package_mode_only_loads_the_winning_pattern() {
        let sandbox = Sandbox::new("use-package-mode-priority");
        let first = sandbox.file("first.claimed", "first").join("first.claimed");
        let second = sandbox.file("second.probe", "second").join("second.probe");
        sandbox.file("probe.lisp", "(make-mode 'probe-mode) (provide 'probe)");
        let (ctx, env) = use_package_editor(&sandbox);
        run(
            &format!(
                r#"(make-mode 'first-mode)
                   (add-auto-mode "\\.claimed$" 'first-mode)
                   (use-package probe
                     :mode (("\\.claimed$" . probe-mode) ("\\.probe$" . probe-mode)))
                   (find-file {first:?})"#,
            ),
            &env,
            &ctx,
        );
        assert_eq!(text(&run("(major-mode)", &env, &ctx)), "first-mode");
        assert!(run("(featurep 'probe)", &env, &ctx).is_nil());
        run(&format!("(find-file {second:?})"), &env, &ctx);
        assert_eq!(text(&run("(major-mode)", &env, &ctx)), "probe-mode");
        assert_eq!(run("(featurep 'probe)", &env, &ctx), LispExp::t());
    }

    #[test]
    fn use_package_demand_loads_eagerly_and_keeps_its_mode_rules_first() {
        let sandbox = Sandbox::new("use-package-mode-demand");
        let path = sandbox.file("first.probe", "first").join("first.probe");
        sandbox.file(
            "probe.lisp",
            r#"(make-mode 'default-probe-mode)
               (make-mode 'chosen-probe-mode)
               (add-auto-mode "\\.probe$" 'default-probe-mode)
               (provide 'probe)"#,
        );
        let (ctx, env) = use_package_editor(&sandbox);
        run(
            r#"(use-package probe :demand t :mode ("\\.probe$" . chosen-probe-mode))"#,
            &env,
            &ctx,
        );
        assert_eq!(run("(featurep 'probe)", &env, &ctx), LispExp::t());
        run(&format!("(find-file {path:?})"), &env, &ctx);
        assert_eq!(text(&run("(major-mode)", &env, &ctx)), "chosen-probe-mode");
    }

    #[test]
    fn an_auto_mode_feature_that_fails_leaves_the_buffer_usable_and_can_be_retried() {
        let sandbox = Sandbox::new("auto-mode-failure");
        let first = sandbox.file("first.probe", "first").join("first.probe");
        let second = sandbox.file("second.probe", "second").join("second.probe");
        sandbox.file(
            "broken.lisp",
            "(make-mode 'probe-mode) (signal 'probe-failure nil)",
        );
        let (ctx, env) = use_package_editor(&sandbox);
        run(
            &format!(
                r#"(add-auto-mode "\\.probe$" 'probe-mode 'broken)
                   (add-auto-mode "\\.probe$" 'shadowed-mode)
                   (find-file {first:?})"#,
            ),
            &env,
            &ctx,
        );
        assert_eq!(text(&run("(major-mode)", &env, &ctx)), "fundamental-mode");
        assert_eq!(text(&run("(buffer-string)", &env, &ctx)), "first");
        assert!(logged(&ctx, "auto mode probe-mode from broken"));

        let destination = sandbox.0.join("saved.probe");
        run(
            &format!(
                "(make-mode 'kept-mode) (set-major-mode 'kept-mode) (write-file {destination:?})"
            ),
            &env,
            &ctx,
        );
        assert_eq!(text(&run("(major-mode)", &env, &ctx)), "kept-mode");
        assert_eq!(std::fs::read_to_string(destination).unwrap(), "first");

        sandbox.file("broken.lisp", "(make-mode 'probe-mode) (provide 'broken)");
        run(&format!("(find-file {second:?})"), &env, &ctx);
        assert_eq!(text(&run("(major-mode)", &env, &ctx)), "probe-mode");
        assert_eq!(text(&run("(buffer-string)", &env, &ctx)), "second");
    }

    #[test]
    fn a_failure_in_what_waited_is_logged_and_the_rest_still_run() {
        let (ctx, env) = editor();
        run(
            "(setq waited nil)
             (eval-after-load 'shaky (lambda () (no-such-function)))
             (eval-after-load 'shaky (lambda () (setq waited t)))
             (provide 'shaky)",
            &env,
            &ctx,
        );
        assert!(!run("waited", &env, &ctx).is_nil());
        assert!(logged(&ctx, "After loading shaky"));
    }

    // -- plugins -------------------------------------------------------------

    #[test]
    fn starting_the_editor_makes_the_plugins_folder_when_it_is_missing() {
        let (_ctx, _env) = editor();
        let data = crate::paths::app_dir(crate::paths::DirOptions {
            dir: crate::paths::AppDir::Data,
            create: false,
        })
        .expect("the data directory was made");
        assert!(data.join("plugins").is_dir());
    }

    #[test]
    fn a_plugin_is_what_its_descriptor_says_and_nothing_of_it_runs() {
        let (ctx, env) = editor();
        let sandbox = Sandbox::new("plugins");
        sandbox.file(
            "hello/plugin.lisp",
            r#"(define-plugin hello :version "0.1" :requires (dired help)
                 :description "Says hello." :manuals ("man/hello.txt" "docs/hello-setup.txt"))
               (setq ran t)"#,
        );
        sandbox.file("hello/hello.lisp", "(setq hello-loaded t) (provide 'hello)");
        sandbox.file("misnamed/plugin.lisp", "(define-plugin other)");
        sandbox.file("bare/readme.txt", "no descriptor");
        let plugins = ctx.find_plugins(&sandbox.0);
        assert_eq!(plugins.len(), 1, "{plugins:?}");
        let hello = &plugins[0];
        assert_eq!(hello.name, "hello");
        assert_eq!(hello.version.as_deref(), Some("0.1"));
        assert_eq!(hello.requires, ["dired", "help"]);
        assert_eq!(hello.manuals, ["man/hello.txt", "docs/hello-setup.txt"]);
        assert_eq!(hello.description.as_deref(), Some("Says hello."));
        assert!(logged(&ctx, "misnamed"), "a plugin passed over says why");
        assert!(env.get_variable("ran").is_none(), "read, not evaluated");
        assert!(env.get_variable("hello-loaded").is_none(), "nothing loaded");

        ctx.loader_mut(|loader| loader.set_plugins(plugins.clone()));
        assert_eq!(run("(plugins)", &env, &ctx), run("'(hello)", &env, &ctx));
        assert_eq!(
            run("(cdr (assoc 'version (plugin-info 'hello)))", &env, &ctx),
            LispExp::string("0.1".into())
        );
        assert_eq!(
            run("(cdr (assoc 'requires (plugin-info 'hello)))", &env, &ctx),
            run("'(dired help)", &env, &ctx)
        );
        assert_eq!(
            run("(cdr (assoc 'manuals (plugin-info 'hello)))", &env, &ctx),
            run(r#"'("man/hello.txt" "docs/hello-setup.txt")"#, &env, &ctx)
        );
        assert!(run("(plugin-info 'misnamed)", &env, &ctx).is_nil());
        set_path("lisp-path", &[&hello.directory], &env);
        run("(require 'hello)", &env, &ctx);
        assert!(env.get_variable("hello-loaded").is_some());
    }

    #[test]
    fn plugin_manual_paths_must_be_a_list_of_relative_files() {
        let (ctx, env) = editor();
        let sandbox = Sandbox::new("plugin-manuals");
        sandbox.file("legacy/plugin.lisp", "(define-plugin legacy)");
        for (name, value) in [
            ("absolute", r#"("/outside.txt")"#),
            ("parent", r#"("docs/../../outside.txt")"#),
            ("empty", r#"("")"#),
            ("not-a-string", "(42)"),
            ("not-a-list", r#""manual.txt""#),
        ] {
            sandbox.file(
                &format!("{name}/plugin.lisp"),
                &format!("(define-plugin {name} :manuals {value})"),
            );
        }
        let plugins = ctx.find_plugins(&sandbox.0);
        assert_eq!(plugins.len(), 1, "{plugins:?}");
        assert_eq!(plugins[0].name, "legacy");
        ctx.loader_mut(|loader| loader.set_plugins(plugins));
        assert!(run("(cdr (assoc 'manuals (plugin-info 'legacy)))", &env, &ctx).is_nil());
        assert!(logged(&ctx, ":manuals"));
    }

    #[test]
    fn the_editor_looks_in_the_persons_folders_first_and_its_own_last() {
        let config = Path::new("config");
        let plugin = PathBuf::from("plugins").join("one");
        let data = Path::new("data");
        let (lisp, themes) = crate::editor::boot::search_paths(
            Some(config),
            std::slice::from_ref(&plugin),
            Some(data),
            true,
        );
        let mut expected = vec![config.join("lisp"), plugin.clone()];
        expected.extend(["base", "features", "languages"].map(|kind| data.join("lisp").join(kind)));
        assert_eq!(lisp, expected);
        assert_eq!(
            themes,
            [
                config.join("themes"),
                plugin.join("themes"),
                data.join("themes")
            ]
        );
        // A test's editor: the editor's own modules left out.
        let (lisp, _) = crate::editor::boot::search_paths(Some(config), &[], Some(data), false);
        assert_eq!(lisp, [config.join("lisp")]);
    }

    #[test]
    fn a_tests_editor_searches_the_suites_folders() {
        let (ctx, env) = editor();
        let config = crate::paths::app_dir(crate::paths::DirOptions {
            dir: crate::paths::AppDir::Config,
            create: false,
        })
        .expect("the suite's own configuration");
        let data = crate::paths::shipped_data_dir().expect("the suite's data directory");
        let strings = |name: &str| -> Vec<String> {
            run(name, &env, &ctx)
                .iter()
                .map(|item| match item {
                    LispExp::String(text) => text.to_string(),
                    other => panic!("{name} holds {other:?}"),
                })
                .collect()
        };
        let lisp = strings("lisp-path");
        assert_eq!(
            lisp.first(),
            Some(&config.join("lisp").display().to_string())
        );
        let themes = strings("theme-path");
        assert_eq!(
            themes.first(),
            Some(&config.join("themes").display().to_string())
        );
        assert_eq!(
            themes.last(),
            Some(&data.join("themes").display().to_string())
        );
    }

    // -- themes --------------------------------------------------------------

    #[test]
    fn a_theme_of_ones_own_shadows_a_shipped_one_of_the_same_name() {
        let (ctx, env) = editor();
        for module in ["commands", "debug", "theme"] {
            run(&crate::tests::shipped::module_source(module), &env, &ctx);
        }
        let sandbox = Sandbox::new("themes");
        let mine = sandbox.file(
            "mine/monochrome.lisp",
            "(put 'monochrome-theme 'faces '((keyword \"red\" nil nil)))",
        );
        sandbox.file(
            "mine/zzz-mine.lisp",
            "(put 'zzz-mine-theme 'faces '((keyword \"blue\" nil nil)))",
        );
        let shipped = crate::paths::shipped_data_dir()
            .expect("the suite's data directory")
            .join("themes");
        set_path("theme-path", &[&mine, &shipped], &env);
        let names: Vec<String> = run("(available-themes)", &env, &ctx)
            .iter()
            .map(|item| text(&item))
            .collect();
        let mut sorted = names.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(names, sorted, "sorted, each once");
        assert!(names.contains(&"zzz-mine".to_string()), "{names:?}");
        assert!(names.contains(&"nord".to_string()), "{names:?}");
        run("(select-theme 'monochrome)", &env, &ctx);
        assert_eq!(
            run("(nth 1 (car (get 'monochrome-theme 'faces)))", &env, &ctx),
            LispExp::string("red".into())
        );
    }

    // -- the shipped modules ---------------------------------------------------

    fn default_init_editor() -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = editor();
        let shipped = crate::paths::shipped_data_dir()
            .expect("the suite's data directory")
            .join("lisp");
        let dirs: Vec<PathBuf> = MODULE_KINDS.iter().map(|kind| shipped.join(kind)).collect();
        let dirs: Vec<&Path> = dirs.iter().map(PathBuf::as_path).collect();
        set_path("lisp-path", &dirs, &env);
        (ctx, env)
    }

    #[test]
    fn the_standard_profile_only_sets_an_unselected_uniquify_style() {
        for (setting, expected) in [
            (None, "'post-forward-angle-brackets"),
            (Some("nil"), "nil"),
            (Some("'forward"), "'forward"),
        ] {
            let (ctx, env) = default_init_editor();
            assert!(run("(eq uniquify-buffer-name-style 'default)", &env, &ctx).is_truthy());
            if let Some(setting) = setting {
                run(
                    &format!("(setq uniquify-buffer-name-style {setting})"),
                    &env,
                    &ctx,
                );
            }
            run(DEFAULT_INIT_LISP, &env, &ctx);
            assert!(
                run(
                    &format!("(eq uniquify-buffer-name-style {expected})"),
                    &env,
                    &ctx
                )
                .is_truthy()
            );
        }
    }

    #[test]
    fn the_default_init_declares_every_module_and_require_finds_its_file() {
        let (ctx, env) = default_init_editor();
        run(DEFAULT_INIT_LISP, &env, &ctx);
        let declared: Vec<String> = run("default-configuration-modules", &env, &ctx)
            .iter()
            .map(|name| text(&name))
            .collect();
        let expected: Vec<String> = default_modules()
            .into_iter()
            .filter(|name| name != "default-configuration")
            .collect();
        assert_eq!(declared, expected);
        for (kind, name) in shipped_modules() {
            run(&format!("(require '{name})"), &env, &ctx);
            let file = run(&format!("(feature-file '{name})"), &env, &ctx);
            let LispExp::String(file) = &file else {
                panic!("{name} is not loaded: {file:?}");
            };
            assert!(
                Path::new(file.as_str()).ends_with(Path::new(&kind).join(format!("{name}.lisp"))),
                "{name} came from {file}"
            );
        }
    }

    #[test]
    fn the_default_init_keeps_the_bootstrap_and_skips_optional_declarations() {
        let (ctx, env) = default_init_editor();
        run(
            &format!(
                "(setq default-configuration-skip '(use-package vim cmake-mode))\n{DEFAULT_INIT_LISP}"
            ),
            &env,
            &ctx,
        );
        assert!(run("(featurep 'use-package)", &env, &ctx).is_truthy());
        assert!(run("(commandp 'vim-mode)", &env, &ctx).is_nil());
        assert!(run("(featurep 'cmake-mode)", &env, &ctx).is_nil());
        assert!(run("(featurep 'dired)", &env, &ctx).is_nil());
        assert!(run("(commandp 'dired)", &env, &ctx).is_truthy());
        assert_eq!(text(&run("dired-sort", &env, &ctx)), "type");
        assert!(run("(and mouse-mode menu-bar-mode)", &env, &ctx).is_truthy());
    }

    #[test]
    fn imenu_loads_inspection_on_demand_and_eldoc_runs_after_a_pause() {
        use crate::input::parse_key_sequence;
        let (ctx, env) = default_init_editor();
        let eval = |s| run(s, &env, &ctx);
        eval(DEFAULT_INIT_LISP);
        eval(
            r#"(set-major-mode 'python-mode)
                (insert "def go(x): pass\ngo(1)") (goto-char 0)"#,
        );
        assert!(eval("(featurep 'code-inspection)").is_nil());
        for key in parse_key_sequence("M-g i").unwrap() {
            ctx.handle_key_event(key, &env);
        }
        assert!(ctx.minibuffer_is_open(), "{}", ctx.get_echo_message());
        assert!(eval("(featurep 'code-inspection)").is_truthy());
        assert!(eval("(featurep 'lsp)").is_nil());
        eval(
            "(minibuffer-cancel) (setq eldoc-idle-delay 0) (eldoc-mode 1) (goto-char (point-max))",
        );
        ctx.handle_key_event(parse_key_sequence("C-b").unwrap().remove(0), &env);
        ctx.next_redraw_in(&env, &ctx.snapshot(&env, 80, 24));
        ctx.tick(&env);
        assert_eq!(ctx.get_echo_message(), "def go(x): pass");
    }

    #[test]
    fn imenu_list_loads_on_its_own_key_and_tracks_edits_without_eldoc() {
        let (ctx, env) = default_init_editor();
        let eval = |s| run(s, &env, &ctx);
        let press = |keys| {
            for key in crate::input::parse_key_sequence(keys).unwrap() {
                ctx.handle_key_event(key, &env);
                ctx.next_redraw_in(&env, &ctx.snapshot(&env, 80, 24));
                ctx.tick(&env);
            }
        };
        eval(DEFAULT_INIT_LISP);
        eval(
            r#"(set-major-mode 'python-mode)
                (insert "def go(x): pass") (goto-char 0) (setq eldoc-idle-delay 0)"#,
        );
        assert!(eval("(featurep 'code-inspection)").is_nil());
        press("M-g I");
        assert_eq!(text(&eval("(current-line)")), "go  1");
        press("<ret> x");
        assert_eq!(text(&eval("(current-buffer)")), "*scratch*");
        assert_eq!(
            text(&eval(
                r#"(with-current-buffer "*Imenu*" (lambda () (current-line)))"#
            )),
            "xgo  1"
        );
        press("M-g I");
        assert!(eval("(= (count-windows) 1)").is_truthy());
        press("C-u M-g i");
        assert!(eval("(eq (major-mode) 'imenu-list-mode)").is_truthy());
        press("q M-g i");
        assert!(ctx.minibuffer_is_open(), "{}", ctx.get_echo_message());
        assert!(eval(r#"(equal (minibuffer-candidates) '("xgo"))"#).is_truthy());
    }

    #[test]
    fn the_default_init_binds_tab_keys_and_loads_tabs_on_demand() {
        let (ctx, env) = default_init_editor();
        run(DEFAULT_INIT_LISP, &env, &ctx);

        assert!(run("(featurep 'tabs)", &env, &ctx).is_nil());
        assert_eq!(
            text(&run(r#"(car (nth 1 (key-binding "C-x t 2")))"#, &env, &ctx)),
            "tab-new"
        );
        assert!(run("(commandp 'project-tab-mode)", &env, &ctx).is_truthy());

        let first = run("(selected-tab)", &env, &ctx);
        run(r#"(tab-new "Second")"#, &env, &ctx);
        assert_ne!(run("(selected-tab)", &env, &ctx), first);
        assert!(run("(featurep 'tabs)", &env, &ctx).is_nil());
        run("(call-interactively 'tab-previous)", &env, &ctx);
        assert_eq!(run("(selected-tab)", &env, &ctx), first);
        assert!(run("(featurep 'tabs)", &env, &ctx).is_truthy());
    }

    #[test]
    fn the_default_init_loads_project_with_the_first_file_and_tells_its_project() {
        let sandbox = Sandbox::new("project-first-file");
        std::fs::create_dir_all(sandbox.0.join(".git")).expect("a repository");
        let dir = sandbox.file("src/a.txt", "");
        let (ctx, env) = default_init_editor();
        run(DEFAULT_INIT_LISP, &env, &ctx);
        run(
            r#"(setq told nil)
               (defun test-file (root) (setq told (list (current-buffer) root)))
               (with-eval-after-load 'project
                 (add-hook nil "project-file-functions" 'test-file))"#,
            &env,
            &ctx,
        );
        assert!(run("(featurep 'project)", &env, &ctx).is_nil());
        assert!(run("(commandp 'project-lsp-mode)", &env, &ctx).is_truthy());
        let name = run(
            &format!("(find-file {:?})", dir.join("a.txt").display().to_string()),
            &env,
            &ctx,
        );
        assert!(run("(featurep 'project)", &env, &ctx).is_truthy());
        let root = format!("{}{}", sandbox.0.display(), std::path::MAIN_SEPARATOR);
        assert_eq!(
            run("told", &env, &ctx),
            LispExp::proper_list(vec![name, LispExp::string(root)])
        );
        // The lsp module is there to be loaded: project-lsp-mode is not
        // refused.
        assert_eq!(run("(project-lsp-mode 1)", &env, &ctx), LispExp::t());
    }

    #[test]
    fn the_default_init_loads_git_changes_with_the_first_file_in_a_repository() {
        let sandbox = Sandbox::new("git-changes-first-file");
        std::fs::create_dir_all(sandbox.0.join("repository/.git")).expect("a repository");
        let outside = sandbox.file("outside.txt", "").join("outside.txt");
        let inside = sandbox.file("repository/a.txt", "").join("a.txt");
        let (ctx, env) = default_init_editor();
        run(DEFAULT_INIT_LISP, &env, &ctx);
        let waits = r#"(memq 'default-configuration--in-repository
                             (car (hook-functions "find-file-hook")))"#;
        let loaded = |file: &Path| {
            let path = file.display().to_string();
            run(&format!("(find-file {path:?})"), &env, &ctx);
            // The file is shown first.
            assert!(run("(featurep 'git-changes)", &env, &ctx).is_nil());
            while ctx.tick(&env) {}
            run("(featurep 'git-changes)", &env, &ctx).is_truthy()
        };
        assert!(!loaded(&outside));
        assert!(run(waits, &env, &ctx).is_truthy());
        assert!(loaded(&inside));
        assert!(run(waits, &env, &ctx).is_nil(), "it is done once");
    }

    #[test]
    fn the_default_init_loads_the_modules_of_git_whichever_comes_first() {
        let modules = ["git", "git-diff", "git-commit", "git-branch", "git-log"];
        for first in modules {
            let (ctx, env) = default_init_editor();
            run(DEFAULT_INIT_LISP, &env, &ctx);
            let before = ctx.get_logs().len();
            run(&format!("(require '{first})"), &env, &ctx);
            for module in modules {
                assert!(
                    run(&format!("(featurep '{module})"), &env, &ctx).is_truthy(),
                    "{module} after {first}"
                );
            }
            let mut said = ctx.get_logs().split_off(before);
            said.retain(|line| line.contains("[ERROR]"));
            assert!(said.is_empty(), "{first}: {said:?}");
        }
    }

    #[test]
    fn the_default_init_loads_conflicts_with_the_first_file_that_has_one() {
        let sandbox = Sandbox::new("conflicts-first-file");
        let marked = "1\n<<<<<<< a\n2\n=======\n3\n>>>>>>> b\n";
        std::fs::create_dir_all(sandbox.0.join("repository/.git")).expect("a repository");
        let whole = sandbox.file("whole.txt", "1\n").join("whole.txt");
        let outside = sandbox.file("outside.txt", marked).join("outside.txt");
        let inside = sandbox.file("repository/a.txt", marked).join("a.txt");
        let (ctx, env) = default_init_editor();
        run(DEFAULT_INIT_LISP, &env, &ctx);
        let on = |file: &Path| {
            let path = file.display().to_string();
            run(&format!("(find-file {path:?})"), &env, &ctx);
            run("(featurep 'conflicts)", &env, &ctx).is_truthy()
                && run("(minor-mode-p 'conflicts-mode)", &env, &ctx).is_truthy()
        };
        assert!(!on(&whole));
        assert!(on(&outside));
        // What is offered once it is settled is a matter of git.
        let next = "(run-hook-with-args-until-success \"conflicts-settled-functions\")";
        assert!(run(next, &env, &ctx).is_nil());
        assert!(on(&inside));
        assert!(run(next, &env, &ctx).is_truthy());
    }

    #[test]
    fn every_shipped_module_is_declared_by_the_default_init_and_kept_by_kind() {
        let mut required = default_modules();
        required.sort();
        let mut shipped: Vec<String> = shipped_modules()
            .into_iter()
            .map(|(_, name)| name)
            .collect();
        shipped.sort();
        assert_eq!(required, shipped);

        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("lisp");
        let mut kinds: Vec<String> = std::fs::read_dir(&root)
            .expect("core/lisp")
            .map(|entry| entry.expect("an entry").path())
            .filter(|path| path.is_dir())
            .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        kinds.sort();
        assert_eq!(
            kinds, MODULE_KINDS,
            "what lisp-path lists is what core/lisp holds"
        );
        let loose: Vec<PathBuf> = std::fs::read_dir(&root)
            .expect("core/lisp")
            .map(|entry| entry.expect("an entry").path())
            .filter(|path| path.is_file())
            .collect();
        assert!(loose.is_empty(), "a module belongs in a kind: {loose:?}");
    }

    // ---------------- a file read form by form ----------------

    fn eval_file(
        path: &Path,
        env: &Arc<Env<Ctx>>,
        ctx: &Ctx,
    ) -> Result<LispExp<Ctx>, EvalError<Ctx>> {
        try_run(&format!(r#"(eval-file "{}")"#, path.display()), env, ctx)
    }

    fn message_of(error: EvalError<Ctx>) -> String {
        format!("{error:?}")
    }

    /// The card's case: wrapped whole in a `progn`, the closing parenthesis
    /// went into the comment, and the file evaluated nothing, saying nothing.
    #[test]
    fn a_last_line_that_is_a_comment_with_no_newline_hides_nothing() {
        let (ctx, env) = editor();
        let sandbox = Sandbox::new("comment-last");
        let dir = sandbox.file(
            "init.lisp",
            "(setq my-config-loaded 42)\n;; the end, with no newline",
        );
        eval_file(&dir.join("init.lisp"), &env, &ctx).expect("it loads");
        assert_eq!(number(&run("my-config-loaded", &env, &ctx)), 42.0);
    }

    /// A stray `)` ended the `progn`, and the rest of the file was never read.
    #[test]
    fn a_parenthesis_too_many_is_an_error_after_the_forms_before_it() {
        let (ctx, env) = editor();
        let sandbox = Sandbox::new("too-many");
        let dir = sandbox.file(
            "file.lisp",
            "(setq first-form 1)\n(setq second-form 2))\n(setq third-form 3)\n",
        );
        let why = message_of(eval_file(&dir.join("file.lisp"), &env, &ctx).unwrap_err());
        assert!(why.contains("a ) that closes nothing"), "{why}");
        // The reader meets the stray `)` while it finishes the form on line 2,
        // so that form is the one named, and it is not run.
        assert!(why.contains("in the form after line 1"), "{why}");
        assert_eq!(number(&run("first-form", &env, &ctx)), 1.0);
        assert!(
            try_run("second-form", &env, &ctx).is_err(),
            "the broken form is not run"
        );
        assert!(
            try_run("third-form", &env, &ctx).is_err(),
            "not past the error"
        );
    }

    #[test]
    fn a_parenthesis_too_few_says_after_which_line() {
        let (ctx, env) = editor();
        let sandbox = Sandbox::new("too-few");
        let dir = sandbox.file(
            "file.lisp",
            "(setq first-form 1)\n(setq second-form (+ 1 2)\n",
        );
        let why = message_of(eval_file(&dir.join("file.lisp"), &env, &ctx).unwrap_err());
        assert!(why.contains("a ( that is never closed"), "{why}");
        assert!(why.contains("in the form after line 1"), "{why}");
        assert_eq!(number(&run("first-form", &env, &ctx)), 1.0);
    }

    #[test]
    fn a_bracket_that_closes_nothing_is_said_in_words() {
        let (ctx, env) = editor();
        let sandbox = Sandbox::new("stray-bracket");
        let dir = sandbox.file(
            "file.lisp",
            "(setq first-form 1)\n(setq second-form 2)\n]\n",
        );
        let why = message_of(eval_file(&dir.join("file.lisp"), &env, &ctx).unwrap_err());
        assert!(why.contains("a ] that closes nothing"), "{why}");
        // Met while the reader finishes the form before it, as a `)` is.
        assert!(why.contains("in the form after line 1"), "{why}");
        assert_eq!(number(&run("first-form", &env, &ctx)), 1.0);
    }

    /// In a module the stray `)` cut the file short before its `provide`, and
    /// the error blamed the missing feature rather than the parenthesis.
    #[test]
    fn a_module_with_a_parenthesis_too_many_names_it() {
        let (ctx, env) = editor();
        let sandbox = Sandbox::new("stray");
        let dir = sandbox.file("stray.lisp", "(defvar stray-a 1))\n(provide 'stray)\n");
        set_path("lisp-path", &[&dir], &env);
        let why = message_of(try_run("(require 'stray)", &env, &ctx).unwrap_err());
        assert!(why.contains("a ) that closes nothing"), "{why}");
        assert!(!why.contains("did not provide"), "{why}");
    }

    // ---------------- an init.lisp that fails ----------------

    #[test]
    fn an_error_in_init_lisp_lets_the_editor_start_and_says_so() {
        let (ctx, env) = editor();
        let sandbox = Sandbox::new("init-error");
        let dir = sandbox.file(
            "init.lisp",
            "(setq before-the-error t)\n(no-such-function)\n(setq after-the-error t)\n",
        );
        let init = dir.join("init.lisp");

        assert!(!crate::editor::boot::load_init(&ctx, &env, &init));

        assert_eq!(run("before-the-error", &env, &ctx), LispExp::t());
        assert!(
            try_run("after-the-error", &env, &ctx).is_err(),
            "stopped at the error, as Emacs does"
        );
        let said = ctx.get_echo_message();
        assert!(said.starts_with("init.lisp stopped at an error"), "{said}");
        assert!(said.contains("no-such-function"), "{said}");
        assert!(said.ends_with("M-x find-file to correct it"), "{said}");
        assert!(
            ctx.get_logs()
                .iter()
                .any(|line| line.contains(&init.display().to_string())),
            "the log names the file"
        );
    }

    /// Without a module, as when init.lisp stops at its first line, the keys
    /// written in Rust open the file, correct it and save it.
    #[test]
    fn the_keys_written_in_rust_are_enough_to_correct_init_lisp() {
        let (ctx, env) = editor();
        let sandbox = Sandbox::new("init-by-hand");
        let dir = sandbox.file("init.lisp", "(no-such-function)\n(setq kept t)x\n");
        let init = dir.join("init.lisp");
        assert!(!crate::editor::boot::load_init(&ctx, &env, &init));
        let press = |keys: &str| {
            for key in parse_key_sequence(keys).expect(keys) {
                ctx.handle_key_event(key, &env);
            }
        };
        let type_in = |text: &str| {
            for ch in text.chars() {
                ctx.handle_key_event(KeyEvent::new(KeyCode::Char(ch)), &env);
            }
        };
        let m_x = |command: &str| {
            press("M-x");
            type_in(command);
            press("<ret>");
        };

        m_x("find-file");
        // Whatever directory the prompt starts with goes first.
        for _ in 0..number(&run("(length (buffer-string))", &env, &ctx)) as usize {
            press("<backspace>");
        }
        type_in(&init.display().to_string());
        press("<ret>");
        // Read and written in the background, as a command does both.
        crate::tests::file_io_tests::settle(&ctx, &env);
        assert_eq!(ctx.get_current_buffer_name(), "init.lisp");

        press("C-<end> <up> <end> <backspace>");
        press("C-<home>");
        for _ in 0.."(no-such-function)".len() {
            press("<delete>");
        }
        type_in("(setq mended t)");
        press("<home> <right> <end> C-g");
        m_x("save-buffer");
        crate::tests::file_io_tests::settle(&ctx, &env);

        assert_eq!(
            std::fs::read_to_string(&init).expect("init.lisp"),
            "(setq mended t)\n(setq kept t)\n"
        );
        assert!(crate::editor::boot::load_init(&ctx, &env, &init));
    }

    /// Every one of them names a command, there with no module loaded, and
    /// gives way to a binding of init.lisp's.
    #[test]
    fn the_keys_written_in_rust_run_commands_and_can_be_changed() {
        let (ctx, env) = editor();
        let keys = [
            "<left>",
            "<right>",
            "<up>",
            "<down>",
            "<home>",
            "<end>",
            "C-<home>",
            "C-<end>",
            "<prior>",
            "<next>",
            "<ret>",
            "<tab>",
            "<backspace>",
            "<delete>",
            "C-g",
            "M-x",
        ];
        let target = |key: &str| {
            let keys = parse_key_sequence(key).expect(key);
            ctx.modes(|modes| modes.global_keymap().get(&keys).cloned())
        };
        for key in keys {
            let Some(LispExp::Form(form)) = target(key) else {
                panic!("{key} is not bound");
            };
            let Some(LispExp::Symbol(name)) = form.first() else {
                panic!("{key} runs no name");
            };
            assert_eq!(
                run(&format!("(commandp '{name})"), &env, &ctx),
                LispExp::t(),
                "{key} runs {name}"
            );
            run(&format!("(define-key nil \"{key}\" nil)"), &env, &ctx);
            assert!(target(key).is_none(), "{key} taken away");
        }
    }

    /// The card's case: a module init.lisp requires, which raises.
    #[test]
    fn a_failing_module_lets_the_editor_start_and_is_named_in_the_log() {
        let (ctx, env) = editor();
        let sandbox = Sandbox::new("init-module");
        let lisp = sandbox.file(
            "lisp/broken.lisp",
            "(no-such-function)\n(provide 'broken)\n",
        );
        let dir = sandbox.file("init.lisp", "(require 'broken)\n");
        set_path("lisp-path", &[&lisp], &env);

        assert!(!crate::editor::boot::load_init(
            &ctx,
            &env,
            &dir.join("init.lisp")
        ));

        assert!(ctx.get_echo_message().contains("no-such-function"));
        assert!(
            ctx.get_logs()
                .iter()
                .any(|line| line.contains("require broken")),
            "{:?}",
            ctx.get_logs()
        );
    }

    #[test]
    fn an_init_lisp_that_loads_says_nothing() {
        let (ctx, env) = editor();
        let sandbox = Sandbox::new("init-clean");
        let dir = sandbox.file("init.lisp", "(setq all-of-it t)\n");
        ctx.set_echo_message("");

        assert!(crate::editor::boot::load_init(
            &ctx,
            &env,
            &dir.join("init.lisp")
        ));

        assert_eq!(run("all-of-it", &env, &ctx), LispExp::t());
        assert_eq!(ctx.get_echo_message(), "");
    }

    /// A configuration directory whose name is not UTF-8, as a home directory
    /// can have on Unix, took the editor down with a panic before it started.
    #[cfg(unix)]
    #[test]
    fn an_init_lisp_whose_path_is_not_utf8_is_not_loaded_and_says_why() {
        use std::os::unix::ffi::OsStrExt;

        let (ctx, env) = editor();
        let sandbox = Sandbox::new("init-not-utf8");
        let dir = sandbox.0.join(std::ffi::OsStr::from_bytes(b"conf\xff"));
        let init = dir.join("init.lisp");
        // Where the file system takes such a name, a file is there to be
        // refused; where it does not, the path alone is enough.
        if std::fs::create_dir_all(&dir).is_ok() {
            let _ = std::fs::write(&init, "(setq evaluated-anyway t)\n");
        }

        assert!(!crate::editor::boot::load_init(&ctx, &env, &init));

        assert!(
            try_run("evaluated-anyway", &env, &ctx).is_err(),
            "none of it evaluated"
        );
        let said = ctx.get_echo_message();
        assert!(said.starts_with("init.lisp not loaded"), "{said}");
        assert!(said.contains("not valid UTF-8"), "{said}");
        assert!(
            ctx.get_logs()
                .iter()
                .any(|line| line.contains(&init.display().to_string())
                    && line.contains("not valid UTF-8")),
            "the log names the file and the reason: {:?}",
            ctx.get_logs()
        );
    }
}
