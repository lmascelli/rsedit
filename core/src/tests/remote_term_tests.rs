//! A terminal on another machine, through an agent served in the test's own
//! process: `term-start` in a remote directory runs `sh` on a pty the agent
//! opens, the output comes back to the grid, the size reaches the program
//! and follows a resize, and the exit comes last.
//!
//! Design: `doc/architettura-editor.typ, <term-remoto>`.
#[cfg(all(test, unix))]
mod tests {
    use crate::buffer::gap_buffer::GapBuffer;
    use crate::editor::{EditorState, create_global_env};
    use crate::host::process::Process;
    use crate::host::remote::connection::{Body, Connection};
    use crate::serve_agent;
    use crate::wire::Op;
    use crate::work::Stop;
    use risp::{Env, LispExp, Parser, eval};
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    type Ctx = EditorState<GapBuffer>;

    /// How long the agent may take to say hello, and anything to come, at
    /// most.
    const DEADLINE: Duration = Duration::from_secs(60);

    fn run(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> LispExp<Ctx> {
        let ast = Parser::new(&format!("(progn {src})"))
            .next()
            .expect("test source must parse");
        let _command = ctx.begin_command();
        eval(&ast, env.clone(), ctx).unwrap_or_else(|why| panic!("evaluating {src}: {why:?}"))
    }

    /// An editor with `record`, a function that keeps the events it is
    /// given, the latest first, in `events`.
    fn editor() -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        run(
            "(defvar events nil)
             (defun record (name kind value)
               (setq events (cons (list name kind value) events)))",
            &env,
            &ctx,
        );
        (ctx, env)
    }

    /// A directory of the test's own, there: this machine's, through the
    /// agent. Removed when it goes.
    struct Place(PathBuf);

    impl Place {
        fn new(tag: &str) -> Place {
            let dir = std::env::temp_dir()
                .join(format!("rsedit-remote-term-{}-{tag}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            // As `pwd` there says it.
            Place(std::fs::canonicalize(dir).unwrap())
        }

        /// Evaluates FORM with this directory, from the editor on
        /// `/ssh:dev:`, as the working directory.
        fn there(&self, form: &str) -> String {
            format!(
                "(with-directory {:?} (lambda () {form}))",
                format!("/ssh:dev:{}", self.0.display())
            )
        }
    }

    impl Drop for Place {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Starts BODY on a thread of its own, with a stop no one raises.
    fn spawn(name: &str, body: Body) -> bool {
        std::thread::Builder::new()
            .name(name.to_string())
            .spawn(move || body(&Stop::default()))
            .is_ok()
    }

    /// Serves an agent in a thread and connects CTX's `/ssh:dev:` to it once
    /// it has said hello and found its login environment.
    fn connect(ctx: &Ctx) -> Arc<Connection> {
        let (agent_in, editor_out) = std::io::pipe().expect("a pipe");
        let (editor_in, agent_out) = std::io::pipe().expect("a pipe");
        std::thread::spawn(move || serve_agent(agent_in, agent_out));
        let connection = Connection::over(
            "agent",
            editor_in,
            editor_out,
            std::io::empty(),
            || {},
            &spawn,
            |_| {},
        )
        .expect("a connection");
        connection.ready(DEADLINE).expect("a hello");
        connection
            .call(Op::Env, |_| {}, DEADLINE)
            .expect("the login environment");
        let connection = Arc::new(connection);
        ctx.connected("/ssh:dev:", connection.clone());
        connection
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
            assert!(
                Instant::now() < deadline,
                "{condition} did not come true; events: {:?}",
                run("events", env, ctx)
            );
            if !ctx.tick(env) {
                std::thread::sleep(Duration::from_millis(2));
            }
        }
    }

    #[test]
    fn term_start_in_a_remote_directory_runs_sh_through_the_agent_and_its_output_comes() {
        let place = Place::new("sh");
        let (ctx, env) = editor();
        let _connection = connect(&ctx);
        let started =
            place.there(r#"(term-start "*sh*" "/bin/sh" nil 'record :environment '("PS1=$ "))"#);
        assert_eq!(
            run(&started, &env, &ctx),
            LispExp::string("*sh*".to_string())
        );
        let term = ctx.terminal("*sh*").expect("the terminal");
        assert!(
            matches!(term.console.process(), Process::Remote(_)),
            "the program was not started by the agent"
        );
        // The prompt first: a line sent before it is echoed at once by the
        // pty, and the answer comes after the prompt, on its row.
        shows(&ctx, "*sh*", "$");
        // Quoted, so that only the output reads as the word whole; Return as
        // a key, since bash takes one in a paste as text.
        run(
            r#"(term-send-string "echo hel''lo; echo \"$TERM\"; pwd" "*sh*") (term-send-key "<ret>" "*sh*")"#,
            &env,
            &ctx,
        );
        shows(&ctx, "*sh*", "hello");
        shows(&ctx, "*sh*", "xterm-256color");
        shows(&ctx, "*sh*", &place.0.display().to_string());
        run(
            r#"(term-send-string "exit 3" "*sh*") (term-send-key "<ret>" "*sh*")"#,
            &env,
            &ctx,
        );
        tick_until("(assq 'exit (mapcar 'cdr events))", &env, &ctx);
        assert_eq!(
            run("(car events)", &env, &ctx),
            run(r#"'("*sh*" exit (exit 3))"#, &env, &ctx)
        );
    }

    #[test]
    fn the_size_of_a_remote_terminal_reaches_the_program_and_follows_a_resize() {
        let place = Place::new("size");
        let (ctx, env) = editor();
        let _connection = connect(&ctx);
        run(
            &place.there(r#"(term-start "*size*" "/bin/sh" nil 'record :environment '("PS1=$ "))"#),
            &env,
            &ctx,
        );
        shows(&ctx, "*size*", "$");
        run(
            r#"(term-send-string "stty size" "*size*") (term-send-key "<ret>" "*size*")"#,
            &env,
            &ctx,
        );
        shows(&ctx, "*size*", "24 80");
        shows(&ctx, "*size*", "$");
        let term = ctx.terminal("*size*").expect("the terminal");
        assert!(term.console.resize(100, 30));
        // The `Resize` is a request, and goes before the bytes of a channel:
        // the agent has resized the pty before the shell reads the line.
        run(
            r#"(term-send-string "stty size" "*size*") (term-send-key "<ret>" "*size*")"#,
            &env,
            &ctx,
        );
        shows(&ctx, "*size*", "30 100");
        assert!(run(r#"(term-stop "*size*")"#, &env, &ctx).is_truthy());
        tick_until("(assq 'exit (mapcar 'cdr events))", &env, &ctx);
    }
}
