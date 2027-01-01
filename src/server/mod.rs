//! The session server, a third front end: the editor with no screen of its
//! own, its snapshots sent to the clients attached to a Unix socket and their
//! events taken in as the terminal's are; and `--sessions`, which lists the
//! sessions alive; and `--attach-stdio`, the bridge to a session that ssh
//! runs for a client on another machine. Unix only.
//!
//! Design: `doc/architettura-editor.typ, <remoto-schermo>`.
use crate::VERSION;
use rsedit_core::{
    AppDir, Backend, BufferTrait, Capabilities, DirError, DirOptions, EditorState, Env,
    FrameSnapshot, FromClient, FromServer, FrontEndState, Input, LispContext, Local, MenuRequest,
    QuitHandle, Request, SCREEN_PROTOCOL, ScreenHello, SessionStatus, WireError, app_dir,
    write_snapshot_to,
};
use std::collections::HashMap;
use std::io::{ErrorKind, Write};
use std::net::Shutdown;
use std::os::unix::fs::FileTypeExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

mod bridge;
pub use bridge::attach_stdio_main;
// What only the tests name: the bridge on any two streams.
#[cfg(test)]
pub use bridge::attach_stdio;

/// The size a session has until a client gives it one.
const FIRST_SIZE: (usize, usize) = (80, 24);

/// How long `--sessions` waits for a session to answer.
const STATUS_WAIT: Duration = Duration::from_secs(2);

/// What wakes the session's loop.
enum Wakeup {
    /// A connection, by its number, with its half of the writing.
    Connected(usize, Client),
    /// What a connection sent, past its hello.
    From(usize, FromClient),
    /// A connection closed, or broke.
    Gone(usize),
    /// A job in the background changed something: the editor is asked again
    /// how long to wait.
    Background,
}

/// How the session is, for a connection's reader to answer `--sessions` with
/// while the editor runs a command, and what it asks on a client's C-g.
struct Shared {
    clients: AtomicUsize,
    width: AtomicUsize,
    height: AtomicUsize,
    quit: QuitHandle,
}

impl Shared {
    fn status(&self) -> SessionStatus {
        SessionStatus {
            clients: self.clients.load(Ordering::SeqCst),
            width: self.width.load(Ordering::SeqCst),
            height: self.height.load(Ordering::SeqCst),
        }
    }
}

/// A connection as the loop sees it: where to write to it, and what it has.
struct Client {
    /// Shut down when the session ends.
    stream: UnixStream,
    /// The frames for its writer, encoded.
    out: Sender<Vec<u8>>,
    /// The size of its frame, from its last `Resize`: `None` until it sends
    /// one, and until then it is not attached and is sent no snapshot.
    size: Option<(usize, usize)>,
    /// What it can draw, as it declared: nothing beyond a grid of cells
    /// until it has.
    capabilities: Capabilities,
    /// The snapshot sent and not yet confirmed, by its number: one at most.
    in_flight: Option<(u32, Arc<FrameSnapshot>)>,
    /// The last snapshot it confirmed: the base of the next difference.
    held: Option<(u32, Arc<FrameSnapshot>)>,
    /// The number of the session's snapshot sent to it last.
    sent: u32,
    /// What it was last told besides the snapshots.
    front: Option<FrontEndState>,
    /// Text for its clipboard, a menu to open and its window to maximize, to
    /// fill the screen or to give back its size, that came with a snapshot it
    /// was too far behind to be sent: they come with the next.
    owed_clipboard: Option<String>,
    owed_menu: Option<MenuRequest>,
    owed_toggle_maximized: bool,
    owed_toggle_fullscreen: bool,
}

impl Client {
    fn new(stream: UnixStream, out: Sender<Vec<u8>>) -> Self {
        Client {
            stream,
            out,
            size: None,
            capabilities: Capabilities::default(),
            in_flight: None,
            held: None,
            sent: 0,
            front: None,
            owed_clipboard: None,
            owed_menu: None,
            owed_toggle_maximized: false,
            owed_toggle_fullscreen: false,
        }
    }

