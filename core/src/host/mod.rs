//! The machine a file is on, and what can be done to it there: `Host`. This
//! one's operations are in `local.rs` and, for the files the user visits,
//! `disk.rs`; the patterns of ignore files are read in `ignore.rs`, the names
//! of users and groups in `owners.rs`, what is done to a process started in
//! `process.rs`, and a pty is opened in `pty.rs`. Another machine is reached through its agent, on the connection
//! of `remote/`: each operation is a request, answered as this machine's is.
//! A primitive that touches the user's files asks `EditorState::host_of`
//! which host a name is on, and acts through what it answers; nothing here
//! knows the editor.
//!
//! Design: `doc/architettura-editor.typ, <smistamento>`.
pub(crate) mod attributes;
pub mod disk;
pub mod ignore;
pub mod local;
#[cfg(unix)]
mod owners;
pub mod process;
// Without the allow, the compiler would call dead code what only the tests use
// until the editor runs a terminal.
#[allow(dead_code)]
pub mod pty;
// The editor opens connections, but does not use all of one yet: the
// channels of processes, for one. The expectation fails, and is taken away,
// when it does.
#[cfg_attr(not(test), expect(dead_code))]
pub mod remote;
#[cfg(windows)]
mod windows_files;

use crate::buffer::{Eol, FileStamp, coding::Coding};
use crate::text::search::Found;
use crate::wire::{FileKind, Kind, Op, Reader, Status, WireError, Writer};
pub(crate) use disk::{Stat, WriteFailure};
pub(crate) use local::{Refusal, Rules, Walked};
use remote::connection::{Connection, Pending, RemoteError, State};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long a read or a write on another machine waits for each frame of
/// its answer: its bytes take what they take. A question asked on the
/// command thread waits `Connection::timeout` in all; a walk, for as long as
/// it is let.
const REMOTE_TIMEOUT: Duration = Duration::from_secs(2);

/// How often a walk on another machine asks whether to go on waiting.
const SLICE: Duration = Duration::from_millis(50);

/// The machine a file is on.
#[derive(Clone)]
pub(crate) enum Host {
    /// The one the editor runs on.
    Local,
    /// Another, through the connection to its agent: each operation is a
    /// request, and its answer is what `Local` would answer there.
    Remote(Arc<Connection>),
}

/// The same machine: two remote ones are the same through one connection.
impl PartialEq for Host {
    fn eq(&self, other: &Host) -> bool {
        match (self, other) {
            (Host::Local, Host::Local) => true,
            (Host::Remote(one), Host::Remote(other)) => Arc::ptr_eq(one, other),
            _ => false,
        }
    }
}

impl Eq for Host {}

impl std::fmt::Debug for Host {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Host::Local => f.write_str("Local"),
            Host::Remote(_) => f.write_str("Remote"),
        }
    }
}

impl Host {
    /// Whether something is at PATH, a broken symbolic link included.
    pub(crate) fn exists(&self, path: &str) -> bool {
        match self {
            Host::Local => local::exists(path),
            Host::Remote(connection) => holds(connection, path),
        }
    }

    /// Whether PATH is there and, when it is a symbolic link, so is what it
    /// points to.
    pub(crate) fn resolves(&self, path: &str) -> bool {
        match self {
            Host::Local => local::resolves(path),
            Host::Remote(connection) => matches!(status(connection, path), Ok(Some(_))),
        }
    }

    /// Whether PATH is a directory, or a symbolic link to one.
    pub(crate) fn is_dir(&self, path: &str) -> bool {
        match self {
            Host::Local => local::is_dir(path),
            Host::Remote(connection) => matches!(
                status(connection, path),
                Ok(Some(Status {
                    kind: FileKind::Directory,
                    ..
                }))
            ),
        }
    }

    /// How many entries the directory PATH holds.
    pub(crate) fn entry_count(&self, path: &str) -> std::io::Result<usize> {
        match self {
            Host::Local => local::entry_count(path),
            Host::Remote(connection) => Ok(list(connection, path)?.len()),
        }
    }

    /// Deletes what is at PATH; a full directory only when RECURSIVE.
    pub(crate) fn delete(&self, path: &str, recursive: bool) -> std::io::Result<()> {
        match self {
            Host::Local => local::delete(path, recursive),
            Host::Remote(connection) => {
                let reply = ask(connection, Op::Delete, |w| {
                    w.text(path).bool(recursive);
                });
                connection.cache.forget(path);
                Ok(whole(&reply?, |_| Ok(()))?)
            }
        }
    }

