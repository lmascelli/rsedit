//! What a connection keeps of its answers to `Stat` and `List`, for
//! `remote-cache-ttl`: the questions the command thread asks at each key, as
//! completion and dired do, answered without the network. A change the editor
//! makes forgets the path and its directory; `remote-forget-cache` the rest.
//!
//! Design: `doc/architettura-editor.typ, <remoto-file>`.
use crate::wire::Status;
use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// How long an answer is kept, unless `remote-cache-ttl` says otherwise.
pub(crate) const TTL: Duration = Duration::from_secs(2);

/// The answers kept, each by the path it was asked of, with when it came.
pub(crate) struct Cache {
    ttl: Duration,
    kept: Mutex<Kept>,
}

#[derive(Default)]
struct Kept {
    stats: HashMap<String, (Instant, Option<Status>)>,
    lists: HashMap<String, (Instant, Vec<(String, Status)>)>,
}

impl Cache {
    /// Keeps each answer for TTL: none, for zero.
    pub(crate) fn new(ttl: Duration) -> Cache {
        Cache {
            ttl,
            kept: Mutex::default(),
        }
    }

    /// What a `Stat` of PATH answered, while it is kept.
    pub(crate) fn status(&self, path: &str) -> Option<Option<Status>> {
        fresh(self.lock().stats.get(key(path)), self.ttl).copied()
    }

    /// Keeps FOUND, what a `Stat` of PATH answered.
    pub(crate) fn keep_status(&self, path: &str, found: Option<Status>) {
        if !self.ttl.is_zero() {
            let mut kept = self.lock();
            let ttl = self.ttl;
            kept.stats.retain(|_, (when, _)| when.elapsed() < ttl);
            kept.stats
                .insert(key(path).to_string(), (Instant::now(), found));
        }
    }

    /// What a `List` of DIRECTORY answered, while it is kept.
    pub(crate) fn list(&self, directory: &str) -> Option<Vec<(String, Status)>> {
        fresh(self.lock().lists.get(key(directory)), self.ttl).cloned()
    }

    /// Keeps ENTRIES, what a `List` of DIRECTORY answered.
    pub(crate) fn keep_list(&self, directory: &str, entries: &[(String, Status)]) {
        if !self.ttl.is_zero() {
            let mut kept = self.lock();
            let ttl = self.ttl;
            kept.lists.retain(|_, (when, _)| when.elapsed() < ttl);
            let entries = (Instant::now(), entries.to_vec());
            kept.lists.insert(key(directory).to_string(), entries);
        }
    }

    /// Whether something is at PATH, a broken link included, as what is kept
    /// says: the listing of its directory, or a `Stat` that found it. `None`
    /// when nothing kept tells.
    pub(crate) fn holds(&self, path: &str) -> Option<bool> {
        let path = key(path);
        let kept = self.lock();
        if let Some((directory, name)) = split(path)
            && let Some(entries) = fresh(kept.lists.get(directory), self.ttl)
        {
            return Some(entries.iter().any(|(entry, _)| entry == name));
        }
        match fresh(kept.stats.get(path), self.ttl) {
            Some(Some(_)) => Some(true),
            _ => None,
        }
    }

    /// Forgets what is kept of PATH, of what is under it, and of its
    /// directory: what a change made there leaves stale.
    pub(crate) fn forget(&self, path: &str) {
        let path = key(path);
        let directory = split(path).map(|(directory, _)| directory);
        let stale =
            |kept: &String| kept == path || Some(kept.as_str()) == directory || under(kept, path);
        let mut kept = self.lock();
        kept.stats.retain(|kept, _| !stale(kept));
        kept.lists.retain(|kept, _| !stale(kept));
    }

    /// Forgets everything kept.
    pub(crate) fn forget_all(&self) {
        let mut kept = self.lock();
        kept.stats.clear();
        kept.lists.clear();
    }

    fn lock(&self) -> MutexGuard<'_, Kept> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The value of ENTRY, if it came less than TTL ago.
fn fresh<T>(entry: Option<&(Instant, T)>, ttl: Duration) -> Option<&T> {
    entry
        .filter(|(when, _)| when.elapsed() < ttl)
        .map(|(_, value)| value)
}

/// PATH as the answers are kept by: without the `/` that ends a directory.
fn key(path: &str) -> &str {
    match path.trim_end_matches('/') {
        "" if path.starts_with('/') => "/",
        trimmed => trimmed,
    }
}

/// The directory PATH is in, and its name there; `None` for the root and a
/// name with no directory.
fn split(path: &str) -> Option<(&str, &str)> {
    let (directory, name) = path.rsplit_once('/').filter(|(_, name)| !name.is_empty())?;
    Some((if directory.is_empty() { "/" } else { directory }, name))
}

/// Whether KEPT is under PATH.
fn under(kept: &str, path: &str) -> bool {
    kept.strip_prefix(path)
        .is_some_and(|rest| rest.starts_with('/') || (path.ends_with('/') && !rest.is_empty()))
}