    /// Sends it FRAME, the session's snapshot NUMBER, unless it has it or is
    /// still to confirm one: as a difference from the one it holds, after
    /// FRONT when that changed, with what it is owed.
    fn send_latest(
        &mut self,
        number: u32,
        frame: &Arc<FrameSnapshot>,
        front: &FrontEndState,
    ) -> Result<(), WireError> {
        if self.size.is_none() || self.in_flight.is_some() || self.sent == number {
            return Ok(());
        }
        let mut bytes = Vec::new();
        if self.front.as_ref() != Some(front) {
            FromServer::State(front.clone()).write_to(&mut bytes)?;
        }
        let snapshot = if self.owed_clipboard.is_some()
            || self.owed_menu.is_some()
            || self.owed_toggle_maximized
            || self.owed_toggle_fullscreen
        {
            let mut owed = FrameSnapshot::clone(frame);
            owed.clipboard = self.owed_clipboard.take();
            owed.menu = self.owed_menu.take();
            owed.toggle_maximized = std::mem::take(&mut self.owed_toggle_maximized);
            owed.toggle_fullscreen = std::mem::take(&mut self.owed_toggle_fullscreen);
            Arc::new(owed)
        } else {
            frame.clone()
        };
        let base = self.held.as_ref().map(|(held, old)| (*held, old.as_ref()));
        write_snapshot_to(&mut bytes, number, &snapshot, base)?;
        // A writer that is gone has ended the connection: its reader says so.
        let _ = self.out.send(bytes);
        self.front = Some(front.clone());
        self.in_flight = Some((number, snapshot));
        self.sent = number;
        Ok(())
    }

    /// Sends it MESSAGE now, whatever is in flight.
    fn send(&self, message: &FromServer) {
        let mut bytes = Vec::new();
        if message.write_to(&mut bytes).is_ok() {
            let _ = self.out.send(bytes);
        }
    }
}

/// The socket of a session, bound and listening; taken away when this is
/// dropped, however the session ends.
pub struct Listening {
    listener: UnixListener,
    path: PathBuf,
}

/// Binds the socket of the session NAME in the runtime directory, made if it
/// is not there: before the editor, so that a name in use costs no editor.
pub fn listen(name: &str) -> Result<Listening, String> {
    let dir = app_dir(DirOptions {
        dir: AppDir::Runtime,
        create: true,
    })
    .map_err(|why| format!("rsedit has nowhere for its sessions: {why}"))?;
    Listening::bind(&dir, name)
}

impl Listening {
    /// Binds the socket of the session NAME in DIR. A socket that nobody
    /// listens on any more is taken away first; one a session answers on is
    /// refused, as is anything else in its place.
    pub fn bind(dir: &Path, name: &str) -> Result<Listening, String> {
        let path = dir.join(name);
        if let Ok(metadata) = std::fs::symlink_metadata(&path) {
            if !metadata.file_type().is_socket() {
                return Err(format!("{} is in the way of the session", path.display()));
            }
            if UnixStream::connect(&path).is_ok() {
                return Err(format!("a session named {name} is running already"));
            }
            let _ = std::fs::remove_file(&path);
        }
        let listener = UnixListener::bind(&path)
            .map_err(|why| format!("rsedit cannot listen on {}: {why}", path.display()))?;
        Ok(Listening { listener, path })
    }

