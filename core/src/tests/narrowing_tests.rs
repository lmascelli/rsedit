//! Narrowing: the part of a buffer that is accessible, what moves inside it,
//! what is refused outside it, `save-restriction', and how a window draws a
//! narrowed buffer.
//!
//! Design: `doc/architettura-editor.typ, <restrizione>`.
#[cfg(test)]
mod tests {
    use crate::buffer::{BufferTrait, VirtualTextTable, gap_buffer::GapBuffer};
    use crate::editor::{EditorState, create_global_env};
    use crate::input::{KeyModifiers, MouseButton, MouseEvent, MouseKind, parse_key_sequence};
    use crate::tests::shipped::module_source;
    use crate::ui::layout::Layout;
    use crate::ui::visual_lines::{VisualLines, VisualPoint};
    use crate::ui::{Face, RenderableWindowView, Visibility};
    use risp::{Env, EvalError, LispExp, Parser, eval};
    use std::sync::Arc;

    type Ctx = EditorState<GapBuffer>;

    const W: usize = 80;
    const H: usize = 24;

    /// Six lines: each is "line N", so line N starts at offset 7 * N.
    const SIX: &str = "line 0\nline 1\nline 2\nline 3\nline 4\nline 5\n";

    fn eval_str(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> Result<LispExp<Ctx>, EvalError<Ctx>> {
        let ast = Parser::new(&format!("(progn {src})"))
            .next()
            .expect("test source must parse");
        eval(&ast, env.clone(), ctx)
    }

    fn run(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> LispExp<Ctx> {
        eval_str(src, env, ctx).unwrap_or_else(|why| panic!("evaluating {src}: {why:?}"))
    }

    fn number(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> usize {
        match run(src, env, ctx) {
            LispExp::Number(n) => n as usize,
            other => panic!("{src} answered {other:?}, not a number"),
        }
    }

    fn string(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> String {
        match run(src, env, ctx) {
            LispExp::String(s) => s.to_string(),
            other => panic!("{src} answered {other:?}, not a string"),
        }
    }

    /// Returns an editor whose *scratch* holds TEXT, point at the top, with
    /// the shipped Lisp that defines `save-restriction' and the keys.
    fn editor(text: &str) -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        env.set_variable("frame-width".into(), LispExp::number(W as f64));
        env.set_variable("frame-height".into(), LispExp::number(H as f64));
        for module in [
            "commands",
            "debug",
            "common-keymaps",
            "display-line-numbers",
            "visual-line",
        ] {
            eval_str(&module_source(module), &env, &ctx).expect("loading the shipped lisp");
        }
        ctx.with_buffer_mut("*scratch*", |b| {
            b.text = GapBuffer::from(text);
            b.text.cursor_move(0, 0);
            b.is_modified = false;
        });
        (ctx, env)
    }

    fn text(ctx: &Ctx) -> String {
        ctx.with_buffer("*scratch*", |b| b.text.to_string())
            .expect("*scratch*")
    }

    fn point(ctx: &Ctx) -> usize {
        ctx.with_buffer("*scratch*", |b| b.text.cursor_pos_1d())
            .expect("*scratch*")
    }

    fn press(keys: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        for key in parse_key_sequence(keys).unwrap_or_else(|| panic!("{keys} does not parse")) {
            ctx.handle_key_event(key, env);
        }
    }

    /// Returns the window showing *scratch*, in a freshly composed frame.
    fn view(ctx: &Ctx, env: &Arc<Env<Ctx>>) -> RenderableWindowView {
        ctx.snapshot(env, W, H)
            .views
            .into_iter()
            .find(|v| v.buffer_name == "*scratch*")
            .expect("*scratch* must be on screen")
    }

    /// A hundred lines, "line 0" to "line 99".
    fn hundred() -> String {
        (0..100).map(|n| format!("line {n}\n")).collect()
    }

    /// Narrows *scratch* to its lines FROM up to TO, counted from zero, TO
    /// left out.
    fn narrow_lines(from: usize, to: usize, env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        run(
            &format!(
                "(narrow-to-region (line-column-to-position {} 0) \
                 (line-column-to-position {} 0))",
                from + 1,
                to + 1
            ),
            env,
            ctx,
        );
    }

    fn click(ctx: &Ctx, env: &Arc<Env<Ctx>>, column: u16, row: u16) {
        ctx.handle_mouse_event(
            MouseEvent {
                kind: MouseKind::Down(MouseButton::Left),
                column,
                row,
                modifiers: KeyModifiers::default(),
            },
            env,
        );
    }

    /// Returns the rows of VIEW with text on them, trailing blanks cut.
    fn shown(view: &RenderableWindowView) -> Vec<String> {
        let mut rows: Vec<String> = view
            .lines
            .iter()
            .map(|row| row.trim_end().to_string())
            .collect();
        while rows.last().is_some_and(String::is_empty) {
            rows.pop();
        }
        rows
    }

    // ---------------- the accessible part ----------------

    #[test]
    fn narrowing_moves_point_min_and_point_max_and_keeps_positions() {
        let (ctx, env) = editor(SIX);
        run("(narrow-to-region 14 28)", &env, &ctx);
        assert_eq!(number("(point-min)", &env, &ctx), 14);
        assert_eq!(number("(point-max)", &env, &ctx), 28);
        assert_eq!(string("(buffer-string)", &env, &ctx), "line 2\nline 3\n");
        assert!(run("(buffer-narrowed-p)", &env, &ctx).is_truthy());
        // Point was at 0, outside: it went to the nearer end.
        assert_eq!(point(&ctx), 14);
        // Positions are still counted from the start of the whole text.
        run("(forward-char 2)", &env, &ctx);
        assert_eq!(number("(point)", &env, &ctx), 16);
    }

    #[test]
    fn the_ends_may_come_in_either_order() {
        let (ctx, env) = editor(SIX);
        run("(narrow-to-region 28 14)", &env, &ctx);
        assert_eq!(
            (
                number("(point-min)", &env, &ctx),
                number("(point-max)", &env, &ctx)
            ),
            (14, 28)
        );
    }

    #[test]
    fn widening_makes_everything_accessible_again() {
        let (ctx, env) = editor(SIX);
        run("(narrow-to-region 14 28) (widen)", &env, &ctx);
        assert_eq!(number("(point-min)", &env, &ctx), 0);
        assert_eq!(number("(point-max)", &env, &ctx), SIX.chars().count());
        assert!(!run("(buffer-narrowed-p)", &env, &ctx).is_truthy());
        assert_eq!(string("(buffer-string)", &env, &ctx), SIX);
    }

    #[test]
    fn a_restriction_over_the_whole_text_is_not_narrowed() {
        let (ctx, env) = editor(SIX);
        run("(narrow-to-region (point-min) (point-max))", &env, &ctx);
        assert!(!run("(buffer-narrowed-p)", &env, &ctx).is_truthy());
    }

    #[test]
    fn substrings_are_kept_within_the_accessible_part() {
        let (ctx, env) = editor(SIX);
        run("(narrow-to-region 14 28)", &env, &ctx);
        assert_eq!(string("(buffer-substring 0 18)", &env, &ctx), "line");
        assert_eq!(string("(buffer-substring 25 100)", &env, &ctx), " 3\n");
    }

    // ---------------- point stays inside ----------------

    #[test]
    fn motion_stops_at_the_ends_of_the_accessible_part() {
        let (ctx, env) = editor(SIX);
        run("(narrow-to-region 14 28)", &env, &ctx);
        run("(end-of-buffer)", &env, &ctx);
        assert_eq!(point(&ctx), 28);
        run("(forward-char 5)", &env, &ctx);
        assert_eq!(point(&ctx), 28, "forward-char stops at point-max");
        run("(beginning-of-buffer)", &env, &ctx);
        assert_eq!(point(&ctx), 14);
        run("(backward-char 3)", &env, &ctx);
        assert_eq!(point(&ctx), 14, "backward-char stops at point-min");
        run("(previous-line)", &env, &ctx);
        assert_eq!(point(&ctx), 14, "previous-line stays on the first line");
        run("(next-line 10)", &env, &ctx);
        assert_eq!(point(&ctx), 28, "next-line stops at the end");
        run("(goto-line 1)", &env, &ctx);
        assert_eq!(point(&ctx), 14, "goto-line lands on the nearer end");
    }

    #[test]
    fn goto_char_goes_to_the_nearer_end_and_says_where() {
        let (ctx, env) = editor(SIX);
        run("(narrow-to-region 14 28)", &env, &ctx);
        assert_eq!(number("(goto-char 3)", &env, &ctx), 14);
        assert_eq!(number("(goto-char 40)", &env, &ctx), 28);
        assert_eq!(number("(goto-char 20)", &env, &ctx), 20);
    }

    #[test]
    fn a_narrowing_in_the_middle_of_a_line_bounds_its_ends() {
        let (ctx, env) = editor(SIX);
        run("(narrow-to-region 16 25)", &env, &ctx);
        run("(beginning-of-line)", &env, &ctx);
        assert_eq!(point(&ctx), 16, "the line starts before point-min");
        run("(goto-char 22) (end-of-line)", &env, &ctx);
        assert_eq!(point(&ctx), 25, "the line ends after point-max");
    }

    #[test]
    fn mark_whole_buffer_marks_the_accessible_part() {
        let (ctx, env) = editor(SIX);
        run("(narrow-to-region 14 28) (mark-whole-buffer)", &env, &ctx);
        assert_eq!(point(&ctx), 14);
        assert_eq!(number("(mark)", &env, &ctx), 28);
    }

    // ---------------- edits ----------------

    #[test]
    fn text_inserted_at_either_end_goes_inside() {
        let (ctx, env) = editor(SIX);
        run("(narrow-to-region 14 28)", &env, &ctx);
        run("(goto-char (point-max)) (insert \"END\")", &env, &ctx);
        run("(goto-char (point-min)) (insert \"START\")", &env, &ctx);
        assert_eq!(
            string("(buffer-string)", &env, &ctx),
            "STARTline 2\nline 3\nEND"
        );
        assert_eq!(number("(point-min)", &env, &ctx), 14);
        assert_eq!(number("(point-max)", &env, &ctx), 36);
    }

    #[test]
    fn deleting_inside_moves_the_end_back() {
        let (ctx, env) = editor(SIX);
        run("(narrow-to-region 14 28) (delete-region 14 21)", &env, &ctx);
        assert_eq!(string("(buffer-string)", &env, &ctx), "line 3\n");
        assert_eq!(number("(point-max)", &env, &ctx), 21);
        run("(widen)", &env, &ctx);
        assert_eq!(text(&ctx), "line 0\nline 1\nline 3\nline 4\nline 5\n");
    }

    #[test]
    fn an_edit_outside_the_accessible_part_is_refused() {
        let (ctx, env) = editor(SIX);
        run("(narrow-to-region 14 28)", &env, &ctx);
        // Said by the command that made it, once it is over: see the next
        // test.
        assert!(!run("(delete-region 0 7)", &env, &ctx).is_truthy());
        assert_eq!(text(&ctx), SIX, "nothing outside changes");
        assert!(!run("(delete-region 20 35)", &env, &ctx).is_truthy());
        assert_eq!(
            text(&ctx),
            SIX,
            "a range that reaches outside is refused whole"
        );
        run("(goto-char 14)", &env, &ctx);
        assert!(
            eval_str("(insert \"no\")", &env, &ctx).is_ok(),
            "an insertion at point-min is inside"
        );
    }

    #[test]
    fn a_refused_key_says_why_once_the_command_is_over() {
        let (ctx, env) = editor(SIX);
        run("(narrow-to-region 14 28) (goto-char 28)", &env, &ctx);
        // C-d at point-max would delete the newline after it, outside.
        press("C-d", &env, &ctx);
        assert_eq!(text(&ctx), SIX);
        assert!(
            ctx.get_echo_message()
                .contains("outside the accessible portion"),
            "said: {:?}",
            ctx.get_echo_message()
        );
    }

    #[test]
    fn a_transcript_is_still_written_past_a_narrowing() {
        let (ctx, env) = editor(SIX);
        run("(narrow-to-region 14 28)", &env, &ctx);
        assert!(ctx.append_to_buffer("*scratch*", "line 6\n"));
        assert_eq!(text(&ctx), format!("{SIX}line 6\n"));
        assert_eq!(
            (
                number("(point-min)", &env, &ctx),
                number("(point-max)", &env, &ctx)
            ),
            (14, 28),
            "the restriction is as it was"
        );
    }

    #[test]
    fn text_appended_at_the_end_of_a_narrowing_to_the_end_goes_inside() {
        let (ctx, env) = editor(SIX);
        run("(narrow-to-region 35 (point-max))", &env, &ctx);
        assert!(ctx.append_to_buffer("*scratch*", "line 6\n"));
        assert_eq!(string("(buffer-string)", &env, &ctx), "line 5\nline 6\n");
    }

    #[test]
    fn undo_outside_the_accessible_part_is_refused() {
        let (ctx, env) = editor(SIX);
        press("x", &env, &ctx);
        assert_eq!(text(&ctx), format!("x{SIX}"));
        run("(narrow-to-region 15 29)", &env, &ctx);
        press("C-/", &env, &ctx);
        assert_eq!(text(&ctx), format!("x{SIX}"), "the x is outside: kept");
        assert!(
            ctx.get_echo_message()
                .contains("outside the accessible portion"),
            "said: {:?}",
            ctx.get_echo_message()
        );
        run("(widen)", &env, &ctx);
        press("C-/", &env, &ctx);
        assert_eq!(text(&ctx), SIX, "widened, the same undo goes through");
    }

    #[test]
    fn undo_inside_the_accessible_part_goes_through() {
        let (ctx, env) = editor(SIX);
        run("(narrow-to-region 14 28) (goto-char 21)", &env, &ctx);
        press("x", &env, &ctx);
        assert_eq!(string("(buffer-string)", &env, &ctx), "line 2\nxline 3\n");
        press("C-/", &env, &ctx);
        assert_eq!(text(&ctx), SIX);
        assert_eq!(number("(point-max)", &env, &ctx), 28);
    }

    #[test]
    fn clearing_a_narrowed_buffer_widens_it_first() {
        let (ctx, env) = editor(SIX);
        run("(narrow-to-region 14 28) (clear-buffer)", &env, &ctx);
        assert_eq!(text(&ctx), "");
        assert!(!run("(buffer-narrowed-p)", &env, &ctx).is_truthy());
    }

    #[test]
    fn reading_the_text_again_widens() {
        let (ctx, env) = editor(SIX);
        run("(narrow-to-region 14 28)", &env, &ctx);
        ctx.with_buffer_mut("*scratch*", |b| b.adopt_text("short\n"));
        assert!(!run("(buffer-narrowed-p)", &env, &ctx).is_truthy());
        assert_eq!(string("(buffer-string)", &env, &ctx), "short\n");
    }

    // ---------------- save-restriction ----------------

    #[test]
    fn save_restriction_puts_the_narrowing_back() {
        let (ctx, env) = editor(SIX);
        run("(narrow-to-region 14 28)", &env, &ctx);
        let whole = string("(save-restriction (widen) (buffer-string))", &env, &ctx);
        assert_eq!(whole, SIX, "BODY saw everything, and its value is answered");
        assert_eq!(
            (
                number("(point-min)", &env, &ctx),
                number("(point-max)", &env, &ctx)
            ),
            (14, 28)
        );
    }

    #[test]
    fn save_restriction_follows_the_edits_of_its_body() {
        let (ctx, env) = editor(SIX);
        run("(narrow-to-region 14 28)", &env, &ctx);
        run(
            "(save-restriction (widen) (goto-char 0) (insert \"abc\") \
             (goto-char 31) (insert \"!\"))",
            &env,
            &ctx,
        );
        assert_eq!(
            string("(buffer-string)", &env, &ctx),
            "line 2\nline 3\n!",
            "inserted before it moved it on; at its end, went inside"
        );
    }

    #[test]
    fn save_restriction_puts_it_back_after_an_error() {
        let (ctx, env) = editor(SIX);
        run("(narrow-to-region 14 28)", &env, &ctx);
        assert!(eval_str("(save-restriction (widen) (error \"boom\"))", &env, &ctx).is_err());
        assert_eq!(number("(point-min)", &env, &ctx), 14);
        assert_eq!(number("(point-max)", &env, &ctx), 28);
    }

    #[test]
    fn save_restriction_widens_a_buffer_that_was_not_narrowed() {
        let (ctx, env) = editor(SIX);
        run("(save-restriction (narrow-to-region 14 28))", &env, &ctx);
        assert!(!run("(buffer-narrowed-p)", &env, &ctx).is_truthy());
    }

    // ---------------- keys and the status line ----------------

    #[test]
    fn the_keys_narrow_to_the_region_and_widen() {
        let (ctx, env) = editor(SIX);
        run("(goto-char 14) (set-mark) (goto-char 28)", &env, &ctx);
        press("C-x n n", &env, &ctx);
        assert_eq!(string("(buffer-string)", &env, &ctx), "line 2\nline 3\n");
        assert!(
            !run("(use-region-p)", &env, &ctx).is_truthy(),
            "the region is done with"
        );
        press("C-x n w", &env, &ctx);
        assert_eq!(string("(buffer-string)", &env, &ctx), SIX);
    }

    #[test]
    fn the_status_line_says_narrow() {
        let (ctx, env) = editor(SIX);
        let before = view(&ctx, &env).mode_line.expect("a status line");
        assert!(!before.contains("Narrow"), "{before:?}");
        run("(narrow-to-region 14 28)", &env, &ctx);
        let after = view(&ctx, &env).mode_line.expect("a status line");
        assert!(after.contains("Narrow"), "{after:?}");
        assert!(
            after.contains("All"),
            "all of the narrowed part is shown: {after:?}"
        );
    }

    // ---------------- drawing ----------------

    #[test]
    fn a_window_shows_only_the_accessible_lines() {
        let (ctx, env) = editor(SIX);
        run("(narrow-to-region 14 28)", &env, &ctx);
        assert_eq!(shown(&view(&ctx, &env)), vec!["line 2", "line 3"]);
    }

    #[test]
    fn a_window_widened_again_shows_everything() {
        let (ctx, env) = editor(SIX);
        run("(narrow-to-region 14 28)", &env, &ctx);
        view(&ctx, &env);
        run("(widen) (goto-char 0)", &env, &ctx);
        assert_eq!(shown(&view(&ctx, &env)).len(), 6);
    }

    #[test]
    fn the_ends_of_a_narrowing_inside_lines_are_cut() {
        let (ctx, env) = editor(SIX);
        run("(narrow-to-region 19 31)", &env, &ctx);
        // 19 is the "2" of line 2; 31 is after the "lin" of line 4.
        assert_eq!(shown(&view(&ctx, &env)), vec!["2", "line 3", "lin"]);
    }

    #[test]
    fn the_cursor_is_drawn_where_point_is_in_a_cut_line() {
        let (ctx, env) = editor(SIX);
        run("(narrow-to-region 19 31) (goto-char 19)", &env, &ctx);
        assert_eq!(view(&ctx, &env).cursor_rel_pos, Some((0, 0)));
        run("(goto-char 31)", &env, &ctx);
        assert_eq!(view(&ctx, &env).cursor_rel_pos, Some((3, 2)));
    }

    #[test]
    fn a_window_starts_at_the_first_line_of_a_narrowing_further_down() {
        let (ctx, env) = editor(&hundred());
        view(&ctx, &env);
        narrow_lines(40, 80, &env, &ctx);
        let rows = shown(&view(&ctx, &env));
        assert_eq!(rows.first().map(String::as_str), Some("line 40"));
        assert_eq!(view(&ctx, &env).cursor_rel_pos, Some((0, 0)));
    }

    #[test]
    fn the_view_follows_point_to_the_end_of_a_narrowing_and_draws_nothing_past_it() {
        let (ctx, env) = editor(&hundred());
        narrow_lines(40, 80, &env, &ctx);
        run("(end-of-buffer)", &env, &ctx);
        let drawn = view(&ctx, &env);
        let rows = shown(&drawn);
        assert_eq!(rows.last().map(String::as_str), Some("line 79"));
        assert!(
            !rows.iter().any(|row| row.contains("line 80")),
            "nothing past point-max: {rows:?}"
        );
        // Point is at the start of the empty line after "line 79".
        let (_, row) = drawn.cursor_rel_pos.expect("a cursor");
        assert_eq!(rows.get(row - 1).map(String::as_str), Some("line 79"));
    }

    #[test]
    fn a_screenful_scrolls_within_the_narrowing() {
        let (ctx, env) = editor(&hundred());
        narrow_lines(40, 80, &env, &ctx);
        view(&ctx, &env);
        press("C-v", &env, &ctx);
        let first = shown(&view(&ctx, &env)).remove(0);
        let number: usize = first["line ".len()..].parse().expect("a line");
        assert!((41..80).contains(&number), "scrolled to {first:?}");
        for _ in 0..5 {
            press("C-v", &env, &ctx);
        }
        let rows = shown(&view(&ctx, &env));
        assert!(
            rows.iter().all(|row| {
                let n: usize = row["line ".len()..].parse().unwrap_or(0);
                (40..80).contains(&n)
            }),
            "only the narrowing's lines: {rows:?}"
        );
        for _ in 0..10 {
            press("M-v", &env, &ctx);
        }
        assert_eq!(shown(&view(&ctx, &env)).remove(0), "line 40");
    }

    #[test]
    fn recentering_near_the_start_of_a_narrowing_stays_inside_it() {
        let (ctx, env) = editor(&hundred());
        narrow_lines(40, 80, &env, &ctx);
        run("(next-line 2)", &env, &ctx);
        view(&ctx, &env);
        press("C-l", &env, &ctx);
        assert_eq!(shown(&view(&ctx, &env)).remove(0), "line 40");
    }

    #[test]
    fn line_numbers_count_from_the_start_of_the_buffer_and_stop_at_the_end() {
        let (ctx, env) = editor(SIX);
        run("(display-line-numbers-mode 1)", &env, &ctx);
        run("(narrow-to-region 14 28)", &env, &ctx);
        let drawn = view(&ctx, &env);
        let numbers: Vec<String> = drawn
            .gutter
            .iter()
            .map(|cell| cell.text.trim().to_string())
            .collect();
        assert_eq!(&numbers[..3], &["3", "4", "5"]);
        assert!(
            numbers[3..].iter().all(String::is_empty),
            "no numbers past the end: {numbers:?}"
        );
    }

    #[test]
    fn a_click_on_a_cut_line_lands_on_the_character_under_it() {
        let (ctx, env) = editor(SIX);
        run("(narrow-to-region 19 31) (goto-char 25)", &env, &ctx);
        run("(setq mouse-mode t)", &env, &ctx);
        view(&ctx, &env);
        click(&ctx, &env, 0, 0);
        assert_eq!(
            point(&ctx),
            19,
            "the first cell of the first row is point-min"
        );
        click(&ctx, &env, 20, 2);
        assert_eq!(point(&ctx), 31, "past the end of the last row is point-max");
    }

    #[test]
    fn a_wrapped_window_draws_only_the_narrowing() {
        let (ctx, env) = editor(SIX);
        run("(visual-line-mode 1) (narrow-to-region 19 31)", &env, &ctx);
        assert_eq!(shown(&view(&ctx, &env)), vec!["2", "line 3", "lin"]);
        run("(goto-char 31)", &env, &ctx);
        assert_eq!(view(&ctx, &env).cursor_rel_pos, Some((3, 2)));
        run("(previous-line 5)", &env, &ctx);
        assert!(point(&ctx) >= 19, "the motion stays inside");
    }

    #[test]
    fn a_wrapped_long_line_is_cut_then_wrapped() {
        let long = format!("{}\nnext\n", "word ".repeat(40));
        let (ctx, env) = editor(&long);
        // From the 11th word of the long line, to the end of "next".
        run("(visual-line-mode 1) (narrow-to-region 50 205)", &env, &ctx);
        let rows = shown(&view(&ctx, &env));
        assert!(rows[0].starts_with("word word"), "{rows:?}");
        assert_eq!(rows.last().map(String::as_str), Some("next"));
        let words: usize = rows.iter().map(|row| row.matches("word").count()).sum();
        assert_eq!(words, 30, "the 30 words after the cut, wrapped: {rows:?}");
    }

    #[test]
    fn the_region_is_not_drawn_past_the_end_of_a_narrowing() {
        let (ctx, env) = editor(SIX);
        run("(narrow-to-region 14 24)", &env, &ctx);
        run("(goto-char 14) (set-mark) (goto-char 24)", &env, &ctx);
        let drawn = view(&ctx, &env);
        assert!(
            drawn
                .highlights
                .iter()
                .all(|h| h.row != 1 || h.end_col <= 3),
            "nothing drawn past point-max: {:?}",
            drawn.highlights
        );
    }

    // ---------------- the lines a window draws ----------------

    /// Ten lines, "0" to "9", for the visibility's own arithmetic.
    fn ten() -> GapBuffer {
        GapBuffer::from("0\n1\n2\n3\n4\n5\n6\n7\n8\n9")
    }

    #[test]
    fn a_whole_buffer_draws_every_line_as_it_always_did() {
        let lines = Visibility::whole(10);
        assert!(lines.is_whole());
        assert_eq!(lines.count(), 10);
        assert_eq!((lines.rank(7), lines.line_at(7)), (7, 7));
        let text = ten();
        let vt = VirtualTextTable::default();
        assert_eq!(
            Layout::compose_shown(&text, &vt, &lines, 3, 4, 4),
            Layout::compose(&text, &vt, 3, 4, 4)
        );
    }

    /// Returns RANGES as runs of hidden lines with no placeholder.
    fn runs<const N: usize>(
        ranges: [std::ops::Range<usize>; N],
    ) -> Vec<(std::ops::Range<usize>, std::sync::Arc<str>)> {
        ranges
            .into_iter()
            .map(|range| (range, std::sync::Arc::from("")))
            .collect()
    }

    #[test]
    fn hidden_runs_are_skipped_and_ranked_around() {
        // Lines 3 to 5 and 7 hidden, as two folds would hide them.
        let lines = Visibility::whole(10).hiding(runs([3..6, 7..8]));
        assert!(!lines.is_whole());
        assert_eq!(lines.count(), 6);
        let shown: Vec<usize> = lines.lines_from(0).collect();
        assert_eq!(shown, vec![0, 1, 2, 6, 8, 9]);
        assert_eq!(lines.next_shown(4), Some(6));
        assert_eq!(lines.previous_shown(4), Some(2));
        assert_eq!(lines.rank(6), 3);
        assert_eq!(lines.rank(4), 3, "a hidden line ranks as the next drawn");
        for (rank, line) in shown.iter().enumerate() {
            assert_eq!(lines.line_at(rank), *line);
            assert_eq!(lines.rank(*line), rank);
        }
        assert_eq!(lines.line_at(50), 9, "past the end, the last line");
    }

    #[test]
    fn runs_never_hide_the_first_line_and_overlapping_runs_merge() {
        let lines = Visibility::whole(10).hiding(runs([0..3, 2..5, 8..10]));
        let shown: Vec<usize> = lines.lines_from(0).collect();
        assert_eq!(shown, vec![0, 5, 6, 7], "the last line can be folded away");
        assert_eq!(lines.line_at(50), 7);
        assert_eq!(lines.previous_shown(9), Some(7));
    }

    #[test]
    fn rows_are_composed_only_for_the_lines_drawn() {
        let text = ten();
        let vt = VirtualTextTable::default();
        let lines = Visibility::whole(10).hiding(runs([3..6]));
        let layout = Layout::compose_shown(&text, &vt, &lines, 1, 4, 4);
        let drawn: Vec<(usize, &str)> = layout
            .rows()
            .iter()
            .map(|row| (row.line, row.text.as_str()))
            .collect();
        assert_eq!(drawn, vec![(1, "1"), (2, "2"), (6, "6"), (7, "7")]);
        assert_eq!(layout.row_of_line(6).map(|(index, _)| index), Some(2));
    }

    #[test]
    fn wrapped_rows_cross_hidden_lines() {
        let text = ten();
        let vt = VirtualTextTable::default();
        let visual =
            VisualLines::new(&text, &vt, 10, 4).within(Visibility::whole(10).hiding(runs([3..6])));
        let from = VisualPoint { line: 2, row: 0 };
        assert_eq!(visual.advance(from, 1), VisualPoint { line: 6, row: 0 });
        assert_eq!(
            visual.advance(VisualPoint { line: 6, row: 0 }, -1),
            VisualPoint { line: 2, row: 0 }
        );
        let drawn: Vec<usize> = visual
            .compose(from, 3)
            .rows()
            .iter()
            .map(|row| row.line)
            .collect();
        assert_eq!(drawn, vec![2, 6, 7]);
        assert_eq!(
            visual.normalize(VisualPoint { line: 4, row: 0 }),
            VisualPoint { line: 6, row: 0 },
            "a view left on a hidden line starts at the next drawn"
        );
    }

    // ---------------- searching ----------------

    /// Four lines of "needle", each starting at 7 * N.
    const NEEDLES: &str = "needle\nneedle\nneedle\nneedle\n";

    fn echo(ctx: &Ctx, env: &Arc<Env<Ctx>>) -> String {
        ctx.snapshot(env, W, H).echo_message
    }

    fn type_text(text: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        for c in text.chars() {
            ctx.handle_key_event(
                crate::input::KeyEvent::new(crate::input::KeyCode::Char(c)),
                env,
            );
        }
    }

    #[test]
    fn an_incremental_search_stays_inside_the_part_and_counts_its_matches() {
        let (ctx, env) = editor(NEEDLES);
        narrow_lines(1, 3, &env, &ctx);
        run("(isearch-forward)", &env, &ctx);
        type_text("needle", &env, &ctx);
        assert_eq!(point(&ctx), 13);
        assert!(echo(&ctx, &env).starts_with("1/2 "), "{}", echo(&ctx, &env));
        press("C-s", &env, &ctx);
        assert_eq!(point(&ctx), 20);
        press("C-s", &env, &ctx);
        assert_eq!(point(&ctx), 20, "the line after the part is not found");
        assert!(echo(&ctx, &env).contains("No match"), "{}", echo(&ctx, &env));
        press("C-s", &env, &ctx);
        assert_eq!(
            point(&ctx),
            13,
            "round to the top of the part, not of the buffer"
        );
        assert!(
            echo(&ctx, &env).starts_with("1/2 Wrapped"),
            "{}",
            echo(&ctx, &env)
        );
    }

    #[test]
    fn a_search_backward_stops_at_the_start_of_the_part() {
        let (ctx, env) = editor(NEEDLES);
        narrow_lines(1, 3, &env, &ctx);
        run("(goto-char (point-max))", &env, &ctx);
        run("(isearch-backward)", &env, &ctx);
        type_text("needle", &env, &ctx);
        assert_eq!(point(&ctx), 14);
        press("C-r", &env, &ctx);
        assert_eq!(point(&ctx), 7);
        press("C-r", &env, &ctx);
        assert_eq!(point(&ctx), 7);
        assert!(echo(&ctx, &env).contains("No match"), "{}", echo(&ctx, &env));
        press("C-r", &env, &ctx);
        assert_eq!(point(&ctx), 14, "round to the end of the part");
    }

    #[test]
    fn a_match_across_the_end_of_the_part_is_not_drawn() {
        let (ctx, env) = editor("needle needle\n");
        // "needle nee": the second needle starts inside and ends outside,
        // where the search cannot go.
        run("(narrow-to-region 0 10)", &env, &ctx);
        run("(isearch-forward)", &env, &ctx);
        type_text("needle", &env, &ctx);
        let lazy = Face::LAZY_HIGHLIGHT;
        let drawn = view(&ctx, &env);
        let spans: Vec<(usize, usize)> = drawn
            .highlights
            .iter()
            .filter(|h| h.face == lazy)
            .map(|h| (h.start_col, h.end_col))
            .collect();
        assert_eq!(spans, vec![(0, 6)], "{:?}", drawn.highlights);
    }

    #[test]
    fn scan_buffer_finds_the_part_and_numbers_lines_from_the_top() {
        let (ctx, env) = editor("abc needle def needle\nneedle\n");
        // From "c needle" to "def n": the second needle runs past the end.
        run("(narrow-to-region 2 16)", &env, &ctx);
        assert_eq!(
            run("(nth 1 (scan-buffer \"needle\"))", &env, &ctx),
            run(
                "(list (list \"buffer\" \"*scratch*\" 1 4 4 \"abc needle def needle\" 4 10))",
                &env,
                &ctx
            ),
            "the whole line, and the column from where it starts"
        );
        run("(widen) (narrow-to-region 22 29)", &env, &ctx);
        assert_eq!(
            number("(nth 2 (car (nth 1 (scan-buffer \"needle\"))))", &env, &ctx),
            2,
            "the line is the buffer's second"
        );
    }

    #[test]
    fn occur_lists_the_lines_of_the_part() {
        let (ctx, env) = editor(NEEDLES);
        narrow_lines(1, 3, &env, &ctx);
        run("(occur--scan \"needle\")", &env, &ctx);
        let listing = ctx
            .with_buffer("*Occur*", |buf| buf.text.to_string())
            .expect("*Occur*");
        assert!(listing.contains("*scratch*:2: needle"), "{listing}");
        assert!(listing.contains("*scratch*:3: needle"), "{listing}");
        assert!(listing.contains("--- 2 matches ---"), "{listing}");
    }

    #[test]
    fn a_replacement_changes_the_part_alone() {
        let (ctx, env) = editor("cat\ncat\ncat\ncat\n");
        narrow_lines(1, 3, &env, &ctx);
        run("(goto-char (point-min))", &env, &ctx);
        run("(replace-string \"cat\" \"dog\")", &env, &ctx);
        assert_eq!(text(&ctx), "cat\ndog\ndog\ncat\n");
    }

    #[test]
    fn a_replacement_in_a_region_reaching_outside_keeps_to_the_part() {
        let (ctx, env) = editor("cat\ncat\ncat\ncat\n");
        narrow_lines(1, 3, &env, &ctx);
        // A mark left from before the narrowing, made active again, as
        // C-x C-x makes it: the region reaches the top of the buffer.
        ctx.with_buffer_mut("*scratch*", |buf| {
            let mut mark = crate::buffer::Mark::new(0);
            mark.active = true;
            buf.mark = Some(mark);
            buf.text.cursor_move(3, 0);
        });
        run("(replace-string \"cat\" \"dog\")", &env, &ctx);
        assert_eq!(text(&ctx), "cat\ndog\ndog\ncat\n");
        assert!(
            !ctx.snapshot(&env, W, H)
                .echo_message
                .contains("outside the accessible"),
            "nothing outside was tried"
        );
    }

    #[test]
    fn a_part_scanned_keeps_its_limit_whatever_lies_outside_it() {
        use crate::text::search::{Part, Pattern};
        // "x" at 0, 2, 4, 6, 8 and 10; the part is 3 to 9.
        let text = GapBuffer::from("x x x x x x\nx\n");
        let part = Part::of(&text, 3, 9);
        let pattern = Pattern::new("x", false, false).expect("a pattern");
        let scan = pattern.scan_part(&part, 2);
        let starts: Vec<usize> = scan.found.iter().map(|found| found.start).collect();
        assert_eq!(starts, vec![4, 6]);
        assert!(scan.truncated, "8 is left");
        let scan = pattern.scan_part(&part, 3);
        assert_eq!(scan.found.len(), 3);
        assert!(!scan.truncated);
        assert_eq!(scan.found[0].line_text, "x x x x x x");
        assert_eq!(
            pattern.starts_part(&part, 10, || true),
            Some((vec![4, 6, 8], false))
        );
        assert_eq!(
            pattern.starts_part(&part, 2, || true),
            Some((vec![4, 6], true))
        );
    }

    // ---------------- a definition, a page ----------------

    /// Returns an editor whose *scratch* holds TEXT in MODE, point at AT,
    /// with indentation and the file of MODE loaded, when it has one.
    fn editor_in(mode: &str, text: &str, at: usize) -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = editor(text);
        if mode != "fundamental-mode" {
            for module in ["indent", mode] {
                eval_str(&module_source(module), &env, &ctx).expect("loading the shipped lisp");
            }
        }
        ctx.with_buffer_mut("*scratch*", |b| {
            b.current_mode = mode.into();
            let (line, column) = b.text.cursor_1d_to_2d(at);
            b.text.cursor_move(line, column);
        });
        (ctx, env)
    }

    /// Returns what (narrow-to-defun) leaves accessible, with point at AT,
    /// in a buffer in MODE that holds TEXT.
    fn defun_at(mode: &str, text: &str, at: usize) -> String {
        let (ctx, env) = editor_in(mode, text, at);
        run("(narrow-to-defun)", &env, &ctx);
        string("(buffer-string)", &env, &ctx)
    }

    const FORMS: &str = "(defun a ()\n  (b (c)))\n\n(defun d ()\n  e)\n";

    #[test]
    fn narrow_to_defun_takes_the_outermost_list_around_point() {
        let inside = FORMS.find("(c)").expect("(c)") + 1;
        assert_eq!(
            defun_at("fundamental-mode", FORMS, inside),
            "(defun a ()\n  (b (c)))\n"
        );
        // The first line, before the opener: still the first form.
        assert_eq!(
            defun_at("fundamental-mode", FORMS, 0),
            "(defun a ()\n  (b (c)))\n"
        );
    }

    #[test]
    fn narrow_to_defun_keeps_point_and_reads_the_whole_buffer() {
        let inside = FORMS.find("(c)").expect("(c)") + 1;
        let (ctx, env) = editor_in("fundamental-mode", FORMS, inside);
        // Narrowed to the second line alone, which no form fits in.
        run("(narrow-to-region 12 23)", &env, &ctx);
        assert_eq!(string("(buffer-string)", &env, &ctx), "  (b (c)))\n");
        run("(narrow-to-defun)", &env, &ctx);
        assert_eq!(
            string("(buffer-string)", &env, &ctx),
            "(defun a ()\n  (b (c)))\n"
        );
        assert_eq!(point(&ctx), inside, "point inside stays where it was");
    }

    #[test]
    fn between_two_definitions_the_next_and_after_the_last_the_last() {
        let blank = FORMS.find("\n\n").expect("a blank line") + 1;
        assert_eq!(
            defun_at("fundamental-mode", FORMS, blank),
            "(defun d ()\n  e)\n"
        );
        let text = format!("{FORMS}\n\n");
        assert_eq!(
            defun_at("fundamental-mode", &text, text.len()),
            "(defun d ()\n  e)\n"
        );
    }

    #[test]
    fn narrow_to_defun_says_so_when_there_is_none() {
        let (ctx, env) = editor_in("fundamental-mode", "plain words\nand more\n", 3);
        let why = eval_str("(narrow-to-defun)", &env, &ctx).expect_err("nothing to narrow to");
        assert!(format!("{why:?}").contains("No definition here"), "{why:?}");
        assert_eq!(run("(buffer-narrowed-p)", &env, &ctx), LispExp::nil());
    }

    const RUST: &str = "impl Foo {
    fn a(
        x: i32,
    ) -> i32 {
        if x > 0 {
            1
        } else {
            2
        }
    }

    fn b() {}
}
";

    #[test]
    fn in_rust_the_innermost_item_its_signature_and_its_else_included() {
        let a = "    fn a(
        x: i32,
    ) -> i32 {
        if x > 0 {
            1
        } else {
            2
        }
    }
";
        let in_else = RUST.find("2\n").expect("the else branch");
        assert_eq!(defun_at("rust-mode", RUST, in_else), a);
        let in_signature = RUST.find("x: i32").expect("the parameters");
        assert_eq!(defun_at("rust-mode", RUST, in_signature), a);
        let on_b = RUST.find("fn b").expect("fn b");
        assert_eq!(defun_at("rust-mode", RUST, on_b), "    fn b() {}\n");
        // Between the two methods, inside the impl: the impl.
        let between = RUST.find("\n\n").expect("a blank line") + 1;
        assert_eq!(defun_at("rust-mode", RUST, between), RUST);
    }

