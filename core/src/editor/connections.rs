//! The connections' half of the facade: a connection recorded for the prefix
//! of a machine's names, which `host_of` then answers them with.
//!
//! Design: `doc/architettura-editor.typ, <smistamento>`.

use super::*;
use crate::host::remote::connection::Connection;

impl<B: BufferTrait> EditorState<B> {
    /// Records CONNECTION as the one for the names PREFIX begins,
    /// `/ssh:dev:`: from now on they are on its machine. The one it replaces
    /// is closed, once the compartment's lock is let go. Only the tests
    /// connect yet.
    #[cfg_attr(not(test), expect(dead_code))]
    pub(crate) fn connected(&self, prefix: &str, connection: Arc<Connection>) {
        let replaced = self.connections_mut(|connections| connections.insert(prefix, connection));
        drop(replaced);
    }
}
