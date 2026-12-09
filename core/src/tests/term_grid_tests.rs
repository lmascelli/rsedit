//! The grid of a terminal: the wrap at the margin and wide characters on the
//! last column, a run of ASCII written at once, inserting and deleting in a
//! scrolling region, the blank rows a scroll brings in, a full
//! scrollback, the alternate screen, the reflow at a change of width, the
//! size of a cell, the style table, and a width counted as the screen counts
//! it.
//!
//! Design: `doc/architettura-editor.typ, <term-griglia>`.
#[cfg(test)]
mod tests {
    use crate::term::grid::{Erase, Grid, Reflow};
    use crate::term::style::{CellStyle, Color};

    /// Writes each of LINES and ends it as a shell would, with CR LF.
    fn type_lines(grid: &mut Grid, lines: &[&str]) {
        for line in lines {
            grid.print(line);
            grid.carriage_return();
            grid.linefeed();
        }
    }

    /// Returns the text of each row of the screen, without trailing spaces.
    fn screen(grid: &Grid) -> Vec<String> {
        (0..grid.rows())
            .map(|n| grid.row(n).text().trim_end().to_string())
            .collect()
    }

    fn scrollback(grid: &Grid) -> Vec<String> {
        grid.scrollback()
            .iter()
            .map(|row| row.text().trim_end().to_string())
            .collect()
    }

    /// Returns the lines of the scrollback and of the screen, the rows the
    /// margin cut joined again, without the blank lines at the end.
    fn lines(grid: &Grid) -> Vec<String> {
        let rows = grid
            .scrollback()
            .iter()
            .chain((0..grid.rows()).map(|n| grid.row(n)));
        let mut lines = Vec::new();
        let mut line = String::new();
        for row in rows {
            line.push_str(&row.text());
            if !row.wrapped() {
                lines.push(line.trim_end().to_string());
                line.clear();
            }
        }
        while lines.last().is_some_and(String::is_empty) {
            lines.pop();
        }
        lines
    }

    #[test]
    fn term_grid_wraps_at_the_margin_only_when_another_character_comes() {
        let mut grid = Grid::new(5, 3, 100);
        grid.print("abcde");
        let cursor = grid.cursor();
        assert_eq!((cursor.row, cursor.col, cursor.pending_wrap), (0, 4, true));
        assert!(!grid.row(0).wrapped());
        grid.print("fg");
        assert_eq!(screen(&grid), ["abcde", "fg", ""]);
        assert!(grid.row(0).wrapped());
        assert!(!grid.row(1).wrapped());
        let cursor = grid.cursor();
        assert_eq!((cursor.row, cursor.col, cursor.pending_wrap), (1, 2, false));
    }

    #[test]
    fn term_grid_moves_a_wide_character_off_the_last_column_to_the_next_row() {
        let mut grid = Grid::new(5, 3, 100);
        grid.print("abcd中e");
        assert_eq!(screen(&grid), ["abcd", "中e", ""]);
        assert!(grid.row(0).cells()[4].is_spacer());
        assert!(grid.row(0).wrapped());
        assert!(grid.row(1).cells()[0].is_wide());
        assert!(grid.row(1).cells()[1].is_tail());
        assert_eq!(grid.cursor().col, 3);
        // Writing over half of a wide character blanks the other half.
        grid.goto(1, 1);
        grid.print("x");
        assert_eq!(grid.row(1).text(), " xe  ");
        // With the wrap off, it takes the last two columns.
        grid.autowrap = false;
        grid.goto(2, 4);
        grid.print("字");
        assert_eq!(grid.row(2).text(), "   字");
    }

    #[test]
    fn term_grid_joins_a_combining_character_to_the_cell_before_it() {
        let mut grid = Grid::new(5, 2, 100);
        grid.print("e\u{301}中\u{301}x");
        assert_eq!(grid.row(0).text(), "e\u{301}中\u{301}x ");
        assert_eq!(grid.row(0).marks(1), Some("\u{301}"));
        grid.goto(0, 1);
        grid.print("y");
        assert_eq!(grid.row(0).marks(1), None);
    }

    #[test]
    fn term_grid_writes_a_run_of_ascii_as_it_writes_a_character_at_a_time() {
        // Wide characters cut at either end of the run, a combining mark
        // inside it, the margin with the wrap on and off.
        let row = |autowrap: bool| {
            let mut grid = Grid::new(8, 3, 100);
            grid.autowrap = autowrap;
            grid.print("中e\u{301}x字中");
            grid.goto(0, 1);
            grid
        };
        // Text that is not all ASCII, too: accents, a wide character, a mark
        // and an emoji between the runs.
        for (text, autowrap) in [
            ("abcd", true),
            ("abcdefghij", true),
            ("abcdefghij", false),
            ("aè中e\u{301}b🙂cdefg", true),
            ("aè中e\u{301}b🙂cdefg", false),
        ] {
            let (mut whole, mut single) = (row(autowrap), row(autowrap));
            whole.print(text);
            for c in text.chars() {
                single.print(&c.to_string());
            }
            for n in 0..3 {
                assert_eq!(
                    whole.row(n).cells(),
                    single.row(n).cells(),
                    "{text} row {n}"
                );
                for col in 0..8 {
                    assert_eq!(whole.row(n).marks(col), single.row(n).marks(col));
                }
            }
            let (a, b) = (whole.cursor(), single.cursor());
            assert_eq!(
                (a.row, a.col, a.pending_wrap),
                (b.row, b.col, b.pending_wrap)
            );
        }
        let mut grid = row(true);
        grid.print("abcd");
        assert_eq!(grid.row(0).text(), " abcd 中");
        assert_eq!(grid.row(0).marks(2), None);
    }