    /// Renames FROM to TO, never over something that is there.
    pub(crate) fn rename(&self, from: &str, to: &str) -> Result<(), Refusal> {
        match self {
            Host::Local => local::rename(from, to),
            Host::Remote(connection) => {
                let reply = ask(connection, Op::Rename, |w| {
                    w.text(from).text(to);
                });
                connection.cache.forget(from);
                connection.cache.forget(to);
                moved(reply)
            }
        }
    }

    /// Copies FROM to TO, never over something that is there; a directory
    /// only when RECURSIVE.
    pub(crate) fn copy(&self, from: &str, to: &str, recursive: bool) -> Result<(), Refusal> {
        match self {
            Host::Local => local::copy(from, to, recursive),
            Host::Remote(connection) => {
                let reply = ask(connection, Op::Copy, |w| {
                    w.text(from).text(to).bool(recursive);
                });
                connection.cache.forget(to);
                moved(reply)
            }
        }
    }

    /// Copies the file FROM, here, to TO on THERE, another machine, never over
    /// something that is there: a `Read` on one and a `Write` on the other,
    /// the bytes in pieces both ways. A directory is not copied.
    pub(crate) fn copy_to(&self, from: &str, there: &Host, to: &str) -> Result<(), Refusal> {
        let (bytes, _) = self.read_stable_bytes(from).map_err(Refusal::Failed)?;
        match there.write_checked(to, &bytes, None) {
            Ok(_) => Ok(()),
            Err(WriteFailure::Conflict(_)) => Err(Refusal::Exists),
            Err(WriteFailure::Io(why)) => Err(Refusal::Failed(why)),
            Err(WriteFailure::Uncertain(why)) => Err(Refusal::Failed(std::io::Error::other(why))),
        }
    }

    /// Makes the directory PATH; with PARENTS, the ones above it too, as
    /// `local::make_dir` does.
    pub(crate) fn make_dir(&self, path: &str, parents: bool) -> std::io::Result<()> {
        match self {
            Host::Local => local::make_dir(path, parents),
            Host::Remote(connection) => {
                let reply = ask(connection, Op::MakeDir, |w| {
                    w.text(path).bool(parents);
                });
                // The directories made above it too, with PARENTS.
                let mut made = Some(path);
                while let Some(path) = made.filter(|path| !path.is_empty()) {
                    connection.cache.forget(path);
                    made = parents
                        .then(|| path.rsplit_once('/').map(|(above, _)| above))
                        .flatten();
                }
                Ok(whole(&reply?, |_| Ok(()))?)
            }
        }
    }

    /// Whether this host and OTHER are one machine: the same host, or two
    /// connections that `ssh -G` named the same.
    pub(crate) fn same_machine(&self, other: &Host) -> bool {
        self == other
            || matches!((self, other), (Host::Remote(one), Host::Remote(other))
                if one.machine().is_some_and(|machine| other.machine() == Some(machine)))
    }

    /// The files under ROOT, as `local::walk_files` collects them.
    pub(crate) fn walk_files(
        &self,
        root: &str,
        prune: &std::collections::HashSet<String>,
        suffixes: &[String],
        limit: usize,
        keep_going: &dyn Fn() -> bool,
    ) -> (Vec<String>, bool) {
        match self {
            Host::Local => local::walk_files(
                std::path::Path::new(root),
                prune,
                suffixes,
                limit,
                keep_going,
            ),
            Host::Remote(connection) => {
                let mut found = Vec::new();
                let walked = send(connection, Op::Walk, |w| {
                    w.path(Path::new(root));
                    texts(w, prune);
                    texts(w, suffixes);
                    w.u64(limit as u64);
                })
                .and_then(|pending| {
                    receive(pending, Patience::Unbounded, keep_going, &mut |body| {
                        read_texts(body, |name| found.push(name))
                    })
                });
                let stopped = match walked {
                    Ok(Some(reply)) => whole(&reply, |r| r.bool()).unwrap_or(true),
                    _ => true,
                };
                (found, stopped)
            }
        }
    }

