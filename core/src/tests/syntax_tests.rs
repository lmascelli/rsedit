//! The grammar, the lexer that applies it a line at a time, the cache that
//! keeps its states, the highlighter that fills the cache in, and what tells
//! the renderer that more colour is coming.
//!
//! Design: `doc/architettura-editor.typ, <grammatica>`.
#[cfg(test)]
mod tests {
    use crate::buffer::{BufferTrait, gap_buffer::GapBuffer};
    use crate::editor::{EditorState, create_global_env};
    use crate::modes::{Grammar, SyntaxRegion, SyntaxRule, SyntaxState, highlight_line};
    use crate::ui::Face;
    use crate::work::Place;
    use regex::Regex;
    use risp::{Env, EvalError, LispExp, Parser, eval};
    use std::sync::Arc;
    use std::time::Duration;

    type Ctx = EditorState<GapBuffer>;

    const W: usize = 80;
    const H: usize = 24;

    fn eval_str(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> Result<LispExp<Ctx>, EvalError<Ctx>> {
        let ast = Parser::new(&format!("(progn {src})"))
            .next()
            .expect("test source must parse");
        eval(&ast, env.clone(), ctx)
    }

    fn editor_with(text: &str) -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        env.set_variable("frame-width".into(), LispExp::number(W as f64));
        env.set_variable("frame-height".into(), LispExp::number(H as f64));
        ctx.with_buffer_mut("*scratch*", |b| {
            b.text = GapBuffer::from(text);
            b.text.cursor_move(0, 0);
            b.is_modified = false;
        });
        (ctx, env)
    }

    fn rule(pattern: &str, face: Face) -> SyntaxRule {
        SyntaxRule {
            pattern: Regex::new(pattern).expect("test pattern"),
            face,
            group: 0,
            name: None,
        }
    }

    fn group_rule(pattern: &str, face: Face, group: usize) -> SyntaxRule {
        SyntaxRule {
            pattern: Regex::new(pattern).expect("test pattern"),
            face,
            group,
            name: None,
        }
    }

    fn region(begin: &str, end: &str, face: Face) -> SyntaxRegion {
        SyntaxRegion {
            begin: Regex::new(begin).expect("test pattern"),
            end: Regex::new(end).expect("test pattern"),
            escape: None,
            face,
            nestable: false,
        }
    }

    /// Returns the faces of one line as `(start, end, face-name)`, which reads
    /// far better in a failure than a list of structs.
    fn faces(grammar: &Grammar, line: &str, entering: &SyntaxState) -> Vec<(usize, usize, String)> {
        highlight_line(grammar, line, entering)
            .0
            .into_iter()
            .map(|span| (span.start, span.end, span.face.name().to_string()))
            .collect()
    }

    fn state(grammar: &Grammar, line: &str, entering: &SyntaxState) -> SyntaxState {
        highlight_line(grammar, line, entering).1
    }

    // -----------------------------------------------------------------------
    // Rules
    // -----------------------------------------------------------------------

    #[test]
    fn a_rule_colours_what_it_matches() {
        let grammar = Grammar {
            rules: vec![rule(r"\bfn\b", Face::KEYWORD)],
            regions: vec![],
        };
        assert_eq!(
            faces(&grammar, "pub fn main", &vec![]),
            vec![(4, 6, "keyword".to_string())]
        );
    }

    /// The reason `group` exists: `\b\w+(?=\()` is unavailable, so a rule
    /// matches the parenthesis too and faces only the name.
    #[test]
    fn a_rule_can_face_a_capture_group_rather_than_the_whole_match() {
        let grammar = Grammar {
            rules: vec![group_rule(r"\b([a-z_]\w*)\s*\(", Face::FUNCTION, 1)],
            regions: vec![],
        };
        assert_eq!(
            faces(&grammar, "call foo ()", &vec![]),
            vec![(5, 8, "function".to_string())],
            "the name is coloured and the parenthesis is not"
        );
    }

    /// The scan still steps over the whole match, or the parenthesis the rule
    /// consumed would be offered to the next pattern.
    #[test]
    fn a_group_rule_consumes_everything_it_matched() {
        let grammar = Grammar {
            rules: vec![
                group_rule(r"\b([a-z_]\w*)\s*\(", Face::FUNCTION, 1),
                rule(r"\(", Face::BUILTIN),
            ],
            regions: vec![],
        };
        assert_eq!(
            faces(&grammar, "foo()", &vec![]),
            vec![(0, 3, "function".to_string())],
            "the parenthesis was consumed, so the second rule never sees it"
        );
    }

    /// The other thing a group is for: the name after a `def` needs the `def`
    /// before it, which a rule of its own has coloured by then.
    #[test]
    fn what_a_rule_needs_before_its_group_may_be_coloured_already() {
        let grammar = Grammar {
            rules: vec![
                rule(r"\bdef\b", Face::KEYWORD),
                group_rule(r"\(def\s+(\w+)", Face::TYPE, 1),
            ],
            regions: vec![],
        };
        assert_eq!(
            faces(&grammar, "(def f 1) (def g 2)", &vec![]),
            vec![
                (1, 4, "keyword".to_string()),
                (5, 6, "type".to_string()),
                (11, 14, "keyword".to_string()),
                (15, 16, "type".to_string()),
            ]
        );
    }

    /// A rule that spells its delimiters out steps over the one after the
    /// word, which is the one before the next: for itself and for the others.
    #[test]
    fn a_delimiter_may_end_one_match_and_begin_the_next() {
        let grammar = Grammar {
            rules: vec![
                group_rule(r"(^| )(let|in)( |$)", Face::KEYWORD, 2),
                group_rule(r"(^| )(nil)( |$)", Face::BUILTIN, 2),
            ],
            regions: vec![],
        };
        assert_eq!(
            faces(&grammar, "let nil nil in", &vec![]),
            vec![
                (0, 3, "keyword".to_string()),
                (4, 7, "builtin".to_string()),
                (8, 11, "builtin".to_string()),
                (12, 14, "keyword".to_string()),
            ]
        );
    }

    /// The `=` is in the comment, so it is no assignment of what follows.
    #[test]
    fn what_is_inside_a_region_is_nothing_a_rule_can_need() {
        let grammar = Grammar {
            rules: vec![group_rule(r"=.*?(\w+)$", Face::STRING, 1)],
            regions: vec![region("/\\*", "\\*/", Face::COMMENT)],
        };
        assert_eq!(
            faces(&grammar, "a = b", &vec![]),
            vec![(4, 5, "string".to_string())]
        );
        assert_eq!(
            faces(&grammar, "/* a = b */ c", &vec![]),
            vec![(0, 11, "comment".to_string())]
        );
    }

    /// Behind the scan but for a group that is empty, a match has nothing to
    /// colour: it must not take the place of one that has.
    #[test]
    fn a_match_behind_the_scan_counts_only_for_what_it_colours() {
        let grammar = Grammar {
            rules: vec![group_rule("a(b*)", Face::KEYWORD, 1), rule("a", Face::TYPE)],
            regions: vec![],
        };
        assert_eq!(
            faces(&grammar, "aab", &vec![]),
            vec![
                (0, 1, "type".to_string()),
                (1, 2, "type".to_string()),
                (2, 3, "keyword".to_string()),
            ]
        );
    }

    #[test]
    fn earlier_rules_win_where_two_match_at_the_same_place() {
        let grammar = Grammar {
            rules: vec![
                rule(r"\blet\b", Face::KEYWORD),
                rule(r"\b[a-z]+\b", Face::TYPE),
            ],
            regions: vec![],
        };
        assert_eq!(
            faces(&grammar, "let", &vec![]),
            vec![(0, 3, "keyword".to_string())]
        );
    }

