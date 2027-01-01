//! Vim, through pressed keys and the shipped module.
//!
//! Design: `doc/architettura-editor.typ, <mod-vim>`.
#[cfg(test)]
mod tests {
    use crate::buffer::{BufferTrait, gap_buffer::GapBuffer};
    use crate::editor::{EditorState, create_global_env};
    use crate::input::{KeyCode, KeyEvent};
    use risp::{Env, LispExp, Parser, eval};
    use std::sync::Arc;
    type Ctx = EditorState<GapBuffer>;

    fn run(source: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> LispExp<Ctx> {
        let form = Parser::new(&format!("(progn {source})"))
            .next()
            .expect("parse");
        eval(&form, env.clone(), ctx).unwrap_or_else(|e| panic!("{source}: {e:?}"))
    }
    fn editor(text: &str) -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("editor");
        env.set_variable("frame-width".into(), LispExp::number(80.0));
        env.set_variable("frame-height".into(), LispExp::number(24.0));
        for (name, source) in [
            ("commands", include_str!("../../lisp/base/commands.lisp")),
            ("debug", include_str!("../../lisp/base/debug.lisp")),
            (
                "common-keymaps",
                include_str!("../../lisp/base/common-keymaps.lisp"),
            ),
            (
                "display-line-numbers",
                include_str!("../../lisp/features/display-line-numbers.lisp"),
            ),
            ("vim", include_str!("../../lisp/features/vim.lisp")),
        ] {
            let form = Parser::new(&format!("(progn {source})"))
                .next()
                .unwrap_or_else(|e| panic!("{name} parse: {e:?}"));
            eval(&form, env.clone(), &ctx).unwrap_or_else(|e| panic!("{name} load: {e:?}"));
        }
        ctx.with_current_buffer_mut(|b| {
            b.text = GapBuffer::from(text);
            b.text.cursor_move(0, 0);
        });
        run("(vim-mode t)", &env, &ctx);
        (ctx, env)
    }
    fn keys(ctx: &Ctx, env: &Arc<Env<Ctx>>, sequence: &str) {
        for c in sequence.chars() {
            ctx.handle_key_event(KeyEvent::new(KeyCode::Char(c)), env);
            assert!(
                !ctx.get_logs().iter().any(|line| line.contains("Vim: ")),
                "Vim error: {:?}",
                ctx.get_logs()
            );
        }
    }
    fn esc(ctx: &Ctx, env: &Arc<Env<Ctx>>) {
        ctx.handle_key_event(KeyEvent::new(KeyCode::Esc), env);
    }
    fn text(ctx: &Ctx) -> String {
        ctx.with_current_buffer(|b| b.text.to_string())
    }
    fn point(ctx: &Ctx) -> usize {
        ctx.with_current_buffer(|b| b.text.cursor_pos_1d())
    }

