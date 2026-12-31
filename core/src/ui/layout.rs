//! What a window's rows say, and how a column of the buffer maps to a cell of
//! the screen and back: a Tab drawn to the next stop, a wide character across
//! two cells, and virtual text between them, or on rows of its own.
//!
//! Design: `doc/architettura-editor.typ, <righe>`.
use crate::buffer::virtual_text::VirtualText;
use crate::buffer::{BufferTrait, VirtualTextTable};
use crate::ui::visibility::Visibility;
use crate::ui::width::{char_cells, cut};
use crate::ui::{Face, Highlight, Style};
use std::collections::HashMap;
use std::ops::ControlFlow;
use std::sync::Arc;

/// How many cells a Tab reaches to, mode by mode: a mode's own `tab-width`
/// property, or the variable, read once a frame before any lock is taken.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TabWidths {
    /// What a mode with none of its own has.
    pub default: usize,
    /// The modes that have their own.
    pub by_mode: HashMap<String, usize>,
}

impl Default for TabWidths {
    fn default() -> Self {
        Self {
            default: DEFAULT_TAB_WIDTH,
            by_mode: HashMap::new(),
        }
    }
}

impl TabWidths {
    /// Returns the width of a Tab in MODE.
    pub fn of(&self, mode: &str) -> usize {
        self.by_mode.get(mode).copied().unwrap_or(self.default)
    }
}

/// How many cells a Tab reaches to when nothing says otherwise: what the
/// `indent` module gives `tab-width`.
pub const DEFAULT_TAB_WIDTH: usize = 4;

/// The widest a Tab is drawn, however wide it is set: wider has no use, and
/// a mistaken million would make one Tab a million spaces a frame.
pub const MAX_TAB_WIDTH: usize = 64;

/// What the first cell of a row shows when the view is scrolled past some of
/// it, and the last when the row goes on past the window, as Emacs's `$`:
/// drawn over the text there, in the `truncation-indicator` face.
pub const TRUNCATION_INDICATOR: char = '$';

/// How many characters a line has before it is composed only around what a
/// window shows of it, and point: a shorter line is composed whole.
pub const LONG_LINE: usize = 4096;

/// What a window shows of its lines sideways: WIDTH cells from SCROLL_X, and
/// point's line and column. A line longer than [`LONG_LINE`] is composed for
/// these alone, a width to each side of the view, so that a frame costs what
/// the window shows of it, not the length of the line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sideways {
    pub scroll_x: usize,
    pub width: usize,
    pub point: Option<(usize, usize)>,
}

/// The columns a row of a long line was composed for: from FIRST, whose cell,
/// before the virtual text there, is FIRST_CELL, to END, where END_CELL is
/// reached. A column outside them is counted as one cell past the edge it is
/// beyond, which only the cells off the window are; the columns in EXACT,
/// point's and those a narrowing starts and ends at, have their own cell and
/// width, counted.
#[derive(Clone, Debug, PartialEq)]
struct Part {
    first: usize,
    first_cell: usize,
    end: usize,
    end_cell: usize,
    exact: Vec<(usize, usize, usize)>,
}

impl Part {
    /// Returns the cell and width counted for COLUMN, when it is one of the
    /// columns counted exactly.
    fn exact(&self, column: usize) -> Option<(usize, usize)> {
        self.exact
            .iter()
            .find(|(at, _, _)| *at == column)
            .map(|(_, cell, cells)| (*cell, *cells))
    }
}

/// One row of a window, composed: the text it shows, with Tabs drawn as the
/// spaces they reach across, and where each column of the line is on it.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// Which line of the buffer this row shows.
    pub line: usize,
    /// Everything on the row, in screen order, before any sideways scrolling.
    pub text: String,
    /// Where each column of the line is drawn: the cell it begins at and how
    /// many it takes. `None` when every column is the one cell of the same
    /// number, which is most rows, and costs nothing to keep.
    columns: Option<Arc<Vec<(usize, usize)>>>,
    /// How many columns the line has.
    length: usize,
    /// How many cells the row takes, virtual text included.
    cells: usize,
    /// Faces the virtual text asked for, as cell spans on this row. Empty for
    /// a row with no virtual text, which is the ordinary case.
    faces: Vec<(usize, usize, Face)>,
    /// The cells of the composed logical line this visual row shows.
    from: usize,
    to: usize,
    /// Its index within the logical line, and whether it is the final row.
    pub continuation: usize,
    last: bool,
    wrapped: bool,
    /// The last column point can be on, when the line is drawn only up to
    /// it: the end of the part a buffer is narrowed to. `None` for a line
    /// drawn to its end.
    limit: Option<usize>,
    /// The cell a fold's placeholder starts at, when one is drawn after the
    /// line: where point at the end of the line is drawn, in front of it, as
    /// the line ends there. `None` for a row without one.
    tail: Option<usize>,
    /// The cell of the line `text` begins at: `from`, but for the row of a
    /// long line, whose text begins where its part does.
    text_from: usize,
    /// The columns composed, for the row of a long line: `None` for a line
    /// composed whole, and then `columns` counts from its first.
    part: Option<Part>,
    /// Whether it is a row of virtual text, drawn above its line or below it:
    /// it shows no column of the line, and `to` is where its own text ends,
    /// short of what fills it to the window's edge.
    is_virtual: bool,
}

