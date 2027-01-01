//! The window of a terminal: the rows of its grid the window shows, the live
//! screen or as far back in the scrollback as the window is scrolled, read
//! under the terminal's lock; the styles of the cells written into the
//! highlights; the cursor, in the shape the program asked for.
//!
//! Design: `doc/architettura-editor.typ, <term-disegno>`.
use crate::buffer::BufferTrait;
use crate::managers::Buffers;
use crate::term::grid::Row;
use crate::term::style::{CellStyle, Color as CellColor, Underline};
use crate::term::terminal::{CursorShape as TermCursor, Terminal};
use crate::ui::compose::{ComposeSettings, CursorShape, Highlight, RenderableWindowView};
use crate::ui::mode_line::{ModeLineView, expand_mode_line};
use crate::ui::text_scale::scaled_cells;
use crate::ui::windows::{Rect, Window};
use crate::ui::{Color, Face, Style, UnderlineStyle};
use std::cell::Cell;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

/// What a terminal's buffer carries its terminal's name under: a renamed
/// buffer keeps its terminal.
pub(crate) const TERMINAL: &str = "terminal";

/// A terminal as the windows that show it see it.
pub(crate) struct TerminalScreen {
    pub(crate) screen: Arc<Mutex<Terminal>>,
    /// The columns and rows of the window that shows it: the focused one,
    /// if that shows it, or the first composed.
    pub(crate) size: Cell<Option<(usize, usize)>>,
}

impl std::fmt::Debug for TerminalScreen {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TerminalScreen")
            .field("size", &self.size)
            .finish_non_exhaustive()
    }
}

/// The terminals, by name.
pub(crate) type TerminalScreens = HashMap<String, TerminalScreen>;

/// Returns the style a cell asks for, as a highlight writes it in: the
/// terminal's own colours are the theme's.
pub(crate) fn cell_style(style: &CellStyle) -> Style {
    let color = |color: CellColor| match color {
        CellColor::Default => None,
        CellColor::Indexed(index) => Some(Color::Indexed(index)),
        CellColor::Rgb(r, g, b) => Some(Color::Rgb(r, g, b)),
    };
    Style {
        fg: color(style.fg),
        bg: color(style.bg),
        bold: style.bold,
        italic: style.italic,
        underline: style.underline != Underline::None,
        underline_style: match style.underline {
            Underline::Double => UnderlineStyle::Double,
            Underline::Curly => UnderlineStyle::Curly,
            Underline::Dotted => UnderlineStyle::Dotted,
            Underline::Dashed => UnderlineStyle::Dashed,
            Underline::None | Underline::Single => UnderlineStyle::Single,
        },
        underline_color: color(style.underline_color),
        reverse: style.reverse,
        dim: style.dim,
        strike: style.strike,
        blink: style.blink,
        hidden: style.hidden,
    }
}

/// Composes WIN, of RECT without its status line, if its buffer is a
/// terminal's: the rows of the grid in place of the buffer's text, in cells
/// SCALE times as large as the frame's, no gutter, the status line if
/// HAS_MODE_LINE. Records the size it gives the terminal, in those cells, and
/// keeps its scroll, the rows back from the live screen, within the
/// scrollback. `None` for any other buffer.
pub(crate) fn terminal_view<B: BufferTrait>(
    win: &mut Window,
    rect: Rect,
    scale: f32,
    is_focused: bool,
    has_mode_line: bool,
    buffers: &Buffers<B>,
    settings: ComposeSettings<'_>,
) -> Option<RenderableWindowView> {
    let terminals = settings.terminals?;
    // The buffer before the terminal, and let go: the terminal's lock is a
    // leaf.
    let mut mode_line_spans = Vec::new();
    let (entry, mode_line) = {
        let buf = buffers.handle(&win.buffer_name)?;
        let buf = buf.read().unwrap_or_else(PoisonError::into_inner);
        let entry = terminals.get(buf.data::<String>(TERMINAL)?)?;
        let mode_line = has_mode_line.then(|| {
            let view = ModeLineView {
                point: buf.text.cursor_pos(),
                top: 0,
                bottom: 0,
            };
            expand_mode_line(
                settings.mode_line_format,
                &buf,
                view,
                "",
                settings.mode_line_directory,
                rect.width,
                &mut mode_line_spans,
            )
        });
        (entry, mode_line)
    };
    // The program is told the columns and rows the window has at its scale:
    // text made larger is fewer of them, as in Emacs.
    let (width, height) = (
        scaled_cells(rect.width, scale),
        scaled_cells(rect.height, scale),
    );
    if width > 0 && height > 0 && (is_focused || entry.size.get().is_none()) {
        entry.size.set(Some((width, height)));
    }
    win.scroll_x = 0;
    win.gutter_width = 0;
    let terminal = entry.screen.lock().unwrap_or_else(PoisonError::into_inner);
    win.scroll_y = win.scroll_y.min(terminal.grid().scrollback().len());
    let (lines, highlights, cursor) = compose_rows(&terminal, win.scroll_y, width, height);
    let modes = terminal.modes();
    let cursor_rel_pos = cursor.filter(|_| is_focused && modes.cursor_visible);
    let cursor_shape = Some(match modes.cursor_shape {
        TermCursor::Block => CursorShape::Block,
        TermCursor::Underline => CursorShape::Underline,
        TermCursor::Bar => CursorShape::Bar,
    });
    Some(RenderableWindowView {
        rect,
        buffer_name: win.buffer_name.clone(),
        title: None,
        is_focused,
        cursor_rel_pos,
        cursor_shape,
        lines,
        mode_line,
        mode_line_spans,
        highlights,
        anchor: None,
        has_border: false,
        gutter: Vec::new(),
        gutter_width: 0,
        scale,
    })
}