    #[test]
    fn term_grid_inserts_and_deletes_characters_in_the_cursor_row() {
        let mut grid = Grid::new(8, 2, 100);
        grid.print("abcdef");
        grid.goto(0, 2);
        grid.insert_chars(2);
        assert_eq!(grid.row(0).text(), "ab  cdef");
        grid.delete_chars(3);
        assert_eq!(grid.row(0).text(), "abdef   ");
        // A wide character pushed half past the margin goes whole.
        grid.goto(1, 0);
        grid.print("abcdef中");
        grid.goto(1, 0);
        grid.insert_chars(1);
        assert_eq!(grid.row(1).text(), " abcdef ");
        assert!(grid.row(1).cells().iter().all(|cell| !cell.is_wide()));
        grid.erase_chars(3);
        assert_eq!(grid.row(1).text(), "   cdef ");
    }

    #[test]
    fn term_grid_inserts_and_deletes_lines_inside_the_scrolling_region() {
        let mut grid = Grid::new(4, 6, 100);
        for n in 0..6 {
            grid.goto(n, 0);
            grid.print(&n.to_string());
        }
        grid.set_scroll_region(1, 4);
        grid.goto(2, 3);
        grid.insert_lines(1);
        assert_eq!(screen(&grid), ["0", "1", "", "2", "4", "5"]);
        assert_eq!(grid.cursor().col, 0);
        grid.delete_lines(1);
        assert_eq!(screen(&grid), ["0", "1", "2", "", "4", "5"]);
        // Scrolling a region that is not at the top keeps nothing.
        grid.goto(3, 0);
        grid.linefeed();
        assert_eq!(screen(&grid), ["0", "2", "", "", "4", "5"]);
        assert!(grid.scrollback().is_empty());
        // Outside the region, nothing moves.
        grid.goto(5, 0);
        grid.insert_lines(1);
        assert_eq!(screen(&grid), ["0", "2", "", "", "4", "5"]);
    }

    #[test]
    fn term_grid_drops_the_oldest_line_of_a_full_scrollback() {
        let mut grid = Grid::new(10, 3, 5);
        let lines: Vec<String> = (0..20).map(|n| format!("line {n}")).collect();
        let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
        type_lines(&mut grid, &lines);
        assert_eq!(screen(&grid), ["line 18", "line 19", ""]);
        assert_eq!(
            scrollback(&grid),
            ["line 13", "line 14", "line 15", "line 16", "line 17"]
        );
        // The spaces at the end of a line are not kept.
        assert_eq!(grid.scrollback()[0].cells().len(), "line 13".len());
        grid.clear_scrollback();
        assert!(grid.scrollback().is_empty());
    }

    #[test]
    fn term_grid_full_scrollback_keeps_each_line_as_it_was_written() {
        // Once the scrollback is full, the line that goes lends its cells to
        // the one that comes: longer, shorter, empty, with a combining mark
        // on a space at its end.
        let mut grid = Grid::new(10, 2, 3);
        type_lines(&mut grid, &["a", "bbbbbbbbbb", "cc", "", "ddddd"]);
        grid.print("f    \u{301}");
        grid.carriage_return();
        grid.linefeed();
        type_lines(&mut grid, &["g"]);
        assert_eq!(scrollback(&grid), ["", "ddddd", "f    \u{301}"]);
        let lengths: Vec<usize> = grid
            .scrollback()
            .iter()
            .map(|row| row.cells().len())
            .collect();
        assert_eq!(lengths, [0, 5, 5]);
        assert_eq!(grid.scrollback()[2].marks(4), Some("\u{301}"));
        assert_eq!(screen(&grid), ["g", ""]);
    }

    #[test]
    fn term_grid_scrolls_in_blank_rows_as_wide_as_the_screen() {
        for (cols, background) in [(300, None), (12, Some(Color::Indexed(4)))] {
            let mut grid = Grid::new(cols, 2, 0);
            if let Some(bg) = background {
                grid.set_style(CellStyle {
                    bg,
                    ..CellStyle::default()
                });
            }
            grid.print(&"x".repeat(cols));
            grid.carriage_return();
            grid.linefeed();
            grid.linefeed();
            let row = grid.row(1);
            assert_eq!(row.cells().len(), cols);
            assert!(row.cells().iter().all(|cell| cell == &row.cells()[0]));
            assert_eq!(row.text().trim_end(), "");
            let style = grid.style(row.cells()[0].style());
            assert_eq!(style.bg, background.unwrap_or_default());
        }
    }

