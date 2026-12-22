//! The session server: a key gives a snapshot; a client of another screen
//! protocol is closed without a snapshot; two clients see the same one, at the
//! size of the last that wrote, composed for what both can draw; a client
//! that does not confirm skips to the latest, its events kept; a session
//! outlives its clients and ends with `quit`, its socket gone; `--sessions`
//! lists it; the runtime directory is the user's alone; a client's C-g stops
//! the command the session is running.
//!
//! Design: `doc/architettura-editor.typ, <remoto-schermo>`.
use crate::server::{Answer, Found, Listening, list_sessions};
use rsedit_core::{
    AppDir, Capabilities, DirError, DirOptions, FrameSnapshot, FromClient, FromServer,
    FrontEndState, GapBuffer, Input, KeyCode, KeyEvent, KeyModifiers, Parser, RUNTIME_DIR, Request,
    SCREEN_PROTOCOL, ScreenHello, SessionStatus, app_dir, create_global_env, eval,
    isolate_config_for_tests,
};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

/// How long a test waits for the session at most.
pub(super) const DEADLINE: Duration = Duration::from_secs(20);

/// Returns a directory of the test's own for its sockets, empty.
pub(super) fn socket_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rsedit-srv-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Starts the session NAME in DIR on a thread of its own, with `C-x C-c`
/// bound as `common-keymaps' binds it; returns its socket, and what says
/// that it ended.
fn start(dir: &Path, name: &str) -> (PathBuf, Receiver<()>) {
    start_with(dir, name, r#"(define-key nil "C-x C-c" 'quit)"#)
}

/// Starts the session NAME in DIR as [`start`] does, with the form SETUP
/// evaluated first.
pub(super) fn start_with(
    dir: &Path,
    name: &str,
    setup: &'static str,
) -> (PathBuf, Receiver<()>) {
    let listening = Listening::bind(dir, name).expect("the session's socket binds");
    let (done, ended) = mpsc::channel();
    std::thread::spawn(move || {
        isolate_config_for_tests();
        let (state, env) = create_global_env::<GapBuffer>().expect("global env");
        let form = Parser::new(setup).next().expect("parses");
        eval(&form, env.clone(), &state).expect("the setup runs");
        listening.run(&state, env).expect("the session runs");
        let _ = done.send(());
    });
    (dir.join(name), ended)
}

/// A client written with `screen/` alone: what `--attach` will be, without
/// the drawing.
struct TestClient {
    stream: UnixStream,
    /// The last snapshot read: the base of the next.
    held: Option<(u32, FrameSnapshot)>,
    state: Option<FrontEndState>,
}

impl TestClient {
    /// Connects to the session at PATH and exchanges the hellos.
    fn connect(path: &Path) -> Self {
        let mut stream = UnixStream::connect(path).expect("the session listens");
        stream.set_read_timeout(Some(DEADLINE)).unwrap();
        FromClient::Hello(ScreenHello {
            protocol: SCREEN_PROTOCOL,
            version: "test".into(),
        })
        .write_to(&mut stream)
        .unwrap();
        match FromServer::read_from(&mut stream, None).unwrap() {
            Some(FromServer::Hello(hello)) => assert_eq!(hello.protocol, SCREEN_PROTOCOL),
            other => panic!("the session's hello, not {other:?}"),
        }
        TestClient {
            stream,
            held: None,
            state: None,
        }
    }

    /// Connects, and attaches at WIDTH by HEIGHT.
    fn attach(path: &Path, width: usize, height: usize) -> Self {
        let mut client = Self::connect(path);
        client.send(FromClient::Input(Input::Resize { width, height }));
        client
    }

    fn send(&mut self, message: FromClient) {
        message.write_to(&mut self.stream).unwrap();
    }

    fn key(&mut self, code: KeyCode, ctrl: bool) {
        self.send(FromClient::Input(Input::Key(KeyEvent {
            code,
            modifiers: KeyModifiers {
                ctrl,
                ..Default::default()
            },
        })));
    }

    fn type_text(&mut self, text: &str) {
        for c in text.chars() {
            self.key(KeyCode::Char(c), false);
        }
    }

    /// Reads up to the next snapshot, and returns it without confirming it.
    fn read(&mut self) -> (u32, FrameSnapshot) {
        loop {
            let held = self.held.as_ref().map(|(number, frame)| (*number, frame));
            match FromServer::read_from(&mut self.stream, held).expect("a frame in time") {
                Some(FromServer::Snapshot(number, frame)) => {
                    self.held = Some((number, frame.clone()));
                    return (number, frame);
                }
                Some(FromServer::State(state)) => self.state = Some(state),
                Some(other) => panic!("a snapshot, not {other:?}"),
                None => panic!("the session closed"),
            }
        }
    }

    /// Reads and confirms snapshots until one that WANTED takes.
    fn until(&mut self, wanted: impl Fn(&FrameSnapshot) -> bool) -> (u32, FrameSnapshot) {
        loop {
            let (number, frame) = self.read();
            self.send(FromClient::Ack(number));
            if wanted(&frame) {
                return (number, frame);
            }
        }
    }

    /// Returns whether the session closes the connection: what is still on
    /// the way read first.
    fn closes(&mut self) -> bool {
        loop {
            let held = self.held.as_ref().map(|(number, frame)| (*number, frame));
            match FromServer::read_from(&mut self.stream, held) {
                Ok(Some(FromServer::Snapshot(number, frame))) => {
                    self.held = Some((number, frame));
                }
                Ok(Some(_)) => {}
                Ok(None) => return true,
                Err(_) => return false,
            }
        }
    }
}

/// Returns whether a window of FRAME shows TEXT.
pub(super) fn shows(frame: &FrameSnapshot, text: &str) -> bool {
    frame
        .views
        .iter()
        .any(|view| view.lines.iter().any(|line| line.contains(text)))
}

/// Quits the session through CLIENT and waits for it to end.
fn quit(client: &mut TestClient, ended: &Receiver<()>) {
    client.send(FromClient::Request(1, Request::Quit));
    ended.recv_timeout(DEADLINE).expect("the session ends");
}

#[test]
fn a_key_gives_a_snapshot() {
    let dir = socket_dir("key");
    let (path, ended) = start(&dir, "key");
    let mut client = TestClient::attach(&path, 80, 24);
    let (first, frame) = client.until(|_| true);
    assert_eq!((frame.width, frame.height), (80, 24));
    assert!(!shows(&frame, "Q"), "the buffer starts without it");
    client.type_text("Q");
    let (number, frame) = client.read();
    assert!(number > first);
    assert!(shows(&frame, "Q"), "the key's snapshot shows it");
    assert!(client.state.is_some(), "the front end's state came first");
    client.send(FromClient::Ack(number));
    quit(&mut client, &ended);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_clients_c_g_stops_the_command_the_session_runs() {
    // A loop that a budget of u32::MAX would let run for minutes: only C-g,
    // read by the connection's reader while the loop runs, stops it in time.
    let dir = socket_dir("quit-key");
    let (path, ended) = start_with(
        &dir,
        "quit-key",
        r#"(progn (setq command-fuel 1e10) (define-key nil "C-c s" '(while t nil)))"#,
    );
    let mut client = TestClient::attach(&path, 80, 24);
    client.until(|_| true);
    client.key(KeyCode::Char('c'), true);
    client.key(KeyCode::Char('s'), false);
    // Pressed again until one finds the loop running: one that arrives before
    // it is an ordinary C-g, which waits behind the loop.
    for _ in 0..10 {
        std::thread::sleep(Duration::from_millis(50));
        client.key(KeyCode::Char('g'), true);
    }
    client.type_text("Q");
    let (number, frame) = client.until(|frame| shows(frame, "Q"));
    assert!(shows(&frame, "Q"), "the key after the loop was handled");
    client.send(FromClient::Ack(number));
    quit(&mut client, &ended);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_client_of_the_screen_protocol_before_is_closed_without_a_snapshot() {
    let dir = socket_dir("old-client");
    let (path, ended) = start(&dir, "old-client");
    let mut stream = UnixStream::connect(&path).expect("the session listens");
    stream.set_read_timeout(Some(DEADLINE)).unwrap();
    FromClient::Hello(ScreenHello {
        protocol: SCREEN_PROTOCOL - 1,
        version: "old".into(),
    })
    .write_to(&mut stream)
    .unwrap();
    FromClient::Input(Input::Resize {
        width: 80,
        height: 24,
    })
    .write_to(&mut stream)
    .unwrap();
    // The session's hello may or may not have gone out before the close.
    let mut heard = Vec::new();
    let end = loop {
        match FromServer::read_from(&mut stream, None) {
            Ok(Some(message)) => heard.push(message),
            end => break end,
        }
    };
    let timed_out = |error: &std::io::Error| {
        matches!(
            error.kind(),
            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
        )
    };
    assert!(
        !matches!(&end, Err(rsedit_core::WireError::Io(error)) if timed_out(error)),
        "closed, not left waiting"
    );
    assert!(
        heard
            .iter()
            .all(|message| matches!(message, FromServer::Hello(_))),
        "nothing but the session's hello: {heard:?}"
    );
    let mut client = TestClient::attach(&path, 80, 24);
    client.until(|_| true);
    quit(&mut client, &ended);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn two_clients_see_the_same_snapshot_and_the_size_follows_who_writes() {
    let dir = socket_dir("two");
    let (path, ended) = start(&dir, "two");
    let mut a = TestClient::attach(&path, 80, 24);
    a.until(|frame| frame.width == 80);
    let mut b = TestClient::attach(&path, 100, 30);
    b.until(|frame| (frame.width, frame.height) == (100, 30));
    a.until(|frame| (frame.width, frame.height) == (100, 30));

    a.type_text("W5");
    let wanted = |frame: &FrameSnapshot| frame.width == 80 && shows(frame, "W5");
    let (seen_by_a, frame_a) = a.until(wanted);
    let (seen_by_b, frame_b) = b.until(wanted);
    assert_eq!(frame_a.height, 24, "the size of the client that wrote");
    assert_eq!(seen_by_a, seen_by_b);
    assert_eq!(frame_a, frame_b, "both see the same snapshot");
    quit(&mut a, &ended);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_session_scales_text_while_every_client_attached_can_draw_it() {
    let dir = socket_dir("scale");
    let (path, ended) = start_with(
        &dir,
        "scale",
        r#"(progn (define-key nil "C-x C-c" 'quit) (set-buffer-text-scale 2))"#,
    );
    let scaled = |frame: &FrameSnapshot| frame.views.iter().any(|view| view.scale > 1.);
    let mut window = TestClient::connect(&path);
    window.send(FromClient::Capabilities(
        Capabilities::default().with_scaled_text(true),
    ));
    window.send(FromClient::Input(Input::Resize {
        width: 80,
        height: 24,
    }));
    window.until(scaled);

    // A terminal cannot draw it: the text is at the frame's size for both.
    let mut terminal = TestClient::attach(&path, 80, 24);
    terminal.until(|frame| !scaled(frame));
    window.until(|frame| !scaled(frame));

    // And scaled again once the terminal has gone.
    drop(terminal);
    window.until(scaled);
    quit(&mut window, &ended);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_client_that_does_not_confirm_skips_to_the_latest_and_keeps_its_events() {
    let dir = socket_dir("skip");
    let (path, ended) = start(&dir, "skip");
    let mut late = TestClient::attach(&path, 80, 24);
    let (unconfirmed, _) = late.read();
    let mut other = TestClient::attach(&path, 80, 24);
    other.until(|_| true);

    // The late client's key, while it is behind, is not lost.
    late.type_text("Z");
    other.until(|frame| shows(frame, "Z"));
    other.type_text("9yx");
    other.until(|frame| shows(frame, "Z9yx"));

    late.send(FromClient::Ack(unconfirmed));
    let (number, frame) = late.read();
    assert!(shows(&frame, "Z9yx"), "the state of now, not the ones before");
    assert!(
        number > unconfirmed + 1,
        "the snapshots in between are skipped: {unconfirmed} then {number}"
    );
    quit(&mut other, &ended);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_client_that_attaches_again_finds_the_buffer_it_left() {
    let dir = socket_dir("again");
    let (path, ended) = start(&dir, "again");
    let mut first = TestClient::attach(&path, 80, 24);
    first.until(|_| true);
    first.type_text("K3pt");
    first.until(|frame| shows(frame, "K3pt"));
    drop(first);

    let mut second = TestClient::attach(&path, 80, 24);
    let (_, frame) = second.read();
    assert!(shows(&frame, "K3pt"), "the session outlived its client");
    quit(&mut second, &ended);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn quit_ends_the_session_and_takes_its_socket_away() {
    let dir = socket_dir("quit");
    let (path, ended) = start(&dir, "quit");
    let mut client = TestClient::attach(&path, 80, 24);
    client.until(|_| true);
    client.key(KeyCode::Char('x'), true);
    client.key(KeyCode::Char('c'), true);
    ended.recv_timeout(DEADLINE).expect("C-x C-c ends the session");
    assert!(!path.exists(), "the socket goes with the session");
    assert!(client.closes(), "the client sees the session close");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn sessions_lists_the_live_ones_and_takes_dead_sockets_away() {
    let dir = socket_dir("list");
    let (path, ended) = start(&dir, "alive");
    // A socket nobody listens on any more: a session that was killed.
    drop(UnixListener::bind(dir.join("dead")).unwrap());
    assert!(dir.join("dead").exists());

    let mut client = TestClient::attach(&path, 90, 20);
    client.until(|_| true);
    let found = list_sessions(&dir);
    assert_eq!(
        found,
        vec![Found {
            name: "alive".into(),
            answer: Answer::Status(SessionStatus {
                clients: 1,
                width: 90,
                height: 20,
            }),
        }]
    );
    assert!(found[0].line().starts_with("alive"));
    assert!(found[0].line().contains("1 client"));
    assert!(found[0].line().contains("90x20"));
    assert!(!dir.join("dead").exists(), "the dead socket is taken away");
    assert!(
        Listening::bind(&dir, "alive").is_err(),
        "a live session's name is refused"
    );

    quit(&mut client, &ended);
    assert!(list_sessions(&dir).is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_runtime_directory_refuses_one_open_to_others() {
    let parent = socket_dir("runtime");
    let dir = parent.join("sockets");
    let ask = |create| {
        app_dir(DirOptions {
            dir: AppDir::Runtime,
            create,
        })
    };
    // SAFETY: no other test reads this variable, and only `app_dir` reads it.
    unsafe { std::env::set_var(RUNTIME_DIR, &dir) };

    assert!(matches!(ask(false), Err(DirError::NotFound(_))));
    let made = ask(true).expect("made when missing");
    assert_eq!(made, dir);
    let mode = std::fs::metadata(&dir).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o700, "made for the user alone");

    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(matches!(ask(false), Err(DirError::NotPrivate { .. })));
    assert!(matches!(ask(true), Err(DirError::NotPrivate { .. })));
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(ask(false).unwrap(), dir);

    let link = parent.join("link");
    std::os::unix::fs::symlink(&dir, &link).unwrap();
    unsafe { std::env::set_var(RUNTIME_DIR, &link) };
    let refused = ask(true).unwrap_err();
    assert!(matches!(refused, DirError::NotPrivate { .. }));
    assert!(refused.to_string().contains("symbolic link"));

    unsafe { std::env::remove_var(RUNTIME_DIR) };
    let _ = std::fs::remove_dir_all(&parent);
}
