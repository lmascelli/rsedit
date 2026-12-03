//! The client of a session, `rsedit --attach NAME`: no editor of its own,
//! but [`Remote`], the session across its socket, which the terminal's loop
//! and the window's draw as they draw the editor of this process. Unix only.
//!
//! Design: `doc/architettura-editor.typ, <remoto-schermo>`.
use crate::backend::Backend;
use crate::gui::gui_main;
use crate::server::VERSION;
use crate::tui::tui_main;
use rsedit_core::{
    AppDir, DirError, DirOptions, FrameSnapshot, FromClient, FromServer, FrontEndState, Input,
    KeyEvent, Menu, MenuItemId, MouseEvent, Request, SCREEN_PROTOCOL, ScreenHello, app_dir,
};
use std::cell::Cell;
use std::io::ErrorKind;
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// How long a session has to say hello, and to answer for a menu.
const ANSWER_WAIT: Duration = Duration::from_secs(5);

/// Attaches to the session NAME, in a window when GUI asks for one, drawn
/// with FONT, or else in the terminal, until the client leaves it or it
/// ends, which is said.
pub fn attach_main(
    name: &str,
    gui: bool,
    font: Option<PathBuf>,
) -> Result<(), Box<dyn std::error::Error>> {
    let dir = match app_dir(DirOptions {
        dir: AppDir::Runtime,
        create: false,
    }) {
        Ok(dir) => dir,
        Err(DirError::NotFound(_)) => return Err(no_session(name).into()),
        Err(why) => return Err(format!("rsedit cannot reach its sessions: {why}").into()),
    };
    let remote = Remote::connect(&dir.join(name), name)?;
    let link = remote.link.clone();
    if gui {
        gui_main(remote, font)?;
    } else {
        tui_main(&remote)?;
    }
    match link.end() {
        Some(End::Closed) => println!("rsedit: the session {name} has ended"),
        Some(End::Broken(why)) => {
            return Err(format!("rsedit: the session {name} broke off: {why}").into());
        }
        None => {}
    }
    Ok(())
}

/// Returns what is said when there is no session NAME to attach to.
fn no_session(name: &str) -> String {
    format!("there is no session {name}: rsedit --sessions lists those running")
}

/// How the connection to a session ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum End {
    /// The session closed it: it ended.
    Closed,
    /// What came could not be read.
    Broken(String),
}

/// What the thread that reads the session has read, for the loop.
#[derive(Default)]
struct Seen {
    /// The last snapshot read, by its number, until the loop takes it and
    /// confirms it: the session sends no other until then.
    fresh: Option<(u32, FrameSnapshot)>,
    /// The last snapshot the loop took, without what it said once -- the
    /// clipboard's text, a menu to open: drawn again until the next.
    shown: FrameSnapshot,
    /// What the front end reads besides the snapshot.
    front: FrontEndState,
    /// How the connection ended, once it has.
    ended: Option<End>,
}

/// What the loop and the thread that reads the session share.
#[derive(Default)]
struct Link {
    seen: Mutex<Seen>,
    /// What wakes the loop, once it has said.
    wake: Mutex<Option<Box<dyn Fn() + Send + Sync>>>,
    /// Whether the client left the session, which goes on.
    detached: AtomicBool,
}

impl Link {
    fn seen(&self) -> MutexGuard<'_, Seen> {
        self.seen.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Wakes the loop, if it has said how.
    fn wake(&self) {
        if let Some(wake) = self
            .wake
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
        {
            wake();
        }
    }

    /// Returns how the connection ended, unless the client left.
    fn end(&self) -> Option<End> {
        if self.detached.load(Ordering::SeqCst) {
            return None;
        }
        self.seen().ended.clone()
    }
}

/// A session, as the loops reach it: the events and the requests written to
/// its socket, and the snapshots read by a thread of its own, one confirmed
/// for each the loop takes.
pub struct Remote {
    stream: UnixStream,
    link: Arc<Link>,
    /// The menus asked for, by the number of their request.
    menus: Receiver<(u32, Menu)>,
    /// The number of the last request.
    asked: Cell<u32>,
}

