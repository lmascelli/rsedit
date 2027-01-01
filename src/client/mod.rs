//! The client of a session, `rsedit --attach [HOST:]NAME`: no editor of its
//! own, but [`Remote`], the session across its socket, or across ssh and the
//! bridge that ssh runs on HOST, which the terminal's loop and the window's
//! draw as they draw the editor of this process. The socket is Unix only;
//! ssh is not.
//!
//! Design: `doc/architettura-editor.typ, <remoto-schermo>`.
use crate::VERSION;
use crate::gui::gui_main;
use crate::tui::tui_main;
#[cfg(unix)]
use rsedit_core::{AppDir, DirError, DirOptions, app_dir};
use rsedit_core::{
    Backend, Capabilities, FrameSnapshot, FromClient, FromServer, FrontEndState, Greeting, Input,
    KeyEvent, MAX_PREAMBLE, Menu, MenuItemId, MouseEvent, Request, SCREEN_PROTOCOL, ScreenHello,
    SshHost, TabBarAction, Unheard, WindowFont, attach_script, read_greeting, send_program, sh_c,
    ssh_arguments,
};
use std::cell::{Cell, RefCell};
#[cfg(unix)]
use std::io::ErrorKind;
use std::io::{Cursor, Read, Write};
#[cfg(unix)]
use std::net::Shutdown;
#[cfg(unix)]
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// How long a session has to say hello, and to answer for a menu.
const ANSWER_WAIT: Duration = Duration::from_secs(5);

/// How long ssh has to end once the client has left, before it is killed.
const LEAVE_WAIT: Duration = Duration::from_secs(2);

/// How often the client looks whether ssh has ended.
const LEAVE_POLL: Duration = Duration::from_millis(10);

/// Attaches to the session NAME, on HOST through ssh when one is given, in
/// a window when GUI asks for one, drawn with FONT and FALLBACK_FONTS, or
/// else in the terminal, until the client leaves it or it ends, which is
/// said.
pub fn attach_main(
    host: Option<&SshHost>,
    name: &str,
    gui: bool,
    font: Option<PathBuf>,
    fallback_fonts: Vec<PathBuf>,
) -> Result<(), Box<dyn std::error::Error>> {
    let (remote, ssh) = match host {
        Some(host) => {
            let (remote, ssh) = Ssh::attach(host, name, gui)?;
            (remote, Some(ssh))
        }
        None => (attach_here(name)?, None),
    };
    let link = remote.link.clone();
    if gui {
        gui_main(remote, font, fallback_fonts)?;
    } else {
        tui_main(&remote)?;
        drop(remote);
    }
    let broke = ssh.and_then(Ssh::finish);
    match link.end() {
        Some(End::Closed) => match broke {
            Some(why) => return Err(why.into()),
            None => println!("rsedit: the session {name} has ended"),
        },
        Some(End::Broken(why)) => {
            return Err(format!("rsedit: the session {name} broke off: {why}").into());
        }
        None => {}
    }
    Ok(())
}

/// Connects to the session NAME of this machine, at its socket.
#[cfg(unix)]
fn attach_here(name: &str) -> Result<Remote, String> {
    let dir = match app_dir(DirOptions {
        dir: AppDir::Runtime,
        create: false,
    }) {
        Ok(dir) => dir,
        Err(DirError::NotFound(_)) => return Err(no_session(name)),
        Err(why) => return Err(format!("rsedit cannot reach its sessions: {why}")),
    };
    Remote::connect(&dir.join(name), name)
}

/// There is no session NAME on this machine: sessions are Unix only.
#[cfg(not(unix))]
fn attach_here(name: &str) -> Result<Remote, String> {
    Err(format!(
        "there is no session {name}: rsedit has no sessions on this system, they are Unix only"
    ))
}

/// Returns what is said when there is no session NAME to attach to.
#[cfg(unix)]
fn no_session(name: &str) -> String {
    format!("there is no session {name}: rsedit --sessions lists those running")
}

