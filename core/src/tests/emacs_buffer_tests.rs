//! The functions on buffers, lines and columns of Emacs Lisp: buffer-name,
//! get-buffer, get-buffer-create, erase-buffer, count-lines,
//! line-number-at-pos, move-to-column, indent-to and
//! buffer-substring-no-properties. The answers are Emacs 29's, positions
//! counted from 0 as they are here, but where the manual says they differ.
//!
//! Design: `doc/architettura-editor.typ, <primitive-buffer>`.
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

    /// Runs each source in a buffer holding TEXT, one after another, and
    /// compares what it answers; an error answers as `condition-case` sees
    /// it, the condition and its data.
    fn check(text: &str, cases: &[(&str, &str)]) {
        let (ctx, env) = editor(text);
        for (src, expected) in cases {
            let caught = format!("(condition-case e (progn {src}) (error e))");
            assert_eq!(answer(&caught, &env, &ctx), *expected, "{src}");
        }
    }

    #[test]
    fn count_lines_counts_an_unfinished_last_line() {
        check(
            "a\nb",
            &[
                ("(count-lines 0 0)", "0"),
                ("(count-lines 1 1)", "0"),
                ("(count-lines 0 1)", "1"),
                ("(count-lines 0 2)", "1"),
                ("(count-lines 0 3)", "2"),
                ("(count-lines 3 0)", "2"),
                ("(count-lines 1 2)", "1"),
                ("(count-lines 2 3)", "1"),
                ("(count-lines 1 3)", "2"),
                ("(count-lines 0 3 t)", "2"),
                ("(count-lines -1 3)", "(args-out-of-range -1 3)"),
                ("(count-lines 0 8)", "(args-out-of-range 0 8)"),
                ("(count-lines 0)", "(wrong-number-of-arguments 2 1)"),
                ("(count-lines 'a 1)", "(wrong-type-argument \"Number\" a)"),
                ("(narrow-to-region 2 3) (count-lines 0 3)", "2"),
            ],
        );
        check(
            "\n\n",
            &[
                ("(count-lines 0 2)", "2"),
                ("(count-lines 0 1)", "1"),
                ("(count-lines 1 2)", "1"),
            ],
        );
    }

    #[test]
    fn line_number_at_pos_counts_from_the_narrowed_start() {
        check(
            "a\nb",
            &[
                ("(line-number-at-pos 0)", "1"),
                ("(line-number-at-pos 1)", "1"),
                ("(line-number-at-pos 2)", "2"),
                ("(line-number-at-pos 3)", "2"),
                ("(line-number-at-pos)", "1"),
                ("(goto-char 3) (line-number-at-pos)", "2"),
                ("(line-number-at-pos nil t)", "2"),
                ("(line-number-at-pos 8)", "(args-out-of-range 8 0 3)"),
                ("(line-number-at-pos -1)", "(args-out-of-range -1 0 3)"),
                ("(narrow-to-region 2 3) (line-number-at-pos 2)", "1"),
                ("(line-number-at-pos 2 t)", "2"),
                ("(line-number-at-pos 0)", "1"),
                ("(line-number-at-pos 0 t)", "1"),
            ],
        );
    }

    #[test]
    fn line_number_at_pos_takes_a_position_past_the_narrowed_end_as_that_end() {
        check(
            "a\nb\nc",
            &[
                ("(narrow-to-region 0 2) (line-number-at-pos 4)", "2"),
                ("(line-number-at-pos 2 t)", "2"),
            ],
        );
    }

    #[test]
    fn move_to_column_stops_at_the_end_unless_forced() {
        check(
            "abc\nde",
            &[
                ("(list (move-to-column 2) (point))", "(2 2)"),
                ("(goto-char 0) (list (move-to-column 9) (point))", "(3 3)"),
                ("(goto-char 4) (list (move-to-column 1) (point))", "(1 5)"),
                ("(goto-char 6) (list (move-to-column 0) (point))", "(0 4)"),
                (
                    "(goto-char 0) (list (move-to-column 6 t) (point) (buffer-string))",
                    "(6 6 \"abc   \\nde\")",
                ),
                (
                    "(goto-char 0) (list (move-to-column 8 'x) (point) (buffer-string))",
                    "(6 6 \"abc   \\nde\")",
                ),
                (
                    "(move-to-column -1)",
                    "(wrong-type-argument \"Natural number\" -1)",
                ),
                (
                    "(move-to-column 1.5)",
                    "(wrong-type-argument \"Natural number\" 1.5)",
                ),
                ("(goto-char 0) (list (move-to-column 0) (point))", "(0 0)"),
                (
                    "(goto-char (point-max)) (list (move-to-column 4 t) (point) (buffer-string))",
                    "(4 11 \"abc   \\nde  \")",
                ),
                (
                    "(list (move-to-column 2 'x) (point) (buffer-string))",
                    "(2 9 \"abc   \\nde  \")",
                ),
                ("(list (move-to-column 2000000) (point))", "(4 11)"),
                ("(move-to-column 2000000 t)", "(args-out-of-range 2000000)"),
                (
                    "(set-buffer-read-only t) (list (move-to-column 9 t) (point) (buffer-size))",
                    "(4 11 11)",
                ),
            ],
        );
    }

    #[test]
    fn indent_to_answers_the_column_it_asks_for() {
        check(
            "ab",
            &[
                (
                    "(goto-char 2) (list (indent-to 5) (point) (buffer-string))",
                    "(5 5 \"ab   \")",
                ),
                (
                    "(list (indent-to 3) (point) (buffer-string))",
                    "(5 5 \"ab   \")",
                ),
                (
                    "(list (indent-to 3 2) (point) (buffer-string))",
                    "(7 7 \"ab     \")",
                ),
                (
                    "(list (indent-to 8 nil) (point) (buffer-string))",
                    "(8 8 \"ab      \")",
                ),
                ("(indent-to -1)", "8"),
                ("(indent-to 2.5)", "(wrong-type-argument \"Integer\" 2.5)"),
                ("(indent-to 4 0.5)", "(wrong-type-argument \"Integer\" 0.5)"),
                ("(indent-to 7 -3)", "7"),
                ("(buffer-string)", "\"ab      \""),
                ("(indent-to 2000000)", "(args-out-of-range 2000000)"),
                (
                    "(goto-char 0) (list (indent-to 1) (buffer-string))",
                    "(1 \" ab      \")",
                ),
                (
                    "(set-buffer-read-only t) (list (indent-to 9) (buffer-size))",
                    "(nil 9)",
                ),
            ],
        );
    }

    #[test]
    fn buffers_are_found_and_made_by_name() {
        let (ctx, env) = editor("hello");
        let current = answer("(current-buffer)", &env, &ctx);
        check(
            "hello",
            &[
                ("(buffer-substring-no-properties 1 3)", "\"el\""),
                ("(buffer-substring-no-properties 3 1)", "\"el\""),
                ("(equal (buffer-name) (current-buffer))", "t"),
                ("(equal (buffer-name nil) (current-buffer))", "t"),
                ("(buffer-name (get-buffer-create \"x1\"))", "\"x1\""),
                ("(equal (current-buffer) \"x1\")", "nil"),
                ("(major-mode \"x1\")", "fundamental-mode"),
                ("(get-buffer-create \"x1\")", "\"x1\""),
                ("(get-buffer \"nope\")", "nil"),
                ("(buffer-name \"nope\")", "nil"),
                ("(get-buffer \"x1\")", "\"x1\""),
                (
                    "(get-buffer-create \"\")",
                    "(error \"Empty string for buffer name is not allowed\")",
                ),
                ("(get-buffer 'x1)", "(wrong-type-argument \"String\" x1)"),
                (
                    "(get-buffer-create 'x1)",
                    "(wrong-type-argument \"String\" x1)",
                ),
                ("(buffer-name 'x1)", "(wrong-type-argument \"String\" x1)"),
                ("(buffer-name \"x1\" 1)", "(wrong-number-of-arguments 1 2)"),
                (
                    "(get-buffer-create \"x2\") (kill-buffer \"x2\") (buffer-name \"x2\")",
                    "nil",
                ),
            ],
        );
        assert_eq!(answer("(buffer-name)", &env, &ctx), current);
    }

    #[test]
    fn erase_buffer_widens_first() {
        check(
            "abc",
            &[
                (
                    "(narrow-to-region 1 2) (erase-buffer) \
                     (list (buffer-string) (point-min) (point-max) (buffer-size))",
                    "(\"\" 0 0 0)",
                ),
                (
                    "(insert \"abc\") (set-buffer-read-only t) (erase-buffer) (buffer-size)",
                    "3",
                ),
            ],
        );
        let (ctx, _env) = editor("");
        assert_eq!(ctx.with_current_buffer(|b| b.text.len()), 0);
    }
}
