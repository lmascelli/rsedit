//! `compare.lisp`: two texts side by side, marked again as either is edited;
//! going from one difference to the next and copying them across; what a
//! comparison is made from, and what it leaves behind when it ends.
//!
//! Design: `doc/architettura-editor.typ, <mod-compare>`.
#[cfg(test)]
mod tests {
    use crate::buffer::gap_buffer::GapBuffer;
    use crate::editor::{EditorState, create_global_env};
    use crate::input::{MouseButton, MouseEvent, MouseKind, parse_key_sequence};
    use crate::tests::file_io_tests::settle;
    use crate::tests::shipped::module_source;
    use risp::{Env, LispExp, Parser, eval};
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::time::Duration;

    type Ctx = EditorState<GapBuffer>;

    fn run(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> LispExp<Ctx> {
        let ast = Parser::new(&format!("(progn {src})"))
            .next()
            .expect("the test must parse");
        let result =
            eval(&ast, env.clone(), ctx).unwrap_or_else(|why| panic!("evaluating {src}: {why:?}"));
        settle(ctx, env);
        result
    }

    /// Returns what SRC answers, as Lisp prints it.
    fn printed(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> String {
        match run(&format!("(prin1-to-string {src})"), env, ctx) {
            LispExp::String(text) => text.to_string(),
            other => panic!("{src} answered {other:?}, not a string"),
        }
    }

    fn editor() -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        env.set_variable("frame-width".into(), LispExp::number(80.0));
        env.set_variable("frame-height".into(), LispExp::number(24.0));
        env.set_variable("mouse-mode".into(), LispExp::t());
        for module in [
            "commands",
            "debug",
            "common-keymaps",
            "minibuffer",
            "visual-line",
            "display-line-numbers",
            "diff",
            "compare",
        ] {
            run(&module_source(module), &env, &ctx);
        }
        // As the shipped configuration has it.
        run(
            r#"(define-key 'diff-view-mode "e" 'compare-diff-file)
               (define-key 'diff-directories-mode "e" 'compare-diff-file)
               (define-key 'diff-mode "C-c C-e" 'compare-diff-file)"#,
            &env,
            &ctx,
        );
        (ctx, env)
    }

    fn press(keys: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        for key in parse_key_sequence(keys).unwrap_or_else(|| panic!("{keys} does not parse")) {
            ctx.handle_key_event(key, env);
            settle(ctx, env);
        }
    }

    fn text(buffer: &str, ctx: &Ctx) -> String {
        ctx.with_buffer(buffer, |b| b.text.to_string())
            .unwrap_or_else(|| panic!("no buffer {buffer}"))
    }

    fn set_text(buffer: &str, text: &str, ctx: &Ctx) {
        ctx.with_buffer_mut(buffer, |b| {
            b.text = GapBuffer::from(text);
            b.is_modified = false;
        });
    }

    /// An editor that compares the buffers "old" and "new", made with these
    /// texts.
    fn compared(old: &str, new: &str) -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = editor();
        compare(old, new, &env, &ctx);
        (ctx, env)
    }

