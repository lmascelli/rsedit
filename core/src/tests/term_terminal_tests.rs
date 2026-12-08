//! The semantics of xterm, a family of sequences at a time: C0, ESC and the
//! character sets, the moves of the cursor, the erases, the edits of rows
//! and of the scrolling region, the tab stops, REP, SGR and the modes; then
//! the golden tests, streams of bytes in `term_golden/`, written by hand or
//! recorded from real programs, with the grid they leave, whether they come
//! in one read or a byte at a time.
//!
//! Design: `doc/architettura-editor.typ, <term-semantica>`.
#[cfg(test)]
mod tests {
    use crate::term::grid::{Reflow, Row};
    use crate::term::style::{CellStyle, Color, Underline};
    use crate::term::terminal::{CursorShape, Modes, MouseMode, Terminal};

    /// Returns a terminal of COLS by ROWS that has read BYTES.
    fn term(cols: usize, rows: usize, bytes: &str) -> Terminal {
        let mut terminal = Terminal::new(cols, rows, 100);
        terminal.advance(bytes.as_bytes());
        terminal
    }

    /// Returns the text of each row of the screen, without trailing spaces.
    fn screen(terminal: &Terminal) -> Vec<String> {
        let grid = terminal.grid();
        (0..grid.rows())
            .map(|n| grid.row(n).text().trim_end().to_string())
            .collect()
    }

    fn scrollback(terminal: &Terminal) -> Vec<String> {
        let grid = terminal.grid();
        grid.scrollback()
            .iter()
            .map(|row| row.text().trim_end().to_string())
            .collect()
    }

    fn cursor(terminal: &Terminal) -> (usize, usize) {
        let cursor = terminal.grid().cursor();
        (cursor.row, cursor.col)
    }

    /// Reads BYTES and returns where the cursor went.
    fn moved(terminal: &mut Terminal, bytes: &str) -> (usize, usize) {
        terminal.advance(bytes.as_bytes());
        cursor(terminal)
    }

    fn style_at(terminal: &Terminal, row: usize, col: usize) -> CellStyle {
        let grid = terminal.grid();
        *grid.style(grid.row(row).cells()[col].style())
    }

    fn char_at(terminal: &Terminal, row: usize, col: usize) -> char {
        terminal.grid().row(row).cells()[col].char()
    }

    // -- C0 ------------------------------------------------------------------

    #[test]
    fn term_terminal_c0_backspace_tab_and_return_move_the_cursor() {
        let mut terminal = term(10, 3, "abc\x08\x08X");
        assert_eq!(screen(&terminal)[0], "aXc");
        assert_eq!(moved(&mut terminal, "\tY"), (0, 9));
        assert_eq!(screen(&terminal)[0], "aXc     Y");
        assert_eq!(moved(&mut terminal, "\r\nZ"), (1, 1));
        assert_eq!(moved(&mut terminal, "\x1b[3;1H\t\t\t"), (2, 9));
    }

    #[test]
    fn term_terminal_c0_backspace_takes_the_cursor_out_of_the_wrap() {
        let terminal = term(5, 2, "abcde\x08X");
        assert_eq!(screen(&terminal), ["abcXe", ""]);
    }

    #[test]
    fn term_terminal_c0_lf_vt_and_ff_go_down_and_with_lnm_return_too() {
        let mut terminal = term(10, 4, "a\nb\x0bc\x0cd");
        assert_eq!(screen(&terminal), ["a", " b", "  c", "   d"]);
        terminal.advance(b"\x1b[H\x1b[20hx\ny");
        assert_eq!(screen(&terminal)[1], "yb");
        assert!(terminal.modes().newline);
    }

    // -- ESC -----------------------------------------------------------------

    #[test]
    fn term_terminal_esc_decrc_gives_back_the_cursor_the_pen_and_the_charset() {
        let terminal = term(
            10,
            5,
            "\x1b[1;31m\x1b(0\x1b[2;3H\x1b7\x1b[0m\x1b(B\x1b[5;1Hq\x1b8q",
        );
        assert_eq!(char_at(&terminal, 1, 2), '─');
        let style = style_at(&terminal, 1, 2);
        assert!(style.bold);
        assert_eq!(style.fg, Color::Indexed(1));
        assert_eq!(char_at(&terminal, 4, 0), 'q');
        assert_eq!(style_at(&terminal, 4, 0), CellStyle::default());
    }

    #[test]
    fn term_terminal_esc_decrc_gives_back_the_wrap_in_suspense() {
        let terminal = term(5, 3, "abcde\x1b7\r\x1b8X");
        assert_eq!(screen(&terminal), ["abcde", "X", ""]);
        assert!(terminal.grid().row(0).wrapped());
    }

