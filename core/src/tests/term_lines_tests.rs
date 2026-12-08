//! `term/lines.rs`: a program's output read a line at a time, for a buffer.
//! What each read renders is checked on its own, without a buffer.
//!
//! Design: `doc/architettura-editor.typ, <term-righe>`.
#[cfg(test)]
mod tests {
    use crate::term::lines::{Lines, Rendered};
    use crate::term::style::{CellStyle, Color};

    fn red() -> CellStyle {
        CellStyle {
            fg: Color::Indexed(1),
            ..CellStyle::default()
        }
    }

    fn feed(lines: &mut Lines, text: &str) -> Rendered {
        lines.feed(text.as_bytes())
    }

    #[test]
    fn plain_text_is_added_as_it_comes() {
        let mut lines = Lines::default();
        let rendered = feed(&mut lines, "ab\ncd");
        assert_eq!((rendered.delete, rendered.text.as_str()), (0, "ab\ncd"));
        let rendered = feed(&mut lines, "ef\n");
        assert_eq!((rendered.delete, rendered.text.as_str()), (0, "ef\n"));
        assert!(lines.at_line_start());
    }

    #[test]
    fn sgr_styles_a_run_and_the_sequences_go() {
        let rendered = Lines::default().feed(b"a\x1b[31mxy\x1b[0mb\n");
        assert_eq!(rendered.text, "axyb\n");
        assert_eq!(rendered.spans, vec![(1, 3, red())]);
    }

    #[test]
    fn a_carriage_return_writes_over_the_line_the_buffer_has() {
        let mut lines = Lines::default();
        feed(&mut lines, "10%");
        let rendered = feed(&mut lines, "\r20%");
        assert_eq!((rendered.delete, rendered.text.as_str()), (3, "20%"));
        let rendered = feed(&mut lines, "\r100%\n");
        assert_eq!((rendered.delete, rendered.text.as_str()), (3, "100%\n"));
    }

    #[test]
    fn writing_over_the_start_of_a_line_keeps_the_rest_and_its_style() {
        let mut lines = Lines::default();
        feed(&mut lines, "ab\x1b[31mcd");
        let rendered = feed(&mut lines, "\x1b[0m\rX");
        assert_eq!((rendered.delete, rendered.text.as_str()), (4, "Xbcd"));
        assert_eq!(rendered.spans, vec![(2, 4, red())]);
    }

    #[test]
    fn the_same_text_written_again_changes_nothing() {
        let mut lines = Lines::default();
        feed(&mut lines, "same");
        let rendered = feed(&mut lines, "\rsame");
        assert_eq!((rendered.delete, rendered.text.as_str()), (0, ""));
    }

    #[test]
    fn a_backspace_steps_back_over_the_character_before() {
        assert_eq!(Lines::default().feed(b"ab\x08c\n").text, "ac\n");
    }

    #[test]
    fn erasing_the_line_takes_it_away() {
        let mut lines = Lines::default();
        feed(&mut lines, "downloading");
        let rendered = feed(&mut lines, "\r\x1b[Kdone\n");
        assert_eq!((rendered.delete, rendered.text.as_str()), (11, "done\n"));
        // All of it, the column staying where it was.
        assert_eq!(Lines::default().feed(b"abc\x1b[2Kd\n").text, "   d\n");
    }

    #[test]
    fn osc_7_is_read_and_every_other_sequence_goes() {
        let rendered = Lines::default()
            .feed(b"\x1b]7;file://host/tmp\x1b\\\x1b]0;title\x07\x1b(Ba\x1b[2Jb\x1b[?25l\n");
        assert_eq!(rendered.text, "ab\n");
        assert_eq!(rendered.directories, vec!["file://host/tmp".to_string()]);
    }

    #[test]
    fn a_sequence_cut_in_two_by_a_read_waits_for_its_end() {
        let mut lines = Lines::default();
        assert_eq!(lines.feed(b"one\x1b[3").text, "one");
        let rendered = lines.feed(b"1mtwo\n");
        assert_eq!(rendered.text, "two\n");
        assert_eq!(rendered.spans, vec![(0, 3, red())]);
    }

    #[test]
    fn an_osc_whose_st_lost_its_backslash_leaves_what_follows() {
        let rendered = Lines::default().feed(b"\x1b]7;/tmp\x1b$ ");
        assert_eq!(rendered.text, "$ ");
        assert_eq!(rendered.directories, vec!["/tmp".to_string()]);
        // Cut after the ESC, by the end of a read.
        let mut lines = Lines::default();
        assert_eq!(lines.feed(b"\x1b]7;/tmp\x1b").text, "");
        assert_eq!(lines.feed(b"$ ").text, "$ ");
        // A CSI after it is one.
        let rendered = Lines::default().feed(b"\x1b]7;/tmp\x1b[31mx");
        assert_eq!((rendered.text.as_str(), rendered.spans.len()), ("x", 1));
    }

    #[test]
    fn a_line_something_else_wrote_is_not_written_over() {
        let mut lines = Lines::default();
        feed(&mut lines, "50%");
        // The buffer has gone on to a line of its own.
        lines.follow(0);
        let rendered = feed(&mut lines, "\rnext");
        assert_eq!((rendered.delete, rendered.text.as_str()), (0, "next"));
        // The line it rendered, which is written over.
        lines.follow(4);
        let rendered = feed(&mut lines, "\rN");
        assert_eq!((rendered.delete, rendered.text.as_str()), (4, "Next"));
    }
}
