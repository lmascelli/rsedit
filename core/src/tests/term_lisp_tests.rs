//! `term.lisp`: M-x term and term-mode's keys, C-c C-c and the keys left to
//! the editor; what the module does with a terminal's events, the title, the
//! directory, the calls of OSC 51 and the clipboard asked for; the copy's
//! prompts and links. Real programs on Unix, waited for by polling, within a
//! deadline.
//!
//! Design: `doc/architettura-editor.typ, <mod-term>`.
#[cfg(all(test, unix))]
mod tests {
    use crate::buffer::gap_buffer::GapBuffer;
    use crate::editor::{EditorState, create_global_env};
    use crate::input::{KeyCode, KeyEvent, KeyModifiers};
    use risp::{Env, LispExp, Parser, eval};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    type Ctx = EditorState<GapBuffer>;

    /// How long a program may take to say what it is waited for.
    const DEADLINE: Duration = Duration::from_secs(20);

    fn run(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> LispExp<Ctx> {
        let ast = Parser::new(&format!("(progn {src})"))
            .next()
            .expect("test source must parse");
        let _command = ctx.begin_command();
        eval(&ast, env.clone(), ctx).unwrap_or_else(|why| panic!("evaluating {src}: {why:?}"))
    }

    /// An editor with the module.
    fn editor() -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        for source in [
            include_str!("../../lisp/base/commands.lisp"),
            include_str!("../../lisp/base/debug.lisp"),
            include_str!("../../lisp/features/term.lisp"),
        ] {
            run(source, &env, &ctx);
        }
        (ctx, env)
    }

    /// TEXT as a Lisp string literal.
    fn quoted(text: &str) -> String {
        format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
    }

    /// Opens a terminal as M-x term does, running PROGRAM with ARGS, and
    /// returns its name.
    fn open(program: &str, args: &[&str], env: &Arc<Env<Ctx>>, ctx: &Ctx) -> String {
        let args: Vec<String> = args.iter().map(|arg| quoted(arg)).collect();
        let name = run(
            &format!(
                "(term--open '(test :program {} :args ({})))",
                quoted(program),
                args.join(" ")
            ),
            env,
            ctx,
        );
        let LispExp::String(name) = name else {
            panic!("{program} did not start: {name:?}");
        };
        name.to_string()
    }

    /// The rows of the terminal NAME's screen, without their spaces at the
    /// end.
    fn rows(ctx: &Ctx, name: &str) -> Vec<String> {
        let term = ctx.terminal(name).expect("the terminal");
        let screen = term.console.screen();
        let grid = screen.grid();
        (0..grid.rows())
            .map(|row| grid.row(row).text().trim_end().to_string())
            .collect()
    }

