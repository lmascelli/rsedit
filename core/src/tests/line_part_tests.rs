//! A line longer than [`LONG_LINE`], composed only around what its window
//! shows and point: the same rows, cells and highlights as the line composed
//! whole, wherever the view and point are, with Tabs, wide characters and
//! virtual text before and inside the part; and the frame, the colouring,
//! the narrowing and the click that rest on it.
//!
//! Design: `doc/architettura-editor.typ, <righe-lunghe>`.
#[cfg(test)]
mod tests {
    use crate::buffer::{BufferTrait, VirtualTextTable, gap_buffer::GapBuffer};
    use crate::editor::{EditorState, create_global_env};
    use crate::input::{KeyModifiers, MouseButton, MouseEvent, MouseKind};
    use crate::ui::layout::{BufferHighlight, LONG_LINE, Layout, Sideways, place};
    use crate::ui::{Face, Visibility};
    use risp::{Env, LispExp, Parser, eval};
    use std::sync::Arc;

    type Ctx = EditorState<GapBuffer>;

    const W: usize = 80;
    const H: usize = 24;

    fn run(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> LispExp<Ctx> {
        let ast = Parser::new(&format!("(progn {src})"))
            .next()
            .expect("the test must parse");
        eval(&ast, env.clone(), ctx).unwrap_or_else(|why| panic!("evaluating {src}: {why:?}"))
    }

    /// A line of some 13,000 characters: Tabs, ideograms two cells wide, an
    /// accented letter and plain runs, in a pattern that does not repeat at
    /// any width a test looks through.
    fn mixed_line() -> String {
        let mut line = String::new();
        for i in 0..3000 {
            match i % 7 {
                0 => line.push('\t'),
                3 => line.push('漢'),
                5 => line.push('é'),
                _ => line.push_str("ab"),
            }
            line.push_str(&format!("{}", i % 10));
            line.push_str("xy");
        }
        assert!(line.chars().count() > LONG_LINE);
        line
    }

    /// Two long lines around a short one.
    fn mixed_text() -> GapBuffer {
        let line = mixed_line();
        GapBuffer::from(format!("{line}\nshort\n{line}{line}").as_str())
    }

    /// Virtual text before, inside and at the end of the first line, and on
    /// the third.
    fn some_virtual_text(text: &GapBuffer) -> VirtualTextTable {
        let mut table = VirtualTextTable::default();
        let third = text.cursor_2d_to_1d(2, 0);
        for (at, words) in [
            (3, "<a>"),
            (2000, "<\tb>"),
            (6000, "<漢c>"),
            (text.line_length(0), "<end>"),
            (third + 10_000, "<d>"),
        ] {
            table.insert(at, words, Face::COMMENT, 0, "test");
        }
        table
    }

    /// Returns the cells of LINE composed whole, to look at its far end.
    fn cells_of(text: &GapBuffer, table: &VirtualTextTable, line: usize) -> usize {
        let whole = Layout::compose(text, table, line, 1, 4);
        whole.rows()[0].to_screen(text.line_length(line))
    }

    /// Highlights over LINE of every kind of reach: short ones all along it,
    /// one across all of it, and ones that start or end around POINT.
    fn highlights(line: usize, length: usize) -> Vec<BufferHighlight> {
        let mut highlights: Vec<BufferHighlight> = (0..length)
            .step_by(37)
            .map(|start| BufferHighlight {
                line,
                start,
                end: start + 5,
                face: Face::KEYWORD,
                style: None,
                extend: false,
            })
            .collect();
        highlights.push(BufferHighlight {
            line,
            start: 0,
            end: length + 1,
            face: Face::REGION,
            style: None,
            extend: true,
        });
        highlights
    }

    /// The rows of TEXT from FIRST, HEIGHT of them, composed in part for
    /// VIEW, and composed whole: the same text, indicators, faces, cells,
    /// columns and highlights in the view, and the same cell for point.
    fn assert_same(
        text: &GapBuffer,
        table: &VirtualTextTable,
        (first, height): (usize, usize),
        view: Sideways,
    ) {
        let whole = Layout::compose(text, table, first, height, 4);
        let part = Layout::compose_within(text, table, first, height, 4, Some(&view));
        assert!(part.has_parts(), "a long line is composed in part");
        let (x, w) = (view.scroll_x, view.width);
        let what = format!("view {view:?}");
        assert_eq!(part.visible_text(x, w), whole.visible_text(x, w), "{what}");
        assert_eq!(
            part.truncation_highlights(x, w),
            whole.truncation_highlights(x, w),
            "{what}"
        );
        assert_eq!(
            part.virtual_highlights(x, w),
            whole.virtual_highlights(x, w),
            "{what}"
        );
        for (shown, row) in part.rows().iter().zip(whole.rows()) {
            assert_eq!(shown.truncated(x, w), row.truncated(x, w), "{what}");
            for screen in x..x + w {
                let column = row.to_buffer(screen);
                assert_eq!(shown.to_buffer(screen), column, "cell {screen}, {what}");
                assert_eq!(shown.to_screen(column), row.to_screen(column), "{what}");
                assert_eq!(shown.cells_at(column), row.cells_at(column), "{what}");
            }
            let length = text.line_length(row.line);
            let spans = highlights(row.line, length);
            assert_eq!(
                place(&part, spans.clone(), x, w),
                place(&whole, spans, x, w),
                "line {}, {what}",
                row.line
            );
        }
        if let Some((line, column)) = view.point
            && let (Some((_, shown)), Some((_, row))) =
                (part.row_of_line(line), whole.row_of_line(line))
        {
            assert_eq!(shown.to_screen(column), row.to_screen(column), "{what}");
            assert_eq!(shown.cells_at(column), row.cells_at(column), "{what}");
            assert_eq!(shown.contains(column), row.contains(column), "{what}");
        }
    }

    // ----------------------------------------------------------------
    // The rows
    // ----------------------------------------------------------------

    #[test]
    fn a_long_line_composed_in_part_is_the_line_composed_whole_in_the_view() {
        let text = mixed_text();
        let none = VirtualTextTable::default();
        let end = cells_of(&text, &none, 0);
        for scroll_x in [0, 7, 79, 80, 1000, 4321, end - 81, end - 3, end + 10] {
            for width in [1, 80] {
                for point in [None, Some((0, 0)), Some((0, 5000)), Some((2, 9999))] {
                    let view = Sideways {
                        scroll_x,
                        width,
                        point,
                    };
                    assert_same(&text, &none, (0, 3), view);
                }
            }
        }
    }

    #[test]
    fn point_far_from_the_view_keeps_its_exact_cell() {
        let text = mixed_text();
        let none = VirtualTextTable::default();
        let length = text.line_length(0);
        for point in [1, 3, 2500, length - 1, length] {
            for scroll_x in [0, 6000] {
                let view = Sideways {
                    scroll_x,
                    width: 80,
                    point: Some((0, point)),
                };
                assert_same(&text, &none, (0, 1), view);
            }
        }
    }

    #[test]
    fn virtual_text_before_and_inside_the_part_is_counted_and_drawn() {
        let text = mixed_text();
        let table = some_virtual_text(&text);
        let end = cells_of(&text, &table, 0);
        for scroll_x in [0, 2, 2400, 7500, end - 40] {
            for point in [None, Some((0, 1500)), Some((0, text.line_length(0)))] {
                let view = Sideways {
                    scroll_x,
                    width: 80,
                    point,
                };
                assert_same(&text, &table, (0, 3), view);
            }
        }
    }

    #[test]
    fn a_line_up_to_the_limit_is_composed_whole() {
        let text = GapBuffer::from("x".repeat(LONG_LINE).as_str());
        let view = Sideways {
            scroll_x: 2000,
            width: 80,
            point: None,
        };
        let layout =
            Layout::compose_within(&text, &VirtualTextTable::default(), 0, 1, 4, Some(&view));
        assert!(!layout.has_parts());
        assert_eq!(layout.composed_columns(0), 0..usize::MAX);
    }

    #[test]
    fn the_part_is_a_few_widths_however_long_the_line() {
        let text = GapBuffer::from("y".repeat(1_000_000).as_str());
        let view = Sideways {
            scroll_x: 500_000,
            width: 80,
            point: None,
        };
        let layout =
            Layout::compose_within(&text, &VirtualTextTable::default(), 0, 1, 4, Some(&view));
        let composed = layout.composed_columns(0);
        assert!(
            composed.start <= 500_000 && composed.end >= 500_080,
            "{composed:?}"
        );
        assert!(composed.len() <= 3 * 80 + 1, "{composed:?}");
        assert!(layout.rows()[0].text.chars().count() <= 3 * 80 + 1);
    }

    // ----------------------------------------------------------------
    // A narrowing that starts on the line
    // ----------------------------------------------------------------

    /// An editor showing TEXT in `*scratch*`, point at offset AT.
    fn editor(text: &str, at: usize) -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        env.set_variable("frame-width".into(), LispExp::number(W as f64));
        env.set_variable("frame-height".into(), LispExp::number(H as f64));
        run("(setq mouse-mode t)", &env, &ctx);
        ctx.with_buffer_mut("*scratch*", |b| {
            b.text = GapBuffer::from(text);
            let (line, column) = b.text.cursor_1d_to_2d(at);
            b.text.cursor_move(line, column);
        });
        (ctx, env)
    }

