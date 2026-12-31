//! Virtual text: text shown in a window at a position in the buffer without
//! being in it -- an inlay hint, a preview of what a command would insert, or
//! whole rows above or below a line. Anchored at a point rather than over a
//! span, so it moves with the text and is never collapsed away.
//!
//! Design: `doc/architettura-editor.typ, <mark-overlay>`.
use crate::ui::Face;
use std::sync::Arc;

/// Some text to show at a position, and what made it.
#[derive(Clone, Debug, PartialEq)]
pub struct VirtualText {
    /// The character offset it sits in front of. The buffer's length is its
    /// end; the offset of a newline is the end of that line.
    pub at: usize,
    pub text: Arc<str>,
    pub face: Face,
    /// Higher is drawn first where two sit at the same offset; equal
    /// priorities are drawn oldest first, so the later one follows the
    /// earlier. The rule overlays have.
    pub priority: i32,
    /// What made it. A producer replaces its own batch by category rather than
    /// by remembering every handle it was given, which is what a language
    /// server answering again wants, and what still works after the module
    /// has been reloaded.
    pub category: Arc<str>,
    /// Stable for the life of the entry, so Lisp can hold one.
    pub id: usize,
    /// Set on text drawn on rows of its own, beside the line `at` is on, and
    /// `None` on text drawn in front of a character.
    pub rows: Option<Rows>,
}

/// Which side of its line virtual text is drawn on, on rows of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Above,
    Below,
}

/// How virtual text is drawn on rows of its own.
#[derive(Clone, Debug, PartialEq)]
pub struct Rows {
    pub side: Side,
    /// How many it takes: a row for each line of the text.
    pub count: usize,
    /// What a row goes on with from the end of its text to the window's
    /// edge, over and over; empty for a row that stops there.
    pub fill: Arc<str>,
}

impl VirtualText {
    /// Returns what the order of drawing is told from.
    fn order(&self) -> (usize, i32, usize) {
        (self.at, -self.priority, self.id)
    }
}

/// A buffer's virtual text, kept in the order it is drawn: by offset, then by
/// descending priority, then by id. So a row is composed by a walk rather than
/// a sort -- for every visible line of every window, at every frame.
#[derive(Clone, Debug, Default)]
pub struct VirtualTextTable {
    /// What is drawn in front of a character.
    entries: Vec<VirtualText>,
    /// What is drawn on rows of its own, apart: composing a line does not
    /// walk it, and a buffer without any is told at once.
    rows: Vec<VirtualText>,
    next_id: usize,
}

impl VirtualTextTable {
    /// Adds TEXT in front of the character at AT, and returns its id.
    pub fn insert(
        &mut self,
        at: usize,
        text: &str,
        face: Face,
        priority: i32,
        category: &str,
    ) -> usize {
        self.add(at, text, face, priority, category, None)
    }

    /// Adds TEXT on rows of its own, one for each of its lines, on SIDE of the
    /// line AT is on, each going on with FILL to the window's edge, and
    /// returns its id.
    pub fn insert_rows(
        &mut self,
        at: usize,
        text: &str,
        (side, fill): (Side, &str),
        face: Face,
        priority: i32,
        category: &str,
    ) -> usize {
        let rows = Rows {
            side,
            count: text.matches('\n').count() + 1,
            fill: Arc::from(fill),
        };
        self.add(at, text, face, priority, category, Some(rows))
    }

    fn add(
        &mut self,
        at: usize,
        text: &str,
        face: Face,
        priority: i32,
        category: &str,
        rows: Option<Rows>,
    ) -> usize {
        let id = self.next_id;
        self.next_id += 1;
        let entry = VirtualText {
            at,
            text: Arc::from(text),
            face,
            priority,
            category: Arc::from(category),
            id,
            rows,
        };
        let list = if entry.rows.is_some() {
            &mut self.rows
        } else {
            &mut self.entries
        };
        let position = list.partition_point(|other| other.order() < entry.order());
        list.insert(position, entry);
        id
    }

    /// Returns everything at AT, in the order it is drawn, what has rows of
    /// its own last.
    pub fn at(&self, at: usize) -> impl Iterator<Item = &VirtualText> {
        self.between(at, at + 1).chain(self.rows_between(at, at + 1))
    }

    /// Returns what is drawn in front of the characters from FROM up to but
    /// not including TO, in drawing order: what a row is composed from, in
    /// one walk.
    pub fn between(&self, from: usize, to: usize) -> impl Iterator<Item = &VirtualText> {
        within(&self.entries, from, to)
    }

    /// Returns what has rows of its own and is anchored from FROM up to but
    /// not including TO, in drawing order.
    pub fn rows_between(&self, from: usize, to: usize) -> impl Iterator<Item = &VirtualText> {
        within(&self.rows, from, to)
    }

    /// Returns whether there are rows of virtual text: whether a window that
    /// shows the buffer has rows that are no line of it.
    pub fn has_rows(&self) -> bool {
        !self.rows.is_empty()
    }

    /// Removes the entry with ID. True when there was one.
    pub fn remove(&mut self, id: usize) -> bool {
        self.retain(|entry| entry.id != id) > 0
    }

    /// Removes everything in CATEGORY, or everything when it is `None`, and
    /// returns how many went.
    pub fn clear(&mut self, category: Option<&str>) -> usize {
        self.retain(|entry| category.is_some_and(|category| &*entry.category != category))
    }

    /// Removes what KEEP refuses, and returns how many went.
    fn retain(&mut self, keep: impl Fn(&VirtualText) -> bool) -> usize {
        let before = self.len();
        self.entries.retain(&keep);
        self.rows.retain(&keep);
        before - self.len()
    }

    /// Returns whether no text is drawn in front of a character: whether
    /// every line is drawn as it is, but for what is above and below it.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Returns how many entries there are, those with rows of their own
    /// included.
    pub fn len(&self) -> usize {
        self.entries.len() + self.rows.len()
    }

    /// Moves everything at or after AT along by N characters.
    ///
    /// At, not after: text inserted exactly where a hint sits pushes the hint
    /// along with the character it was sitting in front of.
    pub fn adjust_for_insert(&mut self, at: usize, n: usize) {
        if n == 0 {
            return;
        }
        for entry in self.entries.iter_mut().chain(&mut self.rows) {
            if entry.at >= at {
                entry.at += n;
            }
        }
    }

    /// Moves everything back for the deletion of `[from, to)`: what was inside
    /// the deleted span lands at its start.
    ///
    /// Nothing is dropped, unlike overlays, which keep only what still has
    /// width: a point has no width to lose. A producer whose text is now in
    /// the wrong place clears its category and places it again.
    pub fn adjust_for_delete(&mut self, from: usize, to: usize) {
        if from >= to {
            return;
        }
        let shift = to - from;
        for list in [&mut self.entries, &mut self.rows] {
            for entry in list.iter_mut() {
                entry.at = if entry.at <= from {
                    entry.at
                } else if entry.at >= to {
                    entry.at - shift
                } else {
                    from
                };
            }
            // The move can put two entries in the same place, and the order
            // has to stay the one composing relies on.
            list.sort_by_key(VirtualText::order);
        }
    }
}

/// Returns the entries of LIST, in order of offset, from FROM up to but not
/// including TO.
fn within(list: &[VirtualText], from: usize, to: usize) -> impl Iterator<Item = &VirtualText> {
    let first = list.partition_point(|entry| entry.at < from);
    list[first..].iter().take_while(move |entry| entry.at < to)
}
