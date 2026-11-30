//! Resizing windows from the keyboard -- `C-x ^`, `C-x }`, `C-x {`, with a
//! count -- sharing the frame out evenly again with `C-x +`, and scrolling
//! the window beside this one with `C-M-v` and `C-M-S-v`. The tests compose
//! a frame first, since a size is only a number once the windows have been
//! laid out.
//!
//! Design: `doc/architettura-editor.typ, <primitive-finestre>`.
#[cfg(test)]
mod tests {
    use crate::buffer::{BufferTrait, gap_buffer::GapBuffer};
    use crate::editor::{EditorState, create_global_env};
    use crate::input::{KeyCode, KeyEvent, KeyModifiers};
    use crate::ui::RenderableWindowView;
    use risp::{Env, EvalError, LispExp, Parser, eval};
    use std::sync::Arc;

    type Ctx = EditorState<GapBuffer>;

    const W: usize = 80;
    const H: usize = 24;
    /// The rows the tiled windows share in an H-row frame: one goes to the
    /// echo area.
    const ROWS: usize = H - 1;
    /// The fewest rows a resize leaves a stacked window, `MIN_DRAGGED_HEIGHT`,
    /// as a drag leaves it: a row of text, and its status line.
    const FLOOR_TEXT_ROWS: usize = 1;
    /// The fewest columns it leaves a window side by side,
    /// `MIN_DRAGGED_WIDTH`.
    const FLOOR_COLUMNS: usize = 4;

    fn eval_str(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> Result<LispExp<Ctx>, EvalError<Ctx>> {
        let ast = Parser::new(&format!("(progn {src})"))
            .next()
            .expect("test source must parse");
        eval(&ast, env.clone(), ctx)
    }

    fn run(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> LispExp<Ctx> {
        eval_str(src, env, ctx).unwrap_or_else(|why| panic!("evaluating {src}: {why:?}"))
    }

    /// An editor with the default keys, showing LINES numbered lines.
    fn editor_showing(lines: usize) -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        env.set_variable("frame-width".into(), LispExp::number(W as f64));
        env.set_variable("frame-height".into(), LispExp::number(H as f64));
        eval_str(
            include_str!("../../lisp/base/common-keymaps.lisp"),
            &env,
            &ctx,
        )
        .expect("common-keymaps.lisp must load");
        let text: String = (0..lines).map(|n| format!("line {n}\n")).collect();
        ctx.with_buffer_mut("*scratch*", |b| {
            b.text = GapBuffer::from(text.as_str());
            b.text.cursor_move(0, 0);
        });
        (ctx, env)
    }

    fn editor() -> (Ctx, Arc<Env<Ctx>>) {
        editor_showing(1)
    }

    /// The tiled windows of a frame composed now, in layout order; the
    /// minibuffer's among them when it is open.
    fn tiled(ctx: &Ctx, env: &Arc<Env<Ctx>>) -> Vec<RenderableWindowView> {
        ctx.snapshot(env, W, H)
            .views
            .into_iter()
            .filter(|v| !v.has_border)
            .collect()
    }

    /// The rows of text each tiled window shows: its height less its status
    /// line, which a strip and the minibuffer do not have.
    fn heights(ctx: &Ctx, env: &Arc<Env<Ctx>>) -> Vec<usize> {
        tiled(ctx, env).iter().map(|v| v.rect.height).collect()
    }

    fn widths(ctx: &Ctx, env: &Arc<Env<Ctx>>) -> Vec<usize> {
        tiled(ctx, env).iter().map(|v| v.rect.width).collect()
    }

    /// The first line each tiled window shows.
    fn tops(ctx: &Ctx, env: &Arc<Env<Ctx>>) -> Vec<String> {
        tiled(ctx, env)
            .iter()
            .map(|v| v.lines.first().cloned().unwrap_or_default())
            .collect()
    }

    fn point_line(ctx: &Ctx) -> usize {
        ctx.with_buffer("*scratch*", |b| b.text.cursor_pos().0)
            .expect("*scratch*")
    }

    fn press(ctx: &Ctx, env: &Arc<Env<Ctx>>, code: KeyCode, modifiers: KeyModifiers) {
        ctx.handle_key_event(KeyEvent { code, modifiers }, env);
    }

    fn plain() -> KeyModifiers {
        KeyModifiers::default()
    }

    fn ctrl() -> KeyModifiers {
        KeyModifiers {
            ctrl: true,
            ..Default::default()
        }
    }

    fn ctrl_alt() -> KeyModifiers {
        KeyModifiers {
            ctrl: true,
            alt: true,
            ..Default::default()
        }
    }

    /// `C-x` and then KEY.
    fn c_x(ctx: &Ctx, env: &Arc<Env<Ctx>>, key: char) {
        press(ctx, env, KeyCode::Char('x'), ctrl());
        press(ctx, env, KeyCode::Char(key), plain());
    }

    /// `C-u` and then the digits of N.
    fn c_u(ctx: &Ctx, env: &Arc<Env<Ctx>>, n: usize) {
        press(ctx, env, KeyCode::Char('u'), ctrl());
        for digit in n.to_string().chars() {
            press(ctx, env, KeyCode::Char(digit), plain());
        }
    }

    /// Two windows one above the other, laid out, the focus in the upper.
    fn two_stacked() -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = editor();
        c_x(&ctx, &env, '2');
        // 12 rows and 11, each less its status line.
        assert_eq!(
            heights(&ctx, &env),
            vec![11, 10],
            "C-x 2 halves {ROWS} rows"
        );
        (ctx, env)
    }

