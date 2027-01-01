//! Composing a window: from its buffer and its scroll to the rows, the
//! highlights, the gutter, the cursor and the status line a front end draws.
//!
//! Design: `doc/architettura-editor.typ, <composizione>`.
use crate::buffer::{BufferTrait, mark::region_bounds};
use crate::managers::Buffers;
use crate::text::rectangle::Rectangle;
use crate::text::search::Pattern;
use crate::ui::findings::{self, FindingMarks};
use crate::ui::gutter::{
    self, GutterCell, GutterSpec, LineNumbers, LineSigns, MIN_TEXT_WIDTH_FOR_GUTTER, gutter_cells,
    gutter_columns, sign_columns,
};
use crate::ui::layout::{self, BufferHighlight, Layout, Sideways, TabWidths};
use crate::ui::mode_line::{ModeLineView, expand_mode_line};
use crate::ui::text_scale::{frame_cells, scaled_cells, text_scale};
use crate::ui::scroll_groups;
use crate::ui::visibility::{DrawnLines, Visibility};
use crate::ui::visual_lines::{self, VisualLines};
use crate::ui::width::{cells, cut};
use crate::ui::windows::{Focus, LayoutNode, Rect, Window, WindowId, WindowRows, split_rects};
use crate::ui::{Face, Style};

/// How many matches one window draws at most: a screenful of a pattern that
/// matches every character is still a screenful, but the scan stops.
pub const MATCHES_PER_WINDOW: usize = 2000;

/// A run of a drawn row to draw in a face of its own, in screen coordinates
/// within the window, scrolled and clipped already.
#[derive(Clone, Debug, PartialEq)]
pub struct Highlight {
    /// The row within the window, from 0.
    pub row: usize,
    /// The columns within the row, in characters, the end excluded.
    pub start_col: usize,
    pub end_col: usize,
    pub face: Face,
    /// A style written in, drawn in place of the face's: what a terminal's
    /// cells ask for, which the registry of faces would grow without end to
    /// hold.
    pub style: Option<Style>,
}

/// The shape a cursor is asked to have.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorShape {
    Block,
    Underline,
    Bar,
}

/// A rule between windows side by side: where, drawn with which character,
/// in which face.
#[derive(Clone, Debug, PartialEq)]
pub struct Separator {
    pub rect: Rect,
    pub ch: char,
    pub face: Face,
}

/// What Lisp says about how windows are drawn, read once per frame before any
/// lock is taken, and carried down the tree as one argument.
#[derive(Clone, Copy, Debug)]
pub struct ComposeSettings<'a> {
    pub mode_line_format: &'a super::ModeLineFormat,
    /// What `%d` in the status line needs besides the buffer.
    pub mode_line_directory: &'a crate::ui::mode_line::ModeLineDirectory,
    /// The line numbers of a window whose buffer has them on.
    pub gutter: GutterSpec,
    /// How far a Tab reaches, mode by mode.
    pub tabs: &'a TabWidths,
    /// Effective fill columns where a vertical guide is enabled.
    pub fill_guide: Option<&'a super::FillColumnGuide>,
    /// The matches of the search or the replace in progress, if they are
    /// drawn.
    pub matches: Option<&'a SearchMarks>,
    /// The delimiters drawn in the focused window, if any.
    pub spots: Option<&'a SpotMarks>,
    /// The findings drawn over the buffers shown, if any.
    pub findings: Option<&'a FindingMarks>,
    /// How many lines a window scrolls to bring back a point that has left
    /// it, before it puts point's line in the middle instead: see
    /// [`follow_point`].
    pub scroll_conservatively: usize,
    /// The terminals, whose grids the windows that show them draw.
    pub(crate) terminals: Option<&'a super::TerminalScreens>,
    /// How much larger each step of a buffer's text scale makes its text,
    /// `text-scale-mode-step`, when the front end draws text at any scale;
    /// `None` composes every window in the frame's cells.
    pub text_scale_step: Option<f32>,
}

/// The name of the minor mode that draws the blanks at the ends of lines, in
/// [`Face::TRAILING_WHITESPACE`], in the buffers where it is on. Only a
/// buffer visiting a file draws them.
pub(crate) const WHITESPACE_MODE: &str = "whitespace-mode";

/// The matches of a search or a replace in progress: drawn, in
/// [`Face::LAZY_HIGHLIGHT`], on the lines each window showing BUFFER shows,
/// and looked for nowhere else.
#[derive(Clone, Debug)]
pub struct SearchMarks {
    /// The buffer searched.
    pub buffer: String,
    pub pattern: Pattern,
    /// An incremental search with a live match owns the region.
    pub current_region: bool,
    /// The characters a match must lie within: a replace's region, or the
    /// whole buffer.
    pub from: usize,
    pub to: usize,
}

/// Characters drawn in a face of their own in one window, each at its offset:
/// the delimiters `show-paren-mode` pairs.
#[derive(Clone, Debug, PartialEq)]
pub struct SpotMarks {
    pub window: WindowId,
    pub spots: Vec<(usize, Face)>,
}

/// One window, as it is drawn: owned data, which outlives the locks it was
/// composed under. `Default` is a window of nothing, nowhere, at the frame's
/// scale, for the tests.
///
/// The rectangle, the gutter's width and the status line are in the frame's
/// cells; the rows, the highlights, the cursor and the gutter's cells are in
/// the window's own, [`Self::scale`] times as large, of which
/// [`Self::text_size`] fit in the rectangle.
#[derive(Clone, Debug, PartialEq)]
pub struct RenderableWindowView {
    pub anchor: Option<crate::ui::WindowId>,
    /// Where the text goes, in the frame's cells: the status line, the
    /// border and the gutter are drawn around it.
    pub rect: Rect,
    pub buffer_name: String,
    /// What its border is labelled with, when it has one; the buffer's name
    /// otherwise.
    pub title: Option<String>,
    pub is_focused: bool,
    /// Where the cursor is, from the rectangle's corner, when it is drawn.
    pub cursor_rel_pos: Option<(usize, usize)>,
    /// The shape the cursor is asked to have; `None` for the front end's own.
    pub cursor_shape: Option<CursorShape>,
    /// The text of each row, scrolled and cut to the rectangle.
    pub lines: Vec<String>,
    /// The status line, drawn on the row below the rectangle; `None` for a
    /// window with no room for one, and for a floating window.
    pub mode_line: Option<String>,
    /// Faces on the status line, in screen cells from the start of the gutter.
    pub mode_line_spans: Vec<super::ModeLineSpan>,
    /// Runs of `lines` drawn in a face other than the default, later ones
    /// over earlier ones.
    pub highlights: Vec<Highlight>,
    pub has_border: bool,
    /// The gutter, a cell for each row, drawn in the `gutter_width` columns
    /// left of the rectangle; empty when there is none.
    pub gutter: Vec<GutterCell>,
    /// How many of the frame's columns [`Self::gutter`] takes, zero for
    /// none: stated, since the status line spans it too and a window with no
    /// rows has no cell.
    pub gutter_width: usize,
    /// How large a cell of the text and of the gutter is, in the frame's: 1,
    /// unless the buffer's text is scaled and the front end declared that it
    /// draws scaled text. The status line is the frame's size whatever it is.
    pub scale: f32,
}

