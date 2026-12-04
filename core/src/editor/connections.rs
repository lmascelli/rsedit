//! The connections' half of the facade: a connection recorded for the prefix
//! of a machine's names, or opened for it, which `host_of` then answers them
//! with.
//!
//! Design: `doc/architettura-editor.typ, <smistamento>`.

use super::*;
use crate::host::remote::bootstrap;
use crate::host::remote::connection::{Body, Connection};
use crate::wire::SshHost;

impl<B: BufferTrait> EditorState<B> {
    /// Returns the connection for the names PREFIX begins, `/ssh:dev:`: the
    /// one there is, or, when there is none or it has ended, one opened now
    /// and not waited for. Its threads are the WorkManager's, called PREFIX,
    /// and what it logs goes to the log, after PREFIX. An error says why
    /// PREFIX names no machine, or why it could not be opened.
    pub(crate) fn connection(&self, prefix: &str) -> Result<Arc<Connection>, String> {
        let live = |connection: &Arc<Connection>| !connection.state().is_over();
        if let Some(connection) = self
            .connections(|connections| connections.get(prefix))
            .filter(live)
        {
            return Ok(connection);
        }
        let host = prefix
            .strip_prefix("/ssh:")
            .and_then(|rest| rest.strip_suffix(':'))
            .unwrap_or(prefix);
        let host = SshHost::parse(host)?;
        let settings = self
            .connections(|connections| connections.settings())
            .map_or_else(Default::default, |read| read());
        let spawn = |name: &str, body: Body| {
            self.spawn_work(name, move |_, stop, _| body(stop))
                .is_some()
        };
        let (log, tag) = (Arc::clone(&self.log), prefix.to_string());
        let log = move |line: &str| Log::append(&log, &format!("[REMOTE] {tag} {line}"));
        let (connection, replaced) = self.connections_mut(|connections| {
            if let Some(connection) = connections.get(prefix).filter(live) {
                return Ok((connection, None));
            }
            let opened = bootstrap::connect(prefix, host, settings, &spawn, log)
                .map_err(|why| format!("{prefix} cannot be opened: {why}"))?;
            let opened = Arc::new(opened);
            let replaced = connections.insert(prefix, Arc::clone(&opened));
            Ok::<_, String>((opened, replaced))
        })?;
        drop(replaced);
        Ok(connection)
    }

    /// Records CONNECTION as the one for the names PREFIX begins,
    /// `/ssh:dev:`: from now on they are on its machine. The one it replaces
    /// is closed, once the compartment's lock is let go. The tests' own way
    /// in: the editor opens its connections with [`Self::connection`].
    #[cfg_attr(not(test), expect(dead_code))]
    pub(crate) fn connected(&self, prefix: &str, connection: Arc<Connection>) {
        let replaced = self.connections_mut(|connections| connections.insert(prefix, connection));
        drop(replaced);
    }
}