    /// The files under ROOT that RULES keep, and how the walk ended, as
    /// `local::walk` finds them.
    pub(crate) fn index(
        &self,
        root: &str,
        rules: &Rules,
        keep_going: &dyn Fn() -> bool,
        show: &mut dyn FnMut(&[Arc<str>]),
    ) -> (Vec<Arc<str>>, Walked) {
        match self {
            Host::Local => local::walk(std::path::Path::new(root), rules, keep_going, show),
            Host::Remote(connection) => {
                let mut found = Vec::new();
                let walked = send(connection, Op::Index, |w| {
                    w.path(Path::new(root));
                    texts(w, &rules.exclude);
                    texts(w, &rules.ignore_files);
                    w.u64(rules.limit as u64);
                })
                .and_then(|pending| {
                    receive(pending, Patience::Unbounded, keep_going, &mut |body| {
                        let mut batch: Vec<Arc<str>> = Vec::new();
                        read_texts(body, |name| batch.push(name.into()))?;
                        show(&batch);
                        found.extend(batch);
                        Ok(())
                    })
                });
                let ended = [
                    Walked::Complete,
                    Walked::Truncated,
                    Walked::Stopped,
                    Walked::NotADirectory,
                ];
                let walked = match walked {
                    Ok(Some(reply)) => whole(&reply, |r| r.u8())
                        .ok()
                        .and_then(|code| ended.get(usize::from(code)).copied()),
                    _ => None,
                };
                found.sort();
                (found, walked.unwrap_or(Walked::Stopped))
            }
        }
    }

    /// Whether something is at PATH, a broken symbolic link included: what a
    /// climb asks of each directory.
    pub(crate) fn holds(&self, path: &std::path::Path) -> bool {
        match self {
            Host::Local => local::holds(path),
            Host::Remote(connection) => holds(connection, &path.to_string_lossy()),
        }
    }

    /// The contents of the file at PATH, decoded.
    pub(crate) fn read_to_string(&self, path: &str) -> std::io::Result<String> {
        match self {
            Host::Local => local::read_to_string(path),
            Host::Remote(connection) => {
                let (bytes, _) = read(connection, path)?;
                Ok(crate::buffer::coding::decode(&bytes).0)
            }
        }
    }

    /// The text of the file at PATH to search, as `local::file_text` reads
    /// it; `None` for one that cannot be read or looks binary.
    pub(crate) fn file_text(&self, path: &str) -> Option<String> {
        match self {
            Host::Local => local::file_text(std::path::Path::new(path)),
            Host::Remote(connection) => {
                let (bytes, _) = read(connection, path).ok()?;
                if crate::buffer::coding::looks_binary(&bytes) {
                    return None;
                }
                Some(crate::buffer::coding::decode(&bytes).0)
            }
        }
    }

    /// What is at PATH, as `disk::stat` finds it.
    pub(crate) fn stat(&self, path: &str) -> std::io::Result<Option<Stat>> {
        match self {
            Host::Local => disk::stat(path),
            Host::Remote(connection) => Ok(status(connection, path)?.map(|found| Stat {
                stamp: FileStamp {
                    modified: found.modified,
                    len: found.len,
                },
                is_dir: found.kind == FileKind::Directory,
            })),
        }
    }

    /// The stamp of the file at PATH, `None` when there is none.
    pub(crate) fn try_stamp(&self, path: &str) -> std::io::Result<Option<FileStamp>> {
        match self {
            Host::Local => disk::try_stamp(path),
            Host::Remote(_) => Ok(self.stat(path)?.map(|found| found.stamp)),
        }
    }

    /// The bytes of the file at PATH and its stamp, as
    /// `disk::read_stable_bytes` reads them.
    pub(crate) fn read_stable_bytes(&self, path: &str) -> std::io::Result<(Vec<u8>, FileStamp)> {
        match self {
            Host::Local => disk::read_stable_bytes(path),
            Host::Remote(connection) => read(connection, path),
        }
    }

    /// The file at PATH as text, its coding, how its lines end and its stamp:
    /// the bytes read there, decoded here.
    pub(crate) fn read_stable(
        &self,
        path: &str,
    ) -> std::io::Result<(String, Coding, Eol, FileStamp)> {
        let (bytes, stamp) = self.read_stable_bytes(path)?;
        let (text, coding, eol) = crate::buffer::coding::decode(&bytes);
        Ok((text, coding, eol, stamp))
    }

