//! The tables module: aligning, moving from cell to cell, separators, tables
//! kept within a width as grid tables, cookies, line breaks in cells, sorting,
//! formulas, and `table-mode`.
//!
//! Design: `doc/architettura-editor.typ, <mod-tables>`.
#[cfg(test)]
mod tests {
    use crate::buffer::{BufferTrait, gap_buffer::GapBuffer};
    use crate::editor::{EditorState, create_global_env};
    use crate::input::parse_key_sequence;
    use crate::ui::Face;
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
        assert!(binding(&ctx, &env, "<ret>").contains("table-return"));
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

    // ----------------------------------------------------------------
    // Line breaks in a cell
    // ----------------------------------------------------------------

    const BROKEN: &str = "+------+-------------+\n\
                          | Name | Notes       |\n\
                          +======+=============+\n\
                          | pear | first line\\ |\n\
                          |      | @second line |\n\
                          +------+-------------+";

    #[test]
    fn return_breaks_the_line_of_a_cell_of_a_grid_table() {
        let whole = "+------+------------------------+\n\
                     | Name | Notes                  |\n\
                     +======+========================+\n\
                     | pear | first line @second line |\n\
                     +------+------------------------+";
        check(whole, "table-return", BROKEN);
        // Again: an empty line, a break of its own.
        check(
            BROKEN,
            "table-return",
            &BROKEN.replace(
                "|      | @second",
                "|      | \\           |\n|      | @second",
            ),
        );
    }

    #[test]
    fn a_line_break_outlives_every_alignment_and_width() {
        let (ctx, env) =
            editor_with(&BROKEN.replace("second line |", "second line that runs on |"));
        let shape = |ctx: &Ctx| ctx.with_current_buffer(|b| b.text.to_string());
        run("(setq table-fit-width 24) (table-align)", &env, &ctx);
        assert_eq!(
            shape(&ctx),
            "+------+--------------+\n\
             | Name | Notes        |\n\
             +======+==============+\n\
             | pear | first line\\  |\n\
             |      | second line  |\n\
             |      | that runs on |\n\
             +------+--------------+",
        );
        run("(setq table-fit-width nil) (table-align)", &env, &ctx);
        assert_eq!(
            shape(&ctx),
            "+------+--------------------------+\n\
             | Name | Notes                    |\n\
             +======+==========================+\n\
             | pear | first line\\              |\n\
             |      | second line that runs on |\n\
             +------+--------------------------+"
        );
    }

    #[test]
    fn a_break_at_the_end_of_a_cell_opens_a_line_to_type_on() {
        let (ctx, env) = editor_with("+----+\n| ab@ |\n+----+");
        run("(table-return)", &env, &ctx);
        assert_eq!(shown(&ctx), "+-----+\n| ab\\ |\n| @    |\n+-----+");
        run("(insert \"cd\") (table-align)", &env, &ctx);
        assert_eq!(shown(&ctx), "+-----+\n| ab\\ |\n| cd@  |\n+-----+");
    }

    #[test]
    fn breaking_a_cell_of_an_org_table_makes_it_a_grid_table_and_back() {
        check(
            "| h | k |\n|-\n| a@b | c |",
            "table-other-return",
            "+----+---+\n| h  | k |\n+====+===+\n| a\\ | c |\n| @b  |   |\n+----+---+",
        );
        let (ctx, env) = editor_with("| h | k |\n|-\n| a@b | c |");
        run("(table-other-return) (table-to-org)", &env, &ctx);
        // The break is still there, for the next time the table is a grid.
        assert_eq!(shown(&ctx), "| h    | k |\n|------+---|\n| a\\ @b | c |");
    }

    #[test]
    fn return_goes_down_in_an_org_table_and_the_other_return_in_a_grid_one() {
        check("|a|b@|\n|c|d|", "table-return", "| a | b |\n| c | @d |");
        check(
            "+---+\n| a@ |\n+---+\n| b |\n+---+",
            "table-other-return",
            "+---+\n| a |\n+---+\n| @b |\n+---+",
        );
        // On a border there is no line to break.
        check(
            "+---@+\n| a |\n+---+",
            "table-return",
            "+---+\n| @a |\n+---+",
        );
    }

