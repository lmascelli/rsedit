//! The scanner of balanced expressions, driven by tables built in Rust, as a
//! function from text, table and offset to offsets: that it counts a delimiter
//! only where it reads code, in strings, comments, unbalanced text and from
//! wherever a motion starts. Then that a mode can say all this from Lisp.
//!
//! Design: `doc/architettura-editor.typ, <scanner>`.
#[cfg(test)]
mod tests {
    use crate::buffer::gap_buffer::GapBuffer;
    use crate::editor::{EditorState, create_global_env};
    use crate::modes::sexp::{self, Context};
    use crate::modes::{CommentStyle, SyntaxClass, SyntaxTable};
    use risp::{Env, EvalError, LispExp, Parser, eval};
    use std::sync::Arc;

    // -----------------------------------------------------------------------
    // Two tables, as two real modes would declare them
    // -----------------------------------------------------------------------

    fn lisp_table() -> SyntaxTable {
        let mut table = SyntaxTable::default();
        table.set_pairs("()[]");
        for c in "'`,#".chars() {
            table.set_class(c, SyntaxClass::Prefix);
        }
        for c in "-*+<>=?!".chars() {
            table.set_class(c, SyntaxClass::Symbol);
        }
        table.set_comments(vec![CommentStyle::Line { opener: ";".into() }]);
        table
    }

    fn rust_table() -> SyntaxTable {
        let mut table = SyntaxTable::default();
        table.set_pairs("()[]{}");
        // Punctuation, not a quote: `'a'` is a character and `&'a str` is a
        // lifetime, and no per-character table can tell them apart. Called a
        // string quote, every lifetime in the file would open one.
        table.set_class('\'', SyntaxClass::Punctuation);
        table.set_comments(vec![
            CommentStyle::Line {
                opener: "//".into(),
            },
            CommentStyle::Block {
                opener: "/*".into(),
                closer: "*/".into(),
                nestable: true,
            },
        ]);
        table
    }

    fn text(source: &str) -> GapBuffer {
        GapBuffer::from(source)
    }

    fn forward(table: &SyntaxTable, source: &str, from: usize) -> usize {
        sexp::forward(&text(source), table, None, from, 1)
    }

    fn backward(table: &SyntaxTable, source: &str, from: usize) -> usize {
        sexp::backward(&text(source), table, from, 1)
    }

    fn context(table: &SyntaxTable, source: &str, at: usize) -> Context {
        sexp::context_at(&text(source), table, None, at)
    }

    /// The text `enclosing` picks out, which reads far better in a failure
    /// than a pair of offsets.
    fn enclosing(table: &SyntaxTable, source: &str, at: usize) -> Option<String> {
        sexp::enclosing(&text(source), table, None, at).map(|found| {
            source
                .chars()
                .skip(found.start)
                .take(found.end - found.start)
                .collect()
        })
    }

    // -----------------------------------------------------------------------
    // What one expression is
    // -----------------------------------------------------------------------

