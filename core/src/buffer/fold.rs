//! Folds: spans of a buffer whose lines a window does not draw while they
//! are closed, though their text stays where it is, as hideshow and outline
//! hide a block in Emacs. The positions do not change -- point, the search,
//! the edits all see the whole text -- only what is drawn does.
//!
//! A fold hides whole lines: those after the line its start is on, up to and
//! including the line its end is on. A fold made from the end of a block's
//! first line to the end of its last leaves that first line drawn, with the
//! fold's placeholder after it, and the rest out of sight.
//!
//! The table moves with the text as the overlays do, by the same rules, at
//! the same doors: text inserted at a fold's start goes before it, at its
//! end after it, and a fold whose text is all deleted goes with it.
//!
//! Design: `doc/architettura-editor.typ, <fold>`.
use super::{Buffer, BufferTrait};
use std::ops::Range;
use std::sync::Arc;

/// What a closed fold shows after the line it starts on when it is given
/// nothing else to show.
pub const DEFAULT_PLACEHOLDER: &str = "...";

/// A span of text whose lines may be kept out of sight.
#[derive(Clone, Debug, PartialEq)]
pub struct Fold {
    /// Half-open character offsets into the buffer.
    pub start: usize,
    pub end: usize,
    /// Whether its lines are out of sight. An open fold is kept, to be
    /// closed again: what a search opens for a match it closes when it moves
    /// on.
    pub closed: bool,
    /// Drawn after the line it starts on while it is closed.
    pub placeholder: Arc<str>,
    /// What made it. A producer replaces its own folds by category rather
    /// than by remembering every handle it was given, as with overlays.
    pub category: Arc<str>,
    /// Stable for the life of the fold, so Lisp can hold one.
    pub id: usize,
}

impl Fold {
    /// Returns whether POSITION is in this fold, either end included: the end
    /// of the line it starts on is, where its placeholder is drawn.
    pub fn covers(&self, position: usize) -> bool {
        (self.start..=self.end).contains(&position)
    }
}

/// A buffer's folds, sorted by start: few, next to the overlays, which are
/// many, so that what a frame asks -- which lines are out of sight -- reads
/// only them.
#[derive(Clone, Debug, Default)]
pub struct FoldTable {
    /// Sorted by `start`, then by `id`.
    folds: Vec<Fold>,
    /// The next id to hand out. Never reused, so that a stale handle in Lisp
    /// names nothing rather than whatever took its place.
    next_id: usize,
}

impl FoldTable {
    /// Returns whether there are no folds.
    pub fn is_empty(&self) -> bool {
        self.folds.is_empty()
    }

    /// Returns how many folds there are.
    pub fn len(&self) -> usize {
        self.folds.len()
    }

    /// Returns the folds, sorted by start.
    pub fn iter(&self) -> impl Iterator<Item = &Fold> {
        self.folds.iter()
    }

    /// Returns the fold with ID, if there is one.
    pub fn get(&self, id: usize) -> Option<&Fold> {
        self.folds.iter().find(|fold| fold.id == id)
    }

    /// Returns whether a fold is closed: whether any line is out of sight.
    pub fn any_closed(&self) -> bool {
        self.folds.iter().any(|fold| fold.closed)
    }

    /// Adds a closed fold from START to END, in either order, showing
    /// PLACEHOLDER, and returns its id, or `None` for an empty span.
    pub fn add(
        &mut self,
        start: usize,
        end: usize,
        placeholder: &str,
        category: &str,
    ) -> Option<usize> {
        let (start, end) = (start.min(end), start.max(end));
        if start == end {
            return None;
        }
        let id = self.next_id;
        self.next_id += 1;
        let at = self
            .folds
            .partition_point(|fold| (fold.start, fold.id) < (start, id));
        self.folds.insert(
            at,
            Fold {
                start,
                end,
                closed: true,
                placeholder: Arc::from(placeholder),
                category: Arc::from(category),
                id,
            },
        );
        Some(id)
    }

    /// Removes the fold with ID. True if there was one.
    pub fn remove(&mut self, id: usize) -> bool {
        let before = self.folds.len();
        self.folds.retain(|fold| fold.id != id);
        self.folds.len() != before
    }

    /// Removes every fold in CATEGORY, or all of them when it is `None`, and
    /// returns how many went.
    pub fn remove_category(&mut self, category: Option<&str>) -> usize {
        let before = self.folds.len();
        match category {
            Some(category) => self.folds.retain(|fold| &*fold.category != category),
            None => self.folds.clear(),
        }
        before - self.folds.len()
    }

