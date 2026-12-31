//! The terminal on the screen: a window that shows one draws its grid, the
//! styles of its cells and its cursor; a change asks for a frame soon, but
//! not while the program draws one of its own; the window's size reaches the
//! pty; the wheel scrolls the scrollback; `term-copy` copies the scrollback
//! and the screen into a buffer of their own. A real program only for the
//! pty, on Unix, waited for within a deadline.
//!
//! Design: `doc/architettura-editor.typ, <term-disegno>`.
#[cfg(test)]
mod tests {
    use crate::buffer::gap_buffer::GapBuffer;
    use crate::buffer::{BufferRole, BufferTrait};
    use crate::editor::terminals::{Console, TERMINAL};
    use crate::editor::{EditorState, MOUSE_MODE, TERMINAL_INTERVAL, create_global_env};
    use crate::host::process::Process;
    use crate::term::terminal::Terminal;
    use crate::ui::{
        Color, CursorShape, Face, FrameSnapshot, Highlight, RenderableWindowView, Style,
    };
    use crate::{KeyModifiers, MouseEvent, MouseKind};
    use risp::{Env, LispExp, Parser, eval};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    type Ctx = EditorState<GapBuffer>;

    /// The frame the tests draw: a window of 30 by 6 rows of text, under its
    /// status line and over the echo area.
    const WIDTH: usize = 30;
    const HEIGHT: usize = 8;

    fn run(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> LispExp<Ctx> {
        let ast = Parser::new(&format!("(progn {src})"))
            .next()
            .expect("test source must parse");
        let _command = ctx.begin_command();
        eval(&ast, env.clone(), ctx).unwrap_or_else(|why| panic!("evaluating {src}: {why:?}"))
    }

    /// An editor whose window shows the terminal `*t*`, with no program: what
    /// its reading thread would do, the test does.
    fn showing() -> (Ctx, Arc<Env<Ctx>>, Arc<Console>) {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        let (input, _) = std::sync::mpsc::sync_channel(16);
        let console = Arc::new(Console::new(
            Terminal::new(80, 24, 100),
            Process::local(None),
            None,
            input,
        ));
        ctx.add_terminal("*t*", console.clone(), LispExp::nil());
        ctx.new_buffer_as("*t*", None, None, BufferRole::Terminal, &env);
        ctx.with_buffer_mut("*t*", |buf| buf.put_data(TERMINAL, "*t*".to_string()));
        run(r#"(switch-to-buffer "*t*")"#, &env, &ctx);
        (ctx, env, console)
    }

    /// Takes the frames that give the terminal the window's size, and
    /// returns the last, after which nothing is owed.
    fn settled(ctx: &Ctx, env: &Arc<Env<Ctx>>) -> FrameSnapshot {
        ctx.snapshot(env, WIDTH, HEIGHT);
        ctx.snapshot(env, WIDTH, HEIGHT)
    }

    fn view<'a>(frame: &'a FrameSnapshot, name: &str) -> &'a RenderableWindowView {
        frame
            .views
            .iter()
            .find(|view| view.buffer_name == name)
            .expect("a window shows the buffer")
    }

    #[test]
    fn a_terminal_window_shows_the_rows_the_styles_and_the_cursor_of_its_grid() {
        let (ctx, env, console) = showing();
        settled(&ctx, &env);
        ctx.terminal_output(
            &console,
            b"plain \x1b[1;31mred\x1b[0m\r\n\x1b[44mblue\x1b[0m\x1b[6 q",
        );
        let frame = ctx.snapshot(&env, WIDTH, HEIGHT);
        let view = view(&frame, "*t*");
        let size = {
            let screen = console.screen();
            (screen.grid().cols(), screen.grid().rows())
        };
        assert_eq!(size, (view.rect.width, view.rect.height));
        assert_eq!(view.lines[0].trim_end(), "plain red");
        assert_eq!(view.lines[1].trim_end(), "blue");
        let styled = |row, start_col, end_col, style| Highlight {
            row,
            start_col,
            end_col,
            face: Face::DEFAULT,
            style: Some(style),
        };
        assert_eq!(
            view.highlights,
            vec![
                styled(
                    0,
                    6,
                    9,
                    Style {
                        fg: Some(Color::Indexed(1)),
                        bold: true,
                        ..Style::plain()
                    }
                ),
                styled(
                    1,
                    0,
                    4,
                    Style {
                        bg: Some(Color::Indexed(4)),
                        ..Style::plain()
                    }
                ),
            ]
        );
        assert_eq!(view.cursor_rel_pos, Some((4, 1)));
        assert_eq!(view.cursor_shape, Some(CursorShape::Bar));
    }

