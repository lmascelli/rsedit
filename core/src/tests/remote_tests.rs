//! A connection opened with ssh, through a false ssh the test writes, which
//! leaves the options and runs its last argument with `sh -c` here: the first
//! connection sends the agent, the second finds it; an agent whose hash is
//! another is replaced with `Install`; what a `.bashrc` prints first is
//! skipped and said; a Mac, arm64 or x86_64 as a false `uname` says, is sent
//! the agent of `macos-universal`; a machine whose ssh answers as cmd is
//! started again for Windows, sent the agent with a false sftp, and kept in
//! the session, so that the next connection starts it so at once;
//! `remote-host-systems` says it first; `remote-host-agent-directories` keeps
//! the agent of a machine in a directory of its own; `remote-connect` opens
//! without waiting and calls back.
//! The agent is the real one, in the tests' target directory, above `deps/`:
//! `cargo build -q -p rsedit-agent` first, or these tests say they skipped.
//! The life of a connection, with an agent served in the test's process: it
//! closes once unused for its idle timeout, not while a process runs;
//! `remote-disconnect`, and `stop-worker` with its thread's name, close it;
//! `remote-list` shows its state. `file-remote-p` and `file-local-name` take
//! a remote name apart; the `host-` primitives answer for this machine in a
//! local directory, for the agent's in a remote one, and nil at once while
//! it is connecting. On a machine whose login shell is zsh, as a Mac's,
//! eshell runs sh.
//!
//! Design: `doc/architettura-editor.typ, <remoto-connessione>`.
#[cfg(all(test, unix))]
mod tests {
    use crate::buffer::gap_buffer::GapBuffer;
    use crate::editor::DirectoryScope;
    use crate::host::Host;
    use crate::editor::{REMOTE_HOST_SYSTEMS, remote_settings};
    use crate::host::remote::bootstrap::{AGENT, Settings, agent_name, connect, hash_of};
    use crate::managers::KeptValues;
    use crate::host::remote::connection::{Body, Connection, State};
    use crate::serve_agent;
    use crate::wire::{Kind, Op, Reader, SshHost, WindowsShell};
    use crate::work::Stop;
    use crate::{ELispExp, EditorState, Env, Parser, create_global_env, eval};
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, RwLock, mpsc};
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

        /// Makes the machine TAG as a Windows one: its false ssh answers the
        /// POSIX script as cmd, and runs the agent where the command for
        /// Windows looks, else says what it needs; its false sftp, beside it,
        /// does what the editor asks in the home. Each writes its name in
        /// [`Machine::calls`] when it runs: `sh`, `cmd` or `sftp`; sftp also
        /// writes the file it was given in [`Machine::given`].
        fn windows(name: &str, shell: WindowsShell) -> Machine {
            let tag = shell.setting();
            let machine = Machine::new(name, "");
            let home = machine.0.join("home");
            std::fs::create_dir_all(home.join("AppData/Local")).unwrap();
            let calls = machine.0.join("calls");
            let rejection = match shell {
                WindowsShell::Cmd => "'sh' is not recognized as an internal or external command,\noperable program or batch file.",
                WindowsShell::PowerShell => "sh : The term 'sh' is not recognized as the name of a cmdlet.\nAt line:1 char:1\n+ sh -c 'script'\n    + CategoryInfo : ObjectNotFound: (sh:String) [], CommandNotFoundException\n    + FullyQualifiedErrorId : CommandNotFoundException",
            };
            let quoted = |text: &str| text.replace('\'', "'\\''");
            let ssh = format!(
                "#!/bin/sh\n\
                 if [ \"$1\" = -G ]; then printf '{SAID}'; exit 0; fi\n\
                 for last; do :; done\n\
                 case $last in\n\
                 'sh -c '*) echo sh >>'{calls}'\n\
                 printf '%s\\n' '{rejection}' >&2; exit 1 ;;\n\
                 esac\n\
                 echo {tag} >>'{calls}'\n\
                 [ \"$last\" = '{command}' ] || exit 1\n\
                 agent='{agent}'\n\
                 if [ -f \"$agent\" ]; then exec \"$agent\"; fi\n\
                 printf 'RSEDIT-NEED windows AMD64\\r\\n'\n",
                SAID = SAID.replace('\n', "\\n"),
                calls = calls.display(),
                rejection = quoted(rejection),
                command = quoted(&shell.agent_command(env!("CARGO_PKG_VERSION"))),
                agent = machine.windows_kept().display(),
            );
            let sftp = format!(
                "#!/bin/sh\n\
                 echo sftp >>'{calls}'\n\
                 for last; do :; done\n\
                 [ \"$last\" = dev ] || exit 1\n\
                 cd '{home}' || exit 1\n\
                 while IFS= read -r line; do\n\
                 eval \"set -- $line\"\n\
                 case $1 in\n\
                 -mkdir) mkdir \"$2\" 2>/dev/null ;;\n\
                 put) echo \"$2\" >'{given}'; cp \"$2\" \"$3\" && chmod 755 \"$3\" || exit 1 ;;\n\
                 rename) mv \"$2\" \"$3\" || exit 1 ;;\n\
                 *) exit 1 ;;\n\
                 esac\n\
                 done\n",
                given = machine.0.join("given").display(),
                calls = calls.display(),
                home = home.display(),
            );
            for (name, text) in [("ssh", ssh), ("sftp", sftp)] {
                std::fs::write(machine.0.join(name), text).unwrap();
                std::fs::set_permissions(
                    machine.0.join(name),
                    std::fs::Permissions::from_mode(0o755),
                )
                .unwrap();
            }
            machine
        }

        /// What ran, in order: `sh`, `cmd` and `sftp`, as the false ssh and
        /// sftp of [`Machine::windows`] write them.
        fn calls(&self) -> Vec<String> {
            std::fs::read_to_string(self.0.join("calls"))
                .unwrap_or_default()
                .lines()
                .map(str::to_string)
                .collect()
        }

        /// The file of this machine that sftp copied last.
        fn given(&self) -> PathBuf {
            let path = std::fs::read_to_string(self.0.join("given")).unwrap();
            PathBuf::from(path.trim_end())
        }

        /// Where the command for Windows finds the agent, over there:
        /// `%LOCALAPPDATA%`, `AppData/Local` in the home.
        fn windows_kept(&self) -> PathBuf {
            self.0
                .join("home/AppData/Local/rsedit/agent")
                .join(env!("CARGO_PKG_VERSION"))
                .join("rsedit-agent.exe")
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
            let system = agent_name(std::env::consts::OS, std::env::consts::ARCH);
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
                idle: None,
                batch: false,
                askpass: None,
                ..Settings::default()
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
            let connection = connect("/ssh:dev:", host, self.settings(), &spawn, log, |_| {})
                .expect("a connection");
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
        let connection =
            connect("/ssh:dev:", host, settings, &spawn, log, |_| {}).expect("a connection");
        assert!(connection.ready(DEADLINE).is_err());
        let said: Vec<String> = lines.try_iter().collect();
        assert!(said.iter().any(|line| line.contains("nowhere")), "{said:?}");
    }

    #[test]
    fn a_powershell_launch_error_reports_its_message_instead_of_its_error_id() {
        let machine = Machine::new(
            "powershell-error",
            "printf '%s\n' 'Process.Start: Access is denied.' 'At line:1 char:1' \
             '    + FullyQualifiedErrorId : Win32Exception' >&2; exit 1",
        );
        let mut settings = machine.settings();
        settings.host_systems = vec![("dev".into(), "powershell".into())];
        let host = SshHost::parse("dev").unwrap();
        let connection =
            connect("/ssh:dev:", host, settings, &spawn, |_| {}, |_| {}).unwrap();
        let Err(error) = connection.ready(DEADLINE) else {
            panic!("the remote launch should fail");
        };
        assert_eq!(error.to_string(), "Process.Start: Access is denied.");
    }

    #[test]
    fn darwin_arm64_and_x86_64_are_sent_the_macos_universal_agent() {
        // Not run, only kept over there: the connection ends.
        let universal = b"#!/bin/sh\nexit 1\n";
        for said in ["arm64", "x86_64"] {
            let machine = Machine::new(&format!("darwin-{said}"), "PATH=\"$HOME/bin:$PATH\"");
            let uname = machine.0.join("home/bin/uname");
            std::fs::create_dir_all(uname.parent().unwrap()).unwrap();
            std::fs::write(
                &uname,
                format!("#!/bin/sh\nif [ \"$1\" = -s ]; then echo Darwin; else echo {said}; fi\n"),
            )
            .unwrap();
            std::fs::set_permissions(&uname, std::fs::Permissions::from_mode(0o755)).unwrap();
            let dir = machine.agents().join("macos-universal");
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join(AGENT), universal).unwrap();
            let (connection, _) = machine.connect();
            assert!(connection.ready(DEADLINE).is_err(), "{said}: no hello");
            assert_eq!(std::fs::read(machine.kept()).unwrap(), universal, "{said}");
        }
    }

    #[test]
    fn a_machine_whose_cmd_answers_the_script_is_started_for_windows_and_kept_so() {
        connects_to_windows(WindowsShell::Cmd);
    }

    #[test]
    fn a_machine_whose_powershell_rejects_sh_retries_and_remembers_powershell() {
        connects_to_windows(WindowsShell::PowerShell);
    }

    #[test]
    fn each_windows_machine_is_sent_the_agent_from_a_file_of_its_own() {
        // Sharing one, of two connections opened together the first to finish
        // would take it away from the other.
        let given = ["windows-first", "windows-second"].map(|name| {
            let machine = Machine::windows(name, WindowsShell::Cmd);
            let dir = machine.agents().join("windows-x86_64");
            std::fs::create_dir_all(&dir).unwrap();
            // Not an agent, only kept over there: the connection ends.
            let bytes = b"#!/bin/sh\nexit 1\n";
            std::fs::write(dir.join(AGENT), bytes).unwrap();
            let (connection, _) = machine.connect();
            assert!(connection.ready(DEADLINE).is_err(), "{name}: no hello");
            assert_eq!(std::fs::read(machine.windows_kept()).unwrap(), bytes);
            machine.given()
        });
        assert_ne!(given[0], given[1]);
        for file in &given {
            assert!(!file.exists(), "{} is left behind", file.display());
        }
    }

    fn connects_to_windows(shell: WindowsShell) {
        let Some(agent) = built_agent() else {
            return;
        };
        let tag = shell.setting();
        let machine = Machine::windows(tag, shell);
        let bytes = machine.give(&agent, b"");
        // What the false cmd asks for: the agent built here, which runs here.
        let dir = machine.agents().join("windows-x86_64");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(AGENT), &bytes).unwrap();
        let (_ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        let kept = Arc::new(RwLock::new(KeptValues::default()));
        let connect_now = || {
            let settings = Settings {
                program: machine.ssh(),
                agents: Some(machine.agents()),
                idle: None,
                ..remote_settings(&env, &kept)
            };
            let host = SshHost::parse("dev").unwrap();
            connect("/ssh:dev:", host, settings, &spawn, |_| {}, |_| {}).expect("a connection")
        };

        let first = connect_now();
        let hello = first.ready(DEADLINE).expect("the agent copied says hello");
        assert_eq!(hello.hash, hash_of(&bytes));
        assert!(first.ping(DEADLINE).is_ok(), "the agent answers");
        drop(first);
        assert_eq!(machine.calls(), ["sh", tag, "sftp", tag]);
        assert_eq!(std::fs::read(machine.windows_kept()).unwrap(), bytes);
        let copied = std::fs::read_dir(machine.windows_kept().parent().unwrap()).unwrap();
        assert_eq!(copied.count(), 1, "no part left over there");
        let remembered = kept.read().unwrap().get(REMOTE_HOST_SYSTEMS);
        assert_eq!(remembered.unwrap(), format!(r#"(("dev" . {tag}))"#));

        let second = connect_now();
        let hello = second.ready(DEADLINE).expect("the agent kept says hello");
        assert_eq!(hello.hash, hash_of(&bytes));
        assert!(second.ping(DEADLINE).is_ok(), "the agent answers");
        assert_eq!(
            machine.calls(),
            ["sh", tag, "sftp", tag, tag],
            "the machine kept is started for Windows at once"
        );
    }

    #[test]
    fn remote_host_systems_says_which_machines_are_windows_before_the_session() {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        let kept = Arc::new(RwLock::new(KeptValues::default()));
        kept.write().unwrap().set(
            REMOTE_HOST_SYSTEMS,
            r#"(("linux" . windows) ("kept" . windows))"#.into(),
        );
        assert_eq!(
            remote_settings(&env, &kept).host_systems,
            [("linux".into(), "windows".into()), ("kept".into(), "windows".into())]
        );
        run(
            r#"(setq remote-host-systems '(("winbox" . windows) ("linux" . posix) 7))"#,
            &env,
            &ctx,
        );
        let settings = remote_settings(&env, &kept);
        assert_eq!(
            settings.host_systems,
            [
                ("winbox".into(), "windows".into()),
                ("linux".into(), "posix".into()),
                ("kept".into(), "windows".into())
            ]
        );
        let remember = settings.remember.0.expect("a machine found is kept");
        remember("leo@other#22", WindowsShell::PowerShell);
        assert_eq!(
            kept.read().unwrap().get(REMOTE_HOST_SYSTEMS).as_deref(),
            Some(r#"(("linux" . windows) ("kept" . windows) ("leo@other#22" . powershell))"#)
        );
    }

    #[test]
    fn a_machine_given_a_directory_keeps_its_agent_there() {
        let Some(agent) = built_agent() else {
            return;
        };
        let machine = Machine::new("directory", "");
        let bytes = machine.give(&agent, b"");
        let settings = Settings {
            agent_directories: vec![
                ("other".into(), "/nowhere".into()),
                ("dev".into(), "~/it's here".into()),
            ],
            ..machine.settings()
        };
        let (logged, _log) = mpsc::channel();
        let log = move |line: &str| {
            let _ = logged.send(line.to_string());
        };
        let host = SshHost::parse("dev").unwrap();
        let connection =
            connect("/ssh:dev:", host, settings, &spawn, log, |_| {}).expect("a connection");
        connection
            .ready(DEADLINE)
            .expect("the agent sent says hello");
        let kept = machine
            .0
            .join("home/it's here/rsedit/agent")
            .join(env!("CARGO_PKG_VERSION"))
            .join(AGENT);
        assert_eq!(std::fs::read(&kept).unwrap(), bytes);
        assert!(!machine.kept().exists(), "not in the cache directory");
    }

    #[test]
    fn remote_host_agent_directories_names_a_directory_for_each_machine() {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        let kept = Arc::new(RwLock::new(KeptValues::default()));
        assert!(remote_settings(&env, &kept).agent_directories.is_empty());
        run(
            r#"(setq remote-host-agent-directories
                     '(("lab" . "/opt/me") ("leo@dev#22" . "~/bin") ("bad" . "") ("x" . x) 7))"#,
            &env,
            &ctx,
        );
        assert_eq!(
            remote_settings(&env, &kept).agent_directories,
            [
                ("lab".to_string(), "/opt/me".to_string()),
                ("leo@dev#22".to_string(), "~/bin".to_string()),
            ]
        );
    }

    fn run(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> ELispExp<GapBuffer> {
        let ast = Parser::new(src).next().expect("the test must parse");
        eval(&ast, env.clone(), ctx).unwrap_or_else(|why| panic!("evaluating {src}: {why:?}"))
    }

    fn wait_for_editor(ctx: &Ctx, env: &Arc<Env<Ctx>>, mut done: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !done() {
            assert!(Instant::now() < deadline, "editor said: {}", ctx.get_echo_message());
            ctx.tick(env);
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn remote_eshell_command_opens_a_shell_in_the_ssh_hosts_home() {
        let Some(agent) = built_agent() else {
            return;
        };
        let machine = Machine::new("eshell-command", "");
        machine.keep(&agent);
        machine.give(&agent, b"");
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        crate::tests::shipped::load_default_modules(&env, &ctx);
        run(
            &format!(
                "(progn (setq remote-ssh-program {:?})
                        (setq remote-agent-directory {:?})
                        (setq remote-batch t)
                        (setq eshell-shell 'sh)
                        (eshell))",
                machine.ssh(),
                machine.agents().display().to_string(),
            ),
            &env,
            &ctx,
        );
        assert_eq!(ctx.get_current_buffer_name(), "*eshell*");
        run("(eshell-remote)", &env, &ctx);
        assert_eq!(ctx.get_current_buffer_name(), "*Minibuffer*");
        run(r#"(progn (insert "dev") (minibuffer-confirm))"#, &env, &ctx);

        let remote = "*eshell*</ssh:dev:>";
        wait_for_editor(&ctx, &env, || ctx.get_current_buffer_name() == remote);
        assert!(run("(eshell-process)", &env, &ctx).is_truthy());
        run(r#"(process-send (eshell-process) "pwd\n")"#, &env, &ctx);
        let home = machine.0.join("home").display().to_string();
        wait_for_editor(&ctx, &env, || {
            ctx.with_buffer(remote, |buffer| buffer.text.to_string().contains(&home))
                .unwrap_or(false)
        });
        run(r#"(switch-to-buffer "*eshell*")"#, &env, &ctx);
        assert!(run("(eshell-process)", &env, &ctx).is_truthy());
    }

    #[test]
    fn remote_commands_show_the_ssh_error_and_remote_list_keeps_it() {
        let reason = "leo@dev: Permission denied (publickey,password).";
        let machine = Machine::new(
            "ssh-denied",
            &format!("printf '%s\\n' '{reason}' 'debug1: closed' >&2; exit 255"),
        );
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        crate::tests::shipped::load_default_modules(&env, &ctx);
        run(
            &format!(
                r#"(progn (setq remote-ssh-program {:?})
                          (setq password-cache-expiry nil)
                          (password-cache-add "ssh:leo@machine.example" "wrong")
                          (password-cache-add "ssh:leo@other.example" "cached"))"#,
                machine.ssh()
            ),
            &env,
            &ctx,
        );
        for (command, action) in [
            (r#"(eshell-remote "leo@dev#2222")"#, "Cannot open Eshell"),
            (r#"(dired "/ssh:leo@dev#2222:/tmp")"#, "Cannot list"),
            (r#"(find-file-async "/ssh:leo@dev#2222:/tmp/file")"#, "Cannot open"),
        ] {
            ctx.set_echo_message("");
            run(command, &env, &ctx);
            wait_for_editor(&ctx, &env, || {
                let message = ctx.get_echo_message();
                message.starts_with(action) && message.ends_with(reason)
            });
        }
        assert!(run(r#"(password-in-cache-p "ssh:leo@machine.example")"#, &env, &ctx).is_nil());
        assert!(run(r#"(password-in-cache-p "ssh:leo@other.example")"#, &env, &ctx).is_truthy());
        assert_eq!(ctx.get_current_buffer_name(), "*scratch*");
        run("(remote-list)", &env, &ctx);
        let listing = text(run("(buffer-string)", &env, &ctx)).unwrap();
        assert!(listing.contains("/ssh:leo@dev#2222:"));
        assert!(listing.contains(reason), "{listing}");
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

    /// Serves an agent in a thread of the test, on two pipes, and records the
    /// connection to it as `/ssh:dev:`'s in CTX, closed once unused for IDLE:
    /// what `connection` opens, without ssh, its threads the editor's and
    /// called `ssh dev`. Returned once the agent has said hello.
    fn served(ctx: &Ctx, idle: Option<Duration>) -> Arc<Connection> {
        let (agent_in, output) = std::io::pipe().expect("a pipe");
        let (input, agent_out) = std::io::pipe().expect("a pipe");
        std::thread::spawn(move || serve_agent(agent_in, agent_out));
        let spawn = |name: &str, body: Body| {
            ctx.spawn_work(name, move |_, stop, _| body(stop))
                .is_some()
        };
        let connection = Connection::over(
            "ssh dev",
            input,
            output,
            std::io::empty(),
            || {},
            &spawn,
            |_| {},
        )
        .expect("a connection");
        connection.close_when_unused(idle);
        connection.ready(DEADLINE).expect("the agent says hello");
        let connection = Arc::new(connection);
        ctx.connected("/ssh:dev:", Arc::clone(&connection));
        connection
    }

    /// Waits until CONNECTION has ended, at most `DEADLINE`, and returns how.
    fn ended(connection: &Connection) -> State {
        let deadline = Instant::now() + DEADLINE;
        while !connection.state().is_over() {
            assert!(Instant::now() < deadline, "the connection never ended");
            std::thread::sleep(Duration::from_millis(5));
        }
        connection.state()
    }

    #[test]
    fn a_connection_unused_for_its_idle_timeout_is_closed_but_not_while_a_process_runs() {
        let (ctx, _env) = create_global_env::<GapBuffer>().expect("global env");
        let idle = Duration::from_millis(200);
        let connection = served(&ctx, Some(idle));
        // A process that outlives the idle timeout keeps the connection.
        let started = connection
            .call(
                Op::Spawn,
                |w| {
                    w.text("sleep").count(1).text("0.6");
                    w.text(&std::env::temp_dir().to_string_lossy())
                        .count(0)
                        .bool(false)
                        .bool(false);
                },
                DEADLINE,
            )
            .expect("started");
        let number = Reader::new(&started.reply).u32().unwrap();
        let exit = connection.listen(Kind::Exit, number);
        assert_eq!(connection.processes(), 1);
        let started = Instant::now();
        while exit.try_recv().is_err() {
            assert!(
                !connection.state().is_over(),
                "closed with a process running"
            );
            assert!(started.elapsed() < DEADLINE, "the process never ended");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(started.elapsed() > idle, "the process outlived the timeout");
        // Unused from the `Exit`, a moment before the test sees it.
        let unused = Instant::now();
        assert_eq!(ended(&connection), State::Closed);
        assert!(unused.elapsed() >= idle / 2, "closed only once unused for it");
    }

    #[test]
    fn remote_disconnect_closes_the_connection_of_a_name() {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        let connection = served(&ctx, None);
        assert!(run("(remote-disconnect \"/ssh:dev:/tmp/x\")", &env, &ctx).is_truthy());
        assert_eq!(connection.state(), State::Closed);
        assert!(
            run("(remote-disconnect \"/ssh:dev:\")", &env, &ctx).is_nil(),
            "none open any more"
        );
        assert!(run("(remote-disconnect \"/tmp\")", &env, &ctx).is_nil());
    }

    #[test]
    fn stop_worker_with_the_name_of_a_connections_thread_closes_it() {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        let connection = served(&ctx, None);
        let names: Vec<String> = ctx
            .work()
            .threads()
            .into_iter()
            .map(|thread| thread.name)
            .collect();
        // `ssh dev errors` has ended already: the test gives it no errors.
        for name in ["ssh dev", "ssh dev out"] {
            assert!(names.iter().any(|job| job == name), "{name} in {names:?}");
        }
        assert!(run("(stop-worker \"ssh dev\")", &env, &ctx).is_truthy());
        assert_eq!(ended(&connection), State::Closed);
    }

    #[test]
    fn remote_list_shows_each_connection_with_its_state_and_d_closes_it() {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        env.set_variable("frame-width".into(), ELispExp::number(100.0));
        env.set_variable("frame-height".into(), ELispExp::number(24.0));
        for source in [
            include_str!("../../lisp/base/commands.lisp"),
            include_str!("../../lisp/base/debug.lisp"),
            include_str!("../../lisp/features/remote.lisp"),
        ] {
            run(&format!("(progn {source})"), &env, &ctx);
        }
        let connection = served(&ctx, None);
        let listed = run("(remote-connections)", &env, &ctx);
        let first = listed.iter().next().expect("one connection");
        let fields: Vec<_> = first.iter().collect();
        assert_eq!(fields.len(), 6, "{first:?}");
        assert!(matches!(&fields[0], ELispExp::String(prefix) if prefix.as_ref() == "/ssh:dev:"));
        assert!(matches!(&fields[1], ELispExp::Symbol(state) if state.as_ref() == "ready"));
        let listing = |env: &Arc<Env<Ctx>>, ctx: &Ctx| match run(
            r#"(with-current-buffer "*Remote Connections*" (lambda () (buffer-string)))"#,
            env,
            ctx,
        ) {
            ELispExp::String(text) => text.to_string(),
            other => panic!("expected the listing, got {other:?}"),
        };
        run("(remote-list)", &env, &ctx);
        let text = listing(&env, &ctx);
        let line = text.lines().nth(1).expect("a line for the connection");
        assert!(line.starts_with("/ssh:dev: "), "{text}");
        assert!(line.contains(" ready "), "{text}");
        run("(remote-list-disconnect)", &env, &ctx);
        assert_eq!(connection.state(), State::Closed);
        let text = listing(&env, &ctx);
        assert!(text.lines().nth(1).unwrap().contains(" closed "), "{text}");
    }

    /// The text of VALUE, a string; `None` for anything else.
    fn text(value: ELispExp<GapBuffer>) -> Option<String> {
        match value {
            ELispExp::String(text) => Some(text.to_string()),
            _ => None,
        }
    }

    /// The strings of VALUE, a list of them.
    fn texts(value: ELispExp<GapBuffer>) -> Vec<String> {
        value
            .iter()
            .map(|item| match item {
                ELispExp::String(text) => text.to_string(),
                other => panic!("a string, not {other:?}"),
            })
            .collect()
    }

    /// The `host-system-type` of this machine, the one the agents the tests
    /// serve run on too.
    const SYSTEM: &str = if cfg!(target_os = "macos") {
        "darwin"
    } else if cfg!(target_os = "linux") {
        "gnu/linux"
    } else {
        "berkeley-unix"
    };

    #[test]
    fn file_remote_p_and_file_local_name_take_a_remote_name_apart() {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        let said = |src: &str| text(run(src, &env, &ctx));
        assert_eq!(said(r#"(file-remote-p "/tmp/x")"#), None);
        let name = "/ssh:leo@dev#2222:/tmp/x";
        assert_eq!(
            said(&format!("(file-remote-p {name:?})")).as_deref(),
            Some("/ssh:leo@dev#2222:")
        );
        for (part, piece) in [
            ("method", "ssh"),
            ("user", "leo"),
            ("host", "dev#2222"),
            ("localname", "/tmp/x"),
        ] {
            assert_eq!(
                said(&format!("(file-remote-p {name:?} '{part})")).as_deref(),
                Some(piece),
                "{part}"
            );
        }
        assert_eq!(said(r#"(file-remote-p "/ssh:dev:/tmp/x" 'user)"#), None);
        assert_eq!(
            said(r#"(file-remote-p "/ssh:[::1]:/tmp" 'host)"#).as_deref(),
            Some("::1")
        );
        assert_eq!(
            said(r#"(file-local-name "/ssh:dev:/tmp/x")"#).as_deref(),
            Some("/tmp/x")
        );
        assert_eq!(
            said(r#"(file-local-name "notes.txt")"#).as_deref(),
            Some("notes.txt")
        );
        // A relative name is read in the working directory, here a remote one.
        let _scope = DirectoryScope::enter(Some("/ssh:dev:/tmp".into()));
        assert_eq!(said(r#"(file-remote-p "x")"#).as_deref(), Some("/ssh:dev:"));
        assert_eq!(said(r#"(file-local-name "x")"#).as_deref(), Some("/tmp/x"));
    }

    #[test]
    fn the_host_primitives_answer_for_this_machine_in_a_local_directory() {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        let system = run("(host-system-type)", &env, &ctx);
        assert!(
            matches!(&system, ELispExp::Symbol(name) if name.as_ref() == SYSTEM),
            "{system:?}"
        );
        run(r#"(setenv "RSEDIT_HOST_TEST" "here")"#, &env, &ctx);
        assert_eq!(
            text(run(r#"(host-getenv "RSEDIT_HOST_TEST")"#, &env, &ctx)).as_deref(),
            Some("here")
        );
        assert!(run(r#"(host-getenv "RSEDIT_HOST_TEST_UNSET")"#, &env, &ctx).is_nil());
        assert_eq!(
            texts(run("(host-getenv-names)", &env, &ctx)),
            texts(run("(getenv-names)", &env, &ctx))
        );
        // The PATH `setenv' gave: a program in it, and a file that may not
        // be run.
        let directory =
            std::env::temp_dir().join(format!("rsedit-host-executables-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let program = directory.join("rsedit-tool");
        std::fs::write(&program, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(directory.join("notes.txt"), "").unwrap();
        run(
            &format!("(setenv \"PATH\" {:?})", directory.display().to_string()),
            &env,
            &ctx,
        );
        let programs = texts(run("(host-executables)", &env, &ctx));
        let found = text(run(r#"(executable-find "rsedit-tool")"#, &env, &ctx));
        let not_runnable = run(r#"(executable-find "notes.txt")"#, &env, &ctx);
        let named = text(run(
            &format!("(executable-find {:?})", program.display().to_string()),
            &env,
            &ctx,
        ));
        let missing = run(r#"(executable-find "sh")"#, &env, &ctx);
        std::fs::remove_dir_all(&directory).unwrap();
        assert_eq!(programs, ["rsedit-tool"]);
        assert_eq!(found, Some(program.display().to_string()));
        assert!(not_runnable.is_nil());
        // A name with a directory is the file it names, whatever the PATH.
        assert_eq!(named, Some(program.display().to_string()));
        // Only the PATH `setenv' gave is looked in.
        assert!(missing.is_nil());
    }

    #[test]
    fn the_host_primitives_answer_for_the_agents_machine_in_a_remote_directory() {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        let connection = served(&ctx, None);
        // The login environment, found once first: a login shell may take
        // longer than a question answered at once waits.
        let reply = connection
            .call(Op::Env, |_| {}, DEADLINE)
            .expect("the login environment")
            .reply;
        let mut r = Reader::new(&reply);
        let login: Vec<(String, String)> = (0..r.count().unwrap())
            .map(|_| {
                let name = String::from_utf8_lossy(r.bytes().unwrap()).into_owned();
                (name, String::from_utf8_lossy(r.bytes().unwrap()).into_owned())
            })
            .collect();
        let path = login
            .iter()
            .find(|(name, _)| name == "PATH")
            .map(|(_, value)| value.clone());
        // What `setenv' changes stays on this machine.
        run(r#"(setenv "RSEDIT_HOST_ONLY_HERE" "here")"#, &env, &ctx);
        run(r#"(setenv "PATH" "/nowhere")"#, &env, &ctx);
        let _scope = DirectoryScope::enter(Some("/ssh:dev:/tmp".into()));
        let system = run("(host-system-type)", &env, &ctx);
        assert!(
            matches!(&system, ELispExp::Symbol(name) if name.as_ref() == SYSTEM),
            "{system:?}"
        );
        assert_eq!(text(run(r#"(host-getenv "PATH")"#, &env, &ctx)), path);
        assert!(run(r#"(host-getenv "RSEDIT_HOST_ONLY_HERE")"#, &env, &ctx).is_nil());
        let names = texts(run("(host-getenv-names)", &env, &ctx));
        assert!(names.iter().any(|name| name == "PATH"), "{names:?}");
        assert!(!names.iter().any(|name| name == "RSEDIT_HOST_ONLY_HERE"));
        assert!(names.is_sorted(), "{names:?}");
        let programs = texts(run("(host-executables)", &env, &ctx));
        assert!(programs.iter().any(|name| name == "sh"), "{programs:?}");
        // Found on the agent's PATH, not on the one `setenv' left here, and
        // by its name alone.
        assert_eq!(
            text(run(r#"(executable-find "sh")"#, &env, &ctx)).as_deref(),
            Some("sh")
        );
        assert!(run(r#"(executable-find "rsedit-no-such-tool")"#, &env, &ctx).is_nil());
        connection.close();
    }

    #[test]
    fn the_host_primitives_answer_nil_at_once_for_a_machine_that_is_connecting() {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        // An agent that never says hello.
        let (input, _silent) = std::io::pipe().expect("a pipe");
        let (_unread, output) = std::io::pipe().expect("a pipe");
        let connection = Connection::over(
            "ssh slow",
            input,
            output,
            std::io::empty(),
            || {},
            &spawn,
            |_| {},
        )
        .expect("a connection");
        let connection = Arc::new(connection);
        ctx.connected("/ssh:slow:", Arc::clone(&connection));
        assert_eq!(connection.state(), State::Connecting);
        let _scope = DirectoryScope::enter(Some("/ssh:slow:/tmp".into()));
        let asked = Instant::now();
        for src in [
            "(host-system-type)",
            r#"(host-getenv "PATH")"#,
            "(host-getenv-names)",
            "(host-executables)",
            r#"(executable-find "sh")"#,
        ] {
            assert!(run(src, &env, &ctx).is_nil(), "{src}");
        }
        assert!(asked.elapsed() < connection.timeout(), "none waits");
        connection.close();
    }

    #[test]
    fn eshell_runs_sh_on_a_machine_whose_login_shell_is_zsh() {
        let Some(agent) = built_agent() else {
            return;
        };
        // A Mac's login shell, whether or not this machine has zsh.
        let machine = Machine::new("zsh", "SHELL=/bin/zsh");
        machine.keep(&agent);
        machine.give(&agent, b"");
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        for source in [
            include_str!("../../lisp/base/commands.lisp"),
            include_str!("../../lisp/base/debug.lisp"),
            include_str!("../../lisp/features/completion-at-point.lisp"),
            include_str!("../../lisp/features/remote.lisp"),
            include_str!("../../lisp/features/eshell.lisp"),
        ] {
            run(&format!("(progn {source})"), &env, &ctx);
        }
        let (connection, _) = machine.connect();
        connection.ready(DEADLINE).expect("the agent says hello");
        connection
            .call(Op::Env, |_| {}, DEADLINE)
            .expect("the login environment");
        let connection = Arc::new(connection);
        ctx.connected("/ssh:dev:", Arc::clone(&connection));
        let _scope = DirectoryScope::enter(Some("/ssh:dev:/tmp".into()));
        assert_eq!(
            text(run(r#"(host-getenv "SHELL")"#, &env, &ctx)).as_deref(),
            Some("/bin/zsh")
        );
        let shell = run("(eshell--default-shell)", &env, &ctx);
        assert!(
            matches!(&shell, ELispExp::Symbol(name) if name.as_ref() == "sh"),
            "{shell:?}"
        );
        connection.close();
    }
}
