//! Remote files, through a false ssh the test writes, as `remote_tests` does,
//! and the real agent above `deps/` (without it, these tests say they
//! skipped): `find-file-async` opens a remote file once its host is
//! connected, its `~` the remote home, while the synchronous primitives do
//! not wait for a host connecting; a remote buffer is reread, by
//! `revert-buffer` and its variant; the same file under two aliases of a host
//! is one buffer. A slow read on a host does not hold up a file of this
//! machine: the lanes count each host apart.
//!
//! Design: `doc/architettura-editor.typ, <remoto-file>`.
#[cfg(all(test, unix))]
mod tests {
    use crate::buffer::gap_buffer::GapBuffer;
    use crate::editor::file_io::Lane;
    use crate::host::remote::bootstrap::AGENT;
    use crate::{ELispExp, EditorState, Env, Parser, create_global_env, eval};
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, mpsc};
    use std::time::{Duration, Instant};

    /// How long a connection may take to open, at most.
    const DEADLINE: Duration = Duration::from_secs(300);

    /// The machine the false ssh says every name reaches, with `-G`: `dev`
    /// and `alias` are one.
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
    /// home and the cache over there, with AGENT kept there already and given
    /// to the editor, so that a connection opens at once.
    struct Machine(PathBuf);

    impl Machine {
        fn new(tag: &str, agent: &Path) -> Machine {
            let dir = std::env::temp_dir()
                .join(format!("rsedit-remote-file-{}-{tag}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(dir.join("home")).unwrap();
            let ssh = format!(
                "#!/bin/sh\n\
                 if [ \"$1\" = -G ]; then printf '{SAID}'; exit 0; fi\n\
                 for last; do :; done\n\
                 HOME='{home}' XDG_CACHE_HOME='{cache}' SHELL=/bin/sh\n\
                 export HOME XDG_CACHE_HOME SHELL\n\
                 exec /bin/sh -c \"$last\"\n",
                SAID = SAID.replace('\n', "\\n"),
                home = dir.join("home").display(),
                cache = dir.join("cache").display(),
            );
            std::fs::write(dir.join("ssh"), ssh).unwrap();
            std::fs::set_permissions(dir.join("ssh"), std::fs::Permissions::from_mode(0o755))
                .unwrap();
            let system = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);
            let given = dir.join("agents").join(system);
            let kept = dir
                .join("cache/rsedit/agent")
                .join(env!("CARGO_PKG_VERSION"));
            for place in [given, kept] {
                std::fs::create_dir_all(&place).unwrap();
                std::fs::copy(agent, place.join(AGENT)).unwrap();
            }
            Machine(dir)
        }

        /// The home over there.
        fn home(&self) -> String {
            self.0.join("home").display().to_string()
        }

        /// Writes TEXT to the file NAME in the home over there.
        fn write(&self, name: &str, text: &str) {
            std::fs::write(self.0.join("home").join(name), text).unwrap();
        }

        /// An editor whose connections reach this machine.
        fn editor(&self) -> (Ctx, Arc<Env<Ctx>>) {
            let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
            let ssh = self.0.join("ssh").display().to_string();
            let agents = self.0.join("agents").display().to_string();
            run(&format!("(setq remote-ssh-program {ssh:?})"), &env, &ctx);
            run(
                &format!("(setq remote-agent-directory {agents:?})"),
                &env,
                &ctx,
            );
            (ctx, env)
        }
    }

    impl Drop for Machine {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn run(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> ELispExp<GapBuffer> {
        let ast = Parser::new(src).next().expect("the test must parse");
        eval(&ast, env.clone(), ctx).unwrap_or_else(|why| panic!("evaluating {src}: {why:?}"))
    }

    fn text(value: &ELispExp<GapBuffer>) -> Option<String> {
        match value {
            ELispExp::String(text) => Some(text.to_string()),
            _ => None,
        }
    }

    /// Ticks the editor until DONE says so, at most `DEADLINE`.
    fn until(ctx: &Ctx, env: &Arc<Env<Ctx>>, what: &str, done: impl Fn() -> bool) {
        let deadline = Instant::now() + DEADLINE;
        while !done() {
            ctx.tick(env);
            assert!(Instant::now() < deadline, "{what}: never");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Opens NAME with `find-file-async`, waits for its callback, and returns
    /// the buffer's name it was called with.
    fn open(ctx: &Ctx, env: &Arc<Env<Ctx>>, name: &str) -> Option<String> {
        run("(setq remote-file-opened 'waiting)", env, ctx);
        let asked =
            format!("(find-file-async {name:?} (lambda (name) (setq remote-file-opened name)))");
        assert!(run(&asked, env, ctx).is_truthy(), "{name} refused");
        let waiting = || matches!(run("remote-file-opened", env, ctx), ELispExp::Symbol(name) if name.as_ref() == "waiting");
        until(ctx, env, "the callback of find-file-async", || !waiting());
        text(&run("remote-file-opened", env, ctx))
    }

    /// The file and the text of the buffer NAME.
    fn visited(ctx: &Ctx, name: &str) -> (Option<String>, String) {
        ctx.with_buffer(name, |buf| (buf.file_path.clone(), buf.text.to_string()))
            .expect("the buffer")
    }

    fn close_all(ctx: &Ctx) {
        for (_, connection) in ctx.all_connections() {
            connection.close();
        }
    }

    #[test]
    fn find_file_async_opens_a_remote_file_once_connected_with_tilde_from_its_home() {
        let Some(agent) = built_agent() else {
            return;
        };
        let machine = Machine::new("open", &agent);
        machine.write("notes.txt", "over there\n");
        let (ctx, env) = machine.editor();
        run("(setq remote-file-opened 'waiting)", &env, &ctx);
        assert!(
            run(
                "(find-file-async \"/ssh:dev:~/notes.txt\" (lambda (name) (setq remote-file-opened name)))",
                &env,
                &ctx
            )
            .is_truthy()
        );
        let said = ctx.get_echo_message();
        assert!(said.starts_with("Connecting to /ssh:dev:"), "{said}");
        until(
            &ctx,
            &env,
            "the callback of find-file-async",
            || !matches!(run("remote-file-opened", &env, &ctx), ELispExp::Symbol(name) if name.as_ref() == "waiting"),
        );
        let name = text(&run("remote-file-opened", &env, &ctx)).expect("a buffer's name");
        assert_eq!(name, "notes.txt");
        assert_eq!(ctx.get_current_buffer_name(), "notes.txt");
        assert_eq!(
            visited(&ctx, &name),
            (
                Some(format!("/ssh:dev:{}/notes.txt", machine.home())),
                "over there\n".to_string()
            )
        );
        let said = ctx.get_echo_message();
        assert!(said.contains("Opened /ssh:dev:~/notes.txt"), "{said}");
        let read = run("(read-file-to-string \"/ssh:dev:~/notes.txt\")", &env, &ctx);
        assert_eq!(text(&read).as_deref(), Some("over there\n"));
        // A host not connected yet: the synchronous primitives do not wait.
        assert!(run("(find-file \"/ssh:other:~/notes.txt\")", &env, &ctx).is_nil());
        let said = ctx.get_echo_message();
        assert!(said.contains("/ssh:other: is connecting"), "{said}");
        close_all(&ctx);
    }

    #[test]
    fn a_remote_buffer_is_reread_by_revert_buffer_and_its_async_variant() {
        let Some(agent) = built_agent() else {
            return;
        };
        let machine = Machine::new("revert", &agent);
        machine.write("notes.txt", "first\n");
        let (ctx, env) = machine.editor();
        let name = open(&ctx, &env, "/ssh:dev:~/notes.txt").expect("opened");
        let reads = |want: &'static str| {
            let ctx = &ctx;
            let name = name.clone();
            move || visited(ctx, &name).1 == want
        };
        machine.write("notes.txt", "second\n");
        assert!(run("(revert-buffer-async)", &env, &ctx).is_truthy());
        until(&ctx, &env, "revert-buffer-async", reads("second\n"));
        // Its host disconnected: the synchronous revert does not wait, the
        // asynchronous one reads once the host is connected again.
        assert!(run("(remote-disconnect \"/ssh:dev:\")", &env, &ctx).is_truthy());
        machine.write("notes.txt", "third\n");
        assert!(run("(revert-buffer)", &env, &ctx).is_nil());
        let said = ctx.get_echo_message();
        assert!(said.contains("/ssh:dev: is connecting"), "{said}");
        assert!(run("(revert-buffer-async)", &env, &ctx).is_truthy());
        until(
            &ctx,
            &env,
            "revert-buffer-async, connecting",
            reads("third\n"),
        );
        machine.write("notes.txt", "fourth\n");
        assert!(run("(revert-buffer)", &env, &ctx).is_truthy());
        assert!(reads("fourth\n")());
        close_all(&ctx);
    }

    #[test]
    fn the_same_file_under_two_aliases_of_a_host_is_one_buffer() {
        let Some(agent) = built_agent() else {
            return;
        };
        let machine = Machine::new("alias", &agent);
        machine.write("notes.txt", "once\n");
        let (ctx, env) = machine.editor();
        let name = open(&ctx, &env, "/ssh:dev:~/notes.txt").expect("opened");
        let buffers = ctx.buffer_names().len();
        let again = open(&ctx, &env, "/ssh:alias:~/notes.txt");
        assert_eq!(again.as_deref(), Some(name.as_str()));
        assert_eq!(ctx.buffer_names().len(), buffers);
        assert_eq!(
            visited(&ctx, &name).0,
            Some(format!("/ssh:dev:{}/notes.txt", machine.home()))
        );
        close_all(&ctx);
    }

    #[test]
    fn a_slow_read_on_a_host_does_not_hold_up_a_file_of_this_machine() {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        // Two reads on dev that last until let go: its lane is full.
        let mut releases = Vec::new();
        for name in ["a", "b"] {
            let (release, released) = mpsc::channel::<()>();
            releases.push(release);
            assert!(
                ctx.start_file_io(
                    Lane::Read,
                    format!("file:/ssh:dev:/slow/{name}"),
                    "Opening",
                    None,
                    None,
                    move || {
                        let _ = released.recv_timeout(DEADLINE);
                    },
                    |_, _, ()| {}
                )
                .is_some()
            );
        }
        assert!(
            ctx.start_file_io(
                Lane::Read,
                "file:/ssh:dev:/slow/c".into(),
                "Opening",
                None,
                None,
                || (),
                |_, _, ()| {}
            )
            .is_none(),
            "a third read on dev waits for a lane"
        );
        let dir =
            std::env::temp_dir().join(format!("rsedit-remote-file-{}-here", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let here = dir.join("here.txt");
        std::fs::write(&here, "here\n").unwrap();
        let name = open(&ctx, &env, &here.display().to_string());
        assert_eq!(name.as_deref(), Some("here.txt"));
        assert_eq!(visited(&ctx, "here.txt").1, "here\n");
        assert!(ctx.file_io_busy("file:/ssh:dev:/slow/a"));
        drop(releases);
        until(&ctx, &env, "the reads on dev", || ctx.file_io_idle());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
