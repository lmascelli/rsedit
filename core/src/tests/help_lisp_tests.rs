//! The help pages: what goes on them, made of the editor's own answers, and
//! getting back. `describe-key` is tested with keys pressed.
//!
//! Design: `doc/architettura-editor.typ, <mod-help>`.
#[cfg(test)]
mod tests {
    use crate::editor::{EditorState, create_global_env};
    use crate::input::{KeyCode, KeyEvent, KeyModifiers};
    use crate::{ELispExp, buffer::gap_buffer::GapBuffer};
    use risp::{Env, LispExp, Parser, eval};
    use std::sync::Arc;

    type Ctx = EditorState<GapBuffer>;

    /// The modules a help page needs under it: `defcommand`, `message`, the
    /// keymaps it reports on, the minibuffer its prompts open, the wrapping
    /// its buffer starts with, and the manual it hands `C-h m` to.
    const SHIPPED: [(&str, &str); 8] = [
        ("commands", include_str!("../../lisp/base/commands.lisp")),
        ("debug", include_str!("../../lisp/base/debug.lisp")),
        (
            "common-keymaps",
            include_str!("../../lisp/base/common-keymaps.lisp"),
        ),
        ("indent", include_str!("../../lisp/base/indent.lisp")),
        (
            "minibuffer",
            include_str!("../../lisp/base/minibuffer.lisp"),
        ),
        (
            "visual-line",
            include_str!("../../lisp/features/visual-line.lisp"),
        ),
        ("manpage", include_str!("../../lisp/features/manpage.lisp")),
        ("help", include_str!("../../lisp/features/help.lisp")),
    ];

