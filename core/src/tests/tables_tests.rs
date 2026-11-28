//! The tables module: aligning, moving from cell to cell, separators, tables
//! kept within a width as grid tables, cookies, and `table-mode`.
//!
//! Design: `doc/architettura-editor.typ, <mod-tables>`.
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
        check_with("", before, command, after);
    }

    /// As `check`, with SETUP, Lisp, run first.
    fn check_with(setup: &str, before: &str, command: &str, after: &str) {
        let (ctx, env) = editor_with(before);
        if !setup.is_empty() {
            run(setup, &env, &ctx);
        }
        run(&format!("({command})"), &env, &ctx);
        assert_eq!(shown(&ctx), after, "\n{setup} {command} on\n{before}");
    }

    /// The table of the wrapping tests, and what it is at 30 columns.
    const FRUIT: &str =
        "| Name | Description |\n|-\n| apple | a round fruit that grows on trees in orchards |@";
    const FRUIT_30: &str = "+-------+-------------------+\n\
                            | Name  | Description       |\n\
                            +=======+===================+\n\
                            | apple | a round fruit     |\n\
                            |       | that grows on     |\n\
                            |       | trees in orchards |\n\
                            +-------+-------------------+";

    #[test]
    fn parse_render_widths() {
        let (ctx, env) = editor_with("@");
        let show = |src: &str| format!("{:?}", run(src, &env, &ctx));
        assert_eq!(
            show(r#"(tables--parse-line "  | a |  b |")"#),
            format!("{:?}", run(r#"'("a" "b")"#, &env, &ctx))
        );
        assert_eq!(
            show(r#"(tables--parse-line "| a || b")"#),
            format!("{:?}", run(r#"'("a" "" "b")"#, &env, &ctx))
        );
        assert_eq!(
            show(r#"(tables--parse-line "|")"#),
            format!("{:?}", run(r#"'("")"#, &env, &ctx))
        );
        assert_eq!(
            show(r#"(tables--parse-line "|---+--|")"#),
            format!("{:?}", run("'sep", &env, &ctx))
        );
        assert_eq!(
            show(r#"(tables--parse-line " |-")"#),
            format!("{:?}", run("'sep", &env, &ctx))
        );
        assert_eq!(
            show(r#"(tables--widths '(("a" "bbb") sep ("cc")))"#),
            format!("{:?}", run("'(2 3)", &env, &ctx))
        );
        assert_eq!(
            show(r#"(tables--widths '(("" "")))"#),
            format!("{:?}", run("'(1 1)", &env, &ctx))
        );
        assert_eq!(
            show(r#"(tables--render-line '("a" "7") '(3 2) "  " '(left right))"#),
            "\"  | a   |  7 |\""
        );
        assert_eq!(
            show(r#"(tables--render-line 'sep '(3 2) "")"#),
            "\"|-----+----|\""
        );
        assert_eq!(
            show(r#"(tables--render-line nil '(1 2) "")"#),
            "\"|   |    |\""
        );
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
        assert_eq!(
            shown(&ctx),
            "| Name  | Qty |\n| apple | 3   |\n| kiwi  | 12  |@"
        );
    }

    #[test]
    fn point_stays_in_its_cell() {
        check(
            "|a|b@b|\n|ccc|d|",
            "table-align",
            "| a   | b@b |\n| ccc | d  |",
        );
        check(
            "|a@   |bb|\n|ccc|d|",
            "table-align",
            "| a@   | bb |\n| ccc | d  |",
        );
        check("@  |a|bb|", "table-align", "  | @a | bb |");
        check(
            "|a|bb|@\n|ccc|d|",
            "table-align",
            "| a   | bb |@\n| ccc | d  |",
        );
        check(
            "|a|bb@\n|ccc|d|",
            "table-align",
            "| a   | bb@ |\n| ccc | d  |",
        );
        check("|a|\n|-@", "table-align", "| a |\n|-@--|");
    }

    #[test]
    fn unicode_widths_count_characters() {
        check(
            "|città|x|\n|a|b|@",
            "table-align",
            "| città | x |\n| a     | b |@",
        );
    }

    #[test]
    fn not_in_a_table_changes_nothing() {
        check("hello@\n|a|", "table-align", "hello@\n|a|");
    }

    #[test]
    fn next_field_moves_right_then_down_then_adds_a_row() {
        check("|a@|b|\n|c|d|", "table-next-field", "| a | @b |\n| c | d |");
        check("|a|b@|\n|c|d|", "table-next-field", "| a | b |\n| @c | d |");
        check(
            "|a|b@|\n|-\n|c|d|",
            "table-next-field",
            "| a | b |\n|---+---|\n| @c | d |",
        );
        check(
            "|a|b|\n|c|d@|",
            "table-next-field",
            "| a | b |\n| c | d |\n| @  |   |",
        );
        check(
            "|aaa|b|\n|-@",
            "table-next-field",
            "| aaa | b |\n|-----+---|\n| @    |   |",
        );
        check("  |a@", "table-next-field", "  | a |\n  | @  |");
    }

    #[test]
    fn previous_field_moves_left_then_up() {
        check(
            "|a|b|\n|c|@d|",
            "table-previous-field",
            "| a | b |\n| @c | d |",
        );
        check(
            "|a|b|\n|-\n|@c|d|",
            "table-previous-field",
            "| a | @b |\n|---+---|\n| c | d |",
        );
        check("|a@|b|", "table-previous-field", "| @a | b |");
    }

    #[test]
    fn next_row_goes_down_in_the_same_column() {
        check("|a|b@|\n|c|d|", "table-next-row", "| a | b |\n| c | @d |");
        check("|a|b@|", "table-next-row", "| a | b |\n|   | @  |");
        check(
            "|h|b@|\n|-\n|c|d|",
            "table-next-row",
            "| h | b |\n|   | @  |\n|---+---|\n| c | d |",
        );
    }

    #[test]
    fn an_aligned_table_is_not_touched() {
        let (ctx, env) = editor_with("| a | b |\n| c | d@ |");
        let before = format!("{:?}", run("(buffer-modified-tick)", &env, &ctx));
        run("(table-align)", &env, &ctx);
        assert_eq!(
            format!("{:?}", run("(buffer-modified-tick)", &env, &ctx)),
            before
        );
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
            format!(
                "{:?}",
                run(&format!("(nth 1 (key-binding \"{key}\"))"), env, ctx)
            )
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
        assert_eq!(
            format!("{:?}", run("(minor-mode-p 'table-mode)", &env, &ctx)),
            format!("{:?}", run("t", &env, &ctx))
        );
    }

    // ----------------------------------------------------------------
    // Separators
    // ----------------------------------------------------------------

    #[test]
    fn a_separator_goes_below_the_row_and_point_stays() {
        check(
            "|a|b@|\n|c|d|",
            "table-insert-separator",
            "| a | b@ |\n|---+---|\n| c | d |",
        );
        check(
            "|a|b|\n|-\n|c@|d|",
            "table-insert-separator",
            "| a | b |\n|---+---|\n| c@ | d |\n|---+---|",
        );
        // Not twice.
        check(
            "|a@|b|\n|-\n|c|d|",
            "table-insert-separator",
            "| a@ | b |\n|---+---|\n| c | d |",
        );
    }

    #[test]
    fn row_separators_go_between_every_two_rows() {
        check_with(
            "(setq table-row-separators t)",
            "|h|\n|-\n|a@|\n|b|",
            "table-align",
            "| h |\n|---|\n| a@ |\n|---|\n| b |",
        );
        // Return goes past them to the next row, and adds one past the last.
        check_with(
            "(setq table-row-separators t)",
            "|a@|\n|-\n|b|",
            "table-next-row",
            "| a |\n|---|\n| @b |",
        );
        check_with(
            "(setq table-row-separators t)",
            "|a|\n|-\n|b@|",
            "table-next-row",
            "| a |\n|---|\n| b |\n|---|\n| @  |",
        );
    }

    // ----------------------------------------------------------------
    // Keeping within a width
    // ----------------------------------------------------------------

    #[test]
    fn a_table_that_fits_is_left_an_org_table() {
        check_with(
            "(setq table-fit-width 80)",
            "|a|bb|@",
            "table-align",
            "| a | bb |@",
        );
    }

    #[test]
    fn a_table_too_wide_wraps_between_words_as_a_grid_table() {
        let (ctx, env) = editor_with(FRUIT);
        run("(setq table-fit-width 30) (table-align)", &env, &ctx);
        let text = ctx.with_current_buffer(|b| b.text.to_string());
        assert_eq!(text, FRUIT_30);
        assert!(
            text.lines().all(|line| line.chars().count() <= 30),
            "within the width"
        );
    }

    #[test]
    fn t_is_the_fill_column() {
        let (ctx, env) = editor_with(FRUIT);
        run(
            "(set-fill-column 30) (setq table-fit-width t) (table-align)",
            &env,
            &ctx,
        );
        assert_eq!(ctx.with_current_buffer(|b| b.text.to_string()), FRUIT_30);
    }

    #[test]
    fn a_grid_table_is_wrapped_again_as_its_cells_change() {
        // A row is the lines between two borders: its cells are read whole.
        let edited = FRUIT_30.replace("| trees in orchards |", "| trees |@");
        let (ctx, env) = editor_with(&edited);
        run("(setq table-fit-width 30) (table-align)", &env, &ctx);
        assert_eq!(
            ctx.with_current_buffer(|b| b.text.to_string()),
            "+-------+--------------------+\n\
             | Name  | Description        |\n\
             +=======+====================+\n\
             | apple | a round fruit that |\n\
             |       | grows on trees     |\n\
             +-------+--------------------+"
        );
    }

    #[test]
    fn without_a_width_a_grid_row_goes_back_on_one_line() {
        let (ctx, env) = editor_with(&format!("{FRUIT_30}@"));
        run("(table-align)", &env, &ctx);
        assert_eq!(
            ctx.with_current_buffer(|b| b.text.to_string()),
            "+-------+-----------------------------------------------+\n\
             | Name  | Description                                   |\n\
             +=======+===============================================+\n\
             | apple | a round fruit that grows on trees in orchards |\n\
             +-------+-----------------------------------------------+"
        );
    }

    #[test]
    fn a_table_that_cannot_fit_goes_past_the_width_and_says_so() {
        let (ctx, env) = editor_with(FRUIT);
        run("(setq table-fit-width 10) (table-align)", &env, &ctx);
        let text = ctx.with_current_buffer(|b| b.text.to_string());
        // No word broken, and no cell of three words or more with fewer than
        // two on a line, on average.
        assert!(text.contains("| orchards"), "{text}");
        assert!(text.contains("| a round fruit"), "{text}");
        assert!(
            ctx.get_echo_message().contains("wider than 10"),
            "{}",
            ctx.get_echo_message()
        );
    }

    #[test]
    fn short_columns_keep_their_width_and_full_ones_take_the_room() {
        let (ctx, env) = editor_with(
            "| id | name | notes |\n\
             | 1 | Ada | wrote the first program for a machine that was never built |\n\
             | 2 | Alan | asked whether machines can think and answered with a test |@",
        );
        run("(setq table-fit-width 50) (table-align)", &env, &ctx);
        let text = ctx.with_current_buffer(|b| b.text.to_string());
        let lines: Vec<&str> = text.lines().collect();
        assert!(
            lines.iter().all(|line| line.chars().count() <= 50),
            "{text}"
        );
        // Two lines a row: the narrowest the notes can take for that.
        assert!(
            lines.contains(&"| id | name | notes                          |"),
            "{text}"
        );
        assert_eq!(lines.len(), 9, "borders, and two lines a row: {text}");
        assert!(
            text.contains("|  1 | Ada  |"),
            "numbers stay to the right: {text}"
        );
    }

    #[test]
    fn stacking_single_words_is_refused() {
        let (ctx, env) = editor_with("| one two three four five six |@");
        run("(setq table-fit-width 12) (table-align)", &env, &ctx);
        let text = ctx.with_current_buffer(|b| b.text.to_string());
        // Six words on no more than three lines.
        assert_eq!(
            text.lines().filter(|line| line.starts_with('|')).count(),
            3,
            "{text}"
        );
        run("(setq table-wrap-min-words nil) (table-align)", &env, &ctx);
        let text = ctx.with_current_buffer(|b| b.text.to_string());
        assert!(
            text.lines().filter(|line| line.starts_with('|')).count() > 3,
            "{text}"
        );
    }

    #[test]
    fn point_stays_on_its_character_when_the_cell_wraps() {
        let (ctx, env) = editor_with(&FRUIT.replace("grows on", "gr@ows on").replace("|@", "|"));
        run("(setq table-fit-width 30) (table-align)", &env, &ctx);
        assert!(
            shown(&ctx).contains("| that gr@ows on     |"),
            "{}",
            shown(&ctx)
        );
        // After a blank, at the start of the next word, on the next line.
        let (ctx, env) = editor_with(
            &FRUIT
                .replace("fruit that", "fruit @that")
                .replace("|@", "|"),
        );
        run("(setq table-fit-width 30) (table-align)", &env, &ctx);
        assert!(
            shown(&ctx).contains("| @that grows on     |"),
            "{}",
            shown(&ctx)
        );
    }

    #[test]
    fn tab_and_return_move_by_whole_rows_of_a_grid_table() {
        let (ctx, env) = editor_with(&FRUIT_30.replacen("| Name ", "| N@ame ", 1));
        run("(setq table-fit-width 30) (table-next-field)", &env, &ctx);
        assert!(shown(&ctx).contains("| @Description"), "{}", shown(&ctx));
        run("(table-next-field)", &env, &ctx);
        assert!(shown(&ctx).contains("| @apple"), "{}", shown(&ctx));
        run("(table-next-row)", &env, &ctx);
        // Past the last row: a new one, with its border.
        assert!(
            shown(&ctx).ends_with("+-------+-------------------+\n| @      |                   |\n+-------+-------------------+"),
            "{}",
            shown(&ctx)
        );
    }

    #[test]
    fn to_org_puts_each_row_back_on_one_line() {
        let (ctx, env) = editor_with(&format!("{FRUIT_30}@"));
        run("(setq table-fit-width 30) (table-to-org)", &env, &ctx);
        assert_eq!(
            ctx.with_current_buffer(|b| b.text.to_string()),
            "| Name  | Description                                   |\n\
             |-------+-----------------------------------------------|\n\
             | apple | a round fruit that grows on trees in orchards |"
        );
    }

    // ----------------------------------------------------------------
    // Cookies, and wide characters
    // ----------------------------------------------------------------

    #[test]
    fn a_width_cookie_wraps_its_column() {
        check(
            "| <8> |\n| one two three four |@",
            "table-align",
            "+----------+\n| <8>      |\n+----------+\n| one two  |@\n| three    |\n| four     |\n+----------+",
        );
    }

    #[test]
    fn alignment_cookies_align_their_columns() {
        check(
            "| <r> | <c> | <l> |\n| a | b | 1 |\n| bbb | ccccc | 22 |@",
            "table-align",
            "| <r> |  <c>  | <l> |\n|   a |   b   | 1   |\n| bbb | ccccc | 22  |@",
        );
    }

    #[test]
    fn wide_characters_take_two_columns() {
        check(
            "|日本|x|\n|a|b|@",
            "table-align",
            "| 日本 | x |\n| a    | b |@",
        );
    }

    #[test]
    fn the_separator_key_lives_in_the_cells() {
        let (ctx, env) = editor_with("text@\n|a|b|\n|c|d|");
        run("(table-mode 1)", &env, &ctx);
        press(&ctx, &env, "<down> C-a C-c -");
        assert_eq!(shown(&ctx), "text\n| @a | b |\n|---+---|\n| c | d |");
    }

    #[test]
    fn a_large_table_kept_within_a_width_aligns_as_one_command() {
        let row = "| 12 | a name of some length | the notes of this row run on for a while, \
                   long enough to wrap twice or more at eighty columns of the screen | ok |";
        let table = vec![row; 60].join("\n");
        let (ctx, env) = editor_with(&format!("{table}@"));
        run("(setq table-fit-width 80)", &env, &ctx);
        // As a key press, within the fuel a command has.
        press(&ctx, &env, "C-c |");
        let text = ctx.with_current_buffer(|b| b.text.to_string());
        assert!(
            text.starts_with("+----+"),
            "a grid table: {}",
            ctx.get_echo_message()
        );
        assert!(
            text.lines().all(|line| line.chars().count() <= 80),
            "{text}"
        );
    }

    #[test]
    fn tab_past_the_last_cell_of_a_grid_table_keeps_its_border_last() {
        let (ctx, env) = editor_with(&FRUIT_30.replacen("orchards |", "orch@ards |", 1));
        run("(setq table-fit-width 30) (table-next-field)", &env, &ctx);
        assert!(
            shown(&ctx).ends_with("| trees in orchards |\n+-------+-------------------+\n| @      |                   |\n+-------+-------------------+"),
            "{}",
            shown(&ctx)
        );
        // In an Org table, above the separator that ends it.
        check(
            "|a|\n|b@|\n|-",
            "table-next-field",
            "| a |\n| b |\n| @  |\n|---|",
        );
    }

    #[test]
    fn a_short_phrase_stays_on_one_line() {
        let (ctx, env) = editor_with(
            "| C-c pipe | pads every cell to the width of its column and draws the separators again |@",
        );
        run("(setq table-fit-width 40) (table-align)", &env, &ctx);
        let text = ctx.with_current_buffer(|b| b.text.to_string());
        assert!(text.contains("| C-c pipe |"), "{text}");
        assert!(
            text.lines().all(|line| line.chars().count() <= 40),
            "{text}"
        );
    }
}