impl Remote {
    /// Connects to the session NAME, at PATH, and exchanges the hellos:
    /// refused when nobody listens there, and when the session speaks
    /// another screen protocol, whose version of rsedit is said. Attached
    /// once [`Backend::first_size`] gives the session a size.
    pub fn connect(path: &Path, name: &str) -> Result<Remote, String> {
        let mut stream = UnixStream::connect(path).map_err(|why| match why.kind() {
            ErrorKind::NotFound | ErrorKind::ConnectionRefused => no_session(name),
            _ => format!("rsedit cannot reach the session {name}: {why}"),
        })?;
        let silent =
            |why: &dyn std::fmt::Display| format!("the session {name} did not answer: {why}");
        stream
            .set_read_timeout(Some(ANSWER_WAIT))
            .map_err(|why| silent(&why))?;
        FromClient::Hello(ScreenHello {
            protocol: SCREEN_PROTOCOL,
            version: VERSION.into(),
        })
        .write_to(&mut stream)
        .map_err(|why| silent(&why))?;
        match FromServer::read_from(&mut stream, None) {
            Ok(Some(FromServer::Hello(hello))) if hello.protocol == SCREEN_PROTOCOL => {}
            Ok(Some(FromServer::Hello(hello))) => {
                return Err(format!(
                    "the session {name} is rsedit {}, whose screen rsedit {VERSION} cannot \
                     draw: attach with rsedit {} instead",
                    hello.version, hello.version
                ));
            }
            Ok(_) => return Err(silent(&"no hello")),
            Err(why) => return Err(silent(&why)),
        }
        stream.set_read_timeout(None).map_err(|why| silent(&why))?;
        let reader = stream.try_clone().map_err(|why| silent(&why))?;
        let link = Arc::new(Link::default());
        let (answers, menus) = mpsc::channel();
        let shared = link.clone();
        std::thread::Builder::new()
            .name("session reader".into())
            .spawn(move || read_session(reader, &shared, answers))
            .map_err(|why| silent(&why))?;
        Ok(Remote {
            stream,
            link,
            menus,
            asked: Cell::new(0),
        })
    }

    /// Returns how the connection ended, once it has, unless the client
    /// left: what only the tests name, `attach_main` asking the link.
    #[cfg(test)]
    pub fn ended(&self) -> Option<End> {
        self.link.end()
    }

    /// Writes MESSAGE to the session: a connection that is gone is the
    /// reader's to report.
    fn send(&self, message: FromClient) {
        let _ = message.write_to(&mut &self.stream);
    }

    fn input(&self, input: Input) {
        self.send(FromClient::Input(input));
    }

    /// Sends REQUEST, and returns its number.
    fn request(&self, request: Request) -> u32 {
        let number = self.asked.get().wrapping_add(1);
        self.asked.set(number);
        self.send(FromClient::Request(number, request));
        number
    }
}

impl Drop for Remote {
    /// Leaves the session: its reader sees the connection close.
    fn drop(&mut self) {
        let _ = self.stream.shutdown(Shutdown::Both);
    }
}

/// Reads what the session sends on STREAM until the connection ends: each
/// snapshot the difference from the one before, what the front end reads
/// besides, and the menus asked for, handed on through ANSWERS. LINK wakes
/// the loop for what it draws, and for the end.
fn read_session(mut stream: UnixStream, link: &Link, answers: Sender<(u32, Menu)>) {
    let mut held: Option<(u32, FrameSnapshot)> = None;
    let end = loop {
        let base = held.as_ref().map(|(number, frame)| (*number, frame));
        match FromServer::read_from(&mut stream, base) {
            Ok(Some(FromServer::Snapshot(number, frame))) => {
                held = Some((number, frame.clone()));
                link.seen().fresh = Some((number, frame));
            }
            Ok(Some(FromServer::State(front))) => link.seen().front = front,
            Ok(Some(FromServer::Menu(number, menu))) => {
                let _ = answers.send((number, menu));
                continue;
            }
            Ok(Some(FromServer::Hello(_) | FromServer::Status(_))) => continue,
            Ok(None) => break End::Closed,
            Err(why) => break End::Broken(why.to_string()),
        }
        link.wake();
    };
    link.seen().ended = Some(end);
    link.wake();
}

impl Backend for Remote {
    /// Gives the session this client's size, which attaches it.
    fn first_size(&self, width: usize, height: usize) {
        self.resize(width, height);
    }