impl Row {
    /// Returns a row that is exactly its line, a column to a cell.
    fn plain(line: usize, text: String) -> Self {
        let length = text.chars().count();
        Self {
            line,
            text,
            columns: None,
            length,
            cells: length,
            faces: Vec::new(),
            from: 0,
            to: length,
            continuation: 0,
            last: true,
            wrapped: false,
            limit: None,
            tail: None,
            text_from: 0,
            part: None,
            is_virtual: false,
        }
    }

    /// Returns a row of virtual text to draw beside LINE: TEXT, then FILL
    /// over and over up to cell EDGE, where the window ends, all of it in
    /// FACE. WRAPPED says whether it is in a window that wraps, which is
    /// never scrolled sideways.
    pub(crate) fn beside(
        line: usize,
        text: &str,
        fill: &str,
        face: Face,
        edge: usize,
        tab_width: usize,
        wrapped: bool,
    ) -> Self {
        let mut row = Composer {
            text: String::new(),
            cells: 0,
            tab_width: tab_width.clamp(1, MAX_TAB_WIDTH),
        };
        text.chars().for_each(|c| row.push(c));
        let to = row.cells;
        // As many whole times as it takes, and nothing of a wide character
        // that would cross the edge.
        'filling: while row.cells < edge {
            let before = row.cells;
            for c in fill.chars() {
                if row.cells + char_cells(c) > edge {
                    break 'filling;
                }
                row.push(c);
            }
            if row.cells == before {
                // Nothing that takes a cell.
                break;
            }
        }
        Self {
            columns: None,
            length: 0,
            cells: row.cells,
            faces: if row.cells > 0 {
                vec![(0, row.cells, face)]
            } else {
                Vec::new()
            },
            to,
            wrapped,
            is_virtual: true,
            ..Self::plain(line, row.text)
        }
    }

    /// Returns whether this row shows text of LINE: whether it is one of its
    /// own rows, and not one of virtual text beside it.
    pub fn shows(&self, line: usize) -> bool {
        self.line == line && !self.is_virtual
    }

    /// Returns whether this row is of virtual text, and shows no text of its
    /// line.
    pub fn is_virtual(&self) -> bool {
        self.is_virtual
    }

    /// Returns whether a line of the buffer starts on this row: the row its
    /// number and its signs are drawn beside.
    pub fn starts_line(&self) -> bool {
        self.continuation == 0 && !self.is_virtual
    }

    /// Returns the first column composed and its cell: 0 and 0 but for the
    /// row of a long line.
    fn origin(&self) -> (usize, usize) {
        self.part
            .as_ref()
            .map_or((0, 0), |part| (part.first, part.first_cell))
    }

    /// Returns where the row of a long line is composed up to, when that is
    /// before the end of the line.
    fn cut_short(&self) -> Option<&Part> {
        self.part.as_ref().filter(|part| part.end < self.length)
    }

    /// Returns the text drawn from cell SCROLL_X of the row, WIDTH cells of
    /// it: blank where the row of a long line was not composed, which is
    /// never where its window looks.
    fn shown(&self, scroll_x: usize, width: usize) -> String {
        let at = scroll_x + self.from;
        if at >= self.text_from {
            return cut(&self.text, at - self.text_from, width);
        }
        let blank = (self.text_from - at).min(width);
        let mut text = " ".repeat(blank);
        text.push_str(&cut(&self.text, 0, width - blank));
        text
    }

    /// Returns the cell buffer column COLUMN is drawn at: the first of a Tab's
    /// or a wide character's.
    ///
    /// Virtual text anchored at a column is drawn before it, so the column
    /// maps past the virtual text, onto its own character: point is never
    /// drawn inside virtual text. A column past the end of the line maps past
    /// the end of the row, one cell per column.
    pub fn to_screen(&self, column: usize) -> usize {
        self.line_cell(column).saturating_sub(self.from)
    }

    fn line_cell(&self, column: usize) -> usize {
        if let Some(part) = &self.part {
            if let Some((cell, _)) = part.exact(column) {
                return cell;
            }
            if column < part.first {
                return part.first_cell.saturating_sub(part.first - column);
            }
        }
        if let Some(part) = self.cut_short()
            && column >= part.end
        {
            return part.end_cell + (column - part.end);
        }
        let (first, first_cell) = self.origin();
        let Some(columns) = &self.columns else {
            return first_cell + (column - first);
        };
        match columns.get(column - first) {
            Some((start, _)) => *start,
            // The end of a folded line: in front of the placeholder.
            None if column == self.length
                && let Some(tail) = self.tail =>
            {
                tail
            }
            // Past the end of the line, one cell per column, and not clamped:
            // a selection runs one column past a line's end to show the
            // newline as selected.
            None => self.cells + (column - self.length),
        }
    }

    /// Returns how many cells buffer column COLUMN takes: one past the end of
    /// the line, where point can be.
    pub fn cells_at(&self, column: usize) -> usize {
        if let Some((_, cells)) = self.part.as_ref().and_then(|part| part.exact(column)) {
            return cells.max(1);
        }
        let (first, _) = self.origin();
        self.columns
            .as_ref()
            .and_then(|columns| columns.get(column.checked_sub(first)?))
            .map_or(1, |(_, cells)| (*cells).max(1))
    }

    /// Returns the buffer column cell SCREEN is on.
    ///
    /// Every cell of a Tab or a wide character answers its column. A cell
    /// inside virtual text answers the column the text is anchored at: a click
    /// on virtual text puts point on the character it is in front of.
    pub fn to_buffer(&self, screen: usize) -> usize {
        let column = self.buffer_at(self.from.saturating_add(screen));
        let column = if !self.wrapped {
            column
        } else if self.last {
            column.min(self.length)
        } else {
            column.min(self.last_column())
        };
        self.limit.map_or(column, |limit| column.min(limit))
    }

    fn buffer_at(&self, screen: usize) -> usize {
        if let Some(part) = &self.part
            && screen < part.first_cell
        {
            return part.first.saturating_sub(part.first_cell - screen);
        }
        if let Some(part) = self.cut_short()
            && screen >= part.end_cell
        {
            return part.end + (screen - part.end_cell);
        }
        let (first, first_cell) = self.origin();
        let Some(columns) = &self.columns else {
            return first + (screen - first_cell);
        };
        // The first column that ends past SCREEN: the one SCREEN is on, or,
        // when SCREEN is in virtual text, the one the text is in front of.
        let at = columns.partition_point(|(start, cells)| start + cells <= screen);
        if at < columns.len() {
            return first + at;
        }
        if let Some(part) = self.cut_short() {
            return part.end;
        }
        if screen < self.cells {
            // Virtual text at the end of the line, anchored there.
            return self.length;
        }
        // Past the end of the row, one column per cell, so that this stays
        // the inverse of `to_screen` outside the text as well as inside it.
        self.length + (screen - self.cells)
    }

    /// Returns the first and last positions point can occupy on this row.
    pub fn first_column(&self) -> usize {
        self.buffer_at(self.from).min(self.length)
    }

    pub fn last_column(&self) -> usize {
        if self.last {
            self.limit.unwrap_or(self.length)
        } else {
            self.buffer_at(self.to.saturating_sub(1)).min(self.length)
        }
    }

    /// Returns whether COLUMN is displayed on this row, rather than on one
    /// of the other rows of the same logical line.
    pub fn contains(&self, column: usize) -> bool {
        if self.is_virtual {
            return false;
        }
        let cell = self.line_cell(column);
        cell >= self.from && (self.last || cell < self.to)
    }

    /// Returns whether a span of the line's columns from START to END takes in
    /// the end of this row: the newline, on the last row of its line, and the
    /// last cell shown on a row the line goes on below, or that a narrowing
    /// cuts.
    fn ended_by(&self, start: usize, end: usize) -> bool {
        if self.last && self.limit.is_none() {
            end > self.length
        } else {
            self.line_cell(start) < self.to && self.line_cell(end) >= self.to
        }
    }

    /// Maps a cell on this row back to the unwrapped composed line. Mouse
    /// handling uses this before doing its existing cell-to-buffer mapping.
    /// A row of virtual text answers the same cell of the line it is beside.
    pub fn line_screen(&self, screen: usize) -> usize {
        if self.is_virtual {
            return screen;
        }
        self.line_cell(self.to_buffer(screen))
    }

    /// Returns this row showing only the columns of its line from FIRST,
    /// and up to LAST when there is one: the ends of the part a buffer is
    /// narrowed to, on the line each is on. The cells before and after are
    /// not drawn, and the row is placed from FIRST's cell, as a continuation
    /// of a wrapped line is from its own.
    pub(crate) fn cut(self, first: usize, last: Option<usize>) -> Self {
        if first == 0 && last.is_none() {
            return self;
        }
        let last = last.map(|last| last.max(first));
        let from = self.line_cell(first).min(self.cells);
        let to = last
            .map_or(self.cells, |last| self.line_cell(last))
            .clamp(from, self.cells);
        let mut text = String::new();
        let mut cell = self.text_from;
        for c in self.text.chars() {
            let next = cell + char_cells(c);
            if cell >= from && next <= to {
                text.push(c);
            }
            cell = next;
        }
        let faces = self
            .faces
            .iter()
            .filter_map(|(start, end, face)| {
                let a = (start + self.from).max(from);
                let b = (end + self.from).min(to);
                (a < b).then(|| (a - from, b - from, *face))
            })
            .collect();
        Self {
            text,
            faces,
            from,
            to,
            limit: last,
            text_from: from.max(self.text_from),
            ..self
        }
    }

    /// Returns this row with TEXT drawn after the end of its line in FACE,
    /// as virtual text anchored at the line's end is: the placeholder of a
    /// fold that starts on the line. Nothing changes on a row cut before the
    /// end of its line, which does not reach it.
    pub(crate) fn append(mut self, text: &str, face: Face) -> Self {
        if text.is_empty() || self.to != self.cells || self.cut_short().is_some() {
            return self;
        }
        // Each column where it was, made explicit: a column past the end of
        // the line now maps past the text added, as past virtual text.
        if self.columns.is_none() {
            let (first, first_cell) = self.origin();
            self.columns = Some(Arc::new(
                (first..self.length)
                    .map(|column| (first_cell + column - first, 1))
                    .collect(),
            ));
        }
        let start = self.cells;
        self.tail = Some(start);
        for c in text.chars() {
            // One line of text: what would break it, or reach a Tab stop,
            // is a space.
            let c = if c.is_control() { ' ' } else { c };
            self.text.push(c);
            self.cells += char_cells(c);
        }
        self.faces
            .push((start - self.from, self.cells - self.from, face));
        self.to = self.cells;
        self
    }

    /// Splits a composed line at whitespace when possible. The column map is
    /// shared by its continuations, so a long line does not copy it per row.
    ///
    /// A row [`Self::cut`] at the start of a narrowing is split from where it
    /// was cut, and its last continuation ends where it was cut.
    pub(crate) fn wrap(self, width: usize) -> Vec<Self> {
        let width = width.max(1);
        let chars: Vec<_> = self.text.char_indices().collect();
        let mut ranges = Vec::new();
        let (mut at, mut cell) = (0, self.text_from);
        while at < chars.len() {
            let (start, from) = (at, cell);
            let mut word_break = None;
            while at < chars.len() {
                let c = chars[at].1;
                let size = char_cells(c);
                if cell + size > from + width && cell > from {
                    break;
                }
                cell += size;
                at += 1;
                if c.is_whitespace() {
                    word_break = Some((at, cell));
                }
            }
            // Back to the last blank when a word would be cut, and when the
            // row is full up to a blank, which would begin the next row: a
            // word that fills a row to its edge goes down whole, as `fold -s`
            // takes it, rather than leave the next row indented by a space.
            if at < chars.len()
                && let Some((next, end)) = word_break
                && (next < at || !chars[at].1.is_whitespace())
            {
                at = next;
                cell = end;
            }
            let byte_start = chars[start].0;
            let byte_end = chars.get(at).map_or(self.text.len(), |(byte, _)| *byte);
            ranges.push((byte_start, byte_end, from, cell));
        }
        // Point at an exact-width end of line needs a cell of its own.
        if ranges.is_empty() || ranges.last().is_some_and(|r| r.3 - r.2 >= width) {
            ranges.push((self.text.len(), self.text.len(), self.to, self.to));
        }
        let last = ranges.len() - 1;
        ranges
            .into_iter()
            .enumerate()
            .map(|(index, (a, b, from, to))| Self {
                text: self.text[a..b].to_string(),
                columns: self.columns.clone(),
                faces: self
                    .faces
                    .iter()
                    .filter_map(|(start, end, face)| {
                        // The faces of the row being split are counted from
                        // its own first cell.
                        let a = (start + self.from).max(from);
                        let b = (end + self.from).min(to);
                        (a < b).then(|| (a - from, b - from, *face))
                    })
                    .collect(),
                from,
                to,
                continuation: index,
                last: index == last,
                wrapped: true,
                line: self.line,
                length: self.length,
                cells: self.cells,
                limit: self.limit,
                tail: self.tail,
                text_from: from,
                part: self.part.clone(),
                is_virtual: false,
            })
            .collect()
    }

    /// Returns whether the row goes on past the left edge of a view scrolled
    /// by SCROLL_X and WIDTH wide, and past its right edge: where it does, the
    /// edge's cell shows [`TRUNCATION_INDICATOR`]. A wrapped row never does.
    pub fn truncated(&self, scroll_x: usize, width: usize) -> (bool, bool) {
        if self.wrapped {
            return (false, false);
        }
        // The cells drawn, which a row cut at a narrowing has fewer of.
        let cells = self.to - self.from;
        (scroll_x > 0 && cells > 0, cells > scroll_x + width)
    }

    /// Returns the faces the virtual text on this row asked for, as
    /// highlights at ROW.
    fn virtual_highlights(&self, row: usize) -> impl Iterator<Item = Highlight> + '_ {
        self.faces.iter().map(move |(start, end, face)| Highlight {
            row,
            start_col: *start,
            end_col: *end,
            face: *face,
            style: None,
        })
    }
}