    /// Waits until a row of the terminal NAME is ROW, or gives up.
    fn shows(ctx: &Ctx, name: &str, row: &str) {
        let deadline = Instant::now() + DEADLINE;
        while !rows(ctx, name).iter().any(|shown| shown == row) {
            assert!(
                Instant::now() < deadline,
                "{row:?} did not show; the screen is {:#?}",
                rows(ctx, name)
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Runs the host's ticks until CONDITION, a Lisp form, is true, or gives
    /// up.
    fn tick_until(condition: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        let deadline = Instant::now() + DEADLINE;
        while !run(condition, env, ctx).is_truthy() {
            assert!(Instant::now() < deadline, "{condition} did not come true");
            if !ctx.tick(env) {
                std::thread::sleep(Duration::from_millis(2));
            }
        }
    }

    /// Stops the terminal NAME and waits until its program has ended.
    fn stop(name: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        tick_until(&format!("(not (term-stop {name:?}))"), env, ctx);
    }

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code)
    }

    fn ctrl(c: char) -> KeyEvent {
        KeyEvent {
            code: KeyCode::Char(c),
            modifiers: KeyModifiers {
                ctrl: true,
                ..KeyModifiers::default()
            },
        }
    }

    #[test]
    fn m_x_term_opens_a_buffer_of_the_terminal_role_and_shows_it() {
        let (ctx, env) = editor();
        assert_eq!(
            run("(term)", &env, &ctx),
            LispExp::string("*term*".to_string())
        );
        assert_eq!(
            run(r#"(buffer-role "*term*")"#, &env, &ctx),
            LispExp::symbol("terminal".to_string())
        );
        assert_eq!(
            run("(current-buffer)", &env, &ctx),
            LispExp::string("*term*".to_string())
        );
        stop("*term*", &env, &ctx);
    }

    #[test]
    fn c_c_c_c_sends_the_byte_of_c_c_to_the_program() {
        let (ctx, env) = editor();
        let name = open(
            "sh",
            &[
                "-c",
                "stty -isig -icanon -echo; echo ready; dd bs=1 count=1 2>/dev/null | od -An -tx1",
            ],
            &env,
            &ctx,
        );
        shows(&ctx, &name, "ready");
        ctx.handle_key_event(ctrl('c'), &env);
        ctx.handle_key_event(ctrl('c'), &env);
        shows(&ctx, &name, " 03");
    }

    #[test]
    fn c_x_b_stays_with_the_editor_and_never_reaches_the_program() {
        let (ctx, env) = editor();
        run(
            "(defvar pressed nil)
             (define-key nil \"C-x b\" '(setq pressed t))",
            &env,
            &ctx,
        );
        let name = open("cat", &["-v"], &env, &ctx);
        ctx.handle_key_event(ctrl('x'), &env);
        ctx.handle_key_event(key(KeyCode::Char('b')), &env);
        assert!(run("pressed", &env, &ctx).is_truthy());
        ctx.handle_key_event(key(KeyCode::Char('z')), &env);
        ctx.handle_key_event(key(KeyCode::Enter), &env);
        shows(&ctx, &name, "z");
        assert!(
            rows(&ctx, &name).iter().all(|row| !row.contains("^X")),
            "C-x reached the program: {:#?}",
            rows(&ctx, &name)
        );
        stop(&name, &env, &ctx);
    }

    #[test]
    fn the_title_the_program_sets_renames_its_buffer() {
        let (ctx, env) = editor();
        let name = open("printf", &["\\033]2;a title\\007"], &env, &ctx);
        tick_until(r#"(member "a title" (all-buffer-names))"#, &env, &ctx);
        assert_eq!(
            run(&format!("(term--buffer {name:?})"), &env, &ctx),
            LispExp::string("a title".to_string())
        );
        assert_eq!(
            run(r#"(buffer-role "a title")"#, &env, &ctx),
            LispExp::symbol("terminal".to_string())
        );
        assert!(!run(&format!("(member {name:?} (all-buffer-names))"), &env, &ctx).is_truthy());
    }

    #[test]
    fn osc_7_gives_the_buffer_the_directory_the_program_is_in() {
        let (ctx, env) = editor();
        let directory = std::env::temp_dir()
            .canonicalize()
            .expect("the temporary directory");
        let directory = directory.to_str().expect("a path in UTF-8");
        let name = open(
            "printf",
            &[&format!("\\033]7;file://host{directory}\\033\\\\")],
            &env,
            &ctx,
        );
        let condition = format!(
            "(equal (directory-file-name (buffer-directory {name:?})) {})",
            quoted(directory)
        );
        tick_until(&condition, &env, &ctx);
    }

    #[test]
    fn osc_51_calls_only_the_functions_term_eval_functions_allows() {
        let (ctx, env) = editor();
        run(
            "(defvar called nil)
             (defun allowed (what) (setq called (cons (list 'allowed what) called)))
             (defun forbidden (what) (setq called (cons (list 'forbidden what) called)))
             (setq term-eval-functions '(allowed))",
            &env,
            &ctx,
        );
        // The second call names its function quoted, as vterm's shell
        // functions write it.
        open(
            "printf",
            &[
                "\\033]51;Eforbidden \"x\"\\033\\\\\\033]51;E\"allowed\" \"y\"\\033\\\\\\033]2;done\\007",
            ],
            &env,
            &ctx,
        );
        // The title comes after the calls: once it has named the buffer,
        // they have been answered.
        tick_until(r#"(member "done" (all-buffer-names))"#, &env, &ctx);
        assert_eq!(
            run("called", &env, &ctx),
            run(r#"'((allowed "y"))"#, &env, &ctx)
        );
    }

    #[test]
    fn in_the_copy_c_c_c_p_and_c_c_c_n_go_from_prompt_to_prompt() {
        let (ctx, env) = editor();
        let name = open(
            "printf",
            &["\\033]133;A\\033\\\\$ one\\n\\033]133;A\\033\\\\$ two\\n"],
            &env,
            &ctx,
        );
        shows(&ctx, &name, "$ two");
        ctx.handle_key_event(ctrl('c'), &env);
        ctx.handle_key_event(ctrl('t'), &env);
        assert_eq!(
            run("(current-buffer)", &env, &ctx),
            LispExp::string(format!("{name} copy"))
        );
        assert_eq!(
            run("(buffer-get 'term-copy-prompts)", &env, &ctx),
            run("'(0 6)", &env, &ctx)
        );
        run("(goto-char (point-max))", &env, &ctx);
        let point = |keys: &[KeyEvent]| {
            for key in keys {
                ctx.handle_key_event(key.clone(), &env);
            }
            run("(point)", &env, &ctx)
        };
        assert_eq!(point(&[ctrl('c'), ctrl('p')]), LispExp::number(6.0));
        assert_eq!(point(&[ctrl('c'), ctrl('p')]), LispExp::number(0.0));
        assert_eq!(point(&[ctrl('c'), ctrl('n')]), LispExp::number(6.0));
        ctx.handle_key_event(key(KeyCode::Char('q')), &env);
        assert_eq!(run("(current-buffer)", &env, &ctx), LispExp::string(name));
    }

    #[test]
    fn return_in_the_copy_opens_the_file_of_the_link_point_is_on() {
        let (ctx, env) = editor();
        let file = std::env::temp_dir()
            .canonicalize()
            .expect("the temporary directory")
            .join(format!("rsedit-term-link-{}.txt", std::process::id()));
        std::fs::write(&file, "the notes\n").expect("a file to link to");
        let path = file.to_str().expect("a path in UTF-8").to_string();
        let name = open(
            "printf",
            &[&format!(
                "see \\033]8;;file://host{path}\\033\\\\notes\\033]8;;\\033\\\\\\n"
            )],
            &env,
            &ctx,
        );
        shows(&ctx, &name, "see notes");
        ctx.handle_key_event(ctrl('c'), &env);
        ctx.handle_key_event(ctrl('t'), &env);
        assert_eq!(
            run("(buffer-get 'term-copy-links)", &env, &ctx),
            run(
                &format!("'((4 9 {}))", quoted(&format!("file://host{path}"))),
                &env,
                &ctx
            )
        );
        run("(goto-char 5)", &env, &ctx);
        ctx.handle_key_event(key(KeyCode::Enter), &env);
        let visited = run("(buffer-file-name)", &env, &ctx);
        let _ = std::fs::remove_file(&file);
        assert_eq!(visited, LispExp::string(path));
    }

    /// Opens a program that asks with OSC 52 what the clipboard holds, then
    /// sets the title to asked and prints what it reads; returns its name
    /// once the question has been delivered.
    fn asking(env: &Arc<Env<Ctx>>, ctx: &Ctx) -> String {
        let name = open(
            "sh",
            &[
                "-c",
                "stty -icanon -echo; printf '\\033]52;c;?\\033\\\\\\033]2;asked\\007'; echo ready; cat -v",
            ],
            env,
            ctx,
        );
        tick_until(r#"(member "asked" (all-buffer-names))"#, env, ctx);
        shows(ctx, &name, "ready");
        name
    }

    #[test]
    fn a_program_asking_what_the_clipboard_holds_is_not_told_by_default() {
        let (ctx, env) = editor();
        run(r#"(kill-new "hi")"#, &env, &ctx);
        let name = asking(&env, &ctx);
        run(&format!("(term-send-string \"z\" {name:?})"), &env, &ctx);
        shows(&ctx, &name, "z");
        stop(&name, &env, &ctx);
    }

    #[test]
    fn with_term_clipboard_ask_a_yes_tells_the_program_the_latest_kill() {
        let (ctx, env) = editor();
        run(r#"(kill-new "hi") (setq term-clipboard 'ask)"#, &env, &ctx);
        let name = asking(&env, &ctx);
        ctx.handle_key_event(key(KeyCode::Char('y')), &env);
        shows(&ctx, &name, "^[]52;c;aGk=^[\\");
        stop(&name, &env, &ctx);
    }

    /// A program that prints what it reads, with the control characters
    /// spelt; returns its name.
    fn reading(env: &Arc<Env<Ctx>>, ctx: &Ctx) -> String {
        let name = open(
            "sh",
            &["-c", "stty -icanon -echo; echo ready; cat -v"],
            env,
            ctx,
        );
        shows(ctx, &name, "ready");
        name
    }

    #[test]
    fn c_v_shifted_gives_the_program_the_latest_kill() {
        let (ctx, env) = editor();
        run(r#"(kill-new "older") (kill-new "hi there")"#, &env, &ctx);
        let name = reading(&env, &ctx);
        // Unshifted it is the program's.
        ctx.handle_key_event(ctrl('v'), &env);
        ctx.handle_key_event(ctrl('V'), &env);
        shows(&ctx, &name, "^Vhi there");
        stop(&name, &env, &ctx);
    }

    #[test]
    fn term_paste_with_nothing_killed_says_so() {
        let (ctx, env) = editor();
        let name = reading(&env, &ctx);
        run("(term-paste)", &env, &ctx);
        assert_eq!(ctx.get_echo_message(), "Kill ring is empty");
        stop(&name, &env, &ctx);
    }

    #[test]
    fn a_paste_of_the_window_goes_to_the_program_and_not_to_the_buffer() {
        let (ctx, env) = editor();
        let name = reading(&env, &ctx);
        ctx.handle_paste("pasted".to_string(), &env);
        shows(&ctx, &name, "pasted");
        assert_eq!(
            run("(buffer-string)", &env, &ctx),
            LispExp::string(String::new())
        );
        stop(&name, &env, &ctx);
    }
}