impl Default for RenderableWindowView {
    fn default() -> Self {
        Self {
            rect: Rect::default(),
            buffer_name: String::new(),
            title: None,
            is_focused: false,
            cursor_rel_pos: None,
            cursor_shape: None,
            lines: Vec::new(),
            mode_line: None,
            mode_line_spans: Vec::new(),
            highlights: Vec::new(),
            anchor: None,
            has_border: false,
            gutter: Vec::new(),
            gutter_width: 0,
            scale: 1.0,
        }
    }
}

impl RenderableWindowView {
    /// Returns how many columns and rows of text the window has: as many of
    /// its own cells as fit in [`Self::rect`], the rectangle's own at the
    /// frame's scale.
    pub fn text_size(&self) -> (usize, usize) {
        (
            scaled_cells(self.rect.width, self.scale),
            scaled_cells(self.rect.height, self.scale),
        )
    }

    /// Returns how many of the window's own cells fit in its gutter: what the
    /// cells of [`Self::gutter`] are drawn across.
    pub fn gutter_size(&self) -> usize {
        scaled_cells(self.gutter_width, self.scale)
    }
}

impl LayoutNode {
    /// Composes every window of this tree, drawn in RECT, into OUT_VIEWS, in
    /// layout order, and the rules between them into OUT_SEPARATORS; FOCUS
    /// says which window has the keyboard, SETTINGS what Lisp asks for.
    ///
    /// Each window's scroll follows point when point has moved, those that
    /// scroll together are then brought to the same row, and what each window
    /// was composed into is recorded on it: see [`Window`].
    pub fn compute_tiled_views<B: BufferTrait>(
        &mut self,
        rect: Rect,
        focus: Focus,
        buffers: &Buffers<B>,
        settings: ComposeSettings<'_>,
        out_views: &mut Vec<RenderableWindowView>,
        out_separators: &mut Vec<Rect>,
    ) {
        let mut windows = Vec::new();
        self.lay_out(rect, &mut windows, out_separators);
        let mut settled: Vec<Settled<'_>> = windows
            .into_iter()
            .map(|(win, rect)| settle(win, rect, focus, buffers, settings))
            .collect();
        let texts = settled
            .iter_mut()
            .filter_map(|window| match window {
                Settled::Text(text) => Some(text),
                Settled::Terminal(_) => None,
            })
            .collect();
        scroll_groups::align(texts, buffers, settings.tabs);
        out_views.extend(settled.into_iter().map(|window| match window {
            Settled::Text(text) => text.draw(buffers, settings),
            Settled::Terminal(view) => view,
        }));
    }

    /// Shares RECT among the windows of this tree: each goes into OUT with
    /// its rectangle, in layout order, and the rules between them into
    /// OUT_SEPARATORS.
    fn lay_out<'a>(
        &'a mut self,
        rect: Rect,
        out: &mut Vec<(&'a mut Window, Rect)>,
        out_separators: &mut Vec<Rect>,
    ) {
        match self {
            LayoutNode::Leaf(win) => out.push((win, rect)),
            LayoutNode::Split {
                orientation,
                division,
                left,
                right,
            } => {
                let (first, second, rule) = split_rects(orientation, division, rect);
                // Before the children, so that the rules come out in the order
                // they are found.
                if let Some(rule) = rule {
                    out_separators.push(rule);
                }
                left.lay_out(first, out, out_separators);
                right.lay_out(second, out, out_separators);
            }
        }
    }
}

/// A window whose view has settled, and that is left to be drawn: where every
/// window is, is known before any is drawn, since those that scroll together
/// go where one of them is.
enum Settled<'a> {
    /// A terminal's, which draws its grid and has nothing to settle.
    Terminal(RenderableWindowView),
    Text(TextWindow<'a>),
}

/// A window of text whose view has settled.
pub(super) struct TextWindow<'a> {
    pub win: &'a mut Window,
    is_focused: bool,
    /// Whether point is the buffer's own, which the view follows: in the
    /// window with the keyboard, in the one a prompt was opened from, and in
    /// a preview's.
    pub follows_point: bool,
    has_mode_line: bool,
    /// Where its text goes in the frame, once the status line and the gutter
    /// have had their part, and the same rectangle in the window's own cells,
    /// which the scroll, the rows, the cursor and the highlights count in.
    rect: Rect,
    pub grid: Rect,
    /// The columns of the gutter in the window's own cells, those of the
    /// numbers, or of a prompt's question, and those of the signs in front of
    /// them, and how many of the frame's they are.
    numbers: GutterSpec,
    numbers_width: usize,
    signs_width: usize,
    gutter_frame_width: usize,
    /// Whether one of the columns of signs is the overlays'.
    signed: bool,
    /// Point's line and column, and how many lines there are; `None` when the
    /// buffer has gone.
    point: Option<(usize, usize)>,
    line_count: usize,
    visibility: Visibility,
    pub layout: Layout,
}

