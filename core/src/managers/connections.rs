//! The connections to other machines, each by the prefix of the names it
//! serves, as it is written: what `host_of` answers a remote name with; how
//! a new one is opened; and the socket ssh's questions are asked on.
//!
//! Design: `doc/architettura-editor.typ, <compartimenti>`.
use crate::host::remote::bootstrap::Settings;
use crate::host::remote::connection::Connection;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

/// Reads the settings a connection is opened with, as they are now: called
/// with none of the editor's locks held.
pub(crate) type SettingsReader = Arc<dyn Fn() -> Settings + Send + Sync>;

/// The connections, at most one for each prefix, `/ssh:dev:`.
#[derive(Default)]
pub struct Connections {
    by_prefix: HashMap<String, Arc<Connection>>,
    /// What reads the settings, given once the Lisp environment exists:
    /// until then, the settings' defaults.
    settings: Option<SettingsReader>,
    /// The socket of the thread `askpass`, once it has been started.
    askpass: Option<PathBuf>,
}

impl Connections {
    /// The connection for the names PREFIX begins, if there is one.
    pub(crate) fn get(&self, prefix: &str) -> Option<Arc<Connection>> {
        self.by_prefix.get(prefix).cloned()
    }

    /// Every connection, open or ended, with its prefix, sorted by prefix.
    pub(crate) fn all(&self) -> Vec<(String, Arc<Connection>)> {
        let mut all: Vec<_> = self
            .by_prefix
            .iter()
            .map(|(prefix, connection)| (prefix.clone(), Arc::clone(connection)))
            .collect();
        all.sort_by(|a, b| a.0.cmp(&b.0));
        all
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

    /// Has READER say, from now on, how a connection is opened.
    pub(crate) fn read_settings_with(&mut self, reader: SettingsReader) {
        self.settings = Some(reader);
    }

    /// Returns what reads how a connection is opened: `None` before the
    /// Lisp environment, when the settings' defaults hold.
    pub(crate) fn settings(&self) -> Option<SettingsReader> {
        self.settings.clone()
    }

    /// The socket ssh's questions are asked on, once there is one.
    #[cfg_attr(not(any(unix, windows)), expect(dead_code))]
    pub(crate) fn askpass(&self) -> Option<PathBuf> {
        self.askpass.clone()
    }

    /// Records SOCKET as the one ssh's questions are asked on.
    #[cfg_attr(not(any(unix, windows)), expect(dead_code))]
    pub(crate) fn set_askpass(&mut self, socket: PathBuf) {
        self.askpass = Some(socket);
    }
}