    #[test]
    fn term_terminal_esc_decrc_without_decsc_goes_home_in_the_default_style() {
        let terminal = term(5, 3, "\x1b[31m\x1b[3;3H\x1b8x");
        assert_eq!(screen(&terminal)[0], "x");
        assert_eq!(style_at(&terminal, 0, 0), CellStyle::default());
    }

    #[test]
    fn term_terminal_esc_ind_nel_and_ri_scroll_at_the_margins() {
        let mut terminal = term(5, 3, "a\x1bDb\x1bEc");
        assert_eq!(screen(&terminal), ["a", " b", "c"]);
        terminal.advance(b"\x1bD");
        assert_eq!(screen(&terminal), [" b", "c", ""]);
        assert_eq!(scrollback(&terminal), ["a"]);
        terminal.advance(b"\x1b[H\x1bM");
        assert_eq!(screen(&terminal), ["", " b", "c"]);
        assert_eq!(scrollback(&terminal), ["a"]);
    }

    #[test]
    fn term_terminal_esc_ris_resets_all_but_the_scrollback() {
        let mut terminal = term(10, 3, "1\r\n2\r\n3\r\n4");
        terminal.advance(b"\x1b[?1h\x1b[?25l\x1b[4h\x1b[1;44m\x1b[2;3r\x1b(0\x1b[?1049h\x1bc");
        assert!(!terminal.grid().is_alternate());
        assert_eq!(screen(&terminal), ["", "", ""]);
        assert_eq!(scrollback(&terminal), ["1"]);
        assert_eq!(cursor(&terminal), (0, 0));
        assert_eq!(*terminal.modes(), Modes::default());
        assert_eq!(terminal.grid().scroll_region(), (0, 3));
        terminal.advance(b"qq\x1b[Hx");
        assert_eq!(screen(&terminal)[0], "xq");
        assert_eq!(style_at(&terminal, 0, 0), CellStyle::default());
    }

    #[test]
    fn term_terminal_esc_decaln_fills_with_e_and_resets_the_region() {
        let mut terminal = term(4, 3, "\x1b[41m\x1b[2;3r\x1b[2;2Hab\x1b#8");
        assert_eq!(screen(&terminal), ["EEEE", "EEEE", "EEEE"]);
        assert_eq!(cursor(&terminal), (0, 0));
        assert_eq!(terminal.grid().scroll_region(), (0, 3));
        assert_eq!(style_at(&terminal, 1, 1), CellStyle::default());
        terminal.advance(b"x");
        assert_eq!(style_at(&terminal, 0, 0).bg, Color::Indexed(1));
    }

    #[test]
    fn term_terminal_esc_dec_graphics_in_g0_draw_lines() {
        let terminal = term(10, 1, "\x1b(0lqk\x1b(Bq");
        assert_eq!(screen(&terminal)[0], "┌─┐q");
    }

    #[test]
    fn term_terminal_esc_so_and_si_switch_between_g0_and_g1() {
        let terminal = term(10, 1, "\x1b)0a\x0eq\x0fq\x1b(Aq");
        assert_eq!(screen(&terminal)[0], "a─qq");
    }

    // -- CSI: the cursor -----------------------------------------------------

    #[test]
    fn term_terminal_csi_cursor_moves_stop_at_the_edges() {
        let mut terminal = term(10, 5, "");
        assert_eq!(moved(&mut terminal, "\x1b[3;4H"), (2, 3));
        assert_eq!(moved(&mut terminal, "\x1b[A"), (1, 3));
        assert_eq!(moved(&mut terminal, "\x1b[10A"), (0, 3));
        assert_eq!(moved(&mut terminal, "\x1b[10B"), (4, 3));
        assert_eq!(moved(&mut terminal, "\x1b[2C"), (4, 5));
        assert_eq!(moved(&mut terminal, "\x1b[20C"), (4, 9));
        assert_eq!(moved(&mut terminal, "\x1b[3D"), (4, 6));
        assert_eq!(moved(&mut terminal, "\x1b[20D"), (4, 0));
        assert_eq!(moved(&mut terminal, "\x1b[3;5H\x1b[2F"), (0, 0));
        assert_eq!(moved(&mut terminal, "\x1b[3;5H\x1b[E"), (3, 0));
        assert_eq!(moved(&mut terminal, "\x1b[5G"), (3, 4));
        assert_eq!(moved(&mut terminal, "\x1b[2d"), (1, 4));
        assert_eq!(moved(&mut terminal, "\x1b[3`"), (1, 2));
        assert_eq!(moved(&mut terminal, "\x1b[2a"), (1, 4));
        assert_eq!(moved(&mut terminal, "\x1b[e"), (2, 4));
        assert_eq!(moved(&mut terminal, "\x1b[;5f"), (0, 4));
        assert_eq!(moved(&mut terminal, "\x1b[0;0H"), (0, 0));
        assert_eq!(moved(&mut terminal, "\x1b[99;99H"), (4, 9));
    }

