//! A line wider than its window: the `$` at the edge it goes on past, in a
//! face of its own, and point never under it; and the help and the manual,
//! whose long lines wrap instead.
//!
//! Design: `doc/architettura-editor.typ, <righe>`.
#[cfg(test)]
mod tests {
    use crate::buffer::{BufferTrait, VirtualTextTable, gap_buffer::GapBuffer};
    use crate::editor::{EditorState, create_global_env};
    use crate::input::{KeyCode, KeyEvent, KeyModifiers};
    use crate::tests::shipped::module_source;
    use crate::ui::layout::{Layout, TRUNCATION_INDICATOR};
    use crate::ui::visual_lines::{VisualLines, VisualPoint};
    use crate::ui::width::cells;
    use crate::ui::{Face, Highlight, RenderableWindowView};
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

    /// The rows of TEXT, unwrapped.
    fn layout(text: &str) -> Layout {
        Layout::compose(
            &GapBuffer::from(text),
            &VirtualTextTable::default(),
            0,
            text.lines().count().max(1),
            4,
        )
    }

    /// Where the indicators are, as (row, column) pairs.
    fn indicators(highlights: &[Highlight]) -> Vec<(usize, usize)> {
        highlights
            .iter()
            .filter(|h| h.face == Face::TRUNCATION_INDICATOR)
            .map(|h| {
                assert_eq!(h.end_col, h.start_col + 1, "one cell each");
                (h.row, h.start_col)
            })
            .collect()
    }

    // ----------------------------------------------------------------
    // The rows
    // ----------------------------------------------------------------

    #[test]
    fn a_line_going_on_past_the_window_ends_in_the_indicator() {
        let rows = layout("alpha beta gamma\nalpha be\nalpha");
        assert_eq!(
            rows.visible_text(0, 8),
            vec!["alpha b$", "alpha be", "alpha"]
        );
        assert_eq!(indicators(&rows.truncation_highlights(0, 8)), vec![(0, 7)]);
        assert_eq!(TRUNCATION_INDICATOR, '$');
    }

    #[test]
    fn a_view_scrolled_sideways_starts_with_the_indicator_where_there_is_text() {
        let rows = layout("alpha beta gamma\nab\n\nalpha beta");
        assert_eq!(
            rows.visible_text(2, 8),
            vec!["$ha bet$", "$", "", "$ha beta"],
            "past the end of a short line, the text is still to the left; an \
             empty line has none"
        );
        assert_eq!(
            indicators(&rows.truncation_highlights(2, 8)),
            vec![(0, 0), (0, 7), (1, 0), (3, 0)]
        );
    }

    #[test]
    fn a_wide_character_under_the_indicator_leaves_the_row_as_wide_as_the_window() {
        let rows = layout("ab日本\nx日本x");
        let text = rows.visible_text(0, 4);
        assert_eq!(
            text[0], "ab $",
            "the half of 日 short of the edge is a blank"
        );
        assert_eq!(
            rows.visible_text(1, 5)[1],
            "$ 本x",
            "the half of 日 the `$` leaves is a blank"
        );
        assert!(text.iter().all(|row| cells(row) <= 4));
        assert_eq!(cells(&rows.visible_text(0, 5)[0]), 5);
    }

    #[test]
    fn a_window_too_narrow_for_both_indicators_shows_one() {
        let rows = layout("alpha beta");
        assert_eq!(rows.visible_text(1, 1), vec!["$"]);
        assert_eq!(indicators(&rows.truncation_highlights(1, 1)), vec![(0, 0)]);
        assert_eq!(rows.visible_text(1, 0), vec![""]);
        assert!(rows.truncation_highlights(1, 0).is_empty());
    }

    #[test]
    fn a_wrapped_line_has_no_indicator() {
        let text = GapBuffer::from("alpha beta gamma delta");
        let virtual_text = VirtualTextTable::default();
        let visual = VisualLines::new(&text, &virtual_text, 8, 4);
        let rows = visual.compose(VisualPoint::default(), usize::MAX);
        assert!(rows.rows().len() > 1, "it wraps");
        assert!(
            rows.visible_text(0, 8)
                .iter()
                .all(|row| !row.contains(TRUNCATION_INDICATOR))
        );
        assert!(rows.truncation_highlights(0, 8).is_empty());
    }

    // ----------------------------------------------------------------
    // The window
    // ----------------------------------------------------------------

    /// A line of a hundred letters, `a` to `z` and again.
    fn letters() -> String {
        (0..100u8).map(|i| char::from(b'a' + i % 26)).collect()
    }

