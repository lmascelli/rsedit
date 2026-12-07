//! The session saver: the job that writes the session file while the editor
//! runs, every `session-save-interval` seconds, when what it would write is
//! not what the file holds. What the exit writes, written sooner, so that an
//! editor that stops without being asked loses little.
//!
//! Design: `doc/architettura-editor.typ, <memoria>`.
use crate::editor::session::{DEFAULT_SESSION_SAVE_INTERVAL, SESSION_SAVE_INTERVAL};
use crate::{
    BufferTrait, EditorState,
    work::{Exit, Job, JobError, Spec, Start, Step, StepContext},
};
use risp::Env;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

/// How long the job sleeps while it is switched off, before it reads the
/// setting again.
const PARKED: Duration = Duration::from_secs(DEFAULT_SESSION_SAVE_INTERVAL as u64);

/// Returns how often the session is written, as Lisp has it now: the seconds
/// of `session-save-interval` when they are a number of at least one, and
/// `None`, for only at exit, otherwise.
pub fn session_save_interval<B: BufferTrait>(env: &Arc<Env<EditorState<B>>>) -> Option<Duration> {
    env.number_at_least(SESSION_SAVE_INTERVAL, 1.0)
        .map(|seconds| Duration::try_from_secs_f64(seconds).unwrap_or(Duration::MAX))
}

/// Writes the session file in a directory, at intervals. It carries the
/// environment, as the auto-saver does, for the settings that pace it and say
/// what a session holds.
pub struct SessionSaver<B: BufferTrait> {
    env: Arc<Env<EditorState<B>>>,
    /// The state directory, or `None` when there is none to write in.
    state: Option<PathBuf>,
}

impl<B: BufferTrait> SessionSaver<B> {
    /// Returns a saver that reads its settings from ENV and writes in STATE.
    pub fn new(env: Arc<Env<EditorState<B>>>, state: Option<PathBuf>) -> Self {
        Self { env, state }
    }

    /// Returns how it is scheduled: in the normal class, first writing one
    /// interval from now, since the session just read is what the file holds.
    pub(crate) fn spec(&self) -> Spec {
        Spec::new("session-saver")
            .unit("writes")
            .start(Start::After(
                session_save_interval(&self.env).unwrap_or(PARKED),
            ))
    }
}

impl<B: BufferTrait> Job<EditorState<B>> for SessionSaver<B> {
    fn step(&mut self, cx: &mut StepContext<'_, EditorState<B>>) -> Result<Step, JobError> {
        // Switched off, it is parked rather than ended, as the auto-saver is.
        let Some(interval) = session_save_interval(&self.env) else {
            return Ok(Step::Sleep(PARKED));
        };
        if self.state.is_some() {
            // On the command thread, which runs `before-session-save-hook`
            // first and then hands the write to a thread of the file
            // operations: see `EditorState::save_session_in_background`.
            cx.state.owe_last_call(
                "session-saver",
                risp::LispExp::symbol("session--save".into()),
                Vec::new(),
            );
            cx.worked(1, "session writes");
        }
        Ok(Step::Sleep(interval))
    }

    fn exit(&mut self, state: &EditorState<B>, why: Exit) {
        if why == Exit::Panicked {
            let (env, directory) = (self.env.clone(), self.state.clone());
            state.restart_after_panic("session saver", move || {
                let saver = SessionSaver::new(env, directory);
                (saver.spec(), Box::new(saver))
            });
        }
    }
}
