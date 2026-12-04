//! A connection opened with ssh, through a false ssh the test writes, which
//! leaves the options and runs its last argument with `sh -c` here: the first
//! connection sends the agent, the second finds it; an agent whose hash is
//! another is replaced with `Install`; what a `.bashrc` prints first is
//! skipped and said; `remote-connect` opens without waiting and calls back.
//! The agent is the real one, in the tests' target directory, above `deps/`:
//! `cargo build -q -p rsedit-agent` first, or these tests say they skipped.
//!
//! Design: `doc/architettura-editor.typ, <remoto-connessione>`.
#[cfg(all(test, unix))]
mod tests {
    use crate::buffer::gap_buffer::GapBuffer;
    use crate::host::Host;
    use crate::host::remote::bootstrap::{AGENT, Settings, connect, hash_of};
    use crate::host::remote::connection::{Body, Connection};
    use crate::wire::SshHost;
    use crate::work::Stop;
    use crate::{ELispExp, EditorState, Env, Parser, create_global_env, eval};
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, mpsc};
    use std::time::{Duration, Instant};

    /// How long a connection may take to open, at most: the first sends the
    /// agent of a debug build, tens of MB, a byte at a time through `dd`.
    const DEADLINE: Duration = Duration::from_secs(300);

    /// The machine the false ssh says it reaches, with `-G`.
    const SAID: &str = "user leo\nhostname machine.example\nport 2222\n";

    type Ctx = EditorState<GapBuffer>;

    /// Returns the agent built in the tests' target directory, or `None`,
    /// said, when there is none.
    fn built_agent() -> Option<PathBuf> {
        let executable = std::env::current_exe().ok()?;
        let agent = executable.parent()?.parent()?.join(AGENT);
        if agent.exists() {
            Some(agent)
        } else {
            eprintln!(
                "skipped: no agent at {}: cargo build -q -p rsedit-agent first",
                agent.display()
            );
            None
        }
    }

    /// A machine of the test's own, removed when it goes: the false ssh, the
    /// home and the cache over there, the editor's directory of agents.
    struct Machine(PathBuf);

    impl Machine {
        /// Makes the machine TAG, whose ssh runs PRELUDE, as a login shell's
        /// startup files would, before the command.
        fn new(tag: &str, prelude: &str) -> Machine {
            let dir =
                std::env::temp_dir().join(format!("rsedit-remote-{}-{tag}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(dir.join("home")).unwrap();
            let ssh = format!(
                "#!/bin/sh\n\
                 if [ \"$1\" = -G ]; then printf '{SAID}'; exit 0; fi\n\
                 for last; do :; done\n\
                 HOME='{home}' XDG_CACHE_HOME='{cache}' SHELL=/bin/sh\n\
                 export HOME XDG_CACHE_HOME SHELL\n\
                 {prelude}\n\
                 exec /bin/sh -c \"$last\"\n",
                SAID = SAID.replace('\n', "\\n"),
                home = dir.join("home").display(),
                cache = dir.join("cache").display(),
            );
            std::fs::write(dir.join("ssh"), ssh).unwrap();
            std::fs::set_permissions(dir.join("ssh"), std::fs::Permissions::from_mode(0o755))
                .unwrap();
            Machine(dir)
        }

        /// The false ssh.
        fn ssh(&self) -> String {
            self.0.join("ssh").display().to_string()
        }

        /// The editor's directory of agents.
        fn agents(&self) -> PathBuf {
            self.0.join("agents")
        }

        /// Gives the editor AGENT's bytes, followed by TAIL, as the agent for
        /// this system.
        fn give(&self, agent: &Path, tail: &[u8]) -> Vec<u8> {
            let system = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);
            let dir = self.agents().join(system);
            std::fs::create_dir_all(&dir).unwrap();
            let mut bytes = std::fs::read(agent).unwrap();
            bytes.extend(tail);
            std::fs::write(dir.join(AGENT), &bytes).unwrap();
            bytes
        }

        /// Where the agent's script keeps the agent, over there.
        fn kept(&self) -> PathBuf {
            self.0
                .join("cache/rsedit/agent")
                .join(env!("CARGO_PKG_VERSION"))
                .join(AGENT)
        }

        /// Puts AGENT where the script finds it, as an earlier connection
        /// would have left it.
        fn keep(&self, agent: &Path) {
            std::fs::create_dir_all(self.kept().parent().unwrap()).unwrap();
            std::fs::copy(agent, self.kept()).unwrap();
        }

        fn settings(&self) -> Settings {
            Settings {
                program: self.ssh(),
                options: vec!["-o".into(), "BatchMode=yes".into()],
                agents: Some(self.agents()),
            }
        }

        /// Opens a connection to the machine, its log lines sent on the
        /// channel returned.
        fn connect(&self) -> (Connection, mpsc::Receiver<String>) {
            let (logged, lines) = mpsc::channel();
            let log = move |line: &str| {
                let _ = logged.send(line.to_string());
            };
            let host = SshHost::parse("dev").unwrap();
            let connection =
                connect("/ssh:dev:", host, self.settings(), &spawn, log).expect("a connection");
            (connection, lines)
        }
    }

    impl Drop for Machine {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Starts BODY as the editor's `spawn_work` would: on a thread of its
    /// own, with a stop no one raises.
    fn spawn(name: &str, body: Body) -> bool {
        std::thread::Builder::new()
            .name(name.to_string())
            .spawn(move || body(&Stop::default()))
            .is_ok()
    }

    #[test]
    fn the_first_connection_sends_the_agent_and_the_second_finds_it() {
        let Some(agent) = built_agent() else {
            return;
        };
        let machine = Machine::new("first", "");
        let bytes = machine.give(&agent, b"");
        let (first, log) = machine.connect();
        let hello = first.ready(DEADLINE).expect("the agent sent says hello");
        assert_eq!(hello.hash, hash_of(&bytes));
        assert_eq!(std::fs::read(machine.kept()).unwrap(), bytes);
        assert!(first.ping(DEADLINE).is_ok(), "the agent answers");
        assert_eq!(
            first.machine(),
            Some(SshHost {
                user: Some("leo".into()),
                host: "machine.example".into(),
                port: Some(2222),
            })
        );
        let said: Vec<String> = log.try_iter().collect();
        assert!(said.is_empty(), "nothing to say: {said:?}");
        drop(first);

        let kept = std::fs::metadata(machine.kept())
            .unwrap()
            .modified()
            .unwrap();
        let (second, _) = machine.connect();
        let hello = second.ready(DEADLINE).expect("the agent kept says hello");
        assert_eq!(hello.hash, hash_of(&bytes));
        assert!(second.ping(DEADLINE).is_ok(), "the agent answers");
        let now = std::fs::metadata(machine.kept())
            .unwrap()
            .modified()
            .unwrap();
        assert_eq!(now, kept, "the agent kept was not sent again");
    }

    #[test]
    fn an_agent_whose_hash_is_another_is_replaced_with_install() {
        let Some(agent) = built_agent() else {
            return;
        };
        let machine = Machine::new("install", "");
        machine.keep(&agent);
        // Bytes past the end of an executable change its hash, not what it
        // does: another build of the same version.
        let bytes = machine.give(&agent, b"another build");
        let (connection, log) = machine.connect();
        let hello = connection
            .ready(DEADLINE)
            .expect("the new agent says hello");
        assert_eq!(hello.hash, hash_of(&bytes));
        assert_eq!(std::fs::read(machine.kept()).unwrap(), bytes);
        assert!(connection.ping(DEADLINE).is_ok(), "the new agent answers");
        let said: Vec<String> = log.try_iter().collect();
        assert!(said.is_empty(), "nothing to say: {said:?}");
    }

    #[test]
    fn what_the_login_shell_prints_before_the_agent_is_skipped_and_said() {
        let Some(agent) = built_agent() else {
            return;
        };
        let machine = Machine::new("bashrc", "echo 'Welcome to machine'; printf 'no end'");
        machine.keep(&agent);
        machine.give(&agent, b"");
        let (connection, log) = machine.connect();
        connection.ready(DEADLINE).expect("the agent says hello");
        assert!(connection.ping(DEADLINE).is_ok(), "the agent answers");
        let said: Vec<String> = log.try_iter().collect();
        assert_eq!(said.len(), 3, "{said:?}");
        assert!(
            said[0].starts_with("warning: the login shell on dev printed 25 bytes")
                && said[0].contains("~/.bashrc"),
            "{said:?}"
        );
        assert_eq!(
            said[1..],
            [
                "before the agent: Welcome to machine",
                "before the agent: no end"
            ]
        );
    }

    #[test]
    fn a_connection_that_cannot_start_ssh_is_lost_and_says_why() {
        let machine = Machine::new("no-ssh", "");
        let (logged, lines) = mpsc::channel();
        let log = move |line: &str| {
            let _ = logged.send(line.to_string());
        };
        let settings = Settings {
            program: machine.0.join("nowhere").display().to_string(),
            ..machine.settings()
        };
        let host = SshHost::parse("dev").unwrap();
        let connection = connect("/ssh:dev:", host, settings, &spawn, log).expect("a connection");
        assert!(connection.ready(DEADLINE).is_err());
        let said: Vec<String> = lines.try_iter().collect();
        assert!(said.iter().any(|line| line.contains("nowhere")), "{said:?}");
    }

    fn run(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> ELispExp<GapBuffer> {
        let ast = Parser::new(src).next().expect("the test must parse");
        eval(&ast, env.clone(), ctx).unwrap_or_else(|why| panic!("evaluating {src}: {why:?}"))
    }

    #[test]
    fn remote_connect_opens_without_waiting_and_calls_back() {
        let Some(agent) = built_agent() else {
            return;
        };
        let machine = Machine::new("lisp", "");
        machine.keep(&agent);
        machine.give(&agent, b"");
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        run(
            &format!("(setq remote-ssh-program {:?})", machine.ssh()),
            &env,
            &ctx,
        );
        run(
            &format!(
                "(setq remote-agent-directory {:?})",
                machine.agents().display().to_string()
            ),
            &env,
            &ctx,
        );
        run("(setq remote-test-open 'waiting)", &env, &ctx);
        let returned = run(
            "(remote-connect \"/ssh:dev:/tmp\" (lambda (open) (setq remote-test-open open)))",
            &env,
            &ctx,
        );
        assert!(returned.is_truthy());
        let (Host::Remote(connection), path) = ctx.host_of("/ssh:dev:/tmp/x") else {
            panic!("a remote name is on its machine");
        };
        assert_eq!(path, "/tmp/x");
        assert!(Arc::ptr_eq(
            &connection,
            &ctx.connection("/ssh:dev:").unwrap()
        ));
        let deadline = Instant::now() + DEADLINE;
        let waiting = |value: ELispExp<GapBuffer>| matches!(value, ELispExp::Symbol(name) if name.as_ref() == "waiting");
        while waiting(run("remote-test-open", &env, &ctx)) {
            ctx.run_owed_callbacks(&env);
            assert!(
                Instant::now() < deadline,
                "remote-connect never called back"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(run("remote-test-open", &env, &ctx).is_truthy());
        // Open now: called back at once; a local name, at once too.
        run(
            "(remote-connect \"/ssh:dev:\" (lambda (open) (setq remote-test-again open)))",
            &env,
            &ctx,
        );
        assert!(run("remote-test-again", &env, &ctx).is_truthy());
        let local = run(
            "(remote-connect \"/tmp\" (lambda (open) (setq remote-test-local open)))",
            &env,
            &ctx,
        );
        assert!(local.is_nil());
        assert!(run("remote-test-local", &env, &ctx).is_truthy());
        connection.close();
    }
}
