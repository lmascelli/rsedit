//! Overlays as Lisp reaches them, and as the renderer draws them: a
//! `Highlight` in the right place, over the mode's colouring and under the
//! region. `overlay_tests` checks the table's own rules.
//!
//! Design: `doc/architettura-editor.typ, <mark-overlay>`.
#[cfg(test)]
mod tests {
    use crate::buffer::gap_buffer::GapBuffer;
    use crate::editor::{EditorState, create_global_env};
    use crate::ui::{Face, Highlight, RenderableWindowView};
    use risp::{Env, EvalError, LispExp, Parser, eval};
    use std::sync::Arc;

    type Ctx = EditorState<GapBuffer>;

    fn eval_str(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> Result<LispExp<Ctx>, EvalError<Ctx>> {
        let ast = Parser::new(&format!("(progn {src})"))
            .next()
            .expect("test source must parse");
        eval(&ast, env.clone(), ctx)
    }

    fn run(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> LispExp<Ctx> {
        eval_str(src, env, ctx).unwrap_or_else(|why| panic!("evaluating {src}: {why:?}"))
    }

    fn editor() -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        env.set_variable("frame-width".into(), LispExp::number(80.0));
        env.set_variable("frame-height".into(), LispExp::number(24.0));
        (ctx, env)
    }

    /// An editor whose current buffer breaks its long lines to the window.
    fn wrapping_editor() -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = editor();
        for source in [
            include_str!("../../lisp/base/commands.lisp"),
            include_str!("../../lisp/base/debug.lisp"),
            include_str!("../../lisp/features/visual-line.lisp"),
        ] {
            run(source, &env, &ctx);
        }
        run("(minor-mode-on 'visual-line-mode)", &env, &ctx);
        (ctx, env)
    }

    /// The focused window, WIDTH columns wide, as it would be drawn.
    fn focused(ctx: &Ctx, env: &Arc<Env<Ctx>>, width: usize) -> RenderableWindowView {
        ctx.snapshot(env, width, 24)
            .views
            .into_iter()
            .find(|view| view.is_focused)
            .expect("a focused window")
    }

    /// The highlights the focused window would be drawn with.
    fn highlights(ctx: &Ctx, env: &Arc<Env<Ctx>>) -> Vec<Highlight> {
        focused(ctx, env, 80).highlights
    }

    /// Where VIEW is drawn in the face error: (row, start, end).
    fn errors(view: &RenderableWindowView) -> Vec<(usize, usize, usize)> {
        view.highlights
            .iter()
            .filter(|h| h.face == Face::intern("error"))
            .map(|h| (h.row, h.start_col, h.end_col))
            .collect()
    }

    /// What the gutter of VIEW says on its first ROWS rows.
    fn gutter(view: &RenderableWindowView, rows: usize) -> Vec<&str> {
        view.gutter
            .iter()
            .take(rows)
            .map(|cell| cell.text.as_str())
            .collect()
    }

    // ----------------------------------------------------------------
    // The primitives
    // ----------------------------------------------------------------

