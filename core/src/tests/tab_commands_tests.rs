//! `tabs.lisp`, the commands and the keys of the tabs; Vim's `gt`, `gT` and
//! `:tab` commands; and the hook points a module sets to tie buffers, shells
//! and builds to its tabs: the hooks `listed-buffers-functions`,
//! `eshell-open-functions`, `compile-run-functions` and
//! `shell-command-run-functions`, asked until a function answers.
//!
//! Design: `doc/architettura-editor.typ, <agganci-tab>`.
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

    fn text(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> String {
        match run(src, env, ctx) {
            LispExp::String(text) => text.to_string(),
            other => panic!("{src} gave {other:?}, not a string"),
        }
    }

    /// The strings of the list SRC gives.
    fn strings(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> Vec<String> {
        run(src, env, ctx)
            .iter()
            .map(|item| match item {
                LispExp::String(text) => text.to_string(),
                other => panic!("{src} holds {other:?}, not a string"),
            })
            .collect()
    }

    /// The names of the tabs, in the order of the bar, the selected one
    /// between brackets.
    fn tabs(env: &Arc<Env<Ctx>>, ctx: &Ctx) -> String {
        strings(
            "(mapcar (lambda (tab)
                       (if (equal tab (selected-tab))
                           (concat \"[\" (tab-name tab) \"]\")
                           (tab-name tab)))
                     (tab-list))",
            env,
            ctx,
        )
        .join(" ")
    }

    fn load(modules: &[&str], env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        for module in modules {
            eval_str(&crate::tests::shipped::module_source(module), env, ctx)
                .unwrap_or_else(|why| panic!("loading {module}: {why:?}"));
        }
    }

    fn editor() -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        env.set_variable("frame-width".into(), LispExp::number(80.0));
        env.set_variable("frame-height".into(), LispExp::number(24.0));
        load(&["commands", "debug", "buffer-list", "tabs", "winner"], &env, &ctx);
        (ctx, env)
    }

    fn key(code: KeyCode, ctrl: bool, shift: bool, env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        ctx.handle_key_event(
            KeyEvent {
                code,
                modifiers: KeyModifiers {
                    ctrl,
                    alt: false,
                    shift,
                },
            },
            env,
        );
    }

    /// Types TYPED in the open prompt and presses Return.
    fn answer(typed: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        for c in typed.chars() {
            key(KeyCode::Char(c), false, false, env, ctx);
        }
        key(KeyCode::Enter, false, false, env, ctx);
    }

    // ----------------------------------------------------------------
    // The commands
    // ----------------------------------------------------------------

    #[test]
    fn winner_keeps_layout_changes_in_their_own_tab() {
        let (ctx, env) = editor();
        run("(split-window-right) (tab-new)", &env, &ctx);
        assert!(run("(winner-undo)", &env, &ctx).is_nil());
        run(
            r#"(split-window-below) (tab-select "1") (winner-undo)"#,
            &env,
            &ctx,
        );
        assert_eq!(ctx.window_count(), 1);
        run(r#"(tab-select "2")"#, &env, &ctx);
        assert_eq!(ctx.window_count(), 2);
        run("(winner-undo)", &env, &ctx);
        assert_eq!(ctx.window_count(), 1);
        run(r#"(tab-select "1") (winner-redo)"#, &env, &ctx);
        assert_eq!(ctx.window_count(), 2);
    }

    #[test]
    fn tab_next_and_tab_previous_go_round_the_ends() {
        let (ctx, env) = editor();
        run("(tab-new) (tab-new)", &env, &ctx);
        assert_eq!(tabs(&env, &ctx), "1 2 [3]");

        run("(tab-next)", &env, &ctx);
        assert_eq!(tabs(&env, &ctx), "[1] 2 3");
        run("(tab-previous)", &env, &ctx);
        assert_eq!(tabs(&env, &ctx), "1 2 [3]");
        run("(tab-next 2)", &env, &ctx);
        assert_eq!(tabs(&env, &ctx), "1 [2] 3");
        run("(tab-previous 4)", &env, &ctx);
        assert_eq!(tabs(&env, &ctx), "[1] 2 3");
        run("(tab-next -1)", &env, &ctx);
        assert_eq!(tabs(&env, &ctx), "1 2 [3]");
    }

    #[test]
    fn tab_close_other_keeps_the_selected_tab_and_every_buffer() {
        let (ctx, env) = editor();
        run(
            r#"(buffer-create "kept")
               (tab-new) (switch-to-buffer "kept")
               (tab-new) (tab-select "2")"#,
            &env,
            &ctx,
        );
        run("(tab-close-other)", &env, &ctx);
        assert_eq!(tabs(&env, &ctx), "[2]");
        assert!(strings("(all-buffer-names)", &env, &ctx).contains(&"kept".to_string()));
    }

    #[test]
    fn tab_switch_offers_the_other_tabs_the_most_recent_first_and_return_goes_back() {
        let (ctx, env) = editor();
        run(r#"(tab-new "a") (tab-new "b")"#, &env, &ctx);
        run("(tab-switch)", &env, &ctx);
        assert_eq!(
            strings(r#"(minibuffer-candidates "")"#, &env, &ctx),
            ["a", "1"]
        );
        answer("", &env, &ctx);
        assert_eq!(tabs(&env, &ctx), "1 [a] b");
    }

    #[test]
    fn tab_switch_selects_a_tab_by_name_or_makes_one() {
        let (ctx, env) = editor();
        run(r#"(tab-new "work")"#, &env, &ctx);
        run("(tab-switch)", &env, &ctx);
        answer("1", &env, &ctx);
        assert_eq!(tabs(&env, &ctx), "[1] work");
        run("(tab-switch)", &env, &ctx);
        answer("notes", &env, &ctx);
        assert_eq!(tabs(&env, &ctx), "1 [notes] work");
    }

    #[test]
    fn switch_to_buffer_other_tab_shows_the_buffer_in_a_new_tab() {
        let (ctx, env) = editor();
        let first = text("(current-buffer)", &env, &ctx);
        run(r#"(buffer-create "notes")"#, &env, &ctx);
        run("(switch-to-buffer-other-tab)", &env, &ctx);
        answer("notes", &env, &ctx);
        assert_eq!(tabs(&env, &ctx), "1 [2]");
        assert_eq!(text("(current-buffer)", &env, &ctx), "notes");
        run(r#"(tab-select "1")"#, &env, &ctx);
        assert_eq!(text("(current-buffer)", &env, &ctx), first);
    }

    #[test]
    fn the_keys_of_the_tabs_run_their_commands() {
        let (ctx, env) = editor();
        // C-x t 2
        key(KeyCode::Char('x'), true, false, &env, &ctx);
        key(KeyCode::Char('t'), false, false, &env, &ctx);
        key(KeyCode::Char('2'), false, false, &env, &ctx);
        assert_eq!(tabs(&env, &ctx), "1 [2]");
        key(KeyCode::Tab, true, false, &env, &ctx);
        assert_eq!(tabs(&env, &ctx), "[1] 2");
        key(KeyCode::Tab, true, true, &env, &ctx);
        assert_eq!(tabs(&env, &ctx), "1 [2]");
        // C-x t O
        key(KeyCode::Char('x'), true, false, &env, &ctx);
        key(KeyCode::Char('t'), false, false, &env, &ctx);
        key(KeyCode::Char('O'), false, false, &env, &ctx);
        assert_eq!(tabs(&env, &ctx), "[1] 2");
    }

    // ----------------------------------------------------------------
    // listed-buffers-functions
    // ----------------------------------------------------------------

    /// An editor with buffers alpha, beta and gamma, and a function that
    /// lists the first two and counts how often it is asked.
    fn listing_editor() -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = editor();
        run(
            r#"(buffer-create "alpha") (buffer-create "beta") (buffer-create "gamma")
               (setq asked 0)
               (defun probe-listed () (setq asked (+ asked 1)) (list "alpha" "beta"))
               (add-hook nil "listed-buffers-functions" 'probe-listed)"#,
            &env,
            &ctx,
        );
        (ctx, env)
    }

    #[test]
    fn without_a_function_every_buffer_is_listed() {
        let (ctx, env) = editor();
        run(r#"(buffer-create "alpha")"#, &env, &ctx);
        assert_eq!(
            strings("(listed-buffer-names)", &env, &ctx),
            strings("(all-buffer-names)", &env, &ctx)
        );
        assert_eq!(
            run("(listed-other-buffer)", &env, &ctx),
            run("(other-buffer)", &env, &ctx)
        );
    }

    #[test]
    fn the_first_function_that_answers_decides_what_is_listed() {
        // Two modules on the hook no longer chain by hand: one that has no
        // opinion answers nil, and the next is asked.
        let (ctx, env) = editor();
        run(
            r#"(buffer-create "alpha") (buffer-create "beta")
               (setq asked nil)
               (defun probe-silent () (setq asked (cons 'silent asked)) nil)
               (defun probe-alpha () (setq asked (cons 'alpha asked)) (list "alpha"))
               (defun probe-beta () (setq asked (cons 'beta asked)) (list "beta"))
               (add-hook nil "listed-buffers-functions" 'probe-silent)
               (add-hook nil "listed-buffers-functions" 'probe-alpha)
               (add-hook nil "listed-buffers-functions" 'probe-beta)"#,
            &env,
            &ctx,
        );
        assert_eq!(strings("(listed-buffer-names)", &env, &ctx), ["alpha"]);
        assert_eq!(run("asked", &env, &ctx), run("'(alpha silent)", &env, &ctx));
    }

    #[test]
    fn c_x_b_offers_the_listed_buffers_and_with_c_u_every_one() {
        let (ctx, env) = listing_editor();
        run("(switch-to-buffer-prompt)", &env, &ctx);
        assert_eq!(
            strings(r#"(minibuffer-candidates "")"#, &env, &ctx),
            ["alpha", "beta"]
        );
        run("(minibuffer-cancel)", &env, &ctx);

        run("(switch-to-buffer-prompt t)", &env, &ctx);
        let every = strings(r#"(minibuffer-candidates "")"#, &env, &ctx);
        assert!(every.contains(&"gamma".to_string()), "{every:?}");
        run("(minibuffer-cancel)", &env, &ctx);
    }

    #[test]
    fn the_c_x_b_prompt_asks_for_the_list_once() {
        let (ctx, env) = listing_editor();
        run("(switch-to-buffer-prompt)", &env, &ctx);
        for typed in ["a", "al", "b", ""] {
            run(&format!(r#"(minibuffer-candidates "{typed}")"#), &env, &ctx);
        }
        run("(minibuffer-cancel)", &env, &ctx);
        assert_eq!(run("asked", &env, &ctx), LispExp::number(1.0));
    }

    #[test]
    fn the_default_is_the_most_recent_listed_buffer_but_the_current() {
        let (ctx, env) = listing_editor();
        run(
            r#"(switch-to-buffer "beta") (switch-to-buffer "gamma")
               (switch-to-buffer "alpha")"#,
            &env,
            &ctx,
        );
        assert_eq!(text("(listed-other-buffer)", &env, &ctx), "beta");
        run("(switch-to-buffer-prompt)", &env, &ctx);
        answer("", &env, &ctx);
        assert_eq!(text("(current-buffer)", &env, &ctx), "beta");
    }

    #[test]
    fn the_default_is_found_past_many_recent_buffers_not_listed() {
        // As in a tab of a project after working in another project's: the
        // most recent buffers are not listed, and those that are come after
        // them. The answer is the same, and costs the two lists, not their
        // product.
        let (ctx, env) = editor();
        run(
            r#"(setq listed nil)
               (dotimes (i 300)
                 (let ((name (format "mine-%s" i)))
                   (buffer-create name) (switch-to-buffer name)
                   (setq listed (cons name listed))))
               (dotimes (i 300)
                 (let ((name (format "other-%s" i)))
                   (buffer-create name) (switch-to-buffer name)))
               (defun probe-listed () listed)
               (add-hook nil "listed-buffers-functions" 'probe-listed)"#,
            &env,
            &ctx,
        );
        let fuel = ctx.fuel_meter();
        let (found, spent) = risp::measure(&fuel, || text("(listed-other-buffer)", &env, &ctx));
        assert_eq!(found, "mine-299");
        assert!(spent < 30_000, "{spent} units for 600 buffers");
    }

    #[test]
    fn the_buffer_list_shows_the_listed_buffers() {
        let (ctx, env) = listing_editor();
        run("(buffer-list)", &env, &ctx);
        let listing = text(
            r#"(with-current-buffer "*Buffer List*" (lambda () (buffer-string)))"#,
            &env,
            &ctx,
        );
        assert!(
            listing.contains("alpha") && listing.contains("beta"),
            "{listing}"
        );
        assert!(!listing.contains("gamma"), "{listing}");
    }

    #[test]
    fn the_completion_sources_offer_the_listed_buffers_and_their_words() {
        let (ctx, env) = listing_editor();
        load(&["completion-at-point"], &env, &ctx);
        run(
            r#"(with-current-buffer "alpha" (lambda () (insert "abacus")))
               (with-current-buffer "gamma" (lambda () (insert "abandon")))
               (insert "ab")"#,
            &env,
            &ctx,
        );
        let words = strings("(mapcar 'car (nth 2 (capf-buffer-words)))", &env, &ctx);
        assert!(words.contains(&"abacus".to_string()), "{words:?}");
        assert!(!words.contains(&"abandon".to_string()), "{words:?}");

        run(r#"(insert " al")"#, &env, &ctx);
        let names = strings("(mapcar 'car (nth 2 (capf-buffer-names)))", &env, &ctx);
        assert_eq!(names, ["alpha", "beta"]);
    }

    #[test]
    fn the_buffers_menu_offers_the_listed_buffers() {
        let (ctx, env) = listing_editor();
        load(&["menus"], &env, &ctx);
        assert_eq!(
            strings("(mapcar 'car (menus--buffer-entries))", &env, &ctx),
            ["alpha", "beta"]
        );
    }

    // ----------------------------------------------------------------
    // eshell-open-functions, compile-run-functions, shell-command-run-functions
    // ----------------------------------------------------------------

    fn eshell_editor() -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = editor();
        load(&["completion-at-point", "remote", "eshell"], &env, &ctx);
        run("(setq eshell-history-save nil) (setq asked 0)", &env, &ctx);
        (ctx, env)
    }

    #[test]
    fn eshell_answers_what_its_function_opened_and_opens_nothing_more() {
        let (ctx, env) = eshell_editor();
        run(
            r#"(defun probe-open () (setq asked (+ asked 1)) "*my-shell*")
               (add-hook nil "eshell-open-functions" 'probe-open)"#,
            &env,
            &ctx,
        );
        assert_eq!(text("(eshell)", &env, &ctx), "*my-shell*");
        assert_eq!(run("asked", &env, &ctx), LispExp::number(1.0));
        assert!(!strings("(all-buffer-names)", &env, &ctx).contains(&"*eshell*".to_string()));
    }

    #[cfg(unix)]
    #[test]
    fn eshell_opens_its_own_shell_when_the_function_answers_nil() {
        let (ctx, env) = eshell_editor();
        run(
            r#"(setq eshell-shell 'sh)
               (defun probe-open () (setq asked (+ asked 1)) nil)
               (add-hook nil "eshell-open-functions" 'probe-open)"#,
            &env,
            &ctx,
        );
        assert_eq!(text("(eshell)", &env, &ctx), "*eshell*");
        assert_eq!(run("asked", &env, &ctx), LispExp::number(1.0));
        run(r#"(process-stop "*eshell*")"#, &env, &ctx);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while run(r#"(eshell-process "*eshell*")"#, &env, &ctx).is_truthy() {
            assert!(
                std::time::Instant::now() < deadline,
                "the shell did not stop"
            );
            if !ctx.tick(&env) {
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        }
    }

    fn compile_editor() -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = editor();
        load(&["shell", "compile"], &env, &ctx);
        run(
            r#"(setq asked nil)
               (defun probe-run (command) (setq asked command) "*elsewhere*")
               (add-hook nil "compile-run-functions" 'probe-run)"#,
            &env,
            &ctx,
        );
        (ctx, env)
    }

    #[test]
    fn compile_answers_where_its_function_ran_the_command_and_runs_nothing() {
        let (ctx, env) = compile_editor();
        assert_eq!(text(r#"(compile "echo hi")"#, &env, &ctx), "*elsewhere*");
        assert_eq!(text("asked", &env, &ctx), "echo hi");
        assert_eq!(ctx.shell_commands_running(), 0);
        assert!(run("compilation--buffer", &env, &ctx).is_nil());
    }

    #[cfg(unix)]
    #[test]
    fn compile_with_a_buffer_does_not_ask_its_function() {
        let (ctx, env) = compile_editor();
        assert_eq!(text(r#"(compile "true" "*mine*")"#, &env, &ctx), "*mine*");
        assert!(run("asked", &env, &ctx).is_nil());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while ctx.shell_commands_running() > 0 {
            assert!(
                std::time::Instant::now() < deadline,
                "the build did not end"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    fn shell_editor() -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = editor();
        load(&["shell"], &env, &ctx);
        run(
            r#"(setq asked nil)
               (defun probe-run (command) (setq asked command) "*elsewhere*")
               (add-hook nil "shell-command-run-functions" 'probe-run)"#,
            &env,
            &ctx,
        );
        (ctx, env)
    }

    #[test]
    fn shell_command_answers_where_its_function_ran_the_command_and_runs_nothing() {
        let (ctx, env) = shell_editor();
        assert_eq!(
            text(r#"(shell-command "echo hi")"#, &env, &ctx),
            "*elsewhere*"
        );
        assert_eq!(text("asked", &env, &ctx), "echo hi");
        assert_eq!(ctx.shell_commands_running(), 0);
    }

    #[cfg(unix)]
    #[test]
    fn shell_command_with_a_buffer_does_not_ask_its_function() {
        let (ctx, env) = shell_editor();
        assert_eq!(
            text(r#"(shell-command "true" "*mine*")"#, &env, &ctx),
            "*mine*"
        );
        assert!(run("asked", &env, &ctx).is_nil());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while ctx.shell_commands_running() > 0 {
            assert!(
                std::time::Instant::now() < deadline,
                "the command did not end"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    // ----------------------------------------------------------------
    // Vim
    // ----------------------------------------------------------------

    fn vim_editor() -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        env.set_variable("frame-width".into(), LispExp::number(80.0));
        env.set_variable("frame-height".into(), LispExp::number(24.0));
        load(
            &[
                "commands",
                "debug",
                "common-keymaps",
                "display-line-numbers",
                "vim",
            ],
            &env,
            &ctx,
        );
        run(
            "(vim-mode t) (tab-new) (tab-new) (tab-select \"1\")",
            &env,
            &ctx,
        );
        (ctx, env)
    }

    fn vim_keys(typed: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        for c in typed.chars() {
            key(KeyCode::Char(c), false, false, env, ctx);
        }
        assert!(
            !ctx.get_logs().iter().any(|line| line.contains("Vim: ")),
            "Vim error: {:?}",
            ctx.get_logs()
        );
    }

    fn ex(command: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        vim_keys(":", env, ctx);
        answer(command, env, ctx);
    }

    #[test]
    fn gt_and_capital_gt_go_along_the_tabs_and_a_count_names_one() {
        let (ctx, env) = vim_editor();
        assert_eq!(tabs(&env, &ctx), "[1] 2 3");
        vim_keys("gt", &env, &ctx);
        assert_eq!(tabs(&env, &ctx), "1 [2] 3");
        vim_keys("gT", &env, &ctx);
        vim_keys("gT", &env, &ctx);
        assert_eq!(tabs(&env, &ctx), "1 2 [3]");
        vim_keys("1gt", &env, &ctx);
        assert_eq!(tabs(&env, &ctx), "[1] 2 3");
        vim_keys("2gT", &env, &ctx);
        assert_eq!(tabs(&env, &ctx), "1 [2] 3");
    }

    #[test]
    fn the_ex_commands_of_the_tabs() {
        let (ctx, env) = vim_editor();
        ex("tabnext", &env, &ctx);
        assert_eq!(tabs(&env, &ctx), "1 [2] 3");
        ex("tabp", &env, &ctx);
        assert_eq!(tabs(&env, &ctx), "[1] 2 3");
        ex("tabn 3", &env, &ctx);
        assert_eq!(tabs(&env, &ctx), "1 2 [3]");
        ex("tabprevious 2", &env, &ctx);
        assert_eq!(tabs(&env, &ctx), "[1] 2 3");
        ex("tabnew", &env, &ctx);
        assert_eq!(tabs(&env, &ctx), "1 [4] 2 3");
        ex("tabc", &env, &ctx);
        assert_eq!(tabs(&env, &ctx), "[1] 2 3");
    }
}
