//! A window far past where the colouring has reached is coloured first,
//! provisionally, from a little above it in the empty state; the full pass
//! replaces that colour as it gets there.
//!
//! Design: `doc/architettura-editor.typ, <colore-provvisorio>`.
#[cfg(test)]
mod tests {
    use crate::buffer::{BufferTrait, gap_buffer::GapBuffer};
    use crate::editor::{EditorState, create_global_env};
    use crate::jobs::highlighter::PROVISIONAL_CONTEXT;
    use risp::{Env, LispExp, Parser, eval};
    use std::sync::Arc;
    use std::time::Duration;

    type Ctx = EditorState<GapBuffer>;

    const W: usize = 80;
    const H: usize = 24;

    fn editor_with(text: &str) -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        env.set_variable("frame-width".into(), LispExp::number(W as f64));
        env.set_variable("frame-height".into(), LispExp::number(H as f64));
        ctx.with_buffer_mut("*scratch*", |b| {
            b.text = GapBuffer::from(text);
            b.text.cursor_move(0, 0);
            b.is_modified = false;
        });
        let ast = Parser::new(
            r#"(progn (make-mode 'toy)
                      (add-syntax-rule 'toy "\\bfn\\b" 'keyword)
                      (add-syntax-region 'toy "/\\*" "\\*/" 'comment))"#,
        )
        .next()
        .expect("parses");
        eval(&ast, env.clone(), &ctx).expect("defining the grammar");
        ctx.with_buffer_mut("*scratch*", |b| b.current_mode = "toy".into());
        (ctx, env)
    }

    /// Moves point to the end and composes a frame, which scrolls the window
    /// there and tells it how many rows it has.
    fn look_at_the_end(ctx: &Ctx, env: &Arc<Env<Ctx>>) -> (usize, usize) {
        let ast = Parser::new("(goto-char (point-max))")
            .next()
            .expect("parses");
        eval(&ast, env.clone(), ctx).expect("goto-char");
        ctx.snapshot(env, W, H);
        ctx.windows(|windows| {
            let window = windows.root().window(windows.focused()).expect("a window");
            (window.scroll_y, window.text_height)
        })
    }

    /// Returns the face names drawn on LINE.
    fn drawn(ctx: &Ctx, line: usize) -> Vec<String> {
        ctx.with_buffer("*scratch*", |b| {
            b.syntax
                .drawn_spans(line, b.version)
                .iter()
                .map(|span| span.face.name().to_string())
                .collect()
        })
        .expect("*scratch*")
    }

    fn valid_to(ctx: &Ctx) -> usize {
        ctx.with_buffer("*scratch*", |b| b.syntax.valid_to())
            .expect("*scratch*")
    }

    #[test]
    fn a_window_far_below_the_colouring_is_coloured_by_the_first_turn() {
        let (ctx, env) = editor_with(&"fn x\n".repeat(5000));
        let (top, rows) = look_at_the_end(&ctx, &env);
        assert!(
            top > 4000 && rows > 0,
            "the window is at the end: {top}, {rows}"
        );
        // 5001 lines: the last, after the last newline, is empty.
        let end = (top + rows).min(5001);
        let last = end.min(5000) - 1;
        assert!(drawn(&ctx, last).is_empty(), "nothing coloured yet");

        let (_, lines) = ctx.highlight_one_turn().expect("a turn");
        assert_eq!(valid_to(&ctx), 0, "the full pass has not started");
        assert_eq!(
            lines,
            end - (top - PROVISIONAL_CONTEXT),
            "from a little above"
        );
        assert_eq!(drawn(&ctx, top), ["keyword"]);
        assert_eq!(drawn(&ctx, last), ["keyword"]);

        ctx.highlight_one_turn().expect("a turn");
        assert!(
            valid_to(&ctx) > 0,
            "once only: the next turn is the full pass's"
        );
        assert_eq!(drawn(&ctx, last), ["keyword"], "still drawn meanwhile");
    }

    #[test]
    fn the_full_pass_replaces_what_the_provisional_colour_got_wrong() {
        // A comment opened far above the window: lexed from the empty state,
        // the window's `fn` look like keywords; the full pass knows better.
        let text = format!("/* open\n{}*/\n", "fn x\n".repeat(3000));
        let (ctx, env) = editor_with(&text);
        let (top, _) = look_at_the_end(&ctx, &env);
        ctx.highlight_one_turn().expect("a turn");
        assert_eq!(drawn(&ctx, top), ["keyword"], "provisional, and wrong");

        ctx.work().run_for(&ctx, Duration::from_secs(1));
        assert_eq!(valid_to(&ctx), 3003, "the full pass is done");
        assert_eq!(drawn(&ctx, top), ["comment"]);
    }

    #[test]
    fn an_edit_puts_the_provisional_colour_of_the_old_text_away() {
        let (ctx, env) = editor_with(&"fn x\n".repeat(5000));
        let (top, _) = look_at_the_end(&ctx, &env);
        ctx.highlight_one_turn().expect("a turn");
        assert_eq!(drawn(&ctx, top), ["keyword"]);

        // A line inserted at the top shifts every line under it.
        let ast = Parser::new("(progn (goto-char 0) (insert \"x\\n\"))")
            .next()
            .expect("parses");
        eval(&ast, env.clone(), &ctx).expect("insert");
        assert!(
            drawn(&ctx, top).is_empty(),
            "spans of the old text are not drawn"
        );

        ctx.highlight_one_turn().expect("a turn");
        assert_eq!(
            drawn(&ctx, top),
            ["keyword"],
            "coloured again for the new text"
        );
    }

    #[test]
    fn a_window_below_an_edit_keeps_the_colour_it_has() {
        // The comment opened far above is known there: lexed again from a
        // little above the window, its lines would be code.
        let text = format!("fn\n/* open\n{}*/\n", "fn x\n".repeat(3000));
        let (ctx, env) = editor_with(&text);
        let (top, _) = look_at_the_end(&ctx, &env);
        ctx.work().run_for(&ctx, Duration::from_secs(1));
        assert_eq!(drawn(&ctx, top), ["comment"]);

        let ast = Parser::new("(progn (goto-char 0) (insert \"x\\n\"))")
            .next()
            .expect("parses");
        eval(&ast, env.clone(), &ctx).expect("insert");
        assert_eq!(drawn(&ctx, top + 1), ["comment"], "moved with its line");
        assert!(ctx.provisional_turn().is_none());
        ctx.highlight_one_turn().expect("a turn");
        assert_eq!(valid_to(&ctx), 3005);
        assert_eq!(drawn(&ctx, top + 1), ["comment"]);
    }

    #[test]
    fn a_window_near_the_colouring_waits_for_the_full_pass() {
        let (ctx, env) = editor_with(&"fn x\n".repeat(300));
        let (top, _) = look_at_the_end(&ctx, &env);
        assert!(top > 0, "the window has scrolled");
        let (_, lines) = ctx.highlight_one_turn().expect("a turn");
        assert_eq!(lines, 301, "the full pass's turn, which reaches the window");
        assert_eq!(valid_to(&ctx), 301);
    }
}
