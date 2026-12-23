//! The terminal's benchmarks: what the parser, the semantics and the grid
//! read in a second, of plain text and of text full of SGR; the way from a
//! byte the program writes to the frame that shows it; the snapshot of a
//! large terminal.
use super::metrics::{Measurement, repeat_elapsed, time_median};
use super::report::{Report, Row};
use crate::buffer::{BufferRole, utf8_gap_buffer::Utf8GapBuffer};
use crate::editor::terminals::{Console, TERMINAL};
use crate::editor::{EditorState, TERMINAL_INTERVAL, create_global_env};
use crate::host::process::Process;
use crate::term::terminal::Terminal;
use risp::{Env, LispExp, Parser, eval};
use std::sync::Arc;
use std::time::Instant;

type Ctx = EditorState<Utf8GapBuffer>;

/// How much each throughput sample reads, in reads of 64 KiB.
const BYTES: usize = 4 << 20;
const READ: usize = 64 << 10;

/// A frame at 60 Hz, in milliseconds.
const FRAME_MS: f64 = 1000.0 / 60.0;

pub(super) fn timing(report: &mut Report) {
    let line = "The quick brown fox jumps over the lazy dog: 0123456789, àèìòù.\r\n";
    let plain = line.repeat(BYTES / line.len()).into_bytes();
    let mut sgr = String::new();
    while sgr.len() < BYTES {
        let n = sgr.len();
        sgr += &format!(
            "\x1b[{};38;5;{}m{}\x1b[0m",
            [1, 3, 4, 7][n % 4],
            n % 256,
            (b'a' + (n % 26) as u8) as char
        );
        if n % 79 == 0 {
            sgr += "\r\n";
        }
    }
    let plain_rate = throughput(&plain);
    let sgr_rate = throughput(sgr.as_bytes());
    let echo = echo();
    let echo_ms = TERMINAL_INTERVAL.as_secs_f64() * 1e3 + echo.median.as_secs_f64() * 1e3;
    let snapshot = snapshot();

    report.section(
        "TERMINAL",
        "Read 4 MiB into a terminal of 80 by 24, parser, semantics and grid, as plain\n\
         text and as text whose every character has an SGR of its own; write one byte\n\
         and take the frame that shows it; take the snapshot of a window that shows a\n\
         terminal of 200 by 60 whose every cell has a style of its own. The targets\n\
         hold for a release build.",
        vec![
            mb_per_second(
                "terminal/plain-mb-s",
                "plain text",
                plain.len(),
                plain_rate,
                "advisory target: at least 100 MB/s",
            ),
            mb_per_second(
                "terminal/sgr-mb-s",
                "text full of SGR",
                sgr.len(),
                sgr_rate,
                "no target; what SGR costs",
            ),
            Row::timed(
                "terminal/byte-to-frame-ms",
                "a byte to the frame that shows it",
                echo.median.as_secs_f64() * 1e3,
                echo.display_ms(),
                "80 by 24; the work, without the wait",
            ),
            Row::new(
                "terminal/echo-ms",
                "  with the wait for the frame",
                echo_ms,
                format!("{echo_ms:.2} ms"),
                format!("advisory target: within a frame, {FRAME_MS:.1} ms"),
            ),
            Row::timed(
                "terminal/snapshot-200x60-ms",
                "snapshot of 200 by 60, every cell styled",
                snapshot.median.as_secs_f64() * 1e3,
                snapshot.display_ms(),
                "advisory target: below 5 ms",
            ),
        ],
    );
}

/// How long a fresh terminal of 80 by 24 takes to read BYTES.
fn throughput(bytes: &[u8]) -> Measurement {
    repeat_elapsed(|| {
        let mut terminal = Terminal::new(80, 24, 10_000);
        let start = Instant::now();
        for read in bytes.chunks(READ) {
            terminal.advance(read);
        }
        let elapsed = start.elapsed();
        assert!(terminal.grid().scrollback().len() > 0);
        elapsed
    })
}

/// The row of a throughput: BYTES read in TIME, in MB/s.
fn mb_per_second(key: &str, label: &str, bytes: usize, time: Measurement, note: &str) -> Row {
    let rate = |seconds: f64| bytes as f64 / seconds.max(f64::EPSILON) / 1e6;
    let median = rate(time.median.as_secs_f64());
    Row::timed(
        key,
        label,
        median,
        format!(
            "{median:.0} MB/s [{:.0}-{:.0}]",
            rate(time.max.as_secs_f64()),
            rate(time.min.as_secs_f64())
        ),
        note,
    )
}

fn run(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) {
    let ast = Parser::new(&format!("(progn {src})"))
        .next()
        .expect("benchmark source must parse");
    let _command = ctx.begin_command();
    eval(&ast, env.clone(), ctx).unwrap_or_else(|why| panic!("evaluating {src}: {why:?}"));
}

/// An editor whose window shows a terminal with no program, and the
/// terminal: what its reading thread would do, the benchmark does.
fn showing() -> (Ctx, Arc<Env<Ctx>>, Arc<Console>) {
    let (ctx, env) = create_global_env::<Utf8GapBuffer>().expect("global env");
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

/// A byte written to a screen of 80 by 24 full of text, and the snapshot of
/// the frame that shows it: the work of the echo of a key.
fn echo() -> Measurement {
    let (ctx, env, console) = showing();
    // 24 rows of text, a status line and the echo area.
    ctx.snapshot(&env, 80, 26);
    let line = "0123456789abcdefghijklmnopqrstuvwxyz".repeat(2);
    for _ in 0..24 {
        ctx.terminal_output(&console, format!("\r\n{line}").as_bytes());
    }
    ctx.snapshot(&env, 80, 26);
    time_median(|| {
        ctx.terminal_output(&console, b"x");
        std::hint::black_box(ctx.snapshot(&env, 80, 26));
    })
}

/// The snapshot of a window that shows a terminal of 200 by 60 whose every
/// cell has a style of its own.
fn snapshot() -> Measurement {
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
    time_median(|| {
        std::hint::black_box(ctx.snapshot(&env, 200, 62));
    })
}