    #[test]
    fn two_backslashes_at_the_end_of_a_line_are_text() {
        let table = "+--------+\n| C:\\\\   |\n+--------+\n| a      |@\n+--------+";
        let (ctx, env) = editor_with(table);
        run("(table-align)", &env, &ctx);
        assert_eq!(
            shown(&ctx),
            "+------+\n| C:\\\\ |\n+------+\n| a    |@\n+------+"
        );
    }

    #[test]
    fn the_return_keys_break_and_go_down() {
        let (ctx, env) = editor_with("+----+\n| ab@ |\n+----+");
        run("(table-mode 1)", &env, &ctx);
        press(&ctx, &env, "<ret> c <ret> d M-<ret>");
        assert_eq!(
            shown(&ctx),
            "+-----+\n| ab\\ |\n| c\\  |\n| d   |\n+-----+\n| @    |\n+-----+"
        );
    }

    /// What the overlays that hide line breaks cover, in order.
    fn hidden(ctx: &Ctx) -> Vec<usize> {
        ctx.with_current_buffer(|b| {
            b.overlays
                .iter()
                .filter(|overlay| &*overlay.category == "table-line-break")
                .map(|overlay| {
                    assert_eq!(b.text.slice(overlay.start, overlay.end), "\\");
                    overlay.start
                })
                .collect()
        })
    }

    #[test]
    fn line_breaks_are_hidden_only_when_asked_and_only_as_breaks() {
        let table = BROKEN.replace("pear", "p\\ear").replace('@', "");
        let text = format!("a \\ | b\n{table}\n\n| x\\ |@");
        let (ctx, env) = editor_with(&text);
        run("(table-mode 1)", &env, &ctx);
        assert_eq!(hidden(&ctx), Vec::<usize>::new());
        // The one at the end of a cell's line, not those in the text around
        // the table, in a word or in an Org table.
        run("(setq table-hide-line-breaks t) (table-mode 1)", &env, &ctx);
        let at =
            text.chars().position(|c| c == '\n').unwrap() + 1 + table.find("line\\").unwrap() + 4;
        assert_eq!(hidden(&ctx), vec![at]);
        assert!(
            ctx.face_style(Face::named("table-line-break").expect("the face"))
                .hidden,
            "drawn as blank"
        );
        run("(table-mode -1)", &env, &ctx);
        assert_eq!(hidden(&ctx), Vec::<usize>::new());
    }

    #[test]
    fn hidden_line_breaks_follow_what_is_typed() {
        let (ctx, env) = editor_with("+----+\n| ab@ |\n+----+");
        run("(setq table-hide-line-breaks t) (table-mode 1)", &env, &ctx);
        press(&ctx, &env, "<ret>");
        assert_eq!(hidden(&ctx).len(), 1);
        // Text after the \ makes it a character like the others.
        press(&ctx, &env, "<up> <end> C-b C-b x");
        assert_eq!(shown(&ctx), "+-----+\n| ab\\x@ |\n|     |\n+-----+");
        assert_eq!(hidden(&ctx), Vec::<usize>::new());
        run("(undo)", &env, &ctx);
        press(&ctx, &env, "C-c |");
        assert_eq!(hidden(&ctx).len(), 1);
    }

    // ----------------------------------------------------------------
    // Sorting
    // ----------------------------------------------------------------

    const PRICES: &str = "| what  | price |\n\
                          |-------+-------|\n\
                          | pear  |    12 |\n\
                          | Apple |     9 |\n\
                          | fig   |       |\n\
                          | date  |   1,5 |\n\
                          |-------+-------|\n\
                          | total |  22.5 |";

    /// The first cells of the rows of the table, after sorting PRICES with
    /// COMMAND from the first cell that begins with FROM.
    fn sorted(from: &str, command: &str) -> Vec<String> {
        let (ctx, env) = editor_with(&PRICES.replacen(from, &format!("@{from}"), 1));
        run(command, &env, &ctx);
        assert!(
            shown(&ctx).contains(&format!("@{from}")),
            "point stays on its row: {}",
            shown(&ctx)
        );
        ctx.with_current_buffer(|b| b.text.to_string())
            .lines()
            .filter_map(|line| line.split('|').nth(1).map(|cell| cell.trim().to_string()))
            .filter(|cell| !cell.starts_with('-'))
            .collect()
    }

