//! `quoted-insert`, C-q: the next key as the character it is, with every
//! shipped module loaded, whatever the key would run and whatever a minor
//! mode does with a character typed.
//!
//! Design: `doc/architettura-editor.typ, <mod-common-keymaps>`.
#[cfg(test)]
mod tests {
    use crate::buffer::gap_buffer::GapBuffer;
    use crate::editor::{EditorState, create_global_env};
    use crate::input::parse_key;
    use crate::tests::shipped::load_default_modules;
    use risp::{Env, LispExp, Parser, eval};
    use std::sync::Arc;

    type Ctx = EditorState<GapBuffer>;

    fn editor() -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        env.set_variable("frame-width".into(), LispExp::number(80.0));
        env.set_variable("frame-height".into(), LispExp::number(24.0));
        load_default_modules(&env, &ctx);
        run(
            r#"(buffer-create "typing" 'rust-mode) (switch-to-buffer "typing")"#,
            &env,
            &ctx,
        );
        (ctx, env)
    }

    fn run(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> LispExp<Ctx> {
        let ast = Parser::new(&format!("(progn {src})"))
            .next()
            .expect("the test must parse");
        eval(&ast, env.clone(), ctx).unwrap_or_else(|why| panic!("evaluating {src}: {why:?}"))
    }

    fn press(keys: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        for key in keys.split_whitespace() {
            ctx.handle_key_event(parse_key(key).expect("a key"), env);
        }
    }

    fn text(ctx: &Ctx) -> String {
        ctx.with_current_buffer(|buf| buf.text.to_string())
    }

    #[test]
    fn a_key_is_inserted_as_the_character_it_stands_for() {
        for (key, expected) in [
            ("(", "("),
            ("}", "}"),
            ("\"", "\""),
            ("a", "a"),
            ("3", "3"),
            ("-", "-"),
            ("<tab>", "\t"),
            ("<space>", " "),
            ("<ret>", "\r"),
            ("<esc>", "\u{1b}"),
            ("C-j", "\n"),
            ("C-i", "\t"),
            // Keys that begin a sequence, a count, or leave everything.
            ("C-x", "\u{18}"),
            ("C-u", "\u{15}"),
            ("C-g", "\u{7}"),
            ("C-q", "\u{11}"),
            ("C-[", "\u{1b}"),
        ] {
            let (ctx, env) = editor();
            press(&format!("C-q {key}"), &env, &ctx);
            assert_eq!(text(&ctx), expected, "C-q {key}");
            // The next key is an ordinary one again.
            press("x", &env, &ctx);
            assert_eq!(text(&ctx), format!("{expected}x"), "x after C-q {key}");
        }
    }

    #[test]
    fn a_quoted_bracket_is_not_paired_nor_put_around_the_region() {
        let (ctx, env) = editor();
        press("( C-q (", &env, &ctx);
        assert_eq!(text(&ctx), "(()");

        let (ctx, env) = editor();
        run(
            "(insert \"foo\") (goto-char 0) (set-mark) (goto-char 3)",
            &env,
            &ctx,
        );
        press("C-q (", &env, &ctx);
        assert_eq!(text(&ctx), "foo(");
    }

    #[test]
    fn a_count_repeats_the_character() {
        let (ctx, env) = editor();
        press("M-3 C-q <tab>", &env, &ctx);
        assert_eq!(text(&ctx), "\t\t\t");
    }

    #[test]
    fn a_key_that_is_no_character_is_refused_and_said() {
        for key in ["<f5>", "<left>", "M-a", "S-<tab>"] {
            let (ctx, env) = editor();
            press(&format!("C-q {key}"), &env, &ctx);
            assert_eq!(text(&ctx), "", "C-q {key}");
            let said = ctx.snapshot(&env, 80, 24).echo_message;
            assert!(said.contains("is not a character"), "C-q {key}: {said:?}");
        }
    }

    #[test]
    fn a_search_quotes_into_its_pattern() {
        let (ctx, env) = editor();
        run("(insert \"a\\tb\") (goto-char 0)", &env, &ctx);
        press("C-s C-q <tab>", &env, &ctx);
        assert!(!run("(isearch-active-p)", &env, &ctx).is_nil());
        press("<ret>", &env, &ctx);
        assert_eq!(text(&ctx), "a\tb", "the text searched is as it was");
        assert_eq!(run("(point)", &env, &ctx), LispExp::number(2.0));
    }

    #[test]
    fn a_password_prompt_shows_nothing_of_a_quoted_key() {
        let (ctx, env) = editor();
        run(
            "(read-passwd \"Password: \" (lambda (typed) (setq got typed)))",
            &env,
            &ctx,
        );
        press("C-q s", &env, &ctx);
        assert!(!text(&ctx).contains('s'), "{:?}", text(&ctx));
        press("<ret>", &env, &ctx);
        assert_eq!(run("got", &env, &ctx), LispExp::string("s".into()));
    }

    #[test]
    fn in_vims_normal_state_it_types_nothing() {
        let (ctx, env) = editor();
        run("(insert \"foo\") (goto-char 0)", &env, &ctx);
        run("(require 'vim) (vim-mode 1)", &env, &ctx);
        press("C-q l", &env, &ctx);
        assert_eq!(text(&ctx), "foo");
        assert_eq!(
            run("(buffer-get 'vim-state)", &env, &ctx),
            LispExp::symbol("visual-block".into())
        );
    }
}
