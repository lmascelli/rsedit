//! Moving the view rather than point: `C-v`, `M-v` and `recenter`. The
//! tests compose a frame first, since a screenful is only a number once the
//! window has been laid out.
//!
//! Design: `doc/architettura-editor.typ, <primitive-finestre>`.
#[cfg(test)]
mod tests {
    use crate::buffer::{BufferTrait, gap_buffer::GapBuffer};
    use crate::editor::{EditorState, create_global_env};
    use crate::input::{KeyCode, KeyEvent, KeyModifiers};
    use risp::{Env, EvalError, LispExp, Parser, eval};
    use std::sync::Arc;

    type Ctx = EditorState<GapBuffer>;

    const W: usize = 80;
    const H: usize = 24;
    /// The rows of text a lone window gets in an H-row frame: one goes to the
    /// echo area and one to the status line.
    const TEXT_ROWS: usize = H - 2;

    fn eval_str(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> Result<LispExp<Ctx>, EvalError<Ctx>> {
        let ast = Parser::new(&format!("(progn {src})"))
            .next()
            .expect("test source must parse");
        eval(&ast, env.clone(), ctx)
    }

    fn run(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> LispExp<Ctx> {
        eval_str(src, env, ctx).unwrap_or_else(|why| panic!("evaluating {src}: {why:?}"))
    }

    /// An editor showing LINES numbered lines, with a frame already composed so
    /// the window knows how tall it is.
    fn editor_showing(lines: usize) -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        env.set_variable("frame-width".into(), LispExp::number(W as f64));
        env.set_variable("frame-height".into(), LispExp::number(H as f64));
        let text: String = (0..lines).map(|n| format!("line {n}\n")).collect();
        ctx.with_buffer_mut("*scratch*", |b| {
            b.text = GapBuffer::from(text.as_str());
            b.text.cursor_move(0, 0);
        });
        let _ = ctx.snapshot(&env, W, H);
        (ctx, env)
    }

    /// The first line of text the focused window is showing.
    fn top_line(ctx: &Ctx, env: &Arc<Env<Ctx>>) -> String {
        ctx.snapshot(env, W, H).views[0]
            .lines
            .first()
            .cloned()
            .unwrap_or_default()
    }

    fn point_line(ctx: &Ctx) -> usize {
        ctx.with_buffer("*scratch*", |b| b.text.cursor_pos().0)
            .expect("*scratch*")
    }

    fn press(ctx: &Ctx, env: &Arc<Env<Ctx>>, code: KeyCode, modifiers: KeyModifiers) {
        ctx.handle_key_event(KeyEvent { code, modifiers }, env);
    }

    fn ctrl() -> KeyModifiers {
        KeyModifiers {
            ctrl: true,
            ..Default::default()
        }
    }

    fn alt() -> KeyModifiers {
        KeyModifiers {
            alt: true,
            ..Default::default()
        }
    }

    // ---------------- a screenful ----------------

    /// A screenful is the window less two lines, so consecutive pages overlap
    /// and the line you were reading is still there to find.
    #[test]
    fn scrolling_forward_moves_by_a_window_less_two_lines() {
        let (ctx, env) = editor_showing(200);
        assert_eq!(top_line(&ctx, &env), "line 0");

        run("(scroll-up-command)", &env, &ctx);

        assert_eq!(top_line(&ctx, &env), format!("line {}", TEXT_ROWS - 2));
    }

    #[test]
    fn scrolling_back_returns_to_where_it_started() {
        let (ctx, env) = editor_showing(200);
        run("(scroll-up-command)(scroll-up-command)", &env, &ctx);
        assert_ne!(top_line(&ctx, &env), "line 0");

        run("(scroll-down-command)(scroll-down-command)", &env, &ctx);

        assert_eq!(top_line(&ctx, &env), "line 0");
    }

    /// The overlap is the point of the two lines: whatever was on the last row
    /// is still on screen after the page turns.
    #[test]
    fn two_lines_are_shared_between_consecutive_pages() {
        let (ctx, env) = editor_showing(200);
        let before: Vec<String> = ctx.snapshot(&env, W, H).views[0].lines.clone();

        run("(scroll-up-command)", &env, &ctx);
        let after: Vec<String> = ctx.snapshot(&env, W, H).views[0].lines.clone();

        let shared: Vec<&String> = before.iter().filter(|line| after.contains(line)).collect();
        assert_eq!(
            shared.len(),
            2,
            "expected two lines in common, got {shared:?}"
        );
    }

    /// As in Emacs: no argument is a screen, and a number is lines, so that
    /// `C-u 3 C-v` nudges the view rather than throwing it three pages on.
    #[test]
    fn a_number_means_that_many_lines() {
        let (ctx, env) = editor_showing(400);
        run("(scroll-up-command 3)", &env, &ctx);
        assert_eq!(top_line(&ctx, &env), "line 3");

        run("(scroll-down-command 2)", &env, &ctx);
        assert_eq!(top_line(&ctx, &env), "line 1");

        run("(scroll-up-command -1)", &env, &ctx);
        assert_eq!(top_line(&ctx, &env), "line 0", "a negative count goes back");
    }

    #[test]
    fn a_bare_minus_means_a_screen_the_other_way() {
        let (ctx, env) = editor_showing(400);
        run("(scroll-up-command)(scroll-up-command)", &env, &ctx);
        run("(scroll-up-command '-)", &env, &ctx);
        assert_eq!(top_line(&ctx, &env), format!("line {}", TEXT_ROWS - 2));
        run("(scroll-down-command '-)", &env, &ctx);
        assert_eq!(top_line(&ctx, &env), format!("line {}", 2 * (TEXT_ROWS - 2)));
    }

    #[test]
    fn a_bare_c_u_means_four_lines() {
        let (ctx, env) = editor_showing(400);
        run("(scroll-up-command '(4))", &env, &ctx);
        assert_eq!(top_line(&ctx, &env), "line 4");
    }

    // ---------------- what happens to point ----------------

    /// Scrolling moves the *view*. Point comes along only when the line it is
    /// on has scrolled out of sight -- which is what lets two pages of reading
    /// leave the cursor where the eye left it.
    #[test]
    fn point_stays_on_its_line_when_that_line_is_still_visible() {
        let (ctx, env) = editor_showing(200);
        // Down one page, then back: point was dragged to the top on the way
        // down, and on the way back its line is still on screen.
        run("(scroll-up-command)", &env, &ctx);
        let after_first = point_line(&ctx);

        run("(scroll-down-command)", &env, &ctx);

        assert_eq!(
            point_line(&ctx),
            after_first,
            "the line is still shown, so point had no reason to move"
        );
    }

    #[test]
    fn point_is_dragged_into_view_when_its_line_scrolls_away() {
        let (ctx, env) = editor_showing(200);
        assert_eq!(point_line(&ctx), 0);

        run("(scroll-up-command)", &env, &ctx);

        assert!(
            point_line(&ctx) >= TEXT_ROWS - 2,
            "point at line {} is above the new top",
            point_line(&ctx)
        );
    }

    /// Point keeps its column, so scrolling through a file and typing does not
    /// begin at the margin.
    #[test]
    fn point_keeps_its_column() {
        let (ctx, env) = editor_showing(200);
        run("(forward-char 4)", &env, &ctx);
        let column = ctx
            .with_buffer("*scratch*", |b| b.text.cursor_pos().1)
            .expect("*scratch*");
        assert_eq!(column, 4);

        run("(scroll-up-command)", &env, &ctx);

        let after = ctx
            .with_buffer("*scratch*", |b| b.text.cursor_pos().1)
            .expect("*scratch*");
        assert_eq!(after, 4);
    }

    // ---------------- the ends ----------------

    /// Scrolling stops with the last line on the bottom row. Further than that
    /// is a screen of nothing at all, which the user then has to scroll back
    /// out of.
    #[test]
    fn scrolling_forward_stops_with_the_last_line_in_view() {
        let (ctx, env) = editor_showing(60);

        for _ in 0..20 {
            run("(scroll-up-command)", &env, &ctx);
        }

        let shown = ctx.snapshot(&env, W, H).views[0].lines.clone();
        assert!(
            shown.iter().any(|line| line == "line 59"),
            "the last line should still be on screen: {shown:?}"
        );
        assert!(
            shown.iter().any(|line| !line.is_empty()),
            "the window should not be blank"
        );
    }

    /// A key that does nothing and says nothing is indistinguishable from one
    /// that is not bound, and the user's next move is to press it harder.
    #[test]
    fn reaching_the_end_says_so() {
        let (ctx, env) = editor_showing(30);
        for _ in 0..10 {
            run("(scroll-up-command)", &env, &ctx);
        }

        assert_eq!(ctx.get_echo_message(), "End of buffer");
        assert_eq!(
            run("(scroll-up-command)", &env, &ctx),
            LispExp::nil(),
            "and reports that it did nothing"
        );
    }

    #[test]
    fn reaching_the_beginning_says_so() {
        let (ctx, env) = editor_showing(30);
        run("(scroll-up-command)", &env, &ctx);

        for _ in 0..10 {
            run("(scroll-down-command)", &env, &ctx);
        }

        assert_eq!(top_line(&ctx, &env), "line 0");
        assert_eq!(ctx.get_echo_message(), "Beginning of buffer");
        assert_eq!(run("(scroll-down-command)", &env, &ctx), LispExp::nil());
    }

    /// A buffer that fits on screen has nowhere to scroll to, and saying so is
    /// better than moving the text under the reader for no reason.
    #[test]
    fn a_buffer_that_fits_does_not_scroll_at_all() {
        let (ctx, env) = editor_showing(3);

        assert_eq!(run("(scroll-up-command)", &env, &ctx), LispExp::nil());
        assert_eq!(top_line(&ctx, &env), "line 0");
        assert_eq!(ctx.get_echo_message(), "End of buffer");
    }

    /// A window never on screen has no height yet: a screenful is one line,
    /// and the next frame gives the real answer.
    #[test]
    fn a_window_that_has_never_been_drawn_still_scrolls() {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        env.set_variable("frame-width".into(), LispExp::number(W as f64));
        env.set_variable("frame-height".into(), LispExp::number(H as f64));
        let text: String = (0..200).map(|n| format!("line {n}\n")).collect();
        ctx.with_buffer_mut("*scratch*", |b| {
            b.text = GapBuffer::from(text.as_str());
            b.text.cursor_move(0, 0);
        });
        // Deliberately no snapshot: this is the state at startup, before the
        // first frame has been composed.

        assert_eq!(
            run("(scroll-up-command)", &env, &ctx),
            LispExp::t(),
            "it should move rather than report the end of a buffer it has \
             barely looked at"
        );
        assert_eq!(top_line(&ctx, &env), "line 1");
    }

    /// A window of one or two rows is all overlap: two pages would share
    /// every line, so a screenful floors at one line and the key still does
    /// something.
    #[test]
    fn a_window_too_short_to_hold_the_overlap_still_scrolls() {
        let (ctx, env) = editor_showing(200);
        // Three rows of frame: one for the echo area, one for the status line,
        // one of text.
        let _ = ctx.snapshot(&env, W, 3);

        assert_eq!(run("(scroll-up-command)", &env, &ctx), LispExp::t());
        assert_eq!(
            ctx.snapshot(&env, W, 3).views[0].lines.first().cloned(),
            Some("line 1".to_string())
        );
    }

    // ---------------- more than one window ----------------

    /// The screenful is *this* window's, not the frame's. Two windows split
    /// horizontally are half the height, so a page is half as far.
    #[test]
    fn a_split_window_scrolls_by_its_own_height() {
        let (ctx, env) = editor_showing(400);
        run("(scroll-up-command)", &env, &ctx);
        let whole_frame = top_line(&ctx, &env);

        let (ctx, env) = editor_showing(400);
        run("(split-window-below)", &env, &ctx);
        let _ = ctx.snapshot(&env, W, H);
        run("(scroll-up-command)", &env, &ctx);

        let split = top_line(&ctx, &env);
        assert_ne!(
            split, whole_frame,
            "a half-height window should not move a whole frame's worth"
        );
        let line_of = |text: &str| {
            text.trim()
                .strip_prefix("line ")
                .and_then(|n| n.parse::<usize>().ok())
                .unwrap_or_else(|| panic!("{text:?}"))
        };
        assert!(line_of(&split) < line_of(&whole_frame));
    }

    /// Only the focused window moves: scrolling is about where *you* are
    /// looking.
    #[test]
    fn scrolling_leaves_the_other_window_where_it_was() {
        let (ctx, env) = editor_showing(400);
        run("(split-window-below)", &env, &ctx);
        let _ = ctx.snapshot(&env, W, H);
        let others_top = ctx.snapshot(&env, W, H).views[1].lines[0].clone();

        run("(scroll-up-command)", &env, &ctx);

        let frame = ctx.snapshot(&env, W, H);
        assert_eq!(frame.views[1].lines[0], others_top);
        assert_ne!(frame.views[0].lines[0], others_top, "but this one moved");
    }

    // ---------------- the keys ----------------

    #[test]
    fn c_v_and_m_v_are_bound() {
        let (ctx, env) = editor_showing(200);
        eval_str(
            include_str!("../../lisp/base/common-keymaps.lisp"),
            &env,
            &ctx,
        )
        .expect("common-keymaps.lisp must load");

        press(&ctx, &env, KeyCode::Char('v'), ctrl());
        let after_forward = top_line(&ctx, &env);
        assert_ne!(after_forward, "line 0", "C-v should have moved the view");

        press(&ctx, &env, KeyCode::Char('v'), alt());
        assert_eq!(top_line(&ctx, &env), "line 0", "M-v should have moved back");
    }

    #[test]
    fn a_count_typed_before_c_v_scrolls_that_many_lines() {
        let (ctx, env) = editor_showing(200);
        eval_str(
            include_str!("../../lisp/base/common-keymaps.lisp"),
            &env,
            &ctx,
        )
        .expect("common-keymaps.lisp must load");

        // C-u 3 C-v
        press(&ctx, &env, KeyCode::Char('u'), ctrl());
        press(&ctx, &env, KeyCode::Char('3'), KeyModifiers::default());
        press(&ctx, &env, KeyCode::Char('v'), ctrl());
        assert_eq!(top_line(&ctx, &env), "line 3");

        // M-2 M-v
        press(&ctx, &env, KeyCode::Char('2'), alt());
        press(&ctx, &env, KeyCode::Char('v'), alt());
        assert_eq!(top_line(&ctx, &env), "line 1");
    }

    // ---------------- where point's line goes ----------------

    /// The lines the focused window is showing.
    fn visible(ctx: &Ctx, env: &Arc<Env<Ctx>>) -> Vec<String> {
        ctx.snapshot(env, W, H)
            .views
            .into_iter()
            .find(|view| view.is_focused)
            .expect("a focused window")
            .lines
    }

    fn point(ctx: &Ctx) -> usize {
        ctx.with_buffer("*scratch*", |b| b.text.cursor_pos_1d())
            .expect("*scratch*")
    }

    /// A hundred lines with point on the fiftieth, and the window laid out
    /// again, so that it has a height to centre within.
    fn at_line_fifty() -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = editor_showing(100);
        run("(goto-line 50)", &env, &ctx);
        let _ = ctx.snapshot(&env, W, H);
        (ctx, env)
    }