/// Returns the rows of TERMINAL that a window of WIDTH by HEIGHT shows, BACK
/// rows up from the live screen, the bottom row last; the runs of cells in a
/// style other than the default, as highlights; and where the cursor is on
/// them, if it is.
fn compose_rows(
    terminal: &Terminal,
    back: usize,
    width: usize,
    height: usize,
) -> (Vec<String>, Vec<Highlight>, Option<(usize, usize)>) {
    let grid = terminal.grid();
    let scrollback = grid.scrollback();
    let bottom = (scrollback.len() + grid.rows()).saturating_sub(back);
    let first = bottom.saturating_sub(height);
    let row_at = |n: usize| match n.checked_sub(scrollback.len()) {
        Some(n) => grid.row(n),
        None => &scrollback[n],
    };
    // Each style once a frame, however many runs have it.
    let mut styles: HashMap<u16, Style> = HashMap::new();
    let mut lines = Vec::with_capacity(bottom - first);
    let mut highlights = Vec::new();
    for (index, n) in (first..bottom).enumerate() {
        lines.push(compose_row(
            row_at(n),
            index,
            width,
            &mut |index| {
                *styles
                    .entry(index)
                    .or_insert_with(|| cell_style(grid.style(index)))
            },
            &mut highlights,
        ));
    }
    let cursor = grid.cursor();
    let at = scrollback.len() + cursor.row;
    let cursor = (first..bottom)
        .contains(&at)
        .then(|| (cursor.col.min(width.saturating_sub(1)), at - first));
    (lines, highlights, cursor)
}

/// Returns the text of ROW cut to WIDTH cells, and adds to HIGHLIGHTS a run
/// on window row INDEX for each stretch of cells in one style other than the
/// default, which STYLE gives.
fn compose_row(
    row: &Row,
    index: usize,
    width: usize,
    style: &mut impl FnMut(u16) -> Style,
    highlights: &mut Vec<Highlight>,
) -> String {
    let cells = row.cells();
    let mut text = String::with_capacity(cells.len().min(width));
    let mut run: Option<(u16, usize)> = None;
    let mut end_run = |run: Option<(u16, usize)>, end: usize, highlights: &mut Vec<Highlight>| {
        if let Some((index_of_style, start)) = run
            && index_of_style != 0
        {
            highlights.push(Highlight {
                row: index,
                start_col: start,
                end_col: end,
                face: Face::DEFAULT,
                style: Some(style(index_of_style)),
            });
        }
    };
    let shown = cells.len().min(width);
    for (col, cell) in cells[..shown].iter().enumerate() {
        if run.is_none_or(|(index_of_style, _)| index_of_style != cell.style()) {
            end_run(run, col, highlights);
            run = Some((cell.style(), col));
        }
        if cell.is_tail() {
            continue;
        }
        if cell.is_spacer() || (cell.is_wide() && col + 1 == width) {
            // A wide character the edge cuts is a space, so that nothing
            // after it moves.
            text.push(' ');
            continue;
        }
        text.push(cell.char());
        if let Some(marks) = row.marks(col) {
            text.push_str(marks);
        }
    }
    end_run(run, shown, highlights);
    text
}
