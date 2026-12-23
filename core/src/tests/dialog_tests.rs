//! Questions with buttons: what they draw, which button a click presses,
//! what the keys do beside the mouse, and when there are no buttons at all.
//! A click that answers the wrong question, or one nobody has read, does
//! something that cannot be undone, so these check what does *not* answer as
//! much as what does.
//!
//! Design: `doc/architettura-editor.typ, <domande>`.
#[cfg(test)]
mod tests {
    use crate::buffer::{BufferTrait, gap_buffer::GapBuffer};
    use crate::editor::{EditorState, create_global_env};
    use crate::input::{KeyModifiers, MouseButton, MouseEvent, MouseKind};
    use crate::ui::width::{cells, char_cells};
    use crate::ui::{DialogLayout, Face, FrameSnapshot, Rect, RenderableWindowView, TabBarAction};
    use risp::{Env, EvalError, LispExp, Parser, eval};
    use std::path::PathBuf;
    use std::sync::Arc;

    type Ctx = EditorState<GapBuffer>;

    const W: usize = 80;
    const H: usize = 24;

    /// The question most of these ask.
    const Y_OR_N: &str = "(y-or-n \"Well?\"
        (lambda () (setq answered 'yes)) (lambda () (setq answered 'no)))";
    const YES_OR_NO: &str = "(yes-or-no \"Well?\"
        (lambda () (setq answered 'yes)) (lambda () (setq answered 'no)))";

    /// An editor that reads the mouse, with some text to click on behind the
    /// questions, and `answered` nil.
    fn editor() -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        env.set_variable("frame-width".into(), LispExp::number(W as f64));
        env.set_variable("frame-height".into(), LispExp::number(H as f64));
        let text: String = (0..60).map(|n| format!("this is line {n}\n")).collect();
        ctx.with_buffer_mut("*scratch*", |b| {
            b.text = GapBuffer::from(text.as_str());
            b.text.cursor_move(0, 0);
        });
        run("(setq mouse-mode t) (setq answered nil)", &env, &ctx);
        ctx.set_echo_message("");
        frame(&ctx, &env);
        (ctx, env)
    }

    fn try_run(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> Result<LispExp<Ctx>, EvalError<Ctx>> {
        let ast = Parser::new(&format!("(progn {src})"))
            .next()
            .expect("the test must parse");
        eval(&ast, env.clone(), ctx)
    }

    fn run(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> LispExp<Ctx> {
        try_run(src, env, ctx).unwrap_or_else(|why| panic!("evaluating {src}: {why:?}"))
    }

    fn answered(env: &Arc<Env<Ctx>>, ctx: &Ctx) -> String {
        match run("answered", env, ctx) {
            LispExp::Symbol(name) => name.to_string(),
            other if other.is_nil() => "nil".to_string(),
            other => panic!("answered {other:?}"),
        }
    }

    fn frame(ctx: &Ctx, env: &Arc<Env<Ctx>>) -> FrameSnapshot {
        ctx.snapshot(env, W, H)
    }

    fn press(keys: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        for key in keys.split_whitespace() {
            let event = crate::input::parse_key(key).unwrap_or_else(|| panic!("no key {key}"));
            ctx.handle_key_event(event, env);
        }
    }

    fn mouse(kind: MouseKind, at: (usize, usize), env: &Arc<Env<Ctx>>, ctx: &Ctx) -> bool {
        ctx.handle_mouse_event(
            MouseEvent {
                kind,
                column: at.0 as u16,
                row: at.1 as u16,
                modifiers: KeyModifiers::default(),
            },
            env,
        )
    }

    fn click(at: (usize, usize), env: &Arc<Env<Ctx>>, ctx: &Ctx) -> bool {
        mouse(MouseKind::Down(MouseButton::Left), at, env, ctx)
    }

    /// The window FRAME draws a question in, which is the one over the others.
    fn dialog(frame: &FrameSnapshot) -> Option<&RenderableWindowView> {
        frame.views.last().filter(|view| {
            view.highlights
                .iter()
                .any(|h| h.face == Face::DIALOG_BUTTON_SELECTED)
        })
    }

    /// The labels of the buttons FRAME draws, in order.
    fn labels(frame: &FrameSnapshot) -> Vec<String> {
        let Some(view) = dialog(frame) else {
            return Vec::new();
        };
        view.highlights
            .iter()
            .map(|h| label(view, h.row, h.start_col, h.end_col))
            .collect()
    }

    fn label(view: &RenderableWindowView, row: usize, start: usize, end: usize) -> String {
        let text: String = view.lines[row]
            .chars()
            .skip(start)
            .take(end - start)
            .collect();
        text.trim_start_matches("[ ")
            .trim_end_matches(" ]")
            .to_string()
    }

    fn selected(frame: &FrameSnapshot) -> String {
        let view = dialog(frame).expect("a question with buttons");
        let mut found = view
            .highlights
            .iter()
            .filter(|h| h.face == Face::DIALOG_BUTTON_SELECTED);
        let h = found.next().expect("a button selected");
        assert!(
            found.next().is_none(),
            "one button is selected, and only one"
        );
        label(view, h.row, h.start_col, h.end_col)
    }

    /// The cell of the frame the middle of the button LABEL is drawn on.
    fn button(frame: &FrameSnapshot, wanted: &str) -> (usize, usize) {
        let view = dialog(frame).expect("a question with buttons");
        let h = view
            .highlights
            .iter()
            .find(|h| label(view, h.row, h.start_col, h.end_col) == wanted)
            .unwrap_or_else(|| panic!("no button {wanted} in {:?}", labels(frame)));
        let before: usize = view.lines[h.row]
            .chars()
            .take(h.start_col)
            .map(char_cells)
            .sum();
        (
            view.rect.x as usize + before + 2,
            view.rect.y as usize + h.row,
        )
    }

    fn point(ctx: &Ctx) -> (usize, usize) {
        ctx.with_buffer("*scratch*", |b| b.text.cursor_pos())
            .expect("*scratch*")
    }

    // ----------------------------------------------------------------
    // What is drawn
    // ----------------------------------------------------------------

    #[test]
    fn a_question_is_a_window_over_the_others_and_is_not_said_twice() {
        let (ctx, env) = editor();
        run(
            r#"(make-floating-window "*note*" 2 1 40 6 "Note")"#,
            &env,
            &ctx,
        );
        run(Y_OR_N, &env, &ctx);
        let frame = frame(&ctx, &env);
        let view = dialog(&frame).expect("a question with buttons");
        assert_eq!(view.lines[0].trim(), "Well?");
        assert_eq!(labels(&frame), ["Yes", "No"]);
        assert!(view.has_border);
        assert_eq!(frame.echo_area, [""], "the echo area does not ask as well");
        assert!(
            frame.prompt.contains("Well?"),
            "but the frame says it is asked"
        );
        // One cursor, on the button Return presses.
        let focused: Vec<_> = frame.views.iter().filter(|v| v.is_focused).collect();
        assert_eq!(focused.len(), 1);
        let (column, row) = focused[0].cursor_rel_pos.expect("a cursor");
        assert_eq!(selected(&frame), "No");
        assert_eq!(
            (view.rect.x as usize + column, view.rect.y as usize + row),
            button(&frame, "No")
        );
        // Answered, it leaves nothing: neither a window nor a buffer.
        press("n", &env, &ctx);
        let after = ctx.snapshot(&env, W, H);
        assert!(dialog(&after).is_none());
        assert_eq!(after.views.len(), frame.views.len() - 1);
    }

    #[test]
    fn a_message_is_still_said_under_a_question() {
        let (ctx, env) = editor();
        run(Y_OR_N, &env, &ctx);
        ctx.set_echo_message("Saved elsewhere");
        assert_eq!(frame(&ctx, &env).echo_area, ["Saved elsewhere"]);
    }

    #[test]
    fn a_frame_with_no_room_for_the_window_asks_in_the_echo_area() {
        let (ctx, env) = editor();
        run(Y_OR_N, &env, &ctx);
        for (width, height) in [(10, H), (W, 5), (0, 0), (1, 1)] {
            let small = ctx.snapshot(&env, width, height);
            assert!(dialog(&small).is_none(), "{width} by {height}");
            assert!(
                small.echo_area.concat().contains("Well?")
                    || width < 5 && !small.echo_area.is_empty(),
                "{width} by {height}: {:?}",
                small.echo_area
            );
        }
        // No button is where the frame before had one.
        let at = button(&frame(&ctx, &env), "Yes");
        ctx.snapshot(&env, 10, H);
        click(at, &env, &ctx);
        assert_eq!(answered(&env, &ctx), "nil");
        // And the keys answer all the same.
        press("y", &env, &ctx);
        assert_eq!(answered(&env, &ctx), "yes");
    }

    #[test]
    fn a_resized_frame_moves_the_buttons_and_a_click_finds_them() {
        for (width, height) in [(80, 24), (40, 12), (200, 60), (22, 9)] {
            let (ctx, env) = editor();
            run(Y_OR_N, &env, &ctx);
            frame(&ctx, &env);
            let resized = ctx.snapshot(&env, width, height);
            let view = dialog(&resized).unwrap_or_else(|| panic!("{width} by {height}"));
            assert!(view.rect.x >= 1 && view.rect.y >= 1, "{:?}", view.rect);
            assert!(view.rect.x as usize + view.rect.width < width);
            assert!(view.rect.y as usize + view.rect.height < resized.echo_top());
            click(button(&resized, "Yes"), &env, &ctx);
            assert_eq!(answered(&env, &ctx), "yes", "{width} by {height}");
        }
    }

    // ----------------------------------------------------------------
    // The layout on its own
    // ----------------------------------------------------------------

    fn area(width: usize, height: usize) -> Rect {
        Rect {
            x: 0,
            y: 0,
            width,
            height,
        }
    }

    fn strings(labels: &[&str]) -> Vec<String> {
        labels.iter().map(|label| label.to_string()).collect()
    }

    #[test]
    fn each_cell_of_a_button_is_that_button_and_the_cells_between_are_none() {
        // Wide characters, a combining accent, and labels that take more than
        // one row: what is drawn and what a click finds have to agree on all.
        let names = strings(&[
            "保存する",
            "No",
            "Così",
            "e\u{301}",
            "Yes to every one",
            "続ける",
            "Q",
        ]);
        for width in [24, 30, 41, 80] {
            let layout = DialogLayout::new("保存 this file?", &names, area(width, 24))
                .unwrap_or_else(|| panic!("no room in {width}"));
            let view = layout.view(2);
            assert_eq!(view.highlights.len(), names.len());
            let mut claimed = 0;
            for (index, h) in view.highlights.iter().enumerate() {
                assert_eq!(label(&view, h.row, h.start_col, h.end_col), names[index]);
                let line: Vec<char> = view.lines[h.row].chars().collect();
                let before: usize = line[..h.start_col].iter().copied().map(char_cells).sum();
                let wide: usize = line[h.start_col..h.end_col]
                    .iter()
                    .copied()
                    .map(char_cells)
                    .sum();
                claimed += wide;
                for cell in before..before + wide {
                    let at = (view.rect.x + cell as isize, view.rect.y + h.row as isize);
                    assert_eq!(
                        layout.button_at(at.0, at.1),
                        Some(index),
                        "{at:?} in {width}"
                    );
                    assert!(layout.contains(at.0, at.1));
                }
            }
            let mut found = 0;
            for y in -2..30 {
                for x in -2..100 {
                    found += usize::from(layout.button_at(x, y).is_some());
                }
            }
            assert_eq!(found, claimed, "no other cell is a button in {width}");
            for line in &view.lines {
                assert!(cells(line) <= view.rect.width, "{line:?} in {width}");
            }
            assert!(view.rect.x >= 1 && view.rect.x as usize + view.rect.width < width);
        }
    }

    #[test]
    fn a_long_question_is_broken_between_words_and_never_costs_a_button() {
        let path = "/a/very/long/path".repeat(12);
        let question = format!(
            "Overwrite {path}\nwhich changed since? {}",
            "word ".repeat(400)
        );
        for (width, height) in [(80, 24), (30, 10), (16, 8)] {
            let layout =
                DialogLayout::new(&question, &strings(&["Yes", "No"]), area(width, height))
                    .unwrap_or_else(|| panic!("no room in {width} by {height}"));
            let view = layout.view(0);
            assert_eq!(view.highlights.len(), 2);
            assert!(view.rect.y >= 1);
            assert!(view.rect.y as usize + view.rect.height < height);
            assert_eq!(view.rect.height, view.lines.len());
            assert!(
                view.lines.iter().any(|line| line.ends_with('…')),
                "what is left out is said"
            );
        }
        let short = DialogLayout::new(
            "The quick brown fox jumps over the lazy dog",
            &strings(&["OK"]),
            area(24, 20),
        )
        .expect("room");
        assert_eq!(
            short.view(0).lines[..3],
            [" The quick brown fox", " jumps over the lazy", " dog"]
        );
    }

    #[test]
    fn what_does_not_fit_is_not_laid_out() {
        let yes_no = strings(&["Yes", "No"]);
        assert!(DialogLayout::new("Well?", &[], area(80, 24)).is_none());
        for (width, height) in [(0, 0), (3, 24), (10, 24), (80, 4)] {
            assert!(
                DialogLayout::new("Well?", &yes_no, area(width, height)).is_none(),
                "{width} by {height}"
            );
        }
        assert!(DialogLayout::new("Well?", &yes_no, area(80, 5)).is_some());
        // The two buttons one over the other, in as little as the wider takes.
        assert!(DialogLayout::new("Well?", &yes_no, area(11, 6)).is_some());
        assert!(DialogLayout::new("", &yes_no, area(80, 24)).is_some());
    }

    // ----------------------------------------------------------------
    // The mouse
    // ----------------------------------------------------------------

    #[test]
    fn a_click_on_a_button_gives_its_answer() {
        for ask in [Y_OR_N, YES_OR_NO] {
            for (label, answer) in [("Yes", "yes"), ("No", "no")] {
                let (ctx, env) = editor();
                run(ask, &env, &ctx);
                let at = button(&frame(&ctx, &env), label);
                assert!(click(at, &env, &ctx));
                assert_eq!(answered(&env, &ctx), answer);
                assert!(dialog(&frame(&ctx, &env)).is_none());
                assert!(!ctx.transient_keymap_active());
                assert_eq!(point(&ctx), (0, 0), "the click is not the buffer's too");
            }
        }
    }

    #[test]
    fn a_click_anywhere_else_does_nothing_and_the_question_stays() {
        let (ctx, env) = editor();
        run(Y_OR_N, &env, &ctx);
        let shown = frame(&ctx, &env);
        let (x, y) = button(&shown, "Yes");
        // The text behind, the question itself, its border, the gap between
        // the buttons, the status line, the echo area.
        let view = dialog(&shown).expect("a question").rect;
        let corner = (view.x as usize - 1, view.y as usize - 1);
        for at in [
            (3, 5),
            (x, y - 2),
            corner,
            (x + 6, y),
            (4, H - 2),
            (4, H - 1),
        ] {
            for down in [MouseButton::Left, MouseButton::Right, MouseButton::Middle] {
                assert!(!mouse(MouseKind::Down(down), at, &env, &ctx), "{at:?}");
                mouse(MouseKind::Up(down), at, &env, &ctx);
            }
        }
        mouse(MouseKind::Down(MouseButton::Right), (x, y), &env, &ctx);
        assert_eq!(answered(&env, &ctx), "nil");
        assert_eq!(point(&ctx), (0, 0));
        let after = frame(&ctx, &env);
        assert!(after.menu.is_none(), "nor does it open a menu");
        assert_eq!(labels(&after), ["Yes", "No"]);
    }

    #[test]
    fn the_wheel_scrolls_what_is_behind_but_not_through_the_question() {
        let (ctx, env) = editor();
        run(Y_OR_N, &env, &ctx);
        let at = button(&frame(&ctx, &env), "Yes");
        assert!(!mouse(MouseKind::ScrollDown, at, &env, &ctx));
        assert!(frame(&ctx, &env).views[0].lines[0].contains("line 0"));
        assert!(mouse(MouseKind::ScrollDown, (2, 2), &env, &ctx));
        assert!(!frame(&ctx, &env).views[0].lines[0].contains("line 0"));
        assert_eq!(answered(&env, &ctx), "nil");
    }

    #[test]
    fn a_question_not_drawn_yet_is_answered_by_no_click() {
        // Events come in bunches: a click made at the frame before is not one
        // on a question that came up since.
        let (ctx, env) = editor();
        run(Y_OR_N, &env, &ctx);
        let at = button(&frame(&ctx, &env), "Yes");
        press("n", &env, &ctx);
        run("(setq answered nil)", &env, &ctx);
        run(Y_OR_N, &env, &ctx);
        assert!(!click(at, &env, &ctx));
        assert_eq!(answered(&env, &ctx), "nil");
        assert!(
            ctx.transient_keymap_active(),
            "and the question is still up"
        );
        assert_eq!(point(&ctx), (0, 0));
    }

    #[test]
    fn a_double_click_answers_one_question_and_not_the_next() {
        let (ctx, env) = editor();
        run(
            r#"(y-or-n "One?" (lambda ()
                 (setq answered 'first)
                 (y-or-n "Two?" (lambda () (setq answered 'both)))))"#,
            &env,
            &ctx,
        );
        let at = button(&frame(&ctx, &env), "Yes");
        click(at, &env, &ctx);
        assert_eq!(button(&frame(&ctx, &env), "Yes"), at, "in the same place");
        click(at, &env, &ctx);
        assert_eq!(answered(&env, &ctx), "first");
        // A press that is the second of no pair does answer it.
        frame(&ctx, &env);
        click(at, &env, &ctx);
        assert_eq!(answered(&env, &ctx), "both");
    }

    #[test]
    fn the_click_that_answers_is_not_half_of_a_double_click_on_the_text() {
        let (ctx, env) = editor();
        run(Y_OR_N, &env, &ctx);
        let at = button(&frame(&ctx, &env), "Yes");
        click(at, &env, &ctx);
        frame(&ctx, &env);
        click(at, &env, &ctx);
        assert!(
            ctx.with_buffer("*scratch*", |b| b.mark.is_none())
                .expect("*scratch*"),
            "no word is selected"
        );
    }

    #[test]
    fn the_menus_and_the_tabs_wait_for_the_answer() {
        let (ctx, env) = editor();
        run("(tab-new)", &env, &ctx);
        let tab = ctx.selected_tab();
        run(Y_OR_N, &env, &ctx);
        frame(&ctx, &env);
        ctx.tab_bar_action(TabBarAction::New, &env);
        assert_eq!(ctx.selected_tab(), tab);
        assert_eq!(ctx.tab_ids(false).len(), 2);
        assert!(!ctx.request_menu(crate::ui::MenuKind::Context, None, &env));
        assert!(
            frame(&ctx, &env)
                .echo_message
                .contains("Finish the current prompt")
        );
        press("y", &env, &ctx);
        ctx.tab_bar_action(TabBarAction::New, &env);
        assert_eq!(ctx.tab_ids(false).len(), 3);
    }

    // ----------------------------------------------------------------
    // The keys
    // ----------------------------------------------------------------

    #[test]
    fn the_keys_answer_beside_the_mouse() {
        for (keys, answer) in [
            ("y", "yes"),
            ("n", "no"),
            ("C-g", "no"),
            ("<esc>", "no"),
            // Return and Space press the button selected, No to begin with.
            ("<ret>", "no"),
            ("<space>", "no"),
            ("<tab> <ret>", "yes"),
            ("<left> <space>", "yes"),
            ("S-<tab> <ret>", "yes"),
            ("<right> <right> <ret>", "no"),
            // Not answers, and nothing said of them.
            ("x a C-x <backspace> <down>", "nil"),
        ] {
            let (ctx, env) = editor();
            run(Y_OR_N, &env, &ctx);
            press(keys, &env, &ctx);
            assert_eq!(answered(&env, &ctx), answer, "{keys}");
            assert_eq!(ctx.transient_keymap_active(), answer == "nil", "{keys}");
            assert!(
                ctx.with_buffer("*scratch*", |b| !b.is_modified)
                    .expect("*scratch*"),
                "{keys} typed nothing"
            );
        }
    }

    #[test]
    fn a_question_that_wants_yes_takes_it_in_full_or_a_button() {
        for (keys, answer) in [
            ("y e s <ret>", "yes"),
            ("Y E S <ret>", "yes"),
            ("n o <ret>", "no"),
            ("y e s <esc>", "no"),
            ("C-g", "no"),
            // The button selected, No until something else is.
            ("<ret>", "no"),
            ("<tab> <ret>", "yes"),
            ("<left> <ret>", "yes"),
            ("y e s <tab> <ret>", "no"),
            // A letter is no answer, nor is a word that is neither: it has to
            // be typed again.
            ("y", "nil"),
            ("n", "nil"),
            ("y <ret>", "nil"),
            ("y e <ret>", "nil"),
            ("y <ret> y e s <ret>", "yes"),
            ("y e t <backspace> s <ret>", "yes"),
            ("y <backspace> <ret>", "no"),
            // What somebody goes on typing when the question comes up by
            // itself, a word ending in y among it, a space, an accent.
            ("m y <ret>", "nil"),
            ("k e y <space> <ret>", "nil"),
            ("y e s <space> <ret>", "nil"),
            ("<space>", "nil"),
            ("è y e s <ret>", "nil"),
            ("<down> <up>", "nil"),
        ] {
            let (ctx, env) = editor();
            run(YES_OR_NO, &env, &ctx);
            press(keys, &env, &ctx);
            assert_eq!(answered(&env, &ctx), answer, "{keys}");
            assert_eq!(ctx.transient_keymap_active(), answer == "nil", "{keys}");
            assert!(
                ctx.with_buffer("*scratch*", |b| !b.is_modified)
                    .expect("*scratch*"),
                "{keys} typed nothing in the buffer"
            );
        }
        let (ctx, env) = editor();
        run(YES_OR_NO, &env, &ctx);
        press("y e", &env, &ctx);
        assert_eq!(selected(&frame(&ctx, &env)), "No");
        press("s", &env, &ctx);
        assert_eq!(selected(&frame(&ctx, &env)), "Yes", "the word selects it");
        press("t <ret>", &env, &ctx);
        let shown = frame(&ctx, &env);
        assert_eq!(selected(&shown), "No");
        assert_eq!(shown.echo_area, ["Please answer `yes' or `no'."]);
    }

    #[test]
    fn a_paste_waits_for_no_answer_and_goes_nowhere() {
        for ask in [Y_OR_N, YES_OR_NO] {
            let (ctx, env) = editor();
            run(ask, &env, &ctx);
            ctx.handle_paste("yes".into(), &env);
            assert_eq!(answered(&env, &ctx), "nil");
            assert!(ctx.transient_keymap_active());
            press("C-g", &env, &ctx);
            assert!(
                ctx.with_buffer("*scratch*", |b| !b.is_modified)
                    .expect("*scratch*")
            );
        }
    }

    #[test]
    fn a_second_question_does_not_take_the_place_of_the_first() {
        // As a second prompt does not: the first would be gone, and whoever
        // asked it would wait for ever.
        for second in [Y_OR_N, YES_OR_NO, "(ask-confirm \"Two?\" 'ignore)"] {
            let (ctx, env) = editor();
            run(
                "(y-or-n \"One?\" (lambda () (setq answered 'first)))",
                &env,
                &ctx,
            );
            assert!(try_run(second, &env, &ctx).is_err(), "{second}");
            let shown = frame(&ctx, &env);
            assert!(dialog(&shown).expect("the first").lines[0].contains("One?"));
            click(button(&shown, "Yes"), &env, &ctx);
            assert_eq!(answered(&env, &ctx), "first");
        }
    }

    #[test]
    fn a_question_over_an_open_prompt_leaves_the_prompt_open() {
        let (ctx, env) = editor();
        run(
            "(minibuffer-read \"Name:\" (lambda (name) (setq typed name)))",
            &env,
            &ctx,
        );
        press("a", &env, &ctx);
        run(YES_OR_NO, &env, &ctx);
        press("x", &env, &ctx);
        click(button(&frame(&ctx, &env), "Yes"), &env, &ctx);
        assert_eq!(answered(&env, &ctx), "yes");
        assert!(ctx.minibuffer_is_open());
        press("b <ret>", &env, &ctx);
        assert!(matches!(run("typed", &env, &ctx), LispExp::String(text) if &*text == "ab"));
    }

    #[test]
    fn short_answers_make_a_letter_the_answer() {
        let (ctx, env) = editor();
        run("(setq use-short-answers t)", &env, &ctx);
        run(YES_OR_NO, &env, &ctx);
        assert_eq!(labels(&frame(&ctx, &env)), ["Yes", "No"]);
        press("y", &env, &ctx);
        assert_eq!(answered(&env, &ctx), "yes");
    }

    // ----------------------------------------------------------------
    // Without buttons
    // ----------------------------------------------------------------

    #[test]
    fn without_the_mouse_or_with_the_setting_off_there_are_no_buttons() {
        for off in ["(setq mouse-mode nil)", "(setq use-dialog-box nil)"] {
            let (ctx, env) = editor();
            run(off, &env, &ctx);
            run(Y_OR_N, &env, &ctx);
            let shown = frame(&ctx, &env);
            assert!(dialog(&shown).is_none(), "{off}");
            assert_eq!(shown.echo_area, ["Well? (y or n)"], "{off}");
            press("<tab> <ret> <space>", &env, &ctx);
            assert_eq!(answered(&env, &ctx), "nil", "{off}: no button to press");
            press("y", &env, &ctx);
            assert_eq!(answered(&env, &ctx), "yes", "{off}");

            run("(setq answered nil)", &env, &ctx);
            run(YES_OR_NO, &env, &ctx);
            assert!(ctx.minibuffer_is_open(), "{off}: the word is typed");
            press("y e s <ret>", &env, &ctx);
            assert_eq!(answered(&env, &ctx), "yes", "{off}");
        }
    }

    // ----------------------------------------------------------------
    // The questions of a command of one's own
    // ----------------------------------------------------------------

    const COLOURS: &str = r#"(ask-buttons "Which?"
        (list (list "Red" (lambda () (setq answered 'red)))
              (list "Rust" (lambda () (setq answered 'rust)))
              (list "Blue" (lambda () (setq answered 'blue)) "e")
              (list "Neither" nil))
        (lambda () (setq answered 'cancelled)))"#;

    #[test]
    fn a_question_asks_with_the_buttons_it_is_given() {
        for (label, answer) in [
            ("Red", "red"),
            ("Rust", "rust"),
            ("Blue", "blue"),
            ("Neither", "nil"),
        ] {
            let (ctx, env) = editor();
            run(COLOURS, &env, &ctx);
            let shown = frame(&ctx, &env);
            assert_eq!(labels(&shown), ["Red", "Rust", "Blue", "Neither"]);
            assert_eq!(selected(&shown), "Red");
            click(button(&shown, label), &env, &ctx);
            assert_eq!(answered(&env, &ctx), answer);
            assert!(!ctx.transient_keymap_active(), "{label} closes it");
        }
    }

    #[test]
    fn every_button_has_a_key_with_the_mouse_or_without() {
        // The letter asked for is nobody else's; the rest take the first of
        // their label that is free.
        for mouse_mode in ["t", "nil"] {
            for (key, answer) in [
                ("r", "red"),
                ("u", "rust"),
                ("e", "blue"),
                ("n", "nil"),
                ("C-g", "cancelled"),
                ("<esc>", "cancelled"),
            ] {
                let (ctx, env) = editor();
                run(&format!("(setq mouse-mode {mouse_mode})"), &env, &ctx);
                run(COLOURS, &env, &ctx);
                if mouse_mode == "nil" {
                    assert_eq!(
                        frame(&ctx, &env).echo_area,
                        ["Which? (r Red, u Rust, e Blue, n Neither)"]
                    );
                }
                press(key, &env, &ctx);
                assert_eq!(
                    answered(&env, &ctx),
                    answer,
                    "{key}, mouse-mode {mouse_mode}"
                );
                assert!(!ctx.transient_keymap_active(), "{key}");
            }
        }
    }

    #[test]
    fn labels_that_share_every_letter_still_get_a_key_each() {
        let (ctx, env) = editor();
        run(
            r#"(setq mouse-mode nil)
               (ask-buttons "Which?" '(("a") ("A") ("aa") ("保") ("--")))"#,
            &env,
            &ctx,
        );
        assert_eq!(
            frame(&ctx, &env).echo_area,
            ["Which? (a a, 1 A, 2 aa, 保 保, 3 --)"]
        );
    }

    #[test]
    fn a_button_written_wrong_is_an_error_and_asks_nothing() {
        for buttons in [
            "nil",
            "'()",
            "'(\"Yes\")",
            "'((yes ignore))",
            "'((\"Yes\" ignore \"no key\"))",
            "'((\"Yes\" ignore 3))",
            "'((\"Yes\" ignore \"y\" extra))",
            "'(nil)",
            "3",
        ] {
            let (ctx, env) = editor();
            assert!(
                try_run(&format!("(ask-buttons \"Well?\" {buttons})"), &env, &ctx).is_err(),
                "{buttons}"
            );
            assert!(!ctx.transient_keymap_active(), "{buttons}");
        }
        let (ctx, env) = editor();
        assert!(try_run("(ask-buttons 'well '((\"Yes\")))", &env, &ctx).is_err());
        assert!(try_run("(ask-confirm 'well 'ignore)", &env, &ctx).is_err());
    }

    #[test]
    fn a_confirmation_is_given_with_return_and_called_off_with_the_rest() {
        let ask = "(ask-confirm \"Go on?\"
            (lambda () (setq answered 'ok)) (lambda () (setq answered 'off)))";
        for mouse_mode in ["t", "nil"] {
            for (keys, answer) in [
                ("<ret>", "ok"),
                ("y", "ok"),
                ("n", "off"),
                ("C-g", "off"),
                ("<esc>", "off"),
                ("x", "nil"),
            ] {
                let (ctx, env) = editor();
                run(&format!("(setq mouse-mode {mouse_mode})"), &env, &ctx);
                run(ask, &env, &ctx);
                press(keys, &env, &ctx);
                assert_eq!(
                    answered(&env, &ctx),
                    answer,
                    "{keys}, mouse-mode {mouse_mode}"
                );
            }
        }
        // Return presses the button selected, and not OK wherever it is.
        let (ctx, env) = editor();
        run(ask, &env, &ctx);
        let shown = frame(&ctx, &env);
        assert_eq!(labels(&shown), ["OK", "Cancel"]);
        assert_eq!(selected(&shown), "OK");
        press("<tab> <ret>", &env, &ctx);
        assert_eq!(answered(&env, &ctx), "off");
        for (label, answer) in [("OK", "ok"), ("Cancel", "off")] {
            run(ask, &env, &ctx);
            click(button(&frame(&ctx, &env), label), &env, &ctx);
            assert_eq!(answered(&env, &ctx), answer);
        }
        // Calling off one that says nothing of it is no error.
        run("(ask-confirm \"Go on?\" 'ignore)", &env, &ctx);
        press("C-g", &env, &ctx);
        assert!(!ctx.transient_keymap_active());
    }

    #[test]
    fn the_answer_runs_in_the_buffer_the_question_was_asked_in() {
        let (ctx, env) = editor();
        run("(y-or-n \"Mark?\" (lambda () (insert \"X\")))", &env, &ctx);
        click(button(&frame(&ctx, &env), "Yes"), &env, &ctx);
        let text = |ctx: &Ctx| {
            ctx.with_buffer("*scratch*", |b| b.text.to_string())
                .expect("it")
        };
        assert!(text(&ctx).starts_with("Xthis is line 0"));
        // One step to undo, as a key's.
        run("(undo)", &env, &ctx);
        assert!(text(&ctx).starts_with("this is line 0"));
    }

    // ----------------------------------------------------------------
    // The editor's own questions
    // ----------------------------------------------------------------

    /// Two files changed and not saved, in a directory of the test's own.
    fn two_unsaved(name: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rsedit-dialog-{name}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("a directory");
        for file in ["one.txt", "two.txt"] {
            let path = dir.join(file);
            std::fs::write(&path, "old").expect("a file");
            run(
                &format!(r#"(find-file "{}") (insert "new ")"#, path.display()),
                env,
                ctx,
            );
        }
        dir
    }

    #[test]
    fn each_button_of_a_quit_does_what_its_key_does() {
        // What is clicked, the files saved, and whether what follows runs.
        for (index, (clicks, saved, goes_on)) in [
            (&["Save", "Save"][..], [true, true], true),
            (&["Don't save", "Save"], [false, true], true),
            (&["Save all"], [true, true], true),
            (&["Save", "Skip the rest"], [true, false], true),
            (&["Save", "Cancel"], [true, false], false),
        ]
        .into_iter()
        .enumerate()
        {
            let (ctx, env) = editor();
            let dir = two_unsaved(&format!("quit-{index}"), &env, &ctx);
            run(
                "(save-some-buffers (lambda () (setq answered 'after)))",
                &env,
                &ctx,
            );
            for label in clicks {
                let shown = frame(&ctx, &env);
                assert_eq!(
                    labels(&shown),
                    ["Save", "Don't save", "Save all", "Skip the rest", "Cancel"]
                );
                assert_eq!(selected(&shown), "Save");
                let (x, y) = button(&shown, label);
                click((x, y), &env, &ctx);
                // The next question's buttons are where these were, and the
                // next click is not the second of a pair.
                ctx.windows_mut(|windows| windows.forget_click());
            }
            for (file, saved) in ["one.txt", "two.txt"].into_iter().zip(saved) {
                let text = std::fs::read_to_string(dir.join(file)).expect("the file");
                assert_eq!(
                    text,
                    if saved { "new old" } else { "old" },
                    "{clicks:?}: {file}"
                );
            }
            let after = if goes_on { "after" } else { "nil" };
            assert_eq!(answered(&env, &ctx), after, "{clicks:?}");
            assert!(!ctx.transient_keymap_active());
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn closing_the_window_answers_the_question_as_c_g_does() {
        let (ctx, env) = editor();
        run(Y_OR_N, &env, &ctx);
        ctx.request_quit(&env);
        assert_eq!(answered(&env, &ctx), "no");
    }
}
