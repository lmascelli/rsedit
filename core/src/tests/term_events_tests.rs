//! The answers a terminal gives to the program's questions, DSR, DA, DECRQM,
//! XTVERSION and the colors, and the events it keeps for the editor: the
//! title, the directory, the links on the cells, the clipboard and its limit,
//! the marks of the prompt, and the cell a prompt starts at, the bell, OSC 51
//! and the other sequences.
//!
//! Design: `doc/architettura-editor.typ, <term-eventi>`.
#[cfg(test)]
mod tests {
    use crate::term::style::Palette;
    use crate::term::terminal::{CLIPBOARD_LIMIT, EVENT_LIMIT, Event, PromptMark, Terminal};

    /// Returns a terminal of 20 by 5 that has read BYTES.
    fn term(bytes: &str) -> Terminal {
        let mut terminal = Terminal::new(20, 5, 100);
        terminal.advance(bytes.as_bytes());
        terminal
    }

    /// Returns the answers to BYTES, as text.
    fn answers(bytes: &str) -> String {
        String::from_utf8(term(bytes).take_responses()).unwrap()
    }

    fn events(bytes: &str) -> Vec<Event> {
        term(bytes).take_events()
    }

    #[test]
    fn term_events_dsr_answers_the_status_and_the_cursor() {
        assert_eq!(answers("\x1b[5n"), "\x1b[0n");
        assert_eq!(answers("\x1b[3;7H\x1b[6n"), "\x1b[3;7R");
        assert_eq!(answers("\x1b[3;7H\x1b[?6n"), "\x1b[?3;7R");
        // With DECOM the row counts from the region.
        assert_eq!(answers("\x1b[2;5r\x1b[?6h\x1b[2;1H\x1b[6n"), "\x1b[2;1R");
        // At the last column, with the wrap in suspense.
        assert_eq!(answers(&format!("{}\x1b[6n", "x".repeat(20))), "\x1b[1;20R");
    }

    #[test]
    fn term_events_responses_are_taken_once_in_order() {
        let mut terminal = term("\x1b[5n\x1b[c");
        assert_eq!(terminal.take_responses(), b"\x1b[0n\x1b[?62;22c");
        assert!(terminal.take_responses().is_empty());
        assert!(terminal.take_events().is_empty());
    }

    #[test]
    fn term_events_da1_da2_and_xtversion_say_what_terminal_this_is() {
        assert_eq!(answers("\x1b[c"), "\x1b[?62;22c");
        assert_eq!(answers("\x1b[0c"), "\x1b[?62;22c");
        let da2 = answers("\x1b[>c");
        assert!(
            da2.starts_with("\x1b[>1;") && da2.ends_with(";0c"),
            "{da2:?}"
        );
        assert_eq!(
            answers("\x1b[>q"),
            format!("\x1bP>|rsedit({})\x1b\\", env!("CARGO_PKG_VERSION"))
        );
    }

    #[test]
    fn term_events_decrqm_reports_set_reset_and_unknown_modes() {
        assert_eq!(answers("\x1b[?2004h\x1b[?2004$p"), "\x1b[?2004;1$y");
        assert_eq!(answers("\x1b[?1$p"), "\x1b[?1;2$y");
        assert_eq!(
            answers("\x1b[?1002h\x1b[?1000$p\x1b[?1002$p"),
            "\x1b[?1000;2$y\x1b[?1002;1$y"
        );
        assert_eq!(answers("\x1b[?1049h\x1b[?1049$p"), "\x1b[?1049;1$y");
        assert_eq!(answers("\x1b=\x1b[?66$p"), "\x1b[?66;1$y");
        assert_eq!(answers("\x1b[?9999$p"), "\x1b[?9999;0$y");
        assert_eq!(answers("\x1b[4h\x1b[4$p\x1b[20$p"), "\x1b[4;1$y\x1b[20;2$y");
        assert_eq!(answers("\x1b[12$p"), "\x1b[12;0$y");
    }

    #[test]
    fn term_events_osc_colors_are_answered_from_the_palette_as_they_were_ended() {
        let mut terminal = Terminal::new(20, 5, 100);
        let mut palette = Palette::default();
        palette.base[1] = (0x12, 0x34, 0x56);
        palette.fg = (0xff, 0xee, 0xdd);
        palette.bg = (0x01, 0x02, 0x03);
        terminal.set_palette(palette);
        terminal.advance(b"\x1b]4;1;?\x07\x1b]10;?\x1b\\\x1b]11;?\x07");
        let answers = String::from_utf8(terminal.take_responses()).unwrap();
        assert_eq!(
            answers,
            "\x1b]4;1;rgb:1212/3434/5656\x07\
             \x1b]10;rgb:ffff/eeee/dddd\x1b\\\
             \x1b]11;rgb:0101/0202/0303\x07"
        );
        assert!(terminal.take_events().is_empty());
    }

