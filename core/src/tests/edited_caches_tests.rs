//! What the colouring and the scan checkpoints come to after edits. Whatever
//! the edits: what working out the whole text again would give. After a key:
//! the same, with only its line coloured again, and only the lines down to the
//! next checkpoint scanned.
//!
//! Design: `doc/architettura-editor.typ, <cache-testo>`.
#[cfg(test)]
mod tests {
    use crate::buffer::scan::LINES_PER_CHECKPOINT;
    use crate::buffer::{Buffer, BufferTrait, utf8_gap_buffer::Utf8GapBuffer};
    use crate::editor::{EditorState, create_global_env};
    use crate::modes::sexp::{Resume, Scan};
    use crate::modes::{SyntaxState, SyntaxTable, highlight_line};
    use crate::primitives::edits::{Replay, Replayed, delete_range, insert_text, replay};
    use risp::{Parser, eval};

    type Ctx = EditorState<Utf8GapBuffer>;
    type Scratch = Buffer<Utf8GapBuffer>;

    /// Lines of the toy language, with what opens on one and closes on another.
    const LINES: [&str; 14] = [
        "fn x(a, b) {",
        "}",
        "",
        "a /* b */ (fn)",
        "/* opens ( fn",
        "closes */ [1, 2] fn",
        "text \"in ( \\\" \" fn",
        "\"opens { fn",
        "fn closes\" (",
        "x x) x x x",
        "// a ( comment \"",
        "'a' '(' è ü (é) fn",
        "}}))",
        "((({",
    ];

    const KEYS: [&str; 14] = [
        "x", " ", "\n", "fn", "(", ")", "{", "}", "\"", "/", "*", "\\", "'", "é",
    ];

    /// Numbers that look like chance, the same at every run.
    struct Dice(u64);

    impl Dice {
        fn below(&mut self, n: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 % n as u64) as usize
        }