    /// Two windows side by side, laid out, the focus in the left one.
    fn two_side_by_side() -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = editor();
        c_x(&ctx, &env, '3');
        // One column goes to the rule between them.
        assert_eq!(widths(&ctx, &env), vec![40, 39]);
        (ctx, env)
    }

    // ---------------- taller and shorter ----------------

    /// The example the manual page gives.
    #[test]
    fn c_u_3_c_x_caret_makes_the_window_three_rows_taller() {
        let (ctx, env) = two_stacked();
        let focused = ctx.get_focused_window_id();

        c_u(&ctx, &env, 3);
        c_x(&ctx, &env, '^');

        assert_eq!(heights(&ctx, &env), vec![14, 7], "the other gave them up");
        assert_eq!(ctx.get_focused_window_id(), focused, "the focus stays");
        assert_eq!(ctx.prefix_argument(), None, "the count was used up");
    }

    #[test]
    fn without_a_count_c_x_caret_is_one_row() {
        let (ctx, env) = two_stacked();
        c_x(&ctx, &env, '^');
        assert_eq!(heights(&ctx, &env), vec![12, 9]);
    }

    /// The lower window is in the second half of its split, so growing it
    /// moves the boundary up, not down.
    #[test]
    fn the_lower_window_grows_upwards() {
        let (ctx, env) = two_stacked();
        run("(other-window)", &env, &ctx);
        assert_eq!(run("(enlarge-window 2)", &env, &ctx), LispExp::t());
        assert_eq!(heights(&ctx, &env), vec![9, 12]);
    }

    #[test]
    fn a_negative_count_makes_it_shorter() {
        let (ctx, env) = two_stacked();
        run("(enlarge-window -2)", &env, &ctx);
        assert_eq!(heights(&ctx, &env), vec![9, 12]);
    }

    /// Only the nearest split that runs the right way moves: in a window
    /// split side by side above another, the two upper ones grow together.
    #[test]
    fn the_nearest_split_that_divides_that_way_is_the_one_that_moves() {
        let (ctx, env) = editor();
        run("(split-window-below) (split-window-right)", &env, &ctx);
        assert_eq!(heights(&ctx, &env), vec![11, 11, 10]);

        run("(enlarge-window 2)", &env, &ctx);

        assert_eq!(heights(&ctx, &env), vec![13, 13, 8]);
    }

    // ---------------- the floors ----------------

    /// A count bigger than there is room for goes as far as the floor: a row
    /// of text and a status line left to the other window.
    #[test]
    fn growing_stops_at_the_other_windows_floor() {
        let (ctx, env) = two_stacked();
        assert_eq!(run("(enlarge-window 100)", &env, &ctx), LispExp::t());
        assert_eq!(heights(&ctx, &env), vec![ROWS - 3, FLOOR_TEXT_ROWS]);

        // And then it says it cannot, rather than doing nothing in silence.
        assert_eq!(run("(enlarge-window 1)", &env, &ctx), LispExp::nil());
        assert_eq!(ctx.get_echo_message(), "Cannot enlarge selected window");
        assert_eq!(heights(&ctx, &env), vec![ROWS - 3, FLOOR_TEXT_ROWS]);
    }

    #[test]
    fn shrinking_stops_at_its_own_floor() {
        let (ctx, env) = two_stacked();
        run("(enlarge-window -100)", &env, &ctx);
        assert_eq!(heights(&ctx, &env), vec![FLOOR_TEXT_ROWS, ROWS - 3]);
        assert_eq!(run("(enlarge-window -1)", &env, &ctx), LispExp::nil());
        assert_eq!(ctx.get_echo_message(), "Cannot shrink selected window");
    }

    #[test]
    fn a_window_alone_cannot_be_resized() {
        let (ctx, env) = editor();
        let _ = tiled(&ctx, &env);
        assert_eq!(run("(enlarge-window 1)", &env, &ctx), LispExp::nil());
        assert_eq!(ctx.get_echo_message(), "Cannot enlarge selected window");
        assert_eq!(
            run("(enlarge-window-horizontally 1)", &env, &ctx),
            LispExp::nil()
        );
        assert_eq!(heights(&ctx, &env), vec![ROWS - 1]);
    }

    /// Windows one above another have no width to trade.
    #[test]
    fn a_stacked_split_has_no_columns_to_give() {
        let (ctx, env) = two_stacked();
        assert_eq!(
            run("(enlarge-window-horizontally 3)", &env, &ctx),
            LispExp::nil()
        );
        assert_eq!(heights(&ctx, &env), vec![11, 10]);
        assert_eq!(widths(&ctx, &env), vec![W, W]);
    }

    #[test]
    fn a_zero_count_does_nothing_and_says_nothing() {
        let (ctx, env) = two_stacked();
        assert_eq!(run("(enlarge-window 0)", &env, &ctx), LispExp::nil());
        assert_eq!(heights(&ctx, &env), vec![11, 10]);
        assert_ne!(ctx.get_echo_message(), "Cannot shrink selected window");
    }

    /// The minibuffer's height is its prompt's: a window above it grows
    /// only into another window.
    #[test]
    fn the_minibuffer_gives_up_no_rows() {
        let (ctx, env) = editor();
        let window = ctx.get_focused_window_id();
        run(r#"(minibuffer-read "Q: " nil nil nil)"#, &env, &ctx);
        let before = heights(&ctx, &env);
        assert_eq!(before.len(), 2, "the window and the minibuffer");

        assert_eq!(
            run("(enlarge-window 1)", &env, &ctx),
            LispExp::nil(),
            "from the prompt"
        );
        run(&format!("(select-window {})", window.0), &env, &ctx);
        assert_eq!(
            run("(enlarge-window 1)", &env, &ctx),
            LispExp::nil(),
            "from above it"
        );
        assert_eq!(run("(enlarge-window -1)", &env, &ctx), LispExp::nil());

        assert_eq!(heights(&ctx, &env), before);
    }

    #[test]
    fn with_the_minibuffer_open_two_windows_still_trade_rows() {
        let (ctx, env) = two_stacked();
        let upper = ctx.get_focused_window_id();
        run(r#"(minibuffer-read "Q: " nil nil nil)"#, &env, &ctx);
        let before = heights(&ctx, &env);
        let prompt_rows = *before.last().expect("the minibuffer");

        run(&format!("(select-window {})", upper.0), &env, &ctx);
        assert_eq!(run("(enlarge-window 2)", &env, &ctx), LispExp::t());

        let after = heights(&ctx, &env);
        assert_eq!(after[0], before[0] + 2);
        assert_eq!(after[1], before[1] - 2);
        assert_eq!(after[2], prompt_rows, "the minibuffer is as it was");
    }

    // ---------------- wider and narrower ----------------

    #[test]
    fn c_x_braces_move_the_rule_between_windows_side_by_side() {
        let (ctx, env) = two_side_by_side();

        c_u(&ctx, &env, 5);
        c_x(&ctx, &env, '}');
        assert_eq!(widths(&ctx, &env), vec![45, 34]);

        c_x(&ctx, &env, '{');
        assert_eq!(widths(&ctx, &env), vec![44, 35]);

        // And from the right-hand window, the same keys grow it leftwards.
        run("(other-window)", &env, &ctx);
        c_u(&ctx, &env, 4);
        c_x(&ctx, &env, '}');
        assert_eq!(widths(&ctx, &env), vec![40, 39]);
    }

    #[test]
    fn narrowing_stops_at_four_columns() {
        let (ctx, env) = two_side_by_side();
        assert_eq!(
            run("(shrink-window-horizontally 100)", &env, &ctx),
            LispExp::t()
        );
        assert_eq!(
            widths(&ctx, &env),
            vec![FLOOR_COLUMNS, W - 1 - FLOOR_COLUMNS]
        );

        assert_eq!(
            run("(shrink-window-horizontally 1)", &env, &ctx),
            LispExp::nil()
        );
        assert_eq!(ctx.get_echo_message(), "Cannot shrink selected window");
        assert_eq!(widths(&ctx, &env)[0], FLOOR_COLUMNS);
    }

    // ---------------- balancing ----------------

    #[test]
    fn c_x_plus_undoes_a_resize() {
        let (ctx, env) = two_stacked();
        run("(enlarge-window 5)", &env, &ctx);
        assert_eq!(heights(&ctx, &env), vec![16, 5]);

        c_x(&ctx, &env, '+');

        assert_eq!(heights(&ctx, &env), vec![11, 10]);
    }

    /// `C-x 2` twice in the same window halves it, then halves the half:
    /// balanced, the three get a third each, not a half and two quarters.
    #[test]
    fn balancing_counts_windows_not_splits() {
        let (ctx, env) = editor();
        run("(split-window-below) (split-window-below)", &env, &ctx);
        assert_eq!(heights(&ctx, &env), vec![5, 5, 10]);

        assert_eq!(run("(balance-windows)", &env, &ctx), LispExp::t());

        let after = heights(&ctx, &env);
        assert_eq!(after.iter().sum::<usize>(), ROWS - 3, "three status lines");
        let (least, most) = (after.iter().min().unwrap(), after.iter().max().unwrap());
        assert!(most - least <= 1, "within a row of each other: {after:?}");
        assert_eq!(
            run("(balance-windows)", &env, &ctx),
            LispExp::nil(),
            "and once balanced, there is nothing to change"
        );
    }

    /// Columns are shared out among the windows side by side, and a column
    /// of stacked windows counts as one of them.
    #[test]
    fn balancing_shares_columns_among_the_windows_side_by_side() {
        let (ctx, env) = editor();
        run(
            "(split-window-right) (split-window-right) (split-window-below)",
            &env,
            &ctx,
        );
        run("(balance-windows)", &env, &ctx);
        let mut columns: Vec<(isize, usize)> = tiled(&ctx, &env)
            .iter()
            .map(|v| (v.rect.x, v.rect.width))
            .collect();
        columns.sort();
        columns.dedup();
        assert_eq!(columns.len(), 3, "three columns: {columns:?}");
        let columns: Vec<usize> = columns.into_iter().map(|(_, width)| width).collect();
        let (least, most) = (columns.iter().min().unwrap(), columns.iter().max().unwrap());
        assert!(
            most - least <= 1,
            "within a column of each other: {columns:?}"
        );
    }

    /// A strip asked for six rows; balancing is about the windows that share.
    #[test]
    fn balancing_leaves_a_strip_its_height() {
        let (ctx, env) = editor();
        run(r#"(buffer-create "*strip*")"#, &env, &ctx);
        run(r#"(display-buffer-at-bottom "*strip*" 6)"#, &env, &ctx);
        run("(split-window-below)", &env, &ctx);
        let _ = tiled(&ctx, &env);
        run("(enlarge-window 3)", &env, &ctx);

        run("(balance-windows)", &env, &ctx);

        let after = heights(&ctx, &env);
        assert_eq!(after.last(), Some(&6), "the strip: {after:?}");
        assert!(after[0].abs_diff(after[1]) <= 1, "{after:?}");
    }

    // ---------------- the other window's view ----------------

    /// The other window moves a screen of its own -- its height less two --
    /// while this one, the focus and point stay.
    #[test]
    fn c_m_v_scrolls_the_other_window_and_nothing_else() {
        let (ctx, env) = editor_showing(200);
        run("(split-window-below)", &env, &ctx);
        let focused = ctx.get_focused_window_id();
        assert_eq!(tops(&ctx, &env), vec!["line 0", "line 0"]);

        press(&ctx, &env, KeyCode::Char('v'), ctrl_alt());

        // The lower window: 11 rows, 10 of them text, a screen of 8.
        assert_eq!(tops(&ctx, &env), vec!["line 0", "line 8"]);
        assert_eq!(ctx.get_focused_window_id(), focused);
        assert_eq!(point_line(&ctx), 0);

        press(&ctx, &env, KeyCode::Char('V'), ctrl_alt());
        assert_eq!(
            tops(&ctx, &env),
            vec!["line 0", "line 0"],
            "C-M-S-v went back"
        );
    }

    #[test]
    fn a_count_scrolls_the_other_window_that_many_lines() {
        let (ctx, env) = editor_showing(200);
        run("(split-window-below)", &env, &ctx);
        let _ = tiled(&ctx, &env);

        c_u(&ctx, &env, 3);
        press(&ctx, &env, KeyCode::Char('v'), ctrl_alt());
        assert_eq!(tops(&ctx, &env)[1], "line 3");

        assert_eq!(
            run("(scroll-other-window-down 1)", &env, &ctx),
            LispExp::t()
        );
        assert_eq!(tops(&ctx, &env)[1], "line 2");
    }

    #[test]
    fn the_other_window_at_its_start_says_so() {
        let (ctx, env) = editor_showing(200);
        run("(split-window-below)", &env, &ctx);
        let _ = tiled(&ctx, &env);
        assert_eq!(
            run("(scroll-other-window-down)", &env, &ctx),
            LispExp::nil()
        );
        assert_eq!(ctx.get_echo_message(), "Beginning of buffer");
    }

    /// From the lower window, the other is the upper one, round the end.
    #[test]
    fn the_other_window_is_the_next_one_round_the_end() {
        let (ctx, env) = editor_showing(200);
        run("(split-window-below) (other-window)", &env, &ctx);
        let _ = tiled(&ctx, &env);
        run("(scroll-other-window 4)", &env, &ctx);
        assert_eq!(tops(&ctx, &env), vec!["line 4", "line 0"]);
    }

    #[test]
    fn with_one_window_there_is_no_other_to_scroll() {
        let (ctx, env) = editor_showing(200);
        let _ = tiled(&ctx, &env);
        let error = eval_str("(scroll-other-window)", &env, &ctx).expect_err("no other window");
        assert!(
            format!("{error:?}").contains("There is no other window"),
            "{error:?}"
        );
    }

    /// The minibuffer has nothing to scroll: beside it, one window is still
    /// one window. From the minibuffer, though, that window is the other.
    #[test]
    fn the_minibuffer_is_never_the_other_window() {
        let (ctx, env) = editor_showing(200);
        let window = ctx.get_focused_window_id();
        run(r#"(minibuffer-read "Q: " nil nil nil)"#, &env, &ctx);
        let _ = tiled(&ctx, &env);

        assert_eq!(
            run("(scroll-other-window 5)", &env, &ctx),
            LispExp::t(),
            "from the prompt"
        );
        assert_eq!(tops(&ctx, &env)[0], "line 5");

        run(&format!("(select-window {})", window.0), &env, &ctx);
        assert!(eval_str("(scroll-other-window)", &env, &ctx).is_err());
    }
}