/// Returns what is said when the session NAME did not answer, and WHY.
fn silent(name: &str, why: &dyn std::fmt::Display) -> String {
    format!("the session {name} did not answer: {why}")
}

/// Returns TEXT after a colon, on lines of its own, to end a message with;
/// nothing when it is blank.
fn then_text(text: &[u8]) -> String {
    let text = String::from_utf8_lossy(text);
    match text.trim() {
        "" => String::new(),
        text => format!(":\n{text}"),
    }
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
/// its socket, or to ssh, and the snapshots read by a thread of its own, one
/// confirmed for each the loop takes.
pub struct Remote {
    /// Where the events and the requests go: the socket, or ssh's standard
    /// input. Gone once the client has left.
    out: RefCell<Option<Box<dyn Write + Send>>>,
    /// Closes what the reader reads: the socket's other half. Nothing for
    /// ssh, whose standard input, closed, ends the bridge and then ssh.
    hang_up: Box<dyn Fn() + Send>,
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
    #[cfg(unix)]
    pub fn connect(path: &Path, name: &str) -> Result<Remote, String> {
        let mut stream = UnixStream::connect(path).map_err(|why| match why.kind() {
            ErrorKind::NotFound | ErrorKind::ConnectionRefused => no_session(name),
            _ => format!("rsedit cannot reach the session {name}: {why}"),
        })?;
        stream
            .set_read_timeout(Some(ANSWER_WAIT))
            .map_err(|why| silent(name, &why))?;
        let mut out = stream.try_clone().map_err(|why| silent(name, &why))?;
        Self::greet(&mut stream, &mut out, name)?;
        stream
            .set_read_timeout(None)
            .map_err(|why| silent(name, &why))?;
        let other = stream.try_clone().map_err(|why| silent(name, &why))?;
        let hang_up = move || {
            let _ = other.shutdown(Shutdown::Both);
        };
        Self::reading(stream, Box::new(out), Box::new(hang_up), name)
    }

    /// Attaches to the session NAME through the bridge that ssh runs on
    /// HOST, reading ssh's standard output, INPUT, and writing its standard
    /// input, OUT: the text before the bridge's greeting is skipped, this
    /// rsedit is sent when HOST has none and is the same system, and the
    /// hellos are exchanged, with no limit on the wait: ssh may be asking for
    /// a password. Leaving closes OUT, which ends the bridge.
    pub fn through(
        mut input: impl Read + Send + 'static,
        mut out: impl Write + Send + 'static,
        host: &str,
        name: &str,
    ) -> Result<Remote, String> {
        let mut skipped = Vec::new();
        let header = loop {
            match read_greeting(&mut input, &mut skipped) {
                Ok(Greeting::Hello(header)) => break header,
                Ok(Greeting::Need(system, machine))
                    if system == std::env::consts::OS && machine == std::env::consts::ARCH =>
                {
                    let program = std::env::current_exe()
                        .and_then(std::fs::read)
                        .map_err(|why| format!("rsedit cannot read itself for {host}: {why}"))?;
                    send_program(&mut out, &program)
                        .map_err(|why| format!("rsedit could not be copied to {host}: {why}"))?;
                }
                Ok(Greeting::Need(system, machine)) => {
                    return Err(format!(
                        "{host} has no rsedit, and is {system} on {machine}, where this one does \
                         not run: install rsedit {VERSION} there, in the PATH, ~/.local/bin or \
                         ~/.cargo/bin"
                    ));
                }
                Ok(Greeting::Failed) => {
                    return Err(format!("rsedit could not be copied to {host}"));
                }
                Err(Unheard::Ended) => {
                    return Err(format!(
                        "{host} closed the connection before the session {name} answered{}",
                        then_text(&skipped)
                    ));
                }
                Err(Unheard::TooLong) => {
                    return Err(format!(
                        "{host} sent over {} KiB of text before the session {name} answered: \
                         a file its login shell reads writes even without a terminal",
                        MAX_PREAMBLE / 1024
                    ));
                }
                Err(Unheard::Io(why)) => return Err(format!("rsedit cannot read ssh: {why}")),
            }
        };
        let mut input = Cursor::new(header).chain(input);
        Self::greet(&mut input, &mut out, name)?;
        Self::reading(input, Box::new(out), Box::new(|| {}), name)
    }

    /// Says hello on OUT and reads the session NAME's on INPUT: refused when
    /// the session speaks another screen protocol, whose version of rsedit is
    /// said.
    fn greet(input: &mut impl Read, out: &mut impl Write, name: &str) -> Result<(), String> {
        FromClient::Hello(ScreenHello {
            protocol: SCREEN_PROTOCOL,
            version: VERSION.into(),
        })
        .write_to(out)
        .map_err(|why| silent(name, &why))?;
        out.flush().map_err(|why| silent(name, &why))?;
        match FromServer::read_from(input, None) {
            Ok(Some(FromServer::Hello(hello))) if hello.protocol == SCREEN_PROTOCOL => Ok(()),
            Ok(Some(FromServer::Hello(hello))) => Err(format!(
                "the session {name} is rsedit {}, whose screen rsedit {VERSION} cannot \
                 draw: attach with rsedit {} instead",
                hello.version, hello.version
            )),
            Ok(_) => Err(silent(name, &"no hello")),
            Err(why) => Err(silent(name, &why)),
        }
    }

    /// Returns the session NAME, read on INPUT by a thread of its own and
    /// written on OUT; HANG_UP closes the connection, for the reader to see
    /// it end.
    fn reading(
        input: impl Read + Send + 'static,
        out: Box<dyn Write + Send>,
        hang_up: Box<dyn Fn() + Send>,
        name: &str,
    ) -> Result<Remote, String> {
        let link = Arc::new(Link::default());
        let (answers, menus) = mpsc::channel();
        let shared = link.clone();
        std::thread::Builder::new()
            .name("session reader".into())
            .spawn(move || read_session(input, &shared, answers))
            .map_err(|why| silent(name, &why))?;
        Ok(Remote {
            out: RefCell::new(Some(out)),
            hang_up,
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
        if let Some(out) = self.out.borrow_mut().as_mut() {
            let _ = message.write_to(out);
        }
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

    /// Leaves the session: what writes to it closed, then the connection.
    fn leave(&self) {
        self.out.borrow_mut().take();
        (self.hang_up)();
    }
}

impl Drop for Remote {
    /// Leaves the session: its reader sees the connection close.
    fn drop(&mut self) {
        self.leave();
    }
}

/// Reads what the session sends on INPUT until the connection ends: each
/// snapshot the difference from the one before, what the front end reads
/// besides, and the menus asked for, handed on through ANSWERS. LINK wakes
/// the loop for what it draws, and for the end.
fn read_session(mut input: impl Read, link: &Link, answers: Sender<(u32, Menu)>) {
    let mut held: Option<(u32, FrameSnapshot)> = None;
    let end = loop {
        let base = held.as_ref().map(|(number, frame)| (*number, frame));
        match FromServer::read_from(&mut input, base) {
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

/// The ssh that carries a client to a session on another machine, and what
/// it says on its standard error, for the message that says why it ended.
struct Ssh {
    child: Child,
    /// What ssh wrote on its standard error, the last [`MAX_PREAMBLE`] bytes,
    /// once it has closed it.
    errors: Receiver<Vec<u8>>,
    /// The machine, for the messages.
    host: String,
}

impl Ssh {
    /// Runs ssh to the bridge of the session NAME on HOST, and attaches
    /// through it; with BATCH, `BatchMode=yes`, for a window that no terminal
    /// can ask a password for. In the terminal ssh asks for one before the
    /// client takes the screen.
    fn attach(host: &SshHost, name: &str, batch: bool) -> Result<(Remote, Ssh), String> {
        let command = sh_c(&attach_script(VERSION, name));
        let mut child = Command::new("ssh")
            .args(ssh_arguments(host, batch, &[], &command))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|why| format!("rsedit cannot run ssh: {why}"))?;
        let (Some(input), Some(output), Some(errors)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            let _ = child.kill();
            return Err("rsedit cannot talk to ssh".into());
        };
        let (keep, kept) = mpsc::channel();
        let keeping = std::thread::Builder::new()
            .name("ssh errors".into())
            .spawn(move || {
                let _ = keep.send(last_bytes(errors));
            });
        let mut ssh = Ssh {
            child,
            errors: kept,
            host: host.to_string(),
        };
        if let Err(why) = keeping {
            ssh.stop();
            return Err(format!("rsedit cannot read ssh: {why}"));
        }
        match Remote::through(output, input, &ssh.host, name) {
            Ok(remote) => Ok((remote, ssh)),
            Err(why) => {
                ssh.stop();
                Err(ssh.said(why))
            }
        }
    }

    /// Waits for ssh to end, the client gone or the session ended: returns
    /// why the connection broke when ssh itself failed, with 255.
    fn finish(mut self) -> Option<String> {
        let failed = self.stop().and_then(|status| status.code()) == Some(255);
        failed.then(|| self.said(format!("rsedit: the connection to {} broke off", self.host)))
    }

    /// Returns how ssh ended, given `LEAVE_WAIT` to; `None` when it was
    /// killed then.
    fn stop(&mut self) -> Option<ExitStatus> {
        let deadline = Instant::now() + LEAVE_WAIT;
        loop {
            match self.child.try_wait() {
                Ok(Some(status)) => return Some(status),
                Ok(None) if Instant::now() < deadline => std::thread::sleep(LEAVE_POLL),
                _ => {
                    let _ = self.child.kill();
                    let _ = self.child.wait();
                    return None;
                }
            }
        }
    }

    /// Returns WHY, and what ssh said on its standard error, if anything.
    fn said(&self, why: String) -> String {
        let errors = self.errors.recv_timeout(LEAVE_WAIT).unwrap_or_default();
        format!("{why}{}", then_text(&errors))
    }
}

/// Returns what INPUT gives until it ends, the last [`MAX_PREAMBLE`] bytes.
fn last_bytes(mut input: impl Read) -> Vec<u8> {
    let mut kept = Vec::new();
    let mut buffer = [0; 4096];
    loop {
        match input.read(&mut buffer) {
            Ok(0) => return kept,
            Ok(read) => {
                kept.extend_from_slice(&buffer[..read]);
                let over = kept.len().saturating_sub(MAX_PREAMBLE);
                kept.drain(..over);
            }
            Err(why) if why.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return kept,
        }
    }
}

impl Backend for Remote {
    /// Tells the session what this client can draw, before the size that
    /// attaches it: the session composes for what its clients have in
    /// common.
    fn declare(&self, capabilities: Capabilities) {
        self.send(FromClient::Capabilities(capabilities));
    }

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
        shown.toggle_maximized = false;
        shown.toggle_fullscreen = false;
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

    fn focus_changed(&self, focused: bool) {
        self.input(Input::Focus(focused));
    }

    /// Never a frame now: the snapshot that the event makes comes on its own.
    fn anchor_drag(&self, event: rsedit_core::AnchorDrag) -> bool {
        self.input(Input::Anchor(event));
        false
    }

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

    fn tab_bar_action(&self, action: TabBarAction) {
        self.request(Request::TabBar(action));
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

    fn tab_bar_shown(&self) -> bool {
        self.link.seen().front.tab_bar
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

    fn window_font(&self) -> WindowFont {
        self.link.seen().front.font.clone()
    }

    /// Leaves the session, which goes on: the window closes now.
    fn close(&self) -> bool {
        self.link.detached.store(true, Ordering::SeqCst);
        self.leave();
        true
    }
}