    /// Closes the fold with ID, or opens it. True if there is one.
    pub fn set_closed(&mut self, id: usize, closed: bool) -> bool {
        match self.folds.iter_mut().find(|fold| fold.id == id) {
            Some(fold) => {
                fold.closed = closed;
                true
            }
            None => false,
        }
    }

    /// Returns the folds that cover POSITION, the outermost first: the
    /// longest, and of two as long the older.
    pub fn at(&self, position: usize) -> Vec<&Fold> {
        let mut found: Vec<&Fold> = self
            .folds
            .iter()
            .filter(|fold| fold.covers(position))
            .collect();
        found.sort_by_key(|fold| (std::cmp::Reverse(fold.end - fold.start), fold.id));
        found
    }

    /// Returns the folds that start from FROM up to TO, both included, in
    /// order of their start.
    pub fn starting_in(&self, from: usize, to: usize) -> Vec<&Fold> {
        self.folds
            .iter()
            .filter(|fold| (from..=to).contains(&fold.start))
            .collect()
    }

    /// Moves the folds for N characters inserted at AT, by the rule of the
    /// overlays: `start` moves when the insertion is at or before it, `end`
    /// only when it is strictly before it. Text typed at the end of the line
    /// a fold starts on goes before it, and stays in sight.
    pub fn adjust_for_insert(&mut self, at: usize, n: usize) {
        if n == 0 {
            return;
        }
        for fold in &mut self.folds {
            if fold.start >= at {
                fold.start += n;
            }
            if fold.end > at {
                fold.end += n;
            }
        }
    }

    /// Moves the folds for the deletion of `[from, to)`: each end inside it
    /// lands where it began, and a fold left with no text is removed, as an
    /// overlay is. Undoing the deletion does not bring it back.
    pub fn adjust_for_delete(&mut self, from: usize, to: usize) {
        if from >= to || self.folds.is_empty() {
            return;
        }
        let shift = to - from;
        let moved = |position: usize| -> usize {
            if position <= from {
                position
            } else if position >= to {
                position - shift
            } else {
                from
            }
        };
        for fold in &mut self.folds {
            fold.start = moved(fold.start);
            fold.end = moved(fold.end);
        }
        self.folds.retain(|fold| fold.start < fold.end);
    }
}

impl<B: BufferTrait> Buffer<B> {
    /// Returns the lines FOLD starts and ends on.
    fn fold_lines(&self, fold: &Fold) -> (usize, usize) {
        let len = self.text.len();
        (
            self.text.cursor_1d_to_2d(fold.start.min(len)).0,
            self.text.cursor_1d_to_2d(fold.end.min(len)).0,
        )
    }

    /// Returns whether FOLD, closed, keeps LINE out of sight.
    fn fold_hides(&self, fold: &Fold, line: usize) -> bool {
        let (first, last) = self.fold_lines(fold);
        first < line && line <= last
    }

    /// Returns the lines each closed fold keeps out of sight, with what it
    /// shows in their place: from the line after the one it starts on to the
    /// one it ends on. None for a fold within one line, which hides nothing.
    pub fn hidden_runs(&self) -> Vec<(Range<usize>, Arc<str>)> {
        self.folds
            .iter()
            .filter(|fold| fold.closed)
            .filter_map(|fold| {
                let (first, last) = self.fold_lines(fold);
                (first < last).then(|| (first + 1..last + 1, fold.placeholder.clone()))
            })
            .collect()
    }

    /// Returns whether the fold with ID keeps LINE out of sight when it is
    /// closed, as it may be or not.
    pub fn fold_spans_line(&self, id: usize, line: usize) -> bool {
        self.folds
            .get(id)
            .is_some_and(|fold| self.fold_hides(fold, line))
    }

    /// Returns the ids of the closed folds that keep LINE out of sight.
    pub fn folds_hiding(&self, line: usize) -> Vec<usize> {
        self.folds
            .iter()
            .filter(|fold| fold.closed && self.fold_hides(fold, line))
            .map(|fold| fold.id)
            .collect()
    }