    /// A rule that can match nothing would otherwise be found at the same
    /// position forever.
    #[test]
    fn a_rule_that_matches_the_empty_string_terminates() {
        let grammar = Grammar {
            rules: vec![rule("x*", Face::KEYWORD)],
            regions: vec![],
        };
        // The point is that this returns at all.
        let (_, leaving) = highlight_line(&grammar, "abc", &vec![]);
        assert!(leaving.is_empty());
    }

    /// The rule's group is optional, and absent: nothing takes the face, and
    /// the scan steps over the match all the same, so `ar` is not offered to
    /// the rule after it.
    #[test]
    fn a_group_that_takes_no_part_colours_nothing() {
        let grammar = Grammar {
            rules: vec![
                group_rule("(foo)?bar", Face::KEYWORD, 1),
                rule("ar", Face::STRING),
            ],
            regions: vec![],
        };
        assert_eq!(
            faces(&grammar, "foobar", &vec![]),
            vec![(0, 3, "keyword".to_string())]
        );
        assert_eq!(faces(&grammar, "bar", &vec![]), vec![]);
    }

    // -----------------------------------------------------------------------
    // Patterns that match the empty string, and long lines
    // -----------------------------------------------------------------------

    /// The card's case: BEGIN `x*` and END `y*` reopened the region at the
    /// same position forever. A begin counts only where it matches something.
    #[test]
    fn a_region_whose_patterns_can_match_nothing_terminates() {
        let grammar = Grammar {
            rules: vec![],
            regions: vec![region("x*", "y*", Face::COMMENT)],
        };
        let (spans, leaving) = highlight_line(&grammar, "abc", &vec![]);
        assert!(spans.is_empty(), "no x, no region: {spans:?}");
        assert!(leaving.is_empty());
        // An x opens it, and the empty end closes it at once.
        assert_eq!(
            faces(&grammar, "axb", &vec![]),
            vec![(1, 2, "comment".to_string())]
        );
    }

    /// A nestable region with a begin that can match nothing stacked states
    /// until memory ran out.
    #[test]
    fn a_nestable_region_with_an_empty_begin_does_not_stack_forever() {
        let mut nested = region("#*", "!", Face::COMMENT);
        nested.nestable = true;
        let grammar = Grammar {
            rules: vec![],
            regions: vec![nested],
        };
        assert_eq!(state(&grammar, "a # b # c", &vec![]), vec![0, 0]);
        assert_eq!(state(&grammar, "plain text", &vec![0]), vec![0]);
    }

