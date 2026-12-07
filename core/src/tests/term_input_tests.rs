//! The bytes of the input as xterm sends them: each key with the modifiers,
//! the arrows with and without DECCKM, the keypad, the paste with and
//! without 2004, the mouse in the forms of SGR and of X10, the focus, the
//! answer of the clipboard.
//!
//! Design: `doc/architettura-editor.typ, <term-input>`.
#[cfg(test)]
mod tests {
    use crate::term::input::{self, Button, Key, Modifiers, Mouse, MouseAction};
    use crate::term::terminal::{Modes, MouseMode, Terminal};

    const NONE: Modifiers = Modifiers {
        shift: false,
        alt: false,
        ctrl: false,
    };
    const SHIFT: Modifiers = Modifiers {
        shift: true,
        ..NONE
    };
    const ALT: Modifiers = Modifiers { alt: true, ..NONE };
    const CTRL: Modifiers = Modifiers { ctrl: true, ..NONE };
    const CTRL_SHIFT: Modifiers = Modifiers {
        ctrl: true,
        shift: true,
        ..NONE
    };
    const ALL: Modifiers = Modifiers {
        shift: true,
        alt: true,
        ctrl: true,
    };

    /// Returns the modes a terminal is in after BYTES.
    fn modes(bytes: &str) -> Modes {
        let mut terminal = Terminal::new(80, 24, 0);
        terminal.advance(bytes.as_bytes());
        *terminal.modes()
    }

    fn key(key: Key, modifiers: Modifiers, modes: &Modes) -> String {
        String::from_utf8(input::key(key, modifiers, modes)).unwrap()
    }

    #[test]
    fn term_input_each_key_with_modifiers_as_xterm() {
        let modes = Modes::default();
        let cases = [
            (Key::Up, NONE, "\x1b[A"),
            (Key::Up, CTRL, "\x1b[1;5A"),
            (Key::Down, SHIFT, "\x1b[1;2B"),
            (Key::Right, ALT, "\x1b[1;3C"),
            (Key::Left, CTRL_SHIFT, "\x1b[1;6D"),
            (Key::Home, NONE, "\x1b[H"),
            (Key::End, ALL, "\x1b[1;8F"),
            (Key::Insert, NONE, "\x1b[2~"),
            (Key::Delete, NONE, "\x1b[3~"),
            (Key::Delete, CTRL, "\x1b[3;5~"),
            (Key::PageUp, NONE, "\x1b[5~"),
            (Key::PageDown, SHIFT, "\x1b[6;2~"),
            (Key::F(1), NONE, "\x1bOP"),
            (Key::F(4), NONE, "\x1bOS"),
            (Key::F(1), SHIFT, "\x1b[1;2P"),
            (Key::F(4), CTRL, "\x1b[1;5S"),
            (Key::F(5), NONE, "\x1b[15~"),
            (Key::F(6), NONE, "\x1b[17~"),
            (Key::F(10), NONE, "\x1b[21~"),
            (Key::F(11), NONE, "\x1b[23~"),
            (Key::F(12), ALT, "\x1b[24;3~"),
            (Key::F(13), NONE, "\x1b[1;2P"),
            (Key::F(29), NONE, "\x1b[15;5~"),
            (Key::F(64), NONE, ""),
            (Key::Enter, NONE, "\r"),
            (Key::Enter, ALT, "\x1b\r"),
            (Key::Tab, NONE, "\t"),
            (Key::Tab, SHIFT, "\x1b[Z"),
            (Key::Tab, ALT, "\x1b\t"),
            (Key::Backspace, NONE, "\x7f"),
            (Key::Backspace, CTRL, "\x08"),
            (Key::Backspace, ALT, "\x1b\x7f"),
            (Key::Escape, NONE, "\x1b"),
            (Key::Escape, ALT, "\x1b\x1b"),
            (Key::Char('a'), NONE, "a"),
            (Key::Char('A'), SHIFT, "A"),
            (Key::Char('\u{e8}'), NONE, "\u{e8}"),
            (Key::Char('a'), CTRL, "\x01"),
            (Key::Char('A'), CTRL_SHIFT, "\x01"),
            (Key::Char('x'), ALT, "\x1bx"),
            (Key::Char('c'), ALL, "\x1b\x03"),
            (Key::Char(' '), CTRL, "\x00"),
            (Key::Char('@'), CTRL, "\x00"),
            (Key::Char('['), CTRL, "\x1b"),
            (Key::Char('\\'), CTRL, "\x1c"),
            (Key::Char(']'), CTRL, "\x1d"),
            (Key::Char('^'), CTRL, "\x1e"),
            (Key::Char('_'), CTRL, "\x1f"),
            (Key::Char('/'), CTRL, "\x1f"),
            (Key::Char('3'), CTRL, "\x1b"),
            (Key::Char('8'), CTRL, "\x7f"),
            (Key::Char('?'), CTRL, "\x7f"),
            (Key::Char('1'), CTRL, "1"),
        ];
        for (k, modifiers, bytes) in cases {
            assert_eq!(key(k, modifiers, &modes), bytes, "{k:?} {modifiers:?}");
        }
    }