/// The rows a window is showing, composed from its buffer's lines.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    rows: Vec<Row>,
}

impl Layout {
    /// Composes the rows of the buffer lines from FIRST_LINE, HEIGHT of them,
    /// with a Tab reaching to the next multiple of TAB_WIDTH.
    ///
    /// VIRTUAL_TEXT is asked once per row, not once per character.
    pub fn compose<B: BufferTrait>(
        text: &B,
        virtual_text: &VirtualTextTable,
        first_line: usize,
        height: usize,
        tab_width: usize,
    ) -> Self {
        Self::compose_within(text, virtual_text, first_line, height, tab_width, None)
    }

    /// Composes the rows [`Self::compose`] does, a line longer than
    /// [`LONG_LINE`] only around what SIDEWAYS says the window shows of it.
    pub fn compose_within<B: BufferTrait>(
        text: &B,
        virtual_text: &VirtualTextTable,
        first_line: usize,
        height: usize,
        tab_width: usize,
        sideways: Option<&Sideways>,
    ) -> Self {
        Self::compose_from(
            text,
            virtual_text,
            first_line,
            height,
            tab_width,
            sideways,
            |_| (0, None),
        )
    }

    /// Composes the rows of [`Self::compose_within`], the window of a long
    /// line beginning at the cell of the first column COLUMNS gives for it:
    /// where a narrowing starting on the line begins to draw it, as the last
    /// is where one ending on it stops.
    fn compose_from<B: BufferTrait>(
        text: &B,
        virtual_text: &VirtualTextTable,
        first_line: usize,
        height: usize,
        tab_width: usize,
        sideways: Option<&Sideways>,
        columns: impl Fn(usize) -> (usize, Option<usize>),
    ) -> Self {
        let tab_width = tab_width.clamp(1, MAX_TAB_WIDTH);
        let end_line = first_line + height;
        // A row below the last line is empty. Asked where it starts, the text
        // would answer its end, and the virtual text anchored there, which the
        // last line draws, would be drawn again on every such row.
        let line_count = text.line_count();
        // Only when a line is long is a line read on its own: otherwise the
        // lines are read in one pass, as they always were.
        if let Some(sideways) = sideways
            && (first_line..end_line).any(|line| text.line_length(line) > LONG_LINE)
        {
            let rows = (first_line..end_line)
                .map(|line| {
                    if line >= line_count {
                        return Row::plain(line, String::new());
                    }
                    let start = text.cursor_2d_to_1d(line, 0);
                    let length = text.line_length(line);
                    if length > LONG_LINE {
                        let (origin, last) = columns(line);
                        let part = PartOf {
                            line,
                            start,
                            length,
                            origin,
                            last,
                        };
                        return compose_part(text, part, virtual_text, tab_width, sideways);
                    }
                    let line_text = text.slice(start, start + length);
                    let line_start = if virtual_text.is_empty() { 0 } else { start };
                    compose_row(line, &line_text, line_start, virtual_text, tab_width)
                })
                .collect();
            return Self { rows };
        }
        let lines = text.get_lines(first_line, end_line);
        let rows = lines
            .into_iter()
            .enumerate()
            .map(|(offset, line)| {
                let line_number = first_line + offset;
                if line_number >= line_count {
                    return Row::plain(line_number, line);
                }
                // Asked for its offset only when there is virtual text to
                // place: the ordinary case reads nothing more of the buffer.
                let line_start = if virtual_text.is_empty() {
                    0
                } else {
                    text.cursor_2d_to_1d(line_number, 0)
                };
                compose_row(line_number, &line, line_start, virtual_text, tab_width)
            })
            .collect();
        Self { rows }
    }

