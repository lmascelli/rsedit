//! Key sequences: a key that completes a binding, one that starts a longer
//! one, and one that does neither; and how a sequence is written and read.
//!
//! Design: `doc/architettura-editor.typ, <keymap>`.
#[cfg(test)]
mod tests {
    use crate::buffer::{BufferTrait, gap_buffer::GapBuffer};
    use crate::editor::{EditorState, create_global_env};
    use crate::input::{KeyCode, KeyEvent, KeyModifiers, describe_keys};
    use risp::{Env, EvalError, LispExp, Parser, eval};
    use std::sync::Arc;

    type Ctx = EditorState<GapBuffer>;

    fn eval_str(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> Result<LispExp<Ctx>, EvalError<Ctx>> {
        let ast = Parser::new(&format!("(progn {src})"))
            .next()
            .expect("test source must parse");
        eval(&ast, env.clone(), ctx)
    }

    fn editor_with(text: &str) -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        ctx.with_buffer_mut("*scratch*", |b| {
            b.text = GapBuffer::from(text);
            b.text.cursor_move(0, 0);
            b.is_modified = false;
        });
        (ctx, env)
    }

    fn text_of(ctx: &Ctx) -> String {
        ctx.with_buffer("*scratch*", |b| b.text.to_string())
            .expect("*scratch*")
    }

    fn point_1d(ctx: &Ctx) -> usize {
        ctx.with_buffer("*scratch*", |b| b.text.cursor_pos_1d())
            .expect("*scratch*")
    }

    fn press(ctx: &Ctx, env: &Arc<Env<Ctx>>, code: KeyCode, modifiers: KeyModifiers) {
        ctx.handle_key_event(KeyEvent { code, modifiers }, env);
    }

    fn ctrl() -> KeyModifiers {
        KeyModifiers {
            ctrl: true,
            ..Default::default()
        }
    }

    fn plain() -> KeyModifiers {
        KeyModifiers::default()
    }

