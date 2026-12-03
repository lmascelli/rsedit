//! The operations on the disk, each run by one of four threads, so that a
//! disk that does not answer stops a thread and not the agent: `Stat`,
//! `StatMany`, `Read`, `Write`, `List`, `Delete`, `Rename`, `Copy`,
//! `MakeDir`, `Locate`, `Walk`, `Index`, `Grep`, done with `host::local`.
//!
//! Design: `doc/architettura-editor.typ, <remoto-agente>`.
use super::writer::{PIECE, Queues};
use crate::buffer::FileStamp;
use crate::host::local::{Refusal, Rules, Walked};
use crate::host::{WriteFailure, disk, local};
use crate::text::search::Pattern;
use crate::wire::{Failure, Found, Frame, Kind, MAX_FRAME, Status, Writer};
use std::collections::HashSet;
use std::io::{self, ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How many threads do what touches the disk.
const THREADS: usize = 4;

/// The most names in a `Part` of a walk, and the longest a search goes
/// without sending what it found: those of `local::walk`'s batches.
const NAMES: usize = 512;
const EVERY: Duration = Duration::from_millis(20);

type Job = Box<dyn FnOnce() + Send>;

/// The threads that touch the disk. They end when the pool goes, each after
/// the job it is doing.
pub(super) struct Pool {
    jobs: Sender<Job>,
}

impl Pool {
    /// Starts the threads, waiting for jobs.
    pub(super) fn start() -> io::Result<Pool> {
        let (jobs, waiting) = mpsc::channel::<Job>();
        let waiting = Arc::new(Mutex::new(waiting));
        for n in 0..THREADS {
            let waiting = Arc::clone(&waiting);
            std::thread::Builder::new()
                .name(format!("agent-disk-{n}"))
                .spawn(move || {
                    loop {
                        let job = waiting
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner())
                            .recv();
                        match job {
                            Ok(job) => job(),
                            Err(_) => return,
                        }
                    }
                })?;
        }
        Ok(Pool { jobs })
    }

    /// Has JOB done by the first thread free.
    pub(super) fn run(&self, job: impl FnOnce() + Send + 'static) {
        let _ = self.jobs.send(Box::new(job));
    }
}

/// Returns the reply NUMBER, with BODY; one too long for a frame becomes the
/// failure it is.
pub(super) fn reply(number: u32, body: Vec<u8>) -> Frame<Kind> {
    if body.len() > MAX_FRAME {
        return failed(
            number,
            &Failure {
                kind: ErrorKind::InvalidInput,
                code: None,
                message: format!(
                    "an answer of {} bytes, over the {MAX_FRAME} a frame holds",
                    body.len()
                ),
            },
        );
    }
    Frame {
        kind: Kind::Reply,
        number,
        body,
    }
}

/// Returns the frame that says why the request NUMBER failed.
pub(super) fn failed(number: u32, failure: &Failure) -> Frame<Kind> {
    let mut w = Writer::new();
    w.failure(failure);
    Frame {
        kind: Kind::Fail,
        number,
        body: w.into_bytes(),
    }
}

/// Returns what is at PATH, as a `Stat` answers it.
fn found(path: &Path) -> Found {
    local::status(path).map_err(|why| Failure::from(&why))
}

/// Returns the answer to a `Stat` of PATH.
pub(super) fn stat(path: &Path) -> Vec<u8> {
    let mut w = Writer::new();
    Status::write_found(&found(path), &mut w);
    w.into_bytes()
}

/// Returns the answer to a `StatMany` of PATHS: how many, and what is at
/// each, in order.
pub(super) fn stat_many(paths: &[PathBuf]) -> Vec<u8> {
    let mut w = Writer::new();
    w.count(paths.len());
    for path in paths {
        Status::write_found(&found(path), &mut w);
    }
    w.into_bytes()
}

/// Answers the `Read` NUMBER of PATH in the bulk lane: a `Part` with the
/// stamp of the file opened, `Part`s of its bytes, an empty `Reply`; or a
/// `Fail`, for a file longer than LIMIT too.
pub(super) fn read(queues: &Queues, number: u32, path: &Path, limit: u64) {
    if let Err(why) = read_in_parts(queues, number, path, limit) {
        queues.send_bulk(failed(number, &why));
    }
}

