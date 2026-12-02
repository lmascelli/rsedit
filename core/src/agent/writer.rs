//! The agent's writer: three queues -- control, interactive, bulk -- and the
//! thread that empties them into the output: control first, then the other
//! two in turn, 16 KiB at a time, the bulk only as far as its window allows.
//!
//! Design: `doc/architettura-editor.typ, <remoto-agente>`.
use crate::wire::{Frame, HEADER, Kind, WireError, write_frame};
use std::collections::VecDeque;
use std::io::{self, BufWriter, Write};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// The most bytes a lane writes before the other has its turn, and the size
/// of the pieces a long answer is cut into.
pub(super) const PIECE: usize = 16 * 1024;

/// The smallest and the largest the bulk window grows to.
const WINDOW_MIN: u64 = 64 * 1024;
const WINDOW_MAX: u64 = 4 * 1024 * 1024;

/// How many bytes of bulk wait in their queue, at most, before whoever adds
/// more waits too.
const BULK_WAITING: usize = 1024 * 1024;

/// The queues, shared by whoever answers and the thread that writes.
#[derive(Default)]
pub(super) struct Queues {
    state: Mutex<State>,
    /// Signalled when a frame is added, a piece leaves the bulk queue, a
    /// `Pong` comes back, or the writing stops.
    changed: Condvar,
}

#[derive(Default)]
struct State {
    control: VecDeque<Frame<Kind>>,
    interactive: VecDeque<Frame<Kind>>,
    bulk: VecDeque<Frame<Kind>>,
    /// The bytes of the frames in `bulk`.
    bulk_waiting: usize,
    /// Whether the interactive lane had the last turn.
    interactive_last: bool,
    window: Window,
    /// Nothing more is queued, and only the control lane is still written.
    closed: bool,
}

/// How many bytes of bulk may be in flight: written, and not yet known to be
/// read. The other side's reading is known from its `Pong`s: a `Ping` goes
/// after the bulk it covers, and its answer says that all of it has arrived.
struct Window {
    size: u64,
    /// The bulk bytes written, and those of them read on the other side.
    written: u64,
    read: u64,
    /// The bulk bytes written when the last `Ping` went.
    marked: u64,
    /// The `Ping`s not yet answered, oldest first: number, bytes written
    /// before it, when it went.
    marks: VecDeque<(u32, u64, Instant)>,
    next_mark: u32,
    /// The least delay of a `Ping` measured, and the bandwidth, in bytes per
    /// second: the largest measured, which shrinks as new ones come.
    delay: Option<Duration>,
    bandwidth: f64,
    /// When the last answer came.
    last_answer: Option<Instant>,
}

impl Default for Window {
    fn default() -> Self {
        Window {
            size: WINDOW_MIN,
            written: 0,
            read: 0,
            marked: 0,
            marks: VecDeque::new(),
            next_mark: 0,
            delay: None,
            bandwidth: 0.0,
            last_answer: None,
        }
    }
}

impl Window {
    /// Whether more bulk may go.
    fn open(&self) -> bool {
        self.written - self.read < self.size
    }

    /// Returns a `Ping` covering every byte written so far.
    fn mark(&mut self) -> Frame<Kind> {
        let number = self.next_mark;
        self.next_mark = number.wrapping_add(1);
        self.marks.push_back((number, self.written, Instant::now()));
        self.marked = self.written;
        Frame {
            kind: Kind::Ping,
            number,
            body: Vec::new(),
        }
    }

    /// Takes note that the `Ping` NUMBER was answered NOW: what it covers was
    /// read, and the window becomes twice the bandwidth by the least delay,
    /// between its bounds. Twice, so that a window that does not fill the
    /// line measures more than itself, and grows.
    fn answered(&mut self, number: u32, now: Instant) {
        let Some(at) = self.marks.iter().position(|(mark, ..)| *mark == number) else {
            return;
        };
        let Some((_, written, sent)) = self.marks.drain(..=at).next_back() else {
            return;
        };
        let delay = now.saturating_duration_since(sent);
        let least = self.delay.map_or(delay, |least| least.min(delay));
        self.delay = Some(least);
        if let Some(last) = self.last_answer {
            let elapsed = now.saturating_duration_since(last).as_secs_f64();
            if elapsed > 0.0 {
                let measured = (written - self.read) as f64 / elapsed;
                self.bandwidth = measured.max(self.bandwidth * 7.0 / 8.0);
            }
        }
        self.last_answer = Some(now);
        self.read = written;
        let product = 2.0 * self.bandwidth * least.as_secs_f64();
        self.size = (product as u64).clamp(WINDOW_MIN, WINDOW_MAX);
    }
}

