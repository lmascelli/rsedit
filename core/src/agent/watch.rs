//! The files the editor watches: a thread of its own looks at each, every
//! interval the editor gives, and sends an `Event` when what it finds is not
//! what it found last. While nothing changes, nothing is sent.
//!
//! Design: `doc/architettura-editor.typ, <remoto-agente>`.
use super::writer::Queues;
use crate::buffer::FileStamp;
use crate::host::disk;
use crate::wire::{Failure, Frame, Kind, Writer};
use std::collections::HashMap;
use std::io::{self, ErrorKind};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// The shortest interval between two looks at a file, whatever the editor
/// asks: a thread that never sleeps would look at nothing else.
const SOONEST: Duration = Duration::from_millis(10);

/// What a look at a file finds: its stamp, nothing, or the kind of error
/// that hid it.
type Seen = Result<Option<FileStamp>, ErrorKind>;

/// A file watched: where, what was found there last, how often to look, and
/// when next.
struct Watched {
    path: PathBuf,
    seen: Seen,
    every: Duration,
    next: Instant,
}

#[derive(Default)]
struct State {
    watched: HashMap<u32, Watched>,
    closed: bool,
}

/// The files watched, by the number of their `Watch`, and what wakes the
/// thread that looks at them.
#[derive(Default)]
pub(super) struct Watches {
    state: Mutex<State>,
    changed: Condvar,
}

impl Watches {
    /// Starts the thread that looks at the files watched, and sends their
    /// `Event`s to QUEUES.
    pub(super) fn start(queues: Arc<Queues>) -> io::Result<Arc<Watches>> {
        let watches = Arc::new(Watches::default());
        let looking = Arc::clone(&watches);
        std::thread::Builder::new()
            .name("agent-watch".into())
            .spawn(move || looking.look(&queues))?;
        Ok(watches)
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Watches PATH for the `Watch` NUMBER: STAMP is what the editor knows
    /// is there, `None` for no file, and EVERY how often to look.
    pub(super) fn add(
        &self,
        number: u32,
        path: PathBuf,
        stamp: Option<FileStamp>,
        every: Duration,
    ) {
        let every = every.max(SOONEST);
        let watched = Watched {
            path,
            seen: Ok(stamp),
            every,
            next: Instant::now() + every,
        };
        self.lock().watched.insert(number, watched);
        self.changed.notify_all();
    }

    /// Stops watching the file of the `Watch` NUMBER: nothing, if it is not
    /// watched.
    pub(super) fn remove(&self, number: u32) {
        self.lock().watched.remove(&number);
        self.changed.notify_all();
    }

    /// Ends the thread, as soon as it is not looking at a file.
    pub(super) fn close(&self) {
        self.lock().closed = true;
        self.changed.notify_all();
    }

    /// Looks at each file when its time comes, until closed. The lock is let
    /// go while it looks: a disk that does not answer stops this thread, and
    /// never whoever adds or removes a watch.
    fn look(&self, queues: &Queues) {
        let mut state = self.lock();
        while !state.closed {
            let now = Instant::now();
            let Some(next) = state.watched.values().map(|watched| watched.next).min() else {
                state = self
                    .changed
                    .wait(state)
                    .unwrap_or_else(PoisonError::into_inner);
                continue;
            };
            if next > now {
                state = self
                    .changed
                    .wait_timeout(state, next - now)
                    .unwrap_or_else(PoisonError::into_inner)
                    .0;
                continue;
            }
            let due: Vec<(u32, PathBuf)> = state
                .watched
                .iter()
                .filter(|(_, watched)| watched.next <= now)
                .map(|(number, watched)| (*number, watched.path.clone()))
                .collect();
            drop(state);
            let found: Vec<_> = due
                .into_iter()
                .map(|(number, path)| (number, disk::try_stamp(&path)))
                .collect();
            state = self.lock();
            for (number, found) in found {
                // A watch removed meanwhile sends nothing more.
                let Some(watched) = state.watched.get_mut(&number) else {
                    continue;
                };
                watched.next = Instant::now() + watched.every;
                let seen = found.as_ref().map(|stamp| *stamp).map_err(io::Error::kind);
                if seen != watched.seen {
                    watched.seen = seen;
                    queues.send(event(number, &found));
                }
            }
        }
    }
}

/// Returns the `Event` of the `Watch` NUMBER, what FOUND says: a `u8`, 0 for
/// no file, 1 and its stamp, 2 and the failure that hid it.
fn event(number: u32, found: &io::Result<Option<FileStamp>>) -> Frame<Kind> {
    let mut w = Writer::new();
    match found {
        Ok(None) => {
            w.u8(0);
        }
        Ok(Some(stamp)) => {
            w.u8(1).stamp(stamp.len, stamp.modified);
        }
        Err(why) => {
            w.u8(2).failure(&Failure::from(why));
        }
    }
    Frame {
        kind: Kind::Event,
        number,
        body: w.into_bytes(),
    }
}