    #[test]
    fn a_change_of_the_grid_asks_for_a_frame_within_eight_milliseconds() {
        let (ctx, env, console) = showing();
        let frame = settled(&ctx, &env);
        let before = ctx.next_redraw_in(&env, &frame);
        assert!(
            before.is_none_or(|due| due > TERMINAL_INTERVAL),
            "nothing changed, yet a frame is due in {before:?}"
        );
        ctx.terminal_output(&console, b"x");
        let due = ctx.next_redraw_in(&env, &frame);
        assert!(
            due.is_some_and(|due| due <= TERMINAL_INTERVAL),
            "a frame is due in {due:?}"
        );
    }

    #[test]
    fn no_frame_is_asked_for_while_the_program_draws_one_of_its_own() {
        let (ctx, env, console) = showing();
        let frame = settled(&ctx, &env);
        let woken = Arc::new(AtomicUsize::new(0));
        ctx.on_background_change({
            let woken = woken.clone();
            move || {
                woken.fetch_add(1, Ordering::SeqCst);
            }
        });
        ctx.terminal_output(&console, b"\x1b[?2026hhalf");
        assert_eq!(woken.load(Ordering::SeqCst), 0);
        let held = ctx.next_redraw_in(&env, &frame);
        assert!(
            held.is_none_or(|due| due > TERMINAL_INTERVAL),
            "a frame is due in {held:?} while the program draws"
        );
        ctx.terminal_output(&console, b" done\x1b[?2026l");
        assert_eq!(woken.load(Ordering::SeqCst), 1);
        let due = ctx.next_redraw_in(&env, &frame);
        assert!(due.is_some_and(|due| due <= TERMINAL_INTERVAL));
        let frame = ctx.snapshot(&env, WIDTH, HEIGHT);
        assert_eq!(view(&frame, "*t*").lines[0].trim_end(), "half done");
    }

    #[test]
    fn the_wheel_scrolls_the_scrollback_and_goes_to_a_program_that_asked_for_the_mouse() {
        let (ctx, env, console) = showing();
        env.set_variable(MOUSE_MODE.into(), LispExp::symbol("t".into()));
        let frame = settled(&ctx, &env);
        let rows = view(&frame, "*t*").rect.height;
        let lines: String = (0..20).map(|n| format!("line {n}\r\n")).collect();
        ctx.terminal_output(&console, lines.as_bytes());
        let wheel = |kind, shift| MouseEvent {
            kind,
            column: 2,
            row: 1,
            modifiers: KeyModifiers {
                shift,
                ..KeyModifiers::default()
            },
        };
        assert!(ctx.handle_mouse_event(wheel(MouseKind::ScrollUp, false), &env));
        let frame = ctx.snapshot(&env, WIDTH, HEIGHT);
        // Three rows back from a screen whose last row is the empty one.
        assert_eq!(
            view(&frame, "*t*").lines.last().map(|line| line.trim_end()),
            Some("line 17")
        );
        assert_eq!(view(&frame, "*t*").lines.len(), rows);

        // A program that asks for the mouse has the wheel, but with Shift.
        let (sent, queued) = std::sync::mpsc::sync_channel(16);
        let console = Arc::new(Console::new(
            Terminal::new(WIDTH, rows, 100),
            Process::local(None),
            None,
            sent,
        ));
        console.advance(b"\x1b[?1000h\x1b[?1006h");
        ctx.forget_terminal("*t*");
        ctx.add_terminal("*t*", console, LispExp::nil());
        assert!(ctx.handle_mouse_event(wheel(MouseKind::ScrollDown, false), &env));
        assert_eq!(queued.try_recv().ok(), Some(b"\x1b[<65;3;2M".to_vec()));
        ctx.handle_mouse_event(wheel(MouseKind::ScrollDown, true), &env);
        assert!(queued.try_recv().is_err());
    }

