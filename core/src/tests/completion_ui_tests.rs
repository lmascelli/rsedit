//! `completion.lisp`, and what it is built on: a split that holds a size, a
//! keymap that lets keys through, and `*completion-read-function*`. The first
//! block loads no module, and checks that Tab still cycles without it.
//!
//! Design: `doc/architettura-editor.typ, <mod-completion>`.
#[cfg(test)]
mod tests {
    use crate::buffer::{BufferTrait, gap_buffer::GapBuffer};
    use crate::editor::{EditorState, create_global_env};
    use crate::input::{KeyCode, KeyEvent, KeyModifiers};
    use risp::{Env, EvalError, LispExp, Parser, eval};
    use std::sync::Arc;

    type Ctx = EditorState<GapBuffer>;

    const W: usize = 60;
    const H: usize = 24;

    fn eval_str(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> Result<LispExp<Ctx>, EvalError<Ctx>> {
        let ast = Parser::new(&format!("(progn {src})"))
            .next()
            .expect("test source must parse");
        eval(&ast, env.clone(), ctx)
    }

    fn run(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> LispExp<Ctx> {
        eval_str(src, env, ctx).unwrap_or_else(|why| panic!("evaluating {src}: {why:?}"))
    }

    /// The editor with the standard Lisp layers but *without* the completion
    /// module, which is how it runs for anyone who has not loaded it.
    fn plain() -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        env.set_variable("frame-width".into(), LispExp::number(W as f64));
        env.set_variable("frame-height".into(), LispExp::number(H as f64));
        for source in [
            include_str!("../../lisp/base/commands.lisp"),
            include_str!("../../lisp/base/debug.lisp"),
            include_str!("../../lisp/base/minibuffer.lisp"),
        ] {
            eval_str(source, &env, &ctx).expect("loading the shipped lisp");
        }
        (ctx, env)
    }

    /// The same, with the module loaded.
    fn with_module() -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = plain();
        eval_str(
            include_str!("../../lisp/features/completion.lisp"),
            &env,
            &ctx,
        )
        .expect("loading completion.lisp");
        (ctx, env)
    }

