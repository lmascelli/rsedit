//! Keymaps that last for a moment: repeat keys, and what a map does with a key
//! it does not bind.
//!
//! Design: `doc/architettura-editor.typ, <keymap>`.
#[cfg(test)]
mod tests {
    use crate::buffer::{BufferTrait, gap_buffer::GapBuffer};
    use crate::editor::{EditorState, create_global_env};
    use crate::input::{KeyCode, KeyEvent, KeyModifiers, Keymap, OnUnbound, TransientKeymap};
    use crate::ui::WindowId;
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

    fn key(c: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(c))
    }

    fn text_of(ctx: &Ctx) -> String {
        ctx.with_buffer("*scratch*", |b| b.text.to_string())
            .expect("*scratch*")
    }

    fn point(ctx: &Ctx) -> usize {
        ctx.with_buffer("*scratch*", |b| b.text.cursor_pos_1d())
            .expect("*scratch*")
    }

    /// What the frame says a transient map is offering.
    fn offer(ctx: &Ctx, env: &Arc<Env<Ctx>>) -> String {
        ctx.snapshot(env, W, H).prompt
    }

    /// A map binding one key to a counter, so a test can see how many of its
    /// presses the map answered.
    fn counting_map(
        ctx: &Ctx,
        env: &Arc<Env<Ctx>>,
        on_unbound: OnUnbound,
    ) -> TransientKeymap<GapBuffer> {
        eval_str(
            "(progn (setq hits 0) (defun bump () (setq hits (+ hits 1))))",
            env,
            ctx,
        )
        .expect("defining the counter");
        let mut keymap = Keymap::new();
        keymap.insert_key(key('k'), LispExp::symbol("bump".into()));
        TransientKeymap {
            keymap,
            on_unbound,
            message: "[k]".into(),
            owner: None,
            dialog: None,
        }
    }

    fn hits(ctx: &Ctx, env: &Arc<Env<Ctx>>) -> f64 {
        match eval_str("hits", env, ctx).expect("hits") {
            LispExp::Number(n) => n,
            other => panic!("hits should be a number, got {other:?}"),
        }
    }

    // -----------------------------------------------------------------------
    // The map is consulted first
    // -----------------------------------------------------------------------

    #[test]
    fn a_transient_map_answers_before_the_global_one() {
        let (ctx, env) = editor_with("");
        eval_str(r#"(define-key nil "k" 'end-of-buffer)"#, &env, &ctx).expect("bind");
        ctx.set_transient_keymap(counting_map(&ctx, &env, OnUnbound::Release));

        press(&ctx, &env, KeyCode::Char('k'));

        assert_eq!(hits(&ctx, &env), 1.0, "the transient map took it");
        assert_eq!(
            text_of(&ctx),
            "",
            "and the global binding for the same key did not also run"
        );
    }

    #[test]
    fn the_map_says_it_is_there() {
        let (ctx, env) = editor_with("");
        assert_eq!(offer(&ctx, &env), "");

        ctx.set_transient_keymap(counting_map(&ctx, &env, OnUnbound::Release));
        assert_eq!(
            offer(&ctx, &env),
            "[k]",
            "an offer is the editor waiting for a key, so it is reported there"
        );

        ctx.clear_transient_keymap();
        assert_eq!(offer(&ctx, &env), "");
    }

    // -----------------------------------------------------------------------
    // Release: the key is handed on
    // -----------------------------------------------------------------------

    /// The whole point of `Release`: ignoring the offer has to cost nothing.
    #[test]
    fn release_hands_an_unbound_key_to_the_keymaps_underneath() {
        let (ctx, env) = editor_with("hello");
        ctx.set_transient_keymap(counting_map(&ctx, &env, OnUnbound::Release));

        // `z` self-inserts, and it must still do so.
        press(&ctx, &env, KeyCode::Char('z'));

        assert_eq!(text_of(&ctx), "zhello", "the key did its ordinary job");
        assert_eq!(hits(&ctx, &env), 0.0);
        assert!(
            !ctx.transient_keymap_active(),
            "and the map is gone, having been ignored"
        );
    }

    #[test]
    fn release_leaves_nothing_on_screen_once_dismissed() {
        let (ctx, env) = editor_with("hello");
        ctx.set_transient_keymap(counting_map(&ctx, &env, OnUnbound::Release));
        press(&ctx, &env, KeyCode::Char('z'));

        assert_eq!(offer(&ctx, &env), "");
    }

    // -----------------------------------------------------------------------
    // Refuse: the key is swallowed
    // -----------------------------------------------------------------------

    /// The whole point of `Refuse`: a question must not be walked away from,
    /// because nothing would then say it was still waiting.
    #[test]
    fn refuse_swallows_an_unbound_key() {
        let (ctx, env) = editor_with("hello");
        ctx.set_transient_keymap(counting_map(&ctx, &env, OnUnbound::Refuse));

        press(&ctx, &env, KeyCode::Char('z'));

        assert_eq!(text_of(&ctx), "hello", "the key did nothing at all");
        assert!(
            ctx.transient_keymap_active(),
            "and the map is still waiting for an answer"
        );
        assert_eq!(offer(&ctx, &env), "[k]");
    }

    /// A modal map takes `C-g` too, so anything using one has to bind its own
    /// way out -- which is why this is worth pinning.
    #[test]
    fn refuse_swallows_even_keyboard_quit() {
        let (ctx, env) = editor_with("hello");
        eval_str(r#"(define-key nil "C-g" 'keyboard-quit)"#, &env, &ctx).expect("bind");
        ctx.set_transient_keymap(counting_map(&ctx, &env, OnUnbound::Refuse));

        press_ctrl(&ctx, &env, 'g');

        assert!(
            ctx.transient_keymap_active(),
            "C-g is not special to a modal map: it must bind its own exit"
        );
    }

    /// A question is answered by its *own* commands, and the repeat-key rule
    /// runs after every command -- so that rule must not take the question
    /// down. This is what a `query-replace` needs: `y` replaces one match and
    /// the question for the next one is still there.
    #[test]
    fn a_refuse_map_survives_a_command_run_from_its_own_binding() {
        let (ctx, env) = editor_with("");
        ctx.set_transient_keymap(counting_map(&ctx, &env, OnUnbound::Refuse));

        for expected in [1.0, 2.0, 3.0] {
            press(&ctx, &env, KeyCode::Char('k'));
            assert_eq!(hits(&ctx, &env), expected);
            assert!(
                ctx.transient_keymap_active(),
                "answering must not dismiss the map that asked"
            );
        }
    }

    #[test]
    fn a_bound_key_runs_whatever_the_policy_is() {
        for policy in [OnUnbound::Refuse, OnUnbound::Release] {
            let (ctx, env) = editor_with("");
            ctx.set_transient_keymap(counting_map(&ctx, &env, policy));
            press(&ctx, &env, KeyCode::Char('k'));
            assert_eq!(
                hits(&ctx, &env),
                1.0,
                "{policy:?} must still answer its own key"
            );
        }
    }

    // -----------------------------------------------------------------------
    // Repeat keys
    // -----------------------------------------------------------------------

    fn two_windows(ctx: &Ctx, env: &Arc<Env<Ctx>>) {
        eval_str(
            r#"(progn (define-key nil "C-x o" 'other-window)
                      (define-repeat-key 'other-window "o")
                      (split-window-right))"#,
            env,
            ctx,
        )
        .expect("two windows and a repeat key");
    }

    fn focused(ctx: &Ctx) -> WindowId {
        ctx.get_focused_window_id()
    }

    #[test]
    fn the_repeat_key_is_offered_after_the_command_runs() {
        let (ctx, env) = editor_with("");
        two_windows(&ctx, &env);
        assert!(!ctx.transient_keymap_active());

        press_ctrl(&ctx, &env, 'x');
        press(&ctx, &env, KeyCode::Char('o'));

        assert!(ctx.transient_keymap_active(), "the offer stands");
        assert_eq!(offer(&ctx, &env), "[o]");
    }

    /// `C-x o o o` -- the reason this mechanism exists.
    #[test]
    fn a_bare_repeat_key_runs_the_command_again() {
        let (ctx, env) = editor_with("");
        two_windows(&ctx, &env);
        let start = focused(&ctx);

        press_ctrl(&ctx, &env, 'x');
        press(&ctx, &env, KeyCode::Char('o'));
        let after_one = focused(&ctx);
        assert_ne!(after_one, start, "the prefixed form moved");

        press(&ctx, &env, KeyCode::Char('o'));
        assert_eq!(focused(&ctx), start, "and a bare `o' moved again");

        press(&ctx, &env, KeyCode::Char('o'));
        assert_eq!(focused(&ctx), after_one, "and again");
    }

    /// The offer is renewed by the same path that made it, rather than by the
    /// command keeping itself alive.
    #[test]
    fn the_offer_is_renewed_after_each_repeat() {
        let (ctx, env) = editor_with("");
        two_windows(&ctx, &env);

        press_ctrl(&ctx, &env, 'x');
        press(&ctx, &env, KeyCode::Char('o'));
        for _ in 0..3 {
            press(&ctx, &env, KeyCode::Char('o'));
            assert!(ctx.transient_keymap_active(), "still offering");
        }
    }

    #[test]
    fn any_other_key_ends_the_run_and_does_its_own_job() {
        let (ctx, env) = editor_with("hello");
        two_windows(&ctx, &env);
        press_ctrl(&ctx, &env, 'x');
        press(&ctx, &env, KeyCode::Char('o'));

        press(&ctx, &env, KeyCode::Char('z'));

        assert!(!ctx.transient_keymap_active(), "the run is over");
        assert!(
            text_of(&ctx).contains('z'),
            "and the key that ended it still typed, got {:?}",
            text_of(&ctx)
        );
    }

    /// A command with no repeat key takes down whatever the previous one
    /// offered -- otherwise `o` would keep cycling windows long afterwards.
    #[test]
    fn a_command_without_a_repeat_key_takes_the_offer_down() {
        let (ctx, env) = editor_with("hello");
        two_windows(&ctx, &env);
        eval_str(r#"(define-key nil "C-e" 'end-of-buffer)"#, &env, &ctx).expect("bind");
        press_ctrl(&ctx, &env, 'x');
        press(&ctx, &env, KeyCode::Char('o'));

        press_ctrl(&ctx, &env, 'e');

        assert!(!ctx.transient_keymap_active());
        assert_eq!(point(&ctx), 5, "and it did its own job");
    }

    /// Without a declaration nothing repeats, which is the point of declaring:
    /// `C-x C-f` followed by `f` must not re-open `find-file`.
    #[test]
    fn nothing_repeats_unless_it_was_declared() {
        let (ctx, env) = editor_with("");
        eval_str(
            r#"(progn (define-key nil "C-x o" 'other-window) (split-window-right))"#,
            &env,
            &ctx,
        )
        .expect("two windows, no repeat key");

        press_ctrl(&ctx, &env, 'x');
        press(&ctx, &env, KeyCode::Char('o'));

        assert!(!ctx.transient_keymap_active());
    }

    #[test]
    fn a_repeat_key_must_be_a_single_key() {
        let (ctx, env) = editor_with("");
        assert!(
            eval_str(r#"(define-repeat-key 'other-window "C-x o")"#, &env, &ctx).is_err(),
            "a two-press repeat key would save nobody anything"
        );
        assert!(
            eval_str(
                r#"(define-repeat-key 'other-window "nonsense")"#,
                &env,
                &ctx
            )
            .is_err()
        );
        assert!(eval_str(r#"(define-repeat-key 'other-window "C-o")"#, &env, &ctx).is_ok());
    }

    /// The offer must not eat a key that begins a longer binding of its own.
    #[test]
    fn the_offer_does_not_swallow_a_prefix_key() {
        let (ctx, env) = editor_with("hello");
        two_windows(&ctx, &env);
        eval_str(r#"(define-key nil "C-x h" 'mark-whole-buffer)"#, &env, &ctx).expect("bind");
        press_ctrl(&ctx, &env, 'x');
        press(&ctx, &env, KeyCode::Char('o'));

        // `C-x` is not `o`, so the offer is dismissed and the sequence begins.
        press_ctrl(&ctx, &env, 'x');
        press(&ctx, &env, KeyCode::Char('h'));

        assert_eq!(
            ctx.with_buffer("*scratch*", |b| b.mark.map(|m| m.at))
                .expect("*scratch*"),
            Some(5),
            "the two-key sequence must have completed"
        );
    }

    // ---------------- installed from Lisp ----------------
    //
    // A module cannot run a modal question without these: it needs a keymap
    // that is consulted first and swallows everything else, and it needs to be
    // able to take it down again.

    #[test]
    fn a_keymap_installed_from_lisp_answers_before_the_buffers_own_bindings() {
        let (ctx, env) = editor_with("");
        eval_str(
            r#"(progn (setq *picked* nil)
                      (defun pick () (setq *picked* t))
                      (set-transient-keymap (list (cons "n" 'pick))))"#,
            &env,
            &ctx,
        )
        .expect("a transient map");

        press(&ctx, &env, KeyCode::Char('n'));

        assert_eq!(eval_str("*picked*", &env, &ctx).unwrap(), LispExp::t());
        assert_eq!(text_of(&ctx), "", "and `n` was not typed into the buffer");
    }

    /// Refuse, not Release: a half-made choice must not be walked away from by
    /// pressing something unrelated, because nothing would then say the
    /// question was still standing.
    #[test]
    fn a_key_it_does_not_bind_is_swallowed_rather_than_dismissing_it() {
        let (ctx, env) = editor_with("");
        eval_str(
            r#"(progn (defun pick () nil)
                      (set-transient-keymap (list (cons "n" 'pick))))"#,
            &env,
            &ctx,
        )
        .expect("a transient map");

        press(&ctx, &env, KeyCode::Char('z'));

        assert_eq!(text_of(&ctx), "", "z did nothing");
        assert!(
            ctx.transient_keymap_active(),
            "and the question is still standing"
        );
    }

    #[test]
    fn clearing_it_gives_the_keyboard_back() {
        let (ctx, env) = editor_with("");
        eval_str(
            r#"(progn (defun pick () nil)
                      (set-transient-keymap (list (cons "n" 'pick))))"#,
            &env,
            &ctx,
        )
        .expect("a transient map");

        eval_str("(clear-transient-keymap)", &env, &ctx).expect("cleared");
        press(&ctx, &env, KeyCode::Char('z'));

        assert_eq!(text_of(&ctx), "z");
    }

    /// The map stands until one of its own bindings takes it down, so a
    /// command bound in it can run without ending the question -- which is what
    /// lets `n` move a selection twenty times.
    #[test]
    fn running_one_of_its_own_commands_does_not_dismiss_it() {
        let (ctx, env) = editor_with("");
        eval_str(
            r#"(progn (setq *count* 0)
                      (defun bump () (setq *count* (+ *count* 1)))
                      (set-transient-keymap (list (cons "n" 'bump))))"#,
            &env,
            &ctx,
        )
        .expect("a transient map");

        for _ in 0..3 {
            press(&ctx, &env, KeyCode::Char('n'));
        }

        assert_eq!(
            eval_str("*count*", &env, &ctx).unwrap(),
            LispExp::number(3.0)
        );
        assert!(ctx.transient_keymap_active());
    }

    #[test]
    fn its_message_is_shown_in_the_frame_while_it_stands() {
        let (ctx, env) = editor_with("");
        eval_str(
            r#"(progn (defun pick () nil)
                      (set-transient-keymap (list (cons "n" 'pick)) "[n to move]"))"#,
            &env,
            &ctx,
        )
        .expect("a transient map");

        assert_eq!(ctx.snapshot(&env, W, H).prompt, "[n to move]");
    }

    /// A key that does not parse fails the whole call. Dropping it silently
    /// would install a modal map missing the binding that was meant to get out
    /// of it, and the user would find out by pressing Escape and having
    /// nothing happen.
    #[test]
    fn a_binding_that_does_not_parse_installs_nothing() {
        let (ctx, env) = editor_with("");

        let result = eval_str(
            r#"(progn (defun pick () nil)
                      (set-transient-keymap (list (cons "n" 'pick)
                                                  (cons "not-a-key" 'pick))))"#,
            &env,
            &ctx,
        );

        assert!(result.is_err(), "{result:?}");
        assert!(
            !ctx.transient_keymap_active(),
            "and nothing was left installed"
        );
    }

    // -----------------------------------------------------------------------
    // What a key is said to run while a map is up
    // -----------------------------------------------------------------------

    /// A question does nothing with a key it does not bind, and asking what
    /// that key runs says so, rather than naming what it would run once the
    /// question is answered.
    #[test]
    fn under_a_question_only_its_own_keys_are_bound() {
        let (ctx, env) = editor_with("");
        eval_str(
            r#"(progn (defun pick () nil)
                      (set-transient-keymap (list (cons "n" 'pick))))"#,
            &env,
            &ctx,
        )
        .expect("putting up the question");

        let asked = |src: &str| eval_str(src, &env, &ctx).expect(src);
        assert!(asked(r#"(key-binding "x")"#).is_nil());
        assert!(asked(r#"(key-binding "<down>")"#).is_nil());
        assert_eq!(
            asked(r#"(nth 2 (key-binding "n"))"#),
            LispExp::string("transient".into())
        );
        assert_eq!(asked("(length (keymap-bindings))"), LispExp::number(1.0));
    }

    /// A filter and an offer hand a key they do not bind to the keymaps
    /// underneath, so it keeps its binding there.
    #[test]
    fn under_a_filter_or_an_offer_the_other_keys_keep_their_bindings() {
        let (ctx, env) = editor_with("");
        let source =
            |ctx: &Ctx| eval_str(r#"(nth 2 (key-binding "<down>"))"#, &env, ctx).expect("asking");
        eval_str(
            r#"(progn (defun pick () nil)
                      (set-transient-keymap (list (cons "n" 'pick)) nil t))"#,
            &env,
            &ctx,
        )
        .expect("putting up the filter");
        assert_eq!(source(&ctx), LispExp::string("global".into()));

        ctx.set_transient_keymap(counting_map(&ctx, &env, OnUnbound::Release));
        assert_eq!(source(&ctx), LispExp::string("global".into()));
    }

    /// A key sequence handed to a function instead of being run is told
    /// about the same way: a prefix of the keymaps under a question is not
    /// waited on, since the question would refuse it.
    #[test]
    fn under_a_question_a_prefix_below_it_is_not_waited_on() {
        let (ctx, env) = editor_with("");
        eval_str(
            r#"(progn (defun pick () nil)
                      (define-key nil "C-x C-f" 'pick)
                      (setq probe nil)
                      (set-transient-keymap (list (cons "n" 'pick)))
                      (read-key-sequence (lambda (keys target source) (setq probe keys))))"#,
            &env,
            &ctx,
        )
        .expect("putting up the question");

        press_ctrl(&ctx, &env, 'x');

        assert_eq!(
            eval_str("probe", &env, &ctx).expect("probe"),
            LispExp::string("C-x".into())
        );
    }

    /// The buffer's own C-u is refused under a question, as every key it
    /// does not bind is, rather than read as the start of a prefix argument.
    #[test]
    fn under_a_question_a_local_c_u_is_refused_rather_than_read_as_an_argument() {
        let (ctx, env) = editor_with("");
        eval_str(
            r#"(progn (make-mode 'probe-map)
                      (define-key 'probe-map "C-u" 'end-of-line)
                      (set-local-keymap 'probe-map)
                      (defun pick () nil)
                      (set-transient-keymap (list (cons "n" 'pick))))"#,
            &env,
            &ctx,
        )
        .expect("putting up the question");

        press_ctrl(&ctx, &env, 'u');

        assert_eq!(ctx.prefix_argument(), None);
        assert!(ctx.transient_keymap_active());
    }

    /// A map with nothing bound would swallow every key for the rest of the
    /// session, and nothing could take it down.
    #[test]
    fn a_map_with_no_bindings_is_refused() {
        let (ctx, env) = editor_with("");

        assert!(eval_str("(set-transient-keymap nil)", &env, &ctx).is_err());
        assert!(!ctx.transient_keymap_active());
    }
}
