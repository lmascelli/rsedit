//! A buffer's text scale: the steps and the cells they make, the windows
//! composed at it for a front end that draws scaled text and at the frame's
//! size for one that does not, the gutter, a click, Ctrl and the wheel, a
//! terminal's size, a floating window grown about its middle, the keys of
//! the module, the status line, the primitives, and the scale on the wire.
//!
//! Design: `doc/architettura-editor.typ, <zoom>`.
#[cfg(test)]
mod tests {
    use crate::buffer::gap_buffer::GapBuffer;
    use crate::buffer::{ActiveMinor, BufferRole, BufferTrait};
    use crate::editor::terminals::{Console, TERMINAL};
    use crate::editor::{EditorState, create_global_env};
    use crate::host::process::Process;
    use crate::input::{KeyModifiers, MouseButton, MouseEvent, MouseKind, parse_key_sequence};
    use crate::managers::Hit;
    use crate::screen::{FromClient, read_snapshot, write_snapshot};
    use crate::term::terminal::Terminal;
    use crate::ui::{
        Capabilities, MAX_TEXT_SCALE, MIN_TEXT_SCALE, Rect, RenderableWindowView, float_rect,
        frame_cells, scaled_cells, text_scale, text_scale_steps_within,
    };
    use crate::wire::{Reader, Writer};
    use risp::{Env, EvalError, LispExp, Parser, eval};
    use std::sync::Arc;

    type Ctx = EditorState<GapBuffer>;

    /// The frame: one window of 80 columns, 22 rows of text under its status
    /// line, and the echo area.
    const W: usize = 80;
    const H: usize = 24;

    /// Two steps of the default step, 1.2 squared.
    const TWO_STEPS: f32 = 1.44;

    fn eval_str(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> Result<LispExp<Ctx>, EvalError<Ctx>> {
        let ast = Parser::new(&format!("(progn {src})"))
            .next()
            .expect("test source must parse");
        eval(&ast, env.clone(), ctx)
    }

    fn run(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> LispExp<Ctx> {
        eval_str(src, env, ctx).unwrap_or_else(|why| panic!("evaluating {src}: {why:?}"))
    }

    /// An editor with the mouse on and the module loaded, *scratch* holding
    /// LINES lines of the alphabet, point at its start, composed for a front
    /// end that draws scaled text when SCALED.
    fn editor(lines: usize, scaled: bool) -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        env.set_variable("frame-width".into(), LispExp::number(W as f64));
        env.set_variable("frame-height".into(), LispExp::number(H as f64));
        run("(setq mouse-mode t)", &env, &ctx);
        for source in [
            include_str!("../../lisp/base/commands.lisp"),
            include_str!("../../lisp/base/debug.lisp"),
            include_str!("../../lisp/features/text-scale.lisp"),
        ] {
            eval_str(source, &env, &ctx).expect("loading the shipped lisp");
        }
        ctx.set_capabilities(Capabilities::default().with_scaled_text(scaled));
        let text: String = (0..lines).map(|_| "abcdefghijklmnopqrstuvwxyz\n").collect();
        ctx.with_buffer_mut("*scratch*", |b| {
            b.text = GapBuffer::from(text.as_str());
            b.text.cursor_move(0, 0);
        });
        let _ = ctx.snapshot(&env, W, H);
        (ctx, env)
    }

    fn view(ctx: &Ctx, env: &Arc<Env<Ctx>>) -> RenderableWindowView {
        ctx.snapshot(env, W, H)
            .views
            .into_iter()
            .find(|view| view.buffer_name == "*scratch*")
            .expect("*scratch* must be on screen")
    }

    fn steps(ctx: &Ctx) -> i32 {
        ctx.with_buffer("*scratch*", |b| b.text_scale)
            .expect("*scratch*")
    }

    fn press(ctx: &Ctx, env: &Arc<Env<Ctx>>, keys: &str) {
        for key in parse_key_sequence(keys).expect("keys the test can write") {
            ctx.handle_key_event(key, env);
        }
    }

    fn mouse(ctx: &Ctx, env: &Arc<Env<Ctx>>, kind: MouseKind, column: u16, row: u16, ctrl: bool) {
        ctx.handle_mouse_event(
            MouseEvent {
                kind,
                column,
                row,
                modifiers: KeyModifiers {
                    ctrl,
                    ..Default::default()
                },
            },
            env,
        );
    }

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-4
    }

