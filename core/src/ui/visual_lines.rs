//! Traversing visual rows without laying out the whole buffer. A viewport
//! keeps a logical line and a row within it; motion composes only the lines
//! it crosses, using the same rows as drawing and hit testing.
//!
//! The rows of a line are those its text is folded on where the window wraps,
//! one where it does not, and, in a window, those of the virtual text above
//! it and below it. Only the lines a [`Visibility`] draws have rows: those of
//! the part a buffer is narrowed to, cut at its ends, less those folded away.
//!
//! Design: `doc/architettura-editor.typ, <righe>`.
use super::layout::{Layout, Row, Sideways};
use super::visibility::Visibility;
use super::windows::Window;
use crate::buffer::virtual_text::{Side, VirtualText};
use crate::buffer::{Buffer, BufferTrait, VirtualTextTable};
use std::{cell::RefCell, sync::Arc};

pub const MODE: &str = "visual-line-mode";

/// Returns whether the rows of a window that shows BUF are not its lines, one
/// each: whether BUF wraps its lines, or has rows of virtual text.
pub(crate) fn rows_are_not_lines<B: BufferTrait>(buf: &Buffer<B>) -> bool {
    buf.minor_mode_enabled(MODE) || buf.virtual_text.has_rows()
}

/// A row's address, ordered as it appears in the buffer: its line, and which
/// of the line's rows it is, those of the virtual text above it first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct VisualPoint {
    pub line: usize,
    pub row: usize,
}

/// How the text of a line is laid out on rows.
enum Laid {
    /// Folded at this many cells.
    Wrapped(usize),
    /// On one row, a long one composed for what the window shows of it.
    Whole(Sideways),
}

/// One of a line's rows, before it is composed: a line of virtual text, or
/// the row of its own text at this index.
enum RowOf<'a> {
    Virtual(&'a VirtualText, &'a str),
    Text(usize),
}

pub(crate) struct VisualLines<'a, B: BufferTrait> {
    text: &'a B,
    virtual_text: &'a VirtualTextTable,
    laid: Laid,
    tab_width: usize,
    visibility: Visibility,
    /// Whether the rows of virtual text are among them: in what a window
    /// draws and scrolls through, and not in what point moves over.
    beside: bool,
    // At most one logical line, shared by all the questions in a traversal.
    // Walking a large count does not retain the lines already crossed.
    cached: RefCell<Option<(usize, Arc<Vec<Row>>)>>,
}

impl<'a, B: BufferTrait> VisualLines<'a, B> {
    /// Returns the rows the lines of TEXT take folded at WIDTH cells: those
    /// point moves over.
    pub fn new(
        text: &'a B,
        virtual_text: &'a VirtualTextTable,
        width: usize,
        tab_width: usize,
    ) -> Self {
        Self {
            text,
            virtual_text,
            laid: Laid::Wrapped(width),
            tab_width,
            visibility: Visibility::whole(text.line_count()),
            beside: false,
            cached: RefCell::new(None),
        }
    }

    /// Returns the rows WIN draws of BUF in WIDTH of its cells and scrolls
    /// through, those of virtual text included: the lines folded where BUF
    /// has [`MODE`] on, and otherwise each on a row, scrolled sideways as WIN
    /// is.
    pub fn of(win: &Window, buf: &'a Buffer<B>, width: usize, tab_width: usize) -> Self {
        let mut rows =
            Self::new(&buf.text, &buf.virtual_text, width, tab_width).within(Visibility::of(buf));
        rows.beside = buf.virtual_text.has_rows();
        if !buf.minor_mode_enabled(MODE) {
            rows.laid = Laid::Whole(Sideways {
                scroll_x: win.scroll_x,
                width,
                point: Some(buf.text.cursor_pos()),
            });
        }
        rows
    }

    /// Returns these rows with only the lines VISIBILITY draws: what a
    /// narrowed buffer shows. Every line is drawn otherwise.
    pub fn within(mut self, visibility: Visibility) -> Self {
        self.visibility = visibility;
        self.cached = RefCell::new(None);
        self
    }

