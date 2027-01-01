//! Drawing a frame on the terminal: the rules, the windows with their text,
//! gutter, highlights and status line, the echo area, the cursor last, and
//! the clipboard's escape; and above it the bars, which are the front end's.
//!
//! Design: `doc/architettura-editor.typ, <tui>`.
use super::colour::{ColorDepth, resolve};
use super::menu::{OpenMenus, draw_bar};
use super::tab_bar::draw_tab_bar;
use crossterm::{
    QueueableCommand, cursor, execute,
    style::{
        Attribute, Colored, Print, SetAttribute, SetBackgroundColor, SetForegroundColor,
        SetUnderlineColor,
    },
    terminal,
};
use rsedit_core::width::{cells, cut, fit};
use rsedit_core::{
    CursorShape, Face, FrameSnapshot, Rect, RenderableWindowView, Style, TabBar, Theme,
    UnderlineStyle,
};
use std::io::{Write, stdout};

/// The rows above the frame that are the front end's own: the menu bar's,
/// the first, and the tab bar's, under it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Bars {
    /// `menu-bar-mode`: the menu bar has the first row.
    pub menu: bool,
    /// The tab bar is shown: it has the row under the menu bar's.
    pub tabs: bool,
}

impl Bars {
    /// Returns how many rows the bars take: the frame starts after them.
    pub fn rows(self) -> u16 {
        u16::from(self.menu) + u16::from(self.tabs)
    }

    /// Returns the row of the tab bar, `None` when it has none.
    pub fn tab_row(self) -> Option<u16> {
        self.tabs.then_some(u16::from(self.menu))
    }
}

/// Draws FRAME on the terminal, for DEPTH colours, below the rows BARS gives
/// the bars, and MENUS over it, over ON_SCREEN, what the terminal shows, and
/// returns what it shows after. Takes a frame already captured, never the
/// editor: the I/O holds no lock.
pub fn render_frame(
    frame: &FrameSnapshot,
    depth: ColorDepth,
    bars: Bars,
    menus: Option<&OpenMenus>,
    on_screen: Option<&Screen>,
) -> std::io::Result<Screen> {
    let mut stdout = stdout();
    render_screen(&mut stdout, frame, depth, bars, menus, on_screen)
}

/// Draws into OUT what [`render_frame`] draws on the terminal: the frame
/// below the bars, the menu bar on row 0 while BARS gives it the row or a
/// menu of it is open, the tab bar on its row while BARS gives it one --
/// empty if FRAME has none, until a frame that has comes -- and MENUS over
/// everything, with the cursor hidden while they are.
///
/// Drawn into memory first and read back row by row: only the rows ON_SCREEN
/// does not show as they are reach OUT, and every row, on a screen cleared
/// first, when there is no ON_SCREEN or it is of another size or page. All
/// of it between the escapes that ask the terminal to show it at once.
pub fn render_screen<W: Write>(
    out: &mut W,
    frame: &FrameSnapshot,
    depth: ColorDepth,
    bars: Bars,
    menus: Option<&OpenMenus>,
    on_screen: Option<&Screen>,
) -> std::io::Result<Screen> {
    let top = bars.rows();
    let screen = (frame.width, frame.height + top as usize);
    let mut drawn = Vec::new();
    let mut cursor_at = draw_frame(&mut drawn, frame, depth, top)?;
    if let Some(row) = bars.tab_row() {
        let none = TabBar::default();
        let bar = frame.tab_bar.as_ref().unwrap_or(&none);
        draw_tab_bar(&mut drawn, bar, &frame.theme, depth, frame.width, row)?;
    }
    let open = menus.and_then(OpenMenus::bar_open);
    let labels = match menus.and_then(OpenMenus::bar_labels) {
        Some(labels) => labels,
        None => frame.menu_bar.clone(),
    };
    if bars.menu || open.is_some() {
        draw_bar(&mut drawn, &labels, open, &frame.theme, depth, frame.width)?;
    }
    if let Some(menus) = menus {
        menus.draw(&mut drawn, &frame.theme, depth, screen)?;
        cursor_at = None;
    }
    let mut page_pen = Vec::new();
    apply_style(&mut page_pen, &page(&frame.theme), depth)?;
    let next = Screen::read(
        &drawn,
        screen,
        String::from_utf8_lossy(&page_pen).into_owned(),
    );

    out.queue(terminal::BeginSynchronizedUpdate)?;
    let shown = on_screen.filter(|shown| shown.size == next.size && shown.page == next.page);
    match shown {
        Some(_) => {
            out.queue(cursor::Hide)?;
        }
        None => clear(out, frame, depth)?,
    }
    next.draw_rows(out, shown)?;
    finish(out, frame, cursor_at)?;
    Ok(next)
}