/// Settles the view of WIN, drawn in RECT: shares out the rectangle, and
/// scrolls the window after point when point has moved.
fn settle<'a, B: BufferTrait>(
    win: &'a mut Window,
    rect: Rect,
    focus: Focus,
    buffers: &Buffers<B>,
    settings: ComposeSettings<'_>,
) -> Settled<'a> {
    let is_focused = win.id == focus.id;
    // A window that changed shape follows point again, or a resize could leave
    // the cursor off its bottom.
    let resized = win.rect != rect;
    // The whole window, status line included: what a click is tested against.
    win.rect = rect;

    // The status line takes the bottom row, before anything reads the
    // rectangle; a window of one row keeps it for text. What it says waits for
    // the view to settle: `%p` describes the view.
    let has_mode_line =
        win.show_mode_line && rect.height >= 2 && buffers.handle(&win.buffer_name).is_some();
    let rect = if has_mode_line {
        Rect {
            height: rect.height - 1,
            ..rect
        }
    } else {
        rect
    };

    // How large a cell of its text is, in the frame's, and so how many rows of
    // text fit: a screenful.
    let scale = window_scale(win, buffers, settings);
    win.scale = scale;
    win.text_frame_rows = rect.height;
    win.text_height = scaled_cells(rect.height, scale);

    // A terminal's window draws its grid, not its buffer's text.
    if let Some(view) = super::terminal::terminal_view(
        win,
        rect,
        scale,
        is_focused,
        has_mode_line,
        buffers,
        settings,
    ) {
        return Settled::Terminal(view);
    }

    // A prompt moves point in its originating view (e.g. C-s). Other views of
    // that buffer keep their own markers and scroll.
    let follows_point = is_focused || win.id == focus.origin;

    // Point, the line count and what the gutter shows, read under one
    // acquisition of the buffer's lock: the gutter and the scroll both need
    // them.
    let (point_and_size, numbered, signed, visibility, by_rows) = buffers
        .handle(&win.buffer_name)
        .map(|buf| {
            let buf = buf
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let (line, col) = buf.text.cursor_pos();
            (
                Some((line, col, buf.text.cursor_pos_1d(), buf.text.line_count())),
                buf.minor_mode_enabled(gutter::MODE),
                !win.is_prompt() && gutter::has_overlay_signs(&buf),
                // The lines the window may draw: those of the part the buffer
                // is narrowed to.
                Visibility::of(&buf),
                visual_lines::rows_are_not_lines(&buf),
            )
        })
        .unwrap_or((None, false, false, Visibility::whole(1), false));
    // Ignore a superseded preview if another command has already moved point
    // in the shared buffer before this frame.
    let preview = win
        .preview_point
        .take()
        .is_some_and(|at| point_and_size.is_some_and(|(_, _, offset, _)| offset == at));
    let follows_point = follows_point || preview;
    if preview {
        win.followed = None;
    }
    // No buffer is numbered as an empty one.
    let line_count = point_and_size.map_or(0, |(_, _, _, count)| count);
    // The numbers Lisp asks for, where the buffer has its mode on.
    let numbers = if numbered {
        settings.gutter
    } else {
        GutterSpec {
            numbers: LineNumbers::Off,
            ..settings.gutter
        }
    };

    // The gutter comes out of the rectangle, as the status line did: the
    // scroll, the cursor and the highlights know only the text's columns. The
    // minibuffer's gutter is its question, in place of the line numbers: the
    // answer starts after it, and a click is counted from there as from the
    // numbers. Counted in the window's own cells, as large as the text's: the
    // gutter is drawn at the text's scale.
    let columns = scaled_cells(rect.width, scale);
    let numbers_width = match &win.prompt {
        Some(prompt) => prompt_columns(&prompt.text, columns),
        None => gutter_columns(numbers, line_count, columns),
    };
    // The signs in front of the numbers, a column for each kind the buffer
    // has, if the text keeps room enough.
    let kinds = usize::from(findings_of(win, settings).is_some()) + usize::from(signed);
    let signs_width = Some(sign_columns(kinds))
        .filter(|signs| columns >= numbers_width + signs + MIN_TEXT_WIDTH_FOR_GUTTER)
        .unwrap_or(0);
    // And taken out of the frame's columns, all those it reaches into: the
    // text starts on a column of the frame.
    let gutter_frame_width = frame_cells(signs_width + numbers_width, scale).min(rect.width);

    win.gutter_width = gutter_frame_width;
    let rect = Rect {
        x: rect.x + gutter_frame_width as isize,
        width: rect.width - gutter_frame_width,
        ..rect
    };
    // The text's own cells, which everything below counts in: the scroll, the
    // rows, the cursor, the highlights and the gutter's rows. The rectangle in
    // the frame is still where they go.
    let grid = Rect {
        width: scaled_cells(rect.width, scale),
        height: scaled_cells(rect.height, scale),
        ..rect
    };

    let layout = if by_rows {
        reconcile_rows(win, &grid, buffers, settings, follows_point, resized)
    } else {
        let point = point_and_size.filter(|_| follows_point);
        let point = point.map(|(line, column, offset, _)| (line, column, offset));
        reconcile_lines(win, &grid, buffers, settings, &visibility, point, resized)
    };
    Settled::Text(TextWindow {
        win,
        is_focused,
        follows_point,
        has_mode_line,
        rect,
        grid,
        numbers,
        numbers_width,
        signs_width,
        gutter_frame_width,
        signed,
        point: point_and_size.map(|(line, column, _, _)| (line, column)),
        line_count,
        visibility,
        layout,
    })
}

/// Returns the findings about WIN's buffer that SETTINGS ask to be drawn: a
/// prompt's gutter is its question, and has no signs.
fn findings_of<'a>(
    win: &Window,
    settings: ComposeSettings<'a>,
) -> Option<&'a findings::BufferFindings> {
    settings
        .findings
        .and_then(|marks| marks.of(&win.buffer_name))
        .filter(|_| !win.is_prompt())
}