    /// Returns the rows the text of LINE takes.
    pub fn line(&self, line: usize) -> Arc<Vec<Row>> {
        if let Some((number, rows)) = &*self.cached.borrow()
            && *number == line
        {
            return rows.clone();
        }
        let rows = Arc::new(match &self.laid {
            Laid::Wrapped(width) => {
                Layout::compose(self.text, self.virtual_text, line, 1, self.tab_width)
                    .rows()
                    .first()
                    .cloned()
                    .map(|row| self.visibility.shape(row).wrap(*width))
                    .unwrap_or_default()
            }
            Laid::Whole(sideways) => Layout::compose_shown_within(
                self.text,
                self.virtual_text,
                &self.visibility,
                line,
                1,
                self.tab_width,
                Some(sideways),
            )
            .rows()
            .to_vec(),
        });
        *self.cached.borrow_mut() = Some((line, rows.clone()));
        rows
    }

    /// Returns how many rows the text of LINE takes.
    fn text_rows(&self, line: usize) -> usize {
        match self.laid {
            Laid::Wrapped(_) => self.line(line).len(),
            Laid::Whole(_) => 1,
        }
    }

    /// Returns the virtual text with rows of its own anchored on LINE, in the
    /// order it is drawn on each side.
    fn anchored(&self, line: usize) -> impl Iterator<Item = (&'a VirtualText, Side, usize)> {
        let (from, to) = if self.beside {
            let start = self.text.cursor_2d_to_1d(line, 0);
            (start, start + self.text.line_length(line) + 1)
        } else {
            (0, 0)
        };
        self.virtual_text
            .rows_between(from, to)
            .filter_map(|entry| {
                let rows = entry.rows.as_ref()?;
                Some((entry, rows.side, rows.count))
            })
    }

    /// Returns how many rows of virtual text are above LINE, and below it.
    fn counts(&self, line: usize) -> (usize, usize) {
        self.anchored(line)
            .fold((0, 0), |(above, below), (_, side, count)| match side {
                Side::Above => (above + count, below),
                Side::Below => (above, below + count),
            })
    }

    /// Returns how many rows LINE takes, those beside it included.
    fn height(&self, line: usize) -> usize {
        let (above, below) = self.counts(line);
        above + self.text_rows(line) + below
    }