    // ----------------------------------------------------------------
    // The arithmetic
    // ----------------------------------------------------------------

    #[test]
    fn a_scale_is_the_step_to_the_power_of_the_steps_and_stops_at_its_ends() {
        assert_eq!(text_scale(1.2, 0), 1.0, "no steps is the frame's size");
        assert!(close(text_scale(1.2, 2), TWO_STEPS));
        assert!(close(text_scale(1.2, -1), 1.0 / 1.2));
        assert_eq!(text_scale(1.2, 40), MAX_TEXT_SCALE);
        assert_eq!(text_scale(1.2, -40), MIN_TEXT_SCALE);

        // As many steps as stay within four times, and as many the other way.
        assert_eq!(text_scale_steps_within(1.2, 100), 7);
        assert_eq!(text_scale_steps_within(1.2, -100), -7);
        assert_eq!(text_scale_steps_within(1.2, 3), 3);
        assert_eq!(text_scale_steps_within(2.0, 5), 2, "2 squared is 4 exactly");
        assert_eq!(text_scale_steps_within(4.0, -9), -1);
    }

    #[test]
    fn cells_are_counted_whole_and_a_window_with_a_row_keeps_one() {
        assert_eq!(scaled_cells(120, 1.2), 100, "not the 99.99 a float makes");
        assert_eq!(scaled_cells(80, 1.0), 80);
        assert_eq!(scaled_cells(22, TWO_STEPS), 15);
        assert_eq!(scaled_cells(10, 0.5), 20);
        assert_eq!(scaled_cells(1, 1.5), 1, "a row too small still has one");
        assert_eq!(scaled_cells(0, 2.0), 0);

        // A gutter takes every column of the frame it reaches into.
        assert_eq!(frame_cells(4, 1.2), 5);
        assert_eq!(frame_cells(5, 1.2), 6, "6.0000002 is 6");
        assert_eq!(frame_cells(3, 1.0), 3);
        assert_eq!(frame_cells(4, 0.5), 2);
    }

    // ----------------------------------------------------------------
    // Composing
    // ----------------------------------------------------------------

    #[test]
    fn a_front_end_that_draws_no_scaled_text_is_sent_the_frame_s_cells() {
        let (ctx, env) = editor(100, false);
        let before = view(&ctx, &env);
        run("(set-buffer-text-scale 2)", &env, &ctx);
        let after = view(&ctx, &env);

        assert_eq!(after.scale, 1.0);
        assert_eq!(after.lines, before.lines, "the same rows as at 0");
        assert_eq!(after.text_size(), (after.rect.width, after.rect.height));
        // Said, though not drawn.
        let line = after.mode_line.expect("a status line");
        assert!(line.contains(" +2"), "{line:?}");
    }

    #[test]
    fn a_front_end_that_draws_scaled_text_is_sent_fewer_larger_cells() {
        let (ctx, env) = editor(100, true);
        let at_frame = view(&ctx, &env);
        assert_eq!(at_frame.scale, 1.0, "a buffer at 0 is at the frame's size");

        run("(set-buffer-text-scale 2)", &env, &ctx);
        let view = view(&ctx, &env);
        assert!(close(view.scale, TWO_STEPS), "{}", view.scale);
        assert_eq!(view.rect, at_frame.rect, "where the text goes is the same");
        let (columns, rows) = view.text_size();
        assert_eq!((columns, rows), (55, 15), "80 by 22 at 1.44");
        assert_eq!(view.lines.len(), rows);
        assert!(
            view.lines
                .iter()
                .all(|line| line.chars().count() <= columns)
        );
        let text_height = ctx.windows(|windows| {
            windows
                .root()
                .window_at(0, 0)
                .expect("a window at the origin")
                .text_height
        });
        assert_eq!(text_height, rows, "a screenful is the rows drawn");

        // Point on the last row: the view follows it in its own rows.
        run("(goto-line 20)", &env, &ctx);
        let view = self::view(&ctx, &env);
        assert_eq!(view.cursor_rel_pos.map(|(_, row)| row < rows), Some(true));
    }

