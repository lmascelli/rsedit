//! The file watcher: the job that compares a few open files each turn with
//! what was last read or written, in the buffers with `auto-revert-mode` on.
//! A buffer without unsaved edits is reloaded;
//! one with them, or one that changed while its file was being read, is only
//! marked stale, and the next save asks. A file on another machine is looked
//! at by its agent, and a turn reads what the last `Event` of its watch said.
//!
//! Design: `doc/architettura-editor.typ, <lavori-editor>`.
use crate::buffer::io_status::{FileIssue, IoCause};
use crate::editor::file_io::{ERROR, Handle, Lane};
use crate::host::Host;
use crate::host::remote::connection::Connection;
use crate::host::remote::watch::Watch;
use crate::{
    BufferTrait, EditorState,
    buffer::{FileStamp, OnDisk, disk::compare},
    work::{Exit, Job, JobError, Spec, Start, Step, StepContext},
};
use risp::{Env, LispContext};
use std::sync::Arc;
use std::time::Duration;

/// How often the watcher looks.
///
/// Three seconds: long enough that the cost is invisible, short enough that a
/// branch switch has caught up before you have finished reading the commit
/// message.
pub const DEFAULT_WATCH_INTERVAL: Duration = Duration::from_secs(3);

/// How many files one turn may look at.
pub const FILES_PER_TURN: usize = 8;

/// The name of the minor mode a buffer has on for the watcher to look at its
/// file.
pub(crate) const AUTO_REVERT_MODE: &str = "auto-revert-mode";

/// The key of the data under which a buffer keeps the watch of its file,
/// when the file is on another machine.
const WATCH: &str = "remote-watch";

/// The name of the Lisp variable holding how often it looks, in seconds.
/// Read at every step, as the sleep that follows it, so that a change counts
/// from the next look.
pub const WATCH_FILE_INTERVAL: &str = "watch-file-interval";

/// Returns how often the watcher looks, as Lisp has it now: the seconds of
/// `watch-file-interval` when they are a number of at least a tenth, and
/// three otherwise.
pub fn watch_interval<B: BufferTrait>(env: &Arc<Env<EditorState<B>>>) -> Duration {
    // A tenth of a second, and not the auto-saver's one second: a handful of
    // modification times is cheap enough to look at that often.
    match env.number_at_least(WATCH_FILE_INTERVAL, 0.1) {
        // A number too large for a `Duration` is a very long time, not a panic
        // in the middle of a step.
        Some(seconds) => Duration::try_from_secs_f64(seconds).unwrap_or(Duration::MAX),
        None => DEFAULT_WATCH_INTERVAL,
    }
}

/// Looks at a few open files each turn, in turn: its cursor is an index into
/// the buffer names as they stand at each turn. It carries the environment,
/// as a Lisp worker does, for the settings that pace it.
pub struct FileWatcher<B: BufferTrait> {
    next: usize,
    env: Arc<Env<EditorState<B>>>,
}

impl<B: BufferTrait> FileWatcher<B> {
    /// Returns a watcher that reads its settings from ENV.
    pub fn new(env: Arc<Env<EditorState<B>>>) -> Self {
        Self { next: 0, env }
    }

    /// Returns how it is scheduled: in the normal class, first looking one
    /// interval from now, since nothing it could find has had time to change.
    pub(crate) fn spec(&self) -> Spec {
        Spec::new("file-watcher")
            .unit("buffers")
            .start(Start::After(watch_interval(&self.env)))
    }
}

impl<B: BufferTrait> Job<EditorState<B>> for FileWatcher<B> {
    fn step(&mut self, cx: &mut StepContext<'_, EditorState<B>>) -> Result<Step, JobError> {
        let (next, looked_at) = cx.state.watch_files_async_turn(
            self.next,
            crate::editor::file_io::timeout(&self.env),
            watch_interval(&self.env),
        );
        self.next = next;
        cx.worked(looked_at as u64, "open buffers");
        // The interval too: `(setq watch-file-interval 10)` counts from the
        // next look.
        Ok(Step::Sleep(watch_interval(&self.env)))
    }