    // Named keymaps: test real dispatch, including intermediate keys.
    #[test]
    fn named_move_preserves_aliases_and_mode_extensions() {
        let (ctx, env) = editor_with("");
        eval_str(
            r#"(make-mode 'probe-mode)
               (set-major-mode 'probe-mode)
               (make-keymap 'probe-map)
               (define-prefix nil "<f8>" 'probe-map)
               (define-prefix nil "<f9>" 'probe-map)
               (define-map-key 'probe-map "a" '(insert "A"))
               (define-map-key 'probe-map "b" '(insert "B") 'probe-mode)
               (remap-prefix nil "<f8>" "<f10>")
               (define-key nil "<f8>" '(insert "X"))"#,
            &env,
            &ctx,
        )
        .unwrap();

        press(&ctx, &env, KeyCode::F(8), plain());
        for f in [9, 10] {
            for suffix in ['a', 'b'] {
                press(&ctx, &env, KeyCode::F(f), plain());
                press(&ctx, &env, KeyCode::Char(suffix), plain());
            }
        }
        assert_eq!(text_of(&ctx), "XABAB");
        assert!(
            eval_str(r#"(prefix-keymaps "<f8>")"#, &env, &ctx)
                .unwrap()
                .is_nil()
        );
    }

    #[test]
    fn named_move_across_two_levels_rejects_an_extension_collision() {
        let (ctx, env) = editor_with("");
        eval_str(
            r#"(make-mode 'probe-mode)
               (set-major-mode 'probe-mode)
               (make-keymap 'left-map)
               (make-keymap 'right-map)
               (define-prefix nil "<f8>" 'left-map)
               (define-prefix nil "<f9>" 'right-map)
               (define-map-key 'left-map "r a" '(insert "L") 'probe-mode)
               (define-map-key 'right-map "a" '(insert "R") 'probe-mode)"#,
            &env,
            &ctx,
        )
        .unwrap();
        let before = eval_str("(keymap-prefixes 'right-map)", &env, &ctx).unwrap();
        assert!(eval_str(r#"(remap-prefix nil "<f9>" "<f8> r")"#, &env, &ctx).is_err());
        assert_eq!(
            eval_str("(keymap-prefixes 'right-map)", &env, &ctx).unwrap(),
            before
        );
        press(&ctx, &env, KeyCode::F(9), plain());
        press(&ctx, &env, KeyCode::Char('a'), plain());
        press(&ctx, &env, KeyCode::F(8), plain());
        press(&ctx, &env, KeyCode::Char('r'), plain());
        press(&ctx, &env, KeyCode::Char('a'), plain());
        assert_eq!(text_of(&ctx), "RL");
    }

    // The F9 command would stop input before the second key.
    #[test]
    fn named_move_rejects_a_destination_hidden_by_a_shorter_command() {
        let (ctx, env) = editor_with("");
        eval_str(
            r#"(make-keymap 'probe-map)
               (define-prefix nil "<f8>" 'probe-map)
               (define-map-key 'probe-map "a" '(insert "A"))
               (define-key nil "<f9>" '(insert "X"))"#,
            &env,
            &ctx,
        )
        .unwrap();
        assert!(eval_str(r#"(remap-prefix nil "<f8>" "<f9> t")"#, &env, &ctx).is_err());
        press(&ctx, &env, KeyCode::F(8), plain());
        press(&ctx, &env, KeyCode::Char('a'), plain());
        press(&ctx, &env, KeyCode::F(9), plain());
        assert_eq!(text_of(&ctx), "AX");
    }

    #[test]
    fn named_move_checks_every_path_to_a_shared_parent() {
        let (ctx, env) = editor_with("");
        eval_str(
            r#"(make-keymap 'parent-map)
               (make-keymap 'child-map)
               (define-prefix nil "<f8>" 'parent-map)
               (define-prefix nil "<f9>" 'parent-map)
               (define-prefix 'parent-map "a" 'child-map)
               (define-map-key 'child-map "s" '(insert "S"))
               (define-key nil "<f9> b" '(insert "X"))"#,
            &env,
            &ctx,
        )
        .unwrap();
        let before = eval_str("(keymap-prefixes 'child-map)", &env, &ctx).unwrap();
        assert!(eval_str(r#"(remap-prefix 'parent-map "a" "b")"#, &env, &ctx).is_err());
        assert_eq!(
            eval_str("(keymap-prefixes 'child-map)", &env, &ctx).unwrap(),
            before
        );
        for f in [8, 9] {
            press(&ctx, &env, KeyCode::F(f), plain());
            press(&ctx, &env, KeyCode::Char('a'), plain());
            press(&ctx, &env, KeyCode::Char('s'), plain());
        }
        assert_eq!(text_of(&ctx), "SS");
    }

    // ---------------- the three-way decision ----------------

    #[test]
    fn a_sequence_runs_only_once_it_is_complete() {
        let (ctx, env) = editor_with("alpha beta");
        eval_str(
            "(defun mark-it () (set-mark)) (define-key nil \"C-x m\" 'mark-it)",
            &env,
            &ctx,
        )
        .expect("bind a two-key sequence");

        press(&ctx, &env, KeyCode::Char('x'), ctrl());
        assert!(
            ctx.with_buffer("*scratch*", |b| b.mark.is_none())
                .expect("*scratch*"),
            "the first key of a sequence must not run anything"
        );

        press(&ctx, &env, KeyCode::Char('m'), plain());
        assert!(
            ctx.with_buffer("*scratch*", |b| b.mark.is_some())
                .expect("*scratch*"),
            "the second key completes it"
        );
    }

    #[test]
    fn nested_prefixes_resolve_only_the_complete_sequence() {
        let (ctx, env) = editor_with("alpha beta");

        eval_str(
            r#"
        (defun nested-command ()
            (set-mark))

        (define-key nil "C-c w a" 'nested-command)
        "#,
            &env,
            &ctx,
        )
        .expect("bind a nested key sequence");

        // First prefix.
        press(&ctx, &env, KeyCode::Char('c'), ctrl());

        assert!(
            ctx.with_buffer("*scratch*", |b| b.mark.is_none())
                .expect("*scratch*"),
            "the first prefix must not execute a command"
        );

        // Second prefix.
        press(&ctx, &env, KeyCode::Char('w'), plain());

        assert!(
            ctx.with_buffer("*scratch*", |b| b.mark.is_none())
                .expect("*scratch*"),
            "the nested prefix must not execute a command"
        );

        // Complete sequence.
        press(&ctx, &env, KeyCode::Char('a'), plain());

        assert!(
            ctx.with_buffer("*scratch*", |b| b.mark.is_some())
                .expect("*scratch*"),
            "the complete sequence must execute the command"
        );

        assert_eq!(text_of(&ctx), "alpha beta");
    }

    #[test]
    fn bindings_sharing_a_nested_prefix_are_independent() {
        let (ctx, env) = editor_with("alpha beta");

        eval_str(
            r#"
        (define-key nil "C-c w f" 'forward-char)
        (define-key nil "C-c w b" 'backward-char)
        "#,
            &env,
            &ctx,
        )
        .expect("bind commands sharing a nested prefix");

        assert_eq!(point_1d(&ctx), 0);

        // C-c w f
        press(&ctx, &env, KeyCode::Char('c'), ctrl());
        press(&ctx, &env, KeyCode::Char('w'), plain());
        press(&ctx, &env, KeyCode::Char('f'), plain());

        assert_eq!(point_1d(&ctx), 1);

        // C-c w b
        press(&ctx, &env, KeyCode::Char('c'), ctrl());
        press(&ctx, &env, KeyCode::Char('w'), plain());
        press(&ctx, &env, KeyCode::Char('b'), plain());

        assert_eq!(point_1d(&ctx), 0);

        assert_eq!(text_of(&ctx), "alpha beta");
    }

    /// The first key of a sequence must not reach the buffer as text, which is
    /// what would happen if it fell through to the self-insert binding.
    #[test]
    fn a_prefix_key_inserts_nothing() {
        let (ctx, env) = editor_with("");
        eval_str(
            "(define-key nil \"C-x m\" 'beginning-of-buffer)",
            &env,
            &ctx,
        )
        .expect("bind");

        press(&ctx, &env, KeyCode::Char('x'), ctrl());
        assert_eq!(text_of(&ctx), "", "nothing typed, nothing inserted");
    }

    #[test]
    fn printable_mode_prefix_blocks_fallback_but_not_explicit_bindings() {
        let (ctx, env) = editor_with("");
        eval_str(
            r#"(make-mode 'sample-mode)
                    (set-major-mode 'sample-mode)
                    (define-key 'sample-mode "/ n" '(insert "local"))
                    (define-key nil "/ x" '(insert "global"))"#,
            &env,
            &ctx,
        )
        .unwrap();
        assert!(
            eval_str(r#"(key-binding "/")"#, &env, &ctx)
                .unwrap()
                .is_nil()
        );
        for c in "/n/x".chars() {
            press(&ctx, &env, KeyCode::Char(c), plain());
        }
        assert_eq!(text_of(&ctx), "localglobal");
        eval_str(r#"(define-key nil "/" '(insert "exact"))"#, &env, &ctx).unwrap();
        press(&ctx, &env, KeyCode::Char('/'), plain());
        assert_eq!(text_of(&ctx), "localglobalexact");
        eval_str(
            r#"(define-key nil "/" nil)
                    (define-key nil "/ x" nil)
                    (define-key 'sample-mode "/ n" nil)"#,
            &env,
            &ctx,
        )
        .unwrap();
        press(&ctx, &env, KeyCode::Char('/'), plain());
        assert_eq!(text_of(&ctx), "localglobalexact/");
    }

    #[test]
    fn an_unknown_continuation_is_reported_and_the_sequence_dropped() {
        let (ctx, env) = editor_with("");
        eval_str(
            "(define-key nil \"C-x m\" 'beginning-of-buffer)",
            &env,
            &ctx,
        )
        .expect("bind");

        press(&ctx, &env, KeyCode::Char('x'), ctrl());
        press(&ctx, &env, KeyCode::Char('z'), ctrl());
        assert!(
            ctx.get_echo_message().contains("is undefined"),
            "the user should be told: {:?}",
            ctx.get_echo_message()
        );

        // And the sequence is gone, so the next key starts afresh rather than
        // being read as a continuation of the abandoned one.
        press(&ctx, &env, KeyCode::Char('a'), plain());
        assert_eq!(text_of(&ctx), "a");
    }

    /// A key that begins a sequence must not stop being a binding in its own
    /// right elsewhere -- `C-x` as a prefix leaves plain `x` alone.
    #[test]
    fn binding_a_prefix_does_not_disturb_other_bindings() {
        let (ctx, env) = editor_with("");
        eval_str(
            "(define-key nil \"C-x m\" 'beginning-of-buffer)",
            &env,
            &ctx,
        )
        .expect("bind");

        press(&ctx, &env, KeyCode::Char('x'), plain());
        assert_eq!(text_of(&ctx), "x", "plain x still self-inserts");
    }

    /// A half-typed sequence has to be visible, or the editor looks hung.
    ///
    /// It travels in the frame rather than the echo area because it is state,
    /// not a message: a message expires, and a sequence that is still pending
    /// must not stop being shown while the editor is still waiting on it.
    #[test]
    fn a_pending_sequence_is_carried_in_the_frame() {
        let (ctx, env) = editor_with("");
        eval_str(
            "(define-key nil \"C-x m\" 'beginning-of-buffer)",
            &env,
            &ctx,
        )
        .expect("bind");
        assert_eq!(ctx.snapshot(&env, 80, 24).pending_input, "");

        press(&ctx, &env, KeyCode::Char('x'), ctrl());
        assert_eq!(
            ctx.snapshot(&env, 80, 24).pending_input,
            "C-x-",
            "spelt as the binding that completes it is written"
        );

        press(&ctx, &env, KeyCode::Char('m'), plain());
        assert_eq!(
            ctx.snapshot(&env, 80, 24).pending_input,
            "",
            "nothing is pending once the sequence completes"
        );
    }

    // ---------------- nested prefixes ----------------

    #[test]
    fn nested_prefixes_keep_the_complete_pending_sequence() {
        let (ctx, env) = editor_with("alpha beta");

        eval_str(
            r#"
        (define-key nil "C-c w f" 'forward-char)
        (define-key nil "C-c w b" 'backward-char)
        "#,
            &env,
            &ctx,
        )
        .expect("bind nested sequences");

        press(&ctx, &env, KeyCode::Char('c'), ctrl());

        assert_eq!(ctx.snapshot(&env, 80, 24).pending_input, "C-c-");

        press(&ctx, &env, KeyCode::Char('w'), plain());

        assert_eq!(ctx.snapshot(&env, 80, 24).pending_input, "C-c w-");

        assert_eq!(point_1d(&ctx), 0);
        assert_eq!(text_of(&ctx), "alpha beta");

        press(&ctx, &env, KeyCode::Char('f'), plain());

        assert_eq!(point_1d(&ctx), 1);
        assert_eq!(ctx.snapshot(&env, 80, 24).pending_input, "");

        press(&ctx, &env, KeyCode::Char('c'), ctrl());
        press(&ctx, &env, KeyCode::Char('w'), plain());
        press(&ctx, &env, KeyCode::Char('b'), plain());

        assert_eq!(point_1d(&ctx), 0);
        assert_eq!(text_of(&ctx), "alpha beta");
    }

    // ---------------- the machinery underneath ----------------

    /// A prefix key is not a command. Letting one through the command
    /// machinery would end the undo group being typed into -- silently, and
    /// nowhere near where it looks like a key-handling bug.
    ///
    /// The sequence is *abandoned* on purpose: a sequence that completes runs
    /// a command, and that command ends the group legitimately, which would
    /// hide the difference this is looking for.
    #[test]
    fn an_abandoned_sequence_does_not_break_the_undo_group_being_typed() {
        let (ctx, env) = editor_with("");
        eval_str(
            "(define-key nil \"C-x m\" 'beginning-of-buffer)",
            &env,
            &ctx,
        )
        .expect("bind");

        for c in "abc".chars() {
            press(&ctx, &env, KeyCode::Char(c), plain());
        }
        press(&ctx, &env, KeyCode::Char('x'), ctrl()); // starts a sequence
        press(&ctx, &env, KeyCode::Char('z'), ctrl()); // abandons it
        for c in "def".chars() {
            press(&ctx, &env, KeyCode::Char(c), plain());
        }
        assert_eq!(text_of(&ctx), "abcdef", "neither key reached the buffer");

        eval_str("(undo)", &env, &ctx).expect("undo");
        assert_eq!(
            text_of(&ctx),
            "",
            "the six characters were one run of typing: keys that ran no \
             command must not have split them into two undo steps"
        );
    }

    /// The same rule for the kill ring: keys that run no command must not end
    /// a run of kills and start a second ring entry.
    #[test]
    fn an_abandoned_sequence_does_not_break_a_run_of_kills() {
        let (ctx, env) = editor_with("one\ntwo\nthree\n");
        eval_str(
            include_str!("../../lisp/base/common-keymaps.lisp"),
            &env,
            &ctx,
        )
        .expect("common-keymaps.lisp must load");

        press(&ctx, &env, KeyCode::Char('k'), ctrl());
        press(&ctx, &env, KeyCode::Char('x'), ctrl()); // starts a sequence
        press(&ctx, &env, KeyCode::Char('z'), ctrl()); // abandons it
        press(&ctx, &env, KeyCode::Char('k'), ctrl());

        assert_eq!(
            text_of(&ctx),
            "two\nthree\n",
            "both kills should have happened"
        );
        assert_eq!(
            ctx.kill_ring_len(),
            1,
            "neither key was a command, so the run of kills continues"
        );
    }

    // ---------------- parsing and describing ----------------

    #[test]
    fn a_sequence_that_does_not_wholly_parse_binds_nothing() {
        let (ctx, env) = editor_with("");
        // `C-` is not a key. Binding `C-x` from this would define a prefix
        // that swallows every sequence starting with it. It is said, as an
        // error, and nothing is bound.
        let refused = eval_str(
            "(define-key nil \"C-x C-\" 'beginning-of-buffer)",
            &env,
            &ctx,
        );
        assert!(
            matches!(&refused, Err(EvalError::RuntimeMessage(why)) if why.contains("C-x C-")),
            "{refused:?}"
        );

        press(&ctx, &env, KeyCode::Char('x'), ctrl());
        assert!(
            ctx.get_echo_message().contains("is undefined"),
            "C-x should not have become a prefix: {:?}",
            ctx.get_echo_message()
        );
    }

    /// What the echo area shows has to be spelt the way the binding that
    /// completes it was written, or the hint does not help anyone.
    #[test]
    fn keys_are_described_the_way_bindings_are_written() {
        // Spelt out rather than round-tripped through the parser, so this
        // checks the printer rather than checking the two against each other.
        assert_eq!(
            describe_keys(&[KeyEvent {
                code: KeyCode::Char('x'),
                modifiers: ctrl()
            }]),
            "C-x"
        );
        assert_eq!(
            describe_keys(&[
                KeyEvent {
                    code: KeyCode::Char('x'),
                    modifiers: ctrl()
                },
                KeyEvent {
                    code: KeyCode::Char('f'),
                    modifiers: ctrl()
                },
            ]),
            "C-x C-f"
        );
        assert_eq!(
            describe_keys(&[KeyEvent {
                code: KeyCode::Char(' '),
                modifiers: ctrl()
            }]),
            "C-<space>"
        );
    }

    // ---------------- taking a binding away ----------------

    /// nil takes a binding away; once nothing is left under a prefix, the
    /// prefix goes too and the key is free again.
    #[test]
    fn define_key_with_nil_takes_a_binding_and_its_prefix_away() {
        let (ctx, env) = editor_with("");
        eval_str(
            r#"(define-key nil "C-c 1" 'end-of-line)
               (define-key nil "C-c 2" 'beginning-of-line)"#,
            &env,
            &ctx,
        )
        .expect("binding");
        let asked = |src: &str| eval_str(src, &env, &ctx).expect(src);

        assert!(asked(r#"(define-key nil "C-c 1" nil)"#).is_truthy());
        assert!(asked(r#"(key-binding "C-c 1")"#).is_nil());
        assert_eq!(
            asked(r#"(length (keys-with-prefix "C-c"))"#),
            LispExp::number(1.0),
            "C-c 2 is still bound"
        );

        asked(r#"(define-key nil "C-c 2" nil)"#);
        assert!(asked(r#"(keys-with-prefix "C-c")"#).is_nil());
        press(&ctx, &env, KeyCode::Char('c'), ctrl());
        assert_eq!(
            ctx.get_echo_message(),
            "C-c is undefined",
            "C-c leads nowhere now, so it is not waited on"
        );
    }

    /// Taken away from a mode, a key reaches the global keymap again.
    #[test]
    fn define_key_with_nil_in_a_mode_lets_the_global_binding_through() {
        let (ctx, env) = editor_with("");
        eval_str(
            r#"(make-mode 'probe-mode)
               (define-key 'probe-mode "<down>" 'end-of-line)"#,
            &env,
            &ctx,
        )
        .expect("binding");
        ctx.with_current_buffer_mut(|buf| buf.current_mode = "probe-mode".to_string());
        let source = || eval_str(r#"(nth 2 (key-binding "<down>"))"#, &env, &ctx).expect("asking");

        assert_eq!(source(), LispExp::string("mode".into()));
        eval_str(r#"(define-key 'probe-mode "<down>" nil)"#, &env, &ctx).expect("unbinding");
        assert_eq!(source(), LispExp::string("global".into()));
        assert!(
            eval_str(r#"(define-key 'no-such-mode "<down>" nil)"#, &env, &ctx).is_err(),
            "a mode that does not exist is refused, as an error"
        );
    }

    // -------------------- remapping a binding ----------------------------

    #[test]
    fn redefining_a_nested_binding_preserves_its_siblings() {
        let (ctx, env) = editor_with("alpha beta");

        eval_str(
            r#"
        (define-key nil "C-c w a" 'forward-char)
        (define-key nil "C-c w b" 'forward-char)

        (define-key nil "C-c w a" 'backward-char)
        "#,
            &env,
            &ctx,
        )
        .expect("redefine a nested binding");

        // The sibling binding must still work.
        press(&ctx, &env, KeyCode::Char('c'), ctrl());
        press(&ctx, &env, KeyCode::Char('w'), plain());
        press(&ctx, &env, KeyCode::Char('b'), plain());

        assert_eq!(point_1d(&ctx), 1);

        // The redefined binding must run the new command.
        press(&ctx, &env, KeyCode::Char('c'), ctrl());
        press(&ctx, &env, KeyCode::Char('w'), plain());
        press(&ctx, &env, KeyCode::Char('a'), plain());

        assert_eq!(point_1d(&ctx), 0);
        assert_eq!(text_of(&ctx), "alpha beta");
    }

    // ---------------- default bindings that are sequences ----------------

    #[test]
    fn the_prefixed_region_bindings_work() {
        let (ctx, env) = editor_with("alpha beta");
        eval_str(
            include_str!("../../lisp/base/common-keymaps.lisp"),
            &env,
            &ctx,
        )
        .expect("common-keymaps.lisp must load");

        // C-x h -- the whole buffer becomes the region.
        press(&ctx, &env, KeyCode::Char('x'), ctrl());
        press(&ctx, &env, KeyCode::Char('h'), plain());
        assert_eq!(
            eval_str("(region-end)", &env, &ctx).expect("region-end"),
            LispExp::number(10.0)
        );

        // C-x C-x -- point and mark swap.
        assert_eq!(point_1d(&ctx), 0);
        press(&ctx, &env, KeyCode::Char('x'), ctrl());
        press(&ctx, &env, KeyCode::Char('x'), ctrl());
        assert_eq!(point_1d(&ctx), 10, "point should be where the mark was");
    }

    #[test]
    fn the_listing_has_the_character_rule_once_and_no_character_on_its_own() {
        let (ctx, env) = editor_with("");
        assert_eq!(
            eval_str("(car (keymap-bindings))", &env, &ctx).unwrap(),
            eval_str(r#"(list "<char>" 'self-insert "global")"#, &env, &ctx).unwrap()
        );
        assert_eq!(
            eval_str(r#"(assoc "a" (keymap-bindings))"#, &env, &ctx).unwrap(),
            LispExp::nil()
        );
    }

    // ---------------- Delete, Home, End, the page keys, the function keys ----------------

    /// Each name parses, and the key it gives is described back by the same
    /// name: the one `describe-key` and the help pages show.
    #[test]
    fn the_editing_and_function_keys_have_names_that_read_back() {
        use crate::input::parse_key_sequence;
        for name in [
            "<delete>",
            "<insert>",
            "<home>",
            "<end>",
            "<prior>",
            "<next>",
            "<f1>",
            "<f12>",
            "<f35>",
            "C-<home>",
            "M-<f5>",
            "C-x <delete>",
        ] {
            let keys = parse_key_sequence(name).unwrap_or_else(|| panic!("{name} must parse"));
            assert_eq!(describe_keys(&keys), name);
        }
        // The names on the keys, and Emacs' other name for Delete.
        for (alias, name) in [
            ("<pageup>", "<prior>"),
            ("<pagedown>", "<next>"),
            ("<deletechar>", "<delete>"),
        ] {
            let keys = parse_key_sequence(alias).expect("an alias parses");
            assert_eq!(describe_keys(&keys), name);
        }
        for wrong in ["<f0>", "<f36>", "<f01>", "<f>", "<f+1>", "<fx>"] {
            assert_eq!(parse_key_sequence(wrong), None, "{wrong} is no key");
        }
    }

    #[test]
    fn the_editing_keys_do_what_their_emacs_keys_do() {
        let (ctx, env) = editor_with("one\ntwo\nthree");
        eval_str(
            include_str!("../../lisp/base/common-keymaps.lisp"),
            &env,
            &ctx,
        )
        .expect("common-keymaps.lisp must load");
        eval_str("(goto-char 5)", &env, &ctx).expect("into the second line");

        press(&ctx, &env, KeyCode::Home, plain());
        assert_eq!(point_1d(&ctx), 4, "Home goes to the start of the line");
        press(&ctx, &env, KeyCode::End, plain());
        assert_eq!(point_1d(&ctx), 7, "End to its end");
        press(&ctx, &env, KeyCode::Home, ctrl());
        assert_eq!(point_1d(&ctx), 0, "C-Home to the start of the buffer");
        press(&ctx, &env, KeyCode::Delete, plain());
        assert_eq!(text_of(&ctx), "ne\ntwo\nthree", "Delete deletes forward");
        press(&ctx, &env, KeyCode::End, ctrl());
        assert_eq!(point_1d(&ctx), 12, "C-End to the end of the buffer");

        for (key, command) in [
            ("<next>", "scroll-up-command"),
            ("<prior>", "scroll-down-command"),
        ] {
            assert_eq!(
                eval_str(
                    &format!(r#"(car (nth 1 (key-binding "{key}")))"#),
                    &env,
                    &ctx
                )
                .expect("key-binding"),
                LispExp::symbol(command.into()),
                "{key} scrolls as C-v and M-v do"
            );
        }
    }

    #[test]
    fn key_names_accept_multibyte_characters_after_modifiers() {
        use crate::input::parse_key_sequence;
        for text in ["€", "C-€", "M-😀", "a €"] {
            let keys = parse_key_sequence(text).expect("a valid key sequence");
            assert_eq!(describe_keys(&keys), text);
        }
        assert!(parse_key_sequence("a€").is_none());
    }

    // ---------------- modifiers in any order ----------------

    /// One prefix only was read: `M-C-x` and `C-S-a` were not keys, and
    /// `define-key` said so to the log alone.
    #[test]
    fn modifiers_are_read_in_any_order_each_once() {
        use crate::input::parse_key;
        let key = |code, ctrl, alt| KeyEvent {
            code,
            modifiers: KeyModifiers {
                ctrl,
                alt,
                shift: false,
            },
        };
        assert_eq!(parse_key("M-C-x"), parse_key("C-M-x"));
        assert_eq!(
            parse_key("M-C-x"),
            Some(key(KeyCode::Char('x'), true, true))
        );
        assert_eq!(
            parse_key("C-S-a"),
            Some(key(KeyCode::Char('A'), true, false))
        );
        assert_eq!(
            parse_key("S-a"),
            Some(key(KeyCode::Char('A'), false, false))
        );
        assert_eq!(parse_key("C--"), Some(key(KeyCode::Char('-'), true, false)));
        let shift_tab = parse_key("S-<tab>").expect("a key");
        assert!(shift_tab.modifiers.shift && shift_tab.code == KeyCode::Tab);
        assert_eq!(parse_key("C-C-x"), None, "Control twice");
        assert_eq!(parse_key("S-1"), None, "1 has no capital");
    }

    #[test]
    fn a_binding_written_m_c_runs_on_control_meta() {
        let (ctx, env) = editor_with("");
        eval_str("(define-key nil \"M-C-y\" '(insert \"done\"))", &env, &ctx).expect("binding");
        press(
            &ctx,
            &env,
            KeyCode::Char('y'),
            KeyModifiers {
                ctrl: true,
                alt: true,
                shift: false,
            },
        );
        assert_eq!(text_of(&ctx), "done");
    }

    #[test]
    fn a_binding_in_a_mode_that_does_not_exist_is_an_error() {
        let (ctx, env) = editor_with("");
        for call in [
            "(define-key 'no-such-mode \"C-c a\" 'forward-char)",
            "(define-key 'no-such-mode \"<char>\" 'self-insert)",
        ] {
            assert!(eval_str(call, &env, &ctx).is_err(), "{call}");
        }
    }

    // ----------------------------------------------------------------
    // Named keymaps from Lisp
    // ----------------------------------------------------------------

    #[test]
    fn lisp_can_define_a_named_keymap() {
        let (ctx, env) = editor_with("");

        eval_str(
            r#"
        (make-keymap 'command-map)
        (define-prefix nil "C-c" 'command-map)
        (define-map-key 'command-map "a" '(insert "A"))
        "#,
            &env,
            &ctx,
        )
        .unwrap();

        press(&ctx, &env, KeyCode::Char('c'), ctrl());

        assert_eq!(text_of(&ctx), "");

        press(&ctx, &env, KeyCode::Char('a'), plain());

        assert_eq!(text_of(&ctx), "A");
    }

    #[test]
    fn mode_prefixes_follow_nested_edits_only_while_active() {
        let (ctx, env) = editor_with("");
        eval_str(
            r#"(make-mode 'reader)
               (make-keymap 'tools)
               (make-keymap 'files)
               (define-mode-prefix 'reader "x" 'tools)
               (define-prefix 'tools "f" 'files)
               (define-map-key 'files "s" '(insert "A"))
               (set-local-keymap 'reader)"#,
            &env,
            &ctx,
        )
        .unwrap();
        let type_keys = |keys: &str| {
            for c in keys.chars() {
                press(&ctx, &env, KeyCode::Char(c), plain());
            }
        };
        type_keys("xfs");
        assert_eq!(text_of(&ctx), "A");
        eval_str(
            r#"(remap-prefix 'tools "f" "b")
               (define-map-key 'files "s" '(insert "B"))"#,
            &env,
            &ctx,
        )
        .unwrap();
        assert!(eval_str(r#"(define-mode-prefix 'reader "x" 'missing)"#, &env, &ctx).is_err());
        type_keys("xbs");
        assert_eq!(text_of(&ctx), "AB");
        eval_str(r#"(define-mode-prefix 'reader "x" nil)"#, &env, &ctx).unwrap();
        assert!(
            eval_str(r#"(keys-with-prefix "x")"#, &env, &ctx)
                .unwrap()
                .is_nil()
        );
    }

    #[test]
    fn declaring_a_named_keymap_again_preserves_bindings() {
        let (ctx, env) = editor_with("");

        eval_str(
            r#"
        (make-keymap 'command-map)
        (define-map-key 'command-map "a" '(insert "A"))

        (make-keymap 'command-map)
        (define-map-key 'command-map "b" '(insert "B"))

        (define-prefix nil "C-c" 'command-map)
        "#,
            &env,
            &ctx,
        )
        .unwrap();

        for key in ['a', 'b'] {
            press(&ctx, &env, KeyCode::Char('c'), ctrl());
            press(&ctx, &env, KeyCode::Char(key), plain());
        }

        assert_eq!(text_of(&ctx), "AB");
    }

    #[test]
    fn lisp_can_share_a_named_keymap_between_prefixes() {
        let (ctx, env) = editor_with("");

        eval_str(
            r#"
        (make-keymap 'command-map)

        (define-prefix nil "C-c" 'command-map)
        (define-prefix nil "C-z" 'command-map)

        (define-map-key 'command-map "a" '(insert "A"))
        "#,
            &env,
            &ctx,
        )
        .unwrap();

        for prefix in ['c', 'z'] {
            press(&ctx, &env, KeyCode::Char(prefix), ctrl());

            press(&ctx, &env, KeyCode::Char('a'), plain());
        }

        assert_eq!(text_of(&ctx), "AA");
    }

    #[test]
    fn lisp_can_define_nested_named_keymaps() {
        let (ctx, env) = editor_with("");

        eval_str(
            r#"
        (make-keymap 'command-map)
        (make-keymap 'tools-map)

        (define-prefix nil "C-c" 'command-map)
        (define-prefix 'command-map "t" 'tools-map)

        (define-map-key 'tools-map "a" '(insert "Tool"))
        "#,
            &env,
            &ctx,
        )
        .unwrap();

        press(&ctx, &env, KeyCode::Char('c'), ctrl());
        press(&ctx, &env, KeyCode::Char('t'), plain());
        press(&ctx, &env, KeyCode::Char('a'), plain());

        assert_eq!(text_of(&ctx), "Tool");
    }

    #[test]
    fn lisp_can_extend_a_named_keymap_from_a_mode() {
        let (ctx, env) = editor_with("");

        eval_str(
            r#"
        (make-keymap 'command-map)
        (define-prefix nil "C-c" 'command-map)

        (define-map-key 'command-map "a" '(insert "A"))

        (make-mode 'sample-mode)

        (define-map-key
            'command-map "b" '(insert "B") 'sample-mode)

        (set-major-mode 'sample-mode)
        "#,
            &env,
            &ctx,
        )
        .unwrap();

        for key in ['a', 'b'] {
            press(&ctx, &env, KeyCode::Char('c'), ctrl());
            press(&ctx, &env, KeyCode::Char(key), plain());
        }

        assert_eq!(text_of(&ctx), "AB");
    }

    #[test]
    fn nil_removes_a_named_keymap_binding() {
        let (ctx, env) = editor_with("");

        eval_str(
            r#"
        (make-keymap 'command-map)
        (define-prefix nil "C-c" 'command-map)

        (define-map-key 'command-map "a" '(insert "A"))
        (define-map-key 'command-map "b" '(insert "B"))

        (define-map-key 'command-map "a" nil)
        "#,
            &env,
            &ctx,
        )
        .unwrap();

        assert!(
            eval_str(r#"(key-binding "C-c a")"#, &env, &ctx,)
                .unwrap()
                .is_nil()
        );

        press(&ctx, &env, KeyCode::Char('c'), ctrl());
        press(&ctx, &env, KeyCode::Char('b'), plain());

        assert_eq!(text_of(&ctx), "B");
    }

    #[test]
    fn a_named_keymap_can_move_between_prefixes_from_lisp() {
        let (ctx, env) = editor_with("");

        eval_str(
            r#"
        (make-keymap 'command-map)

        (define-prefix nil "C-c" 'command-map)

        (define-map-key 'command-map "a" '(insert "A"))

        (define-prefix nil "C-c" nil)
        (define-prefix nil "C-z" 'command-map)
        "#,
            &env,
            &ctx,
        )
        .unwrap();

        assert!(
            eval_str(r#"(key-binding "C-c a")"#, &env, &ctx,)
                .unwrap()
                .is_nil()
        );

        press(&ctx, &env, KeyCode::Char('z'), ctrl());
        press(&ctx, &env, KeyCode::Char('a'), plain());

        assert_eq!(text_of(&ctx), "A");
    }

    #[test]
    fn lisp_rejects_circular_named_keymaps() {
        let (ctx, env) = editor_with("");

        eval_str(
            r#"
        (make-keymap 'map-a)
        (make-keymap 'map-b)

        (define-prefix 'map-a "a" 'map-b)
        "#,
            &env,
            &ctx,
        )
        .unwrap();

        let result = eval_str(r#"(define-prefix 'map-b "b" 'map-a)"#, &env, &ctx);

        assert!(result.is_err());

        // The failed definition must not remain installed.
        eval_str(
            r#"
        (define-prefix nil "C-c" 'map-a)
        (define-map-key 'map-b "x" '(insert "X"))
        "#,
            &env,
            &ctx,
        )
        .unwrap();

        press(&ctx, &env, KeyCode::Char('c'), ctrl());
        press(&ctx, &env, KeyCode::Char('a'), plain());
        press(&ctx, &env, KeyCode::Char('x'), plain());

        assert_eq!(text_of(&ctx), "X");
    }

    #[test]
    fn named_keymap_primitives_reject_invalid_arguments() {
        let (ctx, env) = editor_with("");

        eval_str("(make-keymap 'command-map)", &env, &ctx).unwrap();

        for expression in [
            "(make-keymap nil)",
            "(make-keymap 123)",
            r#"(make-keymap "")"#,
            r#"(define-prefix nil "C-c" 'missing-map)"#,
            r#"(define-prefix nil "C-" 'command-map)"#,
            r#"(define-mode-prefix 'missing "x" 'command-map)"#,
            r#"(set-prefix-hint "g" '(("x y" . "invalid")))"#,
            r#"(set-prefix-hint "g" 'invalid)"#,
            r#"(define-map-key 'missing-map "a" 'forward-char)"#,
            r#"(define-map-key 'command-map "C-" 'forward-char)"#,
            r#"(define-map-key 'command-map "a" 'forward-char 'missing-mode)"#,
        ] {
            assert!(
                eval_str(expression, &env, &ctx).is_err(),
                "{expression} should fail"
            );
        }
    }

    #[test]
    fn lisp_remap_prefix_moves_every_command() {
        let (ctx, env) = editor_with("");

        eval_str(
            r#"
        (make-keymap 'command-map)

        (define-prefix nil "C-c" 'command-map)

        (define-map-key 'command-map "a" '(insert "A"))
        (define-map-key 'command-map "b" '(insert "B"))

        (remap-prefix nil "C-c" "C-z")
        "#,
            &env,
            &ctx,
        )
        .unwrap();

        for key in ['a', 'b'] {
            press(&ctx, &env, KeyCode::Char('z'), ctrl());
            press(&ctx, &env, KeyCode::Char(key), plain());
        }

        assert_eq!(text_of(&ctx), "AB");

        assert!(
            eval_str(r#"(key-binding "C-c a")"#, &env, &ctx,)
                .unwrap()
                .is_nil()
        );
    }

    #[test]
    fn lisp_remap_prefix_moves_mode_extensions() {
        let (ctx, env) = editor_with("");

        eval_str(
            r#"
        (make-mode 'sample-mode)
        (make-keymap 'command-map)

        (define-prefix nil "C-c" 'command-map)

        (define-map-key 'command-map "a" '(insert "A"))

        (define-map-key
            'command-map "b" '(insert "B") 'sample-mode)

        (set-major-mode 'sample-mode)

        (remap-prefix nil "C-c" "C-z")
        "#,
            &env,
            &ctx,
        )
        .unwrap();

        for key in ['a', 'b'] {
            press(&ctx, &env, KeyCode::Char('z'), ctrl());
            press(&ctx, &env, KeyCode::Char(key), plain());
        }

        assert_eq!(text_of(&ctx), "AB");

        assert!(
            eval_str(r#"(key-binding "C-c b")"#, &env, &ctx,)
                .unwrap()
                .is_nil()
        );
    }

    #[test]
    fn lisp_can_remap_a_nested_prefix() {
        let (ctx, env) = editor_with("");

        eval_str(
            r#"
        (make-keymap 'command-map)
        (make-keymap 'tools-map)

        (define-prefix nil "C-c" 'command-map)
        (define-prefix 'command-map "t" 'tools-map)

        (define-map-key 'tools-map "a" '(insert "Tool"))

        (remap-prefix 'command-map "t" "m")
        "#,
            &env,
            &ctx,
        )
        .unwrap();

        press(&ctx, &env, KeyCode::Char('c'), ctrl());
        press(&ctx, &env, KeyCode::Char('m'), plain());
        press(&ctx, &env, KeyCode::Char('a'), plain());

        assert_eq!(text_of(&ctx), "Tool");

        assert!(
            eval_str(r#"(key-binding "C-c t a")"#, &env, &ctx,)
                .unwrap()
                .is_nil()
        );
    }

    #[test]
    fn a_moved_prefix_leaves_its_old_key_free() {
        let (ctx, env) = editor_with("");

        eval_str(
            r#"
        (make-keymap 'command-map)

        (define-prefix nil "C-c" 'command-map)

        (define-map-key 'command-map "a" '(insert "A"))

        (remap-prefix nil "C-c" "C-z")

        (define-key nil "C-c" '(insert "Copy"))
        "#,
            &env,
            &ctx,
        )
        .unwrap();

        press(&ctx, &env, KeyCode::Char('c'), ctrl());

        assert_eq!(text_of(&ctx), "Copy");

        press(&ctx, &env, KeyCode::Char('z'), ctrl());
        press(&ctx, &env, KeyCode::Char('a'), plain());

        assert_eq!(text_of(&ctx), "CopyA");
    }

    #[test]
    fn a_failed_lisp_remap_keeps_the_original_prefix() {
        let (ctx, env) = editor_with("");

        eval_str(
            r#"
        (make-keymap 'command-map)

        (define-prefix nil "C-c" 'command-map)

        (define-map-key 'command-map "a" '(insert "A"))

        (define-key nil "C-z" '(insert "Z"))
        "#,
            &env,
            &ctx,
        )
        .unwrap();

        let result = eval_str(r#"(remap-prefix nil "C-c" "C-z")"#, &env, &ctx);

        assert!(result.is_err());

        press(&ctx, &env, KeyCode::Char('c'), ctrl());
        press(&ctx, &env, KeyCode::Char('a'), plain());

        press(&ctx, &env, KeyCode::Char('z'), ctrl());

        assert_eq!(text_of(&ctx), "AZ");
    }
}