    #[test]
    fn term_terminal_csi_cursor_up_and_down_stop_at_the_scrolling_region() {
        let mut terminal = term(10, 6, "\x1b[2;4r");
        assert_eq!(moved(&mut terminal, "\x1b[3;1H\x1b[10A"), (1, 0));
        assert_eq!(moved(&mut terminal, "\x1b[10B"), (3, 0));
        assert_eq!(moved(&mut terminal, "\x1b[1;1H\x1b[10B"), (3, 0));
        assert_eq!(moved(&mut terminal, "\x1b[6;1H\x1b[10A"), (1, 0));
        assert_eq!(moved(&mut terminal, "\x1b[6;1H\x1b[10B"), (5, 0));
        assert_eq!(moved(&mut terminal, "\x1b[1;1H\x1b[10A"), (0, 0));
    }

    #[test]
    fn term_terminal_csi_decom_counts_rows_from_the_region_and_stays_in_it() {
        let mut terminal = term(10, 6, "\x1b[3;5r");
        assert_eq!(moved(&mut terminal, "\x1b[?6h"), (2, 0));
        assert_eq!(moved(&mut terminal, "\x1b[2;3H"), (3, 2));
        assert_eq!(moved(&mut terminal, "\x1b[10;1H"), (4, 0));
        assert_eq!(moved(&mut terminal, "\x1b[d"), (2, 0));
        assert_eq!(moved(&mut terminal, "\x1b[?6l"), (0, 0));
    }

    // -- CSI: the erases -----------------------------------------------------

    /// Returns a terminal of 6 by 3 full of letters, its cursor at row 2,
    /// column 3, that has then read BYTES.
    fn filled(bytes: &str) -> Terminal {
        let mut terminal = term(6, 3, "abcdef\r\nabcdef\r\nabcdef\x1b[2;3H");
        terminal.advance(bytes.as_bytes());
        terminal
    }

    #[test]
    fn term_terminal_csi_ed_el_and_ech_blank_what_they_say() {
        assert_eq!(screen(&filled("\x1b[J")), ["abcdef", "ab", ""]);
        assert_eq!(screen(&filled("\x1b[1J")), ["", "   def", "abcdef"]);
        assert_eq!(screen(&filled("\x1b[2J")), ["", "", ""]);
        assert_eq!(screen(&filled("\x1b[K")), ["abcdef", "ab", "abcdef"]);
        assert_eq!(screen(&filled("\x1b[1K"))[1], "   def");
        assert_eq!(screen(&filled("\x1b[2K"))[1], "");
        assert_eq!(screen(&filled("\x1b[3X"))[1], "ab   f");
        assert_eq!(screen(&filled("\x1b[X"))[1], "ab def");
        assert_eq!(screen(&filled("\x1b[10X"))[1], "ab");
        assert_eq!(cursor(&filled("\x1b[2J")), (1, 2));
    }

    #[test]
    fn term_terminal_csi_ed_3_clears_the_scrollback_only() {
        let mut terminal = term(10, 2, "1\r\n2\r\n3");
        assert_eq!(scrollback(&terminal), ["1"]);
        terminal.advance(b"\x1b[3J");
        assert!(scrollback(&terminal).is_empty());
        assert_eq!(screen(&terminal), ["2", "3"]);
    }

    #[test]
    fn term_terminal_csi_erase_takes_the_background_of_the_pen() {
        let terminal = term(6, 3, "\x1b[1;44m\x1b[2;3H\x1b[K");
        let erased = style_at(&terminal, 1, 2);
        assert_eq!(erased.bg, Color::Indexed(4));
        assert!(!erased.bold);
        assert_eq!(style_at(&terminal, 1, 1), CellStyle::default());
    }

    #[test]
    fn term_terminal_csi_erase_takes_the_cursor_out_of_the_wrap() {
        let terminal = term(5, 3, "abcde\x1b[KX");
        assert_eq!(screen(&terminal), ["abcdX", "", ""]);
        assert!(!terminal.grid().row(0).wrapped());
        let terminal = term(5, 3, "abcde\x1b[XY");
        assert_eq!(screen(&terminal), ["abcdY", "", ""]);
    }