impl TextWindow<'_> {
    /// Draws the window, and records on it what the mouse and the commands
    /// read until the next frame.
    fn draw<B: BufferTrait>(
        self,
        buffers: &Buffers<B>,
        settings: ComposeSettings<'_>,
    ) -> RenderableWindowView {
        let Self {
            win,
            is_focused,
            follows_point,
            has_mode_line,
            rect,
            grid,
            numbers,
            numbers_width,
            signs_width,
            gutter_frame_width,
            signed,
            point,
            line_count,
            visibility,
            layout,
        } = self;
        let findings = findings_of(win, settings);
        let by_rows = win.rows.is_some();

        let cursor_rel_pos = point.filter(|_| is_focused).and_then(|(line, column)| {
            if by_rows {
                return layout
                    .row_of_position(line, column)
                    .map(|(index, row)| (row.to_screen(column), index));
            }
            let screen = layout
                .row_of_line(line)
                .map_or(column, |(_, row)| row.to_screen(column));
            let row = if visibility.is_whole() {
                line.saturating_sub(win.scroll_y)
            } else {
                visibility
                    .rank(line)
                    .saturating_sub(visibility.rank(win.scroll_y))
            };
            Some((screen, row))
        });
        let cursor_rel_pos =
            cursor_rel_pos.map(|(screen, row)| (screen.saturating_sub(win.scroll_x), row));

        // The lines of the rows, for a click, where they skip some.
        win.row_lines = if !by_rows && visibility.hides_lines() {
            layout.rows().iter().map(|row| row.line).collect()
        } else {
            Vec::new()
        };

        // What the window gives back when it is focused again, and what its
        // status line says, once the view has settled.
        let window_point = keep_window_point(win, &layout, buffers, follows_point);
        let point_line = window_point.or(point).map_or(0, |(line, _)| line);
        let mut mode_line_spans = Vec::new();
        let mode_line = buffers
            .handle(&win.buffer_name)
            .filter(|_| has_mode_line)
            .zip(window_point)
            .map(|(buffer, point)| {
                let view = ModeLineView {
                    point,
                    top: win.scroll_y,
                    bottom: layout.rows().last().map_or(win.scroll_y, |row| row.line),
                };
                expand_mode_line(
                    settings.mode_line_format,
                    &buffer
                        .read()
                        .unwrap_or_else(std::sync::PoisonError::into_inner),
                    view,
                    findings.map_or("", |found| found.count.as_str()),
                    settings.mode_line_directory,
                    rect.width + gutter_frame_width,
                    &mut mode_line_spans,
                )
            });

        let mut lines = layout.visible_text(win.scroll_x, grid.width);
        // Later entries are drawn over earlier ones: see `window_highlights`.
        let in_buffer = window_highlights(win, &grid, buffers, settings, is_focused, &layout);
        // In buffer columns until here; `place` maps, scrolls and cuts them.
        let mut highlights = hl_line_highlights(win, &layout, buffers, is_focused, grid.width);
        highlights.extend(layout::place(&layout, in_buffer, win.scroll_x, grid.width));
        // The virtual text's own faces last, over the colouring around it.
        highlights.extend(layout.virtual_highlights(win.scroll_x, grid.width));
        highlights.extend(layout.truncation_highlights(win.scroll_x, grid.width));
        if !win.is_prompt()
            && let Some(guide) = settings.fill_guide
        {
            guide.draw(
                &win.buffer_name,
                &grid,
                win.scroll_x,
                &mut lines,
                &mut highlights,
            );
        }

        // After the scroll, which decides the lines numbered. Row by row where
        // a row is not the line after the one above: a wrapped line's
        // continuations, a row of virtual text, and the rows of a narrowed
        // buffer, which end at its last line.
        let gutter_width = signs_width + numbers_width;
        let gutter_cells = match &win.prompt {
            Some(prompt) => prompt_cells(&prompt.text, gutter_width, win.scroll_y, grid.height),
            None if (by_rows || !visibility.is_whole()) && numbers_width > 0 => (0..grid.height)
                .map(|index| {
                    if let Some(row) = layout.row(index)
                        && row.starts_line()
                    {
                        gutter_cells(numbers, numbers_width, row.line, 1, line_count, point_line)
                            .remove(0)
                    } else {
                        GutterCell {
                            text: " ".repeat(numbers_width),
                            face: Face::LINE_NUMBER,
                            ..GutterCell::default()
                        }
                    }
                })
                .collect(),
            None => gutter_cells(
                numbers,
                numbers_width,
                win.scroll_y,
                grid.height,
                line_count,
                point_line,
            ),
        };
        let gutter_cells = if signs_width > 0 {
            let signs = window_signs(win, buffers, findings, signed, grid.height);
            gutter::with_signs(&layout, &signs, gutter_cells, grid.height)
        } else {
            gutter_cells
        };

        RenderableWindowView {
            rect,
            buffer_name: win.buffer_name.clone(),
            title: win.prompt.as_ref().map(|prompt| prompt.text.clone()),
            is_focused,
            cursor_rel_pos,
            lines,
            highlights,
            mode_line,
            mode_line_spans,
            anchor: None,
            has_border: false,
            gutter: gutter_cells,
            gutter_width: gutter_frame_width,
            cursor_shape: None,
            scale: win.scale,
        }
    }
}

/// Settles the view of WIN, each of whose rows is a line VISIBILITY draws, and
/// returns its rows. POINT is the line, the column and the offset of the
/// point the view follows, if it follows one.
fn reconcile_lines<B: BufferTrait>(
    win: &mut Window,
    grid: &Rect,
    buffers: &Buffers<B>,
    settings: ComposeSettings<'_>,
    visibility: &Visibility,
    point: Option<(usize, usize, usize)>,
    resized: bool,
) -> Layout {
    let had_rows = win.rows.take().is_some();
    // A view left on a line no longer drawn -- above the part the buffer has
    // just been narrowed to -- starts at the nearest one that is.
    if !visibility.is_whole() {
        win.scroll_y = visibility.nearest(win.scroll_y);
    }
    // Composed before the scroll follows point, since what must be visible is
    // the cursor's screen column, which the row knows; composed again if the
    // scroll moves.
    let mut layout = compose_layout(win, grid, buffers, settings.tabs);
    let Some((line, column, offset)) = point else {
        return layout;
    };
    // The view follows point only when point has moved, so that the wheel can
    // scroll away from it, as in Emacs.
    let point_moved = win.followed != Some(offset) || had_rows;
    win.followed = Some(offset);
    if !point_moved && !resized {
        return layout;
    }
    let scrolled_from = win.scroll_y;
    // A window that only changed shape scrolls just enough: centring would
    // move the text under a cursor that has not moved.
    let conservatively = if point_moved {
        settings.scroll_conservatively
    } else {
        usize::MAX
    };
    win.scroll_y = if visibility.is_whole() {
        follow_point(win.scroll_y, line, grid.height, conservatively)
    } else {
        // Counted in the lines drawn, as the scroll commands count: the rows
        // between two lines are the lines drawn between them.
        visibility.line_at(follow_point(
            visibility.rank(win.scroll_y),
            visibility.rank(line),
            grid.height,
            conservatively,
        ))
    };
    // Other lines, so other rows: composed again.
    if win.scroll_y != scrolled_from {
        layout = compose_layout(win, grid, buffers, settings.tabs);
    }
    // A long line was composed around the view it had.
    if follow_sideways(win, &layout, (line, column), grid.width) && layout.has_parts() {
        layout = compose_layout(win, grid, buffers, settings.tabs);
    }
    layout
}