impl State {
    /// Returns the frames to write next, or `None` when none may go: all of
    /// the control lane; else up to `PIECE` bytes of the interactive or the
    /// bulk lane, in turn, the bulk followed by a `Ping` every quarter of its
    /// window; else, when the bulk waits on its window, the `Ping` that will
    /// open it.
    fn take(&mut self) -> Option<Vec<Frame<Kind>>> {
        if !self.control.is_empty() {
            return Some(self.control.drain(..).collect());
        }
        if self.closed {
            return None;
        }
        let interactive = !self.interactive.is_empty();
        let bulk = !self.bulk.is_empty() && self.window.open();
        let interactive_turn = match (interactive, bulk) {
            (true, true) => !self.interactive_last,
            (true, false) => true,
            (false, true) => false,
            (false, false) => {
                if !self.bulk.is_empty() && self.window.marked < self.window.written {
                    return Some(vec![self.window.mark()]);
                }
                return None;
            }
        };
        self.interactive_last = interactive_turn;
        let queue = if interactive_turn {
            &mut self.interactive
        } else {
            &mut self.bulk
        };
        let mut frames = Vec::new();
        let mut bytes = 0;
        while let Some(frame) = queue.front() {
            let size = HEADER + frame.body.len();
            if !frames.is_empty() && bytes + size > PIECE {
                break;
            }
            bytes += size;
            frames.extend(queue.pop_front());
        }
        if !interactive_turn {
            self.bulk_waiting -= bytes;
            self.window.written += bytes as u64;
            if self.window.written - self.window.marked >= self.window.size / 4 {
                frames.push(self.window.mark());
            }
        }
        Some(frames)
    }
}

impl Queues {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn wait<'a>(&self, state: MutexGuard<'a, State>) -> MutexGuard<'a, State> {
        self.changed
            .wait(state)
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Queues FRAME to go as soon as its lane allows: the data of a process
    /// in the interactive lane, anything else -- a reply, a `Pong` -- in
    /// control. Never waits.
    pub(super) fn send(&self, frame: Frame<Kind>) {
        let mut state = self.lock();
        if state.closed {
            return;
        }
        if matches!(frame.kind, Kind::Data | Kind::Eof | Kind::Exit) {
            state.interactive.push_back(frame);
        } else {
            state.control.push_back(frame);
        }
        self.changed.notify_all();
    }

    /// Queues FRAME, a piece of a long answer, in the bulk lane after those
    /// already there, waiting while too many wait. Returns `false`, the frame
    /// dropped, once nothing more is written.
    pub(super) fn send_bulk(&self, frame: Frame<Kind>) -> bool {
        let mut state = self.lock();
        while state.bulk_waiting >= BULK_WAITING && !state.closed {
            state = self.wait(state);
        }
        if state.closed {
            return false;
        }
        state.bulk_waiting += HEADER + frame.body.len();
        state.bulk.push_back(frame);
        self.changed.notify_all();
        true
    }

    /// Takes note that the other side answered the `Ping` NUMBER.
    pub(super) fn answered(&self, number: u32) {
        self.lock().window.answered(number, Instant::now());
        self.changed.notify_all();
    }

    /// Stops queueing: what waits is dropped but the control lane, which is
    /// still written, and whoever waits for room is told.
    pub(super) fn close(&self) {
        let mut state = self.lock();
        state.closed = true;
        state.interactive.clear();
        state.bulk.clear();
        state.bulk_waiting = 0;
        self.changed.notify_all();
    }
}

/// Starts the thread that writes the queues to OUTPUT, and returns them with
/// it. The thread ends once they are closed and the control lane is written,
/// or when OUTPUT fails, which closes them.
pub(super) fn start(
    output: impl Write + Send + 'static,
) -> io::Result<(Arc<Queues>, JoinHandle<io::Result<()>>)> {
    let queues = Arc::new(Queues::default());
    let writer = Arc::clone(&queues);
    let thread = std::thread::Builder::new()
        .name("agent-writer".into())
        .spawn(move || {
            let written = write_queues(&writer, output);
            writer.close();
            written
        })?;
    Ok((queues, thread))
}

/// Writes what QUEUES let go to OUTPUT, flushing it whenever there is
/// nothing more to write for now.
fn write_queues(queues: &Queues, output: impl Write) -> io::Result<()> {
    let mut out = BufWriter::new(output);
    loop {
        let taken = queues.lock().take();
        let frames = match taken {
            Some(frames) => frames,
            None => {
                out.flush()?;
                let mut state = queues.lock();
                loop {
                    if let Some(frames) = state.take() {
                        break frames;
                    }
                    if state.closed {
                        return Ok(());
                    }
                    state = queues.wait(state);
                }
            }
        };
        queues.changed.notify_all();
        for frame in &frames {
            write_frame(&mut out, frame).map_err(|why| match why {
                WireError::Io(why) => why,
                other => io::Error::other(other),
            })?;
        }
    }
}