    /// Composes the rows of the lines VISIBILITY lets a window draw, from
    /// FIRST_LINE, or the first drawn after it, HEIGHT of them at most: the
    /// lines not drawn take no row, the first and last are cut where it says,
    /// a line above folded ones ends in the fold's placeholder, and nothing is
    /// composed past the last. With every line drawn, the same
    /// rows as [`Self::compose`].
    pub fn compose_shown<B: BufferTrait>(
        text: &B,
        virtual_text: &VirtualTextTable,
        visibility: &Visibility,
        first_line: usize,
        height: usize,
        tab_width: usize,
    ) -> Self {
        Self::compose_shown_within(
            text,
            virtual_text,
            visibility,
            first_line,
            height,
            tab_width,
            None,
        )
    }

    /// Composes the rows [`Self::compose_shown`] does, a line longer than
    /// [`LONG_LINE`] only around what SIDEWAYS says the window shows of it,
    /// counted from where the narrowing begins to draw the line.
    pub fn compose_shown_within<B: BufferTrait>(
        text: &B,
        virtual_text: &VirtualTextTable,
        visibility: &Visibility,
        first_line: usize,
        height: usize,
        tab_width: usize,
        sideways: Option<&Sideways>,
    ) -> Self {
        if visibility.is_whole() {
            return Self::compose_within(
                text,
                virtual_text,
                first_line,
                height,
                tab_width,
                sideways,
            );
        }
        let lines: Vec<usize> = visibility.lines_from(first_line).take(height).collect();
        let mut rows = Vec::with_capacity(lines.len());
        // Read a run of consecutive lines at a time, as `compose` reads all
        // of its own: a line at a time costs a search of the text each.
        for run in lines.chunk_by(|a, b| a + 1 == *b) {
            let (start, end) = (run[0], run[run.len() - 1] + 1);
            let composed = Self::compose_from(
                text,
                virtual_text,
                start,
                end - start,
                tab_width,
                sideways,
                |line| visibility.columns(line),
            );
            rows.extend(composed.rows.into_iter().map(|row| visibility.shape(row)));
        }
        Self { rows }
    }