/// Scrolls WIN, WIDTH cells wide, sideways just enough to show the character
/// at (LINE, COLUMN), point's, on its row of LAYOUT, and returns whether it
/// had to.
fn follow_sideways(
    win: &mut Window,
    layout: &Layout,
    (line, column): (usize, usize),
    width: usize,
) -> bool {
    let scrolled_from = win.scroll_x;
    // The cells of point's character, which virtual text, a Tab or a wide
    // character make differ from its column: all of them are to be seen.
    let row = layout.row_of_line(line).map(|(_, row)| row);
    let (screen, cells) = row.map_or((column, 1), |row| {
        (row.to_screen(column), row.cells_at(column))
    });
    // Nor under the `$` of a view scrolled sideways, in its first cell, or of
    // a line going on past it, in its last.
    if screen < win.scroll_x + usize::from(win.scroll_x > 0) {
        win.scroll_x = screen.saturating_sub(1);
    } else if screen + cells > win.scroll_x + width {
        win.scroll_x = (screen + cells).saturating_sub(width);
    }
    if screen + cells == win.scroll_x + width
        && row.is_some_and(|row| row.truncated(win.scroll_x, width).1)
    {
        win.scroll_x += 1;
    }
    win.scroll_x != scrolled_from
}

/// Returns how large a cell of WIN's text is, in the frame's: as large as its
/// buffer's text scale makes it, when SETTINGS say the front end draws scaled
/// text, and the frame's otherwise -- and in a prompt's window, whose rows
/// are counted for its lines and its question. A floating window's too, which
/// grows about its middle for it.
pub(crate) fn window_scale<B: BufferTrait>(
    win: &Window,
    buffers: &Buffers<B>,
    settings: ComposeSettings<'_>,
) -> f32 {
    let Some(step) = settings.text_scale_step else {
        return 1.0;
    };
    if win.is_prompt() {
        return 1.0;
    }
    buffers.handle(&win.buffer_name).map_or(1.0, |buf| {
        let steps = buf
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .text_scale;
        text_scale(step, steps)
    })
}

/// Keeps WIN's point, a marker in the buffer it shows that the edits move,
/// and returns it as a line and a column: the buffer's point in a window
/// that FOLLOWS it, and in any other where the window left it -- or, in one
/// that has none yet, as a window just made by a split, the buffer's point
/// when LAYOUT shows it and the start of the view when it does not.
fn keep_window_point<B: BufferTrait>(
    win: &mut Window,
    layout: &Layout,
    buffers: &Buffers<B>,
    follows: bool,
) -> Option<(usize, usize)> {
    let handle = buffers.handle(&win.buffer_name)?;
    // Read first: only a point that has moved has the buffer written, and a
    // frame does not wait for a reader on another thread to change nothing.
    let (at, kept, place) = {
        let buf = handle
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let kept = win.point.and_then(|marker| buf.markers.get(marker));
        let at = match kept {
            Some(at) if !follows => at.min(buf.text.len()),
            _ => {
                let (line, column) = buf.text.cursor_pos();
                if follows || layout.row_of_position(line, column).is_some() {
                    buf.text.cursor_pos_1d()
                } else {
                    let (line, column) = layout
                        .row(0)
                        .map_or((win.scroll_y, 0), |row| (row.line, row.to_buffer(0)));
                    buf.text.cursor_2d_to_1d(line, column)
                }
            }
        };
        (at, kept, buf.text.cursor_1d_to_2d(at))
    };
    if kept != Some(at) {
        let mut buf = handle
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !win.point.is_some_and(|marker| buf.markers.set(marker, at)) {
            win.point = Some(buf.markers.add_window(at));
        }
    }
    Some(place)
}

/// Settles the view of WIN, whose rows are not its lines one each, in visual
/// rows, and returns them. `scroll_y` remains a logical line; which of its
/// rows is at the top belongs to this particular window.
fn reconcile_rows<B: BufferTrait>(
    win: &mut Window,
    rect: &Rect,
    buffers: &Buffers<B>,
    settings: ComposeSettings<'_>,
    follows: bool,
    resized: bool,
) -> Layout {
    let Some(buf) = buffers.handle(&win.buffer_name) else {
        return Layout::default();
    };
    let buf = buf
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let tab_width = settings.tabs.of(&buf.current_mode);
    let wraps = buf.minor_mode_enabled(visual_lines::MODE);
    if wraps {
        win.scroll_x = 0;
    }
    let visual = VisualLines::of(win, &buf, rect.width, tab_width);
    let (line, column) = buf.text.cursor_pos();
    let offset = buf.text.cursor_pos_1d();
    let (point, _) = visual.position(line, column);
    let mut top = visual.normalize(win.top());
    let moved = win.followed != Some(offset);
    let reflowed = win.rows.as_ref().is_none_or(|old| {
        old.width != rect.width || old.tab_width != tab_width || old.version != buf.version
    });
    let mut layout = visual.compose(top, rect.height);
    let lost_point = win.rows.as_ref().is_some_and(|old| {
        old.layout.row_of_position(line, column).is_some()
            && layout.row_of_position(line, column).is_none()
    });
    if follows {
        win.followed = Some(offset);
        if rect.height > 0
            && (moved || resized || reflowed || lost_point)
            && layout.row_of_position(line, column).is_none()
        {
            let height = rect.height.saturating_sub(1).min(isize::MAX as usize) as isize;
            let bottom = visual.advance(top, height);
            let conservative = settings.scroll_conservatively.min(isize::MAX as usize) as isize;
            let close = if point < top {
                visual.advance(point, conservative) >= top
            } else {
                point <= visual.advance(bottom, conservative)
            };
            top = if !moved || settings.scroll_conservatively >= NEVER_RECENTER || close {
                if point < top {
                    point
                } else {
                    visual.advance(point, -height)
                }
            } else {
                visual.advance(point, -((height as f64 * 0.5).round() as isize))
            };
            layout = visual.compose(top, rect.height);
        }
        // What fills a row of virtual text to the window's edge, and a long
        // line, were composed for where the view was.
        if !wraps
            && (moved || resized)
            && follow_sideways(win, &layout, (line, column), rect.width)
        {
            layout = VisualLines::of(win, &buf, rect.width, tab_width).compose(top, rect.height);
        }
    }
    win.scroll_y = top.line;
    win.rows = Some(WindowRows {
        row: top.row,
        layout: layout.clone(),
        width: rect.width,
        tab_width,
        version: buf.version,
    });
    layout
}

/// Returns the signs of each kind the gutter of WIN has a column for, on the
/// lines it shows in ROWS rows: those of FOUND, the findings about its
/// buffer, and those of the overlays, when SIGNED.
fn window_signs<B: BufferTrait>(
    win: &Window,
    buffers: &Buffers<B>,
    found: Option<&findings::BufferFindings>,
    signed: bool,
    rows: usize,
) -> Vec<LineSigns> {
    let Some(buf) = buffers.handle(&win.buffer_name) else {
        // The columns stay, and are blank.
        return vec![LineSigns::new(); usize::from(found.is_some()) + usize::from(signed)];
    };
    let buf = buf
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let drawn = DrawnLines::of(&buf, win.scroll_y, rows);
    let findings = found.map(|found| findings::line_signs(&buf, found, (drawn.first, drawn.end)));
    let overlays = signed.then(|| gutter::overlay_signs(&buf, &drawn));
    findings.into_iter().chain(overlays).collect()
}