    #[test]
    fn vim_module_loads_and_normal_does_not_insert() {
        let (ctx, env) = editor("abc");
        keys(&ctx, &env, "l");
        assert_eq!(point(&ctx), 1);
        keys(&ctx, &env, "Q");
        assert_eq!(text(&ctx), "abc");
    }
    #[test]
    fn delete_word_and_multiply_counts() {
        let (ctx, env) = editor("one two three four five six seven");
        keys(&ctx, &env, "2d3w");
        assert_eq!(text(&ctx), "seven");
        keys(&ctx, &env, "u");
        assert_eq!(text(&ctx), "one two three four five six seven");
    }
    #[test]
    fn insert_session_is_one_undo_group() {
        let (ctx, env) = editor("abc");
        keys(&ctx, &env, "i012345678901234567890123456789");
        esc(&ctx, &env);
        keys(&ctx, &env, "u");
        assert_eq!(text(&ctx), "abc");
    }
    #[test]
    fn change_word_and_dot() {
        let (ctx, env) = editor("one two three");
        keys(&ctx, &env, "cwX");
        esc(&ctx, &env);
        assert_eq!(text(&ctx), "X two three");
        keys(&ctx, &env, "w.");
        assert_eq!(text(&ctx), "X X three");
    }
    #[test]
    fn linewise_register_paste() {
        let (ctx, env) = editor("one\ntwo\nthree");
        keys(&ctx, &env, "yyjp");
        assert_eq!(text(&ctx), "one\ntwo\none\nthree");
    }
    #[test]
    fn visual_selection_is_inclusive() {
        let (ctx, env) = editor("abcde");
        keys(&ctx, &env, "vld");
        assert_eq!(text(&ctx), "cde");
    }
    #[test]
    fn text_object_deletes_inner_pair() {
        let (ctx, env) = editor("(one (two) three)");
        run("(goto-char 7)", &env, &ctx);
        keys(&ctx, &env, "di(");
        assert_eq!(text(&ctx), "(one () three)");
    }
    fn ctrl(ctx: &Ctx, env: &Arc<Env<Ctx>>, c: char) {
        let mut event = KeyEvent::new(KeyCode::Char(c));
        event.modifiers.ctrl = true;
        ctx.handle_key_event(event, env);
    }
    #[test]
    fn repeated_dot_keeps_the_original_change() {
        let (ctx, env) = editor("one two three four");
        keys(&ctx, &env, "cwX");
        esc(&ctx, &env);
        keys(&ctx, &env, "w.w.");
        assert_eq!(text(&ctx), "X X X four");
    }
    #[test]
    fn dot_recomputes_text_objects() {
        let (ctx, env) = editor("(a) (longword)");
        keys(&ctx, &env, "di(");
        keys(&ctx, &env, "w.");
        assert_eq!(text(&ctx), "() ()");
    }
    #[test]
    fn dot_recomputes_end_of_line() {
        let (ctx, env) = editor("abc\nlongword");
        keys(&ctx, &env, "lDj0l.");
        assert_eq!(text(&ctx), "a\nl");
    }
    #[test]
    fn dot_repeats_backward_deletion() {
        let (ctx, env) = editor("abcdef");
        keys(&ctx, &env, "lllX.");
        assert_eq!(text(&ctx), "adef");
    }
    #[test]
    fn counted_insert_and_dot_override() {
        let (ctx, env) = editor("abc");
        keys(&ctx, &env, "3iX");
        esc(&ctx, &env);
        assert_eq!(text(&ctx), "XXXabc");
        keys(&ctx, &env, "$2.");
        assert_eq!(text(&ctx), "XXXabXXc");
    }
    #[test]
    fn change_last_character_of_word() {
        let (ctx, env) = editor("a b");
        keys(&ctx, &env, "cwX");
        esc(&ctx, &env);
        assert_eq!(text(&ctx), "X b");
    }
    #[test]
    fn cancelling_operator_and_count_preserves_text() {
        let (ctx, env) = editor("abc def");
        keys(&ctx, &env, "12d");
        esc(&ctx, &env);
        keys(&ctx, &env, "l");
        assert_eq!(text(&ctx), "abc def");
        assert_eq!(point(&ctx), 1);
    }
    #[test]
    fn invalid_motion_does_not_leak_pending_operator() {
        let (ctx, env) = editor("abc def");
        keys(&ctx, &env, "dqix");
        esc(&ctx, &env);
        assert_eq!(text(&ctx), "xabc def");
    }
    #[test]
    fn vertical_motion_preserves_goal_column() {
        let (ctx, env) = editor("abcdef\nx\nabcdef");
        keys(&ctx, &env, "4ljj");
        assert_eq!(point(&ctx), 13);
    }
    #[test]
    fn word_motions_distinguish_punctuation_and_big_words() {
        let (ctx, env) = editor("foo.bar baz");
        keys(&ctx, &env, "w");
        assert_eq!(point(&ctx), 3);
        keys(&ctx, &env, "w");
        assert_eq!(point(&ctx), 4);
        keys(&ctx, &env, "0W");
        assert_eq!(point(&ctx), 8);
        keys(&ctx, &env, "B");
        assert_eq!(point(&ctx), 0);
    }
    #[test]
    fn goto_last_line_and_counted_goto() {
        let (ctx, env) = editor("one\ntwo\nthree");
        keys(&ctx, &env, "G");
        assert_eq!(point(&ctx), 8);
        keys(&ctx, &env, "gg");
        assert_eq!(point(&ctx), 0);
        keys(&ctx, &env, "2G");
        assert_eq!(point(&ctx), 4);
    }
    #[test]
    fn find_till_and_repeat() {
        let (ctx, env) = editor("a,b,c,d");
        keys(&ctx, &env, "t,;");
        assert_eq!(point(&ctx), 2);
        keys(&ctx, &env, ",");
        assert_eq!(point(&ctx), 2); // backward till of the previous comma
        keys(&ctx, &env, "0df,");
        assert_eq!(text(&ctx), "b,c,d");
    }
    #[test]
    fn failed_find_does_not_delete() {
        let (ctx, env) = editor("abc\nz");
        keys(&ctx, &env, "dfz");
        assert_eq!(text(&ctx), "abc\nz");
        keys(&ctx, &env, "l");
        assert_eq!(point(&ctx), 1);
    }
    #[test]
    fn line_delete_at_eof_and_undo() {
        let (ctx, env) = editor("one\ntwo");
        keys(&ctx, &env, "Gdd");
        assert_eq!(text(&ctx), "one");
        keys(&ctx, &env, "u");
        assert_eq!(text(&ctx), "one\ntwo");
    }
    #[test]
    fn change_line_keeps_next_line_separate() {
        let (ctx, env) = editor("one\ntwo");
        keys(&ctx, &env, "ccX");
        esc(&ctx, &env);
        assert_eq!(text(&ctx), "X\ntwo");
        keys(&ctx, &env, "u");
        assert_eq!(text(&ctx), "one\ntwo");
    }
    #[test]
    fn change_to_end_keeps_newline() {
        let (ctx, env) = editor("abc\ndef");
        keys(&ctx, &env, "lCX");
        esc(&ctx, &env);
        assert_eq!(text(&ctx), "aX\ndef");
    }
    #[test]
    fn visual_backward_includes_both_endpoints() {
        let (ctx, env) = editor("abcde");
        keys(&ctx, &env, "llvhd");
        assert_eq!(text(&ctx), "ade");
    }
    #[test]
    fn visual_single_character_region_is_nonempty() {
        let (ctx, env) = editor("abc");
        keys(&ctx, &env, "v");
        assert_eq!(run("(region-end)", &env, &ctx), LispExp::number(1.0));
        keys(&ctx, &env, "d");
        assert_eq!(text(&ctx), "bc");
    }
    #[test]
    fn visual_line_deletes_whole_lines() {
        let (ctx, env) = editor("abc\ndef\nghi");
        keys(&ctx, &env, "lVjd");
        assert_eq!(text(&ctx), "ghi");
    }
    #[test]
    fn visual_block_deletes_a_rectangle() {
        let (ctx, env) = editor("abcd\nefgh\nijkl");
        keys(&ctx, &env, "l");
        ctrl(&ctx, &env, 'v');
        keys(&ctx, &env, "jld");
        assert_eq!(text(&ctx), "ad\neh\nijkl");
    }
    #[test]
    fn block_yank_and_paste() {
        let (ctx, env) = editor("abcd\nefgh\nijkl");
        keys(&ctx, &env, "l");
        ctrl(&ctx, &env, 'v');
        keys(&ctx, &env, "jlyG0P");
        assert_eq!(text(&ctx), "abcd\nefgh\nbcijkl\nfg");
    }
    #[test]
    fn named_registers_append_and_blackhole() {
        let (ctx, env) = editor("one two three");
        keys(&ctx, &env, "\"ayiw w\"Ayiw");
        assert_eq!(
            run("(car (vim--register-value \"a\"))", &env, &ctx),
            LispExp::string("onetwo".into())
        );
        keys(&ctx, &env, "\"_dw");
        assert_eq!(
            run("(car (vim--register-value \"a\"))", &env, &ctx),
            LispExp::string("onetwo".into())
        );
    }
    #[test]
    fn yank_zero_survives_delete() {
        let (ctx, env) = editor("one two");
        keys(&ctx, &env, "yiwwdw");
        assert_eq!(
            run("(car (vim--register-value \"0\"))", &env, &ctx),
            LispExp::string("one".into())
        );
    }
    #[test]
    fn quote_word_and_around_word_objects() {
        let (ctx, env) = editor("\"alpha beta\" tail");
        keys(&ctx, &env, "ldi\"");
        assert_eq!(text(&ctx), "\"\" tail");
        keys(&ctx, &env, "wdiw");
        assert_eq!(text(&ctx), "\"\" ");
    }
    #[test]
    fn replace_character_and_dot() {
        let (ctx, env) = editor("abcdef");
        keys(&ctx, &env, "2rXll.");
        assert_eq!(text(&ctx), "XXcXXf");
    }
    #[test]
    fn shift_operators_apply_to_counted_lines() {
        let (ctx, env) = editor("a\nb\nc");
        keys(&ctx, &env, "2>>");
        assert_eq!(text(&ctx), "    a\n    b\nc");
        keys(&ctx, &env, "2<<");
        assert_eq!(text(&ctx), "a\nb\nc");
    }
    #[test]
    fn case_operators_and_pair_motion() {
        let (ctx, env) = editor("(foo bar)");
        keys(&ctx, &env, "gUi(");
        assert_eq!(text(&ctx), "(FOO BAR)");
        keys(&ctx, &env, "0%");
        assert_eq!(point(&ctx), 8);
    }
    #[test]
    fn macro_register_records_and_replays_insert_and_escape() {
        let (ctx, env) = editor("abc");
        keys(&ctx, &env, "qaiX");
        esc(&ctx, &env);
        keys(&ctx, &env, "q$a");
        esc(&ctx, &env);
        keys(&ctx, &env, "@a");
        assert_eq!(text(&ctx), "XabXc");
    }
    #[test]
    fn a_count_before_at_is_how_many_times_the_macro_plays_and_no_more() {
        let (ctx, env) = editor("abcdefghij");
        keys(&ctx, &env, "qaxq");
        assert_eq!(text(&ctx), "bcdefghij");
        keys(&ctx, &env, "3@a");
        assert_eq!(text(&ctx), "efghij");
        keys(&ctx, &env, "2@@");
        assert_eq!(text(&ctx), "ghij");
    }
    #[test]
    fn a_count_before_gg_or_ge_is_spent_by_it() {
        let (ctx, env) = editor("1\n2\n3\n4\n5\n6");
        keys(&ctx, &env, "4ggdd");
        assert_eq!(text(&ctx), "1\n2\n3\n5\n6");
        let (ctx, env) = editor("one two three four");
        run("(goto-char 15)", &env, &ctx);
        keys(&ctx, &env, "2gex");
        assert_eq!(text(&ctx), "one tw three four");
    }
    #[test]
    fn ge_goes_to_the_end_of_the_previous_word_from_its_first_character() {
        let (ctx, env) = editor("one two three four");
        run("(goto-char 8)", &env, &ctx);
        keys(&ctx, &env, "ge");
        assert_eq!(point(&ctx), 6);
        run("(goto-char 14)", &env, &ctx);
        keys(&ctx, &env, "2ge");
        assert_eq!(point(&ctx), 6);
        run("(goto-char 8)", &env, &ctx);
        keys(&ctx, &env, "dge");
        assert_eq!(text(&ctx), "one twhree four");
    }
    #[test]
    fn ge_from_white_space_or_after_punctuation_stops_at_the_nearest_end() {
        let (ctx, env) = editor("one  two foo.bar");
        run("(goto-char 4)", &env, &ctx);
        keys(&ctx, &env, "ge");
        assert_eq!(point(&ctx), 2);
        run("(goto-char 13)", &env, &ctx);
        keys(&ctx, &env, "ge");
        assert_eq!(point(&ctx), 12);
    }
    #[test]
    fn ap_takes_the_blank_lines_after_the_paragraph_and_ip_leaves_them() {
        let (ctx, env) = editor("a\nb\n\n\nc");
        keys(&ctx, &env, "dap");
        assert_eq!(text(&ctx), "c");
        keys(&ctx, &env, "u");
        keys(&ctx, &env, "dip");
        assert_eq!(text(&ctx), "\n\nc");
        let (ctx, env) = editor("a\n  \nb");
        keys(&ctx, &env, "dap");
        assert_eq!(text(&ctx), "b");
    }
    #[test]
    fn ap_on_the_last_paragraph_takes_the_blank_lines_before_it() {
        let (ctx, env) = editor("a\n\nb\nc");
        run("(goto-char 3)", &env, &ctx);
        keys(&ctx, &env, "dip");
        assert_eq!(text(&ctx), "a\n");
        keys(&ctx, &env, "u");
        run("(goto-char 3)", &env, &ctx);
        keys(&ctx, &env, "dap");
        assert_eq!(text(&ctx), "a");
    }
    #[test]
    fn paragraph_objects_count_a_run_of_blank_lines_as_vim_does() {
        let (ctx, env) = editor("a\n\n\nb\n\nc");
        run("(goto-char 2)", &env, &ctx);
        keys(&ctx, &env, "dip");
        assert_eq!(text(&ctx), "a\nb\n\nc");
        keys(&ctx, &env, "u");
        run("(goto-char 2)", &env, &ctx);
        keys(&ctx, &env, "dap");
        assert_eq!(text(&ctx), "a\n\nc");
        let (ctx, env) = editor("a\n\nb\n\nc");
        keys(&ctx, &env, "d2ip");
        assert_eq!(text(&ctx), "b\n\nc");
        keys(&ctx, &env, "u");
        keys(&ctx, &env, "d2ap");
        assert_eq!(text(&ctx), "c");
    }
    #[test]
    fn regex_search_wraps_and_repeats_in_both_directions() {
        let (ctx, env) = editor("foo bar foo");
        keys(&ctx, &env, "/");
        keys(&ctx, &env, "foo");
        ctx.handle_key_event(KeyEvent::new(KeyCode::Enter), &env);
        assert_eq!(point(&ctx), 8);
        keys(&ctx, &env, "n");
        assert_eq!(point(&ctx), 0);
        keys(&ctx, &env, "N");
        assert_eq!(point(&ctx), 8);
    }
    #[test]
    fn marks_are_local_and_exact_jumps_work() {
        let (ctx, env) = editor("abc\ndef");
        keys(&ctx, &env, "lmagg`a");
        assert_eq!(point(&ctx), 1);
        keys(&ctx, &env, "'a");
        assert_eq!(point(&ctx), 0);
    }
    #[test]
    fn vim_state_is_buffer_local_and_keeps_major_mode() {
        let (ctx, env) = editor("abc");
        run(
            "(make-mode 'test-lang) (buffer-create \"other\" 'test-lang) (switch-to-buffer \"other\")",
            &env,
            &ctx,
        );
        keys(&ctx, &env, "i");
        assert_eq!(text(&ctx), "i");
        run("(vim-mode t)", &env, &ctx);
        assert_eq!(
            run("(major-mode)", &env, &ctx),
            LispExp::symbol("test-lang".into())
        );
        run("(vim-mode-disable)", &env, &ctx);
        keys(&ctx, &env, "x");
        assert_eq!(text(&ctx), "xi");
    }
    #[test]
    fn read_only_buffers_allow_yank_but_refuse_edits() {
        let (ctx, env) = editor("abc");
        run("(set-buffer-read-only t)", &env, &ctx);
        keys(&ctx, &env, "ddixrp");
        esc(&ctx, &env);
        assert_eq!(text(&ctx), "abc");
        keys(&ctx, &env, "yy");
        assert!(!run("(vim--register-value \"0\")", &env, &ctx).is_nil());
    }
    #[test]
    fn ctrl_u_belongs_to_vim_instead_of_emacs_argument_reader() {
        let (ctx, env) = editor("abc");
        keys(&ctx, &env, "Axyz");
        ctrl(&ctx, &env, 'u');
        esc(&ctx, &env);
        assert_eq!(text(&ctx), "");
    }
    #[test]
    fn paste_in_insert_is_part_of_undo_and_dot() {
        let (ctx, env) = editor("abc");
        keys(&ctx, &env, "i");
        ctx.handle_paste("é🌍".into(), &env);
        esc(&ctx, &env);
        keys(&ctx, &env, "$.");
        assert_eq!(text(&ctx), "é🌍abé🌍c");
        keys(&ctx, &env, "u");
        assert_eq!(text(&ctx), "é🌍abc");
        keys(&ctx, &env, "u");
        assert_eq!(text(&ctx), "abc");
    }
    fn ex(ctx: &Ctx, env: &Arc<Env<Ctx>>, command: &str) {
        keys(ctx, env, ":");
        keys(ctx, env, command);
        ctx.handle_key_event(KeyEvent::new(KeyCode::Enter), env);
        assert!(
            !ctx.get_logs().iter().any(|line| line.contains("Vim: ")),
            "Vim error: {:?}",
            ctx.get_logs()
        );
    }
    #[test]
    fn replace_mode_restores_overwritten_text_on_backspace() {
        let (ctx, env) = editor("abcde");
        keys(&ctx, &env, "RXY");
        ctx.handle_key_event(KeyEvent::new(KeyCode::Backspace), &env);
        keys(&ctx, &env, "Z");
        esc(&ctx, &env);
        assert_eq!(text(&ctx), "XZcde");
        keys(&ctx, &env, "u");
        assert_eq!(text(&ctx), "abcde");
        ctrl(&ctx, &env, 'r');
        assert_eq!(text(&ctx), "XZcde");
    }
    #[test]
    fn replace_mode_dot_replays_overwrite() {
        let (ctx, env) = editor("abcdef");
        keys(&ctx, &env, "RXY");
        esc(&ctx, &env);
        keys(&ctx, &env, "ll.");
        assert_eq!(text(&ctx), "XYcXYf");
    }
    #[test]
    fn normal_insert_replace_and_find_handle_unicode() {
        let (ctx, env) = editor("aéb🌍c");
        keys(&ctx, &env, "f🌍");
        assert_eq!(point(&ctx), 3);
        keys(&ctx, &env, "RΩ");
        esc(&ctx, &env);
        assert_eq!(text(&ctx), "aébΩc");
        keys(&ctx, &env, "0iλ");
        esc(&ctx, &env);
        assert_eq!(text(&ctx), "λaébΩc");
        keys(&ctx, &env, "Ω");
        assert_eq!(text(&ctx), "λaébΩc");
    }
    #[test]
    fn ex_substitution_replaces_once_per_line_and_globally() {
        let (ctx, env) = editor("one one\none one");
        ex(&ctx, &env, "s/one/X/");
        assert_eq!(text(&ctx), "X one\none one");
        ex(&ctx, &env, "%s/one/Y/g");
        assert_eq!(text(&ctx), "X Y\nY Y");
        keys(&ctx, &env, "u");
        assert_eq!(text(&ctx), "X one\none one");
    }
    #[test]
    fn ex_substitution_supports_ranges_and_captures() {
        let (ctx, env) = editor("a1\nb2\nc3");
        ex(&ctx, &env, "2,3s/([a-z])([0-9])/\\2-\\1-&/");
        assert_eq!(text(&ctx), "a1\n2-b-b2\n3-c-c3");
    }
    #[test]
    fn ex_substitution_with_escaped_delimiter_and_case_flag() {
        let (ctx, env) = editor("A/B a/b");
        ex(&ctx, &env, "s/a\\/b/X/gi");
        assert_eq!(text(&ctx), "X X");
    }
    #[test]
    fn ex_goto_and_settings() {
        let (ctx, env) = editor("one\ntwo\nthree");
        ex(&ctx, &env, "2");
        assert_eq!(point(&ctx), 4);
        ex(&ctx, &env, "set relativenumber");
        assert_eq!(
            env.get_variable("display-line-numbers-type").unwrap(),
            LispExp::symbol("relative".into())
        );
        assert!(run("(minor-mode-p 'display-line-numbers-mode)", &env, &ctx).is_truthy());
        ex(&ctx, &env, "set nonumber");
        assert!(run("(minor-mode-p 'display-line-numbers-mode)", &env, &ctx).is_nil());
        ex(&ctx, &env, "set number");
        assert_eq!(
            env.get_variable("display-line-numbers-type").unwrap(),
            LispExp::t()
        );
        assert!(run("(minor-mode-p 'display-line-numbers-mode)", &env, &ctx).is_truthy());
    }
    #[test]
    fn word_search_uses_boundaries() {
        let (ctx, env) = editor("foo foobar foo");
        keys(&ctx, &env, "*");
        assert_eq!(point(&ctx), 11);
    }
    #[test]
    fn visual_line_creates_overlay_and_escape_removes_it() {
        let (ctx, env) = editor("abc\ndef");
        keys(&ctx, &env, "V");
        assert!(!run("(overlays-at 2)", &env, &ctx).is_nil());
        esc(&ctx, &env);
        assert!(run("(overlays-at 2)", &env, &ctx).is_nil());
    }
    #[test]
    fn restoring_a_previous_local_map_preserves_language_bindings() {
        let (ctx, env) = editor("abc");
        run(
            "(vim-mode-disable) (make-mode 'prior) (define-key 'prior \"x\" '(insert \"!\")) (set-local-keymap 'prior) (vim-mode t) (vim-mode-disable)",
            &env,
            &ctx,
        );
        assert_eq!(
            run("(buffer-get 'vim-saved-keymap)", &env, &ctx),
            LispExp::symbol("prior".into())
        );
        assert_eq!(
            run("(buffer-get 'local-keymap)", &env, &ctx),
            LispExp::symbol("prior".into())
        );
        keys(&ctx, &env, "x");
        assert_eq!(text(&ctx), "!abc");
    }
    #[test]
    fn key_binding_reports_local_unicode_fallback_and_ctrl_u() {
        let (ctx, env) = editor("abc");
        assert_eq!(
            run("(nth 2 (key-binding \"Ω\"))", &env, &ctx),
            LispExp::string("local".into())
        );
        assert_eq!(
            run("(nth 2 (key-binding \"C-u\"))", &env, &ctx),
            LispExp::string("local".into())
        );
    }

