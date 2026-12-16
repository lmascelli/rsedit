//! Incremental search, and the primitives it is built out of.
//!
//! Design: `doc/architettura-editor.typ, <ricerca-incrementale>`.
#[cfg(test)]
mod tests {
    use crate::buffer::{BufferTrait, gap_buffer::GapBuffer};
    use crate::editor::{EditorState, create_global_env};
    use crate::input::{KeyCode, KeyEvent, KeyModifiers};
    use risp::{Env, EvalError, LispExp, Parser, eval};
    use std::sync::Arc;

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

    /// Point in `*scratch*` -- the buffer being searched, which is *not* the
    /// current buffer while a prompt is open.
    fn point(ctx: &Ctx) -> usize {
        ctx.with_buffer("*scratch*", |b| b.text.cursor_pos_1d())
            .expect("*scratch*")
    }

    fn mark_of(ctx: &Ctx) -> Option<(usize, bool)> {
        ctx.with_buffer("*scratch*", |b| b.mark.map(|mark| (mark.at, mark.active)))
            .expect("*scratch*")
    }

    fn goto(ctx: &Ctx, offset: usize) {
        ctx.with_buffer_mut("*scratch*", |b| {
            let (line, col) = b.text.cursor_1d_to_2d(offset);
            b.text.cursor_move(line, col);
        });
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

    fn press_ctrl(ctx: &Ctx, env: &Arc<Env<Ctx>>, c: char) {
        ctx.handle_key_event(
            KeyEvent {
                code: KeyCode::Char(c),
                modifiers: KeyModifiers {
                    ctrl: true,
                    ..Default::default()
                },
            },
            env,
        );
    }

    /// Type into the open prompt, one keystroke at a time -- which is the only
    /// way to exercise this at all, since the search is driven by the hook that
    /// runs *after each command*.
    fn type_pattern(ctx: &Ctx, env: &Arc<Env<Ctx>>, text: &str) {
        for c in text.chars() {
            press(ctx, env, KeyCode::Char(c));
        }
    }

    fn echo(ctx: &Ctx, env: &Arc<Env<Ctx>>) -> String {
        ctx.snapshot(env, W, H).echo_message
    }

    fn start_isearch(ctx: &Ctx, env: &Arc<Env<Ctx>>) {
        eval_str("(isearch-forward)", env, ctx).expect("starting the search");
    }

    // -----------------------------------------------------------------------
    // The primitives it is built out of
    // -----------------------------------------------------------------------

    #[test]
    fn point_reports_where_point_is() {
        let (ctx, env) = editor_with("hello world");
        assert_eq!(
            eval_str("(point)", &env, &ctx).expect("point"),
            LispExp::number(0.0)
        );
        goto(&ctx, 6);
        assert_eq!(
            eval_str("(point)", &env, &ctx).expect("point"),
            LispExp::number(6.0)
        );
    }

    #[test]
    fn point_min_and_point_max_name_both_ends() {
        let (ctx, env) = editor_with("abcde");
        assert_eq!(
            eval_str("(point-min)", &env, &ctx).expect("point-min"),
            LispExp::number(0.0)
        );
        assert_eq!(
            eval_str("(point-max)", &env, &ctx).expect("point-max"),
            LispExp::number(5.0)
        );
    }

    #[test]
    fn goto_char_moves_point_and_says_where_it_landed() {
        let (ctx, env) = editor_with("hello world");
        assert_eq!(
            eval_str("(goto-char 6)", &env, &ctx).expect("goto-char"),
            LispExp::number(6.0)
        );
        assert_eq!(point(&ctx), 6);
    }

    /// A position computed before an edit can be outside the buffer after it.
    /// Landing somewhere real beats refusing.
    #[test]
    fn goto_char_clamps_rather_than_failing() {
        let (ctx, env) = editor_with("abc");
        assert_eq!(
            eval_str("(goto-char 999)", &env, &ctx).expect("goto-char"),
            LispExp::number(3.0)
        );
        assert_eq!(point(&ctx), 3);

        assert_eq!(
            eval_str("(goto-char -5)", &env, &ctx).expect("goto-char"),
            LispExp::number(0.0)
        );
        assert_eq!(point(&ctx), 0);
    }

    #[test]
    fn goto_char_and_point_round_trip_through_a_multi_line_buffer() {
        let (ctx, env) = editor_with("one\ntwo\nthree");
        for offset in [0, 3, 4, 7, 8, 13] {
            eval_str(&format!("(goto-char {offset})"), &env, &ctx).expect("goto-char");
            assert_eq!(
                eval_str("(point)", &env, &ctx).expect("point"),
                LispExp::number(offset as f64),
                "offset {offset} must survive the trip through line and column"
            );
        }
    }

    #[test]
    fn with_current_buffer_acts_on_another_buffer_and_comes_back() {
        let (ctx, env) = editor_with("in scratch");
        let got = eval_str(
            r#"(progn (buffer-create "other")
                      (with-current-buffer "other" (lambda () (current-buffer))))"#,
            &env,
            &ctx,
        )
        .expect("with-current-buffer");

        assert_eq!(got, LispExp::string("other".into()));
        assert_eq!(
            eval_str("(current-buffer)", &env, &ctx).expect("current-buffer"),
            LispExp::string("*scratch*".into()),
            "the buffer that was current before must be current again"
        );
    }

