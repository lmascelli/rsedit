//! Two windows on one buffer: each keeps its own view, and its own point.
//!
//! A prompt can move point in the view that opened it. The other views
//! retain their own positions. Each window remembers where point was
//! while its view followed it, in a marker that the edits move, and getting
//! focus back puts point there.
//! Composing a frame records it, and so does leaving the window: a frame is
//! composed after every command typed, but not between the keys of a macro,
//! nor between the forms of a function.
//!
//! Design: `doc/architettura-editor.typ, <composizione>`.
#[cfg(test)]
mod tests {
    use crate::buffer::{BufferTrait, gap_buffer::GapBuffer};
    use crate::editor::{EditorState, create_global_env};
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

    /// An editor showing LINES numbered lines, split in two, with a frame
    /// composed so both windows know how tall they are.
    fn split_editor(lines: usize) -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        env.set_variable("frame-width".into(), LispExp::number(W as f64));
        env.set_variable("frame-height".into(), LispExp::number(H as f64));
        let text: String = (0..lines).map(|n| format!("line {n}\n")).collect();
        ctx.with_buffer_mut("*scratch*", |b| {
            b.text = GapBuffer::from(text.as_str());
            b.text.cursor_move(0, 0);
        });
        run("(split-window-below)", &env, &ctx);
        compose(&ctx, &env);
        (ctx, env)
    }

    /// Lay out a frame, which is what records each window's scroll and point.
    fn compose(ctx: &Ctx, env: &Arc<Env<Ctx>>) {
        let _ = ctx.snapshot(env, W, H);
    }

    /// The first line of text window INDEX is showing.
    fn top_line_of(ctx: &Ctx, env: &Arc<Env<Ctx>>, index: usize) -> String {
        ctx.snapshot(env, W, H).views[index]
            .lines
            .first()
            .cloned()
            .unwrap_or_default()
    }

    /// The line point is on, in the scratch buffer.
    fn point_line(ctx: &Ctx) -> usize {
        ctx.with_buffer("*scratch*", |b| b.text.cursor_pos().0)
            .expect("*scratch*")
    }

    /// Put point on the first character of LINE.
    fn goto_line(ctx: &Ctx, env: &Arc<Env<Ctx>>, line: usize) {
        let offset = ctx
            .with_buffer("*scratch*", |b| b.text.cursor_2d_to_1d(line, 0))
            .expect("*scratch*");
        run(&format!("(goto-char {offset})"), env, ctx);
    }

    /// Move point without going through the focused window, the way incremental
    /// search does when the minibuffer has the keyboard.
    fn move_point_from_elsewhere(ctx: &Ctx, line: usize) {
        ctx.with_buffer_mut("*scratch*", |b| b.text.cursor_move(line, 0));
    }

    // ----------------------------------------------------------------
    // The view
    // ----------------------------------------------------------------

    #[test]
    fn moving_point_in_one_window_leaves_the_others_view_alone() {
        // Point moving in one window, and the other window's view staying.
        let (ctx, env) = split_editor(400);
        let others_top = top_line_of(&ctx, &env, 1);

        goto_line(&ctx, &env, 300);
        compose(&ctx, &env);

        assert_eq!(
            top_line_of(&ctx, &env, 1),
            others_top,
            "the window nobody is standing in should not have moved"
        );
    }

    #[test]
    fn the_focused_window_still_follows_point() {
        // The other half: the focused window does follow.
        let (ctx, env) = split_editor(400);
        let mine_top = top_line_of(&ctx, &env, 0);

        goto_line(&ctx, &env, 300);
        compose(&ctx, &env);

        assert_ne!(
            top_line_of(&ctx, &env, 0),
            mine_top,
            "the window point is in has to bring it into view"
        );
        assert!(top_line_of(&ctx, &env, 0).contains("line 2"));
    }

    #[test]
    fn search_follows_only_the_window_that_opened_the_prompt() {
        for origin in [0, 1] {
            let (ctx, env) = split_editor(400);
            if origin == 1 {
                run("(other-window)", &env, &ctx);
            }
            let other = 1 - origin;
            let before = top_line_of(&ctx, &env, other);
            run(r#"(minibuffer-read "P:" nil nil nil)"#, &env, &ctx);
            move_point_from_elsewhere(&ctx, 300);
            compose(&ctx, &env);
            assert!(top_line_of(&ctx, &env, origin).contains("line 2"));
            assert_eq!(top_line_of(&ctx, &env, other), before);
        }
    }

    // ----------------------------------------------------------------
    // The point
    // ----------------------------------------------------------------

    #[test]
    fn each_window_keeps_its_own_point() {
        // The whole feature: be in two places in one file at once.
        let (ctx, env) = split_editor(400);
        goto_line(&ctx, &env, 5);
        compose(&ctx, &env);

        run("(other-window)", &env, &ctx);
        compose(&ctx, &env);
        goto_line(&ctx, &env, 200);
        compose(&ctx, &env);

        run("(other-window)", &env, &ctx);
        assert_eq!(point_line(&ctx), 5, "back where this window left off");

        run("(other-window)", &env, &ctx);
        assert_eq!(
            point_line(&ctx),
            200,
            "and the other one kept its place too"
        );
    }

    #[test]
    fn a_window_keeps_its_point_across_an_edit_in_the_other_one() {
        // Typing in one window does not drag the other's cursor along.
        let (ctx, env) = split_editor(400);
        goto_line(&ctx, &env, 5);
        compose(&ctx, &env);
        run("(other-window)", &env, &ctx);
        compose(&ctx, &env);
        goto_line(&ctx, &env, 200);
        compose(&ctx, &env);
        run(r#"(self-insert "x")"#, &env, &ctx);
        compose(&ctx, &env);

        run("(other-window)", &env, &ctx);
        assert_eq!(point_line(&ctx), 5);
    }

    #[test]
    fn a_fresh_split_adopts_point_rather_than_resetting_it() {
        // A window that has never been composed answers `None`, and the right
        // thing for a new window is to take the point that is already there --
        // not to drag it to the top of the file.
        let (ctx, env) = split_editor(400);
        goto_line(&ctx, &env, 100);
        compose(&ctx, &env);
        run("(split-window-below)", &env, &ctx);

        run("(other-window)", &env, &ctx);
        assert_eq!(
            point_line(&ctx),
            100,
            "the new window starts where you were, not at offset zero"
        );
    }

    #[test]
    fn a_remembered_point_is_clamped_when_the_buffer_shrinks() {
        // Window points are markers, which the edits move, but text replaced
        // wholesale moves no marker, so one can outlive the text it described.
        // Clamped rather than refused: landing at the end of a buffer that
        // got shorter is the only answer that is always available.
        let (ctx, env) = split_editor(400);
        run("(other-window)", &env, &ctx);
        compose(&ctx, &env);
        goto_line(&ctx, &env, 350);
        compose(&ctx, &env);
        run("(other-window)", &env, &ctx);

        ctx.with_buffer_mut("*scratch*", |b| {
            b.text = GapBuffer::from("one\ntwo\n");
            b.text.cursor_move(0, 0);
        });

        run("(other-window)", &env, &ctx);
        let (point, length) = {
            ctx.with_buffer("*scratch*", |buf| {
                (buf.text.cursor_pos_1d(), buf.text.len())
            })
            .expect("*scratch*")
        };
        assert_eq!(
            point, length,
            "a point past the end of a shrunken buffer lands at the end of it"
        );
    }

    #[test]
    fn a_window_s_point_moves_with_text_inserted_above_it_in_the_other() {
        // A marker, not an offset: going back finds the same text, which the
        // lines typed in the other window have pushed down.
        let (ctx, env) = split_editor(400);
        goto_line(&ctx, &env, 5);
        run("(forward-char 2)", &env, &ctx);
        compose(&ctx, &env);
        run("(other-window)", &env, &ctx);
        compose(&ctx, &env);
        goto_line(&ctx, &env, 0);
        run(r#"(insert "new\nnew\nnew\n")"#, &env, &ctx);
        compose(&ctx, &env);

        run("(other-window)", &env, &ctx);
        let (point, line_5) = ctx
            .with_buffer("*scratch*", |b| {
                (
                    b.text.cursor_pos(),
                    b.text.cursor_2d_to_1d(8, 2) == b.text.cursor_pos_1d(),
                )
            })
            .expect("*scratch*");
        assert_eq!(point, (8, 2), "on `line 5` still, three lines down");
        assert!(line_5);

        run("(other-window)", &env, &ctx);
        assert_eq!(
            point_line(&ctx),
            3,
            "and the other window after what it typed"
        );
    }

    /// The status line of window INDEX.
    fn mode_line_of(ctx: &Ctx, env: &Arc<Env<Ctx>>, index: usize) -> String {
        ctx.snapshot(env, W, H).views[index]
            .mode_line
            .clone()
            .expect("a tiled window has one")
    }

    #[test]
    fn each_status_line_says_where_its_own_window_is() {
        // `C-x 2` on a long buffer, point below what the lower half shows: the
        // upper window follows point, the lower stays at the top of the text,
        // with its point there, and says so.
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        let text: String = (0..400).map(|n| format!("line {n}\n")).collect();
        ctx.with_buffer_mut("*scratch*", |b| {
            b.text = GapBuffer::from(text.as_str());
            b.text.cursor_move(0, 0);
        });
        run(r#"(setq mode-line-format "L%l C%c %p")"#, &env, &ctx);
        goto_line(&ctx, &env, 14);
        compose(&ctx, &env);
        run("(split-window-below)", &env, &ctx);
        compose(&ctx, &env);

        let upper = mode_line_of(&ctx, &env, 0);
        assert!(
            upper.starts_with("L15 C0 ") && upper.ends_with('%'),
            "{upper:?}"
        );
        assert_eq!(mode_line_of(&ctx, &env, 1), "L1 C0 Top");

        // Focused, the lower window gets its own point back: nothing moves.
        run("(other-window)", &env, &ctx);
        assert_eq!(point_line(&ctx), 0);
        assert_eq!(mode_line_of(&ctx, &env, 1), "L1 C0 Top");
        assert_eq!(
            mode_line_of(&ctx, &env, 0),
            upper,
            "the upper keeps its own"
        );

        // A line typed above the upper window's point moves it, not its view.
        run(r#"(insert "x\n")"#, &env, &ctx);
        compose(&ctx, &env);
        let moved = mode_line_of(&ctx, &env, 0);
        assert_eq!(moved, upper.replacen("L15", "L16", 1), "{moved:?}");
        assert_eq!(mode_line_of(&ctx, &env, 1), "L2 C0 Top");
    }

    #[test]
    fn closing_a_window_takes_its_point_with_it() {
        // Each point is a marker every edit moves: one left behind by a
        // closed window, or by a window shown another buffer, is not kept.
        let (ctx, env) = split_editor(40);
        let markers = |ctx: &Ctx| {
            ctx.with_buffer("*scratch*", |b| b.markers.len())
                .expect("*scratch*")
        };
        assert_eq!(markers(&ctx), 2, "one point for each window");

        run("(split-window-below)", &env, &ctx);
        compose(&ctx, &env);
        assert_eq!(markers(&ctx), 3, "a split has a point of its own");
        run("(delete-window)", &env, &ctx);
        compose(&ctx, &env);
        assert_eq!(markers(&ctx), 2);
        run("(delete-other-windows)", &env, &ctx);
        compose(&ctx, &env);
        assert_eq!(markers(&ctx), 1);

        run(
            r#"(buffer-create "other") (switch-to-buffer "other")"#,
            &env,
            &ctx,
        );
        compose(&ctx, &env);
        assert_eq!(markers(&ctx), 0, "the window shows another buffer");
    }

    // ----------------------------------------------------------------
    // Between two frames
    // ----------------------------------------------------------------

    #[test]
    fn a_window_left_with_no_frame_since_point_moved_keeps_its_point() {
        // What a macro does, and a function: move, go to the other window,
        // move there, and come back.
        let (ctx, env) = split_editor(400);
        goto_line(&ctx, &env, 5);
        run("(other-window)", &env, &ctx);
        goto_line(&ctx, &env, 200);
        run("(other-window)", &env, &ctx);
        assert_eq!(point_line(&ctx), 5);
        run("(other-window)", &env, &ctx);
        assert_eq!(point_line(&ctx), 200);

        // By name too, and to the window that has focus already, as a click
        // in it does.
        goto_line(&ctx, &env, 100);
        run("(select-window (selected-window))", &env, &ctx);
        assert_eq!(point_line(&ctx), 100);

        // A window just split has a point of its own once it is left, and the
        // one that closes gives focus to a window that is where it was.
        run("(split-window-below) (other-window)", &env, &ctx);
        assert_eq!(point_line(&ctx), 100, "the point it was split at");
        goto_line(&ctx, &env, 300);
        run("(other-window -1)", &env, &ctx);
        assert_eq!(point_line(&ctx), 100);
        run("(other-window)", &env, &ctx);
        assert_eq!(point_line(&ctx), 300);
        run("(delete-window)", &env, &ctx);
        assert_eq!(point_line(&ctx), 5, "the first window's");
    }

    #[test]
    fn what_closes_leaves_point_where_it_took_it() {
        // A prompt, a popup, and a popup whose buffer is closed. Point moved
        // before it opened, and while it was open, as a search moves it: no
        // frame has seen it at either place.
        for (open, close) in [
            (
                r#"(minibuffer-read "P:" nil nil nil)"#,
                "(minibuffer-cancel)",
            ),
            (
                r#"(make-floating-window "pop" 0 0 10 3)"#,
                "(close-floating-window)",
            ),
            (
                r#"(make-floating-window "pop" 0 0 10 3)"#,
                r#"(close-buffer "pop")"#,
            ),
        ] {
            let (ctx, env) = split_editor(400);
            goto_line(&ctx, &env, 5);
            run(open, &env, &ctx);
            assert_eq!(point_line(&ctx), 5, "after {open}");
            move_point_from_elsewhere(&ctx, 300);
            run(close, &env, &ctx);
            assert_eq!(point_line(&ctx), 300, "after {close}");
            compose(&ctx, &env);
            assert_eq!(point_line(&ctx), 300, "after {close}, and a frame");

            run("(other-window)", &env, &ctx);
            assert_eq!(point_line(&ctx), 0, "the other window has its own");
            run("(other-window)", &env, &ctx);
            assert_eq!(point_line(&ctx), 300);
        }
    }

    #[test]
    fn a_prompt_closing_leaves_the_view_alone() {
        // The window behind it is not shown its buffer anew, which would put
        // point's line in the middle of it.
        let (ctx, env) = split_editor(400);
        goto_line(&ctx, &env, 300);
        run("(recenter 0)", &env, &ctx);
        let top = top_line_of(&ctx, &env, 0);
        assert!(top.contains("line 300"), "{top}");

        run(r#"(minibuffer-read "P:" nil nil nil)"#, &env, &ctx);
        assert_eq!(top_line_of(&ctx, &env, 0), top);
        run("(minibuffer-cancel)", &env, &ctx);
        assert_eq!(top_line_of(&ctx, &env, 0), top);
    }

    #[test]
    fn a_prompt_focused_again_gives_point_back_to_the_window_behind_it() {
        // From the prompt to the other window on the same buffer, and back:
        // the view behind the prompt is the one that follows point, and point
        // is where that view had it.
        let (ctx, env) = split_editor(400);
        goto_line(&ctx, &env, 5);
        run(r#"(minibuffer-read "P:" nil nil nil)"#, &env, &ctx);
        run("(other-window -1)", &env, &ctx);
        goto_line(&ctx, &env, 200);
        compose(&ctx, &env);

        run("(other-window)", &env, &ctx);
        assert!(ctx.with_current_buffer(|buf| buf.name.contains("Minibuffer")));
        assert_eq!(point_line(&ctx), 5);
        run("(minibuffer-cancel)", &env, &ctx);
        assert_eq!(point_line(&ctx), 5);
        run("(other-window)", &env, &ctx);
        assert_eq!(point_line(&ctx), 200);
    }

    #[test]
    fn a_floating_window_taking_focus_does_not_move_the_buffers_point() {
        // Only tiled windows remember a point. A prompt is not in the layout,
        // so focusing it restores nothing -- which is what lets incremental
        // search move point from inside one.
        let (ctx, env) = split_editor(400);
        goto_line(&ctx, &env, 50);
        compose(&ctx, &env);

        run(r#"(minibuffer-read "P:" nil nil nil)"#, &env, &ctx);

        assert_eq!(
            point_line(&ctx),
            50,
            "opening a prompt left the file's point where it was"
        );
    }
}
