//! Narrowing: the part of a buffer that is accessible, as Emacs's BEGV and
//! ZV. Positions stay what they are in the whole text -- point, the mark, the
//! undo history, the overlays, the markers, the caches all count from its
//! start -- and only where they may go changes: point stays inside, the doors
//! refuse an edit outside, and a window draws nothing else.
//!
//! The two ends are markers of the buffer, so that the three doors move them
//! with the text, as they move every other marker. The start does not advance
//! and the end does: text inserted at either end goes inside, as in Emacs.
//!
//! Design: `doc/architettura-editor.typ, <restrizione>`.
use super::{Buffer, BufferTrait};

/// The two markers that bound the accessible part of a buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Restriction {
    start: u64,
    end: u64,
}

impl<B: BufferTrait> Buffer<B> {
    /// Returns the first accessible position: 0 unless the buffer is
    /// narrowed. Emacs' `point-min`.
    pub fn begv(&self) -> usize {
        self.restriction
            .and_then(|restriction| self.markers.get(restriction.start))
            .unwrap_or(0)
            .min(self.text.len())
    }

    /// Returns the position after the last accessible character: the length
    /// of the text unless the buffer is narrowed. Emacs' `point-max`.
    pub fn zv(&self) -> usize {
        let len = self.text.len();
        self.restriction
            .and_then(|restriction| self.markers.get(restriction.end))
            .unwrap_or(len)
            .min(len)
            .max(self.begv())
    }

    /// Returns whether the buffer is narrowed: whether it has a restriction,
    /// even one that happens to cover all the text, as Emacs'
    /// `buffer-narrowed-p` asks of BEGV and ZV.
    pub fn narrowed(&self) -> bool {
        self.restriction.is_some() && (self.begv() > 0 || self.zv() < self.text.len())
    }

    /// Returns whether the positions from FROM to TO, in either order, are all
    /// accessible: what the doors ask before an edit.
    pub fn accessible(&self, from: usize, to: usize) -> bool {
        self.restriction.is_none() || (from.min(to) >= self.begv() && from.max(to) <= self.zv())
    }

    /// Makes the text between FROM and TO, in either order and clamped to the
    /// text, the only accessible part of the buffer, and puts point inside it.
    /// Replaces any restriction there was: it may be wider than the old one,
    /// as Emacs's `narrow-to-region` allows.
    pub fn narrow(&mut self, from: usize, to: usize) {
        self.widen();
        let len = self.text.len();
        let start = from.min(to).min(len);
        let end = from.max(to).min(len);
        self.restriction = Some(Restriction {
            // Text inserted at the start goes inside, after it.
            start: self.markers.add_kind(start, false),
            // And at the end, inside too, pushing it on.
            end: self.markers.add_kind(end, true),
        });
        self.clamp_point();
    }

    /// Makes the whole text accessible again. Nothing, in a buffer that is
    /// not narrowed.
    pub fn widen(&mut self) {
        if let Some(restriction) = self.restriction.take() {
            self.markers.remove(restriction.start);
            self.markers.remove(restriction.end);
        }
    }

    /// Returns what F returns, called with the whole text accessible, and
    /// leaves the restriction as it was: for the writers that append to a
    /// transcript past what the person has narrowed it to. The doors move the
    /// restriction's markers with what F writes, as they would at any time.
    pub(crate) fn widened<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        let held = self.restriction.take();
        let result = f(self);
        if held.is_some() {
            self.restriction = held;
            self.clamp_point();
        }
        result
    }

    /// Moves point into the accessible part, to its nearer end, when it is
    /// outside it; true when it moved. Asked after every command, so that a
    /// primitive that sets point without looking leaves it where Emacs would
    /// have: inside.
    pub fn clamp_point(&mut self) -> bool {
        if self.restriction.is_none() {
            return false;
        }
        let point = self.text.cursor_pos_1d();
        let inside = point.clamp(self.begv(), self.zv());
        if inside == point {
            return false;
        }
        let (line, column) = self.text.cursor_1d_to_2d(inside);
        self.text.cursor_move(line, column);
        true
    }
}

/// Optional disjoint fields in a fully visible buffer. A protected gap
/// between fields makes insertion at either edge unambiguous. An empty
/// field survives deletion, so the caller can still find it by index.
#[derive(Clone, Debug, Default)]
pub(crate) struct EditableRanges(pub Vec<std::ops::Range<usize>>);

impl EditableRanges {
    /// A replacement must fit in one field, including both endpoints of
    /// an empty match. An empty table means the whole buffer is editable.
    pub(crate) fn allows(&self, from: usize, to: usize) -> bool {
        self.0.is_empty() || self.field(from, to).is_some()
    }

    fn field(&self, from: usize, to: usize) -> Option<usize> {
        let i = self.0.partition_point(|range| range.end < from);
        let field = self.0.get(i)?;
        (field.start <= from && to <= field.end).then_some(i)
    }

    /// Apply one edit to the coordinates or refuse it without moving them.
    pub(crate) fn apply(&mut self, step: super::undo::Step) -> bool {
        use super::undo::Step;
        if self.0.is_empty() {
            return true;
        }
        let (from, to, added) = match step {
            Step::Insert { at, len } => (at, at, len),
            Step::Delete { from, to } => (from, to, 0),
        };
        let Some(i) = self.field(from, to) else {
            return false;
        };
        let field = &mut self.0[i];
        let removed = to - from;
        field.end = field.end - removed + added;
        for later in &mut self.0[i + 1..] {
            later.start = later.start - removed + added;
            later.end = later.end - removed + added;
        }
        true
    }
}