    /// An editor showing TEXT in `*scratch*`, point at COLUMN of its first
    /// line.
    fn editor(text: &str, column: usize) -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        env.set_variable("frame-width".into(), LispExp::number(W as f64));
        env.set_variable("frame-height".into(), LispExp::number(H as f64));
        ctx.with_buffer_mut("*scratch*", |b| {
            b.text = GapBuffer::from(text);
            b.text.cursor_move(0, column);
        });
        (ctx, env)
    }

    fn view(ctx: &Ctx, env: &Arc<Env<Ctx>>) -> RenderableWindowView {
        ctx.snapshot(env, W, H).views.remove(0)
    }

    fn move_point(ctx: &Ctx, column: usize) {
        ctx.with_buffer_mut("*scratch*", |b| {
            b.text.cursor_move(0, column);
        });
    }

    #[test]
    fn the_window_draws_the_indicator_in_its_last_column_in_its_face() {
        let line = letters();
        let (ctx, env) = editor(&format!("{line}\nshort"), 0);
        let view = view(&ctx, &env);
        assert_eq!(view.lines[0], format!("{}$", &line[..W - 1]));
        assert_eq!(view.lines[1], "short");
        assert_eq!(indicators(&view.highlights), vec![(0, W - 1)]);
    }

    #[test]
    fn point_in_the_last_column_scrolls_the_view_rather_than_hide_under_the_indicator() {
        let line = letters();
        let (ctx, env) = editor(&line, W - 1);
        let view = view(&ctx, &env);
        // Scrolled by one: `$` in the first column, then the line from its
        // third character, point's on the one before last.
        assert_eq!(view.cursor_rel_pos, Some((W - 2, 0)));
        assert_eq!(view.lines[0], format!("${}$", &line[2..W]));
        assert_eq!(&view.lines[0][W - 2..W - 1], &line[W - 1..W]);
    }

    #[test]
    fn point_in_the_first_column_of_a_scrolled_view_scrolls_it_back_by_one_more() {
        let line = letters();
        let (ctx, env) = editor(&line, line.len());
        let end = view(&ctx, &env);
        // At the end of the line: nothing more to the right, all to the left.
        let scroll = line.len() + 1 - W;
        assert_eq!(end.lines[0], format!("${}", &line[scroll + 1..]));
        assert_eq!(end.cursor_rel_pos, Some((W - 1, 0)));
        assert_eq!(indicators(&end.highlights), vec![(0, 0)]);

        // Onto the cell the `$` covers: one further, so that it shows.
        move_point(&ctx, scroll);
        let back = view(&ctx, &env);
        assert_eq!(back.cursor_rel_pos, Some((1, 0)));
        assert_eq!(&back.lines[0][1..2], &line[scroll..scroll + 1]);
        assert!(back.lines[0].starts_with('$'));

        // Near the start, back to none at all.
        move_point(&ctx, 1);
        let start = view(&ctx, &env);
        assert_eq!(start.cursor_rel_pos, Some((1, 0)));
        assert_eq!(start.lines[0], format!("{}$", &line[..W - 1]));
    }

    // ----------------------------------------------------------------
    // The help and the manual
    // ----------------------------------------------------------------

    fn help_editor() -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        env.set_variable("frame-width".into(), LispExp::number(W as f64));
        env.set_variable("frame-height".into(), LispExp::number(H as f64));
        for module in [
            "commands",
            "debug",
            "common-keymaps",
            "indent",
            "minibuffer",
            "completion",
            "visual-line",
            "manpage",
            "help",
        ] {
            run(&module_source(module), &env, &ctx);
        }
        (ctx, env)
    }

    fn press_ctrl(ch: char, ctx: &Ctx, env: &Arc<Env<Ctx>>) {
        ctx.handle_key_event(
            KeyEvent {
                code: KeyCode::Char(ch),
                modifiers: KeyModifiers {
                    ctrl: true,
                    ..KeyModifiers::default()
                },
            },
            env,
        );
    }

    /// TEXT with every run of blanks one space.
    fn words(text: &str) -> String {
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn c_h_k_c_k_shows_the_whole_documentation_in_eighty_columns() {
        let (ctx, env) = help_editor();
        run("(describe-key)", &env, &ctx);
        press_ctrl('k', &ctx, &env);
        assert_eq!(ctx.get_current_buffer_name(), "*Help*");
        assert!(run("(minor-mode-p 'visual-line-mode)", &env, &ctx).is_truthy());

        let page = ctx
            .with_buffer("*Help*", |buf| buf.text.to_string())
            .expect("the help buffer");
        let longest = page.lines().max_by_key(|line| cells(line)).expect("a page");
        assert!(
            cells(longest) > W,
            "a line of the page is wider than the window, or this shows nothing:\n{page}"
        );

        let view = view(&ctx, &env);
        assert_eq!(view.buffer_name, "*Help*");
        assert!(view.lines.iter().all(|row| cells(row) <= W));
        assert!(indicators(&view.highlights).is_empty(), "no row is cut");
        assert!(
            words(&view.lines.join(" ")).contains(&words(longest)),
            "the longest line is drawn whole, over rows of its own:\n{}",
            view.lines.join("\n")
        );
    }

    #[test]
    fn the_help_buffer_turned_back_to_long_lines_stays_so() {
        let (ctx, env) = help_editor();
        run("(describe-key)", &env, &ctx);
        press_ctrl('k', &ctx, &env);
        run("(visual-line-mode 0)", &env, &ctx);
        run("(describe-key)", &env, &ctx);
        press_ctrl('f', &ctx, &env);
        assert_eq!(ctx.get_current_buffer_name(), "*Help*");
        assert!(run("(minor-mode-p 'visual-line-mode)", &env, &ctx).is_nil());
    }

    #[test]
    fn the_manual_buffer_wraps_its_lines() {
        let (ctx, env) = help_editor();
        run(r#"(manpage "windows")"#, &env, &ctx);
        assert_eq!(ctx.get_current_buffer_name(), "*Manual*");
        assert!(run("(minor-mode-p 'visual-line-mode)", &env, &ctx).is_truthy());
    }
}