    /// Returns the first row showing buffer line LINE, with its index, if it
    /// is on screen: not one of virtual text above it.
    pub fn row_of_line(&self, line: usize) -> Option<(usize, &Row)> {
        let first = self.rows.partition_point(|row| row.line < line);
        self.rows
            .iter()
            .enumerate()
            .skip(first)
            .take_while(|(_, row)| row.line == line)
            .find(|(_, row)| row.shows(line))
    }

    /// Returns the visual row that displays a particular buffer position.
    pub fn row_of_position(&self, line: usize, column: usize) -> Option<(usize, &Row)> {
        self.rows
            .iter()
            .enumerate()
            .find(|(_, row)| row.shows(line) && row.contains(column))
    }

    /// Returns where point goes when these rows leave it out, at (LINE,
    /// COLUMN): onto cell SCREEN of the first that shows a line when it is
    /// above them, and of the last when it is below. `None` when one of them
    /// shows it, or when none shows a line.
    pub fn nearest_to(
        &self,
        (line, column): (usize, usize),
        screen: usize,
    ) -> Option<(usize, usize)> {
        if self.row_of_position(line, column).is_some() {
            return None;
        }
        let text = |row: &&Row| !row.is_virtual;
        let first = self.rows.iter().find(text)?;
        let row = if (line, column) < (first.line, first.first_column()) {
            first
        } else {
            self.rows.iter().rfind(text)?
        };
        Some((row.line, row.to_buffer(screen)))
    }

