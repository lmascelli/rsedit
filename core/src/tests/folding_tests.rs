//! Folds: the table that moves with the text, the primitives, the lines a
//! window draws and steps over, the commands of the `folding' module and
//! vim's keys for them, and a search that opens what it finds folded.
//!
//! Design: `doc/architettura-editor.typ, <fold>`.
#[cfg(test)]
mod tests {
    use crate::buffer::fold::FoldTable;
    use crate::buffer::{BufferTrait, gap_buffer::GapBuffer};
    use crate::editor::{EditorState, create_global_env};
    use crate::input::{
        KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseKind, parse_key_sequence,
    };
    use crate::tests::shipped::module_source;
    use crate::ui::{Face, RenderableWindowView};
    use risp::{Env, EvalError, LispExp, Parser, eval};
    use std::sync::Arc;

    type Ctx = EditorState<GapBuffer>;

    const W: usize = 80;
    const H: usize = 24;

    /// Six lines: each is "line N", so line N starts at offset 7 * N and
    /// ends, before its newline, at 7 * N + 6.
    const SIX: &str = "line 0\nline 1\nline 2\nline 3\nline 4\nline 5\n";

    fn eval_str(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> Result<LispExp<Ctx>, EvalError<Ctx>> {
        let ast = Parser::new(&format!("(progn {src})"))
            .next()
            .expect("test source must parse");
        eval(&ast, env.clone(), ctx)
    }

    fn run(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> LispExp<Ctx> {
        eval_str(src, env, ctx).unwrap_or_else(|why| panic!("evaluating {src}: {why:?}"))
    }

    fn number(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> usize {
        match run(src, env, ctx) {
            LispExp::Number(n) => n as usize,
            other => panic!("{src} answered {other:?}, not a number"),
        }
    }

    /// Returns an editor whose *scratch* holds TEXT, point at the top, with
    /// the shipped Lisp of the keys, the line numbers, the wrapping and the
    /// folding commands.
    fn editor(text: &str) -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        env.set_variable("frame-width".into(), LispExp::number(W as f64));
        env.set_variable("frame-height".into(), LispExp::number(H as f64));
        for module in [
            "commands",
            "debug",
            "common-keymaps",
            "display-line-numbers",
            "visual-line",
            "folding",
        ] {
            eval_str(&module_source(module), &env, &ctx).expect("loading the shipped lisp");
        }
        ctx.with_buffer_mut("*scratch*", |b| {
            b.text = GapBuffer::from(text);
            b.text.cursor_move(0, 0);
            b.is_modified = false;
        });
        (ctx, env)
    }

    fn text(ctx: &Ctx) -> String {
        ctx.with_buffer("*scratch*", |b| b.text.to_string())
            .expect("*scratch*")
    }

    fn point(ctx: &Ctx) -> usize {
        ctx.with_buffer("*scratch*", |b| b.text.cursor_pos_1d())
            .expect("*scratch*")
    }

    /// Returns whether each fold of *scratch* is closed, in order of start.
    fn closed(ctx: &Ctx) -> Vec<bool> {
        ctx.with_buffer("*scratch*", |b| b.folds.iter().map(|f| f.closed).collect())
            .expect("*scratch*")
    }

    fn press(keys: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        for key in parse_key_sequence(keys).unwrap_or_else(|| panic!("{keys} does not parse")) {
            ctx.handle_key_event(key, env);
        }
    }

    fn type_text(text: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        for c in text.chars() {
            ctx.handle_key_event(KeyEvent::new(KeyCode::Char(c)), env);
        }
    }

    /// Returns the window showing *scratch*, in a freshly composed frame.
    fn view(ctx: &Ctx, env: &Arc<Env<Ctx>>) -> RenderableWindowView {
        ctx.snapshot(env, W, H)
            .views
            .into_iter()
            .find(|v| v.buffer_name == "*scratch*")
            .expect("*scratch* must be on screen")
    }

    /// Returns the rows of VIEW with text on them, trailing blanks cut.
    fn shown(view: &RenderableWindowView) -> Vec<String> {
        let mut rows: Vec<String> = view
            .lines
            .iter()
            .map(|row| row.trim_end().to_string())
            .collect();
        while rows.last().is_some_and(String::is_empty) {
            rows.pop();
        }
        rows
    }

    /// A hundred lines, "line 0" to "line 99".
    fn hundred() -> String {
        (0..100).map(|n| format!("line {n}\n")).collect()
    }

    /// Folds the lines of *scratch* after line FROM up to line TO, counted
    /// from zero: from the end of one to the end of the other.
    fn fold_lines(from: usize, to: usize, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> usize {
        number(
            &format!(
                "(make-fold (save-excursion (goto-char (line-column-to-position {} 0)) \
                 (end-of-line) (point)) \
                 (save-excursion (goto-char (line-column-to-position {} 0)) \
                 (end-of-line) (point)))",
                from + 1,
                to + 1
            ),
            env,
            ctx,
        )
    }

    fn click(ctx: &Ctx, env: &Arc<Env<Ctx>>, column: u16, row: u16) {
        ctx.handle_mouse_event(
            MouseEvent {
                kind: MouseKind::Down(MouseButton::Left),
                column,
                row,
                modifiers: KeyModifiers::default(),
            },
            env,
        );
    }

    // ---------------- the table ----------------

    #[test]
    fn the_table_moves_with_the_text_as_overlays_do() {
        let mut table = FoldTable::default();
        let id = table.add(10, 20, "...", "test").expect("a fold");
        table.adjust_for_insert(10, 3);
        let fold = table.get(id).expect("still there");
        assert_eq!(
            (fold.start, fold.end),
            (13, 23),
            "text at the start goes before"
        );
        table.adjust_for_insert(23, 2);
        let fold = table.get(id).expect("still there");
        assert_eq!((fold.start, fold.end), (13, 23), "and at the end after it");
        table.adjust_for_insert(15, 1);
        let fold = table.get(id).expect("still there");
        assert_eq!((fold.start, fold.end), (13, 24), "inside, it grows");
        table.adjust_for_delete(14, 20);
        let fold = table.get(id).expect("still there");
        assert_eq!((fold.start, fold.end), (13, 18));
        table.adjust_for_delete(12, 30);
        assert!(table.get(id).is_none(), "its text gone, the fold goes");
        assert!(table.is_empty());
    }

    #[test]
    fn folds_at_a_position_come_outermost_first() {
        let mut table = FoldTable::default();
        let inner = table.add(20, 30, "...", "test").expect("inner");
        let outer = table.add(10, 50, "...", "test").expect("outer");
        let at: Vec<usize> = table.at(25).iter().map(|fold| fold.id).collect();
        assert_eq!(at, vec![outer, inner]);
        assert_eq!(table.at(50).len(), 1, "a fold covers its end");
        assert!(table.at(51).is_empty());
        assert_eq!(table.remove_category(Some("test")), 2);
    }

    // ---------------- the primitives ----------------

    #[test]
    fn a_closed_fold_hides_the_lines_after_its_first_and_keeps_the_text() {
        let (ctx, env) = editor(SIX);
        let fold = number("(make-fold 13 27)", &env, &ctx);
        assert_eq!(text(&ctx), SIX, "nothing is removed");
        assert_eq!(
            shown(&view(&ctx, &env)),
            vec!["line 0", "line 1...", "line 4", "line 5"]
        );
        assert!(run(&format!("(fold-closed-p {fold})"), &env, &ctx).is_truthy());
        assert_eq!(number(&format!("(fold-start {fold})"), &env, &ctx), 13);
        assert_eq!(number(&format!("(fold-end {fold})"), &env, &ctx), 27);
        run(&format!("(open-fold {fold})"), &env, &ctx);
        assert_eq!(shown(&view(&ctx, &env)).len(), 6, "open, every line shows");
        run(&format!("(close-fold {fold})"), &env, &ctx);
        assert_eq!(shown(&view(&ctx, &env)).len(), 4);
        assert!(run(&format!("(delete-fold {fold})"), &env, &ctx).is_truthy());
        assert!(run(&format!("(delete-fold {fold})"), &env, &ctx).is_nil());
        assert_eq!(shown(&view(&ctx, &env)).len(), 6);
    }

    #[test]
    fn a_fold_within_one_line_is_not_made() {
        let (ctx, env) = editor(SIX);
        assert!(run("(make-fold 2 5)", &env, &ctx).is_nil());
        assert!(run("(make-fold 13 13)", &env, &ctx).is_nil());
        assert!(run("(folds-in (point-min) (point-max))", &env, &ctx).is_nil());
    }

    #[test]
    fn a_placeholder_of_its_own_and_categories() {
        let (ctx, env) = editor(SIX);
        run("(make-fold 6 13 'mine \" [+1]\")", &env, &ctx);
        run("(make-fold 27 34 'other)", &env, &ctx);
        assert_eq!(
            shown(&view(&ctx, &env)),
            vec!["line 0 [+1]", "line 2", "line 3...", "line 5"]
        );
        assert_eq!(number("(remove-folds 'mine)", &env, &ctx), 1);
        assert_eq!(number("(length (folds-in 0 100))", &env, &ctx), 1);
        assert_eq!(number("(remove-folds)", &env, &ctx), 1);
    }

    #[test]
    fn the_placeholder_is_drawn_in_the_comment_face() {
        let (ctx, env) = editor(SIX);
        run("(make-fold 13 27)", &env, &ctx);
        let drawn = view(&ctx, &env);
        assert!(
            drawn.highlights.iter().any(|h| h.row == 1
                && h.start_col == 6
                && h.end_col == 9
                && h.face == Face::COMMENT),
            "{:?}",
            drawn.highlights
        );
    }

    #[test]
    fn folds_at_and_folds_in_name_them() {
        let (ctx, env) = editor(SIX);
        let outer = number("(make-fold 6 34)", &env, &ctx);
        let inner = number("(make-fold 20 27)", &env, &ctx);
        assert_eq!(
            run("(folds-at 22)", &env, &ctx),
            run(&format!("(list {outer} {inner})"), &env, &ctx)
        );
        assert_eq!(
            run("(folds-in 10 30)", &env, &ctx),
            run(&format!("(list {inner})"), &env, &ctx)
        );
    }

    #[test]
    fn a_fold_to_the_end_of_the_buffer_hides_its_last_lines() {
        let (ctx, env) = editor(SIX);
        run("(make-fold 27 (point-max))", &env, &ctx);
        assert_eq!(
            shown(&view(&ctx, &env)),
            vec!["line 0", "line 1", "line 2", "line 3..."]
        );
    }

    // ---------------- point ----------------

    #[test]
    fn closing_a_fold_around_point_takes_point_to_the_end_of_its_first_line() {
        let (ctx, env) = editor(SIX);
        run("(goto-char 16)", &env, &ctx);
        run("(make-fold 13 27)", &env, &ctx);
        assert_eq!(point(&ctx), 13);
        run("(open-fold (car (folds-at 13))) (goto-char 23)", &env, &ctx);
        run("(close-fold (car (folds-at 13)))", &env, &ctx);
        assert_eq!(point(&ctx), 13);
    }

    #[test]
    fn a_move_by_lines_steps_over_a_closed_fold() {
        let (ctx, env) = editor(SIX);
        run("(make-fold 13 27) (goto-char 9)", &env, &ctx);
        run("(next-line)", &env, &ctx);
        assert_eq!(point(&ctx), 30, "line 4, column 2");
        run("(previous-line)", &env, &ctx);
        assert_eq!(point(&ctx), 9);
        press("C-n C-n", &env, &ctx);
        assert_eq!(point(&ctx), 37, "line 5, the column kept");
        assert_eq!(closed(&ctx), vec![true], "the fold stays closed");
    }

    #[test]
    fn a_command_that_leaves_point_in_a_fold_opens_it() {
        let (ctx, env) = editor(SIX);
        run("(make-fold 13 27) (goto-char 13)", &env, &ctx);
        press("C-f", &env, &ctx);
        assert_eq!(point(&ctx), 14);
        assert_eq!(closed(&ctx), vec![false], "point is where it is seen");
        assert_eq!(shown(&view(&ctx, &env)).len(), 6);
    }

    #[test]
    fn an_undo_into_a_fold_opens_it() {
        let (ctx, env) = editor(SIX);
        press("C-n C-n C-e", &env, &ctx);
        type_text("x", &env, &ctx);
        run("(goto-char 0) (make-fold 13 28)", &env, &ctx);
        assert_eq!(closed(&ctx), vec![true]);
        press("C-/", &env, &ctx);
        assert_eq!(text(&ctx), SIX);
        assert_eq!(closed(&ctx), vec![false]);
    }

    // ---------------- the text changing ----------------

    #[test]
    fn typing_at_the_end_of_a_folded_line_stays_in_sight() {
        let (ctx, env) = editor(SIX);
        run("(make-fold 13 27) (goto-char 13)", &env, &ctx);
        type_text("!", &env, &ctx);
        assert_eq!(
            shown(&view(&ctx, &env)),
            vec!["line 0", "line 1!...", "line 4", "line 5"]
        );
        assert_eq!(closed(&ctx), vec![true]);
    }

    #[test]
    fn deleting_what_a_fold_holds_removes_it() {
        let (ctx, env) = editor(SIX);
        run("(make-fold 13 27)", &env, &ctx);
        run("(delete-region 13 27)", &env, &ctx);
        assert!(run("(folds-in 0 100)", &env, &ctx).is_nil());
        assert_eq!(
            shown(&view(&ctx, &env)),
            vec!["line 0", "line 1", "line 4", "line 5"]
        );
    }

    // ---------------- on screen ----------------

    #[test]
    fn a_screenful_counts_the_lines_drawn() {
        let lines: String = (0..200).map(|n| format!("line {n}\n")).collect();
        let (ctx, env) = editor(&lines);
        fold_lines(10, 80, &env, &ctx);
        let rows = shown(&view(&ctx, &env));
        assert_eq!(&rows[10..12], &["line 10...", "line 81"]);
        let height = view(&ctx, &env).lines.len();
        press("C-v", &env, &ctx);
        // Two lines kept from the screenful before, as C-v keeps them.
        let rank = height - 2;
        let expected = if rank <= 10 { rank } else { 81 + rank - 11 };
        assert_eq!(
            shown(&view(&ctx, &env)).remove(0),
            format!("line {expected}")
        );
        press("M-v", &env, &ctx);
        assert_eq!(shown(&view(&ctx, &env)).remove(0), "line 0");
    }

    #[test]
    fn line_numbers_jump_over_a_fold() {
        let (ctx, env) = editor(SIX);
        run(
            "(display-line-numbers-mode 1) (make-fold 13 27)",
            &env,
            &ctx,
        );
        let numbers: Vec<String> = view(&ctx, &env)
            .gutter
            .iter()
            .map(|cell| cell.text.trim().to_string())
            .collect();
        assert_eq!(&numbers[..4], &["1", "2", "5", "6"]);
    }

    #[test]
    fn highlights_are_drawn_below_a_fold_further_than_the_window_is_high() {
        let (ctx, env) = editor(&hundred());
        fold_lines(1, 80, &env, &ctx);
        run(
            "(make-overlay (line-column-to-position 91 0) \
             (line-column-to-position 91 7) 'error)",
            &env,
            &ctx,
        );
        let drawn = view(&ctx, &env);
        let row = shown(&drawn)
            .iter()
            .position(|row| row == "line 90")
            .expect("line 90 on screen");
        let error = Face::intern("error");
        assert!(
            drawn
                .highlights
                .iter()
                .any(|h| h.row == row && h.face == error),
            "the overlay on line 90, row {row}"
        );
    }

    #[test]
    fn a_click_below_a_fold_lands_on_the_line_drawn_there() {
        let (ctx, env) = editor(SIX);
        run("(setq mouse-mode t) (make-fold 13 27)", &env, &ctx);
        view(&ctx, &env);
        click(&ctx, &env, 3, 2);
        assert_eq!(point(&ctx), 31, "line 4, column 3");
        click(&ctx, &env, 30, 1);
        assert_eq!(point(&ctx), 13, "on the placeholder, the end of the line");
        click(&ctx, &env, 0, 10);
        assert_eq!(
            ctx.with_buffer("*scratch*", |b| b.text.cursor_pos().0),
            Some(6),
            "below the last row, its line: the empty one after the last newline"
        );
        assert_eq!(closed(&ctx), vec![true]);
    }

    #[test]
    fn a_wrapped_window_draws_the_placeholder_and_steps_over_the_fold() {
        let (ctx, env) = editor(SIX);
        run("(visual-line-mode 1) (make-fold 13 27)", &env, &ctx);
        assert_eq!(
            shown(&view(&ctx, &env)),
            vec!["line 0", "line 1...", "line 4", "line 5"]
        );
        run("(goto-char 9)", &env, &ctx);
        press("C-n", &env, &ctx);
        assert_eq!(point(&ctx), 30);
    }

    // ---------------- the blocks ----------------

    #[test]
    fn blocks_between_brackets_leave_a_closer_that_starts_its_line() {
        let source = "fn main() {\n    a();\n    b();\n}\nfn x() {}\n";
        let (ctx, env) = editor(source);
        // From the end of "fn main() {" to the end of "    b();".
        assert_eq!(
            run("(fold-blocks)", &env, &ctx),
            run("(list (cons 11 29))", &env, &ctx)
        );
        let (ctx, env) = editor("(defun f ()\n  (a)\n  (b))\n");
        assert_eq!(
            run("(fold-blocks 'brackets)", &env, &ctx),
            run("(list (cons 11 24))", &env, &ctx),
            "a closer at the end of a line goes with it"
        );
    }

    #[test]
    fn blocks_by_indentation() {
        let source = "def f():\n    a\n\n    b\nc\n    d\n";
        let (ctx, env) = editor(source);
        assert_eq!(
            run("(fold-blocks 'indentation)", &env, &ctx),
            run("(list (cons 8 21) (cons 23 29))", &env, &ctx)
        );
    }

    #[test]
    fn blocks_by_headings() {
        let source = "# A\ntext\n## B\nmore\n\n# C\nend\n";
        let (ctx, env) = editor(source);
        // # A to "more", the blank line left out; ## B to "more"; # C to "end".
        assert_eq!(
            run("(fold-blocks \"#+ \")", &env, &ctx),
            run("(list (cons 3 18) (cons 13 18) (cons 23 27))", &env, &ctx)
        );
    }

    // ---------------- the commands ----------------

    const RUST: &str =
        "fn a() {\n    if x {\n        y();\n    }\n    z();\n}\nfn b() {\n    w();\n}\n";

    #[test]
    fn fold_toggle_folds_the_block_and_opens_it_again() {
        let (ctx, env) = editor(RUST);
        run("(fold-toggle)", &env, &ctx);
        assert_eq!(
            shown(&view(&ctx, &env)),
            vec!["fn a() {...", "}", "fn b() {", "    w();", "}"]
        );
        assert_eq!(point(&ctx), 0, "point on the first line stays");
        run("(fold-toggle)", &env, &ctx);
        assert_eq!(shown(&view(&ctx, &env)).len(), 9);
        run("(fold-toggle)", &env, &ctx);
        assert_eq!(closed(&ctx), vec![true], "the same fold, closed again");
    }

    #[test]
    fn fold_close_inside_a_block_folds_the_innermost_and_moves_point() {
        let (ctx, env) = editor(RUST);
        run("(goto-char 30)", &env, &ctx); // in "y();"
        run("(fold-close)", &env, &ctx);
        assert_eq!(point(&ctx), 19, "the end of \"    if x {{\"");
        assert_eq!(
            &shown(&view(&ctx, &env))[..4],
            &["fn a() {", "    if x {...", "    }", "    z();"]
        );
        run("(fold-close)", &env, &ctx);
        assert_eq!(ctx.snapshot(&env, W, H).echo_message, "Already folded");
    }

    #[test]
    fn fold_all_folds_every_block_and_fold_open_one_level() {
        let (ctx, env) = editor(RUST);
        run("(fold-all)", &env, &ctx);
        assert_eq!(
            shown(&view(&ctx, &env)),
            vec!["fn a() {...", "}", "fn b() {...", "}"]
        );
        run("(fold-open)", &env, &ctx);
        assert_eq!(
            &shown(&view(&ctx, &env))[..4],
            &["fn a() {", "    if x {...", "    }", "    z();"],
            "the block inside stays folded"
        );
        run("(unfold-all)", &env, &ctx);
        assert_eq!(shown(&view(&ctx, &env)).len(), 9);
        run("(fold-all)", &env, &ctx);
        assert_eq!(
            closed(&ctx),
            vec![true, true, true],
            "made again, not twice"
        );
    }

    #[test]
    fn fold_region_folds_the_lines_after_the_first() {
        let (ctx, env) = editor(SIX);
        run("(fold-region 2 30)", &env, &ctx);
        assert_eq!(shown(&view(&ctx, &env)), vec!["line 0...", "line 5"]);
    }

    #[test]
    fn a_mode_says_how_its_blocks_are_found() {
        let (ctx, env) = editor("a:\n  b: 1\n  c: 2\nd: 3\n");
        run(
            "(put 'fundamental-mode 'fold-method 'indentation)",
            &env,
            &ctx,
        );
        run("(fold-toggle)", &env, &ctx);
        assert_eq!(shown(&view(&ctx, &env)), vec!["a:...", "d: 3"]);
    }

    #[test]
    fn vim_folds_with_z() {
        let (ctx, env) = editor(RUST);
        for module in ["indent", "vim"] {
            eval_str(&module_source(module), &env, &ctx).expect("loading vim");
        }
        run("(vim-mode t)", &env, &ctx);
        type_text("zc", &env, &ctx);
        assert_eq!(closed(&ctx), vec![true]);
        type_text("zo", &env, &ctx);
        assert_eq!(closed(&ctx), vec![false]);
        type_text("za", &env, &ctx);
        assert_eq!(closed(&ctx), vec![true]);
        type_text("zR", &env, &ctx);
        assert_eq!(closed(&ctx), vec![false]);
        type_text("zM", &env, &ctx);
        assert_eq!(closed(&ctx), vec![true, true, true]);
        type_text("zz", &env, &ctx);
        assert!(
            !ctx.get_logs().iter().any(|line| line.contains("Vim: ")),
            "{:?}",
            ctx.get_logs()
        );
    }

    // ---------------- searching ----------------

    /// A match in a fold, "needle" on line 2, and another after it.
    const NEEDLES: &str = "top\nhead {\n  needle\n}\nneedle\n";

    fn folded_needles() -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = editor(NEEDLES);
        run("(make-fold 10 19)", &env, &ctx);
        assert_eq!(closed(&ctx), vec![true]);
        (ctx, env)
    }

    #[test]
    fn a_search_opens_the_fold_its_match_is_in_while_it_is_there() {
        let (ctx, env) = folded_needles();
        run("(isearch-forward)", &env, &ctx);
        type_text("needle", &env, &ctx);
        assert_eq!(point(&ctx), 19);
        assert_eq!(closed(&ctx), vec![false], "open while the search is on it");
        press("C-s", &env, &ctx);
        assert_eq!(point(&ctx), 28);
        assert_eq!(closed(&ctx), vec![true], "closed again once it moves on");
        press("C-r", &env, &ctx);
        press("C-r", &env, &ctx);
        assert_eq!(closed(&ctx), vec![false]);
        ctx.handle_key_event(KeyEvent::new(KeyCode::Enter), &env);
        assert_eq!(closed(&ctx), vec![false], "and open where the search ends");
    }

    #[test]
    fn a_search_abandoned_closes_what_it_opened() {
        let (ctx, env) = folded_needles();
        run("(isearch-forward)", &env, &ctx);
        type_text("needle", &env, &ctx);
        assert_eq!(closed(&ctx), vec![false]);
        press("C-g", &env, &ctx);
        assert_eq!(point(&ctx), 0);
        assert_eq!(closed(&ctx), vec![true]);
    }

    // ---------------- kept from one run to the next ----------------

    /// A directory of the test's own, with a state directory under it.
    struct Sandbox(std::path::PathBuf);

    impl Sandbox {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("rsedit-folds-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(dir.join("state")).expect("creating the sandbox");
            Sandbox(dir)
        }

        fn file(&self, name: &str, contents: &str) -> String {
            let path = self.0.join(name);
            std::fs::write(&path, contents).expect("writing a file");
            path.display().to_string()
        }

        fn state(&self) -> Result<std::path::PathBuf, crate::paths::DirError> {
            Ok(self.0.join("state"))
        }
    }

    impl Drop for Sandbox {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Opens PATH, and returns whether each of its folds is closed.
    fn open_folds(path: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> Vec<bool> {
        run(&format!("(find-file {path:?})"), env, ctx);
        ctx.with_current_buffer(|b| b.folds.iter().map(|f| f.closed).collect())
    }

    /// Folds every block of the file at PATH, then opens the outermost one
    /// on its first line: fn a open, the if in it and fn b closed.
    fn fold_and_open_one(path: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        run(
            &format!("(find-file {path:?}) (fold-all) (goto-char 0) (fold-open)"),
            env,
            ctx,
        );
        assert_eq!(
            ctx.with_current_buffer(|b| b.folds.iter().map(|f| f.closed).collect::<Vec<_>>()),
            vec![false, true, true]
        );
    }

    #[test]
    fn the_folds_of_a_file_come_back_in_the_next_run() {
        let sandbox = Sandbox::new("next-run");
        let path = sandbox.file("a.rs", RUST);
        {
            let (ctx, env) = editor("");
            fold_and_open_one(&path, &env, &ctx);
            assert!(ctx.save_session(&env, sandbox.state()));
        }
        let (ctx, env) = editor("");
        assert!(ctx.load_session(&env, sandbox.state()));
        assert_eq!(open_folds(&path, &env, &ctx), vec![false, true, true]);
    }

    #[test]
    fn a_file_changed_since_gets_no_folds_back() {
        let sandbox = Sandbox::new("changed");
        let path = sandbox.file("a.rs", RUST);
        {
            let (ctx, env) = editor("");
            fold_and_open_one(&path, &env, &ctx);
            assert!(ctx.save_session(&env, sandbox.state()));
        }
        sandbox.file("a.rs", &format!("// new\n{RUST}"));
        let (ctx, env) = editor("");
        assert!(ctx.load_session(&env, sandbox.state()));
        assert_eq!(open_folds(&path, &env, &ctx), Vec::<bool>::new());
    }

    #[test]
    fn a_fold_whose_first_line_reads_otherwise_is_left_out() {
        let sandbox = Sandbox::new("header");
        let path = sandbox.file("a.rs", RUST);
        {
            let (ctx, env) = editor("");
            fold_and_open_one(&path, &env, &ctx);
            assert!(ctx.save_session(&env, sandbox.state()));
        }
        // As long as it was, with "fn b" now "fn c".
        sandbox.file("a.rs", &RUST.replace("fn b", "fn c"));
        let (ctx, env) = editor("");
        assert!(ctx.load_session(&env, sandbox.state()));
        assert_eq!(open_folds(&path, &env, &ctx), vec![false, true]);
    }

    #[test]
    fn closing_the_buffer_keeps_its_folds_for_the_next_time_it_opens() {
        let sandbox = Sandbox::new("close");
        let path = sandbox.file("a.rs", RUST);
        let (ctx, env) = editor("");
        fold_and_open_one(&path, &env, &ctx);
        run("(close-buffer (current-buffer))", &env, &ctx);
        assert_eq!(open_folds(&path, &env, &ctx), vec![false, true, true]);
        // Every fold taken away, and the buffer closed: nothing comes back.
        run("(remove-folds) (close-buffer (current-buffer))", &env, &ctx);
        assert_eq!(open_folds(&path, &env, &ctx), Vec::<bool>::new());
    }

    #[test]
    fn with_save_folds_nil_nothing_is_kept() {
        let sandbox = Sandbox::new("off");
        let path = sandbox.file("a.rs", RUST);
        let (ctx, env) = editor("");
        run("(setq save-folds nil)", &env, &ctx);
        fold_and_open_one(&path, &env, &ctx);
        run("(close-buffer (current-buffer))", &env, &ctx);
        assert_eq!(open_folds(&path, &env, &ctx), Vec::<bool>::new());
        assert!(run("(session-value 'folding-files)", &env, &ctx).is_nil());
    }

    #[test]
    fn folds_in_a_category_and_the_others() {
        let (ctx, env) = editor(SIX);
        let mine = number("(make-fold 6 13 'mine)", &env, &ctx);
        run("(make-fold 20 27)", &env, &ctx);
        assert_eq!(
            run("(folds-in 0 100 'mine)", &env, &ctx),
            run(&format!("(list {mine})"), &env, &ctx)
        );
        assert_eq!(number("(length (folds-in 0 100))", &env, &ctx), 2);
    }

    // ---------------- a replace, a preview, the cursor ----------------

    /// A "cat" on each of two lines that two closed folds hide: the first
    /// fold hides line 1, the second line 3.
    const TWO_CATS: &str = "x\n  cat\ny\n  cat\nz\n";

    #[test]
    fn a_replace_opens_the_fold_of_the_match_it_offers_and_closes_it_after() {
        let (ctx, env) = editor(TWO_CATS);
        run("(make-fold 1 7) (make-fold 9 15)", &env, &ctx);
        assert_eq!(closed(&ctx), vec![true, true]);
        run(r#"(query-replace "cat" "dog")"#, &env, &ctx);
        assert_eq!(closed(&ctx), vec![false, true], "the first match shows");
        run("(replace-skip)", &env, &ctx);
        assert_eq!(closed(&ctx), vec![true, false], "and then the second");
        run("(replace-this)", &env, &ctx);
        assert_eq!(text(&ctx), "x\n  cat\ny\n  dog\nz\n");
        assert_eq!(closed(&ctx), vec![true, true], "nothing left to show");
    }

    #[test]
    fn a_replace_left_halfway_closes_what_it_opened() {
        let (ctx, env) = editor(TWO_CATS);
        run("(make-fold 1 7) (make-fold 9 15)", &env, &ctx);
        run(r#"(query-replace "cat" "dog")"#, &env, &ctx);
        assert_eq!(closed(&ctx), vec![false, true]);
        run("(replace-abandon)", &env, &ctx);
        assert_eq!(closed(&ctx), vec![true, true]);
        assert_eq!(point(&ctx), 0, "back where it began");
    }

    #[test]
    fn a_replace_from_the_keys_leaves_open_the_fold_point_ends_in() {
        let (ctx, env) = editor(TWO_CATS);
        run("(make-fold 1 7) (make-fold 9 15)", &env, &ctx);
        press("M-%", &env, &ctx);
        type_text("cat", &env, &ctx);
        press("<ret>", &env, &ctx);
        type_text("dog", &env, &ctx);
        press("<ret>", &env, &ctx);
        assert_eq!(closed(&ctx), vec![false, true]);
        // No to the first, and done at the second: point stays on it.
        type_text("n", &env, &ctx);
        type_text("q", &env, &ctx);
        assert_eq!(text(&ctx), TWO_CATS);
        assert_eq!(closed(&ctx), vec![true, false]);
    }

    #[test]
    fn a_preview_from_occur_opens_the_fold_the_line_is_in() {
        let (ctx, env) = editor(TWO_CATS);
        eval_str(&module_source("occur"), &env, &ctx).expect("loading occur");
        run("(make-fold 1 7) (make-fold 9 15)", &env, &ctx);
        run(r#"(occur "cat")"#, &env, &ctx);
        let listing = ctx.get_current_buffer_name();
        assert_ne!(listing, "*scratch*", "the listing is shown");
        run(&format!("(results-visit 1 \"{listing}\" t)"), &env, &ctx);
        assert_eq!(ctx.get_current_buffer_name(), listing, "a preview stays");
        assert_eq!(closed(&ctx), vec![true, false]);
    }

    #[test]
    fn point_at_the_end_of_a_folded_line_is_drawn_in_front_of_the_placeholder() {
        let (ctx, env) = editor("fn a {\n  b\n}\nc\n");
        run("(make-fold 6 10) (goto-char 6)", &env, &ctx);
        let shown = view(&ctx, &env);
        assert!(
            shown.lines[0].trim_end().len() > "fn a {".len()
                && shown.lines[0].starts_with("fn a {"),
            "the placeholder follows the line: {:?}",
            shown.lines[0]
        );
        assert_eq!(shown.cursor_rel_pos, Some((6, 0)));
        // Point at the end of a line with no fold is past its end, as ever.
        run("(goto-char 12)", &env, &ctx);
        assert_eq!(view(&ctx, &env).cursor_rel_pos, Some((1, 1)));
    }
}
