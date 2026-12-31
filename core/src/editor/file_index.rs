//! The files under a directory, found by a walk of its host on a thread of
//! its own and kept per directory: the walk leaves out what its patterns and
//! the ignore files it meets name, and what it has found is there to be
//! asked for while it goes on.
//!
//! Design: `doc/architettura-editor.typ, <indice-file>`.
use super::*;
use crate::host::{Rules, Walked};
use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;

/// The variable that says how old an index may be before it is walked again.
pub(crate) const MAX_AGE: &str = "file-index-max-age";

/// How old an index may be unless [`MAX_AGE`] says otherwise.
pub(crate) const DEFAULT_MAX_AGE: Duration = Duration::from_secs(10);

/// How many files an index holds unless it is told otherwise.
pub(crate) const DEFAULT_LIMIT: usize = 100_000;

/// How many indexes are kept: one more drops the one asked for least lately.
pub(crate) const INDEXES: usize = 8;

/// How many walks may be out at once. An index that would need one more
/// waits for the next time it is asked for, so a disk that stopped answering
/// holds this many threads and no more.
pub(crate) const WALKS: usize = 4;

/// How far an index has got.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Progress {
    /// Its first walk is out, or waits to be: more may come.
    Walking,
    /// Every file the rules keep.
    Complete,
    /// The walk stopped at the limit.
    Truncated,
}

/// The indexes kept, and the walks out for them.
#[derive(Default)]
pub(crate) struct FileIndex {
    state: Mutex<IndexState>,
}

#[derive(Default)]
struct IndexState {
    indexes: HashMap<(String, Rules), Index>,
    /// How many walks have not come back, whichever index they were for.
    walks_out: usize,
    /// The number the next walk is given.
    next_walk: u64,
    /// Moved by every question: what says which index was asked for last.
    clock: u64,
}

struct Index {
    /// What the last walk found, sorted once it has ended; what the first
    /// walk has found so far while it is out.
    paths: Vec<Arc<str>>,
    /// How far `paths` has got.
    progress: Progress,
    /// When the walk that found `paths` began, once it has ended.
    walked_at: Option<Instant>,
    walk: Option<Walk>,
    asked: u64,
}

impl Index {
    /// Whether walk NUMBER is the one out for this index.
    fn walked_by(&self, number: u64) -> bool {
        self.walk.as_ref().is_some_and(|walk| walk.number == number)
    }
}

/// A walk out for an index.
struct Walk {
    number: u64,
    /// Lowered when the index is dropped: the walk stops at the next
    /// directory.
    wanted: Arc<AtomicBool>,
    /// Whether what it finds is shown as it goes, which only a first walk
    /// does: a walk again shows the old list until it ends.
    shows: bool,
}

/// What [`EditorState::file_index`] answers: how far the index has got, and
/// its files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Indexed {
    pub(crate) progress: Progress,
    pub(crate) paths: Vec<Arc<str>>,
}

impl FileIndex {
    /// Runs F on the state. The lock is never held across the disk.
    fn with<R>(&self, f: impl FnOnce(&mut IndexState) -> R) -> R {
        f(&mut self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner))
    }
}

/// Returns how old an index may be before it is walked again: what
/// [`MAX_AGE`] says, in seconds, never for nil, and [`DEFAULT_MAX_AGE`] for
/// anything else.
pub(crate) fn max_age<B: BufferTrait>(env: &Arc<Env<EditorState<B>>>) -> Option<Duration> {
    match env.get_variable(MAX_AGE) {
        Some(ELispExp::Number(n)) if n.is_finite() && n >= 0.0 => {
            Some(Duration::try_from_secs_f64(n).unwrap_or(DEFAULT_MAX_AGE))
        }
        Some(exp) if exp.is_nil() => None,
        _ => Some(DEFAULT_MAX_AGE),
    }
}

