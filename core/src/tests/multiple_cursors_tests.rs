use crate::buffer::gap_buffer::GapBuffer;
use crate::editor::{EditorState, create_global_env};
use crate::input::parse_key_sequence;
use crate::tests::shipped::load_default_modules;
use risp::{Env, LispExp, Parser, eval};
use std::sync::Arc;

type Ctx = EditorState<GapBuffer>;

fn run(source: &str, ctx: &Ctx, env: &Arc<Env<Ctx>>) -> LispExp<Ctx> {
    let ast = Parser::new(source).next().expect("Lisp form");
    eval(&ast, env.clone(), ctx).unwrap_or_else(|error| panic!("{source}: {error:?}"))
}

fn editor(text: &str) -> (Ctx, Arc<Env<Ctx>>) {
    let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
    load_default_modules(&env, &ctx);
    ctx.with_current_buffer_mut(|buf| buf.text = GapBuffer::from(text));
    (ctx, env)
}

fn keys(sequence: &str, ctx: &Ctx, env: &Arc<Env<Ctx>>) {
    for event in parse_key_sequence(sequence).expect("key sequence") {
        ctx.handle_key_event(event, env);
    }
}

fn text(ctx: &Ctx) -> String {
    ctx.with_current_buffer(|buf| buf.text.to_string())
}

#[test]
fn marking_both_directions_replaces_unicode_selections_in_one_undo() {
    let (ctx, env) = editor("città e città e città");
    run("(goto-char 9)", &ctx, &env);
    keys("C-c m n", &ctx, &env);
    keys("C-c m p", &ctx, &env);
    assert_eq!(
        run("(length (buffer-get 'mc--ranges))", &ctx, &env),
        LispExp::number(3.0)
    );
    keys("C-u 2 x", &ctx, &env);
    assert_eq!(text(&ctx), "xx e xx e xx");
    keys("C-x u", &ctx, &env);
    assert_eq!(text(&ctx), "città e città e città");
    assert!(run("(minor-mode-p 'multiple-cursors-mode)", &ctx, &env).is_nil());
    ctx.run_named_command("redo", &env);
    assert_eq!(text(&ctx), "xx e xx e xx");
}

#[test]
fn line_cursors_clamp_to_empty_lines_and_paste_normalized_text() {
    let (ctx, env) = editor("abc\n\nzxy\nexcluded");
    run("(progn (goto-char 2) (set-mark 9))", &ctx, &env);
    keys("C-c m l", &ctx, &env);
    assert!(!run("(virtual-text-at 4)", &ctx, &env).is_nil());
    ctx.handle_paste("!\r\n?".to_owned(), &env);
    assert_eq!(text(&ctx), "ab!\n?c\n!\n?\nzx!\n?y\nexcluded");
    keys("C-g", &ctx, &env);
    keys("x", &ctx, &env);
    assert_eq!(text(&ctx), "ab!\n?xc\n!\n?\nzx!\n?y\nexcluded");
}

#[test]
fn mark_all_and_backspace_use_original_offsets_and_merge_duplicates() {
    let (ctx, env) = editor("aa aa aa");
    keys("C-c m a", &ctx, &env);
    keys("<right>", &ctx, &env);
    keys("C-u 4 <backspace>", &ctx, &env);
    assert_eq!(text(&ctx), "");
    assert!(run("(minor-mode-p 'multiple-cursors-mode)", &ctx, &env).is_nil());
    keys("z", &ctx, &env);
    assert_eq!(text(&ctx), "z");
}

#[test]
fn another_buffers_input_has_no_secondary_cursors() {
    let (ctx, env) = editor("same same");
    keys("C-c m a", &ctx, &env);
    run(
        "(progn (buffer-create \"other\") (switch-to-buffer \"other\"))",
        &ctx,
        &env,
    );
    keys("x", &ctx, &env);
    assert_eq!(text(&ctx), "x");
    run("(switch-to-buffer \"*scratch*\")", &ctx, &env);
    keys("y", &ctx, &env);
    assert_eq!(text(&ctx), "y y");
}

#[test]
fn vertical_motion_keeps_distinct_cursors_that_land_on_the_same_line() {
    let (ctx, env) = editor("aaaaaa a!\na!bbbbbb");
    run("(progn (goto-char 7) (set-mark 9))", &ctx, &env);
    keys("C-c m a", &ctx, &env);
    keys("<down>", &ctx, &env);
    keys("x", &ctx, &env);
    assert_eq!(text(&ctx), "aaaaaa a!\na!xbbbbbbx");
}
