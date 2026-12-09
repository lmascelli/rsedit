//! The cells a program in a terminal writes into: the screen, the alternate
//! screen full-screen programs draw on, and the scrollback, the lines gone off
//! the top. A row knows whether the right margin cut it, so that a change of
//! width can join its line again and cut it anew.
//!
//! Design: `doc/architettura-editor.typ, <term-griglia>`.
use std::collections::VecDeque;
use std::mem;

use unicode_width::UnicodeWidthChar;

use crate::term::style::{CellStyle, StyleTable};

/// How many lines the scrollback keeps, unless told otherwise.
pub(crate) const SCROLLBACK_LINES: usize = 10_000;

/// The most bytes of combining characters a cell keeps: more are dropped, so
/// that a stream of them cannot make the memory grow.
const MARK_BYTES: usize = 64;

/// Returns how many cells C takes, by the rule of `char_cells`, which the
/// editor's screen counts by: two for an ideogram, none for a combining
/// accent, one for the rest.
pub(crate) fn char_cells(c: char) -> usize {
    if c.is_control() {
        return 1;
    }
    c.width().unwrap_or(1)
}

/// The first cell of a wide character.
const WIDE: u8 = 1;
/// The second cell of a wide character.
const TAIL: u8 = 2;
/// Both: the last cell of a row, left empty by a wide character that did not
/// fit there and went on to the next row.
const SPACER: u8 = WIDE | TAIL;
/// On the last cell of a row: the right margin cut the line there, and it
/// goes on in the next row.
const WRAPPED: u8 = 4;

/// One cell: a character, the index of its style in the terminal's table and
/// three bits. A wide character takes two cells, its head and its tail; the
/// combining characters of a cell are kept by its row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Cell {
    c: char,
    style: u16,
    flags: u8,
}

impl Cell {
    /// A space in the default style: what a row holds where nothing was
    /// written.
    pub(crate) const BLANK: Cell = Cell {
        c: ' ',
        style: 0,
        flags: 0,
    };

    fn blank(style: u16) -> Cell {
        Cell {
            c: ' ',
            style,
            flags: 0,
        }
    }

    pub(crate) fn char(&self) -> char {
        self.c
    }

    /// Returns the index of the cell's style in the terminal's table.
    pub(crate) fn style(&self) -> u16 {
        self.style
    }

    /// Whether this is the head of a wide character.
    pub(crate) fn is_wide(&self) -> bool {
        self.flags & SPACER == WIDE
    }

    /// Whether this is the tail of a wide character, drawn by its head.
    pub(crate) fn is_tail(&self) -> bool {
        self.flags & SPACER == TAIL
    }

    /// Whether this is the empty cell a wide character that did not fit left
    /// at the end of a row.
    pub(crate) fn is_spacer(&self) -> bool {
        self.flags & SPACER == SPACER
    }
}

/// A row of cells. On a screen it is as wide as the screen; in the
/// scrollback it ends at its last cell that is not `Cell::BLANK`.
#[derive(Clone, Debug, Default)]
pub(crate) struct Row {
    cells: Vec<Cell>,
    /// The combining characters, by the column of the cell they join.
    marks: Vec<(u16, String)>,
    /// Changed since the last snapshot.
    damaged: bool,
}

impl Row {
    fn new(cols: usize, blank: Cell) -> Row {
        Row {
            cells: vec![blank; cols],
            marks: Vec::new(),
            damaged: true,
        }
    }

    pub(crate) fn cells(&self) -> &[Cell] {
        &self.cells
    }

    /// Returns the combining characters joined to the cell at COL.
    pub(crate) fn marks(&self, col: usize) -> Option<&str> {
        self.marks
            .iter()
            .find(|(at, _)| usize::from(*at) == col)
            .map(|(_, text)| text.as_str())
    }

    /// Whether the right margin cut the row, and its line goes on in the next.
    pub(crate) fn wrapped(&self) -> bool {
        self.cells
            .last()
            .is_some_and(|cell| cell.flags & WRAPPED != 0)
    }

    /// Returns the text of the row, each character once and with its
    /// combining ones, the spaces at the end included.
    pub(crate) fn text(&self) -> String {
        let mut text = String::with_capacity(self.cells.len());
        for (col, cell) in self.cells.iter().enumerate() {
            if cell.is_tail() || cell.is_spacer() {
                continue;
            }
            text.push(cell.c);
            if let Some(marks) = self.marks(col) {
                text.push_str(marks);
            }
        }
        text
    }