    #[test]
    fn the_table_answers_for_every_character_as_a_map_of_its_changes_would() {
        // ASCII is answered from an array and two bitsets, the rest from a
        // map and two sets: a model that keeps only a map must agree with it
        // after every kind of change, ASCII and not, set and overwritten.
        use crate::modes::StringStyle;
        use std::collections::{HashMap, HashSet};
        let mut table = SyntaxTable::default();
        let mut model: HashMap<char, SyntaxClass> = HashMap::from([
            ('(', SyntaxClass::Open(')')),
            (')', SyntaxClass::Close('(')),
            ('[', SyntaxClass::Open(']')),
            (']', SyntaxClass::Close('[')),
            ('{', SyntaxClass::Open('}')),
            ('}', SyntaxClass::Close('{')),
            ('"', SyntaxClass::StringQuote),
            ('\\', SyntaxClass::Escape),
        ]);
        let unlisted = |c: char| {
            if c.is_alphanumeric() || c == '_' {
                SyntaxClass::Symbol
            } else {
                SyntaxClass::Punctuation
            }
        };
        let probes: Vec<char> = (0..0x3000)
            .chain([0x1f600, 0x10ffff])
            .filter_map(char::from_u32)
            .collect();
        let check = |table: &SyntaxTable, model: &HashMap<char, SyntaxClass>, step: &str| {
            for &c in &probes {
                let expected = model.get(&c).copied().unwrap_or_else(|| unlisted(c));
                assert_eq!(table.class_of(c), expected, "{c:?} after {step}");
            }
        };
        check(&table, &model, "nothing");
        table.set_pairs("<>\u{ab}\u{bb}");
        model.extend([
            ('<', SyntaxClass::Open('>')),
            ('>', SyntaxClass::Close('<')),
            ('\u{ab}', SyntaxClass::Open('\u{bb}')),
            ('\u{bb}', SyntaxClass::Close('\u{ab}')),
        ]);
        check(&table, &model, "pairs");
        for (c, class) in [
            ('\'', SyntaxClass::Prefix),
            ('a', SyntaxClass::Punctuation),
            ('(', SyntaxClass::Symbol),
            ('\u{e9}', SyntaxClass::Punctuation),
            ('\u{7f}', SyntaxClass::Symbol),
            ('\0', SyntaxClass::Escape),
            ('\u{1f600}', SyntaxClass::StringQuote),
        ] {
            table.set_class(c, class);
            model.insert(c, class);
        }
        check(&table, &model, "classes");
        let comments = ["//", "#", "\u{2014}x", "\u{7f}"];
        table.set_comments(
            comments
                .iter()
                .map(|opener| CommentStyle::Line {
                    opener: opener.to_string(),
                })
                .collect(),
        );
        let strings = ["r#\"", "\u{201c}", "'''"];
        table.set_strings(
            strings
                .iter()
                .map(|opener| StringStyle {
                    opener: opener.to_string(),
                    closer: opener.to_string(),
                    escaped: false,
                })
                .collect(),
        );
        let firsts = |openers: &[&str]| -> HashSet<char> {
            openers.iter().filter_map(|o| o.chars().next()).collect()
        };
        let (comment_firsts, string_firsts) = (firsts(&comments), firsts(&strings));
        for &c in &probes {
            assert_eq!(
                table.may_start_comment(c),
                comment_firsts.contains(&c),
                "{c:?}"
            );
            assert_eq!(
                table.could_begin_string(c),
                string_firsts.contains(&c),
                "{c:?}"
            );
        }
        // Set again, the starts are replaced, not added to.
        table.set_comments(vec![CommentStyle::Line { opener: ";".into() }]);
        assert!(table.may_start_comment(';') && !table.may_start_comment('/'));
        assert!(!table.may_start_comment('\u{2014}'));
    }

    #[test]
    fn an_atom_is_an_expression() {
        let table = lisp_table();
        assert_eq!(forward(&table, "foo bar", 0), 3);
        assert_eq!(forward(&table, "foo bar", 3), 7);
    }

    #[test]
    fn a_list_is_one_expression_however_deep() {
        let table = lisp_table();
        assert_eq!(forward(&table, "(a (b (c))) after", 0), 11);
    }

    #[test]
    fn a_string_is_one_expression() {
        let table = lisp_table();
        assert_eq!(forward(&table, "\"a b c\" after", 0), 7);
    }

    #[test]
    fn a_list_spanning_lines_is_still_one_expression() {
        let table = lisp_table();
        assert_eq!(forward(&table, "(defun f ()\n  (g))\nafter", 0), 18);
    }

    #[test]
    fn a_quote_belongs_to_what_it_quotes() {
        let table = lisp_table();
        assert_eq!(forward(&table, "'foo bar", 0), 4);
        assert_eq!(backward(&table, "'(a b) x", 6), 0);
        assert_eq!(backward(&table, "`,x", 3), 0, "a run of prefixes is one");
    }

    #[test]
    fn a_quote_detached_by_a_space_is_not_part_of_the_next_expression() {
        let table = lisp_table();
        assert_eq!(backward(&table, "' foo", 5), 2);
    }

    // -----------------------------------------------------------------------
    // The part a paren count gets wrong
    // -----------------------------------------------------------------------

    #[test]
    fn a_parenthesis_in_a_string_is_text() {
        let table = lisp_table();
        assert_eq!(
            forward(&table, "(message \"close it with )\") after", 0),
            27,
            "the list ends at its own closing paren, not the one in the string"
        );
    }

    #[test]
    fn a_parenthesis_in_a_line_comment_is_text() {
        let table = lisp_table();
        assert_eq!(forward(&table, "(a ; ) not the end\n b) after", 0), 22);
    }

    #[test]
    fn an_escaped_quote_does_not_end_a_string() {
        let table = lisp_table();
        assert_eq!(forward(&table, "\"say \\\" hi\" after", 0), 11);
    }

    #[test]
    fn a_comment_character_inside_a_string_starts_nothing() {
        let table = lisp_table();
        assert_eq!(forward(&table, "(a \"; not a comment\" b) after", 0), 23);
    }

