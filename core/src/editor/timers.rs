//! Timers that call Lisp once a delay has passed on the clock, as Emacs's
//! `run-with-timer`, whatever the editor does meanwhile: the idle ones, in
//! `idle.rs`, wait for it to wait for input. Both run on the command thread,
//! at a tick of the host's loop, and take their handles from one counter, so
//! that `cancel-timer` takes either.
//!
//! Design: `doc/architettura-editor.typ, <callback-dovute>`.
use super::*;
use std::sync::atomic::{AtomicU64, Ordering};

/// The handle the next timer gets.
static NEXT_TIMER: AtomicU64 = AtomicU64::new(1);

/// Returns a handle no timer has had.
pub(super) fn new_timer_id() -> u64 {
    NEXT_TIMER.fetch_add(1, Ordering::Relaxed)
}

/// Returns the handle the next timer will get. A timer set before has a
/// smaller one: a tick runs only those, so that a callback that sets a timer
/// due at once does not make the tick go on for ever.
pub(super) fn next_timer_id() -> u64 {
    NEXT_TIMER.load(Ordering::Relaxed)
}

struct Timer<B: BufferTrait> {
    id: u64,
    due: Instant,
    repeat: Option<Duration>,
    function: ELispExp<B>,
    args: Vec<ELispExp<B>>,
    directory: Option<String>,
}

pub(super) struct Timers<B: BufferTrait> {
    /// Soonest first, with equal times in the order they were set.
    pending: Vec<Timer<B>>,
}

impl<B: BufferTrait> Default for Timers<B> {
    fn default() -> Self {
        Self {
            pending: Vec::new(),
        }
    }
}

impl<B: BufferTrait> Timers<B> {
    fn insert(&mut self, timer: Timer<B>) {
        let index = self.pending.partition_point(|other| other.due <= timer.due);
        self.pending.insert(index, timer);
    }
}

/// Returns when a timer due at DUE, every REPEAT, is due next after NOW: a
/// whole number of REPEATs after DUE, so that one that comes late runs once
/// and keeps its beat. None past the clock's range.
fn next_due(due: Instant, repeat: Duration, now: Instant) -> Option<Instant> {
    let late = now.saturating_duration_since(due).as_nanos();
    let periods = late / repeat.as_nanos().max(1) + 1;
    due.checked_add(repeat.checked_mul(u32::try_from(periods).ok()?)?)
}

impl<B: BufferTrait> EditorState<B> {
    /// Calls FUNCTION with ARGS once DELAY has passed, and then every REPEAT,
    /// and returns the timer's handle; None when DELAY is past the clock's
    /// range.
    pub(crate) fn schedule_timer(
        &self,
        delay: Duration,
        repeat: Option<Duration>,
        function: ELispExp<B>,
        args: Vec<ELispExp<B>>,
    ) -> Option<u64> {
        let due = self.work.now().checked_add(delay)?;
        let id = new_timer_id();
        self.clock_timers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(Timer {
                id,
                due,
                repeat,
                function,
                args,
                directory: scoped_directory(),
            });
        // A job can set a timer while the host is already waiting.
        self.background_change.raise();
        Some(id)
    }

    /// Answers whether ID is a handle a timer of either kind was given, one
    /// that has run or was taken away included.
    pub(crate) fn timer_was_set(&self, id: u64) -> bool {
        id >= 1 && id < next_timer_id()
    }

    /// Takes away the timer, of either kind, with the handle ID, and answers
    /// whether there was one. A repeating timer's callback can take away its
    /// own timer: the next call is set before the callback runs.
    pub(crate) fn cancel_timer(&self, id: u64) -> bool {
        let removed = {
            let mut timers = self
                .clock_timers
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            match timers.pending.iter().position(|timer| timer.id == id) {
                Some(index) => {
                    timers.pending.remove(index);
                    true
                }
                None => false,
            }
        };
        removed || self.cancel_idle_timer(id)
    }

    /// Tells the host how long until the next timer is due.
    pub(super) fn timer_due_in(&self) -> Option<Duration> {
        let now = self.work.now();
        self.clock_timers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .pending
            .first()
            .map(|timer| timer.due.saturating_duration_since(now))
    }

    /// Runs the timers due when the tick began, one at a time with the lock
    /// released, so that a callback that takes away a timer due in the same
    /// tick stops it. A repeating timer is set again before its callback.
    pub(super) fn run_timers(&self, env: &Arc<Env<Self>>) -> bool {
        let now = self.work.now();
        let newest = next_timer_id();
        let mut ran = false;
        loop {
            let timer = {
                let mut timers = self
                    .clock_timers
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let Some(index) = timers
                    .pending
                    .iter()
                    .take_while(|timer| timer.due <= now)
                    .position(|timer| timer.id < newest)
                else {
                    break;
                };
                let timer = timers.pending.remove(index);
                if let Some(repeat) = timer.repeat
                    && let Some(due) = next_due(timer.due, repeat, now)
                {
                    timers.insert(Timer {
                        id: timer.id,
                        due,
                        repeat: timer.repeat,
                        function: timer.function.clone(),
                        args: timer.args.clone(),
                        directory: timer.directory.clone(),
                    });
                }
                timer
            };
            ran = true;
            let _command = self.begin_command();
            let _scope = DirectoryScope::enter(timer.directory);
            if let Err(why) = call_callable(&timer.function, &timer.args, env.clone(), self) {
                let backtrace = self.take_backtrace_suffix();
                self.log_diagnostic(&format!("[ERROR] timer: {why:?}{backtrace}"));
            }
        }
        ran
    }
}