    /// Writes CONTENTS over the file at PATH, as `disk::write_checked` does,
    /// if its stamp is still EXPECTED.
    pub(crate) fn write_checked(
        &self,
        path: &str,
        contents: &[u8],
        expected: Option<FileStamp>,
    ) -> Result<FileStamp, WriteFailure> {
        match self {
            Host::Local => disk::write_checked(path, contents, expected),
            Host::Remote(connection) => {
                let written = write(connection, path, contents, expected);
                connection.cache.forget(path);
                written
            }
        }
    }

    /// The names in DIRECTORY, as `local::directory_entries_ordered` lists
    /// them.
    pub(crate) fn list_dir(
        &self,
        directory: &str,
        dirs_first: bool,
    ) -> std::io::Result<Vec<String>> {
        match self {
            Host::Local => local::directory_entries_ordered(directory, dirs_first),
            Host::Remote(connection) => {
                let mut names: Vec<(bool, String)> = list(connection, directory)?
                    .into_iter()
                    .map(|(mut name, found)| {
                        let is_dir = found.kind == FileKind::Directory;
                        if is_dir {
                            name.push('/');
                        }
                        (dirs_first && !is_dir, name)
                    })
                    .collect();
                names.sort();
                Ok(names.into_iter().map(|(_, name)| name).collect())
            }
        }
    }

    /// The paths PREFIX, read in BASE, can be completed to, as
    /// `local::file_completions` finds them, a host after `/ssh:` among
    /// HOSTS.
    pub(crate) fn file_completions(
        &self,
        prefix: &str,
        base: &str,
        hosts: impl FnOnce() -> Vec<String>,
    ) -> Vec<String> {
        match self {
            Host::Local => local::file_completions(prefix, base, hosts),
            Host::Remote(_) => local::completions_in(prefix, base, |directory| {
                let there =
                    crate::paths::split_remote(directory).map_or(directory, |(_, path)| path);
                self.list_dir(there, false)
            }),
        }
    }
}

/// PATH on CONNECTION's machine, `~` and a path that is not absolute read
/// from the home its agent said, as `files::at_home` reads a name: what the
/// questions ask, and keep, `/ssh:dev:` the home itself. As it is before the
/// hello.
fn from_home(connection: &Connection, path: &str) -> String {
    match connection.hello() {
        Some(hello) if !path.starts_with('/') => {
            let rest = path
                .strip_prefix('~')
                .filter(|rest| rest.is_empty() || rest.starts_with('/'))
                .unwrap_or(path);
            let home = hello.home.to_string_lossy();
            format!(
                "{}/{}",
                home.trim_end_matches('/'),
                rest.trim_start_matches('/')
            )
        }
        _ => path.to_string(),
    }
}

/// How long an answer is waited for.
#[derive(Clone, Copy)]
enum Patience {
    /// Each frame at most this long: a read, a write.
    Frame(Duration),
    /// The whole answer by then: a question asked on the command thread.
    Until(Instant),
    /// For as long as KEEP_GOING says: a walk.
    Unbounded,
}

/// Sends OP on CONNECTION, its arguments written by ARGUMENTS; on a
/// connection that does not respond, fails at once and sends nothing.
fn send(
    connection: &Connection,
    op: Op,
    arguments: impl FnOnce(&mut Writer),
) -> Result<Pending, RemoteError> {
    if connection.state() == State::Unresponsive {
        return Err(RemoteError::Unresponsive);
    }
    connection.request(op, arguments)
}

/// Sends OP on CONNECTION as a question asked on the command thread: on a
/// connection that has not said hello, or does not respond, fails at once
/// and sends nothing. The command thread waits for no connection to open.
fn question(
    connection: &Connection,
    op: Op,
    arguments: impl FnOnce(&mut Writer),
) -> Result<Pending, RemoteError> {
    if connection.state() == State::Connecting {
        return Err(RemoteError::Connecting);
    }
    send(connection, op, arguments)
}