/// Draws FRAME into OUT, for DEPTH colours, with no menu bar and no menus,
/// on a screen cleared first: any writer, so that a test reads the escapes.
/// The cursor is placed last, since every row drawn moves it.
#[cfg(test)]
pub fn render_to<W: Write>(
    out: &mut W,
    frame: &FrameSnapshot,
    depth: ColorDepth,
) -> std::io::Result<Screen> {
    render_screen(out, frame, depth, Bars::default(), None, None)
}

/// What a frame left on the terminal, row by row: the runs of text drawn on
/// each row, in the order they were, so that a row can be drawn again on its
/// own and two frames compared row by row.
#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    /// Its size in cells, columns and rows.
    size: (usize, usize),
    /// The escapes of the page's colours, which the screen was cleared in.
    page: String,
    rows: Vec<Vec<Run>>,
}

/// Text drawn from cell X of a row, in the face PEN writes: the escapes
/// written since the last reset, written again after one.
#[derive(Clone, Debug, PartialEq)]
struct Run {
    x: u16,
    pen: String,
    text: String,
}

impl Screen {
    /// Reads back DRAWN, what the drawing functions wrote, for a screen SIZE
    /// cells large on PAGE: cursor moves, the escapes of faces and text that
    /// [`printable`] left with no escape in it, each run on the row the move
    /// before it named.
    fn read(drawn: &[u8], size: (usize, usize), page: String) -> Self {
        let mut rows = vec![Vec::new(); size.1];
        let mut pen = page.clone();
        let mut at: Option<(usize, u16)> = None;
        let drawn = String::from_utf8_lossy(drawn);
        let mut rest = drawn.as_ref();
        while !rest.is_empty() {
            if let Some(body) = rest.strip_prefix("\x1b[") {
                // A control sequence: its parameters, then one final byte.
                let Some(end) = body.find(|c: char| ('@'..='~').contains(&c)) else {
                    break;
                };
                let params = &body[..end];
                match &body[end..=end] {
                    "m" if params.is_empty() || params == "0" => pen.clear(),
                    "m" => pen.push_str(&rest[..end + 3]),
                    "H" => {
                        let (row, col) = params.split_once(';').unwrap_or((params, "1"));
                        let row = row.parse::<usize>().unwrap_or(1).saturating_sub(1);
                        let col = col.parse::<u16>().unwrap_or(1).saturating_sub(1);
                        at = Some((row, col));
                    }
                    // Showing or hiding the cursor, which draws nothing.
                    _ => (),
                }
                rest = &body[end + 1..];
            } else {
                // An escape of another kind goes with the text after it.
                let skip = usize::from(rest.starts_with('\x1b'));
                let end = rest[skip..]
                    .find('\x1b')
                    .map_or(rest.len(), |end| end + skip);
                let text = &rest[..end];
                rest = &rest[end..];
                let Some((y, x)) = at else { continue };
                if let Some(row) = rows.get_mut(y) {
                    row.push(Run {
                        x,
                        pen: pen.clone(),
                        text: text.to_string(),
                    });
                }
                at = Some((y, x.saturating_add(cells(text) as u16)));
            }
        }
        Screen { size, page, rows }
    }

