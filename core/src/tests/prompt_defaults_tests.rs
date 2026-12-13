//! A prompt's DEFAULT, REQUIRE-MATCH and INITIAL, from `minibuffer-read` to
//! the commands that use them: C-x b, M-x, C-x k and C-x C-f.
//!
//! User manual: the `minibuffer` and `buffers` pages.
#[cfg(test)]
mod tests {
    use crate::buffer::gap_buffer::GapBuffer;
    use crate::editor::{EditorState, create_global_env};
    use crate::input::{KeyCode, KeyEvent, KeyModifiers};
    use risp::{Env, EvalError, LispExp, Parser, eval};
    use std::sync::Arc;

    type Ctx = EditorState<GapBuffer>;

    const PROMPT: &str = "*Minibuffer*";

    fn eval_str(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> Result<LispExp<Ctx>, EvalError<Ctx>> {
        let ast = Parser::new(&format!("(progn {src})"))
            .next()
            .expect("test source must parse");
        eval(&ast, env.clone(), ctx)
    }

    fn run(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> LispExp<Ctx> {
        eval_str(src, env, ctx).unwrap_or_else(|why| panic!("evaluating {src}: {why:?}"))
    }

    fn text(exp: &LispExp<Ctx>) -> String {
        match exp {
            LispExp::String(text) => text.to_string(),
            other => format!("{other:?}"),
        }
    }

    fn booted() -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        env.set_variable("frame-width".into(), LispExp::number(80.0));
        env.set_variable("frame-height".into(), LispExp::number(24.0));
        crate::tests::shipped::load_default_modules(&env, &ctx);
        (ctx, env)
    }

    fn key(ctx: &Ctx, env: &Arc<Env<Ctx>>, code: KeyCode, ctrl: bool, alt: bool) {
        ctx.handle_key_event(
            KeyEvent {
                code,
                modifiers: KeyModifiers {
                    ctrl,
                    alt,
                    ..Default::default()
                },
            },
            env,
        );
        crate::tests::file_io_tests::settle(ctx, env);
    }

    fn type_text(ctx: &Ctx, env: &Arc<Env<Ctx>>, typed: &str) {
        for c in typed.chars() {
            key(ctx, env, KeyCode::Char(c), false, false);
        }
    }

    fn ret(ctx: &Ctx, env: &Arc<Env<Ctx>>) {
        key(ctx, env, KeyCode::Enter, false, false);
    }

    /// C-x followed by C (with Control when CTRL).
    fn c_x(ctx: &Ctx, env: &Arc<Env<Ctx>>, c: char, ctrl: bool) {
        key(ctx, env, KeyCode::Char('x'), true, false);
        key(ctx, env, KeyCode::Char(c), ctrl, false);
    }

    fn meta_x(ctx: &Ctx, env: &Arc<Env<Ctx>>) {
        key(ctx, env, KeyCode::Char('x'), false, true);
    }

    fn prompt_open(ctx: &Ctx) -> bool {
        ctx.has_buffer(PROMPT)
    }

    fn prompt_text(ctx: &Ctx) -> String {
        ctx.with_buffer(PROMPT, |buf| buf.text.to_string())
            .expect("a prompt must be open")
    }

    fn prompt_title(ctx: &Ctx, env: &Arc<Env<Ctx>>) -> String {
        ctx.snapshot(env, 80, 24)
            .views
            .iter()
            .find(|view| view.buffer_name == PROMPT)
            .expect("a prompt must be open")
            .title
            .clone()
            .expect("the prompt must be titled")
    }

    fn current(env: &Arc<Env<Ctx>>, ctx: &Ctx) -> String {
        text(&run("(current-buffer)", env, ctx))
    }

    /// An editor in which a.txt, then b.txt, was current: b.txt is current,
    /// and a.txt the buffer used before it.
    fn two_buffers() -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = booted();
        run(
            r#"(buffer-create "a.txt") (buffer-create "b.txt")
               (switch-to-buffer "a.txt") (switch-to-buffer "b.txt")"#,
            &env,
            &ctx,
        );
        (ctx, env)
    }