/// The columns a minibuffer window keeps for the answer however long the
/// question is, so that what is typed can be seen; half the window when it
/// is narrower than twice as many.
const MIN_ANSWER_COLUMNS: usize = 20;

/// Returns how many columns the question PROMPT takes in front of the answer
/// in a minibuffer window WIDTH columns wide: all of it, and one column more
/// when it does not end in a blank, but never so many that fewer than
/// [`MIN_ANSWER_COLUMNS`] are left for the answer, or half of WIDTH in a
/// narrow window, and one at least. A question that does not fit is shortened
/// in the middle by [`prompt_cells`].
fn prompt_columns(prompt: &str, width: usize) -> usize {
    let wanted = cells(prompt) + usize::from(!prompt.ends_with(char::is_whitespace));
    let answer = MIN_ANSWER_COLUMNS.min(width / 2).max(1);
    wanted.min(width.saturating_sub(answer))
}

/// Returns PROMPT as it fits in WIDTH columns: whole when it does, else its
/// beginning and its end with `…` where the middle was, so that the question
/// keeps what it asks and how to answer it -- the `(yes or no)` that ends
/// it. The blank [`prompt_columns`] counts after a PROMPT that does not end
/// in one is left out of WIDTH.
fn shorten_prompt(prompt: &str, width: usize) -> String {
    let total = cells(prompt);
    if total <= width {
        return prompt.to_string();
    }
    let room = width.saturating_sub(usize::from(!prompt.ends_with(char::is_whitespace)));
    if room < 3 {
        return cut(prompt, 0, room);
    }
    let head = (room - 1) / 2;
    let tail = room - 1 - head;
    format!(
        "{}…{}",
        cut(prompt, 0, head),
        cut(prompt, total - tail, tail)
    )
}

/// Returns the gutter of a minibuffer window: PROMPT on the row of the first
/// line, when the view starts there, shortened by [`shorten_prompt`] when it
/// is wider, and blanks on the others, WIDTH columns each, for ROWS rows from
/// FIRST_LINE.
fn prompt_cells(prompt: &str, width: usize, first_line: usize, rows: usize) -> Vec<GutterCell> {
    if width == 0 {
        return Vec::new();
    }
    (0..rows)
        .map(|row| {
            let text = if first_line + row == 0 {
                let shown = shorten_prompt(prompt, width);
                let pad = width.saturating_sub(cells(&shown));
                format!("{shown}{}", " ".repeat(pad))
            } else {
                " ".repeat(width)
            };
            GutterCell {
                text,
                face: Face::MINIBUFFER_PROMPT,
                ..GutterCell::default()
            }
        })
        .collect()
}

/// Above this, `scroll-conservatively` never centres, as in Emacs: the
/// window always scrolls just enough, however far point went.
pub const NEVER_RECENTER: usize = 100;

/// Returns the first line a window HEIGHT rows high, showing lines from
/// SCROLL_Y, shows once it has followed point to POINT_LINE.
///
/// Point still in view, nothing moves. Point out of it by no more than
/// CONSERVATIVELY lines -- `C-n` on the last row, `C-p` on the first -- the
/// window scrolls just enough to show it again, on the row at that edge.
/// Further -- a search, `goto-line`, a jump to an error -- point's line goes
/// in the middle, where `C-l` would put it, so that a jump does not leave the
/// cursor on the last row with nothing of what follows in sight. Emacs'
/// `scroll-conservatively`, which never centres above [`NEVER_RECENTER`].
pub fn follow_point(
    scroll_y: usize,
    point_line: usize,
    height: usize,
    conservatively: usize,
) -> usize {
    let height = height.max(1);
    let distance = if point_line < scroll_y {
        scroll_y - point_line
    } else if point_line >= scroll_y + height {
        point_line + 1 - (scroll_y + height)
    } else {
        return scroll_y;
    };
    if distance <= conservatively || conservatively > NEVER_RECENTER {
        if point_line < scroll_y {
            point_line
        } else {
            point_line + 1 - height
        }
    } else {
        // As `recenter` puts it: the rows above point are half of those
        // that are not point's.
        let above = ((height - 1) as f64 * 0.5).round() as usize;
        point_line.saturating_sub(above)
    }
}

/// Returns what is drawn over WIN's text in RECT, in buffer columns, in the
/// order it is drawn, each over the one before: the colouring, the blanks at
/// the ends of lines, the findings, the matches of a search, the overlays,
/// the region, and the delimiters paired. A buffer looks the same whichever kind of window
/// shows it, tiled or floating; FOCUSED says whether WIN has the keyboard.
pub fn window_highlights<B: BufferTrait>(
    win: &Window,
    rect: &Rect,
    buffers: &Buffers<B>,
    settings: ComposeSettings<'_>,
    focused: bool,
    layout: &Layout,
) -> Vec<BufferHighlight> {
    let mut in_buffer = syntax_highlights(win, rect, buffers, layout);
    in_buffer.extend(trailing_highlights(win, rect, buffers, focused));
    in_buffer.extend(findings::finding_highlights(
        win,
        rect,
        buffers,
        settings.findings,
    ));
    in_buffer.extend(match_highlights(win, rect, buffers, settings.matches));
    in_buffer.extend(overlay_highlights(win, rect, buffers));
    let region = region_highlights(win, rect, buffers);
    let current = settings.matches.is_some_and(|marks| {
        marks.current_region && marks.buffer == win.buffer_name
    });
    let start = in_buffer.len();
    in_buffer.extend(region);
    if current {
        // Reuse the region's clipped rows, even for a multiline match or
        // one beyond the limit on the number of secondary highlights.
        for i in start..in_buffer.len() {
            in_buffer.push(BufferHighlight {
                face: Face::ISEARCH_CURRENT,
                ..in_buffer[i]
            });
        }
    }
    in_buffer.extend(spot_highlights(win, rect, buffers, settings.spots));
    in_buffer
}