/// Waits for the answer to PENDING, as PATIENCE says, and returns its reply;
/// its `Part`s are handed to PART as they come. A frame, or an answer, that
/// comes too late is `TimedOut`; an unbounded wait goes on until KEEP_GOING
/// says no, asked every `SLICE`, and is then `None`, the request cancelled.
fn receive(
    mut pending: Pending,
    patience: Patience,
    keep_going: &dyn Fn() -> bool,
    part: &mut dyn FnMut(&[u8]) -> Result<(), WireError>,
) -> Result<Option<Vec<u8>>, RemoteError> {
    loop {
        if !keep_going() {
            return Ok(None);
        }
        let deadline = match patience {
            Patience::Frame(timeout) => Instant::now() + timeout,
            Patience::Until(deadline) => deadline,
            Patience::Unbounded => Instant::now() + SLICE,
        };
        match pending.next(deadline) {
            Ok(frame) if frame.kind == Kind::Reply => return Ok(Some(frame.body)),
            Ok(frame) => part(&frame.body).map_err(invalid)?,
            Err(RemoteError::TimedOut) if matches!(patience, Patience::Unbounded) => {}
            Err(why) => return Err(why),
        }
    }
}

/// Asks CONNECTION for OP, whose answer has no `Part`s, as a question asked
/// on the command thread, and returns its reply.
fn ask(
    connection: &Connection,
    op: Op,
    arguments: impl FnOnce(&mut Writer),
) -> Result<Vec<u8>, RemoteError> {
    let deadline = Instant::now() + connection.timeout();
    let pending = question(connection, op, arguments)?;
    let reply = receive(pending, Patience::Until(deadline), &|| true, &mut no_parts)?;
    Ok(reply.unwrap_or_default())
}

/// What an answer that has no `Part`s does with one.
fn no_parts(_: &[u8]) -> Result<(), WireError> {
    Err(WireError::Invalid("a part of an answer that has none"))
}

/// Reads BODY with READ, which must read it whole.
fn whole<T>(
    body: &[u8],
    read: impl FnOnce(&mut Reader) -> Result<T, WireError>,
) -> Result<T, RemoteError> {
    let mut r = Reader::new(body);
    let value = read(&mut r).map_err(invalid)?;
    r.finish().map_err(invalid)?;
    Ok(value)
}

fn invalid(why: WireError) -> RemoteError {
    RemoteError::Invalid(why.to_string())
}

/// Writes TEXTS: how many, and each.
fn texts<'t>(
    w: &mut Writer,
    texts: impl IntoIterator<Item = &'t String, IntoIter: ExactSizeIterator>,
) {
    let texts = texts.into_iter();
    w.count(texts.len());
    for text in texts {
        w.text(text);
    }
}

/// Hands each text of BODY, a `Part` of names, to EACH.
fn read_texts(body: &[u8], mut each: impl FnMut(String)) -> Result<(), WireError> {
    let mut r = Reader::new(body);
    while r.remaining() > 0 {
        each(r.text()?);
    }
    Ok(())
}

/// What is at PATH on CONNECTION's machine, a symbolic link followed: a
/// `Stat`, or what the connection keeps of one.
fn status(connection: &Connection, path: &str) -> std::io::Result<Option<Status>> {
    let path = &from_home(connection, path);
    if let Some(kept) = connection.cache.status(path) {
        return Ok(kept);
    }
    let reply = ask(connection, Op::Stat, |w| {
        w.path(Path::new(path));
    })?;
    let found = whole(&reply, Status::read_found)??;
    connection.cache.keep_status(path, found);
    Ok(found)
}

/// Whether something is at PATH on CONNECTION's machine, a link that points
/// nowhere included, which a `Stat` would follow: a `Locate` of its name
/// from its directory, which answers that directory when it holds it,
/// unless what the connection keeps says.
fn holds(connection: &Connection, path: &str) -> bool {
    let path = &from_home(connection, path);
    if let Some(kept) = connection.cache.holds(path) {
        return kept;
    }
    let Some((directory, name)) = path.rsplit_once('/').filter(|(_, name)| !name.is_empty()) else {
        return matches!(status(connection, path), Ok(Some(_)));
    };
    let directory = if directory.is_empty() { "/" } else { directory };
    let reply = ask(connection, Op::Locate, |w| {
        w.path(Path::new(directory)).count(1).text(name).bool(false);
    });
    let found = reply.and_then(|reply| {
        whole(&reply, |r| {
            Ok(if r.bool()? { Some(r.path()?) } else { None })
        })
    });
    matches!(found, Ok(Some(found)) if found == Path::new(directory))
}