    struct Sandbox(std::path::PathBuf);

    impl Sandbox {
        fn new(name: &str) -> Self {
            let root = std::env::temp_dir().join(format!(
                "rsedit-pd-{}-{name}-{:?}",
                std::process::id(),
                std::thread::current().id()
            ));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(&root).expect("sandbox");
            Sandbox(root.canonicalize().expect("sandbox path"))
        }
        fn join(&self, relative: &str) -> String {
            self.0.join(relative).display().to_string()
        }
    }

    impl Drop for Sandbox {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    // ----------------------------------------------------------------
    // minibuffer-read
    // ----------------------------------------------------------------

    #[test]
    fn the_default_is_in_the_title_and_answers_an_empty_return() {
        let (ctx, env) = booted();
        run(
            r#"(setq got nil)
               (minibuffer-read "Name:" (lambda (s) (setq got s)) nil nil :default "Ada")"#,
            &env,
            &ctx,
        );
        assert_eq!(prompt_title(&ctx, &env), "Name (default Ada):");
        ret(&ctx, &env);
        assert!(!prompt_open(&ctx));
        assert_eq!(text(&run("got", &env, &ctx)), "Ada");
        // Filed under the prompt, not under its title with the default.
        assert_eq!(
            text(&run(r#"(car (minibuffer-history "Name:"))"#, &env, &ctx)),
            "Ada"
        );
    }

    #[test]
    fn a_typed_answer_wins_over_the_default() {
        let (ctx, env) = booted();
        run(
            r#"(setq got nil)
               (minibuffer-read "Name:" (lambda (s) (setq got s)) nil nil :default "Ada")"#,
            &env,
            &ctx,
        );
        type_text(&ctx, &env, "Bob");
        ret(&ctx, &env);
        assert_eq!(text(&run("got", &env, &ctx)), "Bob");
    }

    #[test]
    fn the_initial_text_is_in_the_prompt_when_it_opens() {
        let (ctx, env) = booted();
        run(
            r#"(setq got nil)
               (minibuffer-read "Path:" (lambda (s) (setq got s)) nil nil :initial "/srv/")"#,
            &env,
            &ctx,
        );
        assert_eq!(prompt_text(&ctx), "/srv/");
        assert_eq!(prompt_title(&ctx, &env), "Path:");
        type_text(&ctx, &env, "www");
        ret(&ctx, &env);
        assert_eq!(text(&run("got", &env, &ctx)), "/srv/www");
    }

    #[test]
    fn require_match_keeps_the_prompt_open_for_no_candidate() {
        let (ctx, env) = booted();
        run(
            r#"(setq got nil)
               (minibuffer-read "Fruit:" (lambda (s) (setq got s))
                                (lambda (s) '("apple" "apricot" "banana")) nil
                                :require-match t)"#,
            &env,
            &ctx,
        );
        type_text(&ctx, &env, "cherry");
        ret(&ctx, &env);
        assert!(prompt_open(&ctx), "a text that is no candidate closed it");
        assert_eq!(ctx.get_echo_message(), "[No match]");
        assert_eq!(prompt_text(&ctx), "cherry");
        assert!(run("got", &env, &ctx).is_nil());
        assert!(run(r#"(minibuffer-history "Fruit:")"#, &env, &ctx).is_nil());
    }

    #[test]
    fn require_match_completes_the_one_candidate_begun_and_waits_on_several() {
        let (ctx, env) = booted();
        run(
            r#"(setq got nil)
               (minibuffer-read "Fruit:" (lambda (s) (setq got s))
                                (lambda (s) '("apple" "apricot" "banana")) nil
                                :require-match t)"#,
            &env,
            &ctx,
        );
        type_text(&ctx, &env, "ap");
        ret(&ctx, &env);
        assert!(
            prompt_open(&ctx),
            "a text several candidates begin closed it"
        );
        assert_eq!(ctx.get_echo_message(), "[Incomplete]");
        type_text(&ctx, &env, "r");
        ret(&ctx, &env);
        assert!(!prompt_open(&ctx));
        assert_eq!(text(&run("got", &env, &ctx)), "apricot");
    }

    #[test]
    fn the_floating_prompt_and_a_reader_of_four_get_them_too() {
        for reader in ["floating-minibuffer-prompt", "my-reader"] {
            let (ctx, env) = booted();
            run(
                &format!(
                    r#"(defun my-reader (prompt on-confirm on-change on-cancel)
                         (default-minibuffer-prompt prompt on-confirm on-change on-cancel))
                       (setq *minibuffer-read-function* '{reader})
                       (setq got nil)
                       (minibuffer-read "Q:" (lambda (s) (setq got s)) nil nil
                                        :default "d" :initial "abc" :category 'fruit)"#
                ),
                &env,
                &ctx,
            );
            assert_eq!(prompt_title(&ctx, &env), "Q (default d):", "{reader}");
            assert_eq!(prompt_text(&ctx), "abc", "{reader}");
            assert!(run("(eq (buffer-get 'completion-category) 'fruit)", &env, &ctx).is_truthy());
            run("(minibuffer-choose-completion \"\")", &env, &ctx);
            ret(&ctx, &env);
            assert_eq!(text(&run("got", &env, &ctx)), "d", "{reader}");
            assert_eq!(
                text(&run(r#"(car (minibuffer-history "Q:"))"#, &env, &ctx)),
                "d",
                "{reader}"
            );
        }
    }

    #[test]
    fn a_default_that_is_no_string_is_refused_and_opens_nothing() {
        let (ctx, env) = booted();
        assert!(eval_str(r#"(minibuffer-read "Q:" 'ignore :default 3)"#, &env, &ctx).is_err());
        assert!(!prompt_open(&ctx));
    }

    #[test]
    fn the_next_prompt_has_no_default_of_the_last() {
        let (ctx, env) = booted();
        run(
            r#"(setq got nil)
               (minibuffer-read "A:" 'ignore nil nil :default "x" :require-match t)"#,
            &env,
            &ctx,
        );
        run("(minibuffer-cancel)", &env, &ctx);
        run(
            r#"(minibuffer-read "B:" (lambda (s) (setq got s)) nil nil)"#,
            &env,
            &ctx,
        );
        assert_eq!(prompt_title(&ctx, &env), "B:");
        ret(&ctx, &env);
        assert_eq!(text(&run("got", &env, &ctx)), "");
    }

    // ----------------------------------------------------------------
    // C-x b
    // ----------------------------------------------------------------

    #[test]
    fn other_buffer_is_the_one_used_before() {
        let (ctx, env) = two_buffers();
        assert_eq!(text(&run("(other-buffer)", &env, &ctx)), "a.txt");
        assert_eq!(text(&run(r#"(other-buffer "a.txt")"#, &env, &ctx)), "b.txt");
    }

    #[test]
    fn c_x_b_return_goes_back_to_the_buffer_before() {
        let (ctx, env) = two_buffers();
        c_x(&ctx, &env, 'b', false);
        assert_eq!(
            prompt_title(&ctx, &env),
            "Switch to buffer (default a.txt):"
        );
        assert!(run("(eq (buffer-get 'completion-category) 'buffer)", &env, &ctx).is_truthy());
        ret(&ctx, &env);
        assert!(!prompt_open(&ctx));
        assert_eq!(current(&env, &ctx), "a.txt");
        // And again, back where it started.
        c_x(&ctx, &env, 'b', false);
        ret(&ctx, &env);
        assert_eq!(current(&env, &ctx), "b.txt");
    }

    #[test]
    fn c_x_b_with_a_new_name_makes_the_buffer() {
        let (ctx, env) = two_buffers();
        c_x(&ctx, &env, 'b', false);
        type_text(&ctx, &env, "fresh");
        ret(&ctx, &env);
        assert!(!prompt_open(&ctx));
        assert!(ctx.has_buffer("fresh"));
        assert_eq!(current(&env, &ctx), "fresh");
    }

    // ----------------------------------------------------------------
    // M-x
    // ----------------------------------------------------------------

    #[test]
    fn m_x_completes_a_name_one_command_begins() {
        let (ctx, env) = booted();
        meta_x(&ctx, &env);
        assert!(
            run(
                "(eq (buffer-get 'completion-category) 'command)",
                &env,
                &ctx
            )
            .is_truthy()
        );
        type_text(&ctx, &env, "goto-li");
        ret(&ctx, &env);
        // goto-line runs, and asks for its line.
        assert_eq!(text(&run("(pending-command)", &env, &ctx)), "goto-line");
        assert_eq!(prompt_title(&ctx, &env), "Goto line: ");
        assert_eq!(
            text(&run(r#"(car (minibuffer-history "M-x"))"#, &env, &ctx)),
            "goto-line"
        );
        run("(minibuffer-cancel)", &env, &ctx);
    }

    #[test]
    fn m_x_stays_open_for_a_name_that_is_no_command() {
        let (ctx, env) = booted();
        meta_x(&ctx, &env);
        type_text(&ctx, &env, "no-such-command-at-all");
        ret(&ctx, &env);
        assert!(prompt_open(&ctx), "M-x closed on a name that is no command");
        assert_eq!(prompt_text(&ctx), "no-such-command-at-all");
        assert_eq!(ctx.get_echo_message(), "[No match]");
        run("(minibuffer-cancel)", &env, &ctx);
    }

    #[test]
    fn m_x_runs_a_whole_name() {
        let (ctx, env) = booted();
        run(r#"(insert "one\ntwo")"#, &env, &ctx);
        meta_x(&ctx, &env);
        type_text(&ctx, &env, "beginning-of-buffer");
        ret(&ctx, &env);
        assert!(!prompt_open(&ctx));
        assert_eq!(run("(point)", &env, &ctx), LispExp::number(0.0));
    }

    // ----------------------------------------------------------------
    // C-x k
    // ----------------------------------------------------------------

    #[test]
    fn c_x_k_shows_its_default_and_return_kills_the_current_buffer() {
        let (ctx, env) = two_buffers();
        c_x(&ctx, &env, 'k', false);
        assert_eq!(prompt_title(&ctx, &env), "Kill buffer (default b.txt): ");
        ret(&ctx, &env);
        assert!(!prompt_open(&ctx));
        assert!(!ctx.has_buffer("b.txt"));
        assert!(ctx.has_buffer("a.txt"));
    }

    // ----------------------------------------------------------------
    // C-x C-f
    // ----------------------------------------------------------------

    #[test]
    fn c_x_c_f_begins_with_the_directory_of_the_buffer() {
        let sandbox = Sandbox::new("initial");
        let (ctx, env) = booted();
        run(
            &format!(r#"(find-file "{}")"#, sandbox.join("one.txt")),
            &env,
            &ctx,
        );
        crate::tests::file_io_tests::settle(&ctx, &env);
        c_x(&ctx, &env, 'f', true);
        assert_eq!(
            prompt_text(&ctx),
            format!("{}{}", sandbox.0.display(), std::path::MAIN_SEPARATOR)
        );
        assert_eq!(prompt_title(&ctx, &env), "Find file: ");
        type_text(&ctx, &env, "two.txt");
        ret(&ctx, &env);
        assert!(!prompt_open(&ctx));
        assert_eq!(
            text(&run("(buffer-file-name)", &env, &ctx)),
            sandbox.join("two.txt")
        );
    }

    #[cfg(unix)]
    #[test]
    fn c_x_c_f_reads_a_slash_after_the_directory_as_a_name_from_the_root() {
        let sandbox = Sandbox::new("fresh");
        let elsewhere = Sandbox::new("elsewhere");
        let (ctx, env) = booted();
        run(
            &format!(r#"(find-file "{}")"#, sandbox.join("one.txt")),
            &env,
            &ctx,
        );
        crate::tests::file_io_tests::settle(&ctx, &env);
        c_x(&ctx, &env, 'f', true);
        type_text(&ctx, &env, &elsewhere.join("three.txt"));
        assert!(prompt_text(&ctx).contains("//"));
        ret(&ctx, &env);
        assert_eq!(
            text(&run("(buffer-file-name)", &env, &ctx)),
            elsewhere.join("three.txt")
        );
    }
}
