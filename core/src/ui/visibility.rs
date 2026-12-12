//! What of a buffer's lines a window may draw: those of the part it is
//! narrowed to, cut at its two ends, less the runs of whole lines its closed
//! folds keep out of sight. Drawing, scrolling and motion by rows walk the
//! lines through here, so that a line not shown takes no row and a scroll
//! counts only the lines that are.
//!
//! Design: `doc/architettura-editor.typ, <restrizione>`, and
//! `doc/architettura-editor.typ, <fold>` for the folds.
use crate::buffer::{Buffer, BufferTrait};
use crate::ui::Face;
use crate::ui::layout::Row;
use std::ops::Range;
use std::sync::Arc;

/// The face a closed fold's placeholder is drawn in.
pub const PLACEHOLDER_FACE: Face = Face::COMMENT;

/// The lines of a buffer a window may draw, and the columns of the first and
/// the last of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Visibility {
    /// The first line that may be drawn, and the column its text starts at.
    first: usize,
    first_column: usize,
    /// The last line that may be drawn, and the column its text stops at,
    /// when it stops before the line's end.
    last: usize,
    last_column: Option<usize>,
    /// Runs of whole lines between them not drawn: sorted, apart, none
    /// empty, none taking the first line. The last may be in one: a fold
    /// that runs to the end of the buffer hides it.
    hidden: Vec<Range<usize>>,
    /// What is drawn after the line above each run, in the same order: the
    /// placeholder of the fold that starts the run.
    placeholders: Vec<Arc<str>>,
}

impl Visibility {
    /// Returns what a buffer of LINE_COUNT lines, neither narrowed nor
    /// folded, shows: all of it.
    pub fn whole(line_count: usize) -> Self {
        Self {
            first: 0,
            first_column: 0,
            last: line_count.saturating_sub(1),
            last_column: None,
            hidden: Vec::new(),
            placeholders: Vec::new(),
        }
    }

    /// Returns what BUF shows: the lines of the part it is narrowed to, less
    /// those its closed folds hide.
    pub fn of<B: BufferTrait>(buf: &Buffer<B>) -> Self {
        let (begv, zv) = (buf.begv(), buf.zv());
        let shown = if begv == 0 && zv == buf.text.len() {
            Self::whole(buf.text.line_count())
        } else {
            let (first, first_column) = buf.text.cursor_1d_to_2d(begv);
            let (last, last_column) = buf.text.cursor_1d_to_2d(zv);
            Self {
                first,
                first_column,
                last,
                last_column: Some(last_column),
                hidden: Vec::new(),
                placeholders: Vec::new(),
            }
        };
        if buf.folds.any_closed() {
            shown.hiding(buf.hidden_runs())
        } else {
            shown
        }
    }

    /// Returns this with the lines in each of RUNS kept out of sight as well,
    /// those that are not already, each with the text to draw after the line
    /// above it: what the closed folds ask. The first line stays drawn
    /// whatever RUNS says, as the start of what is shown, and of runs that
    /// overlap the outermost's text is drawn.
    pub fn hiding(mut self, runs: impl IntoIterator<Item = (Range<usize>, Arc<str>)>) -> Self {
        let held = std::mem::take(&mut self.hidden)
            .into_iter()
            .zip(std::mem::take(&mut self.placeholders));
        let mut runs: Vec<(Range<usize>, Arc<str>)> = runs
            .into_iter()
            .chain(held)
            .map(|(run, text)| {
                (
                    run.start.max(self.first + 1)..run.end.min(self.last + 1),
                    text,
                )
            })
            .filter(|(run, _)| run.start < run.end)
            .collect();
        // The outermost first of those that start together: it is the one
        // seen.
        runs.sort_by_key(|(run, _)| (run.start, std::cmp::Reverse(run.end)));
        for (run, text) in runs {
            match self.hidden.last_mut() {
                Some(previous) if run.start <= previous.end => {
                    previous.end = previous.end.max(run.end);
                }
                _ => {
                    self.hidden.push(run);
                    self.placeholders.push(text);
                }
            }
        }
        self
    }

    /// Returns what is drawn after LINE: the placeholder of the fold that
    /// hides the lines below it, when one does.
    pub fn placeholder(&self, line: usize) -> Option<&str> {
        let at = self.hidden.partition_point(|run| run.start <= line);
        self.hidden
            .get(at)
            .filter(|run| run.start == line + 1)
            .and_then(|_| self.placeholders.get(at))
            .map(|text| &**text)
    }

    /// Returns ROW, composed whole from its line, as it is drawn here: cut
    /// at the ends of a narrowing, and followed by the placeholder of a fold
    /// that starts on its line.
    pub(crate) fn shape(&self, row: Row) -> Row {
        let (first, last) = self.columns(row.line);
        let row = row.cut(first, last);
        match self.placeholder(row.line) {
            Some(text) => row.append(text, PLACEHOLDER_FACE),
            None => row,
        }
    }

    /// Returns whether every line is drawn, whole: what a buffer neither
    /// narrowed nor folded shows, which is drawn as it always was.
    pub fn is_whole(&self) -> bool {
        self.first == 0
            && self.first_column == 0
            && self.last_column.is_none()
            && self.hidden.is_empty()
    }

