//! Virtual text on rows of its own, above a line or below it: what is drawn,
//! which lines the numbers, the signs and the highlights go to, where a click
//! and the cursor go, and that scrolling counts the rows while point passes
//! over them.
//!
//! Design: `doc/architettura-editor.typ, <righe>`.
#[cfg(test)]
mod tests {
    use crate::buffer::{BufferTrait, gap_buffer::GapBuffer};
    use crate::editor::{EditorState, create_global_env};
    use crate::input::{MouseButton, MouseEvent, MouseKind};
    use crate::tests::shipped::module_source;
    use crate::ui::visual_lines::{VisualLines, VisualPoint};
    use crate::ui::{Face, RenderableWindowView};
    use risp::{Env, LispExp, Parser, eval};
    use std::sync::Arc;

    type Ctx = EditorState<GapBuffer>;

    const W: usize = 12;

    /// Returns an editor whose buffer holds TEXT, with point at its start.
    fn editor(text: &str) -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("editor");
        env.set_variable("mouse-mode".into(), LispExp::t());
        for module in [
            "commands",
            "debug",
            "common-keymaps",
            "visual-line",
            "hl-line",
            "display-line-numbers",
        ] {
            run(&module_source(module), &env, &ctx);
        }
        ctx.with_current_buffer_mut(|buf| {
            buf.text = GapBuffer::from(text);
            buf.text.cursor_move(0, 0);
        });
        (ctx, env)
    }

    fn run(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> LispExp<Ctx> {
        let ast = Parser::new(&format!("(progn {src})"))
            .next()
            .expect("the test must parse");
        eval(&ast, env.clone(), ctx).unwrap_or_else(|why| panic!("evaluating {src}: {why:?}"))
    }

    /// Returns the window drawn with ROWS rows of text, WIDTH cells wide.
    fn view_of(ctx: &Ctx, env: &Arc<Env<Ctx>>, width: usize, rows: usize) -> RenderableWindowView {
        // What the echo area says would take rows from the window.
        run(r#"(message "")"#, env, ctx);
        ctx.snapshot(env, width, rows + 2).views.remove(0)
    }

    fn view(ctx: &Ctx, env: &Arc<Env<Ctx>>, rows: usize) -> RenderableWindowView {
        view_of(ctx, env, W, rows)
    }

    fn lines(ctx: &Ctx, env: &Arc<Env<Ctx>>, rows: usize) -> Vec<String> {
        view(ctx, env, rows)
            .lines
            .iter()
            .map(|line| line.trim_end().to_string())
            .collect()
    }

    fn mouse(ctx: &Ctx, env: &Arc<Env<Ctx>>, kind: MouseKind, column: u16, row: u16) {
        ctx.handle_mouse_event(
            MouseEvent {
                kind,
                column,
                row,
                modifiers: Default::default(),
            },
            env,
        );
    }

    fn point(ctx: &Ctx) -> (usize, usize) {
        ctx.with_current_buffer(|buf| buf.text.cursor_pos())
    }

    /// A buffer of three lines, with rows above the second and below it.
    const BESIDE: &str = r#"(make-virtual-text 5 "over\nit" 'error 0 'a :rows 'above)
                            (make-virtual-text 5 "under" 'warning 0 'a :rows 'below)"#;

    // ----------------------------------------------------------------
    // What is drawn
    // ----------------------------------------------------------------

    #[test]
    fn a_row_for_each_line_of_the_text_above_and_below_the_line_it_is_on() {
        let (ctx, env) = editor("one\ntwo\nthree");
        run(BESIDE, &env, &ctx);
        assert_eq!(
            lines(&ctx, &env, 6),
            ["one", "over", "it", "two", "under", "three"]
        );
        assert_eq!(
            ctx.with_current_buffer(|buf| (buf.text.to_string(), buf.is_modified)),
            ("one\ntwo\nthree".to_string(), false),
            "the buffer is what it was"
        );
        run("(clear-virtual-text 'a)", &env, &ctx);
        assert_eq!(lines(&ctx, &env, 6)[..3], ["one", "two", "three"]);
    }

    #[test]
    fn each_row_goes_on_with_the_fill_to_the_windows_edge() {
        let (ctx, env) = editor("one\ntwo");
        run(
            r#"(make-virtual-text 0 "\n" 'shadow 0 'a :rows 'above :fill "/")
               (make-virtual-text 0 "-- a " 'warning 0 'a :rows 'above :fill "ab")
               (make-virtual-text 0 "" 'warning 0 'a :rows 'below :fill "漢")
               (make-virtual-text 0 "x" 'warning 0 'a :rows 'below)"#,
            &env,
            &ctx,
        );
        let drawn = view(&ctx, &env, 7);
        assert_eq!(
            drawn.lines[..6],
            [
                "////////////",
                "////////////",
                "-- a abababa",
                "one",
                "漢漢漢漢漢漢",
                "x"
            ]
        );
        // The face with the fill, and only with it to the edge.
        let faced: Vec<_> = drawn
            .highlights
            .iter()
            .map(|h| (h.row, h.start_col, h.end_col, h.face))
            .collect();
        for (row, end, face) in [
            (0, 12, "shadow"),
            (2, 12, "warning"),
            (4, 12, "warning"),
            (5, 1, "warning"),
        ] {
            assert!(
                faced.contains(&(row, 0, end, Face::intern(face))),
                "{row}: {faced:?}"
            );
        }
    }

    #[test]
    fn several_beside_one_line_are_in_order_of_place_priority_and_age() {
        let (ctx, env) = editor("one\ntwo");
        run(
            r#"(make-virtual-text 5 "late" nil 9 'a :rows 'above)
               (make-virtual-text 4 "low" nil 0 'a :rows 'above)
               (make-virtual-text 4 "high" nil 1 'a :rows 'above)
               (make-virtual-text 4 "low 2" nil 0 'a :rows 'above)"#,
            &env,
            &ctx,
        );
        assert_eq!(
            lines(&ctx, &env, 6),
            ["one", "high", "low", "low 2", "late", "two"]
        );
    }

    #[test]
    fn rows_go_at_the_end_of_a_buffer_and_beside_an_empty_one() {
        let (ctx, env) = editor("one");
        run(
            r#"(make-virtual-text (point-max) "end" nil 0 'a :rows 'below)"#,
            &env,
            &ctx,
        );
        assert_eq!(lines(&ctx, &env, 3)[..2], ["one", "end"]);
        let (ctx, env) = editor("");
        run(
            r#"(make-virtual-text 0 "gone" nil 0 'a :rows 'above)"#,
            &env,
            &ctx,
        );
        assert_eq!(lines(&ctx, &env, 3)[..2], ["gone", ""]);
        assert_eq!(view(&ctx, &env, 3).cursor_rel_pos, Some((0, 1)));
    }

    #[test]
    fn what_is_refused_makes_nothing() {
        let (ctx, env) = editor("one");
        for source in [
            r#"(make-virtual-text 0 "x" nil 0 'a :rows 'beside)"#,
            r#"(make-virtual-text 0 "x" nil 0 'a :rows 1)"#,
            r#"(make-virtual-text 0 "x" nil 0 'a :rows 'above :fill "")"#,
            r#"(make-virtual-text 0 "x" nil 0 'a :rows 'above :fill "a\nb")"#,
            r#"(make-virtual-text 0 "x" nil 0 'a :fill "-")"#,
        ] {
            let ast = Parser::new(source).next().expect("the test must parse");
            assert!(eval(&ast, env.clone(), &ctx).is_err(), "{source}");
        }
        assert!(run("(virtual-text-at 0)", &env, &ctx).is_nil());
        // An empty text in front of a character is nothing; on a row of its
        // own, an empty row.
        assert!(run(r#"(make-virtual-text 0 "")"#, &env, &ctx).is_nil());
        assert!(
            !run(
                r#"(make-virtual-text 0 "" nil 0 'a :rows 'above)"#,
                &env,
                &ctx
            )
            .is_nil()
        );
        assert_eq!(lines(&ctx, &env, 2), ["", "one"]);
    }

    #[test]
    fn what_is_at_a_position_says_which_has_rows() {
        let (ctx, env) = editor("one\ntwo");
        run(
            r#"(make-virtual-text 4 "over" 'error 9 'a :rows 'above)
               (make-virtual-text 4 "in" nil 0 'b)
               (make-virtual-text 4 "under" 'error 0 'a :rows 'below)"#,
            &env,
            &ctx,
        );
        let told = run(
            "(mapcar (lambda (entry) (list (car entry) (nth 4 entry))) (virtual-text-at 4))",
            &env,
            &ctx,
        );
        assert_eq!(
            format!("{told:?}"),
            r#"(("in" nil) ("over" above) ("under" below))"#
        );
        // A handle takes one back, whichever kind it is.
        run(
            "(delete-virtual-text (nth 3 (car (cdr (virtual-text-at 4)))))",
            &env,
            &ctx,
        );
        assert_eq!(lines(&ctx, &env, 3), ["one", "intwo", "under"]);
    }

    // ----------------------------------------------------------------
    // What belongs to the lines and not to the rows between them
    // ----------------------------------------------------------------

    #[test]
    fn numbers_signs_and_highlights_skip_the_rows_between_the_lines() {
        let (ctx, env) = editor("one\ntwo\nthree");
        run(BESIDE, &env, &ctx);
        run(
            r#"(display-line-numbers-mode 1) (hl-line-mode 1)
               (goto-char 4)
               (make-overlay 4 7 'success 0 'b :extend t :sign "!")"#,
            &env,
            &ctx,
        );
        let drawn = view_of(&ctx, &env, 40, 6);
        assert_eq!(drawn.lines[1], "over");
        let gutter: Vec<String> = drawn
            .gutter
            .iter()
            .map(|cell| cell.text.split_whitespace().collect())
            .collect();
        assert_eq!(gutter, ["1", "", "", "!2", "", "3"]);
        for face in [Face::HL_LINE, Face::intern("success")] {
            let rows: Vec<usize> = drawn
                .highlights
                .iter()
                .filter(|h| h.face == face)
                .map(|h| h.row)
                .collect();
            assert_eq!(rows, [3], "{face:?}: only the line's own row");
        }
        assert_eq!(drawn.cursor_rel_pos.map(|(_, row)| row), Some(3));
    }

    #[test]
    fn a_click_beside_a_line_is_on_the_line_and_one_below_all_is_on_the_last() {
        let (ctx, env) = editor("one\ntwo\nthree");
        run(BESIDE, &env, &ctx);
        view(&ctx, &env, 8);
        for (row, column, at) in [
            (0, 1, (0, 1)),
            (1, 2, (1, 2)),
            (2, 0, (1, 0)),
            (3, 1, (1, 1)),
            (4, 2, (1, 2)),
            (5, 4, (2, 4)),
            (7, 0, (2, 5)),
        ] {
            mouse(&ctx, &env, MouseKind::Down(MouseButton::Left), column, row);
            assert_eq!(point(&ctx), at, "row {row}, column {column}");
            mouse(&ctx, &env, MouseKind::Up(MouseButton::Left), column, row);
        }
    }

    #[test]
    fn the_rows_follow_their_line_through_edits_and_undo() {
        let (ctx, env) = editor("one\ntwo\nthree");
        run(
            r#"(make-virtual-text 4 "over" nil 0 'a :rows 'above)"#,
            &env,
            &ctx,
        );
        run(r#"(goto-char 0) (insert "zero\n")"#, &env, &ctx);
        assert_eq!(
            lines(&ctx, &env, 5),
            ["zero", "one", "over", "two", "three"]
        );
        // Typed where they are anchored: they stay above the text they were.
        run(r#"(goto-char 9) (insert "new\n")"#, &env, &ctx);
        assert_eq!(
            lines(&ctx, &env, 6),
            ["zero", "one", "new", "over", "two", "three"]
        );
        // Two lines made one, of which they are above.
        run("(delete-region 8 9)", &env, &ctx);
        assert_eq!(
            lines(&ctx, &env, 5),
            ["zero", "onenew", "over", "two", "three"]
        );
        run("(delete-region 11 12)", &env, &ctx);
        assert_eq!(lines(&ctx, &env, 4), ["zero", "over", "onenewtwo", "three"]);
    }

    // ----------------------------------------------------------------
    // Scrolling and motion
    // ----------------------------------------------------------------

    /// Ten lines, "0" to "9", with five rows, "a" to "e", above the fourth.
    fn ten_lines() -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = editor("0\n1\n2\n3\n4\n5\n6\n7\n8\n9");
        run(
            r#"(make-virtual-text 6 "a\nb\nc\nd\ne" nil 0 'a :rows 'above)"#,
            &env,
            &ctx,
        );
        (ctx, env)
    }

    #[test]
    fn the_wheel_goes_through_the_rows_and_point_stays_on_a_line() {
        let (ctx, env) = ten_lines();
        assert_eq!(lines(&ctx, &env, 4), ["0", "1", "2", "a"]);
        let mut tops = Vec::new();
        for _ in 0..3 {
            mouse(&ctx, &env, MouseKind::ScrollDown, 1, 1);
            tops.push((lines(&ctx, &env, 4), point(&ctx).0));
        }
        assert_eq!(
            tops,
            [
                // No line in sight: point stays on the nearest, the cursor
                // is not drawn.
                (["a", "b", "c", "d"].map(String::from).to_vec(), 0),
                (["d", "e", "3", "4"].map(String::from).to_vec(), 3),
                (["4", "5", "6", "7"].map(String::from).to_vec(), 4),
            ]
        );
        for _ in 0..3 {
            mouse(&ctx, &env, MouseKind::ScrollUp, 1, 1);
        }
        assert_eq!(lines(&ctx, &env, 4), ["0", "1", "2", "a"]);
        assert_eq!(point(&ctx).0, 2, "carried along with the view");
    }

    #[test]
    fn point_passes_over_the_rows_and_the_view_follows_it() {
        let (ctx, env) = ten_lines();
        view(&ctx, &env, 4);
        run("(next-line 2)", &env, &ctx);
        assert_eq!(lines(&ctx, &env, 4), ["0", "1", "2", "a"]);
        run("(next-line 1)", &env, &ctx);
        assert_eq!(point(&ctx).0, 3, "one line, whatever is between");
        let drawn = view(&ctx, &env, 4);
        let (_, row) = drawn.cursor_rel_pos.expect("the cursor is in sight");
        assert_eq!(drawn.lines[row].trim_end(), "3");
        run("(previous-line 1)", &env, &ctx);
        let drawn = view(&ctx, &env, 4);
        let (_, row) = drawn.cursor_rel_pos.expect("the cursor is in sight");
        assert_eq!(drawn.lines[row].trim_end(), "2");
        // By visual rows too, wrapped or not.
        for mode in ["(visual-line-mode 0)", "(visual-line-mode 1)"] {
            run(mode, &env, &ctx);
            run("(goto-char 4) (next-visual-line 1)", &env, &ctx);
            assert_eq!(point(&ctx).0, 3, "{mode}");
            run("(previous-visual-line 1)", &env, &ctx);
            assert_eq!(point(&ctx).0, 2, "{mode}");
        }
    }

    #[test]
    fn screenfuls_and_recentring_count_the_rows() {
        let (ctx, env) = ten_lines();
        view(&ctx, &env, 6);
        // Four rows on, two of the six kept in sight.
        run("(scroll-up-command)", &env, &ctx);
        assert_eq!(lines(&ctx, &env, 6), ["b", "c", "d", "e", "3", "4"]);
        assert_eq!(point(&ctx).0, 3, "on the first line in sight");
        run("(scroll-up-command)", &env, &ctx);
        run("(scroll-up-command)", &env, &ctx);
        assert_eq!(
            lines(&ctx, &env, 6),
            ["4", "5", "6", "7", "8", "9"],
            "and no further than the last line on the last row"
        );
        run("(goto-char 6) (recenter 1.0)", &env, &ctx);
        assert_eq!(lines(&ctx, &env, 6), ["a", "b", "c", "d", "e", "3"]);
    }

    #[test]
    fn a_view_scrolled_sideways_scrolls_the_rows_and_fills_them_to_the_edge() {
        let (ctx, env) = editor("0123456789abcdefghij\nshort");
        run(
            r#"(make-virtual-text 0 "" nil 0 'a :rows 'above :fill "/")
               (make-virtual-text 0 "ABCDEFGHIJKLMNOP" nil 0 'a :rows 'below :fill "/")"#,
            &env,
            &ctx,
        );
        run("(goto-char 14)", &env, &ctx);
        let drawn = view(&ctx, &env, 4);
        assert_eq!(
            drawn.lines,
            ["////////////", "$56789abcde$", "$FGHIJKLMNOP", "$"],
            "the fill has no edges to mark"
        );
        assert_eq!(drawn.cursor_rel_pos, Some((10, 1)));
        run("(goto-char 0)", &env, &ctx);
        assert_eq!(
            view(&ctx, &env, 4).lines,
            ["////////////", "0123456789a$", "ABCDEFGHIJK$", "short"]
        );
    }

    #[test]
    fn wrapped_lines_and_folds_and_narrowing_keep_the_rows_beside_the_lines() {
        let (ctx, env) = editor("one two three four\nfive\nsix\nseven");
        run(
            r#"(make-virtual-text 8 "over" nil 0 'a :rows 'above :fill "-")
               (make-virtual-text 8 "a row longer than the window" nil 0 'a :rows 'below)
               (make-virtual-text 24 "hidden" nil 0 'a :rows 'above)
               (make-virtual-text 28 "last" nil 0 'a :rows 'above)
               (visual-line-mode 1)"#,
            &env,
            &ctx,
        );
        assert_eq!(
            lines(&ctx, &env, 9),
            [
                "over--------",
                "one two",
                "three four",
                "a row longer",
                "five",
                "hidden",
                "six",
                "last",
                "seven"
            ],
            "a row is a row however long: only lines wrap"
        );
        // A line folded away takes the rows beside it along.
        run(
            "(visual-line-mode 0) (close-fold (make-fold 23 27 'b))",
            &env,
            &ctx,
        );
        assert_eq!(
            lines(&ctx, &env, 9),
            [
                "over--------",
                "one two thr$",
                "a row longe$",
                "five...",
                "last",
                "seven"
            ]
        );
        // And so does one outside the part the buffer is narrowed to.
        run("(remove-folds 'b) (narrow-to-region 19 27)", &env, &ctx);
        assert_eq!(lines(&ctx, &env, 9), ["five", "hidden", "six"]);
    }

    #[test]
    fn a_rows_rank_and_the_row_of_a_rank_are_inverse() {
        let (ctx, env) = editor("0\n1\n2\n3\n4\n5");
        run(
            r#"(make-virtual-text 0 "a\nb" nil 0 'a :rows 'above)
               (make-virtual-text 4 "c" nil 0 'a :rows 'above)
               (make-virtual-text 5 "d" nil 0 'a :rows 'below)
               (make-virtual-text 4 "e\nf\ng" nil 0 'a :rows 'below)
               (make-virtual-text (point-max) "h" nil 0 'a :rows 'below)"#,
            &env,
            &ctx,
        );
        view(&ctx, &env, 4);
        for mode in ["(visual-line-mode 0)", "(visual-line-mode 1)"] {
            run(mode, &env, &ctx);
            let win = ctx.windows(|windows| {
                let id = windows.focused();
                windows.root().window(id).cloned().expect("a window")
            });
            ctx.with_current_buffer(|buf| {
                let rows = VisualLines::of(&win, buf, W, 4);
                let total = 6 + 8;
                let mut at = VisualPoint::default();
                for rank in 0..total {
                    assert_eq!(rows.rank(at), rank, "{mode}: {at:?}");
                    assert_eq!(rows.at_rank(rank), at, "{mode}: {rank}");
                    at = rows.advance(at, 1);
                }
                assert_eq!(rows.at_rank(total), rows.end(), "past the last, the last");
                assert_eq!(rows.at_rank(usize::MAX), rows.end());
            });
        }
        // A line folded on several rows counts as one, on its first.
        let (ctx, env) = editor("one two three four\nfive");
        run(
            r#"(make-virtual-text 0 "over" nil 0 'a :rows 'above)
               (make-virtual-text 0 "under" nil 0 'a :rows 'below)
               (visual-line-mode 1)"#,
            &env,
            &ctx,
        );
        view(&ctx, &env, 4);
        let win = ctx.windows(|windows| {
            let id = windows.focused();
            windows.root().window(id).cloned().expect("a window")
        });
        ctx.with_current_buffer(|buf| {
            let rows = VisualLines::of(&win, buf, W, 4);
            let at = |line, row| VisualPoint { line, row };
            let ranks: Vec<usize> = [at(0, 0), at(0, 1), at(0, 2), at(0, 3), at(1, 0)]
                .into_iter()
                .map(|at| rows.rank(at))
                .collect();
            assert_eq!(ranks, [0, 1, 1, 2, 3]);
            let back: Vec<VisualPoint> = (0..4).map(|rank| rows.at_rank(rank)).collect();
            assert_eq!(back, [at(0, 0), at(0, 1), at(0, 3), at(1, 0)]);
        });
    }

    #[test]
    fn thousands_of_rows_beside_one_line_cost_what_the_window_shows() {
        let (ctx, env) = editor("one\ntwo");
        run(
            r#"(make-virtual-text 4 (make-string 200000 "\n") 'shadow 0 'a :rows 'above :fill "/")"#,
            &env,
            &ctx,
        );
        view(&ctx, &env, 20);
        let started = std::time::Instant::now();
        for _ in 0..100 {
            mouse(&ctx, &env, MouseKind::ScrollDown, 1, 1);
            view(&ctx, &env, 20);
        }
        let took = started.elapsed();
        assert_eq!(lines(&ctx, &env, 20)[0], "/".repeat(W));
        // A row composed for each of them would take minutes.
        assert!(took.as_secs() < 20, "{took:?}");
    }
}