    /// Writes into OUT the rows of this screen that SHOWN does not show as
    /// they are, each erased first in the page's colours, or every row, on a
    /// screen already cleared, when there is no SHOWN; and leaves the page's
    /// colours in force.
    fn draw_rows<W: Write>(&self, out: &mut W, shown: Option<&Screen>) -> std::io::Result<()> {
        // The escapes in force, which a run in the same face does not write
        // again: the page's, as clearing the screen and every frame leave them.
        let mut pen: &str = &self.page;
        for (y, row) in self.rows.iter().enumerate() {
            if let Some(shown) = shown {
                if shown.rows.get(y) == Some(row) {
                    continue;
                }
                // Erased in the page's colours, as the whole screen would be.
                if pen != self.page {
                    out.queue(SetAttribute(Attribute::Reset))?;
                    out.write_all(self.page.as_bytes())?;
                    pen = &self.page;
                }
                out.queue(cursor::MoveTo(0, y as u16))?;
                out.queue(terminal::Clear(terminal::ClearType::CurrentLine))?;
            }
            for run in row {
                if pen != run.pen {
                    out.queue(SetAttribute(Attribute::Reset))?;
                    out.write_all(run.pen.as_bytes())?;
                    pen = &run.pen;
                }
                out.queue(cursor::MoveTo(run.x, y as u16))?;
                out.queue(Print(&run.text))?;
            }
        }
        if pen != self.page {
            out.queue(SetAttribute(Attribute::Reset))?;
            out.write_all(self.page.as_bytes())?;
        }
        Ok(())
    }
}

/// Hides the cursor and clears the screen in the colours of FRAME's page: a
/// terminal erases in the background colour in force.
pub(crate) fn clear<W: Write>(
    out: &mut W,
    frame: &FrameSnapshot,
    depth: ColorDepth,
) -> std::io::Result<()> {
    let base = page(&frame.theme);
    // Hidden while drawing, so that it is not seen moving.
    out.queue(cursor::Hide)?;
    if !base.is_plain() {
        reset(out, &base, depth)?;
    }
    execute!(
        out,
        terminal::Clear(terminal::ClearType::All),
        cursor::MoveTo(0, 0)
    )
}

/// Places the cursor at CURSOR_AT, or leaves it hidden, writes the text owed
/// to the clipboard, ends the update and flushes: what ends every frame.
pub(crate) fn finish<W: Write>(
    out: &mut W,
    frame: &FrameSnapshot,
    cursor_at: Option<(u16, u16)>,
) -> std::io::Result<()> {
    if let Some((x, y)) = cursor_at {
        // With no shape asked for, the terminal's own, as its user chose it.
        let asked = frame.views.iter().find(|view| view.is_focused);
        let shape = match asked.and_then(|view| view.cursor_shape) {
            Some(CursorShape::Block) => cursor::SetCursorStyle::SteadyBlock,
            Some(CursorShape::Underline) => cursor::SetCursorStyle::SteadyUnderScore,
            Some(CursorShape::Bar) => cursor::SetCursorStyle::SteadyBar,
            None => cursor::SetCursorStyle::DefaultUserShape,
        };
        out.queue(cursor::MoveTo(x, y))?;
        out.queue(shape)?;
        out.queue(cursor::Show)?;
    }
    // The text owed to the clipboard, on the frames that carry it.
    if let Some(text) = &frame.clipboard {
        out.queue(Print(osc52_copy(text)))?;
    }
    out.queue(terminal::EndSynchronizedUpdate)?;
    out.flush()
}

/// The part of the terminal a frame is drawn in: as wide and as high as the
/// frame, from row `top` down, the rows above being the front end's own.
#[derive(Clone, Copy)]
pub(crate) struct Clip {
    pub width: isize,
    pub height: isize,
    pub top: isize,
}