    fn exit(&mut self, state: &EditorState<B>, why: Exit) {
        if why == Exit::Panicked {
            let env = self.env.clone();
            state.restart_after_panic("file watcher", move || {
                let watcher = FileWatcher::new(env);
                (watcher.spec(), Box::new(watcher))
            });
        }
    }
}

/// What one buffer's check found, and what has to be done about it.
enum Verdict {
    Available,
    Unavailable(FileIssue),
    Missing,
    /// Reload it from what was read.
    Adopt {
        text: String,
        coding: crate::buffer::Coding,
        eol: crate::buffer::Eol,
        stamp: Option<FileStamp>,
    },
    /// Say it has diverged, and leave it alone.
    Flag,
}

/// One buffer's check, decided but not yet applied. The file is read with no
/// lock held, so the buffer may change before the verdict is applied, and a
/// test can change it there.
pub(crate) struct FileCheck {
    buffer: String,
    path: String,
    /// The buffer's version when the check began, compared again when the
    /// verdict is applied: see [`EditorState::store_file_check`].
    version: u64,
    recorded: Option<FileStamp>,
    verdict: Verdict,
}

/// Has the watch of HANDLE's file, if it has one, say again at the next
/// turn what it last heard.
fn hear_again<B: BufferTrait>(handle: &Handle<B>) {
    let buf = handle
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(watch) = buf.data::<Watch>(WATCH) {
        watch.again();
    }
}

impl<B: BufferTrait> EditorState<B> {
    /// Starts the checks of up to two buffers, starting at FROM, each in a
    /// file lane waiting at most TIMEOUT; a file on another machine only
    /// when its watch, which looks every EVERY, has heard something. Returns
    /// where the next turn starts and how many checks it started.
    pub(crate) fn watch_files_async_turn(
        &self,
        from: usize,
        timeout: Option<Duration>,
        every: Duration,
    ) -> (usize, usize) {
        let names = self.buffer_names();
        if names.is_empty() {
            return (0, 0);
        }
        let start = from % names.len();
        let count = FILES_PER_TURN.min(2).min(names.len());
        let mut submitted = 0;
        for step in 0..count {
            let name = names[(start + step) % names.len()].clone();
            let Some(handle) = self.file_handle(&name) else {
                continue;
            };
            // Before a thread is started for it: a buffer with the mode off
            // costs nothing.
            let Some(path) = ({
                let buf = handle
                    .read()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                buf.minor_mode_enabled(AUTO_REVERT_MODE)
                    .then(|| buf.file_path.clone())
                    .flatten()
            }) else {
                continue;
            };
            // Nothing is asked of another machine here: its agent looks.
            let heard = match self.host_of(&path) {
                (Host::Remote(connection), there) => {
                    match self.heard(&handle, &connection, &there, every) {
                        Some(found) => Some(found),
                        None => continue,
                    }
                }
                (Host::Local, _) => None,
            };
            let refused = heard.is_some().then(|| handle.clone());
            let worker = self.clone();
            let origin = handle.clone();
            if self
                .start_file_io(
                    Lane::Watch,
                    format!("file:{path}"),
                    "Checking file",
                    Some(origin),
                    timeout,
                    move || worker.file_check_from(&name, heard),
                    move |state, env, check| {
                        // An unavailable file is looked at again next turn,
                        // as one on this machine is.
                        if check
                            .as_ref()
                            .is_some_and(|check| matches!(check.verdict, Verdict::Unavailable(_)))
                        {
                            hear_again(&handle);
                        }
                        if let Some(name) = state.file_handle_name(&handle)
                            && let Some(check) = check
                            && state.store_file_check(check)
                        {
                            state.run_buffer_hook(
                                &name,
                                crate::primitives::files::AFTER_REVERT_HOOK,
                                env,
                            );
                        }
                    },
                )
                .is_some()
            {
                submitted += 1;
            } else if let Some(handle) = refused {
                // What the watch heard is not lost with the check.
                hear_again(&handle);
            }
        }
        ((start + count) % names.len(), submitted)
    }

