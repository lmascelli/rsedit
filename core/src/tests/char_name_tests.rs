//! Unicode character names and the candidate function returned to Lisp.
use crate::buffer::gap_buffer::GapBuffer;
use crate::editor::{EditorState, create_global_env};
use risp::{EvalError, LispExp, Parser, eval};

type Ctx = EditorState<GapBuffer>;

fn evaluate(source: &str) -> Result<LispExp<Ctx>, EvalError<Ctx>> {
    let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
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
