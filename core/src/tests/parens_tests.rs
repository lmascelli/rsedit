//! `parens.lisp`: pairing, `parens-mode` over the two modes, and the
//! `post-self-insert-hook` pairing hangs off, which runs for a typed character
//! and not for a paste.
//!
//! Design: `doc/architettura-editor.typ, <mod-parens>`.
#[cfg(test)]
mod tests {
    use crate::buffer::{BufferTrait, gap_buffer::GapBuffer};
    use crate::editor::{EditorState, create_global_env};
    use crate::input::{KeyCode, KeyEvent, KeyModifiers};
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

    fn editor() -> (Ctx, Arc<Env<Ctx>>) {
        editor_with(&[])
    }

    /// The editor with SOURCES loaded before this module, as init.lisp loads
    /// the common keys and the language modes before it.
    fn editor_with(sources: &[&str]) -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        env.set_variable("frame-width".into(), LispExp::number(80.0));
        env.set_variable("frame-height".into(), LispExp::number(24.0));
        let base = [
            include_str!("../../lisp/base/commands.lisp"),
            include_str!("../../lisp/base/debug.lisp"),
        ];
        let module = include_str!("../../lisp/features/parens.lisp");
        for source in base.iter().chain(sources).chain([&module]) {
            eval_str(source, &env, &ctx).expect("loading the shipped lisp");
        }
        (ctx, env)
    }

    /// Delete has a name now, so the binding the module makes for it takes:
    /// before, it failed at every start.
    #[test]
    fn delete_is_bound_to_the_pairing_forward_delete() {
        let (ctx, env) = editor();
        assert_eq!(
            run(r#"(car (nth 1 (key-binding "<delete>")))"#, &env, &ctx),
            LispExp::symbol("electric-pair-delete-forward".into())
        );
        assert!(
            !ctx.get_logs()
                .iter()
                .any(|line| line.contains("Invalid key sequence")),
            "{:?}",
            ctx.get_logs()
        );
    }

    fn contents(ctx: &Ctx) -> String {
        ctx.with_current_buffer(|b| b.text.to_string())
    }

    fn point(ctx: &Ctx) -> usize {
        ctx.with_current_buffer(|b| b.text.cursor_pos_1d())
    }

    /// Type a character the way a keystroke does: insert it, then run the hook.
    fn type_char(c: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        // Escaped, because one of the characters worth typing here is the
        // quote that would otherwise end the Lisp string it is written in.
        let escaped = c.replace('\\', "\\\\").replace('"', "\\\"");
        run(&format!(r#"(self-insert "{escaped}")"#), env, ctx);
        run("(electric-pair-post-self-insert)", env, ctx);
    }

    #[test]
    fn only_a_character_that_can_pair_asks_for_the_syntax_state() {
        // The state is a scan from the last checkpoint: in a large buffer
        // just opened, from its start. A letter cannot pair, so it does not
        // pay for one; a bracket, a closer and a quote do.
        let (ctx, env) = editor();
        run(
            "(setq ppss-calls 0)
             (defun syntax-ppss (position)
               (setq ppss-calls (+ ppss-calls 1))
               (list 0 nil nil nil nil))",
            &env,
            &ctx,
        );
        for (typed, calls) in [("a", 0.0), (" ", 0.0), ("(", 1.0), (")", 2.0), ("\"", 3.0)] {
            type_char(typed, &env, &ctx);
            assert_eq!(
                run("ppss-calls", &env, &ctx),
                LispExp::number(calls),
                "after typing {typed:?}"
            );
        }
        // The pairing itself is unchanged: ( brought ), which ) stepped
        // over, and the quote brought its partner.
        assert_eq!(contents(&ctx), "a ()\"\"");
    }

    #[test]
    fn an_opening_bracket_brings_its_partner() {
        let (ctx, env) = editor();
        type_char("(", &env, &ctx);
        assert_eq!(contents(&ctx), "()");
        // Between them, not after them: the whole point is that you carry on
        // typing the contents.
        assert_eq!(point(&ctx), 1);
    }

    #[test]
    fn every_bracket_the_default_table_pairs_is_paired() {
        for (open, closed) in [("(", "()"), ("[", "[]"), ("{", "{}")] {
            let (ctx, env) = editor();
            type_char(open, &env, &ctx);
            assert_eq!(contents(&ctx), closed, "typing {open}");
        }
    }

    #[test]
    fn the_pairs_come_from_the_modes_own_table_not_from_a_list_here() {
        let (ctx, env) = editor();
        // A mode that pairs something no default table does. If pairing read a
        // list of its own this would not pair at all.
        run(
            r#"(make-mode 'shouty-mode)
               (set-syntax-pairs 'shouty-mode "<>")
               (electric-pair-enable 'shouty-mode)
               (buffer-create "shout" 'shouty-mode)
               (switch-to-buffer "shout")"#,
            &env,
            &ctx,
        );
        type_char("<", &env, &ctx);
        assert_eq!(contents(&ctx), "<>");
    }

    #[test]
    fn a_closing_bracket_steps_over_the_one_that_is_there() {
        let (ctx, env) = editor();
        type_char("(", &env, &ctx);
        type_char(")", &env, &ctx);
        // One pair, not `())`. Point past it, ready to keep going.
        assert_eq!(contents(&ctx), "()");
        assert_eq!(point(&ctx), 2);
    }

    #[test]
    fn skipping_can_be_turned_off_on_its_own() {
        let (ctx, env) = editor();
        run("(setq electric-pair-skip-self nil)", &env, &ctx);
        type_char("(", &env, &ctx);
        type_char(")", &env, &ctx);
        // The closer typed is the closer inserted, so the auto-inserted one is
        // still waiting outside it.
        assert_eq!(contents(&ctx), "())");
    }

    #[test]
    fn a_closing_bracket_with_nothing_to_skip_is_just_typed() {
        let (ctx, env) = editor();
        type_char(")", &env, &ctx);
        assert_eq!(contents(&ctx), ")");
        assert_eq!(point(&ctx), 1);
    }

    #[test]
    fn nothing_is_paired_in_front_of_a_word() {
        let (ctx, env) = editor();
        run(r#"(insert "foo") (goto-char 0)"#, &env, &ctx);
        type_char("(", &env, &ctx);
        // `(foo`, not `()foo`: typing a bracket before a word means wrapping
        // it, and a closer in between is never what was meant.
        assert_eq!(contents(&ctx), "(foo");
    }

    #[test]
    fn nothing_is_paired_inside_a_string() {
        let (ctx, env) = editor();
        run(r#"(insert "\"abc\"") (goto-char 2)"#, &env, &ctx);
        type_char("(", &env, &ctx);
        assert_eq!(contents(&ctx), "\"a(bc\"");
    }

    #[test]
    fn a_quote_pairs_and_the_state_read_is_the_one_before_it() {
        let (ctx, env) = editor();
        type_char("\"", &env, &ctx);
        // The state is read before the quote, which opened the string at point.
        assert_eq!(contents(&ctx), "\"\"");
        assert_eq!(point(&ctx), 1);
    }

    #[test]
    fn a_quote_closes_the_one_it_is_sitting_on() {
        let (ctx, env) = editor();
        type_char("\"", &env, &ctx);
        type_char("\"", &env, &ctx);
        assert_eq!(contents(&ctx), "\"\"");
        assert_eq!(point(&ctx), 2);
    }

    #[test]
    fn a_mode_can_refuse_quote_pairing_without_refusing_brackets() {
        let (ctx, env) = editor();
        run(
            r#"(make-mode 'lifetimes-mode)
               (put 'lifetimes-mode 'electric-pair-inhibit-quotes t)
               (electric-pair-enable 'lifetimes-mode)
               (buffer-create "lt" 'lifetimes-mode)
               (switch-to-buffer "lt")"#,
            &env,
            &ctx,
        );
        type_char("\"", &env, &ctx);
        assert_eq!(contents(&ctx), "\"", "a quote is left alone");
        run(r#"(clear-buffer)"#, &env, &ctx);
        type_char("(", &env, &ctx);
        assert_eq!(contents(&ctx), "()", "brackets still pair");
    }

    #[test]
    fn backspace_takes_the_partner_of_an_empty_pair() {
        let (ctx, env) = editor();
        type_char("(", &env, &ctx);
        run("(electric-pair-delete-backward)", &env, &ctx);
        assert_eq!(contents(&ctx), "");
    }

    #[test]
    fn backspace_leaves_a_pair_with_something_in_it_alone() {
        let (ctx, env) = editor();
        run(r#"(insert "(ab)") (goto-char 1)"#, &env, &ctx);
        run("(electric-pair-delete-backward)", &env, &ctx);
        // The `(` goes, the `)` stays: deleting a bracket from around text is
        // something people do deliberately.
        assert_eq!(contents(&ctx), "ab)");
    }

    #[test]
    fn forward_delete_before_an_empty_pair_takes_only_the_opener() {
        // As in Emacs: the pair goes whole only from the middle of it.
        let (ctx, env) = editor();
        run(r#"(insert "()") (goto-char 0)"#, &env, &ctx);
        run("(electric-pair-delete-forward)", &env, &ctx);
        assert_eq!(contents(&ctx), ")");
    }

    #[test]
    fn forward_delete_from_inside_the_pair_takes_both() {
        let (ctx, env) = editor();
        run(r#"(insert "()") (goto-char 1)"#, &env, &ctx);
        run("(electric-pair-delete-forward)", &env, &ctx);
        assert_eq!(contents(&ctx), "");
    }

    #[test]
    fn backspace_after_an_empty_pair_takes_only_the_closer() {
        let (ctx, env) = editor();
        run(r#"(insert "()") (goto-char 2)"#, &env, &ctx);
        run("(electric-pair-delete-backward)", &env, &ctx);
        assert_eq!(contents(&ctx), "(");
    }

    #[test]
    fn a_pair_with_only_blanks_in_it_counts_as_empty() {
        for at in [1, 2, 4] {
            let (ctx, env) = editor();
            run(
                &format!(r#"(insert "a(   )b") (goto-char {})"#, at + 1),
                &env,
                &ctx,
            );
            run("(electric-pair-delete-backward)", &env, &ctx);
            assert_eq!(contents(&ctx), "ab", "backspace at {at}");
        }
    }

    #[test]
    fn the_blanks_inside_go_with_the_pair() {
        let (ctx, env) = editor();
        run(r#"(insert "(  )") (goto-char 2)"#, &env, &ctx);
        run("(electric-pair-delete-forward)", &env, &ctx);
        // Not `(  ` or ` )` -- the whole span, so nothing is left to tidy up.
        assert_eq!(contents(&ctx), "");
    }

    #[test]
    fn a_newline_inside_does_not_make_a_pair_empty() {
        // `{` and `}` on separate lines is a block about to get a body, and
        // collapsing it on one backspace would be startling.
        let (ctx, env) = editor();
        run("(insert \"{\n}\") (goto-char 2)", &env, &ctx);
        run("(electric-pair-delete-backward)", &env, &ctx);
        assert_eq!(contents(&ctx), "{}");
    }

    #[test]
    fn a_pair_with_something_in_it_survives_both_directions() {
        let (ctx, env) = editor();
        run(r#"(insert "(ab)") (goto-char 1)"#, &env, &ctx);
        run("(electric-pair-delete-forward)", &env, &ctx);
        assert_eq!(contents(&ctx), "(b)", "forward delete is ordinary");
    }

    #[test]
    fn forward_delete_at_the_end_of_the_buffer_does_nothing() {
        let (ctx, env) = editor();
        run(r#"(insert "ab") (goto-char 2)"#, &env, &ctx);
        run("(electric-pair-delete-forward)", &env, &ctx);
        assert_eq!(contents(&ctx), "ab");
    }

    // ---------------- Counts and the region, from the keys ----------------

    const COMMON_KEYS: &str = include_str!("../../lisp/base/common-keymaps.lisp");

    fn press(code: KeyCode, modifiers: KeyModifiers, env: &Arc<Env<Ctx>>, ctx: &Ctx) {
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

    /// C-u, then COUNT typed digit by digit, or `-` for minus one.
    fn count(count: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        press(KeyCode::Char('u'), ctrl(), env, ctx);
        for c in count.chars() {
            press(KeyCode::Char(c), plain(), env, ctx);
        }
    }

    /// C-<space> M-f: the word after point as the region.
    fn select_a_word(env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        press(KeyCode::Char(' '), ctrl(), env, ctx);
        let meta = KeyModifiers {
            alt: true,
            ..Default::default()
        };
        press(KeyCode::Char('f'), meta, env, ctx);
    }

    #[test]
    fn a_count_reaches_backspace_c_d_and_delete_with_the_mode_on_and_off() {
        for on in [true, false] {
            let (ctx, env) = editor_with(&[COMMON_KEYS]);
            if !on {
                run("(minor-mode-off 'electric-pair-mode)", &env, &ctx);
            }
            run(r#"(insert "0123456789abcdef") (goto-char 8)"#, &env, &ctx);
            count("3", &env, &ctx);
            press(KeyCode::Backspace, plain(), &env, &ctx);
            assert_eq!(contents(&ctx), "0123489abcdef", "C-u 3 DEL, on: {on}");
            count("5", &env, &ctx);
            press(KeyCode::Char('d'), ctrl(), &env, &ctx);
            assert_eq!(contents(&ctx), "01234def", "C-u 5 C-d, on: {on}");
            count("2", &env, &ctx);
            press(KeyCode::Delete, plain(), &env, &ctx);
            assert_eq!(contents(&ctx), "01234f", "C-u 2 <delete>, on: {on}");
            count("-", &env, &ctx);
            press(KeyCode::Backspace, plain(), &env, &ctx);
            assert_eq!(contents(&ctx), "01234", "C-u - DEL goes forward, on: {on}");
        }
    }

    #[test]
    fn a_count_deletes_characters_never_a_pair() {
        let (ctx, env) = editor_with(&[COMMON_KEYS]);
        run(r#"(insert "x()") (goto-char 2)"#, &env, &ctx);
        count("2", &env, &ctx);
        press(KeyCode::Backspace, plain(), &env, &ctx);
        assert_eq!(contents(&ctx), ")");
    }

    #[test]
    fn backspace_and_delete_take_the_active_region_with_the_mode_on_and_off() {
        for on in [true, false] {
            for key in [KeyCode::Backspace, KeyCode::Delete] {
                let (ctx, env) = editor_with(&[COMMON_KEYS]);
                if !on {
                    run("(minor-mode-off 'electric-pair-mode)", &env, &ctx);
                }
                run(r#"(insert "alpha beta") (goto-char 0)"#, &env, &ctx);
                select_a_word(&env, &ctx);
                press(key.clone(), plain(), &env, &ctx);
                assert_eq!(contents(&ctx), " beta", "{key:?}, on: {on}");
                assert_eq!(point(&ctx), 0, "{key:?}, on: {on}");
                assert!(
                    run("(use-region-p)", &env, &ctx).is_nil(),
                    "and the region ends"
                );
            }
        }
    }

    #[test]
    fn c_d_deletes_one_character_whatever_is_selected() {
        let (ctx, env) = editor_with(&[COMMON_KEYS]);
        run(r#"(insert "alpha beta") (goto-char 0)"#, &env, &ctx);
        select_a_word(&env, &ctx);
        press(KeyCode::Char('d'), ctrl(), &env, &ctx);
        assert_eq!(contents(&ctx), "alphabeta");
    }

    #[test]
    fn an_empty_region_leaves_backspace_deleting_a_character() {
        let (ctx, env) = editor_with(&[COMMON_KEYS]);
        run(r#"(insert "ab")"#, &env, &ctx);
        press(KeyCode::Char(' '), ctrl(), &env, &ctx);
        press(KeyCode::Backspace, plain(), &env, &ctx);
        assert_eq!(contents(&ctx), "a");
    }

    // ----------------------------------------------------------------
    // Not unbalancing what is already balanced
    // ----------------------------------------------------------------

    /// A buffer in a mode that pairs braces, with point at OFFSET.
    fn braces_buffer(text: &str, at: usize, env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        run(
            r#"(make-mode 'braces-mode)
               (set-syntax-pairs 'braces-mode "(){}[]")
               (electric-pair-enable 'braces-mode)
               (buffer-create "code" 'braces-mode)
               (switch-to-buffer "code")"#,
            env,
            ctx,
        );
        let escaped = text.replace('\\', "\\\\").replace('"', "\\\"");
        run(
            &format!(r#"(insert "{escaped}") (goto-char {at})"#),
            env,
            ctx,
        );
    }

    #[test]
    fn retyping_a_deleted_opener_does_not_add_a_second_closer() {
        // A `{` deleted and typed back: the `}` below is still there.
        let (ctx, env) = editor();
        braces_buffer("fn a() \n  body\n}", 7, &env, &ctx);
        type_char("{", &env, &ctx);
        assert_eq!(contents(&ctx), "fn a() {\n  body\n}");
    }

    #[test]
    fn an_opener_with_no_closer_ahead_still_pairs() {
        // The other half: the check must not stop pairing working at all.
        let (ctx, env) = editor();
        braces_buffer("fn a() \n  body\n", 7, &env, &ctx);
        type_char("{", &env, &ctx);
        assert_eq!(contents(&ctx), "fn a() {}\n  body\n");
    }

    #[test]
    fn text_after_point_without_a_closer_does_not_count_as_closed() {
        // `up-list` reports an unterminated list as ending at the end of the
        // buffer, so "it moved" is not enough -- what settles it is the
        // character it landed after.
        let (ctx, env) = editor();
        braces_buffer("fn a() \n  body", 7, &env, &ctx);
        type_char("{", &env, &ctx);
        assert_eq!(contents(&ctx), "fn a() {}\n  body");
    }

    #[test]
    fn a_closer_typed_where_the_block_is_already_closed_goes_to_the_end_of_it() {
        // Typing `}` a line above an existing one means "finish this block",
        // and the block is finished.
        let (ctx, env) = editor();
        braces_buffer("{\n  body\n}", 8, &env, &ctx);
        type_char("}", &env, &ctx);
        assert_eq!(contents(&ctx), "{\n  body\n}", "no second closer");
        assert_eq!(point(&ctx), 10, "and point is past the one that was there");
    }

    #[test]
    fn a_closer_with_nothing_closing_the_block_is_typed_normally() {
        let (ctx, env) = editor();
        braces_buffer("{\n  body\n", 9, &env, &ctx);
        type_char("}", &env, &ctx);
        assert_eq!(contents(&ctx), "{\n  body\n}");
    }

    #[test]
    fn a_closer_typed_on_a_blank_line_takes_the_line_with_it() {
        for (text, at) in [
            ("{\n  body\n  \n}", 11),
            ("{\n  body\n\n}", 9),
            ("{\n  body\n \t \n}", 10),
        ] {
            let (ctx, env) = editor();
            braces_buffer(text, at, &env, &ctx);
            type_char("}", &env, &ctx);
            assert_eq!(contents(&ctx), "{\n  body\n}", "{text:?} at {at}");
            assert_eq!(point(&ctx), 10, "after the closer, {text:?} at {at}");
        }
    }

    #[test]
    fn in_rust_a_brace_on_the_line_return_opened_ends_the_block_there() {
        let (ctx, env) = editor_with(&[
            include_str!("../../lisp/base/indent.lisp"),
            include_str!("../../lisp/languages/rust-mode.lisp"),
        ]);
        run(
            "(buffer-create \"a.rs\" 'rust-mode) (switch-to-buffer \"a.rs\")
             (insert \"fn main() {\n    body\n}\") (goto-char 20)",
            &env,
            &ctx,
        );
        press_return(&env, &ctx);
        assert_eq!(contents(&ctx), "fn main() {\n    body\n    \n}", "indented");
        press(KeyCode::Char('}'), plain(), &env, &ctx);
        assert_eq!(contents(&ctx), "fn main() {\n    body\n}");
        assert_eq!(point(&ctx), 22, "after the brace that was there");
    }

    #[test]
    fn the_repaired_brace_can_then_be_deleted_on_its_own() {
        // The second half of the complaint: once a stray `{}` existed, the
        // delete rules saw an empty pair and took both out. With no stray pair
        // made, backspace over the `{` removes just it.
        let (ctx, env) = editor();
        braces_buffer("fn a() \n  body\n}", 7, &env, &ctx);
        type_char("{", &env, &ctx);
        run("(electric-pair-delete-backward)", &env, &ctx);
        assert_eq!(contents(&ctx), "fn a() \n  body\n}");
    }

    #[test]
    fn nested_blocks_still_pair_inside_an_outer_one() {
        // The check asks about the list point is *in*, so an inner brace with
        // no closer of its own still pairs even though the outer one is
        // closed.
        let (ctx, env) = editor();
        braces_buffer("{\n  \n}", 4, &env, &ctx);
        type_char("{", &env, &ctx);
        assert_eq!(contents(&ctx), "{\n  {}\n}");
    }

    #[test]
    fn turning_the_mode_off_stops_all_of_it() {
        let (ctx, env) = editor();
        run("(minor-mode-off 'electric-pair-mode)", &env, &ctx);
        type_char("(", &env, &ctx);
        assert_eq!(contents(&ctx), "(");
        run(r#"(clear-buffer) (insert "()") (goto-char 1)"#, &env, &ctx);
        run("(electric-pair-delete-backward)", &env, &ctx);
        assert_eq!(contents(&ctx), ")", "backspace is ordinary again");
        run(r#"(clear-buffer) (insert "()") (goto-char 0)"#, &env, &ctx);
        run("(electric-pair-delete-forward)", &env, &ctx);
        assert_eq!(contents(&ctx), ")", "and so is forward delete");
    }

    // ---------------- Return inside an empty pair ----------------

    /// Return as its key runs it: `newline`, and the hooks after it.
    fn press_return(env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        ctx.handle_key_event(
            KeyEvent {
                code: KeyCode::Enter,
                modifiers: KeyModifiers::default(),
            },
            env,
        );
    }

    #[test]
    fn return_between_an_empty_pair_opens_a_line_for_point() {
        let (ctx, env) = editor();
        braces_buffer("{}", 1, &env, &ctx);
        press_return(&env, &ctx);
        assert_eq!(contents(&ctx), "{\n\n}");
        assert_eq!(point(&ctx), 2, "on the line between");
    }

    #[test]
    fn every_kind_of_pair_opens_and_blanks_inside_do_not_matter() {
        for (text, at, expected) in [
            ("()", 1, "(\n\n)"),
            ("[  ]", 2, "[ \n\n ]"),
            ("{ }", 1, "{\n\n }"),
        ] {
            let (ctx, env) = editor();
            braces_buffer(text, at, &env, &ctx);
            press_return(&env, &ctx);
            assert_eq!(contents(&ctx), expected, "{text:?} at {at}");
        }
    }

    #[test]
    fn return_elsewhere_is_a_plain_newline() {
        for (text, at, expected) in [("{x}", 2, "{x\n}"), ("{}", 2, "{}\n"), ("{}", 0, "\n{}")] {
            let (ctx, env) = editor();
            braces_buffer(text, at, &env, &ctx);
            press_return(&env, &ctx);
            assert_eq!(contents(&ctx), expected, "{text:?} at {at}");
        }
    }

    #[test]
    fn a_pair_inside_a_string_is_not_opened() {
        let (ctx, env) = editor();
        run(
            r#"(set-syntax-entry 'braces-mode "\"" 'string)"#,
            &env,
            &ctx,
        );
        braces_buffer("\"{}\"", 2, &env, &ctx);
        press_return(&env, &ctx);
        assert_eq!(contents(&ctx), "\"{\n}\"");
    }

    #[test]
    fn the_opening_can_be_turned_off_on_its_own() {
        let (ctx, env) = editor();
        run(
            "(setq electric-pair-open-newline-between-pairs nil)",
            &env,
            &ctx,
        );
        braces_buffer("{}", 1, &env, &ctx);
        press_return(&env, &ctx);
        assert_eq!(contents(&ctx), "{\n}");
    }

    #[test]
    fn this_command_names_the_command_its_hooks_run_after() {
        let (ctx, env) = editor();
        assert!(
            run("this-command", &env, &ctx).is_nil(),
            "nil before the first"
        );
        run(
            r#"(setq seen nil)
               (defun remember-command () (setq seen this-command))
               (add-hook nil "post-command-hook" 'remember-command)"#,
            &env,
            &ctx,
        );
        press_return(&env, &ctx);
        assert_eq!(run("seen", &env, &ctx), LispExp::symbol("newline".into()));
    }

    // ----------------------------------------------------------------
    // Around the region
    // ----------------------------------------------------------------

    /// Fills the buffer with TEXT, makes the region from MARK to AT, and
    /// presses KEY, a character.
    fn press_over(text: &str, mark: usize, at: usize, key: char, env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        ctx.with_current_buffer_mut(|b| b.text = GapBuffer::from(text));
        run(
            &format!("(goto-char {mark}) (set-mark) (goto-char {at})"),
            env,
            ctx,
        );
        ctx.handle_key_event(KeyEvent::new(KeyCode::Char(key)), env);
    }

    #[test]
    fn a_delimiter_typed_over_the_region_encloses_it() {
        // Point ends after the half typed, whichever end of the region it was
        // at; after a quote, at the end it was.
        for (mark, at, key, expected, after) in [
            (2, 5, '(', "a (foo) b", 3),
            (5, 2, '(', "a (foo) b", 3),
            (2, 5, ')', "a (foo) b", 7),
            (5, 2, ')', "a (foo) b", 7),
            (2, 5, '{', "a {foo} b", 3),
            (2, 5, '"', "a \"foo\" b", 7),
            (5, 2, '"', "a \"foo\" b", 3),
        ] {
            let (ctx, env) = editor();
            press_over("a foo b", mark, at, key, &env, &ctx);
            assert_eq!(contents(&ctx), expected, "{key} from {mark} to {at}");
            assert_eq!(point(&ctx), after, "{key} from {mark} to {at}");
            assert!(run("(use-region-p)", &env, &ctx).is_nil());
        }
    }

    #[test]
    fn enclosing_the_region_is_one_undo_step() {
        let (ctx, env) = editor();
        press_over("a foo b", 2, 5, '(', &env, &ctx);
        run("(undo)", &env, &ctx);
        assert_eq!(contents(&ctx), "a foo b");
    }

    #[test]
    fn a_count_encloses_the_region_that_many_times() {
        for (count, expected) in [(2, "a ((foo)) b"), (0, "a foo b")] {
            let (ctx, env) = editor();
            ctx.with_current_buffer_mut(|b| b.text = GapBuffer::from("a foo b"));
            run("(goto-char 2) (set-mark) (goto-char 5)", &env, &ctx);
            ctx.handle_key_event(
                KeyEvent {
                    code: KeyCode::Char(char::from_digit(count, 10).unwrap()),
                    modifiers: KeyModifiers {
                        alt: true,
                        ..Default::default()
                    },
                },
                &env,
            );
            ctx.handle_key_event(KeyEvent::new(KeyCode::Char('(')), &env);
            assert_eq!(contents(&ctx), expected, "M-{count}");
        }
    }

    #[test]
    fn the_region_is_enclosed_in_strings_and_where_quotes_are_not_paired() {
        let (ctx, env) = editor();
        press_over("\"a foo\"", 3, 6, '(', &env, &ctx);
        assert_eq!(contents(&ctx), "\"a (foo)\"");

        let (ctx, env) = editor();
        run(
            "(put 'fundamental-mode 'electric-pair-inhibit-quotes t)",
            &env,
            &ctx,
        );
        press_over("a foo b", 2, 5, '"', &env, &ctx);
        assert_eq!(contents(&ctx), "a \"foo\" b");
    }

    #[test]
    fn what_does_not_enclose_the_region_is_typed_as_ever() {
        // A letter; an empty region, which is no region; the mode off; and
        // overwriting on.
        let (ctx, env) = editor();
        press_over("a foo b", 2, 5, 'x', &env, &ctx);
        assert_eq!(contents(&ctx), "a foox b");

        let (ctx, env) = editor();
        press_over("a ", 2, 2, '(', &env, &ctx);
        assert_eq!(contents(&ctx), "a ()");

        let (ctx, env) = editor();
        run("(minor-mode-off 'electric-pair-mode)", &env, &ctx);
        press_over("a foo b", 2, 5, '(', &env, &ctx);
        assert_eq!(contents(&ctx), "a foo( b");

        let (ctx, env) = editor();
        run(
            "(make-minor-mode 'overwrite-mode nil) (minor-mode-on 'overwrite-mode)",
            &env,
            &ctx,
        );
        press_over("a foo b", 2, 5, 'x', &env, &ctx);
        assert_eq!(contents(&ctx), "a fooxb");
        press_over("a foo b", 5, 2, '(', &env, &ctx);
        assert_eq!(contents(&ctx), "a (oo b");
    }

    #[test]
    fn a_region_ended_before_the_delimiter_is_not_enclosed() {
        let (ctx, env) = editor();
        press_over("a foo b", 2, 5, 'x', &env, &ctx);
        run("(goto-char (point-max)) (insert \" \")", &env, &ctx);
        ctx.handle_key_event(KeyEvent::new(KeyCode::Char('(')), &env);
        assert_eq!(contents(&ctx), "a foox b ()");
    }

    /// A buffer in a mode of prose, where a quote is punctuation, with pairing
    /// on.
    fn prose(env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        run(
            r#"(make-mode 'prose-mode)
               (set-syntax-entry 'prose-mode "\"" 'punctuation)
               (electric-pair-enable 'prose-mode)
               (buffer-create "prose" 'prose-mode)
               (switch-to-buffer "prose")"#,
            env,
            ctx,
        );
    }

    #[test]
    fn a_quote_encloses_the_region_where_it_delimits_no_string() {
        for (mark, at, after) in [(2, 5, 7), (5, 2, 3)] {
            let (ctx, env) = editor();
            prose(&env, &ctx);
            press_over("a foo b", mark, at, '"', &env, &ctx);
            assert_eq!(contents(&ctx), "a \"foo\" b", "from {mark} to {at}");
            assert_eq!(point(&ctx), after, "from {mark} to {at}");
        }
        // With no region it is typed as ever there.
        let (ctx, env) = editor();
        prose(&env, &ctx);
        press_over("a ", 2, 2, '"', &env, &ctx);
        assert_eq!(contents(&ctx), "a \"");
    }

    #[test]
    fn electric_pair_region_quotes_says_which_quotes_enclose() {
        let (ctx, env) = editor();
        prose(&env, &ctx);
        run(r#"(setq electric-pair-region-quotes '("`"))"#, &env, &ctx);
        press_over("a foo b", 2, 5, '`', &env, &ctx);
        assert_eq!(contents(&ctx), "a `foo` b");
        press_over("a foo b", 2, 5, '"', &env, &ctx);
        assert_eq!(contents(&ctx), "a foo\" b");
    }

    /// Whether pairing and the drawing of pairs are on in the current buffer.
    fn both(env: &Arc<Env<Ctx>>, ctx: &Ctx) -> (bool, bool) {
        (
            run("(minor-mode-p 'electric-pair-mode)", env, ctx).is_truthy(),
            run("(minor-mode-p 'show-paren-mode)", env, ctx).is_truthy(),
        )
    }

    #[test]
    fn parens_mode_turns_the_two_modes_on_and_off_together() {
        let (ctx, env) = editor();
        assert_eq!(both(&env, &ctx), (true, true));
        run("(parens-mode)", &env, &ctx);
        assert_eq!(both(&env, &ctx), (false, false));
        run("(parens-mode)", &env, &ctx);
        assert_eq!(both(&env, &ctx), (true, true));
        // One of the two on: both, not the other way round for each.
        run("(show-paren-mode -1) (parens-mode)", &env, &ctx);
        assert_eq!(both(&env, &ctx), (true, true));
        run("(parens-mode 1)", &env, &ctx);
        assert_eq!(both(&env, &ctx), (true, true));
        run("(parens-mode -1)", &env, &ctx);
        assert_eq!(both(&env, &ctx), (false, false));
    }

    #[test]
    fn global_parens_mode_reaches_every_buffer_and_those_to_come() {
        let (ctx, env) = editor();
        run(
            r#"(make-mode 'other-mode)
               (buffer-create "open" 'other-mode)
               (global-parens-mode 1)
               (buffer-create "new" 'other-mode)"#,
            &env,
            &ctx,
        );
        for name in ["open", "new"] {
            run(&format!("(switch-to-buffer {name:?})"), &env, &ctx);
            assert_eq!(both(&env, &ctx), (true, true), "{name}");
        }
        run("(global-parens-mode)", &env, &ctx);
        for name in ["open", "new"] {
            run(&format!("(switch-to-buffer {name:?})"), &env, &ctx);
            assert_eq!(both(&env, &ctx), (false, false), "{name}");
        }
    }

    #[test]
    fn parens_enable_turns_both_on_in_the_buffers_of_a_mode() {
        let (ctx, env) = editor();
        run(
            r#"(global-show-paren-mode -1)
               (make-mode 'other-mode)
               (buffer-create "open" 'other-mode)
               (parens-enable 'other-mode)
               (buffer-create "new" 'other-mode)"#,
            &env,
            &ctx,
        );
        for name in ["open", "new"] {
            run(&format!("(switch-to-buffer {name:?})"), &env, &ctx);
            assert_eq!(both(&env, &ctx), (true, true), "{name}");
        }
    }

    #[test]
    fn the_two_modules_parens_was_made_of_can_still_be_required() {
        let (ctx, env) = editor();
        run("(require 'electric-pair) (require 'show-paren)", &env, &ctx);
    }
}