fn read_in_parts(queues: &Queues, number: u32, path: &Path, limit: u64) -> Result<(), Failure> {
    let failure = |why: io::Error| Failure::from(&why);
    let (mut file, stamp) = disk::open(path).map_err(failure)?;
    if stamp.len > limit {
        return Err(Failure {
            kind: ErrorKind::FileTooLarge,
            code: None,
            message: format!("{} bytes, over the {limit} asked for", stamp.len),
        });
    }
    let mut w = Writer::new();
    w.stamp(stamp.len, stamp.modified);
    if !queues.send_bulk(part(number, w.into_bytes())) {
        return Ok(());
    }
    let mut left = stamp.len;
    while left > 0 {
        let want = left.min(PIECE as u64);
        let mut piece = Vec::with_capacity(want as usize);
        (&mut file)
            .take(want)
            .read_to_end(&mut piece)
            .map_err(failure)?;
        if piece.is_empty() {
            break;
        }
        left -= piece.len() as u64;
        if !queues.send_bulk(part(number, piece)) {
            return Ok(());
        }
    }
    if disk::stamp_of(&file).map_err(failure)? != stamp {
        return Err(Failure {
            kind: ErrorKind::WouldBlock,
            code: None,
            message: "file changed while being read; try again".into(),
        });
    }
    queues.send_bulk(reply(number, Vec::new()));
    Ok(())
}

/// Answers the `List` NUMBER of DIRECTORY in the bulk lane: `Part`s of about
/// `PIECE` bytes, each names and their status up to its end, then an empty
/// `Reply`; or a `Fail`.
pub(super) fn list(queues: &Queues, number: u32, directory: &Path) {
    let entries = match local::list(directory) {
        Ok(entries) => entries,
        Err(why) => {
            queues.send_bulk(failed(number, &Failure::from(&why)));
            return;
        }
    };
    let mut body = Vec::new();
    for (name, status) in entries {
        let mut w = Writer::new();
        w.path(Path::new(&name));
        status.write(&mut w);
        body.extend(w.into_bytes());
        if body.len() >= PIECE && !queues.send_bulk(part(number, std::mem::take(&mut body))) {
            return;
        }
    }
    if !body.is_empty() && !queues.send_bulk(part(number, body)) {
        return;
    }
    queues.send_bulk(reply(number, Vec::new()));
}

/// Returns the answer to a `Write` of CONTENTS over PATH, if its stamp is
/// still EXPECTED: a `u8`, 0 and the new stamp, 1 and the stamp found -- a
/// `bool`, and the stamp if there is a file --, 2 and why the outcome is
/// uncertain. An error is the request's failure.
pub(super) fn write(
    path: &Path,
    contents: &[u8],
    expected: Option<FileStamp>,
) -> Result<Vec<u8>, Failure> {
    let mut w = Writer::new();
    match disk::write_checked(path, contents, expected) {
        Ok(stamp) => {
            w.u8(0).stamp(stamp.len, stamp.modified);
        }
        Err(WriteFailure::Conflict(found)) => {
            w.u8(1).bool(found.is_some());
            if let Some(found) = found {
                w.stamp(found.len, found.modified);
            }
        }
        Err(WriteFailure::Uncertain(why)) => {
            w.u8(2).text(&why);
        }
        Err(WriteFailure::Io(why)) => return Err(Failure::from(&why)),
    }
    Ok(w.into_bytes())
}

fn part(number: u32, body: Vec<u8>) -> Frame<Kind> {
    Frame {
        kind: Kind::Part,
        number,
        body,
    }
}

/// Returns the frame that answers the request NUMBER with ANSWER: a `Reply`
/// with its content, or the `Fail` of its failure.
pub(super) fn answer(number: u32, answer: Result<Vec<u8>, Failure>) -> Frame<Kind> {
    match answer {
        Ok(body) => reply(number, body),
        Err(why) => failed(number, &why),
    }
}

/// Returns the answer to a `Delete` of PATH: nothing. An error is the
/// request's failure.
pub(super) fn delete(path: &str, recursive: bool) -> Result<Vec<u8>, Failure> {
    local::delete(path, recursive).map_err(|why| Failure::from(&why))?;
    Ok(Vec::new())
}

