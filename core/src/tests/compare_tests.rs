//! What differs between two texts: that the blocks turn one into the other,
//! that no fewer units would do, where a block is put, which blanks count,
//! and the primitive over strings and buffers.
//!
//! Design: `doc/architettura-editor.typ, <confronto>`.
#[cfg(test)]
mod tests {
    use crate::buffer::gap_buffer::GapBuffer;
    use crate::editor::{EditorState, create_global_env};
    use crate::text::compare::{Blanks, Block, Options, Unit, compare};
    use risp::{Env, EvalError, LispExp, Parser, eval};
    use std::sync::Arc;

    type Ctx = EditorState<GapBuffer>;

    const LINES: Options = Options {
        unit: Unit::Line,
        blanks: Blanks::Count,
        fold_case: false,
    };

    const UNITS: [Unit; 3] = [Unit::Line, Unit::Word, Unit::Char];

    /// Returns the blocks of a comparison nothing stops.
    fn blocks(old: &str, new: &str, options: Options) -> Vec<Block> {
        let told: Result<_, ()> = compare(old, new, options, &mut |_| Ok(()));
        told.expect("nothing stops it")
    }

    /// Returns the characters of TEXT from FROM to TO.
    fn part(text: &str, from: usize, to: usize) -> String {
        text.chars().skip(from).take(to - from).collect()
    }

    /// Returns each block as what it takes away and what it puts there.
    fn changes(old: &str, new: &str, options: Options) -> Vec<(String, String)> {
        blocks(old, new, options)
            .iter()
            .map(|block| {
                (
                    part(old, block.old.from, block.old.to),
                    part(new, block.new.from, block.new.to),
                )
            })
            .collect()
    }

    /// Returns OLD with every block's part replaced by NEW's.
    fn patched(old: &str, new: &str, blocks: &[Block]) -> String {
        let mut text = String::new();
        let mut at = 0;
        for block in blocks {
            text.push_str(&part(old, at, block.old.from));
            text.push_str(&part(new, block.new.from, block.new.to));
            at = block.old.to;
        }
        text + &part(old, at, old.chars().count())
    }

    /// Returns the length of the longest common subsequence of A and B, by
    /// the table every textbook has.
    fn in_common(a: &[&str], b: &[&str]) -> usize {
        let mut row = vec![0; b.len() + 1];
        for x in a {
            let mut before = 0;
            for (at, y) in b.iter().enumerate() {
                let above = row[at + 1];
                row[at + 1] = if x == y {
                    before + 1
                } else {
                    above.max(row[at])
                };
                before = above;
            }
        }
        row[b.len()]
    }

    /// A xorshift generator: the same texts on every run, without a crate.
    struct Random(u64);

    impl Random {
        fn below(&mut self, limit: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 % limit as u64) as usize
        }

