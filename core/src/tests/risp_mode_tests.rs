//! `risp-mode.lisp`: a vocabulary asked of the interpreter, which picks up a
//! function defined afterwards, not a list in the file.
//!
//! Design: `doc/architettura-editor.typ, <mod-linguaggi>`.
#[cfg(test)]
mod tests {
    use crate::buffer::gap_buffer::GapBuffer;
    use crate::editor::{EditorState, create_global_env};
    use crate::modes::{SyntaxState, highlight_line};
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
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        env.set_variable("frame-width".into(), LispExp::number(80.0));
        env.set_variable("frame-height".into(), LispExp::number(24.0));
        for source in [
            include_str!("../../lisp/base/commands.lisp"),
            include_str!("../../lisp/base/debug.lisp"),
            include_str!("../../lisp/base/indent.lisp"),
            include_str!("../../lisp/languages/risp-mode.lisp"),
        ] {
            eval_str(source, &env, &ctx).expect("loading the shipped lisp");
        }
        (ctx, env)
    }

    /// A buffer in risp-mode holding TEXT, with point at OFFSET.
    fn risp_buffer(text: &str, at: usize, env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        run(
            r#"(buffer-create "code.lisp" 'risp-mode) (switch-to-buffer "code.lisp")"#,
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

    fn contents(ctx: &Ctx) -> String {
        ctx.with_current_buffer(|b| b.text.to_string())
    }

    // ----------------------------------------------------------------
    // The vocabulary
    // ----------------------------------------------------------------

    #[test]
    fn the_special_forms_the_mode_lists_are_the_ones_the_evaluator_has() {
        // The list in the file is the only hand-written part of the
        // vocabulary, and it exists because these have no binding to
        // enumerate. If one of them could be looked up, it should not be here.
        let (ctx, env) = editor();
        for name in ["if", "let", "lambda", "cond", "while"] {
            let looked_up = run(&format!("(functionp '{name})"), &env, &ctx);
            assert!(
                looked_up.is_nil(),
                "{name} resolves as a function, so it is not a special form"
            );
        }
    }

    #[test]
    fn every_form_the_mode_lists_has_no_binding_and_the_new_ones_are_listed() {
        // `function', which #' reads as, and `yield' are forms of the
        // evaluator too, so they are coloured as keywords.
        let (ctx, env) = editor();
        let listed: Vec<String> = run("risp-special-forms", &env, &ctx)
            .iter()
            .map(|name| risp::lisp_display(&name))
            .collect();
        for name in ["function", "yield"] {
            assert!(listed.iter().any(|n| n == name), "{name} is missing");
        }
        for name in &listed {
            let looked_up = run(&format!("(functionp '{name})"), &env, &ctx);
            assert!(looked_up.is_nil(), "{name} resolves as a function");
        }
    }

    #[test]
    fn the_vocabulary_offered_for_completion_is_not_empty_and_has_the_forms() {
        let (ctx, env) = editor();
        let words: Vec<String> = run("(get 'risp-mode 'keywords)", &env, &ctx)
            .iter()
            .map(|item| match item {
                LispExp::String(s) => s.to_string(),
                other => panic!("expected a word, got {other:?}"),
            })
            .collect();
        for expected in ["defun", "let", "lambda", "nil", "t"] {
            assert!(words.contains(&expected.to_string()), "missing {expected}");
        }
    }

    #[test]
    fn refreshing_the_vocabulary_picks_up_a_macro_defined_since() {
        // The point of asking the interpreter rather than listing: a macro
        // added after the mode loaded can be known to it.
        let (ctx, env) = editor();
        let before: Vec<String> = run("(get 'risp-mode 'keywords)", &env, &ctx)
            .iter()
            .map(|item| match item {
                LispExp::String(s) => s.to_string(),
                other => panic!("{other:?}"),
            })
            .collect();
        assert!(!before.contains(&"with-thing".to_string()));

        run(
            "(defmacro with-thing (body) body) (risp-refresh-vocabulary)",
            &env,
            &ctx,
        );

        let after: Vec<String> = run("(get 'risp-mode 'keywords)", &env, &ctx)
            .iter()
            .map(|item| match item {
                LispExp::String(s) => s.to_string(),
                other => panic!("{other:?}"),
            })
            .collect();
        assert!(after.contains(&"with-thing".to_string()), "got {after:?}");
    }

    /// How many rules colour risp-mode.
    fn rules(ctx: &Ctx) -> usize {
        ctx.modes(|modes| modes.get("risp-mode").map(|mode| mode.grammar.rules.len()))
            .expect("risp-mode is defined")
    }

    /// Added after the others at each refresh, the rules would have every
    /// line of Lisp matched against one more list of every name there is.
    #[test]
    fn refreshing_the_vocabulary_replaces_its_rules_rather_than_adding_more() {
        let (ctx, env) = editor();
        let loaded = rules(&ctx);
        run(
            "(risp-refresh-vocabulary) (risp-refresh-vocabulary)",
            &env,
            &ctx,
        );
        assert_eq!(rules(&ctx), loaded);
    }

    #[test]
    fn the_vocabulary_can_be_refreshed_with_m_x() {
        let (ctx, env) = editor();
        assert_eq!(
            run("(commandp 'risp-refresh-vocabulary)", &env, &ctx),
            LispExp::t()
        );
    }

    #[test]
    fn a_name_ending_in_punctuation_is_matched_whole() {
        // Why the pattern spells out its own bounds instead of using `\b`: a
        // Lisp name may end in a character the engine does not call a word
        // character, and `\b` after one of those matches in the wrong place.
        let (ctx, env) = editor();
        let pattern = run(r#"(risp--word-pattern '("1+" "string<"))"#, &env, &ctx);
        let LispExp::String(pattern) = pattern else {
            panic!("expected a pattern");
        };
        let compiled = regex::Regex::new(&pattern).expect("the pattern must compile");
        assert!(compiled.is_match("(1+ x)"), "should match `1+` in a call");
        assert!(compiled.is_match("(string< a b)"), "should match `string<`");
    }

    /// Returns what risp-mode colours in LINE, as `text:face`.
    fn colours(line: &str, ctx: &Ctx) -> Vec<String> {
        let grammar = ctx
            .modes(|modes| modes.get("risp-mode").map(|mode| mode.grammar.clone()))
            .expect("risp-mode is defined");
        let (spans, _) = highlight_line(&grammar, line, &SyntaxState::default());
        spans
            .iter()
            .map(|span| format!("{}:{}", &line[span.start..span.end], span.face.name()))
            .collect()
    }

    #[test]
    fn a_definition_colours_its_keyword_and_the_name_it_gives() {
        let (ctx, _) = editor();
        for word in [
            "defun",
            "defkernel",
            "defmacro",
            "defcommand",
            "defvar",
            "defconst",
            "define-minor-mode",
            "define-globalized-minor-mode",
        ] {
            assert_eq!(
                colours(&format!("({word} f ())"), &ctx),
                [format!("{word}:keyword"), "f:type".to_string()]
            );
        }
        // Also a name that the other rules would colour, all or part of it.
        assert_eq!(
            colours("(defun forward-char (n))", &ctx),
            ["defun:keyword", "forward-char:type"]
        );
        assert_eq!(
            colours("(defun 1+ (n))", &ctx),
            ["defun:keyword", "1+:type"]
        );
        // No name yet, in a macro that will make the definition.
        assert_eq!(colours("`(defun ,name (n))", &ctx), ["defun:keyword"]);
    }

    /// One space is all there is between them, and each word needs it.
    #[test]
    fn words_with_one_space_between_them_are_all_coloured() {
        let (ctx, _) = editor();
        assert_eq!(
            colours("(list nil t nil)", &ctx),
            ["list:function", "nil:builtin", "t:builtin", "nil:builtin"]
        );
    }

    // ----------------------------------------------------------------
    // Structure
    // ----------------------------------------------------------------

    #[test]
    fn the_scanner_sees_a_list_in_a_risp_buffer() {
        let (ctx, env) = editor();
        risp_buffer("(foo (bar baz))", 6, &env, &ctx);
        let state = run("(syntax-ppss)", &env, &ctx);
        let depth = state.iter().next().expect("a depth");
        assert_eq!(depth, LispExp::number(2.0), "two lists deep at offset 6");
    }

    #[test]
    fn a_semicolon_starts_a_comment() {
        let (ctx, env) = editor();
        risp_buffer("(foo) ; a note\n(bar)", 10, &env, &ctx);
        let state = run("(syntax-ppss)", &env, &ctx);
        let comment = state.iter().nth(3).expect("the comment element");
        assert!(!comment.is_nil(), "point should be inside a comment");
    }

    #[test]
    fn square_brackets_pair_too() {
        let (ctx, env) = editor();
        risp_buffer("[a b]", 2, &env, &ctx);
        assert_eq!(
            run("(syntax-ppss)", &env, &ctx)
                .iter()
                .next()
                .expect("a depth"),
            LispExp::number(1.0)
        );
    }

    // ----------------------------------------------------------------
    // Indentation -- the rule that shipped with no mode to attach to
    // ----------------------------------------------------------------

    #[test]
    fn the_indenter_is_attached_to_the_mode() {
        let (ctx, env) = editor();
        assert_eq!(
            run("(get 'risp-mode 'indent-function)", &env, &ctx),
            LispExp::symbol("lisp-indent-line".to_string())
        );
    }

    #[test]
    fn a_body_form_indents_by_two() {
        for form in ["(defun f ()", "(defkernel f () number"] {
            let (ctx, env) = editor();
            risp_buffer(&format!("{form}\nbody)"), form.len() + 1, &env, &ctx);
            run("(indent-line)", &env, &ctx);
            assert_eq!(contents(&ctx), format!("{form}\n  body)"));
        }
    }

    #[test]
    fn a_call_lines_up_under_its_first_argument() {
        let (ctx, env) = editor();
        risp_buffer("(foo bar\nbaz)", 9, &env, &ctx);
        run("(indent-line)", &env, &ctx);
        assert_eq!(contents(&ctx), "(foo bar\n     baz)");
    }

    #[test]
    fn a_top_level_form_starts_at_the_left_margin() {
        let (ctx, env) = editor();
        risp_buffer("(one)\n    (two)", 6, &env, &ctx);
        run("(indent-line)", &env, &ctx);
        assert_eq!(contents(&ctx), "(one)\n(two)");
    }
}
