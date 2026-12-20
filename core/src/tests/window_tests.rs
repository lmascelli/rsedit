//! Splitting the frame, closing windows, and moving between them.
//!
//! Design: `doc/architettura-editor.typ, <primitive-finestre>`.
#[cfg(test)]
mod tests {
    use crate::buffer::gap_buffer::GapBuffer;
    use crate::editor::{EditorState, create_global_env};
    use crate::input::{KeyCode, KeyEvent, KeyModifiers};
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

    fn editor() -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        env.set_variable("frame-width".into(), LispExp::number(W as f64));
        env.set_variable("frame-height".into(), LispExp::number(H as f64));
        for name in ["commands", "debug", "winner"] {
            eval_str(&crate::tests::shipped::module_source(name), &env, &ctx).unwrap();
        }
        (ctx, env)
    }

    #[test]
    fn windmove_obeys_geometry_and_skips_temporary_windows() {
        let (ctx, env) = editor();
        let run = |s| eval_str(s, &env, &ctx).unwrap();
        run("(split-window-right) (windmove-right) (split-window-below)");
        let ids = ctx.windows(|w| w.tiled_ids());
        assert_eq!(ctx.get_focused_window_id(), ids[1]);
        tiled(&ctx, &env);
        run("(windmove-down)");
        assert_eq!(ctx.get_focused_window_id(), ids[2]);
        run(r#"(buffer-create "strip") (display-buffer-at-bottom "strip" 3)"#);
        assert!(run("(windmove-down)").is_nil());
        run("(windmove-left)");
        assert_eq!(ctx.get_focused_window_id(), ids[0]);
        assert!(run("(windmove-left)").is_nil());
    }

    #[test]
    fn winner_restores_the_topology_buffers_and_focus_and_branches_on_a_new_split() {
        let (ctx, env) = editor();
        let run = |s| eval_str(s, &env, &ctx).unwrap();
        run(
            r#"(split-window-right 31) (other-window) (buffer-create "note")
               (switch-to-buffer "note") (split-window-below)"#,
        );
        let before = tiled(&ctx, &env);
        run("(delete-other-windows) (winner-undo)");
        let after = tiled(&ctx, &env);
        assert_eq!(before, after);
        assert_eq!(ctx.get_current_buffer_name(), "note");
        run("(winner-redo)");
        assert_eq!(windows(&ctx), 1);
        run("(winner-undo) (split-window-right)");
        assert!(run("(winner-redo)").is_nil());
        assert_eq!(windows(&ctx), 4);
    }

    #[test]
    fn winner_preserves_distinct_window_points_and_does_not_undo_text() {
        let (ctx, env) = editor();
        let run = |s| eval_str(s, &env, &ctx).unwrap();
        run(r#"(insert "abcdef") (goto-char 2) (split-window-right)"#);
        tiled(&ctx, &env);
        run("(other-window) (goto-char 4)");
        tiled(&ctx, &env);
        run("(delete-window) (winner-undo)");
        assert!(run("(= (point) 4)").is_truthy());
        run("(other-window)");
        assert!(run("(= (point) 2)").is_truthy());
        run(r#"(insert "Q")"#);
        tiled(&ctx, &env);
        run("(winner-redo)");
        assert!(run(r#"(equal (buffer-string) "abQcdef")"#).is_truthy());
    }

    #[test]
    fn winner_does_not_restore_prompts_or_dead_buffers() {
        let (ctx, env) = editor();
        let run = |s| eval_str(s, &env, &ctx).unwrap();
        run(
            r#"(split-window-right) (other-window) (buffer-create "note")
               (switch-to-buffer "note") (delete-window) (kill-buffer "note")"#,
        );
        run(r#"(buffer-create "strip") (display-buffer-at-bottom "strip" 3)"#);
        assert!(run("(winner-undo)").is_nil());
        run("(delete-window (nth 1 (window-list))) (winner-undo)");
        assert_eq!(windows(&ctx), 1);
        assert!(ctx.has_buffer(&ctx.get_current_buffer_name()));
    }

    fn windows(ctx: &Ctx) -> usize {
        ctx.window_count()
    }

    /// The tiled windows of a rendered frame, in layout order.
    fn tiled(ctx: &Ctx, env: &Arc<Env<Ctx>>) -> Vec<crate::ui::RenderableWindowView> {
        ctx.snapshot(env, W, H)
            .views
            .into_iter()
            .filter(|v| !v.has_border)
            .collect()
    }

    /// The rules drawn between the tiled windows of a rendered frame.
    fn separators(ctx: &Ctx, env: &Arc<Env<Ctx>>) -> Vec<crate::ui::Separator> {
        ctx.snapshot(env, W, H).separators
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

    fn plain() -> KeyModifiers {
        KeyModifiers::default()
    }

    // ---------------- splitting ----------------

    #[test]
    fn a_split_makes_two_windows_showing_the_same_buffer() {
        let (ctx, env) = editor();
        assert_eq!(windows(&ctx), 1);

        eval_str("(split-window-below)", &env, &ctx).expect("split");
        assert_eq!(windows(&ctx), 2);

        let views = tiled(&ctx, &env);
        assert_eq!(views.len(), 2);
        assert_eq!(
            views[0].buffer_name, views[1].buffer_name,
            "a split shows one buffer twice, not a jump somewhere else"
        );
    }

    /// Focus stays where it was, as in Emacs, and the window you were in keeps
    /// the first half -- the top after `split-window-below`, the left after
    /// `split-window-right` -- which is what the names say.
    #[test]
    fn a_split_leaves_focus_in_the_first_half() {
        let (ctx, env) = editor();
        let before = ctx.get_focused_window_id();
        eval_str("(split-window-below)", &env, &ctx).expect("split");
        assert_eq!(ctx.get_focused_window_id(), before);

        let views = tiled(&ctx, &env);
        assert_eq!(
            views.iter().filter(|v| v.is_focused).count(),
            1,
            "exactly one window has focus"
        );
        assert!(
            views[0].is_focused,
            "the window that was split keeps the top half, and comes first in              layout order"
        );
        assert!(!views[1].is_focused, "the new window is the one below");

        let (ctx, env) = editor();
        eval_str("(split-window-right)", &env, &ctx).expect("split");
        let views = tiled(&ctx, &env);
        assert!(
            views[0].is_focused,
            "and the left half when splitting side by side"
        );
    }

    #[test]
    fn splitting_below_stacks_and_splitting_right_sits_side_by_side() {
        let (ctx, env) = editor();
        eval_str("(split-window-below)", &env, &ctx).expect("split");
        let views = tiled(&ctx, &env);
        assert_eq!(views[0].rect.x, views[1].rect.x, "same column");
        assert!(views[0].rect.y < views[1].rect.y, "one above the other");

        let (ctx, env) = editor();
        eval_str("(split-window-right)", &env, &ctx).expect("split");
        let views = tiled(&ctx, &env);
        assert_eq!(views[0].rect.y, views[1].rect.y, "same row");
        assert!(views[0].rect.x < views[1].rect.x, "side by side");
    }

    #[test]
    fn splits_nest() {
        let (ctx, env) = editor();
        eval_str(
            "(split-window-below) (split-window-right) (other-window) (split-window-below)",
            &env,
            &ctx,
        )
        .expect("three splits");
        assert_eq!(windows(&ctx), 4);
        assert_eq!(tiled(&ctx, &env).len(), 4);
    }

    /// The tree knows nothing about sizes, so there is no "too small to
    /// split" -- but a window with no rows must not bring the renderer down.
    #[test]
    fn splitting_past_the_point_of_visibility_does_not_panic() {
        let (ctx, env) = editor();
        for _ in 0..8 {
            eval_str("(split-window-below)", &env, &ctx).expect("split");
        }
        assert_eq!(windows(&ctx), 9);
        // Composing the frame is where a zero-height window would show up.
        let views = tiled(&ctx, &env);
        assert_eq!(views.len(), 9);
        assert!(views.iter().all(|v| v.lines.len() <= v.rect.height));
    }

    // ---------------- closing ----------------

    #[test]
    fn deleting_a_window_gives_its_space_to_the_other() {
        let (ctx, env) = editor();
        let full_height = tiled(&ctx, &env)[0].rect.height;

        eval_str("(split-window-below)", &env, &ctx).expect("split");
        assert!(tiled(&ctx, &env)[0].rect.height < full_height);

        eval_str("(delete-window)", &env, &ctx).expect("delete");
        assert_eq!(windows(&ctx), 1);
        assert_eq!(
            tiled(&ctx, &env)[0].rect.height,
            full_height,
            "the survivor grows back into the space"
        );
    }

    /// Focus was pointing at the window that just went, so it has to move
    /// before anything tries to draw a cursor in it.
    #[test]
    fn deleting_the_focused_window_moves_focus_to_a_survivor() {
        let (ctx, env) = editor();
        eval_str("(split-window-below)", &env, &ctx).expect("split");
        let gone = ctx.get_focused_window_id();

        eval_str("(delete-window)", &env, &ctx).expect("delete");
        assert_ne!(ctx.get_focused_window_id(), gone);
        assert_eq!(
            tiled(&ctx, &env).iter().filter(|v| v.is_focused).count(),
            1,
            "the surviving window has focus, so the cursor has somewhere to go"
        );
    }

    #[test]
    fn the_last_window_cannot_be_deleted() {
        let (ctx, env) = editor();
        assert!(
            eval_str("(delete-window)", &env, &ctx).is_err(),
            "a frame with no windows has nowhere to put the cursor"
        );
        assert_eq!(windows(&ctx), 1);
    }

    #[test]
    fn delete_other_windows_leaves_the_focused_one() {
        let (ctx, env) = editor();
        eval_str("(split-window-below) (split-window-right)", &env, &ctx).expect("splits");
        assert_eq!(windows(&ctx), 3);
        let kept = ctx.get_focused_window_id();

        eval_str("(delete-other-windows)", &env, &ctx).expect("delete others");
        assert_eq!(windows(&ctx), 1);
        assert_eq!(ctx.get_focused_window_id(), kept);
    }

    // ---------------- cycling ----------------

    #[test]
    fn other_window_walks_round_and_wraps() {
        let (ctx, env) = editor();
        eval_str("(split-window-below)", &env, &ctx).expect("split");
        let first = ctx.get_focused_window_id();

        eval_str("(other-window)", &env, &ctx).expect("next");
        let second = ctx.get_focused_window_id();
        assert_ne!(second, first);

        eval_str("(other-window)", &env, &ctx).expect("next");
        assert_eq!(
            ctx.get_focused_window_id(),
            first,
            "cycling wraps rather than stopping at the end"
        );
    }

    /// Cycling has to visit windows in the order they appear on screen, or
    /// `C-x o` jumps somewhere other than the next window along. Two windows
    /// cannot show this -- alternating looks the same in either direction --
    /// so this uses three.
    #[test]
    fn cycling_follows_the_order_windows_are_laid_out_in() {
        let (ctx, env) = editor();
        // Splitting twice from the same window gives three: the focused one,
        // the one just below it, and the one from the first split at the
        // bottom.
        eval_str("(split-window-below) (split-window-below)", &env, &ctx).expect("splits");
        assert_eq!(windows(&ctx), 3);

        let focused_index = |ctx: &Ctx, env: &Arc<Env<Ctx>>| {
            tiled(ctx, env)
                .iter()
                .position(|v| v.is_focused)
                .expect("some window has focus")
        };
        assert_eq!(focused_index(&ctx, &env), 0, "starting at the top");

        eval_str("(other-window)", &env, &ctx).expect("next");
        assert_eq!(
            focused_index(&ctx, &env),
            1,
            "the next window is the next one down the screen"
        );

        eval_str("(other-window)", &env, &ctx).expect("next");
        assert_eq!(focused_index(&ctx, &env), 2);

        eval_str("(other-window)", &env, &ctx).expect("next");
        assert_eq!(focused_index(&ctx, &env), 0, "and round again");
    }

    // ---------------- cycling into a floating window ----------------

    #[test]
    fn cycling_reaches_a_floating_window_and_comes_back() {
        // Focus can be taken off a float -- by a click, by a command
        // selecting the window it came from, by `other-window` itself -- and
        // the walk has to lead back to it.
        let (ctx, env) = editor();
        let tiled_window = ctx.get_focused_window_id();
        let float = eval_str(
            r#"(make-floating-window "*Float*" 4 4 40 6 "Probe")"#,
            &env,
            &ctx,
        )
        .expect("a float");
        assert_eq!(
            ctx.get_focused_window_id(),
            id_of(&float),
            "opening one focuses it"
        );

        eval_str("(other-window)", &env, &ctx).expect("next");
        assert_eq!(
            ctx.get_focused_window_id(),
            tiled_window,
            "and cycling leaves it, which was always possible"
        );
        eval_str("(other-window)", &env, &ctx).expect("next");
        assert_eq!(
            ctx.get_focused_window_id(),
            id_of(&float),
            "and cycling comes back to it, which was not"
        );
    }

    #[test]
    fn a_float_can_go_without_its_border() {
        // A module that draws a frame of its own asks for none: the window is
        // then the cells it asked for, and nothing is drawn around it.
        let (ctx, env) = editor();
        eval_str(
            r#"(make-floating-window "*Bare*" 4 2 30 5 :border nil :role 'view)
               (make-floating-window "*Framed*" 40 2 20 5 :border t)
               (make-floating-window "*Plain*" 40 10 20 5)"#,
            &env,
            &ctx,
        )
        .expect("three floats");
        let frame = ctx.snapshot(&env, W, H);
        let view = |name: &str| {
            frame
                .views
                .iter()
                .find(|view| view.buffer_name == name)
                .unwrap_or_else(|| panic!("{name} is drawn"))
        };
        let bare = view("*Bare*");
        assert!(!bare.has_border, "nil takes the border away");
        assert_eq!(
            (bare.rect.x, bare.rect.y, bare.rect.width, bare.rect.height),
            (4, 2, 30, 5),
            "and the window is where it was asked to be"
        );
        assert!(view("*Framed*").has_border, "anything else keeps it");
        assert!(view("*Plain*").has_border, "as leaving it out does");
    }

    #[test]
    fn a_float_is_reached_after_the_tiled_windows() {
        // Order, not merely reachability: the floats come last and oldest
        // first, so the walk goes along the frame and then up the stack the
        // way the screen is drawn.
        let (ctx, env) = editor();
        eval_str("(split-window-below)", &env, &ctx).expect("split");
        let top = ctx.get_focused_window_id();
        eval_str("(other-window)", &env, &ctx).expect("next");
        let bottom = ctx.get_focused_window_id();
        eval_str("(other-window)", &env, &ctx).expect("next");
        assert_eq!(ctx.get_focused_window_id(), top, "two tiled windows");

        let first =
            id_of(&eval_str(r#"(make-floating-window "*A*" 1 1 10 3)"#, &env, &ctx).unwrap());
        let second =
            id_of(&eval_str(r#"(make-floating-window "*B*" 2 2 10 3)"#, &env, &ctx).unwrap());
        // Back to the first tiled window, from wherever opening the floats
        // left us, and then all the way round.
        eval_str(&format!("(select-window {})", top.0), &env, &ctx).expect("select");
        let mut walk = vec![ctx.get_focused_window_id()];
        for _ in 0..3 {
            eval_str("(other-window)", &env, &ctx).expect("next");
            walk.push(ctx.get_focused_window_id());
        }
        assert_eq!(
            walk,
            vec![top, bottom, first, second],
            "the cycle visits the tiled windows and then the floats"
        );
        // And where the list starts, which a walk round cannot show.
        assert_eq!(
            ctx.windows(|windows| windows.all_ids()),
            vec![top, bottom, first, second],
            "tiled in layout order, then the floats oldest first"
        );
    }

    #[test]
    fn one_tiled_window_and_a_float_still_cycle() {
        // With nothing split, the walk still has two windows in it: the tiled
        // one and the float.
        let (ctx, env) = editor();
        assert_eq!(windows(&ctx), 1);
        let only = ctx.get_focused_window_id();
        let float = id_of(
            &eval_str(r#"(make-floating-window "*Float*" 4 4 40 6)"#, &env, &ctx).expect("a float"),
        );
        assert!(
            eval_str("(other-window)", &env, &ctx)
                .expect("next")
                .is_truthy(),
            "there are two windows to move between, one of them floating"
        );
        assert_eq!(ctx.get_focused_window_id(), only);
        eval_str("(other-window)", &env, &ctx).expect("next");
        assert_eq!(ctx.get_focused_window_id(), float);
    }

    #[test]
    fn counting_windows_still_means_how_the_frame_is_divided() {
        // The other question, and it must not move: `count-windows' is what
        // decides whether a window may be closed and what `C-x 1' undoes, and
        // a prompt drawn over the top divides nothing.
        let (ctx, env) = editor();
        eval_str("(split-window-below)", &env, &ctx).expect("split");
        let before = eval_str("(count-windows)", &env, &ctx).expect("count");
        eval_str(r#"(make-floating-window "*Float*" 4 4 40 6)"#, &env, &ctx).expect("a float");
        assert_eq!(
            eval_str("(count-windows)", &env, &ctx).expect("count"),
            before,
            "a float is not one of the frame's divisions"
        );
    }

    #[test]
    fn a_float_answers_with_an_id_that_can_be_selected_again() {
        // For a module rather than a person: `selected-window` answers about
        // the window with focus now, so a module names its float by the id it
        // was given.
        let (ctx, env) = editor();
        let tiled_window = ctx.get_focused_window_id();
        let float = eval_str(
            r#"(setq popup (make-floating-window "*Notes*" 4 4 40 10 "Notes"))"#,
            &env,
            &ctx,
        )
        .expect("a float");
        assert!(
            matches!(float, LispExp::Number(_)),
            "an id, not t: {float:?}"
        );
        eval_str(&format!("(select-window {})", tiled_window.0), &env, &ctx).expect("away");
        assert_eq!(ctx.get_focused_window_id(), tiled_window);

        assert!(
            eval_str("(select-window popup)", &env, &ctx)
                .expect("back")
                .is_truthy(),
            "the id it gave out is one it will take back"
        );
        assert_eq!(ctx.get_focused_window_id(), id_of(&float));
        assert_eq!(
            ctx.get_current_buffer_name(),
            "*Notes*",
            "and selecting it makes its buffer current, as for any window"
        );
    }

    /// A window id as the editor holds it, out of what Lisp answered.
    fn id_of(exp: &LispExp<Ctx>) -> crate::ui::WindowId {
        match exp {
            LispExp::Number(n) => (*n as usize).into(),
            other => panic!("expected a window id, got {other:?}"),
        }
    }

    #[test]
    fn a_negative_count_walks_the_other_way() {
        let (ctx, env) = editor();
        eval_str("(split-window-below) (split-window-below)", &env, &ctx).expect("splits");
        assert_eq!(windows(&ctx), 3);

        let start = ctx.get_focused_window_id();
        eval_str("(other-window -1)", &env, &ctx).expect("back one");
        let back = ctx.get_focused_window_id();
        eval_str("(other-window 1)", &env, &ctx).expect("forward one");
        assert_eq!(
            ctx.get_focused_window_id(),
            start,
            "one back then one forward should return: {start} -> {back} -> ?"
        );
    }

    #[test]
    fn cycling_does_nothing_with_one_window() {
        let (ctx, env) = editor();
        assert_eq!(
            eval_str("(other-window)", &env, &ctx).expect("other-window"),
            LispExp::nil()
        );
    }

    /// `other-window` takes a `p` argument, so the prefix argument reaches it
    /// the way it reaches any counted command.
    #[test]
    fn a_prefix_argument_counts_windows_to_move() {
        let (ctx, env) = editor();
        eval_str(
            include_str!("../../lisp/base/common-keymaps.lisp"),
            &env,
            &ctx,
        )
        .expect("common-keymaps.lisp must load");
        eval_str("(split-window-below) (split-window-below)", &env, &ctx).expect("splits");
        let start = ctx.get_focused_window_id();

        // C-u 2 C-x o
        press(&ctx, &env, KeyCode::Char('u'), ctrl());
        press(&ctx, &env, KeyCode::Char('2'), plain());
        press(&ctx, &env, KeyCode::Char('x'), ctrl());
        press(&ctx, &env, KeyCode::Char('o'), plain());
        let two_on = ctx.get_focused_window_id();
        assert_ne!(two_on, start);

        // One more gets back to where we started, three windows round.
        eval_str("(other-window)", &env, &ctx).expect("one more");
        assert_eq!(ctx.get_focused_window_id(), start);
    }

    // ---------------- bindings ----------------

    #[test]
    fn the_window_keys_are_bound() {
        let (ctx, env) = editor();
        eval_str(
            include_str!("../../lisp/base/common-keymaps.lisp"),
            &env,
            &ctx,
        )
        .expect("common-keymaps.lisp must load");

        press(&ctx, &env, KeyCode::Char('x'), ctrl());
        press(&ctx, &env, KeyCode::Char('2'), plain());
        assert_eq!(windows(&ctx), 2, "C-x 2 should split");

        press(&ctx, &env, KeyCode::Char('x'), ctrl());
        press(&ctx, &env, KeyCode::Char('3'), plain());
        assert_eq!(windows(&ctx), 3, "C-x 3 should split");

        press(&ctx, &env, KeyCode::Char('x'), ctrl());
        press(&ctx, &env, KeyCode::Char('0'), plain());
        assert_eq!(windows(&ctx), 2, "C-x 0 should close this one");

        press(&ctx, &env, KeyCode::Char('x'), ctrl());
        press(&ctx, &env, KeyCode::Char('1'), plain());
        assert_eq!(windows(&ctx), 1, "C-x 1 should close the others");
    }

    /// A digit after `C-x` belongs to the key sequence, not to a prefix
    /// argument.
    #[test]
    fn c_x_2_is_a_binding_not_a_prefix_argument() {
        let (ctx, env) = editor();
        eval_str(
            include_str!("../../lisp/base/common-keymaps.lisp"),
            &env,
            &ctx,
        )
        .expect("common-keymaps.lisp must load");

        press(&ctx, &env, KeyCode::Char('x'), ctrl());
        press(&ctx, &env, KeyCode::Char('2'), plain());
        assert_eq!(windows(&ctx), 2);
        assert_eq!(ctx.prefix_argument(), None, "the 2 was not a count");
    }

    // ---------------- the mode line, with two windows ----------------

    /// With two windows only one has focus, so both mode-line faces are drawn.
    #[test]
    fn only_the_focused_window_is_marked_as_such() {
        let (ctx, env) = editor();
        eval_str("(split-window-below)", &env, &ctx).expect("split");

        let views = tiled(&ctx, &env);
        assert_eq!(views.iter().filter(|v| v.is_focused).count(), 1);
        assert!(
            views.iter().all(|v| v.mode_line.is_some()),
            "both windows carry a status line"
        );
    }

    // ---------------- focus and the current buffer ----------------

    /// Focus and the current buffer move together: otherwise the cursor is
    /// drawn in one window while typing edits the buffer shown in another.
    #[test]
    fn switching_windows_takes_the_current_buffer_with_it() {
        let (ctx, env) = editor();
        eval_str(
            r#"(progn (split-window-right)
                      (buffer-create "other")
                      (switch-to-buffer "other"))"#,
            &env,
            &ctx,
        )
        .expect("two windows showing two buffers");
        assert_eq!(ctx.get_current_buffer_name(), "other");

        eval_str("(other-window)", &env, &ctx).expect("switch");

        assert_eq!(
            ctx.get_current_buffer_name(),
            "*scratch*",
            "the current buffer must be the one the focused window shows"
        );
    }

    /// After a switch, typing edits the buffer of the window you are looking
    /// at, not the one left behind.
    #[test]
    fn typing_after_a_switch_edits_the_window_you_are_looking_at() {
        let (ctx, env) = editor();
        eval_str(
            r#"(progn (split-window-right)
                      (buffer-create "other")
                      (switch-to-buffer "other"))"#,
            &env,
            &ctx,
        )
        .expect("two windows showing two buffers");

        press(&ctx, &env, KeyCode::Char('a'), plain());
        eval_str("(other-window)", &env, &ctx).expect("switch");
        press(&ctx, &env, KeyCode::Char('b'), plain());

        let text_of = |name: &str| {
            ctx.with_buffer(name, |b| b.text.to_string())
                .unwrap_or_else(|| panic!("no buffer called {name}"))
        };
        assert_eq!(
            text_of("other"),
            "a",
            "the first keystroke went where it was"
        );
        assert_eq!(
            text_of("*scratch*"),
            "b",
            "and the second went to the window that now has focus"
        );
    }

    /// Closing a window moves focus to the survivor, which is another way in
    /// to the same mistake.
    #[test]
    fn closing_a_window_takes_the_current_buffer_to_the_survivor() {
        let (ctx, env) = editor();
        eval_str(
            r#"(progn (split-window-right)
                      (buffer-create "other")
                      (switch-to-buffer "other")
                      (other-window))"#,
            &env,
            &ctx,
        )
        .expect("focus on the *scratch* window");
        assert_eq!(ctx.get_current_buffer_name(), "*scratch*");

        eval_str("(delete-window)", &env, &ctx).expect("close it");

        assert_eq!(
            ctx.get_current_buffer_name(),
            "other",
            "the surviving window's buffer is the one to edit now"
        );
    }

    /// A cycle all the way round has to land back where it started, current
    /// buffer included.
    #[test]
    fn cycling_through_every_window_comes_back_to_the_same_buffer() {
        let (ctx, env) = editor();
        eval_str(
            r#"(progn (buffer-create "other") (split-window-right)
                      (switch-to-buffer "other"))"#,
            &env,
            &ctx,
        )
        .expect("two windows");
        let start = ctx.get_current_buffer_name();

        for _ in 0..windows(&ctx) {
            eval_str("(other-window)", &env, &ctx).expect("switch");
        }
        assert_eq!(ctx.get_current_buffer_name(), start);
    }

    /// A prompt is a floating window, and focusing it makes its buffer
    /// current in the same way: every prompt depends on it.
    #[test]
    fn a_floating_prompt_still_becomes_current_when_it_opens() {
        let (ctx, env) = editor();
        eval_str(r#"(minibuffer-read "P:" nil nil nil)"#, &env, &ctx).expect("a prompt");
        assert_eq!(ctx.get_current_buffer_name(), "*Minibuffer*");
    }

    /// `find-file` and `switch-to-buffer` put the buffer in the window that
    /// has focus, not in the first one of the layout: with one window on
    /// screen the two are the same, so it takes two.
    #[test]
    fn opening_a_buffer_replaces_what_the_focused_window_shows() {
        let (ctx, env) = editor();
        eval_str(
            r#"(buffer-create "left")(switch-to-buffer "left")"#,
            &env,
            &ctx,
        )
        .expect("a buffer to start from");
        eval_str("(split-window-right)", &env, &ctx).expect("two windows");
        eval_str("(other-window)", &env, &ctx).expect("focus the second");
        let focused = ctx.get_focused_window_id();

        eval_str(
            r#"(buffer-create "right")(switch-to-buffer "right")"#,
            &env,
            &ctx,
        )
        .expect("switch");

        let (focused_name, other_name) = ctx.windows(|windows| {
            let layout = windows.root();
            let ids = layout.window_ids();
            let other = *ids
                .iter()
                .find(|id| **id != focused)
                .expect("the other window");
            (
                layout
                    .window(focused)
                    .expect("focused window")
                    .buffer_name
                    .clone(),
                layout
                    .window(other)
                    .expect("the other window")
                    .buffer_name
                    .clone(),
            )
        });
        assert_eq!(
            focused_name, "right",
            "the focused window should show what was just opened"
        );
        assert_eq!(
            other_name, "left",
            "the window without focus should be left alone"
        );
    }

    /// The same for a file: `C-x 2`, `C-x o`, `C-x C-f`.
    #[test]
    fn finding_a_file_opens_it_in_the_focused_window() {
        let (ctx, env) = editor();
        let path = std::env::temp_dir().join(format!("rsedit-window-find-{}", std::process::id()));
        std::fs::write(&path, "from the file").expect("write");

        eval_str("(split-window-right)", &env, &ctx).expect("two windows");
        eval_str("(other-window)", &env, &ctx).expect("focus the second");
        let focused = ctx.get_focused_window_id();
        eval_str(&format!(r#"(find-file "{}")"#, path.display()), &env, &ctx).expect("find-file");

        let opened = ctx.windows(|windows| {
            let layout = windows.root();
            let ids = layout.window_ids();
            let other = *ids.iter().find(|id| **id != focused).expect("the other");
            let focused_name = layout.window(focused).expect("focused").buffer_name.clone();
            let other_name = layout.window(other).expect("other").buffer_name.clone();
            (focused_name, other_name)
        });
        let _ = std::fs::remove_file(&path);

        assert_eq!(opened.0, ctx.get_current_buffer_name());
        assert_eq!(
            opened.1, "*scratch*",
            "the window without focus should still show what it did"
        );
    }

    // ---------------- a strip along the bottom ----------------

    /// A split holds a *fraction*, which cannot say "six rows". A strip can,
    /// and that is the whole reason `Division` has two shapes.
    #[test]
    fn a_strip_is_exactly_the_height_it_asked_for() {
        let (ctx, env) = editor();
        eval_str(r#"(buffer-create "*strip*")"#, &env, &ctx).expect("a buffer");

        eval_str(r#"(display-buffer-at-bottom "*strip*" 5)"#, &env, &ctx).expect("a strip");

        let views = tiled(&ctx, &env);
        let strip = views
            .iter()
            .find(|view| view.buffer_name == "*strip*")
            .expect("the strip is on screen");
        assert_eq!(strip.rect.height, 5);
        assert_eq!(strip.rect.width, W, "and spans the frame");
    }

    /// The same height at any frame size, which a ratio could not promise: a
    /// quarter of a taller terminal is more rows, so a popup sized to its
    /// contents would grow when the window was resized.
    #[test]
    fn a_strip_keeps_its_height_when_the_frame_changes_size() {
        let (ctx, env) = editor();
        eval_str(r#"(buffer-create "*strip*")"#, &env, &ctx).expect("a buffer");
        eval_str(r#"(display-buffer-at-bottom "*strip*" 4)"#, &env, &ctx).expect("a strip");

        for height in [12, 24, 60] {
            let frame = ctx.snapshot(&env, W, height);
            let strip = frame
                .views
                .iter()
                .find(|view| view.buffer_name == "*strip*")
                .expect("the strip is on screen");
            assert_eq!(strip.rect.height, 4, "at a frame height of {height}");
        }
    }

    /// The space comes out of the windows above rather than being painted over
    /// them, which is the difference between a split and a float.
    #[test]
    fn a_strip_takes_its_rows_from_the_windows_above() {
        let (ctx, env) = editor();
        let before = tiled(&ctx, &env)[0].rect.height;
        eval_str(r#"(buffer-create "*strip*")"#, &env, &ctx).expect("a buffer");

        eval_str(r#"(display-buffer-at-bottom "*strip*" 6)"#, &env, &ctx).expect("a strip");

        assert_eq!(tiled(&ctx, &env)[0].rect.height, before - 6);
    }

    /// Everything the strip is for depends on this. It is opened while
    /// something else is being typed into, so focus moving would make the
    /// strip's buffer current and send the next keystroke into it.
    #[test]
    fn opening_a_strip_does_not_move_focus_or_change_the_current_buffer() {
        let (ctx, env) = editor();
        eval_str(r#"(buffer-create "*strip*")"#, &env, &ctx).expect("a buffer");
        let focused = ctx.get_focused_window_id();
        let current = ctx.get_current_buffer_name();

        eval_str(r#"(display-buffer-at-bottom "*strip*" 3)"#, &env, &ctx).expect("a strip");

        assert_eq!(ctx.get_focused_window_id(), focused);
        assert_eq!(ctx.get_current_buffer_name(), current);
    }

    /// Closed by id, from wherever the caller happens to be -- giving the strip
    /// focus just to be able to close it would defeat the point of never
    /// focusing it.
    #[test]
    fn a_strip_is_closed_by_id_without_disturbing_focus() {
        let (ctx, env) = editor();
        eval_str(r#"(buffer-create "*strip*")"#, &env, &ctx).expect("a buffer");
        let id =
            eval_str(r#"(display-buffer-at-bottom "*strip*" 3)"#, &env, &ctx).expect("a strip");
        let focused = ctx.get_focused_window_id();
        assert_eq!(windows(&ctx), 2);

        eval_str(&format!("(delete-window {id:?})"), &env, &ctx).expect("closed");

        assert_eq!(windows(&ctx), 1);
        assert_eq!(ctx.get_focused_window_id(), focused);
    }

    /// Asking for a height the frame cannot give must not leave the window the
    /// user was working in with no rows at all.
    #[test]
    fn a_strip_taller_than_the_frame_still_leaves_a_row_above_it() {
        let (ctx, env) = editor();
        eval_str(r#"(buffer-create "*strip*")"#, &env, &ctx).expect("a buffer");
        eval_str(r#"(display-buffer-at-bottom "*strip*" 999)"#, &env, &ctx).expect("a strip");

        let views = tiled(&ctx, &env);
        assert!(
            views.iter().all(|view| view.rect.height >= 1),
            "every window keeps at least a row: {:?}",
            views.iter().map(|v| v.rect.height).collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_strip_of_a_buffer_that_does_not_exist_opens_nothing() {
        let (ctx, env) = editor();
        let before = windows(&ctx);

        let result =
            eval_str(r#"(display-buffer-at-bottom "*nope*" 3)"#, &env, &ctx).expect("no error");

        assert_eq!(result, LispExp::nil());
        assert_eq!(windows(&ctx), before);
    }

    // ---------------- the rule between windows ----------------

    /// Without this column the last character of a line on the left and the
    /// first on the right are adjacent cells, and two buffers read as one.
    #[test]
    fn windows_side_by_side_get_a_rule_between_them() {
        let (ctx, env) = editor();
        eval_str("(split-window-right)", &env, &ctx).expect("split");

        let views = tiled(&ctx, &env);
        let rules = separators(&ctx, &env);
        assert_eq!(rules.len(), 1, "one split, one rule");

        let rule = &rules[0];
        assert_eq!(
            rule.rect.x,
            views[0].rect.x + views[0].rect.width as isize,
            "the rule starts where the left window stops"
        );
        assert_eq!(
            views[1].rect.x,
            rule.rect.x + 1,
            "and the right window starts where the rule stops"
        );
        assert_eq!(rule.rect.width, 1);
    }

    /// The column comes out of the frame, not out of thin air: the two windows
    /// and the rule together are exactly as wide as what they were given.
    #[test]
    fn the_rule_is_paid_for_out_of_the_windows() {
        let (ctx, env) = editor();
        eval_str("(split-window-right)", &env, &ctx).expect("split");

        let views = tiled(&ctx, &env);
        assert_eq!(views[0].rect.width + 1 + views[1].rect.width, W);
    }

    /// A split above and below needs no rule: the upper window's status line
    /// already occupies the row between them.
    #[test]
    fn windows_above_and_below_get_no_rule() {
        let (ctx, env) = editor();
        eval_str("(split-window-below)", &env, &ctx).expect("split");

        assert!(separators(&ctx, &env).is_empty());
        assert_eq!(
            tiled(&ctx, &env).len(),
            2,
            "but there are still two windows"
        );
    }

    #[test]
    fn the_rule_is_as_tall_as_the_windows_it_divides() {
        let (ctx, env) = editor();
        eval_str("(split-window-right)", &env, &ctx).expect("split");

        let views = tiled(&ctx, &env);
        let rule = separators(&ctx, &env).remove(0);
        assert_eq!(rule.rect.y, views[0].rect.y);
        assert_eq!(
            rule.rect.height,
            views[0].rect.height + 1,
            "the full height of the window including its status line row"
        );
    }

    #[test]
    fn each_side_by_side_split_gets_its_own_rule() {
        let (ctx, env) = editor();
        eval_str(
            "(progn (split-window-right) (split-window-right))",
            &env,
            &ctx,
        )
        .expect("split twice");

        assert_eq!(tiled(&ctx, &env).len(), 3);
        let mut xs: Vec<isize> = separators(&ctx, &env).iter().map(|r| r.rect.x).collect();
        xs.sort();
        xs.dedup();
        assert_eq!(xs.len(), 2, "two dividers, in two different columns");
    }

    // ---------------- what the rule is made of ----------------

    #[test]
    fn the_rule_ships_drawn_with_a_box_character() {
        let (ctx, env) = editor();
        eval_str("(split-window-right)", &env, &ctx).expect("split");

        assert_eq!(
            separators(&ctx, &env)[0].ch,
            '\u{2502}',
            "the default has to hold with no configuration loaded"
        );
    }

    #[test]
    fn the_rule_is_drawn_with_its_own_face_so_it_can_be_coloured() {
        let (ctx, env) = editor();
        eval_str("(split-window-right)", &env, &ctx).expect("split");

        assert_eq!(
            separators(&ctx, &env)[0].face,
            crate::ui::Face::WINDOW_SEPARATOR
        );

        eval_str(r#"(set-face "window-separator" "blue" nil)"#, &env, &ctx).expect("set-face");
        let frame = ctx.snapshot(&env, W, H);
        assert_eq!(
            frame.theme.style(crate::ui::Face::WINDOW_SEPARATOR).fg,
            Some(crate::ui::Color::BLUE)
        );
    }

    #[test]
    fn lisp_chooses_the_character() {
        let (ctx, env) = editor();
        eval_str(
            r#"(progn (split-window-right) (setq window-separator "|"))"#,
            &env,
            &ctx,
        )
        .expect("split and set");

        assert_eq!(separators(&ctx, &env)[0].ch, '|');
    }

    /// One column, so one character. A longer string is a typo, not a way to
    /// make the rule wider.
    #[test]
    fn only_the_first_character_of_the_setting_is_used() {
        let (ctx, env) = editor();
        eval_str(
            r#"(progn (split-window-right) (setq window-separator "<>"))"#,
            &env,
            &ctx,
        )
        .expect("split and set");

        assert_eq!(separators(&ctx, &env)[0].ch, '<');
    }

    /// Blanking the rule must not reflow the windows: the column is part of
    /// the layout, and only what is drawn in it is a matter of taste.
    #[test]
    fn nil_blanks_the_rule_without_giving_its_column_back() {
        let (ctx, env) = editor();
        eval_str("(split-window-right)", &env, &ctx).expect("split");
        let before: Vec<usize> = tiled(&ctx, &env).iter().map(|v| v.rect.width).collect();

        eval_str("(setq window-separator nil)", &env, &ctx).expect("setq");

        assert_eq!(separators(&ctx, &env)[0].ch, ' ');
        assert_eq!(
            tiled(&ctx, &env)
                .iter()
                .map(|v| v.rect.width)
                .collect::<Vec<_>>(),
            before,
            "the windows must not have moved"
        );
    }

    /// A setting that is neither a string nor nil is a mistake. Falling back
    /// to the default makes it look wrong rather than making the frame look
    /// broken.
    #[test]
    fn a_nonsense_setting_falls_back_to_the_default() {
        let (ctx, env) = editor();
        eval_str(
            "(progn (split-window-right) (setq window-separator 42))",
            &env,
            &ctx,
        )
        .expect("split and set");

        assert_eq!(separators(&ctx, &env)[0].ch, '\u{2502}');
    }

    /// Below three columns there is one for each window and none to spare, and
    /// spending a third of the width on a divider helps nobody.
    #[test]
    fn a_frame_too_narrow_to_spare_a_column_keeps_all_of_them() {
        let (ctx, env) = editor();
        eval_str("(split-window-right)", &env, &ctx).expect("split");

        let frame = ctx.snapshot(&env, 2, H);
        assert!(frame.separators.is_empty());
        let widths: usize = frame
            .views
            .iter()
            .filter(|v| !v.has_border)
            .map(|v| v.rect.width)
            .sum();
        assert_eq!(
            widths, 2,
            "no column may be lost to a rule there is no room for"
        );
    }

    // ----------------------------------------------------------------
    // Splitting to a size
    // ----------------------------------------------------------------

    #[test]
    fn a_sized_split_keeps_that_much_for_the_window_being_split() {
        // The window that asked keeps the columns and the new one takes the
        // rest: the window being split is the one with an opinion about its
        // width, and keeps it when the frame is resized.
        let (ctx, env) = editor();
        eval_str("(split-window-right 30)", &env, &ctx).expect("split");
        let views = tiled(&ctx, &env);
        assert_eq!(views.len(), 2);
        assert_eq!(views[0].rect.width, 30, "the listing keeps what it asked");
        assert!(
            views[1].rect.width >= W - 31,
            "and the new window takes the rest, got {}",
            views[1].rect.width
        );
    }

    #[test]
    fn a_split_with_no_size_still_halves_the_frame() {
        let (ctx, env) = editor();
        eval_str("(split-window-right)", &env, &ctx).expect("split");
        let views = tiled(&ctx, &env);
        assert_eq!(views.len(), 2);
        assert!(
            views[0].rect.width.abs_diff(views[1].rect.width) <= 1,
            "an unsized split is still even: {} and {}",
            views[0].rect.width,
            views[1].rect.width
        );
    }

    #[test]
    fn a_fixed_width_wider_than_the_frame_still_leaves_the_other_window_something() {
        // A window with no width renders as nothing at all, so the request is
        // clamped rather than honoured.
        let (ctx, env) = editor();
        eval_str("(split-window-right 500)", &env, &ctx).expect("split");
        let views = tiled(&ctx, &env);
        assert_eq!(views.len(), 2);
        assert!(views[1].rect.width >= 1, "the new window must be drawable");
    }

    /// With no floating window open, focus went to window 0, which may be
    /// gone: it could then neither be split nor left with `other-window`.
    #[test]
    fn closing_a_float_when_there_is_none_leaves_the_focus_alone() {
        let (ctx, env) = editor();
        eval_str("(split-window-right) (delete-window)", &env, &ctx).expect("one window left");
        let before = eval_str("(selected-window)", &env, &ctx).expect("asking");
        eval_str("(close-floating-window)", &env, &ctx).expect("closing nothing");
        assert_eq!(
            eval_str("(selected-window)", &env, &ctx).expect("asking"),
            before
        );
        assert!(
            eval_str("(window-buffer)", &env, &ctx)
                .expect("asking")
                .is_truthy(),
            "the focused window is there"
        );
        assert!(
            eval_str("(split-window-below)", &env, &ctx)
                .expect("splitting")
                .is_truthy(),
            "and can be split"
        );
    }

    #[test]
    fn focus_is_never_given_to_a_window_that_is_not_there() {
        let (ctx, _env) = editor();
        let here = ctx.get_focused_window_id();
        ctx.set_focused_window_id(crate::ui::WindowId(999));
        assert_eq!(ctx.get_focused_window_id(), here);
    }
}
