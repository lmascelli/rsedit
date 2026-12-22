//! The searches and walks of Emacs Lisp around point: `re-search-forward`,
//! `re-search-backward`, `looking-at`, `char-after`, `char-before`,
//! `line-beginning-position`, `line-end-position` and `skip-chars-forward`
//! and `-backward`, with the cases Emacs's manual gives, and the backward and
//! anchored searches against one that tries every position.
//!
//! Design: `doc/architettura-editor.typ, <intorno-punto>`.
#[cfg(test)]
mod tests {
    use crate::buffer::{BufferTrait, Utf8Text, gap_buffer::GapBuffer};
    use crate::editor::{EditorState, create_global_env};
    use crate::text::search::{BufferRegexp, Spans};
    use regex::{Regex, RegexBuilder};
    use risp::{Env, EvalError, LispExp, Parser, eval, write_readable};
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

    /// Runs SRC and returns its answer as Lisp prints it.
    fn answer(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> String {
        write_readable(&run(src, env, ctx)).expect("a value that prints")
    }

    /// Returns an editor whose current buffer holds TEXT, point at POINT.
    fn editor(text: &str, point: usize) -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        ctx.with_current_buffer_mut(|b| {
            b.text = GapBuffer::from(text);
            let (line, column) = b.text.cursor_1d_to_2d(point);
            b.text.cursor_move(line, column);
        });
        (ctx, env)
    }

    fn point(ctx: &Ctx) -> usize {
        ctx.with_current_buffer(|b| b.text.cursor_pos_1d())
    }