    #[test]
    fn term_events_osc_4_answers_each_color_of_the_256() {
        assert_eq!(
            answers("\x1b]4;16;?;196;?;232;?\x1b\\"),
            "\x1b]4;16;rgb:0000/0000/0000\x1b\\\
             \x1b]4;196;rgb:ffff/0000/0000\x1b\\\
             \x1b]4;232;rgb:0808/0808/0808\x1b\\"
        );
        // OSC 10 with two questions asks for the background too.
        assert_eq!(
            answers("\x1b]10;?;?\x07"),
            "\x1b]10;rgb:e5e5/e5e5/e5e5\x07\x1b]11;rgb:0000/0000/0000\x07"
        );
    }

    #[test]
    fn term_events_osc_setting_a_color_is_a_sequence_not_an_answer() {
        let mut terminal = term("\x1b]4;1;#ff0000\x07\x1b]11;#000000\x07");
        assert!(terminal.take_responses().is_empty());
        assert_eq!(
            terminal.take_events(),
            [
                Event::Sequence("]4;1;#ff0000".into()),
                Event::Sequence("]11;#000000".into())
            ]
        );
    }

    #[test]
    fn term_events_title_ended_by_bel_and_by_st() {
        assert_eq!(
            events("\x1b]0;one\x07\x1b]2;tr\u{e8}\x1b\\"),
            [Event::Title("one".into()), Event::Title("tr\u{e8}".into())]
        );
    }

    #[test]
    fn term_events_come_the_same_a_byte_at_a_time() {
        let bytes = "\x1b]0;one\x07\x07\x1b]7;file://h/a%20b\x1b\\\x1b[6n";
        let mut terminal = Terminal::new(20, 5, 100);
        for byte in bytes.bytes() {
            terminal.advance(&[byte]);
        }
        assert_eq!(terminal.take_events(), events(bytes));
        assert_eq!(terminal.take_responses(), term(bytes).take_responses());
    }

    #[test]
    fn term_events_osc_7_gives_the_host_and_the_path_decoded() {
        assert_eq!(
            events("\x1b]7;file://box/home/me/my%20dir%C3%A8\x07\x1b]7;file:///tmp\x07"),
            [
                Event::Directory {
                    host: "box".into(),
                    path: "/home/me/my dir\u{e8}".into(),
                },
                Event::Directory {
                    host: "".into(),
                    path: "/tmp".into(),
                },
            ]
        );
        assert_eq!(
            events("\x1b]7;/tmp\x07"),
            [Event::Sequence("]7;/tmp".into())]
        );
    }

    #[test]
    fn term_events_osc_8_marks_the_cells_until_it_ends() {
        let mut terminal = term(
            "a\x1b]8;;http://x/1\x1b\\b\x1b[1;31mc\x1b[0md\x1b]8;;\x1b\\e\x1b]8;id=7;http://x/1\x07f",
        );
        let link = |terminal: &Terminal, col: usize| {
            let row = terminal.grid().row(0);
            let style = terminal.grid().style(row.cells()[col].style());
            terminal.link(style.link).map(str::to_string)
        };
        let uri = Some("http://x/1".to_string());
        assert_eq!(link(&terminal, 0), None);
        assert_eq!(link(&terminal, 1), uri);
        // SGR, 0 too, leaves the link as it is.
        assert_eq!(link(&terminal, 2), uri);
        assert_eq!(link(&terminal, 3), uri);
        assert_eq!(link(&terminal, 4), None);
        assert_eq!(link(&terminal, 5), uri);
        let style = |col: usize| {
            let row = terminal.grid().row(0);
            *terminal.grid().style(row.cells()[col].style())
        };
        // Another id is another link, with the same URI.
        assert_ne!(style(1).link, style(5).link);
        assert!(style(2).bold);
        assert_eq!(
            terminal.take_events(),
            [
                Event::Hyperlink("http://x/1".into()),
                Event::Hyperlink("http://x/1".into())
            ]
        );
    }

    #[test]
    fn term_events_osc_52_sets_and_asks_for_the_clipboard() {
        assert_eq!(
            events("\x1b]52;c;aGVsbG8gw6g=\x07\x1b]52;p;?\x1b\\\x1b]52;c;\x07"),
            [
                Event::Clipboard {
                    targets: "c".into(),
                    text: Some("hello \u{e8}".into()),
                },
                Event::Clipboard {
                    targets: "p".into(),
                    text: None,
                },
                Event::Clipboard {
                    targets: "c".into(),
                    text: Some("".into()),
                },
            ]
        );
        // Not base64: dropped.
        assert!(events("\x1b]52;c;a!b\x07").is_empty());
    }