    #[test]
    fn rows_are_sorted_between_the_separators_around_point() {
        assert_eq!(
            sorted("pear", "(table-sort-rows \"text\")"),
            ["what", "Apple", "date", "fig", "pear", "total"]
        );
        assert_eq!(
            sorted("pear", "(table-sort-rows \"text\" t)"),
            ["what", "pear", "fig", "date", "Apple", "total"]
        );
        // From the header, the rows below it.
        assert_eq!(
            sorted("what", "(table-sort-rows \"text\")"),
            ["what", "Apple", "date", "fig", "pear", "total"]
        );
    }

    #[test]
    fn rows_with_nothing_to_sort_by_go_last_either_way() {
        assert_eq!(
            sorted("12", "(table-sort-rows \"number\")"),
            ["what", "date", "Apple", "pear", "fig", "total"]
        );
        assert_eq!(
            sorted("12", "(table-sort-rows \"number\" t)"),
            ["what", "pear", "Apple", "date", "fig", "total"]
        );
    }

    #[test]
    fn a_criterion_can_be_a_function_a_formula_or_one_of_your_own() {
        assert_eq!(
            sorted("pear", "(table-sort-rows 'length)"),
            ["what", "fig", "pear", "date", "Apple", "total"]
        );
        assert_eq!(
            sorted("pear", "(table-sort-rows \"(- 0 $price)\")"),
            ["what", "pear", "Apple", "date", "fig", "total"]
        );
        assert_eq!(
            sorted(
                "pear",
                "(setq table-sort-criteria (cons (cons \"last\" (lambda (cell) (substring cell (- (length cell) 1)))) table-sort-criteria)) \
                 (table-sort-rows \"last\")"
            ),
            ["what", "Apple", "date", "fig", "pear", "total"]
        );
    }

    #[test]
    fn a_criterion_there_is_not_leaves_the_table_as_it_is() {
        let (ctx, env) = editor_with("|b@|\n|a|");
        run("(table-sort-rows \"size\")", &env, &ctx);
        assert_eq!(shown(&ctx), "|b@|\n|a|");
        assert!(
            ctx.get_echo_message().contains("No criterion size"),
            "{}",
            ctx.get_echo_message()
        );
    }

    #[test]
    fn dates_are_sorted_by_day_whichever_way_they_are_written() {
        check(
            "| 03/02/2026 |\n| 2026-01-15 |\n| - |\n| 15.01.2026 09:30 |\n| 1/2/2025@ |",
            "table-sort-rows \"date\"",
            "| 1/2/2025@         |\n| 2026-01-15       |\n| 15.01.2026 09:30 |\n| 03/02/2026       |\n| -                |",
        );
    }

    #[test]
    fn cookies_and_the_rows_of_a_grid_table_are_sorted_as_wholes() {
        check(
            "+-----+\n| h   |\n+=====+\n| <3> |\n+-----+\n| b\\  |\n| z   |\n+-----+\n| a@   |\n+-----+",
            "table-sort-rows \"text\"",
            "+-----+\n| h   |\n+=====+\n| <3> |\n+-----+\n| a@   |\n+-----+\n| b\\  |\n| z   |\n+-----+",
        );
    }

    #[test]
    fn the_sort_key_asks_and_offers_what_the_column_holds() {
        let (ctx, env) = editor_with(&PRICES.replace("12", "12@"));
        run("(table-mode 1)", &env, &ctx);
        // Typed text first, so that undo has something not to take back.
        press(&ctx, &env, "3 C-c ^ <ret>");
        let text = ctx.with_current_buffer(|b| b.text.to_string());
        let at = |word: &str| text.find(word).expect("the row");
        assert!(
            at("date") < at("Apple") && at("Apple") < at("pear"),
            "{text}"
        );
        run("(undo)", &env, &ctx);
        assert_eq!(
            ctx.with_current_buffer(|b| b.text.to_string()),
            PRICES.replace("12", "123"),
            "one step takes the sorting back, and only that"
        );
    }

    // ----------------------------------------------------------------
    // Formulas
    // ----------------------------------------------------------------

    /// The buffer and the message after COMMAND on TEXT, point at its start.
    /// AT is an @ in it, since @ is point in these tests.
    fn calculate(text: &str, command: &str) -> (String, String) {
        let (ctx, env) = editor_with("@");
        let quoted = text
            .replace("AT", "@")
            .replace('\\', "\\\\")
            .replace('"', "\\\"");
        run(
            &format!("(insert \"{quoted}\") (goto-char (point-min)) ({command})"),
            &env,
            &ctx,
        );
        (
            ctx.with_current_buffer(|b| b.text.to_string()),
            ctx.get_echo_message(),
        )
    }

