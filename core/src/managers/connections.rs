//! The connections to other machines, each by the prefix of the names it
//! serves, as it is written: what `host_of` answers a remote name with.
//!
//! Design: `doc/architettura-editor.typ, <compartimenti>`.
use crate::host::remote::connection::Connection;
use std::collections::HashMap;
use std::sync::Arc;

/// The connections, at most one for each prefix, `/ssh:dev:`.
#[derive(Default)]
pub struct Connections {
    by_prefix: HashMap<String, Arc<Connection>>,
}

impl Connections {
    /// The connection for the names PREFIX begins, if there is one.
    pub(crate) fn get(&self, prefix: &str) -> Option<Arc<Connection>> {
        self.by_prefix.get(prefix).cloned()
    }

    /// Records CONNECTION for the names PREFIX begins, and returns the one it
    /// replaces: the caller lets it go once the lock is, since a connection
    /// dropped is closed, and its program killed.
    pub(crate) fn insert(
        &mut self,
        prefix: &str,
        connection: Arc<Connection>,
    ) -> Option<Arc<Connection>> {
        self.by_prefix.insert(prefix.to_string(), connection)
    }
}