    fn set_wrapped(&mut self, wrapped: bool) {
        if let Some(cell) = self.cells.last_mut() {
            if wrapped {
                cell.flags |= WRAPPED;
            } else {
                cell.flags &= !WRAPPED;
            }
        }
    }

    /// Returns how many cells the row has before its trailing blanks.
    fn end(&self) -> usize {
        let len = self.cells.len();
        let cells = self
            .cells
            .iter()
            .rposition(|&cell| cell != Cell::BLANK)
            .map_or(0, |col| col + 1);
        let marks = self
            .marks
            .iter()
            .map(|(at, _)| usize::from(*at) + 1)
            .filter(|&end| end <= len)
            .max()
            .unwrap_or(0);
        cells.max(marks)
    }

    /// Whether nothing was written in the row.
    fn is_blank(&self) -> bool {
        self.end() == 0
    }

    /// Makes the row COLS cells of BLANK.
    fn reset(&mut self, cols: usize, blank: Cell) {
        self.cells.clear();
        if blank == Cell::BLANK {
            // A copy is a `memcpy`, faster than writing cell by cell.
            static BLANKS: [Cell; 256] = [Cell::BLANK; 256];
            while self.cells.len() < cols {
                let n = (cols - self.cells.len()).min(BLANKS.len());
                self.cells.extend_from_slice(&BLANKS[..n]);
            }
        }
        self.cells.resize(cols, blank);
        self.marks.clear();
        self.damaged = true;
    }

    /// Drops the trailing blanks, as the scrollback keeps a row.
    fn trim(&mut self) {
        self.cells.truncate(self.end());
        self.cells.shrink_to_fit();
    }

    /// Returns a copy of the row for the scrollback, without its trailing
    /// blanks, and takes its combining characters.
    fn take_trimmed(&mut self) -> Row {
        let mut kept = Row::default();
        self.trimmed_into(&mut kept);
        kept
    }

    /// Makes INTO, a row the scrollback dropped, a copy of this row without
    /// its trailing blanks, in INTO's own cells, and gives it this row's
    /// combining characters.
    fn trimmed_into(&mut self, into: &mut Row) {
        into.cells.clear();
        into.cells.extend_from_slice(&self.cells[..self.end()]);
        into.cells.shrink_to_fit();
        into.marks = mem::take(&mut self.marks);
        into.damaged = false;
    }

    /// Makes the row COLS wide, cutting it or padding it with blanks; a wrap
    /// stays on the last cell.
    fn fit(&mut self, cols: usize) {
        if self.cells.len() == cols {
            return;
        }
        let wrapped = self.wrapped();
        self.set_wrapped(false);
        if self.cells.len() > cols {
            self.cells.truncate(cols);
            self.marks.retain(|(at, _)| usize::from(*at) < cols);
            if self.cells[cols - 1].is_wide() {
                self.blank_cell(cols - 1);
            }
        } else {
            self.cells.resize(cols, Cell::BLANK);
        }
        self.set_wrapped(wrapped);
        self.damaged = true;
    }

    /// Makes the cell at COL a blank in its style, keeping the wrap.
    fn blank_cell(&mut self, col: usize) {
        let cell = &mut self.cells[col];
        *cell = Cell {
            c: ' ',
            style: cell.style,
            flags: cell.flags & WRAPPED,
        };
        self.clear_marks(col, col + 1);
    }

    fn clear_marks(&mut self, from: usize, to: usize) {
        if !self.marks.is_empty() {
            self.marks
                .retain(|(at, _)| !(from..to).contains(&usize::from(*at)));
        }
    }

    fn add_mark(&mut self, col: usize, c: char) {
        match self
            .marks
            .iter_mut()
            .find(|(at, _)| usize::from(*at) == col)
        {
            Some((_, text)) if text.len() + c.len_utf8() > MARK_BYTES => return,
            Some((_, text)) => text.push(c),
            None => self.marks.push((col as u16, c.to_string())),
        }
        self.damaged = true;
    }

    /// Blanks the half of a wide character outside FROM..TO whose other half
    /// is inside; for an empty range, both halves of one across FROM.
    fn break_wide(&mut self, from: usize, to: usize) {
        if from > 0 && from < self.cells.len() && self.cells[from].is_tail() {
            self.blank_cell(from - 1);
        }
        if to < self.cells.len() && self.cells[to].is_tail() {
            self.blank_cell(to);
        }
    }