    #[test]
    fn block_change_inserts_on_each_selected_row_and_repeats() {
        let (ctx, env) = editor("abcd\nefgh\nijkl\nmnop");
        keys(&ctx, &env, "l");
        ctrl(&ctx, &env, 'v');
        keys(&ctx, &env, "jlcX");
        esc(&ctx, &env);
        assert_eq!(text(&ctx), "aXd\neXh\nijkl\nmnop");
        keys(&ctx, &env, "jj.");
        assert_eq!(text(&ctx), "aXd\neXh\niXl\nmXp");
    }
    #[test]
    fn case_operators_repeat_linewise_and_visual_u_changes_case() {
        let (ctx, env) = editor("Abc\nDef");
        keys(&ctx, &env, "gUU");
        assert_eq!(text(&ctx), "ABC\nDef");
        keys(&ctx, &env, "j0vlu");
        assert_eq!(text(&ctx), "ABC\ndef");
    }
    #[test]
    fn an_operator_with_unset_mark_preserves_text() {
        let (ctx, env) = editor("abc\ndef");
        keys(&ctx, &env, "d'z");
        assert_eq!(text(&ctx), "abc\ndef");
    }
    #[test]
    fn g_ignores_a_trailing_newline_as_an_extra_physical_line() {
        let (ctx, env) = editor("abc\ndef\n");
        keys(&ctx, &env, "G");
        assert_eq!(point(&ctx), 4);
    }
    #[test]
    fn mode_line_exposes_the_vim_state() {
        let (ctx, env) = editor("abc");
        run("(setq mode-line-format \"%s\")", &env, &ctx);
        let line = ctx
            .snapshot(&env, 80, 24)
            .views
            .into_iter()
            .find(|v| v.buffer_name == "*scratch*")
            .unwrap()
            .mode_line
            .unwrap();
        assert_eq!(line, "NORMAL");
        keys(&ctx, &env, "i");
        let line = ctx
            .snapshot(&env, 80, 24)
            .views
            .into_iter()
            .find(|v| v.buffer_name == "*scratch*")
            .unwrap()
            .mode_line
            .unwrap();
        assert_eq!(line, "INSERT");
    }

    #[test]
    fn substitution_captures_honor_ignorecase() {
        let (ctx, env) = editor("ABC");
        ex(&ctx, &env, "s/(abc)/[\\1]-&/i");
        assert_eq!(text(&ctx), "[ABC]-ABC");
    }
    #[test]
    fn empty_line_dollar_delete_and_boundary_delete_preserve_text_and_dot() {
        let (ctx, env) = editor("\nabc");
        keys(&ctx, &env, "d$");
        assert_eq!(text(&ctx), "\nabc");
        keys(&ctx, &env, "jx0dh.");
        assert_eq!(text(&ctx), "\nc");
    }
    #[test]
    fn disabling_an_inactive_mode_preserves_another_keymap() {
        let (ctx, env) = editor("abc");
        run(
            "(vim-mode-disable) (make-mode 'other) (set-local-keymap 'other) (vim-mode-disable)",
            &env,
            &ctx,
        );
        assert_eq!(
            run("(buffer-get 'local-keymap)", &env, &ctx),
            LispExp::symbol("other".into())
        );
    }
    #[test]
    fn visual_ex_substitution_leaves_normal_state() {
        let (ctx, env) = editor("a\na\na");
        keys(&ctx, &env, "Vj");
        ex(&ctx, &env, "'<,'>s/a/X/g");
        assert_eq!(text(&ctx), "X\nX\na");
        assert_eq!(
            run("(vim--state)", &env, &ctx),
            LispExp::symbol("normal".into())
        );
    }