/// Returns the answer to a `MakeDir` of PATH: nothing. An error is the
/// request's failure.
pub(super) fn make_dir(path: &str, parents: bool) -> Result<Vec<u8>, Failure> {
    local::make_dir(path, parents).map_err(|why| Failure::from(&why))?;
    Ok(Vec::new())
}

/// Returns the answer to a `Rename` or a `Copy` that ended with DONE: a
/// `u8`, 0 when it happened, 1 when the destination is there already, 2 when
/// the source is a directory and the copy is not recursive, 3 when the
/// destination is inside the source. An error of the disk is the request's
/// failure.
pub(super) fn moved(done: Result<(), Refusal>) -> Result<Vec<u8>, Failure> {
    let code = match done {
        Ok(()) => 0,
        Err(Refusal::Exists) => 1,
        Err(Refusal::Directory) => 2,
        Err(Refusal::IntoItself) => 3,
        Err(Refusal::Failed(why)) => return Err(Failure::from(&why)),
    };
    Ok(vec![code])
}

/// Returns the answer to a `Locate` from START: the nearest directory, START
/// included, that holds one of NAMES, or the highest when TOPMOST -- a
/// `bool`, and the directory if there is one. The climb is by name, the one
/// the editor makes with `local::holds`: the answer is a prefix of START.
pub(super) fn locate(start: &Path, names: &[String], topmost: bool) -> Vec<u8> {
    let mut found = None;
    for directory in start.ancestors() {
        if names.iter().any(|name| local::holds(&directory.join(name))) {
            found = Some(directory);
            if !topmost {
                break;
            }
        }
    }
    let mut w = Writer::new();
    w.bool(found.is_some());
    if let Some(directory) = found {
        w.path(directory);
    }
    w.into_bytes()
}

/// The `Part`s of a long answer in the bulk lane, as they fill: one goes at
/// `PIECE` bytes, or when whoever fills them says.
struct Parts<'a> {
    queues: &'a Queues,
    number: u32,
    body: Vec<u8>,
    sent: Instant,
}

impl<'a> Parts<'a> {
    fn new(queues: &'a Queues, number: u32) -> Self {
        Parts {
            queues,
            number,
            body: Vec::new(),
            sent: Instant::now(),
        }
    }

    /// Adds ENTRY, sending the `Part` once it is full. Returns `false` once
    /// nothing more is written.
    fn add(&mut self, entry: Vec<u8>) -> bool {
        self.body.extend(entry);
        self.body.len() < PIECE || self.send()
    }

    /// Sends what was added since the last `Part`, if anything. Returns
    /// `false` once nothing more is written.
    fn send(&mut self) -> bool {
        self.sent = Instant::now();
        let body = std::mem::take(&mut self.body);
        body.is_empty() || self.queues.send_bulk(part(self.number, body))
    }

    /// Adds NAMES, each a text, and sends them. Returns `false` once nothing
    /// more is written.
    fn names<'n>(&mut self, names: impl IntoIterator<Item = &'n str>) -> bool {
        names.into_iter().all(|name| {
            let mut w = Writer::new();
            w.text(name);
            self.add(w.into_bytes())
        }) && self.send()
    }
}

/// A `Walk`: the arguments of `local::walk_files`.
pub(super) struct Walk {
    pub(super) root: PathBuf,
    pub(super) prune: HashSet<String>,
    pub(super) suffixes: Vec<String>,
    pub(super) limit: usize,
}

/// Answers the `Walk` NUMBER in the bulk lane, once `local::walk_files` is
/// done: `Part`s of at most `NAMES` paths relative to the root, each a text;
/// then a `Reply` with a `bool`, whether the walk stopped early, at its limit
/// or at the directory after STOP was raised.
pub(super) fn walk(queues: &Queues, number: u32, walk: &Walk, stop: &AtomicBool) {
    let keep_going = || !stop.load(Ordering::Relaxed);
    let (found, stopped) = local::walk_files(
        &walk.root,
        &walk.prune,
        &walk.suffixes,
        walk.limit,
        &keep_going,
    );
    let mut parts = Parts::new(queues, number);
    for names in found.chunks(NAMES) {
        if !parts.names(names.iter().map(String::as_str)) {
            return;
        }
    }
    let mut w = Writer::new();
    w.bool(stopped);
    queues.send_bulk(reply(number, w.into_bytes()));
}