    /// Runs the editor STATE, with ENV, as this session until it quits: the
    /// loop of `tui_main`, with the events the clients send.
    pub fn run<B: BufferTrait>(
        self,
        state: &EditorState<B>,
        env: Arc<Env<EditorState<B>>>,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let shared = Arc::new(Shared {
            clients: AtomicUsize::new(0),
            width: AtomicUsize::new(0),
            height: AtomicUsize::new(0),
            quit: state.quit_handle(),
        });
        let (wakeups, inbox) = mpsc::channel();
        accept_clients(self.listener.try_clone()?, wakeups.clone(), shared.clone())?;
        state.on_background_change(move || {
            // Only a message: the loop composes the snapshot.
            let _ = wakeups.send(Wakeup::Background);
        });

        let mut size = FIRST_SIZE;
        state.resize(env.clone(), size.0, size.1);
        shared.width.store(size.0, Ordering::SeqCst);
        shared.height.store(size.1, Ordering::SeqCst);
        let mut clients: HashMap<usize, Client> = HashMap::new();
        // The session's last snapshot, by its number, without what is said
        // once -- the clipboard's text, a menu to open, a window to maximize
        // or to fill the screen -- which is owed to the clients attached when it was composed.
        let mut frame = Arc::new(FrameSnapshot::default());
        let mut number: u32 = 0;
        let mut front = FrontEndState::default();
        let mut capabilities = Capabilities::default();
        let mut dirty = true;

        while state.is_running() {
            // What every client attached can draw, which the frames are
            // composed for: it changes when one attaches, declares or goes.
            let common = common_capabilities(&clients);
            if common != capabilities {
                capabilities = common;
                state.set_capabilities(common);
                dirty = true;
            }
            if dirty {
                let mut next = state.snapshot(&env, size.0, size.1);
                let next_front = front_end_state(state, &env);
                let clipboard = next.clipboard.take();
                let menu = next.menu.take();
                let toggle_maximized = std::mem::take(&mut next.toggle_maximized);
                let toggle_fullscreen = std::mem::take(&mut next.toggle_fullscreen);
                for client in clients.values_mut().filter(|client| client.size.is_some()) {
                    if clipboard.is_some() {
                        client.owed_clipboard = clipboard.clone();
                    }
                    if menu.is_some() {
                        client.owed_menu = menu.clone();
                    }
                    // Asked twice before it is sent, it is as it was.
                    client.owed_toggle_maximized ^= toggle_maximized;
                    client.owed_toggle_fullscreen ^= toggle_fullscreen;
                }
                if clipboard.is_some()
                    || menu.is_some()
                    || toggle_maximized
                    || toggle_fullscreen
                    || next != *frame
                    || next_front != front
                {
                    number = number.wrapping_add(1);
                    frame = Arc::new(next);
                    front = next_front;
                }
                dirty = false;
            }
            let mut broken = Vec::new();
            for (id, client) in clients.iter_mut() {
                if let Err(why) = client.send_latest(number, &frame, &front) {
                    state.log_diagnostic(&format!(
                        "[ERROR] the session could not send client {id} its snapshot: {why}"
                    ));
                    broken.push(*id);
                }
            }
            for id in broken {
                if let Some(client) = clients.remove(&id) {
                    let _ = client.stream.shutdown(Shutdown::Both);
                }
                count_attached(&clients, &shared);
            }

            // The editor says how long to wait at most, as in the terminal.
            let wake = [state.next_redraw_in(&env, &frame), state.drag_scroll_in()]
                .into_iter()
                .flatten()
                .min();
            let wakeup = match wake {
                Some(remaining) => match inbox.recv_timeout(remaining) {
                    Ok(wakeup) => wakeup,
                    Err(RecvTimeoutError::Timeout) => {
                        state.tick(&env);
                        dirty = true;
                        continue;
                    }
                    Err(RecvTimeoutError::Disconnected) => break,
                },
                // The editor holds a sender, so this only ends with it.
                None => match inbox.recv() {
                    Ok(wakeup) => wakeup,
                    Err(_) => break,
                },
            };

            let (id, message) = match wakeup {
                Wakeup::Background => continue,
                Wakeup::Connected(id, client) => {
                    clients.insert(id, client);
                    continue;
                }
                Wakeup::Gone(id) => {
                    clients.remove(&id);
                    count_attached(&clients, &shared);
                    continue;
                }
                Wakeup::From(id, message) => (id, message),
            };
            let Some(client) = clients.get_mut(&id) else {
                continue;
            };
            match &message {
                FromClient::Ack(acked) => {
                    if client
                        .in_flight
                        .as_ref()
                        .is_some_and(|(sent, _)| sent == acked)
                    {
                        client.held = client.in_flight.take();
                    }
                    continue;
                }
                // The first attaches the client.
                FromClient::Input(Input::Resize { width, height }) => {
                    client.size = Some(((*width).max(1), (*height).max(1)));
                }
                FromClient::Capabilities(declared) => {
                    client.capabilities = *declared;
                }
                _ => {}
            }
            let wanted = client.size;
            count_attached(&clients, &shared);
            // The session takes the size of the client that wrote last.
            if let Some(wanted) = wanted
                && wanted != size
            {
                size = wanted;
                state.resize(env.clone(), size.0, size.1);
                shared.width.store(size.0, Ordering::SeqCst);
                shared.height.store(size.1, Ordering::SeqCst);
                dirty = true;
            }
            match message {
                FromClient::Input(Input::Key(event)) => {
                    state.handle_key_event(event, &env);
                    dirty = true;
                }
                FromClient::Input(Input::Paste(text)) => {
                    state.handle_paste(text, &env);
                    dirty = true;
                }
                FromClient::Input(Input::Anchor(event)) => {
                    dirty |= state.anchor_drag(event, &env);
                }
                FromClient::Input(Input::Mouse(event)) => {
                    // A snapshot only for a mouse event the editor acted on.
                    if state.handle_mouse_event(event, &env) {
                        dirty = true;
                    }
                }
                FromClient::Input(Input::Focus(focused)) => {
                    state.focus_changed(focused, &env);
                    dirty = true;
                }
                FromClient::Request(asked, request) => {
                    let answer = match request {
                        Request::MenuBar => Some(FromServer::Menu(asked, state.menu_bar(&env))),
                        Request::ContextMenu => {
                            Some(FromServer::Menu(asked, state.context_menu(&env)))
                        }
                        Request::RunMenuItem(item) => {
                            state.run_menu_item(item, &env);
                            None
                        }
                        Request::RunNamedCommand(name) => {
                            state.run_named_command(&name, &env);
                            None
                        }
                        Request::TabBar(action) => {
                            state.tab_bar_action(action, &env);
                            None
                        }
                        Request::Quit => {
                            state.request_quit(&env);
                            None
                        }
                        Request::Status => Some(FromServer::Status(shared.status())),
                        Request::Open(path) => {
                            if let Err(why) = Local::new(state, env.clone()).open(Path::new(&path)) {
                                state.set_echo_message(&why);
                            }
                            None
                        }
                    };
                    if let (Some(answer), Some(client)) = (answer, clients.get(&id)) {
                        client.send(&answer);
                    }
                    dirty = true;
                }
                FromClient::Input(Input::Resize { .. })
                | FromClient::Capabilities(_)
                | FromClient::Hello(_)
                | FromClient::Ack(_) => {}
            }
        }

        // The session is over: its clients see their connection close, the
        // thread that accepts is woken to find nobody to hand a connection
        // to, and the socket goes as `self` does.
        for client in clients.values() {
            let _ = client.stream.shutdown(Shutdown::Both);
        }
        drop(inbox);
        let _ = UnixStream::connect(&self.path);
        Ok(())
    }
}