    fn editor() -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        env.set_variable("frame-width".into(), LispExp::number(80.0));
        env.set_variable("frame-height".into(), LispExp::number(24.0));
        for (name, source) in SHIPPED {
            let ast = Parser::new(&format!("(progn {source})"))
                .next()
                .unwrap_or_else(|why| panic!("{name}.lisp must parse: {why:?}"));
            eval(&ast, env.clone(), &ctx)
                .unwrap_or_else(|why| panic!("loading {name}.lisp: {why:?}"));
        }
        (ctx, env)
    }

    fn run(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> LispExp<Ctx> {
        let ast = Parser::new(&format!("(progn {src})"))
            .next()
            .expect("the test must parse");
        eval(&ast, env.clone(), ctx).unwrap_or_else(|why| panic!("evaluating {src}: {why:?}"))
    }

    /// What the help buffer says.
    fn page(ctx: &Ctx) -> String {
        ctx.with_buffer("*Help*", |buf| buf.text.to_string())
            .unwrap_or_default()
    }

    fn press(ch: char, ctrl: bool, ctx: &Ctx, env: &Arc<Env<Ctx>>) {
        ctx.handle_key_event(
            KeyEvent {
                code: KeyCode::Char(ch),
                modifiers: KeyModifiers {
                    ctrl,
                    ..KeyModifiers::default()
                },
            },
            env,
        );
    }

    fn assert_says(page: &str, what: &str) {
        assert!(page.contains(what), "the page should say {what:?}:\n{page}");
    }

    // ----------------------------------------------------------------
    // A function
    // ----------------------------------------------------------------

    fn help_prompt(key: char, ctx: &Ctx, env: &Arc<Env<Ctx>>) -> String {
        press('h', true, ctx, env);
        press(key, false, ctx, env);
        assert!(ctx.minibuffer_is_open());
        let LispExp::String(input) = run("(buffer-string)", env, ctx) else {
            panic!("expected prompt text");
        };
        input.to_string()
    }

    #[test]
    fn describe_function_starts_with_the_whole_name_and_return_accepts_it() {
        let (ctx, env) = editor();
        run(r#"(insert "(find-file path)") (goto-char 4)"#, &env, &ctx);
        assert_eq!(help_prompt('f', &ctx, &env), "find-file");
        run("(minibuffer-confirm)", &env, &ctx);
        assert_says(&page(&ctx), "(find-file PATH)");
    }

    #[test]
    fn describe_variable_starts_with_an_editable_name_even_when_its_value_is_nil() {
        let (ctx, env) = editor();
        run(
            r#"(defvar probe-value nil) (defvar probe-value-two 42)
               (insert "probe-value")"#,
            &env,
            &ctx,
        );
        assert_eq!(help_prompt('v', &ctx, &env), "probe-value");
        run(r#"(insert "-two") (minibuffer-confirm)"#, &env, &ctx);
        assert_says(&page(&ctx), "Value: 42");
    }

    #[test]
    fn help_prompts_only_offer_exact_names_in_the_requested_namespace() {
        let (ctx, env) = editor();
        run(
            r#"(put 'documented-only 'variable-documentation "No value yet.")
               (defun probe-both () 1) (defvar probe-both 2)"#,
            &env,
            &ctx,
        );
        for (text, function, variable) in [
            ("save-match-data", true, false),
            ("after-save-hook", false, true),
            ("documented-only", false, true),
            ("help-key", false, true),
            ("probe-both", true, true),
            ("find-fil", false, false),
            ("unknown-probe-name", false, false),
            ("  ", false, false),
        ] {
            run(&format!(r#"(clear-buffer) (insert "{text}")"#), &env, &ctx);
            for (key, valid) in [('f', function), ('v', variable)] {
                assert_eq!(
                    help_prompt(key, &ctx, &env),
                    if valid { text } else { "" },
                    "C-h {key} on {text:?}"
                );
                run("(minibuffer-cancel)", &env, &ctx);
            }
        }
    }

    #[test]
    fn a_command_links_to_its_declaration_in_the_already_open_file() {
        let (ctx, env) = editor();
        let dir = demo_pages("source", &ctx, &env);
        let path = dir.0.join("sorgente è.lisp");
        // The character before the declaration takes two bytes. Count scalars.
        let source = ";; test\n\"è\" (defcommand source-probe () nil \"A command.\" 42)\n";
        std::fs::write(&path, source).unwrap();
        env.set_variable(
            "probe-file".into(),
            LispExp::string(path.display().to_string()),
        );
        run(
            "(eval-file probe-file) (find-file probe-file) (goto-char 0)",
            &env,
            &ctx,
        );
        let buffer = ctx.get_current_buffer_name();
        press('h', true, &ctx, &env);
        press('f', false, &ctx, &env);
        run(
            r#"(insert "source-probe") (minibuffer-confirm)"#,
            &env,
            &ctx,
        );
        assert_says(&page(&ctx), &format!("Defined in: {}:2:5", path.display()));
        run("(goto-line 2)", &env, &ctx);
        press('K', false, &ctx, &env);
        assert_eq!(ctx.get_current_buffer_name(), buffer);
        assert_eq!(
            run("(point)", &env, &ctx),
            LispExp::number(";; test\n\"è\" ".chars().count() as f64)
        );
    }

    #[test]
    fn a_macro_completes_and_return_opens_its_file_from_help_history() {
        let (ctx, env) = editor();
        let dir = demo_pages("macro-source", &ctx, &env);
        let path = dir.0.join("macro.lisp");
        std::fs::write(&path, ";; test\n  (defmacro probe-macro () 42)").unwrap();
        ctx.eval_file(path.to_str().unwrap(), env.clone()).unwrap();
        let candidates = run(r#"(help--function-candidates "probe-macro")"#, &env, &ctx);
        assert!(names(&candidates).contains(&"probe-macro".to_string()));
        run(
            "(help-function 'probe-macro) (help-function 'car) (help-back)",
            &env,
            &ctx,
        );
        assert_says(&page(&ctx), &format!("Defined in: {}:2:3", path.display()));
        run("(goto-line 2)", &env, &ctx);
        ctx.handle_key_event(
            KeyEvent {
                code: KeyCode::Enter,
                modifiers: KeyModifiers::default(),
            },
            &env,
        );
        assert_eq!(ctx.get_current_buffer_name(), "macro.lisp");
        assert_eq!(run("(point)", &env, &ctx), LispExp::number(10.0));
    }

    #[test]
    fn a_stale_source_link_does_not_open_an_empty_buffer_or_an_old_definition() {
        let (ctx, env) = editor();
        let dir = demo_pages("removed-source", &ctx, &env);
        let path = dir.0.join("probe.lisp");
        std::fs::write(&path, "(defun probe () 1)").unwrap();
        ctx.eval_file(path.to_str().unwrap(), env.clone()).unwrap();
        run("(help-function 'probe) (goto-line 2)", &env, &ctx);
        assert_says(&page(&ctx), "Defined in: ");
        std::fs::remove_file(&path).unwrap();
        run("(help-follow)", &env, &ctx);
        assert_eq!(ctx.get_current_buffer_name(), "*Help*");
        assert!(run("(function-source 'probe)", &env, &ctx).is_nil());
        std::fs::write(&path, "(defun probe () 1)").unwrap();
        run("(defun probe () 2) (help-follow)", &env, &ctx);
        assert_eq!(ctx.get_current_buffer_name(), "*Help*");
        run("(help-function 'probe)", &env, &ctx);
        assert!(!page(&ctx).contains("Defined in: "));
    }

    #[test]
    fn a_function_page_carries_its_signature_its_keys_and_its_documentation() {
        let (ctx, env) = editor();
        run(r#"(help-function "find-file")"#, &env, &ctx);
        let page = page(&ctx);
        assert_says(&page, "find-file");
        // Bound in common-keymaps, and a command that asks for a file name.
        assert_says(&page, "Bound to: C-x C-f");
        assert_says(&page, "A command. Its arguments: a file name (Find file:).");
        assert!(
            !page.contains("fFind"),
            "the code an argument is declared with is not for the reader:\n{page}"
        );
    }

    /// The codes are how a command declares its arguments, \"sReplace: \" and
    /// the rest; somebody reading its page wants to know what it will ask.
    #[test]
    fn a_commands_arguments_are_told_in_words_rather_than_codes() {
        let (ctx, env) = editor();
        run(r#"(help-function "query-replace")"#, &env, &ctx);
        assert_says(
            &page(&ctx),
            "Its arguments: a string (Replace:), a string (With:).",
        );
        run(r#"(help-function "next-line")"#, &env, &ctx);
        assert_says(&page(&ctx), "Its arguments: the prefix count.");
    }

    #[test]
    fn a_lisp_functions_signature_comes_from_its_parameter_list() {
        let (ctx, env) = editor();
        run(
            r#"(defun greet (who &optional loudly) "Say hello." nil)
               (help-function "greet")"#,
            &env,
            &ctx,
        );
        let page = page(&ctx);
        assert_says(&page, "(greet who &optional loudly)");
        assert_says(&page, "Say hello.");
    }

    #[test]
    fn a_primitives_signature_comes_from_the_first_line_of_its_documentation() {
        // A primitive is a Rust function with no parameter list to read:
        // `function-arglist` reads its parameters in the call its docstring
        // begins with, which is written there for exactly this reason.
        let (ctx, env) = editor();
        run(r#"(help-function "goto-char")"#, &env, &ctx);
        assert_says(&page(&ctx), "(goto-char POSITION)");
    }

    /// A primitive's documentation begins with its call, which the page has
    /// already shown on a line of its own: said once, not twice.
    #[test]
    fn a_primitives_call_is_shown_once() {
        let (ctx, env) = editor();
        run(r#"(help-function "goto-char")"#, &env, &ctx);
        let page = page(&ctx);
        assert_eq!(page.matches("(goto-char POSITION)").count(), 1, "{page}");
        assert!(
            page.lines().any(|line| line.starts_with("Move point")),
            "the documentation from its first word:\n{page}"
        );
    }

    /// A keyword among a primitive's arguments has a colon of its own, which
    /// does not end the call.
    #[test]
    fn a_primitives_call_with_keywords_is_shown_whole() {
        let (ctx, env) = editor();
        run(r#"(help-function "buffer-create")"#, &env, &ctx);
        let page = page(&ctx);
        assert_says(
            &page,
            "(buffer-create NAME &optional MODE &key :mode :role)",
        );
        assert!(!page.contains("): Make"), "{page}");
    }

    /// Opening the help buffer turns on the wrapping of long lines, which
    /// nobody asked for: it does not say so in the echo area.
    #[test]
    fn a_help_page_does_not_announce_its_wrapping() {
        let (ctx, env) = editor();
        run(r#"(message "")"#, &env, &ctx);
        run(r#"(help-function "goto-char")"#, &env, &ctx);
        assert!(
            !ctx.get_echo_message().contains("visual-line-mode"),
            "{:?}",
            ctx.get_echo_message()
        );
        assert!(
            run(r#"(minor-mode-p 'visual-line-mode)"#, &env, &ctx).is_truthy(),
            "and long lines wrap"
        );
    }

    /// A macro gets a page of its own. It got the page of a name that is no
    /// function at all, because `function-doc' knows only functions.
    #[test]
    fn a_macro_page_carries_its_arguments_and_its_documentation() {
        let (ctx, env) = editor();
        run(r#"(help-function "save-match-data")"#, &env, &ctx);
        let page = page(&ctx);
        assert_says(&page, "(save-match-data &rest body)");
        assert_says(&page, "A macro");
        assert_says(&page, "Run BODY, then put the match data back");
        assert_says(&page, "Manual: matching-from-lisp");
        assert!(!page.contains("is not a function"), "{page}");
    }

    #[test]
    fn a_name_that_is_no_function_gets_a_page_saying_so() {
        // Not an empty page: a page with nothing on it reads as "this exists
        // and is undocumented", which is a different and much more confusing
        // answer than "there is no such thing".
        let (ctx, env) = editor();
        run(r#"(help-function "no-such-function")"#, &env, &ctx);
        assert_says(&page(&ctx), "no-such-function is not a function.");
    }

    // ----------------------------------------------------------------
    // A variable
    // ----------------------------------------------------------------

    #[test]
    fn a_variable_page_carries_its_value_and_its_documentation() {
        let (ctx, env) = editor();
        run(
            r#"(defvar fill-column 70 "Where lines are wrapped.")
               (help-variable "fill-column")"#,
            &env,
            &ctx,
        );
        let page = page(&ctx);
        assert_says(&page, "Value: 70");
        assert_says(&page, "Where lines are wrapped.");
    }

    #[test]
    fn a_documented_variable_with_no_value_says_which_of_the_two_it_is() {
        // Documented and bound are separate questions -- see `variable-doc`
        // -- and printing "Value: nil" for a variable nothing has set would
        // be inventing a value it does not have.
        let (ctx, env) = editor();
        run(
            r#"(defvar never-set nil "Set by whatever runs first.")
               (help-variable "never-set")"#,
            &env,
            &ctx,
        );
        assert_says(&page(&ctx), "Value: nil");

        run(
            r#"(put 'unbound-but-known 'variable-documentation "Documented, unset.")
               (help-variable "unbound-but-known")"#,
            &env,
            &ctx,
        );
        assert_says(&page(&ctx), "Not set.");
    }

    // ----------------------------------------------------------------
    // A key
    // ----------------------------------------------------------------

    #[test]
    fn describe_key_reports_the_binding_the_keys_would_have_run() {
        let (ctx, env) = editor();
        run("(describe-key)", &env, &ctx);
        press('x', true, &ctx, &env);
        press('f', true, &ctx, &env);
        let page = page(&ctx);
        assert_says(&page, "Key: C-x C-f");
        assert_says(&page, "runs find-file");
        assert_says(&page, "global keymap");
        // And the function's own page is folded in, so looking up a key
        // answers the question the key was being looked up for.
        assert_says(&page, "A command. Its arguments:");
    }

    #[test]
    fn describe_key_reports_the_mode_binding_where_a_mode_has_one() {
        // The failure the whole mechanism exists to prevent: reporting the
        // global binding while the mode's is what runs.
        let (ctx, env) = editor();
        run(
            r#"(define-key nil "C-c 8" 'global-answer)
               (make-mode 'probe-mode)
               (define-key 'probe-mode "C-c 8" 'mode-answer)
               (buffer-create "*probe*" 'probe-mode)
               (switch-to-buffer "*probe*")
               (describe-key)"#,
            &env,
            &ctx,
        );
        press('c', true, &ctx, &env);
        press('8', false, &ctx, &env);
        let page = page(&ctx);
        assert_says(&page, "runs mode-answer");
        assert_says(&page, "mode keymap");
    }

    #[test]
    fn describe_key_on_an_unbound_key_says_so_rather_than_typing_it() {
        let (ctx, env) = editor();
        run("(describe-key)", &env, &ctx);
        ctx.handle_key_event(
            KeyEvent {
                code: KeyCode::Char('y'),
                modifiers: KeyModifiers {
                    ctrl: true,
                    alt: true,
                    ..KeyModifiers::default()
                },
            },
            &env,
        );
        assert_says(&page(&ctx), "C-M-y is not bound to anything.");
    }

    #[test]
    fn describe_key_names_the_prefix_argument_for_what_it_is() {
        let (ctx, env) = editor();
        run("(describe-key)", &env, &ctx);
        press('u', true, &ctx, &env);
        assert_says(&page(&ctx), "C-u is read as a prefix argument.");
    }

    // ----------------------------------------------------------------
    // Half-way through a prefix
    // ----------------------------------------------------------------

    #[test]
    fn the_help_key_during_a_prefix_says_what_the_prefix_continues_with() {
        // End to end through the real key path: `C-x` is pending, `C-h` is
        // bound to nothing after it, and the editor turns that into a
        // question instead of "C-x C-h is undefined".
        let (ctx, env) = editor();
        press('x', true, &ctx, &env);
        press('h', true, &ctx, &env);
        let page = page(&ctx);
        assert_says(&page, "C-x continues with:");
        assert_says(&page, "C-x C-f");
    }

    #[test]
    fn the_help_key_follows_the_variable_that_names_it() {
        // Moving the prefix has to move the prefix help too, or the one
        // person who had to move it loses the feature silently.
        let (ctx, env) = editor();
        run(r#"(setq help-key "C-c j") (install-help-keys)"#, &env, &ctx);
        press('x', true, &ctx, &env);
        press('h', true, &ctx, &env);
        assert_eq!(page(&ctx), "", "C-h should no longer ask anything");

        // `C-x j': `C-x h' is a real binding, which wins over the question.
        press('x', true, &ctx, &env);
        press('j', false, &ctx, &env);
        assert_says(&page(&ctx), "C-x continues with:");
    }

    /// What KEYS run, by name, or the empty string when nothing does.
    fn named(keys: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> String {
        match run(
            &format!(r#"(help--name (nth 1 (key-binding "{keys}")))"#),
            env,
            ctx,
        ) {
            LispExp::String(name) if name.as_str() != "nil" => name.to_string(),
            _ => String::new(),
        }
    }

    #[test]
    fn moving_the_help_key_moves_the_manual_too_and_frees_the_old_one() {
        // On a terminal that sends Backspace as C-h, C-h coming back is what
        // moving the key is for: nothing may be left under it, the manual's
        // key included.
        let (ctx, env) = editor();
        run(r#"(setq help-key "C-c h") (install-help-keys)"#, &env, &ctx);
        assert_eq!(named("C-c h f", &env, &ctx), "describe-function");
        assert_eq!(named("C-c h m", &env, &ctx), "manpage-prompt");
        assert!(
            run(r#"(keys-with-prefix "C-h")"#, &env, &ctx).is_nil(),
            "nothing should be left under C-h"
        );
    }

    #[test]
    fn a_help_key_you_rebound_stays_when_the_help_key_moves() {
        let (ctx, env) = editor();
        run(
            r#"(define-key nil "C-h e" 'next-line)
               (setq help-key "C-c h")
               (install-help-keys)"#,
            &env,
            &ctx,
        );
        assert_eq!(named("C-h e", &env, &ctx), "next-line");
        assert_eq!(named("C-c h e", &env, &ctx), "switch-to-messages");
    }

    #[test]
    fn a_help_key_set_before_the_modules_load_leaves_c_h_alone() {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        env.set_variable("frame-width".into(), LispExp::number(80.0));
        env.set_variable("frame-height".into(), LispExp::number(24.0));
        run(r#"(setq help-key "C-c h")"#, &env, &ctx);
        for (name, source) in SHIPPED {
            let ast = Parser::new(&format!("(progn {source})"))
                .next()
                .unwrap_or_else(|why| panic!("{name}.lisp must parse: {why:?}"));
            eval(&ast, env.clone(), &ctx)
                .unwrap_or_else(|why| panic!("loading {name}.lisp: {why:?}"));
        }
        assert_eq!(named("C-c h m", &env, &ctx), "manpage-prompt");
        assert!(
            run(r#"(keys-with-prefix "C-h")"#, &env, &ctx).is_nil(),
            "the manual's key should have gone under the help key too"
        );
    }

    #[test]
    fn a_sequence_going_nowhere_is_still_just_undefined() {
        let (ctx, env) = editor();
        ctx.handle_key_event(
            KeyEvent {
                code: KeyCode::Char('y'),
                modifiers: KeyModifiers {
                    ctrl: true,
                    alt: true,
                    ..KeyModifiers::default()
                },
            },
            &env,
        );
        press('h', true, &ctx, &env);
        assert_eq!(page(&ctx), "", "nothing should have been described");
    }

    // ----------------------------------------------------------------
    // The back stack
    // ----------------------------------------------------------------

    #[test]
    fn going_back_returns_to_the_page_before() {
        let (ctx, env) = editor();
        run(
            r#"(help-function "find-file") (help-function "goto-char")"#,
            &env,
            &ctx,
        );
        assert_says(&page(&ctx), "(goto-char POSITION)");
        run("(help-back)", &env, &ctx);
        assert_says(&page(&ctx), "Bound to: C-x C-f");
    }

    #[test]
    fn going_back_twice_reaches_the_third_page_rather_than_oscillating() {
        // A back that pushed the page left would swap the last two for ever.
        let (ctx, env) = editor();
        run(
            r#"(help-function "find-file")
               (help-function "goto-char")
               (help-function "insert")"#,
            &env,
            &ctx,
        );
        run("(help-back)", &env, &ctx);
        assert_says(&page(&ctx), "(goto-char POSITION)");
        run("(help-back)", &env, &ctx);
        assert_says(&page(&ctx), "Bound to: C-x C-f");
    }

    #[test]
    fn there_is_nothing_to_go_back_to_at_the_first_page() {
        let (ctx, env) = editor();
        run(r#"(help-function "insert") (help-back)"#, &env, &ctx);
        assert_says(&page(&ctx), "insert");
    }

    #[test]
    fn a_page_revisited_is_rebuilt_rather_than_replayed() {
        // The stack holds what it takes to build a page, not the text of one,
        // so going back to a page shows what is true now.
        let (ctx, env) = editor();
        run(
            r#"(defvar watched 1 "The first description.")
               (help-variable "watched")
               (help-function "insert")
               (defvar watched 1 "The second description.")
               (help-back)"#,
            &env,
            &ctx,
        );
        assert_says(&page(&ctx), "The second description.");
    }

    // ----------------------------------------------------------------
    // The rest of the tree
    // ----------------------------------------------------------------

    #[test]
    fn the_bindings_page_groups_by_the_map_a_binding_comes_from() {
        let (ctx, env) = editor();
        run(
            r#"(make-mode 'probe-mode)
               (define-key 'probe-mode "C-c 7" 'mode-answer)
               (buffer-create "*probe*" 'probe-mode)
               (switch-to-buffer "*probe*")
               (describe-bindings)"#,
            &env,
            &ctx,
        );
        let page = page(&ctx);
        assert_says(&page, "Mode -- probe-mode");
        assert_says(&page, "C-c 7");
        assert_says(&page, "Global -- everywhere");
    }

    #[test]
    fn the_bindings_page_puts_the_minor_modes_keys_under_their_heading() {
        let (ctx, env) = editor();
        run(
            r#"(define-minor-mode probe-minor-mode "Probe" "Probe the help.")
               (define-key 'probe-minor-mode "C-c 9" 'minor-answer)
               (buffer-create "*probe*")
               (switch-to-buffer "*probe*")
               (probe-minor-mode 1)
               (describe-bindings)"#,
            &env,
            &ctx,
        );
        let page = page(&ctx);
        // The heading names every minor mode on, electric-indent-mode among
        // them in every buffer: the probe's is somewhere on its line.
        let heading = page
            .find("Minor modes --")
            .expect("the minor modes' heading");
        let line = page[heading..].lines().next().unwrap_or("");
        assert!(line.contains("probe-minor-mode"), "{line}");
        let binding = page.find("C-c 9").expect("the minor mode's binding");
        assert!(heading < binding, "{page}");
    }

    #[test]
    fn the_mode_page_lists_the_minor_modes_on() {
        let (ctx, env) = editor();
        run(
            r#"(define-minor-mode probe-minor-mode "Probe" "Probe the help.")
               (make-minor-mode 'bare-minor-mode)
               (buffer-create "*probe*")
               (switch-to-buffer "*probe*")
               (probe-minor-mode 1)
               (minor-mode-on 'bare-minor-mode)
               (describe-mode)"#,
            &env,
            &ctx,
        );
        let page = page(&ctx);
        assert_says(&page, "Minor modes on:");
        assert_says(&page, "Probe the help.");
        assert_says(&page, "bare-minor-mode");
    }

    #[test]
    fn the_bindings_page_puts_a_local_keymap_under_a_heading_of_its_own() {
        // vim's states are local keymaps, and their keys were listed among
        // the global ones, as though they held in every buffer.
        let (ctx, env) = editor();
        run(
            r#"(make-mode 'probe-map)
               (define-key 'probe-map "C-c 8" 'local-answer)
               (buffer-create "*probe*")
               (switch-to-buffer "*probe*")
               (set-local-keymap 'probe-map)
               (describe-bindings)"#,
            &env,
            &ctx,
        );
        let page = page(&ctx);
        assert_says(&page, "Local -- probe-map, this buffer only");
        let local = page.find("Local -- probe-map").expect("the local heading");
        let binding = page.find("C-c 8").expect("the local binding");
        let global = page
            .find("Global -- everywhere")
            .expect("the global heading");
        assert!(
            local < binding && binding < global,
            "C-c 8 belongs under the local heading:\n{page}"
        );
    }

    #[test]
    fn a_bindings_page_revisited_still_describes_the_buffer_it_was_about() {
        // Read back from the help buffer, the page still describes the buffer
        // it was made for.
        let (ctx, env) = editor();
        run(
            r#"(make-mode 'probe-mode)
               (define-key 'probe-mode "C-c 7" 'mode-answer)
               (buffer-create "*probe*" 'probe-mode)
               (switch-to-buffer "*probe*")
               (describe-bindings)
               (help-function "insert")
               (help-back)"#,
            &env,
            &ctx,
        );
        let page = page(&ctx);
        assert_says(&page, "*probe*");
        assert_says(&page, "Mode -- probe-mode");
    }

    #[test]
    fn apropos_finds_functions_and_variables_by_pattern() {
        let (ctx, env) = editor();
        run(
            r#"(defvar apropos-probe-variable 1 "A variable to find.")
               (defun apropos-probe-function () "A function to find." nil)
               (help-apropos "apropos-probe")"#,
            &env,
            &ctx,
        );
        let page = page(&ctx);
        assert_says(&page, "Functions");
        assert_says(&page, "A function to find.");
        assert_says(&page, "Variables");
        assert_says(&page, "A variable to find.");
    }

    #[test]
    fn apropos_finds_hooks_by_pattern() {
        let (ctx, env) = editor();
        run(
            r#"(define-hook "apropos-probe-hook" "A hook to find.")
               (help-apropos "apropos-probe")"#,
            &env,
            &ctx,
        );
        let page = page(&ctx);
        assert_says(&page, "Hooks");
        assert_says(&page, "A hook to find.");
    }

    #[test]
    fn describe_variable_on_a_hook_says_what_it_is_and_who_is_on_it() {
        let (ctx, env) = editor();
        run(
            r#"(define-hook "probe-done-functions" "Run when the probe ends."
                            :arguments '(buffer status))
               (make-mode 'probe-mode)
               (defun probe-said () nil)
               (add-hook 'probe-mode "probe-done-functions" 'probe-said)
               (help-variable "probe-done-functions")"#,
            &env,
            &ctx,
        );
        let told = page(&ctx);
        assert_says(
            &told,
            "A hook. Its functions are called with buffer status.",
        );
        assert_says(&told, "Run when the probe ends.");
        assert_says(&told, "probe-mode");
        assert_says(&told, "probe-said");

        run(r#"(help-variable "kill-editor-hook")"#, &env, &ctx);
        let told = page(&ctx);
        assert_says(&told, "called with no arguments");
        assert_says(&told, "only the functions added for every mode");
    }

    #[test]
    fn a_hook_points_to_the_page_of_the_hooks() {
        // No SYNOPSIS lists a hook, which is a string and not a name: its
        // page is the one that says how hooks work.
        let (ctx, env) = editor();
        run(r#"(help-variable "after-save-hook")"#, &env, &ctx);
        assert_says(&page(&ctx), "Manual: hooks");
    }

    #[test]
    fn apropos_says_when_nothing_matches() {
        let (ctx, env) = editor();
        run(r#"(help-apropos "zzz-nothing-like-this")"#, &env, &ctx);
        assert_says(&page(&ctx), "Nothing matches");
    }

    #[test]
    fn where_is_says_which_keys_reach_a_command() {
        let (ctx, env) = editor();
        run(r#"(help-where-is "find-file")"#, &env, &ctx);
        assert_says(&page(&ctx), "find-file is on C-x C-f");
    }

    #[test]
    fn the_help_page_lists_the_keys_as_they_are_now() {
        let (ctx, env) = editor();
        run(r#"(setq help-key "C-c h") (help-for-help)"#, &env, &ctx);
        assert_says(&page(&ctx), "C-c h f");
        // And it says which single key to press half-way through a sequence.
        assert_says(&page(&ctx), "C-x h ");
    }

    // ----------------------------------------------------------------
    // Reading one
    // ----------------------------------------------------------------

    #[test]
    fn a_help_page_cannot_be_typed_into() {
        let (ctx, env) = editor();
        run(r#"(help-function "insert")"#, &env, &ctx);
        let before = page(&ctx);
        press('z', false, &ctx, &env);
        assert_eq!(page(&ctx), before);
    }

    #[test]
    fn a_name_on_the_page_can_be_followed() {
        let (ctx, env) = editor();
        run(r#"(help-function "find-file")"#, &env, &ctx);
        // The first line is the name itself, which is the simplest thing on
        // the page to put the cursor on.
        run("(goto-char 1)", &env, &ctx);
        press('K', false, &ctx, &env);
        assert_says(&page(&ctx), "find-file");
    }

    #[test]
    fn following_something_that_is_neither_says_so() {
        let (ctx, env) = editor();
        run(
            r#"(help-apropos "zzz-nothing-like-this") (goto-char 1)"#,
            &env,
            &ctx,
        );
        press('K', false, &ctx, &env);
        // The page did not change into something else.
        assert_says(&page(&ctx), "Nothing matches");
    }

    #[test]
    fn the_commands_are_registered_so_they_can_be_run_by_name() {
        let (ctx, env) = editor();
        for name in [
            "describe-function",
            "describe-variable",
            "describe-key",
            "describe-bindings",
            "describe-mode",
            "apropos",
            "where-is-command",
            "help-for-help",
            "help-back",
            "help-follow",
        ] {
            let answer = run(&format!("(commandp '{name})"), &env, &ctx);
            assert!(
                !answer.is_nil(),
                "{name} should be a command anybody can run with M-x"
            );
        }
        let _: ELispExp<GapBuffer> = LispExp::nil();
    }

    // ----------------------------------------------------------------
    // The manual page a name points to
    // ----------------------------------------------------------------

    /// A directory standing in for the installed pages, gone with the test.
    struct Pages(std::path::PathBuf);

    impl Drop for Pages {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// One page, `demo`, whose SYNOPSIS lists `insert` and `help-key`, with
    /// the manual module reading its pages from there.
    fn demo_pages(test: &str, ctx: &Ctx, env: &Arc<Env<Ctx>>) -> Pages {
        let dir =
            std::env::temp_dir().join(format!("rsedit-help-manual-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let category = dir.join("category");
        std::fs::create_dir_all(&category).expect("the pages directory");
        std::fs::write(
            category.join("demo.txt"),
            "NAME\n    demo - a page for the test\n\nSYNOPSIS\n    (insert &rest STRINGS)\n    \
             help-key\n\nDESCRIPTION\n    Nothing more.\n",
        )
        .expect("the page");
        env.set_variable(
            "help-tests--pages".into(),
            LispExp::string(dir.display().to_string()),
        );
        run(
            "(defun manpage--rsedit-directory () help-tests--pages) (setq manpage--homes nil)",
            env,
            ctx,
        );
        Pages(dir)
    }

    fn names(answer: &LispExp<Ctx>) -> Vec<String> {
        answer
            .iter()
            .map(|name| match name {
                LispExp::String(name) => name.to_string(),
                other => format!("{other:?}"),
            })
            .collect()
    }

    #[test]
    fn a_synopsis_reads_as_the_names_it_lists() {
        let (ctx, env) = editor();
        env.set_variable(
            "help-tests--text".into(),
            LispExp::string(
                "NAME\n    x - y\n\nSYNOPSIS\n    (insert &rest STRINGS)\n    case-fold-search\n\n    \
                 (point)\n    rsedit --sessions\nDESCRIPTION\n    (not-this)\n"
                    .to_string(),
            ),
        );
        let listed = run("(manpage--synopsis-names help-tests--text)", &env, &ctx);
        assert_eq!(
            names(&listed),
            ["insert", "case-fold-search", "point"],
            "the command line names nothing"
        );
        env.set_variable(
            "help-tests--text".into(),
            LispExp::string("NAME\n    x - y\n\nDESCRIPTION\n    (insert)\n".to_string()),
        );
        let listed = run("(manpage--synopsis-names help-tests--text)", &env, &ctx);
        assert!(
            listed.is_nil(),
            "a page without a SYNOPSIS lists nothing: {listed:?}"
        );
    }

    #[test]
    fn a_name_a_synopsis_lists_points_to_its_page() {
        let (ctx, env) = editor();
        let _pages = demo_pages("listed", &ctx, &env);
        run(r#"(help-function "insert")"#, &env, &ctx);
        assert_says(&page(&ctx), "Manual: demo");
        run(r#"(help-variable "help-key")"#, &env, &ctx);
        assert_says(&page(&ctx), "Manual: demo");
    }

    #[test]
    fn a_setting_shows_its_value_its_documentation_and_its_page() {
        let (ctx, env) = editor();
        let _pages = demo_pages("setting", &ctx, &env);
        run(r#"(help-variable "echo-message-timeout")"#, &env, &ctx);
        let page = page(&ctx);
        assert_says(&page, "Value: 5");
        assert_says(&page, "How many seconds a message stays in the echo area.");
    }

    #[test]
    fn a_name_no_synopsis_lists_has_no_manual_line() {
        let (ctx, env) = editor();
        let _pages = demo_pages("unlisted", &ctx, &env);
        run(r#"(help-function "goto-char")"#, &env, &ctx);
        let page = page(&ctx);
        assert!(!page.contains("Manual:"), "{page}");
    }

    #[test]
    fn following_the_manual_line_opens_the_page() {
        let (ctx, env) = editor();
        let _pages = demo_pages("follow", &ctx, &env);
        run(r#"(help-function "insert")"#, &env, &ctx);
        let text = page(&ctx);
        let at = text.find("Manual: demo").expect("the manual line") + "Manual: ".len();
        run(
            &format!("(goto-char {})", text[..at].chars().count() + 1),
            &env,
            &ctx,
        );
        press('K', false, &ctx, &env);
        let manual = ctx
            .with_buffer("*Manual*", |buf| buf.text.to_string())
            .unwrap_or_default();
        assert!(manual.contains("demo - a page for the test"), "{manual:?}");
    }

    #[test]
    fn editor_and_system_manual_prompts_have_separate_candidates_and_lookup() {
        let (ctx, env) = editor();
        let pages = demo_pages("scopes", &ctx, &env);
        let plugin = pages.0.join("example");
        std::fs::create_dir_all(plugin.join("docs")).unwrap();
        std::fs::write(
            plugin.join("plugin.lisp"),
            r#"(define-plugin example :manuals ("docs/demo.txt" "docs/plugin-guide.txt" "missing.txt"))"#,
        )
        .unwrap();
        std::fs::write(
            plugin.join("docs/demo.txt"),
            "NAME\n    Plugin's demo page\n\nSYNOPSIS\n    (plugin-demo)\n\nDESCRIPTION\n",
        )
        .unwrap();
        std::fs::write(plugin.join("docs/plugin-guide.txt"), "Plugin guide").unwrap();
        std::fs::write(plugin.join("docs/unlisted.txt"), "Unlisted file").unwrap();
        let plugins = ctx.find_plugins(&pages.0);
        ctx.loader_mut(|loader| loader.set_plugins(plugins));

        let system = pages.0.join("system");
        std::fs::create_dir_all(system.join("man1")).unwrap();
        std::fs::write(system.join("man1/demo.1"), "A system page").unwrap();
        std::fs::write(system.join("man1/system-only.1"), "Another system page").unwrap();
        env.set_variable(
            "manual-test-path".into(),
            LispExp::string(system.display().to_string()),
        );
        run(
            r#"(setq manpage-path (list manual-test-path))
               (defun manpage--system-page (name) (concat "System page: " name))
               (defun plugin-demo () "A command on the plugin's demo page." nil)"#,
            &env,
            &ctx,
        );

        press('h', true, &ctx, &env);
        press('m', false, &ctx, &env);
        assert!(ctx.minibuffer_is_open());
        assert_eq!(
            names(&run(r#"(minibuffer-candidates "")"#, &env, &ctx)),
            ["demo", "example/docs/demo.txt", "plugin-guide"]
        );
        assert!(run("manpage--names", &env, &ctx).is_nil());
        run(r#"(insert "system-only") (minibuffer-confirm)"#, &env, &ctx);
        assert!(ctx.with_buffer("*Manual*", |_| ()).is_none());

        run("(manpage-system-prompt)", &env, &ctx);
        assert_eq!(
            names(&run(r#"(minibuffer-candidates "")"#, &env, &ctx)),
            ["demo", "system-only"]
        );
        run(r#"(insert "demo") (minibuffer-confirm)"#, &env, &ctx);
        assert_eq!(
            ctx.with_buffer("*Manual*", |buf| buf.text.to_string())
                .as_deref(),
            Some("System page: demo")
        );

        run(r#"(help-function "plugin-demo")"#, &env, &ctx);
        let help = page(&ctx);
        let link = "Manual: example/docs/demo.txt";
        let at = help.find(link).expect("the qualified manual link");
        run(
            &format!(
                "(goto-char {}) (help-follow)",
                help[..at].chars().count() + 1
            ),
            &env,
            &ctx,
        );
        let manual = ctx
            .with_buffer("*Manual*", |buf| buf.text.to_string())
            .unwrap();
        assert!(manual.contains("Plugin's demo page"), "{manual:?}");
    }

    #[test]
    fn prefix_help_identifies_the_named_keymap() {
        let (ctx, env) = editor();

        run(
            r#"
        (make-keymap 'tools-map)

        (define-prefix nil "C-q" 'tools-map)

        (define-map-key 'tools-map "a" 'forward-char)
        "#,
            &env,
            &ctx,
        );

        press('q', true, &ctx, &env);
        press('h', true, &ctx, &env);

        let page = page(&ctx);

        assert_says(&page, "C-q continues with:");
        assert_says(&page, "Named keymap: tools-map");
        assert_says(&page, "Prefixes: C-q");
        assert_says(&page, "C-q a");
        assert_says(&page, "forward-char");
    }

    #[test]
    fn prefix_help_lists_other_paths_to_the_same_map() {
        let (ctx, env) = editor();

        run(
            r#"
        (make-keymap 'tools-map)

        (define-prefix nil "C-q" 'tools-map)
        (define-prefix nil "<f8>" 'tools-map)

        (define-map-key 'tools-map "a" 'forward-char)
        "#,
            &env,
            &ctx,
        );

        press('q', true, &ctx, &env);
        press('h', true, &ctx, &env);

        let page = page(&ctx);

        assert_says(&page, "Named keymap: tools-map");
        assert_says(&page, "Prefixes: <f8>, C-q");
    }

    #[test]
    fn implicit_prefix_help_keeps_its_original_layout() {
        let (ctx, env) = editor();

        press('x', true, &ctx, &env);
        press('h', true, &ctx, &env);

        let page = page(&ctx);

        assert_says(&page, "C-x continues with:");
        assert_says(&page, "C-x C-f");

        assert!(!page.contains("Named keymap:"));
    }
}