    /// As [`with_module`], with every prompt opened by the floating one of
    /// minibuffer.lisp instead of the split at the bottom.
    fn with_floating_prompt() -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = with_module();
        eval_str(
            "(setq *minibuffer-read-function* 'floating-minibuffer-prompt)",
            &env,
            &ctx,
        )
        .expect("choosing the floating prompt");
        (ctx, env)
    }

    fn text_of(exp: &LispExp<Ctx>) -> String {
        match exp {
            LispExp::String(s) => (**s).clone(),
            other => panic!("expected a string, got {other:?}"),
        }
    }

    fn windows(ctx: &Ctx) -> usize {
        ctx.window_count()
    }

    fn strip(env: &Arc<Env<Ctx>>, ctx: &Ctx) -> String {
        text_of(&run(
            r#"(with-current-buffer "*Completions*" (lambda () (buffer-string)))"#,
            env,
            ctx,
        ))
    }

    /// What the selection covers, as the region in the completions buffer --
    /// which is exactly what the renderer draws highlighted.
    fn selected(env: &Arc<Env<Ctx>>, ctx: &Ctx) -> String {
        text_of(&run(
            r#"(with-current-buffer "*Completions*"
                 (lambda () (substring (buffer-string) (region-beginning) (region-end))))"#,
            env,
            ctx,
        ))
    }

    /// `C-n`, `C-p` -- the keys the strip binds now that bare letters have to
    /// reach the buffer.
    fn press_ctrl(ctx: &Ctx, env: &Arc<Env<Ctx>>, code: KeyCode) {
        ctx.handle_key_event(
            KeyEvent {
                code,
                modifiers: KeyModifiers {
                    ctrl: true,
                    ..Default::default()
                },
            },
            env,
        );
    }

    fn press(ctx: &Ctx, env: &Arc<Env<Ctx>>, code: KeyCode) {
        ctx.handle_key_event(
            KeyEvent {
                code,
                modifiers: KeyModifiers::default(),
            },
            env,
        );
    }

    /// Open a prompt whose Tab offers NAMES.
    fn prompt_offering(names: &[&str], env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        let list = names
            .iter()
            .map(|name| format!(r#""{name}""#))
            .collect::<Vec<_>>()
            .join(" ");
        run(
            &format!(
                r#"(progn (setq *test-answer* nil)
                          (minibuffer-read "Pick:"
                            (lambda (input) (setq *test-answer* input))
                            (lambda (input) (list {list}))
                            nil))"#
            ),
            env,
            ctx,
        );
    }

    fn minibuffer_text(env: &Arc<Env<Ctx>>, ctx: &Ctx) -> String {
        text_of(&run("(buffer-string)", env, ctx))
    }

    /// A prompt whose candidates actually depend on what has been typed --
    /// which is what a real one does, and what `prompt_offering` deliberately
    /// does not, so that the two cases can be told apart.
    fn prompt_filtering(names: &[&str], env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        let list = names
            .iter()
            .map(|name| format!(r#""{name}""#))
            .collect::<Vec<_>>()
            .join(" ");
        run(
            &format!(
                r#"(progn (setq *test-answer* nil)
                          (minibuffer-read "Pick:"
                            (lambda (input) (setq *test-answer* input))
                            (lambda (input) (fuzzy-filter input (list {list})))
                            nil))"#
            ),
            env,
            ctx,
        );
    }

    #[test]
    fn resizing_reflows_the_page_without_losing_the_choice() {
        let (ctx, env) = with_module();
        prompt_offering(&["first", "second", "third", "fourth"], &env, &ctx);
        press(&ctx, &env, KeyCode::Tab);
        assert!(ctx.transient_message().starts_with("[1/4]"));
        press_ctrl(&ctx, &env, KeyCode::Char('p'));
        ctx.resize(env.clone(), 24, 9);
        let shown = strip(&env, &ctx);
        assert_eq!(shown.lines().count(), 3);
        assert!(shown.starts_with("fourth"), "{shown}");
        assert_eq!(selected(&env, &ctx), "fourth");
        assert!(ctx.transient_message().starts_with("[4/4]"));
        ctx.resize(env.clone(), W, H);
        assert!(strip(&env, &ctx).lines().next().unwrap().contains("third"));
        press(&ctx, &env, KeyCode::Enter);
        assert_eq!(minibuffer_text(&env, &ctx), "fourth");
    }

    #[test]
    fn fuzzy_matches_are_character_offsets_and_never_colour_the_ellipsis() {
        let (ctx, env) = with_module();
        prompt_filtering(&["a界beta", "a1234567890123456789b"], &env, &ctx);
        run(r#"(insert "ab")"#, &env, &ctx);
        press(&ctx, &env, KeyCode::Tab);
        let line = strip(&env, &ctx);
        assert!(line.contains('…'), "{line}");
        let at = |n| {
            !run(
                &format!(
                    r#"(with-current-buffer "*Completions*"
            (lambda () (overlays-at {n})))"#
                ),
                &env,
                &ctx,
            )
            .is_nil()
        };
        assert!(at(0) && !at(1) && at(2));
        // The ideogram took two cells and just one buffer character.
        assert!(at(19) && !at(37));
        assert!(run(r#"(fuzzy-match-positions "az" "abc")"#, &env, &ctx).is_nil());
        press(&ctx, &env, KeyCode::Char('z'));
        assert!(ctx.transient_message().starts_with("[0/0]"));
    }

    #[test]
    fn extended_commands_show_their_keys_and_the_first_doc_line() {
        let (ctx, env) = with_module();
        run(
            r#"(defcommand zz-alpha () nil "Alpha doc.\nMore text." nil)
                (defcommand zz-bravo () nil "Beta doc." nil)
                (define-key nil "C-x z" 'zz-alpha)
                (command-execute-prompt)
                (insert "zz-")"#,
            &env,
            &ctx,
        );
        press(&ctx, &env, KeyCode::Tab);
        let shown = strip(&env, &ctx);
        assert!(shown.lines().next().unwrap().trim_end().ends_with("C-x z"), "{shown}");
        assert!(shown.lines().nth(1).unwrap().starts_with("zz-bravo"), "{shown}");
        assert!(ctx.transient_message().contains("RET choose"));
        let hint = ctx.transient_message();
        assert!(
            hint.contains("Alpha doc.") && !hint.contains("More text"),
            "{hint}"
        );
        press_ctrl(&ctx, &env, KeyCode::Char('n'));
        assert!(ctx.transient_message().contains("Beta doc."));
        press(&ctx, &env, KeyCode::Enter);
        assert_eq!(minibuffer_text(&env, &ctx), "zz-bravo");
    }

    #[test]
    fn truncated_file_paths_keep_the_filename_and_choose_the_full_value() {
        let (ctx, env) = with_module();
        let path = "another/directory/with/a/long/name/界.rs";
        run(
            &format!(r#"(minibuffer-read "File:" 'ignore
                  (lambda (s) (list "{path}" "other")) :category 'file)"#),
            &env,
            &ctx,
        );
        ctx.resize(env.clone(), 20, 12);
        press(&ctx, &env, KeyCode::Tab);
        let shown = strip(&env, &ctx);
        let row = shown.lines().next().unwrap();
        assert!(row.starts_with('…') && row.contains("界.rs"), "{row}");
        assert_eq!(crate::ui::width::cells(row), 20);
        press(&ctx, &env, KeyCode::Enter);
        assert_eq!(minibuffer_text(&env, &ctx), path);
    }

    #[test]
    fn a_file_argument_gets_path_hints_even_with_a_custom_prompt() {
        let (ctx, env) = with_module();
        run(
            r#"(defcommand choose-path (path) ("fOpen: ") nil)
               (setq *command-arg-completion-function*
                     (lambda (kind pattern) (list "src/" "main.rs")))
               (call-interactively 'choose-path)"#,
            &env,
            &ctx,
        );
        press(&ctx, &env, KeyCode::Tab);
        let shown = strip(&env, &ctx);
        assert!(
            shown.contains("directory") && shown.contains("file"),
            "{shown}"
        );
        press(&ctx, &env, KeyCode::Enter);
        assert_eq!(minibuffer_text(&env, &ctx), "src/");
    }

    #[test]
    fn category_is_scoped_to_one_prompt_and_never_guessed_from_its_name() {
        let (ctx, env) = with_module();
        assert!(eval_str(r#"(minibuffer-read "Q:" 'ignore :category 42)"#, &env, &ctx).is_err());
        assert!(!ctx.minibuffer_is_open());
        run(
            r#"(minibuffer-read "Primo:" 'ignore :category 'project)"#,
            &env,
            &ctx,
        );
        assert!(run("(eq (completion--kind) 'project)", &env, &ctx).is_truthy());
        run("(minibuffer-cancel)", &env, &ctx);
        run(r#"(minibuffer-read "M-x" 'ignore)"#, &env, &ctx);
        assert!(run("(completion--kind)", &env, &ctx).is_nil());
    }

    #[test]
    fn annotations_preserve_the_values_and_existing_descriptions() {
        let (ctx, env) = with_module();
        run(
            r#"(minibuffer-read "Scegli un buffer:" (lambda (s) nil)
                 (lambda (s) (list "*scratch*" "other")) :key "M-x" :category 'buffer)"#,
            &env,
            &ctx,
        );
        press(&ctx, &env, KeyCode::Tab);
        let shown = strip(&env, &ctx);
        assert!(shown.contains("fundamental-mode"), "{shown}");
        press(&ctx, &env, KeyCode::Enter);
        assert_eq!(minibuffer_text(&env, &ctx), "*scratch*");
        run("(setq *completion--kind* 'file)", &env, &ctx);
        for (src, want) in [
            (r#""src/""#, "directory"),
            (r#""main.rs""#, "file"),
            (r#"(cons "main.rs" "Rust")"#, "Rust"),
        ] {
            assert_eq!(
                text_of(&run(
                    &format!("(cdr (completion--annotate {src}))"),
                    &env,
                    &ctx
                )),
                want
            );
        }
    }

    // ---------------- the list changing underneath ----------------

    /// A candidate that fills its cell is cut a column short, so that it
    /// never runs into the one beside it.
    #[test]
    fn a_long_candidate_leaves_the_last_column_of_its_cell_blank() {
        let (ctx, env) = with_module();
        let cell = |src: &str| text_of(&run(&format!("(car {src})"), &env, &ctx));
        assert_eq!(
            cell(r#"(completion--cell (cons "abcdef" "a description") 8)"#),
            "abcdef  "
        );
        assert_eq!(cell(r#"(completion--cell "abcdefgh" 8)"#), "abcdef… ");
        assert_eq!(cell(r#"(completion--cell "ab" 8)"#), "ab      ");
    }

    /// The descriptions of a cell begin where VALUE-WIDTH says, the gap after
    /// it, so that a column's line up, and one that does not fit there is cut
    /// short with an ellipsis. After a value wider than VALUE-WIDTH, a
    /// description goes along with it, but is shown only whole.
    #[test]
    fn a_description_begins_after_the_value_width_it_is_given() {
        let (ctx, env) = with_module();
        let cell = |src: &str| text_of(&run(&format!("(car {src})"), &env, &ctx));
        assert_eq!(
            cell(r#"(completion--cell (cons "ab" "function") 20 6)"#),
            "ab      function    "
        );
        assert_eq!(
            cell(r#"(completion--cell (cons "ab" "a long description") 16 6)"#),
            "ab      a long… "
        );
        assert_eq!(
            cell(r#"(completion--cell (cons "ab" "a long description") 12 6)"#),
            "ab          ",
            "with no room for three characters and the ellipsis, none"
        );
        assert_eq!(
            cell(r#"(completion--cell (cons "abcdefghi" "fn") 16 6)"#),
            "abcdefghi  fn   ",
            "a value wider than VALUE-WIDTH pushes its own description along"
        );
        assert_eq!(
            cell(r#"(completion--cell (cons "abcdefghi" "function") 16 6)"#),
            "abcdefghi       ",
            "and leaves it out rather than cut it short"
        );
    }

    #[test]
    fn a_strip_redraws_when_the_candidates_are_invalidated() {
        // A list built in the background changes with nothing typed, which
        // `post-command-hook' cannot see: the list says so itself.
        let (ctx, env) = with_module();
        run(r#"(setq *test-names* '("alpha" "beta"))"#, &env, &ctx);
        run(
            r#"(progn (setq *test-answer* nil)
                      (minibuffer-read "Pick:"
                        (lambda (input) (setq *test-answer* input))
                        (lambda (input) (fuzzy-filter input *test-names*))
                        nil))"#,
            &env,
            &ctx,
        );
        press(&ctx, &env, KeyCode::Tab);
        assert!(strip(&env, &ctx).contains("alpha"));
        assert!(
            !strip(&env, &ctx).contains("alpaca"),
            "not yet, it has not been found"
        );

        // A background job finding another one, and saying so.
        run(
            r#"(setq *test-names* '("alpha" "beta" "alpaca"))"#,
            &env,
            &ctx,
        );
        run("(completion-invalidate)", &env, &ctx);
        assert!(
            strip(&env, &ctx).contains("alpaca"),
            "the strip shows what there is now: {}",
            strip(&env, &ctx)
        );
    }

    // ---------------- completing in a buffer ----------------

    /// The editor with the strip loaded and SOURCE as the only completion
    /// source, and *scratch* holding TEXT with point at its end.
    fn completing_in_buffer(text: &str) -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = with_module();
        run(
            r#"(progn (defun capf-test ()
                        (let ((bounds (bounds-of-thing-at-point 'symbol)))
                          (if bounds
                              (list (nth 0 bounds) (nth 1 bounds)
                                    (list "abcd" "abce" "xyz")))))
                      (set-completion-functions nil '(capf-test)))"#,
            &env,
            &ctx,
        );
        ctx.with_buffer_mut("*scratch*", |b| {
            b.text = GapBuffer::from(text);
            let (line, col) = b.text.cursor_1d_to_2d(text.chars().count());
            b.text.cursor_move(line, col);
        });
        (ctx, env)
    }

    fn scratch(ctx: &Ctx) -> String {
        ctx.with_buffer("*scratch*", |b| b.text.to_string())
            .expect("*scratch*")
    }

    #[test]
    fn choosing_in_a_buffer_replaces_the_word() {
        let (ctx, env) = completing_in_buffer("ab");
        run("(completion-at-point)", &env, &ctx);
        assert_eq!(windows(&ctx), 2, "the strip opened");

        press(&ctx, &env, KeyCode::Enter);

        assert_eq!(scratch(&ctx), "abcd");
    }

    /// Typing narrows the strip -- and the characters typed are part of the
    /// word the choice replaces, not something to leave behind after it.
    #[test]
    fn choosing_after_narrowing_in_a_buffer_replaces_what_was_typed_too() {
        let (ctx, env) = completing_in_buffer("ab");
        run("(completion-at-point)", &env, &ctx);

        press(&ctx, &env, KeyCode::Char('e'));
        assert!(
            !strip(&env, &ctx).contains("abcd"),
            "narrowed by what was typed, got {:?}",
            strip(&env, &ctx)
        );
        press(&ctx, &env, KeyCode::Enter);

        assert_eq!(scratch(&ctx), "abce");
    }

    /// `tab-always-indent' at `complete': the strip opened from Tab knows
    /// where the word began.
    #[test]
    fn a_tab_that_completes_puts_the_choice_where_the_word_was() {
        let (ctx, env) = completing_in_buffer("ab");
        eval_str(include_str!("../../lisp/base/indent.lisp"), &env, &ctx).expect("indent.lisp");
        run(
            r#"(progn (setq tab-always-indent 'complete)
                      (define-key nil "tab" 'indent-for-tab-command))"#,
            &env,
            &ctx,
        );

        press(&ctx, &env, KeyCode::Tab);
        assert_eq!(windows(&ctx), 2, "the strip opened");
        press(&ctx, &env, KeyCode::Char('e'));
        assert!(
            !strip(&env, &ctx).contains("abcd"),
            "narrowed by what was typed, got {:?}",
            strip(&env, &ctx)
        );
        press(&ctx, &env, KeyCode::Enter);

        assert_eq!(scratch(&ctx), "abce");
    }

    /// A buffer's strip put away leaves no anchor for a prompt's strip, which
    /// would read the prompt from the wrong place.
    #[test]
    fn an_abandoned_completion_in_a_buffer_does_not_follow_a_prompt() {
        let (ctx, env) = completing_in_buffer("some words ab");
        run("(completion-at-point)", &env, &ctx);
        assert_eq!(windows(&ctx), 2, "the strip opened");
        press(&ctx, &env, KeyCode::Esc);
        assert_eq!(windows(&ctx), 1, "and was put away");

        prompt_filtering(&["alpha", "beta", "gamma"], &env, &ctx);
        press(&ctx, &env, KeyCode::Tab);
        press(&ctx, &env, KeyCode::Char('b'));

        assert_eq!(windows(&ctx), 2, "the prompt's strip is still up");
        let shown = strip(&env, &ctx);
        assert!(
            shown.contains("beta") && !shown.contains("alpha"),
            "narrowed by what was typed into the prompt, got {shown:?}"
        );
    }

    // ---------------- one prompt's answer is not the next one's ----------------

    /// What Tab was last asked about is one prompt's, and the next prompt's
    /// first Tab asks again.
    #[test]
    fn the_first_tab_in_a_new_prompt_asks_that_prompt() {
        let (ctx, env) = with_module();
        prompt_offering(&["alpha", "beta"], &env, &ctx);
        press(&ctx, &env, KeyCode::Tab);
        assert!(strip(&env, &ctx).contains("alpha"));

        // Put the strip away, then the prompt.
        press(&ctx, &env, KeyCode::Esc);
        press(&ctx, &env, KeyCode::Esc);
        assert_eq!(windows(&ctx), 1, "the strip is gone");
        assert!(!ctx.minibuffer_is_open(), "and so is the prompt");

        prompt_offering(&["gamma", "delta"], &env, &ctx);
        press(&ctx, &env, KeyCode::Tab);

        assert_eq!(windows(&ctx), 2, "a strip under the new prompt");
        let shown = strip(&env, &ctx);
        assert!(
            shown.contains("gamma") && shown.contains("delta"),
            "the new prompt's candidates, got {shown:?}"
        );
    }

    /// The same, asked about one prompt opened twice: `M-x', put away, and
    /// `M-x' again.
    #[test]
    fn a_prompt_opened_again_offers_its_candidates_again() {
        let (ctx, env) = with_module();
        prompt_offering(&["alpha", "beta"], &env, &ctx);
        press(&ctx, &env, KeyCode::Tab);
        press(&ctx, &env, KeyCode::Esc);
        press(&ctx, &env, KeyCode::Esc);
        assert!(!ctx.minibuffer_is_open());

        prompt_offering(&["alpha", "beta"], &env, &ctx);
        press(&ctx, &env, KeyCode::Tab);

        assert_eq!(windows(&ctx), 2, "a strip under the prompt");
        assert!(
            strip(&env, &ctx).contains("alpha"),
            "got {:?}",
            strip(&env, &ctx)
        );
    }

    #[test]
    fn invalidating_with_no_strip_open_changes_nothing() {
        // It is a signal, and nobody having to hear it is the normal state of
        // affairs -- including for the whole of a session in which no prompt
        // is ever opened.
        let (ctx, env) = with_module();
        let before = windows(&ctx);
        run("(completion-invalidate)", &env, &ctx);
        assert_eq!(windows(&ctx), before, "no strip is conjured out of nothing");
    }

    // ---------------- narrowing as you type ----------------

    #[test]
    fn typing_narrows_the_strip() {
        let (ctx, env) = with_module();
        prompt_filtering(&["alpha", "beta", "gamma"], &env, &ctx);
        press(&ctx, &env, KeyCode::Tab);
        assert!(strip(&env, &ctx).contains("alpha"));

        press(&ctx, &env, KeyCode::Char('b'));

        let shown = strip(&env, &ctx);
        assert!(shown.contains("beta"), "beta should survive, got {shown:?}");
        assert!(
            !shown.contains("alpha"),
            "alpha should be gone, got {shown:?}"
        );
    }

    #[test]
    fn backspacing_widens_the_list_again() {
        // Why the unnarrowed list is kept: filtering the filtered list could
        // only ever make it smaller, and backspace has to make it bigger.
        let (ctx, env) = with_module();
        prompt_filtering(&["alpha", "beta"], &env, &ctx);
        press(&ctx, &env, KeyCode::Tab);
        press(&ctx, &env, KeyCode::Char('b'));
        assert!(!strip(&env, &ctx).contains("alpha"));

        press(&ctx, &env, KeyCode::Backspace);

        assert!(strip(&env, &ctx).contains("alpha"), "alpha should be back");
    }

    #[test]
    fn moving_the_selection_does_not_re_narrow() {
        // The refresh runs after every command, `C-n` included. Without the
        // guard that compares against the last pattern, moving the selection
        // would reset it to the first candidate and the key would appear dead.
        let (ctx, env) = with_module();
        prompt_filtering(&["alpha", "beta", "gamma"], &env, &ctx);
        press(&ctx, &env, KeyCode::Tab);

        press_ctrl(&ctx, &env, KeyCode::Char('n'));
        press(&ctx, &env, KeyCode::Enter);

        // Into the prompt, not confirming it -- see
        // `return_chooses_a_candidate_without_confirming_the_prompt`.
        assert_eq!(minibuffer_text(&env, &ctx), "beta");
    }

    #[test]
    fn typing_puts_the_selection_back_on_the_first_candidate() {
        // The one that was selected may not even be in the list any more, so
        // keeping the index would select something arbitrary.
        let (ctx, env) = with_module();
        prompt_filtering(&["alpha", "aardvark", "beta"], &env, &ctx);
        press(&ctx, &env, KeyCode::Tab);
        press_ctrl(&ctx, &env, KeyCode::Char('n'));

        press(&ctx, &env, KeyCode::Char('a'));
        press(&ctx, &env, KeyCode::Enter);

        let chosen = minibuffer_text(&env, &ctx);
        assert!(
            chosen.starts_with('a'),
            "the first of what matches `a`, got {chosen:?}"
        );
    }

    #[test]
    fn nothing_matching_leaves_the_strip_up_saying_so() {
        let (ctx, env) = with_module();
        prompt_filtering(&["alpha", "beta"], &env, &ctx);
        press(&ctx, &env, KeyCode::Tab);

        press(&ctx, &env, KeyCode::Char('z'));

        assert_eq!(windows(&ctx), 2, "the strip stays");
        assert!(strip(&env, &ctx).contains("No matches"));
    }

    #[test]
    fn choosing_with_nothing_matching_takes_nothing() {
        let (ctx, env) = with_module();
        prompt_filtering(&["alpha", "beta"], &env, &ctx);
        press(&ctx, &env, KeyCode::Tab);
        press(&ctx, &env, KeyCode::Char('z'));

        press(&ctx, &env, KeyCode::Enter);

        // The `z` is still in the prompt and nothing replaced it, because
        // there was nothing to replace it with.
        assert_eq!(minibuffer_text(&env, &ctx), "z");
    }

    #[test]
    fn a_strip_nobody_is_typing_into_is_left_alone() {
        // A strip opened by calling the presenter directly has no text to
        // narrow by, and stays.
        let (ctx, env) = with_module();
        run(
            r#"(completion--present (list "one" "two")
                                    (lambda (v) (setq *test-answer* v)))"#,
            &env,
            &ctx,
        );
        assert_eq!(windows(&ctx), 2, "the strip opened");
        run("(next-line)", &env, &ctx);
        assert_eq!(windows(&ctx), 2, "and is still there");
    }

    // ---------------- the editor without the module ----------------

    /// The claim the whole design rests on: nothing in the base system reaches
    /// for this module, so an editor that never loads it behaves as it always
    /// did.
    #[test]
    fn without_the_module_tab_still_cycles_in_place() {
        let (ctx, env) = plain();
        prompt_offering(&["alpha", "beta"], &env, &ctx);

        press(&ctx, &env, KeyCode::Tab);
        assert_eq!(minibuffer_text(&env, &ctx), "alpha");
        press(&ctx, &env, KeyCode::Tab);
        assert_eq!(minibuffer_text(&env, &ctx), "beta");
        press(&ctx, &env, KeyCode::Tab);
        assert_eq!(minibuffer_text(&env, &ctx), "alpha", "and wraps round");
    }

    #[test]
    fn without_the_module_no_window_is_opened_by_completing() {
        let (ctx, env) = plain();
        let before = windows(&ctx);
        prompt_offering(&["alpha", "beta"], &env, &ctx);

        press(&ctx, &env, KeyCode::Tab);

        assert_eq!(windows(&ctx), before);
        assert!(!ctx.has_buffer("*Completions*"));
    }

    /// And setting the variable back is how it is turned off again -- the
    /// module is not something the editor has to be rebuilt without.
    #[test]
    fn clearing_the_variable_gives_the_cycling_back() {
        let (ctx, env) = with_module();
        run("(setq *completion-read-function* nil)", &env, &ctx);
        prompt_offering(&["alpha", "beta"], &env, &ctx);

        press(&ctx, &env, KeyCode::Tab);

        assert_eq!(minibuffer_text(&env, &ctx), "alpha");
        assert_eq!(windows(&ctx), 1, "no strip");
    }

    // ---------------- the strip ----------------

    #[test]
    fn completing_with_the_module_opens_a_strip_instead_of_cycling() {
        let (ctx, env) = with_module();
        prompt_offering(&["alpha", "beta", "gamma"], &env, &ctx);

        press(&ctx, &env, KeyCode::Tab);

        assert_eq!(windows(&ctx), 2, "the strip is a window of its own");
        assert!(strip(&env, &ctx).contains("alpha"));
        assert!(strip(&env, &ctx).contains("gamma"));
        assert_eq!(
            minibuffer_text(&env, &ctx),
            "",
            "and nothing was put in the prompt yet"
        );
    }

    /// The property everything else depends on. The strip is shown *while* the
    /// prompt is being filled in, so focus staying put is what keeps the next
    /// keystroke going to the prompt.
    #[test]
    fn the_strip_does_not_take_focus() {
        let (ctx, env) = with_module();
        prompt_offering(&["alpha", "beta"], &env, &ctx);
        let focused = ctx.get_focused_window_id();

        press(&ctx, &env, KeyCode::Tab);

        assert_eq!(ctx.get_focused_window_id(), focused);
        assert_eq!(ctx.get_current_buffer_name(), "*Minibuffer*");
    }

    #[test]
    fn the_strip_is_exactly_as_tall_as_the_variable_says() {
        let (ctx, env) = with_module();
        run("(setq completion-window-height 4)", &env, &ctx);
        prompt_offering(&["alpha", "beta"], &env, &ctx);

        press(&ctx, &env, KeyCode::Tab);

        let frame = ctx.snapshot(&env, W, H);
        let strip = frame
            .views
            .iter()
            .find(|view| view.buffer_name == "*Completions*")
            .expect("the strip is on screen");
        assert_eq!(strip.rect.height, 4);
        assert_eq!(strip.rect.width, W, "and spans the frame");
    }

    /// Four rows means four rows of candidates. A status line would spend one
    /// of them saying the name of a buffer nobody is editing.
    #[test]
    fn the_strip_has_no_status_line() {
        let (ctx, env) = with_module();
        prompt_offering(&["alpha", "beta"], &env, &ctx);
        press(&ctx, &env, KeyCode::Tab);

        let frame = ctx.snapshot(&env, W, H);
        let strip = frame
            .views
            .iter()
            .find(|view| view.buffer_name == "*Completions*")
            .expect("the strip is on screen");
        assert_eq!(strip.mode_line, None);
        assert_eq!(strip.lines.len(), strip.rect.height);
    }

    /// The strip takes its space from the windows above rather than painting
    /// over them, which is what makes it a split and not a float.
    #[test]
    fn the_windows_above_give_up_the_space() {
        let (ctx, env) = with_module();
        let before = ctx.snapshot(&env, W, H);
        prompt_offering(&["alpha", "beta"], &env, &ctx);
        run("(setq completion-window-height 5)", &env, &ctx);

        press(&ctx, &env, KeyCode::Tab);

        // The strip's five rows, the minibuffer's own, and those the strip's
        // keys, wrapped in the echo area, take past the row it had.
        let after = ctx.snapshot(&env, W, H);
        assert_eq!(
            after.views[0].rect.height,
            before.views[0].rect.height
                - 5
                - crate::editor::DEFAULT_MINIBUFFER_LINES as usize
                - (after.echo_height() - before.echo_height())
        );
    }

    /// The prompt is a row across the bottom of the frame, just above the
    /// echo area, with its question in front of the answer: the text above
    /// stays in sight.
    #[test]
    fn the_prompt_is_a_row_above_the_echo_area() {
        let (ctx, env) = with_module();
        prompt_offering(&["alpha"], &env, &ctx);

        let frame = ctx.snapshot(&env, W, H);
        let prompt = frame
            .views
            .iter()
            .find(|view| view.buffer_name == "*Minibuffer*")
            .expect("the prompt is on screen");
        assert_eq!(prompt.rect.height, 1);
        assert_eq!(
            prompt.rect.y + 1,
            (H - 1) as isize,
            "the row above the echo area"
        );
        assert_eq!(prompt.rect.x as usize + prompt.rect.width, W);
        assert!(!prompt.has_border);
        let question = &prompt.gutter.first().expect("the question is drawn").text;
        assert!(question.starts_with("Pick:"), "{question:?}");
        assert_eq!(prompt.gutter_width, prompt.rect.x as usize);
    }

    #[test]
    fn candidates_are_laid_out_in_the_number_of_columns_asked_for() {
        let (ctx, env) = with_module();
        run("(setq completion-columns 2)", &env, &ctx);
        prompt_offering(&["alpha", "beta", "gamma"], &env, &ctx);

        press(&ctx, &env, KeyCode::Tab);

        let shown = strip(&env, &ctx);
        let first = shown.lines().next().expect("a first row");
        assert!(first.starts_with("alpha"), "{first:?}");
        assert!(first.contains("beta"), "two to a row: {first:?}");
        assert!(!first.contains("gamma"), "and no more than two: {first:?}");
        assert!(
            shown
                .lines()
                .nth(1)
                .expect("a second row")
                .contains("gamma"),
            "{shown:?}"
        );
    }

    #[test]
    fn a_description_is_shown_beside_its_value() {
        let (ctx, env) = with_module();
        run(
            r#"(completion--present (list (cons "point" "a position in a buffer"))
                                    (lambda (v) (setq *test-answer* v)))"#,
            &env,
            &ctx,
        );
        // One candidate is taken without asking, so present a second.
        run(
            r#"(completion--present (list (cons "point" "a position") "mark")
                                    (lambda (v) (setq *test-answer* v)))"#,
            &env,
            &ctx,
        );

        assert!(strip(&env, &ctx).contains("point  a position"));
    }

    /// The candidates down a column have their descriptions begin in one
    /// place, after the longest value of the column.
    #[test]
    fn the_descriptions_of_a_column_line_up() {
        let (ctx, env) = with_module();
        run("(setq completion-columns 2)", &env, &ctx);
        run(
            r#"(completion--present (list (cons "a" "function") (cons "bb" "macro")
                                          (cons "buffer-get" "function") (cons "c" "variable"))
                                    (lambda (v) (setq *test-answer* v)))"#,
            &env,
            &ctx,
        );

        let shown = strip(&env, &ctx);
        let rows: Vec<&str> = shown.lines().collect();
        let half = W / 2;
        assert_eq!(&rows[0][..half], format!("{:<12}{:<18}", "a", "function"));
        assert_eq!(
            &rows[1][..half],
            format!("{:<12}{:<18}", "buffer-get", "function")
        );
        assert_eq!(&rows[0][half..], format!("{:<4}{:<26}", "bb", "macro"));
        assert_eq!(&rows[1][half..], format!("{:<4}{:<26}", "c", "variable"));
    }

    /// One long value in a column does not push every description of it to
    /// the edge of the cell, where they would be cut short or left out: they
    /// line up where the most of them are shown whole, and the long one goes
    /// past them on its own.
    #[test]
    fn one_long_value_does_not_cut_every_description_of_its_column() {
        let (ctx, env) = with_module();
        run("(setq completion-columns 2)", &env, &ctx);
        run(
            r#"(completion--present (list (cons "short" "function") (cons "x" "y")
                                          (cons "a-name-as-long-as-the-cell-is" "function")
                                          (cons "z" "w")
                                          (cons "longer-name" "function") (cons "q" "r"))
                                    (lambda (v) (setq *test-answer* v)))"#,
            &env,
            &ctx,
        );

        let shown = strip(&env, &ctx);
        let rows: Vec<&str> = shown.lines().collect();
        // Cells of 30 keep 29 characters: after the longest value, of 29, no
        // description fits; after the next, of 11, two do.
        assert_eq!(&rows[0][..30], format!("{:<13}{:<17}", "short", "function"));
        assert_eq!(
            &rows[1][..30],
            format!("{:<30}", "a-name-as-long-as-the-cell-is"),
            "the long value whole, and no description after it"
        );
        assert_eq!(
            &rows[2][..30],
            format!("{:<13}{:<17}", "longer-name", "function")
        );
    }

    /// In a narrow column, the descriptions line up where the most of them
    /// fit whole, rather than after the longest value, where none would.
    #[test]
    fn a_narrow_column_lines_up_where_the_most_descriptions_fit() {
        let (ctx, env) = with_module();
        let width = |src: &str| match run(src, &env, &ctx) {
            LispExp::Number(n) => n as usize,
            other => panic!("a number, not {other:?}"),
        };
        assert_eq!(
            width(
                r#"(completion--value-width
                     (list (cons "buffer-get" "function") (cons "buffer-role" "function")
                           (cons "buffer-file-name" "function")
                           (cons "buffer-modified-tick" "function"))
                     25)"#
            ),
            11,
            "after buffer-role, where two fit, not buffer-modified-tick, where none would"
        );
        assert_eq!(
            width(r#"(completion--value-width (list "a" "abcd" "ab") 25)"#),
            4,
            "with no descriptions, after the longest value"
        );
    }

    #[test]
    fn wide_and_combining_characters_change_offsets_but_not_columns() {
        let (ctx, env) = with_module();
        run(
            r#"(setq completion-window-height 2)
               (completion--present
                 (list (cons "日本" "名前") "beta" "gamma"
                       (cons "é" "accent") "next" "😀" "other")
                 (lambda (v) (setq *test-answer* v)))"#,
            &env,
            &ctx,
        );
        let shown = strip(&env, &ctx);
        for (row, next, description) in [(0, "beta", "名前"), (1, "next", "accent")] {
            let line = shown.lines().nth(row).unwrap();
            let columns = |s: &str| crate::ui::width::cells(s);
            assert_eq!(columns(line), W);
            assert_eq!(columns(line.split_once(next).unwrap().0), 20);
            assert_eq!(columns(line.split_once(description).unwrap().0), 6);
            let start = shown.split_once(description).unwrap().0.chars().count();
            let end = start + description.chars().count();
            let annotated = |pos| {
                !run(
                    &format!(
                        r#"(with-current-buffer "*Completions*"
                             (lambda () (overlays-at {pos})))"#
                    ),
                    &env,
                    &ctx,
                )
                .is_nil()
            };
            assert!(!annotated(start - 1) && annotated(start));
            assert!(annotated(end - 1) && !annotated(end));
        }
        for expected in ["日本", "beta", "gamma", "e\u{301}", "next", "😀", "other"] {
            assert_eq!(selected(&env, &ctx), expected);
            press_ctrl(&ctx, &env, KeyCode::Char('n'));
        }
        assert_eq!(selected(&env, &ctx), "日本");
        press_ctrl(&ctx, &env, KeyCode::Char('p'));
        assert_eq!(selected(&env, &ctx), "other");
    }

    #[test]
    fn truncation_keeps_whole_cells_and_the_value_chosen_is_uncut() {
        let (ctx, env) = with_module();
        for (text, width, expected) in [
            ("日本語", 4, "日…"),
            ("日本語", 1, "…"),
            ("日本語", 0, ""),
            ("e\u{301}xx", 2, "e\u{301}…"),
            ("日本", 4, "日本"),
        ] {
            let shown = run(
                &format!(r#"(completion--fit "{text}" {width})"#),
                &env,
                &ctx,
            );
            assert_eq!(text_of(&shown), expected);
        }
        let cell = run(
            r#"(car (completion--cell (cons "a" "日本語名") 8 1))"#,
            &env,
            &ctx,
        );
        assert_eq!(text_of(&cell), "a  日…  ");
        let name = "日本語日本語日本語日本語";
        prompt_offering(&[name, "abc"], &env, &ctx);
        press(&ctx, &env, KeyCode::Tab);
        assert_eq!(selected(&env, &ctx), "日本語日本語日本語…");
        press(&ctx, &env, KeyCode::Enter);
        assert_eq!(minibuffer_text(&env, &ctx), name);
    }

    /// A description is drawn in `completion-annotation', and the value
    /// beside it is not.
    #[test]
    fn a_description_is_drawn_in_the_annotation_face() {
        let (ctx, env) = with_module();
        run(
            r#"(completion--present (list (cons "point" "a position") "mark")
                                    (lambda (v) (setq *test-answer* v)))"#,
            &env,
            &ctx,
        );
        let face_at = |position: usize| {
            run(
                &format!(
                    r#"(with-current-buffer "*Completions*"
                         (lambda () (mapcar (lambda (o) (symbol-name (overlay-face o)))
                                            (overlays-at {position}))))"#
                ),
                &env,
                &ctx,
            )
            .iter()
            .map(|face| text_of(&face))
            .collect::<Vec<_>>()
        };

        assert!(face_at(0).is_empty(), "the value: {:?}", face_at(0));
        assert_eq!(face_at(7), vec!["completion-annotation".to_string()]);
        assert!(
            face_at(17).is_empty(),
            "past the description: {:?}",
            face_at(17)
        );
    }

    /// "No matches" is not a candidate, and is drawn as a description is.
    #[test]
    fn no_matches_is_drawn_in_the_annotation_face() {
        let (ctx, env) = with_module();
        prompt_filtering(&["alpha", "beta"], &env, &ctx);
        press(&ctx, &env, KeyCode::Tab);
        for c in "zzz".chars() {
            press(&ctx, &env, KeyCode::Char(c));
        }

        assert!(strip(&env, &ctx).starts_with("No matches"));
        let faces: Vec<String> = run(
            r#"(with-current-buffer "*Completions*"
                 (lambda () (mapcar (lambda (o) (symbol-name (overlay-face o)))
                                    (overlays-at 0))))"#,
            &env,
            &ctx,
        )
        .iter()
        .map(|face| text_of(&face))
        .collect();
        assert_eq!(faces, vec!["completion-annotation".to_string()]);
    }

    // ---------------- moving and choosing ----------------

    #[test]
    fn the_first_candidate_is_selected_when_the_strip_opens() {
        let (ctx, env) = with_module();
        prompt_offering(&["alpha", "beta"], &env, &ctx);
        press(&ctx, &env, KeyCode::Tab);

        assert_eq!(selected(&env, &ctx), "alpha");
    }

    #[test]
    fn n_and_p_walk_the_candidates_and_wrap_round() {
        let (ctx, env) = with_module();
        prompt_offering(&["alpha", "beta", "gamma"], &env, &ctx);
        press(&ctx, &env, KeyCode::Tab);

        press_ctrl(&ctx, &env, KeyCode::Char('n'));
        assert_eq!(selected(&env, &ctx), "beta");
        press_ctrl(&ctx, &env, KeyCode::Char('n'));
        assert_eq!(selected(&env, &ctx), "gamma");
        press_ctrl(&ctx, &env, KeyCode::Char('n'));
        assert_eq!(selected(&env, &ctx), "alpha", "past the end is the start");
        press_ctrl(&ctx, &env, KeyCode::Char('p'));
        assert_eq!(selected(&env, &ctx), "gamma", "and back the other way");
    }

    /// Only the value is highlighted, not the description beside it: the
    /// highlight says what pressing Return would give you.
    #[test]
    fn the_highlight_covers_the_value_and_not_its_description() {
        let (ctx, env) = with_module();
        run(
            r#"(completion--present (list (cons "point" "a position") "mark")
                                    (lambda (v) (setq *test-answer* v)))"#,
            &env,
            &ctx,
        );

        assert_eq!(selected(&env, &ctx), "point");
    }

    #[test]
    fn return_takes_the_selected_candidate_into_the_prompt() {
        let (ctx, env) = with_module();
        prompt_offering(&["alpha", "beta", "gamma"], &env, &ctx);
        press(&ctx, &env, KeyCode::Tab);
        press_ctrl(&ctx, &env, KeyCode::Char('n'));

        press(&ctx, &env, KeyCode::Enter);

        assert_eq!(minibuffer_text(&env, &ctx), "beta");
        assert_eq!(windows(&ctx), 1, "and the strip is gone");
    }

    /// Return chooses a candidate; it does not also confirm the prompt. The
    /// user may still edit what was completed, and it takes a second Return to
    /// finish -- which is what makes completing a step rather than a decision.
    #[test]
    fn return_chooses_a_candidate_without_confirming_the_prompt() {
        let (ctx, env) = with_module();
        prompt_offering(&["alpha", "beta"], &env, &ctx);
        press(&ctx, &env, KeyCode::Tab);

        press(&ctx, &env, KeyCode::Enter);

        assert_eq!(run("*test-answer*", &env, &ctx), LispExp::nil());
        assert_eq!(ctx.get_current_buffer_name(), "*Minibuffer*");

        press(&ctx, &env, KeyCode::Enter);
        assert_eq!(
            run("*test-answer*", &env, &ctx),
            LispExp::string("alpha".into()),
            "the second Return is the one that answers"
        );
    }

    #[test]
    fn escape_puts_the_strip_away_and_leaves_the_prompt_alone() {
        let (ctx, env) = with_module();
        prompt_offering(&["alpha", "beta"], &env, &ctx);
        run(r#"(self-insert "x")"#, &env, &ctx);
        press(&ctx, &env, KeyCode::Tab);

        press(&ctx, &env, KeyCode::Esc);

        assert_eq!(windows(&ctx), 1);
        assert_eq!(
            minibuffer_text(&env, &ctx),
            "x",
            "what was typed is still there"
        );
        assert_eq!(
            ctx.get_current_buffer_name(),
            "*Minibuffer*",
            "and the prompt is still open"
        );
    }

    /// Escape while the strip is up dismisses the strip, not the prompt. The
    /// transient map is consulted first, which is what puts it in front of the
    /// minibuffer's own Escape.
    #[test]
    fn escape_does_not_reach_the_prompt_underneath() {
        let (ctx, env) = with_module();
        prompt_offering(&["alpha", "beta"], &env, &ctx);
        press(&ctx, &env, KeyCode::Tab);

        press(&ctx, &env, KeyCode::Esc);
        assert!(ctx.has_buffer("*Minibuffer*"), "still prompting");

        press(&ctx, &env, KeyCode::Esc);
        assert!(
            !ctx.has_buffer("*Minibuffer*"),
            "the second Escape is the one the prompt sees"
        );
    }

    /// A key the strip does not bind reaches the prompt, and the strip stays:
    /// neither `Refuse` nor `Release` would allow both.
    #[test]
    fn a_key_the_strip_does_not_bind_reaches_the_prompt_and_leaves_the_strip_up() {
        let (ctx, env) = with_module();
        prompt_offering(&["alpha", "beta"], &env, &ctx);
        press(&ctx, &env, KeyCode::Tab);

        press(&ctx, &env, KeyCode::Char('z'));

        assert_eq!(windows(&ctx), 2, "the strip is still up");
        assert_eq!(minibuffer_text(&env, &ctx), "z", "and z was typed");
    }

    #[test]
    fn c_g_abandons_the_strip_like_escape() {
        let (ctx, env) = with_module();
        prompt_offering(&["alpha", "beta"], &env, &ctx);
        press(&ctx, &env, KeyCode::Tab);

        ctx.handle_key_event(
            KeyEvent {
                code: KeyCode::Char('g'),
                modifiers: KeyModifiers {
                    ctrl: true,
                    ..Default::default()
                },
            },
            &env,
        );

        assert_eq!(windows(&ctx), 1);
        assert!(ctx.has_buffer("*Minibuffer*"));
    }

    /// As in Emacs: the first `C-g` takes the strip down, the second the
    /// question.
    #[test]
    fn a_second_c_g_closes_the_prompt_the_first_left_open() {
        let (ctx, env) = with_module();
        prompt_offering(&["alpha", "beta"], &env, &ctx);
        press(&ctx, &env, KeyCode::Tab);
        let c_g = KeyEvent {
            code: KeyCode::Char('g'),
            modifiers: KeyModifiers {
                ctrl: true,
                ..Default::default()
            },
        };

        ctx.handle_key_event(c_g.clone(), &env);
        assert!(
            ctx.has_buffer("*Minibuffer*"),
            "the first leaves the prompt"
        );
        ctx.handle_key_event(c_g, &env);
        assert!(!ctx.has_buffer("*Minibuffer*"), "the second closes it");
    }

    // ---------------- the cases that are not a choice ----------------

    /// One candidate is not a question. Opening a window to ask it reads as the
    /// editor not knowing what it is doing.
    #[test]
    fn a_single_candidate_is_taken_without_opening_anything() {
        let (ctx, env) = with_module();
        prompt_offering(&["only-one"], &env, &ctx);

        press(&ctx, &env, KeyCode::Tab);

        assert_eq!(windows(&ctx), 1);
        assert_eq!(minibuffer_text(&env, &ctx), "only-one");
    }

    #[test]
    fn no_candidates_says_so_rather_than_opening_an_empty_strip() {
        let (ctx, env) = with_module();
        prompt_offering(&[], &env, &ctx);

        press(&ctx, &env, KeyCode::Tab);

        assert_eq!(windows(&ctx), 1);
        assert_eq!(ctx.get_echo_message(), "No completions");
    }

    // ---------------- more candidates than fit ----------------

    /// The strip is never focused, and only a focused window scrolls to follow
    /// its cursor -- so the strip is re-rendered around the selection instead.
    /// Walking past the bottom has to bring the next page into view.
    #[test]
    fn walking_past_the_end_of_a_page_shows_the_next_one() {
        let (ctx, env) = with_module();
        run(
            "(setq completion-window-height 2)(setq completion-columns 2)",
            &env,
            &ctx,
        );
        // Four to a page, so the fifth is on the second page.
        let names: Vec<String> = (0..6).map(|n| format!("item{n}")).collect();
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        prompt_offering(&refs, &env, &ctx);
        press(&ctx, &env, KeyCode::Tab);
        assert!(strip(&env, &ctx).contains("item0"));
        assert!(!strip(&env, &ctx).contains("item4"), "not yet");

        for _ in 0..4 {
            press_ctrl(&ctx, &env, KeyCode::Char('n'));
        }

        assert!(
            strip(&env, &ctx).contains("item4"),
            "{:?}",
            strip(&env, &ctx)
        );
        assert!(!strip(&env, &ctx).contains("item0"), "the page turned");
        assert_eq!(selected(&env, &ctx), "item4");
    }

    /// `C-v` and `M-v` scroll the strip a page at a time, wrapping round, with
    /// the focus in the prompt, whose own scroll would do nothing.
    #[test]
    fn c_v_and_m_v_turn_the_strip_a_page_at_a_time() {
        let (ctx, env) = with_module();
        run(
            "(setq completion-window-height 2)(setq completion-columns 2)",
            &env,
            &ctx,
        );
        // Four to a page: three pages, the last holding item8 alone.
        let names: Vec<String> = (0..9).map(|n| format!("item{n}")).collect();
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        prompt_offering(&refs, &env, &ctx);
        press(&ctx, &env, KeyCode::Tab);
        press_ctrl(&ctx, &env, KeyCode::Char('n'));
        assert_eq!(selected(&env, &ctx), "item1");

        press_ctrl(&ctx, &env, KeyCode::Char('v'));
        assert_eq!(selected(&env, &ctx), "item4");
        assert!(!strip(&env, &ctx).contains("item0"), "the page turned");
        press_ctrl(&ctx, &env, KeyCode::Char('v'));
        assert_eq!(selected(&env, &ctx), "item8");
        press_ctrl(&ctx, &env, KeyCode::Char('v'));
        assert_eq!(
            selected(&env, &ctx),
            "item0",
            "past the last page is the first"
        );

        let meta_v = KeyEvent {
            code: KeyCode::Char('v'),
            modifiers: KeyModifiers {
                alt: true,
                ..Default::default()
            },
        };
        ctx.handle_key_event(meta_v.clone(), &env);
        assert_eq!(
            selected(&env, &ctx),
            "item8",
            "before the first is the last"
        );
        assert!(
            strip(&env, &ctx).contains("item8"),
            "{:?}",
            strip(&env, &ctx)
        );
        ctx.handle_key_event(meta_v, &env);
        assert_eq!(selected(&env, &ctx), "item4");

        press(&ctx, &env, KeyCode::PageDown);
        assert_eq!(selected(&env, &ctx), "item8");
        press(&ctx, &env, KeyCode::PageUp);
        assert_eq!(selected(&env, &ctx), "item4");

        // The prompt is left as it was: only the page moved.
        assert_eq!(minibuffer_text(&env, &ctx), "");
        press(&ctx, &env, KeyCode::Enter);
        assert_eq!(minibuffer_text(&env, &ctx), "item4");
    }

    /// With every candidate on one page, paging keeps to it.
    #[test]
    fn paging_a_strip_of_one_page_selects_its_first_candidate() {
        let (ctx, env) = with_module();
        prompt_offering(&["alpha", "beta", "gamma"], &env, &ctx);
        press(&ctx, &env, KeyCode::Tab);
        press_ctrl(&ctx, &env, KeyCode::Char('n'));

        press_ctrl(&ctx, &env, KeyCode::Char('v'));
        assert_eq!(selected(&env, &ctx), "alpha");
        assert!(strip(&env, &ctx).contains("gamma"));
    }

    /// Every cell is padded, past the end of the list too: positions are
    /// computed, not searched for.
    #[test]
    fn every_row_is_the_same_length_even_when_the_candidates_run_out() {
        let (ctx, env) = with_module();
        run("(setq completion-columns 3)", &env, &ctx);
        prompt_offering(&["alpha", "beta"], &env, &ctx);
        press(&ctx, &env, KeyCode::Tab);

        let shown = strip(&env, &ctx);
        let lengths: Vec<usize> = shown.lines().map(str::len).collect();
        assert!(
            lengths.windows(2).all(|pair| pair[0] == pair[1]),
            "rows differ in length: {lengths:?}"
        );
    }

    /// A candidate longer than its column is cut rather than wrapped: wrapping
    /// would put one candidate in two cells and make every position after it
    /// wrong.
    #[test]
    fn a_candidate_too_wide_for_its_column_is_truncated() {
        let (ctx, env) = with_module();
        run("(setq completion-columns 3)", &env, &ctx);
        let long = "x".repeat(200);
        prompt_offering(&[&long, "short"], &env, &ctx);
        press(&ctx, &env, KeyCode::Tab);

        let shown = strip(&env, &ctx);
        let first = shown.lines().next().expect("a row");
        assert_eq!(first.chars().count(), W, "the row is still one frame wide");
        assert!(first.contains("x…"), "cut short, and saying so: {first:?}");
        assert!(
            first.contains("short"),
            "and the next cell is where it should be"
        );
    }

    // ---------------- what the module leaves behind ----------------

    #[test]
    fn choosing_clears_the_state_so_a_later_answer_cannot_be_delivered_late() {
        let (ctx, env) = with_module();
        prompt_offering(&["alpha", "beta"], &env, &ctx);
        press(&ctx, &env, KeyCode::Tab);
        press(&ctx, &env, KeyCode::Enter);

        assert_eq!(run("*completion--items*", &env, &ctx), LispExp::nil());
        assert_eq!(run("*completion--window*", &env, &ctx), LispExp::nil());
        assert_eq!(run("*completion--on-choose*", &env, &ctx), LispExp::nil());
    }

    /// The strip is closed before the value is handed on, which may open
    /// another strip.
    #[test]
    fn the_strip_is_gone_before_the_chosen_value_is_handed_on() {
        let (ctx, env) = with_module();
        run(
            r#"(progn (setq *windows-when-called* nil)
                      (setq *items-when-called* nil)
                      (completion--present (list "alpha" "beta")
                        (lambda (v)
                          (setq *windows-when-called* (count-windows))
                          (setq *items-when-called* *completion--items*))))"#,
            &env,
            &ctx,
        );

        press(&ctx, &env, KeyCode::Enter);

        assert_eq!(
            run("*windows-when-called*", &env, &ctx),
            LispExp::number(1.0),
            "the strip was already closed when the callback ran"
        );
        assert_eq!(
            run("*items-when-called*", &env, &ctx),
            LispExp::nil(),
            "and its state was already cleared"
        );
    }

    /// The case that ordering is for: choosing one candidate starts another
    /// completion, and exactly one strip must be left standing.
    #[test]
    fn a_completion_started_from_a_choice_leaves_one_strip_not_two() {
        let (ctx, env) = with_module();
        run(
            r#"(progn (setq *test-answer* nil)
                      (completion--present (list "first" "second")
                        (lambda (v)
                          (completion--present (list "inner-a" "inner-b")
                                               (lambda (w) (setq *test-answer* w))))))"#,
            &env,
            &ctx,
        );
        assert_eq!(windows(&ctx), 2);

        press(&ctx, &env, KeyCode::Enter);

        assert_eq!(windows(&ctx), 2, "the second strip, and only it");
        assert!(strip(&env, &ctx).contains("inner-a"));
        press(&ctx, &env, KeyCode::Enter);
        assert_eq!(
            run("*test-answer*", &env, &ctx),
            LispExp::string("inner-a".into()),
            "and the second one still answers"
        );
        assert_eq!(windows(&ctx), 1);
    }

    /// Twice in a row, which is what a user does: complete, edit, complete
    /// again. The second must not find the first one's window still open.
    #[test]
    fn a_second_completion_opens_exactly_one_strip() {
        let (ctx, env) = with_module();
        prompt_offering(&["alpha", "beta"], &env, &ctx);

        press(&ctx, &env, KeyCode::Tab);
        press(&ctx, &env, KeyCode::Esc);
        press(&ctx, &env, KeyCode::Tab);

        assert_eq!(windows(&ctx), 2);
    }

    /// The keyboard is not left captured by a window that is no longer there.
    #[test]
    fn abandoning_the_strip_gives_the_keyboard_back() {
        let (ctx, env) = with_module();
        prompt_offering(&["alpha", "beta"], &env, &ctx);
        press(&ctx, &env, KeyCode::Tab);
        press(&ctx, &env, KeyCode::Esc);

        press(&ctx, &env, KeyCode::Char('z'));

        assert_eq!(
            minibuffer_text(&env, &ctx),
            "z",
            "typing reaches the prompt again"
        );
    }

    // ---------------- the prompt and the strip share the frame ----------------

    /// The prompt is not where the strip goes, at several sizes of frame.
    #[test]
    fn on_a_frame_with_room_the_prompt_and_the_strip_do_not_overlap() {
        for (width, height) in [(80, 24), (100, 40), (60, 20)] {
            let (ctx, env) = with_module();
            prompt_offering(&["alpha", "beta", "gamma"], &env, &ctx);
            press(&ctx, &env, KeyCode::Tab);

            let frame = ctx.snapshot(&env, width, height);
            let overlap = shared_rows(&frame);
            assert!(
                overlap.is_empty(),
                "at {width}x{height} the prompt and the strip share rows {overlap:?}"
            );
        }
    }

    /// On a frame too small for both they overlap, and the prompt, a float,
    /// is drawn on top.
    #[test]
    fn on_a_frame_too_small_for_both_the_prompt_is_drawn_over_the_strip() {
        let (ctx, env) = with_floating_prompt();
        prompt_offering(&["alpha", "beta", "gamma"], &env, &ctx);
        press(&ctx, &env, KeyCode::Tab);

        // Wide enough for the strip's keys to be one row of the echo area.
        let frame = ctx.snapshot(&env, 80, 12);
        assert!(
            !shared_rows(&frame).is_empty(),
            "this size is chosen because they *do* collide; if they no longer \
             do, this test is measuring nothing"
        );

        let position = |name: &str| {
            frame
                .views
                .iter()
                .position(|view| view.buffer_name == name)
                .unwrap_or_else(|| panic!("{name} is on screen"))
        };
        assert!(
            position("*Minibuffer*") > position("*Completions*"),
            "the prompt is drawn later, so it is the one that is legible"
        );
    }

    /// Rows covered by both the prompt and the completion strip.
    fn shared_rows(frame: &crate::ui::FrameSnapshot) -> Vec<isize> {
        let rect_of = |name: &str| {
            frame
                .views
                .iter()
                .find(|view| view.buffer_name == name)
                .map(|view| view.rect)
                .unwrap_or_else(|| panic!("{name} is on screen"))
        };
        let prompt = rect_of("*Minibuffer*");
        let strip = rect_of("*Completions*");
        let rows = |rect: &crate::ui::Rect| rect.y..(rect.y + rect.height as isize);
        rows(&prompt)
            .filter(|row| rows(&strip).contains(row))
            .collect()
    }

    #[test]
    fn the_prompt_sits_in_the_middle_of_the_frame() {
        let (ctx, env) = with_floating_prompt();
        prompt_offering(&["alpha"], &env, &ctx);

        let frame = ctx.snapshot(&env, W, H);
        let prompt = frame
            .views
            .iter()
            .find(|view| view.buffer_name == "*Minibuffer*")
            .expect("the prompt is on screen");

        let left = prompt.rect.x;
        let right = W as isize - (prompt.rect.x + prompt.rect.width as isize);
        assert!(
            (left - right).abs() <= 1,
            "margins differ: {left} left, {right} right"
        );
        let above = prompt.rect.y;
        // The echo area owns the bottom row, so the space centred in is one
        // shorter than the frame.
        let below = (H - 1) as isize - (prompt.rect.y + prompt.rect.height as isize);
        assert!(
            (above - below).abs() <= 1,
            "margins differ: {above} above, {below} below"
        );
    }

    #[test]
    fn the_prompt_is_the_size_the_variables_ask_for() {
        let (ctx, env) = with_floating_prompt();
        run(
            "(setq minibuffer-width 30)(setq minibuffer-height 5)",
            &env,
            &ctx,
        );
        prompt_offering(&["alpha"], &env, &ctx);

        let frame = ctx.snapshot(&env, W, H);
        let prompt = frame
            .views
            .iter()
            .find(|view| view.buffer_name == "*Minibuffer*")
            .expect("the prompt is on screen");

        assert_eq!(prompt.rect.width, 30);
        assert_eq!(prompt.rect.height, 5);
    }

    /// A prompt must always be openable -- it is how `M-x` works, and how you
    /// would run the command that fixed the setting -- so a size the terminal
    /// cannot hold is clamped rather than refused.
    #[test]
    fn a_prompt_larger_than_the_frame_is_cut_down_to_fit() {
        let (ctx, env) = with_floating_prompt();
        run(
            "(setq minibuffer-width 9999)(setq minibuffer-height 9999)",
            &env,
            &ctx,
        );
        prompt_offering(&["alpha"], &env, &ctx);

        let frame = ctx.snapshot(&env, W, H);
        let prompt = frame
            .views
            .iter()
            .find(|view| view.buffer_name == "*Minibuffer*")
            .expect("the prompt is still openable");

        assert!(prompt.rect.x >= 0);
        assert!(prompt.rect.y >= 0);
        assert!(
            prompt.rect.x + prompt.rect.width as isize <= W as isize,
            "{:?}",
            prompt.rect
        );
        assert!(
            prompt.rect.y + prompt.rect.height as isize <= H as isize,
            "{:?}",
            prompt.rect
        );
    }

    /// A nonsense size falls back to the default, not merely to something
    /// legal: the prompt stays usable.
    #[test]
    fn a_nonsense_size_falls_back_to_the_default() {
        for (setting, width, height) in [
            (r#"(setq minibuffer-width nil)"#, None, None),
            (r#"(setq minibuffer-width "wide")"#, None, None),
            (r#"(setq minibuffer-width 0)"#, None, None),
            (r#"(setq minibuffer-height -4)"#, None, None),
            // A good value beside a bad one is still honoured: they fall back
            // one at a time, not together.
            (
                r#"(setq minibuffer-width 30)(setq minibuffer-height nil)"#,
                Some(30),
                None,
            ),
        ] {
            let (ctx, env) = with_floating_prompt();
            // Wide enough that the default is not clamped, so what is measured
            // is the fallback and not the frame.
            run("(setq frame-width 100)", &env, &ctx);
            run(setting, &env, &ctx);
            prompt_offering(&["alpha"], &env, &ctx);

            let frame = ctx.snapshot(&env, 100, H);
            let prompt = frame
                .views
                .iter()
                .find(|view| view.buffer_name == "*Minibuffer*")
                .unwrap_or_else(|| panic!("still openable after {setting}"));

            let expected_width = width.unwrap_or(60);
            let expected_height = height.unwrap_or(3);
            assert_eq!(prompt.rect.width, expected_width, "width after {setting}");
            assert_eq!(
                prompt.rect.height, expected_height,
                "height after {setting}"
            );
        }
    }

    /// A prompt is centred above the echo area, not in the whole frame.
    #[test]
    fn a_prompt_as_tall_as_the_frame_still_leaves_the_echo_row_clear() {
        let (ctx, env) = with_floating_prompt();
        run(&format!("(setq minibuffer-height {H})"), &env, &ctx);
        prompt_offering(&["alpha"], &env, &ctx);

        let frame = ctx.snapshot(&env, W, H);
        let prompt = frame
            .views
            .iter()
            .find(|view| view.buffer_name == "*Minibuffer*")
            .expect("the prompt is on screen");

        let echo_row = (H - 1) as isize;
        assert!(
            prompt.rect.y + prompt.rect.height as isize <= echo_row,
            "the prompt at {:?} reaches the echo row {echo_row}",
            prompt.rect
        );
    }

    /// The module declares both, so a configuration adjusts a value that
    /// already exists rather than bringing the setting into being.
    #[test]
    fn the_module_sets_the_sizes_without_anyone_configuring_them() {
        let (ctx, env) = with_module();

        assert_eq!(run("minibuffer-width", &env, &ctx), LispExp::number(60.0));
        assert_eq!(run("minibuffer-height", &env, &ctx), LispExp::number(3.0));
    }

    /// Set before the module is loaded, a size is kept: `defvar` leaves a
    /// variable that has a value as it is.
    #[test]
    fn a_size_set_before_the_module_is_loaded_is_kept() {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        run("(setq minibuffer-width 40)", &env, &ctx);
        for source in [
            include_str!("../../lisp/base/debug.lisp"),
            include_str!("../../lisp/base/minibuffer.lisp"),
        ] {
            eval_str(source, &env, &ctx).expect("loading the shipped lisp");
        }
        assert_eq!(run("minibuffer-width", &env, &ctx), LispExp::number(40.0));
        assert_eq!(run("minibuffer-height", &env, &ctx), LispExp::number(3.0));
    }

    /// `C-x o` until the strip has the focus, as it binds in the global map.
    fn focus_strip(ctx: &Ctx, env: &Arc<Env<Ctx>>) {
        run(r#"(define-key nil "C-x o" 'other-window)"#, env, ctx);
        for _ in 0..4 {
            if ctx.get_current_buffer_name() == "*Completions*" {
                break;
            }
            press_ctrl(ctx, env, KeyCode::Char('x'));
            press(ctx, env, KeyCode::Char('o'));
        }
        assert_eq!(ctx.get_current_buffer_name(), "*Completions*");
        assert_eq!(
            text_of(&run(
                r#"(if (equal (selected-window) *completion--window*) "strip" "elsewhere")"#,
                env,
                ctx
            )),
            "strip"
        );
    }

    /// `C-x o` reaches the strip, its keys work there, and Return gives the
    /// choice to the prompt and the focus back to it.
    #[test]
    fn the_strip_can_be_focused_and_chosen_from() {
        for (floating, (ctx, env)) in [(false, with_module()), (true, with_floating_prompt())] {
            prompt_offering(&["alpha", "beta", "gamma"], &env, &ctx);
            let prompt = ctx.get_focused_window_id();
            press(&ctx, &env, KeyCode::Tab);
            focus_strip(&ctx, &env);

            press_ctrl(&ctx, &env, KeyCode::Char('n'));
            assert_eq!(selected(&env, &ctx), "beta", "floating {floating}");
            press(&ctx, &env, KeyCode::Enter);

            assert_eq!(ctx.get_focused_window_id(), prompt, "floating {floating}");
            assert_eq!(ctx.get_current_buffer_name(), "*Minibuffer*");
            assert_eq!(minibuffer_text(&env, &ctx), "beta", "floating {floating}");
            assert_eq!(
                text_of(&run(
                    r#"(if *completion--window* "open" "closed")"#,
                    &env,
                    &ctx
                )),
                "closed"
            );
        }
    }

    /// Escape from inside the strip closes it and gives the focus back to the
    /// prompt, not to whichever window comes first.
    #[test]
    fn abandoning_a_focused_strip_gives_the_focus_back_to_the_prompt() {
        for (floating, (ctx, env)) in [(false, with_module()), (true, with_floating_prompt())] {
            prompt_offering(&["alpha", "beta"], &env, &ctx);
            let prompt = ctx.get_focused_window_id();
            press(&ctx, &env, KeyCode::Tab);
            focus_strip(&ctx, &env);

            press(&ctx, &env, KeyCode::Esc);

            assert_eq!(ctx.get_focused_window_id(), prompt, "floating {floating}");
            assert_eq!(ctx.get_current_buffer_name(), "*Minibuffer*");
            assert_eq!(
                text_of(&run(
                    r#"(if *completion--window* "open" "closed")"#,
                    &env,
                    &ctx
                )),
                "closed"
            );
        }
    }

    /// The strip focused in a buffer's completion is not narrowed by its own
    /// text, and the choice replaces the word in the buffer.
    #[test]
    fn a_focused_strip_completes_in_the_buffer_it_was_opened_for() {
        let (ctx, env) = completing_in_buffer("ab");
        let window = ctx.get_focused_window_id();
        run("(completion-at-point)", &env, &ctx);
        focus_strip(&ctx, &env);
        assert!(
            strip(&env, &ctx).contains("abce"),
            "{:?}",
            strip(&env, &ctx)
        );

        press_ctrl(&ctx, &env, KeyCode::Char('n'));
        press_ctrl(&ctx, &env, KeyCode::Char('v'));
        press_ctrl(&ctx, &env, KeyCode::Char('n'));
        press(&ctx, &env, KeyCode::Enter);

        assert_eq!(scratch(&ctx), "abce");
        assert_eq!(ctx.get_focused_window_id(), window);
        assert_eq!(ctx.get_current_buffer_name(), "*scratch*");
    }

    // ---------------- no strip left without its keys, or keys without it ----------------

    fn strip_state(env: &Arc<Env<Ctx>>, ctx: &Ctx) -> String {
        text_of(&run(
            r#"(if *completion--window* "open" "closed")"#,
            env,
            ctx,
        ))
    }

    fn press_ctrl_x(ctx: &Ctx, env: &Arc<Env<Ctx>>, key: char) {
        press_ctrl(ctx, env, KeyCode::Char('x'));
        press(ctx, env, KeyCode::Char(key));
    }

    /// C-M-i as common-keymaps.lisp binds it, pressed.
    fn press_complete(ctx: &Ctx, env: &Arc<Env<Ctx>>) {
        run(r#"(define-key nil "C-M-i" 'completion-at-point)"#, env, ctx);
        ctx.handle_key_event(
            KeyEvent {
                code: KeyCode::Char('i'),
                modifiers: KeyModifiers {
                    ctrl: true,
                    alt: true,
                    ..Default::default()
                },
            },
            env,
        );
    }

    /// C-M-i with the strip open asks again, in the one strip: no second
    /// window under the first, and closing it leaves none behind.
    #[test]
    fn completing_again_with_the_strip_open_leaves_one_strip() {
        let (ctx, env) = completing_in_buffer("ab");
        for _ in 0..3 {
            press_complete(&ctx, &env);
            assert_eq!(windows(&ctx), 2, "one strip");
            assert_eq!(strip_state(&env, &ctx), "open");
        }

        press(&ctx, &env, KeyCode::Char('e'));
        press_complete(&ctx, &env);
        assert_eq!(scratch(&ctx), "abce", "one candidate left, put in");
        assert_eq!(windows(&ctx), 1, "with no strip left for it");

        let (ctx, env) = completing_in_buffer("ab");
        press_complete(&ctx, &env);
        press_complete(&ctx, &env);
        press(&ctx, &env, KeyCode::Enter);
        assert_eq!(scratch(&ctx), "abcd");
        assert_eq!(windows(&ctx), 1);
    }

    /// C-M-i where nothing matches what has been typed ends the completion
    /// the strip was showing, which could no longer be chosen from.
    #[test]
    fn completing_again_with_nothing_matching_closes_the_strip() {
        let (ctx, env) = completing_in_buffer("ab");
        press_complete(&ctx, &env);
        press(&ctx, &env, KeyCode::Char('q'));
        assert_eq!(strip_state(&env, &ctx), "open", "No matches");

        press_complete(&ctx, &env);

        assert_eq!(strip_state(&env, &ctx), "closed");
        assert_eq!(windows(&ctx), 1);
    }

    /// C-M-i with the focus in the strip does not complete the strip's own
    /// text: it is put away, and the focus goes back to the word.
    #[test]
    fn completing_inside_the_strip_opens_no_strip_for_it() {
        let (ctx, env) = completing_in_buffer("ab");
        let window = ctx.get_focused_window_id();
        press_complete(&ctx, &env);
        focus_strip(&ctx, &env);

        press_complete(&ctx, &env);

        assert_eq!(windows(&ctx), 1);
        assert_eq!(strip_state(&env, &ctx), "closed");
        assert_eq!(ctx.get_focused_window_id(), window);
        assert_eq!(scratch(&ctx), "ab");
    }

    /// Undo has a repeat key, whose map would take the place of the strip's:
    /// the strip stays up with C-n and Return still its own.
    #[test]
    fn undo_with_the_strip_open_leaves_it_its_keys() {
        let (ctx, env) = completing_in_buffer("ab");
        run(
            r#"(define-key nil "C-/" 'undo) (define-repeat-key 'undo "u")"#,
            &env,
            &ctx,
        );
        run("(completion-at-point)", &env, &ctx);
        press(&ctx, &env, KeyCode::Char('e'));

        press_ctrl(&ctx, &env, KeyCode::Char('/'));

        assert_eq!(scratch(&ctx), "ab");
        assert_eq!(strip_state(&env, &ctx), "open");
        press_ctrl(&ctx, &env, KeyCode::Char('n'));
        assert_eq!(selected(&env, &ctx), "abce");
        press(&ctx, &env, KeyCode::Enter);
        assert_eq!(scratch(&ctx), "abce");
    }

    /// C-x o to another window: what the strip completes is out of sight, and
    /// the strip goes, keys and all.
    #[test]
    fn another_window_closes_a_buffers_strip() {
        let (ctx, env) = completing_in_buffer("ab");
        run(
            r#"(define-key nil "C-x o" 'other-window) (define-repeat-key 'other-window "o")"#,
            &env,
            &ctx,
        );
        run("(split-window-below)", &env, &ctx);
        let origin = ctx.get_focused_window_id();
        run("(completion-at-point)", &env, &ctx);
        assert_eq!(windows(&ctx), 3, "the strip opened");

        press_ctrl_x(&ctx, &env, 'o');

        assert_ne!(ctx.get_focused_window_id(), origin);
        assert_eq!(ctx.get_current_buffer_name(), "*scratch*");
        assert_eq!(strip_state(&env, &ctx), "closed");
        assert_eq!(windows(&ctx), 2);
        press(&ctx, &env, KeyCode::Enter);
        assert!(scratch(&ctx).contains('\n'), "got {:?}", scratch(&ctx));
        assert!(!scratch(&ctx).contains("abc"), "got {:?}", scratch(&ctx));
    }

    /// C-e past the end of the word: nothing is being completed, and Return
    /// is a newline again.
    #[test]
    fn moving_past_the_word_closes_the_strip() {
        let (ctx, env) = completing_in_buffer("ab cd");
        run(
            r#"(define-key nil "C-e" 'move-end-of-line) (goto-char 2)"#,
            &env,
            &ctx,
        );
        run("(completion-at-point)", &env, &ctx);
        assert_eq!(windows(&ctx), 2, "the strip opened");

        press_ctrl(&ctx, &env, KeyCode::Char('e'));

        assert_eq!(strip_state(&env, &ctx), "closed");
        assert_eq!(windows(&ctx), 1);
        press(&ctx, &env, KeyCode::Enter);
        assert_eq!(scratch(&ctx), "ab cd\n");
    }

    /// C-x 0 in the strip closes its window under it: the rest comes down
    /// too, the buffer and the keys with it.
    #[test]
    fn deleting_the_strips_window_takes_down_the_rest() {
        let (ctx, env) = completing_in_buffer("ab");
        run(r#"(define-key nil "C-x 0" 'delete-window)"#, &env, &ctx);
        run("(completion-at-point)", &env, &ctx);
        focus_strip(&ctx, &env);

        press_ctrl_x(&ctx, &env, '0');

        assert_eq!(windows(&ctx), 1);
        assert_eq!(ctx.get_current_buffer_name(), "*scratch*");
        assert_eq!(strip_state(&env, &ctx), "closed");
        assert_eq!(
            run(r#"(member "*Completions*" (all-buffer-names))"#, &env, &ctx),
            LispExp::nil()
        );
        press(&ctx, &env, KeyCode::Enter);
        assert_eq!(scratch(&ctx), "ab\n");
    }

    /// A prompt's strip waits for the prompt while the focus is elsewhere, as
    /// in Emacs, but without its keys: Return there is that buffer's. Back at
    /// the prompt, they are the strip's again.
    #[test]
    fn a_prompts_strip_lets_go_of_its_keys_in_another_window() {
        let (ctx, env) = with_module();
        run(r#"(define-key nil "C-x o" 'other-window)"#, &env, &ctx);
        prompt_offering(&["alpha", "beta", "gamma"], &env, &ctx);
        press(&ctx, &env, KeyCode::Tab);
        assert_eq!(strip_state(&env, &ctx), "open");

        for _ in 0..4 {
            if ctx.get_current_buffer_name() == "*scratch*" {
                break;
            }
            press_ctrl_x(&ctx, &env, 'o');
        }
        assert_eq!(ctx.get_current_buffer_name(), "*scratch*");
        assert_eq!(strip_state(&env, &ctx), "open");
        press(&ctx, &env, KeyCode::Enter);
        assert_eq!(scratch(&ctx), "\n");

        for _ in 0..4 {
            if ctx.get_current_buffer_name() == "*Minibuffer*" {
                break;
            }
            press_ctrl_x(&ctx, &env, 'o');
        }
        assert_eq!(ctx.get_current_buffer_name(), "*Minibuffer*");
        press_ctrl(&ctx, &env, KeyCode::Char('n'));
        assert_eq!(selected(&env, &ctx), "beta");
        press(&ctx, &env, KeyCode::Enter);
        assert_eq!(minibuffer_text(&env, &ctx), "beta");
        assert_eq!(strip_state(&env, &ctx), "closed");
    }
    // ---------------- candidates for part of the answer ----------------

    /// A prompt that reads a command line: its name, and after a space an
    /// argument. The name is completed over the whole answer, the argument
    /// from just after the space, as `(START CANDIDATES)` says.
    fn command_line_prompt(env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        run(
            r#"(progn (setq *test-answer* nil)
                      (minibuffer-read "Run:"
                        (lambda (input) (setq *test-answer* input))
                        (lambda (input)
                          (if (string-prefix-p "e " input)
                              (list 2 (fuzzy-filter (substring input 2)
                                                    (list "main.rs" "mod.rs" "lib.rs")))
                              (fuzzy-filter input (list "edit" "exit" "quit"))))
                        nil))"#,
            env,
            ctx,
        );
    }

    fn type_in(text: &str, ctx: &Ctx, env: &Arc<Env<Ctx>>) {
        for c in text.chars() {
            press(ctx, env, KeyCode::Char(c));
        }
    }

    #[test]
    fn without_the_module_tab_cycles_through_the_part_the_candidates_replace() {
        let (ctx, env) = plain();
        command_line_prompt(&env, &ctx);
        type_in("e m", &ctx, &env);

        press(&ctx, &env, KeyCode::Tab);
        assert_eq!(minibuffer_text(&env, &ctx), "e main.rs");
        press(&ctx, &env, KeyCode::Tab);
        assert_eq!(minibuffer_text(&env, &ctx), "e mod.rs");
        press(&ctx, &env, KeyCode::Tab);
        assert_eq!(minibuffer_text(&env, &ctx), "e main.rs", "and wraps round");
    }

    #[test]
    fn without_the_module_a_described_candidate_puts_in_its_value() {
        let (ctx, env) = plain();
        run(
            r#"(minibuffer-read "Pick:" (lambda (input) nil)
                 (lambda (input) (list (cons "alpha" "first") (cons "beta" "second")))
                 nil)"#,
            &env,
            &ctx,
        );

        press(&ctx, &env, KeyCode::Tab);
        assert_eq!(minibuffer_text(&env, &ctx), "alpha");
        press(&ctx, &env, KeyCode::Tab);
        assert_eq!(minibuffer_text(&env, &ctx), "beta");
    }

    #[test]
    fn the_strip_shows_only_the_part_the_candidates_replace() {
        let (ctx, env) = with_module();
        command_line_prompt(&env, &ctx);
        type_in("e ", &ctx, &env);

        press(&ctx, &env, KeyCode::Tab);

        let shown = strip(&env, &ctx);
        assert!(shown.contains("main.rs"), "{shown:?}");
        assert!(
            !shown.contains("e main.rs"),
            "the name is not repeated: {shown:?}"
        );
        assert_eq!(selected(&env, &ctx), "main.rs");
    }

    #[test]
    fn choosing_from_the_strip_keeps_what_comes_before_the_part() {
        let (ctx, env) = with_module();
        command_line_prompt(&env, &ctx);
        type_in("e ", &ctx, &env);
        press(&ctx, &env, KeyCode::Tab);
        press_ctrl(&ctx, &env, KeyCode::Char('n'));

        press(&ctx, &env, KeyCode::Enter);

        assert_eq!(minibuffer_text(&env, &ctx), "e mod.rs");
        press(&ctx, &env, KeyCode::Enter);
        assert_eq!(
            run("*test-answer*", &env, &ctx),
            LispExp::string("e mod.rs".into())
        );
    }

    #[test]
    fn a_single_candidate_for_part_of_the_answer_is_taken_there() {
        let (ctx, env) = with_module();
        command_line_prompt(&env, &ctx);
        type_in("e li", &ctx, &env);

        press(&ctx, &env, KeyCode::Tab);

        assert_eq!(minibuffer_text(&env, &ctx), "e lib.rs");
        assert_eq!(windows(&ctx), 1, "no strip for one candidate");
    }

    /// Typing the space moves what is being completed from the name to the
    /// argument: the strip asks again, and its candidates go after the space.
    #[test]
    fn typing_can_move_where_the_candidates_go() {
        let (ctx, env) = with_module();
        command_line_prompt(&env, &ctx);
        type_in("e", &ctx, &env);
        press(&ctx, &env, KeyCode::Tab);
        assert!(strip(&env, &ctx).contains("edit"));

        type_in(" ", &ctx, &env);
        let shown = strip(&env, &ctx);
        assert!(shown.contains("main.rs"), "{shown:?}");
        assert!(!shown.contains("edit"), "{shown:?}");

        press(&ctx, &env, KeyCode::Enter);
        assert_eq!(minibuffer_text(&env, &ctx), "e main.rs");
    }

    /// Where the candidates go is kept with them: back where the name was
    /// being completed, a choice replaces the whole answer again, and is not
    /// put after the place the argument's candidates went.
    #[test]
    fn going_back_puts_the_candidates_back_over_the_whole_answer() {
        let (ctx, env) = with_module();
        command_line_prompt(&env, &ctx);
        type_in("e", &ctx, &env);
        press(&ctx, &env, KeyCode::Tab);
        type_in(" ", &ctx, &env);
        press(&ctx, &env, KeyCode::Esc);
        press(&ctx, &env, KeyCode::Backspace);
        assert_eq!(minibuffer_text(&env, &ctx), "e");

        press(&ctx, &env, KeyCode::Tab);
        press(&ctx, &env, KeyCode::Enter);

        assert_eq!(minibuffer_text(&env, &ctx), "edit");
    }

    #[test]
    fn minibuffer_candidates_says_what_the_prompt_offers_and_where() {
        let (ctx, env) = plain();
        command_line_prompt(&env, &ctx);
        type_in("e m", &ctx, &env);

        let offered = run("(minibuffer-candidates)", &env, &ctx);
        assert_eq!(
            offered
                .iter()
                .map(|item| text_of(&item))
                .collect::<Vec<_>>(),
            vec!["main.rs".to_string(), "mod.rs".to_string()]
        );
        assert_eq!(
            run("*minibuffer-completion-start*", &env, &ctx),
            LispExp::number(2.0)
        );

        run(r#"(minibuffer-candidates "ex")"#, &env, &ctx);
        assert_eq!(
            run("*minibuffer-completion-start*", &env, &ctx),
            LispExp::number(0.0),
            "a plain list replaces the whole answer"
        );
    }

    #[test]
    fn a_start_past_the_end_of_the_answer_is_its_end() {
        let (ctx, env) = plain();
        run(
            r#"(minibuffer-read "Pick:" (lambda (input) nil)
                 (lambda (input) (list 99 (list "tail")))
                 nil)"#,
            &env,
            &ctx,
        );
        type_in("ab", &ctx, &env);

        press(&ctx, &env, KeyCode::Tab);

        assert_eq!(minibuffer_text(&env, &ctx), "abtail");
        assert_eq!(
            run("*minibuffer-completion-start*", &env, &ctx),
            LispExp::number(2.0)
        );
    }

    #[test]
    fn minibuffer_candidates_without_a_prompt_is_nil() {
        let (ctx, env) = plain();
        assert!(run("(minibuffer-candidates)", &env, &ctx).is_nil());
        assert!(eval_str("(minibuffer-candidates 3)", &env, &ctx).is_err());
    }

    #[test]
    fn a_new_prompt_completes_the_whole_answer_again() {
        let (ctx, env) = with_floating_prompt();
        command_line_prompt(&env, &ctx);
        type_in("e m", &ctx, &env);
        press(&ctx, &env, KeyCode::Tab);
        press(&ctx, &env, KeyCode::Esc);
        press(&ctx, &env, KeyCode::Esc);
        assert_eq!(
            run("*minibuffer-completion-start*", &env, &ctx),
            LispExp::number(0.0),
            "closing the prompt forgets where its candidates went"
        );

        prompt_offering(&["alpha", "beta"], &env, &ctx);
        press(&ctx, &env, KeyCode::Tab);
        press(&ctx, &env, KeyCode::Enter);
        assert_eq!(minibuffer_text(&env, &ctx), "alpha");
    }
}
