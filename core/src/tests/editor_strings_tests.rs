//! The functions on strings and characters of Emacs Lisp that want the
//! editor: `string-trim` and its two halves with Emacs's regexps,
//! `truncate-string-to-width` in columns of the screen, `char-equal` as
//! `case-fold-search` says, and `looking-at-p`, and the helpers of the
//! modules made of them. The answers are Emacs 29's, but where the manual
//! says they differ.
//!
//! Design: `doc/architettura-editor.typ, <liste-stringhe>`.
#[cfg(test)]
mod tests {
    use crate::buffer::{BufferTrait, gap_buffer::GapBuffer};
    use crate::editor::{EditorState, create_global_env};
    use risp::{Env, LispExp, Parser, eval, write_readable};
    use std::sync::Arc;

    type Ctx = EditorState<GapBuffer>;

    /// Returns an editor whose current buffer holds TEXT, point at 0.
    fn editor(text: &str) -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        ctx.with_current_buffer_mut(|b| b.text = GapBuffer::from(text));
        (ctx, env)
    }

    /// Runs SRC and returns its answer as Lisp prints it.
    fn answer(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> String {
        let ast = Parser::new(&format!("(progn {src})"))
            .next()
            .expect("test source must parse");
        let value: LispExp<Ctx> =
            eval(&ast, env.clone(), ctx).unwrap_or_else(|why| panic!("evaluating {src}: {why:?}"));
        write_readable(&value).expect("a value that prints")
    }

    /// Returns the condition SRC signals, as `condition-case` sees it.
    fn condition(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> String {
        answer(
            &format!("(condition-case e {src} (error (car e)))"),
            env,
            ctx,
        )
    }

    fn check(cases: &[(&str, &str)]) {
        let (ctx, env) = editor("");
        for (src, expected) in cases {
            assert_eq!(answer(src, &env, &ctx), *expected, "{src}");
        }
    }

    fn check_conditions(cases: &[(&str, &str)]) {
        let (ctx, env) = editor("");
        for (src, expected) in cases {
            assert_eq!(condition(src, &env, &ctx), *expected, "{src}");
        }
    }

    #[test]
    fn string_trim_takes_off_what_the_regexps_match() {
        check(&[
            (r#"(string-trim "xxabxx" "x+" "x+")"#, r#""ab""#),
            (r#"(string-trim "xxabxx" "x" "x")"#, r#""xabx""#),
            (r#"(string-trim-left "aaab" "a")"#, r#""aab""#),
            (r#"(string-trim-left "aaab" "a+")"#, r#""b""#),
            (r#"(string-trim-left "a b c" ".* ")"#, r#""c""#),
            (r#"(string-trim-right "abbb" "b+")"#, r#""a""#),
            (r#"(string-trim-right "abbb" "b")"#, r#""abb""#),
            // From the first place a match that reaches the end starts.
            (r#"(string-trim-right "abab" "ab")"#, r#""ab""#),
            (r#"(string-trim-right "aXbXc" "X.*")"#, r#""a""#),
            (r#"(string-trim-right "abc" "c*")"#, r#""ab""#),
            (r#"(string-trim-right "città" "à")"#, r#""citt""#),
            (r#"(string-trim-left "abc" "")"#, r#""abc""#),
            (r#"(string-trim-right "abc" "")"#, r#""abc""#),
            // The end is trimmed first, then the start of what is left.
            (r#"(string-trim "  a  " nil "a? *")"#, r#""""#),
            (r#"(string-trim "  xx  " "x")"#, r#""  xx""#),
            (r#"(string-trim "ab" "ab" "b")"#, r#""a""#),
        ]);
    }

    #[test]
    fn string_trim_without_a_regexp_is_the_interpreters() {
        check(&[
            (r#"(string-trim "  a b \n")"#, r#""a b""#),
            (r#"(string-trim-left "  a b  ")"#, r#""a b  ""#),
            (r#"(string-trim-right "  a b  " nil)"#, r#""  a b""#),
            (r#"(string-trim "\t a \t" nil nil)"#, r#""a""#),
        ]);
    }

    #[test]
    fn string_trim_refuses_what_is_not_a_string_or_a_regexp() {
        check_conditions(&[
            ("(string-trim 'abc)", "wrong-type-argument"),
            (r#"(string-trim "abc" 'b)"#, "wrong-type-argument"),
            (r#"(string-trim-left "abc" "[")"#, "invalid-regexp"),
            (r#"(string-trim-right "abc" "(")"#, "invalid-regexp"),
            ("(string-trim)", "wrong-number-of-arguments"),
            (
                r#"(string-trim-left "a" nil nil)"#,
                "wrong-number-of-arguments",
            ),
            (
                r#"(string-trim "a" nil nil nil)"#,
                "wrong-number-of-arguments",
            ),
        ]);
    }

    #[test]
    fn truncate_string_to_width_counts_columns_of_the_screen() {
        check(&[
            (r#"(truncate-string-to-width "abcdef" 3)"#, r#""abc""#),
            (r#"(truncate-string-to-width "abcdef" 3 1)"#, r#""bc""#),
            (r#"(truncate-string-to-width "abcdef" 10)"#, r#""abcdef""#),
            (
                r#"(truncate-string-to-width "abcdef" 10 nil 46)"#,
                r#""abcdef....""#,
            ),
            (
                r#"(truncate-string-to-width "abcdef" 10 2 46)"#,
                r#""cdef....""#,
            ),
            (r#"(truncate-string-to-width "日本語" 3)"#, r#""日""#),
            (
                r#"(truncate-string-to-width "日本語" 3 nil 120)"#,
                r#""日x""#,
            ),
            (r#"(truncate-string-to-width "日本語" 3 1)"#, r#""""#),
            (r#"(truncate-string-to-width "日本語" 4 1 120)"#, r#""x本""#),
            (r#"(truncate-string-to-width "abcdef" 2 4)"#, r#""""#),
            (r#"(truncate-string-to-width "abcdef" 0)"#, r#""""#),
            (r#"(truncate-string-to-width "abc" -1)"#, r#""""#),
            (r#"(truncate-string-to-width "abc" 2.0)"#, r#""ab""#),
            (r#"(truncate-string-to-width "abc" 2 -1)"#, r#""ab""#),
            (r#"(truncate-string-to-width "" 3 nil 120)"#, r#""xxx""#),
            // Past the end of STR, PADDING fills END-COLUMN columns, as in
            // Emacs, and not the columns from START-COLUMN.
            (r#"(truncate-string-to-width "ab" 5 3 120)"#, r#""xxxxx""#),
            (r#"(truncate-string-to-width "ab" 5 3)"#, r#""""#),
        ]);
    }

    #[test]
    fn truncate_string_to_width_ends_a_cut_string_with_the_ellipsis() {
        check(&[
            (
                r#"(truncate-string-to-width "abcdef" 4 nil nil "…")"#,
                r#""abc…""#,
            ),
            (
                r#"(truncate-string-to-width "abcdef" 4 nil nil "..")"#,
                r#""ab..""#,
            ),
            (
                r#"(truncate-string-to-width "abc" 4 nil nil "…")"#,
                r#""abc""#,
            ),
            (
                r#"(truncate-string-to-width "abcd" 4 nil nil "…")"#,
                r#""abcd""#,
            ),
            (
                r#"(truncate-string-to-width "abcdef" 6 nil nil "…")"#,
                r#""abcdef""#,
            ),
            (
                r#"(truncate-string-to-width "abcdef" 5 nil 120 "…")"#,
                r#""abcd…""#,
            ),
            (
                r#"(truncate-string-to-width "日本語" 5 nil nil "…")"#,
                r#""日本…""#,
            ),
            (
                r#"(truncate-string-to-width "日本語" 4 nil 120 "…")"#,
                r#""日x…""#,
            ),
            (
                r#"(truncate-string-to-width "日本語" 4 nil nil "…")"#,
                r#""日…""#,
            ),
            (
                r#"(truncate-string-to-width "abcdef" 2 4 nil "…")"#,
                r#""…""#,
            ),
            (
                r#"(truncate-string-to-width "abcdef" 4 2 nil "…")"#,
                r#""c…""#,
            ),
            (
                r#"(truncate-string-to-width "abcdef" 3 nil nil "...")"#,
                r#""...""#,
            ),
            (r#"(truncate-string-to-width "ab" 1 nil nil "…")"#, r#""…""#),
            // No ellipsis for a STR no wider than it.
            (
                r#"(truncate-string-to-width "abc" 2 nil nil "...")"#,
                r#""ab""#,
            ),
            (
                r#"(truncate-string-to-width "abcd" 2 nil nil "....")"#,
                r#""ab""#,
            ),
            // Any other ELLIPSIS is "…", which the screen can show.
            (
                r#"(truncate-string-to-width "abcdef" 4 nil nil t)"#,
                r#""abc…""#,
            ),
            // An ellipsis wider than END-COLUMN: Emacs 29 answers
            // "abcdef...", all of STR; this the ellipsis alone.
            (
                r#"(truncate-string-to-width "abcdef" 2 nil nil "...")"#,
                r#""...""#,
            ),
            // There are no text properties: the sixth argument changes
            // nothing in what the string holds.
            (
                r#"(truncate-string-to-width "abcdef" 3 nil nil nil t)"#,
                r#""abc""#,
            ),
        ]);
    }

    #[test]
    fn truncate_string_to_width_refuses_what_it_cannot_read() {
        check_conditions(&[
            ("(truncate-string-to-width 'abc 2)", "wrong-type-argument"),
            (
                r#"(truncate-string-to-width "abc" "2")"#,
                "wrong-type-argument",
            ),
            (
                r#"(truncate-string-to-width "abc" 2 "1")"#,
                "wrong-type-argument",
            ),
            (
                r#"(truncate-string-to-width "abc" 2 nil "x")"#,
                "wrong-type-argument",
            ),
            (
                r#"(truncate-string-to-width "abc")"#,
                "wrong-number-of-arguments",
            ),
            (
                r#"(truncate-string-to-width "abc" 1e9 nil 120)"#,
                "args-out-of-range",
            ),
        ]);
    }

    #[test]
    fn char_equal_follows_case_fold_search() {
        check(&[
            ("(char-equal 97 97)", "t"),
            ("(char-equal 97 98)", "nil"),
            ("(char-equal 97 65)", "t"),
            ("(let ((case-fold-search nil)) (char-equal 97 65))", "nil"),
            ("(let ((case-fold-search nil)) (char-equal 97 97))", "t"),
            // ß and ẞ, é and É, ǅ with ǆ and Ǆ, the Kelvin sign and k.
            ("(char-equal 223 7838)", "t"),
            ("(char-equal 233 201)", "t"),
            ("(char-equal 453 454)", "t"),
            ("(char-equal 453 452)", "t"),
            ("(char-equal 8490 107)", "t"),
            // I and dotless ı, İ and i, ς and Σ: not the same lower case.
            ("(char-equal 73 305)", "nil"),
            ("(char-equal 304 105)", "nil"),
            ("(char-equal 962 931)", "nil"),
            ("(char-equal 963 931)", "t"),
        ]);
        check_conditions(&[
            (r#"(char-equal 97 "a")"#, "wrong-type-argument"),
            ("(char-equal -1 -1)", "wrong-type-argument"),
            ("(char-equal 97)", "wrong-number-of-arguments"),
        ]);
    }

    /// The helpers two modules keep are one call each now: blanks that are
    /// spaces or tabs, and a space after a name as wide as its column.
    #[test]
    fn the_helpers_the_modules_keep_call_the_standard_functions() {
        let (ctx, env) = editor("");
        for source in [
            include_str!("../../lisp/base/commands.lisp"),
            include_str!("../../lisp/base/debug.lisp"),
            include_str!("../../lisp/base/indent.lisp"),
            include_str!("../../lisp/features/remote.lisp"),
        ] {
            answer(&format!("{source} nil"), &env, &ctx);
        }
        for (src, expected) in [
            ("(prog-indent--trim \"\t a b \t\")", r#""a b""#),
            ("(prog-indent--trim \" \t \")", r#""""#),
            (r#"(remote-list--pad "abc" 5)"#, r#""abc  ""#),
            (r#"(remote-list--pad "abcde" 5)"#, r#""abcde ""#),
            (r#"(remote-list--pad "日本" 3)"#, r#""日本 ""#),
        ] {
            assert_eq!(answer(src, &env, &ctx), expected, "{src}");
        }
    }

    #[test]
    fn looking_at_p_leaves_the_match_data_alone() {
        let (ctx, env) = editor("abc");
        assert_eq!(answer(r#"(string-match "(b)" "abc")"#, &env, &ctx), "1");
        assert_eq!(answer(r#"(looking-at-p "ab")"#, &env, &ctx), "t");
        assert_eq!(answer(r#"(looking-at-p "b")"#, &env, &ctx), "nil");
        assert_eq!(answer("(match-beginning 1)", &env, &ctx), "1");
        assert_eq!(ctx.with_current_buffer(|b| b.text.cursor_pos_1d()), 0);
        assert_eq!(
            condition(r#"(looking-at-p "ab" t)"#, &env, &ctx),
            "wrong-number-of-arguments"
        );
        assert_eq!(
            condition(r#"(looking-at-p "[")"#, &env, &ctx),
            "invalid-regexp"
        );
    }
}
