//! Remote files, through a false ssh the test writes, as `remote_tests` does,
//! and the real agent above `deps/` (without it, these tests say they
//! skipped): `find-file-async` opens a remote file once its host is
//! connected, its `~` the remote home, while the synchronous primitives do
//! not wait for a host connecting; a remote buffer is reread, by
//! `revert-buffer` and its variant; the same file under two aliases of a host
//! is one buffer. A slow read on a host does not hold up a file of this
//! machine: the lanes count each host apart. A remote buffer is saved over
//! there, a change there is a conflict, and a connection lost while writing
//! leaves the save uncertain; files are made, renamed, copied and deleted
//! there, and copied from one machine to the other byte for byte. Through a
//! false ssh that holds what it is sent: the completion of a name asks the
//! machine at the first key and not at the next, until the answer is
//! forgotten; a question waits no longer than `remote-timeout`, and none for
//! a machine not open, which it opens; dired connects first. A name after
//! `/ssh:` completes to the hosts `remote-hosts` names.
//!
//! Design: `doc/architettura-editor.typ, <remoto-file>`.
#[cfg(all(test, unix))]
mod tests {
    use crate::buffer::gap_buffer::GapBuffer;
    use crate::editor::file_io::Lane;
    use crate::host::remote::bootstrap::{AGENT, agent_name};
    use crate::host::remote::connection::Connection;
    use crate::paths::split_for_completion;
    use crate::jobs::autosave::auto_save_path;
    use crate::{
        ELispExp, EditorState, Env, KeyCode, KeyEvent, KeyModifiers, Parser, create_global_env,
        eval,
    };
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, mpsc};
    use std::time::{Duration, Instant};

    /// How long a connection may take to open, at most.
    const DEADLINE: Duration = Duration::from_secs(300);

    /// How long the false ssh of [`Machine::delay`] holds what it is sent.
    const DELAY: Duration = Duration::from_millis(600);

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
            let system = agent_name(std::env::consts::OS, std::env::consts::ARCH);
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

        /// The path of NAME in the home over there.
        fn there(&self, name: &str) -> PathBuf {
            self.0.join("home").join(name)
        }

        /// The directory of this machine's own files, made.
        fn here(&self) -> PathBuf {
            let here = self.0.join("here");
            std::fs::create_dir_all(&here).unwrap();
            here
        }

        /// Where the editor keeps its recovery copies.
        fn saves(&self) -> String {
            self.0.join("saves").display().to_string()
        }

        /// Makes the false ssh pass on only the first BYTES the editor sends:
        /// a connection opened afterwards ends there, as one whose network
        /// went away.
        fn cut_after(&self, bytes: usize) {
            let ssh = self.0.join("ssh");
            let script = std::fs::read_to_string(&ssh).unwrap().replace(
                "exec /bin/sh -c \"$last\"",
                &format!("dd bs=1 count={bytes} 2>/dev/null | /bin/sh -c \"$last\""),
            );
            std::fs::write(&ssh, script).unwrap();
        }

        /// Makes the false ssh hold what the editor sends for HELD before
        /// passing it on: each question is a round that long.
        fn delay(&self, held: Duration) {
            let ssh = self.0.join("ssh");
            let script = std::fs::read_to_string(&ssh).unwrap().replace(
                "exec /bin/sh -c \"$last\"",
                &format!(
                    "held=$(mktemp '{dir}/held.XXXXXX')\n\
                     while :; do\n\
                     dd bs=65536 count=1 of=\"$held\" 2>/dev/null\n\
                     [ -s \"$held\" ] || break\n\
                     sleep {seconds}; cat \"$held\"\n\
                     done | /bin/sh -c \"$last\"",
                    dir = self.0.display(),
                    seconds = held.as_secs_f64(),
                ),
            );
            std::fs::write(&ssh, script).unwrap();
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
            run(
                &format!("(setq auto-save-directory {:?})", self.saves()),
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

    /// The strings of the list VALUE.
    fn strings(value: &ELispExp<GapBuffer>) -> Vec<String> {
        value.split_list().0.iter().filter_map(text).collect()
    }

    /// The connection of PREFIX.
    fn connection(ctx: &Ctx, prefix: &str) -> Arc<Connection> {
        ctx.all_connections()
            .into_iter()
            .find(|(open, _)| open == prefix)
            .map(|(_, connection)| connection)
            .unwrap_or_else(|| panic!("no connection for {prefix}"))
    }

    fn close_all(ctx: &Ctx) {
        for (_, connection) in ctx.all_connections() {
            connection.close();
        }
    }

    /// Runs CALL, a save given `(lambda (done) (setq remote-file-saved
    /// done))` where it says AFTER, waits for that callback, and returns
    /// whether it said the file was written.
    fn save(ctx: &Ctx, env: &Arc<Env<Ctx>>, call: &str) -> bool {
        run("(setq remote-file-saved 'waiting)", env, ctx);
        let call = call.replace("AFTER", "(lambda (done) (setq remote-file-saved done))");
        assert!(run(&call, env, ctx).is_truthy(), "{call} refused");
        let waiting = || matches!(run("remote-file-saved", env, ctx), ELispExp::Symbol(name) if name.as_ref() == "waiting");
        until(ctx, env, "the callback of the save", || !waiting());
        run("remote-file-saved", env, ctx).is_truthy()
    }

    fn modified(ctx: &Ctx, name: &str) -> bool {
        ctx.with_buffer(name, |buf| buf.is_modified)
            .expect("the buffer")
    }

    fn press(ctx: &Ctx, env: &Arc<Env<Ctx>>, code: KeyCode) {
        ctx.handle_key_event(
            KeyEvent {
                code,
                modifiers: KeyModifiers::default(),
            },
            env,
        );
    }

    #[test]
    fn desktop_reconnects_remote_views_and_can_exclude_them() {
        let Some(agent) = built_agent() else {
            return;
        };
        let machine = Machine::new("desktop", &agent);
        machine.write("notes.txt", "over there\n");
        let desktop = || {
            let (ctx, env) = machine.editor();
            for name in ["commands", "debug", "desktop"] {
                let body = crate::tests::shipped::module_source(name);
                run(&format!("(progn {body})"), &env, &ctx);
            }
            ctx.start_session_saver(&env, Ok(machine.here()));
            (ctx, env)
        };
        let (ctx, env) = desktop();
        open(&ctx, &env, "/ssh:dev:~/notes.txt").expect("remote file");
        run("(goto-char 4)", &env, &ctx);
        run("(desktop-save)", &env, &ctx);
        close_all(&ctx);
        let (ctx, env) = desktop();
        run("(desktop-read)", &env, &ctx);
        assert!(ctx.get_current_buffer_name().starts_with("*Desktop "));
        until(&ctx, &env, "reading the remote desktop", || {
            run("desktop--queue", &env, &ctx).is_nil()
        });
        assert_eq!(ctx.get_current_buffer_name(), "notes.txt", "{:?}", ctx.get_logs());
        assert!(run("(= (point) 4)", &env, &ctx).is_truthy());
        close_all(&ctx);
        let (ctx, env) = desktop();
        run("(setq desktop-include-remote nil)", &env, &ctx);
        run("(desktop-read)", &env, &ctx);
        assert!(ctx.all_connections().is_empty());
        assert_eq!(ctx.get_current_buffer_name(), "*scratch*");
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

    #[test]
    fn a_remote_buffer_is_saved_over_there_and_a_change_there_is_a_conflict() {
        let Some(agent) = built_agent() else {
            return;
        };
        let machine = Machine::new("save", &agent);
        machine.write("notes.txt", "first\n");
        let (ctx, env) = machine.editor();
        run("(setq use-short-answers t)", &env, &ctx);
        let name = open(&ctx, &env, "/ssh:dev:~/notes.txt").expect("opened");
        let over_there = || std::fs::read_to_string(machine.there("notes.txt")).unwrap();
        run("(insert \"sync \")", &env, &ctx);
        run("(save-buffer)", &env, &ctx);
        assert_eq!(over_there(), visited(&ctx, &name).1);
        assert!(!modified(&ctx, &name));
        run("(insert \"async \")", &env, &ctx);
        assert!(save(&ctx, &env, "(save-buffer-async AFTER)"));
        assert_eq!(over_there(), visited(&ctx, &name).1);
        // Changed over there: the save asks, and writes only once told to.
        machine.write("notes.txt", "changed over there\n");
        run("(insert \"mine \")", &env, &ctx);
        run("(save-buffer)", &env, &ctx);
        let asked = ctx.snapshot(&env, 400, 24).prompt;
        assert!(asked.contains("changed or disappeared"), "{asked}");
        assert_eq!(over_there(), "changed over there\n");
        assert!(modified(&ctx, &name));
        press(&ctx, &env, KeyCode::Char('y'));
        assert_eq!(over_there(), visited(&ctx, &name).1);
        assert!(!modified(&ctx, &name));
        // write-file reads ~ over there, and the buffer visits the new file.
        let written = run("(write-file \"/ssh:dev:~/copy.txt\")", &env, &ctx);
        let copy = format!("/ssh:dev:{}/copy.txt", machine.home());
        assert_eq!(text(&written).as_deref(), Some(copy.as_str()));
        let name = ctx.get_current_buffer_name();
        assert_eq!(
            visited(&ctx, &name),
            (
                Some(copy),
                std::fs::read_to_string(machine.there("copy.txt")).unwrap()
            )
        );
        // Disconnected: save-buffer does not wait, write-file-async does.
        assert!(run("(remote-disconnect \"/ssh:dev:\")", &env, &ctx).is_truthy());
        run("(insert \"later \")", &env, &ctx);
        run("(save-buffer)", &env, &ctx);
        let said = ctx.get_echo_message();
        assert!(said.contains("/ssh:dev: is connecting"), "{said}");
        assert!(modified(&ctx, &name));
        assert!(save(
            &ctx,
            &env,
            "(write-file-async \"/ssh:dev:~/async.txt\" AFTER)"
        ));
        assert_eq!(
            visited(&ctx, &ctx.get_current_buffer_name()),
            (
                Some(format!("/ssh:dev:{}/async.txt", machine.home())),
                std::fs::read_to_string(machine.there("async.txt")).unwrap()
            )
        );
        close_all(&ctx);
    }

    #[test]
    fn a_connection_lost_while_writing_leaves_the_save_uncertain_the_buffer_modified_and_its_copy()
    {
        let Some(agent) = built_agent() else {
            return;
        };
        let machine = Machine::new("lost", &agent);
        machine.write("big.txt", &"a line of the file\n".repeat(100_000));
        // The editor's first 64 KiB go over, and the write is longer.
        machine.cut_after(64 * 1024);
        let (ctx, env) = machine.editor();
        let name = open(&ctx, &env, "/ssh:dev:~/big.txt").expect("opened");
        run("(insert \"edited \")", &env, &ctx);
        assert!(!save(&ctx, &env, "(save-buffer-async AFTER)"));
        let said = ctx.get_echo_message();
        assert!(said.contains("may or may not have been written"), "{said}");
        assert!(modified(&ctx, &name));
        let (path, text) = visited(&ctx, &name);
        let copy = auto_save_path(&path.expect("a file"), Some(&machine.saves()));
        assert_eq!(std::fs::read_to_string(copy).unwrap(), text);
        close_all(&ctx);
    }

    #[test]
    fn a_file_copied_to_another_machine_and_back_is_the_same_byte_for_byte() {
        let Some(agent) = built_agent() else {
            return;
        };
        let machine = Machine::new("copy", &agent);
        machine.write("hello.txt", "hi\n");
        let (ctx, env) = machine.editor();
        open(&ctx, &env, "/ssh:dev:~/hello.txt").expect("connected");
        // Every byte value, over many pieces.
        let bytes: Vec<u8> = (0..300_000u32)
            .map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8)
            .collect();
        let from = machine.here().join("data.bin");
        let back = machine.here().join("back.bin");
        std::fs::write(&from, &bytes).unwrap();
        let (from, back) = (from.display().to_string(), back.display().to_string());
        let copy = |one: &str, other: &str| {
            run(&format!("(copy-file {one:?} {other:?})"), &env, &ctx).is_truthy()
        };
        assert!(copy(&from, "/ssh:dev:~/data.bin"));
        assert_eq!(std::fs::read(machine.there("data.bin")).unwrap(), bytes);
        assert!(copy("/ssh:dev:~/data.bin", &back));
        assert_eq!(std::fs::read(&back).unwrap(), bytes);
        // Never over a file that is there, either way.
        assert!(!copy(&from, "/ssh:dev:~/hello.txt"));
        assert_eq!(
            std::fs::read_to_string(machine.there("hello.txt")).unwrap(),
            "hi\n"
        );
        assert!(!copy("/ssh:dev:~/hello.txt", &back));
        assert_eq!(std::fs::read(&back).unwrap(), bytes);
        close_all(&ctx);
    }

    #[test]
    fn files_on_another_machine_are_made_renamed_copied_and_deleted_there() {
        let Some(agent) = built_agent() else {
            return;
        };
        let machine = Machine::new("files", &agent);
        machine.write("a.txt", "a\n");
        let (ctx, env) = machine.editor();
        open(&ctx, &env, "/ssh:dev:~/a.txt").expect("connected");
        let says = |call: &str| run(call, &env, &ctx).is_truthy();
        assert!(says("(make-directory \"/ssh:dev:~/x/y\" t)"));
        assert!(machine.there("x/y").is_dir());
        assert!(!says("(make-directory \"/ssh:dev:~/x\")"), "it is there");
        assert!(says(
            "(rename-file \"/ssh:dev:~/a.txt\" \"/ssh:dev:~/x/b.txt\")"
        ));
        assert!(says(
            "(copy-file \"/ssh:dev:~/x/b.txt\" \"/ssh:dev:~/x/y/c.txt\")"
        ));
        assert_eq!(
            std::fs::read_to_string(machine.there("x/y/c.txt")).unwrap(),
            "a\n"
        );
        // A rename does not take a file to another machine.
        let here = machine.here().join("b.txt").display().to_string();
        assert!(!says(&format!(
            "(rename-file \"/ssh:dev:~/x/b.txt\" {here:?})"
        )));
        assert!(machine.there("x/b.txt").exists());
        assert!(!says("(delete-file \"/ssh:dev:~/x\")"), "it is not empty");
        assert!(says("(delete-file \"/ssh:dev:~/x\" t)"));
        assert!(!machine.there("x").exists());
        // A host still connecting is not waited for.
        assert!(!says("(delete-file \"/ssh:other:~/a.txt\")"));
        close_all(&ctx);
    }

    #[test]
    fn completion_asks_the_machine_at_the_first_key_and_not_at_the_next() {
        let Some(agent) = built_agent() else {
            return;
        };
        let machine = Machine::new("completion", &agent);
        std::fs::create_dir_all(machine.there("src")).unwrap();
        for name in ["src/notes.txt", "src/now.rs", "src/other.txt"] {
            machine.write(name, "");
        }
        machine.delay(DELAY);
        let (ctx, env) = machine.editor();
        for module in [
            include_str!("../../lisp/base/commands.lisp"),
            include_str!("../../lisp/base/debug.lisp"),
            include_str!("../../lisp/features/dired.lisp"),
            include_str!("../../lisp/features/dired-details.lisp"),
            include_str!("../../lisp/features/dired-icons.lisp"),
        ] {
            run(&format!("(progn {module})"), &env, &ctx);
        }
        // Kept longer than the test lasts: only what forgets an answer does.
        run("(setq remote-cache-ttl 60)", &env, &ctx);
        // dired on a machine not connected yet connects first.
        run("(dired \"/ssh:dev:~\")", &env, &ctx);
        let said = ctx.get_echo_message();
        assert!(said.starts_with("Connecting to /ssh:dev:"), "{said}");
        until(&ctx, &env, "the listing of dired", || {
            ctx.get_current_buffer_name() == "*dired*"
        });
        let listing = visited(&ctx, "*dired*").1;
        assert!(listing.contains("src/"), "{listing}");

        let home = machine.home();
        let sent = || connection(&ctx, "/ssh:dev:").bytes().1;
        let complete = |typed: &str| {
            let asked = format!("(file-name-completions \"/ssh:dev:{home}/src/{typed}\")");
            strings(&run(&asked, &env, &ctx))
        };
        let at = |names: &[&str]| -> Vec<String> {
            names
                .iter()
                .map(|name| format!("/ssh:dev:{home}/src/{name}"))
                .collect()
        };
        let before = sent();
        let started = Instant::now();
        assert_eq!(complete("n"), at(&["notes.txt", "now.rs"]));
        assert!(started.elapsed() >= DELAY, "the first key asks the machine");
        let asked = sent();
        assert!(asked > before);
        assert_eq!(complete("no"), at(&["notes.txt", "now.rs"]));
        assert_eq!(complete("not"), at(&["notes.txt"]));
        assert_eq!(sent(), asked, "the next keys ask nothing");

        // A file made over there behind the editor's back is not seen while
        // the answer is kept, and is once `remote-forget-cache' forgets it.
        machine.write("src/notice.txt", "");
        assert_eq!(complete("not"), at(&["notes.txt"]));
        run("(remote-forget-cache \"/ssh:dev:~/src\")", &env, &ctx);
        assert_eq!(complete("not"), at(&["notes.txt", "notice.txt"]));
        // What the editor itself makes there is seen at once.
        let made = run("(make-directory \"/ssh:dev:~/src/notebook\")", &env, &ctx);
        assert!(made.is_truthy());
        assert_eq!(
            complete("not"),
            at(&["notebook/", "notes.txt", "notice.txt"])
        );
        close_all(&ctx);
    }

    #[test]
    fn a_question_waits_no_longer_than_remote_timeout_and_not_for_a_machine_not_open() {
        let Some(agent) = built_agent() else {
            return;
        };
        let machine = Machine::new("timeout", &agent);
        machine.delay(DELAY);
        let (ctx, env) = machine.editor();
        let timeout = Duration::from_millis(200);
        run(
            &format!("(setq remote-timeout {})", timeout.as_secs_f64()),
            &env,
            &ctx,
        );
        run("(setq remote-file-opened 'waiting)", &env, &ctx);
        run(
            "(remote-connect \"/ssh:dev:\" (lambda (open) (setq remote-file-opened open)))",
            &env,
            &ctx,
        );
        until(&ctx, &env, "the callback of remote-connect", || {
            !matches!(run("remote-file-opened", &env, &ctx), ELispExp::Symbol(name) if name.as_ref() == "waiting")
        });
        assert!(run("remote-file-opened", &env, &ctx).is_truthy());

        // The answer would take DELAY: the question gives up at the timeout.
        let asked = format!("(file-directory-p \"/ssh:dev:{}\")", machine.home());
        let started = Instant::now();
        assert!(run(&asked, &env, &ctx).is_nil());
        let waited = started.elapsed();
        assert!(waited >= timeout && waited < DELAY, "{waited:?}");

        // A machine not open yet: the question fails at once, and opens it.
        let started = Instant::now();
        assert!(run("(file-directory-p \"/ssh:other:/\")", &env, &ctx).is_nil());
        assert!(started.elapsed() < timeout, "{:?}", started.elapsed());
        let other = connection(&ctx, "/ssh:other:");
        until(&ctx, &env, "the connection to other", || other.hello().is_some());
        close_all(&ctx);
    }

    #[test]
    fn a_name_after_ssh_completes_to_the_hosts_remote_hosts_names() {
        assert_eq!(split_for_completion("/ssh:de"), ("/ssh:".into(), "de"));
        assert_eq!(split_for_completion("/ssh:dev:no"), ("/ssh:dev:".into(), "no"));
        assert_eq!(
            split_for_completion("/ssh:dev:/etc/ho"),
            ("/ssh:dev:/etc/".into(), "ho")
        );
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        run(
            "(defun remote-hosts () '(\"dev\" \"build\" \"devbox\"))",
            &env,
            &ctx,
        );
        let completed = run("(file-name-completions \"/ssh:de\")", &env, &ctx);
        assert_eq!(strings(&completed), ["/ssh:dev:", "/ssh:devbox:"]);
        let all = run("(file-name-completions \"/ssh:\")", &env, &ctx);
        assert_eq!(strings(&all), ["/ssh:dev:", "/ssh:build:", "/ssh:devbox:"]);
        assert!(ctx.all_connections().is_empty(), "no machine is asked");
    }

    #[test]
    fn attributes_read_fresh_remote_entries_without_following_links() {
        let Some(agent) = built_agent() else {
            return;
        };
        let machine = Machine::new("attributes", &agent);
        machine.write("a.txt", "a");
        let (ctx, env) = machine.editor();
        open(&ctx, &env, "/ssh:dev:~/a.txt").expect("connected");
        let check = |src: &str| assert!(run(src, &env, &ctx).is_truthy(), "{src}");
        check(r#"(eq (car (directory-files-and-attributes "/ssh:dev:~/")) 'ok)"#);
        std::os::unix::fs::symlink("gone", machine.there("link")).unwrap();
        check(
            r#"(let ((a (cdr (assoc "link" (nth 1 (directory-files-and-attributes "/ssh:dev:~/"))))))
                  (and (eq (cdr (assoc 'type a)) 'link)
                       (equal a (nth 1 (file-attributes "/ssh:dev:~/link")))
                       (not (assoc 'version a))))"#,
        );
        close_all(&ctx);
    }
}