    #[test]
    fn term_grid_alternate_screen_leaves_the_scrollback_alone() {
        let mut grid = Grid::new(10, 3, 100);
        type_lines(&mut grid, &["one", "two", "three", "four"]);
        assert_eq!(scrollback(&grid), ["one", "two"]);
        grid.enter_alternate();
        assert!(grid.is_alternate());
        assert_eq!(screen(&grid), ["", "", ""]);
        type_lines(&mut grid, &["a", "b", "c", "d", "e", "f"]);
        grid.erase_in_display(Erase::All);
        assert_eq!(scrollback(&grid), ["one", "two"]);
        grid.leave_alternate();
        assert_eq!(screen(&grid), ["three", "four", ""]);
        assert_eq!(scrollback(&grid), ["one", "two"]);
    }

    #[test]
    fn term_grid_reflow_narrow_wide_narrow_loses_no_text() {
        let mut grid = Grid::new(10, 4, 100);
        type_lines(
            &mut grid,
            &[
                "short",
                "exactly10!",
                "abcdefghijklmnopqrstuvwxy",
                "ab中文字符cd",
                "abc中文字符",
                "e\u{301}cole",
            ],
        );
        grid.print("$ ");
        let (rows, lines_before, cursor) = (screen(&grid), lines(&grid), grid.cursor());
        let kept = scrollback(&grid);
        assert_eq!(rows, ["abc中文字", "符", "e\u{301}cole", "$"]);

        grid.resize(30, 4, Reflow::All);
        assert_eq!(lines(&grid), lines_before);
        assert_eq!(
            screen(&grid),
            ["ab中文字符cd", "abc中文字符", "e\u{301}cole", "$"]
        );
        let wide = grid.cursor();
        assert_eq!((wide.row, wide.col), (3, 2));

        grid.resize(10, 4, Reflow::All);
        assert_eq!(lines(&grid), lines_before);
        assert_eq!(screen(&grid), rows);
        assert_eq!(scrollback(&grid), kept);
        assert_eq!(grid.cursor(), cursor);
    }

    #[test]
    fn term_grid_reflow_of_the_scrollback_only_leaves_the_screen_as_it_is() {
        let mut grid = Grid::new(10, 3, 100);
        type_lines(
            &mut grid,
            &[
                "0123456789ABCDEFGHIJKLMNO",
                "one",
                "abcdefghijklmnopqrstuvwxy",
            ],
        );
        assert_eq!(screen(&grid), ["klmnopqrst", "uvwxy", ""]);
        grid.resize(20, 3, Reflow::ScrollbackOnly);
        assert_eq!(
            scrollback(&grid),
            ["0123456789ABCDEFGHIJ", "KLMNO", "one", "abcdefghij"]
        );
        assert!(grid.scrollback()[3].wrapped());
        assert_eq!(screen(&grid), ["klmnopqrst", "uvwxy", ""]);
        let cursor = grid.cursor();
        assert_eq!((cursor.row, cursor.col), (2, 0));
    }

    #[test]
    fn term_grid_damages_only_the_rows_that_change() {
        let mut grid = Grid::new(10, 3, 100);
        assert_eq!(grid.take_damage(), [0, 1, 2]);
        assert!(grid.take_damage().is_empty());
        grid.goto(1, 0);
        grid.print("x");
        assert_eq!(grid.take_damage(), [1]);
    }

    #[test]
    fn term_grid_cell_takes_at_most_eight_bytes() {
        assert!(std::mem::size_of::<crate::term::grid::Cell>() <= 8);
    }

    #[test]
    fn term_grid_full_style_table_drops_the_styles_no_cell_uses() {
        let mut grid = Grid::new(10, 2, 0);
        let color = |n: u32| Color::Rgb((n >> 16) as u8, (n >> 8) as u8, n as u8);
        for n in 0..70_000 {
            grid.set_style(CellStyle {
                fg: color(n),
                ..CellStyle::default()
            });
            grid.print("x");
        }
        let shown: Vec<Color> = (0..2)
            .flat_map(|row| grid.row(row).cells().to_vec())
            .map(|cell| grid.style(cell.style()).fg)
            .collect();
        let written: Vec<Color> = (69_980..70_000).map(color).collect();
        assert_eq!(shown, written);
    }

    #[test]
    fn term_grid_counts_the_cells_of_a_character_as_the_screen_does() {
        for c in (' '..=char::MAX).filter(|c| !c.is_control()) {
            assert_eq!(
                crate::term::grid::char_cells(c),
                crate::ui::width::char_cells(c),
                "{c:?}"
            );
        }
    }
}