    pub(crate) fn from_rows(rows: Vec<Row>) -> Self {
        Self { rows }
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    pub fn is_wrapped(&self) -> bool {
        self.rows.first().is_some_and(|row| row.wrapped)
    }

    /// Returns whether a row was composed only in part, around the view: a
    /// view scrolled sideways is to be composed again.
    pub fn has_parts(&self) -> bool {
        self.rows.iter().any(|row| row.part.is_some())
    }

    /// Returns the columns of LINE the rows composed: all of them but on a
    /// long line, where what is outside is not on screen.
    pub fn composed_columns(&self, line: usize) -> std::ops::Range<usize> {
        match self
            .row_of_line(line)
            .and_then(|(_, row)| row.part.as_ref())
        {
            Some(part) => part.first..part.end,
            None => 0..usize::MAX,
        }
    }

    /// Returns the row at index ROW of the window.
    pub fn row(&self, row: usize) -> Option<&Row> {
        self.rows.get(row)
    }

    /// Returns every row's text, scrolled sideways by SCROLL_X cells and cut
    /// to WIDTH: what the renderer draws. A row that goes on past an edge has
    /// [`TRUNCATION_INDICATOR`] in that edge's cell instead of its text.
    pub fn visible_text(&self, scroll_x: usize, width: usize) -> Vec<String> {
        self.rows
            .iter()
            .map(|row| {
                let (left, right) = row.truncated(scroll_x, width);
                if !left && !right {
                    return row.shown(scroll_x, width);
                }
                let left = usize::from(left).min(width);
                let right = usize::from(right && width > left);
                let mut text = TRUNCATION_INDICATOR.to_string().repeat(left);
                // As many cells as asked: the row goes on past them, and a
                // wide character cut in two is padded.
                text.push_str(&row.shown(scroll_x + left, width - left - right));
                if right == 1 {
                    text.push(TRUNCATION_INDICATOR);
                }
                text
            })
            .collect()
    }

    /// Returns the highlights of the indicators `visible_text` draws, in the
    /// `truncation-indicator` face.
    pub fn truncation_highlights(&self, scroll_x: usize, width: usize) -> Vec<Highlight> {
        self.rows
            .iter()
            .enumerate()
            .flat_map(|(index, row)| {
                let (left, right) = row.truncated(scroll_x, width);
                let at = |col: usize| Highlight {
                    row: index,
                    start_col: col,
                    end_col: col + 1,
                    face: Face::TRUNCATION_INDICATOR,
                    style: None,
                };
                let left = left && width > 0;
                let right = right && width > usize::from(left);
                [left.then(|| at(0)), right.then(|| at(width - 1))]
            })
            .flatten()
            .collect()
    }

    /// Returns the highlights the virtual text asks for, clipped like any
    /// other.
    pub fn virtual_highlights(&self, scroll_x: usize, width: usize) -> Vec<Highlight> {
        self.rows
            .iter()
            .enumerate()
            .flat_map(|(index, row)| row.virtual_highlights(index))
            .filter_map(|highlight| clip(highlight, scroll_x, width))
            .collect()
    }
}

/// Returns whether every character of TEXT is drawn as one cell where it
/// stands: no Tab, nothing wide, nothing that combines.
fn one_cell_each(text: &str) -> bool {
    text.bytes().all(|b| (0x20..0x7f).contains(&b))
        || text.chars().all(|c| c != '\t' && char_cells(c) == 1)
}

/// The text of a row as it is built, and how many cells it has reached.
struct Composer {
    text: String,
    cells: usize,
    tab_width: usize,
}

impl Composer {
    /// Adds C: a Tab as the spaces to the next stop, anything else as itself.
    fn push(&mut self, c: char) {
        if c == '\t' {
            let reach = self.tab_width - self.cells % self.tab_width;
            self.text.extend(std::iter::repeat_n(' ', reach));
            self.cells += reach;
        } else {
            self.text.push(c);
            self.cells += char_cells(c);
        }
    }