        fn one_of(&mut self, from: &[&'static str]) -> &'static str {
            from[self.below(from.len())]
        }

        /// COUNT lines, of the first KINDS of the language.
        fn lines(&mut self, count: usize, kinds: usize) -> String {
            let lines: Vec<_> = (0..count).map(|_| self.one_of(&LINES[..kinds])).collect();
            lines.join("\n")
        }
    }

    fn editor_with(text: &str) -> Ctx {
        let (ctx, env) = create_global_env::<Utf8GapBuffer>().expect("global env");
        let ast = Parser::new(
            r##"(progn (make-mode 'toy)
                      (add-syntax-rule 'toy "\\bfn\\b" 'keyword)
                      (add-syntax-region 'toy "/\\*" "\\*/" 'comment)
                      (add-syntax-region 'toy "\"" "\"" 'string)
                      (set-syntax-pairs 'toy "()[]{}")
                      (set-char-quote 'toy "'")
                      (set-string-syntax 'toy '(("r#\"" "\"#") ("r\"" "\"")))
                      (set-comment-syntax 'toy '(("//") ("/*" "*/" t))))"##,
        )
        .next()
        .expect("parses");
        eval(&ast, env, &ctx).expect("defining the mode");
        edit(&ctx, |b| {
            b.text = Utf8GapBuffer::from(text);
            b.current_mode = "toy".into();
        });
        ctx
    }

    fn edit(ctx: &Ctx, how: impl FnOnce(&mut Scratch)) {
        ctx.with_buffer_mut("*scratch*", how).expect("*scratch*");
    }

    /// Has the colouring and the scan catch up, and returns how many lines the
    /// first went through, and how many the second.
    fn catch_up(ctx: &Ctx) -> (usize, usize) {
        let lines = |turn: &dyn Fn() -> Option<(String, usize)>| {
            std::iter::from_fn(turn).map(|(_, lines)| lines).sum()
        };
        (
            lines(&|| ctx.highlight_one_turn()),
            lines(&|| ctx.prescan_one_turn()),
        )
    }

    /// Returns the checkpoints B's cache has for its text, from the top.
    fn checkpoints(b: &Scratch, table: &SyntaxTable) -> Vec<Resume> {
        let cache = b.scan.lock();
        let mut found = Vec::new();
        let mut line = cache.valid_to();
        while let Some(last) = cache.resume_for("toy", b.version, table.edition(), line) {
            line = b.text.cursor_1d_to_2d(last.offset()).0 - 1;
            found.push(last);
        }
        assert_eq!(found.len(), cache.checkpoints());
        found.reverse();
        found
    }

    /// Checks what the caches give out for the text as it is against reading
    /// it from the top; WHEN says after what.
    fn check(ctx: &Ctx, when: &str) {
        let toy = ctx.modes(|modes| modes.get("toy").map(|mode| mode.grammar.clone()));
        let grammar = toy.expect("toy");
        let table = ctx.syntax_table("toy");
        edit(ctx, |b| {
            let mut state = SyntaxState::new();
            for (line, text) in b.text.get_lines(0, b.syntax.valid_to()).iter().enumerate() {
                let (spans, leaving) = highlight_line(&grammar, text, &state);
                let entering = b.syntax.state_at(line);
                assert_eq!(entering, Some(state), "{when}: entering line {line}");
                assert_eq!(b.syntax.spans(line), spans, "{when}: line {line}");
                state = leaving;
            }
            assert_eq!(b.syntax.frontier(), &state, "{when}: the next line");

            let mut scan = Scan::begin(&b.text, &table, usize::MAX, None, 1);
            for resume in checkpoints(b, &table) {
                scan.run_to(resume.offset());
                assert_eq!(scan.snapshot(), resume, "{when}");
            }
        });
    }

    /// Makes an edit, of one kind or another.
    fn edit_by_chance(b: &mut Scratch, dice: &mut Dice) {
        let len = b.text.len();
        let at = dice.below(len + 1);
        match dice.below(24) {
            0..=5 => assert!(insert_text(b, at, dice.one_of(&KEYS))),
            6..=8 => {
                // A few keys in a row, and perhaps the last taken back.
                let mut at = at;
                for _ in 0..dice.below(6) {
                    let key = dice.one_of(&KEYS);
                    assert!(insert_text(b, at, key));
                    at += key.chars().count();
                }
                assert!(delete_range(b, at.saturating_sub(dice.below(3)), at));
            }
            9..=11 => {
                let count = 1 + dice.below(5);
                assert!(insert_text(b, at, &dice.lines(count, LINES.len())));
            }
            12..=15 => assert!(delete_range(b, at, at + 1)),
            16..=18 => assert!(delete_range(b, at, at + dice.below(60))),
            19 | 20 => assert_ne!(replay(b, Replay::Undo), Replayed::Refused),
            21 | 22 => assert_ne!(replay(b, Replay::Redo), Replayed::Refused),
            _ => {
                // More edits in a row than either cache follows.
                for _ in 0..70 {
                    let at = dice.below(b.text.len() + 1);
                    assert!(insert_text(b, at, dice.one_of(&["\n", "x\n", ""])));
                }
            }
        }
        if dice.below(2) == 0 {
            b.undo.boundary();
        }
    }

    #[test]
    fn any_edits_come_to_what_the_whole_text_gives() {
        for seed in 1..=30 {
            let mut dice = Dice(seed * 104_729);
            let count = [30, 200, 700][seed as usize % 3];
            // Texts that are balanced, or nearly, and texts that are not.
            let kinds = [2, 4, LINES.len()][dice.below(3)];
            let ctx = editor_with(&dice.lines(count, kinds));
            for round in 0..60 {
                let when = format!("seed {seed}, round {round}");
                for _ in 0..=dice.below(3) {
                    edit(&ctx, |b| edit_by_chance(b, &mut dice));
                    // Some edits find what followed the last one half done.
                    for _ in 0..dice.below(3) {
                        ctx.highlight_one_turn();
                    }
                    for _ in 0..dice.below(3) {
                        ctx.prescan_one_turn();
                    }
                }
                check(&ctx, &when);
                if dice.below(3) == 0 {
                    catch_up(&ctx);
                    check(&ctx, &when);
                    edit(&ctx, |b| {
                        let count = b.text.line_count();
                        assert_eq!(b.syntax.valid_to(), count, "{when}");
                        let reached = b.scan.lock().valid_to();
                        assert!(reached + 2 * LINES_PER_CHECKPOINT > count, "{when}");
                    });
                }
            }
        }
    }

    #[test]
    fn a_key_has_only_its_own_lines_worked_out_again() {
        let line = "fn x() { a }\n";
        let ctx = editor_with(&line.repeat(20_000));
        assert_eq!(catch_up(&ctx).0, 20_001);
        // On the line a checkpoint enters: the next is 64 below.
        let at = line.len() * 640 + 6;
        edit(&ctx, |b| assert!(insert_text(b, at, "y")));
        assert_eq!(catch_up(&ctx), (1, 64));
        edit(&ctx, |b| assert!(insert_text(b, at, "\n")));
        assert_eq!(catch_up(&ctx), (2, 65));
        edit(&ctx, |b| {
            assert_ne!(replay(b, Replay::Undo), Replayed::Refused)
        });
        assert_eq!(catch_up(&ctx), (1, 64));
        // At the very start of the text.
        edit(&ctx, |b| assert!(insert_text(b, 0, "y")));
        assert_eq!(catch_up(&ctx), (1, 64));
        edit(&ctx, |b| assert!(delete_range(b, 0, 1)));
        assert_eq!(catch_up(&ctx), (1, 64));
        // A comment opened, and closed two lines further.
        edit(&ctx, |b| {
            assert!(insert_text(b, at, " /*"));
            let below = b.text.cursor_2d_to_1d(642, 6);
            assert!(insert_text(b, below, " */"));
        });
        assert_eq!(catch_up(&ctx), (3, 64));
        check(&ctx, "after the keys");
    }

    #[test]
    fn edits_far_apart_are_followed_after_many_of_them() {
        // More than a cache follows at once, each with its scan: what they
        // moved is taken in as they go, and never forgotten.
        let line = "fn x() { a }\n";
        let ctx = editor_with(&line.repeat(5_000));
        catch_up(&ctx);
        for n in 0..300 {
            let at = line.len() * (n * 977 % 4_000) + 9;
            let key = if n % 2 == 0 { "y" } else { "\n" };
            edit(&ctx, |b| assert!(insert_text(b, at, key)));
            let (coloured, scanned) = catch_up(&ctx);
            assert!(coloured <= 2 && scanned < 2 * LINES_PER_CHECKPOINT, "{n}");
        }
        check(&ctx, "after the edits");
    }
}