    /// Opens the closed folds that keep a line from FIRST to LAST out of
    /// sight, and closes again those of OPENED that do not: what a search
    /// and a replace do for the match they show, as Emacs opens invisible
    /// text for as long as a search is in it. With no lines, it closes all of
    /// OPENED. Returns the folds now open for those lines, those of OPENED
    /// around them included: what to pass as OPENED for the next match.
    ///
    /// Opened first and closed after, so that what is closed is never around
    /// the lines, and point, on one of them, stays in sight. Closing does not
    /// move point.
    pub fn reveal_lines(
        &mut self,
        lines: Option<(usize, usize)>,
        opened: Vec<usize>,
    ) -> Vec<usize> {
        let mut kept = Vec::new();
        if let Some((first, last)) = lines {
            for line in first..=last {
                for id in self.folds_hiding(line) {
                    self.folds.set_closed(id, false);
                    kept.push(id);
                }
            }
        }
        for id in opened {
            let around = lines.is_some_and(|(first, last)| {
                (first..=last).any(|line| self.fold_spans_line(id, line))
            });
            if around {
                kept.push(id);
            } else {
                self.folds.set_closed(id, true);
            }
        }
        kept
    }

    /// Returns the lines from START to END are on, both kept within the text.
    pub fn lines_of(&self, start: usize, end: usize) -> (usize, usize) {
        let len = self.text.len();
        (
            self.text.cursor_1d_to_2d(start.min(len)).0,
            self.text.cursor_1d_to_2d(end.min(len)).0,
        )
    }

    /// Returns whether point is on a line a closed fold keeps out of sight.
    pub fn point_hidden(&self) -> bool {
        self.folds.any_closed() && !self.folds_hiding(self.text.cursor_pos().0).is_empty()
    }

    /// Adds a closed fold from START to END, in either order and clamped to
    /// the text, showing PLACEHOLDER, and moves point out of it when it
    /// hides point, as [`Self::lift_point`]. Returns its id, or `None` when
    /// both ends are on one line: such a fold would hide nothing.
    pub fn add_fold(
        &mut self,
        start: usize,
        end: usize,
        placeholder: &str,
        category: &str,
    ) -> Option<usize> {
        let len = self.text.len();
        let (start, end) = (start.min(end).min(len), start.max(end).min(len));
        if self.text.cursor_1d_to_2d(start).0 == self.text.cursor_1d_to_2d(end).0 {
            return None;
        }
        let id = self.folds.add(start, end, placeholder, category)?;
        self.lift_point_from(id);
        Some(id)
    }

    /// Closes the fold with ID, and moves point out of it when it is now out
    /// of sight, as [`Self::lift_point`]. True if there is such a fold.
    pub fn close_fold(&mut self, id: usize) -> bool {
        let found = self.folds.set_closed(id, true);
        if found {
            self.lift_point_from(id);
        }
        found
    }

    /// Moves point out of the fold ID when that fold hides it: the one fold
    /// asked about, so that closing a thousand costs a thousand questions.
    fn lift_point_from(&mut self, id: usize) {
        let line = self.text.cursor_pos().0;
        if self
            .folds
            .get(id)
            .is_some_and(|fold| self.fold_hides(fold, line))
        {
            self.lift_point();
        }
    }

    /// Moves point, when it is on a line out of sight, to the end of the
    /// last line drawn above it: the line the fold that hides it starts on,
    /// where its placeholder is. True when it moved. What closing a fold
    /// asks, so that the fold closed around point does not open again at
    /// once, as a fold point is left in does after a command.
    pub fn lift_point(&mut self) -> bool {
        if !self.point_hidden() {
            return false;
        }
        // Up past every run of hidden lines it is in: a run starts after a
        // line, so it never takes the first.
        let runs = self.hidden_runs();
        let mut above = self.text.cursor_pos().0;
        while let Some((run, _)) = runs.iter().find(|(run, _)| run.contains(&above)) {
            above = run.start - 1;
        }
        let end = if above + 1 < self.text.line_count() {
            self.text.cursor_2d_to_1d(above + 1, 0) - 1
        } else {
            self.text.len()
        };
        let (line, column) = self.text.cursor_1d_to_2d(end);
        self.text.cursor_move(line, column);
        self.clamp_point();
        true
    }

    /// Opens every closed fold that keeps point's line out of sight, and
    /// returns how many: what the end of a command does for a command that
    /// left point there -- a jump, a search, an undo, a step to the right
    /// past the end of a folded line -- so that point is always where it is
    /// seen. A move a line at a time steps over the folds instead.
    pub fn reveal_point(&mut self) -> usize {
        if !self.folds.any_closed() {
            return 0;
        }
        let hiding = self.folds_hiding(self.text.cursor_pos().0);
        for id in &hiding {
            self.folds.set_closed(*id, false);
        }
        hiding.len()
    }
}