    /// Puts CELL in FROM..TO.
    fn fill(&mut self, from: usize, to: usize, cell: Cell) {
        if from >= to {
            return;
        }
        self.break_wide(from, to);
        self.clear_marks(from, to);
        self.cells[from..to].fill(cell);
        self.damaged = true;
    }

    /// Moves the cells from FROM on N to the right, losing those pushed past
    /// the end, and puts BLANK in the gap. N is at most the cells from FROM on.
    fn insert(&mut self, from: usize, n: usize, blank: Cell) {
        let len = self.cells.len();
        let wrapped = self.wrapped();
        self.set_wrapped(false);
        self.break_wide(from, from);
        self.cells[from..].rotate_right(n);
        self.cells[from..from + n].fill(blank);
        self.marks.retain_mut(|(at, _)| {
            let col = usize::from(*at);
            if col >= from {
                *at = (col + n).min(len) as u16;
            }
            usize::from(*at) < len
        });
        if self.cells[len - 1].is_wide() {
            self.blank_cell(len - 1);
        }
        self.set_wrapped(wrapped);
        self.damaged = true;
    }

    /// Takes N cells out from FROM, moving those after them to the left, and
    /// puts BLANK at the end. N is at most the cells from FROM on.
    fn delete(&mut self, from: usize, n: usize, blank: Cell) {
        let len = self.cells.len();
        let wrapped = self.wrapped();
        self.set_wrapped(false);
        self.break_wide(from, from + n);
        self.clear_marks(from, from + n);
        self.cells[from..].rotate_left(n);
        self.cells[len - n..].fill(blank);
        for (at, _) in &mut self.marks {
            if usize::from(*at) >= from + n {
                *at -= n as u16;
            }
        }
        self.set_wrapped(wrapped);
        self.damaged = true;
    }
}

/// Where the next character goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Cursor {
    pub(crate) row: usize,
    pub(crate) col: usize,
    /// A character was written in the last column: with the wrap on, the next
    /// one goes to the start of the next row.
    pub(crate) pending_wrap: bool,
}

/// What of a row, or of the screen, an erase reaches from the cursor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Erase {
    /// From the cursor to the end, the cursor's cell included.
    ToEnd,
    /// From the start to the cursor, the cursor's cell included.
    ToStart,
    All,
}

/// What a change of width does to what is already written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Reflow {
    /// The lines of the main screen and of the scrollback are cut again at
    /// the new width.
    All,
    /// Only those of the scrollback: the screen is cut or padded as it is,
    /// for ConPTY to draw again.
    ScrollbackOnly,
}

/// The cells of a terminal: its two screens and its scrollback, the cursor,
/// the scrolling region and the table of the styles the cells use.
pub(crate) struct Grid {
    cols: usize,
    rows: usize,
    /// The screen shown: the main one or the alternate one.
    screen: Vec<Row>,
    /// The screen not shown.
    other: Vec<Row>,
    alternate: bool,
    /// The lines gone off the top of the main screen, oldest first.
    scrollback: VecDeque<Row>,
    scrollback_limit: usize,
    styles: StyleTable,
    /// The style of the characters written.
    pen: u16,
    /// The style of the cells erased: the background of the pen.
    blank: u16,
    cursor: Cursor,
    /// The scrolling region: its first row, and the one after its last.
    top: usize,
    bottom: usize,
    /// Whether a character past the last column goes to the next row.
    pub(crate) autowrap: bool,
    /// Whether a character written moves the rest of its row to the right,
    /// rather than taking the place of what is there.
    pub(crate) insert: bool,
}

/// The smallest grid is 2 by 1, so that a wide character fits in a row; the
/// widest is as wide as the column of a combining character can say.
fn clamp(cols: usize, rows: usize) -> (usize, usize) {
    (cols.clamp(2, usize::from(u16::MAX)), rows.max(1))
}

impl Grid {
    /// Returns a blank grid of COLS by ROWS, whose scrollback keeps at most
    /// SCROLLBACK lines.
    pub(crate) fn new(cols: usize, rows: usize, scrollback: usize) -> Grid {
        let (cols, rows) = clamp(cols, rows);
        Grid {
            cols,
            rows,
            screen: (0..rows).map(|_| Row::new(cols, Cell::BLANK)).collect(),
            other: (0..rows).map(|_| Row::new(cols, Cell::BLANK)).collect(),
            alternate: false,
            scrollback: VecDeque::new(),
            scrollback_limit: scrollback,
            styles: StyleTable::new(),
            pen: 0,
            blank: 0,
            cursor: Cursor::default(),
            top: 0,
            bottom: rows,
            autowrap: true,
            insert: false,
        }
    }

