//! The tabs in the core: making, selecting, renaming, moving and closing them
//! from Lisp, their data and hooks, the trees of the hidden ones kept in step
//! with the buffers, each window's history when a buffer closes, and the two
//! primitives the modules build on, `recent-buffer-names` and
//! `set-results-buffer`.
//!
//! Design: `doc/architettura-editor.typ, <le-tab>`.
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
        eval_str(src, env, ctx).unwrap_or_else(|why| panic!("evaluating {src}: {why:?}"))
    }

    fn text(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> String {
        match run(src, env, ctx) {
            LispExp::String(text) => text.to_string(),
            other => panic!("{src} gave {other:?}, not a string"),
        }
    }

    fn number(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> f64 {
        match run(src, env, ctx) {
            LispExp::Number(n) => n,
            other => panic!("{src} gave {other:?}, not a number"),
        }
    }

    /// The names of the tabs SRC lists, by number, joined by spaces.
    fn names(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> String {
        run(&format!("(mapcar 'tab-name {src})"), env, ctx)
            .iter()
            .map(|name| match name {
                LispExp::String(name) => name.to_string(),
                other => panic!("{other:?} is not a name"),
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn editor() -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        env.set_variable("frame-width".into(), LispExp::number(80.0));
        env.set_variable("frame-height".into(), LispExp::number(24.0));
        (ctx, env)
    }

    fn open_m_x(ctx: &Ctx, env: &Arc<Env<Ctx>>) {
        ctx.handle_key_event(
            KeyEvent {
                code: KeyCode::Char('x'),
                modifiers: KeyModifiers {
                    alt: true,
                    ..Default::default()
                },
            },
            env,
        );
        assert!(ctx.minibuffer_is_open(), "M-x opened no prompt");
    }

    // ------------------------------------------------------------------
    // Making, selecting, closing
    // ------------------------------------------------------------------

    #[test]
    fn the_editor_starts_with_one_tab_called_1() {
        let (ctx, env) = editor();
        assert_eq!(run("(length (tab-list))", &env, &ctx), LispExp::number(1.0));
        assert_eq!(text("(tab-name)", &env, &ctx), "1");
        assert_eq!(
            run("(equal (tab-list) (list (selected-tab)))", &env, &ctx),
            LispExp::t()
        );
    }

    #[test]
    fn a_new_tab_is_selected_after_the_one_it_came_from_with_the_smallest_free_number() {
        let (ctx, env) = editor();
        let second = number("(tab-new)", &env, &ctx);
        assert_eq!(number("(selected-tab)", &env, &ctx), second);
        assert_eq!(text("(tab-name)", &env, &ctx), "2");
        run(r#"(tab-select "1") (tab-new "notes")"#, &env, &ctx);
        assert_eq!(names("(tab-list)", &env, &ctx), "1 notes 2");
        // Selected most recently first.
        assert_eq!(names("(tab-list t)", &env, &ctx), "notes 1 2");
        assert!(
            run(r#"(tab-new "notes")"#, &env, &ctx).is_nil(),
            "a name taken"
        );
        assert_eq!(text("(tab-name)", &env, &ctx), "notes");
    }

    #[test]
    fn a_new_tab_shows_the_current_buffer_in_one_window_of_its_own() {
        let (ctx, env) = editor();
        run(
            r#"(buffer-create "a") (switch-to-buffer "a") (split-window-right)"#,
            &env,
            &ctx,
        );
        let first_window = number("(selected-window)", &env, &ctx);
        run("(tab-new)", &env, &ctx);
        assert_eq!(text("(window-buffer)", &env, &ctx), "a");
        assert_eq!(run("(count-windows)", &env, &ctx), LispExp::number(1.0));
        assert_ne!(number("(selected-window)", &env, &ctx), first_window);
        // The windows of the hidden tab are not there for the window primitives.
        assert!(
            run(&format!("(select-window {first_window})"), &env, &ctx).is_nil(),
            "a window of a hidden tab was selected"
        );
        run(r#"(tab-select "1")"#, &env, &ctx);
        assert_eq!(run("(count-windows)", &env, &ctx), LispExp::number(2.0));
        assert_eq!(number("(selected-window)", &env, &ctx), first_window);
    }

    #[test]
    fn selecting_a_tab_makes_the_buffer_of_its_focused_window_current() {
        let (ctx, env) = editor();
        run(
            r#"(buffer-create "a") (buffer-create "b")
               (switch-to-buffer "a") (tab-new) (switch-to-buffer "b")"#,
            &env,
            &ctx,
        );
        run(r#"(tab-select "1")"#, &env, &ctx);
        assert_eq!(ctx.get_current_buffer_name(), "a");
        run(r#"(tab-select "2")"#, &env, &ctx);
        assert_eq!(ctx.get_current_buffer_name(), "b");
    }

    #[test]
    fn the_last_tab_does_not_close_and_closing_the_selected_one_goes_to_the_most_recent() {
        let (ctx, env) = editor();
        assert!(run("(tab-close)", &env, &ctx).is_nil());
        run(
            r#"(tab-new "b") (tab-new "c") (tab-select "b")"#,
            &env,
            &ctx,
        );
        assert_eq!(run(r#"(tab-close "b")"#, &env, &ctx), LispExp::t());
        // "c" was selected after "1".
        assert_eq!(text("(tab-name)", &env, &ctx), "c");
        assert_eq!(names("(tab-list)", &env, &ctx), "1 c");
        // Closing a hidden tab leaves the selected one alone.
        assert_eq!(run(r#"(tab-close "1")"#, &env, &ctx), LispExp::t());
        assert_eq!(text("(tab-name)", &env, &ctx), "c");
        assert!(run(r#"(tab-select "1")"#, &env, &ctx).is_nil());
    }

    #[test]
    fn closing_a_tab_keeps_its_buffers() {
        let (ctx, env) = editor();
        run(
            r#"(tab-new) (buffer-create "kept") (switch-to-buffer "kept") (tab-close)"#,
            &env,
            &ctx,
        );
        assert!(ctx.has_buffer("kept"));
        assert_eq!(text("(tab-name)", &env, &ctx), "1");
    }

    #[test]
    fn a_tab_is_renamed_unless_the_name_is_another_tabs() {
        let (ctx, env) = editor();
        run(r#"(tab-new "b")"#, &env, &ctx);
        assert!(run(r#"(tab-rename "1")"#, &env, &ctx).is_nil());
        assert_eq!(text(r#"(tab-rename "notes")"#, &env, &ctx), "notes");
        assert_eq!(text(r#"(tab-rename "first" "1")"#, &env, &ctx), "first");
        assert_eq!(names("(tab-list)", &env, &ctx), "first notes");
    }

    #[test]
    fn a_tab_moves_along_the_bar_round_the_end() {
        let (ctx, env) = editor();
        run(r#"(tab-new "b") (tab-new "c")"#, &env, &ctx);
        run("(tab-move 1)", &env, &ctx);
        assert_eq!(names("(tab-list)", &env, &ctx), "c 1 b");
        run("(tab-move -2)", &env, &ctx);
        assert_eq!(names("(tab-list)", &env, &ctx), "1 c b");
    }

    #[test]
    fn a_tab_keeps_its_data_until_it_closes() {
        let (ctx, env) = editor();
        run(r#"(tab-put 'root "/one")"#, &env, &ctx);
        let first = number("(selected-tab)", &env, &ctx);
        run(r#"(tab-new "two") (tab-put 'root "/two")"#, &env, &ctx);
        assert_eq!(text("(tab-get 'root)", &env, &ctx), "/two");
        assert_eq!(
            text(&format!("(tab-get 'root {first})"), &env, &ctx),
            "/one"
        );
        assert_eq!(text(r#"(tab-get 'root "1")"#, &env, &ctx), "/one");
        run("(tab-put 'root nil)", &env, &ctx);
        assert!(run("(tab-get 'root)", &env, &ctx).is_nil());
        let second = number("(selected-tab)", &env, &ctx);
        run(r#"(tab-put 'root "/two") (tab-close)"#, &env, &ctx);
        assert!(run(&format!("(tab-get 'root {second})"), &env, &ctx).is_nil());
        assert!(run(&format!("(tab-name {second})"), &env, &ctx).is_nil());
    }

    #[test]
    fn the_hooks_say_which_tab_was_left_made_from_or_closed() {
        let (ctx, env) = editor();
        run(
            r#"(setq tab-log nil)
               (defun my-made () (setq tab-log (cons (list "made" previous-tab (selected-tab)) tab-log)))
               (defun my-selected () (setq tab-log (cons (list "selected" previous-tab (selected-tab)) tab-log)))
               (defun my-closing () (setq tab-log (cons (list "closing" closing-tab (selected-tab)) tab-log)))
               (add-hook nil "after-make-tab-hook" 'my-made)
               (add-hook nil "after-select-tab-hook" 'my-selected)
               (add-hook nil "before-close-tab-hook" 'my-closing)"#,
            &env,
            &ctx,
        );
        let first = number("(selected-tab)", &env, &ctx);
        let second = number("(tab-new)", &env, &ctx);
        assert_eq!(
            run("(reverse tab-log)", &env, &ctx),
            run(
                &format!(r#"'(("selected" {first} {second}) ("made" {first} {second}))"#),
                &env,
                &ctx
            )
        );
        run("(setq tab-log nil)", &env, &ctx);
        // Selecting the tab already selected changes nothing, and runs nothing.
        run(&format!("(tab-select {second})"), &env, &ctx);
        assert!(run("tab-log", &env, &ctx).is_nil());
        // Closing a hidden tab: the hook is told which, and nothing is selected.
        run(&format!("(tab-close {first})"), &env, &ctx);
        assert_eq!(
            run("tab-log", &env, &ctx),
            run(&format!(r#"'(("closing" {first} {second}))"#), &env, &ctx)
        );
        assert!(run("previous-tab", &env, &ctx).is_nil());
        assert!(run("closing-tab", &env, &ctx).is_nil());
    }

    #[test]
    fn the_tab_does_not_change_while_a_prompt_is_open() {
        let (ctx, env) = editor();
        run(r#"(tab-new "b")"#, &env, &ctx);
        open_m_x(&ctx, &env);
        assert!(run(r#"(tab-select "1")"#, &env, &ctx).is_nil());
        assert!(run("(tab-new)", &env, &ctx).is_nil());
        assert!(run("(tab-close)", &env, &ctx).is_nil());
        assert_eq!(text("(tab-name)", &env, &ctx), "b");
        assert_eq!(run("(length (tab-list))", &env, &ctx), LispExp::number(2.0));
        // A hidden tab can still close: nothing on the screen changes.
        assert_eq!(run(r#"(tab-close "1")"#, &env, &ctx), LispExp::t());
        run("(minibuffer-cancel)", &env, &ctx);
        assert!(matches!(
            run(r#"(tab-new "c")"#, &env, &ctx),
            LispExp::Number(_)
        ));
    }

    // ------------------------------------------------------------------
    // The hidden tabs' windows, kept in step
    // ------------------------------------------------------------------

    #[test]
    fn a_buffer_renamed_is_renamed_in_a_hidden_tabs_window() {
        let (ctx, env) = editor();
        run(
            r#"(buffer-create "a") (switch-to-buffer "a")
               (tab-new) (rename-buffer "renamed") (switch-to-buffer "*scratch*")
               (tab-select "1")"#,
            &env,
            &ctx,
        );
        assert_eq!(text("(window-buffer)", &env, &ctx), "renamed");
        assert_eq!(ctx.get_current_buffer_name(), "renamed");
    }

    #[test]
    fn a_buffer_closed_sends_a_hidden_tabs_window_back_to_what_it_showed_before() {
        let (ctx, env) = editor();
        run(
            r#"(buffer-create "a") (buffer-create "x")
               (switch-to-buffer "a") (switch-to-buffer "x")
               (tab-new) (switch-to-buffer "*scratch*")
               (kill-buffer "x")
               (tab-select "1")"#,
            &env,
            &ctx,
        );
        // The editor's most recent buffer is *scratch*: "a" is the window's.
        assert_eq!(text("(window-buffer)", &env, &ctx), "a");
    }

    #[test]
    fn a_hidden_windows_point_follows_the_edits_made_in_another_tab() {
        let (ctx, env) = editor();
        run(
            r#"(buffer-create "a") (switch-to-buffer "a")
               (insert "one two three") (goto-char 5)"#,
            &env,
            &ctx,
        );
        let before = number("(point)", &env, &ctx);
        run(
            r#"(tab-new) (goto-char (point-min)) (insert ">> ")
               (goto-char (point-max))"#,
            &env,
            &ctx,
        );
        run(r#"(tab-select "1")"#, &env, &ctx);
        assert_eq!(number("(point)", &env, &ctx), before + 3.0);
    }

    // ------------------------------------------------------------------
    // Each window's history
    // ------------------------------------------------------------------

    #[test]
    fn closing_a_buffer_sends_each_window_back_to_what_it_showed_before() {
        let (ctx, env) = editor();
        run(
            r#"(buffer-create "a") (buffer-create "b") (buffer-create "doomed")
               (switch-to-buffer "a") (split-window-right)
               (switch-to-buffer "doomed")
               (other-window 1) (switch-to-buffer "b") (switch-to-buffer "doomed")
               (kill-buffer "doomed")"#,
            &env,
            &ctx,
        );
        // The editor's most recent buffer is "b", the same for both: each
        // window goes back to its own.
        assert_eq!(text("(window-buffer)", &env, &ctx), "b");
        assert_eq!(ctx.get_current_buffer_name(), "b");
        run("(other-window 1)", &env, &ctx);
        assert_eq!(text("(window-buffer)", &env, &ctx), "a");
    }

    #[test]
    fn a_window_with_nothing_left_in_its_history_shows_the_most_recent_buffer() {
        let (ctx, env) = editor();
        run(
            r#"(buffer-create "a") (buffer-create "b")
               (switch-to-buffer "a") (switch-to-buffer "b")
               (kill-buffer "*scratch*") (kill-buffer "a")"#,
            &env,
            &ctx,
        );
        assert_eq!(text("(window-buffer)", &env, &ctx), "b");
        run(r#"(kill-buffer "b")"#, &env, &ctx);
        assert_eq!(text("(window-buffer)", &env, &ctx), "*scratch*");
    }

    // ------------------------------------------------------------------
    // The two primitives for the modules
    // ------------------------------------------------------------------

    #[test]
    fn recent_buffer_names_go_from_the_most_recent_to_those_never_current() {
        let (ctx, env) = editor();
        run(
            r#"(buffer-create "never-z") (buffer-create "never-a") (buffer-create "a")
               (switch-to-buffer "a") (switch-to-buffer "*scratch*")"#,
            &env,
            &ctx,
        );
        let names: Vec<String> = run("(recent-buffer-names)", &env, &ctx)
            .iter()
            .map(|name| match name {
                LispExp::String(name) => name.to_string(),
                other => panic!("{other:?} is not a name"),
            })
            .collect();
        assert_eq!(&names[..2], ["*scratch*", "a"]);
        let never_a = names.iter().position(|name| name == "never-a").unwrap();
        let never_z = names.iter().position(|name| name == "never-z").unwrap();
        assert!(never_a < never_z && never_a > 1, "{names:?}");
        open_m_x(&ctx, &env);
        assert!(
            !run("(recent-buffer-names)", &env, &ctx)
                .iter()
                .any(|name| name
                    == LispExp::string(crate::feature::minibuffer::PROMPT_BUFFER.into())),
            "the minibuffer's buffer was listed"
        );
    }

    #[test]
    fn set_results_buffer_puts_back_a_list_set_aside() {
        let (ctx, env) = editor();
        run(
            r#"(buffer-create "*list*")
               (results-put "p" "here" '(("buffer" "*scratch*" 1)) "*list*")"#,
            &env,
            &ctx,
        );
        assert_eq!(text("(setq kept (results-buffer))", &env, &ctx), "*list*");
        assert!(run("(set-results-buffer nil)", &env, &ctx).is_nil());
        assert!(run("(results-buffer)", &env, &ctx).is_nil());
        assert_eq!(text("(set-results-buffer kept)", &env, &ctx), "*list*");
        assert_eq!(text("(results-buffer)", &env, &ctx), "*list*");
        // A buffer with no list is refused, and the list stays.
        assert!(run(r#"(set-results-buffer "*scratch*")"#, &env, &ctx).is_nil());
        assert_eq!(text("(results-buffer)", &env, &ctx), "*list*");
    }
}