/// Answers the `Index` NUMBER of ROOT, the files RULES keep, in the bulk
/// lane: each batch `local::walk` shows, `NAMES` names or what `EVERY`
/// found, in `Part`s of texts, paths relative to ROOT written with `/`; then
/// a `Reply` with how the walk ended, a `u8`: 0 complete, 1 at its limit, 2
/// stopped at the directory after STOP was raised, 3 ROOT not a directory.
pub(super) fn index(queues: &Queues, number: u32, root: &Path, rules: &Rules, stop: &AtomicBool) {
    let keep_going = || !stop.load(Ordering::Relaxed);
    let mut parts = Parts::new(queues, number);
    let mut open = true;
    let mut show = |names: &[Arc<str>]| {
        open = open && parts.names(names.iter().map(|name| &**name));
        if !open {
            stop.store(true, Ordering::Relaxed);
        }
    };
    let (_, walked) = local::walk(root, rules, &keep_going, &mut show);
    if !open {
        return;
    }
    let code = match walked {
        Walked::Complete => 0,
        Walked::Truncated => 1,
        Walked::Stopped => 2,
        Walked::NotADirectory => 3,
    };
    queues.send_bulk(reply(number, vec![code]));
}

/// A `Grep`: PATTERN, a regexp when REGEXP, folding case when FOLD, looked
/// for in the files under ROOT that `local::walk_files` finds, with PRUNE
/// and at most FILES of them; at most MATCHES found.
pub(super) struct Grep {
    pub(super) root: PathBuf,
    pub(super) pattern: String,
    pub(super) regexp: bool,
    pub(super) fold: bool,
    pub(super) prune: HashSet<String>,
    pub(super) files: usize,
    pub(super) matches: usize,
}

/// Answers the `Grep` NUMBER in the bulk lane, the files read in the order
/// of the walk as the editor reads them: `Part`s of about `PIECE` bytes, or
/// what `EVERY` found, each matches up to its end -- the file's path
/// relative to the root, a text; where the match starts and ends in the
/// whole text, its line from 1 and its column from 0, in characters, `u64`s;
/// the line, a text; how many groups, and each a `bool` and what it caught.
/// Then a `Reply` with a `bool`, whether the search stopped early: at a
/// limit, or at the directory or the file after STOP was raised. A file that
/// cannot be read or looks binary is skipped; a pattern that does not
/// compile is a `Fail`.
pub(super) fn grep(queues: &Queues, number: u32, grep: &Grep, stop: &AtomicBool) {
    let pattern = match Pattern::new(&grep.pattern, grep.regexp, grep.fold) {
        Ok(pattern) => pattern,
        Err(why) => {
            let why = Failure {
                kind: ErrorKind::InvalidInput,
                code: None,
                message: why,
            };
            queues.send_bulk(failed(number, &why));
            return;
        }
    };
    let keep_going = || !stop.load(Ordering::Relaxed);
    let (paths, mut stopped) =
        local::walk_files(&grep.root, &grep.prune, &[], grep.files, &keep_going);
    let mut parts = Parts::new(queues, number);
    let mut found = 0;
    for relative in paths {
        if !keep_going() || found >= grep.matches {
            stopped = true;
            break;
        }
        let Some(text) = local::file_text(&grep.root.join(&relative)) else {
            continue;
        };
        let scan = pattern.scan(&text, grep.matches - found);
        stopped |= scan.truncated;
        found += scan.found.len();
        for one in &scan.found {
            let mut w = Writer::new();
            w.text(&relative)
                .u64(one.start as u64)
                .u64(one.end as u64)
                .u64(one.line as u64)
                .u64(one.column as u64)
                .text(&one.line_text)
                .count(one.groups.len());
            for group in &one.groups {
                w.bool(group.is_some());
                if let Some(group) = group {
                    w.text(group);
                }
            }
            if !parts.add(w.into_bytes()) {
                return;
            }
        }
        if parts.sent.elapsed() >= EVERY && !parts.send() {
            return;
        }
    }
    if !parts.send() {
        return;
    }
    let mut w = Writer::new();
    w.bool(stopped);
    queues.send_bulk(reply(number, w.into_bytes()));
}