    pub(crate) fn cols(&self) -> usize {
        self.cols
    }

    pub(crate) fn rows(&self) -> usize {
        self.rows
    }

    pub(crate) fn cursor(&self) -> Cursor {
        self.cursor
    }

    /// Returns row N of the screen shown.
    pub(crate) fn row(&self, n: usize) -> &Row {
        &self.screen[n]
    }

    /// Returns the lines gone off the top of the main screen, oldest first.
    pub(crate) fn scrollback(&self) -> &VecDeque<Row> {
        &self.scrollback
    }

    /// Whether the alternate screen is the one shown.
    pub(crate) fn is_alternate(&self) -> bool {
        self.alternate
    }

    /// Returns the style a cell names by INDEX.
    pub(crate) fn style(&self, index: u16) -> &CellStyle {
        self.styles.get(index)
    }

    /// Makes STYLE the style of the characters written from now on; the cells
    /// erased take its background.
    pub(crate) fn set_style(&mut self, style: CellStyle) {
        self.pen = self.intern(style);
        self.blank = self.intern(CellStyle {
            bg: style.bg,
            ..CellStyle::default()
        });
    }

    /// Returns the index of STYLE in the table; the default one's if the
    /// table is full of styles that cells use.
    fn intern(&mut self, style: CellStyle) -> u16 {
        if let Some(index) = self.styles.intern(style) {
            return index;
        }
        self.collect_styles();
        self.styles.intern(style).unwrap_or(0)
    }

    /// Drops from the table the styles no cell uses, and numbers the others
    /// again.
    fn collect_styles(&mut self) {
        let mut used = vec![false; self.styles.len()];
        used[usize::from(self.pen)] = true;
        used[usize::from(self.blank)] = true;
        let rows = self
            .screen
            .iter()
            .chain(&self.other)
            .chain(&self.scrollback);
        for cell in rows.flat_map(|row| &row.cells) {
            used[usize::from(cell.style)] = true;
        }
        let remap = self.styles.retain(&used);
        let rows = self
            .screen
            .iter_mut()
            .chain(&mut self.other)
            .chain(&mut self.scrollback);
        for row in rows {
            for cell in &mut row.cells {
                cell.style = remap[usize::from(cell.style)];
            }
            row.damaged = true;
        }
        self.pen = remap[usize::from(self.pen)];
        self.blank = remap[usize::from(self.blank)];
    }

    /// Writes TEXT at the cursor in the pen's style, and moves the cursor
    /// past it. With the wrap on, a character past the last column goes to the
    /// start of the next row, scrolling if it must; with it off, it takes the
    /// place of the last one. A combining character joins the cell before the
    /// cursor. A run of printable ASCII that fits in the row is written at
    /// once, as `put` would write it a character at a time.
    pub(crate) fn print(&mut self, text: &str) {
        let mut rest = text;
        while let Some(c) = rest.chars().next() {
            let room = self.cols - self.cursor.col;
            let run = rest
                .bytes()
                .take(room)
                .take_while(|b| (b' '..=b'~').contains(b))
                .count();
            if run > 0 && !self.insert && !self.cursor.pending_wrap {
                self.put_ascii(&rest.as_bytes()[..run]);
                rest = &rest[run..];
                continue;
            }
            rest = &rest[c.len_utf8()..];
            let width = char_cells(c);
            if width == 0 {
                self.combine(c);
                continue;
            }
            if self.cursor.pending_wrap && self.autowrap {
                self.wrap();
            }
            if width == 2 && self.cursor.col + 1 == self.cols {
                if self.autowrap {
                    let spacer = Cell {
                        c: ' ',
                        style: self.blank,
                        flags: SPACER,
                    };
                    self.screen[self.cursor.row].fill(self.cols - 1, self.cols, spacer);
                    self.wrap();
                } else {
                    self.cursor.col -= 1;
                }
            }
            if self.insert {
                let Cursor { row, col, .. } = self.cursor;
                let n = width.min(self.cols - col);
                self.screen[row].insert(col, n, Cell::blank(self.blank));
            }
            self.put(c, width);
        }
    }

