//! The functions on lists and strings of Emacs Lisp that the editor once
//! defined and the interpreter now has, `fboundp`, `regexp-quote` and
//! `replace-regexp-in-string`, with the cases Emacs's manual gives, and the
//! macros `push`, `pop`, `incf` and `decf` of the interpreter's prelude:
//! tested from the editor, which relies on them.
//!
//! Design: `doc/architettura-editor.typ, <liste-stringhe>`.
#[cfg(test)]
mod tests {
    use crate::buffer::gap_buffer::GapBuffer;
    use crate::editor::{EditorState, create_global_env};
    use risp::{Env, EvalError, LispExp, Parser, eval, write_readable};
    use std::sync::Arc;

    type Ctx = EditorState<GapBuffer>;

    fn eval_str(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> Result<LispExp<Ctx>, EvalError<Ctx>> {
        let ast = Parser::new(&format!("(progn {src})"))
            .next()
            .expect("test source must parse");
        eval(&ast, env.clone(), ctx)
    }

    /// Runs SRC and returns its answer as Lisp prints it.
    fn answer(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> String {
        let value =
            eval_str(src, env, ctx).unwrap_or_else(|why| panic!("evaluating {src}: {why:?}"));
        write_readable(&value).expect("a value that prints")
    }

    /// Returns the condition SRC signals, or the error it raises, or panics
    /// when it does not fail.
    fn failure(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> String {
        match eval_str(src, env, ctx) {
            Err(EvalError::Signal { symbol, .. }) => write_readable(&symbol).unwrap(),
            Err(other) => format!("{other:?}"),
            Ok(value) => panic!("{src} answered {value:?}, and was to fail"),
        }
    }

    /// Returns an editor with `commands.lisp` loaded, for its macros.
    fn editor() -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        eval_str(include_str!("../../lisp/base/commands.lisp"), &env, &ctx)
            .expect("commands.lisp loads");
        (ctx, env)
    }

    fn check(cases: &[(&str, &str)]) {
        let (ctx, env) = editor();
        for (src, expected) in cases {
            assert_eq!(answer(src, &env, &ctx), *expected, "{src}");
        }
    }

    // ----------------------------------------------------------------
    // Lists
    // ----------------------------------------------------------------

    #[test]
    fn mapconcat_joins_what_the_function_answers() {
        check(&[
            (r#"(mapconcat #'symbol-name '(a b c) ", ")"#, r#""a, b, c""#),
            (r#"(mapconcat #'symbol-name '(a b c))"#, r#""abc""#),
            (r#"(mapconcat #'symbol-name '(a b) nil)"#, r#""ab""#),
            (
                r#"(mapconcat #'number-to-string [1 2 3] "-")"#,
                r#""1-2-3""#,
            ),
            (r#"(mapconcat #'char-to-string "abc" ".")"#, r#""a.b.c""#),
            (r#"(mapconcat (lambda (x) nil) '(1 2) "+")"#, r#""+""#),
            (r#"(mapconcat #'symbol-name nil ", ")"#, r#""""#),
        ]);
        let (ctx, env) = editor();
        assert!(failure("(mapconcat #'1+ '(1 2))", &env, &ctx).contains("String"));
    }

    #[test]
    fn plist_get_reads_a_property_and_leaves_a_broken_list_alone() {
        check(&[
            ("(plist-get '(:width 80 :height 24) :height)", "24"),
            ("(plist-get '(:width 80 :height 24) :depth)", "nil"),
            ("(plist-get '(:width 80 :height) :height)", "nil"),
            ("(plist-get 'not-a-list :height)", "nil"),
            (r#"(plist-get '("w" 80 "h" 24) "h" #'equal)"#, "24"),
            (r#"(plist-get (list "h" 24) "h")"#, "nil"),
        ]);
    }

    #[test]
    fn plist_put_returns_a_new_list_with_the_value() {
        check(&[
            (
                "(plist-put '(:width 80) :height 24)",
                "(:width 80 :height 24)",
            ),
            (
                "(plist-put '(:width 80 :height 1) :height 24)",
                "(:width 80 :height 24)",
            ),
            ("(plist-put nil :a 1)", "(:a 1)"),
            ("(let ((p '(:a 1))) (plist-put p :a 2) p)", "(:a 1)"),
            (r#"(plist-put '("a" 1) "a" 2 #'equal)"#, r#"("a" 2)"#),
            // As in Emacs: a key found before the list goes wrong is set.
            ("(plist-put '(:a 1 :b) :a 2)", "(:a 2 :b)"),
        ]);
        let (ctx, env) = editor();
        assert!(failure("(plist-put '(:a 1 :b) :c 2)", &env, &ctx).contains("Property list"));
    }

    #[test]
    fn alist_get_answers_the_value_or_the_default() {
        check(&[
            ("(alist-get 'b '((a . 1) (b . 2)))", "2"),
            ("(alist-get 'c '((a . 1) (b . 2)))", "nil"),
            ("(alist-get 'c '((a . 1)) 'none)", "none"),
            ("(alist-get 'b '(junk (b . 2)))", "2"),
            (r#"(alist-get "b" '(("b" . 2)))"#, "nil"),
            (r#"(alist-get "b" '(("b" . 2)) nil nil #'equal)"#, "2"),
            ("(alist-get 'b '((b . nil)) 'default)", "nil"),
        ]);
    }

    #[test]
    fn nreverse_and_nconc_answer_new_lists() {
        check(&[
            ("(nreverse '(1 2 3))", "(3 2 1)"),
            ("(nreverse [1 2 3])", "[3 2 1]"),
            (r#"(nreverse "abc")"#, r#""cba""#),
            ("(nreverse nil)", "nil"),
            ("(let ((l '(1 2))) (nreverse l) l)", "(1 2)"),
            ("(nconc '(1) '(2) nil '(3 4))", "(1 2 3 4)"),
            ("(nconc '(1) 2)", "(1 . 2)"),
            ("(nconc nil '(1))", "(1)"),
            ("(nconc '(1) nil)", "(1)"),
            ("(nconc)", "nil"),
            ("(nconc nil nil)", "nil"),
        ]);
        let (ctx, env) = editor();
        assert!(failure("(nconc 1 '(2))", &env, &ctx).contains("List"));
    }

    #[test]
    fn delete_and_remove_compare_with_equal_and_delq_and_remq_with_eq() {
        check(&[
            (r#"(delete "b" '("a" "b" "c" "b"))"#, r#"("a" "c")"#),
            (r#"(remove "b" (list "a" "b"))"#, r#"("a")"#),
            (r#"(delete "b" ["a" "b"])"#, r#"["a"]"#),
            (r#"(remove (string-to-char "a") "banana")"#, r#""bnn""#),
            ("(delq 'b '(a b c b))", "(a c)"),
            ("(remq 'b '(a b c b))", "(a c)"),
            (r#"(delq "b" (list "a" "b"))"#, r#"("a" "b")"#),
            ("(delete '(1) '((1) (2)))", "((2))"),
            ("(delq '(1) '((1) (2)))", "((1) (2))"),
            ("(let ((l '(a b))) (delq 'a l) l)", "(a b)"),
            ("(delete 1 nil)", "nil"),
        ]);
        let (ctx, env) = editor();
        assert!(failure("(delq 'a (vector 'a 'b))", &env, &ctx).contains("List"));
    }

    #[test]
    fn number_sequence_counts_as_emacs_does() {
        check(&[
            ("(number-sequence 1 5)", "(1 2 3 4 5)"),
            ("(number-sequence 10 0 -5)", "(10 5 0)"),
            ("(number-sequence 1 2 0.5)", "(1 1.5 2)"),
            ("(number-sequence 1 6 2)", "(1 3 5)"),
            ("(number-sequence 3)", "(3)"),
            ("(number-sequence 3 nil)", "(3)"),
            ("(number-sequence 3 3 0)", "(3)"),
            ("(number-sequence 5 1)", "nil"),
            ("(number-sequence 1 5 -1)", "nil"),
            ("(length (number-sequence 0 1 0.1))", "11"),
        ]);
        let (ctx, env) = editor();
        assert_eq!(
            failure("(number-sequence 1 5 0)", &env, &ctx),
            "args-out-of-range"
        );
        assert!(failure("(number-sequence 'a 5)", &env, &ctx).contains("Number"));
    }

    // ----------------------------------------------------------------
    // Strings
    // ----------------------------------------------------------------

    #[test]
    fn string_search_finds_a_string_as_it_is_in_characters() {
        check(&[
            (r#"(string-search "rs" "main.rs")"#, "5"),
            (r#"(string-search "." "main.rs")"#, "4"),
            (r#"(string-search "x" "main.rs")"#, "nil"),
            (r#"(string-search "a" "€a€a" 2)"#, "3"),
            (r#"(string-search "a" "€a€a")"#, "1"),
            (r#"(string-search "" "abc" 2)"#, "2"),
            (r#"(string-search "A" "abc")"#, "nil"),
            (r#"(string-search "c" "abc" 3)"#, "nil"),
        ]);
        let (ctx, env) = editor();
        assert_eq!(
            failure(r#"(string-search "a" "abc" 4)"#, &env, &ctx),
            "args-out-of-range"
        );
        // The match data is left alone.
        eval_str(r#"(string-match "b" "abc")"#, &env, &ctx).unwrap();
        eval_str(r#"(string-search "c" "abc")"#, &env, &ctx).unwrap();
        assert_eq!(answer("(match-data)", &env, &ctx), "(1 2)");
    }

    #[test]
    fn string_replace_replaces_every_occurrence_from_the_left() {
        check(&[
            (r#"(string-replace "-" "_" "a-b-c")"#, r#""a_b_c""#),
            (r#"(string-replace "aa" "b" "aaa")"#, r#""ba""#),
            (r#"(string-replace "." "" "a.b.")"#, r#""ab""#),
            (r#"(string-replace "x" "y" "abc")"#, r#""abc""#),
        ]);
        let (ctx, env) = editor();
        assert_eq!(
            failure(r#"(string-replace "" "x" "abc")"#, &env, &ctx),
            "wrong-length-argument"
        );
    }

    #[test]
    fn regexp_quote_matches_the_string_and_nothing_else() {
        check(&[
            (r#"(regexp-quote "a.b*")"#, r#""a\\.b\\*""#),
            (r#"(string-match (regexp-quote "a.b") "axb a.b")"#, "4"),
            (r#"(regexp-quote "plain")"#, r#""plain""#),
        ]);
    }

    #[test]
    fn replace_regexp_in_string_expands_the_replacement() {
        check(&[
            (
                r#"(replace-regexp-in-string "[0-9]+" "<\\&>" "a1b22")"#,
                r#""a<1>b<22>""#,
            ),
            (
                r#"(replace-regexp-in-string "(a)(b)?" "\\2\\1" "ab a")"#,
                r#""ba a""#,
            ),
            (
                r#"(replace-regexp-in-string "-" "\\\\" "a-b")"#,
                r#""a\\b""#,
            ),
            (
                r#"(replace-regexp-in-string "-" "\\&" "a-b" nil t)"#,
                r#""a\\&b""#,
            ),
            (r#"(replace-regexp-in-string "x" "y" "abc")"#, r#""abc""#),
            (r#"(replace-regexp-in-string "" "-" "ab")"#, r#""-a-b""#),
            (
                r#"(replace-regexp-in-string "^" "> " "a\nb")"#,
                r#""> a\nb""#,
            ),
            (
                r#"(replace-regexp-in-string "a(b)c" "X" "abc abc" nil nil 1)"#,
                r#""aXc aXc""#,
            ),
            (
                r#"(replace-regexp-in-string "a" "b" "aaa" nil nil nil 1)"#,
                r#""bb""#,
            ),
            (r#"(replace-regexp-in-string "é" "e" "café")"#, r#""cafe""#),
        ]);
        let (ctx, env) = editor();
        assert!(
            failure(r#"(replace-regexp-in-string "a" "\\q" "a")"#, &env, &ctx)
                .contains("Invalid use")
        );
        assert_eq!(
            failure(r#"(replace-regexp-in-string "(" "x" "a")"#, &env, &ctx),
            "invalid-regexp"
        );
        assert_eq!(
            failure(
                r#"(replace-regexp-in-string "a" "x" "abc" nil nil 3)"#,
                &env,
                &ctx
            ),
            "args-out-of-range"
        );
    }

    #[test]
    fn replace_regexp_in_string_calls_a_function_on_each_match() {
        check(&[
            (
                r#"(replace-regexp-in-string "[0-9]+" (lambda (m) (number-to-string (* 2 (string-to-number m)))) "a1b22")"#,
                r#""a2b44""#,
            ),
            // The match data is set on the text matched.
            (
                r#"(replace-regexp-in-string "<([a-z]+)>" (lambda (m) (upcase (match-string 1 m))) "a <b> <cd>")"#,
                r#""a B CD""#,
            ),
            (
                r#"(replace-regexp-in-string "x" (lambda (m) "\\&\\&") "axb")"#,
                r#""axxb""#,
            ),
        ]);
        let (ctx, env) = editor();
        // And the caller's is put back.
        eval_str(r#"(string-match "c" "abc")"#, &env, &ctx).unwrap();
        eval_str(
            r#"(replace-regexp-in-string "b" (lambda (m) (match-string 0 m)) "abc")"#,
            &env,
            &ctx,
        )
        .unwrap();
        assert_eq!(answer("(match-data)", &env, &ctx), "(2 3)");
        assert!(
            failure(r#"(replace-regexp-in-string "a" 1 "a")"#, &env, &ctx).contains("function")
        );
    }

    #[test]
    fn the_case_of_a_replacement_follows_the_text_it_replaces() {
        check(&[
            (
                r#"(replace-regexp-in-string "[Ff][Oo][Oo]" "bar" "FOO foo Foo")"#,
                r#""BAR bar Bar""#,
            ),
            (
                r#"(replace-regexp-in-string "[Ff][Oo][Oo]" "bar" "FOO foo Foo" t)"#,
                r#""bar bar bar""#,
            ),
            // A single capital: capitals, as Emacs makes them.
            (
                r#"(replace-regexp-in-string "[A-Z]" "x" "aBc")"#,
                r#""aXc""#,
            ),
            (
                r#"(replace-regexp-in-string "[A-Za-z ]+" "new text" "Two Words")"#,
                r#""New Text""#,
            ),
            (
                r#"(replace-regexp-in-string "[A-Za-z ]+" "new text" "Two words")"#,
                r#""new text""#,
            ),
            (r#"(replace-regexp-in-string "[0-9]+" "x" "12")"#, r#""x""#),
        ]);
    }

    // ----------------------------------------------------------------
    // fboundp and the macros
    // ----------------------------------------------------------------

    #[test]
    fn fboundp_answers_for_functions_macros_and_special_forms() {
        check(&[
            ("(fboundp 'car)", "t"),
            ("(fboundp 'mapconcat)", "t"),
            (
                "(progn (defun sequences--f () 1) (fboundp 'sequences--f))",
                "t",
            ),
            ("(fboundp 'push)", "t"),
            ("(fboundp 'if)", "t"),
            ("(fboundp 'condition-case)", "t"),
            ("(fboundp 'sequences--nothing)", "nil"),
            ("(fboundp nil)", "nil"),
        ]);
        let (ctx, env) = editor();
        assert!(failure(r#"(fboundp "car")"#, &env, &ctx).contains("Symbol"));
    }

    #[test]
    fn the_special_forms_fboundp_knows_are_neither_functions_nor_macros() {
        // A name taken off the interpreter's list of special forms, or made a
        // function, shows here.
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        for name in [
            "and",
            "catch",
            "cond",
            "defkernel",
            "defun",
            "defvar",
            "dolist",
            "if",
            "lambda",
            "let",
            "let*",
            "or",
            "prog1",
            "progn",
            "quote",
            "setq",
            "unwind-protect",
            "when",
            "while",
        ] {
            assert!(env.get_function(name).is_none(), "{name} is a function");
            assert!(env.get_macro(name).is_none(), "{name} is a macro");
            assert_eq!(
                answer(&format!("(fboundp '{name})"), &env, &ctx),
                "t",
                "{name}"
            );
        }
    }

    #[test]
    fn push_pop_incf_and_decf_change_a_variable() {
        check(&[
            ("(let ((l '(2))) (push 1 l) l)", "(1 2)"),
            ("(let ((l nil)) (push 'a l))", "(a)"),
            ("(let ((l '(1 2))) (list (pop l) l))", "(1 (2))"),
            ("(let ((l nil)) (list (pop l) l))", "(nil nil)"),
            ("(let ((n 1)) (incf n) n)", "2"),
            ("(let ((n 1)) (incf n 10))", "11"),
            ("(let ((n 5) (d 2)) (decf n d) n)", "3"),
            ("(let ((n 5)) (decf n))", "4"),
            (
                "(let ((seen nil) (i 0)) (while (< i 3) (push i seen) (incf i)) seen)",
                "(2 1 0)",
            ),
        ]);
        let (ctx, env) = editor();
        assert_eq!(
            failure("(let ((l '(1))) (push 0 (car l)))", &env, &ctx),
            "wrong-type-argument"
        );
        assert_eq!(failure("(pop (cdr x))", &env, &ctx), "wrong-type-argument");
    }
}
