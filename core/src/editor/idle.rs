//! Timers measured from when the editor starts waiting for input. Their Lisp
//! callbacks run on the command thread, at a tick of the host's loop.
//!
//! Design: `doc/architettura-editor.typ, <callback-dovute>`.
use super::*;

struct IdleTimer<B: BufferTrait> {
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

    /// Returns how long the editor has been waiting for input, the wait
    /// beginning now if none has begun.
    pub(super) fn waited(&self) -> Duration {
        let mut timers = self
            .idle_timers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let now = self.work.now();
        let since = *timers.since.get_or_insert(now);
        now.saturating_duration_since(since)
    }

    /// Calls FUNCTION with ARGS once the editor has waited for input for DELAY.
    pub(crate) fn schedule_idle_timer(
        &self,
        delay: Duration,
        function: ELispExp<B>,
        args: Vec<ELispExp<B>>,
    ) {
        let timer = IdleTimer {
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

    /// Takes the timers due on this turn and runs them with the lock released.
    pub(super) fn run_idle_timers(&self, env: &Arc<Env<Self>>) -> bool {
        let ready: Vec<_> = {
            let mut timers = self
                .idle_timers
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let Some(since) = timers.since else {
                return false;
            };
            let idle = self.work.now().saturating_duration_since(since);
            let count = timers.pending.partition_point(|timer| timer.delay <= idle);
            timers.pending.drain(..count).collect()
        };
        let ran = !ready.is_empty();
        for timer in ready {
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