    fn put(&mut self, c: char, width: usize) {
        let Cursor { row, col, .. } = self.cursor;
        let line = &mut self.screen[row];
        line.break_wide(col, col + width);
        line.clear_marks(col, col + width);
        line.cells[col] = Cell {
            c,
            style: self.pen,
            flags: if width == 2 { WIDE } else { 0 },
        };
        if width == 2 {
            line.cells[col + 1] = Cell {
                c: ' ',
                style: self.pen,
                flags: TAIL,
            };
        }
        line.damaged = true;
        self.move_past(col + width);
    }

    /// Writes RUN, printable ASCII that fits from the cursor to the margin,
    /// cell by cell in the pen's style.
    fn put_ascii(&mut self, run: &[u8]) {
        let Cursor { row, col, .. } = self.cursor;
        let end = col + run.len();
        let pen = self.pen;
        let line = &mut self.screen[row];
        line.break_wide(col, end);
        line.clear_marks(col, end);
        for (cell, &b) in line.cells[col..end].iter_mut().zip(run) {
            *cell = Cell {
                c: char::from(b),
                style: pen,
                flags: 0,
            };
        }
        line.damaged = true;
        self.move_past(end);
    }

    /// Moves the cursor to END, the column after what was written; at the
    /// margin, to the last column with the wrap in suspense.
    fn move_past(&mut self, end: usize) {
        if end == self.cols {
            self.cursor.col = self.cols - 1;
            self.cursor.pending_wrap = true;
        } else {
            self.cursor.col = end;
        }
    }

    fn combine(&mut self, c: char) {
        let Cursor {
            row,
            mut col,
            pending_wrap,
        } = self.cursor;
        if !pending_wrap {
            if col == 0 {
                return;
            }
            col -= 1;
        }
        let line = &mut self.screen[row];
        if line.cells[col].is_tail() && col > 0 {
            col -= 1;
        }
        line.add_mark(col, c);
    }

    /// Goes on to the start of the next row, marking this one as cut by the
    /// margin.
    fn wrap(&mut self) {
        self.screen[self.cursor.row].set_wrapped(true);
        self.linefeed();
        self.cursor.col = 0;
    }

    /// Moves the cursor to ROW and COL, within the screen.
    pub(crate) fn goto(&mut self, row: usize, col: usize) {
        self.cursor = Cursor {
            row: row.min(self.rows - 1),
            col: col.min(self.cols - 1),
            pending_wrap: false,
        };
    }

    /// Moves the cursor to CURSOR's row and column, within the screen, with
    /// its wrap in suspense: what a saved cursor gives back.
    pub(crate) fn set_cursor(&mut self, cursor: Cursor) {
        self.goto(cursor.row, cursor.col);
        self.cursor.pending_wrap = cursor.pending_wrap;
    }

    pub(crate) fn carriage_return(&mut self) {
        self.cursor.col = 0;
        self.cursor.pending_wrap = false;
    }

    pub(crate) fn backspace(&mut self) {
        self.cursor.col = self.cursor.col.saturating_sub(1);
        self.cursor.pending_wrap = false;
    }

    /// Moves the cursor down a row; at the bottom of the scrolling region, the
    /// region scrolls up instead.
    pub(crate) fn linefeed(&mut self) {
        self.cursor.pending_wrap = false;
        if self.cursor.row + 1 == self.bottom {
            self.scroll_up(1);
        } else if self.cursor.row + 1 < self.rows {
            self.cursor.row += 1;
        }
    }

    /// Moves the cursor up a row; at the top of the scrolling region, the
    /// region scrolls down instead.
    pub(crate) fn reverse_index(&mut self) {
        self.cursor.pending_wrap = false;
        if self.cursor.row == self.top {
            self.scroll_down(1);
        } else if self.cursor.row > 0 {
            self.cursor.row -= 1;
        }
    }

    /// Returns the scrolling region: its first row, and the one after its last.
    pub(crate) fn scroll_region(&self) -> (usize, usize) {
        (self.top, self.bottom)
    }

    /// Makes rows TOP to BOTTOM, BOTTOM excluded, the scrolling region; the
    /// whole screen if they are not two rows of it at least.
    pub(crate) fn set_scroll_region(&mut self, top: usize, bottom: usize) {
        (self.top, self.bottom) = if top + 1 < bottom && bottom <= self.rows {
            (top, bottom)
        } else {
            (0, self.rows)
        };
    }

