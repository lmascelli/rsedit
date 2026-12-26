//! The pickers of `spyglass`: declared by the default init.lisp and loaded at
//! their first use, what they draw, what they open, and the keys
//! `spyglass-mode` takes and gives back.
//!
//! Design: `doc/architettura-editor.typ, <mod-spyglass>`.
#[cfg(test)]
mod tests {
    use crate::buffer::gap_buffer::GapBuffer;
    use crate::editor::boot::DEFAULT_INIT_LISP;
    use crate::editor::{EditorState, MODULE_KINDS, create_global_env};
    use crate::input::{KeyModifiers, MouseEvent, MouseKind};
    use crate::ui::RenderableWindowView;
    use risp::{Env, LispExp, Parser, eval};
    use std::sync::Arc;
    use std::time::Duration;

    type Ctx = EditorState<GapBuffer>;

    const W: usize = 120;
    const H: usize = 36;

    fn run(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> LispExp<Ctx> {
        let ast = Parser::new(&format!("(progn {src})"))
            .next()
            .expect("the test must parse");
        eval(&ast, env.clone(), ctx).unwrap_or_else(|why| panic!("evaluating {src}: {why:?}"))
    }

    /// An editor started with the default init.lisp, its modules read from
    /// the data directory: spyglass declared, and not loaded.
    fn started() -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        env.set_variable("frame-width".into(), LispExp::number(W as f64));
        env.set_variable("frame-height".into(), LispExp::number(H as f64));
        let data = crate::paths::shipped_data_dir().expect("the suite's data directory");
        let dirs = MODULE_KINDS
            .iter()
            .map(|kind| LispExp::string(data.join("lisp").join(kind).display().to_string()))
            .collect();
        env.set_variable("lisp-path".into(), LispExp::proper_list(dirs));
        run(DEFAULT_INIT_LISP, &env, &ctx);
        (ctx, env)
    }