/// Draws FRAME into OUT, for DEPTH colours, from row TOP of the terminal
/// down, on a screen already cleared, and returns where the cursor goes, or
/// `None` when point is off screen: the caller places it once it has drawn
/// what goes over the frame.
pub(crate) fn draw_frame<W: Write>(
    out: &mut W,
    frame: &FrameSnapshot,
    depth: ColorDepth,
    top: u16,
) -> std::io::Result<Option<(u16, u16)>> {
    let clip = Clip {
        width: frame.width as isize,
        height: frame.height as isize,
        top: top as isize,
    };
    let frame_w = clip.width;
    let frame_h = clip.height;

    // The page: the colours of the face `default`, which every cell has
    // unless a face of its own says otherwise.
    let base = page(&frame.theme);

    // Where the cursor should end up, remembered rather than applied.
    let mut cursor_at: Option<(u16, u16)> = None;

    // The rules before the windows, so that a floating window covers them.
    for separator in &frame.separators {
        let style = frame.theme.style(separator.face);
        apply_style(out, &style, depth)?;
        let run: String = std::iter::repeat_n(separator.ch, separator.rect.width).collect();
        for offset in 0..separator.rect.height {
            draw_clipped_row(
                out,
                separator.rect.x,
                separator.rect.y + offset as isize,
                &run,
                clip,
            )?;
        }
        reset(out, &base, depth)?;
    }

    for view in &frame.views {
        if view.has_border {
            // Its title, the prompt for the minibuffer, or its buffer's name.
            let label = view
                .title
                .clone()
                .or_else(|| Some(view.buffer_name.clone()));
            draw_window_border(out, &view.rect, &label, clip)?;
        }

        // Every row of the rectangle, padded to its width: what makes a
        // floating window opaque over the one beneath.
        for offset_y in 0..view.rect.height {
            let target_y = view.rect.y + offset_y as isize;
            let text = view.lines.get(offset_y).map(String::as_str).unwrap_or("");
            // Cut to the window by cells, so that a long line stays in it.
            let row = fit(text, view.rect.width);
            draw_clipped_row(out, view.rect.x, target_y, &row, clip)?;
        }

        // The gutter, left of the rectangle, cell by cell: point's line has a
        // face of its own, and each sign in front of it one more.
        for (offset_y, cell) in view.gutter.iter().enumerate() {
            let style = frame.theme.style(cell.face);
            apply_style(out, &style, depth)?;
            let text = fit(&cell.text, view.gutter_width);
            let x = view.rect.x - view.gutter_width as isize;
            let y = view.rect.y + offset_y as isize;
            draw_clipped_row(out, x, y, &text, clip)?;
            reset(out, &base, depth)?;
            for (column, (face, sign)) in cell.signs.iter().zip(text.chars()).enumerate() {
                if let Some(face) = face {
                    apply_style(out, &frame.theme.style(*face), depth)?;
                    draw_clipped_row(out, x + column as isize, y, &sign.to_string(), clip)?;
                    reset(out, &base, depth)?;
                }
            }
        }

        // The highlights, drawn again over the rows: a plain row is one
        // `Print`.
        draw_highlights(out, view, &frame.theme, &base, depth, clip)?;

        if let Some((x, y)) = crate::anchor::Surface::new(view).mark() {
            draw_clipped_row(out, x, y, "+", clip)?;
        }

        // The status line, on the row below the rectangle.
        if let Some(mode_line) = &view.mode_line {
            let face = if view.is_focused {
                Face::MODE_LINE
            } else {
                Face::MODE_LINE_INACTIVE
            };
            // Padded across the window and its gutter, as a bar.
            let width = view.rect.width + view.gutter_width;
            let text = fit(mode_line, width);

            let style = frame.theme.style(face);
            let mut draw =
                |start: usize, end: usize, overlay: Option<Face>| -> std::io::Result<()> {
                    if start == end {
                        return Ok(());
                    }
                    apply_style(out, &style, depth)?;
                    if let Some(face) = overlay {
                        apply_style(out, &frame.theme.style(face), depth)?;
                    }
                    draw_clipped_row(
                        out,
                        view.rect.x - view.gutter_width as isize + start as isize,
                        view.rect.y + view.rect.height as isize,
                        &cut(&text, start, end - start),
                        clip,
                    )?;
                    reset(out, &base, depth)
                };
            let mut col = 0;
            for span in &view.mode_line_spans {
                draw(col, span.start, None)?;
                draw(span.start, span.end, Some(span.face))?;
                col = span.end;
            }
            draw(col, width, None)?;
        }

        if view.is_focused {
            if let Some((cx, cy)) = view.cursor_rel_pos {
                let absolute_cx = view.rect.x + cx as isize;
                let absolute_cy = view.rect.y + cy as isize;
                if (0..frame_w).contains(&absolute_cx) && (0..frame_h).contains(&absolute_cy) {
                    cursor_at = Some((absolute_cx as u16, absolute_cy as u16));
                }
            }
        }
    }

    // The echo area, on the last rows, which no window takes: the message, or
    // what a transient keymap offers in its place, a row for each line the
    // editor cut it into.
    let echo_top = frame.echo_top() as isize;
    for row in 0..frame.echo_height() {
        let line = frame.echo_area.get(row).map_or("", String::as_str);
        let y = echo_top + row as isize;
        if base.bg.is_some() {
            // Painted whole, where the page has a colour: a terminal that
            // does not erase in the background colour would leave the row
            // its own.
            draw_clipped_row(out, 0, y, &fit(line, frame.width), clip)?;
        } else if !line.is_empty() {
            draw_clipped_row(out, 0, y, line, clip)?;
        }
    }

    // What the editor is waiting for, at the right end of the last row, over
    // the message where they meet.
    if !frame.pending_input.is_empty() {
        let start = frame_w - cells(&frame.pending_input) as isize;
        draw_clipped_row(out, start.max(0), frame_h - 1, &frame.pending_input, clip)?;
    }

    Ok(cursor_at.map(|(x, y)| (x, y + top)))
}