    // -- CSI: the edits and the scrolling region -----------------------------

    #[test]
    fn term_terminal_csi_ich_and_dch_shift_the_rest_of_the_row() {
        let mut terminal = term(8, 2, "abcdef\x1b[1;3H\x1b[2@");
        assert_eq!(screen(&terminal)[0], "ab  cdef");
        assert_eq!(cursor(&terminal), (0, 2));
        terminal.advance(b"\x1b[3P");
        assert_eq!(screen(&terminal)[0], "abdef");
    }

    /// Returns a terminal of 4 by 5 with a digit on each row and the
    /// scrolling region on rows 2 to 4, that has then read BYTES.
    fn numbered(bytes: &str) -> Terminal {
        let mut terminal = term(4, 5, "1\r\n2\r\n3\r\n4\r\n5\x1b[2;4r");
        terminal.advance(bytes.as_bytes());
        terminal
    }

    #[test]
    fn term_terminal_csi_il_and_dl_move_the_rows_of_the_region_and_go_to_the_first_column() {
        let mut terminal = numbered("\x1b[3;2H\x1b[L");
        assert_eq!(screen(&terminal), ["1", "2", "", "3", "5"]);
        assert_eq!(cursor(&terminal), (2, 0));
        terminal.advance(b"\x1b[2;3H\x1b[M");
        assert_eq!(screen(&terminal), ["1", "", "3", "", "5"]);
        assert_eq!(cursor(&terminal), (1, 0));
    }

    #[test]
    fn term_terminal_csi_il_and_dl_outside_the_region_change_nothing() {
        let terminal = numbered("\x1b[5;3H\x1b[L\x1b[1;3H\x1b[M");
        assert_eq!(screen(&terminal), ["1", "2", "3", "4", "5"]);
        assert_eq!(cursor(&terminal), (0, 2));
    }

    #[test]
    fn term_terminal_csi_su_and_sd_scroll_the_region() {
        let mut terminal = numbered("\x1b[S");
        assert_eq!(screen(&terminal), ["1", "3", "4", "", "5"]);
        assert!(scrollback(&terminal).is_empty());
        terminal.advance(b"\x1b[2T");
        assert_eq!(screen(&terminal), ["1", "", "", "3", "5"]);
        terminal.advance(b"\x1b[r\x1b[S");
        assert_eq!(scrollback(&terminal), ["1"]);
    }

    #[test]
    fn term_terminal_csi_decstbm_homes_the_cursor_and_ignores_a_region_too_small() {
        let mut terminal = term(4, 5, "\x1b[2;2H\x1b[3;3r");
        assert_eq!(terminal.grid().scroll_region(), (0, 5));
        assert_eq!(cursor(&terminal), (1, 1));
        terminal.advance(b"\x1b[2;99r");
        assert_eq!(terminal.grid().scroll_region(), (1, 5));
        assert_eq!(cursor(&terminal), (0, 0));
    }

    // -- CSI: the tab stops --------------------------------------------------

    #[test]
    fn term_terminal_tabs_hts_tbc_cht_and_cbt() {
        let mut terminal = term(20, 2, "");
        assert_eq!(moved(&mut terminal, "\t"), (0, 8));
        assert_eq!(moved(&mut terminal, "\t"), (0, 16));
        assert_eq!(moved(&mut terminal, "\t"), (0, 19));
        assert_eq!(moved(&mut terminal, "\x1b[Z"), (0, 16));
        assert_eq!(moved(&mut terminal, "\x1b[2Z"), (0, 0));
        assert_eq!(moved(&mut terminal, "\x1b[4G\x1bH\r\t"), (0, 3));
        assert_eq!(moved(&mut terminal, "\x1b[2I"), (0, 16));
        assert_eq!(moved(&mut terminal, "\x1b[9G\x1b[g\r\x1b[2I"), (0, 16));
        assert_eq!(moved(&mut terminal, "\x1b[3g\r\t"), (0, 19));
    }

    #[test]
    fn term_terminal_tabs_of_new_columns_are_every_eight() {
        let mut terminal = term(10, 2, "\x1b[3g");
        terminal.resize(20, 2, Reflow::All);
        assert_eq!(moved(&mut terminal, "\r\t"), (0, 16));
        terminal.resize(5, 2, Reflow::All);
        terminal.resize(20, 2, Reflow::All);
        assert_eq!(moved(&mut terminal, "\r\t"), (0, 8));
    }

    // -- CSI: REP ------------------------------------------------------------