    /// Looks at up to [`FILES_PER_TURN`] buffers, starting at FROM, and
    /// returns where the next turn starts and how many it looked at.
    #[cfg(test)]
    pub(crate) fn watch_files_turn(&self, from: usize) -> (usize, usize) {
        let names = self.buffer_names();
        if names.is_empty() {
            return (0, 0);
        }
        let start = from % names.len();
        let count = FILES_PER_TURN.min(names.len());
        for step in 0..count {
            let name = &names[(start + step) % names.len()];
            if let Some(check) = self.file_check_for(name) {
                self.store_file_check(check);
            }
        }
        ((start + count) % names.len(), count)
    }

    /// Compares NAME with its file and returns what to do, touching nothing:
    /// `None` when there is nothing to do, [`AUTO_REVERT_MODE`] off in the
    /// buffer, no file, nothing recorded to compare with, or the file as it
    /// was left.
    #[cfg(test)]
    pub(crate) fn file_check_for(&self, name: &str) -> Option<FileCheck> {
        self.file_check_from(name, None)
    }

    /// What the watch of HANDLE's file, PATH on CONNECTION's machine, has
    /// heard since the last turn: `None` while nothing changes there. A turn
    /// that finds no watch for that connection, path and interval EVERY
    /// starts one from the stamp the buffer recorded -- from no file, when
    /// the file was found unavailable, so that the agent's first look says
    /// what is there -- and one that cannot start it hears why.
    fn heard(
        &self,
        handle: &Handle<B>,
        connection: &Arc<Connection>,
        path: &str,
        every: Duration,
    ) -> Option<std::io::Result<Option<FileStamp>>> {
        let mut buf = handle
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !buf
            .data::<Watch>(WATCH)
            .is_some_and(|watch| watch.watches(connection, path, every))
        {
            let stamp = if buf.data::<FileIssue>(ERROR).is_some() {
                None
            } else {
                buf.file_stamp
            };
            match Watch::start(connection, path, stamp, every) {
                Ok(watch) => buf.put_data(WATCH, watch),
                Err(why) => {
                    buf.forget_data(WATCH);
                    return Some(Err(why.into()));
                }
            }
        }
        buf.data::<Watch>(WATCH)?.news()
    }

    /// As [`EditorState::file_check_for`], with HEARD, when given, for what
    /// is at the file: what its watch heard, instead of a `stat`.
    fn file_check_from(
        &self,
        name: &str,
        heard: Option<std::io::Result<Option<FileStamp>>>,
    ) -> Option<FileCheck> {
        // Only what the question needs, under the lock: the lock is not held
        // across a `stat`, let alone a read.
        let (path, recorded, modified, version, unavailable) =
            self.with_buffer(name, |buf| {
                if !buf.minor_mode_enabled(AUTO_REVERT_MODE) {
                    return None;
                }
                buf.file_path.as_ref().map(|path| {
                    (
                        path.clone(),
                        buf.file_stamp,
                        buf.is_modified,
                        buf.version,
                        buf.data::<FileIssue>(ERROR).is_some(),
                    )
                })
            })??;

        let (host, there) = self.host_of(&path);
        let found = heard.unwrap_or_else(|| host.try_stamp(&there));
        let verdict = match found {
            Err(why) => Verdict::Unavailable(FileIssue::from_io(&why)),
            Ok(found) => match compare(recorded, found) {
                OnDisk::Unknown if found.is_none() => Verdict::Missing,
                OnDisk::Unchanged | OnDisk::Unknown if unavailable => Verdict::Available,
                OnDisk::Unchanged | OnDisk::Unknown => return None,
                // Gone is not a reason to empty the buffer: the text in it is now
                // the only copy there is.
                OnDisk::Gone => Verdict::Missing,
                // Decided here as well as when the verdict is applied: this one
                // saves reading a file whose contents would be thrown away, and
                // the one there is the one that keeps the buffer safe.
                OnDisk::Changed if modified => Verdict::Flag,
                OnDisk::Changed => match host.read_stable(&there) {
                    Ok((_, _, _, stamp)) if Some(stamp) != found => Verdict::Flag,
                    Ok((text, coding, eol, stamp)) => Verdict::Adopt {
                        text,
                        coding,
                        eol,
                        // Stamped after the read, so that a file rewritten during
                        // it is caught next turn rather than recorded as seen.
                        stamp: Some(stamp),
                    },
                    // Unreadable is not unchanged, nor something to reload from.
                    Err(why) => Verdict::Unavailable(FileIssue::from_io(&why)),
                },
            },
        };

        Some(FileCheck {
            buffer: name.to_string(),
            path,
            version,
            recorded,
            verdict,
        })
    }

