//! What changed in the buffers and the connections since the last look: a
//! buffer that has had its first change since it was last saved, a mark
//! turned on or off, a connection to another machine that is ready, lost or
//! closed. Compared once a command has ended and once between commands, as
//! the windows are, and told to `first-change-hook`, `activate-mark-hook`,
//! `deactivate-mark-hook` and `remote-connection-functions`. Looked at rather
//! than told where they change: an edit holds the buffer's lock, where no
//! Lisp can run, and a connection changes on a thread of its own.
//!
//! Design: `doc/architettura-editor.typ, <hook>`.
use super::*;
use crate::buffer::BufferRole;
use std::collections::BTreeMap;

/// What the last look saw: for each buffer somebody opened, whether it was
/// modified and whether its mark was active; for each connection, its state.
#[derive(Default)]
pub(crate) struct LastLook {
    buffers: BTreeMap<String, (bool, bool)>,
    connections: BTreeMap<String, &'static str>,
}

impl<B: BufferTrait> EditorState<B> {
    /// Compares the buffers and the connections with the last look, keeps
    /// what they are now for the next, and runs the hooks for what changed:
    /// `first-change-hook` and the mark's two in the buffer, with it current;
    /// `remote-connection-functions` with the prefix of the connection and
    /// the name of its state. A buffer of a prompt or of a list of
    /// candidates is not looked at. Returns whether a hook ran.
    pub(crate) fn run_state_change_hooks(&self, env: &Arc<Env<EditorState<B>>>) -> bool {
        let buffers: BTreeMap<String, (bool, bool)> = self
            .buffer_names()
            .into_iter()
            .filter_map(|name| {
                self.with_buffer(&name, |buf| {
                    let role = buf.role();
                    let asked = role.derives_from(BufferRole::Prompt)
                        || role.derives_from(BufferRole::Completion);
                    (!asked).then(|| (buf.is_modified, buf.mark.is_some_and(|mark| mark.active)))
                })
                .flatten()
                .map(|state| (name, state))
            })
            .collect();
        let connections: BTreeMap<String, &'static str> = self
            .all_connections()
            .into_iter()
            .map(|(prefix, connection)| (prefix, connection.state().name()))
            .collect();
        let before = {
            let mut last = self
                .last_look
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let before = std::mem::take(&mut *last);
            last.buffers = buffers.clone();
            last.connections = connections.clone();
            before
        };
        let mut ran = false;
        for (name, (modified, marked)) in &buffers {
            let (was_modified, was_marked) =
                before.buffers.get(name).copied().unwrap_or((false, false));
            if *modified && !was_modified {
                self.run_buffer_hook(name, "first-change-hook", env);
                ran = true;
            }
            if *marked != was_marked {
                let hook = if *marked {
                    "activate-mark-hook"
                } else {
                    "deactivate-mark-hook"
                };
                self.run_buffer_hook(name, hook, env);
                ran = true;
            }
        }
        for (prefix, state) in &connections {
            if before.connections.get(prefix) != Some(state) {
                self.run_hook_with(
                    "remote-connection-functions",
                    &[
                        ELispExp::string(prefix.clone()),
                        ELispExp::symbol((*state).into()),
                    ],
                    HookRun::All,
                    env,
                );
                ran = true;
            }
        }
        ran
    }
}