    #[test]
    fn term_input_decckm_makes_the_arrows_ss3_but_not_with_modifiers() {
        let app = modes("\x1b[?1h");
        assert_eq!(key(Key::Up, NONE, &app), "\x1bOA");
        assert_eq!(key(Key::Left, NONE, &app), "\x1bOD");
        assert_eq!(key(Key::Home, NONE, &app), "\x1bOH");
        assert_eq!(key(Key::End, NONE, &app), "\x1bOF");
        assert_eq!(key(Key::Up, CTRL, &app), "\x1b[1;5A");
        assert_eq!(key(Key::PageUp, NONE, &app), "\x1b[5~");
        let normal = modes("\x1b[?1h\x1b[?1l");
        assert_eq!(key(Key::Up, NONE, &normal), "\x1b[A");
    }

    #[test]
    fn term_input_keypad_sends_ss3_with_deckpam_and_its_characters_without() {
        let app = modes("\x1b=");
        assert_eq!(key(Key::Keypad('0'), NONE, &app), "\x1bOp");
        assert_eq!(key(Key::Keypad('9'), NONE, &app), "\x1bOy");
        assert_eq!(key(Key::Keypad('+'), NONE, &app), "\x1bOk");
        assert_eq!(key(Key::Keypad('/'), NONE, &app), "\x1bOo");
        assert_eq!(key(Key::KeypadEnter, NONE, &app), "\x1bOM");
        assert_eq!(key(Key::Keypad('5'), ALT, &app), "\x1b5");
        assert!(modes("\x1b[?66h").keypad);
        let numeric = modes("\x1b=\x1b>");
        assert_eq!(key(Key::Keypad('7'), NONE, &numeric), "7");
        assert_eq!(key(Key::Keypad('*'), NONE, &numeric), "*");
        assert_eq!(key(Key::KeypadEnter, NONE, &numeric), "\r");
    }

    #[test]
    fn term_input_return_sends_cr_lf_with_lnm() {
        let lnm = modes("\x1b[20h");
        assert_eq!(key(Key::Enter, NONE, &lnm), "\r\n");
        assert_eq!(key(Key::KeypadEnter, NONE, &lnm), "\r\n");
    }

    #[test]
    fn term_input_paste_with_and_without_2004() {
        let plain = Modes::default();
        assert_eq!(input::paste("a\nb\r\nc", &plain), b"a\rb\rc");
        assert_eq!(input::paste("x\x1b[201~y", &plain), b"x\x1b[201~y");
        let bracketed = modes("\x1b[?2004h");
        assert_eq!(input::paste("a\nb", &bracketed), b"\x1b[200~a\rb\x1b[201~");
        // An ESC in the text cannot end the paste.
        assert_eq!(
            input::paste("x\x1b[201~y", &bracketed),
            b"\x1b[200~x[201~y\x1b[201~"
        );
    }

    fn at(action: MouseAction, col: usize, row: usize, modifiers: Modifiers) -> Mouse {
        Mouse {
            action,
            col,
            row,
            modifiers,
        }
    }

    fn mouse(event: Mouse, modes: &Modes) -> String {
        String::from_utf8(input::mouse(event, modes)).unwrap()
    }