    /// An editor with spyglass loaded.
    fn spyglass() -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = started();
        run("(require 'spyglass)", &env, &ctx);
        (ctx, env)
    }

    /// The panes of a picker on screen, from the bottom one to the top one.
    fn panes(ctx: &Ctx, env: &Arc<Env<Ctx>>) -> Vec<RenderableWindowView> {
        ctx.snapshot(env, W, H)
            .views
            .into_iter()
            .filter(|view| {
                view.buffer_name.starts_with(" *spyglass") || view.buffer_name == "*Minibuffer*"
            })
            .collect()
    }

    const COLOURS: &str = r#"
        (setq chosen nil)
        (spyglass-define-source 'colours
          :title "Colours"
          :items (lambda () '("crimson" "cyan" "cornflower"))
          :preview (lambda (name) (list 'text (concat "A shade of " name)))
          :action (lambda (name how) (setq chosen (list name how))))"#;

    #[test]
    fn a_picker_opens_borderless_panes_over_a_frame_of_its_own() {
        let (ctx, env) = spyglass();
        let origin = run("(current-buffer)", &env, &ctx);
        run(COLOURS, &env, &ctx);
        run("(spyglass-pick 'colours)", &env, &ctx);

        let views = panes(&ctx, &env);
        let names: Vec<_> = views.iter().map(|view| view.buffer_name.as_str()).collect();
        assert_eq!(
            names,
            [
                " *spyglass-frame*",
                " *spyglass-results*",
                " *spyglass-preview*",
                "*Minibuffer*"
            ],
            "the frames below, the prompt on top"
        );
        assert!(
            views.iter().all(|view| !view.has_border),
            "spyglass draws the frames"
        );
        assert_eq!(
            run("(current-buffer)", &env, &ctx),
            LispExp::string("*Minibuffer*".to_string()),
            "typing goes to the prompt"
        );

        let frame = &views[0].lines;
        assert!(
            frame
                .iter()
                .any(|row| row.contains("╭") && row.contains("Colours"))
        );
        assert!(
            frame.iter().any(|row| row.contains("3/3")),
            "the prompt counts the matches"
        );
        assert!(
            views[1].lines[0].contains("crimson"),
            "the best candidate first"
        );
        assert!(
            views[2]
                .lines
                .iter()
                .any(|row| row.contains("A shade of crimson"))
        );

        run("(spyglass-quit)", &env, &ctx);
        assert!(
            panes(&ctx, &env).is_empty(),
            "closing takes every pane away"
        );
        assert_eq!(
            run("(current-buffer)", &env, &ctx),
            origin,
            "and goes back where it was"
        );
        assert_eq!(run("chosen", &env, &ctx), LispExp::nil());
    }

    #[test]
    fn what_is_typed_narrows_the_list_and_return_acts_on_the_selection() {
        let (ctx, env) = spyglass();
        run(COLOURS, &env, &ctx);
        run("(spyglass-pick 'colours \"cy\")", &env, &ctx);
        assert_eq!(run("spyglass--count", &env, &ctx), LispExp::number(1.0));
        assert_eq!(
            run("(spyglass-selected)", &env, &ctx),
            LispExp::string("cyan".to_string())
        );
        run("(spyglass-select-right)", &env, &ctx);
        assert!(panes(&ctx, &env).is_empty());
        assert_eq!(
            run("chosen", &env, &ctx),
            LispExp::proper_list(vec![
                LispExp::string("cyan".to_string()),
                LispExp::symbol("right".to_string())
            ])
        );
    }

    #[test]
    fn words_typed_apart_must_all_match() {
        let (ctx, env) = spyglass();
        assert_eq!(
            run(
                r#"(spyglass--filter "core lisp" '("a/core.rs" "b/core.lisp" "c/main.lisp"))"#,
                &env,
                &ctx
            ),
            LispExp::proper_list(vec![LispExp::string("b/core.lisp".to_string())])
        );
    }

    #[test]
    fn a_move_redraws_the_list_at_once_and_the_preview_once_the_keys_stop() {
        let (ctx, env) = spyglass();
        run(COLOURS, &env, &ctx);
        run("(spyglass-pick 'colours)", &env, &ctx);
        run(
            "(spyglass-next) (spyglass-next) (spyglass-previous)",
            &env,
            &ctx,
        );

        let views = panes(&ctx, &env);
        let caret = |lines: &[String]| {
            lines
                .iter()
                .position(|row| row.contains("▌"))
                .expect("a row is selected")
        };
        assert_eq!(caret(&views[1].lines), 1, "the list follows every move");
        assert!(
            views[2]
                .lines
                .iter()
                .any(|row| row.contains("A shade of crimson")),
            "the preview waits for the keys to stop"
        );

        let moved = views[1].lines.clone();
        run("(spyglass--draw-results)", &env, &ctx);
        assert_eq!(
            panes(&ctx, &env)[1].lines,
            moved,
            "the rows drawn again on their own are those of the whole list"
        );

        run("(spyglass--settle-if spyglass--generation)", &env, &ctx);
        let selected = run("(spyglass-selected)", &env, &ctx);
        let LispExp::String(name) = selected else {
            panic!("a candidate is selected: {selected:?}")
        };
        assert!(
            panes(&ctx, &env)[2]
                .lines
                .iter()
                .any(|row| row.contains(&format!("A shade of {name}"))),
            "and then shows the selection"
        );
        run("(spyglass-quit)", &env, &ctx);
    }

    #[test]
    fn a_mark_put_on_the_last_candidate_is_drawn() {
        let (ctx, env) = spyglass();
        run(COLOURS, &env, &ctx);
        run("(spyglass-pick 'colours)", &env, &ctx);
        run("(spyglass-last) (spyglass-toggle-mark)", &env, &ctx);
        let rows = &panes(&ctx, &env)[1].lines;
        assert!(rows[2].contains("●"), "the mark shows: {rows:?}");
        run("(spyglass-quit)", &env, &ctx);
    }

    /// Opens a picker on a hundred candidates, the mouse on, and composes the
    /// frame that says where its panes are.
    fn a_long_list(env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        run(
            r#"(setq mouse-mode t)
               (spyglass-define-source 'numbers
                 :title "Numbers"
                 :items (lambda ()
                          (let ((names nil))
                            (dotimes (n 100) (setq names (cons (format "item-%d." n) names)))
                            (reverse names)))
                 :preview (lambda (name) (list 'text (concat "About " name))))
               (spyglass-pick 'numbers)"#,
            env,
            ctx,
        );
        let _ = ctx.snapshot(env, W, H);
    }

    /// Turns the wheel a notch of KIND over the middle of the pane PANE of
    /// the layout, and returns whether it did anything.
    fn wheel_over(pane: &str, kind: MouseKind, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> bool {
        let cell = |origin: usize, size: usize| {
            let at = format!(
                "(let ((rect (spyglass--geo '{pane})))
                   (+ (nth {origin} rect) (floor (/ (nth {size} rect) 2))))"
            );
            match run(&at, env, ctx) {
                LispExp::Number(at) => at as u16,
                other => panic!("a cell: {other:?}"),
            }
        };
        let event = MouseEvent {
            kind,
            column: cell(0, 2),
            row: cell(1, 3),
            modifiers: KeyModifiers::default(),
        };
        ctx.handle_mouse_event(event, env)
    }

    #[test]
    fn the_wheel_scrolls_the_list_and_takes_the_selection_only_at_the_edge() {
        let (ctx, env) = spyglass();
        a_long_list(&env, &ctx);
        run("(spyglass--move 5)", &env, &ctx);
        let first = |ctx: &Ctx| panes(ctx, &env)[1].lines[0].clone();

        assert!(wheel_over("results", MouseKind::ScrollDown, &env, &ctx));
        assert!(first(&ctx).contains("item-3."), "three rows a notch");
        assert_eq!(
            run("spyglass--selected", &env, &ctx),
            LispExp::number(5.0),
            "a candidate in view stays selected"
        );
        assert_eq!(
            run("(current-buffer)", &env, &ctx),
            LispExp::string("*Minibuffer*".to_string()),
            "typing still goes to the prompt"
        );

        assert!(wheel_over("results", MouseKind::ScrollDown, &env, &ctx));
        assert!(first(&ctx).contains("item-6."));
        assert!(first(&ctx).contains("▌"), "the selection is at the edge");
        assert_eq!(run("spyglass--selected", &env, &ctx), LispExp::number(6.0));
        run("(spyglass--settle-if spyglass--generation)", &env, &ctx);
        assert!(
            panes(&ctx, &env)[2]
                .lines
                .iter()
                .any(|row| row.contains("About item-6.")),
            "and the preview follows it"
        );

        run("(spyglass-refresh)", &env, &ctx);
        assert!(
            first(&ctx).contains("item-6."),
            "candidates that come in the background leave the rows in view"
        );

        for _ in 0..50 {
            wheel_over("results", MouseKind::ScrollDown, &env, &ctx);
        }
        let rows = &panes(&ctx, &env)[1].lines;
        assert!(
            rows.last().expect("a row").contains("item-99."),
            "the last candidate on the last row, and no further: {rows:?}"
        );
        for _ in 0..50 {
            wheel_over("results", MouseKind::ScrollUp, &env, &ctx);
        }
        assert!(first(&ctx).contains("item-0."));
        run("(spyglass-quit)", &env, &ctx);
    }

    #[test]
    fn the_wheel_goes_as_the_rows_do_in_a_list_upside_down() {
        let (ctx, env) = spyglass();
        run("(setq spyglass-prompt-position 'bottom)", &env, &ctx);
        a_long_list(&env, &ctx);
        let last = |ctx: &Ctx| panes(ctx, &env)[1].lines.last().expect("a row").clone();
        assert!(last(&ctx).contains("item-0."));
        wheel_over("results", MouseKind::ScrollDown, &env, &ctx);
        assert!(last(&ctx).contains("item-0."), "the best is the last row");
        wheel_over("results", MouseKind::ScrollUp, &env, &ctx);
        assert!(last(&ctx).contains("item-3."));
        run("(spyglass-quit)", &env, &ctx);
    }

    #[test]
    fn the_wheel_leaves_alone_a_list_that_fits_and_the_other_panes() {
        let (ctx, env) = spyglass();
        a_long_list(&env, &ctx);
        assert!(!wheel_over("preview", MouseKind::ScrollDown, &env, &ctx));
        assert!(!wheel_over("prompt", MouseKind::ScrollDown, &env, &ctx));
        assert_eq!(run("spyglass--offset", &env, &ctx), LispExp::number(0.0));
        run("(spyglass-quit)", &env, &ctx);

        run(COLOURS, &env, &ctx);
        run("(spyglass-pick 'colours)", &env, &ctx);
        let before = panes(&ctx, &env)[1].lines.clone();
        wheel_over("results", MouseKind::ScrollDown, &env, &ctx);
        assert_eq!(panes(&ctx, &env)[1].lines, before);
        run("(spyglass-quit)", &env, &ctx);
    }

    /// What KEY runs in the global keymap, as spyglass reads it: a command's
    /// name, or the form it is bound to.
    fn bound(key: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> LispExp<Ctx> {
        run(&format!("(spyglass--global-binding \"{key}\")"), env, ctx)
    }

    #[test]
    fn the_mode_gives_the_keys_of_the_editors_commands_to_the_pickers_and_back() {
        let (ctx, env) = spyglass();
        run(
            "(define-key nil \"C-c z\" 'switch-to-buffer-prompt)",
            &env,
            &ctx,
        );
        let keys = [
            "C-x b", "C-c z", "M-x", "C-h f", "C-h v", "C-x p f", "C-x C-f",
        ];
        let before: Vec<_> = keys.iter().map(|key| bound(key, &env, &ctx)).collect();
        assert_eq!(
            before[0],
            LispExp::symbol("switch-to-buffer-prompt".to_string())
        );
        assert_eq!(
            before[2],
            LispExp::symbol("command-execute-prompt".to_string())
        );

        run("(spyglass-mode 1)", &env, &ctx);
        let pickers = [
            "spyglass-buffers",
            "spyglass-buffers",
            "spyglass-commands",
            "spyglass-describe-function",
            "spyglass-describe-variable",
            "spyglass-find-files",
        ];
        for (key, picker) in keys.iter().zip(pickers) {
            assert_eq!(
                bound(key, &env, &ctx),
                LispExp::symbol(picker.to_string()),
                "{key} runs the picker"
            );
        }
        assert_eq!(
            bound("C-x C-f", &env, &ctx),
            before[6],
            "a command no picker stands for keeps its key"
        );

        run("(spyglass-mode -1)", &env, &ctx);
        let after: Vec<_> = keys.iter().map(|key| bound(key, &env, &ctx)).collect();
        assert_eq!(after, before, "every key runs again what it ran");
    }

    #[test]
    fn a_key_bound_while_the_mode_is_on_stays_bound() {
        let (ctx, env) = spyglass();
        run("(spyglass-mode 1)", &env, &ctx);
        run("(define-key nil \"C-x b\" 'buffer-list)", &env, &ctx);
        run("(spyglass-mode -1)", &env, &ctx);
        assert_eq!(
            bound("C-x b", &env, &ctx),
            LispExp::symbol("buffer-list".to_string())
        );
    }

    /// A folder of its own for a test, NAME in it, with FILES, (name, text), and
    /// the editor visiting the first of them.
    fn a_folder_of(
        name: &str,
        files: &[(&str, &str)],
        env: &Arc<Env<Ctx>>,
        ctx: &Ctx,
    ) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("rsedit-spyglass-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for (file, text) in files {
            std::fs::write(dir.join(file), text).unwrap();
        }
        let first = dir.join(files[0].0);
        run(
            &format!("(find-file {:?})", first.display().to_string()),
            env,
            ctx,
        );
        dir
    }

    /// Type TEXT at the open picker's prompt, as keys would.
    fn type_in(text: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        run(&format!("(insert {text:?}) (spyglass--watch)"), env, ctx);
    }

    /// Let the editor wait for input, as its host does, until WHAT is true:
    /// its clock moves only here, and its jobs run here.
    fn wait_until(what: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        for _ in 0..200 {
            if run(what, env, ctx).is_truthy() {
                return;
            }
            let frame = ctx.snapshot(env, W, H);
            ctx.next_redraw_in(env, &frame);
            ctx.work().advance(Duration::from_millis(20));
            ctx.work().run_until_idle(ctx);
            ctx.tick(env);
        }
        panic!("never {what}: {:?}", ctx.get_logs());
    }

    #[test]
    fn the_files_are_searched_as_you_type_and_the_list_is_left_to_walk() {
        let (ctx, env) = spyglass();
        let dir = a_folder_of(
            "grep",
            &[
                ("a.rs", "fn alpha() {}\nlet x = alpha;\n"),
                ("b.txt", "nothing here\n"),
            ],
            &env,
            &ctx,
        );
        run("(spyglass-grep)", &env, &ctx);
        type_in("alpha", &env, &ctx);
        assert!(
            run("(spyglass--grep-empty)", &env, &ctx) == LispExp::string("Searching…".to_string()),
            "the search waits for the keys to stop"
        );
        wait_until(
            "(and (= spyglass--count 2) (not (spyglass--filling-p spyglass--grep-buffer)))",
            &env,
            &ctx,
        );

        let rows = &panes(&ctx, &env)[1].lines;
        assert!(rows[0].contains("a.rs:1: fn alpha() {}"), "{rows:?}");
        assert!(rows[1].contains("a.rs:2: let x = alpha;"), "{rows:?}");
        assert_eq!(
            run(
                "(spyglass--matched (spyglass-selected) (car (spyglass-selected)))",
                &env,
                &ctx
            ),
            run("'(15 14 13 12 11)", &env, &ctx),
            "the match is lit up, after the path and the line"
        );
        assert!(
            panes(&ctx, &env)[2]
                .lines
                .iter()
                .any(|row| row.contains("fn alpha")),
            "the preview shows the file"
        );

        let list = run("spyglass--grep-buffer", &env, &ctx);
        run("(spyglass-next) (spyglass-select)", &env, &ctx);
        assert_eq!(
            run("(results-buffer)", &env, &ctx),
            list,
            "the list is the one to walk"
        );
        assert_eq!(
            run("(list (current-buffer) (line-number-at-point))", &env, &ctx),
            run("'(\"a.rs\" 2)", &env, &ctx)
        );
        run("(previous-error)", &env, &ctx);
        assert_eq!(
            run("(list (current-buffer) (line-number-at-point))", &env, &ctx),
            run("'(\"a.rs\" 1)", &env, &ctx),
            "M-g p goes on from the place chosen"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_search_closed_unanswered_leaves_no_list_behind() {
        let (ctx, env) = spyglass();
        let dir = a_folder_of("cancel", &[("a.txt", "one\ntwo\n")], &env, &ctx);
        run("(spyglass-grep)", &env, &ctx);
        type_in("one", &env, &ctx);
        wait_until("(= spyglass--count 1)", &env, &ctx);
        run("(spyglass-quit)", &env, &ctx);
        assert!(run("(results-buffer)", &env, &ctx).is_nil());
        assert!(
            run("(results-state \"*Grep*\")", &env, &ctx).is_nil(),
            "the list made is closed"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_preview_shows_any_file_or_says_why_not() {
        let (ctx, env) = spyglass();
        let dir = a_folder_of(
            "preview",
            &[("a.txt", "short\n"), ("empty", "")],
            &env,
            &ctx,
        );
        std::fs::create_dir(dir.join("folder")).unwrap();
        std::fs::write(dir.join("folder/inside.rs"), "").unwrap();
        std::fs::write(dir.join("zeros"), [0, 159, 146, 150, 0]).unwrap();
        std::fs::write(dir.join("large"), "x".repeat(2_000_000)).unwrap();
        for (name, shown) in [
            ("a.txt", "1  short"),
            ("empty", ""),
            ("folder", "inside.rs"),
            ("zeros", "Binary file, 5 bytes"),
            ("large", "2000000 bytes: too large to preview"),
            ("missing", "Cannot read this file"),
        ] {
            let path = dir.join(name).display().to_string();
            run(
                &format!(
                    "(spyglass-pick (list :items (lambda () '(\"it\"))
                                          :preview (lambda (item) (list 'file {path:?}))))"
                ),
                &env,
                &ctx,
            );
            let rows = &panes(&ctx, &env)[2].lines;
            assert!(
                rows.iter().any(|row| row.contains(shown)),
                "{name}: {rows:?}"
            );
            run("(spyglass-quit)", &env, &ctx);
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_line_that_matches_twice_is_listed_once() {
        let (ctx, env) = spyglass();
        let dir = a_folder_of("twice", &[("a.txt", "ab ab\ncd\n")], &env, &ctx);
        run("(spyglass-occur)", &env, &ctx);
        type_in("ab", &env, &ctx);
        assert_eq!(run("spyglass--count", &env, &ctx), LispExp::number(1.0));
        assert_eq!(
            run(
                "(spyglass--result-highlight (spyglass-selected))",
                &env,
                &ctx
            ),
            run("'((3 . 5) (6 . 8))", &env, &ctx)
        );
        run("(spyglass-quit)", &env, &ctx);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn occur_lists_the_lines_of_the_buffer_as_you_type() {
        let (ctx, env) = spyglass();
        let dir = a_folder_of(
            "occur",
            &[("a.txt", "red apple\ngreen pear\nred cherry\n")],
            &env,
            &ctx,
        );
        run("(spyglass-occur)", &env, &ctx);
        type_in("red", &env, &ctx);
        assert_eq!(run("spyglass--count", &env, &ctx), LispExp::number(2.0));
        let rows = &panes(&ctx, &env)[1].lines;
        assert!(rows[0].contains("1: red apple"), "{rows:?}");
        assert!(rows[1].contains("3: red cherry"), "{rows:?}");
        type_in(" c", &env, &ctx);
        assert_eq!(run("spyglass--count", &env, &ctx), LispExp::number(1.0));
        let list = run("spyglass--occur-buffer", &env, &ctx);
        run("(spyglass-select)", &env, &ctx);
        assert_eq!(
            run("(list (current-buffer) (line-number-at-point))", &env, &ctx),
            run("'(\"a.txt\" 3)", &env, &ctx)
        );
        assert_eq!(run("(results-buffer)", &env, &ctx), list);
        assert_eq!(
            run("(length (spyglass--result-lists))", &env, &ctx),
            LispExp::number(1.0),
            "the lists made for what was typed before are closed"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_places_of_a_list_there_is_are_picked_by_their_text() {
        let (ctx, env) = spyglass();
        let dir = a_folder_of(
            "results",
            &[("a.txt", "TODO first\nfine\nTODO second\n")],
            &env,
            &ctx,
        );
        run(
            &format!(
                "(setq made (grep--scan \"TODO\" {:?}))",
                dir.display().to_string()
            ),
            &env,
            &ctx,
        );
        wait_until("(nth 3 (results-state made))", &env, &ctx);
        run("(spyglass-results)", &env, &ctx);
        assert_eq!(run("spyglass--count", &env, &ctx), LispExp::number(2.0));
        assert_eq!(
            run("(spyglass--opt :title)", &env, &ctx),
            LispExp::string("Results: TODO".to_string())
        );
        type_in("sec", &env, &ctx);
        assert_eq!(run("spyglass--count", &env, &ctx), LispExp::number(1.0));
        run("(spyglass-select)", &env, &ctx);
        assert_eq!(
            run("(list (current-buffer) (line-number-at-point))", &env, &ctx),
            run("'(\"a.txt\" 3)", &env, &ctx)
        );

        run("(spyglass-results 4)", &env, &ctx);
        assert_eq!(
            run("spyglass--items", &env, &ctx),
            run("(list made)", &env, &ctx),
            "with a prefix, the lists to choose from"
        );
        run("(spyglass-quit)", &env, &ctx);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_mode_gives_the_keys_of_the_searches_to_their_pickers() {
        let (ctx, env) = spyglass();
        run("(spyglass-mode 1)", &env, &ctx);
        for (key, picker) in [
            ("M-s o", "spyglass-occur"),
            ("M-s g", "spyglass-grep"),
            ("C-x p g", "spyglass-grep"),
            ("C-c f g", "spyglass-grep"),
            ("C-c f e", "spyglass-results"),
        ] {
            let found = run(&format!("(nth 1 (key-binding {key:?}))"), &env, &ctx);
            assert_eq!(
                found,
                run(&format!("'({picker})"), &env, &ctx),
                "{key} runs {picker}"
            );
        }
        run("(spyglass-mode -1)", &env, &ctx);
    }

    #[test]
    fn the_default_init_declares_the_pickers_and_loads_them_at_their_first_use() {
        let (ctx, env) = started();
        let before = run("(key-binding \"C-x b\")", &env, &ctx);
        for command in ["spyglass", "spyglass-grep", "spyglass-mode"] {
            assert!(
                run(&format!("(commandp '{command})"), &env, &ctx).is_truthy(),
                "{command} is a command"
            );
        }
        assert!(run("(featurep 'spyglass-core)", &env, &ctx).is_nil());
        assert!(
            run("(key-binding \"C-c f f\")", &env, &ctx).is_nil(),
            "the mode is off, and takes no key"
        );

        run("(call-interactively 'spyglass)", &env, &ctx);
        assert!(run("(featurep 'spyglass)", &env, &ctx).is_truthy());
        assert_eq!(panes(&ctx, &env).len(), 4, "the picker of pickers is open");
        run("(spyglass-quit)", &env, &ctx);
        assert_eq!(
            run("(key-binding \"C-x b\")", &env, &ctx),
            before,
            "loading the module leaves the editor's keys alone"
        );
    }

    #[test]
    fn init_lisp_can_turn_the_mode_on_and_set_it_up_before_the_module_loads() {
        let (ctx, env) = started();
        run(
            "(setq spyglass-prefix \"C-c s\" spyglass-width 0.5) (spyglass-mode 1)",
            &env,
            &ctx,
        );
        assert_eq!(
            bound("C-c s f", &env, &ctx),
            LispExp::symbol("spyglass-find-files".to_string())
        );
        assert!(run("(key-binding \"C-c f f\")", &env, &ctx).is_nil());
        assert_eq!(
            bound("M-x", &env, &ctx),
            LispExp::symbol("spyglass-commands".to_string())
        );
        assert_eq!(run("spyglass-width", &env, &ctx), LispExp::number(0.5));
    }

    /// The page's two tables of the mode's keys, `KEYS: picker` and `command,
    /// picker, key`: `guide_tests` cannot check them, since the mode is off.
    #[test]
    fn the_keys_the_page_gives_the_mode_run_the_pickers_it_says() {
        let (ctx, env) = spyglass();
        run("(spyglass-mode 1)", &env, &ctx);
        let page = crate::tests::shipped::man_page("spyglass");
        let (_, section) = page.split_once("\nTHE PICKERS\n").expect("the section");
        let (section, _) = section.split_once("\nSEARCHING\n").expect("its end");
        let mut checked = 0;
        for line in section.lines() {
            let Some(entry) = line.strip_prefix("        ") else {
                continue;
            };
            if entry.starts_with(' ') {
                continue; // the rest of the line above
            }
            let fields: Vec<&str> = entry
                .split("  ")
                .map(str::trim)
                .filter(|field| !field.is_empty())
                .collect();
            let (key, picker) = match fields[..] {
                [key, picker, _] if key.starts_with("C-c f") => (key, picker),
                [key, picker] if key.starts_with("C-c f") => (key, picker),
                [_, picker, key] => (key, picker),
                _ => panic!("not a row of either table: {line:?}"),
            };
            assert_eq!(
                bound(key, &env, &ctx),
                LispExp::symbol(picker.to_string()),
                "{key}"
            );
            checked += 1;
        }
        assert_eq!(checked, 25, "the rows of the two tables");
    }

    /// `C-c f` is a key of `lsp-mode` too, and a mode of the buffer's comes
    /// before the global keymap: the manual page says so.
    #[test]
    fn the_prefix_gives_way_to_the_key_of_lsp_mode() {
        let (ctx, env) = spyglass();
        // Without the hook that asks for a server: only its keys matter here.
        run(
            "(spyglass-mode 1) (require 'lsp)
             (remove-hook 'lsp-mode \"minor-mode-hook\" 'lsp--toggled)",
            &env,
            &ctx,
        );
        run(
            "(buffer-create \"lsp\") (switch-to-buffer \"lsp\")",
            &env,
            &ctx,
        );
        assert!(run("(nth 1 (key-binding \"C-c f f\"))", &env, &ctx).is_truthy());
        run("(minor-mode-on 'lsp-mode)", &env, &ctx);
        assert_eq!(
            run("(nth 1 (key-binding \"C-c f\"))", &env, &ctx),
            run("'(lsp-format-buffer)", &env, &ctx)
        );
    }

    #[test]
    fn the_start_page_lists_the_pickers_and_runs_them() {
        let (ctx, env) = started();
        run("(spyglass-dashboard)", &env, &ctx);
        assert_eq!(
            run("(current-buffer)", &env, &ctx),
            LispExp::string("*Start*".to_string())
        );
        let LispExp::String(page) = run("(buffer-string)", &env, &ctx) else {
            panic!("the start page has a text");
        };
        for label in ["Find file", "Recent files", "Commands", "Configuration"] {
            assert!(page.contains(label), "{label}: {page}");
        }
        run(
            "(spyglass-dashboard-next) (spyglass-dashboard-next)",
            &env,
            &ctx,
        );
        run("(spyglass-dashboard-choose)", &env, &ctx);
        assert_eq!(
            run("(spyglass--opt :title)", &env, &ctx),
            LispExp::string("Buffers".to_string()),
            "the third entry"
        );
        run("(spyglass-quit)", &env, &ctx);
    }

    /// A theme chosen in init.lisp is applied before the module is loaded.
    #[test]
    fn a_theme_applied_before_the_module_loads_keeps_its_faces() {
        let (ctx, env) = started();
        let themes = crate::paths::shipped_data_dir()
            .expect("the suite's data directory")
            .join("themes");
        env.set_variable(
            "theme-path".into(),
            LispExp::proper_list(vec![LispExp::string(themes.display().to_string())]),
        );
        let border = "(car (face-style 'spyglass-border))";
        run("(select-theme 'spyglass-dusk)", &env, &ctx);
        let named = run(border, &env, &ctx);
        assert!(run("(featurep 'spyglass-core)", &env, &ctx).is_nil());
        run("(require 'spyglass)", &env, &ctx);
        assert_eq!(run(border, &env, &ctx), named, "the theme's own");

        run("(select-theme 'nord)", &env, &ctx);
        assert_eq!(
            run(border, &env, &ctx),
            run("(car (face-style 'line-number))", &env, &ctx),
            "taken from a theme that does not name it"
        );
    }
}