    #[test]
    fn a_string_quote_inside_a_comment_opens_nothing() {
        // The other direction, and the one that hangs a scanner rather than
        // merely misplacing the cursor: an unterminated string swallows the
        // rest of the file.
        let table = lisp_table();
        assert_eq!(forward(&table, "(a ; \" unbalanced\n b) after", 0), 21);
    }

    #[test]
    fn a_backslash_in_a_comment_is_not_an_escape() {
        // Escapes are honoured in strings only. Treating this one as an escape
        // would consume the newline and run the comment into the next line.
        let table = lisp_table();
        assert_eq!(forward(&table, "(a ; ends here \\\n b) after", 0), 20);
    }

    // -----------------------------------------------------------------------
    // Rust: two comment styles, nesting, and the apostrophe
    // -----------------------------------------------------------------------

    #[test]
    fn a_line_comment_needs_both_its_characters() {
        let table = rust_table();
        // A single `/` is division, not a comment; only `//` opens one.
        assert_eq!(forward(&table, "(a / b) rest", 0), 7);
        assert_eq!(forward(&table, "(a // ) not the end\n b) rest", 0), 23);
    }

    #[test]
    fn a_block_comment_spans_lines() {
        let table = rust_table();
        assert_eq!(forward(&table, "(a /* ) \n still */ b) rest", 0), 21);
    }

    #[test]
    fn block_comments_nest() {
        // The `nestable` flag: without it this closes at the first `*/` and
        // the trailing `*/` becomes code.
        //
        // The text has to be chosen so that nesting changes the *answer*: with
        // `/* /* */ */` alone the list ends in the same place either way,
        // because the stray `*/` left over is only punctuation. Put a `)`
        // between the inner and outer close and the difference shows -- nested,
        // it is inside the comment; not nested, it ends the list early.
        let table = rust_table();
        assert_eq!(
            forward(&table, "(a /* /* */ ) */ b) rest", 0),
            19,
            "the `)` inside the nested comment is text"
        );
    }

    #[test]
    fn two_openers_sharing_a_prefix_pick_the_longer() {
        // Lua's real syntax: `--` opens a line comment and `--[[` a block one.
        // Both match wherever the second does, so the scan must prefer the
        // longer or every block comment is read as a line comment and ends at
        // the first newline.
        let mut table = SyntaxTable::default();
        table.set_comments(vec![
            CommentStyle::Line {
                opener: "--".into(),
            },
            CommentStyle::Block {
                opener: "--[[".into(),
                closer: "]]".into(),
                nestable: false,
            },
        ]);
        assert_eq!(
            forward(&table, "--[[ a\n b ]] c", 0),
            14,
            "the block comment runs past the newline to `]]`, and `c' is the \
             expression: read as a line comment, `b' would be"
        );
        assert_eq!(
            forward(&table, "-- a\nb", 0),
            6,
            "and a plain `--` is still a line comment"
        );
    }

    #[test]
    fn the_longest_opener_wins() {
        // `//` and `/*` share a first character, so the scan must not settle
        // for whichever style it happens to check first.
        let table = rust_table();
        assert_eq!(
            forward(&table, "/* a */ b", 0),
            9,
            "the block comment is skipped and `b' is the expression"
        );
        assert_eq!(
            forward(&table, "// a\nb", 0),
            6,
            "the line comment is skipped and `b' is the expression"
        );
    }

    #[test]
    fn an_apostrophe_in_rust_opens_nothing() {
        // A lifetime and a character literal are spelled alike. As punctuation
        // neither opens a string, so neither can swallow the file.
        let table = rust_table();
        assert_eq!(forward(&table, "(f('a', &'a str)) rest", 0), 17);
    }

    #[test]
    fn braces_nest_in_rust_and_are_not_lisp_delimiters() {
        let rust = rust_table();
        assert_eq!(forward(&rust, "{ a { b } } rest", 0), 11);
        let lisp = lisp_table();
        assert_eq!(
            forward(&lisp, "{abc} rest", 0),
            5,
            "a mode that never declared braces reads them as punctuation and \
             symbol, so this is `abc' padded -- not one expression"
        );
    }

