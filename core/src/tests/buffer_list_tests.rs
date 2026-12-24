//! `buffer-list.lisp`: the listing and `C-x b`, including filtered and grouped rows
//! and marks that stay with their original buffer.
//!
//! Design: `doc/architettura-editor.typ, <mod-buffer-list>`.
#[cfg(test)]
mod tests {
    use crate::buffer::gap_buffer::GapBuffer;
    use crate::editor::{EditorState, create_global_env};
    use crate::input::{KeyCode, KeyEvent, KeyModifiers};
    use risp::{Env, EvalError, LispExp, Parser, eval};
    use std::sync::Arc;

    type Ctx = EditorState<GapBuffer>;

    fn eval_str(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> Result<LispExp<Ctx>, EvalError<Ctx>> {
        let ast = Parser::new(&format!("(progn {src})"))
            .next()
            .expect("test source must parse");
        eval(&ast, env.clone(), ctx)
    }

    fn run(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> LispExp<Ctx> {
        let result =
            eval_str(src, env, ctx).unwrap_or_else(|why| panic!("evaluating {src}: {why:?}"));
        crate::tests::file_io_tests::settle(ctx, env);
        result
    }

    fn editor() -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        env.set_variable("frame-width".into(), LispExp::number(100.0));
        env.set_variable("frame-height".into(), LispExp::number(24.0));
        for source in [
            include_str!("../../lisp/base/commands.lisp"),
            include_str!("../../lisp/base/debug.lisp"),
            include_str!("../../lisp/features/completion.lisp"),
            include_str!("../../lisp/features/buffer-list.lisp"),
        ] {
            eval_str(source, &env, &ctx).expect("loading the shipped lisp");
        }
        (ctx, env)
    }

    fn listing(env: &Arc<Env<Ctx>>, ctx: &Ctx) -> String {
        match run(
            r#"(with-current-buffer "*Buffer List*" (lambda () (buffer-string)))"#,
            env,
            ctx,
        ) {
            LispExp::String(s) => s.to_string(),
            other => panic!("expected the listing, got {other:?}"),
        }
    }

    // ----------------------------------------------------------------
    // The accessors the listing is built from
    // ----------------------------------------------------------------

    #[test]
    fn a_buffer_with_no_file_behind_it_has_no_file_name() {
        let (ctx, env) = editor();
        assert!(run(r#"(buffer-file-name "*scratch*")"#, &env, &ctx).is_nil());
    }

    #[test]
    fn an_unknown_buffer_answers_nil_rather_than_failing() {
        // A listing asks about names it read off the screen, and one of them
        // may have been killed since.
        let (ctx, env) = editor();
        assert!(run(r#"(buffer-file-name "*nope*")"#, &env, &ctx).is_nil());
        assert!(run(r#"(buffer-modified-p "*nope*")"#, &env, &ctx).is_nil());
        assert!(run(r#"(major-mode "*nope*")"#, &env, &ctx).is_nil());
    }

    #[test]
    fn typing_makes_a_buffer_modified() {
        let (ctx, env) = editor();
        assert!(run(r#"(buffer-modified-p "*scratch*")"#, &env, &ctx).is_nil());
        run(r#"(insert "something")"#, &env, &ctx);
        assert!(!run(r#"(buffer-modified-p "*scratch*")"#, &env, &ctx).is_nil());
    }

    // ----------------------------------------------------------------
    // The listing
    // ----------------------------------------------------------------

    #[test]
    fn every_buffer_gets_a_line() {
        let (ctx, env) = editor();
        run(
            r#"(buffer-create "one" 'fundamental-mode)
               (buffer-create "two" 'fundamental-mode)
               (buffer-list)"#,
            &env,
            &ctx,
        );
        let shown = listing(&env, &ctx);
        for name in ["*scratch*", "one", "two", "*Buffer List*"] {
            assert!(shown.contains(name), "{name} should be listed:\n{shown}");
        }
    }

    #[test]
    fn a_modified_buffer_is_marked_and_a_clean_one_is_not() {
        let (ctx, env) = editor();
        run(
            r#"(buffer-create "dirty" 'fundamental-mode)
               (switch-to-buffer "dirty")
               (insert "x")
               (buffer-list)"#,
            &env,
            &ctx,
        );
        let shown = listing(&env, &ctx);
        assert!(shown.contains("* dirty"), "expected a mark:\n{shown}");
        assert!(
            shown.lines().any(|l| l.starts_with("    *scratch*")),
            "a clean buffer gets no mark:\n{shown}"
        );
    }

    #[test]
    fn the_mode_is_shown() {
        let (ctx, env) = editor();
        run(
            r#"(make-mode 'toy-mode)
               (buffer-create "toy" 'toy-mode)
               (buffer-list)"#,
            &env,
            &ctx,
        );
        assert!(listing(&env, &ctx).contains("toy-mode"));
    }

    #[test]
    fn names_and_modes_are_fitted_by_screen_cells_without_moving_later_columns() {
        use crate::ui::width::{cells, cut};
        let (ctx, env) = editor();
        run(
            r#"(make-mode 'very-long-dedicated-editing-mode)
               (buffer-create "A-really-long-filename-in-the-project.rs" 'very-long-dedicated-editing-mode)
               (buffer-create "日本語日本語日本語日本語日本語日本語.txt")
               (buffer-create "12345678901234567890123")
               (buffer-create "123456789012345678901234")
               (buffer-list)"#,
            &env,
            &ctx,
        );
        let text = listing(&env, &ctx);
        let header = text.lines().nth(1).unwrap();
        assert_eq!(header.find("Size"), Some(28));
        assert_eq!(header.find("Mode"), Some(41));
        assert_eq!(header.find("File"), Some(61));
        for row in text.lines().skip(2) {
            assert_eq!(cells(row), 61, "{row}");
            assert!(matches!(cut(row, 27, 2).as_str(), " 0" | " -"), "{row}");
            assert!(!cut(row, 41, 1).trim().is_empty(), "{row}");
        }
        assert!(text.contains("A-really-lo…-project.rs 0"));
        assert!(text.contains("very-long…ting-mode "));
        assert!(text.contains("日本語日本…語日本語.txt"));
        assert!(text.contains("12345678901234567890123 0"));
        assert!(text.contains("12345678901…45678901234 0"));
    }

    #[test]
    fn shortened_names_still_identify_distinct_buffers_after_marking() {
        let (ctx, env) = editor();
        let first = "report-2026-first-edition.txt";
        let second = "report-2026-second-edition.txt";
        run(
            &format!(
                r#"(setq buffer-list-name-width 12 buffer-list-mode-width 8)
                         (buffer-create "{first}") (buffer-create "{second}") (buffer-list)"#
            ),
            &env,
            &ctx,
        );
        let text = listing(&env, &ctx);
        assert_eq!(text.matches("repor…n.txt ").count(), 2);
        assert_eq!(text.lines().nth(1).unwrap().find("File"), Some(37));
        press_on(first, 'm', &env, &ctx);
        assert_eq!(marks_of(first, &env, &ctx), "> ");
        assert_eq!(marks_of(second, &env, &ctx), "  ");
        press_on(second, '=', &env, &ctx);
        assert!(ctx.get_echo_message().contains(second));
        run("(buffer-list-refresh) (buffer-list-select)", &env, &ctx);
        assert_eq!(ctx.get_current_buffer_name(), second);
    }

    #[test]
    fn fields_keep_combining_marks_with_their_letters_and_controls_on_one_line() {
        let (ctx, env) = editor();
        for (text, expected) in [
            ("ab\u{301}cdexy", "ab\u{301}…xy "),
            ("abcdef\u{301}xy", "ab…xy "),
            ("x\ty\rz", "x y z "),
            ("a\nb", "a b   "),
        ] {
            env.set_variable("sample".into(), LispExp::string(text.into()));
            assert_eq!(
                run("(buffer-list--field sample 6)", &env, &ctx),
                LispExp::string(expected.into())
            );
        }
    }

    // ----------------------------------------------------------------
    // Reading a name back off the screen
    // ----------------------------------------------------------------

    #[test]
    fn return_switches_to_the_buffer_on_the_line() {
        let (ctx, env) = editor();
        run(
            r#"(buffer-create "target" 'fundamental-mode)
               (buffer-list)"#,
            &env,
            &ctx,
        );
        // Find the line `target` is on and go to it.
        let shown = listing(&env, &ctx);
        let line = shown
            .lines()
            .position(|l| l.contains("target"))
            .expect("target should be listed")
            + 1;
        run(
            &format!("(goto-line {line}) (buffer-list-select)"),
            &env,
            &ctx,
        );
        assert_eq!(ctx.get_current_buffer_name(), "target");
    }

    #[test]
    fn a_name_with_spaces_in_it_is_still_read_whole() {
        // The row identifies its buffer independently of whitespace.
        let (ctx, env) = editor();
        run(
            r#"(buffer-create "two words" 'fundamental-mode) (buffer-list)"#,
            &env,
            &ctx,
        );
        let shown = listing(&env, &ctx);
        let line = shown
            .lines()
            .position(|l| l.contains("two words"))
            .expect("listed")
            + 1;
        run(
            &format!("(goto-line {line}) (buffer-list-select)"),
            &env,
            &ctx,
        );
        assert_eq!(ctx.get_current_buffer_name(), "two words");
    }

    #[test]
    fn a_line_naming_a_buffer_that_has_gone_is_refused() {
        // The listing is a drawing, and the world can move under it.
        let (ctx, env) = editor();
        run(
            r#"(buffer-create "fleeting" 'fundamental-mode) (buffer-list)"#,
            &env,
            &ctx,
        );
        let shown = listing(&env, &ctx);
        let line = shown
            .lines()
            .position(|l| l.contains("fleeting"))
            .expect("listed")
            + 1;
        run(r#"(close-buffer "fleeting")"#, &env, &ctx);
        run(
            &format!(
                r#"(switch-to-buffer "*Buffer List*") (goto-line {line})
                   (buffer-list-select)"#
            ),
            &env,
            &ctx,
        );
        // Still in the listing: nothing was switched to.
        assert_eq!(ctx.get_current_buffer_name(), "*Buffer List*");
    }

    // ----------------------------------------------------------------
    // Killing
    // ----------------------------------------------------------------

    #[test]
    fn d_kills_an_unmodified_buffer_without_asking() {
        let (ctx, env) = editor();
        run(
            r#"(buffer-create "spare" 'fundamental-mode) (buffer-list)"#,
            &env,
            &ctx,
        );
        let shown = listing(&env, &ctx);
        let line = shown
            .lines()
            .position(|l| l.contains("spare"))
            .expect("listed")
            + 1;
        run(
            &format!("(goto-line {line}) (buffer-list-kill)"),
            &env,
            &ctx,
        );
        assert!(!ctx.has_buffer("spare"));
        assert!(
            !listing(&env, &ctx).contains("spare"),
            "and the list redrew"
        );
    }

    #[test]
    fn d_on_a_modified_buffer_asks_first_and_kills_nothing_yet() {
        let (ctx, env) = editor();
        run(
            r#"(buffer-create "precious" 'fundamental-mode)
               (switch-to-buffer "precious")
               (insert "work")
               (buffer-list)"#,
            &env,
            &ctx,
        );
        let shown = listing(&env, &ctx);
        let line = shown
            .lines()
            .position(|l| l.contains("precious"))
            .expect("listed")
            + 1;
        run(
            &format!("(goto-line {line}) (buffer-list-kill)"),
            &env,
            &ctx,
        );
        assert!(
            ctx.has_buffer("precious"),
            "the question is still open, so nothing has been killed"
        );
    }

    #[test]
    fn the_listing_refuses_to_kill_itself() {
        // Killing it from inside would leave the cursor in a buffer that is no
        // longer there.
        let (ctx, env) = editor();
        run("(buffer-list)", &env, &ctx);
        let shown = listing(&env, &ctx);
        let line = shown
            .lines()
            .position(|l| l.contains("*Buffer List*"))
            .expect("it lists itself")
            + 1;
        run(
            &format!("(goto-line {line}) (buffer-list-kill)"),
            &env,
            &ctx,
        );
        assert!(ctx.has_buffer("*Buffer List*"));
    }

    // ----------------------------------------------------------------
    // C-x b
    // ----------------------------------------------------------------

    #[test]
    fn the_prompt_completes_over_buffer_names_fuzzily() {
        let (ctx, env) = editor();
        run(
            r#"(buffer-create "notes.txt" 'fundamental-mode)"#,
            &env,
            &ctx,
        );
        let found = run(r#"(switch-to-buffer-candidates "nts")"#, &env, &ctx);
        let names: Vec<String> = found
            .iter()
            .map(|item| match item {
                LispExp::String(s) => s.to_string(),
                other => panic!("expected a name, got {other:?}"),
            })
            .collect();
        assert!(names.contains(&"notes.txt".to_string()), "got {names:?}");
    }

    #[test]
    fn an_empty_pattern_offers_every_buffer() {
        let (ctx, env) = editor();
        let all = run("(all-buffer-names)", &env, &ctx).iter().count();
        let found = run(r#"(switch-to-buffer-candidates "")"#, &env, &ctx);
        assert_eq!(found.iter().count(), all);
    }

    // ----------------------------------------------------------------
    // Marks
    // ----------------------------------------------------------------

    fn press(c: char, env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        ctx.handle_key_event(
            KeyEvent {
                code: KeyCode::Char(c),
                modifiers: KeyModifiers::default(),
            },
            env,
        );
        crate::tests::file_io_tests::settle(ctx, env);
    }

    /// The listing's line for the buffer NAME, counting from 1.
    fn line_of(name: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> usize {
        run("(mapcar 'buffer-list--live (buffer-list--rows))", env, ctx)
            .iter()
            .position(|row| matches!(row, LispExp::String(s) if s.as_str() == name))
            .map(|n| n + 1)
            .unwrap_or_else(|| panic!("{name} is not listed:\n{}", listing(env, ctx)))
    }

    /// The first two columns of NAME's line: its mark and its save flag.
    fn marks_of(name: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> String {
        listing(env, ctx)
            .lines()
            .nth(line_of(name, env, ctx) - 1)
            .map(|line| line.chars().take(2).collect())
            .unwrap_or_default()
    }

    fn press_on(name: &str, key: char, env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        run(
            &format!("(goto-line {})", line_of(name, env, ctx)),
            env,
            ctx,
        );
        press(key, env, ctx);
    }

    fn answer(text: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        for c in text.chars() {
            run(&format!(r#"(self-insert "{c}")"#), env, ctx);
        }
        run("(minibuffer-confirm)", env, ctx);
    }

    /// Three spare buffers, and the listing open on them.
    fn spares(env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        run(
            r#"(buffer-create "one" 'fundamental-mode)
               (buffer-create "two" 'fundamental-mode)
               (buffer-create "three" 'fundamental-mode)
               (buffer-list)"#,
            env,
            ctx,
        );
    }

    /// A file of this test's own, open in a buffer with unsaved changes.
    fn dirty_file(name: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!(
            "rsedit-buffer-list-{name}-{}.txt",
            std::process::id()
        ));
        std::fs::write(&path, "before").expect("write");
        run(
            &format!(
                r#"(find-file "{}") (goto-char (point-max)) (insert " after")"#,
                path.to_string_lossy().replace('\\', "/")
            ),
            env,
            ctx,
        );
        path
    }

    #[test]
    fn ibuffer_uses_the_same_mode_and_stack_of_filters_as_the_buffer_list() {
        let (ctx, env) = editor();
        let eval = |s: &str| run(s, &env, &ctx);
        eval(
            r#"(make-mode 'toy-mode)
                (buffer-create "toy one" 'toy-mode)
                (buffer-create "toy two")
                (buffer-create "spare") (ibuffer)"#,
        );
        assert!(eval("(eq (major-mode) 'buffer-list-mode)").is_truthy());
        press('/', &env, &ctx);
        press('n', &env, &ctx);
        assert!(ctx.minibuffer_is_open());
        answer("^toy", &env, &ctx);
        assert!(!listing(&env, &ctx).contains("spare"));
        eval(r#"(buffer-list-filter-by-mode "^toy-mode$")"#);
        assert!(listing(&env, &ctx).contains("toy one"));
        assert!(!listing(&env, &ctx).contains("toy two"));
        let before = listing(&env, &ctx);
        eval(r#"(buffer-list-filter-by-name "[") (buffer-list-refresh)"#);
        assert_eq!(listing(&env, &ctx), before);
        press('/', &env, &ctx);
        press('p', &env, &ctx);
        assert!(listing(&env, &ctx).contains("toy two"));
        assert!(eval(r#"(member "spare" (switch-to-buffer-candidates ""))"#).is_truthy());
        eval("(buffer-list-filter-modified)");
        assert!(listing(&env, &ctx).contains("No matching buffers"));
        eval("(buffer-list-kill)");
        assert!(ctx.has_buffer("toy two"));
        press('/', &env, &ctx);
        press('/', &env, &ctx);
        assert!(listing(&env, &ctx).contains("spare"));
    }

    #[test]
    fn size_and_access_use_named_buffers_without_moving_point_or_widening() {
        let (ctx, env) = editor();
        let eval = |s: &str| run(s, &env, &ctx);
        eval(
            r#"(buffer-create "short") (switch-to-buffer "short")
                (insert "😀λ") (narrow-to-region 0 1) (set-buffer-read-only t)
                (buffer-create "long") (switch-to-buffer "long") (insert "abc")
                (buffer-list)"#,
        );
        assert_eq!(eval(r#"(buffer-size "short")"#), LispExp::number(2.0));
        assert!(eval(r#"(buffer-read-only-p "short")"#).is_truthy());
        assert!(eval(r#"(buffer-size "missing")"#).is_nil());
        assert!(
            eval(r#"(with-current-buffer "short" (lambda () (buffer-narrowed-p)))"#).is_truthy()
        );
        press_on("short", 'g', &env, &ctx);
        press(',', &env, &ctx);
        press(',', &env, &ctx);
        assert!(line_of("long", &env, &ctx) < line_of("short", &env, &ctx));
        assert_eq!(
            eval("(buffer-list--name-here)"),
            LispExp::string("short".into())
        );
        press('i', &env, &ctx);
        assert!(line_of("long", &env, &ctx) > line_of("short", &env, &ctx));
        eval("(buffer-list-filter-read-only) (buffer-list-filter-larger 1)");
        let listing = listing(&env, &ctx);
        assert!(
            listing
                .lines()
                .any(|l| l.contains("short") && l.contains("RO"))
        );
        assert!(!listing.contains("long"));
    }

    #[test]
    fn folded_groups_do_not_receive_bulk_or_flagged_actions() {
        let (ctx, env) = editor();
        run(
            r#"(make-mode 'toy-mode) (buffer-create "fold me" 'toy-mode)
               (buffer-create "other") (buffer-list)"#,
            &env,
            &ctx,
        );
        press_on("fold me", 'd', &env, &ctx);
        press_on("fold me", 'G', &env, &ctx);
        assert!(listing(&env, &ctx).contains("[-] toy-mode (1)"));
        ctx.handle_key_event(KeyEvent::new(KeyCode::Tab), &env);
        let text = listing(&env, &ctx);
        assert!(
            text.contains("[+] toy-mode (1)") && !text.contains("fold me"),
            "{text}"
        );
        press('x', &env, &ctx);
        assert!(ctx.has_buffer("fold me"));
        assert!(run("(buffer-list--name-here)", &env, &ctx).is_nil());
        ctx.handle_key_event(KeyEvent::new(KeyCode::Enter), &env);
        assert_eq!(marks_of("fold me", &env, &ctx), "D ");
        press('x', &env, &ctx);
        assert!(!ctx.has_buffer("fold me") && ctx.has_buffer("other"));
    }

    #[test]
    fn invert_and_regexp_marks_protect_hidden_selections_and_flags() {
        let (ctx, env) = editor();
        spares(&env, &ctx);
        press_on("one", 'm', &env, &ctx);
        press_on("two", 'd', &env, &ctx);
        run(r#"(buffer-list-filter-by-name "^t")"#, &env, &ctx);
        press_on("three", 'D', &env, &ctx);
        assert!(ctx.has_buffer("three") && ctx.has_buffer("one"));
        press('*', &env, &ctx);
        press('*', &env, &ctx);
        assert_eq!(marks_of("two", &env, &ctx), "D ");
        assert_eq!(marks_of("three", &env, &ctx), "> ");
        press('t', &env, &ctx);
        assert_eq!(marks_of("three", &env, &ctx), "  ");
        run(
            r#"(buffer-list-mark-by-name "three") (buffer-list-kill)"#,
            &env,
            &ctx,
        );
        assert!(!ctx.has_buffer("three") && ctx.has_buffer("one"));
        run("(buffer-list-clear-filters)", &env, &ctx);
        assert_eq!(marks_of("one", &env, &ctx), "> ");
        assert_eq!(marks_of("two", &env, &ctx), "D ");
    }

    #[test]
    fn pending_actions_never_follow_a_reused_name() {
        let (ctx, env) = editor();
        spares(&env, &ctx);
        press_on("one", 'd', &env, &ctx);
        run(
            r#"(close-buffer "one") (buffer-create "one")
               (switch-to-buffer "*Buffer List*") (buffer-list-execute)
               (buffer-list-refresh)"#,
            &env,
            &ctx,
        );
        assert!(ctx.has_buffer("one"));
        assert_eq!(marks_of("one", &env, &ctx), "  ");
        press_on("two", 'm', &env, &ctx);
        run(
            r#"(switch-to-buffer "two") (rename-buffer "renamed") (buffer-list)"#,
            &env,
            &ctx,
        );
        assert_eq!(marks_of("renamed", &env, &ctx), "> ");
    }

    #[test]
    fn file_filters_and_saving_only_affect_the_visible_selection() {
        let (ctx, env) = editor();
        let hidden = dirty_file("hidden", &env, &ctx);
        let shown = dirty_file("visible", &env, &ctx);
        let name = hidden.file_name().unwrap().to_string_lossy();
        run("(buffer-list)", &env, &ctx);
        press_on(&name, 's', &env, &ctx);
        run(
            r#"(buffer-list-filter-by-file "list-visible") (buffer-list-mark-unsaved)"#,
            &env,
            &ctx,
        );
        press('S', &env, &ctx);
        press('x', &env, &ctx);
        assert_eq!(std::fs::read_to_string(&shown).unwrap(), "before after");
        assert_eq!(std::fs::read_to_string(&hidden).unwrap(), "before");
        run("(buffer-list-clear-filters)", &env, &ctx);
        assert_eq!(marks_of(&name, &env, &ctx), " S");
        let _ = std::fs::remove_file(hidden);
        let _ = std::fs::remove_file(shown);
    }

    #[test]
    fn jump_and_other_window_keep_the_view_and_scope() {
        let (ctx, env) = editor();
        spares(&env, &ctx);
        run(r#"(buffer-list-filter-by-name "^t")"#, &env, &ctx);
        press('j', &env, &ctx);
        assert!(ctx.minibuffer_is_open());
        assert_eq!(
            strings(r#"(minibuffer-candidates "thr")"#, &env, &ctx),
            ["three"]
        );
        answer("three", &env, &ctx);
        assert_eq!(
            run("(buffer-list--name-here)", &env, &ctx),
            LispExp::string("three".into())
        );
        press('o', &env, &ctx);
        assert_eq!(ctx.get_current_buffer_name(), "three");
        assert_eq!(
            run("(length (window-list))", &env, &ctx),
            LispExp::number(2.0)
        );
        run("(other-window)", &env, &ctx);
        assert_eq!(ctx.get_current_buffer_name(), "*Buffer List*");
        assert!(!listing(&env, &ctx).contains("one"));
    }

    #[test]
    fn sorting_by_size_keeps_the_input_order_for_equal_buffers() {
        let (ctx, env) = editor();
        assert!(
            run(
                r#"(buffer-create "z") (buffer-create "a") (buffer-create "m")
               (setq buffer-list-sort-key 'size)
               (equal (mapcar (lambda (item) (nth 2 item))
                              (buffer-list--entries '("z" "a" "m") nil))
                      '("z" "a" "m"))"#,
                &env,
                &ctx,
            )
            .is_truthy()
        );
    }

    #[test]
    fn recent_order_and_project_groups_stay_within_the_listed_names() {
        let (ctx, env) = editor();
        run(
            r#"(buffer-create "a") (buffer-create "b") (buffer-create "hidden")
               (switch-to-buffer "a") (switch-to-buffer "b")
               (defun visible-names () '("a" "b"))
               (add-hook nil "listed-buffers-functions" 'visible-names)
               (defun project-of-buffer (name) (if (equal name "a") "/src/" nil))
               (defun project-name (root) (if (equal root "/src/") "source" root))
               (setq buffer-list-sort-key 'recent) (buffer-list)"#,
            &env,
            &ctx,
        );
        assert!(line_of("b", &env, &ctx) < line_of("a", &env, &ctx));
        assert!(!listing(&env, &ctx).contains("hidden"));
        for group in ["mode", "directory", "project"] {
            press('G', &env, &ctx);
            assert!(listing(&env, &ctx).contains(&format!("Group: {group}")));
        }
        let groups = listing(&env, &ctx);
        assert!(
            groups.contains("[-] source (1)") && groups.contains("[-] No project (1)"),
            "{groups}"
        );
        press('G', &env, &ctx);
        assert!(!listing(&env, &ctx).contains("Group:"));
    }

    #[test]
    fn large_nonfile_selection_can_be_sorted_and_skipped_in_one_save() {
        let (ctx, env) = editor();
        run(
            r#"(dotimes (i 200) (buffer-create (format "item-%d" i)))
               (setq buffer-list-sort-key 'name)
               (buffer-list) (buffer-list-filter-by-name "^item-")
               (buffer-list-mark-all) (buffer-list-save)"#,
            &env,
            &ctx,
        );
        assert_eq!(
            listing(&env, &ctx)
                .lines()
                .filter(|line| line.starts_with('>'))
                .count(),
            200
        );
        assert!(ctx.get_echo_message().contains("Skipped 200"));
        assert_eq!(ctx.get_current_buffer_name(), "*Buffer List*");
    }

    #[test]
    fn m_d_and_s_mark_the_columns_and_u_clears_both() {
        let (ctx, env) = editor();
        let path = dirty_file("columns", &env, &ctx);
        let file_buffer = path.file_name().unwrap().to_string_lossy().to_string();
        spares(&env, &ctx);
        press_on("one", 'm', &env, &ctx);
        press_on("two", 'd', &env, &ctx);
        press_on(&file_buffer, 's', &env, &ctx);
        assert_eq!(marks_of("one", &env, &ctx), "> ");
        assert_eq!(marks_of("two", &env, &ctx), "D ");
        assert_eq!(marks_of(&file_buffer, &env, &ctx), " S");
        press_on("two", 'u', &env, &ctx);
        assert_eq!(marks_of("two", &env, &ctx), "  ");
        run("(buffer-list-refresh)", &env, &ctx);
        assert_eq!(marks_of("one", &env, &ctx), "> ", "kept when drawn again");
        press('U', &env, &ctx);
        assert_eq!(marks_of("one", &env, &ctx), "  ");
        assert_eq!(marks_of(&file_buffer, &env, &ctx), "  ");
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn s_refuses_a_buffer_that_visits_no_file() {
        let (ctx, env) = editor();
        spares(&env, &ctx);
        press_on("one", 's', &env, &ctx);
        assert_eq!(marks_of("one", &env, &ctx), "  ");
        assert!(ctx.get_echo_message().contains("visits no file"));
    }

    #[test]
    fn x_kills_the_flagged_buffers_and_saves_the_flagged_ones() {
        let (ctx, env) = editor();
        let path = dirty_file("execute", &env, &ctx);
        let file_buffer = path.file_name().unwrap().to_string_lossy().to_string();
        spares(&env, &ctx);
        press_on("one", 'd', &env, &ctx);
        press_on("three", 'k', &env, &ctx);
        press_on(&file_buffer, 's', &env, &ctx);
        press('x', &env, &ctx);
        assert!(!ctx.has_buffer("one"));
        assert!(ctx.has_buffer("two"));
        assert!(!ctx.has_buffer("three"));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "before after");
        assert_eq!(
            marks_of(&file_buffer, &env, &ctx),
            "  ",
            "the flag goes once saved"
        );
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn x_asks_once_for_the_modified_ones_and_no_keeps_only_those() {
        let (ctx, env) = editor();
        run(
            r#"(buffer-create "a" 'fundamental-mode)
               (buffer-create "b" 'fundamental-mode)
               (with-current-buffer "a" (lambda () (insert "x")))
               (with-current-buffer "b" (lambda () (insert "y")))"#,
            &env,
            &ctx,
        );
        spares(&env, &ctx);
        for name in ["a", "b", "one"] {
            press_on(name, 'd', &env, &ctx);
        }
        press('x', &env, &ctx);
        assert!(
            ctx.has_buffer("a") && ctx.has_buffer("one"),
            "nothing before the answer"
        );
        answer("no", &env, &ctx);
        assert!(
            ctx.has_buffer("a") && ctx.has_buffer("b"),
            "no keeps the modified ones"
        );
        assert!(!ctx.has_buffer("one"), "and kills the others");
        assert!(
            ctx.get_echo_message().contains("kept 2"),
            "{}",
            ctx.get_echo_message()
        );
    }

    #[test]
    fn shift_d_kills_the_marked_buffers_and_yes_takes_the_modified_too() {
        let (ctx, env) = editor();
        run(
            r#"(buffer-create "a" 'fundamental-mode)
               (with-current-buffer "a" (lambda () (insert "x")))"#,
            &env,
            &ctx,
        );
        spares(&env, &ctx);
        press_on("a", 'm', &env, &ctx);
        press_on("two", 'm', &env, &ctx);
        run(
            &format!("(goto-line {})", line_of("one", &env, &ctx)),
            &env,
            &ctx,
        );
        press('D', &env, &ctx);
        answer("yes", &env, &ctx);
        assert!(!ctx.has_buffer("a"));
        assert!(!ctx.has_buffer("two"));
        assert!(
            ctx.has_buffer("one"),
            "the marked ones, not the one under the cursor"
        );
    }

    /// Types TEXT and Return, key by key, as the person answering a prompt
    /// does: into whatever buffer the keys reach, not straight into the
    /// prompt's.
    fn type_answer(text: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        for c in text.chars() {
            press(c, env, ctx);
        }
        ctx.handle_key_event(
            KeyEvent {
                code: KeyCode::Enter,
                modifiers: KeyModifiers::default(),
            },
            env,
        );
        crate::tests::file_io_tests::settle(ctx, env);
    }

    /// Whether a prompt is open in the minibuffer.
    fn prompt_open(ctx: &Ctx) -> bool {
        ctx.has_buffer(crate::feature::minibuffer::PROMPT_BUFFER)
    }

    #[test]
    fn yes_kills_a_modified_file_without_asking_about_it_again() {
        // A buffer visiting a file is one `close-buffer' asks about itself:
        // asked once by the listing, it must not be asked a second time, in
        // a prompt the listing would then write itself into.
        let (ctx, env) = editor();
        let path = dirty_file("yes-one", &env, &ctx);
        let file_buffer = path.file_name().unwrap().to_string_lossy().to_string();
        spares(&env, &ctx);
        press_on(&file_buffer, 'd', &env, &ctx);
        press_on("one", 'd', &env, &ctx);
        press('x', &env, &ctx);
        assert!(prompt_open(&ctx), "the listing asks");
        type_answer("yes", &env, &ctx);
        assert!(!ctx.has_buffer(&file_buffer), "{}", listing(&env, &ctx));
        assert!(!ctx.has_buffer("one"));
        assert!(!prompt_open(&ctx), "and nothing more is asked");
        assert_eq!(ctx.get_current_buffer_name(), "*Buffer List*");
        assert_eq!(
            ctx.focused_window_buffer().as_deref(),
            Some("*Buffer List*")
        );
        assert!(!listing(&env, &ctx).contains(&file_buffer));
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "before",
            "the changes given up"
        );
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn yes_kills_every_modified_file_flagged() {
        let (ctx, env) = editor();
        let first = dirty_file("yes-first", &env, &ctx);
        let second = dirty_file("yes-second", &env, &ctx);
        let names: Vec<String> = [&first, &second]
            .iter()
            .map(|path| path.file_name().unwrap().to_string_lossy().to_string())
            .collect();
        run("(buffer-list)", &env, &ctx);
        for name in &names {
            press_on(name, 'd', &env, &ctx);
        }
        press('x', &env, &ctx);
        type_answer("yes", &env, &ctx);
        for name in &names {
            assert!(!ctx.has_buffer(name), "{name} is still there");
        }
        assert!(!prompt_open(&ctx));
        assert!(
            ctx.get_echo_message().contains("Killed 2"),
            "{}",
            ctx.get_echo_message()
        );
        let _ = std::fs::remove_file(first);
        let _ = std::fs::remove_file(second);
    }

    #[test]
    fn a_question_a_module_asks_on_closing_is_left_to_be_answered() {
        // A buffer a function on close-buffer-query-functions keeps open,
        // asking its own question: the listing is redrawn in its own buffer,
        // not in the prompt, which is left to be answered.
        let (ctx, env) = editor();
        run(
            r#"(make-mode 'guarded-mode)
               (buffer-create "guarded" 'guarded-mode)
               (defun guarded--query ()
                 (yes-or-no "Really close guarded?"
                            (lambda () (kill-buffer-without-saving "guarded")))
                 nil)
               (add-hook 'guarded-mode "close-buffer-query-functions" 'guarded--query)"#,
            &env,
            &ctx,
        );
        spares(&env, &ctx);
        press_on("guarded", 'd', &env, &ctx);
        press_on("one", 'd', &env, &ctx);
        press('x', &env, &ctx);
        assert!(!ctx.has_buffer("one"));
        assert!(ctx.has_buffer("guarded"), "kept open until its answer");
        assert!(prompt_open(&ctx), "its question is up");
        let prompt = ctx
            .with_buffer(crate::feature::minibuffer::PROMPT_BUFFER, |buf| {
                buf.text.to_string()
            })
            .unwrap_or_default();
        assert_eq!(prompt, "", "and the listing is not drawn in it");
        assert!(listing(&env, &ctx).contains("guarded"));
        type_answer("yes", &env, &ctx);
        assert!(!ctx.has_buffer("guarded"));
        assert!(!prompt_open(&ctx));
        assert_eq!(
            ctx.focused_window_buffer().as_deref(),
            Some("*Buffer List*"),
            "back to the listing"
        );
    }

    #[test]
    fn shift_s_saves_the_buffer_under_the_cursor_when_none_is_marked() {
        let (ctx, env) = editor();
        let path = dirty_file("save", &env, &ctx);
        let file_buffer = path.file_name().unwrap().to_string_lossy().to_string();
        run("(buffer-list)", &env, &ctx);
        press_on(&file_buffer, 'S', &env, &ctx);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "before after");
        assert!(
            listing(&env, &ctx)
                .lines()
                .nth(line_of(&file_buffer, &env, &ctx) - 1)
                .is_some_and(|line| !line.starts_with("  *")),
            "no longer modified"
        );
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn with_short_answers_the_question_is_one_key() {
        let (ctx, env) = editor();
        run(
            r#"(setq use-short-answers t)
               (buffer-create "a" 'fundamental-mode)
               (with-current-buffer "a" (lambda () (insert "x")))"#,
            &env,
            &ctx,
        );
        run("(buffer-list)", &env, &ctx);
        press_on("a", 'D', &env, &ctx);
        assert!(ctx.has_buffer("a"));
        press('y', &env, &ctx);
        assert!(!ctx.has_buffer("a"));
    }

    #[test]
    fn a_name_longer_than_its_column_is_still_read_whole() {
        let (ctx, env) = editor();
        let long = "a-buffer-name-much-longer-than-the-column";
        run(
            &format!(r#"(buffer-create "{long}" 'fundamental-mode) (buffer-list)"#),
            &env,
            &ctx,
        );
        run(
            &format!("(goto-line {})", line_of(long, &env, &ctx)),
            &env,
            &ctx,
        );
        assert_eq!(
            run("(buffer-list--name-here)", &env, &ctx),
            LispExp::string(long.into())
        );
    }

    #[test]
    fn the_listing_is_not_modified_by_drawing_or_marking_itself() {
        let (ctx, env) = editor();
        spares(&env, &ctx);
        let modified = || run(r#"(buffer-modified-p "*Buffer List*")"#, &env, &ctx).is_truthy();
        assert!(!modified(), "drawn");
        press_on("one", 'm', &env, &ctx);
        press_on("two", 'd', &env, &ctx);
        assert!(!modified(), "marked");
        run("(buffer-list-refresh)", &env, &ctx);
        assert!(!modified(), "drawn again");
        assert!(
            listing(&env, &ctx)
                .lines()
                .any(|line| line.starts_with("    *Buffer List*")),
            "and its own line has no *:\n{}",
            listing(&env, &ctx)
        );
    }

    #[test]
    fn set_buffer_modified_p_says_and_changes_nothing_else() {
        let (ctx, env) = editor();
        run(r#"(insert "text")"#, &env, &ctx);
        assert!(run("(buffer-modified-p)", &env, &ctx).is_truthy());
        assert!(run("(set-buffer-modified-p nil)", &env, &ctx).is_nil());
        assert!(run("(buffer-modified-p)", &env, &ctx).is_nil());
        assert_eq!(
            run("(buffer-string)", &env, &ctx),
            LispExp::string("text".into())
        );
        run("(set-buffer-modified-p t)", &env, &ctx);
        assert!(run("(buffer-modified-p)", &env, &ctx).is_truthy());
    }
    // ----------------------------------------------------------------
    // C-x <left> and C-x <right>
    // ----------------------------------------------------------------

    fn shown(env: &Arc<Env<Ctx>>, ctx: &Ctx) -> String {
        match run("(window-buffer)", env, ctx) {
            LispExp::String(s) => s.to_string(),
            other => panic!("expected a name, got {other:?}"),
        }
    }

    /// Presses C-x and then KEY, with Control on it when CTRL.
    fn c_x_then(key: KeyCode, ctrl: bool, env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        for (code, ctrl) in [(KeyCode::Char('x'), true), (key, ctrl)] {
            ctx.handle_key_event(
                KeyEvent {
                    code,
                    modifiers: KeyModifiers {
                        ctrl,
                        ..KeyModifiers::default()
                    },
                },
                env,
            );
        }
        crate::tests::file_io_tests::settle(ctx, env);
    }

    /// An editor whose window showed *scratch*, a, b and c, in this order.
    fn walked_editor() -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = editor();
        run(
            r#"(dolist (name '("a" "b" "c"))
                 (buffer-create name) (switch-to-buffer name))"#,
            &env,
            &ctx,
        );
        (ctx, env)
    }

    fn strings(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> Vec<String> {
        run(src, env, ctx)
            .iter()
            .map(|item| match item {
                LispExp::String(s) => s.to_string(),
                other => panic!("expected a name, got {other:?}"),
            })
            .collect()
    }

    #[test]
    fn a_window_s_history_is_what_it_showed_before_the_most_recent_first() {
        let (ctx, env) = walked_editor();
        assert_eq!(
            strings("(window-history)", &env, &ctx),
            ["b", "a", "*scratch*"]
        );
        assert_eq!(
            strings("(window-history (selected-window))", &env, &ctx),
            ["b", "a", "*scratch*"]
        );
        run(r#"(kill-buffer-without-saving "a")"#, &env, &ctx);
        assert_eq!(strings("(window-history)", &env, &ctx), ["b", "*scratch*"]);
        assert!(run("(window-history 999)", &env, &ctx).is_nil());
    }

    #[test]
    fn the_windows_of_the_frame_and_what_each_shows() {
        let (ctx, env) = walked_editor();
        run(
            "(split-window-right) (other-window 1) (switch-to-buffer \"a\")",
            &env,
            &ctx,
        );
        let windows = run("(window-list)", &env, &ctx);
        assert_eq!(windows.iter().count(), 2);
        assert_eq!(
            strings("(mapcar 'window-buffer (window-list))", &env, &ctx),
            ["c", "a"]
        );
        // The new window remembers what the one it was split from had shown,
        // and what it showed itself before a.
        assert_eq!(
            strings("(window-history)", &env, &ctx),
            ["c", "b", "*scratch*"]
        );
        assert!(run("(window-buffer 999)", &env, &ctx).is_nil());
    }

    #[test]
    fn c_x_left_goes_back_through_the_window_s_buffers_and_round() {
        let (ctx, env) = walked_editor();
        c_x_then(KeyCode::Left, false, &env, &ctx);
        assert_eq!(shown(&env, &ctx), "b");
        // Again goes further back, not to c, the one just left.
        c_x_then(KeyCode::Left, false, &env, &ctx);
        assert_eq!(shown(&env, &ctx), "a");
        c_x_then(KeyCode::Left, true, &env, &ctx);
        assert_eq!(shown(&env, &ctx), "*scratch*");
        // Round to where the walk began.
        c_x_then(KeyCode::Left, false, &env, &ctx);
        assert_eq!(shown(&env, &ctx), "c");
    }

    #[test]
    fn c_x_right_comes_back_the_way_c_x_left_went() {
        let (ctx, env) = walked_editor();
        run("(previous-buffer 2)", &env, &ctx);
        assert_eq!(shown(&env, &ctx), "a");
        c_x_then(KeyCode::Right, false, &env, &ctx);
        assert_eq!(shown(&env, &ctx), "b");
        c_x_then(KeyCode::Right, true, &env, &ctx);
        assert_eq!(shown(&env, &ctx), "c");
        // With no walk going on, the oldest of the history.
        run(
            r#"(switch-to-buffer "*scratch*") (switch-to-buffer "c")"#,
            &env,
            &ctx,
        );
        run("(next-buffer)", &env, &ctx);
        assert_eq!(shown(&env, &ctx), "a");
    }

    #[test]
    fn showing_another_buffer_or_closing_one_starts_the_walk_anew() {
        let (ctx, env) = walked_editor();
        run("(previous-buffer)", &env, &ctx);
        assert_eq!(shown(&env, &ctx), "b");
        run(r#"(switch-to-buffer "a")"#, &env, &ctx);
        // From a, the window showed b just before.
        run("(previous-buffer)", &env, &ctx);
        assert_eq!(shown(&env, &ctx), "b");
        // So does closing a buffer the window showed: from b, the window
        // showed a just before, and c is gone.
        run(r#"(kill-buffer-without-saving "c")"#, &env, &ctx);
        run("(previous-buffer)", &env, &ctx);
        assert_eq!(shown(&env, &ctx), "a");
        run("(previous-buffer)", &env, &ctx);
        assert_eq!(shown(&env, &ctx), "*scratch*");
        // Going away and back to the same buffer starts it anew too.
        run(
            r#"(switch-to-buffer "b") (switch-to-buffer "*scratch*")"#,
            &env,
            &ctx,
        );
        run("(previous-buffer)", &env, &ctx);
        assert_eq!(shown(&env, &ctx), "b");
    }

    #[test]
    fn a_window_with_no_history_says_so_and_stays() {
        let (ctx, env) = editor();
        assert!(run("(previous-buffer)", &env, &ctx).is_nil());
        assert_eq!(shown(&env, &ctx), "*scratch*");
        assert_eq!(
            ctx.get_echo_message(),
            "No other buffer in this window's history"
        );
    }
}