    fn check_formulas(before: &str, after: &str) {
        let (text, said) = calculate(before, "table-recalculate");
        assert_eq!(text, after.replace("AT", "@"), "{said}");
    }

    #[test]
    fn a_formula_fills_its_column_below_the_header_and_a_cell_has_its_own() {
        check_formulas(
            "| what | qty | price | total |\n|-\n| pear | 3 | 1.5 | |\n| fig | 12 | 2 | |\n|-\n| sum | | | |\n\
             #+TBLFM: $4=(* $2 $3)::AT>$4=(apply '+ ATI..ATII)",
            "| what | qty | price | total |\n\
             |------+-----+-------+-------|\n\
             | pear |   3 |   1.5 |   4.5 |\n\
             | fig  |  12 |     2 |    24 |\n\
             |------+-----+-------+-------|\n\
             | sum  |     |       |  28.5 |\n\
             #+TBLFM: $4=(* $2 $3)::AT>$4=(apply '+ ATI..ATII)",
        );
    }

    #[test]
    fn a_cell_is_calculated_after_those_it_reads() {
        // The first row's own formula after the column's, which reads it; and
        // a total above what it adds up.
        check_formulas(
            "| in | out | left |\n|-\n| 100 | | |\n| | 30 | |\n| 5 | | |\n\
             #+TBLFM: $3=(+ AT-1$3 $1 (- 0 $2))::AT2$3=(- $1 $2)",
            "|  in | out | left |\n\
             |-----+-----+------|\n\
             | 100 |     |  100 |\n\
             |     | 30  |   70 |\n\
             |   5 |     |   75 |\n\
             #+TBLFM: $3=(+ AT-1$3 $1 (- 0 $2))::AT2$3=(- $1 $2)",
        );
        check_formulas(
            "| |\n| 1 |\n| 2 |\n#+TBLFM: AT1$1=(apply '+ AT2..AT>)::AT3$1=(+ AT2$1 9)",
            "| 11 |\n|  1 |\n| 10 |\n#+TBLFM: AT1$1=(apply '+ AT2..AT>)::AT3$1=(+ AT2$1 9)",
        );
    }

    #[test]
    fn a_long_chain_of_cells_is_calculated() {
        let rows = "| |\n".repeat(100);
        let (text, said) = calculate(
            &format!("{rows}#+TBLFM: $1=(+ AT+1$1 1)::AT>$1=1"),
            "table-recalculate",
        );
        assert!(text.starts_with("| 100 |\n|  99 |"), "{said}: {text}");
    }

    #[test]
    fn a_sum_down_to_each_row_reads_the_cells_as_they_are_by_then() {
        // The first column changes too, after it has been read.
        check_formulas(
            "| a | b |\n|-\n| 1 | |\n| 2 | |\n| 3 | |\n\
             #+TBLFM: $1=(+ $1 1)::$2=(apply '+ ATI$1..$1)",
            "| a | b |\n|---+---|\n| 2 | 2 |\n| 3 | 5 |\n| 4 | 9 |\n\
             #+TBLFM: $1=(+ $1 1)::$2=(apply '+ ATI$1..$1)",
        );
        // Within the steps a command can take.
        let (text, said) = calculate(
            &format!(
                "{}#+TBLFM: $2=(apply '+ AT1$1..$1)",
                "| 1 | |\n".repeat(250)
            ),
            "table-recalculate",
        );
        assert!(text.contains("| 1 | 250 |\n#"), "{said}");
    }

    #[test]
    fn a_cell_that_needs_itself_says_so() {
        let (text, said) = calculate(
            "| 1 | 2 |\n#+TBLFM: $1=(+ $2 1)::$2=(+ $1 1)",
            "table-recalculate",
        );
        assert!(text.starts_with("| #ERROR | #ERROR |"), "{text}");
        assert!(said.contains("calculated from itself"), "{said}");
        // Reading what the cell itself held is no such thing, and a range
        // leaves it out.
        check_formulas(
            "| ab | 1 |\n| cd | 2 |\n#+TBLFM: $1=(upcase $1)::AT>$2=(apply '+ AT<..AT>)",
            "| AB | 1 |\n| CD | 1 |\n#+TBLFM: $1=(upcase $1)::AT>$2=(apply '+ AT<..AT>)",
        );
    }

