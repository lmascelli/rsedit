//! The frames of a session, typed: what a client sends its server and what
//! the server sends back, with the menus asked for, what a front end reads
//! besides the snapshot, and how the session is.
//!
//! Design: `doc/architettura-editor.typ, <remoto-schermo>`.
use super::events::Input;
use super::snapshot::{read_menu, read_snapshot, write_menu, write_snapshot};
use super::{Message, ScreenHello};
use crate::ui::{
    Capabilities, FrameSnapshot, MAX_FONT_SIZE, MAX_LINE_SPACING, MIN_FONT_SIZE, Menu, MenuItemId,
    TabBarAction, TabId, WindowFont,
};
use crate::wire::{Frame, Reader, WireError, Writer, read_frame, write_frame};
use std::io::{Read, Write};

/// What a client asks of its session besides its input: the menus, which
/// only the server can resolve, the commands they, the tab bar and the window
/// run, a file dropped on the window, the quit, and how the session is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    /// The menu bar, resolved now: answered with a menu.
    MenuBar,
    /// The current buffer's context menu, resolved now: answered with a menu.
    ContextMenu,
    /// Runs the entry of a menu answered before.
    RunMenuItem(MenuItemId),
    /// Runs the command of the name as a key bound to it does.
    RunNamedCommand(String),
    /// Quits as `C-x C-c` does, closing a question and a prompt first.
    Quit,
    /// How the session is: answered with a [`SessionStatus`], and asked by
    /// a connection that does not attach.
    Status,
    /// Visits the file of the path, as a file dropped on the window does;
    /// refused while a prompt is open.
    Open(String),
    /// Does what the client's tab bar was asked: selects, closes or makes a
    /// tab.
    TabBar(TabBarAction),
}

/// What a front end reads besides the snapshot: settings and the state of
/// the current buffer, which the server reads in Lisp and sends with the
/// snapshot when it changes. The menu bar's row is the client's to give: the
/// size it sends is the frame's.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FrontEndState {
    /// `menu-bar-mode`: a row for the bar above the frame.
    pub menu_bar_mode: bool,
    /// The tab bar is shown: a row for it above the frame, under the menu
    /// bar's.
    pub tab_bar: bool,
    /// `mouse-mode`: the mouse is the editor's.
    pub mouse_mode: bool,
    /// A prompt is open, or a question with buttons, which a menu or a
    /// command would be refused by.
    pub prompt_open: bool,
    /// The current buffer's Vim state, empty when it has none.
    pub vim_state: String,
    /// The font the session's settings ask a window to draw in.
    pub font: WindowFont,
}

/// How a session is: the clients attached to it, and its size.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SessionStatus {
    pub clients: usize,
    pub width: usize,
    pub height: usize,
}

/// A frame from a client to its server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FromClient {
    /// First: the protocol the client speaks.
    Hello(ScreenHello),
    /// The snapshot of the number is drawn, and the next may come.
    Ack(u32),
    /// What the user did. The first [`Input::Resize`] attaches the client.
    Input(Input),
    /// A request, by a number its answer comes back with.
    Request(u32, Request),
    /// What the front end can draw: sent once, before the first
    /// [`Input::Resize`].
    Capabilities(Capabilities),
}

/// A frame from a server to its clients.
#[derive(Clone, Debug, PartialEq)]
pub enum FromServer {
    /// First: the protocol the session speaks, and its version of rsedit.
    Hello(ScreenHello),
    /// A snapshot, by its number.
    Snapshot(u32, FrameSnapshot),
    /// What the front end reads besides the snapshot: before the snapshot it
    /// changed with.
    State(FrontEndState),
    /// The menu a request asked for, by the request's number.
    Menu(u32, Menu),
    /// The answer to [`Request::Status`].
    Status(SessionStatus),
}

impl FromClient {
    /// Writes it to OUT, as one frame.
    pub fn write_to(&self, out: &mut impl Write) -> Result<(), WireError> {
        let mut w = Writer::new();
        let (kind, number) = match self {
            FromClient::Hello(hello) => {
                hello.write(&mut w);
                (Message::Hello, 0)
            }
            FromClient::Ack(number) => (Message::Ack, *number),
            FromClient::Input(input) => {
                input.write(&mut w);
                (Message::Input, 0)
            }
            FromClient::Request(number, request) => {
                write_request(&mut w, request);
                (Message::Request, *number)
            }
            FromClient::Capabilities(capabilities) => {
                write_capabilities(&mut w, capabilities);
                (Message::Capabilities, 0)
            }
        };
        send(out, kind, number, w)
    }