    /// Adds TEXT, virtual, and the face it asked for over the cells it took.
    fn push_virtual(&mut self, text: &str, face: Face, faces: &mut Vec<(usize, usize, Face)>) {
        let start = self.cells;
        text.chars().for_each(|c| self.push(c));
        if self.cells > start {
            faces.push((start, self.cells, face));
        }
    }
}

/// Returns the row of LINE, whose TEXT starts at offset LINE_START, with the
/// virtual text that sits inside it, a Tab reaching to the next multiple of
/// TAB_WIDTH.
fn compose_row(
    line: usize,
    text: &str,
    line_start: usize,
    virtual_text: &VirtualTextTable,
    tab_width: usize,
) -> Row {
    let length = text.chars().count();
    // The newline's own offset is in range, so virtual text at the end of a
    // line is placed by anchoring it there.
    let inside: Vec<_> = if virtual_text.is_empty() {
        Vec::new()
    } else {
        virtual_text
            .between(line_start, line_start + length + 1)
            .collect()
    };
    if inside.is_empty() && one_cell_each(text) {
        return Row::plain(line, text.to_string());
    }
    let mut row = Composer {
        text: String::with_capacity(text.len()),
        cells: 0,
        tab_width,
    };
    let mut columns = Vec::with_capacity(length);
    let mut faces = Vec::new();
    let mut pending = inside.into_iter().peekable();
    for (column, c) in text.chars().enumerate() {
        // What is anchored at this column is drawn before its character.
        while let Some(entry) = pending.next_if(|entry| entry.at - line_start <= column) {
            row.push_virtual(&entry.text, entry.face, &mut faces);
        }
        let start = row.cells;
        row.push(c);
        columns.push((start, row.cells - start));
    }
    // What is anchored at the end of the line, or past it.
    for entry in pending {
        row.push_virtual(&entry.text, entry.face, &mut faces);
    }
    Row {
        line,
        text: row.text,
        columns: Some(Arc::new(columns)),
        length,
        cells: row.cells,
        faces,
        from: 0,
        to: row.cells,
        continuation: 0,
        last: true,
        wrapped: false,
        limit: None,
        tail: None,
        text_from: 0,
        part: None,
        is_virtual: false,
    }
}

/// The long line a row is composed for: which line, its offset, how many
/// characters it has, and the columns a narrowing draws it from and up to.
struct PartOf {
    line: usize,
    start: usize,
    length: usize,
    origin: usize,
    last: Option<usize>,
}

/// Returns the cell after C, drawn from CELL: a Tab to the next stop.
fn after(cell: usize, c: char, tab_width: usize) -> usize {
    if (' '..='~').contains(&c) {
        cell + 1
    } else if c == '\t' {
        cell + tab_width - cell % tab_width
    } else {
        cell + char_cells(c)
    }
}

/// Returns the cell after TEXT, virtual, drawn from CELL.
fn after_text(cell: usize, text: &str, tab_width: usize) -> usize {
    text.chars().fold(cell, |cell, c| after(cell, c, tab_width))
}

/// Counts the cells of the characters CHARS gives, at most COUNT of them,
/// from CELL, and stops at the first that would end past ABOVE, which it
/// hands back: how many were counted and the cell they reach. One pass that
/// asks nothing of each character but its width, on each side of the gap.
fn count_cells(
    chars: &mut impl Iterator<Item = char>,
    cell: usize,
    count: usize,
    above: usize,
    tab_width: usize,
) -> (usize, usize, Option<char>) {
    let counted = chars
        .by_ref()
        .take(count)
        .try_fold((0, cell), |(counted, cell), c| {
            let next = after(cell, c, tab_width);
            if next > above {
                ControlFlow::Break((counted, cell, c))
            } else {
                ControlFlow::Continue((counted + 1, next))
            }
        });
    match counted {
        ControlFlow::Continue((counted, cell)) => (counted, cell, None),
        ControlFlow::Break((counted, cell, c)) => (counted, cell, Some(c)),
    }
}

/// Returns the row of a long line, composed from the column whose cell
/// reaches a width before the view to the one past a width after it, and
/// point's cell counted wherever it is: the cells before the part are
/// counted, which is a pass over the characters up to it, and nothing after
/// it is read but up to point. Within the part, the same row as
/// [`compose_row`].
fn compose_part<B: BufferTrait>(
    text: &B,
    line: PartOf,
    virtual_text: &VirtualTextTable,
    tab_width: usize,
    sideways: &Sideways,
) -> Row {
    let PartOf {
        line,
        start,
        length,
        origin,
        last,
    } = line;
    // The columns whose cells are counted exactly wherever they are: where
    // the narrowing starts and ends on the line, and point, which is never
    // outside them. In order, each once.
    let point = sideways
        .point
        .filter(|(at, column)| *at == line && *column >= origin)
        .map(|(_, column)| column);
    let mut marks: Vec<usize> = [Some(origin), last, point]
        .into_iter()
        .flatten()
        .map(|column| column.min(length))
        .collect();
    marks.sort_unstable();
    marks.dedup();
    let inside: Vec<&VirtualText> = if virtual_text.is_empty() {
        Vec::new()
    } else {
        virtual_text.between(start, start + length + 1).collect()
    };
    let virtual_here = !inside.is_empty();
    let mut pending = inside.into_iter().peekable();
    let mut anchored = |column: usize| -> Vec<&VirtualText> {
        if !virtual_here {
            return Vec::new();
        }
        std::iter::from_fn(|| pending.next_if(|entry| entry.at - start <= column)).collect()
    };
    let virtual_cells = |cell: usize, entries: &[&VirtualText]| {
        entries
            .iter()
            .fold(cell, |cell, entry| after_text(cell, &entry.text, tab_width))
    };
    let mut chars = text.chars_from(start);
    let mut row = Composer {
        text: String::new(),
        cells: 0,
        tab_width,
    };
    let mut columns = Vec::new();
    let mut faces = Vec::new();
    let mut exact = Vec::new();
    // The next mark at or after COLUMN, short of the end of the line.
    let next_mark = |column: usize| {
        marks
            .iter()
            .copied()
            .find(|&mark| mark >= column && mark < length)
    };

    // Counted up to the column that reaches into the part, which begins the
    // part with the virtual text in front of it. Where the view begins is
    // known at the column the narrowing starts at.
    let mut column = 0;
    let mut cell = 0;
    let mut low = None;
    let mut first = None;
    let threshold = |low: usize| (low + sideways.scroll_x).saturating_sub(sideways.width);
    while column < length {
        // Up to the next mark, a run at a time where no virtual text is.
        let stop = next_mark(column).unwrap_or(length);
        if !virtual_here && stop > column {
            let above = low.map_or(usize::MAX, threshold);
            let (counted, reached, crossing) =
                count_cells(&mut chars, cell, stop - column, above, tab_width);
            column += counted;
            cell = reached;
            if let Some(c) = crossing {
                first = Some((column, cell, Vec::new(), c));
                break;
            }
            continue;
        }
        let entries = anchored(column);
        let Some(c) = chars.next() else { break };
        let char_cell = virtual_cells(cell, &entries);
        if column == origin {
            low = Some(char_cell);
        }
        let next = after(char_cell, c, tab_width);
        if low.is_some_and(|low| next > threshold(low)) {
            first = Some((column, cell, entries, c));
            break;
        }
        if column == stop {
            exact.push((column, char_cell, next - char_cell));
        }
        cell = next;
        column += 1;
    }
    let (first, first_cell) = match first {
        Some((at, cell, entries, c)) => {
            row.cells = cell;
            for entry in entries {
                row.push_virtual(&entry.text, entry.face, &mut faces);
            }
            let start = row.cells;
            row.push(c);
            columns.push((start, row.cells - start));
            column = at + 1;
            (at, cell)
        }
        None => {
            row.cells = cell;
            (column, cell)
        }
    };

    // Drawn up to a width past the view.
    let high = low.unwrap_or(first_cell) + sideways.scroll_x + 2 * sideways.width;
    while column < length && row.cells < high {
        let entries = anchored(column);
        let Some(c) = chars.next() else { break };
        for entry in entries {
            row.push_virtual(&entry.text, entry.face, &mut faces);
        }
        let at = row.cells;
        row.push(c);
        columns.push((at, row.cells - at));
        column += 1;
    }
    let (end, end_cell) = (column, row.cells);

    let cells = if end < length {
        // Counted on to the marks further along, one after another.
        let mut cell = end_cell;
        for mark in marks.iter().copied().filter(|&mark| mark >= end) {
            if virtual_here {
                while column < mark {
                    let entries = anchored(column);
                    let Some(c) = chars.next() else { break };
                    cell = after(virtual_cells(cell, &entries), c, tab_width);
                    column += 1;
                }
            } else {
                let (counted, reached, _) =
                    count_cells(&mut chars, cell, mark - column, usize::MAX, tab_width);
                column += counted;
                cell = reached;
            }
            let char_cell = virtual_cells(cell, &anchored(column));
            let width = match (mark < length).then(|| chars.next()).flatten() {
                Some(c) => {
                    let next = after(char_cell, c, tab_width);
                    column += 1;
                    let width = next - char_cell;
                    cell = next;
                    width
                }
                None => 1,
            };
            exact.push((mark, char_cell, width));
        }
        end_cell + (length - end)
    } else {
        // What is anchored at the end of the line, or past it.
        for entry in anchored(usize::MAX) {
            row.push_virtual(&entry.text, entry.face, &mut faces);
        }
        row.cells
    };
    Row {
        line,
        text: row.text,
        columns: Some(Arc::new(columns)),
        length,
        cells,
        faces,
        from: 0,
        to: cells,
        continuation: 0,
        last: true,
        wrapped: false,
        limit: None,
        tail: None,
        text_from: first_cell,
        part: Some(Part {
            first,
            first_cell,
            end,
            end_cell,
            exact,
        }),
        is_virtual: false,
    }
}

/// A highlight in buffer coordinates, before it is placed on a row: a type
/// apart from [`Highlight`], the same four numbers in screen coordinates, so
/// that the compiler tells the two apart.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BufferHighlight {
    pub line: usize,
    /// Half-open buffer columns.
    pub start: usize,
    pub end: usize,
    pub face: Face,
    /// A style written in, drawn in place of the face's: see
    /// [`Highlight::style`].
    pub style: Option<Style>,
    /// Whether a row it covers to its end is drawn in it to the window's
    /// edge, past the text.
    pub extend: bool,
}