    const PYTHON: &str = "class A:
    def f(self):
        return 1

    def g(self):
        pass
x = 1
";

    #[test]
    fn in_python_the_innermost_def_or_class_by_its_indentation() {
        let in_f = PYTHON.find("return").expect("return");
        assert_eq!(
            defun_at("python-mode", PYTHON, in_f),
            "    def f(self):\n        return 1\n"
        );
        let in_class = PYTHON.find("\n\n").expect("a blank line") + 1;
        assert_eq!(
            defun_at("python-mode", PYTHON, in_class),
            &PYTHON[..PYTHON.find("x = 1").expect("x")]
        );
        // A statement after the last definition: the last.
        let after = PYTHON.find("x = 1").expect("x");
        assert_eq!(defun_at("python-mode", PYTHON, after), &PYTHON[..after]);
    }

    #[test]
    fn in_markdown_the_innermost_section_up_to_the_next_heading() {
        let text = "# A\ntext\n## B\nb text\n\n# C\nc\n";
        let in_b = text.find("b text").expect("b text");
        assert_eq!(defun_at("markdown-mode", text, in_b), "## B\nb text\n\n");
        let in_a = text.find("text").expect("text");
        assert_eq!(
            defun_at("markdown-mode", text, in_a),
            "# A\ntext\n## B\nb text\n\n"
        );
    }

