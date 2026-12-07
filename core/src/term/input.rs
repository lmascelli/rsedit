//! The bytes a program reads for a key, a paste, the mouse, the focus and the
//! clipboard it asked for, as xterm sends them, by the modes the program
//! asked for. The keys and the
//! mouse events are this module's own: the editor's become these where it
//! runs a terminal.
//!
//! Design: `doc/architettura-editor.typ, <term-input>`.
use crate::term::terminal::{Modes, MouseMode};

/// A key, as a terminal tells one from another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Key {
    /// A character, as the keyboard gives it: Shift has already made `a`
    /// into `A`.
    Char(char),
    Enter,
    Tab,
    Backspace,
    Escape,
    Up,
    Down,
    Right,
    Left,
    Home,
    End,
    Insert,
    Delete,
    PageUp,
    PageDown,
    /// F1 to F63: past F12, as xterm's terminfo, Shift, Ctrl, Ctrl and
    /// Shift, Alt, Alt and Shift with F1 to F12.
    F(u8),
    /// A key of the keypad: a digit, `.`, `+`, `-`, `*`, `/`, `=` or `,`.
    Keypad(char),
    KeypadEnter,
}

/// The modifiers held down with a key or with the mouse.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Modifiers {
    pub(crate) shift: bool,
    pub(crate) alt: bool,
    pub(crate) ctrl: bool,
}

impl Modifiers {
    /// The parameter of xterm for them: 1, and 1 for Shift, 2 for Alt, 4 for
    /// Ctrl.
    fn param(self) -> u8 {
        1 + u8::from(self.shift) + 2 * u8::from(self.alt) + 4 * u8::from(self.ctrl)
    }

    fn any(self) -> bool {
        self.shift || self.alt || self.ctrl
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Button {
    Left,
    Middle,
    Right,
}

/// What the mouse did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MouseAction {
    Press(Button),
    Release(Button),
    /// A move with the button down.
    Drag(Button),
    /// A move with no button down.
    Move,
    ScrollUp,
    ScrollDown,
}

/// A mouse event on the cell at ROW and COL of the terminal, from 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Mouse {
    pub(crate) action: MouseAction,
    pub(crate) col: usize,
    pub(crate) row: usize,
    pub(crate) modifiers: Modifiers,
}

/// Returns the bytes of KEY with MODIFIERS: those of a character or a
/// control, after an ESC for Alt; `CSI` or `ESC O` and a letter, or `CSI`, a
/// number and `~`, with the parameter of the modifiers. Nothing for a key
/// xterm does not know.
pub(crate) fn key(key: Key, modifiers: Modifiers, modes: &Modes) -> Vec<u8> {
    let enter: &[u8] = if modes.newline { b"\r\n" } else { b"\r" };
    let (with_alt, mut bytes) = match key {
        Key::Char(c) => match control(c).filter(|_| modifiers.ctrl) {
            Some(byte) => (true, vec![byte]),
            None => (true, c.to_string().into_bytes()),
        },
        Key::Enter => (true, enter.to_vec()),
        Key::Tab if modifiers.shift => return b"\x1b[Z".to_vec(),
        Key::Tab => (true, b"\t".to_vec()),
        Key::Backspace if modifiers.ctrl => (true, b"\x08".to_vec()),
        Key::Backspace => (true, b"\x7f".to_vec()),
        Key::Escape => (true, b"\x1b".to_vec()),
        Key::Up => return letter(b'A', modifiers, modes.cursor_keys),
        Key::Down => return letter(b'B', modifiers, modes.cursor_keys),
        Key::Right => return letter(b'C', modifiers, modes.cursor_keys),
        Key::Left => return letter(b'D', modifiers, modes.cursor_keys),
        Key::Home => return letter(b'H', modifiers, modes.cursor_keys),
        Key::End => return letter(b'F', modifiers, modes.cursor_keys),
        Key::Insert => return tilde(2, modifiers),
        Key::Delete => return tilde(3, modifiers),
        Key::PageUp => return tilde(5, modifiers),
        Key::PageDown => return tilde(6, modifiers),
        Key::F(n @ 1..=63) => return function(n, modifiers),
        Key::F(_) => return Vec::new(),
        Key::Keypad(c) if modes.keypad && !modifiers.any() => {
            let Some(letter) = keypad_letter(c) else {
                return Vec::new();
            };
            return vec![0x1b, b'O', letter];
        }
        Key::Keypad(c) => (true, c.to_string().into_bytes()),
        Key::KeypadEnter if modes.keypad && !modifiers.any() => return b"\x1bOM".to_vec(),
        Key::KeypadEnter => (true, enter.to_vec()),
    };
    if with_alt && modifiers.alt {
        bytes.insert(0, 0x1b);
    }
    bytes
}

/// Returns the control Ctrl makes of C, as xterm: `@` to `_` and the
/// letters, the space, `2` to `8`, `/` and `?`.
fn control(c: char) -> Option<u8> {
    match c {
        ' ' | '2' => Some(0),
        '@'..='_' | 'a'..='z' => Some(c as u8 & 0x1F),
        '3'..='7' => Some(c as u8 - b'3' + 0x1B),
        '8' | '?' => Some(0x7F),
        '/' => Some(0x1F),
        _ => None,
    }
}

/// Returns an arrow, Home or End: `ESC O` and FINAL with DECCKM, `CSI` and
/// FINAL without; `CSI 1 ;` and the modifiers with any.
fn letter(final_byte: u8, modifiers: Modifiers, cursor_keys: bool) -> Vec<u8> {
    if modifiers.any() {
        format!("\x1b[1;{}{}", modifiers.param(), final_byte as char).into_bytes()
    } else if cursor_keys {
        vec![0x1b, b'O', final_byte]
    } else {
        vec![0x1b, b'[', final_byte]
    }
}