/// Returns the OSC 52 escape that asks the terminal to put TEXT in the system
/// clipboard, ended by ST, `ESC \`, which tmux passes on.
pub(crate) fn osc52_copy(text: &str) -> String {
    format!("\x1b]52;c;{}\x1b\\", base64_encode(text.as_bytes()))
}

/// Returns BYTES in standard base64, with no line breaks: twenty lines, where
/// a crate would be one more dependency for one alphabet.
pub(crate) fn base64_encode(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        // Three bytes, four six-bit groups; a short last chunk is padded
        // with zero bits here and with `=` below.
        let mut block = [0u8; 3];
        block[..chunk.len()].copy_from_slice(chunk);
        let packed = u32::from(block[0]) << 16 | u32::from(block[1]) << 8 | u32::from(block[2]);
        for group in 0..4 {
            if group <= chunk.len() {
                let index = (packed >> (18 - 6 * group)) & 0x3f;
                out.push(ALPHABET[index as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Draws again the cells of VIEW's rows its highlights cover, reading the text
/// from the view's own rows so that the two agree: each cell once, in the
/// styles of all the highlights on it, laid one over the other in the order
/// they come. THEME says what their faces look like, BASE is the page's style.
fn draw_highlights<W: Write>(
    out: &mut W,
    view: &RenderableWindowView,
    theme: &Theme,
    base: &Style,
    depth: ColorDepth,
    clip: Clip,
) -> std::io::Result<()> {
    // The styles of each row's cells, as far as a highlight has reached.
    let mut rows: Vec<Vec<Style>> = vec![Vec::new(); view.lines.len()];
    for highlight in &view.highlights {
        let Some(styles) = rows.get_mut(highlight.row) else {
            continue;
        };
        // A face bound to nothing looks as the row already does.
        let over = highlight
            .style
            .unwrap_or_else(|| theme.style(highlight.face));
        let end = highlight.end_col.min(view.rect.width);
        if over.is_plain() || highlight.start_col >= end {
            continue;
        }
        if styles.len() < end {
            styles.resize(end, Style::plain());
        }
        // Cells next to each other are mostly alike: worked out once for all.
        let mut last = None;
        for style in &mut styles[highlight.start_col..end] {
            *style = match last {
                Some((under, laid)) if under == *style => laid,
                _ => {
                    let laid = lay_over(*style, over, highlight.face, base, depth);
                    last = Some((*style, laid));
                    laid
                }
            };
        }
    }

    for (row, (styles, line)) in rows.iter().zip(&view.lines).enumerate() {
        let mut start = 0;
        for run in styles.chunk_by(|a, b| a == b) {
            let from = start;
            start += run.len();
            if run[0].is_plain() {
                continue;
            }
            // By cells and not by characters, and with spaces past the end of
            // the line, for a region that runs past it.
            apply_style(out, &run[0], depth)?;
            draw_clipped_row(
                out,
                view.rect.x + from as isize,
                view.rect.y + row as isize,
                &fit(&cut(line, from, run.len()), run.len()),
                clip,
            )?;
            reset(out, base, depth)?;
        }
    }
    Ok(())
}

/// Returns how a cell drawn in UNDER looks once OVER, the style of FACE, is
/// laid on it: OVER's colours where it has them and UNDER's otherwise, and the
/// attributes of both.
///
/// A face in reverse video shows one block, in its own colours or the page's,
/// whatever the text in it is coloured in; and one with a background of its
/// own shows it, on a cell that was in reverse too.
fn lay_over(under: Style, mut over: Style, face: Face, base: &Style, depth: ColorDepth) -> Style {
    if let Some(bg) = over.bg
        && !over.reverse
        && matches!(
            face,
            Face::REGION | Face::HL_LINE | Face::LAZY_HIGHLIGHT | Face::REPLACE_MATCH
        )
    {
        // Distinct backgrounds can share one terminal palette entry.
        let merges = |other| bg != other && resolve(bg, depth) == resolve(other, depth);
        if Colored::ansi_color_disabled_memoized()
            || (depth != ColorDepth::TrueColor
                && [base.bg, under.bg].into_iter().flatten().any(merges))
        {
            over.reverse = matches!(face, Face::REGION | Face::REPLACE_MATCH);
            over.underline |= !over.reverse;
            over.bold |= matches!(face, Face::LAZY_HIGHLIGHT | Face::REPLACE_MATCH);
        }
    }
    let mut laid = under;
    if over.reverse {
        laid.fg = None;
        laid.bg = None;
    } else if over.bg.is_some() {
        laid.reverse = false;
    }
    laid.merge(over);
    laid
}

/// Returns the colours of the page in THEME: those of the face `default`,
/// without its attributes, which belong to no cell that does not ask.
pub(crate) fn page(theme: &Theme) -> Style {
    let default = theme.style(Face::DEFAULT);
    Style {
        fg: default.fg,
        bg: default.bg,
        ..Style::plain()
    }
}

/// Ends a run drawn in a face: clears the attributes and the colours, SGR 0
/// doing both, and puts back those of the page, BASE, for what is drawn next.
pub(crate) fn reset<W: Write>(out: &mut W, base: &Style, depth: ColorDepth) -> std::io::Result<()> {
    out.queue(SetAttribute(Attribute::Reset))?;
    if Colored::ansi_color_disabled_memoized() {
        return Ok(());
    }
    if let Some(color) = base.fg {
        out.queue(SetForegroundColor(resolve(color, depth)))?;
    }
    if let Some(color) = base.bg {
        out.queue(SetBackgroundColor(resolve(color, depth)))?;
    }
    Ok(())
}

/// Writes the escapes that draw in STYLE, its colours resolved for DEPTH: the
/// one place the terminal learns what a face looks like. A colour STYLE does
/// not name stays the page's, which [`reset`] left in force.
pub(crate) fn apply_style<W: Write>(
    out: &mut W,
    style: &Style,
    depth: ColorDepth,
) -> std::io::Result<()> {
    let underline = match style.underline_style {
        UnderlineStyle::Single => Attribute::Underlined,
        UnderlineStyle::Double => Attribute::DoubleUnderlined,
        UnderlineStyle::Curly => Attribute::Undercurled,
        UnderlineStyle::Dotted => Attribute::Underdotted,
        UnderlineStyle::Dashed => Attribute::Underdashed,
    };
    for (on, attribute) in [
        (style.reverse, Attribute::Reverse),
        (style.bold, Attribute::Bold),
        (style.dim, Attribute::Dim),
        (style.italic, Attribute::Italic),
        (style.underline, underline),
        (style.strike, Attribute::CrossedOut),
        (style.blink, Attribute::SlowBlink),
        (style.hidden, Attribute::Hidden),
    ] {
        if on {
            out.queue(SetAttribute(attribute))?;
        }
    }
    // With NO_COLOR a colour command emits SGR 0, cancelling the attributes.
    if Colored::ansi_color_disabled_memoized() {
        return Ok(());
    }
    if let Some(color) = style.underline_color.filter(|_| style.underline) {
        out.queue(SetUnderlineColor(resolve(color, depth)))?;
    }
    if let Some(color) = style.fg {
        out.queue(SetForegroundColor(resolve(color, depth)))?;
    }
    if let Some(color) = style.bg {
        out.queue(SetBackgroundColor(resolve(color, depth)))?;
    }
    Ok(())
}

/// Prints CONTENT from cell START_X of row Y of the frame, cut to CLIP:
/// START_X and Y may be off it, and nothing is drawn of what is. Row Y is
/// row Y + `clip.top` of the terminal. Cut by cells, as the editor counted
/// them, so that a wide character takes its two. Every control character in
/// it is printed as [`printable`] has it: this is the one way text reaches
/// the terminal, so nothing a file, a command's output or a message holds can
/// be obeyed by it.
pub(crate) fn draw_clipped_row<W: Write>(
    stdout: &mut W,
    start_x: isize,
    y: isize,
    content: &str,
    clip: Clip,
) -> std::io::Result<()> {
    if y < 0 || y >= clip.height {
        return Ok(());
    }
    let clip_left = (-start_x).max(0) as usize;
    let visible_start_x = start_x.max(0);
    let room = (clip.width - visible_start_x).max(0) as usize;
    if room == 0 {
        return Ok(());
    }
    let shown: String = content.chars().map(printable).collect();
    let visible = cut(&shown, clip_left, room);
    if visible.is_empty() {
        return Ok(());
    }
    stdout.queue(cursor::MoveTo(
        visible_start_x as u16,
        (y + clip.top) as u16,
    ))?;
    stdout.queue(Print(visible))?;
    Ok(())
}

/// Returns C as the terminal is given it. A control character, which the
/// terminal would obey rather than show -- ESC starting a sequence that can
/// set the clipboard or the title, CR and BS moving the cursor -- becomes a
/// picture of itself one column wide, so that every column stays where the
/// editor counted it: `␛` for ESC, `␡` for DEL, and the replacement
/// character for the C1 controls, which have no picture. A Tab of the text
/// has been drawn as spaces by then; one anywhere else, in a message or a
/// buffer's name, is `␉`, one column, as the terminal would have moved it to
/// a stop of its own.
pub(crate) fn printable(c: char) -> char {
    match c {
        '\u{0}'..='\u{1f}' => char::from_u32(0x2400 + c as u32).unwrap_or('\u{fffd}'),
        '\u{7f}' => '\u{2421}',
        '\u{80}'..='\u{9f}' => '\u{fffd}',
        _ => c,
    }
}

/// Draws the border of a floating window around RECT, outside it, TITLE in
/// its top edge; an edge that falls off the frame, CLIP, is not drawn.
fn draw_window_border<W: Write>(
    stdout: &mut W,
    rect: &Rect,
    title: &Option<String>,
    clip: Clip,
) -> std::io::Result<()> {
    let top_content = if let Some(title) = title {
        let title = cut(title, 0, rect.width.saturating_sub(1));
        let fill = rect.width.saturating_sub(cells(&title) + 1);
        format!("─{}{}", title, "─".repeat(fill))
    } else {
        "─".repeat(rect.width)
    };
    let top_row = format!("┌{}┐", top_content);
    let bottom_row = format!("└{}┘", "─".repeat(rect.width));

    draw_clipped_row(stdout, rect.x - 1, rect.y - 1, &top_row, clip)?;
    draw_clipped_row(
        stdout,
        rect.x - 1,
        rect.y + rect.height as isize,
        &bottom_row,
        clip,
    )?;

    for r in rect.y..(rect.y + rect.height as isize) {
        draw_clipped_row(stdout, rect.x - 1, r, "│", clip)?;
        draw_clipped_row(stdout, rect.x + rect.width as isize, r, "│", clip)?;
    }
    Ok(())
}