    #[test]
    fn term_input_mouse_sgr_with_drag() {
        let drag = modes("\x1b[?1002h\x1b[?1006h");
        let left = Button::Left;
        let press = at(MouseAction::Press(left), 4, 2, NONE);
        let moved = at(MouseAction::Drag(left), 5, 2, NONE);
        let release = at(MouseAction::Release(left), 5, 2, NONE);
        assert_eq!(mouse(press, &drag), "\x1b[<0;5;3M");
        assert_eq!(mouse(moved, &drag), "\x1b[<32;6;3M");
        assert_eq!(mouse(release, &drag), "\x1b[<0;6;3m");
        let right = at(MouseAction::Release(Button::Right), 300, 100, NONE);
        assert_eq!(mouse(right, &drag), "\x1b[<2;301;101m");
        let scroll = at(MouseAction::ScrollDown, 0, 0, CTRL);
        assert_eq!(mouse(scroll, &drag), "\x1b[<81;1;1M");
        let middle = at(MouseAction::Press(Button::Middle), 0, 0, ALL);
        assert_eq!(mouse(middle, &drag), "\x1b[<29;1;1M");
        assert_eq!(mouse(at(MouseAction::Move, 1, 1, NONE), &drag), "");
    }

    #[test]
    fn term_input_mouse_modes_report_what_they_ask_for() {
        let press = at(MouseAction::Press(Button::Left), 0, 0, NONE);
        let moved = at(MouseAction::Drag(Button::Left), 1, 0, NONE);
        let hover = at(MouseAction::Move, 2, 0, NONE);
        let up = at(MouseAction::ScrollUp, 0, 0, NONE);
        assert_eq!(mouse(press, &Modes::default()), "");
        let click = Modes {
            mouse: MouseMode::Click,
            mouse_sgr: true,
            ..Modes::default()
        };
        assert_eq!(mouse(press, &click), "\x1b[<0;1;1M");
        assert_eq!(mouse(up, &click), "\x1b[<64;1;1M");
        assert_eq!(mouse(moved, &click), "");
        assert_eq!(mouse(hover, &click), "");
        let motion = modes("\x1b[?1003h\x1b[?1006h");
        assert_eq!(mouse(moved, &motion), "\x1b[<32;2;1M");
        assert_eq!(mouse(hover, &motion), "\x1b[<35;3;1M");
    }

    #[test]
    fn term_input_mouse_x10_form_and_its_last_cell() {
        let x10 = modes("\x1b[?1000h");
        let press = at(MouseAction::Press(Button::Left), 0, 0, SHIFT);
        assert_eq!(input::mouse(press, &x10), b"\x1b[M$!!");
        let release = at(MouseAction::Release(Button::Right), 9, 4, NONE);
        assert_eq!(input::mouse(release, &x10), b"\x1b[M#*%");
        let last = at(MouseAction::Press(Button::Left), 222, 0, NONE);
        assert_eq!(input::mouse(last, &x10), [0x1b, b'[', b'M', 32, 255, 33]);
        let past = at(MouseAction::Press(Button::Left), 223, 0, NONE);
        assert!(input::mouse(past, &x10).is_empty());
    }

    #[test]
    fn term_input_focus_only_with_1004() {
        assert!(input::focus(true, &Modes::default()).is_empty());
        let focus = modes("\x1b[?1004h");
        assert_eq!(input::focus(true, &focus), b"\x1b[I");
        assert_eq!(input::focus(false, &focus), b"\x1b[O");
    }

    #[test]
    fn term_input_clipboard_answers_in_base64_closed_by_st() {
        assert_eq!(input::clipboard("c", "hi"), b"\x1b]52;c;aGk=\x1b\\");
        assert_eq!(input::clipboard("p", "a"), b"\x1b]52;p;YQ==\x1b\\");
        assert_eq!(input::clipboard("c", "abc"), b"\x1b]52;c;YWJj\x1b\\");
        assert_eq!(input::clipboard("c", ""), b"\x1b]52;c;\x1b\\");
        // Targets cannot end the sequence.
        assert_eq!(input::clipboard("c\x07\x1b", "a"), b"\x1b]52;c;YQ==\x1b\\");
    }
}