    /// Compares the buffers "old" and "new", made again with these texts.
    fn compare(old: &str, new: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        for (name, text) in [("old", old), ("new", new)] {
            run(
                &format!(
                    r#"(when (member "{name}" (all-buffer-names)) (kill-buffer "{name}"))
                       (buffer-create "{name}")"#
                ),
                env,
                ctx,
            );
            set_text(name, text, ctx);
        }
        run(r#"(compare-buffers "old" "new")"#, env, ctx);
    }

    /// Returns the rows of the two windows as they are drawn, those with
    /// something on either side: the margin and the text of each, a row of
    /// filler as `/`.
    fn rows(env: &Arc<Env<Ctx>>, ctx: &Ctx) -> Vec<String> {
        let views = ctx.snapshot(env, 80, 24).views;
        let side = |view: usize, row: usize| {
            let view: &crate::ui::RenderableWindowView = &views[view];
            let margin = view.gutter.get(row).map_or("", |row| row.text.as_str());
            let text = view.lines.get(row).map_or("", |line| line.as_str());
            let text = if text.starts_with('╱') { "/" } else { text };
            format!("{} {}", margin.trim(), text.trim_end())
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        };
        (0..20)
            .map(|row| format!("{} | {}", side(0, row), side(1, row)))
            .filter(|row| row != " | ")
            .collect()
    }

    fn echo(ctx: &Ctx) -> String {
        ctx.get_echo_message()
    }

    const OLD: &str = "one\ntwo\nthree\nfour\nfive\nsix\n";
    const NEW: &str = "one\nTWO\nand a half\nthree\nfive\nsix\nseven\n";

    /// A directory of one test's own, removed when it ends.
    struct Sandbox(PathBuf);

    impl Sandbox {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("rsedit-compare-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("sandbox");
            Self(dir)
        }

        fn file(&self, name: &str, contents: &str) {
            let path = self.0.join(name);
            std::fs::create_dir_all(path.parent().expect("a parent")).expect("parent");
            std::fs::write(&path, contents).expect("write");
        }

        /// NAME under the sandbox, as Lisp writes a path.
        fn lisp(&self, name: &str) -> String {
            self.0.join(name).display().to_string().replace('\\', "/")
        }
    }

    impl Drop for Sandbox {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    // -----------------------------------------------------------------------
    // What is shown
    // -----------------------------------------------------------------------

    #[test]
    fn two_texts_are_side_by_side_with_filler_where_one_has_no_lines() {
        let (ctx, env) = compared(OLD, NEW);
        assert_eq!(
            rows(&env, &ctx),
            [
                "1 one | 1 one",
                "~ 2 two | ~ 2 TWO",
                "/ | ~ 3 and a half",
                "3 three | 4 three",
                "- 4 four | /",
                "5 five | 5 five",
                "6 six | 6 six",
                "/ | + 7 seven",
                "7 | 8",
            ]
        );
        assert_eq!(
            echo(&ctx),
            "3 differences: M-n M-p go to them, C-c > C-c < copy, C-c = q closes"
        );
        assert_eq!(
            printed(
                "(list (tab-name) (current-buffer) (line-number-at-point))",
                &env,
                &ctx
            ),
            r#"("compare" "new" 2)"#
        );
    }

    #[test]
    fn the_keys_that_copy_are_named_only_when_a_side_can_be_written_in() {
        let (ctx, env) = compared(OLD, NEW);
        let version = |name: &str, text: &str| {
            format!(r#"(compare-version "{name}" "{text}" 'fundamental-mode "/")"#)
        };
        let (one, two) = (version("a (1)", "1\n"), version("a (2)", "2\n"));
        run(&format!("(compare-buffers {one} {two})"), &env, &ctx);
        assert_eq!(
            echo(&ctx),
            "1 difference: M-n M-p go to them, C-c = q closes"
        );
        run(&format!("(compare-buffers {one} \"new\")"), &env, &ctx);
        assert_eq!(
            echo(&ctx),
            "1 difference: M-n M-p go to them, C-c > C-c < copy, C-c = q closes"
        );
    }

    #[test]
    fn a_text_is_compared_again_as_it_is_typed() {
        let (ctx, env) = compared(OLD, NEW);
        press("C-x o M-< x y <ret>", &env, &ctx);
        assert_eq!(
            rows(&env, &ctx)[..4],
            [
                "- 1 xy | /",
                "2 one | 1 one",
                "~ 3 two | ~ 2 TWO",
                "/ | ~ 3 and a half"
            ]
        );
        press("C-/ C-/ C-/", &env, &ctx);
        assert_eq!(text("old", &ctx), OLD);
        assert_eq!(rows(&env, &ctx)[0], "1 one | 1 one");
    }

    #[test]
    fn a_text_that_takes_long_is_compared_again_at_a_pause() {
        let (ctx, env) = compared(OLD, NEW);
        run("(puthash :slow t (compare--state))", &env, &ctx);
        press("M-< x", &env, &ctx);
        assert_eq!(rows(&env, &ctx)[0], "1 one | 1 xone", "not marked yet");
        // Whatever needs the differences has them made again at once.
        press("M-n", &env, &ctx);
        assert_eq!(rows(&env, &ctx)[0], "~ 1 one | ~ 1 xone");

        run("(puthash :slow t (compare--state))", &env, &ctx);
        press("M-< <delete>", &env, &ctx);
        assert_eq!(rows(&env, &ctx)[0], "~ 1 one | ~ 1 one");
        let frame = ctx.snapshot(&env, 80, 24);
        let pause = ctx
            .next_redraw_in(&env, &frame)
            .expect("a pause to wait for");
        assert!(pause <= Duration::from_millis(300), "{pause:?}");
        ctx.work().advance(pause);
        ctx.tick(&env);
        assert_eq!(rows(&env, &ctx)[0], "1 one | 1 one");
    }

    /// Returns the text marked as different words in the buffer BUFFER.
    fn words(buffer: &str, ctx: &Ctx) -> Vec<String> {
        ctx.with_buffer(buffer, |b| {
            let all: Vec<char> = b.text.to_string().chars().collect();
            let mut found: Vec<(usize, String)> = b
                .overlays
                .iter()
                .filter(|o| &*o.category == "compare-word")
                .map(|o| (o.start, all[o.start..o.end].iter().collect()))
                .collect();
            found.sort();
            found.into_iter().map(|(_, text)| text).collect()
        })
        .expect("the buffer")
    }

    #[test]
    fn the_words_that_differ_are_marked_and_not_the_blanks_around_them() {
        let (ctx, env) = compared(
            "{\n    let a = 1;\n    run(a, b);\n}\n",
            "{\n    let a = 2;\n    log(a);\n    run(a, b);\n}\n",
        );
        assert_eq!(words("old", &ctx), ["1"]);
        assert_eq!(words("new", &ctx), ["2;", "log(a)"]);
        // Every word of a line only one side has would be.
        set_text("new", "{\n    let a = 1;\n}\n", &ctx);
        run("(compare--update (compare--state))", &env, &ctx);
        assert!(words("old", &ctx).is_empty(), "{:?}", words("old", &ctx));
        run(
            "(setq diff-refine nil) (compare--update (compare--state))",
            &env,
            &ctx,
        );
        set_text("new", "{\n    let b = 1;\n    run(a, b);\n}\n", &ctx);
        run("(compare--update (compare--state))", &env, &ctx);
        assert!(words("new", &ctx).is_empty(), "{:?}", words("new", &ctx));
    }

    #[test]
    fn blanks_make_a_difference_until_they_are_left_out() {
        let (ctx, env) = compared("a  b\nc \nd\n", "a b\nc\nD\n");
        press("C-c = w", &env, &ctx);
        assert_eq!(
            echo(&ctx),
            "Blanks at the end of a line do not count: 2 differences"
        );
        press("C-c = w", &env, &ctx);
        assert_eq!(
            echo(&ctx),
            "How many blanks there are does not count: 1 difference"
        );
        assert_eq!(
            rows(&env, &ctx)[..3],
            ["1 a b | 1 a b", "2 c | 2 c", "~ 3 d | ~ 3 D"]
        );
        press("C-c = w C-c = w", &env, &ctx);
        assert_eq!(echo(&ctx), "Every blank counts: 1 difference");
        assert_eq!(rows(&env, &ctx)[0], "~ 1 a b | ~ 1 a b");
    }

    // -----------------------------------------------------------------------
    // Point
    // -----------------------------------------------------------------------

    #[test]
    fn the_keys_go_from_one_difference_to_the_next() {
        let (ctx, env) = compared(OLD, NEW);
        let line = || printed("(line-number-at-point)", &env, &ctx);
        press("M-n", &env, &ctx);
        assert_eq!(echo(&ctx), "Difference 2 of 3");
        assert_eq!(line(), "5", "where the line it has not would be");
        press("M-n", &env, &ctx);
        assert_eq!(
            (echo(&ctx).as_str(), line().as_str()),
            ("Difference 3 of 3", "7")
        );
        press("M-n", &env, &ctx);
        assert_eq!(
            (echo(&ctx).as_str(), line().as_str()),
            ("No more differences", "7")
        );
        press("C-u 2 M-p", &env, &ctx);
        assert_eq!(
            (echo(&ctx).as_str(), line().as_str()),
            ("Difference 1 of 3", "2")
        );
        // From inside a difference, its own first line comes first.
        press("<down> M-p", &env, &ctx);
        assert_eq!(
            (echo(&ctx).as_str(), line().as_str()),
            ("Difference 1 of 3", "2")
        );
        press("M-p", &env, &ctx);
        assert_eq!(echo(&ctx), "No earlier differences");
        // And on the other side, the lines it has.
        press("C-x o M-n", &env, &ctx);
        assert_eq!(
            (echo(&ctx).as_str(), line().as_str()),
            ("Difference 2 of 3", "4")
        );
    }

    #[test]
    fn point_is_on_the_line_beside_in_the_other_text() {
        let (ctx, env) = compared(OLD, NEW);
        let place = || {
            printed(
                "(list (current-buffer) (line-number-at-point) (current-column))",
                &env,
                &ctx,
            )
        };
        press("M-< M-g g 4 <ret> C-f C-f", &env, &ctx);
        assert_eq!(place(), r#"("new" 4 2)"#);
        press("C-x o", &env, &ctx);
        assert_eq!(place(), r#"("old" 3 2)"#);
        // A line the other has not: the last beside it, and back to it.
        press("C-x o <up>", &env, &ctx);
        assert_eq!(place(), r#"("new" 3 2)"#);
        press("C-x o", &env, &ctx);
        assert_eq!(place(), r#"("old" 2 2)"#);
        press("C-x o", &env, &ctx);
        assert_eq!(place(), r#"("new" 3 2)"#, "coming back is where it was");
        // A click goes where it is made, and the other follows.
        rows(&env, &ctx);
        for kind in [
            MouseKind::Down(MouseButton::Left),
            MouseKind::Up(MouseButton::Left),
        ] {
            ctx.handle_mouse_event(
                MouseEvent {
                    kind,
                    column: 8,
                    row: 6,
                    modifiers: Default::default(),
                },
                &env,
            );
        }
        settle(&ctx, &env);
        assert_eq!(place(), r#"("old" 6 2)"#);
        press("C-x o", &env, &ctx);
        assert_eq!(place(), r#"("new" 6 2)"#);
    }

    #[test]
    fn a_region_of_the_other_text_is_left_as_it_is() {
        let (ctx, env) = compared(OLD, NEW);
        press("C-x o M-< C-<space> <down> <down> C-x o", &env, &ctx);
        press("M-> <up>", &env, &ctx);
        press("C-x o", &env, &ctx);
        assert_eq!(
            printed("(list (region-beginning) (region-end))", &env, &ctx),
            "(0 8)"
        );
    }

    // -----------------------------------------------------------------------
    // Copying across
    // -----------------------------------------------------------------------

    #[test]
    fn a_difference_is_copied_either_way_and_undone_in_one() {
        let (ctx, env) = compared(OLD, NEW);
        press("C-c >", &env, &ctx);
        assert_eq!(text("new", &ctx), "one\ntwo\nthree\nfive\nsix\nseven\n");
        assert_eq!(text("old", &ctx), OLD);
        assert_eq!(echo(&ctx), "Difference copied to new");
        press("C-/", &env, &ctx);
        assert_eq!(text("new", &ctx), NEW);
        press("M-n C-c <", &env, &ctx);
        assert_eq!(text("old", &ctx), "one\ntwo\nthree\nfive\nsix\n");
        press("M-n C-c <", &env, &ctx);
        assert_eq!(
            text("old", &ctx),
            "one\ntwo\nthree\nfive\nsix\nseven\n",
            "after its last line"
        );
        press("M-> C-c <", &env, &ctx);
        assert_eq!(echo(&ctx), "No difference here");
        press("M-p C-c <", &env, &ctx);
        assert_eq!(text("old", &ctx), NEW);
        assert_eq!(echo(&ctx), "No differences left");
        press("C-c <", &env, &ctx);
        assert_eq!(echo(&ctx), "No differences left");
    }

    #[test]
    fn with_a_region_only_its_lines_are_copied() {
        let (ctx, env) = compared("a\nb\nc\nd\n", "a\nB\nC\nD\nE\nd\n");
        press("M-g g 3 <ret> C-<space> <down> C-c <", &env, &ctx);
        assert_eq!(text("old", &ctx), "a\nb\nC\nd\n", "beside its own line");
        assert_eq!(echo(&ctx), "Lines copied to old");
        press("M-g g 5 <ret> C-<space> <down> C-c <", &env, &ctx);
        assert_eq!(text("old", &ctx), "a\nb\nC\nE\nd\n", "with none beside it");
        press("M-g g 4 <ret> C-<space> <down> C-c >", &env, &ctx);
        assert_eq!(
            text("new", &ctx),
            "a\nB\nC\nE\nd\n",
            "nothing in place of a line only here"
        );
    }

    /// The texts whose last line has no newline, and the empty one, are the
    /// ones to get wrong.
    #[test]
    fn everything_copied_across_makes_one_text_the_other() {
        let texts = [
            "",
            "\n",
            "a",
            "a\n",
            "a\nb",
            "b\n",
            "a\nb\nc\n",
            "a\nc",
            "x\n\na\n\nc",
            "a\nb\nc\nd\ne\nf\n",
            "A\nb\nc\nD\ne\nF",
        ];
        let (ctx, env) = editor();
        for old in texts {
            for new in texts {
                if old == new {
                    continue;
                }
                for (keys, from, to) in [("C-x h C-c >", old, "new"), ("C-x h C-c <", new, "old")] {
                    compare(old, new, &env, &ctx);
                    press(keys, &env, &ctx);
                    assert_eq!(text(to, &ctx), from, "{keys} from {old:?} and {new:?}");
                    assert_eq!(echo(&ctx), "No differences left");
                }
            }
        }
    }

    #[test]
    fn differences_copied_one_at_a_time_leave_none() {
        let lines = |seed: usize| -> String {
            (0..60)
                .filter(|n| !(n * 7 + seed).is_multiple_of(5))
                .map(|n| {
                    if (n * 3 + seed).is_multiple_of(7) {
                        format!("changed {n} {seed}\n")
                    } else {
                        format!("line {n}\n")
                    }
                })
                .collect()
        };
        let (ctx, env) = editor();
        for seed in 1..5 {
            for (key, side) in [("C-c >", "new"), ("C-c <", "old")] {
                let (old, new) = (lines(0), lines(seed));
                compare(&old, &new, &env, &ctx);
                run("(goto-char 0)", &env, &ctx);
                let mut left = 100;
                while echo(&ctx) != "No differences left" {
                    press("M-n", &env, &ctx);
                    if echo(&ctx) == "No more differences" {
                        press("M-<", &env, &ctx);
                    }
                    press(key, &env, &ctx);
                    left -= 1;
                    assert!(left > 0, "{side} {seed}");
                }
                assert_eq!(text("old", &ctx), text("new", &ctx));
                let kept = if side == "new" {
                    ("old", old)
                } else {
                    ("new", new)
                };
                assert_eq!(text(kept.0, &ctx), kept.1);
            }
        }
    }

    #[test]
    fn a_read_only_text_is_left_as_it_is_and_said() {
        let (ctx, env) = compared(OLD, NEW);
        run(
            r#"(with-current-buffer "old" (lambda () (set-buffer-read-only t)))"#,
            &env,
            &ctx,
        );
        press("C-c <", &env, &ctx);
        assert_eq!(echo(&ctx), "old is read-only");
        assert_eq!(text("old", &ctx), OLD);
    }

    // -----------------------------------------------------------------------
    // What it is made from
    // -----------------------------------------------------------------------

    #[test]
    fn a_buffer_is_beside_its_file_until_it_is_saved() {
        let (ctx, env) = editor();
        let sandbox = Sandbox::new("saved");
        sandbox.file("notes.txt", OLD);
        run(
            &format!(r#"(find-file "{}")"#, sandbox.lisp("notes.txt")),
            &env,
            &ctx,
        );
        run("(compare-buffer-with-file)", &env, &ctx);
        assert_eq!(
            echo(&ctx),
            "No differences between notes.txt (saved) and notes.txt"
        );
        assert_eq!(printed("(length (tab-list))", &env, &ctx), "1");
        assert_eq!(
            printed(
                r#"(member "notes.txt (saved)" (all-buffer-names))"#,
                &env,
                &ctx
            ),
            "nil"
        );

        press("M-> x <ret>", &env, &ctx);
        run("(compare-buffer-with-file)", &env, &ctx);
        assert_eq!(rows(&env, &ctx)[6..], ["/ | + 7 x", "7 | 8"]);
        press("C-c <", &env, &ctx);
        assert_eq!(echo(&ctx), "notes.txt (saved) is read-only");
        press("C-x C-s", &env, &ctx);
        assert_eq!(rows(&env, &ctx)[6..], ["7 x | 7 x", "8 | 8"]);
        assert_eq!(text("notes.txt (saved)", &ctx), format!("{OLD}x\n"));

        // Written by another program, and read again.
        sandbox.file("notes.txt", NEW);
        run("(revert-buffer)", &env, &ctx);
        assert_eq!(text("notes.txt", &ctx), NEW);
        assert_eq!(text("notes.txt (saved)", &ctx), NEW);
        press("M-< y", &env, &ctx);
        assert_eq!(rows(&env, &ctx)[0], "~ 1 one | ~ 1 yone");

        // Asked for again, it is the same comparison.
        run("(tab-select 0) (compare-buffer-with-file)", &env, &ctx);
        assert_eq!(printed("(length (tab-list))", &env, &ctx), "2");
        press("C-c = q", &env, &ctx);
        assert_eq!(printed("(length (tab-list))", &env, &ctx), "1");
        assert_eq!(
            printed(
                r#"(member "notes.txt (saved)" (all-buffer-names))"#,
                &env,
                &ctx
            ),
            "nil"
        );
    }

    #[test]
    fn two_files_of_one_name_are_compared_and_a_directory_stands_for_one() {
        let (ctx, env) = editor();
        run(
            "(setq uniquify-buffer-name-style 'post-forward-angle-brackets)",
            &env,
            &ctx,
        );
        let sandbox = Sandbox::new("files");
        sandbox.file("a/notes", OLD);
        sandbox.file("b/notes", NEW);
        run(
            &format!(
                r#"(compare-files "{}" "{}")"#,
                sandbox.lisp("a/notes"),
                sandbox.lisp("b")
            ),
            &env,
            &ctx,
        );
        assert_eq!(rows(&env, &ctx)[1], "~ 2 two | ~ 2 TWO");
        assert_eq!(
            printed("(mapcar 'window-buffer (window-list))", &env, &ctx),
            r#"("notes<a>" "notes<b>")"#
        );
        press("C-c = q", &env, &ctx);
        run(
            &format!(
                r#"(compare-files "{}" "{}")"#,
                sandbox.lisp("a/notes"),
                sandbox.lisp("a/none")
            ),
            &env,
            &ctx,
        );
        assert!(
            echo(&ctx).ends_with("a/none is not there"),
            "{}",
            echo(&ctx)
        );
        run(
            &format!(r#"(compare-files "{}" "{0}")"#, sandbox.lisp("a")),
            &env,
            &ctx,
        );
        assert_eq!(
            echo(&ctx),
            "Both are directories: M-x diff-directories compares them"
        );
    }

    #[test]
    fn a_file_of_a_diff_is_shown_side_by_side_at_its_hunk() {
        let (ctx, env) = editor();
        let long = |changed: &[usize]| -> String {
            (1..=60)
                .map(|n| {
                    if changed.contains(&n) {
                        format!("changed {n}\n")
                    } else {
                        format!("line {n}\n")
                    }
                })
                .collect()
        };
        for (name, text) in [("old", long(&[])), ("new", long(&[5, 30, 50]))] {
            run(&format!(r#"(buffer-create "{name}")"#), &env, &ctx);
            set_text(name, &text, &ctx);
        }
        run(r#"(diff-buffers "old" "new")"#, &env, &ctx);
        press("n n e", &env, &ctx);
        assert_eq!(
            printed(
                "(list (current-buffer) (line-number-at-point) (tab-name))",
                &env,
                &ctx
            ),
            r#"("new" 30 "compare")"#
        );
        assert_eq!(
            printed(
                r#"(with-current-buffer "old" 'line-number-at-point)"#,
                &env,
                &ctx
            ),
            "30"
        );
        // From another hunk, the same comparison, at that one.
        run("(tab-select 0)", &env, &ctx);
        press("n e", &env, &ctx);
        assert_eq!(
            printed(
                "(list (line-number-at-point) (length (tab-list)))",
                &env,
                &ctx
            ),
            "(50 2)"
        );
        // The windows it was called from are as they were.
        press("C-c = q", &env, &ctx);
        assert_eq!(
            printed("(list (current-buffer) (length (window-list)))", &env, &ctx),
            r#"("*diff*" 2)"#
        );
    }

    #[test]
    fn a_patch_shows_its_file_as_it_would_be_and_as_it_was() {
        let (ctx, env) = editor();
        let sandbox = Sandbox::new("patch");
        sandbox.file("notes", OLD);
        sandbox.file(
            "change.patch",
            "--- a/notes\n+++ b/notes\n@@ -1,3 +1,4 @@\n one\n-two\n+TWO\n+and a half\n three\n\
             --- /dev/null\n+++ b/made\n@@ -0,0 +1 @@\n+made\n",
        );
        let open = format!(r#"(find-file "{}")"#, sandbox.lisp("change.patch"));
        run(
            &format!("{open} (set-major-mode 'diff-mode) (goto-char 0)"),
            &env,
            &ctx,
        );
        press("C-c C-e", &env, &ctx);
        assert_eq!(
            printed("(mapcar 'window-buffer (window-list))", &env, &ctx),
            r#"("notes" "notes (patched)")"#
        );
        assert_eq!(
            rows(&env, &ctx)[..3],
            ["1 one | 1 one", "~ 2 two | ~ 2 TWO", "/ | ~ 3 and a half"]
        );
        press("C-c <", &env, &ctx);
        assert_eq!(text("notes", &ctx), text("notes (patched)", &ctx));
        press("C-c = q", &env, &ctx);
        // The patch is in now: what it was before is beside the file.
        run(&open, &env, &ctx);
        press("C-c C-e", &env, &ctx);
        assert_eq!(
            printed("(mapcar 'window-buffer (window-list))", &env, &ctx),
            r#"("notes (before)" "notes")"#
        );
        press("C-c = q", &env, &ctx);
        run(&open, &env, &ctx);
        press("M-> C-c C-e", &env, &ctx);
        assert_eq!(echo(&ctx), "made is not there: the patch makes it");
    }

    #[test]
    fn a_file_of_two_directories_is_shown_side_by_side() {
        let (ctx, env) = editor();
        let sandbox = Sandbox::new("directories");
        sandbox.file("old/notes", OLD);
        sandbox.file("new/notes", NEW);
        sandbox.file("old/only", "only\n");
        run(
            &format!(
                r#"(diff-directories "{}" "{}")"#,
                sandbox.lisp("old"),
                sandbox.lisp("new")
            ),
            &env,
            &ctx,
        );
        ctx.work().run_until_idle(&ctx);
        ctx.tick(&env);
        settle(&ctx, &env);
        press("e", &env, &ctx);
        assert_eq!(rows(&env, &ctx)[1], "~ 2 two | ~ 2 TWO");
        press("C-c = q n e", &env, &ctx);
        assert_eq!(echo(&ctx), "Only one of the two sides has this file");
    }

    #[test]
    fn what_cannot_be_compared_is_said_and_nothing_opens() {
        let (ctx, env) = compared(OLD, OLD);
        assert_eq!(echo(&ctx), "No differences between old and new");
        run(r#"(compare-buffers "old" "old")"#, &env, &ctx);
        assert_eq!(echo(&ctx), "old is the same text on both sides");
        run(r#"(compare-buffers "old" "gone")"#, &env, &ctx);
        assert_eq!(echo(&ctx), "No buffer gone");
        assert_eq!(printed("(length (tab-list))", &env, &ctx), "1");
    }

    // -----------------------------------------------------------------------
    // While it is there, and after
    // -----------------------------------------------------------------------

    /// Returns what a comparison changes in the buffer BUFFER: its minor
    /// modes, the column of the signs, and whether something is marked.
    fn left_in(buffer: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> String {
        let marked = ctx
            .with_buffer(buffer, |b| {
                b.overlays.iter().any(|o| o.category.starts_with("compare"))
            })
            .expect("the buffer");
        let modes = printed(
            &format!(
                r#"(with-current-buffer "{buffer}"
                     (lambda ()
                       (list (minor-mode-p 'compare-mode) (minor-mode-p 'visual-line-mode)
                             (minor-mode-p 'display-line-numbers-mode)
                             (buffer-get 'sign-column) (virtual-text-at 4))))"#
            ),
            env,
            ctx,
        );
        format!("{modes} {marked}")
    }

    const NOTHING: &str = "(nil nil nil nil nil) false";

    #[test]
    fn nothing_is_left_of_it_however_it_ends() {
        for (how, buffers) in [
            ("C-c = q", 2),
            ("C-x 0", 2),
            ("C-x 1", 2),
            ("C-x o C-x 0", 2),
            ("<f5>", 2),
            ("<f6>", 1),
        ] {
            let (ctx, env) = compared(OLD, NEW);
            run(
                r#"(define-key nil "<f5>" '(tab-close))
                   (define-key nil "<f6>" '(kill-buffer (current-buffer)))"#,
                &env,
                &ctx,
            );
            assert_ne!(left_in("old", &env, &ctx), NOTHING);
            assert_ne!(left_in("new", &env, &ctx), NOTHING);
            press(how, &env, &ctx);
            for name in &["old", "new"][..buffers] {
                assert_eq!(left_in(name, &env, &ctx), NOTHING, "{name} after {how}");
            }
            assert_eq!(printed("(compare--state)", &env, &ctx), "nil", "{how}");
        }
    }

    #[test]
    fn the_modes_and_the_folds_of_each_text_come_back() {
        let (ctx, env) = editor();
        for (name, text) in [("old", OLD), ("new", NEW)] {
            run(&format!(r#"(buffer-create "{name}")"#), &env, &ctx);
            set_text(name, text, &ctx);
        }
        run(
            r#"(with-current-buffer "old"
                 (lambda ()
                   (visual-line-mode 1)
                   (make-fold 0 7)))
               (with-current-buffer "new" (lambda () (display-line-numbers-mode 1)))"#,
            &env,
            &ctx,
        );
        let old = left_in("old", &env, &ctx);
        let new = left_in("new", &env, &ctx);
        run(r#"(compare-buffers "old" "new")"#, &env, &ctx);
        assert_eq!(rows(&env, &ctx)[1], "~ 2 two | ~ 2 TWO", "the fold is open");
        press("C-c = q", &env, &ctx);
        assert_eq!(left_in("old", &env, &ctx), old);
        assert_eq!(left_in("new", &env, &ctx), new);
        assert_eq!(
            printed(
                r#"(with-current-buffer "old"
                     (lambda () (mapcar 'fold-closed-p (folds-in 0 (point-max)))))"#,
                &env,
                &ctx
            ),
            "(t)"
        );
    }

    #[test]
    fn a_text_is_marked_only_while_the_comparison_is_on_the_screen() {
        let (ctx, env) = compared(OLD, NEW);
        run("(tab-select 0)", &env, &ctx);
        assert_eq!(left_in("old", &env, &ctx), NOTHING);
        assert_eq!(left_in("new", &env, &ctx), NOTHING);
        run(
            r#"(with-current-buffer "old" (lambda () (goto-char 0) (insert "zero\n")))"#,
            &env,
            &ctx,
        );
        assert_eq!(left_in("old", &env, &ctx), NOTHING);
        run("(tab-select 1)", &env, &ctx);
        assert_eq!(rows(&env, &ctx)[0], "- 1 zero | /");
        // The buffer of another is in this one too, marked for this one now.
        run(r#"(buffer-create "newer")"#, &env, &ctx);
        set_text("newer", "zero\none\ntwo\n", &ctx);
        run(r#"(compare-buffers "old" "newer")"#, &env, &ctx);
        assert_eq!(
            rows(&env, &ctx)[..4],
            [
                "1 zero | 1 zero",
                "2 one | 2 one",
                "3 two | 3 two",
                "- 4 three | /"
            ]
        );
        assert_eq!(printed("(tab-name)", &env, &ctx), r#""compare 2""#);
        press("C-c = q", &env, &ctx);
        assert_eq!(rows(&env, &ctx)[0], "- 1 zero | /");
    }

    #[test]
    fn a_new_name_and_a_new_mode_change_nothing() {
        let (ctx, env) = compared(OLD, NEW);
        let before = rows(&env, &ctx);
        run(
            r#"(rename-buffer "newer") (make-mode 'my-mode)"#,
            &env,
            &ctx,
        );
        press("M-n", &env, &ctx);
        assert_eq!(echo(&ctx), "Difference 2 of 3");
        run("(set-major-mode 'my-mode)", &env, &ctx);
        assert_eq!(rows(&env, &ctx), before);
        press("M-n", &env, &ctx);
        assert_eq!(echo(&ctx), "Difference 3 of 3");
    }

    #[test]
    fn something_else_in_one_of_its_windows_is_no_end() {
        let (ctx, env) = compared(OLD, NEW);
        run(r#"(switch-to-buffer "*scratch*")"#, &env, &ctx);
        press("C-x o <down>", &env, &ctx);
        assert_eq!(rows(&env, &ctx)[1].split(" | ").next(), Some("~ 2 two"));
        press("C-x o", &env, &ctx);
        run(r#"(switch-to-buffer "new")"#, &env, &ctx);
        assert_eq!(rows(&env, &ctx)[1], "~ 2 two | ~ 2 TWO");
        // And another window on one of them takes the place of its own.
        press("C-x 2 C-x 0", &env, &ctx);
        assert_eq!(rows(&env, &ctx)[1], "~ 2 two | ~ 2 TWO");
        press("M-n", &env, &ctx);
        assert_eq!(echo(&ctx), "Difference 2 of 3");
    }

    /// The cost must not grow with the square of the differences: a command
    /// has only so much, and each change of the texts is one.
    #[test]
    fn long_texts_are_compared_within_the_fuel_of_a_command() {
        let old: String = (0..20_000).map(|n| format!("line number {n}\n")).collect();
        let new: String = (0..20_000)
            .map(|n| {
                if n % 20 == 3 {
                    format!("the line {n}\n")
                } else {
                    format!("line number {n}\n")
                }
            })
            .collect();
        let (ctx, env) = compared(&old, &new);
        let meter = ctx.fuel_meter();
        let (_, again) = risp::measure(&meter, || {
            run("(compare--update (compare--state))", &env, &ctx)
        });
        run("(mark-whole-buffer)", &env, &ctx);
        let (_, copying) = risp::measure(&meter, || run("(compare-copy-right)", &env, &ctx));
        assert!(text("new", &ctx) == old, "not all of it was copied");
        assert!(again < 3_000_000, "{again}");
        assert!(copying < 5_000_000, "{copying}");
    }
}