impl Drop for Listening {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Returns what every client of CLIENTS that is attached can draw: nothing
/// beyond a grid of cells while none is.
fn common_capabilities(clients: &HashMap<usize, Client>) -> Capabilities {
    clients
        .values()
        .filter(|client| client.size.is_some())
        .map(|client| client.capabilities)
        .reduce(Capabilities::common)
        .unwrap_or_default()
}

/// Tells SHARED how many of CLIENTS are attached.
fn count_attached(clients: &HashMap<usize, Client>, shared: &Shared) {
    let attached = clients
        .values()
        .filter(|client| client.size.is_some())
        .count();
    shared.clients.store(attached, Ordering::SeqCst);
}

/// Returns what a front end reads besides the snapshot, as the window reads
/// it: two settings, whether the tab bar is shown, whether a prompt is open,
/// an answer of Lisp, and the font of a window.
fn front_end_state<B: BufferTrait>(
    state: &EditorState<B>,
    env: &Arc<Env<EditorState<B>>>,
) -> FrontEndState {
    let editor = Local::new(state, env.clone());
    FrontEndState {
        menu_bar_mode: editor.menu_bar_mode(),
        tab_bar: editor.tab_bar_shown(),
        mouse_mode: editor.mouse_mode(),
        prompt_open: editor.prompt_open(),
        vim_state: editor.vim_state(),
        font: editor.window_font(),
    }
}

/// Starts the thread that accepts the connections on LISTENER and gives each
/// a writer and a reader of its own, telling the loop through SINK. It ends
/// at the first connection after the loop has gone.
fn accept_clients(
    listener: UnixListener,
    sink: Sender<Wakeup>,
    shared: Arc<Shared>,
) -> std::io::Result<()> {
    let mut hello = Vec::new();
    FromServer::Hello(ScreenHello {
        protocol: SCREEN_PROTOCOL,
        version: VERSION.into(),
    })
    .write_to(&mut hello)
    .map_err(std::io::Error::other)?;
    std::thread::Builder::new()
        .name("session clients".into())
        .spawn(move || {
            for (id, stream) in listener.incoming().enumerate() {
                let stream = match stream {
                    Ok(stream) => stream,
                    Err(e) if e.kind() == ErrorKind::ConnectionAborted => continue,
                    Err(_) => break,
                };
                let (Ok(writer), Ok(reader)) = (stream.try_clone(), stream.try_clone()) else {
                    continue;
                };
                let (out, outbox) = mpsc::channel();
                let hello = hello.clone();
                let _ = std::thread::Builder::new()
                    .name(format!("session client {id} writer"))
                    .spawn(move || write_client(writer, outbox, hello));
                // Before the reader starts, so that the loop knows the
                // connection before anything it sends.
                if sink
                    .send(Wakeup::Connected(id, Client::new(stream, out.clone())))
                    .is_err()
                {
                    break;
                }
                let sink = sink.clone();
                let shared = shared.clone();
                let _ = std::thread::Builder::new()
                    .name(format!("session client {id} reader"))
                    .spawn(move || read_client(reader, id, sink, out, shared));
            }
        })
        .map(drop)
}

/// Writes HELLO to STREAM, then what comes in OUTBOX, until either ends; a
/// write that fails ends the connection, which its reader then reports.
fn write_client(mut stream: UnixStream, outbox: Receiver<Vec<u8>>, hello: Vec<u8>) {
    let mut written = stream.write_all(&hello).is_ok();
    while written {
        match outbox.recv() {
            Ok(bytes) => written = stream.write_all(&bytes).is_ok(),
            Err(_) => return,
        }
    }
    let _ = stream.shutdown(Shutdown::Both);
}

/// Reads what the connection ID sends on STREAM and hands it to the loop
/// through SINK, after a hello of this protocol: a client of another is not
/// understood, and is closed. `--sessions` is answered here, through OUT,
/// while the editor may be running a command; and a C-g stops the command
/// that runs, if one does, and is spent on it.
fn read_client(
    mut stream: UnixStream,
    id: usize,
    sink: Sender<Wakeup>,
    out: Sender<Vec<u8>>,
    shared: Arc<Shared>,
) {
    let speaks = matches!(
        FromClient::read_from(&mut stream),
        Ok(Some(FromClient::Hello(hello))) if hello.protocol == SCREEN_PROTOCOL
    );
    while speaks {
        match FromClient::read_from(&mut stream) {
            Ok(Some(FromClient::Request(_, Request::Status))) => {
                let mut bytes = Vec::new();
                if FromServer::Status(shared.status())
                    .write_to(&mut bytes)
                    .is_ok()
                {
                    let _ = out.send(bytes);
                }
            }
            Ok(Some(FromClient::Input(Input::Key(key)))) if key.is_quit() && shared.quit.quit() => {}
            Ok(Some(message)) => {
                if sink.send(Wakeup::From(id, message)).is_err() {
                    break;
                }
            }
            Ok(None) | Err(_) => break,
        }
    }
    let _ = stream.shutdown(Shutdown::Both);
    let _ = sink.send(Wakeup::Gone(id));
}

/// A session `--sessions` found, and what it said.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub name: String,
    pub answer: Answer,
}

