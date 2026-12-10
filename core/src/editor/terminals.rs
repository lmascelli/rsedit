//! The terminals the editor runs: the table of them by name, what each shares
//! with the threads that read and write its program -- the terminal under a
//! lock of its own, the queue of what goes to the program, how it ended --
//! and how its events reach Lisp: as calls owed to its function, on the
//! command thread between one command and the next. And what the windows that
//! show one ask of it: a frame soon after it changes, its size, the wheel.
//!
//! Design: `doc/architettura-editor.typ, <term-editor>`.
use super::processes::{Status, status_value};
use super::*;
use crate::host::process::{Process, resize_remote};
use crate::host::pty::Pty;
use crate::term::grid::Reflow;
use crate::term::input::{self, Modifiers, Mouse, MouseAction};
use crate::term::terminal::{Event, PromptMark, Terminal};
use crate::ui::{TerminalScreen, TerminalScreens};
use std::collections::BTreeMap;
use std::sync::mpsc::SyncSender;
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

/// The major mode of a terminal's buffer: its keymap hands every key it
/// leaves unbound to `term-send-key`.
pub(crate) const TERM_MODE: &str = "term-mode";

pub(crate) use crate::ui::TERMINAL;

/// The longest a program drawing a frame (2026) keeps it from the screen:
/// one that never says it has finished is shown all the same.
const SYNC_LIMIT: Duration = Duration::from_millis(150);

/// What a change of size does to what is written: ConPTY draws its screen
/// again itself.
const REFLOW: Reflow = if cfg!(windows) {
    Reflow::ScrollbackOnly
} else {
    Reflow::All
};

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What a terminal shares with the threads of its program: the terminal
/// itself, the program, the queue of its input, and how it ended.
pub(crate) struct Console {
    /// The grid, the modes and the events: written by the thread that reads,
    /// read by the commands, one at a time. Held for one piece of output, or
    /// for one look; nothing else is taken while it is held. Shared with the
    /// snapshot, which reads the rows its windows show.
    screen: Arc<Mutex<Terminal>>,
    process: Process,
    /// The pty, told the size of the window: none once the program has gone,
    /// and none on another machine, where its agent has it.
    pty: Mutex<Option<Pty>>,
    /// Since when the program has been drawing a frame that is not shown
    /// yet: none when nothing is held back.
    held: Mutex<Option<Instant>>,
    /// What the thread that writes sends to the program, in order: keys,
    /// pastes and the answers to its questions. Gone once the program is.
    input: Mutex<Option<SyncSender<Vec<u8>>>>,
    /// Whether the thread that reads has left events in the terminal.
    events: AtomicBool,
    status: Mutex<Status>,
    /// Whether how it ended is still to be delivered.
    exit_owed: AtomicBool,
}

impl Console {
    /// Returns the console of PROCESS, running in TERMINAL on PTY, whose
    /// input goes to INPUT.
    pub(crate) fn new(
        terminal: Terminal,
        process: Process,
        pty: Option<Pty>,
        input: SyncSender<Vec<u8>>,
    ) -> Self {
        Self {
            screen: Arc::new(Mutex::new(terminal)),
            process,
            pty: Mutex::new(pty),
            held: Mutex::new(None),
            input: Mutex::new(Some(input)),
            events: AtomicBool::new(false),
            status: Mutex::new(Status::Running),
            exit_owed: AtomicBool::new(false),
        }
    }