    #[test]
    fn references_name_columns_groups_and_places() {
        // By the header, by the last row and column, by the group of rows
        // above, and by where the formula is.
        check_formulas(
            "| Unit price (€) | n | r |\n|-\n| 2 | 3 | |\n| 4 | 5 | |\n|-\n| | | |\n\
             #+TBLFM: $r=(list AT# $# (* $unit-price $n))::AT>$1=(apply 'max AT-II..AT-I)",
            "| Unit price (€) | n | r        |\n\
             |----------------+---+----------|\n\
             |              2 | 3 | (2 3 6)  |\n\
             |              4 | 5 | (3 3 20) |\n\
             |----------------+---+----------|\n\
             |              4 |   | (4 3 0)  |\n\
             #+TBLFM: $r=(list AT# $# (* $unit-price $n))::AT>$1=(apply 'max AT-II..AT-I)",
        );
    }

    #[test]
    fn an_empty_cell_is_nought_among_numbers_and_no_text_among_words() {
        check_formulas(
            "| a | 1 | |\n| | | |\n| b | 3 | |\n#+TBLFM: $3=(concat $1 (number-to-string (+ $2 1)))",
            "| a | 1 | a2 |\n|   |   | 1  |\n| b | 3 | b4 |\n#+TBLFM: $3=(concat $1 (number-to-string (+ $2 1)))",
        );
    }

    #[test]
    fn numbers_are_written_with_the_digits_they_have_or_those_asked_for() {
        check_formulas(
            "| 0.1 | | | |\n#+TBLFM: $2=(+ $1 0.2)::$3=(/ 2 3);%.2f::$4=(- 0 1.005);%.2f",
            "| 0.1 | 0.3 | 0.67 | -1.01 |\n#+TBLFM: $2=(+ $1 0.2)::$3=(/ 2 3);%.2f::$4=(- 0 1.005);%.2f",
        );
    }

    #[test]
    fn a_formula_typed_in_a_cell_goes_below_the_table() {
        check_formulas(
            "| a | b |\n|-\n| 1 | =(* 2 $1) |\n| 2 | |\n| 3 | :=(* 10 $1) |\nafter",
            "| a |  b |\n|---+----|\n| 1 |  2 |\n| 2 |  4 |\n| 3 | 30 |\n\
             #+TBLFM: $2=(* 2 $1)::AT4$2=(* 10 $1)\nafter",
        );
        // In place of the one the column has.
        check_formulas(
            "  | 1 | =(* 3 $1) |\n  #+TBLFM: $2=(* 2 $1)",
            "  | 1 | 3 |\n  #+TBLFM: $2=(* 3 $1)",
        );
    }

    #[test]
    fn only_recalculating_runs_a_formula() {
        for command in [
            "table-align",
            "table-next-field",
            "table-next-row",
            "table-return",
            "table-sort-rows \"text\"",
        ] {
            let (ctx, env) = editor_with("|a@| =(setq ran t) |\n#+TBLFM: $1=(setq ran t)");
            run(&format!("(setq ran nil) ({command})"), &env, &ctx);
            assert!(run("ran", &env, &ctx).is_nil(), "{command}");
        }
    }

    #[test]
    fn a_formula_that_cannot_be_read_leaves_the_table_as_it_is() {
        for (formula, why) in [
            ("$2=(+ $1", "end-of-file"),
            ("$7=1", "no cell"),
            ("$nope=1", "no column $nope"),
            ("$2=(+ $1 $nope)", "no column $nope"),
            ("AT2=1", "neither a column"),
            ("nothing", "no formula"),
        ] {
            let table = format!("| 1|2 |\n#+TBLFM: {formula}");
            let (text, said) = calculate(&table, "table-recalculate");
            assert_eq!(text, table.replace("AT", "@"));
            assert!(said.contains(why), "{formula}: {said}");
        }
    }

    #[test]
    fn a_formula_that_changes_the_buffer_is_refused() {
        let (text, said) = calculate(
            "| 1 |\n#+TBLFM: $1=(progn (goto-char (point-max)) (insert \"x\") 2)",
            "table-recalculate",
        );
        assert!(text.starts_with("| 1 |\n"), "{text}");
        assert!(said.contains("changed the buffer"), "{said}");
    }