    /// Applies what CHECK decided, if the buffer has not changed since the
    /// check began. One that has, or that has unsaved edits, is marked stale
    /// and left alone, so that nothing typed while the file was being read is
    /// lost. Returns whether the buffer took the file's text: the caller then
    /// runs `after-revert-hook`, which this does not, holding no environment.
    pub(crate) fn store_file_check(&self, check: FileCheck) -> bool {
        let FileCheck {
            buffer,
            path,
            version,
            recorded,
            verdict,
        } = check;
        let mut warning = None;
        let reverted = self.with_buffer_mut(&buffer, |buf| {
            if buf.file_path.as_deref() != Some(path.as_str()) || buf.file_stamp != recorded {
                return false;
            }
            match &verdict {
                Verdict::Unavailable(why) => {
                    let first = buf.data::<FileIssue>(ERROR) != Some(why);
                    buf.put_data(ERROR, why.clone());
                    if first {
                        warning = Some(format!("[WARNING] File unavailable: {path}: {why}"));
                    }
                    return false;
                }
                Verdict::Missing => {
                    buf.put_data(
                        ERROR,
                        FileIssue::from_io(&std::io::Error::from(std::io::ErrorKind::NotFound)),
                    );
                    if recorded.is_some() {
                        buf.stale = true;
                    }
                    return false;
                }
                Verdict::Available => {
                    if buf
                        .data::<FileIssue>(ERROR)
                        .is_none_or(|issue| issue.cause != IoCause::Uncertain)
                    {
                        buf.forget_data(ERROR);
                    }
                    return false;
                }
                _ => {
                    if buf
                        .data::<FileIssue>(ERROR)
                        .is_none_or(|issue| issue.cause != IoCause::Uncertain)
                    {
                        buf.forget_data(ERROR);
                    }
                }
            }
            if buf.version != version || buf.is_modified {
                // It changed while the file was being read: marked, as if it
                // had been modified all along, and not touched.
                buf.stale = true;
                return false;
            }
            match verdict {
                Verdict::Available | Verdict::Unavailable(_) | Verdict::Missing => false,
                Verdict::Flag => {
                    buf.stale = true;
                    false
                }
                Verdict::Adopt {
                    text,
                    coding,
                    eol,
                    stamp,
                } => {
                    buf.reread_text(&text);
                    buf.coding = coding;
                    buf.eol = eol;
                    buf.file_stamp = stamp;
                    true
                }
            }
        });

        if let Some(warning) = warning {
            self.log_diagnostic(&warning);
        }
        if reverted == Some(true) {
            self.log_diagnostic(&format!("[INFO] {buffer} reloaded: {path} changed on disk"));
            self.set_echo_message(&format!("Reverted {buffer}"));
        }
        reverted == Some(true)
    }
}