    /// Returns the terminal, locked.
    pub(crate) fn screen(&self) -> MutexGuard<'_, Terminal> {
        locked(&self.screen)
    }

    pub(crate) fn process(&self) -> &Process {
        &self.process
    }

    /// Does what BYTES, the program's output, say to the terminal, and sends
    /// the program the answers to its questions at once. Returns whether the
    /// screen is to be drawn: not while the program draws a frame (2026), for
    /// at most [`SYNC_LIMIT`].
    pub(crate) fn advance(&self, bytes: &[u8]) -> bool {
        let (responses, synchronized) = {
            let mut screen = self.screen();
            screen.advance(bytes);
            if screen.has_events() {
                self.events.store(true, Ordering::Release);
            }
            (screen.take_responses(), screen.modes().synchronized)
        };
        self.send(responses);
        let mut held = locked(&self.held);
        if !synchronized {
            *held = None;
            return true;
        }
        held.get_or_insert_with(Instant::now).elapsed() >= SYNC_LIMIT
    }

    /// Returns how long until the frame the program is drawing is shown all
    /// the same, if one is held back.
    fn held_due_in(&self) -> Option<Duration> {
        (*locked(&self.held)).and_then(|since| SYNC_LIMIT.checked_sub(since.elapsed()))
    }

    /// Makes the terminal COLS by ROWS, as near as a grid can be, and tells
    /// the program through the pty, or its agent's on another machine;
    /// returns whether its size changed.
    pub(crate) fn resize(&self, cols: usize, rows: usize) -> bool {
        let size = {
            let mut screen = self.screen();
            let before = (screen.grid().cols(), screen.grid().rows());
            screen.resize(cols, rows, REFLOW);
            let after = (screen.grid().cols(), screen.grid().rows());
            if after == before {
                return false;
            }
            after
        };
        let narrow = |n: usize| u16::try_from(n).unwrap_or(u16::MAX);
        match locked(&self.pty).as_ref() {
            // A pty already hung up on has no program left to tell.
            Some(pty) => {
                let _ = pty.resize(narrow(size.0), narrow(size.1));
            }
            None => {
                resize_remote(&self.process, narrow(size.0), narrow(size.1));
            }
        }
        true
    }

    /// Lets the pty go, once the program has: closing it hangs up.
    pub(crate) fn close_pty(&self) {
        locked(&self.pty).take();
    }

    /// Queues BYTES for the program, without waiting; returns whether they
    /// were queued: not when there are none, the program has gone, or so much
    /// is waiting already that this would have to wait too.
    pub(crate) fn send(&self, bytes: Vec<u8>) -> bool {
        if bytes.is_empty() {
            return false;
        }
        locked(&self.input)
            .as_ref()
            .is_some_and(|input| input.try_send(bytes).is_ok())
    }

    /// Closes the input: what is still queued goes nowhere, and the thread
    /// that writes ends.
    pub(crate) fn close_input(&self) {
        locked(&self.input).take();
    }

    pub(crate) fn status(&self) -> Status {
        locked(&self.status).clone()
    }

    /// Records that the program ended, as STATUS says, and that its function
    /// is owed the exit.
    pub(crate) fn finish(&self, status: Status) {
        *locked(&self.status) = status;
        self.exit_owed.store(true, Ordering::Release);
    }

    fn owes(&self) -> bool {
        self.events.load(Ordering::Acquire) || self.exit_owed.load(Ordering::Acquire)
    }

    /// Takes what is owed: the events, and the exit once the program has
    /// ended. The exit is read first: once it is, every event is in.
    fn take_owed(&self) -> (Vec<Event>, Option<Status>) {
        let exit = self
            .exit_owed
            .swap(false, Ordering::AcqRel)
            .then(|| self.status());
        let events = if self.events.swap(false, Ordering::AcqRel) {
            self.screen().take_events()
        } else {
            Vec::new()
        };
        (events, exit)
    }

    /// Returns whether the program has ended and its exit been delivered.
    fn is_over(&self) -> bool {
        self.status() != Status::Running && !self.exit_owed.load(Ordering::Acquire)
    }
}

/// A terminal, as the table holds it.
pub(crate) struct Term<B: BufferTrait> {
    pub(crate) console: Arc<Console>,
    /// What each event is passed to.
    function: ELispExp<B>,
    /// The directory of the `with-directory` it was started in, which its
    /// function runs in.
    directory: Option<String>,
    /// The thread that reads its program, once it has started.
    pub(crate) worker: OnceLock<WorkId>,
}

/// The terminals the editor runs, by name.
pub(crate) struct Terminals<B: BufferTrait> {
    table: Mutex<BTreeMap<String, Arc<Term<B>>>>,
}

impl<B: BufferTrait> Default for Terminals<B> {
    fn default() -> Self {
        Self {
            table: Mutex::new(BTreeMap::new()),
        }
    }
}

impl<B: BufferTrait> EditorState<B> {
    /// Returns the terminal called NAME, its program running or ended, if
    /// any.
    pub(crate) fn terminal(&self, name: &str) -> Option<Arc<Term<B>>> {
        locked(&self.terminals.table).get(name).cloned()
    }

    /// Returns the name of the current buffer's terminal, if it is one's.
    pub(crate) fn current_terminal(&self) -> Option<String> {
        self.with_current_buffer(|buf| buf.data::<String>(TERMINAL).cloned())
    }