    /// Scrolls the region up N rows. Those that go off the top of the main
    /// screen go to the scrollback.
    pub(crate) fn scroll_up(&mut self, n: usize) {
        self.shift_up(self.top, n, self.top == 0);
    }

    /// Scrolls the region down N rows.
    pub(crate) fn scroll_down(&mut self, n: usize) {
        self.shift_down(self.top, n);
    }

    /// Inserts N blank rows at the cursor's, if it is in the region: the rows
    /// pushed past its bottom are lost.
    pub(crate) fn insert_lines(&mut self, n: usize) {
        if (self.top..self.bottom).contains(&self.cursor.row) {
            self.shift_down(self.cursor.row, n);
            self.carriage_return();
        }
    }

    /// Deletes N rows from the cursor's, if it is in the region: blank rows
    /// come in at its bottom.
    pub(crate) fn delete_lines(&mut self, n: usize) {
        if (self.top..self.bottom).contains(&self.cursor.row) {
            self.shift_up(self.cursor.row, n, false);
            self.carriage_return();
        }
    }

    /// Moves the rows from FROM to the bottom of the region N up: those that
    /// go past FROM are lost, or kept in the scrollback with KEEP on the main
    /// screen; blank rows come in at the bottom.
    fn shift_up(&mut self, from: usize, n: usize, keep: bool) {
        let bottom = self.bottom;
        let n = n.min(bottom - from);
        if n == 0 {
            return;
        }
        if keep && !self.alternate && self.scrollback_limit > 0 {
            for row in from..from + n {
                // The oldest row, when it goes, lends its cells to the new one.
                let kept = if self.scrollback.len() == self.scrollback_limit {
                    let mut oldest = self.scrollback.pop_front().expect("a full scrollback");
                    self.screen[row].trimmed_into(&mut oldest);
                    oldest
                } else {
                    self.screen[row].take_trimmed()
                };
                self.scrollback.push_back(kept);
            }
        }
        let blank = Cell::blank(self.blank);
        self.screen[from..bottom].rotate_left(n);
        for row in &mut self.screen[bottom - n..bottom] {
            row.reset(self.cols, blank);
        }
        for row in &mut self.screen[from..bottom] {
            row.damaged = true;
        }
    }

    /// Moves the rows from FROM to the bottom of the region N down: those
    /// pushed past the bottom are lost; blank rows come in at FROM.
    fn shift_down(&mut self, from: usize, n: usize) {
        let bottom = self.bottom;
        let n = n.min(bottom - from);
        if n == 0 {
            return;
        }
        let blank = Cell::blank(self.blank);
        self.screen[from..bottom].rotate_right(n);
        for row in &mut self.screen[from..from + n] {
            row.reset(self.cols, blank);
        }
        for row in &mut self.screen[from..bottom] {
            row.damaged = true;
        }
    }

    /// Inserts N blanks at the cursor, moving the rest of its row to the
    /// right: what goes past the last column is lost.
    pub(crate) fn insert_chars(&mut self, n: usize) {
        let Cursor { row, col, .. } = self.cursor;
        let n = n.min(self.cols - col);
        if n > 0 {
            self.screen[row].insert(col, n, Cell::blank(self.blank));
        }
        self.cursor.pending_wrap = false;
    }

    /// Deletes N cells at the cursor, moving the rest of its row to the left;
    /// blanks come in at the end.
    pub(crate) fn delete_chars(&mut self, n: usize) {
        let Cursor { row, col, .. } = self.cursor;
        let n = n.min(self.cols - col);
        if n > 0 {
            self.screen[row].delete(col, n, Cell::blank(self.blank));
        }
        self.cursor.pending_wrap = false;
    }

    /// Blanks N cells from the cursor, moving nothing.
    pub(crate) fn erase_chars(&mut self, n: usize) {
        let Cursor { row, col, .. } = self.cursor;
        let to = (col + n).min(self.cols);
        self.screen[row].fill(col, to, Cell::blank(self.blank));
    }

    /// Blanks what HOW says of the cursor's row.
    pub(crate) fn erase_in_line(&mut self, how: Erase) {
        let Cursor { row, col, .. } = self.cursor;
        let (from, to) = match how {
            Erase::ToEnd => (col, self.cols),
            Erase::ToStart => (0, col + 1),
            Erase::All => (0, self.cols),
        };
        self.screen[row].fill(from, to, Cell::blank(self.blank));
    }