    #[test]
    fn term_terminal_rep_repeats_the_last_character_until_a_control() {
        let mut terminal = term(10, 3, "a\x1b[3b");
        assert_eq!(screen(&terminal)[0], "aaaa");
        terminal.advance(b"\r\n\x1b[3bx\x1b[1m\x1b[2b");
        assert_eq!(screen(&terminal)[1], "xxx");
        assert!(style_at(&terminal, 1, 2).bold);
        terminal.advance(b"\r\n\x1b(0q\x1b[b\x1b(B\x1b[b");
        assert_eq!(screen(&terminal)[2], "──q");
    }

    // -- CSI: SGR ------------------------------------------------------------

    #[test]
    fn term_terminal_sgr_sets_and_clears_the_attributes() {
        let terminal = term(
            10,
            1,
            "\x1b[1;2;3;4;5;7;8;9mA\x1b[22;23;24;25;27;28;29mB\x1b[1;31mC\x1b[mD",
        );
        let set = CellStyle {
            bold: true,
            dim: true,
            italic: true,
            underline: Underline::Single,
            blink: true,
            reverse: true,
            hidden: true,
            strike: true,
            ..CellStyle::default()
        };
        assert_eq!(style_at(&terminal, 0, 0), set);
        assert_eq!(style_at(&terminal, 0, 1), CellStyle::default());
        assert!(style_at(&terminal, 0, 2).bold);
        assert_eq!(style_at(&terminal, 0, 3), CellStyle::default());
    }

    #[test]
    fn term_terminal_sgr_colors_by_16_by_256_and_rgb_with_semicolons_and_colons() {
        let terminal = term(
            12,
            1,
            concat!(
                "\x1b[31;42mA",
                "\x1b[93;104mB",
                "\x1b[38;5;208;48;5;17mC",
                "\x1b[38;2;255;128;0mD",
                "\x1b[38:2::1:2:3;48:2:4:5:6mE",
                "\x1b[38:5:99mF",
                "\x1b[39;49mG",
                "\x1b[38;5;1;1mH",
            ),
        );
        let colors = |col| {
            let style = style_at(&terminal, 0, col);
            (style.fg, style.bg)
        };
        assert_eq!(colors(0), (Color::Indexed(1), Color::Indexed(2)));
        assert_eq!(colors(1), (Color::Indexed(11), Color::Indexed(12)));
        assert_eq!(colors(2), (Color::Indexed(208), Color::Indexed(17)));
        assert_eq!(colors(3), (Color::Rgb(255, 128, 0), Color::Indexed(17)));
        assert_eq!(colors(4), (Color::Rgb(1, 2, 3), Color::Rgb(4, 5, 6)));
        assert_eq!(colors(5), (Color::Indexed(99), Color::Rgb(4, 5, 6)));
        assert_eq!(colors(6), (Color::Default, Color::Default));
        assert_eq!(colors(7), (Color::Indexed(1), Color::Default));
        assert!(style_at(&terminal, 0, 7).bold);
    }

    #[test]
    fn term_terminal_sgr_keeps_the_color_when_one_is_out_of_range_or_cut_short() {
        let terminal = term(4, 1, "\x1b[32m\x1b[38;5;300mA\x1b[38;2;1;2mB\x1b[38:2:1mC");
        for col in 0..3 {
            assert_eq!(style_at(&terminal, 0, col).fg, Color::Indexed(2));
        }
    }

    #[test]
    fn term_terminal_sgr_underline_styles_and_color() {
        let terminal = term(
            8,
            1,
            "\x1b[4mA\x1b[4:3mB\x1b[21mC\x1b[4:0mD\x1b[58;5;1;4:5mE\x1b[59;24mF",
        );
        let underline = |col| {
            let style = style_at(&terminal, 0, col);
            (style.underline, style.underline_color)
        };
        assert_eq!(underline(0), (Underline::Single, Color::Default));
        assert_eq!(underline(1), (Underline::Curly, Color::Default));
        assert_eq!(underline(2), (Underline::Double, Color::Default));
        assert_eq!(underline(3), (Underline::None, Color::Default));
        assert_eq!(underline(4), (Underline::Dashed, Color::Indexed(1)));
        assert_eq!(underline(5), (Underline::None, Color::Default));
    }

    // -- The modes -----------------------------------------------------------

    #[test]
    fn term_terminal_mode_decawm_off_writes_over_the_last_column() {
        let terminal = term(5, 2, "\x1b[?7labcdefg");
        assert_eq!(screen(&terminal), ["abcdg", ""]);
        assert_eq!(cursor(&terminal), (0, 4));
    }

