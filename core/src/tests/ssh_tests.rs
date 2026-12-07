//! What ssh is told and what comes back before the first frame: the
//! arguments; the script, through `sh -c`, runs the rsedit it finds with
//! `--attach-stdio NAME`, and without one asks for it, keeps the copy `dd`
//! reads and runs it; the agent's runs the copy of its version and no other;
//! the text before a hello is skipped; a need is named as Rust names systems;
//! `ssh -G` is asked as ssh is, and read. With `RSEDIT_SSH_TEST_HOST`, a real
//! ssh.
//!
//! Design: `doc/architettura-editor.typ, <remoto-connessione>`.
#[cfg(test)]
mod tests {
    use crate::wire::{
        Frame, Greeting, HEADER, Kind, MAX_PREAMBLE, SshHost, Unheard, WindowsShell, agent_script,
        agent_script_in, attach_script, config_arguments, read_config, read_greeting, script,
        send_program, sh_c, ssh_arguments, write_frame,
    };
    use crate::{FromServer, SCREEN_PROTOCOL, ScreenHello};
    use std::io::{Cursor, Read, Write};
    use std::process::{Command, Stdio};
    use std::sync::mpsc;
    use std::time::Duration;

    /// How long a script, or a real ssh, may take at most.
    const DEADLINE: Duration = Duration::from_secs(60);

    /// An rsedit that says how it was run, then repeats its input.
    const FAKE: &str = "#!/bin/sh\nprintf 'ran %s\\n' \"$*\"\nexec cat\n";

    #[test]
    fn powershell_is_detected_with_or_without_the_error_id() {
        for error in [
            "sh: The term 'sh' is not recognized as a name of a cmdlet",
            "+ sh -c 'script'\n    + FullyQualifiedErrorId : CommandNotFoundException",
            "Missing '(' after 'if' in if statement.",
        ] {
            assert_eq!(WindowsShell::from_errors(error), Some(WindowsShell::PowerShell));
        }
        assert_eq!(WindowsShell::from_errors("Permission denied (publickey)."), None);
    }

    #[test]
    fn a_machine_is_user_host_and_port_and_ssh_gets_them_before_the_command() {
        let host = SshHost::parse("leo@[::1]#2222").unwrap();
        let expected = SshHost {
            user: Some("leo".into()),
            host: "::1".into(),
            port: Some(2222),
        };
        assert_eq!(host, expected);
        assert_eq!(host.to_string(), "leo@[::1]#2222");
        assert_eq!(SshHost::parse("dev").unwrap().to_string(), "dev");
        for refused in [
            "",
            "@dev",
            "leo@",
            "dev#0",
            "dev#x",
            "dev#70000",
            "-oProxyCommand=x",
            "-l@dev",
        ] {
            assert!(
                SshHost::parse(refused).is_err(),
                "{refused:?} names no machine"
            );
        }
        assert_eq!(
            ssh_arguments(&host, true, &["-v".into()], "true"),
            [
                "-T",
                "-e",
                "none",
                "-o",
                "ControlMaster=no",
                "-o",
                "ClearAllForwardings=yes",
                "-o",
                "ForwardX11=no",
                "-o",
                "ForwardAgent=no",
                "-o",
                "ServerAliveInterval=15",
                "-o",
                "ServerAliveCountMax=3",
                "-o",
                "BatchMode=yes",
                "-l",
                "leo",
                "-p",
                "2222",
                "-v",
                "::1",
                "true",
            ]
        );
        let plain = ssh_arguments(&SshHost::parse("dev").unwrap(), false, &[], "true");
        assert_eq!(plain.len(), 17);
        assert_eq!(plain[15..], ["dev", "true"]);
    }