    /// Reads the next frame from INPUT: `None` when the stream ends between
    /// two. A frame only a server sends is an error.
    pub fn read_from(input: &mut impl Read) -> Result<Option<FromClient>, WireError> {
        let Some(frame) = read_frame::<Message>(input)? else {
            return Ok(None);
        };
        let mut r = Reader::new(&frame.body);
        let message = match frame.kind {
            Message::Hello => FromClient::Hello(ScreenHello::read(&mut r)?),
            Message::Ack => FromClient::Ack(frame.number),
            Message::Input => FromClient::Input(Input::read(&mut r)?),
            Message::Request => FromClient::Request(frame.number, read_request(&mut r)?),
            Message::Capabilities => FromClient::Capabilities(read_capabilities(&mut r)?),
            _ => return Err(WireError::Invalid("a server's frame from a client")),
        };
        r.finish()?;
        Ok(Some(message))
    }
}

impl FromServer {
    /// Writes it to OUT, as one frame: a snapshot whole. The server writes
    /// its snapshots with [`write_snapshot_to`].
    pub fn write_to(&self, out: &mut impl Write) -> Result<(), WireError> {
        let mut w = Writer::new();
        let (kind, number) = match self {
            FromServer::Hello(hello) => {
                hello.write(&mut w);
                (Message::Hello, 0)
            }
            FromServer::Snapshot(number, frame) => {
                write_snapshot(&mut w, frame, None);
                (Message::Snapshot, *number)
            }
            FromServer::State(state) => {
                write_front_end_state(&mut w, state);
                (Message::State, 0)
            }
            FromServer::Menu(number, menu) => {
                write_menu(&mut w, menu);
                (Message::Menu, *number)
            }
            FromServer::Status(status) => {
                w.count(status.clients)
                    .count(status.width)
                    .count(status.height);
                (Message::Status, 0)
            }
        };
        send(out, kind, number, w)
    }

    /// Reads the next frame from INPUT: `None` when the stream ends between
    /// two. A snapshot that is a difference is applied to HELD, the last
    /// snapshot read, by its number. A frame only a client sends is an error.
    pub fn read_from(
        input: &mut impl Read,
        held: Option<(u32, &FrameSnapshot)>,
    ) -> Result<Option<FromServer>, WireError> {
        let Some(frame) = read_frame::<Message>(input)? else {
            return Ok(None);
        };
        let mut r = Reader::new(&frame.body);
        let message = match frame.kind {
            Message::Hello => FromServer::Hello(ScreenHello::read(&mut r)?),
            Message::Snapshot => FromServer::Snapshot(frame.number, read_snapshot(&mut r, held)?),
            Message::State => FromServer::State(read_front_end_state(&mut r)?),
            Message::Menu => FromServer::Menu(frame.number, read_menu(&mut r, 0)?),
            Message::Status => FromServer::Status(SessionStatus {
                clients: r.u32()? as usize,
                width: r.u32()? as usize,
                height: r.u32()? as usize,
            }),
            _ => return Err(WireError::Invalid("a client's frame from a server")),
        };
        r.finish()?;
        Ok(Some(message))
    }
}

/// Writes NEW to OUT as the snapshot NUMBER: whole when BASE is `None`, else
/// as its difference from BASE, the snapshot the client holds.
pub fn write_snapshot_to(
    out: &mut impl Write,
    number: u32,
    new: &FrameSnapshot,
    base: Option<(u32, &FrameSnapshot)>,
) -> Result<(), WireError> {
    let mut w = Writer::new();
    write_snapshot(&mut w, new, base);
    send(out, Message::Snapshot, number, w)
}

/// Writes the fields W holds to OUT as a frame of KIND, numbered NUMBER.
fn send(out: &mut impl Write, kind: Message, number: u32, w: Writer) -> Result<(), WireError> {
    write_frame(
        out,
        &Frame {
            kind,
            number,
            body: w.into_bytes(),
        },
    )
}

fn write_request(w: &mut Writer, request: &Request) {
    match request {
        Request::MenuBar => {
            w.u8(0);
        }
        Request::ContextMenu => {
            w.u8(1);
        }
        Request::RunMenuItem(id) => {
            w.u8(2).u64(id.generation).count(id.index);
        }
        Request::RunNamedCommand(name) => {
            w.u8(3).text(name);
        }
        Request::Quit => {
            w.u8(4);
        }
        Request::Status => {
            w.u8(5);
        }
        Request::Open(path) => {
            w.u8(6).text(path);
        }
        Request::TabBar(TabBarAction::Select(tab)) => {
            w.u8(7).count(tab.0);
        }
        Request::TabBar(TabBarAction::Close(tab)) => {
            w.u8(8).count(tab.0);
        }
        Request::TabBar(TabBarAction::New) => {
            w.u8(9);
        }
    }
}