    #[test]
    fn term_terminal_mode_irm_inserts_and_after_the_wrap_at_the_next_row() {
        let terminal = term(6, 2, "abcd\x1b[1;2H\x1b[4hXY\x1b[4lZ");
        assert_eq!(screen(&terminal)[0], "aXYZcd");
        let terminal = term(4, 2, "abcd\x1b7\x1b[2;1Hxy\x1b8\x1b[4hZ");
        assert_eq!(screen(&terminal), ["abcd", "Zxy"]);
        assert!(terminal.grid().row(0).wrapped());
    }

    #[test]
    fn term_terminal_mode_1049_saves_the_cursor_and_opens_a_blank_screen() {
        let mut terminal = term(10, 3, "main\x1b[2;3H\x1b[?1049h");
        assert!(terminal.grid().is_alternate());
        assert_eq!(screen(&terminal), ["", "", ""]);
        assert_eq!(cursor(&terminal), (1, 2));
        terminal.advance(b"alt\x1b[3;6H\x1b7\x1b[?1049l");
        assert!(!terminal.grid().is_alternate());
        assert_eq!(screen(&terminal), ["main", "", ""]);
        assert_eq!(cursor(&terminal), (1, 2));
        terminal.advance(b"\x1b[?1049h");
        assert_eq!(screen(&terminal), ["", "", ""]);
    }

    #[test]
    fn term_terminal_mode_47_and_1047_switch_screens_and_keep_the_cursor() {
        let mut terminal = term(10, 2, "text\x1b[?47h");
        assert!(terminal.grid().is_alternate());
        assert_eq!(screen(&terminal), ["", ""]);
        assert_eq!(moved(&mut terminal, "\x1b[2;2H\x1b[?47l"), (1, 1));
        assert_eq!(screen(&terminal), ["text", ""]);
        terminal.advance(b"\x1b[?1047h");
        assert!(terminal.grid().is_alternate());
        terminal.advance(b"\x1b[?1047l");
        assert!(!terminal.grid().is_alternate());
    }

    #[test]
    fn term_terminal_mode_flags_for_the_input_and_the_drawing() {
        let mut terminal = term(10, 2, "\x1b[?1;2004;1004;1006;2026h\x1b[?25l\x1b[20h");
        let modes = *terminal.modes();
        assert!(modes.cursor_keys);
        assert!(modes.bracketed_paste);
        assert!(modes.focus);
        assert!(modes.mouse_sgr);
        assert!(modes.synchronized);
        assert!(!modes.cursor_visible);
        assert!(modes.newline);
        terminal.advance(b"\x1b[?1;2004;1004;1006;2026l\x1b[?25h\x1b[20l");
        assert_eq!(*terminal.modes(), Modes::default());
    }

    #[test]
    fn term_terminal_mode_mouse_modes_replace_each_other() {
        let mut terminal = term(10, 2, "\x1b[?1006h");
        let mut mouse = |bytes: &str| {
            terminal.advance(bytes.as_bytes());
            terminal.modes().mouse
        };
        assert_eq!(mouse("\x1b[?1000h"), MouseMode::Click);
        assert_eq!(mouse("\x1b[?1002h"), MouseMode::Drag);
        assert_eq!(mouse("\x1b[?1003h"), MouseMode::Motion);
        assert_eq!(mouse("\x1b[?1000l"), MouseMode::Off);
        assert!(terminal.modes().mouse_sgr);
    }

    #[test]
    fn term_terminal_decscusr_sets_the_shape_and_the_blink() {
        let mut terminal = term(10, 2, "");
        let mut shape = |bytes: &str| {
            terminal.advance(bytes.as_bytes());
            (terminal.modes().cursor_shape, terminal.modes().cursor_blink)
        };
        assert_eq!(shape(""), (CursorShape::Block, false));
        assert_eq!(shape("\x1b[5 q"), (CursorShape::Bar, true));
        assert_eq!(shape("\x1b[4 q"), (CursorShape::Underline, false));
        assert_eq!(shape("\x1b[9 q"), (CursorShape::Underline, false));
        assert_eq!(shape("\x1b[0 q"), (CursorShape::Block, true));
        assert_eq!(shape("\x1b[6 q"), (CursorShape::Bar, false));
    }

    // -- The golden tests ----------------------------------------------------