    /// Both kinds of comment are passed over as whitespace is, as Emacs does
    /// with `parse-sexp-ignore-comments': a block comment used to be an
    /// expression `forward-sexp' stopped at the end of, and a line comment
    /// was not.
    #[test]
    fn a_comment_of_either_kind_is_passed_over_as_whitespace() {
        let table = rust_table();
        assert_eq!(forward(&table, "/* a */ b", 0), 9);
        assert_eq!(forward(&table, "// a\nb", 0), 6);
        assert_eq!(backward(&table, "b /* a */", 9), 0);
        assert_eq!(backward(&table, "b // a\n", 7), 0);
        assert_eq!(
            forward(&table, "(a /* b */)", 3),
            3,
            "a comment alone before the close is nothing to move over"
        );
    }

    // -----------------------------------------------------------------------
    // Files that are not balanced, which is all of them while being typed
    // -----------------------------------------------------------------------

    #[test]
    fn a_mismatched_closer_closes_anyway() {
        // Decided deliberately: a closer that does not match its opener still
        // closes it. Refusing would strand the scanner exactly when the file is
        // half-written, which is when the motion is being used.
        let table = lisp_table();
        assert_eq!(forward(&table, "(a] rest", 0), 3);
    }

    #[test]
    fn a_stray_closer_does_not_swallow_the_rest_of_the_buffer() {
        let table = lisp_table();
        assert_eq!(forward(&table, ") foo bar", 0), 5);
        assert_eq!(backward(&table, ") foo bar", 9), 6);
    }

    #[test]
    fn an_unclosed_list_reaches_the_end_of_the_buffer() {
        let table = lisp_table();
        assert_eq!(enclosing(&table, "(a (b c", 5).as_deref(), Some("(b c"));
    }

    // -----------------------------------------------------------------------
    // Repeat counts
    // -----------------------------------------------------------------------

    #[test]
    fn a_count_moves_over_that_many_expressions() {
        let table = lisp_table();
        let buffer = text("(a) (b) (c)");
        assert_eq!(sexp::forward(&buffer, &table, None, 0, 2), 7);
        assert_eq!(sexp::backward(&buffer, &table, 11, 2), 4);
    }

    #[test]
    fn a_count_larger_than_what_is_left_does_nothing() {
        // Nothing, rather than as far as it can: a motion that silently moved a
        // different distance than asked would be useless to build on.
        let table = lisp_table();
        let buffer = text("(a) (b)");
        assert_eq!(sexp::forward(&buffer, &table, None, 0, 5), 0);
        assert_eq!(sexp::backward(&buffer, &table, 7, 5), 7);
    }

    // -----------------------------------------------------------------------
    // Where point starts
    // -----------------------------------------------------------------------

    #[test]
    fn inside_a_list_the_siblings_are_what_move() {
        let table = lisp_table();
        assert_eq!(forward(&table, "(a b c)", 1), 2, "over a");
        assert_eq!(forward(&table, "(a b c)", 2), 4, "over b");
        assert_eq!(backward(&table, "(a b c)", 6), 5, "back over c");
    }

    #[test]
    fn at_the_end_of_a_list_forward_does_not_escape_it() {
        let table = lisp_table();
        assert_eq!(forward(&table, "(a b)", 4), 4);
        assert_eq!(forward(&table, "(a b) x", 4), 4);
    }

    /// With a list after FROM's, the count went on into it: from the end of
    /// `(a b)` to the end of `c`.
    #[test]
    fn at_the_end_of_a_list_forward_does_not_enter_the_next_one() {
        let table = lisp_table();
        assert_eq!(forward(&table, "(a b) (c d)", 4), 4);
        assert_eq!(forward(&table, "((a) (b c))", 3), 3);
        assert_eq!(
            sexp::forward(&text("(a b) (c d)"), &table, None, 1, 3),
            1,
            "the list ends after two: nothing moves, as with too large a count"
        );
    }

    /// Past the end of FROM's list, `down` found a list nested in one that
    /// follows.
    #[test]
    fn down_does_not_leave_the_list_it_starts_in() {
        let table = lisp_table();
        let down = |source: &str, from: usize| sexp::down(&text(source), &table, None, from);
        assert_eq!(down("(a) (b (c))", 2), None);
        assert_eq!(down("(a) (b)", 2), None);
        assert_eq!(down("(a (b))", 1), Some(4), "a list inside its own still");
        assert_eq!(down("a (b)", 0), Some(3), "at the top level, any list");
    }

    /// From inside a symbol the symbol was completed on the way to FROM and
    /// not counted: one expression too many.
    #[test]
    fn from_inside_a_symbol_forward_reaches_its_end() {
        let table = lisp_table();
        assert_eq!(forward(&table, "(foo bar) (baz)", 2), 4, "the end of foo");
        assert_eq!(forward(&table, "(foo bar) (baz)", 13), 14, "the end of baz");
        assert_eq!(
            sexp::forward(&text("foo bar baz"), &table, None, 1, 2),
            7,
            "foo, then bar"
        );
        assert_eq!(
            forward(&table, "'foo rest", 2),
            4,
            "the prefix is no matter"
        );
    }

