//! The connections' half of the facade: a connection recorded for the prefix
//! of a machine's names, or opened for it, which `host_of` then answers them
//! with; and the thread `askpass`, started with the first or with a program
//! that asks too, that brings the questions of ssh, git and sudo to the
//! prompt.
//!
//! Design: `doc/architettura-editor.typ, <smistamento>`.

use super::*;
#[cfg(any(unix, windows))]
use crate::host::remote::askpass::{self, Asker, Bridge, Question};
use crate::host::local::Variables;
use crate::host::remote::bootstrap::{self, Settings};
use crate::host::remote::connection::{Body, Connection};
#[cfg(any(unix, windows))]
use crate::managers::Connections;
use crate::wire::SshHost;

impl<B: BufferTrait> EditorState<B> {
    /// Returns the connection for the names PREFIX begins, `/ssh:dev:`: the
    /// one there is, or, when there is none or it has ended, one opened now
    /// and not waited for. Its threads are the WorkManager's, called `ssh
    /// HOST` after the host PREFIX names, so that `work-list` shows them and
    /// `stop-worker` closes the connection; what it logs goes to the log,
    /// after PREFIX. An error says why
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
        let name = format!("ssh {host}");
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
        let passwords = Arc::clone(&self.passwords);
        let forget_password = move |key: &str| {
            passwords
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .remove(key);
        };
        let (connection, replaced) = self.connections_mut(|connections| {
            if let Some(connection) = connections.get(prefix).filter(live) {
                return Ok((connection, None));
            }
            #[cfg(any(unix, windows))]
            let settings = Settings {
                askpass: if settings.batch {
                    None
                } else {
                    self.askpass(connections)
                },
                ..settings
            };
            let opened = bootstrap::connect(&name, host, settings, &spawn, log, forget_password)
                .map_err(|why| format!("{prefix} cannot be opened: {why}"))?;
            let opened = Arc::new(opened);
            let replaced = connections.insert(prefix, Arc::clone(&opened));
            Ok::<_, String>((opened, replaced))
        })?;
        drop(replaced);
        Ok(connection)
    }

    /// Returns the variables that bring the questions of a program, and of
    /// what it runs, to the prompt, as those of the process NAME: none, said
    /// in the log, when they cannot come.
    pub(crate) fn askpass_variables(&self, name: &str) -> Variables {
        #[cfg(any(unix, windows))]
        if let Some(socket) = self.connections_mut(|connections| self.askpass(connections)) {
            match askpass::variables(&socket, &Asker::Process(name.to_string())) {
                Ok(variables) => return variables,
                Err(why) => self.log_diagnostic(&format!(
                    "[ASKPASS] {name} cannot ask through the editor: {why}"
                )),
            }
        }
        #[cfg(not(any(unix, windows)))]
        self.log_diagnostic(&format!(
            "[ASKPASS] {name} cannot ask through the editor on this system"
        ));
        Variables::new()
    }

    /// Returns the socket the questions are asked on -- on Windows, the
    /// named pipe -- starting the thread `askpass` the first time: each
    /// question becomes a callback owed, which asks it at the prompt. `None`,
    /// said in the log, when the runtime directory cannot be had or the
    /// socket made there, or the pipe cannot be made.
    #[cfg(any(unix, windows))]
    fn askpass(&self, connections: &mut Connections) -> Option<std::path::PathBuf> {
        if let Some(socket) = connections.askpass() {
            return Some(socket);
        }
        // The thread's number, which the callbacks it owes are owed under:
        // known once it runs, before it takes a question.
        let thread: Arc<std::sync::OnceLock<WorkId>> = Arc::default();
        let (state, owing) = (self.clone(), Arc::clone(&thread));
        let ask = move |question: Question| {
            if let Some(&id) = owing.get() {
                let ask = crate::primitives::password::asked(question);
                state.owe_callback(askpass::THREAD, id, ask, Vec::new());
                state.changed_in_background();
            }
        };
        let spawn = |name: &str, body: Body| {
            let thread = Arc::clone(&thread);
            self.spawn_work(name, move |_, stop, id| {
                let _ = thread.set(id);
                body(stop)
            })
            .is_some()
        };
        #[cfg(unix)]
        let started = crate::paths::app_dir(crate::paths::DirOptions {
            dir: crate::paths::AppDir::Runtime,
            create: true,
        })
        .map_err(|why| why.to_string())
        .and_then(|directory| {
            Bridge::start(&directory, &spawn, ask).map_err(|why| why.to_string())
        });
        // Windows has no runtime directory: the pipe is named by the system.
        #[cfg(windows)]
        let started = Bridge::start(&spawn, ask).map_err(|why| why.to_string());
        match started {
            Ok(bridge) => {
                let socket = bridge.path().to_path_buf();
                connections.set_askpass(socket.clone());
                Some(socket)
            }
            Err(why) => {
                Log::append(
                    &self.log,
                    &format!("[ASKPASS] nothing can ask through the editor: {why}"),
                );
                None
            }
        }
    }

    /// The connections there are, open or ended, each with its prefix, in
    /// the prefixes' order.
    pub(crate) fn all_connections(&self) -> Vec<(String, Arc<Connection>)> {
        self.connections(|connections| connections.all())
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