    #[test]
    fn the_gutter_is_as_large_as_the_text_and_takes_the_frame_s_columns_it_reaches() {
        let (ctx, env) = editor(100, true);
        ctx.with_buffer_mut("*scratch*", |b| {
            b.minor_modes.push(ActiveMinor {
                name: "display-line-numbers-mode".into(),
                lighter: String::new(),
            });
            b.text_scale = 1;
        });
        let view = view(&ctx, &env);
        let numbers = view.gutter[0].text.chars().count();
        assert!(numbers > 0, "the lines are numbered");
        assert_eq!(view.gutter_width, frame_cells(numbers, 1.2));
        assert!(view.gutter_size() >= numbers);
        assert_eq!(view.rect.x, view.gutter_width as isize);
        assert_eq!(view.gutter.len(), view.text_size().1);
    }

    #[test]
    fn a_terminal_shown_larger_is_given_fewer_rows_and_columns() {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        ctx.set_capabilities(Capabilities::default().with_scaled_text(true));
        let (input, _) = std::sync::mpsc::sync_channel(16);
        let console = Arc::new(Console::new(
            Terminal::new(80, 24, 100),
            Process::local(None),
            None,
            input,
        ));
        ctx.add_terminal("*t*", console.clone(), LispExp::nil());
        ctx.new_buffer_as("*t*", None, None, BufferRole::Terminal, &env);
        ctx.with_buffer_mut("*t*", |buf| {
            buf.put_data(TERMINAL, "*t*".to_string());
            buf.text_scale = 2;
        });
        run(r#"(switch-to-buffer "*t*")"#, &env, &ctx);
        // The first frame gives the terminal its size, the second shows it.
        ctx.snapshot(&env, W, H);
        let frame = ctx.snapshot(&env, W, H);
        let view = frame
            .views
            .iter()
            .find(|view| view.buffer_name == "*t*")
            .expect("a window shows the terminal");
        assert!(close(view.scale, TWO_STEPS));
        let size = {
            let screen = console.screen();
            (screen.grid().cols(), screen.grid().rows())
        };
        assert_eq!(size, view.text_size());
        assert_eq!(size, (55, 15));
    }

    // ----------------------------------------------------------------
    // The mouse
    // ----------------------------------------------------------------

    #[test]
    fn a_click_lands_on_the_character_under_it_at_the_window_s_scale() {
        let (ctx, env) = editor(100, true);
        run("(set-buffer-text-scale 2)", &env, &ctx);
        let _ = view(&ctx, &env);

        // Column 15 of the frame is under the 11th cell of 1.44, row 10 under
        // the 8th: (15.5 / 1.44, 10.5 / 1.44), rounded down.
        mouse(
            &ctx,
            &env,
            MouseKind::Down(MouseButton::Left),
            15,
            10,
            false,
        );
        mouse(&ctx, &env, MouseKind::Up(MouseButton::Left), 15, 10, false);
        let point = ctx.with_buffer("*scratch*", |b| b.text.cursor_pos());
        assert_eq!(point, Some((7, 10)));

        // What is left of the frame's rows under the last whole row is still
        // the text: its last row.
        mouse(&ctx, &env, MouseKind::Down(MouseButton::Left), 0, 21, false);
        mouse(&ctx, &env, MouseKind::Up(MouseButton::Left), 0, 21, false);
        let point = ctx.with_buffer("*scratch*", |b| b.text.cursor_pos());
        assert_eq!(point, Some((14, 0)));
    }

    #[test]
    fn ctrl_and_the_wheel_scale_the_buffer_under_the_pointer_and_scroll_nothing() {
        let (ctx, env) = editor(100, true);
        let scroll = |ctx: &Ctx| {
            ctx.windows(|windows| windows.root().window_at(0, 0).map(|win| win.scroll_y))
        };
        mouse(&ctx, &env, MouseKind::ScrollUp, 5, 5, true);
        assert_eq!(steps(&ctx), 1, "a notch up is a step larger");
        mouse(&ctx, &env, MouseKind::ScrollDown, 5, 5, true);
        mouse(&ctx, &env, MouseKind::ScrollDown, 5, 5, true);
        assert_eq!(steps(&ctx), -1);
        assert_eq!(scroll(&ctx), Some(0), "the view did not move");
        let point = ctx.with_buffer("*scratch*", |b| b.text.cursor_pos_1d());
        assert_eq!(point, Some(0), "nor did point");

        // Without Ctrl, the wheel scrolls as ever.
        mouse(&ctx, &env, MouseKind::ScrollDown, 5, 5, false);
        assert_eq!(steps(&ctx), -1);
        assert_eq!(scroll(&ctx), Some(3));
    }

    // ----------------------------------------------------------------
    // Floating windows
    // ----------------------------------------------------------------

    fn rect(x: isize, y: isize, width: usize, height: usize) -> Rect {
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn a_float_grows_about_its_middle_and_stays_in_the_frame_with_its_border() {
        let frame = rect(0, 0, 80, 23);
        let prompt = rect(10, 9, 60, 3);
        assert_eq!(float_rect(prompt, 1.0, frame, true), prompt);
        // 72 by 4: six columns more on each side, the odd row above.
        assert_eq!(float_rect(prompt, 1.2, frame, true), rect(4, 8, 72, 4));
        // Smaller about the middle too: 50 columns, 5 fewer on each side.
        assert_eq!(
            float_rect(prompt, 1.0 / 1.2, frame, true),
            rect(15, 9, 50, 3)
        );

        // Near a corner it grows the other way, its border still in the
        // frame; without a border, to the frame's edge.
        let note = rect(2, 1, 40, 6);
        assert_eq!(float_rect(note, TWO_STEPS, frame, true), rect(1, 1, 58, 9));
        assert_eq!(float_rect(note, TWO_STEPS, frame, false), rect(0, 0, 58, 9));

        // Larger than the frame, it is cut to it.
        let backtrace = rect(4, 2, 72, 19);
        assert_eq!(
            float_rect(backtrace, TWO_STEPS, frame, true),
            rect(1, 1, 78, 21)
        );
    }

    /// The editor with a float on *scratch*: *note*, 40 by 6 at (20, 8),
    /// holding a line, its text scaled by STEPS.
    fn with_note(scaled: bool, steps: i32) -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = editor(30, scaled);
        run(
            r#"(make-floating-window "*note*" 20 8 40 6 "Note")"#,
            &env,
            &ctx,
        );
        ctx.with_buffer_mut("*note*", |b| {
            b.text = GapBuffer::from("a note\n");
            b.text_scale = steps;
        });
        (ctx, env)
    }

    fn note(ctx: &Ctx, env: &Arc<Env<Ctx>>) -> RenderableWindowView {
        ctx.snapshot(env, W, H)
            .views
            .into_iter()
            .find(|view| view.buffer_name == "*note*")
            .expect("*note* must be on screen")
    }

    #[test]
    fn a_float_of_scaled_text_is_drawn_larger_about_its_middle_holding_what_it_asked_for() {
        let (ctx, env) = with_note(true, 2);
        let view = note(&ctx, &env);
        // 58 by 9 of the frame's cells: (40 by 6) times 1.44, rounded up, the
        // nine columns and two rows more on the left and above, one row less
        // below.
        assert_eq!(view.rect, rect(11, 6, 58, 9));
        assert!(close(view.scale, TWO_STEPS));
        assert_eq!(view.text_size(), (40, 6), "the cells it asked for");
        assert_eq!(view.lines.first().map(String::as_str), Some("a note"));
        assert!(view.lines.len() <= 6);

        // At the frame's size, where it was asked for.
        let (ctx, env) = with_note(true, 0);
        let view = note(&ctx, &env);
        assert_eq!(view.rect, rect(20, 8, 40, 6));
        assert_eq!(view.scale, 1.0);
    }

    #[test]
    fn a_front_end_that_draws_no_scaled_text_gets_the_float_it_asked_for() {
        let (ctx, env) = with_note(false, 2);
        let view = note(&ctx, &env);
        assert_eq!(view.rect, rect(20, 8, 40, 6));
        assert_eq!(view.scale, 1.0);
    }

    #[test]
    fn the_mouse_finds_a_float_where_it_is_drawn_and_ctrl_and_the_wheel_scale_it() {
        let (ctx, env) = with_note(true, 0);
        let _ = note(&ctx, &env);
        // (12, 7) is outside the float asked for: the window beneath.
        assert!(matches!(ctx.hit_test(12, 7), Some(Hit::Text { .. })));

        // Ctrl and the wheel over the float scale its buffer, not the one
        // beneath, and the float grows over (12, 7).
        mouse(&ctx, &env, MouseKind::ScrollUp, 30, 10, true);
        mouse(&ctx, &env, MouseKind::ScrollUp, 30, 10, true);
        let note_steps = ctx.with_buffer("*note*", |b| b.text_scale);
        assert_eq!(note_steps, Some(2));
        assert_eq!(steps(&ctx), 0, "*scratch* is as it was");
        assert_eq!(note(&ctx, &env).rect, rect(11, 6, 58, 9));
        assert!(matches!(ctx.hit_test(12, 7), Some(Hit::Floating { .. })));
    }

    // ----------------------------------------------------------------
    // The keys
    // ----------------------------------------------------------------

    #[test]
    fn c_x_c_plus_then_plus_minus_and_zero_go_on_until_another_key() {
        let (ctx, env) = editor(3, true);
        press(&ctx, &env, "C-x C-+");
        assert_eq!(steps(&ctx), 1);
        press(&ctx, &env, "+");
        press(&ctx, &env, "=");
        assert_eq!(steps(&ctx), 3, "+ and = both make it larger");
        press(&ctx, &env, "-");
        assert_eq!(steps(&ctx), 2);
        press(&ctx, &env, "C--");
        assert_eq!(steps(&ctx), 1, "with Ctrl held too");
        press(&ctx, &env, "0");
        assert_eq!(steps(&ctx), 0);
        press(&ctx, &env, "+");
        assert_eq!(steps(&ctx), 1);

        // Another key does what it always does, and the offer is gone.
        press(&ctx, &env, "x");
        press(&ctx, &env, "+");
        assert_eq!(steps(&ctx), 1);
        let text = ctx.with_buffer("*scratch*", |b| b.text.to_string());
        assert!(text.unwrap_or_default().starts_with("x+"));
    }

    #[test]
    fn c_x_c_minus_goes_down_and_c_x_c_0_back_to_the_frame_s_size() {
        let (ctx, env) = editor(3, true);
        press(&ctx, &env, "C-x C--");
        press(&ctx, &env, "-");
        assert_eq!(steps(&ctx), -2);
        press(&ctx, &env, "C-x C-0");
        assert_eq!(steps(&ctx), 0);
        // Then a step at a press, though 0 was asked.
        press(&ctx, &env, "+");
        assert_eq!(steps(&ctx), 1);
    }

    #[test]
    fn a_prefix_argument_is_the_size_of_every_step_and_the_end_stops_it() {
        let (ctx, env) = editor(3, true);
        press(&ctx, &env, "C-u C-x C-+");
        assert_eq!(steps(&ctx), 4);
        press(&ctx, &env, "+");
        assert_eq!(
            steps(&ctx),
            7,
            "four times the frame's size is 7 steps of 1.2"
        );
        press(&ctx, &env, "-");
        assert_eq!(steps(&ctx), 3);
    }

    #[test]
    fn the_status_line_says_the_scale_after_the_minor_modes() {
        let (ctx, env) = editor(3, false);
        let line = |ctx: &Ctx, env| view(ctx, env).mode_line.expect("a status line");
        assert!(!line(&ctx, &env).contains("+0"), "nothing at 0");
        run("(set-buffer-text-scale -1)", &env, &ctx);
        assert!(line(&ctx, &env).contains(" -1"), "{:?}", line(&ctx, &env));
        run("(set-buffer-text-scale 2)", &env, &ctx);
        assert!(line(&ctx, &env).contains(" +2"), "{:?}", line(&ctx, &env));
    }

    #[test]
    fn an_offer_is_not_put_up_over_a_question() {
        let (ctx, env) = editor(3, true);
        run(
            r#"(set-transient-keymap '(("y" . clear-transient-keymap)) "Sure?")"#,
            &env,
            &ctx,
        );
        let offered = run(
            r#"(set-transient-keymap '(("+" . clear-transient-keymap)) "Offer" 'release)"#,
            &env,
            &ctx,
        );
        assert!(offered.is_nil());
        assert_eq!(
            ctx.transient_message(),
            "Sure?",
            "the question still stands"
        );
    }

    // ----------------------------------------------------------------
    // The primitives
    // ----------------------------------------------------------------

    #[test]
    fn the_scale_is_read_set_kept_within_its_ends_and_refused_for_no_buffer() {
        let (ctx, env) = editor(3, false);
        let number = |src: &str| match run(src, &env, &ctx) {
            LispExp::Number(n) => n,
            other => panic!("{src}: {other:?}"),
        };
        assert_eq!(number("(buffer-text-scale)"), 0.0);
        assert_eq!(number("(set-buffer-text-scale 3.7)"), 3.0, "rounded down");
        assert_eq!(number(r#"(buffer-text-scale "*scratch*")"#), 3.0);
        assert_eq!(number("(set-buffer-text-scale 100)"), 7.0);
        assert_eq!(number("(set-buffer-text-scale -100)"), -7.0);
        run("(setq text-scale-mode-step 2)", &env, &ctx);
        assert_eq!(number("(set-buffer-text-scale 5)"), 2.0);
        // A step that is no step counts as 1.2.
        run("(setq text-scale-mode-step 1)", &env, &ctx);
        assert_eq!(number("(set-buffer-text-scale 100)"), 7.0);

        assert!(run(r#"(buffer-text-scale "nowhere")"#, &env, &ctx).is_nil());
        assert!(eval_str(r#"(set-buffer-text-scale 1 "nowhere")"#, &env, &ctx).is_err());
        assert!(eval_str(r#"(set-buffer-text-scale "big")"#, &env, &ctx).is_err());
    }

    #[test]
    fn the_capability_is_what_the_front_end_declared() {
        let (ctx, env) = editor(3, false);
        assert!(run("(frame-capability 'scaled-text)", &env, &ctx).is_nil());
        ctx.set_capabilities(Capabilities::default().with_scaled_text(true));
        assert!(!run("(frame-capability 'scaled-text)", &env, &ctx).is_nil());
        assert!(run("(frame-capability 'telepathy)", &env, &ctx).is_nil());
    }

    // ----------------------------------------------------------------
    // The wire
    // ----------------------------------------------------------------

    #[test]
    fn the_scale_and_the_capability_cross_the_wire_as_they_were() {
        let (ctx, env) = editor(100, true);
        run("(set-buffer-text-scale 2)", &env, &ctx);
        let frame = ctx.snapshot(&env, W, H);
        let mut w = Writer::new();
        write_snapshot(&mut w, &frame, None);
        let bytes = w.into_bytes();
        let mut r = Reader::new(&bytes);
        let read = read_snapshot(&mut r, None).expect("the snapshot reads back");
        assert_eq!(read.views, frame.views, "the scale to the bit");

        let declared = Capabilities::default().with_scaled_text(true);
        let mut bytes = Vec::new();
        FromClient::Capabilities(declared)
            .write_to(&mut bytes)
            .expect("written");
        match FromClient::read_from(&mut bytes.as_slice()) {
            Ok(Some(FromClient::Capabilities(read))) => assert_eq!(read, declared),
            other => panic!("not the capabilities back: {other:?}"),
        }

        // What a session composes for: what every front end draws.
        let gui = Capabilities::default().with_scaled_text(true);
        let terminal = Capabilities::default();
        assert!(gui.common(gui).scaled_text);
        assert!(!gui.common(terminal).scaled_text);
        assert!(!terminal.common(gui).scaled_text);
    }
}
