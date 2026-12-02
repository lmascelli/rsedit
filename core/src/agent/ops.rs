//! The operations on the disk, each run by one of four threads, so that a
//! disk that does not answer stops a thread and not the agent: `Stat`,
//! `StatMany`, `Read`, `Write`, `List`, done with `host::local`.
//!
//! Design: `doc/architettura-editor.typ, <remoto-agente>`.
use super::writer::{PIECE, Queues};
use crate::buffer::FileStamp;
use crate::host::{WriteFailure, disk, local};
use crate::wire::{Failure, Found, Frame, Kind, MAX_FRAME, Status, Writer};
use std::io::{self, ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};

/// How many threads do what touches the disk.
const THREADS: usize = 4;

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