    /// Returns whether a run of lines is hidden: whether the lines drawn
    /// are not the lines from the first to the last.
    pub fn hides_lines(&self) -> bool {
        !self.hidden.is_empty()
    }

    /// Returns the first line drawn.
    pub fn first_line(&self) -> usize {
        self.first
    }

    /// Returns the last line that may be drawn: the last line of the part
    /// a buffer is narrowed to, which a fold may still hide.
    pub fn last_line(&self) -> usize {
        self.last
    }

    /// Returns the run of hidden lines LINE is in, if it is in one.
    fn run_of(&self, line: usize) -> Option<&Range<usize>> {
        let at = self.hidden.partition_point(|run| run.end <= line);
        self.hidden.get(at).filter(|run| run.contains(&line))
    }

    /// Returns whether LINE is drawn.
    pub fn is_shown(&self, line: usize) -> bool {
        (self.first..=self.last).contains(&line) && self.run_of(line).is_none()
    }

    /// Returns the first line drawn at LINE or after it.
    pub fn next_shown(&self, line: usize) -> Option<usize> {
        let line = line.max(self.first);
        let line = self.run_of(line).map_or(line, |run| run.end);
        (line <= self.last).then_some(line)
    }

    /// Returns the last line drawn at LINE or before it.
    pub fn previous_shown(&self, line: usize) -> Option<usize> {
        let line = line.min(self.last);
        if line < self.first {
            return None;
        }
        // A run never takes the first line, so the line before one is drawn.
        Some(self.run_of(line).map_or(line, |run| run.start - 1))
    }

    /// Returns the line drawn nearest LINE: LINE itself, or the next one
    /// drawn, or the last one when none follows.
    pub fn nearest(&self, line: usize) -> usize {
        self.next_shown(line)
            .or_else(|| self.previous_shown(line))
            .unwrap_or(self.first)
    }

    /// Returns the lines drawn from LINE on, in order.
    pub fn lines_from(&self, line: usize) -> impl Iterator<Item = usize> + '_ {
        std::iter::successors(self.next_shown(line), move |line| self.next_shown(line + 1))
    }

    /// Returns the columns of LINE that are drawn: where its text starts,
    /// and where it stops when that is before its end.
    pub fn columns(&self, line: usize) -> (usize, Option<usize>) {
        (
            if line == self.first {
                self.first_column
            } else {
                0
            },
            if line == self.last {
                self.last_column
            } else {
                None
            },
        )
    }

    /// Returns how many lines are drawn.
    pub fn count(&self) -> usize {
        self.last + 1 - self.first - self.hidden.iter().map(|run| run.len()).sum::<usize>()
    }

    /// Returns how many lines drawn come before LINE: a line's row in a
    /// window that starts at the first, and the number a scroll counts in.
    /// A line not drawn has the rank of the next one that is.
    pub fn rank(&self, line: usize) -> usize {
        let line = line.clamp(self.first, self.last + 1);
        let hidden: usize = self
            .hidden
            .iter()
            .take_while(|run| run.start < line)
            .map(|run| run.end.min(line) - run.start)
            .sum();
        line - self.first - hidden
    }

    /// Returns the line drawn whose rank is RANK, or the last one drawn when
    /// there are not so many: the inverse of [`Self::rank`].
    pub fn line_at(&self, rank: usize) -> usize {
        let mut line = self.first.saturating_add(rank);
        for run in &self.hidden {
            if run.start > line {
                break;
            }
            line = line.saturating_add(run.len());
        }
        if line > self.last {
            self.previous_shown(self.last).unwrap_or(self.first)
        } else {
            line
        }
    }
}

/// The lines a window's rows show, from its first line, as many as it has
/// rows: those its highlights are worked out for. Where closed folds hide
/// lines among them, the last is further down than the window is high, and
/// the lines hidden are passed over.
#[derive(Clone, Debug)]
pub struct DrawnLines {
    /// The first line, and the line after the last.
    pub first: usize,
    pub end: usize,
    /// What the buffer shows, when a fold hides some of it; `None` when the
    /// lines from the first to the last are all drawn.
    shown: Option<Visibility>,
}

impl DrawnLines {
    /// Returns the lines of BUF that ROWS rows show from line FIRST, a row a
    /// line: the rows a wrapped line takes besides are not counted, so that
    /// a window that wraps asks for more lines than it draws, not fewer.
    pub fn of<B: BufferTrait>(buf: &Buffer<B>, first: usize, rows: usize) -> Self {
        let count = buf.text.line_count();
        if rows == 0 || !buf.folds.any_closed() {
            return Self {
                first,
                end: first.saturating_add(rows).min(count),
                shown: None,
            };
        }
        let shown = Visibility::of(buf);
        let end = (shown.line_at(shown.rank(first) + rows - 1) + 1)
            .min(count)
            .max(first);
        Self {
            first,
            end,
            shown: Some(shown),
        }
    }

    /// Returns whether LINE is one of them.
    pub fn shows(&self, line: usize) -> bool {
        (self.first..self.end).contains(&line)
            && self.shown.as_ref().is_none_or(|shown| shown.is_shown(line))
    }

    /// Returns them, in order.
    pub fn lines(&self) -> Vec<usize> {
        match &self.shown {
            None => (self.first..self.end).collect(),
            Some(shown) => shown
                .lines_from(self.first)
                .take_while(|line| *line < self.end)
                .collect(),
        }
    }
}
