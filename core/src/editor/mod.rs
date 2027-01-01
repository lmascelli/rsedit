//! The editor facade: [`EditorState`], its fields, and the doors through which
//! every compartment is reached. Its methods are spread over the files here: a
//! file named after a compartment holds that compartment's half of the facade,
//! and the others are named after what they coordinate.
//!
//! Design: `doc/architettura-editor.typ, <coppie>`.

use crate::{
    ELispExp,
    buffer::{Buffer, BufferTrait},
    commands::{ArgSpec, Click, Invocation, PrefixArg},
    feature::isearch::install_isearch,
    feature::minibuffer::install_minibuffer,
    feature::password::{PasswordCache, install_password},
    input::{
        KeyCode, KeyEvent, Keymap, MouseButton, MouseEvent, MouseKey, MouseKind, OnUnbound,
        TransientKeymap, describe_keys, fill_default_keymaps,
    },
    jobs::autosave::{AutoSaver, auto_save_directory},
    jobs::highlighter::Highlighter,
    jobs::prescan::Prescanner,
    jobs::watcher::FileWatcher,
    managers::{
        Binding, BindingSource, BufferRemoved, BufferRenamed, Buffers, ClickCount, Commands,
        Connections, Findings, History, Hit, KeptValues, KillYank, Loader, Log, Macros, Menus,
        Modes, MouseDrag, Runtime, Scrolled, TabRemoved, Tabs, Visits, WindowRemoved, Windows,
    },
    modes::{Grammar, MajorMode, SyntaxTable},
    primitives::{install_primitives, movement::goto_offset},
    text::isearch::Isearch,
    text::kill_ring::Direction,
    ui::{
        Capabilities, ComposeSettings, Division, Face, FloatingWindow, Focus, FrameSnapshot,
        GutterSpec, LineNumbers, Orientation, Rect, RenderableWindowView, SearchMarks, Separator,
        Side, SpotMarks, Style, Theme, Window, WindowId, compose_layout, layout, window_highlights,
    },
    work::{Stop, Topic, WorkId, WorkManager},
};

use risp::{
    DEFAULT_FUEL, Env, EvalError, FuelMeter, FuelScope, LispContext, Parser, bootstrap_vm,
    call_callable, eval,
};