    /// Blanks what HOW says of the screen.
    pub(crate) fn erase_in_display(&mut self, how: Erase) {
        let row = self.cursor.row;
        let rows = match how {
            Erase::ToEnd => row + 1..self.rows,
            Erase::ToStart => 0..row,
            Erase::All => 0..self.rows,
        };
        let blank = Cell::blank(self.blank);
        for line in &mut self.screen[rows] {
            line.fill(0, self.cols, blank);
        }
        if how != Erase::All {
            self.erase_in_line(how);
        }
    }

    pub(crate) fn clear_scrollback(&mut self) {
        self.scrollback.clear();
    }

    /// Shows the alternate screen, blank. The scrollback does not change while
    /// it shows.
    pub(crate) fn enter_alternate(&mut self) {
        if self.alternate {
            return;
        }
        mem::swap(&mut self.screen, &mut self.other);
        self.alternate = true;
        let blank = Cell::blank(self.blank);
        for row in &mut self.screen {
            row.reset(self.cols, blank);
        }
    }

    /// Shows the main screen again, as it was.
    pub(crate) fn leave_alternate(&mut self) {
        if !self.alternate {
            return;
        }
        mem::swap(&mut self.screen, &mut self.other);
        self.alternate = false;
        for row in &mut self.screen {
            row.damaged = true;
        }
    }

    /// Returns the rows of the screen changed since the last call, and
    /// forgets they were.
    pub(crate) fn take_damage(&mut self) -> Vec<usize> {
        self.screen
            .iter_mut()
            .enumerate()
            .filter_map(|(n, row)| mem::take(&mut row.damaged).then_some(n))
            .collect()
    }

    /// Makes the grid COLS by ROWS. The lines of the main screen and of the
    /// scrollback that the margin cut are joined and cut again at the new
    /// width, as REFLOW says, and the cursor stays on its cell; the alternate
    /// screen is cut or padded, for its program to draw again. The scrolling
    /// region becomes the whole screen.
    pub(crate) fn resize(&mut self, cols: usize, rows: usize, reflow: Reflow) {
        let (cols, rows) = clamp(cols, rows);
        if (cols, rows) == (self.cols, self.rows) {
            return;
        }
        let mut main = mem::take(if self.alternate {
            &mut self.other
        } else {
            &mut self.screen
        });
        let mut cursor = (!self.alternate).then_some(self.cursor);
        // Past the cursor and the last row written, the rows are blank and
        // can go.
        let used = main
            .iter()
            .rposition(|row| !row.is_blank())
            .map_or(0, |n| n + 1);
        main.truncate(used.max(cursor.map_or(0, |cursor| cursor.row + 1)));
        let mut screen = match reflow {
            Reflow::All => {
                let mut all: Vec<Row> = self.scrollback.drain(..).collect();
                if let Some(cursor) = &mut cursor {
                    cursor.row += all.len();
                }
                all.append(&mut main);
                if cols != self.cols {
                    (all, cursor) = rewrap(all, cols, cursor);
                }
                // The screen shows the last rows, and the cursor's.
                let mut start = all.len().saturating_sub(rows);
                if let Some(cursor) = &mut cursor {
                    start = start.min(cursor.row);
                    cursor.row -= start;
                }
                let mut screen = all.split_off(start);
                screen.truncate(rows);
                self.scrollback.extend(all);
                screen
            }
            Reflow::ScrollbackOnly => {
                // On a shorter screen, the rows over its top go to the
                // scrollback as they are.
                let mut over = main.len().saturating_sub(rows);
                if let Some(cursor) = &mut cursor {
                    over = over.min(cursor.row);
                    cursor.row -= over;
                }
                self.scrollback.extend(main.drain(..over));
                main.truncate(rows);
                if cols != self.cols {
                    let scrollback = self.scrollback.drain(..).collect();
                    self.scrollback = rewrap(scrollback, cols, None).0.into();
                }
                main
            }
        };
        let excess = self.scrollback.len().saturating_sub(self.scrollback_limit);
        self.scrollback.drain(..excess);
        for row in &mut self.scrollback {
            row.trim();
        }
        for row in &mut screen {
            row.fit(cols);
        }
        screen.resize_with(rows, || Row::new(cols, Cell::BLANK));
        *(if self.alternate {
            &mut self.other
        } else {
            &mut self.screen
        }) = screen;
        let alternate = if self.alternate {
            &mut self.screen
        } else {
            &mut self.other
        };
        alternate.resize_with(rows, || Row::new(cols, Cell::BLANK));
        for row in alternate {
            row.fit(cols);
        }
        let mut cursor = cursor.unwrap_or(self.cursor);
        cursor.row = cursor.row.min(rows - 1);
        if cursor.col >= cols {
            cursor.col = cols - 1;
            cursor.pending_wrap = false;
        }
        self.cursor = cursor;
        (self.cols, self.rows) = (cols, rows);
        (self.top, self.bottom) = (0, rows);
        for row in &mut self.screen {
            row.damaged = true;
        }
    }
}