    #[test]
    fn an_overlay_can_be_made_and_found_again() {
        let (ctx, env) = editor();
        run(r#"(insert "hello world")"#, &env, &ctx);
        let id = run(r#"(make-overlay 6 11 'error)"#, &env, &ctx);
        assert!(!id.is_nil(), "a handle comes back");
        let found = run("(overlays-at 7)", &env, &ctx);
        assert_eq!(found.iter().count(), 1);
    }

    #[test]
    fn an_overlay_covers_its_start_and_not_its_end() {
        let (ctx, env) = editor();
        run(r#"(insert "hello world")"#, &env, &ctx);
        run(r#"(make-overlay 6 11 'error)"#, &env, &ctx);
        assert_eq!(run("(overlays-at 6)", &env, &ctx).iter().count(), 1);
        assert_eq!(run("(overlays-at 10)", &env, &ctx).iter().count(), 1);
        assert_eq!(run("(overlays-at 11)", &env, &ctx).iter().count(), 0);
        assert_eq!(run("(overlays-at 5)", &env, &ctx).iter().count(), 0);
    }

    #[test]
    fn an_empty_overlay_is_refused() {
        let (ctx, env) = editor();
        run(r#"(insert "hello")"#, &env, &ctx);
        assert!(run("(make-overlay 2 2 'error)", &env, &ctx).is_nil());
    }

    #[test]
    fn the_face_is_remembered() {
        let (ctx, env) = editor();
        run(r#"(insert "hello world")"#, &env, &ctx);
        let id = run(r#"(make-overlay 0 5 'keyword)"#, &env, &ctx);
        let LispExp::Number(id) = id else {
            panic!("expected a handle")
        };
        assert_eq!(
            run(&format!("(overlay-face {id})"), &env, &ctx),
            LispExp::symbol("keyword".to_string())
        );
    }

    #[test]
    fn an_overlay_can_be_deleted_by_handle() {
        let (ctx, env) = editor();
        run(r#"(insert "hello world")"#, &env, &ctx);
        let LispExp::Number(id) = run(r#"(make-overlay 0 5 'error)"#, &env, &ctx) else {
            panic!("expected a handle")
        };
        assert!(!run(&format!("(delete-overlay {id})"), &env, &ctx).is_nil());
        assert_eq!(run("(overlays-at 1)", &env, &ctx).iter().count(), 0);
        // And deleting it again is not a success.
        assert!(run(&format!("(delete-overlay {id})"), &env, &ctx).is_nil());
    }

    #[test]
    fn a_whole_category_can_be_replaced() {
        // What a producer wants: re-running a search forgets its old matches
        // without having kept every handle.
        let (ctx, env) = editor();
        run(r#"(insert "one two three four")"#, &env, &ctx);
        run(
            r#"(make-overlay 0 3 'error 0 'isearch)
               (make-overlay 4 7 'error 0 'isearch)
               (make-overlay 8 13 'error 0 'diagnostics)"#,
            &env,
            &ctx,
        );
        assert_eq!(
            run("(remove-overlays 'isearch)", &env, &ctx),
            LispExp::number(2.0)
        );
        assert_eq!(run("(overlays-at 1)", &env, &ctx).iter().count(), 0);
        assert_eq!(run("(overlays-at 9)", &env, &ctx).iter().count(), 1);
    }

    #[test]
    fn removing_with_no_category_removes_everything() {
        let (ctx, env) = editor();
        run(r#"(insert "one two three")"#, &env, &ctx);
        run(
            r#"(make-overlay 0 3 'error 0 'a) (make-overlay 4 7 'error 0 'b)"#,
            &env,
            &ctx,
        );
        assert_eq!(run("(remove-overlays)", &env, &ctx), LispExp::number(2.0));
    }

    #[test]
    fn removing_within_a_range_leaves_the_rest() {
        let (ctx, env) = editor();
        run(r#"(insert "one two three")"#, &env, &ctx);
        run(
            r#"(make-overlay 0 3 'error 0 'a) (make-overlay 4 7 'error 0 'a)
               (make-overlay 4 7 'error 0 'b)"#,
            &env,
            &ctx,
        );
        assert_eq!(
            run("(remove-overlays 'a 3 5)", &env, &ctx),
            LispExp::number(1.0)
        );
        assert_eq!(run("(overlays-at 1)", &env, &ctx).iter().count(), 1);
        assert_eq!(run("(overlays-at 5)", &env, &ctx).iter().count(), 1);
        assert_eq!(
            run("(remove-overlays nil 5 3)", &env, &ctx),
            LispExp::number(1.0),
            "the two ends in either order, and any category"
        );
        assert!(
            matches!(
                run(
                    "(condition-case nil (remove-overlays 'a 3) (error 'refused))",
                    &env,
                    &ctx
                ),
                LispExp::Symbol(_)
            ),
            "a start without an end"
        );
    }

    #[test]
    fn a_span_past_the_end_is_clamped_rather_than_refused() {
        // A caller working from stale offsets marks something wrong rather
        // than marking past the end, where there is no text to draw over.
        let (ctx, env) = editor();
        run(r#"(insert "short")"#, &env, &ctx);
        assert!(!run("(make-overlay 2 900 'error)", &env, &ctx).is_nil());
        assert_eq!(run("(overlays-at 4)", &env, &ctx).iter().count(), 1);
    }

    #[test]
    fn overlays_at_answers_lowest_priority_first() {
        let (ctx, env) = editor();
        run(r#"(insert "hello world")"#, &env, &ctx);
        let LispExp::Number(high) = run("(make-overlay 0 5 'error 9 'high)", &env, &ctx) else {
            panic!()
        };
        let LispExp::Number(low) = run("(make-overlay 0 5 'keyword 1 'low)", &env, &ctx) else {
            panic!()
        };
        let found: Vec<f64> = run("(overlays-at 2)", &env, &ctx)
            .iter()
            .map(|item| match item {
                LispExp::Number(n) => n,
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(found, vec![low, high], "drawn low first, high on top");
    }

    // ----------------------------------------------------------------
    // Surviving edits, through Lisp
    // ----------------------------------------------------------------

    #[test]
    fn typing_in_front_carries_the_overlay_along() {
        let (ctx, env) = editor();
        run(
            r#"(insert "hello world") (make-overlay 6 11 'error)"#,
            &env,
            &ctx,
        );
        run(r#"(goto-char 0) (insert ">> ")"#, &env, &ctx);
        // Still on "world", which now begins at 9.
        assert_eq!(run("(overlays-at 9)", &env, &ctx).iter().count(), 1);
        assert_eq!(run("(overlays-at 6)", &env, &ctx).iter().count(), 0);
    }

    #[test]
    fn deleting_the_marked_text_removes_the_overlay() {
        let (ctx, env) = editor();
        run(
            r#"(insert "hello world") (make-overlay 6 11 'error)"#,
            &env,
            &ctx,
        );
        run(
            r#"(goto-char 6) (set-mark) (goto-char 11) (kill-region)"#,
            &env,
            &ctx,
        );
        assert_eq!(run("(overlays-at 6)", &env, &ctx).iter().count(), 0);
    }

    // ----------------------------------------------------------------
    // Reaching the screen
    // ----------------------------------------------------------------

    #[test]
    fn an_overlay_becomes_a_highlight_where_the_text_is() {
        let (ctx, env) = editor();
        run(
            r#"(insert "hello world") (make-overlay 6 11 'error)"#,
            &env,
            &ctx,
        );
        let drawn = highlights(&ctx, &env);
        let found = drawn
            .iter()
            .find(|h| h.face == Face::intern("error"))
            .expect("the overlay should be drawn");
        assert_eq!((found.row, found.start_col, found.end_col), (0, 6, 11));
    }

    #[test]
    fn an_overlay_off_screen_is_not_drawn() {
        let (ctx, env) = editor();
        let lines = "line\n".repeat(200);
        run(&format!(r#"(insert "{lines}")"#), &env, &ctx);
        // Well below the 24-row window, which is showing the top.
        run(r#"(goto-char 0) (make-overlay 600 610 'error)"#, &env, &ctx);
        let drawn = highlights(&ctx, &env);
        assert!(
            !drawn.iter().any(|h| h.face == Face::intern("error")),
            "nothing off screen should be drawn"
        );
    }

    #[test]
    fn a_multi_line_overlay_is_drawn_on_each_of_its_rows() {
        let (ctx, env) = editor();
        run(
            r#"(insert "one\ntwo\nthree") (make-overlay 0 13 'error)"#,
            &env,
            &ctx,
        );
        let rows: Vec<usize> = highlights(&ctx, &env)
            .iter()
            .filter(|h| h.face == Face::intern("error"))
            .map(|h| h.row)
            .collect();
        assert_eq!(rows, vec![0, 1, 2]);
    }

    #[test]
    fn the_region_is_drawn_over_an_overlay() {
        // The order rule: syntax, then overlays, then the region. Later
        // entries are drawn over earlier ones.
        let (ctx, env) = editor();
        run(
            r#"(insert "hello world")
               (make-overlay 0 11 'error)
               (goto-char 0) (set-mark) (goto-char 5)"#,
            &env,
            &ctx,
        );
        let drawn = highlights(&ctx, &env);
        let overlay_at = drawn
            .iter()
            .position(|h| h.face == Face::intern("error"))
            .expect("the overlay");
        let region_at = drawn
            .iter()
            .position(|h| h.face == Face::REGION)
            .expect("the region");
        assert!(
            region_at > overlay_at,
            "the selection must be drawn after, and so over, the overlay"
        );
    }

    #[test]
    fn a_buffer_with_no_overlays_produces_no_overlay_highlights() {
        let (ctx, env) = editor();
        run(r#"(insert "hello world")"#, &env, &ctx);
        assert!(highlights(&ctx, &env).is_empty());
    }

    // ----------------------------------------------------------------
    // The face to the window's edge
    // ----------------------------------------------------------------

    #[test]
    fn an_extended_face_goes_to_the_edge_on_the_lines_covered_to_their_end() {
        let (ctx, env) = editor();
        run(r#"(insert "alpha\nbeta\n\ngamma\n")"#, &env, &ctx);
        // From the middle of the first line to the middle of the last.
        run("(make-overlay 2 14 'error nil nil :extend t)", &env, &ctx);
        assert_eq!(
            errors(&focused(&ctx, &env, 80)),
            vec![(0, 2, 80), (1, 0, 80), (2, 0, 80), (3, 0, 2)],
            "the empty line whole, and the last, not covered to its end, as far as it is"
        );
    }

    #[test]
    fn an_extended_face_that_stops_before_the_newline_stops_with_the_text() {
        let (ctx, env) = editor();
        run(r#"(insert "alpha\nbeta\n")"#, &env, &ctx);
        run("(make-overlay 0 5 'error nil nil :extend t)", &env, &ctx);
        assert_eq!(errors(&focused(&ctx, &env, 80)), vec![(0, 0, 5)]);
        run("(remove-overlays)", &env, &ctx);
        // With it, the line whole, and nothing of the next.
        run("(make-overlay 0 6 'error nil nil :extend t)", &env, &ctx);
        assert_eq!(errors(&focused(&ctx, &env, 80)), vec![(0, 0, 80)]);
    }

    #[test]
    fn the_last_line_is_covered_whole_though_it_has_no_newline() {
        let (ctx, env) = editor();
        run(r#"(insert "alpha\nbeta")"#, &env, &ctx);
        run("(make-overlay 6 10 'error nil nil :extend t)", &env, &ctx);
        assert_eq!(errors(&focused(&ctx, &env, 80)), vec![(1, 0, 80)]);
    }

    #[test]
    fn every_row_of_a_wrapped_line_is_extended() {
        let (ctx, env) = wrapping_editor();
        run(
            r#"(insert "one two three four five six\nseven\n")"#,
            &env,
            &ctx,
        );
        run("(make-overlay 0 28 'error nil nil :extend t)", &env, &ctx);
        let view = focused(&ctx, &env, 12);
        let rows = view
            .lines
            .iter()
            .position(|line| line.starts_with("seven"))
            .expect("the second line is shown");
        assert!(rows > 1, "the first line wraps: {:?}", view.lines);
        assert_eq!(
            errors(&view),
            (0..rows).map(|row| (row, 0, 12)).collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_line_scrolled_sideways_is_extended_to_the_edge_it_shows() {
        let (ctx, env) = editor();
        let long = "x".repeat(100);
        run(&format!(r#"(insert "short\n{long}\n")"#), &env, &ctx);
        run("(make-overlay 0 6 'error nil nil :extend t)", &env, &ctx);
        // Point at the end of the long line, which scrolls the view past the
        // end of the short one.
        run("(goto-char 106)", &env, &ctx);
        let view = focused(&ctx, &env, 20);
        assert!(!view.lines[0].contains("short"), "{:?}", view.lines);
        assert_eq!(errors(&view), vec![(0, 0, 20)]);
    }

    // ----------------------------------------------------------------
    // The signs in the margin
    // ----------------------------------------------------------------

    #[test]
    fn a_sign_is_in_the_margin_beside_every_line_covered() {
        let (ctx, env) = editor();
        run(r#"(insert "alpha\nbeta\ngamma\ndelta\n")"#, &env, &ctx);
        run(
            r#"(make-overlay 6 17 'error nil nil :sign "+")"#,
            &env,
            &ctx,
        );
        let view = focused(&ctx, &env, 80);
        assert_eq!(view.gutter_width, 2, "the sign and a space");
        assert_eq!(gutter(&view, 4), ["  ", "+ ", "+ ", "  "]);
        // In the overlay's own face, unless it says another.
        assert_eq!(view.gutter[1].signs, [Some(Face::intern("error")), None]);
        assert_eq!(view.gutter[0].signs, [None, None]);
    }

    #[test]
    fn a_sign_can_have_a_face_of_its_own_and_the_text_none() {
        let (ctx, env) = editor();
        run(r#"(insert "alpha\nbeta\n")"#, &env, &ctx);
        let handle = run(
            r#"(make-overlay 0 1 nil nil nil :sign '("|" keyword))"#,
            &env,
            &ctx,
        );
        let view = focused(&ctx, &env, 80);
        assert_eq!(view.gutter[0].text, "| ");
        assert_eq!(view.gutter[0].signs[0], Some(Face::KEYWORD));
        assert!(view.highlights.is_empty(), "{:?}", view.highlights);
        let LispExp::Number(handle) = handle else {
            panic!("a handle comes back");
        };
        assert!(run(&format!("(overlay-face {handle})"), &env, &ctx).is_nil());
    }

    #[test]
    fn of_two_signs_on_a_line_the_higher_priority_shows() {
        let (ctx, env) = editor();
        run(r#"(insert "alpha\nbeta\n")"#, &env, &ctx);
        run(
            r#"(make-overlay 0 5 nil 5 'a :sign "a") (make-overlay 0 5 nil 1 'b :sign "b")"#,
            &env,
            &ctx,
        );
        assert_eq!(gutter(&focused(&ctx, &env, 80), 1), ["a "]);
    }

    #[test]
    fn the_column_goes_with_the_last_sign_unless_the_buffer_keeps_it() {
        let (ctx, env) = editor();
        run(r#"(insert "alpha\n")"#, &env, &ctx);
        assert_eq!(focused(&ctx, &env, 80).gutter_width, 0);
        run(r#"(make-overlay 0 5 nil nil 'mine :sign "a")"#, &env, &ctx);
        assert_eq!(focused(&ctx, &env, 80).gutter_width, 2);
        run("(remove-overlays 'mine)", &env, &ctx);
        assert_eq!(focused(&ctx, &env, 80).gutter_width, 0);
        run("(buffer-put 'sign-column t)", &env, &ctx);
        let view = focused(&ctx, &env, 80);
        assert_eq!((view.gutter_width, gutter(&view, 1)), (2, vec!["  "]));
        run("(buffer-put 'sign-column nil)", &env, &ctx);
        assert_eq!(focused(&ctx, &env, 80).gutter_width, 0);
    }

    #[test]
    fn a_sign_is_on_the_first_row_of_a_wrapped_line() {
        let (ctx, env) = wrapping_editor();
        run(
            r#"(insert "one two three four five six\nseven\n")"#,
            &env,
            &ctx,
        );
        run(r#"(make-overlay 0 28 nil nil nil :sign "+")"#, &env, &ctx);
        let view = focused(&ctx, &env, 14);
        assert_eq!(gutter(&view, 2), ["+ ", "  "], "{:?}", view.lines);
    }

    #[test]
    fn a_window_showing_a_later_part_of_an_overlay_has_its_signs() {
        let (ctx, env) = editor();
        let text = "line\\n".repeat(200);
        run(&format!(r#"(insert "{text}")"#), &env, &ctx);
        run(r#"(make-overlay 0 1000 nil nil nil :sign "+")"#, &env, &ctx);
        run("(goto-char (point-max))", &env, &ctx);
        let view = focused(&ctx, &env, 80);
        assert_eq!(view.gutter[0].text, "+ ");
        // The line after the last newline, which the overlay does not cover.
        let last = view.cursor_rel_pos.expect("the cursor is drawn").1;
        assert_eq!(view.gutter[last - 1].text, "+ ");
        assert_eq!(view.gutter[last].text, "  ");
    }

    #[test]
    fn a_sign_that_is_not_one_cell_is_refused() {
        let (ctx, env) = editor();
        run(r#"(insert "alpha\n")"#, &env, &ctx);
        for sign in ["\"\"", "\"ab\"", "\"\u{65e5}\"", "\"\\n\"", "7", "'(\"a\")"] {
            let made = eval_str(
                &format!("(make-overlay 0 5 'error nil nil :sign {sign})"),
                &env,
                &ctx,
            );
            assert!(made.is_err(), "{sign} is no sign");
        }
        assert!(eval_str("(make-overlay 0 5 'error :colour t)", &env, &ctx).is_err());
        assert_eq!(run("(remove-overlays)", &env, &ctx), LispExp::number(0.0));
    }

    #[test]
    fn a_floating_window_has_no_signs() {
        let (ctx, env) = editor();
        run(
            r#"(make-floating-window "f" 2 2 20 5)
               (with-current-buffer "f" (lambda ()
                 (insert "alpha\n") (make-overlay 0 5 'error nil nil :sign "+")))"#,
            &env,
            &ctx,
        );
        let frame = ctx.snapshot(&env, 80, 24);
        let float = frame
            .views
            .iter()
            .find(|view| view.buffer_name == "f")
            .expect("the float is drawn");
        assert_eq!(float.gutter_width, 0);
        assert_eq!(errors(float), vec![(0, 0, 5)]);
    }
}
