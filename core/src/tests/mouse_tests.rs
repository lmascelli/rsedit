//! The mouse: where a click lands, and what it is allowed to do. Between a
//! cell of the screen and a character of a buffer sit a window's position,
//! its scroll, its status line and the length of the line clicked on, so
//! these check the seams: the far edge, a window never drawn or scrolled
//! down, a click past the end of a line, a float over a buffer.
//!
//! Design: `doc/architettura-editor.typ, <mouse>`.
#[cfg(test)]
mod tests {
    use crate::buffer::{BufferTrait, gap_buffer::GapBuffer};
    use crate::editor::boot::DEFAULT_INIT_LISP;
    use crate::editor::{EditorState, create_global_env};
    use crate::input::{
        KeyModifiers, MouseButton, MouseEvent, MouseKind, describe_keys, parse_key,
        parse_key_sequence,
    };
    use crate::managers::Hit;
    use crate::ui::Rect;
    use risp::{Env, EvalError, LispExp, Parser, eval};
    use std::sync::Arc;

    type Ctx = EditorState<GapBuffer>;

    const W: usize = 80;
    const H: usize = 24;

    fn eval_str(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> Result<LispExp<Ctx>, EvalError<Ctx>> {
        let ast = Parser::new(&format!("(progn {src})"))
            .next()
            .expect("test source must parse");
        eval(&ast, env.clone(), ctx)
    }

    fn run(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> LispExp<Ctx> {
        eval_str(src, env, ctx).unwrap_or_else(|why| panic!("evaluating {src}: {why:?}"))
    }

    /// An editor with the mouse on, showing LINES numbered lines, with a frame
    /// composed so the windows know where they are.
    fn editor(lines: usize) -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        env.set_variable("frame-width".into(), LispExp::number(W as f64));
        env.set_variable("frame-height".into(), LispExp::number(H as f64));
        // Off by default in the editor; the shipped init.lisp turns it on, and
        // a test that wants to click has to say so too.
        run("(setq mouse-mode t)", &env, &ctx);
        let text: String = (0..lines).map(|n| format!("line {n}\n")).collect();
        ctx.with_buffer_mut("*scratch*", |b| {
            b.text = GapBuffer::from(text.as_str());
            b.text.cursor_move(0, 0);
        });
        compose(&ctx, &env);
        (ctx, env)
    }

    fn compose(ctx: &Ctx, env: &Arc<Env<Ctx>>) {
        let _ = ctx.snapshot(env, W, H);
    }

    #[test]
    fn floating_anchor_keeps_focus_and_stops_at_the_frame() {
        use crate::{AnchorDrag, AnchorPhase::*};
        let (ctx, env) = editor(20);
        run(r#"(make-floating-window "fixed" 5 4 12 3)"#, &env, &ctx);
        assert!(ctx.snapshot(&env, W, H).views.last().unwrap().anchor.is_none());
        run(r#"(setq panel (make-floating-window "panel" 8 6 12 3 :movable t))"#, &env, &ctx);
        let window = ctx.snapshot(&env, W, H).views.last().unwrap().anchor.unwrap();
        assert!(matches!(ctx.hit_test(7, 5), Some(Hit::Floating { window: id }) if id == window));
        ctx.set_focused_window_id(crate::WindowId(0));
        let drag = |phase, column, row| ctx.anchor_drag(AnchorDrag { window, phase, column, row }, &env);
        assert!(!drag(Move, 0, 0));
        drag(Start, 10, 5);
        assert!(drag(Move, -80, -40));
        compose(&ctx, &env);
        assert_eq!(run("(window-rect panel)", &env, &ctx), run("'(-8 1 12 3)", &env, &ctx));
        drag(Move, 14, 7);
        compose(&ctx, &env);
        assert_eq!(run("(window-rect panel)", &env, &ctx), run("'(12 8 12 3)", &env, &ctx));
        assert_eq!(ctx.get_focused_window_id(), crate::WindowId(0));
        drag(End, 14, 7);
        assert!(!drag(Move, 2, 2));
        drag(Start, 14, 7);
        run("(close-floating-window)", &env, &ctx);
        assert!(!drag(Move, 5, 5));
        assert!(run("(window-rect panel)", &env, &ctx).is_nil());
    }

    #[test]
    fn a_dialog_prevents_an_anchor_drag() {
        let (ctx, env) = editor(20);
        run(r#"(make-floating-window "panel" 8 6 12 3 :movable t)"#, &env, &ctx);
        let window = ctx.snapshot(&env, W, H).views.last().unwrap().anchor.unwrap();
        run(r#"(y-or-n "Well?" (lambda () t) (lambda () nil))"#, &env, &ctx);
        ctx.anchor_drag(crate::AnchorDrag {
            window, phase: crate::AnchorPhase::Start, column: 8, row: 5,
        }, &env);
        assert!(ctx.mouse_drag().is_none());
    }

    #[test]
    fn floating_geometry_round_trips_at_each_zoom() {
        let (ctx, env) = editor(20);
        ctx.set_capabilities(crate::Capabilities::default().with_scaled_text(true));
        run(r#"(make-floating-window "panel" 14 8 17 5 :border nil)"#, &env, &ctx);
        assert!(run("(window-rect)", &env, &ctx).is_nil());
        for scale in [0, 2, -2] {
            run(&format!("(set-buffer-text-scale {scale})"), &env, &ctx);
            compose(&ctx, &env);
            let before = run("(setq r (window-rect))", &env, &ctx);
            run("(move-floating-window (selected-window) (nth 0 r) (nth 1 r))", &env, &ctx);
            run("(resize-floating-window (selected-window) (nth 2 r) (nth 3 r))", &env, &ctx);
            compose(&ctx, &env);
            assert_eq!(run("(window-rect)", &env, &ctx), before);
        }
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

    fn wheel(ctx: &Ctx, env: &Arc<Env<Ctx>>, kind: MouseKind, column: u16, row: u16) {
        ctx.handle_mouse_event(
            MouseEvent {
                kind,
                column,
                row,
                modifiers: KeyModifiers::default(),
            },
            env,
        );
    }

    fn point(ctx: &Ctx) -> (usize, usize) {
        ctx.with_buffer("*scratch*", |b| b.text.cursor_pos())
            .expect("*scratch*")
    }

    fn point_offset(ctx: &Ctx) -> usize {
        ctx.with_buffer("*scratch*", |b| b.text.cursor_pos_1d())
            .expect("*scratch*")
    }

    /// The rows of text the sole window has, and the row its status line is on.
    fn text_rows(ctx: &Ctx) -> usize {
        ctx.windows(|windows| {
            windows
                .root()
                .window_at(0, 0)
                .expect("a window at the origin")
                .text_height
        })
    }

    // ----------------------------------------------------------------
    // Rectangles
    // ----------------------------------------------------------------

    #[test]
    fn a_rectangle_owns_its_near_edges_and_not_its_far_ones() {
        // Half-open, as a rectangle of cells has to be: a window at x=0 of
        // width 80 owns columns 0 to 79, and 80 belongs to whatever is beside
        // it. Getting this wrong makes two windows both claim one column.
        let rect = Rect {
            x: 10,
            y: 5,
            width: 4,
            height: 3,
        };
        assert!(rect.contains(10, 5), "the top-left corner is inside");
        assert!(rect.contains(13, 7), "and so is the bottom-right cell");
        assert!(!rect.contains(14, 7), "one past the right edge is not");
        assert!(!rect.contains(13, 8), "nor one past the bottom");
        assert!(!rect.contains(9, 5), "nor one before the left");
        assert!(!rect.contains(10, 4), "nor one above the top");
    }

    #[test]
    fn a_window_that_has_never_been_drawn_cannot_be_clicked() {
        // Its rect is zero-sized until the first frame, which is the whole
        // reason the rect is stored rather than assumed.
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        env.set_variable("frame-width".into(), LispExp::number(W as f64));
        env.set_variable("frame-height".into(), LispExp::number(H as f64));
        assert!(
            ctx.windows(|windows| windows.root().window_at(0, 0).is_none()),
            "nothing has been composed, so nothing is anywhere yet"
        );
    }

    // ----------------------------------------------------------------
    // What is under the pointer
    // ----------------------------------------------------------------

    #[test]
    fn a_click_in_the_text_reports_the_line_and_column_under_it() {
        let (ctx, env) = editor(100);
        let _ = &env;
        assert_eq!(
            ctx.hit_test(4, 2),
            Some(Hit::Text {
                window: ctx.get_focused_window_id(),
                line: 2,
                column: 4
            })
        );
    }

    #[test]
    fn a_click_on_the_status_line_is_not_a_click_in_the_text() {
        let (ctx, env) = editor(100);
        let _ = &env;
        let rows = text_rows(&ctx);
        assert!(matches!(
            ctx.hit_test(4, rows as isize),
            Some(Hit::ModeLine { .. })
        ));
        assert!(matches!(
            ctx.hit_test(4, rows as isize - 1),
            Some(Hit::Text { .. })
        ));
    }

    #[test]
    fn the_echo_area_belongs_to_no_window() {
        let (ctx, env) = editor(100);
        let _ = &env;
        assert_eq!(ctx.hit_test(0, H as isize - 1), None);
    }

    #[test]
    fn a_scrolled_window_reports_the_line_actually_shown() {
        // The one that catches a forgotten `scroll_y`: on screen it is row
        // two, in the buffer it is line fifty-two.
        let (ctx, env) = editor(400);
        run("(goto-char (point-max))", &env, &ctx);
        compose(&ctx, &env);
        let top = scroll_of(&ctx);
        assert!(
            top > 0,
            "the fixture has to be scrolled for this to mean anything"
        );
        assert_eq!(
            ctx.hit_test(0, 2),
            Some(Hit::Text {
                window: ctx.get_focused_window_id(),
                line: top + 2,
                column: 0
            })
        );
    }

    // ----------------------------------------------------------------
    // What a click does
    // ----------------------------------------------------------------

    #[test]
    fn clicking_puts_point_where_the_pointer_was() {
        let (ctx, env) = editor(100);
        click(&ctx, &env, 4, 3);
        assert_eq!(point(&ctx), (3, 4));
    }

    #[test]
    fn clicking_past_the_end_of_a_line_lands_at_its_end() {
        // Clamped against the buffer, not against the window: the screen has
        // no opinion about how long a line is.
        let (ctx, env) = editor(100);
        click(&ctx, &env, 70, 3);
        assert_eq!(point(&ctx), (3, "line 3".len()));
    }

    #[test]
    fn clicking_below_the_last_line_lands_on_the_last_line() {
        let (ctx, env) = editor(3);
        let rows = text_rows(&ctx);
        click(&ctx, &env, 0, rows as u16 - 1);
        let (line, _) = point(&ctx);
        assert_eq!(line, 3, "the empty line after the final newline");
    }

    #[test]
    fn clicking_in_the_other_window_focuses_it() {
        let (ctx, env) = editor(400);
        let first = ctx.get_focused_window_id();
        run("(split-window-below)", &env, &ctx);
        compose(&ctx, &env);
        let lower = ctx.windows(|windows| {
            windows
                .root()
                .window_at(0, H as isize - 3)
                .expect("a lower window")
                .id
        });
        assert_ne!(lower, first, "the fixture needs two windows");

        click(&ctx, &env, 0, H as u16 - 3);
        assert_eq!(ctx.get_focused_window_id(), lower);
    }

    /// Point belongs to the *buffer*, not to the window, and two windows may be
    /// showing the same one -- so scrolling a window you are not typing in must
    /// not drag the cursor about in it. Nothing is going to snap back there
    /// either, which is the whole reason the focused window's point comes
    /// along.
    #[test]
    fn the_wheel_over_an_unfocused_window_leaves_point_alone() {
        let (ctx, env) = editor(400);
        let focused = ctx.get_focused_window_id();
        run("(split-window-below)", &env, &ctx);
        compose(&ctx, &env);
        let lower = ctx.windows(|windows| {
            windows
                .root()
                .window_at(0, H as isize - 3)
                .expect("a lower window")
                .id
        });
        assert_ne!(lower, focused, "the fixture needs two windows");

        let before = point(&ctx);
        for _ in 0..8 {
            wheel(&ctx, &env, MouseKind::ScrollDown, 0, H as u16 - 3);
            compose(&ctx, &env);
        }
        let lower_top = ctx.windows(|windows| {
            windows
                .root()
                .window(lower)
                .expect("the lower window")
                .scroll_y
        });
        assert!(lower_top > 0, "the unfocused window did scroll");
        assert_eq!(point(&ctx), before, "but the cursor did not move");
        assert_eq!(ctx.get_focused_window_id(), focused, "nor did focus");
    }

    #[test]
    fn a_click_on_a_floating_window_is_swallowed() {
        // A float is drawn over a tiled window. Falling through would move
        // point in a buffer the pointer is not over and the user cannot see.
        let (ctx, env) = editor(100);
        run(
            r#"(make-floating-window "*note*" 2 1 40 6 "Note")"#,
            &env,
            &ctx,
        );
        // Focus back on the file, so that a click falling through would move
        // its point.
        run("(other-window 1)", &env, &ctx);
        compose(&ctx, &env);
        let before = point(&ctx);
        let float = ctx.windows(|windows| windows.floating().first().expect("a float").rect);
        assert!(matches!(
            ctx.hit_test(float.x, float.y),
            Some(Hit::Floating { .. })
        ));
        click(&ctx, &env, float.x as u16, float.y as u16);
        assert_eq!(point(&ctx), before, "the file's point did not move");
    }

    // ----------------------------------------------------------------
    // The wheel
    // ----------------------------------------------------------------

    #[test]
    fn the_wheel_takes_point_with_it_but_not_focus() {
        // Point comes along only as far as it has to: it was on line 0, the
        // view now starts at line 3, so it lands on line 3 and not a line
        // further. The same rule `C-v` follows -- see `scroll_focused`.
        let (ctx, env) = editor(400);
        let before_focus = ctx.get_focused_window_id();
        wheel(&ctx, &env, MouseKind::ScrollDown, 0, 2);
        let top = scroll_of(&ctx);
        assert_eq!(top, 3, "one notch is three lines");
        assert_eq!(
            point(&ctx).0,
            3,
            "and the cursor is on the first visible line"
        );
        assert_eq!(ctx.get_focused_window_id(), before_focus);
    }

    /// Point is only taken along when it would otherwise be off the screen.
    /// A notch that leaves the cursor visible leaves it alone, which is what
    /// makes a small scroll a way of looking around rather than a way of
    /// moving.
    #[test]
    fn a_notch_that_leaves_point_visible_does_not_move_it() {
        let (ctx, env) = editor(400);
        run("(goto-line 20)", &env, &ctx);
        compose(&ctx, &env);
        let before = point(&ctx);
        wheel(&ctx, &env, MouseKind::ScrollDown, 0, 2);
        assert_eq!(scroll_of(&ctx), 3, "the view moved");
        assert_eq!(point(&ctx), before, "and the cursor did not");
    }

    #[test]
    fn the_wheel_stops_at_the_top() {
        let (ctx, env) = editor(400);
        wheel(&ctx, &env, MouseKind::ScrollUp, 0, 2);
        assert_eq!(scroll_of(&ctx), 0);
    }

    #[test]
    fn the_wheel_stops_with_the_last_line_in_view() {
        // Past that the window fills with the nothing after the end of the
        // buffer, which the reader then has to scroll back out of by hand.
        let (ctx, env) = editor(10);
        for _ in 0..20 {
            wheel(&ctx, &env, MouseKind::ScrollDown, 0, 2);
        }
        let top = scroll_of(&ctx);
        assert_eq!(top, 10, "the last line, and no further");
    }

    #[test]
    fn the_wheel_keeps_going_past_a_screenful() {
        // Composing a frame brings the view to point, so a scroll that left
        // point outside the window would be undone by the next frame, and the
        // wheel would stop as the cursor reached an edge. Point rides along
        // with the view instead, and no frame finds it outside. A frame is
        // composed between the notches, since that is where the view follows
        // point: a test that only turned the wheel would pass either way.
        let (ctx, env) = editor(400);
        let rows = text_rows(&ctx);
        let notches = rows / 3 + 4;
        for _ in 0..notches {
            wheel(&ctx, &env, MouseKind::ScrollDown, 0, 2);
            compose(&ctx, &env);
        }
        let top = scroll_of(&ctx);
        assert_eq!(top, notches * 3, "every notch moved the view");
        assert!(top > rows, "well past one screenful");
        assert_eq!(point(&ctx).0, top, "and point came with it, to the top row");
    }

    #[test]
    fn a_keystroke_after_scrolling_does_not_jump_the_view() {
        // The cursor is in view when the key arrives, so there is nothing to
        // snap back to, and the view stays put: left behind, point would have
        // the first arrow key undo the scroll.
        let (ctx, env) = editor(400);
        for _ in 0..20 {
            wheel(&ctx, &env, MouseKind::ScrollDown, 0, 2);
            compose(&ctx, &env);
        }
        let scrolled_to = scroll_of(&ctx);
        assert_eq!(scrolled_to, 60, "twenty notches of three lines");

        run("(next-line)", &env, &ctx);
        compose(&ctx, &env);

        assert_eq!(
            scroll_of(&ctx),
            scrolled_to,
            "the view stayed where the wheel left it"
        );
        let (line, _) = point(&ctx);
        let rows = text_rows(&ctx);
        assert!(
            (scrolled_to..scrolled_to + rows).contains(&line),
            "and the cursor is still on screen: line {line} in rows {scrolled_to}..{}",
            scrolled_to + rows
        );
    }

    #[test]
    fn the_wheel_calls_what_the_mode_of_the_buffer_names() {
        let (ctx, env) = editor(400);
        run(
            r#"(make-mode 'my-list-mode)
               (setq turned nil)
               (defun my-wheel (window notches) (setq turned (cons notches turned)))
               (put 'my-list-mode 'wheel-command 'my-wheel)
               (make-floating-window "*list*" 2 1 40 6 :mode "my-list-mode")
               (other-window 1)"#,
            &env,
            &ctx,
        );
        compose(&ctx, &env);
        let float = ctx.windows(|windows| windows.floating().first().expect("a float").rect);
        let (x, y) = (float.x as u16 + 1, float.y as u16 + 1);
        wheel(&ctx, &env, MouseKind::ScrollDown, x, y);
        wheel(&ctx, &env, MouseKind::ScrollUp, x, y);
        assert_eq!(
            run("turned", &env, &ctx),
            run("'(-1 1)", &env, &ctx),
            "over a floating window"
        );
        assert_eq!(scroll_of(&ctx), 0, "the window under it stays");

        run(
            r#"(kill-buffer "*list*") (set-major-mode 'my-list-mode)
               (put 'my-list-mode 'wheel-command
                    (lambda (window notches) (setq turned (list notches 'lambda))))"#,
            &env,
            &ctx,
        );
        compose(&ctx, &env);
        wheel(&ctx, &env, MouseKind::ScrollDown, 0, 2);
        assert_eq!(
            run("turned", &env, &ctx),
            run("'(1 lambda)", &env, &ctx),
            "a function as well as a name"
        );
        assert_eq!(scroll_of(&ctx), 0, "in place of scrolling the window");
    }

    #[test]
    fn the_wheel_over_a_float_whose_mode_names_nothing_does_nothing() {
        let (ctx, env) = editor(400);
        run(
            r#"(make-floating-window "*note*" 2 1 40 6 "Note") (other-window 1)"#,
            &env,
            &ctx,
        );
        compose(&ctx, &env);
        wheel(&ctx, &env, MouseKind::ScrollDown, 4, 3);
        assert_eq!(scroll_of(&ctx), 0);
    }

    // ----------------------------------------------------------------
    // Dragging out a selection
    // ----------------------------------------------------------------

    #[test]
    fn mouse_tracking_replaces_selection_and_finishes_once() {
        let (ctx, env) = editor(20);
        assert!(run("(mouse-position)", &env, &ctx).is_nil());
        assert!(eval_str("(mouse-track 'ignore)", &env, &ctx).is_err());
        run(r#"(setq calls nil)
               (define-key nil "C-<mouse-1>"
                 (lambda ()
                   (mouse-track (lambda (x y done)
                     (setq calls (cons (list x y done) calls))))))"#, &env, &ctx);
        let start = || press(&ctx, &env, "C-", MouseKind::Down(MouseButton::Left), (1, 2));
        start();
        assert_eq!(run("(mouse-position)", &env, &ctx), run("'(1 2)", &env, &ctx));
        drag(&ctx, &env, 3, 4);
        drag(&ctx, &env, 3, 4);
        release(&ctx, &env, 3, 4);
        assert_eq!(run("calls", &env, &ctx), run("'((3 4 t) (3 4 nil))", &env, &ctx));
        assert!(ctx.mouse_drag().is_none());
        start();
        keys("C-g", &ctx, &env);
        assert_eq!(run("(car calls)", &env, &ctx), run("'(1 2 t)", &env, &ctx));
        start();
        click(&ctx, &env, 4, 5);
        assert_eq!(run("(length calls)", &env, &ctx), LispExp::number(4.));
    }

    #[test]
    fn only_a_left_button_can_begin_tracking() {
        let (ctx, env) = editor(20);
        run(r#"(define-key nil "<mouse-3>" (lambda ()
                 (mouse-track (lambda (x y done) (setq wrong t)))))"#, &env, &ctx);
        press(&ctx, &env, "", MouseKind::Down(MouseButton::Right), (1, 1));
        assert!(ctx.modes(|m| m.mouse_tracker.is_none()));
    }

    #[test]
    fn a_tracking_error_ends_the_callback() {
        let (ctx, env) = editor(20);
        run(r#"(setq calls 0)
               (define-key nil "<mouse-1>" (lambda ()
                 (mouse-track (lambda (x y done)
                   (setq calls (1+ calls)) (error "bad drag")))))"#, &env, &ctx);
        click(&ctx, &env, 1, 1);
        drag(&ctx, &env, 2, 1);
        drag(&ctx, &env, 3, 1);
        release(&ctx, &env, 4, 1);
        assert_eq!(run("calls", &env, &ctx), LispExp::number(1.));
    }

    #[test]
    fn only_a_mode_binding_receives_a_click_inside_a_float() {
        let (ctx, env) = editor(20);
        run(r#"(setq found nil)
               (make-mode 'panel-mode)
               (setq panel (make-floating-window "panel" 3 2 20 5 :mode 'panel-mode))
               (insert "first\nsecond")
               (define-key nil "<mouse-1>" (lambda () (setq found 'global)))
               (defun panel-click (w l c) (setq found (list w l c)))
               (register-command 'panel-click '("e"))
               (define-key 'panel-mode "C-<mouse-1>" 'panel-click)"#, &env, &ctx);
        compose(&ctx, &env);
        click(&ctx, &env, 5, 3);
        assert!(run("found", &env, &ctx).is_nil());
        press(&ctx, &env, "C-", MouseKind::Down(MouseButton::Left), (5, 3));
        assert_eq!(run("found", &env, &ctx), run("(list panel 1 2)", &env, &ctx));
    }

    fn drag(ctx: &Ctx, env: &Arc<Env<Ctx>>, column: u16, row: u16) {
        ctx.handle_mouse_event(
            MouseEvent {
                kind: MouseKind::Drag(MouseButton::Left),
                column,
                row,
                modifiers: KeyModifiers::default(),
            },
            env,
        );
    }

    fn release(ctx: &Ctx, env: &Arc<Env<Ctx>>, column: u16, row: u16) {
        ctx.handle_mouse_event(
            MouseEvent {
                kind: MouseKind::Up(MouseButton::Left),
                column,
                row,
                modifiers: KeyModifiers::default(),
            },
            env,
        );
    }

    /// (mark, point) as offsets, and whether the region is live.
    fn region(ctx: &Ctx) -> (Option<usize>, usize, bool) {
        ctx.with_buffer("*scratch*", |buf| {
            (
                buf.mark.as_ref().map(|mark| mark.at),
                buf.text.cursor_pos_1d(),
                buf.mark.as_ref().is_some_and(|mark| mark.active),
            )
        })
        .expect("*scratch*")
    }

    #[test]
    fn dragging_selects_from_where_the_button_went_down() {
        let (ctx, env) = editor(100);
        click(&ctx, &env, 2, 1);
        let (_, start, active) = region(&ctx);
        assert!(!active, "a click on its own selects nothing");

        drag(&ctx, &env, 4, 3);
        let (mark, end, active) = region(&ctx);
        assert!(active, "a drag makes a region");
        assert_eq!(mark, Some(start), "anchored where the click was");
        assert_eq!(point(&ctx), (3, 4));
        assert!(end > start);
    }

    #[test]
    fn the_anchor_stays_put_across_a_whole_drag() {
        // The mark is set by the *first* event of the drag and left alone
        // after it, which is what "whether it is already active" decides.
        let (ctx, env) = editor(100);
        click(&ctx, &env, 2, 1);
        let (_, start, _) = region(&ctx);
        for row in 2..8 {
            drag(&ctx, &env, 4, row);
        }
        assert_eq!(region(&ctx).0, Some(start));
        assert_eq!(point(&ctx), (7, 4));
    }

    #[test]
    fn dragging_off_the_bottom_selects_to_the_last_visible_line() {
        // Clamped to what the window shows. Scrolling after the pointer is the
        // timer's, below, and needs a turn of it.
        let (ctx, env) = editor(400);
        let rows = text_rows(&ctx);
        click(&ctx, &env, 0, 1);
        drag(&ctx, &env, 0, rows as u16 + 40);
        assert_eq!(point(&ctx).0, rows - 1);
    }

    #[test]
    fn a_drag_after_the_button_comes_up_does_nothing() {
        let (ctx, env) = editor(100);
        click(&ctx, &env, 2, 1);
        drag(&ctx, &env, 4, 3);
        release(&ctx, &env, 4, 3);
        let before = point(&ctx);
        drag(&ctx, &env, 8, 9);
        assert_eq!(point(&ctx), before);
    }

    #[test]
    fn a_drag_stays_in_the_window_it_started_in() {
        // Over the *other* window by the end, and still selecting in this one.
        // A selection that changed buffers halfway through is nobody's idea of
        // a selection.
        let (ctx, env) = editor(400);
        run("(split-window-below)", &env, &ctx);
        compose(&ctx, &env);
        let first = ctx.get_focused_window_id();

        click(&ctx, &env, 0, 1);
        drag(&ctx, &env, 0, H as u16 - 3);
        assert_eq!(
            ctx.get_focused_window_id(),
            first,
            "focus did not follow the pointer into the other window"
        );
        assert!(region(&ctx).2, "and the region is still being made here");
    }

    // ----------------------------------------------------------------
    // Dragging past the edge
    // ----------------------------------------------------------------

    fn scroll_of(ctx: &Ctx) -> usize {
        ctx.windows(|windows| windows.root().window_at(0, 0).expect("a window").scroll_y)
    }

    #[test]
    fn a_drag_inside_the_window_asks_for_no_timer() {
        let (ctx, env) = editor(400);
        click(&ctx, &env, 0, 1);
        drag(&ctx, &env, 4, 5);
        assert_eq!(ctx.drag_scroll_in(), None);
        assert!(!ctx.drag_scroll_tick(&env));
    }

    #[test]
    fn a_drag_below_the_window_keeps_scrolling_while_the_pointer_sits_still() {
        // The reason this is a timer at all: a pointer held outside the window
        // sends nothing, and that is exactly where somebody selecting a long
        // passage leaves it. The test holds it still too -- every turn below
        // is driven by the clock, not by an event.
        let (ctx, env) = editor(400);
        let rows = text_rows(&ctx);
        click(&ctx, &env, 0, 1);
        drag(&ctx, &env, 0, rows as u16 + 5);
        assert_eq!(scroll_of(&ctx), 0, "the drag itself does not scroll");
        assert!(ctx.drag_scroll_in().is_some(), "but it asks to be woken");

        for turn in 1..=5 {
            assert!(ctx.drag_scroll_tick(&env));
            assert_eq!(scroll_of(&ctx), turn, "one line a turn");
        }
        assert!(region(&ctx).2, "and the selection came with it");
        assert_eq!(
            point(&ctx).0,
            scroll_of(&ctx) + rows - 1,
            "reaching to the last line now showing"
        );
    }

    #[test]
    fn a_drag_at_the_top_of_the_frame_scrolls_back_and_stops_there() {
        // A terminal cannot report a row above zero, so a drag off the top of
        // the screen arrives clamped to row 0 -- which is inside the topmost
        // window. Its first row therefore has to count as "above", or upward
        // auto-scroll would not work at all in the ordinary single window.
        let (ctx, env) = editor(400);
        run("(goto-char (point-max))", &env, &ctx);
        compose(&ctx, &env);
        let start = scroll_of(&ctx);
        assert!(start > 10, "the fixture has to be scrolled to begin with");

        click(&ctx, &env, 0, 2);
        drag(&ctx, &env, 0, 0);
        assert!(ctx.drag_scroll_in().is_some());
        for _ in 0..3 {
            assert!(ctx.drag_scroll_tick(&env));
        }
        assert_eq!(scroll_of(&ctx), start - 3, "one line a turn, upwards");

        for _ in 0..(start + 10) {
            ctx.drag_scroll_tick(&env);
        }
        assert_eq!(scroll_of(&ctx), 0, "and it stops at the top");
        assert!(
            !ctx.drag_scroll_tick(&env),
            "with nothing left to do, so the turns stop costing anything"
        );
    }

    #[test]
    fn selecting_along_the_top_row_of_a_buffer_already_at_the_top_scrolls_nothing() {
        // The cost of the rule above, and it is nil: there is nothing to
        // scroll to, so the turn does nothing and the selection is ordinary.
        let (ctx, env) = editor(400);
        click(&ctx, &env, 0, 0);
        drag(&ctx, &env, 6, 0);
        assert!(!ctx.drag_scroll_tick(&env));
        assert_eq!(scroll_of(&ctx), 0);
        assert_eq!(point(&ctx), (0, 6));
    }

    #[test]
    fn the_timer_is_forgotten_when_the_button_comes_up() {
        let (ctx, env) = editor(400);
        let rows = text_rows(&ctx);
        click(&ctx, &env, 0, 1);
        drag(&ctx, &env, 0, rows as u16 + 5);
        assert!(ctx.drag_scroll_in().is_some());
        release(&ctx, &env, 0, rows as u16 + 5);
        assert_eq!(ctx.drag_scroll_in(), None);
        assert!(!ctx.drag_scroll_tick(&env));
    }

    #[test]
    fn dragging_a_boundary_never_asks_for_the_timer() {
        // Only a *selection* runs off the end of what is on screen. A boundary
        // is bounded by the frame, and a resize that kept going while the hand
        // was still would be alarming.
        let (ctx, env) = editor(100);
        run("(split-window-right)", &env, &ctx);
        compose(&ctx, &env);
        let column = rule_column(&ctx, &env);
        click(&ctx, &env, column as u16, 2);
        drag(&ctx, &env, column as u16 + 2, 200);
        assert_eq!(ctx.drag_scroll_in(), None);
    }

    // ----------------------------------------------------------------
    // Dragging a boundary
    // ----------------------------------------------------------------

    /// Where the rule between two side-by-side windows is drawn.
    fn rule_column(ctx: &Ctx, env: &Arc<Env<Ctx>>) -> isize {
        ctx.snapshot(env, W, H)
            .separators
            .first()
            .expect("a rule between the two windows")
            .rect
            .x
    }

    fn first_window_width(ctx: &Ctx) -> usize {
        ctx.windows(|windows| windows.root().window_at(0, 0).expect("a window").rect.width)
    }

    #[test]
    fn the_rule_between_two_windows_is_something_the_pointer_can_find() {
        let (ctx, env) = editor(100);
        run("(split-window-right)", &env, &ctx);
        compose(&ctx, &env);
        let column = rule_column(&ctx, &env);
        assert!(matches!(
            ctx.hit_test(column, 2),
            Some(Hit::Separator { .. })
        ));
        assert!(
            matches!(ctx.hit_test(column - 1, 2), Some(Hit::Text { .. })),
            "and the column beside it still belongs to a window"
        );
    }

    #[test]
    fn dragging_the_rule_moves_it() {
        let (ctx, env) = editor(100);
        run("(split-window-right)", &env, &ctx);
        compose(&ctx, &env);
        let column = rule_column(&ctx, &env);
        let before = first_window_width(&ctx);

        click(&ctx, &env, column as u16, 2);
        drag(&ctx, &env, column as u16 + 10, 2);
        compose(&ctx, &env);

        assert_eq!(first_window_width(&ctx), before + 10);
        assert_eq!(rule_column(&ctx, &env), column + 10);
    }

    #[test]
    fn a_boundary_cannot_be_dragged_past_the_edge() {
        // Both windows keep enough to be worth looking at. A window dragged to
        // nothing is a window that cannot be dragged back.
        let (ctx, env) = editor(100);
        run("(split-window-right)", &env, &ctx);
        compose(&ctx, &env);
        let column = rule_column(&ctx, &env);

        click(&ctx, &env, column as u16, 2);
        drag(&ctx, &env, 0, 2);
        compose(&ctx, &env);
        assert!(
            first_window_width(&ctx) >= crate::ui::MIN_DRAGGED_WIDTH,
            "the left window kept a usable width"
        );

        drag(&ctx, &env, W as u16, 2);
        compose(&ctx, &env);
        assert!(
            W - first_window_width(&ctx) >= crate::ui::MIN_DRAGGED_WIDTH,
            "and so did the right one"
        );
    }

    #[test]
    fn dragging_a_status_line_resizes_the_windows_it_divides() {
        let (ctx, env) = editor(400);
        run("(split-window-below)", &env, &ctx);
        compose(&ctx, &env);
        let rows = text_rows(&ctx);

        click(&ctx, &env, 4, rows as u16);
        drag(&ctx, &env, 4, rows as u16 + 3);
        compose(&ctx, &env);

        assert_eq!(text_rows(&ctx), rows + 3, "the upper window grew");
    }

    #[test]
    fn the_bottom_windows_status_line_divides_nothing() {
        // The row under it is the echo area, not another window.
        let (ctx, env) = editor(400);
        run("(split-window-below)", &env, &ctx);
        compose(&ctx, &env);
        let lower = ctx.windows(|windows| {
            windows
                .root()
                .window_at(0, H as isize - 3)
                .expect("a lower window")
                .id
        });
        assert_eq!(
            ctx.windows(|windows| windows.root().mode_line_divider(lower)),
            None
        );
    }

    // ----------------------------------------------------------------
    // The setting
    // ----------------------------------------------------------------

    #[test]
    fn nothing_happens_at_all_while_mouse_mode_is_off() {
        // Checked in the editor rather than only where the terminal switches
        // capture on, so the setting means the same thing to every frontend.
        let (ctx, env) = editor(100);
        run("(setq mouse-mode nil)", &env, &ctx);
        let before = point(&ctx);
        click(&ctx, &env, 4, 3);
        wheel(&ctx, &env, MouseKind::ScrollDown, 0, 2);
        assert_eq!(point(&ctx), before);
        assert_eq!(scroll_of(&ctx), 0);
    }

    // ----------------------------------------------------------------
    // What the frontend is told
    // ----------------------------------------------------------------

    #[test]
    fn only_an_event_that_did_something_asks_for_a_frame() {
        // A terminal reporting the mouse sends motion and drag events by the
        // dozen per second, and almost none of them mean anything here. The
        // frontend redraws on this answer, so an over-eager `true` is a screen
        // repainting continuously with a frame identical to the last.
        let (ctx, env) = editor(400);

        let acted = |kind, column, row| {
            ctx.handle_mouse_event(
                MouseEvent {
                    kind,
                    column,
                    row,
                    modifiers: KeyModifiers::default(),
                },
                &env,
            )
        };

        assert!(
            acted(MouseKind::Down(MouseButton::Left), 4, 3),
            "a click moves point"
        );
        assert!(acted(MouseKind::ScrollDown, 0, 2), "a notch moves the view");
        assert!(
            acted(MouseKind::Drag(MouseButton::Left), 4, 4),
            "a drag extends the selection the click started"
        );
        assert!(
            !acted(MouseKind::Up(MouseButton::Left), 4, 4),
            "a release only forgets the drag -- the screen is already right"
        );
        assert!(
            !acted(MouseKind::Drag(MouseButton::Left), 6, 6),
            "and a drag with no button behind it does nothing"
        );
        assert!(
            !acted(MouseKind::Down(MouseButton::Middle), 4, 4),
            "nor does the middle button"
        );
        assert!(
            !acted(MouseKind::Down(MouseButton::Left), 0, H as u16 - 1),
            "nor to a click on the echo area"
        );
    }

    #[test]
    fn nothing_is_asked_for_while_the_mouse_is_off() {
        let (ctx, env) = editor(100);
        run("(setq mouse-mode nil)", &env, &ctx);
        assert!(!ctx.handle_mouse_event(
            MouseEvent {
                kind: MouseKind::Down(MouseButton::Left),
                column: 4,
                row: 3,
                modifiers: KeyModifiers::default(),
            },
            &env
        ));
    }

    // ----------------------------------------------------------------
    // The configuration the editor writes for itself
    // ----------------------------------------------------------------

    /// The generated init can run in a bare editor. The configuration
    /// itself needs its bootstrap to turn the mouse on.
    #[test]
    fn the_default_init_turns_on_the_mouse_when_the_bootstrap_is_available() {
        use crate::tests::shipped::module_source;

        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        eval_str(DEFAULT_INIT_LISP, &env, &ctx)
            .expect("the default init.lisp must load with no modules present");

        let configuration = module_source("default-configuration");
        eval_str(&module_source("commands"), &env, &ctx).expect("load commands");
        let missing = eval_str(&configuration, &env, &ctx).expect_err("use-package is required");
        assert!(format!("{missing:?}").contains("default-configuration needs use-package"));
        eval_str(&module_source("use-package"), &env, &ctx).expect("load use-package");
        eval_str(&configuration, &env, &ctx)
            .expect("load default-configuration with its bootstrap");
        assert!(
            env.get_variable("mouse-mode")
                .is_some_and(|value| !value.is_nil()),
            "and it turns the mouse on"
        );
    }

    #[test]
    fn the_mouse_can_be_turned_off_and_on_again() {
        // A built-in command rather than Lisp in the configuration, for the
        // reason above: the configuration cannot define commands.
        let (ctx, env) = editor(100);
        run("(mouse-mode-toggle)", &env, &ctx);
        assert!(
            env.get_variable("mouse-mode")
                .is_some_and(|value| value.is_nil()),
            "off"
        );
        click(&ctx, &env, 4, 3);
        assert_eq!(
            point(&ctx),
            (0, 0),
            "and the mouse does nothing while it is"
        );

        run("(mouse-mode-toggle)", &env, &ctx);
        click(&ctx, &env, 4, 3);
        assert_eq!(point(&ctx), (3, 4), "on again, and clicking works");
    }
    // ----------------------------------------------------------------
    // Clicks and the selection
    // ----------------------------------------------------------------

    /// Whether a region is in force, and what it covers.
    fn selection(ctx: &Ctx) -> Option<(usize, usize)> {
        ctx.with_buffer("*scratch*", |b| {
            crate::buffer::mark::region_bounds(b.mark, b.text.cursor_pos_1d(), b.text.len())
        })
        .expect("*scratch*")
    }

    /// Press, drag to another cell, release -- a selection made with the
    /// mouse, the ordinary way.
    fn drag_select(ctx: &Ctx, env: &Arc<Env<Ctx>>, from: (u16, u16), to: (u16, u16)) {
        click(ctx, env, from.0, from.1);
        ctx.handle_mouse_event(
            MouseEvent {
                kind: MouseKind::Drag(MouseButton::Left),
                column: to.0,
                row: to.1,
                modifiers: KeyModifiers::default(),
            },
            env,
        );
        ctx.handle_mouse_event(
            MouseEvent {
                kind: MouseKind::Up(MouseButton::Left),
                column: to.0,
                row: to.1,
                modifiers: KeyModifiers::default(),
            },
            env,
        );
    }

    #[test]
    fn a_click_somewhere_else_ends_the_selection_rather_than_stretching_it() {
        // A region is the span between the mark and point, so a click that
        // only moved point would drag one end of it to wherever it landed,
        // leaving a selection over half the file that nobody asked for.
        let (ctx, env) = editor(20);
        drag_select(&ctx, &env, (0, 1), (4, 1));
        assert!(selection(&ctx).is_some(), "the drag made a selection");

        click(&ctx, &env, 2, 8);
        assert_eq!(selection(&ctx), None, "and the click ended it");
        assert_eq!(point(&ctx), (8, 2), "leaving point where it landed");
    }

    #[test]
    fn a_click_inside_the_selection_ends_it_too() {
        // A region is mark-to-point, so there is no version of "keep the
        // selection" that also moves the cursor. Ending it everywhere is the
        // answer that never surprises: the click always means what it looks
        // like it means.
        let (ctx, env) = editor(20);
        drag_select(&ctx, &env, (0, 1), (6, 1));
        click(&ctx, &env, 3, 1);
        assert_eq!(selection(&ctx), None);
        assert_eq!(point(&ctx), (1, 3));
    }

    #[test]
    fn the_mark_is_only_deactivated_and_not_forgotten() {
        // An inactive mark is a place to go back to. `exchange-point-and-mark`
        // still works after a click, which is what tells "ended" from
        // "erased".
        let (ctx, env) = editor(20);
        drag_select(&ctx, &env, (0, 1), (4, 1));
        click(&ctx, &env, 2, 8);
        let mark = ctx
            .with_buffer("*scratch*", |b| b.mark)
            .expect("*scratch*")
            .expect("a mark is still remembered");
        assert!(!mark.active);
    }

    fn selected_text(ctx: &Ctx) -> String {
        let (start, end) = selection(ctx).expect("a selection");
        ctx.with_buffer("*scratch*", |b| b.text.slice(start, end))
            .expect("*scratch*")
    }

    #[test]
    fn a_double_click_selects_the_word_under_the_pointer() {
        // In a mode that names no command for the second click, as
        // fundamental-mode names none: the mark at the start of the word,
        // point at its end.
        let (ctx, env) = editor(20);
        run("(set-major-mode 'fundamental-mode)", &env, &ctx);
        click(&ctx, &env, 2, 3);
        click(&ctx, &env, 2, 3);
        assert_eq!(selected_text(&ctx), "line");
        let (start, end) = selection(&ctx).expect("a selection");
        assert_eq!(point_offset(&ctx), end, "point at the end of the word");
        // And it grows from there, as with the keys.
        run("(forward-char) (forward-char)", &env, &ctx);
        assert_eq!(selection(&ctx), Some((start, end + 2)));
    }

    #[test]
    fn a_double_click_just_past_a_word_selects_that_word() {
        let (ctx, env) = editor(20);
        // Past the end of `line 3': the column is the end of the line, where
        // the digit ends.
        click(&ctx, &env, 30, 3);
        click(&ctx, &env, 30, 3);
        assert_eq!(selected_text(&ctx), "3");
    }

    #[test]
    fn a_double_click_off_a_word_starts_an_empty_selection_there() {
        let (ctx, env) = editor(20);
        let text: String = (0..20).map(|_| "alpha   beta\n").collect();
        ctx.with_buffer_mut("*scratch*", |b| {
            b.text = GapBuffer::from(text.as_str());
            b.text.cursor_move(0, 0);
        });
        compose(&ctx, &env);
        // The middle of the three spaces: no word on either side.
        click(&ctx, &env, 6, 3);
        click(&ctx, &env, 6, 3);
        assert_eq!(
            selection(&ctx),
            Some((point_offset(&ctx), point_offset(&ctx))),
            "an empty region anchored where the click landed"
        );
        run("(forward-char) (forward-char)", &env, &ctx);
        let (start, end) = selection(&ctx).expect("still selecting");
        assert_eq!(end - start, 2);
    }

    #[test]
    fn a_second_click_somewhere_else_is_not_a_double() {
        // The cell has to match. Two deliberate clicks in different places
        // are two clicks, and reading them as a gesture would start a
        // selection every time somebody moved the cursor twice quickly.
        let (ctx, env) = editor(20);
        click(&ctx, &env, 2, 3);
        click(&ctx, &env, 5, 3);
        assert_eq!(selection(&ctx), None);
    }

    #[test]
    fn a_third_click_starts_a_fresh_pair_rather_than_completing_a_second() {
        // Three presses are a pair and then a single. Without forgetting the
        // first pair, presses two and three would read as a second double and
        // the click that was meant to dismiss the selection would remake it.
        let (ctx, env) = editor(20);
        click(&ctx, &env, 2, 3);
        click(&ctx, &env, 2, 3);
        assert!(selection(&ctx).is_some(), "the pair started a selection");
        click(&ctx, &env, 2, 3);
        assert_eq!(selection(&ctx), None, "the third press is a single click");
    }

    #[test]
    fn a_drag_still_selects_from_where_the_button_went_down() {
        // The click that begins a drag deactivates the mark, so the first drag
        // event sets a fresh one: at the click, not where point was before.
        let (ctx, env) = editor(20);
        run("(goto-line 15)", &env, &ctx);
        drag_select(&ctx, &env, (0, 2), (5, 2));
        let (start, end) = selection(&ctx).expect("the drag made a selection");
        assert_eq!(end - start, 5, "five characters of line 2, not a jump");
    }

    // ----------------------------------------------------------------
    // The mouse in the keymaps
    // ----------------------------------------------------------------

    const LEFT: MouseKind = MouseKind::Down(MouseButton::Left);

    /// KIND in the cell (COLUMN, ROW), with the modifiers HELD names, as `C-`.
    fn press(
        ctx: &Ctx,
        env: &Arc<Env<Ctx>>,
        held: &str,
        kind: MouseKind,
        (column, row): (u16, u16),
    ) -> bool {
        let modifiers = KeyModifiers {
            ctrl: held.contains("C-"),
            alt: held.contains("M-"),
            shift: held.contains("S-"),
        };
        let event = MouseEvent {
            kind,
            column,
            row,
            modifiers,
        };
        ctx.handle_mouse_event(event, env)
    }

    fn keys(sequence: &str, ctx: &Ctx, env: &Arc<Env<Ctx>>) {
        for key in parse_key_sequence(sequence).expect("keys") {
            ctx.handle_key_event(key, env);
        }
    }

    #[test]
    fn a_key_of_the_mouse_is_written_back_as_it_is_read() {
        for key in [
            "<mouse-1>",
            "C-<mouse-2>",
            "C-M-S-<mouse-3>",
            "<double-mouse-1>",
            "S-<wheel-up>",
            "C-x C-<wheel-down>",
        ] {
            let read = parse_key_sequence(key).unwrap_or_else(|| panic!("{key}"));
            assert_eq!(describe_keys(&read), key);
        }
        assert!(parse_key_sequence("<mouse-4>").is_none());
    }

    #[test]
    fn a_command_bound_to_a_click_runs_at_the_place_clicked() {
        let (ctx, env) = editor(20);
        run(
            r#"(defun here (n) (setq found (list (point) n)))
               (register-command 'here '("p"))
               (define-key nil "C-<mouse-1>" 'here)
               (define-key nil "M-<mouse-1>" (lambda () (setq found (point))))"#,
            &env,
            &ctx,
        );
        ctx.handle_key_event(parse_key("C-u").expect("a key"), &env);
        assert!(press(&ctx, &env, "C-", LEFT, (2, 3)));
        assert_eq!(point(&ctx), (3, 2));
        // The argument typed before the click is the command's.
        assert_eq!(run("found", &env, &ctx), run("(list 23 4)", &env, &ctx));
        press(&ctx, &env, "M-", LEFT, (1, 0));
        assert_eq!(run("found", &env, &ctx), LispExp::number(1.0));
        // No drag goes on from it, as from a plain click.
        drag(&ctx, &env, 5, 5);
        assert_eq!(point(&ctx), (0, 1));
    }

    #[test]
    fn a_command_that_asks_for_the_place_finds_point_where_it_was() {
        let (ctx, env) = editor(20);
        run(
            r#"(defun there (w l c) (setq found (list w l c (point))))
               (register-command 'there '("e"))
               (define-key nil "C-<mouse-3>" 'there)
               (define-key nil "S-<wheel-down>" 'there)"#,
            &env,
            &ctx,
        );
        let right = MouseKind::Down(MouseButton::Right);
        press(&ctx, &env, "C-", right, (2, 3));
        assert_eq!(run("found", &env, &ctx), run("(list 0 3 2 0)", &env, &ctx));
        press(&ctx, &env, "S-", MouseKind::ScrollDown, (4, 1));
        assert_eq!(run("found", &env, &ctx), run("(list 0 1 4 0)", &env, &ctx));
        // And with no click there is no place.
        let why = eval_str("(call-interactively 'there)", &env, &ctx).expect_err("no click");
        assert!(format!("{why:?}").contains("mouse"), "{why:?}");
    }

    #[test]
    fn a_click_is_looked_up_in_the_buffer_under_the_pointer() {
        let (ctx, env) = editor(20);
        run(
            r#"(make-mode 'other-mode)
               (buffer-create "other" :mode 'other-mode)
               (define-key 'other-mode "C-<mouse-1>" '(setq hit (current-buffer)))
               (setq hit nil)
               (split-window-right) (other-window) (switch-to-buffer "other")
               (other-window)"#,
            &env,
            &ctx,
        );
        compose(&ctx, &env);
        press(&ctx, &env, "C-", LEFT, (2, 3));
        assert!(run("hit", &env, &ctx).is_nil());
        press(&ctx, &env, "C-", LEFT, (60, 3));
        assert_eq!(run("hit", &env, &ctx), LispExp::string("other".into()));
    }

    #[test]
    fn what_no_keymap_binds_does_what_it_always_did() {
        for held in ["", "C-", "M-", "S-", "C-M-"] {
            let (ctx, env) = editor(40);
            // A handler of every key, as a terminal's, is not the mouse's.
            run("(define-key nil \"<char>\" 'self-insert)", &env, &ctx);
            assert!(press(&ctx, &env, held, LEFT, (2, 3)), "{held}");
            assert_eq!(point(&ctx), (3, 2), "{held}");
            press(&ctx, &env, held, LEFT, (2, 3));
            assert_eq!(selected_text(&ctx), "line", "{held}");
            if !held.contains("C-") {
                press(&ctx, &env, held, MouseKind::ScrollDown, (2, 3));
                assert_eq!(scroll_of(&ctx), 3, "{held}");
            }
            let middle = MouseKind::Down(MouseButton::Middle);
            assert!(!press(&ctx, &env, held, middle, (2, 3)));
        }
    }

    #[test]
    fn a_double_click_runs_its_own_binding_or_the_clicks_again() {
        let (ctx, env) = editor(20);
        run(
            r#"(setq n 0)
               (define-key nil "C-<mouse-1>" '(setq n (+ n 1)))
               (define-key nil "M-<double-mouse-1>" '(setq n (+ n 10)))"#,
            &env,
            &ctx,
        );
        press(&ctx, &env, "C-", LEFT, (2, 3));
        press(&ctx, &env, "C-", LEFT, (2, 3));
        assert_eq!(run("n", &env, &ctx), LispExp::number(2.0));
        press(&ctx, &env, "M-", LEFT, (2, 4));
        press(&ctx, &env, "M-", LEFT, (2, 4));
        assert_eq!(run("n", &env, &ctx), LispExp::number(12.0));
    }

    #[test]
    fn a_click_goes_on_with_a_sequence_or_ends_it() {
        let (ctx, env) = editor(40);
        run(
            r#"(setq hit nil)
               (define-key nil "<f5> a" '(setq hit 'a))
               (define-key nil "<f5> <mouse-1>" '(setq hit 'click))"#,
            &env,
            &ctx,
        );
        keys("<f5>", &ctx, &env);
        press(&ctx, &env, "", LEFT, (2, 3));
        assert_eq!(run("hit", &env, &ctx), run("'click", &env, &ctx));
        // One that is bound to nothing ends it, as a key does, and is no
        // click: a wheel turned to look does not.
        keys("<f5>", &ctx, &env);
        press(&ctx, &env, "", MouseKind::ScrollDown, (2, 3));
        assert_eq!(ctx.pending_input(), "<f5>-");
        press(&ctx, &env, "C-", LEFT, (4, 5));
        assert_eq!(ctx.pending_input(), "");
        assert_eq!(ctx.get_echo_message(), "<f5> C-<mouse-1> is undefined");
        keys("a", &ctx, &env);
        assert_eq!(run("hit", &env, &ctx), run("'click", &env, &ctx));
    }

    #[test]
    fn a_click_ends_an_offer_and_not_a_question() {
        for (release, stays) in [("'release", false), ("", true)] {
            let (ctx, env) = editor(40);
            let map = format!("(set-transient-keymap '((\"y\" . ignore)) \"?\" {release})");
            run(&map, &env, &ctx);
            press(&ctx, &env, "", MouseKind::ScrollDown, (2, 3));
            assert!(ctx.modes(|modes| modes.transient().is_some()));
            press(&ctx, &env, "", LEFT, (2, 3));
            assert_eq!(ctx.modes(|modes| modes.transient().is_some()), stays);
        }
    }

    #[test]
    fn a_click_is_given_to_what_waits_for_a_key() {
        let (ctx, env) = editor(40);
        run("(define-key nil \"C-<mouse-1>\" 'undo)", &env, &ctx);
        for (held, kind, expected) in [
            ("", LEFT, r#"'("<mouse-1>" (mouse-set-point) "mouse")"#),
            ("C-", LEFT, r#"'("C-<mouse-1>" (undo) "global")"#),
            (
                "",
                MouseKind::Down(MouseButton::Middle),
                r#"'("<mouse-2>" nil nil)"#,
            ),
        ] {
            run(
                "(read-key-sequence (lambda (k target s) (setq got (list k target s))))",
                &env,
                &ctx,
            );
            press(&ctx, &env, "", MouseKind::ScrollDown, (2, 3));
            press(&ctx, &env, held, kind, (2, 3));
            assert_eq!(run("got", &env, &ctx), run(expected, &env, &ctx));
            assert_eq!(point(&ctx).1, 0, "nothing was clicked");
        }
    }

    #[test]
    fn a_click_with_shift_extends_the_selection_and_a_drag_goes_on() {
        let (ctx, env) = editor(20);
        run(
            "(define-key nil \"S-<mouse-1>\" 'mouse-extend-region)",
            &env,
            &ctx,
        );
        click(&ctx, &env, 2, 1);
        press(&ctx, &env, "S-", LEFT, (4, 1));
        assert_eq!(selected_text(&ctx), "ne");
        press(&ctx, &env, "S-", LEFT, (0, 1));
        assert_eq!(selected_text(&ctx), "li");
        drag(&ctx, &env, 6, 1);
        assert_eq!(selected_text(&ctx), "ne 1");
    }
}