    /// Returns a directory of the test's own, empty, with `tools/`: the
    /// programs the script runs, and no rsedit.
    #[cfg(unix)]
    fn scratch(tag: &str) -> (std::path::PathBuf, String) {
        let dir = std::env::temp_dir().join(format!("rsedit-ssh-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let tools = dir.join("tools");
        std::fs::create_dir_all(&tools).unwrap();
        for tool in ["sh", "uname", "mkdir", "dd", "chmod", "mv", "cat"] {
            let found = ["/bin", "/usr/bin"]
                .iter()
                .map(|bin| std::path::Path::new(bin).join(tool))
                .find(|path| path.exists())
                .unwrap_or_else(|| panic!("{tool} is installed"));
            std::os::unix::fs::symlink(found, tools.join(tool)).unwrap();
        }
        let tools = tools.to_str().unwrap().to_string();
        (dir, tools)
    }

    /// Writes FAKE, executable, as DIR/rsedit.
    #[cfg(unix)]
    fn fake_in(dir: &std::path::Path) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join("rsedit"), FAKE).unwrap();
        std::fs::set_permissions(dir.join("rsedit"), std::fs::Permissions::from_mode(0o755))
            .unwrap();
    }

    /// Returns what the attach script of the session work writes through
    /// `sh -c`, run with PATH and HOME and nothing on its input.
    #[cfg(unix)]
    fn attach_output(path: &str, home: &std::path::Path) -> String {
        let output = Command::new("/bin/sh")
            .arg("-c")
            .arg(sh_c(&attach_script("9.9.9", "work")))
            .env_clear()
            .env("PATH", path)
            .env("HOME", home)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        String::from_utf8(output.stdout).unwrap()
    }