    #[test]
    fn recentring_moves_the_text_and_not_the_cursor() {
        let (ctx, env) = at_line_fifty();
        let before = point(&ctx);

        run("(recenter)", &env, &ctx);
        assert_eq!(point(&ctx), before, "the text slides under the cursor");

        let lines = visible(&ctx, &env);
        let middle = lines.len() / 2;
        assert!(
            lines[middle].contains("line 49"),
            "the line point is on should be in the middle, got {:?}",
            lines[middle]
        );
    }

    /// The row of the window that shows point's line.
    fn row_of_point(ctx: &Ctx, env: &Arc<Env<Ctx>>) -> usize {
        visible(ctx, env)
            .iter()
            .position(|line| line.contains("line 49"))
            .expect("point's line is on screen")
    }

    fn press_c_l(ctx: &Ctx, env: &Arc<Env<Ctx>>) {
        ctx.handle_key_event(
            KeyEvent {
                code: KeyCode::Char('l'),
                modifiers: KeyModifiers {
                    ctrl: true,
                    ..Default::default()
                },
            },
            env,
        );
    }

    #[test]
    fn c_l_pressed_again_goes_to_the_top_then_the_bottom_then_the_middle() {
        let (ctx, env) = at_line_fifty();
        run("(define-key nil \"C-l\" 'recenter)", &env, &ctx);
        let rows = visible(&ctx, &env).len();

        let mut seen = Vec::new();
        for _ in 0..4 {
            press_c_l(&ctx, &env);
            seen.push(row_of_point(&ctx, &env));
        }
        assert_eq!(seen, vec![rows / 2, 0, rows - 1, rows / 2]);
    }