    #[test]
    fn a_narrowing_starting_on_a_long_line_draws_it_from_there() {
        let line = mixed_line();
        let (ctx, env) = editor(&format!("{line}\nshort\n{line}"), 7000);
        run("(narrow-to-region 5000 (- (point-max) 3000))", &env, &ctx);
        ctx.with_buffer("*scratch*", |buf| {
            let shown = Visibility::of(buf);
            let table = some_virtual_text(&buf.text);
            for scroll_x in [0, 50, 2000] {
                let view = Sideways {
                    scroll_x,
                    width: 80,
                    point: Some((0, 7000)),
                };
                let whole = Layout::compose_shown(&buf.text, &table, &shown, 0, 3, 4);
                let part =
                    Layout::compose_shown_within(&buf.text, &table, &shown, 0, 3, 4, Some(&view));
                assert!(part.has_parts());
                assert_eq!(
                    part.visible_text(scroll_x, 80),
                    whole.visible_text(scroll_x, 80),
                    "scrolled to {scroll_x}"
                );
                for (shown_row, row) in part.rows().iter().zip(whole.rows()) {
                    for screen in scroll_x..scroll_x + 80 {
                        assert_eq!(shown_row.to_buffer(screen), row.to_buffer(screen));
                    }
                }
            }
        })
        .expect("*scratch*");
    }

