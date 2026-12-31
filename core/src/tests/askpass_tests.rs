//! The questions of ssh, git and sudo, through the editor: the helper's
//! exchange on the socket of the thread `askpass`, or on its named pipe on
//! Windows, answered by the test; the texts of OpenSSH 9.6, git and sudo told
//! apart; a question become a callback owed and asked at `read-passwd`'s
//! prompt, at an ordinary one, at `yes-or-no`'s, or in the echo area, and
//! asked only once another prompt has closed; the cache, which keeps a
//! password for its machine and never a passphrase or a code, nor what a
//! process asks for; and a program `process-start` runs, told where to ask.
//!
//! Design: `doc/architettura-editor.typ, <remoto-askpass>`.
#[cfg(all(test, any(unix, windows)))]
mod tests {
    use crate::buffer::gap_buffer::GapBuffer;
    use crate::editor::{EditorState, create_global_env};
    use crate::feature::minibuffer::PROMPT_BUFFER;
    use crate::feature::password::PASSWORD_MODE;
    use crate::host::remote::askpass::{Asker, Bridge, Kind, Question, ask, cache_key, classify};
    use crate::host::remote::connection::Body;
    use crate::input::{KeyCode, KeyEvent, parse_key_sequence};
    use crate::primitives::password::asked as callback;
    use crate::work::Stop;
    use risp::{Env, LispExp, Parser, call_callable, eval};
    use std::io::Write;
    #[cfg(unix)]
    use std::os::unix::fs::DirBuilderExt;
    #[cfg(unix)]
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex, mpsc};
    use std::time::{Duration, Instant};

    type Ctx = EditorState<GapBuffer>;

    const DEADLINE: Duration = Duration::from_secs(30);

    /// What OpenSSH 9.6 asks: the key of a host it does not know, what it
    /// asks after an answer it could not read, a password; then a passphrase
    /// and a keyboard-interactive code.
    const HOST_KEY: &str = "The authenticity of host 'machine.example (10.0.0.7)' can't be \
         established.\nED25519 key fingerprint is \
         SHA256:5ZKvoXUq7HIoN9EIwvIXd2DbvG8ojnwd9gAH8XdsbQk.\nThis key is not known by any \
         other names.\nAre you sure you want to continue connecting (yes/no/[fingerprint])? ";
    const TYPE_AGAIN: &str = "Please type 'yes', 'no' or the fingerprint: ";
    const PASSWORD: &str = "leo@machine.example's password: ";
    const PASSPHRASE: &str = "Enter passphrase for key '/home/leo/.ssh/id_ed25519': ";
    const CODE: &str = "(leo@machine.example) Verification code: ";

    const MACHINE: &str = "leo@machine.example";

    /// What git asks before an https fetch, and sudo.
    const GIT_NAME: &str = "Username for 'https://machine.example': ";
    const GIT_PASSWORD: &str = "Password for 'https://leo@machine.example': ";
    const SUDO: &str = "[sudo] password for leo: ";

    fn machine() -> Asker {
        Asker::Machine(MACHINE.to_string())
    }

    fn process() -> Asker {
        Asker::Process("git-fetch".to_string())
    }

    /// A directory of the test's own, `0700` as the runtime directory is,
    /// removed when it goes.
    #[cfg(unix)]
    struct Runtime(PathBuf);

    #[cfg(unix)]
    impl Runtime {
        fn new(tag: &str) -> Runtime {
            let dir = std::env::temp_dir().join(format!("rsedit-askpass-{}-{tag}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::DirBuilder::new()
                .mode(0o700)
                .create(&dir)
                .unwrap();
            Runtime(dir)
        }
    }

    #[cfg(unix)]
    impl Drop for Runtime {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A bare thread for SPAWN's NAME and BODY, stopped with STOP.
    fn bare(stop: &Stop, name: &str, body: Body) -> bool {
        let stop = stop.clone();
        std::thread::Builder::new()
            .name(name.to_string())
            .spawn(move || body(&stop))
            .is_ok()
    }

    /// Starts the bridge in RUNTIME, its thread a bare one whose stop is
    /// returned, handing each question to ASK.
    #[cfg(unix)]
    fn bridge(runtime: &Runtime, ask: impl Fn(Question) + Send + 'static) -> (Bridge, Stop) {
        let stop = Stop::default();
        let kept = stop.clone();
        let spawn = move |name: &str, body: Body| bare(&kept, name, body);
        let bridge = Bridge::start(&runtime.0, &spawn, ask).expect("the bridge");
        (bridge, stop)
    }

    /// Starts the bridge on its named pipe, its thread a bare one whose stop
    /// is returned, handing each question to ASK.
    #[cfg(windows)]
    fn bridge(ask: impl Fn(Question) + Send + 'static) -> (Bridge, Stop) {
        let stop = Stop::default();
        let kept = stop.clone();
        let spawn = move |name: &str, body: Body| bare(&kept, name, body);
        let bridge = Bridge::start(&spawn, ask).expect("the bridge");
        (bridge, stop)
    }

    /// What the test answers: a secret with hunter2, a yes or no refused, a
    /// message dropped; each question seen sent to SEEN.
    fn answering(seen: mpsc::Sender<(String, String, Kind)>) -> impl Fn(Question) + Send + 'static {
        move |question: Question| {
            let _ = seen.send((
                question.asker.written(),
                question.text.clone(),
                question.kind,
            ));
            match question.kind {
                Kind::Secret | Kind::Name => {
                    question.answer(b"hunter2");
                }
                Kind::YesNo => question.refuse(),
                // Dropped unanswered: refused all the same.
                Kind::Message => drop(question),
            }
        }
    }

    /// What the helper is handed back, as the socket would carry it.
    #[derive(Clone, Default)]
    struct Reply(Arc<Mutex<Vec<u8>>>);

    impl Write for Reply {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl Reply {
        fn bytes(&self) -> Vec<u8> {
            self.0.lock().unwrap().clone()
        }
    }

    /// The question ASKER asks with TEXT, PROMPT its `SSH_ASKPASS_PROMPT`,
    /// and what its helper will be handed.
    fn question_of(asker: Asker, text: &str, prompt: &str) -> (Question, Reply) {
        let reply = Reply::default();
        let kind = classify(text, prompt);
        (
            Question::new(asker, text, kind, Box::new(reply.clone())),
            reply,
        )
    }

    fn question(text: &str, prompt: &str) -> (Question, Reply) {
        question_of(machine(), text, prompt)
    }

    fn run(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> LispExp<Ctx> {
        let ast = Parser::new(&format!("(progn {src})"))
            .next()
            .expect("the test must parse");
        eval(&ast, env.clone(), ctx).unwrap_or_else(|why| panic!("evaluating {src}: {why:?}"))
    }

    /// An editor with the global keys and the prompt.
    fn editor() -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        env.set_variable("frame-width".into(), LispExp::number(80.0));
        env.set_variable("frame-height".into(), LispExp::number(24.0));
        for source in [
            include_str!("../../lisp/base/commands.lisp"),
            include_str!("../../lisp/base/debug.lisp"),
            include_str!("../../lisp/base/common-keymaps.lisp"),
            include_str!("../../lisp/base/minibuffer.lisp"),
        ] {
            run(source, &env, &ctx);
        }
        (ctx, env)
    }

    /// Makes the call the thread `askpass` owes for QUESTION.
    fn asked(question: Question, env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        call_callable(&callback(question), &[], env.clone(), ctx).expect("asked");
    }

    fn press(keys: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        for key in parse_key_sequence(keys).unwrap_or_else(|| panic!("{keys} does not parse")) {
            ctx.handle_key_event(key, env);
        }
    }

    fn type_in(text: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        for ch in text.chars() {
            ctx.handle_key_event(KeyEvent::new(KeyCode::Char(ch)), env);
        }
    }

    /// The mode of the prompt that is open, if one is.
    fn prompt_mode(ctx: &Ctx) -> Option<String> {
        ctx.with_buffer(PROMPT_BUFFER, |buf| buf.current_mode.clone())
    }

    fn answered(text: &str) -> Vec<u8> {
        [&[1u8][..], text.as_bytes()].concat()
    }

    #[test]
    #[cfg(unix)]
    fn the_helper_asks_on_the_socket_and_gets_the_answer_or_the_refusal() {
        let runtime = Runtime::new("bridge");
        let (seen, questions) = mpsc::channel();
        let (bridge, stop) = bridge(&runtime, answering(seen));
        let socket = bridge.path().to_path_buf();
        assert_eq!(socket.parent(), Some(runtime.0.as_path()));
        assert_eq!(
            socket.file_name().unwrap().to_string_lossy(),
            format!("askpass-{}", std::process::id())
        );
        let answer = ask(&socket, MACHINE, "", PASSWORD).expect("asked");
        assert_eq!(answer.as_deref(), Some(&b"hunter2"[..]));
        assert_eq!(
            questions.recv_timeout(DEADLINE).unwrap(),
            (MACHINE.to_string(), PASSWORD.to_string(), Kind::Secret)
        );
        assert_eq!(ask(&socket, MACHINE, "", HOST_KEY).expect("asked"), None);
        assert_eq!(ask(&socket, MACHINE, "none", "Touch your key").expect("asked"), None);
        // Stopped, the thread wakes up and takes its socket away.
        if let Some(action) = stop.raise() {
            action();
        }
        let deadline = Instant::now() + DEADLINE;
        while socket.exists() {
            assert!(Instant::now() < deadline, "the socket stayed");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    #[cfg(windows)]
    fn the_helper_asks_on_the_pipe_and_gets_the_answer_or_the_refusal() {
        let (seen, questions) = mpsc::channel();
        let (bridge, stop) = bridge(answering(seen));
        let pipe = bridge.path().to_path_buf();
        let name = pipe.to_string_lossy().into_owned();
        assert!(
            name.starts_with(&format!(r"\\.\pipe\rsedit-askpass-{}-", std::process::id())),
            "{name}"
        );
        let answer = ask(&pipe, MACHINE, "", PASSWORD).expect("asked");
        assert_eq!(answer.as_deref(), Some(&b"hunter2"[..]));
        assert_eq!(
            questions.recv_timeout(DEADLINE).unwrap(),
            (MACHINE.to_string(), PASSWORD.to_string(), Kind::Secret)
        );
        assert_eq!(ask(&pipe, MACHINE, "", HOST_KEY).expect("asked"), None);
        assert_eq!(ask(&pipe, MACHINE, "none", "Touch your key").expect("asked"), None);
        // Questions asked together each get their own answer, on an
        // instance of their own.
        let together: Vec<_> = (0..4)
            .map(|_| {
                let pipe = pipe.clone();
                std::thread::spawn(move || ask(&pipe, MACHINE, "", PASSWORD))
            })
            .collect();
        for asking in together {
            let answer = asking.join().unwrap().expect("asked");
            assert_eq!(answer.as_deref(), Some(&b"hunter2"[..]));
        }
        // Stopped, the thread wakes up and its pipe goes with it.
        if let Some(action) = stop.raise() {
            action();
        }
        let deadline = Instant::now() + DEADLINE;
        while std::fs::File::options()
            .read(true)
            .write(true)
            .open(&pipe)
            .is_ok()
        {
            assert!(Instant::now() < deadline, "the pipe stayed");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn the_texts_of_openssh_9_6_are_told_apart() {
        assert_eq!(classify(HOST_KEY, ""), Kind::YesNo);
        assert_eq!(classify(TYPE_AGAIN, ""), Kind::YesNo);
        assert_eq!(classify(PASSWORD, ""), Kind::Secret);
        assert_eq!(classify(PASSPHRASE, ""), Kind::Secret);
        assert_eq!(classify(CODE, ""), Kind::Secret);
        assert_eq!(classify("Confirm user presence for key", "none"), Kind::Message);
        assert_eq!(classify("Allow use of key id_ed25519?", "confirm"), Kind::YesNo);
    }

    #[test]
    fn the_name_git_asks_for_is_told_apart_from_the_passwords() {
        assert_eq!(classify(GIT_NAME, ""), Kind::Name);
        assert_eq!(classify(GIT_PASSWORD, ""), Kind::Secret);
        assert_eq!(classify(SUDO, ""), Kind::Secret);
    }

    #[test]
    fn an_asker_is_read_back_as_it_was_written() {
        for asker in [machine(), process()] {
            assert_eq!(Asker::read(&asker.written()), asker);
        }
        assert_eq!(machine().to_string(), format!("ssh {MACHINE}"));
        assert_eq!(process().to_string(), "git-fetch");
    }

    #[test]
    fn only_a_password_has_a_key_in_the_cache_never_a_passphrase_or_a_code() {
        assert_eq!(
            cache_key(PASSWORD, &machine()).as_deref(),
            Some("ssh:leo@machine.example")
        );
        for text in [PASSPHRASE, CODE, HOST_KEY, TYPE_AGAIN] {
            assert_eq!(cache_key(text, &machine()), None, "{text}");
        }
        for text in [PASSWORD, GIT_PASSWORD, SUDO] {
            assert_eq!(cache_key(text, &process()), None, "{text}");
        }
    }

    #[test]
    fn the_name_git_logs_in_under_is_typed_where_it_shows() {
        let (ctx, env) = editor();
        let (asking, reply) = question_of(process(), GIT_NAME, "");
        asked(asking, &env, &ctx);
        assert_ne!(prompt_mode(&ctx).as_deref(), Some(PASSWORD_MODE));
        type_in("leo", &env, &ctx);
        let typed = ctx.with_buffer(PROMPT_BUFFER, |buf| buf.text.to_string());
        assert_eq!(typed.as_deref(), Some("leo"));
        press("<ret>", &env, &ctx);
        assert_eq!(reply.bytes(), answered("leo"));

        let (asking, reply) = question_of(process(), GIT_NAME, "");
        asked(asking, &env, &ctx);
        press("C-g", &env, &ctx);
        assert_eq!(prompt_mode(&ctx), None);
        assert_eq!(reply.bytes(), vec![0], "a closed prompt is a refusal");
    }

    #[test]
    fn what_a_process_is_given_is_asked_for_each_time() {
        let (ctx, env) = editor();
        for text in [GIT_PASSWORD, SUDO, PASSWORD] {
            let (asking, reply) = question_of(process(), text, "");
            asked(asking, &env, &ctx);
            assert_eq!(prompt_mode(&ctx).as_deref(), Some(PASSWORD_MODE), "{text}");
            type_in("hunter2", &env, &ctx);
            press("<ret>", &env, &ctx);
            assert_eq!(reply.bytes(), answered("hunter2"));
            assert!(ctx.passwords_mut(|cache| cache.is_empty()), "{text}");
        }
    }

    /// The program prints where it was told to ask, and the test asks there
    /// as the helper would.
    #[test]
    #[cfg(unix)]
    fn a_program_started_with_askpass_asks_at_the_prompt_as_its_process() {
        let (ctx, env) = editor();
        run(
            r#"(defvar told nil)
               (defun keep (name kind value) (if (eq kind 'output) (setq told value)))
               (process-start 'pull "/bin/sh"
                              '("-c" "echo \"$RSEDIT_ASKPASS|$RSEDIT_ASKPASS_FOR|$SSH_ASKPASS_REQUIRE|$GIT_ASKPASS|$SUDO_ASKPASS|$SSH_ASKPASS\"")
                              'keep nil :askpass t :environment '("SUDO_ASKPASS=mine"))"#,
            &env,
            &ctx,
        );
        let deadline = Instant::now() + DEADLINE;
        let told = loop {
            assert!(Instant::now() < deadline, "the program said nothing");
            ctx.tick(&env);
            if let LispExp::String(told) = run("told", &env, &ctx) {
                break told.to_string();
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        let helper = std::env::current_exe().unwrap();
        let helper = helper.to_string_lossy();
        let fields: Vec<&str> = told.split('|').collect();
        assert_eq!(
            fields[1..],
            ["process:pull", "force", &helper, "mine", &helper],
            "its own variables go over the editor's"
        );
        let socket = PathBuf::from(fields[0]);
        let helper = std::thread::spawn(move || ask(&socket, "process:pull", "", GIT_PASSWORD));
        while prompt_mode(&ctx).as_deref() != Some(PASSWORD_MODE) {
            assert!(Instant::now() < deadline, "the question was never asked");
            ctx.tick(&env);
            std::thread::sleep(Duration::from_millis(5));
        }
        type_in("hunter2", &env, &ctx);
        press("<ret>", &env, &ctx);
        assert_eq!(
            helper.join().unwrap().expect("asked").as_deref(),
            Some(&b"hunter2"[..])
        );
        ctx.shutdown(DEADLINE);
    }

    #[test]
    fn a_password_ssh_asks_for_is_typed_at_the_prompt_and_kept_for_the_machine() {
        let (ctx, env) = editor();
        let (first, reply) = question(PASSWORD, "");
        asked(first, &env, &ctx);
        assert_eq!(prompt_mode(&ctx).as_deref(), Some(PASSWORD_MODE));
        type_in("hunter2", &env, &ctx);
        press("<ret>", &env, &ctx);
        assert_eq!(reply.bytes(), answered("hunter2"));
        assert!(ctx.passwords_mut(|cache| cache.contains("ssh:leo@machine.example", Instant::now())));
        // The next time, no prompt: the cache answers.
        let (again, reply) = question(PASSWORD, "");
        asked(again, &env, &ctx);
        assert_eq!(prompt_mode(&ctx), None);
        assert_eq!(reply.bytes(), answered("hunter2"));
    }

    #[test]
    fn a_passphrase_and_a_code_are_answered_and_never_kept() {
        let (ctx, env) = editor();
        for text in [PASSPHRASE, CODE] {
            let (asking, reply) = question(text, "");
            asked(asking, &env, &ctx);
            assert_eq!(prompt_mode(&ctx).as_deref(), Some(PASSWORD_MODE));
            type_in("123456", &env, &ctx);
            press("<ret>", &env, &ctx);
            assert_eq!(reply.bytes(), answered("123456"));
            assert!(ctx.passwords_mut(|cache| cache.is_empty()), "{text}");
        }
    }

    #[test]
    fn a_secret_whose_prompt_is_closed_is_refused() {
        let (ctx, env) = editor();
        let (asking, reply) = question(PASSWORD, "");
        asked(asking, &env, &ctx);
        press("C-g", &env, &ctx);
        assert_eq!(prompt_mode(&ctx), None);
        assert_eq!(reply.bytes(), vec![0]);
    }

    #[test]
    fn the_key_of_a_host_is_asked_with_yes_or_no_and_a_notice_is_only_said() {
        let (ctx, env) = editor();
        let (asking, reply) = question(HOST_KEY, "");
        asked(asking, &env, &ctx);
        assert!(prompt_mode(&ctx).is_some(), "yes-or-no asks");
        type_in("yes", &env, &ctx);
        press("<ret>", &env, &ctx);
        assert_eq!(reply.bytes(), answered("yes"));

        let (asking, reply) = question(TYPE_AGAIN, "");
        asked(asking, &env, &ctx);
        type_in("no", &env, &ctx);
        press("<ret>", &env, &ctx);
        assert_eq!(reply.bytes(), vec![0], "a no is a refusal");

        let (asking, reply) = question("Confirm user presence for key", "none");
        asked(asking, &env, &ctx);
        assert_eq!(prompt_mode(&ctx), None);
        assert_eq!(reply.bytes(), answered(""));
        assert!(ctx.get_echo_message().contains("Confirm user presence"));
    }

    #[test]
    fn a_question_waits_for_the_prompt_that_is_open_to_close() {
        let (ctx, env) = editor();
        run("(minibuffer-read \"Other: \" nil)", &env, &ctx);
        let other = prompt_mode(&ctx);
        assert!(other.as_deref().is_some_and(|mode| mode != PASSWORD_MODE));
        let (asking, reply) = question(PASSWORD, "");
        asked(asking, &env, &ctx);
        assert_eq!(prompt_mode(&ctx), other, "the open prompt stays");
        assert!(ctx.get_echo_message().contains(MACHINE));
        press("C-g", &env, &ctx);
        let deadline = Instant::now() + DEADLINE;
        while prompt_mode(&ctx).as_deref() != Some(PASSWORD_MODE) {
            assert!(Instant::now() < deadline, "the question was never asked");
            ctx.run_owed_callbacks(&env);
            std::thread::sleep(Duration::from_millis(5));
        }
        type_in("hunter2", &env, &ctx);
        press("<ret>", &env, &ctx);
        assert_eq!(reply.bytes(), answered("hunter2"));
    }
}