use std::{
    path::PathBuf,
    sync::{
        Arc, RwLock,
        atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

mod background;
pub(crate) mod boot;
mod buffers;
pub(crate) mod c_modules;
mod call_stack;
mod change_signals;
mod commands;
mod connections;
mod directory;
mod tab_state;
pub(crate) mod configuration;
pub(crate) mod file_index;
pub(crate) mod file_io;
pub(crate) mod findings;
mod frame;
mod hooks;
mod idle;
mod timers;
pub(crate) mod interrupt;
pub(crate) mod kernels;
mod keys;
mod kill_yank;
mod loader;
pub(crate) mod locate;
mod log;
mod macros;
pub(crate) mod menus;
mod modes;
mod mouse;
pub(crate) mod processes;
mod replace;
mod results;
mod runtime;
pub(crate) mod session;
mod settings;
mod state_changes;
mod tabs;
pub(crate) mod terminals;
mod uniquify;
mod visits;
mod visual_lines;
mod window_changes;
mod windows;
mod work;

pub use boot::{create_global_env, isolate_config_for_tests};
#[cfg(test)]
pub(crate) use background::GIVE_BACK_AFTER;
pub(crate) use directory::{DirectoryScope, scoped_directory};
pub(crate) use frame::{TERMINAL_INTERVAL, TURN_INTERVAL};
#[cfg(test)]
pub(crate) use hooks::HOOKS;
pub(crate) use hooks::misnamed as misnamed_hook;
pub use interrupt::QuitHandle;
pub use keys::KEY_CAPTURE_FUNCTION;
pub(crate) use loader::MODULE_KINDS;
pub(crate) use modes::HookRun;
#[cfg(test)]
pub(crate) use modes::MinorModeOn;
pub(crate) use replace::REPLACE_QUESTION;
pub use settings::*;
pub(crate) use work::{BUFFER_CHANGED, SYNTAX_CHANGED, WorkerTurn, in_worker};
// For the tests, which count the restarts.
#[cfg(test)]
pub(crate) use work::RESTARTS;

/// What the echo area shows, and since when.
///
/// The text and its instant share one lock, so that a reader never pairs a
/// new message with the old one's instant, and hides it as soon as it is
/// shown.
#[derive(Debug, Clone, PartialEq)]
pub struct EchoMessage {
    pub text: String,
    /// When [`EditorState::set_echo_message`] wrote `text`: each message is
    /// shown for its whole timeout, however soon it followed the last.
    pub set_at: Instant,
}

impl EchoMessage {
    /// Returns TEXT as a message set now.
    pub fn new(text: &str) -> Self {
        Self {
            text: text.to_string(),
            set_at: Instant::now(),
        }
    }

    /// Returns how long the message has been shown, or `None` once TIMEOUT
    /// has run out, and `None` when there is no message: an empty echo area
    /// is never waiting to expire.
    fn visible_for(&self, timeout: Option<Duration>) -> Option<Duration> {
        if self.text.is_empty() {
            return None;
        }
        let elapsed = self.set_at.elapsed();
        match timeout {
            Some(timeout) if elapsed >= timeout => None,
            _ => Some(elapsed),
        }
    }

    /// Returns whether there is a message, written before INSTANT: by a
    /// command that came before the one starting at INSTANT, which clears it.
    fn written_before(&self, instant: Instant) -> bool {
        !self.text.is_empty() && self.set_at <= instant
    }
}

/// The editor: its buffers and windows, its modes and commands, the keys being
/// typed, and the work running in the background -- over B, the storage of a
/// buffer's text.
///
/// A handle: every field is shared, so a clone is cheap and sees the same
/// editor, which is how the threads of the background work act on it. The
/// fields are private; each compartment is reached through its doors, below.
#[derive(Clone)]
pub struct EditorState<B: BufferTrait> {
    file_io: Arc<file_io::FileIo<B>>,
    /// The directories found by looking upwards, and the climbs still out.
    locate: Arc<locate::Locate>,
    /// The files found under the directories walked, and the walks still out.
    file_index: Arc<file_index::FileIndex>,
    /// False once `quit` has been asked for.
    running: Arc<AtomicBool>,

    /// Where asynchronous work runs: colouring, the prescanner, the file
    /// watcher, the auto-saver and the Lisp jobs as jobs, shell commands and
    /// searches on threads of their own. See [`crate::work`].
    ///
    /// In this crate's tests it is in manual mode: no job runs unless the test
    /// drives it. A dedicated thread is a real one in both modes.
    work: WorkManager<EditorState<B>>,

    /// Whether a job has changed the screen since the last snapshot, and how
    /// the host is told: raised by the WorkManager after every step. See
    /// [`EditorState::on_background_change`].
    background_change: Arc<work::BackgroundChange>,

    /// Every buffer, which one is current, and which were current lately. See
    /// [`Buffers`].
    buffers: Arc<RwLock<Buffers<B>>>,
    /// The echo area's text, with when it was set.
    echo_message: Arc<RwLock<EchoMessage>>,

    /// The registry of the modes, the keymaps, the completion sources, the
    /// file-name patterns, the transient keymap, the repeat keys and the
    /// global hooks. See [`Modes`].
    modes: Arc<RwLock<Modes<B>>>,

    /// How many times a grammar of the registry has changed: what a colouring
    /// is stamped with, so that one computed under an older grammar is done
    /// again -- see [`crate::buffer::syntax::SyntaxCache::describes`].
    ///
    /// Beside the registry rather than in it, so that a frame asks every
    /// buffer whether its colouring is behind without taking the registry's
    /// lock. It moves only under that lock's write side, once the grammar has
    /// changed, and is read under it with the grammar it describes.
    grammar_epoch: Arc<AtomicU64>,
    /// Emitted when a grammar or a syntax table changes: the editor's
    /// `syntax-changed`, resolved once. See [`work::SYNTAX_CHANGED`].
    ///
    /// Not the epoch above, which moves with it only for a grammar: a syntax
    /// table is the other lexer's, and changing one must not make every
    /// colouring look out of date.
    syntax_changed: Topic,
    /// Every window: the tiled tree in view and those of the hidden tabs, the
    /// floats over it, the focus, the next id, and what the mouse is doing.
    /// See [`Windows`].
    windows: Arc<RwLock<Windows>>,

    /// The tabs: their order, the selected one, their names and data. See
    /// [`Tabs`].
    tabs: Arc<RwLock<Tabs<B>>>,

    /// What can be run by name, what is waiting for its arguments, and what
    /// ran last. See [`Commands`].
    commands: Arc<RwLock<Commands<B>>>,

    /// How many shell commands are running: what `shell-command-running-p`
    /// answers. A count, since several can run at once, each into a buffer of
    /// its own.
    shell_commands: Arc<AtomicUsize>,

    /// The buffers and the connections as the last look of the hooks that
    /// follow them saw them. See `state_changes.rs`.
    last_look: Arc<std::sync::Mutex<state_changes::LastLook>>,

    /// The watchers of `track-changes-begin` that gave a SIGNAL. See
    /// `change_signals.rs`.
    change_signals: Arc<std::sync::Mutex<Vec<change_signals::ChangeSignal<B>>>>,

    /// The state directory the session saver writes in, once it has started:
    /// what `session--save` reads.
    session_directory: Arc<std::sync::Mutex<Option<std::path::PathBuf>>>,

    /// Whether the last write of the session saver failed: what keeps the
    /// log from hearing about it again at every turn until one works.
    session_failing: Arc<std::sync::atomic::AtomicBool>,

    /// Whether the front end has the focus, as it last said: `None` before
    /// it has said anything.
    focused: Arc<std::sync::Mutex<Option<bool>>>,

    /// What the front end can draw, as it declared: what the frames are
    /// composed for. A leaf, copied out and let go.
    capabilities: Arc<std::sync::Mutex<Capabilities>>,

    /// Whether the front end is owed the request to maximize its window, or
    /// to give it back its size: the next snapshot takes it.
    toggle_maximized: Arc<std::sync::atomic::AtomicBool>,

    /// The same for a window that fills the screen.
    toggle_fullscreen: Arc<std::sync::atomic::AtomicBool>,

    /// The buffers whose closing is asking `close-buffer-query-functions` or
    /// running `before-close-hook`: closed again from there, they are not
    /// asked again.
    buffers_closing: Arc<std::sync::Mutex<std::collections::BTreeSet<String>>>,

    /// The windows at the last look of the window hooks, to compare the
    /// next one with. See `window_changes.rs`.
    window_snapshot: Arc<std::sync::Mutex<Option<window_changes::WindowSnapshot>>>,

    /// The outputs of the shell commands running that leaving the editor
    /// asks about: those started without `:query nil`.
    shell_commands_asked: Arc<std::sync::Mutex<std::collections::BTreeSet<String>>>,

    /// The environment variables `setenv` has set, `Some`, or taken away,
    /// `None`: what `getenv` reads first, and what every program the editor
    /// starts is given over the process's own. The process's environment is
    /// never changed, since code that reads it without the standard library's
    /// lock -- a system library of the graphical front end, on a thread of its
    /// own -- could read it while it changed.
    environment: Arc<RwLock<std::collections::HashMap<String, Option<String>>>>,

    /// How many times each of the editor's own jobs has been started again
    /// after a panic, by what it is: see [`EditorState::restart_after_panic`].
    restarts: Arc<std::sync::Mutex<std::collections::HashMap<String, u32>>>,

    /// The processes this editor started -- its shell commands and its
    /// dialogues -- for as long as anything holds them: what
    /// [`EditorState::shutdown`] kills once its wait is over, so that one that
    /// ignores `TERM` does not outlive the editor. Weak, so that a process
    /// that has ended is not kept here.
    child_processes: Arc<runtime::ChildProcesses>,

    /// The processes the editor talks with, by name, and the output each has
    /// waiting. See [`processes`].
    processes: Arc<processes::Processes<B>>,

    /// The terminals the editor runs, by name, and the events each has
    /// waiting. See [`terminals`].
    terminals: Arc<terminals::Terminals<B>>,

    /// The buffer whose results `next-error` walks, if any.
    ///
    /// The session's rather than a buffer's: `M-g n` is pressed in the file
    /// being fixed, not in the listing. The results themselves are on their
    /// own buffer.
    current_results: Arc<RwLock<Option<String>>>,

    /// The keyboard macro being recorded, the last one, how deep the replays
    /// are nested, and the counter. See [`Macros`].
    macros: Arc<RwLock<Macros>>,

    /// How many commands have failed: a replay compares it before and after
    /// each key, and stops at the first that failed. A count rather than a
    /// flag, so that nothing has to clear it.
    command_errors: Arc<AtomicUsize>,

    /// Calls that background jobs have asked for and the command thread has
    /// not made yet. See [`background`].
    owed: Arc<RwLock<Vec<background::OwedCallback<B>>>>,

    /// The current wait for input and the Lisp calls due during it.
    idle_timers: Arc<std::sync::Mutex<idle::IdleTimers<B>>>,

    /// The Lisp calls due at a time of the clock. See [`timers`].
    clock_timers: Arc<std::sync::Mutex<timers::Timers<B>>>,

    /// The buffers closed and not yet freed, and how much text those freed
    /// since the allocator last gave back what it held free. See
    /// [`EditorState::give_back_memory`].
    released: Arc<std::sync::Mutex<background::Released<B>>>,

    /// Killed text, what a yank put where, and whether the command before this
    /// one did either. See [`KillYank`].
    kill_yank: Arc<RwLock<KillYank>>,

    /// The keys typed so far of a sequence that is not yet a whole binding,
    /// and what `prefix-hint-function` said of them.
    ///
    /// The editor's rather than a mode's, so that a sequence begun under one
    /// keymap is not half-remembered by another. Pushed to and cleared rather
    /// than rebuilt: a key that is a whole binding allocates nothing.
    pending_keys: Arc<RwLock<keys::PendingKeys>>,

    /// The diagnostics, and the file they are copied to. See [`Log`].
    log: Arc<RwLock<Log>>,

    /// What has been typed at each prompt, and where a walk back through one
    /// has got to. See [`History`].
    history: Arc<RwLock<History>>,

    /// The passwords kept for a while, by key: Emacs' password cache. A mutex
    /// rather than a lock with two sides, since even reading it forgets what
    /// has expired. See [`PasswordCache`].
    passwords: Arc<std::sync::Mutex<PasswordCache>>,

    /// The files visited, and where point was left in each. See [`Visits`].
    visits: Arc<RwLock<Visits>>,

    /// The connections to other machines, by the prefix of their names. See
    /// [`Connections`].
    connections: Arc<RwLock<Connections>>,

    /// The values Lisp code keeps by name from one run to the next. See
    /// [`KeptValues`].
    kept_values: Arc<RwLock<KeptValues>>,

    /// What the menu bar and the context menus hold, the actions of the menus
    /// last resolved, and the menu a front end is to open. See [`Menus`].
    menus: Arc<RwLock<Menus<B>>>,

    /// What producers have said about files, by producer and by file. See
    /// [`Findings`].
    findings: Arc<RwLock<Findings>>,

    /// The session file as this editor last read or wrote it: what a write
    /// compares the file with, to tell what another editor added from what
    /// this one forgot. Held for the whole of a write, so that there is one
    /// at a time.
    session_base: Arc<std::sync::Mutex<session::Session>>,

    /// The theme, the goal column, and the search or replace in progress.
    /// See [`Runtime`].
    runtime: Arc<RwLock<Runtime>>,

    /// The execution budget. It synchronises itself, and is asked at every
    /// step of the evaluator: outside every compartment's lock.
    fuel: Arc<FuelMeter>,

    /// The budget `command-fuel` last gave the meter: given again only when
    /// it changes, since giving it refills this thread's fuel, and a
    /// measurement's scope (`risp::measure`) holds the thread's fuel too.
    command_fuel: Arc<AtomicU32>,

    /// Whether a command runs, and whether C-g asked it to stop: what the
    /// front end's key reader asks, from its own thread. See [`interrupt`].
    interrupt: Arc<interrupt::Interrupt>,

    /// Which editor this is, the same in every clone: what this thread's call
    /// stack belongs to. See [`call_stack`].
    id: u64,

    /// The features loaded, the `require`s in progress, what waits for a
    /// feature, and the plugins. See [`Loader`].
    loader: Arc<RwLock<Loader<ELispExp<B>>>>,

    /// The directory relative names are read in and commands start in, for
    /// a buffer with none of its own. See [`directory`].
    working_directory: Arc<RwLock<String>>,

    /// Why the code of a kernel was not read or not kept, each reason once:
    /// those that the log has. See [`kernels`].
    kernel_failures: Arc<std::sync::Mutex<std::collections::BTreeSet<String>>>,
}

impl<B: BufferTrait> LispContext for EditorState<B> {
    fn consume_fuel(&self, amount: u32) -> Result<(), EvalError<EditorState<B>>> {
        // C-g, asked from the key reader's thread: one load when nobody did.
        if self.interrupt.stops_here() {
            return Err(EvalError::Signal {
                symbol: ELispExp::symbol("quit".into()),
                data: ELispExp::nil(),
            });
        }
        // The meter reports a host-agnostic `Exhausted`, and naming it as a
        // Lisp error is the host's part.
        self.fuel.consume(amount).map_err(|_| EvalError::OutOfFuel)
    }

    fn log_diagnostic(&self, msg: &str) {
        Log::append(&self.log, msg);
    }

    // Each call site of a macro expands once, as in Emacs, which expands the
    // macros of a file as it loads it; a macro defined again expands again.
    // The editor's own macros depend only on their arguments.
    fn cache_macro_expansions(&self) -> bool {
        true
    }

    fn with_unwind<R>(&self, cleanup: impl FnOnce() -> R) -> R {
        // To its end, whatever a C-g asks: it puts back what the command
        // changed.
        interrupt::cleaning(|| self.fuel.with_unwind(100_000, cleanup))
    }

    fn begin_thread_evaluation(&self) {
        self.fuel.arm_thread();
    }

    // On this thread's own stack: see [`call_stack`].
    fn push_call_frame(&self, frame: &str) {
        call_stack::push(self.id, frame);
    }

    fn pop_call_frame(&self) {
        call_stack::pop(self.id);
    }

    fn call_frame_depth(&self) -> usize {
        call_stack::depth(self.id)
    }

    fn truncate_call_frames(&self, depth: usize) {
        call_stack::truncate(self.id, depth);
    }

    // In files of the user's own: see [`kernels`].
    fn load_kernel(&self, root: &Env<Self>, key: &str) -> Option<Vec<u8>> {
        self.read_kernel(root, key)
    }

    fn save_kernel(&self, root: &Env<Self>, key: &str, bytes: &[u8]) {
        self.keep_kernel(root, key, bytes);
    }
}

// `LispContext` asks for both. Neither is how the editor is used, and both
// answer something rather than panic: a `{:?}` in a failed assertion, or of a
// value that carries a context, is the moment one is least wanted.

/// The names of the buffers, which say which editor this is; without them
/// when the table is locked, by this thread or another, since printing must
/// not wait.
impl<B: BufferTrait> std::fmt::Debug for EditorState<B> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> Result<(), std::fmt::Error> {
        let mut out = f.debug_struct("EditorState");
        match self.buffers.try_read() {
            Ok(buffers) => out.field("buffers", &buffers.names()),
            Err(_) => out.field("buffers", &"<locked>"),
        };
        out.finish_non_exhaustive()
    }
}

/// The same editor, by identity: two handles are equal when they share the
/// state, as every clone of one does.
impl<B: BufferTrait> std::cmp::PartialEq for EditorState<B> {
    fn eq(&self, other: &EditorState<B>) -> bool {
        Arc::ptr_eq(&self.running, &other.running)
    }
}

// The doors: the only code that takes a compartment's lock. Each runs a closure
// under it, so that the lock lasts as long as the closure. The closure must not
// call back into the editor, whose methods may take the same lock again: a
// second read on one thread can wait for ever behind a writer.
impl<B: BufferTrait> EditorState<B> {
    /// Runs F on the buffer table, under its read lock.
    pub(crate) fn buffers<R>(&self, f: impl FnOnce(&Buffers<B>) -> R) -> R {
        f(&self
            .buffers
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner))
    }

    /// Runs F on the buffer table, under its write lock.
    pub(crate) fn buffers_mut<R>(&self, f: impl FnOnce(&mut Buffers<B>) -> R) -> R {
        f(&mut self
            .buffers
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner))
    }

    /// Runs F on the windows, under their read lock.
    pub(crate) fn windows<R>(&self, f: impl FnOnce(&Windows) -> R) -> R {
        f(&self
            .windows
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner))
    }

    /// Runs F on the windows, under their write lock.
    pub(crate) fn windows_mut<R>(&self, f: impl FnOnce(&mut Windows) -> R) -> R {
        f(&mut self
            .windows
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner))
    }

    /// Runs F on the tabs, under their read lock.
    pub(crate) fn tabs<R>(&self, f: impl FnOnce(&Tabs<B>) -> R) -> R {
        f(&self
            .tabs
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner))
    }

    /// Runs F on the tabs, under their write lock.
    pub(crate) fn tabs_mut<R>(&self, f: impl FnOnce(&mut Tabs<B>) -> R) -> R {
        f(&mut self
            .tabs
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner))
    }

    /// Runs F on the windows, under their write lock, and on the buffer table,
    /// under its read lock: the one door to two compartments, and the order
    /// the editor takes them in, windows first.
    ///
    /// For [`Self::snapshot`], which composes each window against the buffer
    /// it shows, and moves the window's scroll to keep point in view.
    pub(crate) fn windows_mut_with_buffers<R>(
        &self,
        f: impl FnOnce(&mut Windows, &Buffers<B>) -> R,
    ) -> R {
        let mut windows = self
            .windows
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let buffers = self
            .buffers
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        f(&mut windows, &buffers)
    }

    /// Runs F on the modes, under their read lock.
    ///
    /// The hooks and completion sources they hold are Lisp: F copies them out,
    /// and they are called once it has returned.
    pub(crate) fn modes<R>(&self, f: impl FnOnce(&Modes<B>) -> R) -> R {
        f(&self
            .modes
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner))
    }

    /// Runs F on the modes, under their write lock.
    pub(crate) fn modes_mut<R>(&self, f: impl FnOnce(&mut Modes<B>) -> R) -> R {
        f(&mut self
            .modes
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner))
    }

    /// Runs F on the commands, under their read lock.
    pub(crate) fn commands<R>(&self, f: impl FnOnce(&Commands<B>) -> R) -> R {
        f(&self
            .commands
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner))
    }

    /// Runs F on the commands, under their write lock.
    pub(crate) fn commands_mut<R>(&self, f: impl FnOnce(&mut Commands<B>) -> R) -> R {
        f(&mut self
            .commands
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner))
    }

    /// Runs F on the kill ring, under its read lock.
    pub(crate) fn kill_yank<R>(&self, f: impl FnOnce(&KillYank) -> R) -> R {
        f(&self
            .kill_yank
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner))
    }

    /// Runs F on the kill ring, under its write lock.
    pub(crate) fn kill_yank_mut<R>(&self, f: impl FnOnce(&mut KillYank) -> R) -> R {
        f(&mut self
            .kill_yank
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner))
    }

    /// Runs F on the keyboard macros, under their read lock.
    pub(crate) fn macros<R>(&self, f: impl FnOnce(&Macros) -> R) -> R {
        f(&self
            .macros
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner))
    }

    /// Runs F on the keyboard macros, under their write lock.
    pub(crate) fn macros_mut<R>(&self, f: impl FnOnce(&mut Macros) -> R) -> R {
        f(&mut self
            .macros
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner))
    }

    /// Runs F on what has been typed at the prompts, under its read lock.
    pub(crate) fn history<R>(&self, f: impl FnOnce(&History) -> R) -> R {
        f(&self
            .history
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner))
    }

    /// Runs F on what has been typed at the prompts, under its write lock.
    pub(crate) fn history_mut<R>(&self, f: impl FnOnce(&mut History) -> R) -> R {
        f(&mut self
            .history
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner))
    }

    /// Runs F on the passwords kept for a while, under their lock.
    pub(crate) fn passwords_mut<R>(&self, f: impl FnOnce(&mut PasswordCache) -> R) -> R {
        f(&mut self
            .passwords
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner))
    }

    /// Runs F on the files visited and the places left in them, under their
    /// read lock.
    pub(crate) fn visits<R>(&self, f: impl FnOnce(&Visits) -> R) -> R {
        f(&self
            .visits
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner))
    }

    /// Runs F on the files visited and the places left in them, under their
    /// write lock.
    pub(crate) fn visits_mut<R>(&self, f: impl FnOnce(&mut Visits) -> R) -> R {
        f(&mut self
            .visits
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner))
    }

    /// Runs F on the connections to other machines, under their read lock.
    pub(crate) fn connections<R>(&self, f: impl FnOnce(&Connections) -> R) -> R {
        f(&self
            .connections
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner))
    }

    /// Runs F on the connections to other machines, under their write lock.
    pub(crate) fn connections_mut<R>(&self, f: impl FnOnce(&mut Connections) -> R) -> R {
        f(&mut self
            .connections
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner))
    }

    /// Runs F on the values kept by name, under their read lock.
    pub(crate) fn kept_values<R>(&self, f: impl FnOnce(&KeptValues) -> R) -> R {
        f(&self
            .kept_values
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner))
    }

    /// Runs F on the values kept by name, under their write lock.
    pub(crate) fn kept_values_mut<R>(&self, f: impl FnOnce(&mut KeptValues) -> R) -> R {
        f(&mut self
            .kept_values
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner))
    }

    /// Runs F on the menus, under their read lock.
    pub(crate) fn menus<R>(&self, f: impl FnOnce(&Menus<B>) -> R) -> R {
        f(&self
            .menus
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner))
    }

    /// Runs F on the menus, under their write lock.
    pub(crate) fn menus_mut<R>(&self, f: impl FnOnce(&mut Menus<B>) -> R) -> R {
        f(&mut self
            .menus
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner))
    }

    /// Runs F on the findings, under their read lock.
    pub(crate) fn findings<R>(&self, f: impl FnOnce(&Findings) -> R) -> R {
        f(&self
            .findings
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner))
    }

    /// Runs F on the findings, under their write lock.
    pub(crate) fn findings_mut<R>(&self, f: impl FnOnce(&mut Findings) -> R) -> R {
        f(&mut self
            .findings
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner))
    }

    /// Runs F on the log, under its read lock.
    ///
    /// Logging does not come through here: [`Log::append`] takes the lock
    /// itself, for the WorkManager, which logs without an editor.
    pub(crate) fn log<R>(&self, f: impl FnOnce(&Log) -> R) -> R {
        f(&self
            .log
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner))
    }

    /// Runs F on the log, under its write lock.
    pub(crate) fn log_mut<R>(&self, f: impl FnOnce(&mut Log) -> R) -> R {
        f(&mut self
            .log
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner))
    }

    /// Runs F on the runtime, under its read lock.
    pub(crate) fn runtime<R>(&self, f: impl FnOnce(&Runtime) -> R) -> R {
        f(&self
            .runtime
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner))
    }

    /// Runs F on the runtime, under its write lock.
    pub(crate) fn runtime_mut<R>(&self, f: impl FnOnce(&mut Runtime) -> R) -> R {
        f(&mut self
            .runtime
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner))
    }

    /// Runs F on what has been loaded, under its read lock.
    pub(crate) fn loader<R>(&self, f: impl FnOnce(&Loader<ELispExp<B>>) -> R) -> R {
        f(&self
            .loader
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner))
    }

    /// Runs F on what has been loaded, under its write lock.
    pub(crate) fn loader_mut<R>(&self, f: impl FnOnce(&mut Loader<ELispExp<B>>) -> R) -> R {
        f(&mut self
            .loader
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner))
    }
}