    /// Returns every row of LINE from the top, none composed.
    fn rows_of(&self, line: usize) -> impl Iterator<Item = RowOf<'a>> {
        let beside = |wanted: Side| {
            self.anchored(line)
                .filter(move |(_, side, _)| *side == wanted)
                .flat_map(|(entry, _, _)| {
                    entry
                        .text
                        .split('\n')
                        .map(move |text| RowOf::Virtual(entry, text))
                })
        };
        beside(Side::Above)
            .chain((0..self.text_rows(line)).map(RowOf::Text))
            .chain(beside(Side::Below))
    }

    /// Returns ROW, one of those of LINE, composed.
    fn composed(&self, line: usize, row: RowOf<'_>) -> Row {
        match row {
            RowOf::Text(index) => self.line(line)[index].clone(),
            RowOf::Virtual(entry, text) => {
                let (edge, wrapped) = match self.laid {
                    Laid::Wrapped(width) => (width, true),
                    Laid::Whole(sideways) => (sideways.scroll_x + sideways.width, false),
                };
                let fill = entry.rows.as_ref().map_or("", |rows| &*rows.fill);
                Row::beside(line, text, fill, entry.face, edge, self.tab_width, wrapped)
            }
        }
    }

    pub fn normalize(&self, at: VisualPoint) -> VisualPoint {
        let line = self.visibility.nearest(at.line);
        // From a line not drawn, the next one drawn, from its first row; past
        // the last, the row is kept, as far down that line as it goes.
        let row = if line > at.line { 0 } else { at.row };
        VisualPoint {
            line,
            row: row.min(self.height(line).saturating_sub(1)),
        }
    }

    /// Returns the row (LINE, COLUMN) is drawn on, and its cell there.
    pub fn position(&self, line: usize, column: usize) -> (VisualPoint, usize) {
        let rows = self.line(line);
        let index = rows
            .iter()
            .position(|row| row.contains(column))
            .unwrap_or_else(|| rows.len().saturating_sub(1));
        let cell = rows.get(index).map_or(0, |row| row.to_screen(column));
        let row = self.counts(line).0 + index;
        (VisualPoint { line, row }, cell)
    }

    pub fn end(&self) -> VisualPoint {
        let line = self.visibility.nearest(self.visibility.last_line());
        VisualPoint {
            line,
            row: self.height(line).saturating_sub(1),
        }
    }

    pub fn advance(&self, at: VisualPoint, delta: isize) -> VisualPoint {
        let mut at = self.normalize(at);
        let mut remaining = delta.unsigned_abs();
        while remaining > 0 {
            if delta >= 0 {
                let last = self.height(at.line).saturating_sub(1);
                let available = last.saturating_sub(at.row);
                if remaining <= available {
                    at.row += remaining;
                    break;
                }
                let Some(next) = self.visibility.next_shown(at.line + 1) else {
                    at.row = last;
                    break;
                };
                remaining -= available + 1;
                at.line = next;
                at.row = 0;
            } else {
                if remaining <= at.row {
                    at.row -= remaining;
                    break;
                }
                let Some(previous) = at
                    .line
                    .checked_sub(1)
                    .and_then(|line| self.visibility.previous_shown(line))
                else {
                    at.row = 0;
                    break;
                };
                remaining -= at.row + 1;
                at.line = previous;
                at.row = self.height(at.line).saturating_sub(1);
            }
        }
        at
    }

    pub fn compose(&self, at: VisualPoint, height: usize) -> Layout {
        if height == 0 {
            return Layout::default();
        }
        let at = self.normalize(at);
        let mut rows = Vec::new();
        for line in self.visibility.lines_from(at.line) {
            if rows.len() >= height {
                break;
            }
            let skip = if line == at.line { at.row } else { 0 };
            let remaining = height - rows.len();
            rows.extend(
                self.rows_of(line)
                    .skip(skip)
                    .take(remaining)
                    .map(|row| self.composed(line, row)),
            );
        }
        Layout::from_rows(rows)
    }

    /// Returns how many rows come before AT, a line counted as one however
    /// many it is folded on: the place in the buffer two windows that scroll
    /// together have in common, whatever the width of each.
    pub fn rank(&self, at: VisualPoint) -> usize {
        let at = self.normalize(at);
        let (above, _) = self.counts(at.line);
        let within = if at.row <= above {
            at.row
        } else {
            // On the line's text, however far down it, or below it.
            above + (at.row - above + 1).saturating_sub(self.text_rows(at.line))
        };
        let start = self.text.cursor_2d_to_1d(at.line, 0);
        let passed: usize = self
            .shown_anchors()
            .take_while(|(entry, _)| entry.at < start)
            .map(|(_, count)| count)
            .sum();
        self.visibility.rank(at.line) + passed + within
    }

    /// Returns the row RANK rows from the first, counted as [`Self::rank`]
    /// counts, or the last when there are not so many.
    pub fn at_rank(&self, rank: usize) -> VisualPoint {
        // The rows of virtual text before the line looked at, and the last
        // line looked at: each is, once.
        let mut passed = 0;
        let mut looked_at = None;
        for (entry, _) in self.shown_anchors() {
            let (line, _) = self.text.cursor_1d_to_2d(entry.at);
            if looked_at.replace(line) == Some(line) {
                continue;
            }
            let first = self.visibility.rank(line) + passed;
            if rank < first {
                break;
            }
            let (above, below) = self.counts(line);
            let within = rank - first;
            if within <= above {
                return VisualPoint { line, row: within };
            }
            if within <= above + below {
                let row = within + self.text_rows(line) - 1;
                return VisualPoint { line, row };
            }
            passed += above + below;
        }
        let rank = rank - passed;
        if rank >= self.visibility.count() {
            return self.end();
        }
        VisualPoint {
            line: self.visibility.line_at(rank),
            row: 0,
        }
    }

    /// Returns the virtual text with rows of its own on the lines drawn, in
    /// order, each with how many it has.
    fn shown_anchors(&self) -> impl Iterator<Item = (&'a VirtualText, usize)> {
        let to = if self.beside { usize::MAX } else { 0 };
        self.virtual_text
            .rows_between(0, to)
            .filter(|entry| {
                self.visibility.is_whole()
                    || self
                        .visibility
                        .is_shown(self.text.cursor_1d_to_2d(entry.at).0)
            })
            .filter_map(|entry| Some((entry, entry.rows.as_ref()?.count)))
    }
}
