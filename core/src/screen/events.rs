//! What a front end sends its editor across the wire: a key, a paste, the
//! mouse, its size, the focus.
//!
//! Design: `doc/architettura-editor.typ, <remoto-protocollo>`.
use crate::input::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseKind};
use crate::wire::{Reader, WireError, Writer};

/// One thing the user did, as a front end hands it on. Never dropped, unlike
/// the snapshots that go the other way.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Input {
    Key(KeyEvent),
    /// Text pasted at once, which no key binding sees.
    Paste(String),
    Mouse(MouseEvent),
    Anchor(crate::ui::AnchorDrag),
    /// The front end's size, in cells.
    Resize { width: usize, height: usize },
    /// The front end has gained the focus of the screen, or lost it.
    Focus(bool),
}

impl Input {
    pub fn write(&self, w: &mut Writer) {
        match self {
            Input::Key(key) => {
                w.u8(0);
                write_key(w, &key.code);
                write_modifiers(w, key.modifiers);
            }
            Input::Paste(text) => {
                w.u8(1).text(text);
            }
            Input::Anchor(event) => {
                w.u8(5).count(event.window.0).u8(event.phase as u8)
                    .i32(event.column as i32).i32(event.row as i32);
            }
            Input::Mouse(mouse) => {
                w.u8(2);
                write_mouse_kind(w, mouse.kind);
                w.u16(mouse.column).u16(mouse.row);
                write_modifiers(w, mouse.modifiers);
            }
            Input::Resize { width, height } => {
                w.u8(3).count(*width).count(*height);
            }
            Input::Focus(focused) => {
                w.u8(4).u8(u8::from(*focused));
            }
        }
    }

    pub fn read(r: &mut Reader) -> Result<Input, WireError> {
        Ok(match r.u8()? {
            0 => Input::Key(KeyEvent {
                code: read_key(r)?,
                modifiers: read_modifiers(r)?,
            }),
            1 => Input::Paste(r.text()?),
            2 => Input::Mouse(MouseEvent {
                kind: read_mouse_kind(r)?,
                column: r.u16()?,
                row: r.u16()?,
                modifiers: read_modifiers(r)?,
            }),
            3 => Input::Resize {
                width: r.u32()? as usize,
                height: r.u32()? as usize,
            },
            5 => Input::Anchor(crate::ui::AnchorDrag {
                window: crate::ui::WindowId(r.u32()? as usize),
                phase: match r.u8()? {
                    0 => crate::ui::AnchorPhase::Start,
                    1 => crate::ui::AnchorPhase::Move,
                    2 => crate::ui::AnchorPhase::End,
                    _ => return Err(WireError::Invalid("unknown anchor phase")),
                },
                column: r.i32()? as isize,
                row: r.i32()? as isize,
            }),
            4 => Input::Focus(r.u8()? != 0),
            _ => return Err(WireError::Invalid("an input of no known kind")),
        })
    }
}

/// The keys without a payload, each at its index; `Char` and `F` come after.
const NAMED_KEYS: [KeyCode; 15] = [
    KeyCode::None,
    KeyCode::Backspace,
    KeyCode::Enter,
    KeyCode::Esc,
    KeyCode::Tab,
    KeyCode::Left,
    KeyCode::Right,
    KeyCode::Up,
    KeyCode::Down,
    KeyCode::Delete,
    KeyCode::Insert,
    KeyCode::Home,
    KeyCode::End,
    KeyCode::PageUp,
    KeyCode::PageDown,
];
const CHAR: u8 = 15;
const FUNCTION: u8 = 16;

fn write_key(w: &mut Writer, code: &KeyCode) {
    match code {
        KeyCode::Char(c) => {
            w.u8(CHAR).u32(u32::from(*c));
        }
        KeyCode::F(n) => {
            w.u8(FUNCTION).u8(*n);
        }
        named => {
            let index = NAMED_KEYS.iter().position(|key| key == named).unwrap_or(0);
            w.u8(index as u8);
        }
    }
}

fn read_key(r: &mut Reader) -> Result<KeyCode, WireError> {
    Ok(match r.u8()? {
        CHAR => KeyCode::Char(
            char::from_u32(r.u32()?).ok_or(WireError::Invalid("a key that is no character"))?,
        ),
        FUNCTION => KeyCode::F(r.u8()?),
        code => NAMED_KEYS
            .get(usize::from(code))
            .cloned()
            .ok_or(WireError::Invalid("a key of no known kind"))?,
    })
}

const CTRL: u8 = 1;
const ALT: u8 = 2;
const SHIFT: u8 = 4;

fn write_modifiers(w: &mut Writer, modifiers: KeyModifiers) {
    let mut bits = 0;
    for (on, bit) in [
        (modifiers.ctrl, CTRL),
        (modifiers.alt, ALT),
        (modifiers.shift, SHIFT),
    ] {
        if on {
            bits |= bit;
        }
    }
    w.u8(bits);
}

fn read_modifiers(r: &mut Reader) -> Result<KeyModifiers, WireError> {
    let bits = r.u8()?;
    if bits & !(CTRL | ALT | SHIFT) != 0 {
        return Err(WireError::Invalid("a modifier of no known kind"));
    }
    Ok(KeyModifiers {
        ctrl: bits & CTRL != 0,
        alt: bits & ALT != 0,
        shift: bits & SHIFT != 0,
    })
}

const BUTTONS: [MouseButton; 3] = [MouseButton::Left, MouseButton::Middle, MouseButton::Right];

fn write_mouse_kind(w: &mut Writer, kind: MouseKind) {
    let button = |button: MouseButton| BUTTONS.iter().position(|b| *b == button).unwrap_or(0) as u8;
    match kind {
        MouseKind::Down(b) => w.u8(0).u8(button(b)),
        MouseKind::Up(b) => w.u8(1).u8(button(b)),
        MouseKind::Drag(b) => w.u8(2).u8(button(b)),
        MouseKind::ScrollUp => w.u8(3),
        MouseKind::ScrollDown => w.u8(4),
    };
}

fn read_mouse_kind(r: &mut Reader) -> Result<MouseKind, WireError> {
    let button = |r: &mut Reader| -> Result<MouseButton, WireError> {
        BUTTONS
            .get(usize::from(r.u8()?))
            .copied()
            .ok_or(WireError::Invalid("a mouse button of no known kind"))
    };
    Ok(match r.u8()? {
        0 => MouseKind::Down(button(r)?),
        1 => MouseKind::Up(button(r)?),
        2 => MouseKind::Drag(button(r)?),
        3 => MouseKind::ScrollUp,
        4 => MouseKind::ScrollDown,
        _ => return Err(WireError::Invalid("a mouse event of no known kind")),
    })
}