/// What a session said to `--sessions`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    Status(SessionStatus),
    /// A session of another screen protocol, by its version of rsedit.
    OtherProtocol(String),
    /// Nothing in time: it is busy, or stuck. Its socket stays.
    Silent,
}

impl Found {
    /// Returns its line of `--sessions`.
    pub fn line(&self) -> String {
        let said = match &self.answer {
            Answer::Status(status) => format!(
                "{} {:<8} {}x{}",
                status.clients,
                if status.clients == 1 {
                    "client"
                } else {
                    "clients"
                },
                status.width,
                status.height
            ),
            Answer::OtherProtocol(version) => {
                format!("rsedit {version}, which this one cannot attach to")
            }
            Answer::Silent => "not answering".into(),
        };
        format!("{:<20} {said}", self.name)
    }
}

/// Lists `--sessions`: each session alive in the runtime directory, and
/// nothing when there is none.
pub fn sessions_main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = match app_dir(DirOptions {
        dir: AppDir::Runtime,
        create: false,
    }) {
        Ok(dir) => dir,
        Err(DirError::NotFound(_)) => return Ok(()),
        Err(why) => return Err(format!("rsedit cannot list its sessions: {why}").into()),
    };
    for found in list_sessions(&dir) {
        println!("{}", found.line());
    }
    Ok(())
}

