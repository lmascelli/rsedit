//! The watch of a file on another machine: a `Watch` sent once, not waited
//! for, after which the agent looks at the file itself and sends an `Event`
//! when what it finds changes; what the last one said is read here, without
//! the network. Dropped, the watch sends an `Unwatch`.
//!
//! Design: `doc/architettura-editor.typ, <remoto-file>`.
use super::connection::{Connection, RemoteError};
use crate::buffer::FileStamp;
use crate::wire::{Failure, Kind, Op, Reader, WireError};
use std::io;
use std::path::Path;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

/// What an `Event` says is at the file: its stamp, nothing, or the failure
/// that hid it.
type Found = Result<Option<FileStamp>, Failure>;

/// A file on another machine that its agent looks at. The connection is
/// not kept alive by it.
pub(crate) struct Watch {
    connection: Weak<Connection>,
    number: u32,
    path: String,
    every: Duration,
    heard: Mutex<Heard>,
}

/// What has come of the `Event`s.
struct Heard {
    events: Receiver<crate::wire::Frame<Kind>>,
    /// What the last one said.
    last: Option<Found>,
    /// Whether it came after the last time it was asked for.
    news: bool,
    /// Whether nothing more can come: the connection has ended.
    over: bool,
}

impl Heard {
    /// Takes in what has come, the last one counting.
    fn take_in(&mut self) {
        loop {
            match self.events.try_recv() {
                // An `Event` that does not read is passed over.
                Ok(event) => {
                    if let Ok(found) = found(&event.body) {
                        self.last = Some(found);
                        self.news = true;
                    }
                }
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    self.over = true;
                    return;
                }
            }
        }
    }
}

impl Watch {
    /// Has CONNECTION's agent look at PATH every EVERY, STAMP being what is
    /// known to be there, `None` for nothing: an `Event` comes when what it
    /// finds is not what it found last. Fails only when the connection has
    /// ended; one connecting has the `Watch` sent once it is open.
    pub(crate) fn start(
        connection: &Arc<Connection>,
        path: &str,
        stamp: Option<FileStamp>,
        every: Duration,
    ) -> Result<Watch, RemoteError> {
        let millis = u32::try_from(every.as_millis()).unwrap_or(u32::MAX);
        let pending = connection.request(Op::Watch, |w| {
            w.path(Path::new(path)).bool(stamp.is_some());
            if let Some(stamp) = stamp {
                w.stamp(stamp.len, stamp.modified);
            }
            w.u32(millis);
        })?;
        let number = pending.number();
        pending.forget();
        let events = connection.listen(Kind::Event, number);
        Ok(Watch {
            connection: Arc::downgrade(connection),
            number,
            path: path.to_string(),
            every,
            heard: Mutex::new(Heard {
                events,
                last: None,
                news: false,
                over: false,
            }),
        })
    }

    /// Whether it watches PATH through CONNECTION every EVERY, and can still
    /// hear from it.
    pub(crate) fn watches(&self, connection: &Arc<Connection>, path: &str, every: Duration) -> bool {
        let mut heard = self.lock();
        heard.take_in();
        !heard.over
            && self.path == path
            && self.every == every
            && Weak::ptr_eq(&self.connection, &Arc::downgrade(connection))
    }

    /// What the last `Event` said, if one has come since this was last
    /// asked: `None` while nothing changes.
    pub(crate) fn news(&self) -> Option<io::Result<Option<FileStamp>>> {
        let mut heard = self.lock();
        heard.take_in();
        if !std::mem::take(&mut heard.news) {
            return None;
        }
        heard.last.clone().map(|found| found.map_err(io::Error::from))
    }

    /// Has the next [`Watch::news`] say again what the last `Event` said:
    /// what could not be acted on.
    pub(crate) fn again(&self) {
        let mut heard = self.lock();
        heard.news = heard.last.is_some();
    }

    fn lock(&self) -> MutexGuard<'_, Heard> {
        self.heard.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        if let Some(connection) = self.connection.upgrade() {
            connection.unlisten(Kind::Event, self.number);
            let unwatch = connection.request(Op::Unwatch, |w| {
                w.u32(self.number);
            });
            if let Ok(pending) = unwatch {
                pending.forget();
            }
        }
    }
}

/// What the body of an `Event` says: a `u8`, 0 for no file, 1 and its
/// stamp, 2 and the failure that hid it.
fn found(body: &[u8]) -> Result<Found, WireError> {
    let mut r = Reader::new(body);
    let found = match r.u8()? {
        0 => Ok(None),
        1 => {
            let (len, modified) = r.stamp()?;
            Ok(Some(FileStamp { modified, len }))
        }
        2 => Err(r.failure()?),
        _ => return Err(WireError::Invalid("an event of no file, a file or a failure")),
    };
    r.finish()?;
    Ok(found)
}
