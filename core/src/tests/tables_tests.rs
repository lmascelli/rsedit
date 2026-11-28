//! The tables module: aligning, moving from cell to cell, and `table-mode`.
#[cfg(test)]
mod tests {
    use crate::buffer::{BufferTrait, gap_buffer::GapBuffer};
    use crate::editor::{EditorState, create_global_env};
    use crate::input::parse_key_sequence;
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

    /// TEXT in *scratch*, point where `@` is (the `@` taken out).
    fn editor_with(text: &str) -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        env.set_variable("frame-width".into(), LispExp::number(80.0));
        env.set_variable("frame-height".into(), LispExp::number(24.0));
        for source in [
            include_str!("../../lisp/base/commands.lisp"),
            include_str!("../../lisp/base/debug.lisp"),
            include_str!("../../lisp/base/common-keymaps.lisp"),
            include_str!("../../lisp/features/tables.lisp"),
        ] {
            eval_str(source, &env, &ctx).expect("loading the lisp");
        }
        let at = text.chars().position(|c| c == '@').expect("an @ for point");
        let clean: String = text.chars().filter(|c| *c != '@').collect();
        ctx.with_buffer_mut("*scratch*", |b| {
            b.text = GapBuffer::from(clean.as_str());
            let (line, col) = b.text.cursor_1d_to_2d(at);
            b.text.cursor_move(line, col);
        });
        (ctx, env)
    }

    /// The text with `@` where point is.
    fn shown(ctx: &Ctx) -> String {
        ctx.with_current_buffer(|b| {
            let text = b.text.to_string();
            let at = b.text.cursor_pos_1d();
            let mut out: String = text.chars().take(at).collect();
            out.push('@');
            out.extend(text.chars().skip(at));
            out
        })
    }

    fn press(ctx: &Ctx, env: &Arc<Env<Ctx>>, keys: &str) {
        for key in parse_key_sequence(keys).expect("keys parse") {
            ctx.handle_key_event(key, env);
        }
    }

    fn check(before: &str, command: &str, after: &str) {
        let (ctx, env) = editor_with(before);
        run(&format!("({command})"), &env, &ctx);
        assert_eq!(shown(&ctx), after, "\n{command} on\n{before}");
    }

    #[test]
    fn parse_render_widths() {
        let (ctx, env) = editor_with("@");
        let show = |src: &str| format!("{:?}", run(src, &env, &ctx));
        assert_eq!(show(r#"(tables--parse-line "  | a |  b |")"#), format!("{:?}", run(r#"'("a" "b")"#, &env, &ctx)));
        assert_eq!(show(r#"(tables--parse-line "| a || b")"#), format!("{:?}", run(r#"'("a" "" "b")"#, &env, &ctx)));
        assert_eq!(show(r#"(tables--parse-line "|")"#), format!("{:?}", run(r#"'("")"#, &env, &ctx)));
        assert_eq!(show(r#"(tables--parse-line "|---+--|")"#), format!("{:?}", run("'sep", &env, &ctx)));
        assert_eq!(show(r#"(tables--parse-line " |-")"#), format!("{:?}", run("'sep", &env, &ctx)));
        assert_eq!(show(r#"(tables--widths '(("a" "bbb") sep ("cc")))"#), format!("{:?}", run("'(2 3)", &env, &ctx)));
        assert_eq!(show(r#"(tables--widths '(("" "")))"#), format!("{:?}", run("'(1 1)", &env, &ctx)));
        assert_eq!(
            show(r#"(tables--render-line '("a" "7") '(3 2) "  " '(nil t))"#),
            "\"  | a   |  7 |\""
        );
        assert_eq!(show(r#"(tables--render-line 'sep '(3 2) "")"#), "\"|-----+----|\"");
        assert_eq!(show(r#"(tables--render-line nil '(1 2) "")"#), "\"|   |    |\"");
    }

    #[test]
    fn align_pads_columns_and_draws_separators() {
        check(
            "|a|bb|\n|-\n|ccc|d|@",
            "table-align",
            "| a   | bb |\n|-----+----|\n| ccc | d  |@",
        );
    }

    #[test]
    fn align_keeps_indentation_text_around_and_completes_short_rows() {
        check(
            "before\n  |@a|b|c|\n  |dd|\nafter",
            "table-align",
            "before\n  | @a  | b | c |\n  | dd |   |   |\nafter",
        );
    }

    #[test]
    fn numbers_go_to_the_right() {
        check(
            "| Name | Qty |\n| apple | 3 |\n| kiwi | 12.5 |@",
            "table-align",
            "| Name  |  Qty |\n| apple |    3 |\n| kiwi  | 12.5 |@",
        );
        let (ctx, env) = editor_with("| Name | Qty |\n| apple | 3 |\n| kiwi | 12 |@");
        run("(setq table-number-fraction nil) (table-align)", &env, &ctx);
        assert_eq!(shown(&ctx), "| Name  | Qty |\n| apple | 3   |\n| kiwi  | 12  |@");
    }

    #[test]
    fn point_stays_in_its_cell() {
        check("|a|b@b|\n|ccc|d|", "table-align", "| a   | b@b |\n| ccc | d  |");
        check("|a@   |bb|\n|ccc|d|", "table-align", "| a@   | bb |\n| ccc | d  |");
        check("@  |a|bb|", "table-align", "  | @a | bb |");
        check("|a|bb|@\n|ccc|d|", "table-align", "| a   | bb |@\n| ccc | d  |");
        check("|a|bb@\n|ccc|d|", "table-align", "| a   | bb@ |\n| ccc | d  |");
        check("|a|\n|-@", "table-align", "| a |\n|-@--|");
    }

    #[test]
    fn unicode_widths_count_characters() {
        check("|città|x|\n|a|b|@", "table-align", "| città | x |\n| a     | b |@");
    }

    #[test]
    fn not_in_a_table_changes_nothing() {
        check("hello@\n|a|", "table-align", "hello@\n|a|");
    }

    #[test]
    fn next_field_moves_right_then_down_then_adds_a_row() {
        check("|a@|b|\n|c|d|", "table-next-field", "| a | @b |\n| c | d |");
        check("|a|b@|\n|c|d|", "table-next-field", "| a | b |\n| @c | d |");
        check("|a|b@|\n|-\n|c|d|", "table-next-field", "| a | b |\n|---+---|\n| @c | d |");
        check("|a|b|\n|c|d@|", "table-next-field", "| a | b |\n| c | d |\n| @  |   |");
        check("|aaa|b|\n|-@", "table-next-field", "| aaa | b |\n|-----+---|\n| @    |   |");
        check("  |a@", "table-next-field", "  | a |\n  | @  |");
    }

    #[test]
    fn previous_field_moves_left_then_up() {
        check("|a|b|\n|c|@d|", "table-previous-field", "| a | b |\n| @c | d |");
        check("|a|b|\n|-\n|@c|d|", "table-previous-field", "| a | @b |\n|---+---|\n| c | d |");
        check("|a@|b|", "table-previous-field", "| @a | b |");
    }

    #[test]
    fn next_row_goes_down_in_the_same_column() {
        check("|a|b@|\n|c|d|", "table-next-row", "| a | b |\n| c | @d |");
        check("|a|b@|", "table-next-row", "| a | b |\n|   | @  |");
        check("|h|b@|\n|-\n|c|d|", "table-next-row", "| h | b |\n|   | @  |\n|---+---|\n| c | d |");
    }

    #[test]
    fn an_aligned_table_is_not_touched() {
        let (ctx, env) = editor_with("| a | b |\n| c | d@ |");
        let before = format!("{:?}", run("(buffer-modified-tick)", &env, &ctx));
        run("(table-align)", &env, &ctx);
        assert_eq!(format!("{:?}", run("(buffer-modified-tick)", &env, &ctx)), before);
        assert_eq!(shown(&ctx), "| a | b |\n| c | d@ |");
    }

    #[test]
    fn the_global_key_aligns_and_one_undo_takes_it_back() {
        let (ctx, env) = editor_with("|a|bb|\n|ccc|d|@");
        press(&ctx, &env, "C-c |");
        assert_eq!(shown(&ctx), "| a   | bb |\n| ccc | d  |@");
        run("(undo)", &env, &ctx);
        let text = ctx.with_current_buffer(|b| b.text.to_string());
        assert_eq!(text, "|a|bb|\n|ccc|d|");
    }

    #[test]
    fn table_mode_keys_live_only_in_tables() {
        let (ctx, env) = editor_with("text@\n|a|b|\n|c|d|");
        run("(table-mode 1)", &env, &ctx);
        let binding = |ctx: &Ctx, env: &Arc<Env<Ctx>>, key: &str| {
            format!("{:?}", run(&format!("(nth 1 (key-binding \"{key}\"))"), env, ctx))
        };
        let outside_tab = binding(&ctx, &env, "<tab>");
        assert!(!outside_tab.contains("table"), "outside: {outside_tab}");
        // Into the table with a command, which runs post-command-hook.
        press(&ctx, &env, "<down> C-a");
        assert!(binding(&ctx, &env, "<tab>").contains("table-next-field"));
        assert!(binding(&ctx, &env, "S-<tab>").contains("table-previous-field"));
        assert!(binding(&ctx, &env, "<ret>").contains("table-next-row"));
        press(&ctx, &env, "<tab>");
        assert_eq!(shown(&ctx), "text\n| a | @b |\n| c | d |");
        press(&ctx, &env, "<tab>");
        press(&ctx, &env, "<tab>");
        press(&ctx, &env, "<tab>");
        assert_eq!(shown(&ctx), "text\n| a | b |\n| c | d |\n| @  |   |");
        // Typing in the new cell, then Tab realigns.
        press(&ctx, &env, "x x x");
        press(&ctx, &env, "<tab>");
        assert_eq!(shown(&ctx), "text\n| a   | b |\n| c   | d |\n| xxx | @  |");
        // Back out: Return is newline again.
        press(&ctx, &env, "<up> <up> <up> <end>");
        assert_eq!(binding(&ctx, &env, "<tab>"), outside_tab);
        press(&ctx, &env, "<ret>");
        assert!(shown(&ctx).starts_with("text\n@\n| a"), "{}", shown(&ctx));
        // Off: no keys even in the table.
        run("(table-mode 0)", &env, &ctx);
        press(&ctx, &env, "<down>");
        assert!(!binding(&ctx, &env, "<tab>").contains("table"));
    }

    #[test]
    fn global_table_mode_turns_it_on() {
        let (ctx, env) = editor_with("@|a|");
        run("(global-table-mode 1)", &env, &ctx);
        assert_eq!(format!("{:?}", run("(minor-mode-p 'table-mode)", &env, &ctx)), format!("{:?}", run("t", &env, &ctx)));
    }
}
