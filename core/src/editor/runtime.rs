//! The runtime's half of the facade, and the session's own small state:
//! whether the editor is running, how many shell commands are, and which
//! results `next-error` walks.
//!
//! Design: `doc/architettura-editor.typ, <coppie>`.

use super::*;
use crate::host::local::Variables;
use crate::host::process::{Process, WeakProcess, kill};

/// Takes one off COUNTER, and never goes below zero: a stray extra call leaves
/// the count at zero, rather than at `usize::MAX` with the renderer waking for
/// the rest of the session.
fn finish_one(counter: &AtomicUsize) {
    let _ = counter.try_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
        Some(n.saturating_sub(1))
    });
}

/// The processes an editor remembers, by weak reference: see
/// `EditorState::remember_child_process`.
pub(crate) type ChildProcesses = std::sync::Mutex<Vec<WeakProcess>>;

impl<B: BufferTrait> EditorState<B> {
    // ------------------------------------------------------------------
    // Running
    // ------------------------------------------------------------------

    /// Asks the editor to stop: [`Self::is_running`] answers false from now
    /// on, and the host's loop ends.
    pub(crate) fn quit(&self) {
        self.running.store(false, Ordering::Relaxed);
    }

    /// Returns whether the editor is running: false once `quit` has been asked
    /// for.
    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::Relaxed)
    }

    // ------------------------------------------------------------------
    // The search and the replace in progress
    // ------------------------------------------------------------------

    /// Starts an incremental search with SESSION, or goes on with it.
    pub(crate) fn begin_isearch(&self, session: Isearch) {
        self.runtime_mut(|runtime| runtime.begin_isearch(session));
    }

    /// Takes the incremental search in progress out of the editor, leaving
    /// none.
    ///
    /// Taken rather than lent: acting on a session takes a buffer's lock and
    /// moves point, and lending it would hold the runtime's lock across that.
    /// The caller gives it back with [`Self::begin_isearch`] when the search
    /// goes on.
    pub(crate) fn take_isearch(&self) -> Option<Isearch> {
        self.runtime_mut(|runtime| runtime.take_isearch())
    }

    /// Returns whether an incremental search is running. For reporting: what
    /// acts on the session takes it.
    pub(crate) fn isearch_active(&self) -> bool {
        self.runtime(|runtime| runtime.isearch_active())
    }

    /// Returns whether a replace is running.
    pub(crate) fn replace_active(&self) -> bool {
        self.runtime(|runtime| runtime.replace().is_some())
    }

    /// Returns how many matches the replace in progress has replaced.
    pub(crate) fn replace_count(&self) -> usize {
        self.runtime(|runtime| runtime.replace().map_or(0, |session| session.replaced))
    }

    // ------------------------------------------------------------------
    // Shell commands, and the results being walked
    // ------------------------------------------------------------------

    /// Counts a shell command that has started, writing into OUTPUT; ASKED
    /// says whether leaving the editor asks about it while it runs.
    pub(crate) fn begin_shell_command(&self, output: &str, asked: bool) {
        self.shell_commands.fetch_add(1, Ordering::Relaxed);
        if asked {
            self.shell_commands_asked
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .insert(output.to_string());
        }
    }

    /// Counts a shell command that has finished, the one writing into
    /// OUTPUT: from the command's own thread, once the last of its output is
    /// in its buffer.
    pub(crate) fn finish_shell_command(&self, output: &str) {
        self.shell_commands_asked
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(output);
        finish_one(&self.shell_commands);
    }

    /// Returns the names of what is running that leaving the editor asks
    /// about, in order: the processes started with `process-start` and the
    /// outputs of the shell commands, but those started with `:query nil`.
    pub(crate) fn running_to_ask_about(&self) -> Vec<String> {
        let mut names = self.dialogues_to_ask_about();
        names.extend(
            self.shell_commands_asked
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .iter()
                .cloned(),
        );
        names.sort();
        names.dedup();
        names
    }

    /// Returns the value of the environment variable NAME as the programs the
    /// editor starts see it: what `setenv` said, or else the process's own.
    pub(crate) fn getenv(&self, name: &str) -> Option<String> {
        let set = self
            .environment
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(name)
            .cloned();
        match set {
            Some(value) => value,
            None => std::env::var(name).ok(),
        }
    }

    /// Returns the names of the environment variables the programs the editor
    /// starts see, sorted: the process's own that are valid Unicode, with what
    /// `setenv` added and without what it took away.
    pub(crate) fn getenv_names(&self) -> Vec<String> {
        let mut names: std::collections::BTreeSet<String> = std::env::vars_os()
            .filter_map(|(name, _)| name.into_string().ok())
            .collect();
        let set = self
            .environment
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for (name, value) in set.iter() {
            if value.is_some() {
                names.insert(name.clone());
            } else {
                names.remove(name);
            }
        }
        names.into_iter().collect()
    }

    /// Sets the environment variable NAME to VALUE for the programs the editor
    /// starts from now on, or takes it away when VALUE is `None`.
    pub(crate) fn setenv(&self, name: &str, value: Option<String>) {
        self.environment
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(name.to_string(), value);
    }

    /// Returns the variables `setenv` has set or taken away, for a program the
    /// editor starts to have over the process's own environment: the program
    /// sees them, and the editor's process is not touched.
    pub(crate) fn apply_environment(&self) -> Variables {
        let environment = self
            .environment
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        environment
            .iter()
            .map(|(name, value)| (name.clone(), value.clone()))
            .collect()
    }

    /// Remembers PROCESS, a shell command's, a dialogue's or a pty's, until
    /// it ends: see [`Self::child_processes`]. One on another machine is
    /// not: its agent ends it when the connection closes.
    pub(crate) fn remember_child_process(&self, process: &Process) {
        let Some(process) = process.downgrade() else {
            return;
        };
        let mut processes = self
            .child_processes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        processes.retain(|process| process.upgrade().is_some());
        processes.push(process);
    }

    /// Returns the processes the editor started that have not ended.
    pub(crate) fn child_processes(&self) -> Vec<Process> {
        self.child_processes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .filter_map(WeakProcess::upgrade)
            .collect()
    }

    /// Kills, with their groups, the processes that have not ended: at the
    /// end of [`Self::shutdown`], once the wait for them to go on their `TERM`
    /// is over. Without it, one that ignored `TERM` outlived the editor, in a
    /// group no terminal was watching, since the `KILL` after the grace of
    /// `stop_process` comes later than an exit.
    pub(crate) fn kill_left_over(&self) {
        for process in self.child_processes() {
            kill(&process);
        }
    }

    /// Waits, until UNTIL at the latest, for the processes whose input has
    /// been closed to end by themselves: at the start of [`Self::exit`], once
    /// `kill-editor-hook` has told them to finish, before the `TERM`. The
    /// others are not waited for: a shell command still running would hold up
    /// every exit for nothing.
    pub(crate) fn wait_for_finishing(&self, until: Instant) {
        let mut pause = Duration::from_millis(1);
        while self.dialogue_finishing() {
            let now = Instant::now();
            if now >= until {
                return;
            }
            std::thread::sleep(pause.min(until - now));
            pause = (pause * 2).min(Duration::from_millis(20));
        }
    }

    /// Returns how many shell commands are running.
    pub(crate) fn shell_commands_running(&self) -> usize {
        self.shell_commands.load(Ordering::Relaxed)
    }

    /// Returns the buffer whose results `next-error` walks, if any.
    pub(crate) fn current_results(&self) -> Option<String> {
        self.current_results
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Makes NAME the listing `M-g n` walks. Whatever made a listing sets it,
    /// so that the list just asked for is the one walked.
    pub(crate) fn set_current_results(&self, name: Option<String>) {
        *self
            .current_results
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = name;
    }

    // ------------------------------------------------------------------
    // A command's own state
    // ------------------------------------------------------------------

    /// Returns the column vertical movement is aiming for, if any.
    pub(crate) fn goal_column(&self) -> Option<usize> {
        self.runtime(|runtime| runtime.goal_column())
    }

    /// Sets the column vertical movement aims for, or forgets it.
    pub(crate) fn set_goal_column(&self, col: Option<usize>) {
        self.runtime_mut(|runtime| runtime.set_goal_column(col));
    }

    /// Opens a fresh execution budget for one entry into the interpreter -- a
    /// command, a hook, a file being loaded -- for as long as the scope it
    /// returns lives.
    ///
    /// Only the outermost scope refills, so a command that loads a file spends
    /// its own budget on it. What counts as one entry is the editor's to say,
    /// which is why this is here and not in `FuelMeter`. The outermost is
    /// also what C-g stops, until it closes (@interruzione).
    pub(crate) fn begin_command(&self) -> CommandScope {
        CommandScope {
            _fuel: self.fuel.begin(),
            _entry: self.interrupt.enter(),
        }
    }

    /// Returns what a front end's key reader holds to stop, from its own
    /// thread, the command that runs: C-g while a command runs.
    pub fn quit_handle(&self) -> QuitHandle {
        QuitHandle(self.interrupt.clone())
    }

    /// Sets how much fuel the commands that open from now on start with, from
    /// `command-fuel`: read as each command opens, and kept for the hooks and
    /// timers that open after it. Given to the meter only when it changes,
    /// and never inside an entry, since giving it refills the thread's fuel.
    pub(super) fn apply_command_fuel(&self, env: &Arc<Env<EditorState<B>>>) {
        if super::interrupt::Interrupt::in_entry() {
            return;
        }
        let budget = env
            .number_at_least(COMMAND_FUEL, 1.0)
            .map_or(DEFAULT_FUEL, |fuel| fuel.min(f64::from(u32::MAX)) as u32);
        if self.command_fuel.swap(budget, Ordering::Relaxed) != budget {
            self.fuel.set_budget(budget);
        }
    }

    /// Returns the meter behind [`Self::begin_command`], for `risp::measure`,
    /// which holds a scope of its own while it measures.
    #[cfg(test)]
    pub(crate) fn fuel_meter(&self) -> Arc<FuelMeter> {
        self.fuel.clone()
    }

    /// Sets how much fuel a command starts with, and tops this thread's up to
    /// it: for the tests that want a small budget.
    #[cfg(test)]
    pub(crate) fn set_fuel_budget(&self, budget: u32) {
        self.fuel.set_budget(budget);
    }

    /// Returns this thread's call stack as the last uncaught error on it left
    /// it, innermost call first, or nothing when none has happened since
    /// [`Self::clear_backtrace`]. How it is captured, and what a tail call
    /// leaves out of it, is `LispContext::push_call_frame`'s to say.
    pub fn backtrace(&self) -> Vec<String> {
        super::call_stack::backtrace(self.id)
    }

    /// Forgets this thread's backtrace, so that the next error starts from a
    /// clean stack: what reports an error clears it once it has read it, as
    /// [`Self::report_error`] does.
    pub fn clear_backtrace(&self) {
        super::call_stack::clear(self.id);
    }

    // ------------------------------------------------------------------
    // The theme
    // ------------------------------------------------------------------

    /// Puts every face back as the editor ships it: the compiled-in styles,
    /// and those modules gave with `define-face`, whatever themes and
    /// `init.lisp` have done since.
    pub(crate) fn reset_theme(&self) {
        self.runtime_mut(|runtime| runtime.reset_theme());
    }

    /// Makes STYLE the one FACE is drawn with, in every window. The frames
    /// already taken keep the theme they were composed under.
    pub(crate) fn set_face_style(&self, face: Face, style: Style) {
        self.runtime_mut(|runtime| runtime.set_face_style(face, style));
    }

    /// Makes STYLE the one FACE ships with, which [`Self::reset_theme`] puts
    /// back, and the one it is drawn with now, unless [`Self::set_face_style`]
    /// styled FACE since the last reset: a theme's word, or the user's, holds.
    pub(crate) fn define_face_style(&self, face: Face, style: Style) {
        self.runtime_mut(|runtime| runtime.define_face_style(face, style));
    }

    /// Returns the style FACE is drawn with.
    pub(crate) fn face_style(&self, face: Face) -> Style {
        self.runtime(|runtime| runtime.face_style(face))
    }

    /// Returns the theme in force.
    pub(crate) fn theme(&self) -> Arc<Theme> {
        self.runtime(|runtime| runtime.theme())
    }
}

/// An entry into the interpreter: its budget, and what C-g stops. See
/// [`EditorState::begin_command`].
pub(crate) struct CommandScope {
    _fuel: FuelScope,
    _entry: super::interrupt::Entry,
}