    /// Returns the dump of TERMINAL, the form of the `.grid` files of
    /// `term_golden/`, a line for each of these, in this order:
    ///
    /// ```text
    /// size COLSxROWS
    /// cursor ROW,COL [wrap] [hidden] [SHAPE [blinking]]   (SHAPE unless a steady block)
    /// modes MODE...                                       (the modes set, if any)
    /// alternate                                           (if it is the screen shown)
    /// scrollback                                          (if it keeps a line)
    /// |LINE|[+]                                           (each, the oldest first)
    /// screen
    /// |ROW|[+]                                            (each row shown)
    /// styles                                              (if a cell is not in the default style)
    /// ROW FROM..TO ATTRIBUTES                             (the cells FROM to TO, TO excluded)
    /// ```
    ///
    /// A row is as wide as the screen; `+` after it says the margin cut it.
    /// The rows of the scrollback count back from -1, the newest. A color is
    /// its index or `#rrggbb`.
    fn dump(terminal: &Terminal) -> String {
        let grid = terminal.grid();
        let modes = terminal.modes();
        let cursor = grid.cursor();
        let mut out = format!("size {}x{}\n", grid.cols(), grid.rows());
        out += &format!("cursor {},{}", cursor.row, cursor.col);
        if cursor.pending_wrap {
            out += " wrap";
        }
        if !modes.cursor_visible {
            out += " hidden";
        }
        if modes.cursor_shape != CursorShape::Block || modes.cursor_blink {
            out += &format!(" {:?}", modes.cursor_shape).to_lowercase();
            if modes.cursor_blink {
                out += " blinking";
            }
        }
        out += "\n";
        let mouse = match modes.mouse {
            MouseMode::Off => None,
            MouseMode::Click => Some("mouse=click"),
            MouseMode::Drag => Some("mouse=drag"),
            MouseMode::Motion => Some("mouse=motion"),
        };
        let set: Vec<&str> = [
            (modes.cursor_keys, "cursor-keys"),
            (modes.newline, "newline"),
            (!grid.autowrap, "no-autowrap"),
            (grid.insert, "insert"),
            (modes.bracketed_paste, "bracketed-paste"),
            (modes.focus, "focus"),
            (mouse.is_some(), mouse.unwrap_or_default()),
            (modes.mouse_sgr, "mouse-sgr"),
            (modes.synchronized, "synchronized"),
        ]
        .into_iter()
        .filter_map(|(on, name)| on.then_some(name))
        .collect();
        if !set.is_empty() {
            out += &format!("modes {}\n", set.join(" "));
        }
        if grid.is_alternate() {
            out += "alternate\n";
        }
        let lines = grid.scrollback().len();
        let rows: Vec<(isize, &Row)> = (grid.scrollback().iter().enumerate())
            .map(|(n, row)| (n as isize - lines as isize, row))
            .chain((0..grid.rows()).map(|n| (n as isize, grid.row(n))))
            .collect();
        let mut styles = String::new();
        for (n, row) in &rows {
            if lines > 0 && *n == -(lines as isize) {
                out += "scrollback\n";
            }
            if *n == 0 {
                out += "screen\n";
            }
            let pad = " ".repeat(grid.cols() - row.cells().len());
            let wrapped = if row.wrapped() { "+" } else { "" };
            out += &format!("|{}{pad}|{wrapped}\n", row.text());
            let cells = row.cells();
            let mut from = 0;
            while from < cells.len() {
                let style = grid.style(cells[from].style());
                let to = (from..cells.len())
                    .find(|&col| grid.style(cells[col].style()) != style)
                    .unwrap_or(cells.len());
                if *style != CellStyle::default() {
                    styles += &format!("{n} {from}..{to} {}\n", attributes(style));
                }
                from = to;
            }
        }
        if !styles.is_empty() {
            out += "styles\n";
            out += &styles;
        }
        out
    }

    /// Returns what STYLE sets, as `dump` writes it.
    fn attributes(style: &CellStyle) -> String {
        let color = |color: Color| match color {
            Color::Default => String::new(),
            Color::Indexed(index) => index.to_string(),
            Color::Rgb(r, g, b) => format!("#{r:02x}{g:02x}{b:02x}"),
        };
        let underline = match style.underline {
            Underline::None => String::new(),
            Underline::Single => "underline".to_string(),
            other => format!("underline={other:?}").to_lowercase(),
        };
        let words = [
            (
                style.fg != Color::Default,
                format!("fg={}", color(style.fg)),
            ),
            (
                style.bg != Color::Default,
                format!("bg={}", color(style.bg)),
            ),
            (style.bold, "bold".to_string()),
            (style.dim, "dim".to_string()),
            (style.italic, "italic".to_string()),
            (style.underline != Underline::None, underline),
            (
                style.underline_color != Color::Default,
                format!("underline-color={}", color(style.underline_color)),
            ),
            (style.blink, "blink".to_string()),
            (style.reverse, "reverse".to_string()),
            (style.hidden, "hidden".to_string()),
            (style.strike, "strike".to_string()),
        ];
        let set: Vec<String> = words
            .into_iter()
            .filter_map(|(on, word)| on.then_some(word))
            .collect();
        set.join(" ")
    }