/// Joins the rows of ROWS that the margin cut into their lines, and cuts
/// these again at COLS. CURSOR, by its index in ROWS, comes back on the cell
/// it was on.
fn rewrap(rows: Vec<Row>, cols: usize, cursor: Option<Cursor>) -> (Vec<Row>, Option<Cursor>) {
    let count = rows.len();
    let mut out = Vec::with_capacity(count);
    let mut moved = None;
    let mut line = Vec::new();
    let mut marks = Vec::new();
    let mut at = None;
    for (n, mut row) in rows.into_iter().enumerate() {
        let wrapped = row.wrapped();
        if !wrapped {
            row.cells.truncate(row.end());
        }
        if let Some(cursor) = cursor.filter(|cursor| cursor.row == n) {
            let past = cursor.col + usize::from(cursor.pending_wrap);
            let kept = past.min(row.cells.len());
            let before = row.cells[..kept]
                .iter()
                .filter(|cell| !cell.is_spacer())
                .count();
            at = Some(line.len() + before + past - kept);
        }
        let base = line.len();
        marks.extend(
            row.marks
                .into_iter()
                .map(|(col, text)| (base + usize::from(col), text)),
        );
        line.extend(
            row.cells
                .iter()
                .filter(|cell| !cell.is_spacer())
                .map(|cell| Cell {
                    flags: cell.flags & !WRAPPED,
                    ..*cell
                }),
        );
        if !wrapped || n + 1 == count {
            if let Some(cursor) = cut(&line, &mut marks, cols, at.take(), &mut out) {
                moved = Some(cursor);
            }
            if wrapped && let Some(last) = out.last_mut() {
                // Its line goes on past ROWS.
                last.set_wrapped(true);
            }
            line.clear();
        }
    }
    (out, moved)
}

/// Cuts LINE into rows of COLS at the end of OUT, with the combining
/// characters of MARKS, by their index in LINE. Returns where the cell at AT,
/// an index in LINE or past its end, went.
fn cut(
    line: &[Cell],
    marks: &mut Vec<(usize, String)>,
    cols: usize,
    at: Option<usize>,
    out: &mut Vec<Row>,
) -> Option<Cursor> {
    marks.sort_by_key(|(index, _)| *index);
    let mut marks = marks.drain(..).peekable();
    let mut row = Row::default();
    let mut cursor = None;
    let mut i = 0;
    while i < line.len() {
        let mut cell = line[i];
        if cell.is_tail() {
            // A tail without its head.
            cell = Cell::blank(cell.style);
        }
        let width = if cell.is_wide() { 2 } else { 1 };
        if row.cells.len() + width > cols {
            if row.cells.len() < cols {
                row.cells.push(Cell {
                    c: ' ',
                    style: 0,
                    flags: SPACER,
                });
            }
            row.set_wrapped(true);
            out.push(mem::take(&mut row));
        }
        let col = row.cells.len();
        if let Some(at) = at
            && (i..i + width).contains(&at)
        {
            cursor = Some(Cursor {
                row: out.len(),
                col: col + at - i,
                pending_wrap: false,
            });
        }
        while let Some((_, text)) = marks.next_if(|(index, _)| *index < i + width) {
            row.marks.push((col as u16, text));
        }
        row.cells.push(cell);
        if width == 2 {
            row.cells.push(Cell {
                c: ' ',
                style: cell.style,
                flags: TAIL,
            });
            if line.get(i + 1).is_some_and(Cell::is_tail) {
                i += 1;
            }
        }
        i += 1;
    }
    if let Some(at) = at
        && cursor.is_none()
    {
        // Past the end of the line: as far past the end of its last row.
        let col = row.cells.len() + at.saturating_sub(line.len());
        cursor = Some(Cursor {
            row: out.len(),
            col: col.min(cols - 1),
            pending_wrap: col == cols,
        });
    }
    out.push(row);
    cursor
}