/// The nearest directory on CONNECTION's machine, from START upwards and
/// START included, that holds one of NAMES, or the highest when TOPMOST: one
/// `Locate`, the whole climb in one round, where a question for each
/// directory and each name would be a round apiece. `None` when KEEP_GOING
/// said no first, or no answer came.
pub(crate) fn locate(
    connection: &Connection,
    start: &str,
    names: &[String],
    topmost: bool,
    keep_going: &dyn Fn() -> bool,
) -> Option<Option<String>> {
    let start = from_home(connection, start);
    let reply = question(connection, Op::Locate, |w| {
        w.path(Path::new(&start));
        texts(w, names);
        w.bool(topmost);
    })
    .and_then(|pending| receive(pending, Patience::Unbounded, keep_going, &mut no_parts))
    .ok()??;
    whole(&reply, |r| {
        Ok(if r.bool()? {
            Some(r.path()?.to_string_lossy().into_owned())
        } else {
            None
        })
    })
    .ok()
}

/// A search of the files under a directory of another machine, as its agent
/// is asked for one: PATTERN, a regexp when REGEXP, folding case when FOLD,
/// in the files under ROOT that a walk with PRUNE finds, at most FILES of
/// them; at most MATCHES found.
pub(crate) struct Grep<'a> {
    pub(crate) root: &'a str,
    pub(crate) pattern: &'a str,
    pub(crate) regexp: bool,
    pub(crate) fold: bool,
    pub(crate) prune: &'a std::collections::HashSet<String>,
    pub(crate) files: usize,
    pub(crate) matches: usize,
}

/// Searches CONNECTION's machine as GREP says, with one `Grep`: only the
/// lines found cross the network, handed to FOUND a `Part` at a time as they
/// come, each with the path of its file relative to the root. Returns whether
/// the search stopped early: at a limit, because KEEP_GOING said no, or
/// because the answer did not come whole.
pub(crate) fn grep(
    connection: &Connection,
    grep: &Grep,
    keep_going: &dyn Fn() -> bool,
    found: &mut dyn FnMut(Vec<(String, Found)>),
) -> bool {
    let root = from_home(connection, grep.root);
    let searched = send(connection, Op::Grep, |w| {
        w.path(Path::new(&root))
            .text(grep.pattern)
            .bool(grep.regexp)
            .bool(grep.fold);
        texts(w, grep.prune);
        w.u64(grep.files as u64).u64(grep.matches as u64);
    })
    .and_then(|pending| {
        receive(pending, Patience::Unbounded, keep_going, &mut |body| {
            found(read_found(body)?);
            Ok(())
        })
    });
    match searched {
        Ok(Some(reply)) => whole(&reply, |r| r.bool()).unwrap_or(true),
        _ => true,
    }
}

/// The matches in BODY, a `Part` of the answer to a `Grep`, each with the
/// path of its file.
fn read_found(body: &[u8]) -> Result<Vec<(String, Found)>, WireError> {
    let mut r = Reader::new(body);
    let mut found = Vec::new();
    while r.remaining() > 0 {
        let relative = r.text()?;
        let start = r.u64()? as usize;
        let end = r.u64()? as usize;
        let line = r.u64()? as usize;
        let column = r.u64()? as usize;
        let line_text = r.text()?;
        let groups = (0..r.count()?)
            .map(|_| Ok(if r.bool()? { Some(r.text()?) } else { None }))
            .collect::<Result<_, WireError>>()?;
        found.push((
            relative,
            Found {
                start,
                end,
                line,
                column,
                line_text,
                groups,
            },
        ));
    }
    Ok(found)
}

/// The names in DIRECTORY on CONNECTION's machine, each with what it is, a
/// symbolic link not followed: a `List`, or what the connection keeps of
/// one.
fn list(connection: &Connection, directory: &str) -> std::io::Result<Vec<(String, Status)>> {
    let directory = &from_home(connection, directory);
    if let Some(kept) = connection.cache.list(directory) {
        return Ok(kept);
    }
    let entries = read_list(connection, directory, false)?;
    connection.cache.keep_list(directory, &entries);
    Ok(entries)
}

