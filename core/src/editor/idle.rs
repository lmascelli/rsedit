//! Timers measured from when the editor starts waiting for input. Their Lisp
//! callbacks run on the command thread, at a tick of the host's loop, and
//! their handles come from the counter of `timers.rs`.
//!
//! Design: `doc/architettura-editor.typ, <callback-dovute>`.
use super::*;

struct IdleTimer<B: BufferTrait> {
    id: u64,
    delay: Duration,
    function: ELispExp<B>,
    args: Vec<ELispExp<B>>,
    directory: Option<String>,
}

pub(super) struct IdleTimers<B: BufferTrait> {
    since: Option<Instant>,
    /// Shortest delays first, with equal delays in registration order.
    pending: Vec<IdleTimer<B>>,
}

impl<B: BufferTrait> Default for IdleTimers<B> {
    fn default() -> Self {
        Self {
            since: None,
            pending: Vec::new(),
        }
    }
}

impl<B: BufferTrait> EditorState<B> {
    /// Ends the current wait. A host may call this for input it has received
    /// before it hands the event to the editor. The next deadline starts a new wait.
    pub fn note_input_activity(&self) {
        self.idle_timers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .since = None;
    }

    /// Calls FUNCTION with ARGS once the editor has waited for input for DELAY,
    /// and returns the timer's handle.
    pub(crate) fn schedule_idle_timer(
        &self,
        delay: Duration,
        function: ELispExp<B>,
        args: Vec<ELispExp<B>>,
    ) -> u64 {
        let id = super::timers::new_timer_id();
        let timer = IdleTimer {
            id,
            delay,
            function,
            args,
            directory: scoped_directory(),
        };
        {
            let mut timers = self
                .idle_timers
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let index = timers.pending.partition_point(|timer| timer.delay <= delay);
            timers.pending.insert(index, timer);
        }
        // A job can register a timer while the host is already waiting.
        self.background_change.raise();
        id
    }

    /// Takes away the idle timer with the handle ID, and answers whether there
    /// was one.
    pub(super) fn cancel_idle_timer(&self, id: u64) -> bool {
        let mut timers = self
            .idle_timers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match timers.pending.iter().position(|timer| timer.id == id) {
            Some(index) => {
                timers.pending.remove(index);
                true
            }
            None => false,
        }
    }

    /// Begins the idle interval if needed and tells the host when to wake.
    pub(super) fn idle_timer_due_in(&self) -> Option<Duration> {
        let mut timers = self
            .idle_timers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let now = self.work.now();
        let since = *timers.since.get_or_insert(now);
        timers.pending.first().map(|timer| {
            timer
                .delay
                .saturating_sub(now.saturating_duration_since(since))
        })
    }

    /// Runs the timers due on this turn and set before it, one at a time with
    /// the lock released: a callback that takes away another due timer stops
    /// it, and one set by a callback waits for the next turn.
    pub(super) fn run_idle_timers(&self, env: &Arc<Env<Self>>) -> bool {
        let newest = super::timers::next_timer_id();
        let mut ran = false;
        loop {
            let timer = {
                let mut timers = self
                    .idle_timers
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let Some(since) = timers.since else {
                    break;
                };
                let idle = self.work.now().saturating_duration_since(since);
                let Some(index) = timers
                    .pending
                    .iter()
                    .take_while(|timer| timer.delay <= idle)
                    .position(|timer| timer.id < newest)
                else {
                    break;
                };
                timers.pending.remove(index)
            };
            ran = true;
            let _command = self.begin_command();
            let _scope = DirectoryScope::enter(timer.directory);
            if let Err(why) = call_callable(&timer.function, &timer.args, env.clone(), self) {
                let backtrace = self.take_backtrace_suffix();
                self.log_diagnostic(&format!("[ERROR] idle timer: {why:?}{backtrace}"));
            }
        }
        ran
    }
}