    // ----------------------------------------------------------------
    // The frame
    // ----------------------------------------------------------------

    /// The text of a line of N characters at COLUMN: a digit for each,
    /// marked every thousand, so that what a row shows says where it is.
    fn numbered(n: usize) -> String {
        (0..n)
            .map(|i| {
                if i % 1000 == 0 {
                    '|'
                } else {
                    char::from(b'0' + (i % 10) as u8)
                }
            })
            .collect()
    }

    #[test]
    fn the_frame_shows_point_far_along_a_long_line_where_it_is() {
        let line = numbered(300_000);
        let (ctx, env) = editor(&format!("{line}\nshort"), 250_000);
        let frame = ctx.snapshot(&env, W, H);
        let view = &frame.views[0];
        let (x, y) = view.cursor_rel_pos.expect("a cursor");
        assert_eq!(y, 0);
        let row: Vec<char> = view.lines[0].chars().collect();
        assert_eq!(row[x], '|', "point is on the mark at 250,000: {:?}", view.lines[0]);
        // What the row shows is the line from the column the view starts at.
        let scroll_x = 250_000 - x;
        let expected: String = line.chars().skip(scroll_x + 1).take(W - 2).collect();
        assert_eq!(&view.lines[0][1..W - 1], expected, "between the two `$`");
        assert!(view.lines[0].starts_with('$') && view.lines[0].ends_with('$'));
        assert_eq!(
            view.lines[1].trim_end(),
            "$",
            "the short line is to the left of the view"
        );
    }

    #[test]
    fn moving_point_across_a_long_line_scrolls_the_view_to_it() {
        let line = numbered(100_000);
        let (ctx, env) = editor(&format!("{line}\n"), 10);
        let _ = ctx.snapshot(&env, W, H);
        for at in [60_000, 3_000, 99_999, 0] {
            ctx.with_buffer_mut("*scratch*", |b| b.text.cursor_move(0, at));
            let frame = ctx.snapshot(&env, W, H);
            let view = &frame.views[0];
            let (x, _) = view.cursor_rel_pos.expect("a cursor");
            let drawn: Vec<char> = view.lines[0].chars().collect();
            let expected = line.chars().nth(at).expect("in the line");
            assert_eq!(drawn[x], expected, "point at {at}: {:?}", view.lines[0]);
        }
    }