/// Returns HIGHLIGHTS placed on the rows of LAYOUT, scrolled by SCROLL_X and
/// cut to WIDTH, without those left empty. The one place colouring, overlays
/// and the region are mapped onto the screen.
pub fn place(
    layout: &Layout,
    highlights: impl IntoIterator<Item = BufferHighlight>,
    scroll_x: usize,
    width: usize,
) -> Vec<Highlight> {
    highlights
        .into_iter()
        .flat_map(|highlight| {
            layout
                .rows
                .iter()
                .enumerate()
                .filter(move |(_, row)| row.shows(highlight.line))
                .filter_map(move |(row, line)| {
                    let extended =
                        highlight.extend && line.ended_by(highlight.start, highlight.end);
                    clip(
                        Highlight {
                            row,
                            start_col: line.to_screen(highlight.start),
                            end_col: if extended {
                                scroll_x + width
                            } else {
                                line.to_screen(highlight.end)
                            },
                            face: highlight.face,
                            style: highlight.style,
                        },
                        scroll_x,
                        if extended || (line.last && line.limit.is_none()) {
                            width
                        } else if line.wrapped {
                            width.min(line.to - line.from)
                        } else {
                            // A row cut at the end of a narrowing: nothing
                            // past its last cell is drawn, the colouring of
                            // the text hidden there included.
                            width.min((line.to - line.from).saturating_sub(scroll_x))
                        },
                    )
                })
        })
        .collect()
}

/// Returns HIGHLIGHT shifted by the sideways scroll and cut to WIDTH, or
/// `None` when nothing of it is left.
fn clip(highlight: Highlight, scroll_x: usize, width: usize) -> Option<Highlight> {
    let start_col = highlight.start_col.saturating_sub(scroll_x);
    let end_col = highlight.end_col.saturating_sub(scroll_x).min(width);
    (start_col < end_col).then_some(Highlight {
        start_col,
        end_col,
        ..highlight
    })
}