    /// Returns whether NAME is free for a new terminal: no terminal has it
    /// whose exit is still to be delivered, and no other work is called so.
    pub(crate) fn terminal_name_free(&self, name: &str) -> bool {
        match self.terminal(name) {
            Some(term) => term.console.is_over(),
            None => !self.work.is_named(name),
        }
    }

    /// Records CONSOLE under NAME, with the FUNCTION its events are passed
    /// to, in the directory the calling thread is scoped to; a terminal that
    /// had the name and is over is forgotten.
    pub(crate) fn add_terminal(
        &self,
        name: &str,
        console: Arc<Console>,
        function: ELispExp<B>,
    ) -> Arc<Term<B>> {
        let term = Arc::new(Term {
            console,
            function,
            directory: super::scoped_directory(),
            worker: OnceLock::new(),
        });
        locked(&self.terminals.table).insert(name.to_string(), term.clone());
        term
    }

    /// Forgets the terminal called NAME: one whose reading thread never ran.
    pub(crate) fn forget_terminal(&self, name: &str) {
        locked(&self.terminals.table).remove(name);
    }

    /// Returns the names of the terminals, in order.
    pub(crate) fn terminal_names(&self) -> Vec<String> {
        locked(&self.terminals.table).keys().cloned().collect()
    }

    /// Does to CONSOLE what OUTPUT, a piece of its program's output, says, and
    /// asks for a frame within [`TERMINAL_INTERVAL`]: not while the program
    /// draws one of its own (2026), for at most [`SYNC_LIMIT`].
    pub(crate) fn terminal_output(&self, console: &Console, output: &[u8]) {
        if console.advance(output) {
            self.background_change.raise_soon();
        }
    }

    /// Returns how long until a frame a program is drawing is shown all the
    /// same: the soonest of the terminals'.
    pub(crate) fn terminal_held_due_in(&self) -> Option<Duration> {
        locked(&self.terminals.table)
            .values()
            .filter_map(|term| term.console.held_due_in())
            .min()
    }

    /// Returns the terminals' screens, for a snapshot to draw: taken before
    /// the windows, and the table let go.
    pub(crate) fn terminal_screens(&self) -> TerminalScreens {
        locked(&self.terminals.table)
            .iter()
            .map(|(name, term)| {
                let screen = TerminalScreen {
                    screen: term.console.screen.clone(),
                    size: Default::default(),
                };
                (name.clone(), screen)
            })
            .collect()
    }

    /// Gives each terminal of SCREENS the size its window had in the frame,
    /// and so its program; asks for another frame soon if one changed. After
    /// the snapshot's locks.
    pub(crate) fn follow_terminal_windows(&self, screens: &TerminalScreens) {
        let mut resized = false;
        for (name, screen) in screens {
            if let (Some((cols, rows)), Some(term)) = (screen.size.get(), self.terminal(name)) {
                resized |= term.console.resize(cols, rows);
            }
        }
        if resized {
            self.background_change.raise_soon();
        }
    }

    /// Returns the terminal of the buffer NAME, if it is one's.
    fn terminal_of_buffer(&self, name: &str) -> Option<Arc<Term<B>>> {
        let terminal = self
            .with_buffer(name, |buf| buf.data::<String>(TERMINAL).cloned())
            .flatten()?;
        self.terminal(&terminal)
    }

    /// Scrolls WINDOW, if it shows a terminal, LINES rows towards the live
    /// screen, or back into the scrollback when negative; returns whether the
    /// view moved, or `None` when the window shows no terminal.
    pub(crate) fn scroll_terminal_window(&self, window: WindowId, lines: isize) -> Option<bool> {
        let name = self.windows(|windows| windows.buffer_of(window))?;
        let term = self.terminal_of_buffer(&name)?;
        let limit = term.console.screen().grid().scrollback().len();
        Some(self.windows_mut(|windows| {
            let Some(win) = windows.root_mut().window_mut(window) else {
                return false;
            };
            let back = win
                .scroll_y
                .min(limit)
                .saturating_add_signed(lines.saturating_neg())
                .min(limit);
            let moved = back != win.scroll_y;
            win.scroll_y = back;
            moved
        }))
    }