    #[cfg(unix)]
    #[test]
    fn the_script_runs_the_rsedit_it_finds_with_attach_stdio() {
        let (dir, tools) = scratch("found");
        let home = dir.join("home");
        let bin = dir.join("bin");
        fake_in(&bin);
        let path = format!("{}:{tools}", bin.display());
        assert_eq!(attach_output(&path, &home), "ran --attach-stdio work\n");
        // Not in the PATH: in ~/.local/bin.
        fake_in(&home.join(".local/bin"));
        assert_eq!(attach_output(&tools, &home), "ran --attach-stdio work\n");
        let quoted = Command::new("/bin/sh")
            .arg("-c")
            .arg(sh_c("printf %s \"it's\""))
            .output()
            .unwrap();
        assert_eq!(quoted.stdout, b"it's");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn without_rsedit_the_script_asks_for_it_keeps_the_copy_and_runs_it() {
        use std::os::unix::fs::PermissionsExt;
        let (dir, tools) = scratch("need");
        let home = dir.join("home");
        let mut child = Command::new("/bin/sh")
            .arg("-c")
            .arg(sh_c(&attach_script("9.9.9", "work")))
            .env_clear()
            .env("PATH", &tools)
            .env("HOME", &home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut input = child.stdin.take().unwrap();
        let mut output = child.stdout.take().unwrap();
        let (done, exchanged) = mpsc::channel();
        std::thread::spawn(move || {
            let need = read_greeting(&mut output, &mut Vec::new()).ok();
            send_program(&mut input, FAKE.as_bytes()).unwrap();
            // What follows the copy reaches it, intact.
            input.write_all(b"after\n").unwrap();
            drop(input);
            let mut rest = String::new();
            output.read_to_string(&mut rest).unwrap();
            let _ = done.send((need, rest));
        });
        let (need, rest) = exchanged
            .recv_timeout(DEADLINE)
            .expect("the script in time");
        let this = (std::env::consts::OS.into(), std::env::consts::ARCH.into());
        assert_eq!(need, Some(Greeting::Need(this.0, this.1)));
        assert_eq!(rest, "ran --attach-stdio work\nafter\n");
        assert!(child.wait().unwrap().success());
        let copy = home.join(".cache/rsedit/server/9.9.9/rsedit");
        assert_eq!(std::fs::read_to_string(&copy).unwrap(), FAKE);
        let mode = std::fs::metadata(&copy).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
        // The next time, the copy runs at once.
        assert_eq!(attach_output(&tools, &home), "ran --attach-stdio work\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_text_before_a_hello_is_skipped_wherever_the_hello_starts() {
        // Ten bytes of content: the header's first byte is a new line.
        let mut frame = Vec::new();
        let hello = Frame {
            kind: Kind::Hello,
            number: 0,
            body: b"0123456789".to_vec(),
        };
        write_frame(&mut frame, &hello).unwrap();
        for before in [&b""[..], b"motd\n", b"Last login\r\nno end of line"] {
            let all = [before, &frame].concat();
            let mut input = &all[..];
            let mut skipped = Vec::new();
            let greeting = read_greeting(&mut input, &mut skipped).ok();
            assert_eq!(
                greeting,
                Some(Greeting::Hello(frame[..HEADER].try_into().unwrap()))
            );
            assert_eq!(skipped, before);
            assert_eq!(input, &frame[HEADER..], "nothing after the header read");
        }
        // The screen's hello, as the agent's.
        let mut all = b"motd\n".to_vec();
        FromServer::Hello(ScreenHello {
            protocol: SCREEN_PROTOCOL,
            version: "1.2.3".into(),
        })
        .write_to(&mut all)
        .unwrap();
        let mut input = &all[..];
        let Ok(Greeting::Hello(header)) = read_greeting(&mut input, &mut Vec::new()) else {
            panic!("the screen's hello");
        };
        let mut rest = Cursor::new(header).chain(input);
        assert!(matches!(
            FromServer::read_from(&mut rest, None),
            Ok(Some(FromServer::Hello(hello))) if hello.version == "1.2.3"
        ));
    }

    #[test]
    fn a_need_is_named_as_rust_names_systems_and_endless_text_is_refused() {
        let mut skipped = Vec::new();
        let mut input = &b"motd\nRSEDIT-NEED Darwin arm64\nRSEDIT-FAILED\n"[..];
        assert_eq!(
            read_greeting(&mut input, &mut skipped).ok(),
            Some(Greeting::Need("macos".into(), "aarch64".into()))
        );
        assert_eq!(skipped, b"motd\n");
        assert_eq!(
            read_greeting(&mut input, &mut skipped).ok(),
            Some(Greeting::Failed)
        );
        let mut input = &b"no end of line RSEDIT-NEED Linux amd64\n"[..];
        assert_eq!(
            read_greeting(&mut input, &mut Vec::new()).ok(),
            Some(Greeting::Need("linux".into(), "x86_64".into()))
        );
        let mut input = &b"RSEDIT-NEED but not one\n"[..];
        assert!(matches!(
            read_greeting(&mut input, &mut Vec::new()),
            Err(Unheard::Ended)
        ));
        let endless = vec![b'x'; MAX_PREAMBLE + HEADER + 1];
        let mut skipped = Vec::new();
        assert!(matches!(
            read_greeting(&mut &endless[..], &mut skipped),
            Err(Unheard::TooLong)
        ));
        assert!(skipped.len() > MAX_PREAMBLE);
    }

    #[test]
    fn ssh_g_is_asked_with_the_user_the_port_and_the_options_and_its_answer_read() {
        let host = SshHost::parse("leo@dev#2222").unwrap();
        assert_eq!(
            config_arguments(&host, &["-F".into(), "cfg".into()]),
            ["-G", "-l", "leo", "-p", "2222", "-F", "cfg", "dev"]
        );
        assert_eq!(
            config_arguments(&SshHost::parse("dev").unwrap(), &[]),
            ["-G", "dev"]
        );
        let printed = "user leo\nhostname 10.0.0.7\nport 2222\naddressfamily any\n";
        assert_eq!(
            read_config(printed),
            Some(SshHost {
                user: Some("leo".into()),
                host: "10.0.0.7".into(),
                port: Some(2222),
            })
        );
        assert_eq!(read_config("user leo\nport 22\n"), None);
        assert_eq!(read_config("user leo\nhostname dev\nport x\n"), None);
    }

    /// Returns what the agent's script writes through `sh -c`, run with PATH
    /// and HOME and nothing on its input.
    #[cfg(unix)]
    fn agent_output(path: &str, home: &std::path::Path) -> String {
        script_output(&agent_script("9.9.9"), path, home)
    }

    /// Returns what SCRIPT writes through `sh -c`, run with PATH and HOME and
    /// nothing on its input.
    #[cfg(unix)]
    fn script_output(script: &str, path: &str, home: &std::path::Path) -> String {
        let output = Command::new("/bin/sh")
            .arg("-c")
            .arg(sh_c(script))
            .env_clear()
            .env("PATH", path)
            .env("HOME", home)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        String::from_utf8(output.stdout).unwrap()
    }

    #[cfg(unix)]
    #[test]
    fn the_agent_script_runs_the_copy_of_its_version_and_no_other() {
        use std::os::unix::fs::PermissionsExt;
        let (dir, tools) = scratch("agent");
        let home = dir.join("home");
        // One in the PATH is not the editor's: not run.
        let bin = dir.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(bin.join("rsedit-agent"), FAKE).unwrap();
        std::fs::set_permissions(
            bin.join("rsedit-agent"),
            std::fs::Permissions::from_mode(0o755),
        )
        .unwrap();
        let path = format!("{}:{tools}", bin.display());
        let asked = agent_output(&path, &home);
        assert!(asked.starts_with("RSEDIT-NEED "), "{asked:?}");
        assert!(asked.ends_with("RSEDIT-FAILED\n"), "{asked:?}");
        let kept = home.join(".cache/rsedit/agent/9.9.9");
        std::fs::create_dir_all(&kept).unwrap();
        std::fs::write(kept.join("rsedit-agent"), FAKE).unwrap();
        std::fs::set_permissions(
            kept.join("rsedit-agent"),
            std::fs::Permissions::from_mode(0o700),
        )
        .unwrap();
        assert_eq!(agent_output(&path, &home), "ran \n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn the_agent_script_given_a_directory_runs_the_copy_kept_there() {
        use std::os::unix::fs::PermissionsExt;
        let (dir, tools) = scratch("agent-in");
        let home = dir.join("home");
        let elsewhere = dir.join("opt");
        let keep = |base: &std::path::Path| {
            let kept = base.join("rsedit/agent/9.9.9");
            std::fs::create_dir_all(&kept).unwrap();
            std::fs::write(kept.join("rsedit-agent"), FAKE).unwrap();
            std::fs::set_permissions(
                kept.join("rsedit-agent"),
                std::fs::Permissions::from_mode(0o700),
            )
            .unwrap();
        };
        // One in the cache directory is not the one asked for.
        keep(&home.join(".cache"));
        let absolute = elsewhere.display().to_string();
        let asked = script_output(&agent_script_in(&absolute, "9.9.9"), &tools, &home);
        assert!(asked.starts_with("RSEDIT-NEED "), "{asked:?}");
        keep(&elsewhere);
        assert_eq!(
            script_output(&agent_script_in(&absolute, "9.9.9"), &tools, &home),
            "ran \n"
        );
        // From the home over there, a quote and a blank in the name.
        let quoted = home.join("it's mine");
        keep(&quoted);
        assert_eq!(
            script_output(&agent_script_in("~/it's mine", "9.9.9"), &tools, &home),
            "ran \n"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// With `RSEDIT_SSH_TEST_HOST`, `[USER@]HOST[#PORT]` that ssh reaches
    /// with no password: `cat` run there through the script gives back a
    /// hello's frame and every byte, `~.` among them.
    #[test]
    fn a_real_ssh_carries_every_byte_both_ways() {
        let Ok(host) = std::env::var("RSEDIT_SSH_TEST_HOST") else {
            eprintln!("skipped: RSEDIT_SSH_TEST_HOST names no machine");
            return;
        };
        let host = SshHost::parse(&host).unwrap();
        let echo = script(&["$(command -v cat)"], "${TMPDIR:-/tmp}", "cat", &[]);
        let mut child = Command::new("ssh")
            .args(ssh_arguments(&host, true, &[], &sh_c(&echo)))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut sent = Vec::new();
        let hello = Frame {
            kind: Kind::Hello,
            number: 0,
            body: (0..=255).chain(*b"\n~.\n").collect(),
        };
        write_frame(&mut sent, &hello).unwrap();
        let mut input = child.stdin.take().unwrap();
        let mut output = child.stdout.take().unwrap();
        let (done, echoed) = mpsc::channel();
        let written = sent.clone();
        std::thread::spawn(move || {
            input.write_all(&written).unwrap();
            drop(input);
            let greeting = read_greeting(&mut output, &mut Vec::new()).ok();
            let mut rest = Vec::new();
            output.read_to_end(&mut rest).unwrap();
            let _ = done.send((greeting, rest));
        });
        let (greeting, rest) = echoed.recv_timeout(DEADLINE).expect("ssh in time");
        assert_eq!(
            greeting,
            Some(Greeting::Hello(sent[..HEADER].try_into().unwrap()))
        );
        assert_eq!(rest, sent[HEADER..]);
        assert!(child.wait().unwrap().success());
    }
}