    #[test]
    fn term_copy_makes_a_view_buffer_with_the_text_the_overlays_and_point() {
        let (ctx, env, console) = showing();
        console.resize(10, 3);
        ctx.terminal_output(
            &console,
            b"one\r\ntwo \x1b[32mgreen\x1b[0m\r\nabcdefghijkl\r\n$ ",
        );
        assert_eq!(
            run(r#"(term-copy "*t*")"#, &env, &ctx),
            LispExp::string("*t* copy".to_string())
        );
        let (role, text, point, overlays) = ctx
            .with_buffer("*t* copy", |buf| {
                (
                    buf.role(),
                    buf.text.to_string(),
                    buf.text.cursor_pos_1d(),
                    buf.overlays
                        .iter()
                        .map(|overlay| (overlay.start, overlay.end, overlay.look.style))
                        .collect::<Vec<_>>(),
                )
            })
            .expect("the copy");
        assert_eq!(role, BufferRole::View);
        // The line the margin cut is one again, and the space before the
        // cursor stays.
        assert_eq!(text, "one\ntwo green\nabcdefghijkl\n$ ");
        assert_eq!(point, text.chars().count());
        let green = Style {
            fg: Some(Color::Indexed(2)),
            ..Style::plain()
        };
        assert_eq!(overlays, vec![(8, 13, Some(green))]);
    }

    #[cfg(unix)]
    #[test]
    fn the_size_of_the_window_reaches_the_pty() {
        /// How long the shell may take to answer.
        const DEADLINE: Duration = Duration::from_secs(20);
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        run(
            r#"(defvar ended nil)
               (defun record (name kind value) (if (eq kind 'exit) (setq ended t)))
               (term-start "*sh*" "/bin/sh" nil 'record)
               (switch-to-buffer "*sh*")"#,
            &env,
            &ctx,
        );
        let frame = ctx.snapshot(&env, WIDTH, HEIGHT);
        let rect = view(&frame, "*sh*").rect;
        // Return as a key, since bash takes one in a paste as text.
        run(
            r#"(term-send-string "stty size" "*sh*") (term-send-key "<ret>" "*sh*")"#,
            &env,
            &ctx,
        );
        let answer = format!("{} {}", rect.height, rect.width);
        let rows = || {
            let term = ctx.terminal("*sh*").expect("the terminal");
            let screen = term.console.screen();
            let grid = screen.grid();
            (0..grid.rows())
                .map(|row| grid.row(row).text().trim_end().to_string())
                .collect::<Vec<_>>()
        };
        let deadline = Instant::now() + DEADLINE;
        // After the prompt, which the shell may write after the echo.
        while !rows().iter().any(|row| row.ends_with(&answer)) {
            assert!(
                Instant::now() < deadline,
                "{answer:?} did not show; the screen is {:#?}",
                rows()
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        run(r#"(term-stop "*sh*")"#, &env, &ctx);
        let deadline = Instant::now() + DEADLINE;
        while !run("ended", &env, &ctx).is_truthy() {
            assert!(Instant::now() < deadline, "the shell did not end");
            if !ctx.tick(&env) {
                std::thread::sleep(Duration::from_millis(2));
            }
        }
    }

    /// The snapshot of a window that shows a terminal of 200 by 60 whose
    /// every cell has a style of its own: the goal is under 5 ms.
    #[test]
    #[ignore = "a measure: cargo test --release -- --ignored term_display"]
    fn the_snapshot_of_a_terminal_of_200_by_60_takes_under_5_ms() {
        let (ctx, env, console) = showing();
        // 60 rows of text, a status line and the echo area.
        ctx.snapshot(&env, 200, 62);
        let mut output = String::new();
        for row in 0..60 {
            for col in 0..200 {
                output += &format!(
                    "\x1b[38;5;{}m{}",
                    (row + col) % 256,
                    (b'a' + (col % 26) as u8) as char
                );
            }
        }
        ctx.terminal_output(&console, output.as_bytes());
        let rounds = 50;
        let started = Instant::now();
        for _ in 0..rounds {
            std::hint::black_box(ctx.snapshot(&env, 200, 62));
        }
        let each = started.elapsed() / rounds;
        eprintln!("the snapshot of a terminal of 200 by 60: {each:?}");
        assert!(each < Duration::from_millis(5), "{each:?}");
    }
}
