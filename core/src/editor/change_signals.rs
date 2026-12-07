//! The SIGNAL of `track-changes-begin`: a function called once a watched
//! buffer has changed, between two commands or right after the one that
//! changed it, however it changed: a command, a file read again, a process.
//! A module that follows a buffer -- a language server -- learns of a change
//! nobody typed without waiting for the next key.
//!
//! Design: `doc/architettura-editor.typ, <hook>`.
use super::*;

/// A watcher of `track-changes-begin` that asked to be told: the buffer, the
/// watcher's key, the function, and the buffer's version when it began.
pub(crate) struct ChangeSignal<B: BufferTrait> {
    buffer: String,
    key: Option<String>,
    function: ELispExp<B>,
    version: u64,
}

impl<B: BufferTrait> EditorState<B> {
    /// Says that the watcher KEY of the buffer NAME is to call SIGNAL once
    /// the buffer is no longer at VERSION, in place of what it said before;
    /// with no SIGNAL, that it calls nothing.
    pub(crate) fn watch_for_change(
        &self,
        name: &str,
        key: Option<String>,
        signal: Option<ELispExp<B>>,
        version: u64,
    ) {
        let mut signals = self
            .change_signals
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        signals.retain(|watch| !(watch.buffer == name && watch.key == key));
        if let Some(function) = signal {
            signals.push(ChangeSignal {
                buffer: name.to_string(),
                key,
                function,
                version,
            });
        }
    }

    /// Calls the SIGNAL of each watcher whose buffer has changed since it
    /// began, once: the watcher forgets it until it begins again. A watcher
    /// of a buffer gone is dropped. Each call has a budget of its own, and an
    /// error goes to the log. Returns whether any was called.
    pub(crate) fn run_change_signals(&self, env: &Arc<Env<EditorState<B>>>) -> bool {
        let due: Vec<ChangeSignal<B>> = {
            let mut signals = self
                .change_signals
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if signals.is_empty() {
                return false;
            }
            let mut due = Vec::new();
            let mut kept = Vec::new();
            for watch in signals.drain(..) {
                match self.with_buffer(&watch.buffer, |buf| buf.version) {
                    None => {}
                    Some(version) if version != watch.version => due.push(watch),
                    Some(_) => kept.push(watch),
                }
            }
            *signals = kept;
            due
        };
        for watch in &due {
            let key = watch
                .key
                .clone()
                .map_or_else(ELispExp::nil, ELispExp::symbol);
            let _command = self.begin_command();
            if let Err(e) = risp::call_callable(
                &watch.function,
                &[ELispExp::string(watch.buffer.clone()), key],
                env.clone(),
                self,
            ) {
                self.log_diagnostic(&format!(
                    "[ERROR] the signal of track-changes in {} failed: {e:?}",
                    watch.buffer
                ));
            }
        }
        !due.is_empty()
    }
}