    #[test]
    fn a_mode_says_what_a_definition_starts_with() {
        // Indented blocks, of which only those that start with "def ".
        let text = "x:\n  y\ndef f:\n  if g:\n    h\n";
        let (ctx, env) = editor_in("fundamental-mode", text, text.find('h').expect("h"));
        run(
            "(put 'fundamental-mode 'fold-method 'indentation) \
             (put 'fundamental-mode 'defun-start \"def \")",
            &env,
            &ctx,
        );
        run("(narrow-to-defun)", &env, &ctx);
        assert_eq!(
            string("(buffer-string)", &env, &ctx),
            "def f:\n  if g:\n    h\n"
        );
    }

    const ATTRIBUTES: &str = "mod m {
    #[test]
    #[cfg(
        unix
    )]
    fn a() {
        b();
    }
}
";

    #[test]
    fn a_definition_takes_the_attributes_above_it() {
        let a = &ATTRIBUTES[ATTRIBUTES.find("    #[test]").expect("the attribute")
            ..ATTRIBUTES.rfind('}').expect("the mod's end")];
        let in_body = ATTRIBUTES.find("b()").expect("the body");
        assert_eq!(defun_at("rust-mode", ATTRIBUTES, in_body), a);
        // On an attribute: the function it belongs to, not the mod.
        let on_attribute = ATTRIBUTES.find("unix").expect("the attribute's list");
        assert_eq!(defun_at("rust-mode", ATTRIBUTES, on_attribute), a);
    }

    #[test]
    fn a_python_definition_takes_its_decorators() {
        let text = "class A:\n    @property\n    def f(self):\n        return 1\n";
        let in_f = text.find("return").expect("return");
        assert_eq!(
            defun_at("python-mode", text, in_f),
            "    @property\n    def f(self):\n        return 1\n"
        );
    }

    const COMMENTED: &str = "// The file.