    /// Until the session ends, or the client leaves it.
    fn is_running(&self) -> bool {
        !self.link.detached.load(Ordering::SeqCst) && self.link.seen().ended.is_none()
    }

    /// Returns the session's last snapshot, at its size, confirmed the first
    /// time it is returned: what it says once is said only then.
    fn snapshot(&self, _width: usize, _height: usize) -> FrameSnapshot {
        let mut seen = self.link.seen();
        let Some((number, frame)) = seen.fresh.take() else {
            return seen.shown.clone();
        };
        let mut shown = frame.clone();
        shown.clipboard = None;
        shown.menu = None;
        seen.shown = shown;
        drop(seen);
        self.send(FromClient::Ack(number));
        frame
    }

    /// Gives the session this client's size: the session takes the size of
    /// the client that wrote last.
    fn resize(&self, width: usize, height: usize) {
        self.input(Input::Resize { width, height });
    }

    /// The session does what is due.
    fn tick(&self) {}

    /// No wait while a snapshot is to be taken, or the connection has
    /// ended; else as long as anything takes.
    fn next_redraw_in(&self, _frame: &FrameSnapshot) -> Option<Duration> {
        let seen = self.link.seen();
        (seen.fresh.is_some() || seen.ended.is_some()).then_some(Duration::ZERO)
    }

    fn drag_scroll_in(&self) -> Option<Duration> {
        None
    }

    /// WAKE is called for each snapshot read, and when the connection ends.
    fn on_background_change(&self, wake: impl Fn() + Send + Sync + 'static) {
        *self.link.wake.lock().unwrap_or_else(PoisonError::into_inner) = Some(Box::new(wake));
    }

    fn handle_key_event(&self, event: KeyEvent) {
        self.input(Input::Key(event));
    }

    fn handle_paste(&self, text: String) {
        self.input(Input::Paste(text));
    }

    /// Never a frame now: the snapshot that the event makes comes on its own.
    fn handle_mouse_event(&self, event: MouseEvent) -> bool {
        self.input(Input::Mouse(event));
        false
    }

    /// Asks the session, and waits for its answer: an empty bar when none
    /// comes in time.
    fn menu_bar(&self) -> Menu {
        let number = self.request(Request::MenuBar);
        let deadline = Instant::now() + ANSWER_WAIT;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.menus.recv_timeout(left) {
                Ok((answered, menu)) if answered == number => return menu,
                // The answer to a request that gave up waiting.
                Ok(_) => continue,
                Err(_) => return Menu::default(),
            }
        }
    }

    fn run_menu_item(&self, id: MenuItemId) {
        self.request(Request::RunMenuItem(id));
    }

    fn run_named_command(&self, name: &str) {
        self.request(Request::RunNamedCommand(name.into()));
    }

    fn request_quit(&self) {
        self.request(Request::Quit);
    }

    /// Asks the session to visit PATH: what it refuses, it says in its echo
    /// area.
    fn open(&self, path: &Path) -> Result<(), String> {
        let path = path.to_str().ok_or("rsedit requires a UTF-8 file path")?;
        self.request(Request::Open(path.into()));
        Ok(())
    }

    /// Says MESSAGE in the last row of the echo area, until the session's
    /// next snapshot.
    fn set_echo_message(&self, message: &str) {
        let mut seen = self.link.seen();
        match seen.shown.echo_area.last_mut() {
            Some(last) => *last = message.into(),
            None => seen.shown.echo_area.push(message.into()),
        }
    }

    /// The client keeps no log.
    fn log_diagnostic(&self, _message: &str) {}

    fn menu_bar_mode(&self) -> bool {
        self.link.seen().front.menu_bar_mode
    }

    fn mouse_mode(&self) -> bool {
        self.link.seen().front.mouse_mode
    }

    fn prompt_open(&self) -> bool {
        self.link.seen().front.prompt_open
    }

    fn vim_state(&self) -> String {
        self.link.seen().front.vim_state.clone()
    }

    /// Leaves the session, which goes on: the window closes now.
    fn close(&self) -> bool {
        self.link.detached.store(true, Ordering::SeqCst);
        let _ = self.stream.shutdown(Shutdown::Both);
        true
    }
}