    /// Feeds BYTES to a terminal as big as EXPECTED says, once in one read
    /// and once a byte at a time, and compares the dump of each with
    /// EXPECTED.
    fn golden(bytes: &[u8], expected: &str) {
        let size = expected
            .lines()
            .next()
            .and_then(|line| line.strip_prefix("size "));
        let (cols, rows) = size
            .and_then(|size| size.split_once('x'))
            .expect("a dump starts with the size");
        let (cols, rows) = (cols.parse().unwrap(), rows.parse().unwrap());
        let mut whole = Terminal::new(cols, rows, 100);
        whole.advance(bytes);
        assert_eq!(dump(&whole), expected, "read whole");
        let mut bytewise = Terminal::new(cols, rows, 100);
        for byte in bytes {
            bytewise.advance(std::slice::from_ref(byte));
        }
        assert_eq!(dump(&bytewise), expected, "read a byte at a time");
    }

    #[test]
    fn term_golden_c0() {
        golden(
            include_bytes!("term_golden/c0.bytes"),
            include_str!("term_golden/c0.grid"),
        );
    }

    #[test]
    fn term_golden_esc() {
        golden(
            include_bytes!("term_golden/esc.bytes"),
            include_str!("term_golden/esc.grid"),
        );
    }

    #[test]
    fn term_golden_reset() {
        golden(
            include_bytes!("term_golden/reset.bytes"),
            include_str!("term_golden/reset.grid"),
        );
    }

    #[test]
    fn term_golden_charset() {
        golden(
            include_bytes!("term_golden/charset.bytes"),
            include_str!("term_golden/charset.grid"),
        );
    }

    #[test]
    fn term_golden_cursor() {
        golden(
            include_bytes!("term_golden/cursor.bytes"),
            include_str!("term_golden/cursor.grid"),
        );
    }

    #[test]
    fn term_golden_erase() {
        golden(
            include_bytes!("term_golden/erase.bytes"),
            include_str!("term_golden/erase.grid"),
        );
    }

    #[test]
    fn term_golden_edit() {
        golden(
            include_bytes!("term_golden/edit.bytes"),
            include_str!("term_golden/edit.grid"),
        );
    }

    #[test]
    fn term_golden_tabs() {
        golden(
            include_bytes!("term_golden/tabs.bytes"),
            include_str!("term_golden/tabs.grid"),
        );
    }

    #[test]
    fn term_golden_rep() {
        golden(
            include_bytes!("term_golden/rep.bytes"),
            include_str!("term_golden/rep.grid"),
        );
    }

    #[test]
    fn term_golden_sgr() {
        golden(
            include_bytes!("term_golden/sgr.bytes"),
            include_str!("term_golden/sgr.grid"),
        );
    }

    #[test]
    fn term_golden_modes() {
        golden(
            include_bytes!("term_golden/modes.bytes"),
            include_str!("term_golden/modes.grid"),
        );
    }

    #[test]
    fn term_golden_alternate() {
        golden(
            include_bytes!("term_golden/alternate.bytes"),
            include_str!("term_golden/alternate.grid"),
        );
    }

    /// Checks NAME.bytes of `term_golden/`, what a program wrote to a
    /// terminal of 80 by 24 as `scripts/record-term-golden.sh` recorded it,
    /// against NAME.grid. With TERM_GOLDEN_BLESS set, NAME.grid is written
    /// first from what the terminal makes of the bytes: it is to be read
    /// before it is committed.
    fn recorded(name: &str) {
        let directory =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/tests/term_golden");
        let bytes = std::fs::read(directory.join(format!("{name}.bytes"))).expect("the recording");
        let grid = directory.join(format!("{name}.grid"));
        if std::env::var_os("TERM_GOLDEN_BLESS").is_some() {
            let mut terminal = Terminal::new(80, 24, 100);
            terminal.advance(&bytes);
            std::fs::write(&grid, dump(&terminal)).expect("the grid written");
        }
        golden(&bytes, &std::fs::read_to_string(grid).expect("the grid"));
    }

    #[test]
    fn term_golden_recorded_bash() {
        recorded("bash");
    }

    #[test]
    fn term_golden_recorded_vim() {
        recorded("vim");
    }

    #[test]
    fn term_golden_recorded_less() {
        recorded("less");
    }

    #[test]
    fn term_golden_recorded_htop() {
        recorded("htop");
    }

    #[test]
    fn term_golden_recorded_tmux() {
        recorded("tmux");
    }
}