    #[test]
    fn another_command_in_between_starts_from_the_middle_again() {
        let (ctx, env) = at_line_fifty();
        run("(define-key nil \"C-l\" 'recenter)", &env, &ctx);
        let rows = visible(&ctx, &env).len();

        press_c_l(&ctx, &env);
        press_c_l(&ctx, &env);
        assert_eq!(row_of_point(&ctx, &env), 0);
        ctx.handle_key_event(KeyEvent::new(KeyCode::Right), &env);
        press_c_l(&ctx, &env);
        assert_eq!(row_of_point(&ctx, &env), rows / 2);
    }

    #[test]
    fn recenter_called_from_lisp_twice_centres_twice() {
        let (ctx, env) = at_line_fifty();
        let rows = visible(&ctx, &env).len();

        run("(recenter) (recenter)", &env, &ctx);
        assert_eq!(row_of_point(&ctx, &env), rows / 2);
    }

    #[test]
    fn recentring_accepts_where_to_put_the_line() {
        let (ctx, env) = at_line_fifty();

        run("(recenter 0)", &env, &ctx);
        let lines = visible(&ctx, &env);
        assert!(
            lines[0].contains("line 49"),
            "0 puts it on the top row, got {:?}",
            lines[0]
        );

        run("(recenter 1)", &env, &ctx);
        let lines = visible(&ctx, &env);
        let last = lines.len() - 1;
        assert!(
            lines[last].contains("line 49"),
            "1 puts it on the bottom row, got {:?}",
            lines[last]
        );
    }
}