        /// Returns a text of up to MOST lines, each one of KINDS, whose last
        /// may have no newline.
        fn text(&mut self, most: usize, kinds: usize) -> String {
            let lines = self.below(most + 1);
            let mut text: String = (0..lines)
                .map(|_| {
                    format!(
                        "{}\n",
                        ["a", "è b", "", "  c", "\td", "a b"][self.below(kinds)]
                    )
                })
                .collect();
            if self.below(4) == 0 {
                text.pop();
            }
            text
        }
    }

    #[test]
    fn the_blocks_turn_the_old_text_into_the_new_one() {
        let mut random = Random(0x9E37_79B9_7F4A_7C15);
        for round in 0..3000 {
            let (most, kinds) = (random.below(30), 1 + random.below(6));
            let (old, new) = (random.text(most, kinds), random.text(most, kinds));
            for unit in UNITS {
                let found = blocks(&old, &new, Options { unit, ..LINES });
                assert_eq!(
                    patched(&old, &new, &found),
                    new,
                    "round {round}, {unit:?}: {old:?} to {new:?} by {found:?}"
                );
                assert_eq!(found.is_empty(), old == new, "round {round}, {unit:?}");
            }
        }
    }

    #[test]
    fn no_fewer_units_would_do_and_every_two_blocks_have_something_between() {
        let mut random = Random(0xD1B5_4A32_D192_ED03);
        for round in 0..3000 {
            let (most, kinds) = (random.below(40), 1 + random.below(6));
            let (old, new) = (random.text(most, kinds), random.text(most, kinds));
            let found = blocks(&old, &new, LINES);
            let (a, b): (Vec<_>, Vec<_>) = (
                old.split_inclusive('\n').collect(),
                new.split_inclusive('\n').collect(),
            );
            let changed: usize = found.iter().map(|b| b.old.count + b.new.count).sum();
            assert_eq!(
                changed,
                a.len() + b.len() - 2 * in_common(&a, &b),
                "round {round}: {old:?} to {new:?} by {found:?}"
            );
            for two in found.windows(2) {
                let between = two[1].old.first - (two[0].old.first + two[0].old.count);
                assert!(between > 0, "round {round}: {two:?}");
                assert_eq!(
                    between,
                    two[1].new.first - (two[0].new.first + two[0].new.count),
                    "round {round}: {two:?}"
                );
            }
        }
    }

    /// Two texts of thousands of lines with next to nothing in common: the
    /// search is cut short, and its answer is still one that works.
    #[test]
    fn two_long_texts_with_little_in_common_are_still_turned_one_into_the_other() {
        let mut random = Random(0xBF58_476D_1CE4_E5B9);
        let mut text = |lines: usize| -> String {
            (0..lines)
                .map(|_| format!("line {}\n", random.below(400)))
                .collect()
        };
        let (old, new) = (text(6000), text(5000));
        let found = blocks(&old, &new, LINES);
        assert!(found.len() > 100);
        assert_eq!(patched(&old, &new, &found), new);
    }

    #[test]
    fn a_block_says_where_it_is_in_characters_and_in_lines() {
        let old = "è\nb\nc\nd\n";
        let new = "è\nB\nB\nc\n";
        let found = blocks(old, new, LINES);
        let numbers = |block: &Block| {
            [block.old, block.new].map(|part| (part.from, part.to, part.first, part.count))
        };
        assert_eq!(found.len(), 2);
        assert_eq!(numbers(&found[0]), [(2, 4, 1, 1), (2, 6, 1, 2)]);
        // Nothing of the new text: where the next line would be.
        assert_eq!(numbers(&found[1]), [(6, 8, 3, 1), (8, 8, 4, 0)]);
    }

    #[test]
    fn a_missing_last_newline_makes_a_difference() {
        assert_eq!(
            changes("a\nb", "a\nb\n", LINES),
            [("b".to_string(), "b\n".to_string())]
        );
        assert_eq!(changes("a\n", "a", LINES).len(), 1);
        assert_eq!(changes("", "", LINES).len(), 0);
        assert_eq!(
            changes("", "a\n", LINES),
            [(String::new(), "a\n".to_string())]
        );
    }

    /// Returns what NEW adds to OLD, which must be one block and only that.
    fn added(old: &str, new: &str) -> String {
        match changes(old, new, LINES).as_slice() {
            [(removed, added)] if removed.is_empty() => added.clone(),
            other => panic!("not one addition: {other:?}"),
        }
    }

    #[test]
    fn a_function_added_between_two_is_a_block_from_its_first_line_to_its_last() {
        let old = "fn a() {\n    x();\n}\n\nfn c() {\n    z();\n}\n";
        let new = "fn a() {\n    x();\n}\n\nfn b() {\n    y();\n}\n\nfn c() {\n    z();\n}\n";
        assert_eq!(added(old, new), "fn b() {\n    y();\n}\n\n");
        // The last of a file: nothing after it to go with.
        let old = "fn a() {}\n";
        let new = "fn a() {}\n\nfn b() {\n}\n";
        assert_eq!(added(old, new), "\nfn b() {\n}\n");
    }

    #[test]
    fn an_arm_added_does_not_begin_with_the_brace_that_closes_the_one_before() {
        let old = "match x {\n    A => {\n        a();\n    }\n}\n";
        let new =
            "match x {\n    A => {\n        a();\n    }\n    B => {\n        b();\n    }\n}\n";
        assert_eq!(added(old, new), "    B => {\n        b();\n    }\n");
        let old = "(a\n  (b))\n(c\n  (b))\n";
        let new = "(a\n  (b))\n(d\n  (b))\n(c\n  (b))\n";
        assert_eq!(added(old, new), "(d\n  (b))\n");
    }

    #[test]
    fn a_line_added_to_a_run_of_equal_ones_is_the_last_of_them() {
        let found = blocks("a\na\na\nb\n", "a\na\na\na\nb\n", LINES);
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].old.first, found[0].new.first), (3, 3));
    }

    #[test]
    fn a_block_that_can_reach_the_next_one_is_one_with_it() {
        // Removing the first `a' and changing the `b' after the second is
        // removing the second and changing the `b': one place, not two.
        assert_eq!(
            changes("x\na\na\nb\n", "x\na\nc\n", LINES),
            [("a\nb\n".to_string(), "c\n".to_string())]
        );
    }

    #[test]
    fn which_blanks_count_is_a_choice() {
        let lines = |blanks| Options { blanks, ..LINES };
        let same = |old: &str, new: &str, blanks| blocks(old, new, lines(blanks)).is_empty();
        let choices = [
            Blanks::Count,
            Blanks::Trailing,
            Blanks::Amount,
            Blanks::Ignored,
        ];
        for (old, new, equal) in [
            ("a b\n", "a b  \t\n", [false, true, true, true]),
            ("a b\n", "a \t b\n", [false, false, true, true]),
            ("a b\n", "  a b\n", [false, false, false, true]),
            ("a b\n", "ab\n", [false, false, false, true]),
            ("a b", "a b\n", [false, true, true, true]),
            ("a b\n", "a c\n", [false; 4]),
        ] {
            for (blanks, equal) in choices.into_iter().zip(equal) {
                assert_eq!(same(old, new, blanks), equal, "{old:?} {new:?} {blanks:?}");
            }
        }
    }

    #[test]
    fn a_word_is_a_unit_and_so_is_each_sign_between_words() {
        let words = Options {
            unit: Unit::Word,
            ..LINES
        };
        let pair = |old: &str, new: &str| (old.to_string(), new.to_string());
        assert_eq!(
            changes("let città = f(a, b);", "let citta = f(a, c_1);", words),
            [pair("città", "citta"), pair("b", "c_1")]
        );
        // Blanks are one unit, and none when they are left out.
        assert_eq!(changes("a  b", "a b", words), [pair("  ", " ")]);
        for blanks in [Blanks::Amount, Blanks::Ignored] {
            assert_eq!(
                changes("a  b \nc", "a b\nc", Options { blanks, ..words }),
                []
            );
        }
        assert_eq!(
            changes(
                "a b",
                "ab",
                Options {
                    blanks: Blanks::Ignored,
                    ..words
                }
            ),
            [pair("a b", "ab")]
        );
    }

    #[test]
    fn characters_are_units_too() {
        let chars = Options {
            unit: Unit::Char,
            ..LINES
        };
        let pair = |old: &str, new: &str| (old.to_string(), new.to_string());
        assert_eq!(
            changes("però 😀\n", "pero 😀!\n", chars),
            [pair("ò", "o"), pair("", "!")]
        );
        assert_eq!(
            changes(
                "a  b",
                "ab",
                Options {
                    blanks: Blanks::Ignored,
                    ..chars
                }
            ),
            []
        );
    }

    #[test]
    fn case_makes_no_difference_when_asked() {
        let folded = Options {
            fold_case: true,
            ..LINES
        };
        assert_eq!(changes("Città È\n", "città è\n", folded), []);
        assert_eq!(changes("Città\n", "città\n", LINES).len(), 1);
    }

    #[test]
    fn the_search_stops_when_what_it_tells_says_so() {
        let mut random = Random(0x94D0_49BB_1331_11EB);
        let (old, new) = (random.text(4000, 6), random.text(4000, 6));
        let mut calls = 0;
        let stopped = compare(&old, &new, LINES, &mut |_| {
            calls += 1;
            if calls > 2 { Err("enough") } else { Ok(()) }
        });
        assert_eq!(stopped, Err("enough"));
        assert_eq!(calls, 3);
    }

    // -- from Lisp ----------------------------------------------------------

    fn editor() -> (Ctx, Arc<Env<Ctx>>) {
        create_global_env::<GapBuffer>().expect("an editor")
    }

    fn run(ctx: &Ctx, env: &Arc<Env<Ctx>>, src: &str) -> Result<LispExp<Ctx>, EvalError<Ctx>> {
        let expr = Parser::new(src).next().expect("something to parse");
        eval(&expr, env.clone(), ctx)
    }

    /// Returns what SRC answers, printed.
    fn answer(ctx: &Ctx, env: &Arc<Env<Ctx>>, src: &str) -> String {
        match run(ctx, env, src) {
            Ok(value) => format!("{value:?}"),
            Err(why) => panic!("{src}: {why:?}"),
        }
    }

    #[test]
    fn a_block_of_lines_says_its_positions_and_its_lines() {
        let (ctx, env) = editor();
        assert_eq!(
            answer(&ctx, &env, r#"(compare-texts "a\nb\n" "a\nc\nd\n")"#),
            "((2 4 2 6 2 1 2 2))"
        );
        assert_eq!(
            answer(&ctx, &env, r#"(compare-texts "a b" "a c" 'word)"#),
            "((2 3 2 3))"
        );
        assert_eq!(answer(&ctx, &env, r#"(compare-texts "a" "a")"#), "nil");
        assert_eq!(
            answer(
                &ctx,
                &env,
                r#"(compare-texts "A  b\n" "a b\n" 'line :ignore-space 'change :ignore-case t)"#
            ),
            "nil"
        );
    }

    #[test]
    fn a_part_of_a_buffer_is_told_where_it_is_in_the_buffer() {
        let (ctx, env) = editor();
        answer(
            &ctx,
            &env,
            r#"(progn (get-buffer-create "one") (get-buffer-create "two")
                      (with-current-buffer "one" (lambda () (insert "x\na\nb\n")))
                      (with-current-buffer "two" (lambda () (insert "a\nc\n"))))"#,
        );
        assert_eq!(
            answer(&ctx, &env, r#"(compare-texts '("one") '("two"))"#),
            "((0 2 0 0 1 1 1 0) (4 6 2 4 3 1 2 1))"
        );
        assert_eq!(
            answer(
                &ctx,
                &env,
                r#"(compare-texts '("one" 2 6) '("two" nil nil))"#
            ),
            "((4 6 2 4 3 1 2 1))"
        );
        // Bounds past the end stop there.
        assert_eq!(
            answer(&ctx, &env, r#"(compare-texts '("one" 2 999) "a\nb\n")"#),
            "nil"
        );
    }

    #[test]
    fn a_narrowed_buffer_is_compared_in_its_part() {
        let (ctx, env) = editor();
        answer(
            &ctx,
            &env,
            r#"(progn (get-buffer-create "one")
                      (with-current-buffer "one"
                        (lambda () (insert "x\na\nb\n") (narrow-to-region 2 4))))"#,
        );
        assert_eq!(
            answer(&ctx, &env, r#"(compare-texts '("one") "a\n")"#),
            "nil"
        );
    }

    #[test]
    fn what_is_no_text_and_no_choice_is_refused() {
        let (ctx, env) = editor();
        for src in [
            r#"(compare-texts 1 "a")"#,
            r#"(compare-texts "a")"#,
            r#"(compare-texts "a" "b" 'paragraph)"#,
            r#"(compare-texts "a" "b" 'line :ignore-space 'some)"#,
            r#"(compare-texts "a" "b" 'line :ignore-blanks t)"#,
            r#"(compare-texts '("no such buffer") "b")"#,
            r#"(compare-texts '("*scratch*" 0 1 2) "b")"#,
        ] {
            assert!(run(&ctx, &env, src).is_err(), "{src}");
        }
    }

    #[test]
    fn what_a_comparison_costs_grows_with_how_much_the_texts_differ() {
        let (ctx, env) = editor();
        let mut random = Random(0x2545_F491_4F6C_DD1D);
        let mut text = |lines: usize| -> String {
            (0..lines)
                .map(|_| format!("{}\\n", random.below(300)))
                .collect()
        };
        let (old, new) = (text(3000), text(3000));
        let cost = |a: &str, b: &str| {
            let source = format!("(null (compare-texts \"{a}\" \"{b}\"))");
            let compared = || answer(&ctx, &env, &source);
            risp::measure(&ctx.fuel_meter(), compared).1
        };
        let (same, different) = (cost(&old, &old), cost(&old, &new));
        assert!(different > 10 * same, "{same} and {different}");
    }
}