impl<B: BufferTrait> EditorState<B> {
    /// Answers with the index of ROOT, an absolute directory, under RULES, at
    /// once and without the disk: what is known of it so far.
    ///
    /// The first question starts a walk; a question about an index whose
    /// walk began MAX_AGE ago or more starts another, and until that one ends
    /// the answer is the old list. No walk starts while [`WALKS`] are out:
    /// the next question tries again.
    pub(crate) fn file_index(
        &self,
        root: &str,
        rules: &Rules,
        max_age: Option<Duration>,
    ) -> Indexed {
        let key = (root.to_string(), rules.clone());
        let (answer, start, dropped) = self.file_index.with(|state| {
            state.clock += 1;
            let asked = state.clock;
            let mut dropped = Vec::new();
            if !state.indexes.contains_key(&key) && state.indexes.len() >= INDEXES {
                let oldest = state
                    .indexes
                    .iter()
                    .min_by_key(|(_, index)| index.asked)
                    .map(|(key, _)| key.clone());
                if let Some(index) = oldest.and_then(|key| state.indexes.remove(&key)) {
                    dropped.extend(index.walk);
                }
            }
            let index = state.indexes.entry(key.clone()).or_insert_with(|| Index {
                paths: Vec::new(),
                progress: Progress::Walking,
                walked_at: None,
                walk: None,
                asked,
            });
            index.asked = asked;
            let due = index.walk.is_none()
                && match index.walked_at {
                    None => true,
                    Some(at) => max_age.is_some_and(|age| at.elapsed() >= age),
                };
            let start = if due && state.walks_out < WALKS {
                let walk = Walk {
                    number: state.next_walk,
                    wanted: Arc::new(AtomicBool::new(true)),
                    shows: index.walked_at.is_none(),
                };
                if walk.shows {
                    index.paths.clear();
                }
                let start = (walk.number, walk.wanted.clone(), walk.shows);
                index.walk = Some(walk);
                state.next_walk += 1;
                state.walks_out += 1;
                Some(start)
            } else {
                None
            };
            let answer = Indexed {
                progress: index.progress,
                paths: index.paths.clone(),
            };
            (answer, start, dropped)
        });
        for walk in dropped {
            walk.wanted.store(false, Ordering::Relaxed);
        }
        if let Some((number, wanted, shows)) = start {
            self.start_walk(key, number, wanted, shows);
        }
        answer
    }

    /// Starts walk NUMBER for the index KEY names, on a thread of its own.
    fn start_walk(&self, key: (String, Rules), number: u64, wanted: Arc<AtomicBool>, shows: bool) {
        let walking = key.clone();
        let (host, there) = self.host_of(&key.0);
        // A name of its own, as a climb of `EditorState::locate` has: a walk
        // must not stop that of another index.
        let started = self.spawn_work(&format!("file-index-{number}"), move |state, stop, _| {
            let began = Instant::now();
            let keep_going = || wanted.load(Ordering::Relaxed) && !stop.is_cancelled();
            let mut show = |batch: &[Arc<str>]| {
                if shows {
                    state.file_index.with(|state| {
                        if let Some(index) = state.indexes.get_mut(&walking)
                            && index.walked_by(number)
                        {
                            index.paths.extend_from_slice(batch);
                        }
                    });
                    state.changed_in_background();
                }
            };
            let (root, rules) = &walking;
            let (paths, walked) = host.index(&there, rules, &keep_going, &mut show);
            if walked == Walked::NotADirectory {
                state.log_diagnostic(&format!("Cannot index {root}: not a readable directory"));
            }
            state.file_index.with(|state| {
                state.walks_out -= 1;
                let Some(index) = state.indexes.get_mut(&walking) else {
                    return;
                };
                if !index.walked_by(number) {
                    return;
                }
                index.walk = None;
                let progress = match walked {
                    Walked::Complete | Walked::NotADirectory => Progress::Complete,
                    Walked::Truncated => Progress::Truncated,
                    // Asked to stop with nobody dropping the index: the next
                    // question walks again.
                    Walked::Stopped => return,
                };
                index.paths = paths;
                index.progress = progress;
                index.walked_at = Some(began);
            });
        });
        if started.is_none() {
            self.file_index.with(|state| {
                state.walks_out -= 1;
                if let Some(index) = state.indexes.get_mut(&key)
                    && index.walked_by(number)
                {
                    index.walk = None;
                }
            });
        }
    }

    /// Drops the indexes of DIRECTORY and of the directories under it, or
    /// every index when there is none, stopping their walks, and returns how
    /// many they were.
    pub(crate) fn forget_file_index(&self, directory: Option<&str>) -> usize {
        let under = directory.map(std::path::Path::new);
        let dropped = self.file_index.with(|state| {
            let mut dropped = Vec::new();
            state.indexes.retain(|(root, _), index| {
                let keep =
                    under.is_some_and(|under| !std::path::Path::new(root).starts_with(under));
                if !keep {
                    dropped.push(index.walk.take());
                }
                keep
            });
            dropped
        });
        let forgotten = dropped.len();
        for walk in dropped.into_iter().flatten() {
            walk.wanted.store(false, Ordering::Relaxed);
        }
        forgotten
    }

    /// Returns how many walks have not come back.
    #[cfg(test)]
    pub(crate) fn file_index_walks(&self) -> usize {
        self.file_index.with(|state| state.walks_out)
    }
}