    #[test]
    fn the_colouring_of_a_long_line_is_drawn_far_along_it() {
        let filler = "x".repeat(50_000);
        let line = format!("{filler} kw {filler} kw {filler}");
        let (ctx, env) = editor(&format!("{line}\n"), 50_001);
        run(
            r#"(make-mode 'toy) (add-syntax-rule 'toy "\\bkw\\b" 'keyword)"#,
            &env,
            &ctx,
        );
        ctx.with_buffer_mut("*scratch*", |b| b.current_mode = "toy".into());
        let keyword = |ctx: &Ctx| {
            let frame = ctx.snapshot(&env, W, H);
            let view = &frame.views[0];
            let (x, _) = view.cursor_rel_pos.expect("a cursor");
            view.highlights
                .iter()
                .filter(|h| h.row == 0 && &*h.face.name() == "keyword")
                .map(|h| (h.start_col, h.end_col, x))
                .collect::<Vec<_>>()
        };
        while ctx.highlight_one_turn().is_some() {}
        let found = keyword(&ctx);
        assert_eq!(found.len(), 1, "{found:?}");
        let (start, end, x) = found[0];
        assert_eq!((start, end), (x, x + 2), "the keyword under point");
    }

    #[test]
    fn trailing_blanks_of_a_long_line_are_found_from_its_end() {
        // The blanks at 20,000 to 20,004, the Tab among them reaching one
        // cell to its stop. Point among them first, for the view to scroll
        // to them, then ten columns before them, so that they are not being
        // typed.
        let line = format!("{}   \t ", "z".repeat(20_000));
        let (ctx, env) = editor(&format!("{line}\nnext\n"), 20_004);
        ctx.with_buffer_mut("*scratch*", |b| {
            b.file_path = Some("/tmp/long.txt".into());
            b.minor_modes.push(crate::buffer::ActiveMinor {
                name: "whitespace-mode".into(),
                lighter: String::new(),
            });
        });
        let _ = ctx.snapshot(&env, W, H);
        ctx.with_buffer_mut("*scratch*", |b| b.text.cursor_move(0, 19_990));
        let frame = ctx.snapshot(&env, W, H);
        let view = &frame.views[0];
        let (x, _) = view.cursor_rel_pos.expect("a cursor");
        let found: Vec<(usize, usize)> = view
            .highlights
            .iter()
            .filter(|h| h.face == Face::TRAILING_WHITESPACE)
            .map(|h| (h.row, h.start_col))
            .collect();
        let ends: Vec<usize> = view
            .highlights
            .iter()
            .filter(|h| h.face == Face::TRAILING_WHITESPACE)
            .map(|h| h.end_col)
            .collect();
        assert_eq!(found, vec![(0, x + 10)]);
        assert_eq!(ends, vec![x + 15]);
    }

    #[test]
    fn a_click_far_along_a_long_line_lands_on_its_column() {
        // Tabs and wide characters all along it, so that a column counted
        // from anywhere but the line's start would land elsewhere.
        let line = mixed_line().repeat(4);
        let (ctx, env) = editor(&format!("{line}\n"), 40_000);
        let frame = ctx.snapshot(&env, W, H);
        let (x, _) = frame.views[0].cursor_rel_pos.expect("a cursor");
        let whole = Layout::compose(
            &GapBuffer::from(line.as_str()),
            &VirtualTextTable::default(),
            0,
            1,
            4,
        );
        let row = &whole.rows()[0];
        let scroll_x = row.to_screen(40_000) - x;
        let expected = row.to_buffer(scroll_x + x - 7);
        assert!(expected < 40_000);
        ctx.handle_mouse_event(
            MouseEvent {
                kind: MouseKind::Down(MouseButton::Left),
                column: (x - 7) as u16,
                row: 0,
                modifiers: KeyModifiers::default(),
            },
            &env,
        );
        let column = ctx.with_buffer("*scratch*", |b| b.text.cursor_pos().1);
        assert_eq!(column, Some(expected));
    }
}
