//! Places in a buffer that follow its text: an offset kept as the text is
//! edited before it, so that what was found there is still found there --
//! the places of a list of results, which `next-error` goes back to after
//! the lines above them have moved, and the markers of Lisp, `make-marker`.
//!
//! Moved by the three doors, as overlays and virtual text are; and taken back
//! into a text that an undo or a redo puts back, to where they were in it.
//!
//! Design: `doc/architettura-editor.typ, <risultati>`.
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

/// The next marker's id, across every buffer: an id that a buffer killed and
/// opened again under the same name does not have is one it never had,
/// rather than another marker's.
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// One marker: where it is, and which side of text inserted at it it ends
/// on.
#[derive(Clone, Copy, Debug)]
struct Marker {
    at: usize,
    /// Text inserted exactly at it goes before it, rather than after.
    advances: bool,
    /// It is the point of a window, which goes with what a program writes
    /// where the person types: see [`Markers::windows_at`].
    window: bool,
}

/// The markers of one buffer, by id.
#[derive(Clone, Debug, Default)]
pub struct Markers {
    at: HashMap<u64, Marker>,
}

impl Markers {
    /// Adds a marker at offset AT that text inserted at it pushes on, and
    /// returns its id.
    pub fn add(&mut self, at: usize) -> u64 {
        self.add_kind(at, true)
    }

    /// Adds a marker at offset AT, and returns its id. Text inserted exactly
    /// at it goes before it when ADVANCES is set, after it when it is not.
    pub fn add_kind(&mut self, at: usize, advances: bool) -> u64 {
        self.put(Marker {
            at,
            advances,
            window: false,
        })
    }

    /// Adds the point of a window, a marker at offset AT, and returns its id.
    /// Text inserted at it from another window goes after it, as in Emacs.
    pub fn add_window(&mut self, at: usize) -> u64 {
        self.put(Marker {
            at,
            advances: false,
            window: true,
        })
    }

    fn put(&mut self, marker: Marker) -> u64 {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        self.at.insert(id, marker);
        id
    }

    /// Returns the ids of the windows' points exactly at AT.
    pub fn windows_at(&self, at: usize) -> Vec<u64> {
        self.at
            .iter()
            .filter(|(_, marker)| marker.window && marker.at == at)
            .map(|(&id, _)| id)
            .collect()
    }

    /// Returns where marker ID is now, or `None` when this buffer has none.
    pub fn get(&self, id: u64) -> Option<usize> {
        self.at.get(&id).map(|marker| marker.at)
    }

    /// Moves marker ID to offset AT, and returns whether this buffer has it.
    pub fn set(&mut self, id: u64, at: usize) -> bool {
        self.at.get_mut(&id).map(|marker| marker.at = at).is_some()
    }

    /// Removes marker ID, if this buffer has it.
    pub fn remove(&mut self, id: u64) {
        self.at.remove(&id);
    }

    /// Returns how many markers there are.
    pub fn len(&self) -> usize {
        self.at.len()
    }

    /// Returns whether there are none.
    pub fn is_empty(&self) -> bool {
        self.at.is_empty()
    }

    /// Moves the markers after AT on by N, for N characters inserted there,
    /// and those exactly at AT that advance: so that a marker at the start of
    /// a match stays on the match when text is typed in front of it, and one
    /// that does not advance stays in front of what is typed at it.
    pub fn adjust_for_insert(&mut self, at: usize, n: usize) {
        if n == 0 {
            return;
        }
        for marker in self.at.values_mut() {
            if marker.at > at || (marker.at == at && marker.advances) {
                marker.at += n;
            }
        }
    }

    /// Returns the markers from FROM to TO, both included, that the text
    /// between, deleted and put back, would leave on the wrong side of some of
    /// it: the id of each, and how far into the text it is. What
    /// [`Self::adjust_for_return`] takes when the text comes back.
    pub fn within(&self, from: usize, to: usize) -> Vec<(u64, usize)> {
        self.at
            .iter()
            .filter(|(_, marker)| {
                // Where an insertion alone leaves it: see `adjust_for_insert`.
                let left_at = if marker.advances { to } else { from };
                (from..=to).contains(&marker.at) && marker.at != left_at
            })
            .map(|(&id, marker)| (id, marker.at - from))
            .collect()
    }

    /// Moves the markers for N characters that come back at AT, where they
    /// were deleted: those of PLACES, which were [`Self::within`] them, to
    /// where they were, unless something has moved them since; the others as
    /// [`Self::adjust_for_insert`] does.
    pub fn adjust_for_return(&mut self, at: usize, n: usize, places: &[(u64, usize)]) {
        let still_there: Vec<(u64, usize)> = places
            .iter()
            .copied()
            .filter(|&(id, _)| self.get(id) == Some(at))
            .collect();
        self.adjust_for_insert(at, n);
        for (id, offset) in still_there {
            self.set(id, at + offset);
        }
    }

    /// Moves the markers back for the deletion of `[from, to)`: one inside
    /// the deleted text lands at its start.
    pub fn adjust_for_delete(&mut self, from: usize, to: usize) {
        if from >= to {
            return;
        }
        let shift = to - from;
        for marker in self.at.values_mut() {
            marker.at = if marker.at <= from {
                marker.at
            } else if marker.at >= to {
                marker.at - shift
            } else {
                from
            };
        }
    }
}