fn read_request(r: &mut Reader) -> Result<Request, WireError> {
    Ok(match r.u8()? {
        0 => Request::MenuBar,
        1 => Request::ContextMenu,
        2 => Request::RunMenuItem(MenuItemId {
            generation: r.u64()?,
            index: r.u32()? as usize,
        }),
        3 => Request::RunNamedCommand(r.text()?),
        4 => Request::Quit,
        5 => Request::Status,
        6 => Request::Open(r.text()?),
        7 => Request::TabBar(TabBarAction::Select(TabId(r.u32()? as usize))),
        8 => Request::TabBar(TabBarAction::Close(TabId(r.u32()? as usize))),
        9 => Request::TabBar(TabBarAction::New),
        _ => return Err(WireError::Invalid("a request of no known kind")),
    })
}

fn write_front_end_state(w: &mut Writer, state: &FrontEndState) {
    w.bool(state.menu_bar_mode)
        .bool(state.tab_bar)
        .bool(state.mouse_mode)
        .bool(state.prompt_open)
        .text(&state.vim_state);
    write_font(w, &state.font);
}

/// Writes CAPABILITIES as a count of entries, each the code of a capability
/// and its value as bytes, so that a reader that does not know a code skips
/// it: a capability added later costs no change of the protocol, and a
/// server that does not know it composes as if it were off.
fn write_capabilities(w: &mut Writer, capabilities: &Capabilities) {
    // Every field named, so that a capability added is a capability written.
    let Capabilities {
        scaled_text,
        maximize,
        fullscreen,
    } = capabilities;
    w.count(3);
    w.u16(SCALED_TEXT).bytes(&[u8::from(*scaled_text)]);
    w.u16(MAXIMIZE).bytes(&[u8::from(*maximize)]);
    w.u16(FULLSCREEN).bytes(&[u8::from(*fullscreen)]);
}

/// The code of [`Capabilities::scaled_text`] on the wire, its value one byte,
/// 1 for on. A code is never given to another capability.
const SCALED_TEXT: u16 = 1;

/// The code of [`Capabilities::maximize`], written as [`SCALED_TEXT`] is.
const MAXIMIZE: u16 = 2;

/// The code of [`Capabilities::fullscreen`], written as [`SCALED_TEXT`] is.
const FULLSCREEN: u16 = 3;

/// Reads what [`write_capabilities`] wrote: an entry whose code is not known
/// is skipped, and the capability it stands for stays off.
fn read_capabilities(r: &mut Reader) -> Result<Capabilities, WireError> {
    let mut capabilities = Capabilities::default();
    for _ in 0..r.count()? {
        let code = r.u16()?;
        let value = r.bytes()?;
        match code {
            SCALED_TEXT => capabilities.scaled_text = value == [1],
            MAXIMIZE => capabilities.maximize = value == [1],
            FULLSCREEN => capabilities.fullscreen = value == [1],
            _ => {}
        }
    }
    Ok(capabilities)
}

fn read_front_end_state(r: &mut Reader) -> Result<FrontEndState, WireError> {
    Ok(FrontEndState {
        menu_bar_mode: r.bool()?,
        tab_bar: r.bool()?,
        mouse_mode: r.bool()?,
        prompt_open: r.bool()?,
        vim_state: r.text()?,
        font: read_font(r)?,
    })
}

fn write_font(w: &mut Writer, font: &WindowFont) {
    // Every field named, so that a field new in `WindowFont` does not compile
    // here until it is written.
    let WindowFont {
        families,
        size,
        line_spacing,
    } = font;
    w.count(families.len());
    for family in families {
        w.text(family);
    }
    // Their bits, which give back the very numbers.
    w.u32(size.to_bits()).u32(line_spacing.to_bits());
}

/// Reads what [`write_font`] wrote. A size or a spacing outside its limits,
/// which the window would divide by or be lost under, is malformed.
fn read_font(r: &mut Reader) -> Result<WindowFont, WireError> {
    let count = r.count()?;
    let mut families = Vec::with_capacity(count);
    for _ in 0..count {
        families.push(r.text()?);
    }
    let size = f32::from_bits(r.u32()?);
    let line_spacing = f32::from_bits(r.u32()?);
    if !(MIN_FONT_SIZE..=MAX_FONT_SIZE).contains(&size)
        || !(0.0..=MAX_LINE_SPACING).contains(&line_spacing)
    {
        return Err(WireError::Invalid("a font of no usable size"));
    }
    Ok(WindowFont {
        families,
        size,
        line_spacing,
    })
}
