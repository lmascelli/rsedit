//! Processes on another machine, through an agent served in the test's own
//! process: lines and `Content-Length` messages come from a process started
//! there, with the login environment and `:environment`, not what `setenv`
//! changed; a program that writes faster than the editor reads is held by the
//! window; an interrupt reaches it; a connection that drops leaves it `lost`;
//! a shell command runs there under `/bin/sh`, and `man` stays here.
//!
//! Design: `doc/architettura-editor.typ, <remoto-processi>`.
#[cfg(all(test, unix))]
mod tests {
    use crate::buffer::gap_buffer::GapBuffer;
    use crate::editor::processes::QUEUE_ENTRIES;
    use crate::editor::{EditorState, create_global_env};
    use crate::host::remote::connection::{Body, Connection};
    use crate::serve_agent;
    use crate::wire::Op;
    use crate::work::Stop;
    use risp::{Env, EvalError, LispExp, Parser, eval};
    use std::io::{PipeWriter, Read, Write};
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    type Ctx = EditorState<GapBuffer>;

    /// How long the agent may take to say hello, and anything to come, at
    /// most.
    const DEADLINE: Duration = Duration::from_secs(60);

    /// The most bytes the agent may send of a program the editor does not
    /// read: its window, and the batch the reading thread took before the
    /// queue held it, with room to spare. `yes` writes that in a moment.
    const HELD: u64 = 1024 * 1024;