/// Returns `CSI` NUMBER `~`, with `;` and the modifiers if any.
fn tilde(number: u8, modifiers: Modifiers) -> Vec<u8> {
    if modifiers.any() {
        format!("\x1b[{number};{}~", modifiers.param()).into_bytes()
    } else {
        format!("\x1b[{number}~").into_bytes()
    }
}

/// Returns function key N: F1 to F4 as `ESC O P` to `ESC O S`, the others
/// with `~`; past F12, F1 to F12 with the modifiers terminfo gives them.
fn function(n: u8, modifiers: Modifiers) -> Vec<u8> {
    let (shift, alt, ctrl) = match (n - 1) / 12 {
        0 => (false, false, false),
        1 => (true, false, false),
        2 => (false, false, true),
        3 => (true, false, true),
        4 => (false, true, false),
        _ => (true, true, false),
    };
    let modifiers = Modifiers {
        shift: modifiers.shift || shift,
        alt: modifiers.alt || alt,
        ctrl: modifiers.ctrl || ctrl,
    };
    match (n - 1) % 12 + 1 {
        n @ 1..=4 if modifiers.any() => {
            format!("\x1b[1;{}{}", modifiers.param(), (b'O' + n) as char).into_bytes()
        }
        n @ 1..=4 => vec![0x1b, b'O', b'O' + n],
        n => tilde(
            [15, 17, 18, 19, 20, 21, 23, 24][usize::from(n) - 5],
            modifiers,
        ),
    }
}

/// Returns the letter after `ESC O` of keypad key C, with DECKPAM.
fn keypad_letter(c: char) -> Option<u8> {
    match c {
        '0'..='9' => Some(c as u8 - b'0' + b'p'),
        '.' => Some(b'n'),
        '+' => Some(b'k'),
        '-' => Some(b'm'),
        '*' => Some(b'j'),
        '/' => Some(b'o'),
        '=' => Some(b'X'),
        ',' => Some(b'l'),
        _ => None,
    }
}

/// Returns the bytes of a paste of TEXT, its ends of line as CR: with 2004,
/// between `CSI 200 ~` and `CSI 201 ~`, and without ESC, so that the text
/// cannot end the paste itself.
pub(crate) fn paste(text: &str, modes: &Modes) -> Vec<u8> {
    let text = text.replace("\r\n", "\r").replace('\n', "\r");
    if !modes.bracketed_paste {
        return text.into_bytes();
    }
    let mut bytes = b"\x1b[200~".to_vec();
    bytes.extend(text.bytes().filter(|&b| b != 0x1B));
    bytes.extend_from_slice(b"\x1b[201~");
    bytes
}

/// Returns the answer to OSC 52's question of what the selections TARGETS
/// hold: TEXT, in base64, closed by ST. Of TARGETS only letters and digits
/// are kept, so that it cannot end the sequence.
pub(crate) fn clipboard(targets: &str, text: &str) -> Vec<u8> {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let targets: String = targets
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect();
    let mut bytes = format!("\x1b]52;{targets};").into_bytes();
    for chunk in text.as_bytes().chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, &b)| n | (u32::from(b) << (16 - 8 * i)));
        for i in 0..4 {
            bytes.push(if i <= chunk.len() {
                DIGITS[((n >> (18 - 6 * i)) & 0x3F) as usize]
            } else {
                b'='
            });
        }
    }
    bytes.extend_from_slice(b"\x1b\\");
    bytes
}

/// Returns the bytes of MOUSE, if the mode the program asked for reports
/// it: in the form of SGR with 1006, in that of X10 without, which cannot
/// say a cell past the 223rd and then says nothing.
pub(crate) fn mouse(mouse: Mouse, modes: &Modes) -> Vec<u8> {
    let reported = match (modes.mouse, mouse.action) {
        (MouseMode::Off, _) => false,
        (_, MouseAction::Drag(_)) => modes.mouse != MouseMode::Click,
        (_, MouseAction::Move) => modes.mouse == MouseMode::Motion,
        _ => true,
    };
    if !reported {
        return Vec::new();
    }
    let index = |button| match button {
        Button::Left => 0,
        Button::Middle => 1,
        Button::Right => 2,
    };
    let (code, release) = match mouse.action {
        MouseAction::Press(button) => (index(button), false),
        MouseAction::Release(button) if modes.mouse_sgr => (index(button), true),
        MouseAction::Release(_) => (3, true),
        MouseAction::Drag(button) => (index(button) + 32, false),
        MouseAction::Move => (3 + 32, false),
        MouseAction::ScrollUp => (64, false),
        MouseAction::ScrollDown => (65, false),
    };
    let Modifiers { shift, alt, ctrl } = mouse.modifiers;
    let code = code + 4 * u8::from(shift) + 8 * u8::from(alt) + 16 * u8::from(ctrl);
    let (col, row) = (mouse.col + 1, mouse.row + 1);
    if modes.mouse_sgr {
        let end = if release { 'm' } else { 'M' };
        return format!("\x1b[<{code};{col};{row}{end}").into_bytes();
    }
    match (u8::try_from(col + 32), u8::try_from(row + 32)) {
        (Ok(col), Ok(row)) => vec![0x1b, b'[', b'M', code + 32, col, row],
        _ => Vec::new(),
    }
}

/// Returns `CSI I` when the terminal gains the focus, `CSI O` when it loses
/// it, with 1004.
pub(crate) fn focus(gained: bool, modes: &Modes) -> Vec<u8> {
    match (modes.focus, gained) {
        (false, _) => Vec::new(),
        (true, true) => b"\x1b[I".to_vec(),
        (true, false) => b"\x1b[O".to_vec(),
    }
}