/// Returns the sessions in DIR, by name, each asked how it is; the socket of
/// one that nobody listens on any more is taken away.
pub fn list_sessions(dir: &Path) -> Vec<Found> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_socket()))
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect();
    names.sort();
    let mut found = Vec::new();
    for name in names {
        let path = dir.join(&name);
        let stream = match UnixStream::connect(&path) {
            Ok(stream) => stream,
            Err(e) if matches!(e.kind(), ErrorKind::ConnectionRefused | ErrorKind::NotFound) => {
                let _ = std::fs::remove_file(&path);
                continue;
            }
            Err(_) => {
                found.push(Found {
                    name,
                    answer: Answer::Silent,
                });
                continue;
            }
        };
        let answer = ask_status(stream);
        found.push(Found { name, answer });
    }
    found
}

/// Asks the session at the other end of STREAM how it is, without attaching.
fn ask_status(mut stream: UnixStream) -> Answer {
    let _ = stream.set_read_timeout(Some(STATUS_WAIT));
    let _ = stream.set_write_timeout(Some(STATUS_WAIT));
    let hello = FromClient::Hello(ScreenHello {
        protocol: SCREEN_PROTOCOL,
        version: VERSION.into(),
    });
    let asked = hello
        .write_to(&mut stream)
        .and_then(|()| FromClient::Request(1, Request::Status).write_to(&mut stream));
    if asked.is_err() {
        return Answer::Silent;
    }
    let mut other = None;
    loop {
        match FromServer::read_from(&mut stream, None) {
            Ok(Some(FromServer::Hello(hello))) if hello.protocol != SCREEN_PROTOCOL => {
                other = Some(hello.version);
            }
            Ok(Some(FromServer::Status(status))) => return Answer::Status(status),
            Ok(Some(_)) => {}
            Ok(None) | Err(_) => {
                return other.map_or(Answer::Silent, Answer::OtherProtocol);
            }
        }
    }
}