    #[test]
    fn at_the_start_of_a_list_backward_does_not_escape_it() {
        let table = lisp_table();
        assert_eq!(backward(&table, "(a b)", 1), 1);
    }

    #[test]
    fn from_inside_a_symbol_backward_reaches_its_start() {
        let table = lisp_table();
        assert_eq!(backward(&table, "foobar baz", 3), 0);
    }

    // -----------------------------------------------------------------------
    // What point is inside
    // -----------------------------------------------------------------------

    #[test]
    fn the_depth_is_how_many_lists_point_is_in() {
        let table = lisp_table();
        assert_eq!(context(&table, "(a (b c) d)", 0).depth, 0);
        assert_eq!(context(&table, "(a (b c) d)", 1).depth, 1);
        assert_eq!(context(&table, "(a (b c) d)", 5).depth, 2);
        assert_eq!(context(&table, "(a (b c) d)", 9).depth, 1);
        assert_eq!(context(&table, "(a (b c) d)", 11).depth, 0);
    }

    #[test]
    fn the_innermost_list_is_the_one_point_is_in() {
        let table = lisp_table();
        assert_eq!(context(&table, "(a (b c) d)", 5).innermost, Some(3));
        assert_eq!(context(&table, "(a (b c) d)", 1).innermost, Some(0));
        assert_eq!(context(&table, "(a (b c) d)", 0).innermost, None);
    }

    #[test]
    fn point_knows_when_it_is_in_a_string() {
        let table = lisp_table();
        let found = context(&table, "(a \"bc\" d)", 5);
        assert_eq!(found.string_start, Some(3));
        assert_eq!(found.comment_start, None);
        assert_eq!(found.depth, 1, "a string does not change the depth");
    }

    #[test]
    fn point_knows_when_it_is_in_a_comment() {
        let table = lisp_table();
        let found = context(&table, "(a ; here\n b)", 6);
        assert_eq!(found.comment_start, Some(3));
        assert_eq!(found.string_start, None);
    }

    #[test]
    fn a_comment_is_over_once_its_line_is() {
        let table = lisp_table();
        assert_eq!(context(&table, "(a ; here\n b)", 11).comment_start, None);
    }

    #[test]
    fn the_enclosing_list_is_returned_whole() {
        let table = lisp_table();
        assert_eq!(
            enclosing(&table, "(a (b c) d)", 5).as_deref(),
            Some("(b c)")
        );
        assert_eq!(
            enclosing(&table, "(a (b c) d)", 1).as_deref(),
            Some("(a (b c) d)")
        );
        assert_eq!(enclosing(&table, "(a (b c) d)", 0), None, "top level");
    }

    // -----------------------------------------------------------------------
    // A mode with no table at all
    // -----------------------------------------------------------------------

    #[test]
    fn the_default_table_still_finds_expressions() {
        // Most buffers are in a mode that never mentioned syntax. Sexp motion
        // has to work there, which is what `SyntaxTable::default` is for.
        let table = SyntaxTable::default();
        assert_eq!(forward(&table, "(a (b)) rest", 0), 7);
        assert_eq!(forward(&table, "\"a b\" rest", 0), 5);
        assert_eq!(
            forward(&table, "; not a comment here\n", 0),
            5,
            "the default table declares no comments, so `;' is punctuation and \
             the first expression is the word `not'"
        );
    }