/// Doc.
/* More,
 * and more. */
fn a() {}
";

    #[test]
    fn the_comments_above_a_definition_when_asked_for() {
        let at = COMMENTED.find("fn a").expect("fn a");
        assert_eq!(defun_at("rust-mode", COMMENTED, at), "fn a() {}\n");
        let commented = "/// Doc.\n/* More,\n * and more. */\nfn a() {}\n";
        let (ctx, env) = editor_in("rust-mode", COMMENTED, at);
        run("(narrow-to-defun t)", &env, &ctx);
        assert_eq!(string("(buffer-string)", &env, &ctx), commented);
        // Or with the variable set, up to the blank line.
        let (ctx, env) = editor_in("rust-mode", COMMENTED, at);
        run(
            "(setq narrow-to-defun-include-comments t) (narrow-to-defun)",
            &env,
            &ctx,
        );
        assert_eq!(string("(buffer-string)", &env, &ctx), commented);
    }

    const MATLAB: &str = "function y = f(x)
    if x > 0
        y = 1;
    end
end

function z = g()
    z = 2;
end
";

    #[test]
    fn a_matlab_function_takes_its_end() {
        let f = &MATLAB[..MATLAB.find("\n\n").expect("a blank line") + 1];
        let in_if = MATLAB.find("y = 1").expect("y = 1");
        assert_eq!(defun_at("matlab-mode", MATLAB, in_if), f);
        // On f's own end: f, not the function after it.
        let on_end = MATLAB.find("end\n\n").expect("f's end");
        assert_eq!(defun_at("matlab-mode", MATLAB, on_end), f);
        let in_g = MATLAB.find("z = 2").expect("z = 2");
        assert_eq!(
            defun_at("matlab-mode", MATLAB, in_g),
            "function z = g()\n    z = 2;\nend\n"
        );
    }

    /// Three pages, the second's delimiter alone on its line.
    const PAGES: &str = "page 0\n\x0cpage 1\nmore\n\x0c\npage 2\n";

    /// Returns what (narrow-to-page ARG) leaves accessible with point at AT.
    fn page_at(at: usize, arg: &str) -> String {
        let (ctx, env) = editor_in("fundamental-mode", PAGES, at);
        run(&format!("(narrow-to-page {arg})"), &env, &ctx);
        string("(buffer-string)", &env, &ctx)
    }

    #[test]
    fn narrow_to_page_takes_the_page_point_is_on_without_its_delimiters() {
        assert_eq!(page_at(0, ""), "page 0\n");
        assert_eq!(
            page_at(PAGES.find("more").expect("more"), ""),
            "page 1\nmore\n"
        );
        // After a delimiter alone on its line, the page starts on the next.
        assert_eq!(page_at(PAGES.len(), ""), "page 2\n");
    }

    #[test]
    fn narrow_to_page_with_an_argument_counts_pages_from_point() {
        assert_eq!(page_at(0, "1"), "page 1\nmore\n");
        assert_eq!(page_at(PAGES.len(), "-2"), "page 0\n");
        assert_eq!(page_at(0, "10"), "page 2\n", "no further than the last");
        assert_eq!(page_at(PAGES.len(), "-10"), "page 0\n");
    }

    #[test]
    fn a_page_without_delimiters_is_the_whole_buffer_and_the_delimiter_can_change() {
        let (ctx, env) = editor_in("fundamental-mode", SIX, 0);
        run("(narrow-to-page)", &env, &ctx);
        assert_eq!(string("(buffer-string)", &env, &ctx), SIX);
        run(
            "(widen) (setq page-delimiter \"^line [24]\") (goto-char 21) (narrow-to-page)",
            &env,
            &ctx,
        );
        assert_eq!(string("(buffer-string)", &env, &ctx), "line 3\n");
        // The match is left out, and the rest of its line kept.
        run(
            "(widen) (setq page-delimiter \"^line\") (goto-char 12) (narrow-to-page)",
            &env,
            &ctx,
        );
        assert_eq!(string("(buffer-string)", &env, &ctx), " 1\n");
    }

    /// Returns where (forward-page COUNT) takes point from AT in PAGES.
    fn page_from(at: usize, form: &str) -> usize {
        let (ctx, env) = editor_in("fundamental-mode", PAGES, at);
        run(form, &env, &ctx);
        point(&ctx)
    }

    #[test]
    fn forward_page_goes_past_the_next_delimiter() {
        // The delimiters are at 7 and 20; the text ends at 29.
        assert_eq!(page_from(0, "(forward-page)"), 8);
        assert_eq!(page_from(8, "(forward-page)"), 21);
        assert_eq!(page_from(21, "(forward-page)"), PAGES.len());
        assert_eq!(page_from(0, "(forward-page 2)"), 21);
        assert_eq!(page_from(0, "(backward-page -1)"), 8);
    }

    #[test]
    fn backward_page_goes_to_the_start_of_the_page_then_of_the_one_before() {
        assert_eq!(page_from(25, "(backward-page)"), 21);
        assert_eq!(page_from(21, "(backward-page)"), 8);
        assert_eq!(page_from(8, "(backward-page)"), 0);
        assert_eq!(page_from(25, "(backward-page 2)"), 8);
        assert_eq!(page_from(25, "(forward-page -1)"), 21);
    }

    #[test]
    fn the_pages_stop_at_the_ends_of_a_narrowed_part() {
        let (ctx, env) = editor_in("fundamental-mode", PAGES, 10);
        run("(narrow-to-region 8 20) (forward-page)", &env, &ctx);
        assert_eq!(point(&ctx), 20);
        run("(backward-page)", &env, &ctx);
        assert_eq!(point(&ctx), 8);
    }

    #[test]
    fn mark_page_makes_the_page_the_region() {
        let (ctx, env) = editor_in("fundamental-mode", PAGES, 10);
        run("(mark-page)", &env, &ctx);
        assert_eq!(point(&ctx), 8);
        assert_eq!(number("(region-end)", &env, &ctx), 21);
        assert_eq!(run("(use-region-p)", &env, &ctx), LispExp::t());
        let (ctx, env) = editor_in("fundamental-mode", PAGES, 10);
        run("(mark-page 1)", &env, &ctx);
        assert_eq!(
            (
                number("(region-beginning)", &env, &ctx),
                number("(region-end)", &env, &ctx)
            ),
            (21, PAGES.len())
        );
    }

    #[test]
    fn count_lines_page_says_how_many_lines_and_where_point_is() {
        let (ctx, env) = editor_in("fundamental-mode", PAGES, PAGES.find("more").expect("more"));
        assert_eq!(
            string("(count-lines-page)", &env, &ctx),
            "Page has 2 lines (1 + 1)"
        );
    }

    #[test]
    fn the_keys_of_a_definition_and_a_page() {
        let (ctx, env) = editor_in("fundamental-mode", FORMS, 3);
        press("C-x n d", &env, &ctx);
        assert_eq!(
            string("(buffer-string)", &env, &ctx),
            "(defun a ()\n  (b (c)))\n"
        );
        let (ctx, env) = editor_in("fundamental-mode", PAGES, 0);
        press("C-x n p", &env, &ctx);
        assert_eq!(string("(buffer-string)", &env, &ctx), "page 0\n");
        press("C-u 2 C-x n p", &env, &ctx);
        assert_eq!(string("(buffer-string)", &env, &ctx), "page 2\n");
        let (ctx, env) = editor_in("fundamental-mode", PAGES, 0);
        press("C-x ]", &env, &ctx);
        assert_eq!(point(&ctx), 8);
        press("]", &env, &ctx);
        assert_eq!(point(&ctx), 21, "] goes on");
        press("C-x [", &env, &ctx);
        assert_eq!(point(&ctx), 8);
        press("C-x C-p", &env, &ctx);
        assert_eq!(number("(region-end)", &env, &ctx), 21);
    }

    #[test]
    fn editable_fields_track_unicode_empty_fields_and_protected_gaps() {
        let (ctx, env) = editor("A:one\nB:two");
        run("(set-buffer-editable-ranges '((2 5) (8 11)))", &env, &ctx);
        run(
            "(goto-char 0) (insert \"x\") (delete-region 3 10)",
            &env,
            &ctx,
        );
        assert_eq!(text(&ctx), "A:one\nB:two");
        run(
            "(goto-char 2) (insert \"è\") (goto-char 6) (insert \"!\")",
            &env,
            &ctx,
        );
        assert_eq!(text(&ctx), "A:èone!\nB:two");
        assert!(
            run(
                "(equal (buffer-editable-ranges) '((2 7) (10 13)))",
                &env,
                &ctx
            )
            .is_truthy()
        );
        run("(delete-region 2 7)", &env, &ctx);
        assert!(
            run(
                "(equal (buffer-editable-ranges) '((2 2) (5 8)))",
                &env,
                &ctx
            )
            .is_truthy()
        );
        run("(goto-char 2) (insert \"new\") (clear-buffer)", &env, &ctx);
        assert_eq!(text(&ctx), "A:new\nB:two");
        run(
            "(set-buffer-editable-ranges nil) (clear-buffer)",
            &env,
            &ctx,
        );
        assert_eq!(text(&ctx), "");
    }

    #[test]
    fn editable_fields_validate_before_replacing_and_respect_other_limits() {
        let (ctx, env) = editor("aa-bb");
        run("(set-buffer-editable-ranges '((0 2) (3 5)))", &env, &ctx);
        for bad in [
            "((0 1) (1 3))",
            "((3 2))",
            "((0 7))",
            "((0.2 2))",
            "((0 2) . x)",
            "foo",
        ] {
            assert!(eval_str(&format!("(set-buffer-editable-ranges '{bad})"), &env, &ctx).is_err());
        }
        run(
            "(goto-char 2) (delete-char 1) (narrow-to-region 3 5)",
            &env,
            &ctx,
        );
        ctx.with_current_buffer_mut(|b| assert!(!crate::primitives::edits::insert_text(b, 1, "x")));
        run(
            "(widen) (goto-char 0) (set-buffer-read-only t) (insert \"x\")",
            &env,
            &ctx,
        );
        assert_eq!(text(&ctx), "aa-bb");
        assert!(
            run(
                "(equal (buffer-editable-ranges) '((0 2) (3 5)))",
                &env,
                &ctx
            )
            .is_truthy()
        );
        ctx.with_current_buffer_mut(|b| b.adopt_text("new"));
        assert!(run("(buffer-editable-ranges)", &env, &ctx).is_nil());
    }

    #[test]
    fn editable_fields_preflight_undo_and_redo() {
        let (ctx, env) = editor("a-b");
        run("(set-buffer-editable-ranges '((0 1) (2 3)))", &env, &ctx);
        press("x", &env, &ctx);
        assert_eq!(text(&ctx), "xa-b");
        run("(undo)", &env, &ctx);
        assert_eq!(text(&ctx), "a-b");
        assert!(
            run(
                "(equal (buffer-editable-ranges) '((0 1) (2 3)))",
                &env,
                &ctx
            )
            .is_truthy()
        );
        run("(set-buffer-editable-ranges '((2 3))) (redo)", &env, &ctx);
        assert_eq!(text(&ctx), "a-b");
        run(
            "(set-buffer-editable-ranges '((0 1) (2 3))) (redo)",
            &env,
            &ctx,
        );
        assert_eq!(text(&ctx), "xa-b");
        assert!(
            run(
                "(equal (buffer-editable-ranges) '((0 2) (3 4)))",
                &env,
                &ctx
            )
            .is_truthy()
        );
    }
}