    #[test]
    fn listed_bindings_agree_with_the_character_fallback() {
        let (ctx, env) = editor("abc");
        run(
            "(vim-mode-disable) (make-mode 'local) (define-key 'local \"<char>\" 'self-insert) (set-local-keymap 'local)",
            &env,
            &ctx,
        );
        assert_eq!(
            run("(nth 2 (assoc \"<char>\" (keymap-bindings)))", &env, &ctx),
            LispExp::string("local".into())
        );
        assert_eq!(
            run("(assoc \"x\" (keymap-bindings))", &env, &ctx),
            LispExp::nil(),
            "a character no map binds is listed under the rule, not on its own"
        );
    }

    #[test]
    fn negative_upward_motions_work_for_k_and_the_up_arrow_with_counts() {
        for code in [KeyCode::Char('k'), KeyCode::Up] {
            let (ctx, env) = editor("zero\none\ntwo\nthree");
            keys(&ctx, &env, "Gll2");
            ctx.handle_key_event(KeyEvent::new(code), &env);
            assert_eq!(point(&ctx), 7, "two lines up, preserving column two");
        }
    }
    #[test]
    fn negative_page_motions_move_up_and_positive_ones_move_down() {
        let content = (1..=60)
            .map(|i| format!("line{i:02}\n"))
            .collect::<String>();
        for (key, start, count, expected) in [
            ('b', 40, 1, 18),
            ('b', 50, 2, 6),
            ('u', 40, 1, 28),
            ('u', 40, 2, 16),
            ('f', 10, 1, 32),
            ('d', 10, 1, 22),
        ] {
            let (ctx, env) = editor(&content);
            run(&format!("(goto-line {start})"), &env, &ctx);
            if count > 1 {
                keys(&ctx, &env, &count.to_string());
            }
            ctrl(&ctx, &env, key);
            assert_eq!(
                run("(line-number-at-point)", &env, &ctx),
                LispExp::number(expected as f64),
                "C-{key}, count {count}"
            );
        }
    }
    #[test]
    fn negative_upward_motion_preserves_goal_column_across_a_short_line() {
        let (ctx, env) = editor("abcdef\nx\nabcdef");
        keys(&ctx, &env, "G4lkk");
        assert_eq!(point(&ctx), 4);
        keys(&ctx, &env, "jj");
        assert_eq!(point(&ctx), 13);
    }
    #[test]
    fn negative_upward_motion_composes_with_operators_and_visual_selection() {
        let (ctx, env) = editor("a\nb\nc\nd");
        keys(&ctx, &env, "Gdk");
        assert_eq!(text(&ctx), "a\nb");
        let (ctx, env) = editor("a\nb\nc\nd");
        keys(&ctx, &env, "Gvk");
        assert_eq!(run("(region-beginning)", &env, &ctx), LispExp::number(4.0));
        assert_eq!(run("(region-end)", &env, &ctx), LispExp::number(7.0));
    }

    #[test]
    fn global_vim_applies_to_existing_and_future_buffers_without_moving_focus() {
        let (ctx, env) = editor("abc");
        run(
            r#"(vim-mode-auto)
               (buffer-create "existing")
               (global-vim-mode t)
               (buffer-create "future")"#,
            &env,
            &ctx,
        );
        for name in ["*scratch*", "existing", "future"] {
            assert_eq!(
                run(&format!("(buffer-get 'vim-state {name:?})"), &env, &ctx),
                LispExp::symbol("normal".into())
            );
        }
        assert_eq!(ctx.get_current_buffer_name(), "*scratch*");
        assert_eq!(ctx.focused_window_buffer().as_deref(), Some("*scratch*"));
        keys(&ctx, &env, "l");
        assert_eq!(point(&ctx), 1);
        assert_eq!(text(&ctx), "abc");
        run("(global-vim-mode -1)", &env, &ctx);
        for name in ["*scratch*", "existing", "future"] {
            assert!(run(&format!("(buffer-get 'vim-state {name:?})"), &env, &ctx).is_nil());
        }
    }

