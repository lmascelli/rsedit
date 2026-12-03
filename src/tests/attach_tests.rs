//! `--attach HOST:NAME` without ssh: the client and the bridge in this
//! process, on two pipes. A client attaches through the bridge; the bridge
//! starts a session that is not running; a session of another screen
//! protocol is named; the text before the hello is skipped; what the other
//! end says instead of a hello is said.
//!
//! Design: `doc/architettura-editor.typ, <remoto-schermo>`.
use super::server_tests::{DEADLINE, shows, socket_dir, start_with};
use crate::backend::Backend;
use crate::client::{End, Remote};
use crate::server::attach_stdio;
use rsedit_core::{
    FrameSnapshot, FromClient, FromServer, KeyCode, KeyEvent, KeyModifiers, SCREEN_PROTOCOL,
    ScreenHello,
};
use std::io::{PipeReader, PipeWriter, Write};
use std::os::unix::net::UnixListener;
use std::path::Path;
use std::sync::mpsc::{self, Receiver};
use std::time::Instant;

/// `C-x C-c`, for the sessions of these tests.
const SETUP: &str = r#"(define-key nil "C-x C-c" 'quit)"#;

/// Starts the bridge to the session NAME in DIR on a thread, on two pipes
/// that BEFORE is first written to, as a login shell would; START starts the
/// session. Returns the client's ends, ssh's standard output and input, and
/// what the bridge ended with.
fn bridge(
    dir: &Path,
    name: &str,
    before: &[u8],
    start: impl FnOnce() -> Result<(), String> + Send + 'static,
) -> (PipeReader, PipeWriter, Receiver<Result<(), String>>) {
    let (from_bridge, mut to_client) = std::io::pipe().unwrap();
    let (from_client, to_bridge) = std::io::pipe().unwrap();
    to_client.write_all(before).unwrap();
    let (dir, name) = (dir.to_path_buf(), name.to_string());
    let (done, ended) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = done.send(attach_stdio(&dir, &name, from_client, to_client, start));
    });
    (from_bridge, to_bridge, ended)
}

/// Attaches to the session NAME on INPUT and OUT, within the deadline.
fn through(input: PipeReader, out: PipeWriter, name: &str) -> Result<Remote, String> {
    let (done, attached) = mpsc::channel();
    let name = name.to_string();
    std::thread::spawn(move || {
        let _ = done.send(Remote::through(input, out, "dev", &name));
    });
    attached.recv_timeout(DEADLINE).expect("an answer in time")
}

/// Gives REMOTE its size, types TEXT, and waits until a snapshot shows it;
/// returns what says that REMOTE woke the loop.
fn type_and_see(remote: &Remote, text: &str) -> Receiver<()> {
    let (wake, woken) = mpsc::channel();
    remote.on_background_change(move || {
        let _ = wake.send(());
    });
    remote.first_size(80, 24);
    for c in text.chars() {
        remote.handle_key_event(KeyEvent {
            code: KeyCode::Char(c),
            modifiers: KeyModifiers::default(),
        });
    }
    let deadline = Instant::now() + DEADLINE;
    let seen = |frame: &FrameSnapshot| shows(frame, text);
    while !seen(&remote.snapshot(0, 0)) {
        let left = deadline.saturating_duration_since(Instant::now());
        woken.recv_timeout(left).expect("a snapshot in time");
    }
    woken
}

/// Ends the session through REMOTE; waits for it, and for the bridge, which
/// ends with it.
fn quit(remote: &Remote, session: &Receiver<()>, bridge: &Receiver<Result<(), String>>) {
    remote.request_quit();
    session.recv_timeout(DEADLINE).expect("the session ends");
    let ended = bridge.recv_timeout(DEADLINE).expect("the bridge ends");
    assert_eq!(ended, Ok(()));
}

#[test]
fn a_client_attaches_through_the_bridge() {
    let dir = socket_dir("bridge-attach");
    let (_, session) = start_with(&dir, "work", SETUP);
    let (input, out, bridge) = bridge(&dir, "work", b"", || Err("started".into()));
    let remote = through(input, out, "work").expect("the client attaches");
    let woken = type_and_see(&remote, "B4");
    quit(&remote, &session, &bridge);
    let deadline = Instant::now() + DEADLINE;
    while remote.ended().is_none() {
        let left = deadline.saturating_duration_since(Instant::now());
        woken.recv_timeout(left).expect("the end in time");
    }
    assert_eq!(remote.ended(), Some(End::Closed));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_bridge_starts_the_session_that_is_not_running() {
    let dir = socket_dir("bridge-start");
    let (started, session) = mpsc::channel();
    let start = {
        let dir = dir.clone();
        move || {
            let (_, ended) = start_with(&dir, "absent", SETUP);
            let _ = started.send(ended);
            Ok(())
        }
    };
    let (input, out, bridge) = bridge(&dir, "absent", b"", start);
    let remote = through(input, out, "absent").expect("the client attaches");
    let session = session
        .recv_timeout(DEADLINE)
        .expect("the bridge started it");
    type_and_see(&remote, "S5");
    quit(&remote, &session, &bridge);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_session_of_another_screen_protocol_is_named_through_the_bridge() {
    let dir = socket_dir("bridge-other");
    let listener = UnixListener::bind(dir.join("old")).unwrap();
    let session = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream.set_read_timeout(Some(DEADLINE)).unwrap();
        FromServer::Hello(ScreenHello {
            protocol: SCREEN_PROTOCOL + 1,
            version: "9.9.9".into(),
        })
        .write_to(&mut stream)
        .unwrap();
        let mut said = Vec::new();
        while let Ok(Some(message)) = FromClient::read_from(&mut stream) {
            said.push(message);
        }
        said
    });
    let (input, out, bridge) = bridge(&dir, "old", b"", || Err("started".into()));
    let refused = through(input, out, "old").err().expect("refused");
    assert!(refused.contains("rsedit 9.9.9"), "{refused}");
    let said = session.join().unwrap();
    assert!(
        matches!(said.as_slice(), [FromClient::Hello(hello)] if hello.protocol == SCREEN_PROTOCOL),
        "a hello, and nothing that attaches: {said:?}"
    );
    assert_eq!(
        bridge.recv_timeout(DEADLINE).expect("the bridge ends"),
        Ok(())
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_text_before_the_hello_is_skipped() {
    let dir = socket_dir("bridge-motd");
    let (_, session) = start_with(&dir, "motd", SETUP);
    let motd = b"Welcome to dev\r\nLast login: today\nno end of line";
    let (input, out, bridge) = bridge(&dir, "motd", motd, || Err("started".into()));
    let remote = through(input, out, "motd").expect("the client attaches");
    type_and_see(&remote, "M6");
    quit(&remote, &session, &bridge);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn what_the_other_end_says_instead_of_a_hello_is_said() {
    let said = |text: &'static [u8], open: bool| {
        let (input, mut to_client) = std::io::pipe().unwrap();
        let (_from_client, out) = std::io::pipe().unwrap();
        to_client.write_all(text).unwrap();
        // A script waiting for a copy keeps its output open.
        let _held = open.then_some(to_client);
        through(input, out, "work").err().expect("not attached")
    };
    let other = said(b"RSEDIT-NEED Plan9 mips\n", true);
    assert!(other.contains("plan9 on mips"), "{other}");
    assert!(other.contains("install rsedit"), "{other}");
    let gone = said(b"motd\nrsedit: Unknown option: --attach-stdio\n", false);
    assert!(gone.contains("Unknown option: --attach-stdio"), "{gone}");
    assert!(gone.contains("dev closed the connection"), "{gone}");
}