    // -----------------------------------------------------------------------
    // Saying all this from Lisp
    // -----------------------------------------------------------------------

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
        run("(make-mode 'toy)", &env, &ctx);
        (ctx, env)
    }

    fn class(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> String {
        match run(src, env, ctx) {
            LispExp::Symbol(name) => name.to_string(),
            other => panic!("expected a symbol, got {other:?}"),
        }
    }

    #[test]
    fn a_mode_can_declare_its_delimiters() {
        let (ctx, env) = editor();
        run("(set-syntax-pairs 'toy \"<>\")", &env, &ctx);
        assert_eq!(class("(syntax-class \"<\" 'toy)", &env, &ctx), "open");
        assert_eq!(class("(syntax-class \">\" 'toy)", &env, &ctx), "close");
    }

    #[test]
    fn a_table_starts_from_the_default_and_states_its_differences() {
        // Declaring one thing must not throw away the brackets, the quote and
        // the escape that every language shares.
        let (ctx, env) = editor();
        run("(set-syntax-pairs 'toy \"<>\")", &env, &ctx);
        assert_eq!(class("(syntax-class \"(\" 'toy)", &env, &ctx), "open");
        assert_eq!(class("(syntax-class \"\\\"\" 'toy)", &env, &ctx), "string");
    }

    #[test]
    fn a_trailing_odd_delimiter_is_ignored_rather_than_refused() {
        let (ctx, env) = editor();
        assert_eq!(
            run("(set-syntax-pairs 'toy \"<>[\")", &env, &ctx),
            LispExp::t()
        );
        assert_eq!(class("(syntax-class \"<\" 'toy)", &env, &ctx), "open");
    }

    #[test]
    fn a_mode_can_give_many_characters_one_class() {
        let (ctx, env) = editor();
        run("(set-syntax-entry 'toy \"'`,#\" 'prefix)", &env, &ctx);
        for c in ["'", "`", ",", "#"] {
            assert_eq!(
                class(&format!("(syntax-class \"{c}\" 'toy)"), &env, &ctx),
                "prefix"
            );
        }
    }

    #[test]
    fn the_same_character_means_different_things_in_different_modes() {
        // The whole reason the table is per mode.
        let (ctx, env) = editor();
        run("(make-mode 'other)", &env, &ctx);
        run("(set-syntax-entry 'toy \"'\" 'prefix)", &env, &ctx);
        run("(set-syntax-entry 'other \"'\" 'punctuation)", &env, &ctx);
        assert_eq!(class("(syntax-class \"'\" 'toy)", &env, &ctx), "prefix");
        assert_eq!(
            class("(syntax-class \"'\" 'other)", &env, &ctx),
            "punctuation"
        );
    }

    #[test]
    fn a_delimiter_cannot_be_declared_one_side_at_a_time() {
        // `open` needs to know its partner, so it is not a class you can name.
        let (ctx, env) = editor();
        assert!(eval_str("(set-syntax-entry 'toy \"<\" 'open)", &env, &ctx).is_err());
    }

    #[test]
    fn an_unknown_class_is_refused() {
        let (ctx, env) = editor();
        assert!(eval_str("(set-syntax-entry 'toy \"x\" 'whitespace)", &env, &ctx).is_err());
    }

    #[test]
    fn a_mode_can_declare_line_and_block_comments() {
        let (ctx, env) = editor();
        assert_eq!(
            run(
                "(set-comment-syntax 'toy '((\"//\") (\"/*\" \"*/\" t)))",
                &env,
                &ctx
            ),
            LispExp::t()
        );
    }

    #[test]
    fn a_comment_opener_cannot_be_empty() {
        // It would match at every position, and the first thing the scanner
        // looked at would turn the whole buffer into a comment.
        let (ctx, env) = editor();
        assert!(eval_str("(set-comment-syntax 'toy '((\"\")))", &env, &ctx).is_err());
    }

    #[test]
    fn declaring_syntax_for_an_unknown_mode_is_reported_not_signalled() {
        let (ctx, env) = editor();
        assert_eq!(
            run("(set-syntax-pairs 'no-such-mode \"()\")", &env, &ctx),
            LispExp::nil()
        );
        assert!(
            ctx.get_logs()
                .iter()
                .any(|line| line.contains("no-such-mode"))
        );
    }

    #[test]
    fn syntax_class_falls_back_to_the_default_table() {
        let (ctx, env) = editor();
        assert_eq!(
            class("(syntax-class \"(\" 'toy)", &env, &ctx),
            "open",
            "a mode that declared nothing still answers"
        );
        assert_eq!(class("(syntax-class \"x\" 'toy)", &env, &ctx), "symbol");
        assert_eq!(
            class("(syntax-class \"+\" 'toy)", &env, &ctx),
            "punctuation"
        );
    }

    #[test]
    fn syntax_class_defaults_to_the_current_buffers_mode() {
        let (ctx, env) = editor();
        run("(set-syntax-entry 'toy \"+\" 'symbol)", &env, &ctx);
        assert_eq!(
            class("(syntax-class \"+\")", &env, &ctx),
            "punctuation",
            "*scratch* is not in toy mode"
        );
        ctx.with_buffer_mut("*scratch*", |b| b.current_mode = "toy".into());
        assert_eq!(class("(syntax-class \"+\")", &env, &ctx), "symbol");
    }
}