/// An explicit inspection needs a fresh listing and exact names. Completion
/// can still display lossy names on platforms with non-UTF-8 paths.
fn read_list(
    connection: &Connection,
    directory: &str,
    exact: bool,
) -> std::io::Result<Vec<(String, Status)>> {
    let mut entries = Vec::new();
    let deadline = Instant::now() + connection.timeout();
    let pending = question(connection, Op::List, |w| {
        w.path(Path::new(directory));
    })?;
    let reply = receive(pending, Patience::Until(deadline), &|| true, &mut |body| {
        let mut r = Reader::new(body);
        while r.remaining() > 0 {
            let name = if exact {
                r.text()?
            } else {
                r.path()?.to_string_lossy().into_owned()
            };
            entries.push((name, Status::read(&mut r)?));
        }
        Ok(())
    })?;
    whole(&reply.unwrap_or_default(), |_| Ok(()))?;
    Ok(entries)
}

/// The bytes of the file at PATH on CONNECTION's machine, and the stamp of
/// the file read: a `Read`, whose first `Part` is the stamp.
fn read(connection: &Connection, path: &str) -> std::io::Result<(Vec<u8>, FileStamp)> {
    let (mut stamp, mut bytes) = (None, Vec::new());
    let pending = send(connection, Op::Read, |w| {
        w.path(Path::new(path)).u64(u64::MAX);
    })?;
    let patience = Patience::Frame(REMOTE_TIMEOUT);
    let reply = receive(pending, patience, &|| true, &mut |body| {
        if stamp.is_some() {
            bytes.extend_from_slice(body);
            return Ok(());
        }
        let mut r = Reader::new(body);
        let (len, modified) = r.stamp()?;
        r.finish()?;
        stamp = Some(FileStamp { modified, len });
        Ok(())
    })?;
    whole(&reply.unwrap_or_default(), |_| Ok(()))?;
    let stamp = stamp.ok_or_else(|| invalid(WireError::Invalid("a read without its stamp")))?;
    Ok((bytes, stamp))
}

/// Writes CONTENTS over the file at PATH on CONNECTION's machine, if its
/// stamp is still EXPECTED: a `Write`, its bytes in `Part`s. Once it is sent,
/// only the agent's `Fail` says that nothing was written: a connection that
/// ends, or an answer that does not come, leaves the file `Uncertain`.
fn write(
    connection: &Connection,
    path: &str,
    contents: &[u8],
    expected: Option<FileStamp>,
) -> Result<FileStamp, WriteFailure> {
    let failed = |why: RemoteError| WriteFailure::Io(why.into());
    let unknown = |why: RemoteError| match why {
        RemoteError::Failed(_) => failed(why),
        why => WriteFailure::Uncertain(format!("{why}: the file may or may not have been written")),
    };
    let pending = send(connection, Op::Write, |w| {
        w.path(Path::new(path)).bool(expected.is_some());
        if let Some(expected) = expected {
            w.stamp(expected.len, expected.modified);
        }
        w.u64(contents.len() as u64);
    })
    .map_err(failed)?;
    connection
        .part(pending.number(), contents)
        .map_err(unknown)?;
    let reply = receive(
        pending,
        Patience::Frame(REMOTE_TIMEOUT),
        &|| true,
        &mut no_parts,
    )
    .map_err(unknown)?
    .unwrap_or_default();
    let stamp = |r: &mut Reader| -> Result<FileStamp, WireError> {
        let (len, modified) = r.stamp()?;
        Ok(FileStamp { modified, len })
    };
    whole(&reply, |r| {
        Ok(match r.u8()? {
            0 => Ok(stamp(r)?),
            1 => Err(WriteFailure::Conflict(if r.bool()? {
                Some(stamp(r)?)
            } else {
                None
            })),
            2 => Err(WriteFailure::Uncertain(r.text()?)),
            _ => {
                return Err(WireError::Invalid(
                    "a write neither done, refused nor uncertain",
                ));
            }
        })
    })
    .map_err(unknown)?
}

/// What a `Rename` or a `Copy` answered: done, or why not.
fn moved(reply: Result<Vec<u8>, RemoteError>) -> Result<(), Refusal> {
    let code = reply.and_then(|reply| whole(&reply, |r| r.u8()));
    match code.map_err(|why| Refusal::Failed(why.into()))? {
        0 => Ok(()),
        1 => Err(Refusal::Exists),
        2 => Err(Refusal::Directory),
        3 => Err(Refusal::IntoItself),
        _ => Err(Refusal::Failed(
            invalid(WireError::Invalid("a refusal the protocol does not have")).into(),
        )),
    }
}