    #[test]
    fn automatic_vim_excludes_service_modes_and_internal_buffers() {
        let (ctx, env) = editor("");
        run(
            r#"(make-mode 'help-mode)
               (make-mode 'dired-mode)
               (global-vim-mode t)
               (buffer-create "directory" 'dired-mode)
               (buffer-create "help" 'help-mode)
               (buffer-create "*internal*")
               (buffer-create "notes")"#,
            &env,
            &ctx,
        );
        for name in ["directory", "help", "*internal*"] {
            assert!(run(&format!("(buffer-get 'vim-state {name:?})"), &env, &ctx).is_nil());
        }
        assert_eq!(
            run("(buffer-get 'vim-state \"notes\")", &env, &ctx),
            LispExp::symbol("normal".into())
        );
        // Even a custom prompt mode must keep its own typing map.
        run(
            r#"(setq vim-mode-excluded-modes nil vim-mode-predicate nil)
               (make-floating-window "*Minibuffer*" 0 0 30 5 "Prompt" 'fundamental-mode)"#,
            &env,
            &ctx,
        );
        assert!(run("(vim--state)", &env, &ctx).is_nil());
        keys(&ctx, &env, "hello");
        assert_eq!(text(&ctx), "hello");
    }

    #[test]
    fn explicit_buffer_choices_override_global_policy_until_returned_to_auto() {
        let (ctx, env) = editor("abc");
        // The initial buffer was enabled manually by editor().
        run(
            r#"(global-vim-mode t)
               (buffer-create "auto")
               (switch-to-buffer "auto")
               (vim-mode-disable)
               (vim-mode-refresh)"#,
            &env,
            &ctx,
        );
        assert!(run("(vim--state)", &env, &ctx).is_nil());
        run("(vim-mode-auto)", &env, &ctx);
        assert_eq!(
            run("(vim--state)", &env, &ctx),
            LispExp::symbol("normal".into())
        );
        run("(global-vim-mode -1)", &env, &ctx);
        assert!(run("(vim--state)", &env, &ctx).is_nil());
        run(r#"(switch-to-buffer "*scratch*")"#, &env, &ctx);
        assert_eq!(
            run("(vim--state)", &env, &ctx),
            LispExp::symbol("normal".into())
        );
        run("(vim-mode-auto)", &env, &ctx);
        assert!(run("(vim--state)", &env, &ctx).is_nil());
    }

    #[test]
    fn mode_policy_tracks_major_mode_changes_and_restores_previous_local_map() {
        let (ctx, env) = editor("");
        run(
            r#"(make-mode 'code-mode)
               (make-mode 'previous-map)
               (setq vim-mode-modes '(code-mode))
               (buffer-create "code")
               (switch-to-buffer "code")
               (set-local-keymap 'previous-map)
               (set-major-mode 'code-mode)"#,
            &env,
            &ctx,
        );
        assert_eq!(
            run("(vim--state)", &env, &ctx),
            LispExp::symbol("normal".into())
        );
        keys(&ctx, &env, "iabc");
        run("(set-major-mode 'code-mode) (vim-mode-refresh)", &env, &ctx);
        assert_eq!(
            run("(vim--state)", &env, &ctx),
            LispExp::symbol("insert".into())
        );
        run("(set-major-mode 'fundamental-mode)", &env, &ctx);
        assert!(run("(vim--state)", &env, &ctx).is_nil());
        assert_eq!(
            run("(buffer-get 'local-keymap)", &env, &ctx),
            LispExp::symbol("previous-map".into())
        );
        assert_eq!(text(&ctx), "abc");
        run("(set-major-mode 'code-mode)", &env, &ctx);
        assert_eq!(
            run("(vim--state)", &env, &ctx),
            LispExp::symbol("normal".into())
        );
    }

    #[test]
    fn global_refresh_and_reenable_preserve_insert_visual_and_pending_operator() {
        let (ctx, env) = editor("one two three");
        keys(&ctx, &env, "iX");
        run(
            r#"(global-vim-mode t) (vim-mode-enable) (buffer-create "background")
               (switch-to-buffer "background") (switch-to-buffer "*scratch*")"#,
            &env,
            &ctx,
        );
        assert_eq!(
            run("(vim--state)", &env, &ctx),
            LispExp::symbol("insert".into())
        );
        keys(&ctx, &env, "Y");
        esc(&ctx, &env);
        keys(&ctx, &env, "0vl");
        let region = run("(list (region-beginning) (region-end))", &env, &ctx);
        run("(vim-mode-refresh)", &env, &ctx);
        assert_eq!(
            run("(vim--state)", &env, &ctx),
            LispExp::symbol("visual".into())
        );
        assert_eq!(
            run("(list (region-beginning) (region-end))", &env, &ctx),
            region
        );
        esc(&ctx, &env);
        keys(&ctx, &env, "0d");
        run(r#"(buffer-create "another-background")"#, &env, &ctx);
        keys(&ctx, &env, "w");
        assert_eq!(text(&ctx), "two three");
    }

    #[test]
    fn installing_a_hidden_vim_map_preserves_the_focused_buffers_key_prefix() {
        let (ctx, env) = editor("abc");
        run(
            r#"(global-vim-mode t)
               (define-key nil "C-x z" '(buffer-put 'prefix-ran t))"#,
            &env,
            &ctx,
        );
        ctrl(&ctx, &env, 'x');
        run(r#"(buffer-create "hidden")"#, &env, &ctx);
        keys(&ctx, &env, "z");
        assert_eq!(run("(buffer-get 'prefix-ran)", &env, &ctx), LispExp::t());
        assert_eq!(text(&ctx), "abc");
    }

    #[test]
    fn custom_predicate_can_restrict_automatic_vim_to_file_buffers() {
        let (ctx, env) = editor("");
        let path =
            std::env::temp_dir().join(format!("rsedit-vim-policy-{}.new", std::process::id()));
        run(
            r#"(vim-mode-auto)
               (setq vim-mode-predicate (lambda () (buffer-file-name)))
               (global-vim-mode t)
               (buffer-create "notes")"#,
            &env,
            &ctx,
        );
        assert!(run("(buffer-get 'vim-state \"*scratch*\")", &env, &ctx).is_nil());
        assert!(run("(buffer-get 'vim-state \"notes\")", &env, &ctx).is_nil());
        run(
            &format!("(find-file {:?})", path.to_str().unwrap()),
            &env,
            &ctx,
        );
        assert_eq!(
            run("(vim--state)", &env, &ctx),
            LispExp::symbol("normal".into())
        );
        keys(&ctx, &env, "iabc");
        run(
            &format!("(find-file {:?})", path.to_str().unwrap()),
            &env,
            &ctx,
        );
        assert_eq!(
            run("(vim--state)", &env, &ctx),
            LispExp::symbol("insert".into())
        );
        assert_eq!(text(&ctx), "abc");
    }

    #[test]
    fn per_mode_policy_survives_global_disable_and_can_be_refreshed() {
        let (ctx, env) = editor("");
        run(
            r#"(make-mode 'code-mode)
               (setq vim-mode-modes '(code-mode))
               (buffer-create "code" 'code-mode)
               (global-vim-mode t) (global-vim-mode 0)"#,
            &env,
            &ctx,
        );
        assert_eq!(
            run("(buffer-get 'vim-state \"code\")", &env, &ctx),
            LispExp::symbol("normal".into())
        );
        run("(setq vim-mode-modes nil) (vim-mode-refresh)", &env, &ctx);
        assert!(run("(buffer-get 'vim-state \"code\")", &env, &ctx).is_nil());
        run("(vim-mode 0)", &env, &ctx);
        assert!(run("(vim--state)", &env, &ctx).is_nil());
    }

    #[test]
    fn replacement_scratch_receives_automatic_vim_after_last_buffer_is_closed() {
        let (ctx, env) = editor("");
        run(
            r#"(global-vim-mode t) (close-buffer "*scratch*")"#,
            &env,
            &ctx,
        );
        assert_eq!(
            run("(vim--state)", &env, &ctx),
            LispExp::symbol("normal".into())
        );
        keys(&ctx, &env, "iabc");
        assert_eq!(text(&ctx), "abc");
    }

    #[test]
    fn visiting_a_file_after_save_as_refreshes_policy_without_changing_major_mode() {
        let (ctx, env) = editor("abc");
        let path = std::env::temp_dir().join(format!(
            "rsedit-vim-save-policy-{}.unknown",
            std::process::id()
        ));
        run(
            r#"(vim-mode-auto)
               (setq vim-mode-predicate (lambda () (buffer-file-name)))
               (global-vim-mode t)"#,
            &env,
            &ctx,
        );
        assert!(run("(vim--state)", &env, &ctx).is_nil());
        run(
            &format!("(write-file {:?})", path.to_str().unwrap()),
            &env,
            &ctx,
        );
        assert_eq!(
            run("(major-mode)", &env, &ctx),
            LispExp::symbol("fundamental-mode".into())
        );
        assert_eq!(
            run("(vim--state)", &env, &ctx),
            LispExp::symbol("normal".into())
        );
        keys(&ctx, &env, "iX");
        run(
            &format!("(write-file {:?})", path.to_str().unwrap()),
            &env,
            &ctx,
        );
        assert_eq!(
            run("(vim--state)", &env, &ctx),
            LispExp::symbol("insert".into())
        );
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn major_mode_hooks_can_replace_the_map_under_an_active_vim_session() {
        let (ctx, env) = editor("abc");
        run(
            r#"(make-mode 'code-mode)
               (make-mode 'code-map)
               (defun code-setup () (set-local-keymap 'code-map))
               (add-hook 'code-mode "major-mode-hook" 'code-setup)"#,
            &env,
            &ctx,
        );
        keys(&ctx, &env, "iX");
        run("(set-major-mode 'code-mode)", &env, &ctx);
        assert_eq!(
            run("(vim--state)", &env, &ctx),
            LispExp::symbol("insert".into())
        );
        assert_eq!(
            run("(buffer-get 'local-keymap)", &env, &ctx),
            LispExp::symbol("vim-insert-map".into())
        );
        esc(&ctx, &env);
        run("(vim-mode-disable)", &env, &ctx);
        assert_eq!(
            run("(buffer-get 'local-keymap)", &env, &ctx),
            LispExp::symbol("code-map".into())
        );
    }

    #[test]
    fn interactive_global_toggle_honors_negative_prefix_argument() {
        let (ctx, env) = editor("");
        run(
            r#"(vim-mode-auto)
               (define-key nil "M-v" 'global-vim-mode)"#,
            &env,
            &ctx,
        );
        let mut toggle = KeyEvent::new(KeyCode::Char('v'));
        toggle.modifiers.alt = true;
        ctx.handle_key_event(toggle.clone(), &env);
        assert_eq!(run("global-vim-mode", &env, &ctx), LispExp::t());
        assert!(!run("(vim--state)", &env, &ctx).is_nil());
        // Where vim is on, C-u is one of its keys, so the prefix is typed in a
        // buffer vim does not suit. C-u - turns the mode off, and keeps it off.
        run(
            r#"(buffer-create "*elsewhere*") (switch-to-buffer "*elsewhere*")"#,
            &env,
            &ctx,
        );
        for _ in 0..2 {
            ctrl(&ctx, &env, 'u');
            keys(&ctx, &env, "-");
            ctx.handle_key_event(toggle.clone(), &env);
            assert!(run("global-vim-mode", &env, &ctx).is_nil());
        }
        let scratch = r#"(with-current-buffer "*scratch*" (lambda () (vim--state)))"#;
        assert!(run(scratch, &env, &ctx).is_nil());
    }
    #[test]
    fn negative_prefix_argument_turns_vim_mode_off() {
        let (ctx, env) = editor("abc");
        run(
            r#"(vim-mode-disable) (define-key nil "C-c v" 'vim-mode)"#,
            &env,
            &ctx,
        );
        ctrl(&ctx, &env, 'u');
        keys(&ctx, &env, "-");
        ctrl(&ctx, &env, 'c');
        keys(&ctx, &env, "v");
        assert!(run("(vim--state)", &env, &ctx).is_nil());
        assert!(run("(vim-mode t) (vim-mode '-) (vim--state)", &env, &ctx).is_nil());
    }
    #[test]
    fn hidden_initialization_and_global_refresh_preserve_buffer_selection_history() {
        let (ctx, env) = editor("");
        run(
            r#"(buffer-create "z-last-visited")
               (switch-to-buffer "z-last-visited")
               (switch-to-buffer "*scratch*")
               (buffer-create "a-hidden")
               (global-vim-mode t) (vim-mode-refresh)"#,
            &env,
            &ctx,
        );
        assert_eq!(
            ctx.most_recent_buffer("*scratch*").as_deref(),
            Some("z-last-visited")
        );
        assert_eq!(ctx.get_current_buffer_name(), "*scratch*");
        run(r#"(close-buffer "*scratch*")"#, &env, &ctx);
        assert_eq!(ctx.get_current_buffer_name(), "z-last-visited");
        assert_eq!(
            ctx.focused_window_buffer().as_deref(),
            Some("z-last-visited")
        );
    }

    /// In Normal state the keys made for moving and deleting are the Vim
    /// keys that do the same: Home is 0, End is $, Delete is x.
    #[test]
    fn home_end_and_delete_are_vim_keys_in_normal_state() {
        let (ctx, env) = editor("abc def");
        keys(&ctx, &env, "w");
        assert_eq!(point(&ctx), 4);
        ctx.handle_key_event(KeyEvent::new(KeyCode::Home), &env);
        assert_eq!(point(&ctx), 0);
        ctx.handle_key_event(KeyEvent::new(KeyCode::End), &env);
        assert_eq!(point(&ctx), 6, "on the last character, as $ is");
        ctx.handle_key_event(KeyEvent::new(KeyCode::Delete), &env);
        assert_eq!(text(&ctx), "abc de");
    }
    #[test]
    fn an_insert_session_costs_the_same_in_a_large_buffer() {
        // CMD-9: entering Insert copied the buffer, and leaving compared the
        // copy with the text, in fuel as in time. The edits are watched now,
        // and the stretch they reach is what is read.
        let spent = |text: &str| {
            let (ctx, env) = editor(text);
            // Once outside the measurement, for what is set up on first use.
            keys(&ctx, &env, "ix");
            esc(&ctx, &env);
            let (_, spent) = risp::measure(&ctx.fuel_meter(), || {
                keys(&ctx, &env, "iy");
                esc(&ctx, &env);
            });
            assert!(text_of(&ctx).starts_with("yx"), "the session typed");
            spent
        };
        let small = spent("abc\n");
        let large = spent(&"abcdefghij\n".repeat(20_000));
        assert_eq!(small, large, "an Insert session costs what the file does");
    }
    fn text_of(ctx: &Ctx) -> String {
        ctx.with_current_buffer(|b| b.text.slice(0, 10))
    }
    #[test]
    fn dot_repeats_an_insertion_where_it_was_typed() {
        // Compared with the whole text, an a typed before another a was put
        // after it, and . typed it as many characters further on.
        let (ctx, env) = editor("aaa bbb");
        keys(&ctx, &env, "ia");
        esc(&ctx, &env);
        assert_eq!(text(&ctx), "aaaa bbb");
        keys(&ctx, &env, "w.");
        assert_eq!(text(&ctx), "aaaa abbb");
    }
    #[test]
    fn dot_repeats_a_change_that_typed_nothing_where_it_is() {
        // Two equal texts compared whole differ at their end: . moved point
        // there, to the end of the buffer.
        let (ctx, env) = editor("aa bb cc\ndd\n");
        keys(&ctx, &env, "cw");
        esc(&ctx, &env);
        keys(&ctx, &env, "w.");
        assert_eq!(text(&ctx), "  cc\ndd\n");
        // On the space before, where Escape leaves it, as in Vim.
        assert_eq!(point(&ctx), 0);
    }
    #[test]
    fn another_watcher_of_the_edits_leaves_dot_its_insert_session() {
        let (ctx, env) = editor("one two three");
        run("(track-changes-begin 'log)", &env, &ctx);
        keys(&ctx, &env, "cwX");
        esc(&ctx, &env);
        keys(&ctx, &env, "w.");
        assert_eq!(text(&ctx), "X X three");
        // The other watcher saw both sessions, and what they removed.
        let change = run("(track-changes-end 'log)", &env, &ctx);
        let expected = run("'(0 7 \"X X\" \"one two\")", &env, &ctx);
        assert_eq!(change, expected);
    }

    // ----------------------------------------------------------------
    // A minor mode
    // ----------------------------------------------------------------

    /// What SOURCE evaluates to, as a name: a symbol or a string, nil as
    /// "nil".
    fn name(source: &str, ctx: &Ctx, env: &Arc<Env<Ctx>>) -> String {
        match run(source, env, ctx) {
            LispExp::Symbol(name) => name.to_string(),
            LispExp::String(text) => text.to_string(),
            other if other.is_nil() => "nil".into(),
            other => format!("{other:?}"),
        }
    }
    fn truthy(source: &str, ctx: &Ctx, env: &Arc<Env<Ctx>>) -> bool {
        run(source, env, ctx).is_truthy()
    }

    #[test]
    fn vim_mode_is_a_minor_mode_whose_hook_sets_vim_up_and_takes_it_away() {
        let (ctx, env) = editor("abc");
        assert!(truthy("(minor-mode-p 'vim-mode)", &ctx, &env));
        assert_eq!(
            name("(buffer-get 'local-keymap)", &ctx, &env),
            "vim-normal-map"
        );
        assert!(truthy("(buffer-get 'show-paren-under-cursor)", &ctx, &env));
        run("(vim-mode -1)", &env, &ctx);
        assert!(!truthy("(minor-mode-p 'vim-mode)", &ctx, &env));
        assert_eq!(name("(buffer-get 'vim-state)", &ctx, &env), "nil");
        assert_eq!(name("(buffer-get 'local-keymap)", &ctx, &env), "nil");
        assert!(!truthy("(buffer-get 'show-paren-under-cursor)", &ctx, &env));
        assert!(
            ctx.snapshot(&env, 80, 24)
                .echo_message
                .contains("vim-mode off"),
            "it says so, as every minor mode's command does"
        );
        keys(&ctx, &env, "l");
        assert_eq!(text(&ctx), "labc", "the key types again");
        // From Lisp as any minor mode, with the same hook.
        run("(minor-mode-on 'vim-mode)", &env, &ctx);
        assert_eq!(name("(buffer-get 'vim-state)", &ctx, &env), "normal");
        keys(&ctx, &env, "0x");
        assert_eq!(text(&ctx), "abc");
        run("(minor-mode-off 'vim-mode)", &env, &ctx);
        assert_eq!(name("(buffer-get 'vim-state)", &ctx, &env), "nil");
        assert_eq!(name("(buffer-get 'local-keymap)", &ctx, &env), "nil");
    }

    #[test]
    fn turned_on_again_vim_keeps_the_command_half_typed() {
        let (ctx, env) = editor("one two");
        keys(&ctx, &env, "d");
        run("(vim-mode-enable)", &env, &ctx);
        keys(&ctx, &env, "w");
        assert_eq!(text(&ctx), "two");
    }

    #[test]
    fn a_new_major_mode_keeps_vim_on_by_hand_with_its_state() {
        let (ctx, env) = editor("abc");
        run("(make-mode 'prose-mode)", &env, &ctx);
        keys(&ctx, &env, "i");
        run("(set-major-mode 'prose-mode)", &env, &ctx);
        assert!(truthy("(minor-mode-p 'vim-mode)", &ctx, &env));
        assert_eq!(name("(buffer-get 'vim-state)", &ctx, &env), "insert");
        assert_eq!(
            name("(buffer-get 'local-keymap)", &ctx, &env),
            "vim-insert-map"
        );
        assert!(!truthy("(buffer-get 'show-paren-under-cursor)", &ctx, &env));
        keys(&ctx, &env, "x");
        esc(&ctx, &env);
        assert_eq!(text(&ctx), "xabc");
        assert_eq!(name("(buffer-get 'vim-state)", &ctx, &env), "normal");
    }

    #[test]
    fn minor_mode_enable_asks_for_vim_in_the_buffers_of_a_major_mode() {
        let (ctx, env) = editor("abc");
        // Back to the automatic rules, which want it nowhere here.
        run("(vim-mode-auto)", &env, &ctx);
        assert!(!truthy("(minor-mode-p 'vim-mode)", &ctx, &env));
        run(
            r#"(make-mode 'prose-mode)
               (minor-mode-enable 'vim-mode 'prose-mode)
               (buffer-create "notes" 'prose-mode)
               (buffer-create "other")"#,
            &env,
            &ctx,
        );
        assert!(truthy(r#"(minor-mode-p 'vim-mode "notes")"#, &ctx, &env));
        assert_eq!(
            name(r#"(buffer-get 'vim-state "notes")"#, &ctx, &env),
            "normal"
        );
        assert_eq!(
            name(r#"(buffer-get 'vim-state "other")"#, &ctx, &env),
            "nil"
        );
        // vim's own rules, applied again, leave what the mode asked for, and
        // the state it is in.
        run(
            r#"(with-current-buffer "notes" (lambda () (vim--dispatch "i")))
               (vim-mode-refresh)"#,
            &env,
            &ctx,
        );
        assert_eq!(
            name(r#"(buffer-get 'vim-state "notes")"#, &ctx, &env),
            "insert"
        );
        // Another mode, which asks for nothing, is the rules' alone.
        run(
            r#"(with-current-buffer "notes"
                 (lambda () (vim-normal-state) (set-major-mode 'fundamental-mode)))"#,
            &env,
            &ctx,
        );
        assert!(!truthy(r#"(minor-mode-p 'vim-mode "notes")"#, &ctx, &env));
        run(
            r#"(with-current-buffer "notes" (lambda () (set-major-mode 'prose-mode)))"#,
            &env,
            &ctx,
        );
        assert!(truthy(r#"(minor-mode-p 'vim-mode "notes")"#, &ctx, &env));
        // A buffer turned off by hand stays off in that mode.
        run(
            r#"(with-current-buffer "notes"
                 (lambda () (vim-mode-disable) (set-major-mode 'fundamental-mode)
                            (set-major-mode 'prose-mode)))"#,
            &env,
            &ctx,
        );
        assert!(!truthy(r#"(minor-mode-p 'vim-mode "notes")"#, &ctx, &env));
        assert_eq!(
            name(r#"(buffer-get 'vim-state "notes")"#, &ctx, &env),
            "nil"
        );
    }

    #[test]
    fn a_rule_that_revokes_vim_turns_it_off_and_keeps_it_off() {
        let (ctx, env) = editor("abc");
        run(
            "(set-minor-mode-policy 'vim-mode 'deny :role 'editing)",
            &env,
            &ctx,
        );
        assert!(!truthy("(minor-mode-p 'vim-mode)", &ctx, &env));
        assert_eq!(name("(buffer-get 'vim-state)", &ctx, &env), "nil");
        assert_eq!(name("(buffer-get 'local-keymap)", &ctx, &env), "nil");
        run("(vim-mode 1)", &env, &ctx);
        assert_eq!(name("(buffer-get 'vim-state)", &ctx, &env), "nil");
        assert!(
            ctx.snapshot(&env, 80, 24)
                .echo_message
                .contains("vim-mode is not admitted in *scratch*"),
        );
        // Permitted again, it comes on from the next time it is asked for.
        run(
            "(set-minor-mode-policy 'vim-mode 'inherit :role 'editing) (vim-mode 1)",
            &env,
            &ctx,
        );
        assert_eq!(name("(buffer-get 'vim-state)", &ctx, &env), "normal");
    }

    // ----------------------------------------------------------------
    // The bracket under the cursor
    // ----------------------------------------------------------------

    /// The cells of *scratch* drawn in show-paren-match, as (row, start, end).
    fn paired(ctx: &Ctx, env: &Arc<Env<Ctx>>) -> Vec<(usize, usize, usize)> {
        let view = ctx
            .snapshot(env, 80, 24)
            .views
            .into_iter()
            .find(|view| view.buffer_name == "*scratch*")
            .expect("the view of *scratch*");
        let mut cells: Vec<_> = view
            .highlights
            .iter()
            .filter(|highlight| highlight.face == crate::ui::Face::SHOW_PAREN_MATCH)
            .map(|highlight| (highlight.row, highlight.start_col, highlight.end_col))
            .collect();
        cells.sort();
        cells
    }
    /// The editor of [`editor`], with show-paren-mode on, as the default
    /// configuration has it.
    fn editor_with_parens(text: &str) -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = editor(text);
        run(
            include_str!("../../lisp/features/parens.lisp"),
            &env,
            &ctx,
        );
        assert!(truthy("(minor-mode-p 'show-paren-mode)", &ctx, &env));
        (ctx, env)
    }

    #[test]
    fn in_normal_state_the_closer_under_the_cursor_is_paired() {
        let (ctx, env) = editor_with_parens("(foo (bar)) x");
        // f) puts the block on the first closer.
        keys(&ctx, &env, "f)");
        assert_eq!(point(&ctx), 9);
        assert_eq!(paired(&ctx, &env), vec![(0, 5, 6), (0, 9, 10)]);
        keys(&ctx, &env, ";");
        assert_eq!(point(&ctx), 10);
        assert_eq!(
            paired(&ctx, &env),
            vec![(0, 0, 1), (0, 10, 11)],
            "the second closer, under the block, not the first, before point"
        );
        // Beside the block, a closer is not the one under it.
        keys(&ctx, &env, "l");
        assert_eq!(point(&ctx), 11);
        assert!(paired(&ctx, &env).is_empty());
        // An opener under the block, as everywhere.
        keys(&ctx, &env, "0");
        assert_eq!(paired(&ctx, &env), vec![(0, 0, 1), (0, 10, 11)]);
    }

    #[test]
    fn only_normal_state_pairs_the_bracket_under_the_cursor() {
        let (ctx, env) = editor_with_parens("(a (b))");
        keys(&ctx, &env, "$");
        assert_eq!(point(&ctx), 6);
        assert_eq!(paired(&ctx, &env), vec![(0, 0, 1), (0, 6, 7)]);
        // The Visual states pair as without vim: the closer before point.
        for visual in ["v", "V"] {
            keys(&ctx, &env, visual);
            assert_eq!(point(&ctx), 6, "{visual}");
            assert_eq!(paired(&ctx, &env), vec![(0, 3, 4), (0, 5, 6)], "{visual}");
            esc(&ctx, &env);
            assert_eq!(paired(&ctx, &env), vec![(0, 0, 1), (0, 6, 7)], "{visual}");
        }
        ctrl(&ctx, &env, 'v');
        assert_eq!(paired(&ctx, &env), vec![(0, 3, 4), (0, 5, 6)], "C-v");
        esc(&ctx, &env);
        // Insert before the last closer: the bar is after the first one.
        keys(&ctx, &env, "i");
        assert_eq!(point(&ctx), 6);
        assert_eq!(paired(&ctx, &env), vec![(0, 3, 4), (0, 5, 6)]);
        esc(&ctx, &env);
        assert_eq!(point(&ctx), 5);
        assert_eq!(paired(&ctx, &env), vec![(0, 3, 4), (0, 5, 6)]);
        // Off, as without vim: after b, with no closer before point.
        run("(vim-mode -1)", &env, &ctx);
        assert!(paired(&ctx, &env).is_empty());
        assert!(!truthy("(buffer-get 'show-paren-under-cursor)", &ctx, &env));
    }

    // ---------------- Ex: the table and Tab ----------------

    /// A directory of the test's own, gone when it ends.
    struct ExSandbox(std::path::PathBuf);
    impl ExSandbox {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("rsedit-vim-ex-{name}"));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("sandbox");
            ExSandbox(dir)
        }
        fn file(&self, path: &str) -> &Self {
            let at = self.0.join(path);
            std::fs::create_dir_all(at.parent().expect("a parent")).expect("directories");
            std::fs::write(at, "x").expect("a file");
            self
        }
        fn inside(&self) -> String {
            format!("{}/", self.0.display())
        }
    }
    impl Drop for ExSandbox {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn prompt(ctx: &Ctx) -> String {
        ctx.with_buffer("*Minibuffer*", |b| b.text.to_string())
            .expect("the : prompt is open")
    }
    fn tab(ctx: &Ctx, env: &Arc<Env<Ctx>>) {
        ctx.handle_key_event(KeyEvent::new(KeyCode::Tab), env);
    }
    fn lisp_string(exp: &LispExp<Ctx>) -> String {
        match exp {
            LispExp::String(text) => text.to_string(),
            other => panic!("a string, not {other:?}"),
        }
    }
    /// What : offers for LINE, as (START CANDIDATES), printed.
    fn offered(line: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> String {
        lisp_string(&run(
            &format!("(prin1-to-string (vim--ex-complete {line:?}))"),
            env,
            ctx,
        ))
    }

    #[test]
    fn ex_tab_completes_the_name_of_a_command() {
        let (ctx, env) = editor("abc");
        keys(&ctx, &env, ":vs");
        tab(&ctx, &env);
        assert_eq!(prompt(&ctx), "vsplit");
        esc(&ctx, &env);

        keys(&ctx, &env, ":w");
        tab(&ctx, &env);
        assert_eq!(prompt(&ctx), "write");
        tab(&ctx, &env);
        assert_eq!(prompt(&ctx), "wq", "the next name w begins");
    }

    #[test]
    fn ex_tab_completes_a_file_name_after_the_command() {
        let sandbox = ExSandbox::new("files");
        sandbox.file("main.rs").file("mod.rs").file("lib.rs");
        let (ctx, env) = editor("abc");
        keys(&ctx, &env, &format!(":e {}m", sandbox.inside()));
        tab(&ctx, &env);
        assert_eq!(prompt(&ctx), format!("e {}main.rs", sandbox.inside()));
        tab(&ctx, &env);
        assert_eq!(prompt(&ctx), format!("e {}mod.rs", sandbox.inside()));
    }

    #[test]
    fn ex_file_candidates_are_names_from_where_they_go() {
        // The names alone, from just after the directory: the strip shows
        // `main.rs', not the whole line.
        let sandbox = ExSandbox::new("names");
        sandbox.file("main.rs").file("mod.rs").file("sub/inner.rs");
        let (ctx, env) = editor("abc");
        let line = format!("w {}m", sandbox.inside());
        let start = line.chars().count() - 1;
        assert_eq!(
            offered(&line, &env, &ctx),
            format!(r#"({start} ("main.rs" "mod.rs"))"#)
        );
        let line = format!("cd {}", sandbox.inside());
        assert_eq!(
            offered(&line, &env, &ctx),
            format!(r#"({} ("sub/"))"#, line.chars().count()),
            ":cd offers the directories only"
        );
    }

    #[test]
    fn ex_tab_completes_a_buffer_name() {
        let (ctx, env) = editor("abc");
        run(r#"(buffer-create "notes-for-vim")"#, &env, &ctx);
        keys(&ctx, &env, ":b notesf");
        tab(&ctx, &env);
        assert_eq!(prompt(&ctx), "b notes-for-vim");
        ctx.handle_key_event(KeyEvent::new(KeyCode::Enter), &env);
        assert_eq!(ctx.get_current_buffer_name(), "notes-for-vim");
    }

    #[test]
    fn ex_set_completes_and_applies_each_word() {
        let (ctx, env) = editor("abc");
        assert_eq!(
            offered("set number ignore", &env, &ctx),
            r#"(11 ("ignorecase"))"#
        );
        assert_eq!(offered("se nowr", &env, &ctx), r#"(3 ("nowrapscan"))"#);
        ex(&ctx, &env, "set number ignorecase nowrapscan");
        assert!(run("(minor-mode-p 'display-line-numbers-mode)", &env, &ctx).is_truthy());
        assert!(run("case-fold-search", &env, &ctx).is_truthy());
        assert!(run("vim-search-wrap", &env, &ctx).is_nil());
        ex(&ctx, &env, "set sparkles");
        assert_eq!(ctx.get_echo_message(), "Unknown option: sparkles");
    }

    #[test]
    fn ex_names_may_be_shortened_down_to_their_shortest() {
        let (ctx, env) = editor("abc");
        let windows = ctx.window_count();
        ex(&ctx, &env, "vs");
        assert_eq!(ctx.window_count(), windows + 1);
        ex(&ctx, &env, "on");
        assert_eq!(ctx.window_count(), windows);
        ex(&ctx, &env, "sp");
        assert_eq!(ctx.window_count(), windows + 1);
        ex(&ctx, &env, "clo");
        assert_eq!(ctx.window_count(), windows);
        ex(&ctx, &env, "o");
        assert_eq!(ctx.get_echo_message(), "Unsupported Ex command: o");
        ex(&ctx, &env, "only now");
        assert_eq!(ctx.get_echo_message(), "Trailing characters: now");
    }

    #[test]
    fn ex_help_shows_the_page_asked_for() {
        let (ctx, env) = editor("abc");
        run(
            r#"(defun manpage (name) (setq vim-test-page name))
               (defun manpage-candidates (input) (list "windows" "vim"))"#,
            &env,
            &ctx,
        );
        ex(&ctx, &env, "h windows");
        assert_eq!(lisp_string(&run("vim-test-page", &env, &ctx)), "windows");
        ex(&ctx, &env, "help");
        assert_eq!(lisp_string(&run("vim-test-page", &env, &ctx)), "vim");
        assert_eq!(offered("h w", &env, &ctx), r#"(2 ("windows" "vim"))"#);
    }

    #[test]
    fn ex_find_opens_a_file_from_any_part_of_its_path() {
        let sandbox = ExSandbox::new("find");
        sandbox
            .file("deep/down/target.txt")
            .file("other.txt")
            .file(".git/HEAD");
        let (ctx, env) = editor("abc");
        run(&format!("(cd {:?})", sandbox.inside()), &env, &ctx);
        // The index is walked in the background: wait for it.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            let state = run("(car (vim--ex-find-index (vim--ex-find-root)))", &env, &ctx);
            if state != LispExp::symbol("walking".into()) && ctx.file_index_walks() == 0 {
                break;
            }
            assert!(std::time::Instant::now() < deadline, "the walk never ended");
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert_eq!(
            offered("find targ", &env, &ctx),
            r#"(5 ("deep/down/target.txt"))"#
        );
        assert_eq!(
            offered("fin HEAD", &env, &ctx),
            "(4 nil)",
            ".git is left out"
        );

        ex(&ctx, &env, "find targ");
        crate::tests::file_io_tests::settle(&ctx, &env);
        assert_eq!(ctx.get_current_buffer_name(), "target.txt");
    }

    #[test]
    fn a_command_of_your_own_runs_and_completes() {
        let (ctx, env) = editor("abc");
        run(
            r#"(vim-define-ex "Greet" 2
                 (lambda (who bang) (setq vim-test-greeted (list who bang)))
                 (lambda (typed) (list "world" "wide")))"#,
            &env,
            &ctx,
        );
        keys(&ctx, &env, ":Gr");
        tab(&ctx, &env);
        assert_eq!(prompt(&ctx), "Greet");
        esc(&ctx, &env);
        assert_eq!(offered("Greet w", &env, &ctx), r#"(6 ("world" "wide"))"#);

        ex(&ctx, &env, "Gr! there ");
        assert_eq!(
            lisp_string(&run("(prin1-to-string vim-test-greeted)", &env, &ctx)),
            r#"("there" t)"#
        );

        // Defined again, it is replaced where it is, not added twice.
        let count = "(length vim-ex-commands)";
        let before = run(count, &env, &ctx);
        run(
            r#"(vim-define-ex "Greet" 2 (lambda (who bang) nil))"#,
            &env,
            &ctx,
        );
        assert_eq!(run(count, &env, &ctx), before);
    }

    #[test]
    fn nothing_is_offered_for_a_substitution_or_a_line_number() {
        let (ctx, env) = editor("abc");
        assert_eq!(offered("s/a/b/", &env, &ctx), "nil");
        assert_eq!(offered("%s/a", &env, &ctx), "nil");
        assert_eq!(offered("12", &env, &ctx), "nil");
        assert_eq!(offered("q!", &env, &ctx), "nil", ":q! takes no argument");
    }

    #[test]
    fn with_the_strip_the_names_alone_are_shown_and_the_line_kept() {
        let sandbox = ExSandbox::new("strip");
        sandbox.file("main.rs").file("mod.rs").file("lib.rs");
        let (ctx, env) = editor("abc");
        run(
            include_str!("../../lisp/features/completion.lisp"),
            &env,
            &ctx,
        );
        keys(&ctx, &env, &format!(":e {}m", sandbox.inside()));
        tab(&ctx, &env);
        let strip = ctx
            .with_buffer("*Completions*", |b| b.text.to_string())
            .expect("the strip is open");
        assert!(
            strip.contains("main.rs") && strip.contains("mod.rs"),
            "{strip:?}"
        );
        assert!(
            !strip.contains(&sandbox.inside()),
            "names, not paths: {strip:?}"
        );

        keys(&ctx, &env, "o");
        ctx.handle_key_event(KeyEvent::new(KeyCode::Enter), &env);
        assert_eq!(prompt(&ctx), format!("e {}mod.rs", sandbox.inside()));
    }

    #[test]
    fn leader_is_local_and_nested_maps_follow_it() {
        let (ctx, env) = editor("abc");
        run(
            include_str!("../../lisp/features/which-key.lisp"),
            &env,
            &ctx,
        );
        run(
            r#"(make-keymap 'files)
               (define-prefix 'vim-leader-map "f" 'files)
               (define-map-key 'files "s" '(setq saved t))
               (setq saved nil)
               (vim-set-leader "<space>")"#,
            &env,
            &ctx,
        );
        assert!(
            run(
                r#"(string-match-p "files" (which-key-hint "<space>" 80 6))"#,
                &env,
                &ctx
            )
            .is_truthy()
        );
        keys(&ctx, &env, " fs");
        assert!(run("saved", &env, &ctx).is_truthy());
        run(r#"(setq saved nil) (vim-set-leader ",")"#, &env, &ctx);
        keys(&ctx, &env, " ");
        assert_eq!(point(&ctx), 1);
        keys(&ctx, &env, ",fs");
        assert!(run("saved", &env, &ctx).is_truthy());
        run(
            r#"(setq vim-leader-key "<f8>") (vim-mode-refresh)"#,
            &env,
            &ctx,
        );
        assert!(run(r#"(prefix-keymaps ",")"#, &env, &ctx).is_nil());
        assert_eq!(
            run(r#"(car (prefix-keymaps "<f8>"))"#, &env, &ctx),
            LispExp::symbol("vim-leader-map".into())
        );
        keys(&ctx, &env, "i,fs");
        assert_eq!(text(&ctx), "a,fsbc");
        assert!(run("(keymap-prefixes 'files)", &env, &ctx).is_nil());
        esc(&ctx, &env);
        run("(vim-mode-disable)", &env, &ctx);
        assert!(run(r#"(keys-with-prefix "<f8>")"#, &env, &ctx).is_nil());
    }

    #[test]
    fn a_printable_leader_is_still_a_literal_argument_and_a_motion() {
        let (ctx, env) = editor("a b c");
        run(
            r#"(vim-set-leader "<space>") (define-map-key 'vim-leader-map "s" 'save-buffer)"#,
            &env,
            &ctx,
        );
        keys(&ctx, &env, "f ");
        assert_eq!(point(&ctx), 1);
        keys(&ctx, &env, "d ");
        assert_eq!(text(&ctx), "ab c");
        assert_eq!(
            run("(buffer-get 'local-keymap)", &env, &ctx),
            LispExp::symbol("vim-normal-map".into())
        );
    }

    #[test]
    fn vim_announces_its_own_prefixes_without_consuming_the_next_key() {
        let (ctx, env) = editor("one two");
        run(
            include_str!("../../lisp/features/which-key.lisp"),
            &env,
            &ctx,
        );
        run("(which-key-mode 1) (setq prefix-hint-delay 0)", &env, &ctx);
        let hint = || {
            ctx.tick(&env);
            ctx.snapshot(&env, 80, 24).echo_area.join("\n")
        };
        keys(&ctx, &env, "g");
        assert!(hint().contains("first line"), "{}", hint());
        esc(&ctx, &env);
        assert!(!hint().contains("first line"));
        ctrl(&ctx, &env, 'w');
        assert!(hint().contains("split-window"), "{}", hint());
        esc(&ctx, &env);
        keys(&ctx, &env, "d");
        assert!(hint().contains("whole line"), "{}", hint());
        keys(&ctx, &env, "i");
        assert!(hint().contains("parentheses"), "{}", hint());
        keys(&ctx, &env, "w");
        assert_eq!(text(&ctx), " two");
        assert!(!hint().contains("parentheses"));
    }

    #[test]
    fn global_vim_uses_only_loaded_builtin_views_and_restores_their_keys() {
        let (ctx, env) = editor("abc");
        run(
            r#"(global-vim-mode t)
               (make-mode 'unknown-mode)
               (buffer-create "listing" :mode 'unknown-mode :role 'view)
               (buffer-create "other")
               "#,
            &env,
            &ctx,
        );
        run(
            include_str!("../../lisp/features/buffer-list.lisp"),
            &env,
            &ctx,
        );
        run("(buffer-list) (goto-char 0)", &env, &ctx);
        assert!(run(r#"(buffer-get 'vim-state "listing")"#, &env, &ctx).is_nil());
        assert_eq!(
            run("(buffer-get 'local-keymap)", &env, &ctx),
            LispExp::symbol("vim-buffer-list-map".into())
        );
        let before = text(&ctx);
        keys(&ctx, &env, "j");
        assert!(point(&ctx) > 0);
        keys(&ctx, &env, "k");
        assert_eq!(point(&ctx), 0);
        assert_eq!(text(&ctx), before);
        assert_eq!(
            run(r#"(car (nth 1 (key-binding "/ n")))"#, &env, &ctx),
            LispExp::symbol("buffer-list-filter-by-name".into())
        );
        run("(vim-mode-disable)", &env, &ctx);
        assert_eq!(
            run(r#"(car (nth 1 (key-binding "k")))"#, &env, &ctx),
            LispExp::symbol("buffer-list-flag-kill".into())
        );
        run(
            include_str!("../../lisp/features/dired-details.lisp"),
            &env,
            &ctx,
        );
        run(include_str!("../../lisp/features/dired.lisp"), &env, &ctx);
        run(r#"(setq dired-show-icons nil) (dired ".")"#, &env, &ctx);
        crate::tests::file_io_tests::settle(&ctx, &env);
        run("(goto-char 0)", &env, &ctx);
        assert_eq!(
            run("(buffer-get 'local-keymap)", &env, &ctx),
            LispExp::symbol("vim-list-map".into())
        );
        keys(&ctx, &env, "j");
        assert!(point(&ctx) > 0);
        keys(&ctx, &env, "k");
        assert_eq!(point(&ctx), 0);
        assert_eq!(
            run(r#"(car (nth 1 (key-binding "<ret>")))"#, &env, &ctx),
            LispExp::symbol("dired-find-file".into())
        );
        run(
            "(setq vim-mode-excluded-modes '(dired-mode)) (vim-mode-refresh)",
            &env,
            &ctx,
        );
        assert!(run("(vim--state)", &env, &ctx).is_nil());
    }

    #[test]
    fn counted_find_crosses_chunks_in_both_directions_in_characters() {
        let (ctx, env) = editor(&format!("aé{}é{}é\né", "x".repeat(512), "β".repeat(520)));
        run("(setq kernel-compilation 'jit)", &env, &ctx);
        keys(&ctx, &env, "3fé");
        assert_eq!(point(&ctx), 1035);
        keys(&ctx, &env, "2Fé");
        assert_eq!(point(&ctx), 1);
        keys(&ctx, &env, "3fé");
        assert_eq!(point(&ctx), 1);
        #[cfg(feature = "native-kernels")]
        assert_eq!(
            run("(car (kernel-status 'vim--find-in))", &env, &ctx),
            LispExp::symbol("compiled".into())
        );
    }
}