    #[test]
    fn a_result_with_a_pipe_is_an_error_of_its_cell() {
        let (text, said) = calculate(
            "| 1 | 2 |\n#+TBLFM: $1=(char-to-string 124)::$2=7",
            "table-recalculate",
        );
        assert!(text.starts_with("| #ERROR | 7 |"), "{text}");
        assert!(said.contains("cannot hold a |"), "{said}");
    }

    #[test]
    fn setting_a_formula_runs_that_one_and_no_other() {
        let (text, _) = calculate(
            "| 1 | 2 | 3 |\n#+TBLFM: $2=(+ $1 100)",
            "progn (re-search-forward \"3\") (table-set-formula \"(* 5 $1)\")",
        );
        assert_eq!(text, "| 1 | 2 | 5 |\n#+TBLFM: $2=(+ $1 100)::$3=(* 5 $1)");
        // An empty one goes, and with the last its line.
        let (text, _) = calculate(
            "| 1 | 2 |\n#+TBLFM: $1=(+ $2 100)\nafter",
            "table-set-formula \"\"",
        );
        assert_eq!(text, "| 1 | 2 |\nafter");
    }

    #[test]
    fn the_formula_keys_work_in_the_table_and_on_its_formulas() {
        let (ctx, env) = editor_with("| 1 | 2@ |\ntext");
        run("(table-mode 1)", &env, &ctx);
        press(&ctx, &env, "C-c = ( + <space> $ 1 <space> 4 ) <ret>");
        assert_eq!(shown(&ctx), "| 1 | 5@ |\n#+TBLFM: $2=(+ $1 4)\ntext");
        // The one it has is there to change.
        press(&ctx, &env, "C-c = <backspace> <backspace> 7 ) <ret>");
        assert_eq!(shown(&ctx), "| 1 | 8@ |\n#+TBLFM: $2=(+ $1 7)\ntext");
        press(&ctx, &env, "<down> <end> C-b 0 C-c C-c");
        assert_eq!(shown(&ctx), "| 1 | 71 |\n#+TBLFM: $2=(+ $1 70@)\ntext");
        // Off it, the key is what it was.
        press(&ctx, &env, "<down>");
        assert!(!format!("{:?}", run("(minor-modes)", &env, &ctx)).contains("table-formula-mode"));
    }

    #[test]
    fn recalculating_is_undone_in_one_step() {
        let table = "| 1 | =(+ $1 1) |\n| 2 | |";
        let (ctx, env) = editor_with(&format!("{table}@"));
        run("(table-mode 1)", &env, &ctx);
        press(&ctx, &env, "C-c *");
        assert!(shown(&ctx).contains("#+TBLFM"), "{}", shown(&ctx));
        run("(undo)", &env, &ctx);
        assert_eq!(ctx.with_current_buffer(|b| b.text.to_string()), table);
    }

    #[test]
    fn a_grid_table_is_calculated_and_sorted_by_formula() {
        check_formulas(
            "+---+---+\n| a | b |\n+===+===+\n| 1 | |\n+---+---+\n| 2 | |\n+===+===+\n| | |\n+---+---+\n\
             #+TBLFM: $2=(* 2 $a)::AT>$2=(apply '+ ATI..ATII)",
            "+---+---+\n| a | b |\n+===+===+\n| 1 | 2 |\n+---+---+\n| 2 | 4 |\n+===+===+\n|   | 6 |\n+---+---+\n\
             #+TBLFM: $2=(* 2 $a)::AT>$2=(apply '+ ATI..ATII)",
        );
    }

    #[test]
    fn a_large_table_is_sorted_and_calculated_as_one_command_each() {
        let rows: String = (0..300)
            .map(|n| format!("| {} | a name of some length | |\n", (n * 7919) % 300))
            .collect();
        let (ctx, env) = editor_with(&format!("{rows}#+TBLFM: $3=(* $1 2)@"));
        run("(table-mode 1)", &env, &ctx);
        // As key presses, within the fuel a command has.
        press(&ctx, &env, "<up> C-c * C-c ^ n u m b e r <ret>");
        let text = ctx.with_current_buffer(|b| b.text.to_string());
        assert!(
            text.starts_with("| 0 ") || text.starts_with("|   0 |"),
            "{}: {}",
            ctx.get_echo_message(),
            text.lines().next().unwrap()
        );
        assert!(
            text.contains("| 299 | a name of some length | 598 |"),
            "{}",
            ctx.get_echo_message()
        );
    }
}
