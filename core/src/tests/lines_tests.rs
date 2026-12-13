//! The commands over whole lines: which lines each takes, what it leaves
//! where, point and the region included; and the edges, where a command
//! either says so or corrupts something: the first and the last line, a
//! buffer that does not end in a newline, a narrowed buffer, a read-only one.
//!
//! Design: `doc/architettura-editor.typ, <righe-intere>`.
#[cfg(test)]
mod tests {
    use crate::buffer::{BufferTrait, Mark, gap_buffer::GapBuffer};
    use crate::editor::{EditorState, create_global_env};
    use crate::input::{KeyCode, KeyEvent, KeyModifiers};
    use risp::{Env, EvalError, LispExp, Parser, eval};
    use std::sync::Arc;

    type Ctx = EditorState<GapBuffer>;

    fn editor(text: &str) -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        env.set_variable("frame-width".into(), LispExp::number(80.0));
        env.set_variable("frame-height".into(), LispExp::number(24.0));
        ctx.with_current_buffer_mut(|buf| {
            buf.text = GapBuffer::from(text);
            buf.text.cursor_move(0, 0);
            buf.is_modified = false;
        });
        (ctx, env)
    }

    /// The editor with the modules a command needs to read its arguments,
    /// and the default keys.
    fn loaded(text: &str) -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = editor(text);
        for (name, source) in [
            ("debug", include_str!("../../lisp/base/debug.lisp")),
            (
                "minibuffer",
                include_str!("../../lisp/base/minibuffer.lisp"),
            ),
            ("commands", include_str!("../../lisp/base/commands.lisp")),
            (
                "common-keymaps",
                include_str!("../../lisp/base/common-keymaps.lisp"),
            ),
        ] {
            let ast = Parser::new(&format!("(progn {source})"))
                .next()
                .unwrap_or_else(|why| panic!("{name}.lisp must parse: {why:?}"));
            eval(&ast, env.clone(), &ctx)
                .unwrap_or_else(|why| panic!("loading {name}.lisp: {why:?}"));
        }
        (ctx, env)
    }

    fn attempt(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> Result<LispExp<Ctx>, EvalError<Ctx>> {
        let ast = Parser::new(&format!("(progn {src})"))
            .next()
            .expect("the test must parse");
        eval(&ast, env.clone(), ctx)
    }

    fn run(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> LispExp<Ctx> {
        attempt(src, env, ctx).unwrap_or_else(|why| panic!("evaluating {src}: {why:?}"))
    }

    fn text(ctx: &Ctx) -> String {
        ctx.with_current_buffer(|buf| buf.text.to_string())
    }

    fn point(ctx: &Ctx) -> usize {
        ctx.with_current_buffer(|buf| buf.text.cursor_pos_1d())
    }

    fn at(ctx: &Ctx, offset: usize) {
        ctx.with_current_buffer_mut(|buf| {
            let (line, column) = buf.text.cursor_1d_to_2d(offset);
            buf.text.cursor_move(line, column);
        });
    }

    fn select(ctx: &Ctx, mark: usize, offset: usize) {
        at(ctx, offset);
        ctx.with_current_buffer_mut(|buf| buf.mark = Some(Mark::new(mark)));
    }

    /// Where the region is, in order, or `None` when there is none.
    fn region(ctx: &Ctx) -> Option<(usize, usize)> {
        ctx.with_current_buffer(|buf| {
            crate::buffer::mark::region_bounds(buf.mark, buf.text.cursor_pos_1d(), buf.text.len())
        })
    }

    fn modified(ctx: &Ctx) -> bool {
        ctx.with_current_buffer(|buf| buf.is_modified)
    }

    fn echo(ctx: &Ctx, env: &Arc<Env<Ctx>>) -> String {
        ctx.snapshot(env, 80, 24).echo_message
    }

    fn press(code: KeyCode, ctx: &Ctx, env: &Arc<Env<Ctx>>) {
        press_with(code, KeyModifiers::default(), ctx, env);
    }

    fn press_with(code: KeyCode, modifiers: KeyModifiers, ctx: &Ctx, env: &Arc<Env<Ctx>>) {
        ctx.handle_key_event(KeyEvent { code, modifiers }, env);
    }

    fn type_and_confirm(typed: &str, ctx: &Ctx, env: &Arc<Env<Ctx>>) {
        for c in typed.chars() {
            press(KeyCode::Char(c), ctx, env);
        }
        press(KeyCode::Enter, ctx, env);
    }

    // ----------------------------------------------------------------
    // Sorting
    // ----------------------------------------------------------------

    #[test]
    fn sort_lines_sorts_the_lines_between_start_and_end() {
        let (ctx, env) = editor("pear\napple\nfig\n");
        assert_eq!(
            run("(sort-lines nil (point-min) (point-max))", &env, &ctx),
            LispExp::t()
        );
        assert_eq!(text(&ctx), "apple\nfig\npear\n");
    }

    #[test]
    fn an_end_at_the_start_of_a_line_leaves_that_line_out() {
        let (ctx, env) = editor("c\nb\na\n");
        run("(sort-lines nil 0 4)", &env, &ctx);
        assert_eq!(text(&ctx), "b\nc\na\n");
    }

    #[test]
    fn a_start_or_an_end_inside_a_line_takes_the_whole_line() {
        let (ctx, env) = editor("x\nzz\nyy\nw\n");
        run("(sort-lines nil 3 7)", &env, &ctx);
        assert_eq!(text(&ctx), "x\nyy\nzz\nw\n");
    }

    #[test]
    fn capitals_come_first_unless_sort_fold_case_says_otherwise() {
        let (ctx, env) = editor("b\nB\na\nA\n");
        run("(sort-lines nil (point-min) (point-max))", &env, &ctx);
        assert_eq!(text(&ctx), "A\nB\na\nb\n");
        let (ctx, env) = editor("b\nB\na\nA\n");
        run(
            "(setq sort-fold-case t) (sort-lines nil (point-min) (point-max))",
            &env,
            &ctx,
        );
        assert_eq!(text(&ctx), "a\nA\nb\nB\n", "equal lines keep their order");
    }

    #[test]
    fn reverse_sorts_backwards_and_equal_lines_still_keep_their_order() {
        let (ctx, env) = editor("B\na\nA\nb\n");
        run(
            "(setq sort-fold-case t) (sort-lines t (point-min) (point-max))",
            &env,
            &ctx,
        );
        assert_eq!(text(&ctx), "B\nb\na\nA\n");
    }

    #[test]
    fn a_last_line_without_a_newline_keeps_having_none() {
        let (ctx, env) = editor("b\na");
        run("(sort-lines nil (point-min) (point-max))", &env, &ctx);
        assert_eq!(text(&ctx), "a\nb");
    }

    #[test]
    fn lines_already_in_order_are_not_touched() {
        let (ctx, env) = editor("a\nb\nc\n");
        assert!(run("(sort-lines nil (point-min) (point-max))", &env, &ctx).is_nil());
        assert!(!modified(&ctx), "nothing changed, so nothing to save");
    }

    #[test]
    fn only_the_lines_that_move_are_replaced() {
        // A marker on a line that stays where it is stays on its text: the
        // sort replaced the lines between, not the whole span.
        let (ctx, env) = editor("a\nc\nb\nd\n");
        run(
            "(setq first (make-marker 1)) (setq last (make-marker 7))
             (sort-lines nil (point-min) (point-max))",
            &env,
            &ctx,
        );
        assert_eq!(text(&ctx), "a\nb\nc\nd\n");
        assert_eq!(
            run("(marker-position first)", &env, &ctx),
            LispExp::number(1.0)
        );
        assert_eq!(
            run("(marker-position last)", &env, &ctx),
            LispExp::number(7.0)
        );
    }

    #[test]
    fn the_command_sorts_the_region_and_a_prefix_sorts_it_in_reverse() {
        let (ctx, env) = loaded("b\nc\na\nz\n");
        select(&ctx, 0, 6);
        run("(call-interactively 'sort-lines)", &env, &ctx);
        assert_eq!(text(&ctx), "a\nb\nc\nz\n");
        select(&ctx, 0, 6);
        run(
            r#"(execute-extended-command "sort-lines" '(4))"#,
            &env,
            &ctx,
        );
        assert_eq!(text(&ctx), "c\nb\na\nz\n");
    }

    #[test]
    fn one_undo_puts_the_lines_back() {
        let (ctx, env) = loaded("c\nb\na\n");
        select(&ctx, 0, 6);
        run("(call-interactively 'sort-lines)", &env, &ctx);
        run("(call-interactively 'undo)", &env, &ctx);
        assert_eq!(text(&ctx), "c\nb\na\n");
    }

    // ----------------------------------------------------------------
    // Moving
    // ----------------------------------------------------------------

    #[test]
    fn move_line_down_carries_the_line_and_point_past_the_next() {
        let (ctx, env) = editor("one\ntwo\nthree\n");
        at(&ctx, 2);
        assert_eq!(run("(move-line-down)", &env, &ctx), LispExp::t());
        assert_eq!(text(&ctx), "two\none\nthree\n");
        assert_eq!(
            point(&ctx),
            6,
            "point should stay at its column, on the line"
        );
        run("(move-line-down)", &env, &ctx);
        assert_eq!(text(&ctx), "two\nthree\none\n");
        assert_eq!(point(&ctx), 12);
    }

    #[test]
    fn move_line_up_carries_the_line_and_point_past_the_one_above() {
        let (ctx, env) = editor("one\ntwo\nthree\n");
        at(&ctx, 10);
        run("(move-line-up)", &env, &ctx);
        assert_eq!(text(&ctx), "one\nthree\ntwo\n");
        assert_eq!(point(&ctx), 6);
        run("(move-line-up)", &env, &ctx);
        assert_eq!(text(&ctx), "three\none\ntwo\n");
        assert_eq!(point(&ctx), 2);
    }

    #[test]
    fn a_count_moves_past_that_many_lines_or_as_many_as_there_are() {
        let (ctx, env) = editor("a\nb\nc\nd\n");
        run("(move-line-down 2)", &env, &ctx);
        assert_eq!(text(&ctx), "b\nc\na\nd\n");
        run("(move-line-down 9)", &env, &ctx);
        assert_eq!(text(&ctx), "b\nc\nd\na\n");
        assert_eq!(point(&ctx), 6);
    }

    #[test]
    fn a_negative_count_moves_the_other_way() {
        let (ctx, env) = editor("a\nb\nc\n");
        at(&ctx, 4);
        run("(move-line-down -1)", &env, &ctx);
        assert_eq!(text(&ctx), "a\nc\nb\n");
        run("(move-line-up -1)", &env, &ctx);
        assert_eq!(text(&ctx), "a\nb\nc\n");
    }

    #[test]
    fn the_first_and_the_last_line_say_there_is_nowhere_to_go() {
        let (ctx, env) = editor("a\nb\n");
        assert!(run("(move-line-up)", &env, &ctx).is_nil());
        assert!(echo(&ctx, &env).contains("above"), "{:?}", echo(&ctx, &env));
        at(&ctx, 2);
        assert!(run("(move-line-down)", &env, &ctx).is_nil());
        assert!(echo(&ctx, &env).contains("below"), "{:?}", echo(&ctx, &env));
        assert_eq!(text(&ctx), "a\nb\n");
        assert!(!modified(&ctx));
    }

    #[test]
    fn the_empty_line_after_the_final_newline_is_not_a_line_to_move_past() {
        // Moving the last line past it would take the newline away from the
        // end of the file and leave an empty line above.
        let (ctx, env) = editor("a\nb\n");
        at(&ctx, 2);
        run("(move-line-down)", &env, &ctx);
        assert_eq!(text(&ctx), "a\nb\n");
        at(&ctx, 4);
        run("(move-line-up)", &env, &ctx);
        assert_eq!(text(&ctx), "a\nb\n");
    }

    #[test]
    fn a_last_line_without_a_newline_moves_and_keeps_having_none() {
        let (ctx, env) = editor("a\nb");
        at(&ctx, 3);
        run("(move-line-up)", &env, &ctx);
        assert_eq!(text(&ctx), "b\na");
        assert_eq!(point(&ctx), 1);
        run("(move-line-down)", &env, &ctx);
        assert_eq!(text(&ctx), "a\nb");
        assert_eq!(point(&ctx), 3);
    }

    #[test]
    fn with_a_region_every_line_it_touches_moves_and_the_region_stays() {
        let (ctx, env) = editor("a\nb\nc\nd\n");
        // From inside b to the start of d: b and c, not d.
        select(&ctx, 2, 6);
        run("(move-line-up)", &env, &ctx);
        assert_eq!(text(&ctx), "b\nc\na\nd\n");
        assert_eq!(
            region(&ctx),
            Some((0, 4)),
            "the region should be on b and c"
        );
        run("(move-line-down)", &env, &ctx);
        run("(move-line-down)", &env, &ctx);
        assert_eq!(text(&ctx), "a\nd\nb\nc\n");
        assert_eq!(region(&ctx), Some((4, 8)));
        assert_eq!(point(&ctx), 8, "point should end the region as it did");
    }

    #[test]
    fn a_region_begun_with_shift_stays_on_after_the_move() {
        // Shift's region ends at the first command that moves point without
        // Shift; the move of the lines it covers is not taken for one.
        let (ctx, env) = loaded("a\nb\nc\n");
        at(&ctx, 2);
        let shift = KeyModifiers {
            shift: true,
            ..Default::default()
        };
        let meta = KeyModifiers {
            alt: true,
            ..Default::default()
        };
        press_with(KeyCode::Down, shift, &ctx, &env);
        assert_eq!(region(&ctx), Some((2, 4)));
        press_with(KeyCode::Up, meta, &ctx, &env);
        assert_eq!(text(&ctx), "b\na\nc\n");
        assert_eq!(region(&ctx), Some((0, 2)));
        press_with(KeyCode::Up, meta, &ctx, &env);
        assert_eq!(text(&ctx), "b\na\nc\n", "b is already the first line");
    }

    #[test]
    fn lines_outside_the_narrowing_are_not_moved_past() {
        let (ctx, env) = editor("a\nb\nc\nd\n");
        run("(narrow-to-region 2 6)", &env, &ctx);
        at(&ctx, 2);
        run("(move-line-up)", &env, &ctx);
        at(&ctx, 4);
        run("(move-line-down)", &env, &ctx);
        assert_eq!(text(&ctx), "a\nb\nc\nd\n");
        run("(move-line-up)", &env, &ctx);
        assert_eq!(text(&ctx), "a\nc\nb\nd\n");
    }

    #[test]
    fn one_undo_puts_a_moved_line_back() {
        let (ctx, env) = loaded("a\nb\nc\n");
        run("(call-interactively 'move-line-down)", &env, &ctx);
        run("(call-interactively 'undo)", &env, &ctx);
        assert_eq!(text(&ctx), "a\nb\nc\n");
    }

    #[test]
    fn meta_and_the_arrows_move_the_line() {
        let (ctx, env) = loaded("");
        for (keys, command) in [("M-<up>", "move-line-up"), ("M-<down>", "move-line-down")] {
            let found = format!(
                "{:?}",
                run(&format!(r#"(key-binding "{keys}")"#), &env, &ctx)
            );
            assert!(
                found.contains(command),
                "{keys} should run {command}, got {found}"
            );
        }
    }

    // ----------------------------------------------------------------
    // Aligning
    // ----------------------------------------------------------------

    #[test]
    fn align_regexp_lines_up_what_follows_the_blanks_before_the_match() {
        let (ctx, env) = editor("a = 1\nbbb = 2\ncc=3\n");
        assert_eq!(
            run(r#"(align-regexp (point-min) (point-max) "=")"#, &env, &ctx),
            LispExp::t()
        );
        assert_eq!(text(&ctx), "a   = 1\nbbb = 2\ncc  =3\n");
    }

    #[test]
    fn spacing_says_how_many_columns_go_before_the_column() {
        let (ctx, env) = editor("a = 1\nbbb    = 2\n");
        run(
            r#"(align-regexp (point-min) (point-max) "=" nil 0)"#,
            &env,
            &ctx,
        );
        assert_eq!(text(&ctx), "a  = 1\nbbb= 2\n");
        run(
            r#"(align-regexp (point-min) (point-max) "=" nil 2)"#,
            &env,
            &ctx,
        );
        assert_eq!(text(&ctx), "a    = 1\nbbb  = 2\n");
    }

    #[test]
    fn lines_the_regexp_does_not_match_are_left_alone() {
        let (ctx, env) = editor("x = 1\n  nothing\nlonger = 2\n");
        run(r#"(align-regexp (point-min) (point-max) "=")"#, &env, &ctx);
        assert_eq!(text(&ctx), "x      = 1\n  nothing\nlonger = 2\n");
    }

    #[test]
    fn a_group_given_is_the_text_replaced() {
        let (ctx, env) = editor("x:1\nlong:2\n");
        run(
            r#"(align-regexp (point-min) (point-max) "([ \\t]*):" 1 0)"#,
            &env,
            &ctx,
        );
        assert_eq!(text(&ctx), "x   :1\nlong:2\n");
    }

    #[test]
    fn repeat_aligns_every_match_a_column_at_a_time() {
        let (ctx, env) = editor("a, bb, c\naaa, b, cc\n");
        run(
            r#"(align-regexp (point-min) (point-max) "," nil 1 t)"#,
            &env,
            &ctx,
        );
        assert_eq!(text(&ctx), "a   , bb , c\naaa , b  , cc\n");
    }

    #[test]
    fn without_repeat_only_the_first_match_of_a_line_is_aligned() {
        let (ctx, env) = editor("a, bb, c\naaa, b, cc\n");
        run(r#"(align-regexp (point-min) (point-max) ",")"#, &env, &ctx);
        assert_eq!(text(&ctx), "a   , bb, c\naaa , b, cc\n");
    }

    #[test]
    fn columns_are_counted_as_the_screen_draws_them() {
        // A Tab reaches to the next stop, an ideogram takes two columns.
        let (ctx, env) = editor("\tx = 1\nyyyyyy = 2\n日本 = 3\n");
        run(
            r#"(setq tab-width 4) (align-regexp (point-min) (point-max) "=")"#,
            &env,
            &ctx,
        );
        assert_eq!(text(&ctx), "\tx  = 1\nyyyyyy = 2\n日本   = 3\n");
    }

    #[test]
    fn point_stays_on_the_text_it_was_on() {
        let (ctx, env) = editor("a = 1\nbbb = 2\n");
        at(&ctx, 4);
        run(r#"(align-regexp (point-min) (point-max) "=")"#, &env, &ctx);
        assert_eq!(text(&ctx), "a   = 1\nbbb = 2\n");
        assert_eq!(point(&ctx), 6, "point should still be before the 1");
    }

    #[test]
    fn lines_already_aligned_are_not_touched() {
        let (ctx, env) = editor("a   = 1\nbbb = 2\n");
        assert!(run(r#"(align-regexp (point-min) (point-max) "=")"#, &env, &ctx).is_nil());
        assert!(!modified(&ctx));
    }

    #[test]
    fn a_broken_regexp_or_a_missing_group_is_an_error() {
        let (ctx, env) = editor("a = 1\n");
        assert!(attempt(r#"(align-regexp 0 5 "(")"#, &env, &ctx).is_err());
        assert!(attempt(r#"(align-regexp 0 5 "=" 1)"#, &env, &ctx).is_err());
        assert!(attempt(r#"(align-regexp 0 5 "=" nil -1)"#, &env, &ctx).is_err());
        assert_eq!(text(&ctx), "a = 1\n");
    }

    #[test]
    fn an_empty_regexp_aligns_nothing_and_says_so() {
        let (ctx, env) = editor("a = 1\n  b = 2\n");
        assert!(run(r#"(align-regexp (point-min) (point-max) "")"#, &env, &ctx).is_nil());
        assert_eq!(text(&ctx), "a = 1\n  b = 2\n");
        assert!(
            echo(&ctx, &env).contains("regexp"),
            "{:?}",
            echo(&ctx, &env)
        );
    }

    #[test]
    fn a_regexp_that_matches_nothing_at_all_still_comes_to_an_end() {
        let (ctx, env) = editor("ab\ncd\n");
        run(
            r#"(align-regexp (point-min) (point-max) "x*" nil 0 t)"#,
            &env,
            &ctx,
        );
        assert_eq!(text(&ctx), "ab\ncd\n");
    }

    #[test]
    fn the_command_asks_for_the_regexp_and_aligns_the_region() {
        let (ctx, env) = loaded("a = 1\nbbb = 2\nccccc = 3\n");
        select(&ctx, 0, 14);
        run("(call-interactively 'align-regexp)", &env, &ctx);
        type_and_confirm("=", &ctx, &env);
        assert_eq!(text(&ctx), "a   = 1\nbbb = 2\nccccc = 3\n");
    }

    #[test]
    fn a_narrowing_that_cuts_through_the_lines_refuses_the_whole_alignment() {
        let (ctx, env) = editor("a = 1\nbbb = 2\n");
        run("(narrow-to-region 2 14)", &env, &ctx);
        assert!(run("(align-regexp 2 14 \"=\")", &env, &ctx).is_nil());
        assert_eq!(text(&ctx), "a = 1\nbbb = 2\n");
    }

    // ----------------------------------------------------------------
    // The family
    // ----------------------------------------------------------------

    #[test]
    fn every_one_is_a_command() {
        let (ctx, env) = editor("");
        for name in [
            "sort-lines",
            "move-line-up",
            "move-line-down",
            "align-regexp",
        ] {
            assert!(
                !run(&format!("(commandp '{name})"), &env, &ctx).is_nil(),
                "{name} should be a command"
            );
        }
    }

    #[test]
    fn a_read_only_buffer_refuses_all_of_them() {
        let (ctx, env) = editor("b = 1\naaa = 2\n");
        run("(set-buffer-read-only t)", &env, &ctx);
        at(&ctx, 2);
        for command in [
            "(sort-lines nil (point-min) (point-max))",
            "(move-line-down)",
            "(align-regexp (point-min) (point-max) \"=\")",
        ] {
            assert!(run(command, &env, &ctx).is_nil(), "{command} should refuse");
        }
        assert_eq!(text(&ctx), "b = 1\naaa = 2\n");
    }
}
