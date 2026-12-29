//! The client of a session, `Remote`, against a session in this process: a
//! key comes back in the snapshot; a menu of the bar is the session's; the
//! clipboard's text is given once; a dropped file opens with a request;
//! closing leaves the session running; its end ends the client; a session of
//! another screen protocol is named, and not attached to.
//!
//! Design: `doc/architettura-editor.typ, <remoto-schermo>`.
use super::server_tests::{DEADLINE, shows, socket_dir, start_with};
use crate::client::{End, Remote};
use rsedit_core::{
    Backend, Capabilities, FrameSnapshot, FromClient, FromServer, KeyCode, KeyEvent, KeyModifiers,
    MenuItem, SCREEN_PROTOCOL, ScreenHello,
};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

/// What the sessions of these tests start with: `C-x C-c`, the menu bar
/// with an entry of its own, kills sent to the clipboard, and a command
/// that cuts the first line.
const SETUP: &str = r#"(progn
  (define-key nil "C-x C-c" 'quit)
  (setq menu-bar-mode t)
  (menu-bar-add '("Test" "Mark") '(insert "M3nu"))
  (defvar clipboard-sync t)
  (defun client-test-cut () (goto-char 0) (kill-line))
  (register-command "client-test-cut" nil))"#;

/// Starts the session NAME in a directory of its own; returns the directory,
/// the socket, and what says that the session ended.
fn session(name: &str) -> (PathBuf, PathBuf, Receiver<()>) {
    let dir = socket_dir(&format!("client-{name}"));
    let (path, ended) = start_with(&dir, name, SETUP);
    (dir, path, ended)
}

/// Attaches to the session at PATH at 80 by 24; returns the client, and
/// what says that it woke the loop.
fn attach(path: &Path) -> (Remote, Receiver<()>) {
    let remote = Remote::connect(path, "test").expect("the client attaches");
    let (wake, woken) = mpsc::channel();
    remote.on_background_change(move || {
        let _ = wake.send(());
    });
    remote.first_size(80, 24);
    (remote, woken)
}

/// Takes REMOTE's snapshots as a loop does, waiting to be woken between two,
/// until one that WANTED takes.
fn until(
    remote: &Remote,
    woken: &Receiver<()>,
    wanted: impl Fn(&FrameSnapshot) -> bool,
) -> FrameSnapshot {
    let deadline = Instant::now() + DEADLINE;
    loop {
        let frame = remote.snapshot(0, 0);
        if wanted(&frame) {
            return frame;
        }
        let left = deadline.saturating_duration_since(Instant::now());
        woken.recv_timeout(left).expect("a snapshot in time");
    }
}

fn type_text(remote: &Remote, text: &str) {
    for c in text.chars() {
        remote.handle_key_event(KeyEvent {
            code: KeyCode::Char(c),
            modifiers: KeyModifiers::default(),
        });
    }
}

/// Ends the session through REMOTE, and waits for it to.
fn quit(remote: &Remote, ended: &Receiver<()>) {
    remote.request_quit();
    ended.recv_timeout(DEADLINE).expect("the session ends");
}

