//! Navigation, per-window labels and documentation share one buffer index.
//! Design: `doc/architettura-editor.typ, <mod-code-inspection>`.
use crate::buffer::gap_buffer::GapBuffer;
use crate::editor::{EditorState, create_global_env};
use crate::tests::shipped::load_default_modules;
use risp::{Env, LispExp, Parser, eval};
use std::sync::Arc;

type Ctx = EditorState<GapBuffer>;

fn run(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> LispExp<Ctx> {
    let form = Parser::new(&format!("(progn {src})"))
        .next()
        .expect("test source");
    eval(&form, env.clone(), ctx).unwrap_or_else(|why| panic!("{src}: {why:?}"))
}

fn editor() -> (Ctx, Arc<Env<Ctx>>) {
    let (ctx, env) = create_global_env::<GapBuffer>().expect("editor");
    env.set_variable("frame-width".into(), LispExp::number(120.0));
    env.set_variable("frame-height".into(), LispExp::number(24.0));
    load_default_modules(&env, &ctx);
    (ctx, env)
}

#[test]
fn imenu_chooses_a_definition_and_rebuilds_after_an_edit() {
    let (ctx, env) = editor();
    let eval = |s| run(s, &env, &ctx);
    eval(
        r#"(set-major-mode 'python-mode)
            (insert "def one(x):\n    return x\n\ndef two():\n    pass\n")
            (goto-char 0) (imenu)"#,
    );
    assert!(ctx.minibuffer_is_open());
    eval(r#"(minibuffer-choose-completion "two") (minibuffer-confirm)"#);
    assert!(eval(r#"(equal (buffer-substring (point) (+ (point) 3)) "two")"#).is_truthy());
    assert!(eval(r#"(equal (which-function) "two")"#).is_truthy());
    eval(r#"(delete-region (point) (+ (point) 3)) (insert "changed")"#);
    assert!(eval(r#"(equal (which-function) "changed")"#).is_truthy());
    eval("(goto-char 25)");
    assert!(eval("(which-function)").is_nil());
}

#[test]
fn nested_ranges_follow_each_window_and_leave_other_indicators_alone() {
    let (ctx, env) = editor();
    let eval = |s| run(s, &env, &ctx);
    eval(
        r#"(set-major-mode 'python-mode)
            (insert "class Demo:\n    def run(self):\n        pass\n    flag = 1\n")
            (buffer-put 'mode-line-state "NORMAL")
            (buffer-put 'mode-line-context
                        (cons (buffer-modified-tick) (vector (vector 0 (point-max) "Prior"))))
            (setq mode-line-format "%s|%C")
            (goto-char 4) (which-function-mode 1) (split-window-right)"#,
    );
    ctx.snapshot(&env, 120, 24);
    eval("(other-window) (goto-char 40)");
    let lines = || {
        ctx.snapshot(&env, 120, 24)
            .views
            .into_iter()
            .filter_map(|v| v.mode_line)
            .collect::<Vec<_>>()
    };
    let shown = lines();
    assert!(shown.contains(&"NORMAL|Demo".to_string()), "{shown:?}");
    assert!(shown.contains(&"NORMAL|run".to_string()), "{shown:?}");
    eval("(which-function-mode -1)");
    assert!(lines().iter().all(|line| line == "NORMAL|Prior"));
}

#[test]
fn language_rules_skip_comments_and_find_real_declarations() {
    let (ctx, env) = editor();
    for (mode, source, name) in [
        (
            "rust",
            "/*\nfn bogus() {}\n*/\npub async fn hello() {\n  42\n}\n",
            "hello",
        ),
        ("python", "async def work(x):\n    return x\n", "work"),
        ("risp", "(defun my-work (x)\n  (+ x 1))\n", "my-work"),
        (
            "risp",
            "(defkernel my-half ((x number)) number\n  (/ x 2))\n",
            "my-half",
        ),
        ("c", "int main(void)\n{\n  return 0;\n}\n", "main"),
        ("cpp", "void A::go() {\n  work();\n}\n", "A::go"),
        ("bash", "build() {\n  true\n}\n", "build"),
        ("zig", "pub fn add() void {\n}\n", "add"),
        ("cmake", "function(build x)\nendfunction()\n", "build"),
        ("matlab", "function y = inc(x)\n  y = x + 1;\nend\n", "inc"),
        ("json", "  \"setting\": 1\n", "setting"),
        ("toml", "[package]\n", "package"),
        ("yaml", "key: value\n", "key"),
        ("markdown", "## Section\nBody\n", "Section"),
    ] {
        run(
            &format!(
                "(clear-buffer) (set-major-mode '{mode}-mode) (insert {source:?}) (goto-char (point-min))"
            ),
            &env,
            &ctx,
        );
        let got = run("(mapcar 'car (code-inspection--index))", &env, &ctx);
        assert_eq!(
            got,
            LispExp::proper_list(vec![LispExp::string(name.into())]),
            "{mode}"
        );
    }
}

#[test]
fn local_docs_use_the_call_site_and_respect_the_echo_area() {
    let (ctx, env) = editor();
    let eval = |s| run(s, &env, &ctx);
    eval(
        r#"(set-major-mode 'python-mode)
            (insert "def total(x, y):\n    return x + y\n\ntotal(1, ")
            (eldoc-mode 1) (set-echo-message "Saved") (code-inspection--idle)"#,
    );
    assert_eq!(ctx.get_echo_message(), "Saved");
    eval(r#"(set-echo-message "") (code-inspection--idle)"#);
    assert_eq!(ctx.get_echo_message(), "def total(x, y):");
    eval(r#"(eldoc-mode -1) (set-echo-message "") (code-inspection--idle)"#);
    assert!(ctx.get_echo_message().is_empty());
}

// Keep the real request queue and response validation, replacing only the wire.
fn server(env: &Arc<Env<Ctx>>, ctx: &Ctx) {
    run(
        r#"(defun lsp--send (server packet) t)
           (setq lsp--clock-running t)
           (put "test-lsp" 'state 'ready)
           (put "test-lsp" 'unit 'utf-16)
           (put "test-lsp" 'capabilities
                (make-map "documentSymbolProvider" t "hoverProvider" t "signatureHelpProvider" t))
           (buffer-put 'lsp-server "test-lsp")
           (buffer-put 'lsp-uri "file:///test")
           (buffer-put 'lsp-version 1)
           (defun test-pos (col) (make-map "line" 0 "character" col))
           (defun test-range (a b) (make-map "start" (test-pos a) "end" (test-pos b)))
           (defun respond (id value) (lsp--answered "test-lsp" id (make-map "result" value)))"#,
        env,
        ctx,
    );
}

#[test]
fn document_symbols_share_one_request_and_distinguish_selection_and_extent() {
    let (ctx, env) = editor();
    let eval = |s| run(s, &env, &ctx);
    eval(r#"(insert "😀ABC defghij") (goto-char 8)"#);
    server(&env, &ctx);
    eval(
        r#"(which-function-mode 1) (which-function)
            (respond 1 (vector
              (make-map "name" "Outer" "range" (test-range 0 13) "kind" 5
                "children" (vector (make-map "name" "Inner" "kind" 6
                  "range" (test-range 5 12) "selectionRange" (test-range 6 8))))))"#,
    );
    assert!(eval(r#"(equal (which-function) "Outer / Inner")"#).is_truthy());
    eval(r#"(imenu) (minibuffer-choose-completion "Outer / Inner") (minibuffer-confirm)"#);
    assert!(eval("(= (point) 5)").is_truthy());
    assert!(eval(r#"(= (get "test-lsp" 'last-id) 1)"#).is_truthy());
    eval(r#"(goto-char 1)"#);
    assert!(eval(r#"(equal (which-function) "Outer")"#).is_truthy());
}

#[test]
fn old_hover_cannot_replace_a_new_message_or_follow_point() {
    let (ctx, env) = editor();
    let eval = |s| run(s, &env, &ctx);
    eval(r#"(insert "alpha beta") (goto-char 1)"#);
    server(&env, &ctx);
    eval(
        r#"(eldoc-mode 1) (set-echo-message "") (code-inspection--idle)
            (goto-char 7) (respond 1 (make-map "contents" "old"))"#,
    );
    assert!(ctx.get_echo_message().is_empty());
    eval(
        r#"(code-inspection--idle)
            (respond 2 (make-map "contents" (make-map "value" "new\nsecond line")))"#,
    );
    assert_eq!(ctx.get_echo_message(), "new");
    eval(
        r#"(set-echo-message "") (goto-char 1) (code-inspection--idle)
            (set-echo-message "Saved") (respond 3 (make-map "contents" "late"))"#,
    );
    assert_eq!(ctx.get_echo_message(), "Saved");
}

#[test]
fn duplicates_have_distinct_destinations_and_a_stale_prompt_cannot_jump() {
    let (ctx, env) = editor();
    let eval = |s| run(s, &env, &ctx);
    eval(
        r#"(set-major-mode 'python-mode)
            (insert "def same(x): pass\ndef same(y): pass\n")
            (goto-char 0) (imenu)
            (setq options (minibuffer-candidates))"#,
    );
    assert!(
        eval("(and (= (length options) 2) (not (equal (car options) (nth 1 options))))")
            .is_truthy()
    );
    eval("(minibuffer-choose-completion (nth 1 options)) (minibuffer-confirm)");
    assert!(eval("(= (line-number-at-point) 2)").is_truthy());
    eval(
        r#"(imenu)
            (with-current-buffer "*scratch*" (lambda () (goto-char 0) (insert "moved\n")))
            (minibuffer-choose-completion (car options)) (minibuffer-confirm)"#,
    );
    assert!(ctx.get_echo_message().contains("changed"));
}

#[test]
fn failed_symbol_requests_use_language_rules_and_old_results_are_ignored() {
    let (ctx, env) = editor();
    let eval = |s| run(s, &env, &ctx);
    eval(r#"(set-major-mode 'python-mode) (insert "def fallback(): pass") (goto-char 1)"#);
    server(&env, &ctx);
    eval(
        r#"(which-function-mode 1)
            (goto-char (point-max)) (insert " ") (goto-char 1)
            (respond 1 (vector (make-map "name" "old" "range" (test-range 0 10))))
            (imenu)
            (lsp--answered "test-lsp" 2 (make-map "error" (make-map "message" "no index")))"#,
    );
    assert!(ctx.minibuffer_is_open());
    assert!(eval(r#"(equal (minibuffer-candidates) '("fallback"))"#).is_truthy());
    eval("(minibuffer-cancel)");
    assert!(eval(r#"(equal (which-function) "fallback")"#).is_truthy());
}

#[test]
fn a_call_gets_the_active_signature_and_an_explicit_request_shows_full_docs() {
    let (ctx, env) = editor();
    let eval = |s| run(s, &env, &ctx);
    eval(r#"(set-major-mode 'python-mode) (insert "total(1, ")"#);
    server(&env, &ctx);
    eval(
        r#"(eldoc-mode 1) (set-echo-message "") (code-inspection--idle)
            (setq signatures (make-map "activeSignature" 1 "signatures"
              (vector (make-map "label" "total()")
                      (make-map "label" "total(x, y)" "documentation" "Add two values."))))
            (respond 1 signatures)"#,
    );
    assert_eq!(ctx.get_echo_message(), "total(x, y)");
    eval("(eldoc-doc-buffer) (respond 2 signatures)");
    assert!(
        eval(
            r#"(with-current-buffer "*eldoc*" (lambda ()
        (and (buffer-read-only-p) (equal (buffer-string) "total(x, y)\nAdd two values."))))"#
        )
        .is_truthy()
    );
}

#[test]
fn a_flat_symbol_in_a_different_file_is_never_a_local_target() {
    let (ctx, env) = editor();
    let eval = |s| run(s, &env, &ctx);
    eval(r#"(insert "abcdef") (goto-char 2)"#);
    server(&env, &ctx);
    eval(
        r#"(imenu)
            (respond 1 (vector
              (make-map "name" "foreign" "location"
                        (make-map "uri" "file:///other" "range" (test-range 1 4)))
              (make-map "name" "inside" "containerName" "Type" "kind" 6 "location"
                        (make-map "uri" "file:///test" "range" (test-range 2 4)))))"#,
    );
    assert!(eval(r#"(equal (minibuffer-candidates) '("Type / inside"))"#).is_truthy());
}

#[test]
fn imenu_list_folds_nested_rows_and_visits_the_right_duplicate() {
    let (ctx, env) = editor();
    let eval = |s| run(s, &env, &ctx);
    let press = |keys| {
        for key in crate::input::parse_key_sequence(keys).unwrap() {
            ctx.handle_key_event(key, &env);
        }
    };
    eval(
        r#"(set-major-mode 'python-mode)
           (insert "class Demo:\n    def run(self):\n        pass\ndef run(): pass\n")
           (goto-char 0) (setq origin (selected-window) imenu-list-width 28)
           (imenu t)"#,
    );
    assert!(!ctx.minibuffer_is_open());
    assert!(eval("(and (buffer-read-only-p) (not (buffer-modified-p)))").is_truthy());
    assert_eq!(
        eval("(buffer-string)"),
        LispExp::string("# *scratch*\nDemo  1\n  run  2\nrun  4".into())
    );
    for width in [120, 88] {
        let frame = ctx.snapshot(&env, width, 24);
        assert_eq!(frame.views.len(), 2);
        assert_eq!(frame.views[1].rect.width, 28);
    }
    press("<tab> j");
    assert!(
        eval("(= (line-number-at-point) 4)").is_truthy(),
        "{}",
        ctx.get_echo_message()
    );
    press("k <tab> n <ret>");
    assert!(
        eval("(and (equal (selected-window) origin) (= (point) 20) (= (count-windows) 2))")
            .is_truthy()
    );
    press("C-x o j <ret>");
    assert!(eval("(and (= (line-number-at-point) 4) (= (current-column) 4))").is_truthy());
    press("C-x o q");
    assert!(eval("(and (equal (selected-window) origin) (= (count-windows) 1))").is_truthy());
}

#[test]
fn imenu_list_follows_the_selected_source_and_never_uses_stale_positions() {
    let (ctx, env) = editor();
    let eval = |s| run(s, &env, &ctx);
    eval(
        r#"(set-major-mode 'risp-mode)
           (insert "(defun one () 1)\n(defun two () 2)")
           (goto-char 0) (imenu-list)
           (setq side (selected-window) stamp (buffer-modified-tick))
           (other-window) (goto-char 26) (code-inspection--idle)
           (select-window side)"#,
    );
    assert!(
        eval(
            r#"(and (= stamp (buffer-modified-tick)) (equal (current-line) "two  2")
                          (overlays-at (point)))"#
        )
        .is_truthy()
    );
    eval(
        r#"(with-current-buffer "*scratch*" (lambda () (goto-char 0) (insert "\n")))
           (imenu-list-visit)"#,
    );
    assert!(ctx.get_echo_message().contains("changed"));
    assert!(
        eval(r#"(and (equal side (selected-window)) (string-match-p "two  3" (buffer-string)))"#)
            .is_truthy()
    );
    eval(
        r#"(other-window) (buffer-create "elsewhere") (switch-to-buffer "elsewhere")
            (code-inspection--idle) (select-window side)"#,
    );
    assert_eq!(
        eval("(buffer-string)"),
        LispExp::string("# elsewhere\nNo definitions".into())
    );
    eval(
        r#"(other-window) (set-major-mode 'rust-mode) (insert "fn hello() {}")
            (code-inspection--idle) (select-window side) (imenu-list-visit)"#,
    );
    assert!(eval(r#"(and (equal (current-buffer) "elsewhere") (= (point) 3))"#).is_truthy());
    eval("(imenu-list)");
    assert!(eval("(= (count-windows) 1)").is_truthy());
}

#[test]
fn imenu_list_handles_late_symbols_in_the_list_and_after_closing_it() {
    let (ctx, env) = editor();
    let eval = |s| run(s, &env, &ctx);
    eval(r#"(insert "😀ABC defghij") (goto-char 8)"#);
    server(&env, &ctx);
    eval("(which-function-mode 1) (imenu-list)");
    assert!(eval(r#"(string-match-p "Finding definitions" (buffer-string))"#).is_truthy());
    eval(
        r#"(respond 1 (vector
             (make-map "name" "Outer" "range" (test-range 0 13) "kind" 5
               "children" (vector (make-map "name" "In\nner" "kind" 6
                 "range" (test-range 5 12) "selectionRange" (test-range 6 8))))))"#,
    );
    assert_eq!(
        eval("(current-line)"),
        LispExp::string("  In ner  1".into())
    );
    assert!(eval(r#"(= (get "test-lsp" 'last-id) 1)"#).is_truthy());
    eval("(imenu-list-visit)");
    assert!(eval("(= (point) 5)").is_truthy());
    eval(
        r#"(insert "x") (code-inspection--idle) (imenu-list)
            (respond 2 (vector (make-map "name" "Late" "range" (test-range 0 12))))"#,
    );
    assert!(
        eval(r#"(and (= (count-windows) 1) (equal (current-buffer) "*scratch*"))"#).is_truthy()
    );
}

#[test]
fn imenu_list_keeps_each_tabs_window_and_returns_to_the_right_view() {
    let (ctx, env) = editor();
    let eval = |s| run(s, &env, &ctx);
    eval(
        r#"(set-major-mode 'python-mode)
           (insert "def first(): pass\ndef second(): pass") (goto-char 0)
           (split-window-below) (other-window)
           (setq from (selected-window))
           (imenu-list) (setq first-list (current-buffer))
           (goto-line 3) (imenu-list-visit)"#,
    );
    assert!(eval("(and (equal from (selected-window)) (= (line-number-at-point) 2))").is_truthy());
    eval(
        r#"(tab-new "another") (buffer-create "demo") (switch-to-buffer "demo")
           (set-major-mode 'rust-mode) (insert "fn here() {}")
           (imenu-list) (setq second-list (current-buffer))"#,
    );
    assert!(eval("(not (equal first-list second-list))").is_truthy());
    assert_eq!(eval("(current-line)"), LispExp::string("here  1".into()));
    eval("(tab-close) (imenu-list)");
    assert!(eval("(get-buffer second-list)").is_nil());
    assert!(eval("(and (= (count-windows) 2) (equal (selected-window) from))").is_truthy());
    assert!(eval("(other-window) (= (point) 0)").is_truthy());
}