/// Returns the full visible rows of point's logical line in the focused window.
pub(crate) fn hl_line_highlights<B: BufferTrait>(
    win: &Window,
    layout: &Layout,
    buffers: &Buffers<B>,
    focused: bool,
    width: usize,
) -> Vec<Highlight> {
    if !focused || win.is_prompt() {
        return Vec::new();
    }
    let Some(handle) = buffers.handle(&win.buffer_name) else {
        return Vec::new();
    };
    let buf = handle
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if !buf.minor_mode_enabled("hl-line-mode") {
        return Vec::new();
    }
    let line = buf.text.cursor_pos().0;
    layout
        .rows()
        .iter()
        .enumerate()
        .filter(|(_, row)| row.shows(line))
        .map(|(row, _)| Highlight {
            row,
            start_col: 0,
            end_col: width,
            face: Face::HL_LINE,
            style: None,
        })
        .collect()
}

/// Returns the blanks, spaces and Tabs, that end the lines WIN shows in RECT,
/// in buffer columns, when its buffer visits a file and has
/// [`WHITESPACE_MODE`] on. In the window with the keyboard, the line point is
/// on does not draw them while point is among them, or at their end: what is
/// being typed there is not yet a mistake.
pub fn trailing_highlights<B: BufferTrait>(
    win: &Window,
    rect: &Rect,
    buffers: &Buffers<B>,
    focused: bool,
) -> Vec<BufferHighlight> {
    let Some(buf) = buffers.handle(&win.buffer_name) else {
        return Vec::new();
    };
    let buf = buf
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if buf.file_path.is_none() || !buf.minor_mode_enabled(WHITESPACE_MODE) {
        return Vec::new();
    }
    let drawn = DrawnLines::of(&buf, win.scroll_y, rect.height);
    let (first, last) = (drawn.first, drawn.end);
    if first >= last {
        return Vec::new();
    }
    let (point_line, point_column) = buf.text.cursor_pos();
    let mut highlights = Vec::new();
    for line in first..last {
        if !drawn.shows(line) {
            continue;
        }
        // From the end of the line back over its blanks, through the index:
        // the blanks are read, not the line, however long it is.
        let start = buf.text.cursor_2d_to_1d(line, 0);
        let length = buf.text.line_length(line);
        let mut kept = length;
        while kept > 0 && matches!(buf.text.at(start + kept - 1), Some(' ' | '\t')) {
            kept -= 1;
        }
        if kept == length || (focused && line == point_line && point_column >= kept) {
            continue;
        }
        highlights.push(BufferHighlight {
            line,
            start: kept,
            end: length,
            face: Face::TRAILING_WHITESPACE,
            style: None,
            extend: false,
        });
    }
    highlights
}

/// Returns the spans from START to END of TEXT on the lines DRAWN: one per
/// line, a line the span crosses taken up to its newline, included, and none
/// on a line a fold hides.
pub(crate) fn span_highlights<B: BufferTrait>(
    text: &B,
    (start, end): (usize, usize),
    drawn: &DrawnLines,
    face: Face,
) -> Vec<BufferHighlight> {
    let (start_line, start_col) = text.cursor_1d_to_2d(start);
    let (end_line, end_col) = text.cursor_1d_to_2d(end);
    let mut highlights = Vec::new();
    for line in start_line.max(drawn.first)..=end_line.min(drawn.end.saturating_sub(1)) {
        if !drawn.shows(line) {
            continue;
        }
        // Only the first and the last line are partial.
        let from = if line == start_line { start_col } else { 0 };
        let to = if line == end_line {
            end_col
        } else {
            line_width(text, line) + 1
        };
        highlights.push(BufferHighlight {
            line,
            start: from,
            end: to,
            face,
            style: None,
            extend: false,
        });
    }
    highlights
}

/// Returns the matches of MARKS on the lines WIN shows in RECT, in buffer
/// columns; nothing when MARKS searches another buffer.
///
/// Only the lines on screen are searched, whole, so that `^` and `$` mean
/// what they mean to the search, and a match is drawn when it lies within the
/// characters MARKS allows. An empty match is not drawn: it has no character
/// to draw.
pub fn match_highlights<B: BufferTrait>(
    win: &Window,
    rect: &Rect,
    buffers: &Buffers<B>,
    marks: Option<&SearchMarks>,
) -> Vec<BufferHighlight> {
    let Some(marks) = marks.filter(|marks| marks.buffer == win.buffer_name) else {
        return Vec::new();
    };
    let Some(buf) = buffers.handle(&win.buffer_name) else {
        return Vec::new();
    };
    let buf = buf
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let text = &buf.text;
    let drawn = DrawnLines::of(&buf, win.scroll_y, rect.height);
    let (first_line, last_line) = (drawn.first, drawn.end);
    if first_line >= last_line {
        return Vec::new();
    }
    let visible_from = text.cursor_2d_to_1d(first_line, 0);
    let visible_to = if last_line < text.line_count() {
        text.cursor_2d_to_1d(last_line, 0)
    } else {
        text.len()
    };
    let haystack = text.slice(visible_from, visible_to);
    // A search goes through a narrowed buffer's part alone, and the matches
    // drawn are those it can go to: not those on the part of its first or
    // last line that the window does not show.
    let (begv, zv) = (buf.begv(), buf.zv());
    let mut highlights = Vec::new();
    for found in marks.pattern.scan(&haystack, MATCHES_PER_WINDOW).found {
        let (start, end) = (visible_from + found.start, visible_from + found.end);
        if start == end || start < marks.from.max(begv) || end > marks.to.min(zv) {
            continue;
        }
        highlights.extend(span_highlights(
            text,
            (start, end),
            &drawn,
            Face::LAZY_HIGHLIGHT,
        ));
    }
    highlights
}

/// Returns the characters MARKS names for WIN, on the lines WIN shows in RECT,
/// in buffer columns; nothing for any other window.
pub fn spot_highlights<B: BufferTrait>(
    win: &Window,
    rect: &Rect,
    buffers: &Buffers<B>,
    marks: Option<&SpotMarks>,
) -> Vec<BufferHighlight> {
    let Some(marks) = marks.filter(|marks| marks.window == win.id) else {
        return Vec::new();
    };
    let Some(buf) = buffers.handle(&win.buffer_name) else {
        return Vec::new();
    };
    let buf = buf
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let drawn = DrawnLines::of(&buf, win.scroll_y, rect.height);
    marks
        .spots
        .iter()
        .filter(|(at, _)| *at < buf.text.len())
        .map(|&(at, face)| (buf.text.cursor_1d_to_2d(at), face))
        .filter(|((line, _), _)| drawn.shows(*line))
        .map(|((line, column), face)| BufferHighlight {
            line,
            start: column,
            end: column + 1,
            face,
            style: None,
            extend: false,
        })
        .collect()
}