    fn eval_str(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> Result<LispExp<Ctx>, EvalError<Ctx>> {
        let ast = Parser::new(&format!("(progn {src})"))
            .next()
            .expect("test source must parse");
        let _command = ctx.begin_command();
        eval(&ast, env.clone(), ctx)
    }

    fn run(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> LispExp<Ctx> {
        eval_str(src, env, ctx).unwrap_or_else(|why| panic!("evaluating {src}: {why:?}"))
    }

    /// An editor with `record`, which keeps what a process gives: the
    /// outputs and the errors in the order they came, and the exit in
    /// `ended`.
    fn editor() -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        run(
            "(defvar outputs nil) (defvar errors nil) (defvar ended nil)
             (defun record (name kind value)
               (if (eq kind 'output)
                   (setq outputs (cons value outputs))
                 (if (eq kind 'error)
                     (setq errors (cons value errors))
                   (setq ended value))))",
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
            let dir = std::env::temp_dir().join(format!(
                "rsedit-remote-process-{}-{tag}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            // As `pwd` there says it.
            Place(std::fs::canonicalize(dir).unwrap())
        }

        /// Its name from the editor: on `/ssh:dev:`.
        fn remote(&self) -> String {
            format!("/ssh:dev:{}", self.0.display())
        }
    }

    impl Drop for Place {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// The connection to an agent served in a thread, through two relays:
    /// one keeps what the editor sends, the other can be cut, as a network
    /// gone away.
    struct Link {
        connection: Arc<Connection>,
        sent: Arc<Mutex<Vec<u8>>>,
        back: Arc<Mutex<Option<PipeWriter>>>,
    }

    impl Link {
        /// Whether the editor has sent BYTES, anywhere in what it sent.
        fn has_sent(&self, bytes: &[u8]) -> bool {
            let sent = self.sent.lock().unwrap();
            sent.windows(bytes.len()).any(|window| window == bytes)
        }

        /// Ends what comes from the agent: the connection reads its end.
        fn cut(&self) {
            self.back.lock().unwrap().take();
        }
    }

    impl Drop for Link {
        fn drop(&mut self) {
            self.connection.close();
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
    /// it has said hello and found its login environment, as the first
    /// process over there would have it find.
    fn connect(ctx: &Ctx) -> Link {
        let (agent_in, mut to_agent) = std::io::pipe().expect("a pipe");
        let (mut from_editor, editor_out) = std::io::pipe().expect("a pipe");
        let (mut from_agent, agent_out) = std::io::pipe().expect("a pipe");
        let (editor_in, back) = std::io::pipe().expect("a pipe");
        std::thread::spawn(move || serve_agent(agent_in, agent_out));
        let sent = Arc::new(Mutex::new(Vec::new()));
        let kept = sent.clone();
        std::thread::spawn(move || {
            let mut bytes = vec![0; 64 * 1024];
            while let Ok(read @ 1..) = from_editor.read(&mut bytes) {
                kept.lock().unwrap().extend_from_slice(&bytes[..read]);
                if to_agent.write_all(&bytes[..read]).is_err() {
                    break;
                }
            }
        });
        let back = Arc::new(Mutex::new(Some(back)));
        let relay = back.clone();
        std::thread::spawn(move || {
            let mut bytes = vec![0; 64 * 1024];
            while let Ok(read @ 1..) = from_agent.read(&mut bytes) {
                let mut relay = relay.lock().unwrap();
                let Some(back) = relay.as_mut() else {
                    break;
                };
                if back.write_all(&bytes[..read]).is_err() {
                    break;
                }
            }
        });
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
        Link {
            connection,
            sent,
            back,
        }
    }

    /// Ticks the editor until CONDITION, a Lisp form, is true, at most
    /// `DEADLINE`.
    fn tick_until(condition: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        let deadline = Instant::now() + DEADLINE;
        while !run(condition, env, ctx).is_truthy() {
            assert!(Instant::now() < deadline, "{condition}: never");
            if !ctx.tick(env) {
                std::thread::sleep(Duration::from_millis(2));
            }
        }
    }

    /// Waits, without ticking, until DONE says so, at most `DEADLINE`.
    fn until(what: &str, done: impl Fn() -> bool) {
        let deadline = Instant::now() + DEADLINE;
        while !done() {
            assert!(Instant::now() < deadline, "{what}: never");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// Evaluates FORM with PLACE, there, as the directory.
    fn there(place: &Place, form: &str) -> String {
        format!("(with-directory {:?} (lambda () {form}))", place.remote())
    }

    fn strings(items: &[&str]) -> LispExp<Ctx> {
        LispExp::proper_list(
            items
                .iter()
                .map(|item| LispExp::string(item.to_string()))
                .collect(),
        )
    }

    fn exited(code: i32) -> LispExp<Ctx> {
        LispExp::proper_list(vec![
            LispExp::symbol("exit".to_string()),
            LispExp::number(code as f64),
        ])
    }

    #[test]
    fn lines_and_messages_come_from_a_process_over_there_in_its_environment() {
        let place = Place::new("lines");
        let (ctx, env) = editor();
        let link = connect(&ctx);
        run(r#"(setenv "RSEDIT_EDITOR_ONLY" "here")"#, &env, &ctx);
        let script = "echo \"$RSEDIT_GIVEN\"; echo \"${RSEDIT_EDITOR_ONLY-none}\"; pwd; printf 'a\\nb\\r\\nc'";
        let started = there(
            &place,
            &format!(
                "(process-start 'p \"/bin/sh\" '(\"-c\" {script:?}) 'record nil :environment '(\"RSEDIT_GIVEN=given\"))"
            ),
        );
        assert_eq!(run(&started, &env, &ctx), LispExp::string("p".to_string()));
        assert!(
            link.has_sent(b"RSEDIT_GIVEN"),
            "the process was not asked of the agent"
        );
        tick_until("ended", &env, &ctx);
        let directory = place.0.display().to_string();
        assert_eq!(
            run("(reverse outputs)", &env, &ctx),
            strings(&["given", "none", &directory, "a", "b", "c"])
        );
        assert_eq!(run("ended", &env, &ctx), exited(0));

        // Messages, framed going and coming.
        run("(setq outputs nil) (setq ended nil)", &env, &ctx);
        let started = there(&place, r#"(process-start 'm "cat" nil 'record 'messages)"#);
        assert!(run(&started, &env, &ctx).is_truthy());
        assert!(run(r#"(process-send 'm "{\"one\":1}")"#, &env, &ctx).is_truthy());
        assert!(run(r#"(process-send 'm "two")"#, &env, &ctx).is_truthy());
        tick_until("(= (length outputs) 2)", &env, &ctx);
        assert_eq!(
            run("(reverse outputs)", &env, &ctx),
            strings(&["{\"one\":1}", "two"])
        );
        assert!(run("(process-close-input 'm)", &env, &ctx).is_truthy());
        tick_until("ended", &env, &ctx);
        assert_eq!(run("ended", &env, &ctx), exited(0));
    }

    #[test]
    fn a_program_faster_than_the_editor_is_held_by_the_window() {
        let place = Place::new("window");
        let (ctx, env) = editor();
        let link = connect(&ctx);
        let started = there(&place, r#"(process-start 'fast "yes" nil 'record)"#);
        assert!(run(&started, &env, &ctx).is_truthy());
        // Nothing ticks: the queue fills, the reading thread waits, and what
        // the agent sends is not granted back.
        let dialogue = ctx.dialogue("fast").expect("the process");
        until("a full queue", || {
            dialogue.exchange.queued() >= QUEUE_ENTRIES
        });
        for _ in 0..3 {
            link.connection.ping(DEADLINE).expect("a pong");
        }
        let held = link.connection.bytes().0;
        assert!(held < HELD, "{held} bytes came of a process no one read");
        for _ in 0..3 {
            link.connection.ping(DEADLINE).expect("a pong");
        }
        let later = link.connection.bytes().0;
        assert!(later < HELD, "{later} bytes came of a process no one read");
        assert_eq!(
            run("(process-status 'fast)", &env, &ctx),
            LispExp::symbol("run".to_string())
        );

        assert!(run("(process-stop 'fast)", &env, &ctx).is_truthy());
        tick_until("ended", &env, &ctx);
        assert_eq!(
            run("ended", &env, &ctx),
            LispExp::symbol("killed".to_string())
        );
    }

    #[test]
    fn an_interrupt_reaches_a_process_over_there() {
        let place = Place::new("interrupt");
        let (ctx, env) = editor();
        let _link = connect(&ctx);
        let script =
            "trap 'echo interrupted; exit 7' INT; echo ready; while :; do sleep 0.05; done";
        let started = there(
            &place,
            &format!("(process-start 'p \"/bin/sh\" '(\"-c\" {script:?}) 'record)"),
        );
        assert!(run(&started, &env, &ctx).is_truthy());
        tick_until("outputs", &env, &ctx);
        assert!(run("(process-signal 'p 'interrupt)", &env, &ctx).is_truthy());
        tick_until("ended", &env, &ctx);
        assert_eq!(
            run("(reverse outputs)", &env, &ctx),
            strings(&["ready", "interrupted"])
        );
        assert_eq!(run("ended", &env, &ctx), exited(7));
        assert!(
            run("(process-signal 'p 'interrupt)", &env, &ctx).is_nil(),
            "a process that has ended is signalled"
        );
    }

    #[test]
    fn a_process_whose_connection_drops_is_lost() {
        let place = Place::new("lost");
        let (ctx, env) = editor();
        let link = connect(&ctx);
        let started = there(
            &place,
            r#"(process-start 'p "/bin/sh" '("-c" "echo ready; exec sleep 37.25") 'record)"#,
        );
        assert!(run(&started, &env, &ctx).is_truthy());
        tick_until("outputs", &env, &ctx);
        link.cut();
        tick_until("ended", &env, &ctx);
        assert_eq!(
            run("ended", &env, &ctx),
            LispExp::symbol("lost".to_string())
        );
        assert_eq!(
            run("(process-status 'p)", &env, &ctx),
            LispExp::symbol("lost".to_string())
        );
        assert!(
            run("errors", &env, &ctx).is_nil(),
            "a lost connection is no error of the process"
        );
    }

    #[test]
    fn a_shell_command_runs_over_there_under_sh_and_its_buffer_says_how_it_ended() {
        let place = Place::new("shell");
        let (ctx, env) = editor();
        for source in [
            include_str!("../../lisp/base/commands.lisp"),
            include_str!("../../lisp/base/debug.lisp"),
            include_str!("../../lisp/features/shell.lisp"),
        ] {
            eval_str(source, &env, &ctx).expect("loading the shipped lisp");
        }
        let link = connect(&ctx);
        run(r#"(setenv "RSEDIT_EDITOR_ONLY" "here")"#, &env, &ctx);
        let printed = there(
            &place,
            r#"(shell-command-to-string "echo ${RSEDIT_EDITOR_ONLY-none}; pwd; cat" "fed")"#,
        );
        let directory = place.0.display().to_string();
        assert_eq!(
            run(&printed, &env, &ctx),
            LispExp::string(format!("none\n{directory}\nfed"))
        );
        assert!(link.has_sent(b"/bin/sh"));

        let started = there(&place, r#"(shell-command-start "echo over there; exit 4")"#);
        let LispExp::String(buffer) = run(&started, &env, &ctx) else {
            panic!("no buffer");
        };
        until("the command", || ctx.shell_commands_running() == 0);
        let text = ctx.with_buffer(&buffer, |buf| buf.text.to_string());
        assert_eq!(
            text.as_deref(),
            Some("$ echo over there; exit 4\nover there\n--- exited 4 ---\n")
        );
    }

    #[test]
    fn man_stays_on_this_machine_from_a_buffer_over_there() {
        let place = Place::new("man");
        let (ctx, env) = editor();
        for source in [
            include_str!("../../lisp/base/commands.lisp"),
            include_str!("../../lisp/base/debug.lisp"),
            include_str!("../../lisp/features/completion.lisp"),
            include_str!("../../lisp/features/visual-line.lisp"),
            include_str!("../../lisp/features/manpage.lisp"),
        ] {
            eval_str(source, &env, &ctx).expect("loading the shipped lisp");
        }
        let link = connect(&ctx);
        run(&format!("(cd {:?})", place.remote()), &env, &ctx);
        run(r#"(manpage--system-page "ls")"#, &env, &ctx);
        assert!(!link.has_sent(b"man -w"), "man was asked of the agent");
        // The same command from the buffer does go there: what is watched
        // would have seen it.
        run(r#"(shell-command-to-string "echo man -w")"#, &env, &ctx);
        assert!(link.has_sent(b"man -w"));
    }
}