    /// An error escaping with the buffer still switched would strand every
    /// later command on whatever buffer this one happened to be visiting.
    #[test]
    fn with_current_buffer_restores_even_when_the_body_fails() {
        let (ctx, env) = editor_with("text");
        let failed = eval_str(
            r#"(progn (buffer-create "other")
                      (with-current-buffer "other" (lambda () (undefined-function-here))))"#,
            &env,
            &ctx,
        );

        assert!(failed.is_err(), "the error must not be swallowed");
        assert_eq!(
            eval_str("(current-buffer)", &env, &ctx).expect("current-buffer"),
            LispExp::string("*scratch*".into())
        );
    }

    #[test]
    fn with_current_buffer_refuses_a_buffer_that_is_not_there() {
        let (ctx, env) = editor_with("text");
        assert!(
            eval_str(
                r#"(with-current-buffer "nope" (lambda () nil))"#,
                &env,
                &ctx
            )
            .is_err()
        );
    }

    /// `set-buffer` semantics, not `switch-to-buffer`: acting on a buffer must
    /// not point the window at it.
    ///
    /// Asked from *inside* the call, because that is the only place the two
    /// differ -- a version that moved the window would move it back on the way
    /// out, and a snapshot taken afterwards would show nothing wrong.
    #[test]
    fn with_current_buffer_does_not_change_what_is_on_screen() {
        let (ctx, env) = editor_with("text");
        let shown = eval_str(
            r#"(progn (buffer-create "other")
                      (with-current-buffer "other" (lambda () (window-buffer))))"#,
            &env,
            &ctx,
        )
        .expect("with-current-buffer");

        assert_eq!(
            shown,
            LispExp::string("*scratch*".into()),
            "the window must still be showing what the user was looking at"
        );
        assert_eq!(
            ctx.snapshot(&env, W, H).views[0].buffer_name,
            "*scratch*",
            "and still be showing it afterwards"
        );
    }

    // -----------------------------------------------------------------------
    // Starting a search
    // -----------------------------------------------------------------------

    #[test]
    fn starting_a_search_opens_a_prompt_in_isearch_mode() {
        let (ctx, env) = editor_with("hello world");
        start_isearch(&ctx, &env);

        assert_eq!(ctx.get_current_buffer_name(), "*Minibuffer*");
        assert_eq!(
            ctx.with_buffer("*Minibuffer*", |b| b.current_mode.clone())
                .expect("*scratch*"),
            "isearch-mode",
            "the prompt must carry the keymap and hook that make it a search"
        );
        assert!(ctx.isearch_active());
    }

    /// The heart of it: the search runs on every keystroke, with no Return.
    #[test]
    fn the_search_runs_as_the_pattern_is_typed() {
        let (ctx, env) = editor_with("alpha beta gamma");
        start_isearch(&ctx, &env);

        type_pattern(&ctx, &env, "b");
        assert_eq!(point(&ctx), 7, "`b' matches the b of beta");

        type_pattern(&ctx, &env, "eta");
        assert_eq!(point(&ctx), 10, "and `beta' matches all of it");
    }

    /// The mistake this design is most exposed to: while the prompt is open the
    /// current buffer is the minibuffer, so anything reaching for "the current
    /// buffer" searches the pattern the user is typing.
    #[test]
    fn an_isearch_searches_the_file_not_the_prompt() {
        let (ctx, env) = editor_with("xyz xyz");
        start_isearch(&ctx, &env);

        // `x` is in the prompt (it is the pattern) and in the file. A search of
        // the prompt would match at its offset 0 and never move the file.
        type_pattern(&ctx, &env, "x");

        assert_eq!(point(&ctx), 1, "the match must be found in *scratch*");
        assert_eq!(
            ctx.get_current_buffer_name(),
            "*Minibuffer*",
            "and the prompt must still be the current buffer while it runs"
        );
    }

    #[test]
    fn the_match_is_selected_so_it_is_highlighted() {
        let (ctx, env) = editor_with("alpha beta");
        start_isearch(&ctx, &env);
        type_pattern(&ctx, &env, "beta");

        assert_eq!(mark_of(&ctx), Some((6, true)));
        assert_eq!(point(&ctx), 10);
    }

    /// Backspacing shortens the pattern, and the match must widen back out --
    /// the search is re-run from scratch, not narrowed monotonically.
    #[test]
    fn deleting_a_character_re_searches() {
        let (ctx, env) = editor_with("ab xy abc");
        start_isearch(&ctx, &env);
        type_pattern(&ctx, &env, "abc");
        assert_eq!(point(&ctx), 9);

        press(&ctx, &env, KeyCode::Backspace);
        assert_eq!(
            point(&ctx),
            2,
            "with `ab' the first match is the one at the start again"
        );
    }

    /// With nothing to search for there is no match, and leaving point at the
    /// last one would make the search look like it had found something.
    #[test]
    fn emptying_the_pattern_goes_back_to_where_the_search_started() {
        let (ctx, env) = editor_with("hello world");
        goto(&ctx, 3);
        start_isearch(&ctx, &env);
        type_pattern(&ctx, &env, "world");
        assert_eq!(point(&ctx), 11);

        for _ in 0.."world".len() {
            press(&ctx, &env, KeyCode::Backspace);
        }
        assert_eq!(point(&ctx), 3);
    }

    #[test]
    fn the_search_starts_from_point_not_from_the_top() {
        let (ctx, env) = editor_with("one one one");
        goto(&ctx, 5);
        start_isearch(&ctx, &env);
        type_pattern(&ctx, &env, "one");

        assert_eq!(point(&ctx), 11, "the match before point must be skipped");
    }

    // -----------------------------------------------------------------------
    // Repeating, turning around, wrapping
    // -----------------------------------------------------------------------

    #[test]
    fn c_s_goes_to_the_next_match() {
        let (ctx, env) = editor_with("one one one");
        start_isearch(&ctx, &env);
        type_pattern(&ctx, &env, "one");
        assert_eq!(point(&ctx), 3);

        press_ctrl(&ctx, &env, 's');
        assert_eq!(point(&ctx), 7);
        press_ctrl(&ctx, &env, 's');
        assert_eq!(point(&ctx), 11);
    }

    /// Turning around must not step over the match on screen: that one is where
    /// the user is looking.
    #[test]
    fn c_r_turns_the_search_around_at_the_current_match() {
        let (ctx, env) = editor_with("one one one");
        start_isearch(&ctx, &env);
        type_pattern(&ctx, &env, "one");
        press_ctrl(&ctx, &env, 's');
        assert_eq!(point(&ctx), 7, "at the second match");

        press_ctrl(&ctx, &env, 'r');
        assert_eq!(
            point(&ctx),
            4,
            "backward finds the same match, from its other end"
        );
        press_ctrl(&ctx, &env, 'r');
        assert_eq!(point(&ctx), 0, "and then the one before it");
    }

    #[test]
    fn a_search_that_runs_out_says_so_and_stays_put() {
        let (ctx, env) = editor_with("one two");
        start_isearch(&ctx, &env);
        type_pattern(&ctx, &env, "two");
        assert_eq!(point(&ctx), 7);

        press_ctrl(&ctx, &env, 's');
        assert_eq!(point(&ctx), 7, "there is nothing after it");
        assert_eq!(echo(&ctx, &env), "?/1 No match I-search [fold]: two");
    }

    /// Emacs' rule, and worth keeping: the "No match" report is what turns the
    /// second press into a decision rather than an accident.
    #[test]
    fn repeating_a_failing_search_wraps_around() {
        let (ctx, env) = editor_with("two one two");
        goto(&ctx, 4);
        start_isearch(&ctx, &env);
        type_pattern(&ctx, &env, "two");
        assert_eq!(point(&ctx), 11, "the one after point");

        press_ctrl(&ctx, &env, 's');
        assert_eq!(echo(&ctx, &env), "?/2 No match I-search [fold]: two");
        assert_eq!(point(&ctx), 11, "the first press does not move");

        press_ctrl(&ctx, &env, 's');
        assert_eq!(point(&ctx), 3, "the second wraps to the one at the top");
        assert_eq!(echo(&ctx, &env), "1/2 Wrapped I-search [fold]: two");
    }

    #[test]
    fn a_pattern_that_matches_nothing_at_all_reports_without_moving() {
        let (ctx, env) = editor_with("hello");
        goto(&ctx, 2);
        start_isearch(&ctx, &env);
        type_pattern(&ctx, &env, "zzz");

        assert_eq!(point(&ctx), 2);
        assert_eq!(echo(&ctx, &env), "0/0 No match I-search [fold]: zzz");
    }

    // -----------------------------------------------------------------------
    // Ending one
    // -----------------------------------------------------------------------

    #[test]
    fn return_stops_the_search_and_leaves_point_at_the_match() {
        let (ctx, env) = editor_with("alpha beta");
        start_isearch(&ctx, &env);
        type_pattern(&ctx, &env, "beta");
        press(&ctx, &env, KeyCode::Enter);

        assert_eq!(point(&ctx), 10);
        assert!(!ctx.isearch_active(), "the session is over");
        assert_ne!(
            ctx.get_current_buffer_name(),
            "*Minibuffer*",
            "and the prompt is closed"
        );
        assert_eq!(
            mark_of(&ctx).map(|m| m.1),
            Some(false),
            "the match stops being a selection the next command would act on"
        );
    }

    /// What the message says, as in Emacs: the mark goes where the search
    /// started, so `C-x C-x' goes back there, and not at the far end of the
    /// match.
    #[test]
    fn return_saves_the_mark_where_the_search_started() {
        let (ctx, env) = editor_with("alpha beta gamma");
        goto(&ctx, 2);
        start_isearch(&ctx, &env);
        type_pattern(&ctx, &env, "gamma");
        press(&ctx, &env, KeyCode::Enter);

        assert_eq!(point(&ctx), 16);
        assert_eq!(mark_of(&ctx), Some((2, false)));
        assert_eq!(echo(&ctx, &env), "Mark saved where search started");

        eval_str("(exchange-point-and-mark)", &env, &ctx).expect("C-x C-x");
        assert_eq!(point(&ctx), 2, "back where the search started");
    }

    /// A search that never moved has nowhere to go back to, and the mark is
    /// left where it was.
    #[test]
    fn a_failed_search_that_never_moved_leaves_the_mark_alone() {
        let (ctx, env) = editor_with("alpha beta");
        goto(&ctx, 3);
        ctx.with_buffer_mut("*scratch*", |b| b.mark = Some(crate::buffer::Mark::new(1)));
        start_isearch(&ctx, &env);
        type_pattern(&ctx, &env, "zzz");
        press(&ctx, &env, KeyCode::Enter);

        assert_eq!(point(&ctx), 3);
        assert_eq!(mark_of(&ctx), Some((1, false)));
        assert_eq!(echo(&ctx, &env), "Search failed");
    }

    /// The reason the origin is recorded at all: a search moves point as you
    /// type, so abandoning one has to undo that.
    #[test]
    fn escape_puts_point_back_where_the_search_started() {
        let (ctx, env) = editor_with("alpha beta gamma");
        goto(&ctx, 4);
        start_isearch(&ctx, &env);
        type_pattern(&ctx, &env, "gamma");
        assert_eq!(point(&ctx), 16, "moved while searching");

        press(&ctx, &env, KeyCode::Esc);

        assert_eq!(point(&ctx), 4, "and put back on abandoning it");
        assert!(!ctx.isearch_active());
        assert_eq!(echo(&ctx, &env), "Quit");
    }

    /// `C-g` is bound globally to `keyboard-quit`, which knows nothing about
    /// prompts -- so the search binds it itself.
    #[test]
    fn c_g_abandons_the_search_like_escape() {
        let (ctx, env) = editor_with("alpha beta");
        goto(&ctx, 2);
        start_isearch(&ctx, &env);
        type_pattern(&ctx, &env, "beta");

        press_ctrl(&ctx, &env, 'g');

        assert_eq!(point(&ctx), 2);
        assert!(!ctx.isearch_active());
        assert_ne!(ctx.get_current_buffer_name(), "*Minibuffer*");
    }

    /// Closing the prompt must leave nothing behind that would make the *next*
    /// prompt behave like a search.
    #[test]
    fn the_hook_stops_firing_once_the_search_is_over() {
        let (ctx, env) = editor_with("alpha beta");
        start_isearch(&ctx, &env);
        type_pattern(&ctx, &env, "beta");
        press(&ctx, &env, KeyCode::Enter);
        let settled = point(&ctx);

        // An ordinary prompt, and ordinary typing into it.
        eval_str(r#"(minibuffer-read "P:" nil nil nil)"#, &env, &ctx).expect("a plain prompt");
        type_pattern(&ctx, &env, "alpha");

        assert_eq!(
            point(&ctx),
            settled,
            "typing into a plain prompt must not move the buffer"
        );
    }

    /// Two things at once, and both are easy to get wrong: the search has to
    /// remember which buffer it started in -- read *before* the prompt opens,
    /// or it would record the minibuffer -- and closing the prompt has to put
    /// that buffer back, which is `minibuffer-cleanup`'s job and the reason
    /// `isearch-mode` registers it.
    #[test]
    fn a_search_in_another_buffer_stays_in_that_buffer() {
        let (ctx, env) = editor_with("scratch text");
        eval_str(
            r#"(progn (buffer-create "notes") (switch-to-buffer "notes"))"#,
            &env,
            &ctx,
        )
        .expect("open a second buffer");
        ctx.with_buffer_mut("notes", |b| {
            b.text = GapBuffer::from("find the needle here");
            b.text.cursor_move(0, 0);
        });

        start_isearch(&ctx, &env);
        type_pattern(&ctx, &env, "needle");
        press(&ctx, &env, KeyCode::Enter);

        assert_eq!(
            ctx.get_current_buffer_name(),
            "notes",
            "the prompt must hand the buffer back, not drop you in *scratch*"
        );
        assert_eq!(
            ctx.with_buffer("notes", |b| b.text.cursor_pos_1d())
                .expect("notes"),
            15,
            "and the match must have been found in it"
        );
    }

    /// Repeating steps one character on rather than past the whole match, so
    /// overlapping matches are all reachable -- resuming at the match's end
    /// would step over the one at offset 1.
    #[test]
    fn repeating_finds_overlapping_matches() {
        let (ctx, env) = editor_with("aaa");
        start_isearch(&ctx, &env);
        type_pattern(&ctx, &env, "aa");
        assert_eq!(point(&ctx), 2);

        press_ctrl(&ctx, &env, 's');
        assert_eq!(point(&ctx), 3, "the match at 1..3 overlaps the first one");
    }

    /// The same rule going the other way, so a backward search is as thorough
    /// as a forward one rather than skipping whatever it is already sitting on.
    #[test]
    fn repeating_backward_finds_overlapping_matches_too() {
        let (ctx, env) = editor_with("aaa");
        goto(&ctx, 3);
        eval_str("(isearch-backward)", &env, &ctx).expect("start");
        type_pattern(&ctx, &env, "aa");
        assert_eq!(point(&ctx), 1, "the last match, from its start");

        press_ctrl(&ctx, &env, 'r');
        assert_eq!(point(&ctx), 0, "the match at 0..2 overlaps it");
    }

    // -----------------------------------------------------------------------
    // Options
    // -----------------------------------------------------------------------

    #[test]
    fn case_is_ignored_unless_case_fold_search_is_nil() {
        let (ctx, env) = editor_with("Hello hello");
        start_isearch(&ctx, &env);
        type_pattern(&ctx, &env, "hello");
        assert_eq!(point(&ctx), 5, "the capitalised one matches by default");
        press(&ctx, &env, KeyCode::Esc);

        eval_str("(setq case-fold-search nil)", &env, &ctx).expect("setq");
        start_isearch(&ctx, &env);
        type_pattern(&ctx, &env, "hello");
        assert_eq!(point(&ctx), 11, "with folding off, only the exact one");
    }

    #[test]
    fn a_regexp_search_takes_a_regular_expression() {
        let (ctx, env) = editor_with("x = 41\ny = 42\n");
        eval_str("(isearch-forward-regexp)", &env, &ctx).expect("start");
        type_pattern(&ctx, &env, "[0-9]+");

        assert_eq!(point(&ctx), 6);
        assert_eq!(echo(&ctx, &env), "1/2 Regexp I-search [fold]: [0-9]+");
    }

    /// Half a regexp is what every complete one looks like while it is being
    /// typed, so an invalid one is reported, not signalled.
    #[test]
    fn an_incomplete_regexp_is_reported_rather_than_signalled() {
        let (ctx, env) = editor_with("abc");
        eval_str("(isearch-forward-regexp)", &env, &ctx).expect("start");
        type_pattern(&ctx, &env, "[a-");

        assert_eq!(echo(&ctx, &env), "Invalid regexp: [a-");
        assert!(ctx.isearch_active(), "and the search carries on");

        type_pattern(&ctx, &env, "c]");
        assert_eq!(point(&ctx), 1, "finishing it makes it match");
    }

    #[test]
    fn searching_backward_finds_the_match_before_point() {
        let (ctx, env) = editor_with("one two one");
        goto(&ctx, 11);
        eval_str("(isearch-backward)", &env, &ctx).expect("start");
        type_pattern(&ctx, &env, "one");

        assert_eq!(point(&ctx), 8, "point at the start, going backwards");
        assert_eq!(echo(&ctx, &env), "2/2 I-search backward [fold]: one");
    }

    /// Offsets stay counted in characters across multi-byte text. Searching
    /// *for* a multi-byte pattern is not tested here because it cannot be
    /// typed: `fill_default_keymaps` binds self-insert for ASCII only, so no
    /// prompt in the editor can receive a character outside it.
    #[test]
    fn searching_past_multi_byte_text_lands_on_the_right_character() {
        let (ctx, env) = editor_with("naïve café naïve");
        start_isearch(&ctx, &env);
        type_pattern(&ctx, &env, "ve");

        assert_eq!(
            point(&ctx),
            5,
            "one multi-byte character before it: bytes would say 6"
        );

        press_ctrl(&ctx, &env, 's');
        assert_eq!(
            point(&ctx),
            16,
            "three before it: bytes would land past the end of the text"
        );
    }

    // -----------------------------------------------------------------------
    // A key the search does not use, the last pattern, capitals
    // -----------------------------------------------------------------------

    fn press_meta(ctx: &Ctx, env: &Arc<Env<Ctx>>, c: char) {
        ctx.handle_key_event(
            KeyEvent {
                code: KeyCode::Char(c),
                modifiers: KeyModifiers {
                    alt: true,
                    ..Default::default()
                },
            },
            env,
        );
    }

    /// An editor with TEXT and the keys of the shipped modules, where C-s,
    /// C-n and C-x C-x are bound.
    fn editor_with_keys(text: &str) -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = editor_with(text);
        crate::tests::shipped::load_default_modules(&env, &ctx);
        (ctx, env)
    }

    fn prompt_text(ctx: &Ctx) -> String {
        ctx.with_buffer("*Minibuffer*", |b| b.text.to_string())
            .unwrap_or_default()
    }

    /// Four lines, `foo` on the second: the search for it ends at 12, column
    /// 6 of the line that starts at 6; the lines after it start at 16 and 26.
    const LINES: &str = "alpha\nxx foo yy\nzzzzzzzzz\nwwwwwwwww\n";

    #[test]
    fn c_n_ends_the_search_and_goes_to_the_line_after_the_match() {
        let (ctx, env) = editor_with_keys(LINES);
        start_isearch(&ctx, &env);
        type_pattern(&ctx, &env, "foo");
        assert_eq!(point(&ctx), 12);

        press_ctrl(&ctx, &env, 'n');

        assert!(!ctx.isearch_active(), "the search is over");
        assert_ne!(ctx.get_current_buffer_name(), "*Minibuffer*");
        assert_eq!(point(&ctx), 22, "and C-n ran in the buffer searched");
        assert_eq!(
            mark_of(&ctx),
            Some((0, false)),
            "the mark where the search started, as Return leaves it"
        );
    }

    #[test]
    fn c_e_and_c_a_end_the_search_and_move_along_the_matched_line() {
        let (ctx, env) = editor_with_keys(LINES);
        start_isearch(&ctx, &env);
        type_pattern(&ctx, &env, "foo");
        press_ctrl(&ctx, &env, 'e');
        assert!(!ctx.isearch_active());
        assert_eq!(point(&ctx), 15, "the end of the line of the match");

        goto(&ctx, 0);
        start_isearch(&ctx, &env);
        type_pattern(&ctx, &env, "foo");
        press_ctrl(&ctx, &env, 'a');
        assert!(!ctx.isearch_active());
        assert_eq!(point(&ctx), 6, "the start of the line of the match");
    }

    #[test]
    fn the_arrows_end_the_search_and_move_in_the_buffer() {
        let (ctx, env) = editor_with_keys(LINES);
        start_isearch(&ctx, &env);
        type_pattern(&ctx, &env, "foo");
        press(&ctx, &env, KeyCode::Right);
        assert!(!ctx.isearch_active());
        assert_eq!(point(&ctx), 13);

        goto(&ctx, 0);
        start_isearch(&ctx, &env);
        type_pattern(&ctx, &env, "foo");
        press(&ctx, &env, KeyCode::Down);
        assert!(!ctx.isearch_active());
        assert_eq!(point(&ctx), 22);
    }

    /// The prompt of the search closes first, or the one M-x opens would be
    /// refused as a second prompt.
    #[test]
    fn m_x_ends_the_search_and_asks_for_a_command() {
        let (ctx, env) = editor_with_keys(LINES);
        start_isearch(&ctx, &env);
        type_pattern(&ctx, &env, "foo");

        press_meta(&ctx, &env, 'x');

        assert!(!ctx.isearch_active(), "the search is over");
        assert_eq!(point(&ctx), 12, "at the match");
        assert_eq!(
            ctx.get_current_buffer_name(),
            "*Minibuffer*",
            "and M-x's prompt is open"
        );
        assert_ne!(
            ctx.with_current_buffer(|b| b.current_mode.clone()),
            "isearch-mode",
            "a prompt of its own, not the search's"
        );
    }

    /// The first key of a sequence ends the search, and the sequence goes on
    /// in the buffer: C-x C-x goes back to where the search started.
    #[test]
    fn a_sequence_typed_in_a_search_runs_in_the_buffer() {
        let (ctx, env) = editor_with_keys(LINES);
        goto(&ctx, 2);
        start_isearch(&ctx, &env);
        type_pattern(&ctx, &env, "foo");

        press_ctrl(&ctx, &env, 'x');
        assert!(!ctx.isearch_active(), "C-x alone ends the search");
        press_ctrl(&ctx, &env, 'x');

        assert_eq!(point(&ctx), 2, "back where the search started");
    }

    #[test]
    fn the_argument_typed_in_a_search_goes_to_the_key_that_ends_it() {
        let (ctx, env) = editor_with_keys(LINES);
        start_isearch(&ctx, &env);
        type_pattern(&ctx, &env, "foo");

        press_ctrl(&ctx, &env, 'u');
        press(&ctx, &env, KeyCode::Char('2'));
        assert!(
            ctx.isearch_active(),
            "C-u 2 is an argument, not a key to end on"
        );
        assert_eq!(
            prompt_text(&ctx),
            "foo",
            "and is not typed into the pattern"
        );
        press_ctrl(&ctx, &env, 'n');

        assert!(!ctx.isearch_active());
        assert_eq!(point(&ctx), 32, "two lines down");
    }

    #[test]
    fn c_y_yanks_into_the_pattern_and_the_search_goes_on() {
        let (ctx, env) = editor_with_keys("alpha beta");
        eval_str("(kill-new \"beta\")", &env, &ctx).expect("kill-new");
        start_isearch(&ctx, &env);

        press_ctrl(&ctx, &env, 'y');

        assert!(ctx.isearch_active(), "C-y is the search's own");
        assert_eq!(prompt_text(&ctx), "beta");
        assert_eq!(point(&ctx), 10);
    }

    #[test]
    fn c_s_c_s_searches_again_for_the_last_pattern() {
        let (ctx, env) = editor_with_keys("alpha beta gamma beta");
        start_isearch(&ctx, &env);
        type_pattern(&ctx, &env, "beta");
        press(&ctx, &env, KeyCode::Enter);
        goto(&ctx, 0);

        press_ctrl(&ctx, &env, 's');
        press_ctrl(&ctx, &env, 's');

        assert_eq!(prompt_text(&ctx), "beta", "in the prompt, as though typed");
        assert_eq!(point(&ctx), 10);
        assert_eq!(echo(&ctx, &env), "1/2 I-search [fold]: beta");

        press_ctrl(&ctx, &env, 's');
        assert_eq!(point(&ctx), 21, "and C-s goes on from there");

        press(&ctx, &env, KeyCode::Backspace);
        assert_eq!(prompt_text(&ctx), "bet", "taken back a character at a time");
    }

    #[test]
    fn c_r_c_r_searches_back_for_the_last_pattern() {
        let (ctx, env) = editor_with_keys("alpha beta gamma beta");
        start_isearch(&ctx, &env);
        type_pattern(&ctx, &env, "beta");
        press(&ctx, &env, KeyCode::Enter);
        goto(&ctx, 21);

        press_ctrl(&ctx, &env, 'r');
        press_ctrl(&ctx, &env, 'r');

        assert_eq!(point(&ctx), 17, "the last beta, at its start");
        assert_eq!(echo(&ctx, &env), "2/2 I-search backward [fold]: beta");
    }

    #[test]
    fn with_no_search_before_c_s_c_s_waits_for_a_pattern() {
        let (ctx, env) = editor_with_keys("alpha beta");
        goto(&ctx, 3);
        press_ctrl(&ctx, &env, 's');
        press_ctrl(&ctx, &env, 's');

        assert!(ctx.isearch_active());
        assert_eq!(prompt_text(&ctx), "");
        assert_eq!(point(&ctx), 3);
        assert_eq!(echo(&ctx, &env), "I-search: ");
    }

    #[test]
    fn a_search_ended_by_another_key_is_remembered_and_an_abandoned_one_is_not() {
        let (ctx, env) = editor_with_keys(LINES);
        start_isearch(&ctx, &env);
        type_pattern(&ctx, &env, "foo");
        press_ctrl(&ctx, &env, 'n');

        start_isearch(&ctx, &env);
        type_pattern(&ctx, &env, "alpha");
        press(&ctx, &env, KeyCode::Esc);

        goto(&ctx, 0);
        start_isearch(&ctx, &env);
        press_ctrl(&ctx, &env, 's');
        assert_eq!(prompt_text(&ctx), "foo");
        assert_eq!(point(&ctx), 12);
    }

    #[test]
    fn text_and_regexp_searches_each_keep_their_own_last_pattern() {
        let (ctx, env) = editor_with_keys("a1 beta 22");
        eval_str("(isearch-forward-regexp)", &env, &ctx).expect("start");
        type_pattern(&ctx, &env, "[0-9]+");
        press(&ctx, &env, KeyCode::Enter);

        goto(&ctx, 0);
        start_isearch(&ctx, &env);
        press_ctrl(&ctx, &env, 's');
        assert_eq!(prompt_text(&ctx), "", "no text search before");
        press(&ctx, &env, KeyCode::Esc);

        eval_str("(isearch-forward-regexp)", &env, &ctx).expect("start");
        press_ctrl(&ctx, &env, 's');
        assert_eq!(prompt_text(&ctx), "[0-9]+");
        assert_eq!(point(&ctx), 2);
    }

    #[test]
    fn a_capital_letter_makes_the_search_match_case() {
        let (ctx, env) = editor_with_keys("FOO foo Foo");
        start_isearch(&ctx, &env);
        type_pattern(&ctx, &env, "Foo");
        assert_eq!(point(&ctx), 11, "only the one written that way");
        assert_eq!(echo(&ctx, &env), "1/1 I-search [case]: Foo");
        press(&ctx, &env, KeyCode::Esc);

        start_isearch(&ctx, &env);
        type_pattern(&ctx, &env, "foo");
        assert_eq!(point(&ctx), 3, "lower case still folds");
        assert_eq!(echo(&ctx, &env), "1/3 I-search [fold]: foo");
    }

    /// `\W` is an escape, not a capital: the `b` after it still folds.
    #[test]
    fn a_letter_after_a_backslash_in_a_regexp_is_not_a_capital() {
        let (ctx, env) = editor_with_keys("x.B");
        eval_str("(isearch-forward-regexp)", &env, &ctx).expect("start");
        type_pattern(&ctx, &env, "\\Wb");

        assert_eq!(point(&ctx), 3);
        assert_eq!(echo(&ctx, &env), "1/1 Regexp I-search [fold]: \\Wb");
    }
}