    /// Sends the program of the terminal WINDOW shows a turn of the wheel, UP
    /// or down, over the cell at X and Y of the frame -- told as the cell of
    /// its own grid that is there, which a scaled text makes larger -- if it
    /// asked for the mouse; returns whether it was sent.
    pub(crate) fn wheel_to_terminal(&self, window: WindowId, x: isize, y: isize, up: bool) -> bool {
        // The cell in the window's own, which a scaled text makes larger or
        // smaller than the frame's: the grid the program sees.
        let Some((name, (col, row))) = self.windows(|windows| {
            let win = windows.root().window(window)?;
            Some((win.buffer_name.clone(), windows.cell_in(window, x, y)?))
        }) else {
            return false;
        };
        let Some(term) = self.terminal_of_buffer(&name) else {
            return false;
        };
        let mouse = Mouse {
            action: if up {
                MouseAction::ScrollUp
            } else {
                MouseAction::ScrollDown
            },
            col,
            row,
            modifiers: Modifiers::default(),
        };
        let bytes = input::mouse(mouse, term.console.screen().modes());
        term.console.send(bytes)
    }

    /// Returns whether a terminal owes its function a call: what
    /// [`Self::callbacks_owed`] adds to the calls owed.
    pub(crate) fn terminal_events_waiting(&self) -> bool {
        locked(&self.terminals.table)
            .values()
            .any(|term| term.console.owes())
    }

    /// Makes the calls the terminals owe, and returns whether any was made:
    /// each event, the oldest first, and then the exit, a call of the
    /// terminal's function with its name, the event's kind and its value,
    /// made as [`Self::run_owed_callbacks`] makes one.
    pub(crate) fn run_terminal_events(&self, env: &Arc<Env<EditorState<B>>>) -> bool {
        let terms: Vec<(String, Arc<Term<B>>)> = locked(&self.terminals.table)
            .iter()
            .filter(|(_, term)| term.console.owes())
            .map(|(name, term)| (name.clone(), term.clone()))
            .collect();
        let mut made = false;
        for (name, term) in terms {
            let (events, exit) = term.console.take_owed();
            for event in events {
                let (kind, value) = event_value(event);
                self.deliver_terminal(&name, &term, kind, value, env);
                made = true;
            }
            if let Some(status) = exit {
                self.deliver_terminal(&name, &term, "exit", status_value(&status), env);
                made = true;
            }
        }
        made
    }

    fn deliver_terminal(
        &self,
        name: &str,
        term: &Term<B>,
        kind: &str,
        value: ELispExp<B>,
        env: &Arc<Env<EditorState<B>>>,
    ) {
        let args = vec![
            ELispExp::string(name.to_string()),
            ELispExp::symbol(kind.to_string()),
            value,
        ];
        let _command = self.begin_command();
        let _scope = super::DirectoryScope::enter(term.directory.clone());
        if let Err(error) = call_callable(&term.function, &args, env.clone(), self) {
            self.log_diagnostic(&format!(
                "[ERROR] the function of terminal {name} failed: {error:?}"
            ));
        }
    }
}

/// Returns the kind of EVENT and its value, as the terminal's function is
/// given them.
fn event_value<B: BufferTrait>(event: Event) -> (&'static str, ELispExp<B>) {
    let symbol = |name: &str| ELispExp::symbol(name.to_string());
    match event {
        Event::Title(title) => ("title", ELispExp::string(title)),
        Event::Directory { path, .. } => ("directory", ELispExp::string(path)),
        Event::Hyperlink(uri) => ("hyperlink", ELispExp::string(uri)),
        Event::Clipboard { targets, text } => (
            "clipboard",
            ELispExp::proper_list(vec![
                ELispExp::string(targets),
                text.map_or_else(ELispExp::nil, ELispExp::string),
            ]),
        ),
        Event::Prompt(mark) => (
            "prompt",
            match mark {
                PromptMark::Prompt => symbol("prompt"),
                PromptMark::Command => symbol("command"),
                PromptMark::Output => symbol("output"),
                PromptMark::Done(None) => symbol("done"),
                PromptMark::Done(Some(status)) => {
                    ELispExp::proper_list(vec![symbol("done"), ELispExp::number(status as f64)])
                }
            },
        ),
        Event::Bell => ("bell", ELispExp::nil()),
        Event::Eval(call) => ("eval", ELispExp::string(call)),
        Event::Sequence(text) => ("sequence", ELispExp::string(text)),
    }
}
