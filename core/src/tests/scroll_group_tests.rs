//! Windows that scroll together: whichever is scrolled, and however, the
//! others are at the same row, wrapped lines and virtual text counted alike,
//! and the point of each stays in sight.
//!
//! Design: `doc/architettura-editor.typ, <scorrimento-insieme>`.
#[cfg(test)]
mod tests {
    use crate::buffer::{BufferTrait, gap_buffer::GapBuffer};
    use crate::editor::{EditorState, create_global_env};
    use crate::input::{MouseEvent, MouseKind};
    use crate::tests::shipped::module_source;
    use crate::ui::RenderableWindowView;
    use risp::{Env, LispExp, Parser, eval};
    use std::sync::Arc;

    type Ctx = EditorState<GapBuffer>;

    /// Rows of text in each window.
    const H: usize = 5;

    fn run(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> LispExp<Ctx> {
        let ast = Parser::new(&format!("(progn {src})"))
            .next()
            .expect("the test must parse");
        eval(&ast, env.clone(), ctx).unwrap_or_else(|why| panic!("evaluating {src}: {why:?}"))
    }

    /// Returns an editor with two windows side by side, buffers "left" and
    /// "right" in them, each of LINES lines "l0", "l1"… and "r0", "r1"…, in
    /// one scroll group, the left one focused.
    fn pair(lines: usize) -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("editor");
        env.set_variable("mouse-mode".into(), LispExp::t());
        for module in ["commands", "debug", "common-keymaps", "visual-line"] {
            run(&module_source(module), &env, &ctx);
        }
        for (name, letter) in [("left", 'l'), ("right", 'r')] {
            let text: Vec<String> = (0..lines).map(|n| format!("{letter}{n}")).collect();
            run(
                &format!(
                    "(buffer-create \"{name}\")
                     (with-current-buffer \"{name}\"
                       (lambda () (insert \"{}\") (goto-char 0)))",
                    text.join("\\n")
                ),
                &env,
                &ctx,
            );
        }
        run(
            r#"(switch-to-buffer "left") (split-window-right) (other-window 1)
               (switch-to-buffer "right") (other-window 1)
               (dolist (window (window-list)) (set-window-scroll-group window 'pair))"#,
            &env,
            &ctx,
        );
        views(&ctx, &env);
        (ctx, env)
    }

    fn views(ctx: &Ctx, env: &Arc<Env<Ctx>>) -> Vec<RenderableWindowView> {
        run(r#"(message "")"#, env, ctx);
        ctx.snapshot(env, 41, H + 2).views
    }

    /// Returns the first row of each window.
    fn tops(ctx: &Ctx, env: &Arc<Env<Ctx>>) -> Vec<String> {
        views(ctx, env)
            .iter()
            .map(|view| view.lines[0].trim_end().to_string())
            .collect()
    }

    fn wheel(ctx: &Ctx, env: &Arc<Env<Ctx>>, kind: MouseKind, column: u16) {
        ctx.handle_mouse_event(
            MouseEvent {
                kind,
                column,
                row: 1,
                modifiers: Default::default(),
            },
            env,
        );
    }

    /// Returns the line point is on in the buffer NAME.
    fn point_line(ctx: &Ctx, name: &str) -> usize {
        ctx.with_buffer(name, |buf| buf.text.cursor_pos().0)
            .expect("the buffer")
    }

    #[test]
    fn point_and_commands_and_the_wheel_take_both_windows_along() {
        let (ctx, env) = pair(100);
        run("(goto-char (point-min)) (next-line 30)", &env, &ctx);
        let both = tops(&ctx, &env);
        assert_eq!(both, ["l28", "r28"], "point's line in the middle");
        run("(scroll-up-command)", &env, &ctx);
        assert_eq!(tops(&ctx, &env), ["l31", "r31"]);
        run("(recenter 0)", &env, &ctx);
        let line = point_line(&ctx, "left");
        assert_eq!(tops(&ctx, &env), [format!("l{line}"), format!("r{line}")]);
        // Over the focused window, and over the other.
        wheel(&ctx, &env, MouseKind::ScrollDown, 1);
        assert_eq!(
            tops(&ctx, &env),
            [format!("l{}", line + 3), format!("r{}", line + 3)]
        );
        wheel(&ctx, &env, MouseKind::ScrollDown, 30);
        assert_eq!(
            tops(&ctx, &env),
            [format!("l{}", line + 6), format!("r{}", line + 6)]
        );
        run("(scroll-other-window -4)", &env, &ctx);
        let both = tops(&ctx, &env);
        assert_eq!(both, [format!("l{}", line + 2), format!("r{}", line + 2)]);
    }

    #[test]
    fn the_point_of_each_stays_in_sight() {
        let (ctx, env) = pair(100);
        // The other window is scrolled from under the focused one's point.
        for _ in 0..5 {
            wheel(&ctx, &env, MouseKind::ScrollDown, 30);
        }
        let drawn = views(&ctx, &env);
        assert_eq!(drawn[0].lines[0].trim_end(), "l15");
        assert_eq!(point_line(&ctx, "left"), 15);
        assert_eq!(drawn[0].cursor_rel_pos, Some((0, 0)));
        // And the other's point is where a move of the focus finds it.
        run("(other-window 1)", &env, &ctx);
        let drawn = views(&ctx, &env);
        assert_eq!(drawn[1].lines[0].trim_end(), "r15", "nothing scrolls");
        assert_eq!(drawn[1].cursor_rel_pos, Some((0, 0)));
        assert_eq!(point_line(&ctx, "right"), 15);
        // Back up, to the last row this time.
        run("(goto-char (point-min))", &env, &ctx);
        assert_eq!(tops(&ctx, &env), ["l0", "r0"]);
        run("(other-window 1)", &env, &ctx);
        assert_eq!(views(&ctx, &env)[0].cursor_rel_pos, Some((0, H - 1)));
    }

    #[test]
    fn rows_of_virtual_text_are_counted_on_each_side() {
        let (ctx, env) = pair(100);
        // Three lines the right has not: "r10" is beside "l13".
        run(
            r#"(with-current-buffer "right"
                 (lambda ()
                   (goto-char (point-min)) (forward-line 10)
                   (make-virtual-text (point) "\n\n" nil 0 'a :rows 'above :fill "/")))"#,
            &env,
            &ctx,
        );
        run(
            "(goto-char (point-min)) (forward-line 11) (recenter 0)",
            &env,
            &ctx,
        );
        let drawn = views(&ctx, &env);
        assert_eq!(drawn[0].lines[0].trim_end(), "l11");
        assert_eq!(
            drawn[1]
                .lines
                .iter()
                .map(|l| l.trim_end())
                .collect::<Vec<_>>(),
            [
                "/".repeat(20).as_str(),
                "/".repeat(20).as_str(),
                "r10",
                "r11",
                "r12"
            ]
        );
        // From the side that has them, a row at a time.
        run("(other-window 1)", &env, &ctx);
        let mut seen = Vec::new();
        for _ in 0..4 {
            run("(scroll-up-command 1)", &env, &ctx);
            seen.push(tops(&ctx, &env));
        }
        assert_eq!(
            seen,
            [
                ["l12", "////////////////////"],
                ["l13", "r10"],
                ["l14", "r11"],
                ["l15", "r12"]
            ]
        );
        // Rows put above the ones in sight: the focused window keeps its
        // line, and the other comes after.
        run(
            r#"(make-virtual-text 0 "x\ny" nil 0 'b :rows 'above)"#,
            &env,
            &ctx,
        );
        assert_eq!(tops(&ctx, &env), ["l17", "r12"]);
    }

    #[test]
    fn without_the_focus_the_window_that_moved_is_followed() {
        let (ctx, env) = pair(100);
        run(
            r#"(split-window-below) (other-window 1) (switch-to-buffer "*scratch*")"#,
            &env,
            &ctx,
        );
        views(&ctx, &env);
        let named = |ctx: &Ctx, env: &Arc<Env<Ctx>>, name: &str| {
            let drawn = views(ctx, env);
            let view = drawn.iter().find(|view| view.buffer_name == name);
            view.expect("a view").lines[0].trim_end().to_string()
        };
        for (name, lines) in [("right", 9), ("left", 4), ("right", -6)] {
            let id = ctx
                .tiled_window_ids()
                .into_iter()
                .find(|id| ctx.window_buffer_of(*id).as_deref() == Some(name))
                .expect("a window");
            assert!(ctx.scroll_window_by(id, lines));
            views(&ctx, &env);
        }
        assert_eq!(named(&ctx, &env, "left"), "l7");
        assert_eq!(named(&ctx, &env, "right"), "r7");
    }

    #[test]
    fn the_shorter_of_two_stops_at_its_last_row_and_is_found_again() {
        let (ctx, env) = pair(40);
        run(
            r#"(with-current-buffer "right"
                 (lambda () (delete-region 40 (point-max)) (goto-char 0)))"#,
            &env,
            &ctx,
        );
        let last = ctx
            .with_buffer("right", |buf| buf.text.line_count() - 1)
            .expect("a buffer");
        run("(goto-char (point-max))", &env, &ctx);
        let both = tops(&ctx, &env);
        assert_eq!(both[0], "l37", "the last line in the middle");
        assert_eq!(
            both[1],
            ctx.with_buffer("right", |buf| buf.text.get_lines(last, last + 1).concat())
                .expect("a buffer")
        );
        run("(goto-char (point-min))", &env, &ctx);
        assert_eq!(tops(&ctx, &env), ["l0", "r0"]);
    }

    #[test]
    fn the_columns_go_together_but_for_a_window_that_wraps() {
        let (ctx, env) = pair(3);
        for name in ["left", "right"] {
            run(
                &format!(
                    "(with-current-buffer \"{name}\"
                       (lambda () (goto-char 0) (insert (make-string 60 \"{name}\"))
                                  (goto-char 0)))"
                ),
                &env,
                &ctx,
            );
        }
        run("(goto-char 50)", &env, &ctx);
        let drawn = views(&ctx, &env);
        let scrolled = ctx.windows(|windows| {
            let tiled = windows.tiled_ids().into_iter();
            tiled
                .filter_map(|id| windows.root().window(id))
                .map(|win| win.scroll_x)
                .collect::<Vec<_>>()
        });
        assert_eq!(scrolled[0], scrolled[1]);
        assert!(scrolled[0] > 30, "{scrolled:?}");
        assert!(drawn[1].lines[0].starts_with('$'), "{:?}", drawn[1].lines);
        run(
            r#"(with-current-buffer "right" (lambda () (visual-line-mode 1)))"#,
            &env,
            &ctx,
        );
        let drawn = views(&ctx, &env);
        assert!(drawn[1].lines[0].starts_with('r'), "{:?}", drawn[1].lines);
        assert!(drawn[0].lines[0].starts_with('$'), "the left one stays");
    }

    #[test]
    fn a_wrapped_line_counts_as_one() {
        let (ctx, env) = pair(60);
        run(
            r#"(with-current-buffer "right"
                 (lambda ()
                   (visual-line-mode 1)
                   (goto-char (point-min)) (forward-line 10)
                   (insert "a long line that takes more than one row of the window ")
                   (goto-char 0)))"#,
            &env,
            &ctx,
        );
        run(
            "(goto-char (point-min)) (forward-line 11) (recenter 0)",
            &env,
            &ctx,
        );
        assert_eq!(tops(&ctx, &env), ["l11", "r11"]);
        run(
            "(goto-char (point-min)) (forward-line 10) (recenter 0)",
            &env,
            &ctx,
        );
        assert_eq!(tops(&ctx, &env), ["l10", "a long line that"]);
    }

    #[test]
    fn a_window_showing_another_buffer_scrolls_alone_until_it_is_back() {
        let (ctx, env) = pair(100);
        run(
            r#"(other-window 1) (switch-to-buffer "*scratch*")"#,
            &env,
            &ctx,
        );
        assert!(run("(window-scroll-group)", &env, &ctx).is_nil());
        run(
            "(other-window 1) (goto-char (point-min)) (forward-line 50)",
            &env,
            &ctx,
        );
        let both = tops(&ctx, &env);
        assert_eq!(both[0], "l48");
        run(
            r#"(other-window 1) (switch-to-buffer "right") (other-window 1)"#,
            &env,
            &ctx,
        );
        assert_eq!(tops(&ctx, &env), ["l48", "r48"]);
        assert_eq!(
            format!("{:?}", run("(window-scroll-group)", &env, &ctx)),
            "pair"
        );
    }

    #[test]
    fn a_window_leaves_the_group_and_a_split_does_not_join_it() {
        let (ctx, env) = pair(100);
        run("(split-window-below)", &env, &ctx);
        let groups = run("(mapcar 'window-scroll-group (window-list))", &env, &ctx);
        assert_eq!(format!("{groups:?}"), "(pair nil pair)");
        run("(delete-window (nth 1 (window-list)))", &env, &ctx);
        assert!(run("(set-window-scroll-group nil nil)", &env, &ctx).is_truthy());
        run("(goto-char (point-min)) (forward-line 50)", &env, &ctx);
        assert_eq!(tops(&ctx, &env), ["l48", "r0"]);
        assert!(run("(set-window-scroll-group 999 'pair)", &env, &ctx).is_nil());
        assert!(run("(window-scroll-group 999)", &env, &ctx).is_nil());
    }

    #[test]
    fn a_renamed_buffer_stays_in_the_group() {
        let (ctx, env) = pair(100);
        run(r#"(rename-buffer "other left")"#, &env, &ctx);
        run("(goto-char (point-min)) (forward-line 50)", &env, &ctx);
        assert_eq!(tops(&ctx, &env), ["l48", "r48"]);
    }
}
