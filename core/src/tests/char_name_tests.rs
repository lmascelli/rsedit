//! Unicode character names and the candidate function returned to Lisp.
use crate::buffer::gap_buffer::GapBuffer;
use crate::editor::{EditorState, create_global_env};
use crate::input::{KeyCode, KeyEvent, KeyModifiers};
use crate::tests::shipped::{load_default_modules, module_source};
use risp::{Env, EvalError, LispExp, Parser, eval};
use std::sync::Arc;

type Ctx = EditorState<GapBuffer>;

fn evaluate(source: &str) -> Result<LispExp<Ctx>, EvalError<Ctx>> {
    let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
    for name in ["commands", "debug", "characters"] {
        let form = Parser::new(&format!("(progn {})", module_source(name)))
            .next()
            .unwrap();
        eval(&form, env.clone(), &ctx).unwrap();
    }
    let ast = Parser::new(source).next().expect("test source must parse");
    eval(&ast, env, &ctx)
}

fn eval_ok(source: &str) -> LispExp<Ctx> {
    evaluate(source).unwrap_or_else(|why| panic!("evaluating {source}: {why:?}"))
}

fn eval_err(source: &str) -> EvalError<Ctx> {
    evaluate(source).expect_err("invalid call must fail")
}

#[test]
fn unicode_names_round_trip_through_code_points() {
    for (c, name) in [
        ('\x07', "BELL (BEL)"),
        ('🔔', "BELL"),
        ('A', "LATIN CAPITAL LETTER A"),
        ('λ', "GREEK SMALL LETTER LAMDA"),
        ('中', "CJK UNIFIED IDEOGRAPH-4E2D"),
        ('가', "HANGUL SYLLABLE GA"),
        ('😀', "GRINNING FACE"),
        ('\n', "LINE FEED (LF)"),
    ] {
        let code = c as u32;
        assert_eq!(
            eval_ok(&format!("(char-to-name {code})")),
            LispExp::string(name.into())
        );
        assert_eq!(
            eval_ok(&format!(r#"(char-from-name "{name}")"#)),
            LispExp::number(code as f64)
        );
    }
    assert_eq!(
        eval_ok(r#"(char-to-name (elt "a😀" 1))"#),
        LispExp::string("GRINNING FACE".into())
    );
}

#[test]
fn unicode_names_respect_case_and_prefer_current_names_over_old_ones() {
    assert_eq!(eval_ok(r#"(char-from-name "snowman")"#), LispExp::nil());
    assert_eq!(eval_ok(r#"(char-from-name "snowman" nil)"#), LispExp::nil());
    assert_eq!(
        eval_ok(r#"(char-from-name "Snowman" t)"#),
        LispExp::number(9731.0)
    );
    assert_eq!(
        eval_ok(r#"(char-from-name "GREEK SMALL LETTER LAMBDA")"#),
        LispExp::number(955.0)
    );
    assert_eq!(
        eval_ok(r#"(char-from-name "BELL")"#),
        LispExp::number(128276.0)
    );
    assert_eq!(
        eval_ok(r#"(char-from-name "BELL (BEL)")"#),
        LispExp::number(7.0)
    );
}

#[test]
fn unicode_names_reject_invalid_characters_and_unknown_names() {
    for arg in [
        "-1", "65.5", "55296", "1114112", "57344", "nil", r#""""#, r#""ab""#,
    ] {
        assert_eq!(eval_ok(&format!("(char-to-name {arg})")), LispExp::nil());
    }
    assert_eq!(
        eval_ok(r#"(char-from-name "NO SUCH NAME")"#),
        LispExp::nil()
    );
    assert!(matches!(
        eval_err("(char-from-name 1)"),
        EvalError::WrongArgumentType { .. }
    ));
    assert!(matches!(
        eval_err("(char-to-name)"),
        EvalError::WrongNumberOfArguments { .. }
    ));
    assert!(matches!(
        eval_err(r#"(char-from-name "A" t t)"#),
        EvalError::WrongNumberOfArguments { .. }
    ));
}

#[test]
fn unicode_name_completion_is_reusable_sorted_and_bounded() {
    assert_eq!(eval_ok("(functionp (char-from-name))"), LispExp::t());
    assert_eq!(
        eval_ok(
            r#"(let ((source (char-from-name)))
                         (list (funcall source "snowman")
                               (funcall source "no such name")
                               (length (funcall source ""))))"#
        ),
        eval_ok(r#"'(("SNOWMAN" "SNOWMAN WITHOUT SNOW") nil 256)"#)
    );
    assert!(matches!(
        eval_err("(funcall (char-from-name) 1)"),
        EvalError::WrongArgumentType { .. }
    ));
}

#[test]
fn conversions_are_independent_of_the_characters_module() {
    let (ctx, env) = create_global_env::<GapBuffer>().unwrap();
    let run = |s: &str| eval(&Parser::new(s).next().unwrap(), env.clone(), &ctx).unwrap();
    assert!(env.get_function("char-from-name").is_none());
    assert!(run(r#"(equal (char-to-string (string-to-char "😀x")) "😀")"#).is_truthy());
    assert!(run(r#"(equal (utf8-decode (utf8-bytes "λ😀")) "λ😀")"#).is_truthy());
    assert!(run(r#"(equal (unicode-name-candidates "SNOWMAN" 1) '("SNOWMAN"))"#).is_truthy());
    for src in [
        "(char-to-string 55296)",
        "(char-to-string 1114112)",
        "(char-to-string -1)",
        "(char-to-string 3.5)",
        "(utf8-decode '(192 128))",
        "(utf8-decode '(256))",
        "(utf8-decode '(65 . 66))",
    ] {
        assert!(run(src).is_nil(), "{src}");
    }
}

fn editor() -> (Ctx, Arc<Env<Ctx>>) {
    let (ctx, env) = create_global_env::<GapBuffer>().unwrap();
    env.set_variable("frame-width".into(), LispExp::number(120.0));
    env.set_variable("frame-height".into(), LispExp::number(24.0));
    load_default_modules(&env, &ctx);
    (ctx, env)
}

fn run(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> LispExp<Ctx> {
    let form = Parser::new(&format!("(progn {src})")).next().unwrap();
    eval(&form, env.clone(), ctx).unwrap_or_else(|e| panic!("{src}: {e:?}"))
}

fn press(ctx: &Ctx, env: &Arc<Env<Ctx>>, code: KeyCode, ctrl: bool) {
    ctx.handle_key_event(
        KeyEvent {
            code,
            modifiers: KeyModifiers {
                ctrl,
                ..Default::default()
            },
        },
        env,
    );
}

#[test]
fn insert_by_name_from_the_keyboard_repeats_as_one_edit() {
    let (ctx, env) = editor();
    let key = |code, ctrl| press(&ctx, &env, code, ctrl);
    let eval = |s: &str| run(s, &env, &ctx);
    key(KeyCode::Char('u'), true);
    key(KeyCode::Char('3'), false);
    key(KeyCode::Char('x'), true);
    key(KeyCode::Char('8'), false);
    key(KeyCode::Enter, false);
    assert!(ctx.minibuffer_is_open());
    for c in "snowm".chars() {
        key(KeyCode::Char(c), false);
    }
    key(KeyCode::Tab, false);
    // SNOWMAN and SNOWMAN WITHOUT SNOW share the prefix. Accept the
    // selected candidate, then confirm the prompt.
    key(KeyCode::Enter, false);
    assert_eq!(eval("(buffer-string)"), LispExp::string("SNOWMAN".into()));
    key(KeyCode::Enter, false);
    assert_eq!(eval("(buffer-string)"), LispExp::string("☃☃☃".into()));
    assert_eq!(eval("(undo) (buffer-string)"), LispExp::string("".into()));
}

#[test]
fn insert_by_hex_from_mx_and_reject_invalid_or_cancelled_input() {
    let (ctx, env) = editor();
    let eval = |s: &str| run(s, &env, &ctx);
    for input in [
        "U+1f600",
        "2603",
        "snowman",
        "d800",
        "110000",
        "U+",
        "NO SUCH NAME",
    ] {
        eval(r#"(execute-extended-command "insert-char")"#);
        assert!(ctx.minibuffer_is_open());
        eval(&format!(r#"(insert "{input}") (minibuffer-confirm)"#));
    }
    eval("(call-interactively 'insert-char)");
    press(&ctx, &env, KeyCode::Char('g'), true);
    assert!(!ctx.minibuffer_is_open());
    assert_eq!(
        eval("(insert-char 955 2) (buffer-string)"),
        LispExp::string("😀☃☃λλ".into())
    );
}

#[test]
fn inspect_at_point_with_and_without_prefix_and_revisit_help() {
    let (ctx, env) = editor();
    let eval = |s: &str| run(s, &env, &ctx);
    let inspect = || {
        press(&ctx, &env, KeyCode::Char('x'), true);
        press(&ctx, &env, KeyCode::Char('='), false);
    };
    eval(r#"(insert "a😀")"#);
    inspect();
    assert!(eval(r#"(string-prefix-p "End of buffer" (current-message))"#).is_truthy());
    eval("(goto-char 1)");
    inspect();
    assert!(eval(r#"(string-match-p "GRINNING FACE" (current-message))"#).is_truthy());
    press(&ctx, &env, KeyCode::Char('u'), true);
    inspect();
    assert_eq!(eval("(current-buffer)"), LispExp::string("*Help*".into()));
    assert!(eval(r#"(string-match-p "F0 9F 98 80" (buffer-string))"#).is_truthy());
    eval(r#"(help-function 'insert-char) (help-back)"#);
    assert!(eval(r#"(string-match-p "U[+]1F600" (buffer-string))"#).is_truthy());
}