    /// An escape that can match nothing escapes nothing: the end is still
    /// found.
    #[test]
    fn an_escape_that_can_match_nothing_does_not_hide_the_end() {
        let mut string = region("\"", "\"", Face::STRING);
        string.escape = Some(Regex::new(r"z*").expect("test pattern"));
        let grammar = Grammar {
            rules: vec![],
            regions: vec![string],
        };
        assert_eq!(
            faces(&grammar, r#""a" b"#, &vec![]),
            vec![(0, 3, "string".to_string())]
        );
        assert_eq!(
            faces(&grammar, r#""azz" b"#, &vec![]),
            vec![(0, 5, "string".to_string())]
        );
    }

    /// An end that matches nothing is a way to say "to the end of the line".
    #[test]
    fn an_end_that_matches_the_end_of_the_line_closes_there() {
        let grammar = Grammar {
            rules: vec![],
            regions: vec![region("#", "$", Face::COMMENT)],
        };
        let (spans, leaving) = highlight_line(&grammar, "a # comment", &vec![]);
        assert_eq!(
            spans
                .iter()
                .map(|span| (span.start, span.end))
                .collect::<Vec<_>>(),
            vec![(2, 11)]
        );
        assert!(leaving.is_empty(), "closed on its own line");
    }

    /// Each pattern is asked again only once the scan has passed its match:
    /// a line of a megabyte, a minified file, cost minutes when every pattern
    /// was asked again at every event.
    #[test]
    fn a_long_line_costs_its_length_not_its_length_squared() {
        let grammar = Grammar {
            rules: vec![
                rule(r"\b(let|fn|mut)\b", Face::KEYWORD),
                rule(r"\b[0-9]+\b", Face::BUILTIN),
                rule(r"\bnever_here\b", Face::TYPE),
            ],
            regions: vec![
                region("\"", "\"", Face::STRING),
                region("/\\*", "\\*/", Face::COMMENT),
            ],
        };
        let line = r#"let a = "x"; "#.repeat(20_000);
        let started = std::time::Instant::now();
        let (spans, leaving) = highlight_line(&grammar, &line, &vec![]);
        let took = started.elapsed();
        assert_eq!(spans.len(), 40_000, "a keyword and a string each time");
        assert!(leaving.is_empty());
        assert!(
            took < Duration::from_secs(5),
            "{} bytes took {took:?}",
            line.len()
        );
    }

    /// Nor does a rule look for a match it can use through all that another
    /// has just stepped over: each `%` here matches to the end of the line.
    #[test]
    fn a_long_match_is_stepped_over_not_searched_through() {
        let line = format!("'{}' %", "%".repeat(100_000));
        for quoted in [r"'[^']*'", r"(')[^']*'"] {
            let grammar = Grammar {
                rules: vec![
                    group_rule(quoted, Face::STRING, quoted.starts_with('(') as usize),
                    group_rule("(%).*$", Face::COMMENT, 1),
                ],
                regions: vec![],
            };
            let started = std::time::Instant::now();
            let (spans, _) = highlight_line(&grammar, &line, &vec![]);
            let took = started.elapsed();
            assert_eq!(spans.len(), 2, "{quoted}: the quoted text and one %");
            assert_eq!(spans[1].start, 100_003, "{quoted}");
            assert!(took < Duration::from_secs(5), "{quoted} took {took:?}");
        }
    }

    // -----------------------------------------------------------------------
    // Regions
    // -----------------------------------------------------------------------

    #[test]
    fn a_region_colours_its_delimiters_too() {
        let grammar = Grammar {
            rules: vec![],
            regions: vec![region("/\\*", "\\*/", Face::COMMENT)],
        };
        assert_eq!(
            faces(&grammar, "a /* b */ c", &vec![]),
            vec![(2, 9, "comment".to_string())]
        );
    }

    /// The whole reason for a state: a region left open colours the next line.
    #[test]
    fn a_region_that_does_not_close_stays_open_into_the_next_line() {
        let grammar = Grammar {
            rules: vec![],
            regions: vec![region("/\\*", "\\*/", Face::COMMENT)],
        };
        let after_first = state(&grammar, "code /* opens", &vec![]);
        assert_eq!(after_first, vec![0], "the region is still open");

        assert_eq!(
            faces(&grammar, "still inside", &after_first),
            vec![(0, 12, "comment".to_string())],
            "and the whole of the next line belongs to it"
        );
        assert_eq!(
            state(&grammar, "closes */ here", &after_first),
            SyntaxState::new(),
            "until it closes"
        );
    }

    #[test]
    fn a_region_closing_mid_line_gives_the_rest_back() {
        let grammar = Grammar {
            rules: vec![rule(r"\bfn\b", Face::KEYWORD)],
            regions: vec![region("/\\*", "\\*/", Face::COMMENT)],
        };
        assert_eq!(
            faces(&grammar, "*/ fn", &vec![0]),
            vec![(0, 2, "comment".to_string()), (3, 5, "keyword".to_string()),]
        );
    }

    /// The mistake the whole scan is arranged to avoid: scanning regions first
    /// would open a block comment inside a line comment and swallow the file.
    #[test]
    fn a_line_comment_swallows_a_block_comment_opener() {
        let grammar = Grammar {
            rules: vec![rule("//.*", Face::COMMENT)],
            regions: vec![region("/\\*", "\\*/", Face::COMMENT)],
        };
        assert_eq!(
            state(&grammar, "// this /* is not a comment start", &vec![]),
            SyntaxState::new(),
            "no region may be left open by text inside a line comment"
        );
    }

    #[test]
    fn a_nestable_region_closes_where_it_should() {
        let mut nested = region("/\\*", "\\*/", Face::COMMENT);
        nested.nestable = true;
        let grammar = Grammar {
            rules: vec![rule(r"\bfn\b", Face::KEYWORD)],
            regions: vec![nested],
        };

        assert_eq!(
            state(&grammar, "/* a /* b */", &vec![]),
            vec![0],
            "the inner close must not end the outer comment"
        );
        assert_eq!(
            state(&grammar, "/* a /* b */ c */ fn", &vec![]),
            SyntaxState::new(),
            "and the outer one closes at its own delimiter"
        );
    }

    #[test]
    fn a_region_that_does_not_nest_closes_at_the_first_end() {
        let grammar = Grammar {
            rules: vec![],
            regions: vec![region("/\\*", "\\*/", Face::COMMENT)],
        };
        assert_eq!(
            state(&grammar, "/* a /* b */", &vec![]),
            SyntaxState::new(),
            "without nestable, the first end delimiter wins"
        );
    }

    /// `(?<!\\)"` is unavailable, which is why a region names its escape.
    #[test]
    fn an_escape_stops_a_region_ending_early() {
        let mut string = region("\"", "\"", Face::STRING);
        string.escape = Some(Regex::new(r"\\.").expect("test pattern"));
        let grammar = Grammar {
            rules: vec![rule(r"\bfn\b", Face::KEYWORD)],
            regions: vec![string],
        };

        assert_eq!(
            faces(&grammar, r#""say \"hi\"" fn"#, &vec![]),
            vec![
                (0, 12, "string".to_string()),
                (13, 15, "keyword".to_string()),
            ],
            "the escaped quotes are inside the string"
        );
    }

    #[test]
    fn without_an_escape_the_region_ends_at_the_first_delimiter() {
        let grammar = Grammar {
            rules: vec![],
            regions: vec![region("\"", "\"", Face::STRING)],
        };
        assert_eq!(
            faces(&grammar, r#""a \" b""#, &vec![]),
            vec![(0, 5, "string".to_string()), (7, 8, "string".to_string()),],
            "the backslash-quote closes it, and the last quote opens another"
        );
    }

    /// Some languages escape the delimiter by doubling it -- `'it''s'` is one
    /// string, not two. The doubled pair matches at the *same* position as the
    /// end delimiter, so the escape has to win that tie.
    #[test]
    fn a_doubled_delimiter_escape_wins_its_tie_against_the_end() {
        let mut string = region("'", "'", Face::STRING);
        string.escape = Some(Regex::new("''").expect("test pattern"));
        let grammar = Grammar {
            rules: vec![rule(r"\bfn\b", Face::KEYWORD)],
            regions: vec![string],
        };

        assert_eq!(
            faces(&grammar, "'it''s' fn", &vec![]),
            vec![(0, 7, "string".to_string()), (8, 10, "keyword".to_string()),],
            "the doubled quote is inside the string, not the end of it"
        );
    }

    /// No rule applies inside a region: a string is a string throughout, and
    /// pinned so that a change to it is a deliberate one.
    #[test]
    fn rules_do_not_apply_inside_a_region() {
        let grammar = Grammar {
            rules: vec![rule(r"\bfn\b", Face::KEYWORD)],
            regions: vec![region("\"", "\"", Face::STRING)],
        };
        assert_eq!(
            faces(&grammar, r#""fn""#, &vec![]),
            vec![(0, 4, "string".to_string())]
        );
    }

    /// Columns are characters. Bytes would put every span after a multi-byte
    /// character in the wrong place.
    #[test]
    fn spans_are_measured_in_characters_not_bytes() {
        let grammar = Grammar {
            rules: vec![rule(r"\bfn\b", Face::KEYWORD)],
            regions: vec![],
        };
        assert_eq!(
            faces(&grammar, "é é fn", &vec![]),
            vec![(4, 6, "keyword".to_string())],
            "two two-byte characters before it: bytes would say 6..8"
        );
    }

    // -----------------------------------------------------------------------
    // Defining a grammar from Lisp
    // -----------------------------------------------------------------------

    fn grammar_of(ctx: &Ctx, mode: &str) -> Grammar {
        ctx.modes(|modes| modes.get(mode).expect("the mode").grammar.clone())
    }

    #[test]
    fn lisp_can_define_rules_and_regions() {
        let (ctx, env) = editor_with("");
        eval_str(
            r#"(progn (make-mode 'toy)
                      (add-syntax-rule 'toy "\\bfn\\b" 'keyword)
                      (add-syntax-region 'toy "/\\*" "\\*/" 'comment))"#,
            &env,
            &ctx,
        )
        .expect("defining the grammar");

        let grammar = grammar_of(&ctx, "toy");
        assert_eq!(grammar.rules.len(), 1);
        assert_eq!(grammar.regions.len(), 1);
        assert_eq!(
            faces(&grammar, "fn /* c */", &vec![]),
            vec![
                (0, 2, "keyword".to_string()),
                (3, 10, "comment".to_string()),
            ]
        );
    }

    #[test]
    fn lisp_can_ask_for_a_capture_group_a_nestable_region_and_an_escape() {
        let (ctx, env) = editor_with("");
        eval_str(
            r#"(progn (make-mode 'toy)
                      (add-syntax-rule 'toy "\\b([a-z]+)\\s*\\(" 'function 1)
                      (add-syntax-region 'toy "/\\*" "\\*/" 'comment nil t)
                      (add-syntax-region 'toy "\"" "\"" 'string "\\\\."))"#,
            &env,
            &ctx,
        )
        .expect("defining the grammar");

        let grammar = grammar_of(&ctx, "toy");
        assert_eq!(grammar.rules[0].group, 1);
        assert!(grammar.regions[0].nestable);
        assert!(!grammar.regions[1].nestable);
        assert!(grammar.regions[1].escape.is_some());
    }

    /// A grammar is configuration: one bad pattern should cost that pattern,
    /// not the file it is in.
    #[test]
    fn a_character_literal_holding_a_quote_does_not_open_a_string() {
        // `'"'` holds a double quote, which would open a string region that
        // never closes, and every line after it would be coloured a string.
        let (ctx, env) = editor_with("");
        eval_str(
            include_str!("../../lisp/languages/rust-mode.lisp"),
            &env,
            &ctx,
        )
        .expect("loading rust-mode");
        let grammar = grammar_of(&ctx, "rust-mode");

        let line = "let q = '\"'; let n = 1;";
        let (_, leaving) = highlight_line(&grammar, line, &Vec::new());
        assert!(
            leaving.is_empty(),
            "the line must leave no region open, got {leaving:?}"
        );

        let coloured = faces(&grammar, line, &Vec::new());
        assert!(
            coloured
                .iter()
                .any(|(s, e, face)| (*s, *e) == (8, 11) && face == "string"),
            "the literal itself is a string, got {coloured:?}"
        );
        assert!(
            coloured.iter().any(|(_, _, face)| face == "builtin"),
            "and the `1` after it is still a number, got {coloured:?}"
        );
    }

    #[test]
    fn a_lifetime_is_not_a_character_literal() {
        // The other half: a lifetime is spelled like an unterminated character
        // literal, so the rule needs the closing quote, or `&'a` would open
        // something that runs to the end of the file.
        let (ctx, env) = editor_with("");
        eval_str(
            include_str!("../../lisp/languages/rust-mode.lisp"),
            &env,
            &ctx,
        )
        .expect("loading rust-mode");
        let grammar = grammar_of(&ctx, "rust-mode");

        for line in [
            "fn f<'a>(s: &'a str) -> &'a str { s }",
            "let v: Vec<&'a T> = x;",
        ] {
            let (_, leaving) = highlight_line(&grammar, line, &Vec::new());
            assert!(leaving.is_empty(), "{line:?} left {leaving:?} open");
        }
    }

    #[test]
    fn an_escaped_quote_is_still_one_character() {
        let (ctx, env) = editor_with("");
        eval_str(
            include_str!("../../lisp/languages/rust-mode.lisp"),
            &env,
            &ctx,
        )
        .expect("loading rust-mode");
        let grammar = grammar_of(&ctx, "rust-mode");

        let line = "let q = '\\''; let n = 1;";
        let (_, leaving) = highlight_line(&grammar, line, &Vec::new());
        assert!(leaving.is_empty(), "got {leaving:?}");
    }

    #[test]
    fn a_bad_pattern_is_reported_rather_than_signalled() {
        let (ctx, env) = editor_with("");
        eval_str("(make-mode 'toy)", &env, &ctx).expect("make-mode");

        assert_eq!(
            eval_str(r#"(add-syntax-rule 'toy "(unclosed" 'keyword)"#, &env, &ctx)
                .expect("must not signal"),
            LispExp::nil()
        );
        assert!(grammar_of(&ctx, "toy").rules.is_empty());
        assert!(
            ctx.get_logs()
                .iter()
                .any(|line| line.contains("Invalid Regex")),
            "and it should be written down"
        );
    }

    /// A begin or an escape that matches the empty string would open a
    /// region, or escape, everywhere: refused as a wrong pattern is.
    #[test]
    fn a_region_that_would_open_everywhere_is_refused() {
        let (ctx, env) = editor_with("");
        eval_str("(make-mode 'toy)", &env, &ctx).expect("make-mode");
        for call in [
            r#"(add-syntax-region 'toy "x*" "y*" 'comment)"#,
            r#"(add-syntax-region 'toy "\"" "\"" 'string "z*")"#,
        ] {
            assert_eq!(
                eval_str(call, &env, &ctx).expect("must not signal"),
                LispExp::nil(),
                "{call}"
            );
        }
        assert!(grammar_of(&ctx, "toy").regions.is_empty());
        assert!(
            ctx.get_logs()
                .iter()
                .any(|line| line.contains("x* matches the empty string")),
            "and it should be written down"
        );
        // An end that can match nothing is taken: it closes at once.
        assert_eq!(
            eval_str(r##"(add-syntax-region 'toy "#" "$" 'comment)"##, &env, &ctx)
                .expect("must not signal"),
            LispExp::t()
        );
    }

    #[test]
    fn a_rule_naming_a_group_its_pattern_lacks_is_refused() {
        let (ctx, env) = editor_with("");
        eval_str("(make-mode 'toy)", &env, &ctx).expect("make-mode");
        assert_eq!(
            eval_str(r#"(add-syntax-rule 'toy "baz" 'string 5)"#, &env, &ctx)
                .expect("must not signal"),
            LispExp::nil()
        );
        assert!(grammar_of(&ctx, "toy").rules.is_empty());
        assert!(
            ctx.get_logs()
                .iter()
                .any(|line| line.contains("baz has no group 5")),
            "and it should be written down"
        );
        assert_eq!(
            eval_str(
                r#"(add-syntax-rule 'toy "(foo)?bar" 'keyword 1)"#,
                &env,
                &ctx
            )
            .expect("must not signal"),
            LispExp::t()
        );
    }

    #[test]
    fn defining_a_grammar_for_an_unknown_mode_answers_nil() {
        let (ctx, env) = editor_with("");
        assert_eq!(
            eval_str(r#"(add-syntax-rule 'nope "x" 'keyword)"#, &env, &ctx).expect("no signal"),
            LispExp::nil()
        );
        assert_eq!(
            eval_str(r#"(add-syntax-region 'nope "a" "b" 'comment)"#, &env, &ctx)
                .expect("no signal"),
            LispExp::nil()
        );
    }

    // -----------------------------------------------------------------------
    // The cache, and the worker that fills it
    // -----------------------------------------------------------------------

    fn define_toy(ctx: &Ctx, env: &Arc<Env<Ctx>>) {
        eval_str(
            r#"(progn (make-mode 'toy)
                      (add-syntax-rule 'toy "\\bfn\\b" 'keyword)
                      (add-syntax-region 'toy "/\\*" "\\*/" 'comment))"#,
            env,
            ctx,
        )
        .expect("defining the grammar");
        ctx.with_buffer_mut("*scratch*", |b| {
            b.current_mode = "toy".into();
        });
    }

    /// Colours the whole buffer the way the editor does, by running its
    /// WorkManager, which in a test runs only when told to. A second of it, on
    /// a clock that moves when it is told to, is more than the event delay and
    /// every turn the highlighter asks for.
    fn colour_fully(ctx: &Ctx) {
        ctx.work().run_for(ctx, Duration::from_secs(1));
    }

    fn line_faces(ctx: &Ctx, line: usize) -> Vec<(usize, usize, String)> {
        ctx.with_buffer("*scratch*", |b| {
            b.syntax
                .spans(line)
                .iter()
                .map(|span| (span.start, span.end, span.face.name().to_string()))
                .collect()
        })
        .expect("*scratch*")
    }

    #[test]
    fn the_worker_colours_the_buffer() {
        let (ctx, env) = editor_with("fn one\nfn two\n");
        define_toy(&ctx, &env);
        colour_fully(&ctx);

        assert_eq!(line_faces(&ctx, 0), vec![(0, 2, "keyword".to_string())]);
        assert_eq!(line_faces(&ctx, 1), vec![(0, 2, "keyword".to_string())]);
    }

    /// The state is carried from line to line through the cache, which is what
    /// lets a comment opened on one line colour the next.
    #[test]
    fn a_region_spanning_lines_is_coloured_through_the_cache() {
        let (ctx, env) = editor_with("/* open\nmiddle\nclose */ fn\n");
        define_toy(&ctx, &env);
        colour_fully(&ctx);

        assert_eq!(line_faces(&ctx, 1), vec![(0, 6, "comment".to_string())]);
        assert_eq!(
            line_faces(&ctx, 2),
            vec![
                (0, 8, "comment".to_string()),
                (9, 11, "keyword".to_string()),
            ]
        );
    }

    #[test]
    fn an_edit_bumps_the_version_and_untrusts_what_follows() {
        let (ctx, env) = editor_with("fn one\nfn two\nfn three\n");
        define_toy(&ctx, &env);
        colour_fully(&ctx);

        let before = ctx
            .with_buffer("*scratch*", |b| b.version)
            .expect("*scratch*");
        eval_str("(progn (goto-char 8) (self-insert \"x\"))", &env, &ctx).expect("edit");

        ctx.with_buffer("*scratch*", |buf| {
            assert!(buf.version > before, "an edit must bump the version");
            assert!(
                buf.syntax.valid_to() <= 1,
                "nothing from the edited line on is trusted, got {}",
                buf.syntax.valid_to()
            );
        })
        .expect("*scratch*")
    }

    /// Clearing instead would flash the rest of the file to plain text on
    /// every keystroke.
    #[test]
    fn stale_colour_is_kept_on_screen_while_it_is_recomputed() {
        let (ctx, env) = editor_with("fn one\nfn two\nfn three\n");
        define_toy(&ctx, &env);
        colour_fully(&ctx);

        eval_str("(progn (goto-char 0) (self-insert \"x\"))", &env, &ctx).expect("edit");

        assert_eq!(
            line_faces(&ctx, 2),
            vec![(0, 2, "keyword".to_string())],
            "the line below the edit should still be coloured while it waits"
        );
    }

    #[test]
    fn colour_comes_back_after_an_edit() {
        let (ctx, env) = editor_with("fn one\n/* c */\n");
        define_toy(&ctx, &env);
        colour_fully(&ctx);

        // A space, not a letter: inserting `x` before `fn` would destroy the
        // word boundary and correctly leave no keyword to find.
        eval_str(r#"(progn (goto-char 0) (self-insert " "))"#, &env, &ctx).expect("edit");
        colour_fully(&ctx);

        assert_eq!(
            line_faces(&ctx, 0),
            vec![(1, 3, "keyword".to_string())],
            "the edited line is re-coloured at its new columns"
        );
        assert_eq!(line_faces(&ctx, 1), vec![(0, 7, "comment".to_string())]);
    }

    /// Lines are only ever recorded in order, because each one's entering
    /// state is the previous one's exit. A line out of order has no state to
    /// stand on, so it is refused rather than written somewhere misleading.
    #[test]
    fn the_cache_refuses_a_line_out_of_order() {
        let mut cache = crate::buffer::syntax::SyntaxCache::default();

        assert!(cache.record(0, &vec![], Vec::new(), &vec![]).is_ok());
        assert!(
            cache.record(5, &vec![], Vec::new(), &vec![]).is_err(),
            "line 5 cannot be recorded while lines 1..5 are unknown"
        );
        assert_eq!(cache.valid_to(), 1);
        assert!(cache.record(1, &vec![], Vec::new(), &vec![]).is_ok());
    }

    /// The same rule for the state: a line is entered in the state the line
    /// above it left, and one lexed from any other start is refused.
    #[test]
    fn the_cache_refuses_a_line_entered_in_the_wrong_state() {
        let mut cache = crate::buffer::syntax::SyntaxCache::default();

        // Line 0 opens region 0 and leaves it open.
        assert!(cache.record(0, &vec![], Vec::new(), &vec![0]).is_ok());
        assert_eq!(cache.frontier(), &vec![0]);
        assert!(
            cache.record(1, &vec![], Vec::new(), &vec![]).is_err(),
            "line 1 is entered inside the region line 0 opened"
        );
        assert!(cache.record(1, &vec![0], Vec::new(), &vec![]).is_ok());
        assert_eq!(cache.frontier(), &vec![], "and line 1 closed it");
    }

    /// Untrusting from a line puts the frontier back to the state that line is
    /// entered in -- which the lines above it decided, and the edit did not
    /// touch.
    #[test]
    fn untrusting_a_line_starts_again_from_the_state_it_is_entered_in() {
        let mut cache = crate::buffer::syntax::SyntaxCache::default();
        cache
            .record(0, &vec![], Vec::new(), &vec![0])
            .expect("line 0");
        cache
            .record(1, &vec![0], Vec::new(), &vec![0])
            .expect("line 1");
        cache
            .record(2, &vec![0], Vec::new(), &vec![])
            .expect("line 2");
        assert_eq!(cache.frontier(), &vec![]);

        cache.invalidate_from(1, 2);

        assert_eq!(cache.valid_to(), 2);
        assert_eq!(cache.frontier(), &vec![0], "line 2 is entered inside");
    }

    /// The rule that stops stale colour being painted at columns that have
    /// moved. Only observable between computing a turn and storing it, which
    /// is why those are two calls.
    #[test]
    fn a_turn_computed_against_older_text_is_refused() {
        let (ctx, env) = editor_with("fn one\nfn two\n");
        define_toy(&ctx, &env);

        let turn = ctx.turn_for("*scratch*").expect("there is work to do");
        let coloured = turn.run();

        // The user typed while that was being worked out.
        eval_str(r#"(progn (goto-char 0) (self-insert " "))"#, &env, &ctx).expect("edit");
        ctx.store_turn(&turn, coloured);

        assert_eq!(
            ctx.with_buffer("*scratch*", |b| b.syntax.valid_to())
                .expect("*scratch*"),
            0,
            "nothing computed from the old text may be stored against the new"
        );
    }

    /// A file longer than one turn is coloured over several, and the state has
    /// to be carried across the join -- otherwise a region opened in the first
    /// chunk would be forgotten at the start of the second.
    #[test]
    fn a_region_survives_the_boundary_between_two_turns() {
        let chunk = crate::buffer::syntax::LINES_PER_TURN;
        let mut text = String::from("/* opens\n");
        for line in 0..chunk + 40 {
            text.push_str(&format!("line {line}\n"));
        }
        text.push_str("closes */\n");

        let (ctx, env) = editor_with(&text);
        define_toy(&ctx, &env);

        ctx.highlight_one_turn();
        assert!(
            ctx.with_buffer("*scratch*", |b| b.syntax.valid_to())
                .expect("*scratch*")
                < chunk + 42,
            "one turn should not have finished the whole file"
        );

        colour_fully(&ctx);
        let faced = line_faces(&ctx, chunk + 20);
        assert_eq!(
            faced.len(),
            1,
            "a line well past the first chunk should be one uniform run"
        );
        assert_eq!(
            (faced[0].0, faced[0].2.as_str()),
            (0, "comment"),
            "and it should still be inside the comment opened on line 0"
        );
    }

    /// The same join, where it matters: the last line of the first turn is
    /// the one that closes the comment. The cache keeps the state entering
    /// each line, and a turn that started from the state entering the line
    /// above, rather than the one that line leaves, would carry the comment on
    /// into code.
    #[test]
    fn a_region_closing_on_the_last_line_of_a_turn_ends_there() {
        let chunk = crate::buffer::syntax::LINES_PER_TURN;
        let mut text = String::new();
        for line in 0..chunk - 2 {
            text.push_str(&format!("line {line}\n"));
        }
        text.push_str("/* open\n");
        text.push_str("close */\n");
        text.push_str("fn after\n");

        let (ctx, env) = editor_with(&text);
        define_toy(&ctx, &env);
        colour_fully(&ctx);

        assert_eq!(
            line_faces(&ctx, chunk - 1),
            vec![(0, 8, "comment".to_string())]
        );
        assert_eq!(
            line_faces(&ctx, chunk),
            vec![(0, 2, "keyword".to_string())],
            "the comment closed on the line before, so this one is code"
        );
    }

    /// An edit has the same join in it: the turn that recolours an edited line
    /// starts at that line, in the state the line above it left.
    #[test]
    fn an_edit_below_a_closed_region_does_not_reopen_it() {
        let (ctx, env) = editor_with("/* open\nclose */\nfn after\n");
        define_toy(&ctx, &env);
        colour_fully(&ctx);
        assert_eq!(line_faces(&ctx, 2), vec![(0, 2, "keyword".to_string())]);

        // The end of "fn after": an edit on line 2, below the line that
        // closes the comment.
        eval_str(r#"(progn (goto-char 25) (self-insert " "))"#, &env, &ctx).expect("edit");
        colour_fully(&ctx);

        assert_eq!(
            line_faces(&ctx, 2),
            vec![(0, 2, "keyword".to_string())],
            "line 1 closed the comment, so line 2 starts outside it"
        );
    }

    /// And the other way round: a line entered inside a region that the line
    /// above opened.
    #[test]
    fn an_edit_below_an_opened_region_stays_inside_it() {
        let (ctx, env) = editor_with("fn before\n/* open\nfn inside */\n");
        define_toy(&ctx, &env);
        colour_fully(&ctx);
        assert_eq!(line_faces(&ctx, 2), vec![(0, 12, "comment".to_string())]);

        // The end of "fn inside */", on line 2.
        eval_str(r#"(progn (goto-char 30) (self-insert " "))"#, &env, &ctx).expect("edit");
        colour_fully(&ctx);

        assert_eq!(
            line_faces(&ctx, 2),
            vec![(0, 12, "comment".to_string())],
            "line 1 opened the comment, so line 2 starts inside it"
        );
    }

    /// Undo and redo change the text without going through the two doors an
    /// edit uses, and they still have to say so. Otherwise the colouring of
    /// what they changed is never recomputed, and stays wrong until some later
    /// edit happens to untrust it -- and then only from that edit down.
    #[test]
    fn undo_and_redo_recolour_what_they_change() {
        let (ctx, env) = editor_with("fn one\nfn two\n");
        define_toy(&ctx, &env);
        colour_fully(&ctx);

        eval_str(
            r#"(progn (goto-char 0) (self-insert "/") (self-insert "*"))"#,
            &env,
            &ctx,
        )
        .expect("edit");
        colour_fully(&ctx);
        assert_eq!(line_faces(&ctx, 1), vec![(0, 6, "comment".to_string())]);

        let before = ctx
            .with_buffer("*scratch*", |b| b.version)
            .expect("*scratch*");
        eval_str("(undo)", &env, &ctx).expect("undo");
        assert_ne!(
            ctx.with_buffer("*scratch*", |b| b.version)
                .expect("*scratch*"),
            before,
            "undo changed the text, so it has to change the version"
        );
        colour_fully(&ctx);
        assert_eq!(line_faces(&ctx, 0), vec![(0, 2, "keyword".to_string())]);
        assert_eq!(line_faces(&ctx, 1), vec![(0, 2, "keyword".to_string())]);

        eval_str("(redo)", &env, &ctx).expect("redo");
        colour_fully(&ctx);
        assert_eq!(line_faces(&ctx, 0), vec![(0, 8, "comment".to_string())]);
        assert_eq!(line_faces(&ctx, 1), vec![(0, 6, "comment".to_string())]);
    }

    /// A grammar is configuration, and configuration changes while files are
    /// open: `risp-refresh-vocabulary', or a mode's file evaluated again. What
    /// was coloured under the old grammar has to be redone -- all of it, not
    /// only from wherever the next edit happens to land.
    #[test]
    fn a_grammar_changed_after_colouring_recolours_its_buffers() {
        let (ctx, env) = editor_with("fn one\nfn two\n");
        define_toy(&ctx, &env);
        colour_fully(&ctx);

        eval_str(r#"(add-syntax-rule 'toy "\\btwo\\b" 'type)"#, &env, &ctx).expect("a new rule");
        colour_fully(&ctx);

        assert_eq!(
            line_faces(&ctx, 1),
            vec![(0, 2, "keyword".to_string()), (3, 6, "type".to_string())]
        );
    }

    /// A rule added under a name the mode has already takes the old rule's
    /// place: the old pattern stops colouring, and the new one keeps the
    /// position the old one had among the rules.
    #[test]
    fn a_rule_added_again_under_its_name_replaces_the_old_one_where_it_stood() {
        let (ctx, env) = editor_with("one two three\n");
        define_toy(&ctx, &env);
        eval_str(
            r#"(add-syntax-rule 'toy "\\bone\\b" 'type 0 'words)
               (add-syntax-rule 'toy "\\b(two|three)\\b" 'builtin)
               (add-syntax-rule 'toy "\\b(two|three)\\b" 'type 0 'words)"#,
            &env,
            &ctx,
        )
        .expect("named rules");
        let (count, named_at) = ctx
            .modes(|modes| {
                modes.get("toy").map(|mode| {
                    let rules = &mode.grammar.rules;
                    (
                        rules.len(),
                        rules
                            .iter()
                            .position(|rule| rule.name.as_deref() == Some("words")),
                    )
                })
            })
            .expect("toy is defined");
        // fn, the named rule, and the unnamed one after it.
        assert_eq!((count, named_at), (3, Some(1)));
        colour_fully(&ctx);
        // Of the two rules for two and three, the named one comes first and
        // so wins; one is not coloured by anything now.
        assert_eq!(
            line_faces(&ctx, 0),
            vec![(4, 7, "type".to_string()), (8, 13, "type".to_string())]
        );
    }

    /// The text has not changed, so the version has not either -- which is
    /// why the cache has to remember which mode it was computed in.
    #[test]
    fn a_buffer_put_into_another_mode_is_recoloured_in_it() {
        let (ctx, env) = editor_with("fn one\n");
        define_toy(&ctx, &env);
        // Before anything is coloured, so that the only thing that changes
        // below is which mode the buffer is in.
        eval_str(
            r#"(progn (make-mode 'other) (add-syntax-rule 'other "\\bone\\b" 'type))"#,
            &env,
            &ctx,
        )
        .expect("another mode");
        colour_fully(&ctx);
        assert_eq!(line_faces(&ctx, 0), vec![(0, 2, "keyword".to_string())]);

        eval_str("(set-major-mode 'other)", &env, &ctx).expect("into the other mode");
        colour_fully(&ctx);

        assert_eq!(line_faces(&ctx, 0), vec![(3, 6, "type".to_string())]);
    }

    #[test]
    fn the_highlighter_sleeps_once_every_buffer_is_coloured() {
        // Woken by changes rather than by a clock: with nothing behind, it
        // waits, and running the editor's work takes no step at all.
        let (ctx, env) = editor_with("fn one\nfn two\n");
        define_toy(&ctx, &env);
        colour_fully(&ctx);
        let highlighter = ctx
            .work()
            .jobs()
            .into_iter()
            .find(|job| job.name == "highlighter")
            .expect("the editor runs a highlighter");
        assert_eq!(highlighter.place, Place::Waiting);
        assert!(highlighter.steps > 0, "and it did colour");
        let steps = highlighter.steps;
        ctx.work().run_for(&ctx, Duration::from_secs(10));
        let after = ctx
            .work()
            .jobs()
            .into_iter()
            .find(|job| job.name == "highlighter")
            .map(|job| job.steps);
        assert_eq!(
            after,
            Some(steps),
            "ten idle seconds, and not one step of its own"
        );
    }

    /// A state names regions by their place in the grammar, and making a mode
    /// again, as the first line of every mode's file does, empties the
    /// grammar. A state from before can name a region that is no longer there,
    /// and handed to the lexer it would be an index out of bounds on the
    /// executor, which would stop colouring and every job that shares it.
    #[test]
    fn a_remade_mode_does_not_inherit_states_from_its_old_grammar() {
        let (ctx, env) = editor_with("\"open\nstill\nclose\"\nfn x\n");
        eval_str(
            r#"(progn (make-mode 'toy)
                      (add-syntax-region 'toy "/\\*" "\\*/" 'comment)
                      (add-syntax-region 'toy "\"" "\"" 'string))"#,
            &env,
            &ctx,
        )
        .expect("two regions");
        ctx.with_buffer_mut("*scratch*", |b| b.current_mode = "toy".into());
        colour_fully(&ctx);
        assert_eq!(line_faces(&ctx, 1), vec![(0, 5, "string".to_string())]);

        // Made again with only the first of its regions, and then an edit on
        // line 2 -- inside the old string -- so that the next turn would start
        // from a state the old grammar left behind.
        eval_str(
            r#"(progn (make-mode 'toy) (add-syntax-region 'toy "/\\*" "\\*/" 'comment))"#,
            &env,
            &ctx,
        )
        .expect("remade");
        eval_str(r#"(progn (goto-char 13) (self-insert " "))"#, &env, &ctx).expect("edit");
        colour_fully(&ctx);

        assert!(
            line_faces(&ctx, 1).is_empty(),
            "nothing in the new grammar colours that line, got {:?}",
            line_faces(&ctx, 1)
        );
    }

    /// Made again, a mode was replaced by an empty one: the keys, the hooks
    /// and the completion other modules had given it went too, each time its
    /// file was loaded again.
    #[test]
    fn a_remade_mode_keeps_what_others_gave_it_and_starts_its_grammar_again() {
        let (ctx, env) = editor_with("");
        eval_str(
            r#"(progn (make-mode 'toy)
                      (add-syntax-rule 'toy "\\bfn\\b" 'keyword)
                      (set-syntax-pairs 'toy "()")
                      (define-key 'toy "C-c a" 'forward-char)
                      (defun toy-setup () nil)
                      (add-hook 'toy "find-file-hook" 'toy-setup)
                      (make-mode 'toy)
                      (add-syntax-rule 'toy "\\bfn\\b" 'keyword))"#,
            &env,
            &ctx,
        )
        .expect("the mode, made twice");
        let (rules, table, hooks) = ctx.modes(|modes| {
            let mode = modes.get("toy").expect("the mode");
            (
                mode.grammar.rules.len(),
                mode.syntax_table.is_some(),
                mode.hooks.get("find-file-hook").map_or(0, Vec::len),
            )
        });
        assert_eq!(rules, 1, "the rule once, not twice");
        assert!(!table, "the table starts again");
        assert_eq!(hooks, 1, "the hook is kept");
        ctx.with_buffer_mut("*scratch*", |b| b.current_mode = "toy".into());
        assert!(
            eval_str(r#"(key-binding "C-c a")"#, &env, &ctx)
                .expect("asking")
                .is_truthy(),
            "and the key"
        );
    }

    #[test]
    fn a_buffer_whose_mode_has_no_grammar_is_left_alone() {
        let (ctx, _env) = editor_with("fn one\nfn two\n");
        colour_fully(&ctx);

        assert!(
            line_faces(&ctx, 0).is_empty(),
            "fundamental mode colours nothing"
        );
    }

    /// Interning is what keeps the cache proportional to the interesting parts
    /// of a file rather than to the file.
    #[test]
    fn the_cache_interns_the_states_it_sees() {
        let (ctx, env) = editor_with("fn a\nfn b\nfn c\n/* open\nstill\nclose */\n");
        define_toy(&ctx, &env);
        colour_fully(&ctx);

        assert_eq!(
            ctx.with_buffer("*scratch*", |b| b.syntax.distinct_states())
                .expect("*scratch*"),
            2,
            "six lines, but only two states: inside the comment and outside it"
        );
    }

    // -----------------------------------------------------------------------
    // Reaching the screen
    // -----------------------------------------------------------------------

    #[test]
    fn coloured_lines_reach_the_frame() {
        let (ctx, env) = editor_with("fn one\n");
        define_toy(&ctx, &env);
        colour_fully(&ctx);

        let frame = ctx.snapshot(&env, W, H);
        let view = frame.focused_view().expect("a focused window");
        assert!(
            view.highlights.iter().any(|h| {
                h.row == 0 && h.start_col == 0 && h.end_col == 2 && h.face == Face::KEYWORD
            }),
            "the keyword should be in the frame, got {:?}",
            view.highlights
        );
    }

    /// The region is pushed after the syntax so the renderer, which draws later
    /// entries over earlier ones, keeps a selection visible on top of colour.
    #[test]
    fn the_region_is_drawn_over_the_colouring() {
        let (ctx, env) = editor_with("fn one\n");
        define_toy(&ctx, &env);
        colour_fully(&ctx);
        eval_str("(progn (goto-char 0) (set-mark 6))", &env, &ctx).expect("a region");

        let frame = ctx.snapshot(&env, W, H);
        let view = frame.focused_view().expect("a focused window");
        let syntax = view
            .highlights
            .iter()
            .position(|h| h.face == Face::KEYWORD)
            .expect("the keyword");
        let region = view
            .highlights
            .iter()
            .position(|h| h.face == Face::REGION)
            .expect("the region");

        assert!(syntax < region, "the region must be drawn last");
    }

    #[test]
    fn an_uncoloured_buffer_contributes_no_highlights() {
        let (ctx, env) = editor_with("fn one\n");
        define_toy(&ctx, &env);
        // Deliberately not coloured: this is what a large file looks like for
        // the first moments after it opens.
        let frame = ctx.snapshot(&env, W, H);
        let view = frame.focused_view().expect("a focused window");
        assert!(view.highlights.is_empty(), "plain text, not a wait");
    }

    // -----------------------------------------------------------------------
    // Modules
    // -----------------------------------------------------------------------

    #[test]
    fn add_auto_mode_decides_the_mode_a_file_opens_in() {
        let (ctx, env) = editor_with("");
        eval_str(
            r#"(progn (make-mode 'toy) (add-auto-mode "\\.toy$" 'toy))"#,
            &env,
            &ctx,
        )
        .expect("add-auto-mode");

        assert_eq!(ctx.auto_mode_for("/tmp/thing.toy").unwrap().mode, "toy");
        assert!(ctx.auto_mode_for("/tmp/thing.txt").is_none());
    }

    /// Overlapping patterns are common, so which wins has to be a decision
    /// somebody made rather than whichever happened to be looked at first.
    #[test]
    fn the_first_matching_auto_mode_wins() {
        let (ctx, env) = editor_with("");
        eval_str(
            r#"(progn (make-mode 'special) (make-mode 'general)
                      (add-auto-mode "build\\.rs$" 'special)
                      (add-auto-mode "\\.rs$" 'general))"#,
            &env,
            &ctx,
        )
        .expect("add-auto-mode");

        assert_eq!(ctx.auto_mode_for("build.rs").unwrap().mode, "special");
        assert_eq!(ctx.auto_mode_for("main.rs").unwrap().mode, "general");
    }

    #[test]
    fn a_file_opens_in_the_mode_its_name_claims() {
        let (ctx, env) = editor_with("");
        let path = std::env::temp_dir().join("rsedit-syntax-auto-mode.toy");
        std::fs::write(&path, "fn one\n").expect("writing the file");

        eval_str(
            &format!(
                r#"(progn (make-mode 'toy) (add-auto-mode "\\.toy$" 'toy) (find-file "{}"))"#,
                path.display()
            ),
            &env,
            &ctx,
        )
        .expect("find-file");

        assert_eq!(
            ctx.with_buffer("rsedit-syntax-auto-mode.toy", |b| b.current_mode.clone())
                .expect("rsedit-syntax-auto-mode.toy"),
            "toy"
        );
        let _ = std::fs::remove_file(&path);
    }

    /// The module that ships, loaded the way a user would load it.
    #[test]
    fn the_rust_module_defines_a_working_grammar() {
        let (ctx, env) = editor_with("");
        eval_str(
            include_str!("../../lisp/languages/rust-mode.lisp"),
            &env,
            &ctx,
        )
        .expect("loading rust-mode");

        assert_eq!(ctx.auto_mode_for("src/main.rs").unwrap().mode, "rust-mode");
        let grammar = grammar_of(&ctx, "rust-mode");

        assert_eq!(
            faces(&grammar, "pub fn main() {", &vec![]),
            vec![
                (0, 3, "keyword".to_string()),
                (4, 6, "keyword".to_string()),
                (7, 11, "function".to_string()),
            ]
        );
        assert_eq!(
            faces(&grammar, r#"let s = "a \" b"; // done"#, &vec![]),
            vec![
                (0, 3, "keyword".to_string()),
                (8, 16, "string".to_string()),
                (18, 25, "comment".to_string()),
            ],
            "the escaped quote must not end the string"
        );
    }

    /// The two faces the module invents exist only because it named them --
    /// which is the whole reason the face set was opened up.
    #[test]
    fn the_rust_module_defines_faces_the_editor_never_heard_of() {
        let (ctx, env) = editor_with("");
        eval_str(
            include_str!("../../lisp/languages/rust-mode.lisp"),
            &env,
            &ctx,
        )
        .expect("loading rust-mode");

        let doc = Face::named("doc-comment").expect("the module should have defined it");
        assert_ne!(doc, Face::DEFAULT);
        assert_eq!(
            faces(&grammar_of(&ctx, "rust-mode"), "/// docs", &vec![]),
            vec![(0, 8, "doc-comment".to_string())]
        );
        assert!(
            ctx.face_style(doc).italic,
            "and given it an appearance of its own"
        );
    }

    // -----------------------------------------------------------------------
    // Telling the renderer that more colour is coming
    // -----------------------------------------------------------------------
    //
    // Colour is computed in the background, and a renderer waiting for input
    // would sleep through its arrival: the file would stay plain until a key
    // was pressed. These pin what tells the renderer to look again.

    #[test]
    fn a_buffer_waiting_to_be_coloured_says_so_in_its_frame() {
        let (ctx, env) = editor_with("fn one\nfn two\n");
        define_toy(&ctx, &env);

        assert!(
            ctx.snapshot(&env, W, H).colouring_pending,
            "nothing has been coloured yet, so more is on its way"
        );
    }

    #[test]
    fn a_fully_coloured_buffer_stops_asking_to_be_redrawn() {
        let (ctx, env) = editor_with("fn one\nfn two\n");
        define_toy(&ctx, &env);
        colour_fully(&ctx);

        assert!(!ctx.snapshot(&env, W, H).colouring_pending);
    }

    /// An edit is what puts the worker back to work, so it is what puts the
    /// renderer back on a timer.
    #[test]
    fn an_edit_asks_for_redrawing_again() {
        let (ctx, env) = editor_with("fn one\nfn two\n");
        define_toy(&ctx, &env);
        colour_fully(&ctx);
        assert!(!ctx.snapshot(&env, W, H).colouring_pending);

        eval_str(
            r#"(progn (end-of-buffer) (insert "fn three\n"))"#,
            &env,
            &ctx,
        )
        .expect("an edit");

        assert!(ctx.snapshot(&env, W, H).colouring_pending);
        colour_fully(&ctx);
        assert!(!ctx.snapshot(&env, W, H).colouring_pending);
    }

    /// A mode with no grammar never catches up, since there is nothing to
    /// catch up to: read as behind, it would put the renderer on a timer of one
    /// turn for good, for a file whose colours cannot change.
    #[test]
    fn a_buffer_with_no_grammar_never_asks_to_be_redrawn() {
        let (ctx, env) = editor_with("plain text\nwith no mode\n");

        assert!(
            !ctx.snapshot(&env, W, H).colouring_pending,
            "fundamental-mode has no grammar, so there is no colour to wait for"
        );
    }

    /// A buffer nobody is looking at is still work in flight, and the turn it
    /// takes is a turn the visible buffer does not get.
    #[test]
    fn colouring_a_buffer_that_is_off_screen_still_asks_for_redrawing() {
        let (ctx, env) = editor_with("fn one\n");
        define_toy(&ctx, &env);
        colour_fully(&ctx);
        assert!(!ctx.snapshot(&env, W, H).colouring_pending);

        eval_str(
            r#"(progn (buffer-create "other" 'toy)
                      (switch-to-buffer "other")
                      (insert "fn hidden\n")
                      (switch-to-buffer "*scratch*"))"#,
            &env,
            &ctx,
        )
        .expect("a second buffer");

        assert!(
            ctx.snapshot(&env, W, H).colouring_pending,
            "the other buffer is behind even though it is not on screen"
        );
    }

    /// What the renderer actually asks. With colour outstanding it may sleep
    /// no longer than one turn; with nothing outstanding it may sleep forever,
    /// which is what keeps an idle editor free.
    #[test]
    fn the_renderer_is_told_to_wake_for_colour_and_then_told_to_stop() {
        let (ctx, env) = editor_with("fn one\nfn two\n");
        define_toy(&ctx, &env);
        // The editor boots with a welcome message, and a message that has not
        // expired is a second, perfectly real reason to wake. Taken away here
        // so that what is left to measure is the colouring alone.
        eval_str("(setq echo-message-timeout nil)", &env, &ctx).expect("no message timeout");

        let frame = ctx.snapshot(&env, W, H);
        assert_eq!(
            ctx.next_redraw_in(&env, &frame),
            Some(crate::editor::TURN_INTERVAL)
        );

        colour_fully(&ctx);
        let frame = ctx.snapshot(&env, W, H);
        assert_eq!(
            ctx.next_redraw_in(&env, &frame),
            None,
            "nothing left to draw and nothing expiring: block indefinitely"
        );
    }

    /// Two reasons to wake, and the sooner one wins -- otherwise a message
    /// about to expire would sit on screen until the colouring happened to
    /// finish.
    #[test]
    fn the_sooner_of_the_two_reasons_to_wake_is_the_one_reported() {
        let (ctx, env) = editor_with("fn one\n");
        define_toy(&ctx, &env);
        eval_str("(setq echo-message-timeout 5)", &env, &ctx).expect("a long timeout");
        ctx.set_echo_message("something happened");

        let frame = ctx.snapshot(&env, W, H);
        let waited = ctx
            .next_redraw_in(&env, &frame)
            .expect("colour is outstanding");
        assert_eq!(
            waited,
            crate::editor::TURN_INTERVAL,
            "the turn comes long before the five-second message expires"
        );
        assert!(
            ctx.echo_expiry_in(&env).expect("the message is pending") > waited,
            "and the message really was the later of the two"
        );
    }

    /// The worker and the frame have to agree about what "behind" means. They
    /// ask one function, so this is really a test that nobody has quietly
    /// given them two.
    #[test]
    fn the_frame_and_the_worker_agree_about_what_is_left_to_do() {
        let (ctx, env) = editor_with("fn one\nfn two\nfn three\n");
        define_toy(&ctx, &env);

        for _ in 0..60 {
            let pending = ctx.snapshot(&env, W, H).colouring_pending;
            let has_work = ctx.turn_for("*scratch*").is_some();
            assert_eq!(
                pending, has_work,
                "the frame says {pending} and the worker says {has_work}"
            );
            if !has_work {
                return;
            }
            ctx.highlight_one_turn();
        }
        panic!("the colouring never finished");
    }
}