    /// Returns the condition SRC signals, or panics when it does not fail.
    fn condition(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> String {
        match eval_str(src, env, ctx) {
            Err(EvalError::Signal { symbol, .. }) => write_readable(&symbol).unwrap(),
            Err(other) => format!("{other:?}"),
            Ok(value) => panic!("{src} answered {value:?}, and was to fail"),
        }
    }

    // ----------------------------------------------------------------
    // Against a search that tries every position
    // ----------------------------------------------------------------

    /// The patterns tried: anchors, word boundaries, empty matches, groups that
    /// take no part, and characters of more than one byte.
    const PATTERNS: &[&str] = &[
        "a+", "a*", "^a", "a$", r"\bab", r"\B", "(a)|(b)", "b?a", "x|ab", "(?:ab)+", "€+", "^",
        "$", "", "a.b", "(a+)(b*)", r"\w+", "^$",
    ];

    /// Returns a text of LEN characters drawn from a few, by a fixed sequence.
    fn text_of(len: usize, seed: u64) -> String {
        let alphabet: Vec<char> = "aab b\n€x_a".chars().collect();
        let mut state = seed;
        (0..len)
            .map(|_| {
                state = state
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                alphabet[(state >> 33) as usize % alphabet.len()]
            })
            .collect()
    }

    fn engine(pattern: &str) -> Regex {
        RegexBuilder::new(pattern).multi_line(true).build().unwrap()
    }

    /// The match that begins at character AT of a text cut at byte CUT, by a
    /// search forward from AT that found it there.
    fn begins_at(regex: &Regex, copy: &Utf8Text, cut: usize, at: usize) -> Option<Spans> {
        let haystack = &copy.as_str()[..cut];
        let from = copy.byte_of(at)?;
        let captures = regex.captures_at(haystack, from)?;
        (captures.get(0)?.start() == from).then(|| {
            captures
                .iter()
                .map(|group| group.map(|m| (copy.char_of(m.start()), copy.char_of(m.end()))))
                .collect()
        })
    }

    /// Every position tried, back from ORIGIN: what Emacs does.
    fn backward_by_every_position(
        regex: &Regex,
        copy: &Utf8Text,
        origin: usize,
        floor: usize,
    ) -> Option<Spans> {
        let cut = copy.byte_of(origin)?;
        (floor..=origin)
            .rev()
            .find_map(|at| begins_at(regex, copy, cut, at))
    }

    fn check_against_every_position(text: &str, origins: impl Iterator<Item = usize>) {
        let copy = Utf8Text::of(text.chars());
        let len = text.chars().count();
        let origins: Vec<usize> = origins.collect();
        for pattern in PATTERNS {
            let ours = BufferRegexp::new(pattern, false).unwrap();
            let theirs = engine(pattern);
            for &origin in &origins {
                for floor in [0, origin / 2, origin.saturating_sub(3), origin] {
                    assert_eq!(
                        ours.backward(&copy, origin, floor),
                        backward_by_every_position(&theirs, &copy, origin, floor),
                        "backward {pattern:?} from {origin} to {floor} in {text:?}"
                    );
                }
                for limit in [origin, (origin + 5).min(len), len] {
                    assert_eq!(
                        ours.at(&copy, origin, limit),
                        begins_at(&theirs, &copy, copy.byte_of(limit).unwrap(), origin),
                        "at {pattern:?} at {origin} up to {limit} in {text:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn backward_and_anchored_searches_answer_as_trying_every_position_does() {
        for seed in 0..12 {
            let text = text_of(60, seed);
            let len = text.chars().count();
            check_against_every_position(&text, 0..=len);
        }
    }

    /// Every position tried, back from ORIGIN, with the pattern anchored on
    /// what follows it: right only for a pattern that looks at nothing before
    /// its match, and quick, which trying every position unanchored is not
    /// in a text this long.
    fn backward_anchored_on_the_rest(
        pattern: &str,
        copy: &Utf8Text,
        origin: usize,
        floor: usize,
    ) -> Option<Spans> {
        let anchored = engine(&format!(r"\A(?:{pattern})"));
        let cut = copy.byte_of(origin)?;
        (floor..=origin).rev().find_map(|at| {
            let from = copy.byte_of(at)?;
            let captures = anchored.captures(&copy.as_str()[from..cut])?;
            Some(
                captures
                    .iter()
                    .map(|group| {
                        group
                            .map(|m| (copy.char_of(from + m.start()), copy.char_of(from + m.end())))
                    })
                    .collect(),
            )
        })
    }

    #[test]
    fn a_backward_search_past_its_first_windows_answers_as_trying_every_position_does() {
        // Sparse matches in a text wider than several windows, so that the
        // search widens them before it finds one; of characters of three
        // bytes, so that a window's edge falls inside one.
        let mut chars: Vec<char> = "€".repeat(12_000).chars().collect();
        for (at, word) in [(5, "ab"), (2_000, "aab"), (9_000, "a€b")] {
            for (offset, c) in word.chars().enumerate() {
                chars[at + offset] = c;
            }
        }
        let text: String = chars.into_iter().collect();
        let len = text.chars().count();
        let copy = Utf8Text::of(text.chars());
        for pattern in ["a+", "ab|b", "(a)(€)?b", "b€*a", "€€€a"] {
            let ours = BufferRegexp::new(pattern, false).unwrap();
            for origin in [len, len - 1, 10_000, 9_002, 9_001, 2_001, 10, 6, 0] {
                for floor in [0, 3_000] {
                    assert_eq!(
                        ours.backward(&copy, origin, floor.min(origin)),
                        backward_anchored_on_the_rest(pattern, &copy, origin, floor.min(origin)),
                        "backward {pattern:?} from {origin} to {floor}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_backward_search_finds_the_match_that_starts_last_not_the_last_walked() {
        let copy = Utf8Text::of("aaa".chars());
        let regexp = BufferRegexp::new("a+", false).unwrap();
        assert_eq!(regexp.backward(&copy, 3, 0), Some(vec![Some((2, 3))]));
    }

    // ----------------------------------------------------------------
    // re-search-forward and re-search-backward
    // ----------------------------------------------------------------

    #[test]
    fn a_forward_search_moves_to_the_end_of_the_match_and_records_it() {
        let (ctx, env) = editor("see main.rs:42 and lib.rs:7", 0);
        assert_eq!(
            answer(r#"(re-search-forward "([a-z.]+):([0-9]+)")"#, &env, &ctx),
            "14"
        );
        assert_eq!(point(&ctx), 14);
        assert_eq!(answer("(match-beginning 0)", &env, &ctx), "4");
        assert_eq!(answer("(match-string 1)", &env, &ctx), "\"main.rs\"");
        assert_eq!(answer("(match-string 2 nil)", &env, &ctx), "\"42\"");
        assert_eq!(answer("(match-data)", &env, &ctx), "(4 14 4 11 12 14)");
        // On from where it stopped.
        run(r#"(re-search-forward "([a-z.]+):([0-9]+)")"#, &env, &ctx);
        assert_eq!(answer("(match-string 1)", &env, &ctx), "\"lib.rs\"");
    }

    #[test]
    fn a_search_that_finds_nothing_does_what_noerror_says() {
        let (ctx, env) = editor("abc", 1);
        assert_eq!(
            condition(r#"(re-search-forward "z")"#, &env, &ctx),
            "search-failed"
        );
        assert_eq!(point(&ctx), 1);
        assert_eq!(
            answer(r#"(re-search-forward "z" nil t)"#, &env, &ctx),
            "nil"
        );
        assert_eq!(point(&ctx), 1);
        assert_eq!(
            answer(r#"(re-search-forward "z" nil 'move)"#, &env, &ctx),
            "nil"
        );
        assert_eq!(point(&ctx), 3, "to the bound, the end");
        assert_eq!(
            answer(r#"(re-search-backward "z" 1 'move)"#, &env, &ctx),
            "nil"
        );
        assert_eq!(point(&ctx), 1, "to the bound given");
    }

    #[test]
    fn a_match_has_to_end_by_the_bound() {
        let (ctx, env) = editor("aaaa", 0);
        assert_eq!(answer(r#"(re-search-forward "a+" 2)"#, &env, &ctx), "2");
        assert_eq!(answer("(match-data)", &env, &ctx), "(0 2)");
        let (ctx, env) = editor("xx abc", 0);
        assert_eq!(
            answer(r#"(re-search-forward "abc" 5 t)"#, &env, &ctx),
            "nil"
        );
        let (ctx, env) = editor("abc", 2);
        assert!(
            format!("{:?}", eval_str(r#"(re-search-forward "c" 1)"#, &env, &ctx))
                .contains("wrong side")
        );
    }

    #[test]
    fn count_finds_a_later_match_and_a_negative_one_searches_back() {
        let (ctx, env) = editor("a1 a2 a3 a4", 0);
        assert_eq!(
            answer(r#"(re-search-forward "a[0-9]" nil nil 3)"#, &env, &ctx),
            "8"
        );
        assert_eq!(answer("(match-string 0)", &env, &ctx), "\"a3\"");
        assert_eq!(
            answer(r#"(re-search-forward "a[0-9]" nil nil -2)"#, &env, &ctx),
            "3"
        );
        assert_eq!(answer("(match-string 0)", &env, &ctx), "\"a2\"");
    }

    #[test]
    fn a_backward_search_moves_to_the_start_of_the_match_that_starts_last() {
        let (ctx, env) = editor("fn a() {}\nfn b() {}\n", 18);
        assert_eq!(
            answer(r#"(re-search-backward "^fn (.)")"#, &env, &ctx),
            "10"
        );
        assert_eq!(answer("(match-string 1)", &env, &ctx), "\"b\"");
        let (ctx, env) = editor("aaa", 3);
        assert_eq!(answer(r#"(re-search-backward "a+")"#, &env, &ctx), "2");
        assert_eq!(answer("(match-data)", &env, &ctx), "(2 3)");
    }

    #[test]
    fn case_follows_case_fold_search() {
        let (ctx, env) = editor("Hello", 0);
        assert_eq!(
            answer(r#"(re-search-forward "hello" nil t)"#, &env, &ctx),
            "5"
        );
        let (ctx, env) = editor("Hello", 0);
        run("(setq case-fold-search nil)", &env, &ctx);
        assert_eq!(
            answer(r#"(re-search-forward "hello" nil t)"#, &env, &ctx),
            "nil"
        );
    }

    #[test]
    fn a_narrowed_buffer_is_searched_in_its_part() {
        let (ctx, env) = editor("one two three", 0);
        run("(narrow-to-region 4 7)", &env, &ctx);
        assert_eq!(
            answer(r#"(re-search-forward "three" nil t)"#, &env, &ctx),
            "nil"
        );
        assert_eq!(answer(r#"(re-search-forward "o+" nil t)"#, &env, &ctx), "7");
        assert_eq!(
            answer(r#"(re-search-backward "one" nil t)"#, &env, &ctx),
            "nil"
        );
    }

    #[test]
    fn a_pattern_that_does_not_compile_signals_invalid_regexp() {
        let (ctx, env) = editor("abc", 0);
        assert_eq!(
            condition(r#"(re-search-forward "(")"#, &env, &ctx),
            "invalid-regexp"
        );
        assert_eq!(
            condition(r#"(looking-at "[")"#, &env, &ctx),
            "invalid-regexp"
        );
    }

    // ----------------------------------------------------------------
    // looking-at
    // ----------------------------------------------------------------

    #[test]
    fn looking_at_matches_from_point_without_moving_it() {
        let (ctx, env) = editor("  foo(bar)", 2);
        assert_eq!(answer(r#"(looking-at "([a-z]+)\\(")"#, &env, &ctx), "t");
        assert_eq!(point(&ctx), 2);
        assert_eq!(answer("(match-string 1)", &env, &ctx), "\"foo\"");
        assert_eq!(
            answer(r#"(looking-at "bar")"#, &env, &ctx),
            "nil",
            "not further on"
        );
        // INHIBIT-MODIFY leaves the data of the match before.
        assert_eq!(answer(r#"(looking-at "f" t)"#, &env, &ctx), "t");
        assert_eq!(answer("(match-string 1)", &env, &ctx), "\"foo\"");
    }

    #[test]
    fn looking_at_sees_what_comes_before_point() {
        let (ctx, env) = editor("ab\ncd", 1);
        assert_eq!(answer(r#"(looking-at "^b")"#, &env, &ctx), "nil");
        assert_eq!(answer(r#"(looking-at "\\bb")"#, &env, &ctx), "nil");
        assert_eq!(answer(r#"(looking-at "\\Bb")"#, &env, &ctx), "t");
        run("(goto-char 3)", &env, &ctx);
        assert_eq!(answer(r#"(looking-at "^c")"#, &env, &ctx), "t");
        run("(goto-char 2)", &env, &ctx);
        assert_eq!(answer(r#"(looking-at "$")"#, &env, &ctx), "t");
    }

    // ----------------------------------------------------------------
    // Characters and lines
    // ----------------------------------------------------------------

    #[test]
    fn char_after_and_char_before_answer_codes_and_nil_at_the_ends() {
        let (ctx, env) = editor("aè\n", 1);
        assert_eq!(answer("(char-after)", &env, &ctx), "232");
        assert_eq!(answer("(char-before)", &env, &ctx), "97");
        assert_eq!(
            answer("(char-to-string (char-after 1))", &env, &ctx),
            "\"è\""
        );
        assert_eq!(answer("(char-after 2)", &env, &ctx), "10");
        assert_eq!(answer("(char-after 3)", &env, &ctx), "nil", "at the end");
        assert_eq!(answer("(char-before 0)", &env, &ctx), "nil", "at the start");
        assert_eq!(answer("(char-after -1)", &env, &ctx), "nil");
        assert_eq!(answer("(char-after 99)", &env, &ctx), "nil");
        run("(narrow-to-region 1 2)", &env, &ctx);
        assert_eq!(answer("(char-after 2)", &env, &ctx), "nil", "past the part");
        assert_eq!(
            answer("(char-before 1)", &env, &ctx),
            "nil",
            "before the part"
        );
    }

    #[test]
    fn a_line_s_ends_are_found_without_moving_point() {
        // "one" is 0-3, "two" 4-7, "three" 8-13.
        let (ctx, env) = editor("one\ntwo\nthree", 5);
        for (src, expected) in [
            ("(line-beginning-position)", "4"),
            ("(line-end-position)", "7"),
            ("(line-beginning-position 2)", "8"),
            ("(line-end-position 2)", "13"),
            ("(line-beginning-position 0)", "0"),
            ("(line-end-position 0)", "3"),
            ("(line-beginning-position 10)", "13"),
            ("(line-end-position 10)", "13"),
            ("(line-beginning-position -5)", "0"),
            ("(line-end-position -5)", "3"),
        ] {
            assert_eq!(answer(src, &env, &ctx), expected, "{src}");
        }
        assert_eq!(point(&ctx), 5);
    }

    #[test]
    fn a_line_s_ends_stay_in_the_part_narrowing_leaves() {
        let (ctx, env) = editor("one\ntwo\nthree", 5);
        run("(narrow-to-region 5 10)", &env, &ctx);
        assert_eq!(answer("(line-beginning-position)", &env, &ctx), "5");
        assert_eq!(answer("(line-end-position 2)", &env, &ctx), "10");
        assert_eq!(answer("(line-beginning-position 9)", &env, &ctx), "10");
    }

    // ----------------------------------------------------------------
    // skip-chars-forward and -backward
    // ----------------------------------------------------------------

    #[test]
    fn skipping_moves_over_the_set_and_answers_the_distance() {
        let (ctx, env) = editor(" \t foo123 bar\nnext", 0);
        assert_eq!(answer(r#"(skip-chars-forward " \t")"#, &env, &ctx), "3");
        assert_eq!(answer(r#"(skip-chars-forward "a-z")"#, &env, &ctx), "3");
        assert_eq!(
            answer(r#"(skip-chars-forward "[:digit:]")"#, &env, &ctx),
            "3"
        );
        assert_eq!(answer(r#"(skip-chars-forward "^\n")"#, &env, &ctx), "4");
        assert_eq!(point(&ctx), 13);
        assert_eq!(answer(r#"(skip-chars-backward "a-z")"#, &env, &ctx), "-3");
        assert_eq!(answer(r#"(skip-chars-backward "^ ")"#, &env, &ctx), "0");
        assert_eq!(
            answer(r#"(skip-chars-backward " [:alnum:]")"#, &env, &ctx),
            "-8"
        );
        assert_eq!(point(&ctx), 2, "stopped by the tab");
    }

    #[test]
    fn skipping_stops_at_the_limit() {
        let (ctx, env) = editor("aaaaaa", 0);
        assert_eq!(answer(r#"(skip-chars-forward "a" 2)"#, &env, &ctx), "2");
        assert_eq!(
            answer(r#"(skip-chars-forward "a" 1)"#, &env, &ctx),
            "0",
            "behind point"
        );
        assert_eq!(answer(r#"(skip-chars-backward "a" 1)"#, &env, &ctx), "-1");
    }

    #[test]
    fn a_set_quotes_ranges_and_dashes_as_emacs_does() {
        let (ctx, env) = editor("^-a]\\z", 0);
        assert_eq!(answer(r#"(skip-chars-forward "\\^-")"#, &env, &ctx), "2");
        assert_eq!(answer(r#"(skip-chars-forward "a]\\\\")"#, &env, &ctx), "3");
        assert_eq!(
            answer(r#"(skip-chars-forward "z-a")"#, &env, &ctx),
            "0",
            "a backward range"
        );
        assert!(
            format!(
                "{:?}",
                eval_str(r#"(skip-chars-forward "[:nothing:]")"#, &env, &ctx)
            )
            .contains("nothing")
        );
    }
}