/// Returns the faces of the overlays of WIN's buffer on the lines WIN shows in
/// RECT, in buffer columns, a span for each line: the table is asked once for
/// what overlaps the lines on screen. The last line of the text, which has no
/// newline, counts as covered whole when it is covered to its end.
pub fn overlay_highlights<B: BufferTrait>(
    win: &Window,
    rect: &Rect,
    buffers: &Buffers<B>,
) -> Vec<BufferHighlight> {
    let Some(buf) = buffers.handle(&win.buffer_name) else {
        return Vec::new();
    };
    let buf = buf
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if buf.overlays.is_empty() {
        // What almost every buffer has.
        return Vec::new();
    }

    // The characters on screen, as one span, to the end of the buffer.
    let drawn = DrawnLines::of(&buf, win.scroll_y, rect.height);
    let first_line = drawn.first;
    if first_line >= drawn.end {
        return Vec::new();
    }
    let visible_from = buf.text.cursor_2d_to_1d(first_line, 0);
    let visible_to = buf.text.len();
    let last_line = buf.text.line_count().saturating_sub(1);

    let mut highlights = Vec::new();
    for overlay in buf.overlays.overlapping(visible_from, visible_to) {
        let look = overlay.look;
        let Some(face) = look.face else { continue };
        for mut highlight in
            span_highlights(&buf.text, (overlay.start, overlay.end), &drawn, face)
        {
            highlight.style = look.style;
            highlight.extend = look.extend;
            if look.extend
                && highlight.line == last_line
                && highlight.start < highlight.end
                && highlight.end == line_width(&buf.text, last_line)
            {
                highlight.end += 1;
            }
            highlights.push(highlight);
        }
    }
    highlights
}

/// Returns the active region of WIN's buffer on the lines WIN shows in RECT,
/// in buffer columns, a span for each line; nothing when there is no active
/// region. A rectangle's span is its columns on every line.
pub fn region_highlights<B: BufferTrait>(
    win: &Window,
    rect: &Rect,
    buffers: &Buffers<B>,
) -> Vec<BufferHighlight> {
    let Some(buf) = buffers.handle(&win.buffer_name) else {
        return Vec::new();
    };
    let buf = buf
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let Some((start, end)) = region_bounds(buf.mark, buf.text.cursor_pos_1d(), buf.text.len())
    else {
        return Vec::new();
    };

    let (start_line, start_col) = buf.text.cursor_1d_to_2d(start);
    let (end_line, end_col) = buf.text.cursor_1d_to_2d(end);

    let drawn = DrawnLines::of(&buf, win.scroll_y, rect.height);
    let mut highlights = Vec::new();

    // A rectangle is the same columns on every line, as the commands take
    // it, and nothing on a line too short to reach them.
    let rectangle = buf
        .mark
        .filter(|mark| mark.active && mark.rectangle)
        .map(|mark| {
            let point = buf.text.cursor_pos_1d();
            Rectangle::between_offsets(&buf.text, mark.at, point, mark.inclusive)
        });
    let (start_line, end_line) = rectangle
        .map(|rectangle| (rectangle.top, rectangle.bottom))
        .unwrap_or((start_line, end_line));

    for line in start_line.max(drawn.first)..=end_line.min(drawn.end.saturating_sub(1)) {
        if !drawn.shows(line) {
            continue;
        }
        let (from, to): (usize, usize) = if let Some(rectangle) = rectangle {
            // Clamped to the line.
            let width = line_width(&buf.text, line);
            (rectangle.left.min(width), rectangle.right.min(width))
        } else {
            // Only the first and the last line are partial.
            let from = if line == start_line { start_col } else { 0 };
            let to = if line == end_line {
                end_col
            } else {
                // Up to the newline, included, so that it shows as selected.
                line_width(&buf.text, line) + 1
            };
            (from, to)
        };

        highlights.push(BufferHighlight {
            line,
            start: from,
            end: to,
            face: Face::REGION,
            style: None,
            extend: false,
        });
    }
    highlights
}

/// Returns how many characters LINE has, without its newline.
fn line_width<B: BufferTrait>(text: &B, line: usize) -> usize {
    text.line_length(line)
}

/// Returns the rows WIN shows in RECT, composed from its buffer and the
/// virtual text in it; none when the buffer has gone, so that the window
/// draws blank.
pub fn compose_layout<B: BufferTrait>(
    win: &Window,
    rect: &Rect,
    buffers: &Buffers<B>,
    tabs: &TabWidths,
) -> Layout {
    let Some(buf) = buffers.handle(&win.buffer_name) else {
        return Layout::default();
    };
    let buf = buf
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let tab_width = tabs.of(&buf.current_mode);
    if visual_lines::rows_are_not_lines(&buf) {
        return VisualLines::of(win, &buf, rect.width, tab_width).compose(win.top(), rect.height);
    }
    // A long line is composed around the view and point alone.
    let sideways = Sideways {
        scroll_x: win.scroll_x,
        width: rect.width,
        point: Some(buf.text.cursor_pos()),
    };
    Layout::compose_shown_within(
        &buf.text,
        &buf.virtual_text,
        &Visibility::of(&buf),
        win.scroll_y,
        rect.height,
        tab_width,
        Some(&sideways),
    )
}

/// Returns the colouring of WIN's buffer on the lines WIN shows in RECT, in
/// buffer columns. Read from the cache, provisional spans included: a line
/// not coloured yet has none, and composing never colours.
pub fn syntax_highlights<B: BufferTrait>(
    win: &Window,
    rect: &Rect,
    buffers: &Buffers<B>,
    layout: &Layout,
) -> Vec<BufferHighlight> {
    let Some(buf) = buffers.handle(&win.buffer_name) else {
        return Vec::new();
    };
    let buf = buf
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner);

    let mut highlights = Vec::new();
    for line in DrawnLines::of(&buf, win.scroll_y, rect.height).lines() {
        let mut spans = buf.syntax.drawn_spans(line, buf.version);
        let composed = layout.composed_columns(line);
        if composed != (0..usize::MAX) {
            // A long line, composed in part: its spans come in order, none
            // over another, so those of the part are found by halving, and
            // the rest of the line is not read.
            let from = spans.partition_point(|span| span.end <= composed.start);
            let to = from + spans[from..].partition_point(|span| span.start < composed.end);
            spans = &spans[from..to];
        }
        for span in spans {
            highlights.push(BufferHighlight {
                line,
                start: span.start,
                end: span.end,
                face: span.face,
                style: None,
                extend: false,
            });
        }
    }
    highlights
}