    /// Returns TEXT in base64.
    fn base64(text: &[u8]) -> String {
        const DIGITS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::new();
        for chunk in text.chunks(3) {
            let n = chunk
                .iter()
                .enumerate()
                .fold(0u32, |n, (i, &b)| n | u32::from(b) << (16 - 8 * i));
            for i in 0..4 {
                if i <= chunk.len() {
                    out.push(DIGITS[(n >> (18 - 6 * i) & 63) as usize] as char);
                } else {
                    out.push('=');
                }
            }
        }
        out
    }

    #[test]
    fn term_events_osc_52_past_the_limit_is_dropped() {
        let at_limit = "x".repeat(CLIPBOARD_LIMIT);
        let past = "x".repeat(CLIPBOARD_LIMIT + 1);
        let osc = |text: &str| format!("\x1b]52;c;{}\x07", base64(text.as_bytes()));
        assert_eq!(
            events(&osc(&at_limit)),
            [Event::Clipboard {
                targets: "c".into(),
                text: Some(at_limit),
            }]
        );
        assert!(events(&osc(&past)).is_empty());
    }

    #[test]
    fn term_events_osc_133_marks_the_prompt_and_the_commands() {
        assert_eq!(
            events(
                "\x1b]133;A\x07$ \x1b]133;B\x07ls\r\n\x1b]133;C\x07\x1b]133;D;1\x07\x1b]133;D\x07"
            ),
            [
                Event::Prompt(PromptMark::Prompt),
                Event::Prompt(PromptMark::Command),
                Event::Prompt(PromptMark::Output),
                Event::Prompt(PromptMark::Done(Some(1))),
                Event::Prompt(PromptMark::Done(None)),
            ]
        );
    }

    #[test]
    fn term_events_osc_133_a_marks_the_cell_the_prompt_starts_at_and_the_scrollback_keeps_it() {
        let terminal = term("x\r\n\x1b]133;A\x07\x1b[31m$ a\r\n\r\n\r\n\r\n\r\n");
        let grid = terminal.grid();
        let prompts: Vec<bool> = grid.scrollback()[1].cells()[..3]
            .iter()
            .map(|cell| grid.style(cell.style()).prompt)
            .collect();
        assert_eq!(prompts, [true, false, false]);
        assert!(!grid.style(grid.scrollback()[0].cells()[0].style()).prompt);
        // The pen is the program's on the cell the prompt starts at too.
        let first = grid.style(grid.scrollback()[1].cells()[0].style());
        let second = grid.style(grid.scrollback()[1].cells()[1].style());
        assert_eq!(first.fg, second.fg);
    }

    #[test]
    fn term_events_bel_eval_and_the_other_sequences() {
        assert_eq!(
            events(
                "\x07\x1b]51;E(message \"hi\")\x1b\\\x1b]51;A/tmp\x07\x1b]1337;SetMark\x07\x1bP+q544e\x1b\\\x1bP1;2|ab\x1b\\"
            ),
            [
                Event::Bell,
                Event::Eval("(message \"hi\")".into()),
                Event::Sequence("]51;A/tmp".into()),
                Event::Sequence("]1337;SetMark".into()),
                Event::Sequence("P0+q544e".into()),
                Event::Sequence("P1;2|ab".into()),
            ]
        );
        assert_eq!(
            events("\x1bP>1;2|x\x1b\\"),
            [Event::Sequence("P>1;2|x".into())]
        );
    }

    #[test]
    fn term_events_the_queue_drops_the_oldest_past_its_limit() {
        let mut bytes = "\x1b]0;first\x07".to_string();
        bytes += &"\x07".repeat(EVENT_LIMIT);
        bytes += "\x1b]0;last\x07";
        let events = events(&bytes);
        assert_eq!(events.len(), EVENT_LIMIT);
        assert_eq!(events[0], Event::Bell);
        assert_eq!(events[EVENT_LIMIT - 1], Event::Title("last".into()));
    }

    #[test]
    fn term_events_the_queue_keeps_a_limit_of_bytes() {
        let mut terminal = Terminal::new(20, 5, 100);
        let text = "x".repeat(CLIPBOARD_LIMIT);
        let osc = format!("\x1b]52;c;{}\x07", base64(text.as_bytes()));
        for _ in 0..20 {
            terminal.advance(osc.as_bytes());
        }
        let kept = terminal.take_events().len();
        assert!(kept > 0 && kept < 20, "{kept}");
        terminal.advance(b"\x07");
        assert_eq!(terminal.take_events(), [Event::Bell]);
    }
}