#[test]
fn a_key_comes_back_in_the_snapshot() {
    let (dir, path, ended) = session("key");
    let (remote, woken) = attach(&path);
    let frame = until(&remote, &woken, |frame| frame.width > 0);
    assert_eq!((frame.width, frame.height), (80, 24), "the client's size");
    assert!(!shows(&frame, "Q7"));
    type_text(&remote, "Q7");
    until(&remote, &woken, |frame| shows(frame, "Q7"));
    assert!(remote.is_running());
    quit(&remote, &ended);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_menu_of_the_bar_is_the_sessions_and_runs_there() {
    let (dir, path, ended) = session("menu");
    let (remote, woken) = attach(&path);
    let frame = until(&remote, &woken, |frame| !frame.menu_bar.is_empty());
    assert!(frame.menu_bar.iter().any(|label| label == "Test"));
    assert!(remote.menu_bar_mode(), "the front end's state came with it");
    let bar = remote.menu_bar();
    let mark = bar
        .items
        .iter()
        .find_map(|item| match item {
            MenuItem::Submenu { label, menu } if label == "Test" => menu.items.first(),
            _ => None,
        })
        .expect("the session's own menu");
    let MenuItem::Action { label, id, .. } = mark else {
        panic!("an action, not {mark:?}");
    };
    assert_eq!(label, "Mark");
    remote.run_menu_item(*id);
    until(&remote, &woken, |frame| shows(frame, "M3nu"));
    quit(&remote, &ended);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_request_to_change_the_window_comes_once() {
    let (dir, path, ended) = session("window");
    let (remote, woken) = attach(&path);
    remote.declare(
        Capabilities::default()
            .with_maximize(true)
            .with_fullscreen(true),
    );
    until(&remote, &woken, |_| true);
    remote.run_named_command("toggle-frame-maximized");
    let frame = until(&remote, &woken, |frame| frame.toggle_maximized);
    assert!(!frame.toggle_fullscreen);
    assert!(
        !remote.snapshot(0, 0).toggle_maximized,
        "drawn again, the snapshot does not ask again"
    );
    remote.run_named_command("toggle-frame-fullscreen");
    let frame = until(&remote, &woken, |frame| frame.toggle_fullscreen);
    assert!(!frame.toggle_maximized);
    assert!(!remote.snapshot(0, 0).toggle_fullscreen);
    quit(&remote, &ended);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_clipboards_text_comes_once() {
    let (dir, path, ended) = session("clip");
    let (remote, woken) = attach(&path);
    type_text(&remote, "C1ip");
    until(&remote, &woken, |frame| shows(frame, "C1ip"));
    remote.run_named_command("client-test-cut");
    let frame = until(&remote, &woken, |frame| frame.clipboard.is_some());
    assert_eq!(frame.clipboard.as_deref(), Some("C1ip"));
    assert_eq!(
        remote.snapshot(0, 0).clipboard,
        None,
        "drawn again, the snapshot has nothing for the clipboard"
    );
    quit(&remote, &ended);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_file_dropped_on_the_window_opens_in_the_session() {
    let (dir, path, ended) = session("open");
    let file = dir.join("dropped.txt");
    std::fs::write(&file, "D7op\n").unwrap();
    let (remote, woken) = attach(&path);
    until(&remote, &woken, |frame| frame.width > 0);
    remote.open(&file).expect("asked");
    until(&remote, &woken, |frame| shows(frame, "D7op"));
    quit(&remote, &ended);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn closing_leaves_the_session_running_for_the_next_client() {
    let (dir, path, ended) = session("close");
    let (first, woken) = attach(&path);
    type_text(&first, "L3ft");
    until(&first, &woken, |frame| shows(frame, "L3ft"));
    assert!(first.close(), "the window closes at once");
    assert!(!first.is_running());
    assert_eq!(first.ended(), None, "the client left: no end to say");
    drop(first);

    let (second, woken) = attach(&path);
    until(&second, &woken, |frame| shows(frame, "L3ft"));
    quit(&second, &ended);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_end_of_the_session_ends_the_client() {
    let (dir, path, ended) = session("end");
    let (remote, woken) = attach(&path);
    until(&remote, &woken, |frame| frame.width > 0);
    for c in ['x', 'c'] {
        remote.handle_key_event(KeyEvent {
            code: KeyCode::Char(c),
            modifiers: KeyModifiers {
                ctrl: true,
                ..Default::default()
            },
        });
    }
    ended.recv_timeout(DEADLINE).expect("C-x C-c ends the session");
    let deadline = Instant::now() + DEADLINE;
    while remote.is_running() {
        let left = deadline.saturating_duration_since(Instant::now());
        woken.recv_timeout(left).expect("woken by the end");
    }
    assert_eq!(remote.ended(), Some(End::Closed));
    assert_eq!(
        remote.next_redraw_in(&FrameSnapshot::default()),
        Some(Duration::ZERO),
        "a loop waiting is woken to find it"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_session_of_another_screen_protocol_is_named_and_not_attached_to() {
    let dir = socket_dir("client-other");
    let path = dir.join("other");
    let listener = UnixListener::bind(&path).unwrap();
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
    let refused = Remote::connect(&path, "other").err().expect("refused");
    assert!(refused.contains("rsedit 9.9.9"), "{refused}");
    let said = session.join().unwrap();
    assert!(
        matches!(said.as_slice(), [FromClient::Hello(hello)] if hello.protocol == SCREEN_PROTOCOL),
        "a hello, and nothing that attaches: {said:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
