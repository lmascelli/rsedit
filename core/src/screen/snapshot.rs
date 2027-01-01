//! A `FrameSnapshot` on the wire: whole, or as its difference by rows from a
//! snapshot the other side holds, with the theme and the tab bar only when
//! they changed.
//!
//! Design: `doc/architettura-editor.typ, <remoto-protocollo>`.
use crate::ui::{
    Color, CursorShape, Face, FrameSnapshot, GutterCell, Highlight, Menu, MenuItem, MenuItemId,
    MenuKind, MenuRequest, Rect, RenderableWindowView, Separator, Style, TabBar, TabId, TabLabel,
    Theme, UnderlineStyle, WindowId,
};
use crate::wire::{Reader, WireError, Writer};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::Arc;

/// How a snapshot is written: whole, or as a difference.
const WHOLE: u8 = 0;
const DIFFERENCE: u8 = 1;

/// How a view of a difference is written: as the view at its index in the
/// snapshot before, whole, or as the rows that differ from that one.
const SAME: u8 = 0;
const NEW: u8 = 1;
const ROWS: u8 = 2;

/// The shapes of the cursor and the kinds of underline, each written as its
/// index here.
const CURSORS: [CursorShape; 3] = [CursorShape::Block, CursorShape::Underline, CursorShape::Bar];
const UNDERLINES: [UnderlineStyle; 5] = [
    UnderlineStyle::Single,
    UnderlineStyle::Double,
    UnderlineStyle::Curly,
    UnderlineStyle::Dotted,
    UnderlineStyle::Dashed,
];

/// How deep a menu read from the wire may nest: deeper is malformed, and
/// would otherwise be read on as deep a stack.
const MAX_MENU_DEPTH: usize = 32;

/// Writes NEW: whole when BASE is `None`, else as its difference from BASE,
/// the snapshot numbered as BASE says, which the reader must hold. The theme
/// and the tab bar are written only when they are not BASE's.
pub fn write_snapshot(w: &mut Writer, new: &FrameSnapshot, base: Option<(u32, &FrameSnapshot)>) {
    let old = base.map(|(_, old)| old);
    match base {
        None => w.u8(WHOLE),
        Some((number, _)) => w.u8(DIFFERENCE).u32(number),
    };
    match old {
        Some(old) if Arc::ptr_eq(&old.theme, &new.theme) || old.theme == new.theme => {
            w.bool(false);
        }
        _ => {
            w.bool(true);
            write_theme(w, &new.theme);
        }
    }
    match old {
        Some(old) if old.tab_bar == new.tab_bar => {
            w.bool(false);
        }
        _ => {
            w.bool(true);
            write_option(w, new.tab_bar.as_ref(), write_tab_bar);
        }
    }
    write_head(w, new);
    w.count(new.views.len());
    for (index, view) in new.views.iter().enumerate() {
        match old.and_then(|old| old.views.get(index)) {
            Some(before) if before == view => {
                w.u8(SAME);
            }
            Some(before) => {
                w.u8(ROWS);
                write_rows(w, before, view);
            }
            None => {
                w.u8(NEW);
                write_view(w, view);
            }
        }
    }
}

/// Reads a snapshot written by [`write_snapshot`]: a difference is applied to
/// BASE, which must be the snapshot it was taken from, by number. A
/// difference whose theme or tab bar is not on the wire keeps BASE's.
pub fn read_snapshot(
    r: &mut Reader,
    base: Option<(u32, &FrameSnapshot)>,
) -> Result<FrameSnapshot, WireError> {
    let old = match r.u8()? {
        WHOLE => None,
        DIFFERENCE => {
            let number = r.u32()?;
            match base {
                Some((held, old)) if held == number => Some(old),
                _ => return Err(WireError::Invalid("a difference from a snapshot not held")),
            }
        }
        _ => return Err(WireError::Invalid("a snapshot neither whole nor a difference")),
    };
    let theme = match (r.bool()?, old) {
        (true, _) => Arc::new(read_theme(r)?),
        (false, Some(old)) => old.theme.clone(),
        (false, None) => return Err(WireError::Invalid("a whole snapshot without its theme")),
    };
    let tab_bar = match (r.bool()?, old) {
        (true, _) => read_option(r, read_tab_bar)?,
        (false, Some(old)) => old.tab_bar.clone(),
        (false, None) => return Err(WireError::Invalid("a whole snapshot without its tab bar")),
    };
    let mut frame = read_head(r, theme)?;
    frame.tab_bar = tab_bar;
    let count = r.count()?;
    let mut views = Vec::with_capacity(count);
    for index in 0..count {
        let before = old.and_then(|old| old.views.get(index));
        views.push(match (r.u8()?, before) {
            (SAME, Some(before)) => before.clone(),
            (ROWS, Some(before)) => read_rows(r, before)?,
            (NEW, _) => read_view(r)?,
            _ => return Err(WireError::Invalid("a view changed from one not held")),
        });
    }
    frame.views = views;
    Ok(frame)
}

// -- the fields of every snapshot, but the views and the theme ---------------

fn write_head(w: &mut Writer, frame: &FrameSnapshot) {
    // Every field named, so that a field new in `FrameSnapshot` does not
    // compile here until it is written.
    let FrameSnapshot {
        views: _,
        separators,
        echo_message,
        pending_input,
        prompt,
        echo_area,
        theme: _,
        focused_window_id,
        width,
        height,
        colouring_pending,
        clipboard,
        menu_bar,
        menu,
        toggle_maximized,
        toggle_fullscreen,
        tab_bar: _,
    } = frame;
    w.count(separators.len());
    for separator in separators {
        write_rect(w, &separator.rect);
        w.u32(u32::from(separator.ch));
        write_face(w, separator.face);
    }
    w.text(echo_message).text(pending_input).text(prompt);
    write_texts(w, echo_area);
    w.count(focused_window_id.0)
        .count(*width)
        .count(*height)
        .bool(*colouring_pending);
    write_option(w, clipboard.as_ref(), |w, text| {
        w.text(text);
    });
    write_texts(w, menu_bar);
    write_option(w, menu.as_ref(), write_menu_request);
    w.bool(*toggle_maximized).bool(*toggle_fullscreen);
}

fn read_head(r: &mut Reader, theme: Arc<Theme>) -> Result<FrameSnapshot, WireError> {
    let count = r.count()?;
    let mut separators = Vec::with_capacity(count);
    for _ in 0..count {
        separators.push(Separator {
            rect: read_rect(r)?,
            ch: char::from_u32(r.u32()?)
                .ok_or(WireError::Invalid("a separator that is no character"))?,
            face: read_face(r)?,
        });
    }
    Ok(FrameSnapshot {
        views: Vec::new(),
        separators,
        echo_message: r.text()?,
        pending_input: r.text()?,
        prompt: r.text()?,
        echo_area: read_texts(r)?,
        theme,
        focused_window_id: WindowId(read_size(r)?),
        width: read_size(r)?,
        height: read_size(r)?,
        colouring_pending: r.bool()?,
        clipboard: read_option(r, Reader::text)?,
        menu_bar: read_texts(r)?,
        menu: read_option(r, read_menu_request)?,
        toggle_maximized: r.bool()?,
        toggle_fullscreen: r.bool()?,
        tab_bar: None,
    })
}

// -- a view, whole -------------------------------------------------------------

fn write_view(w: &mut Writer, view: &RenderableWindowView) {
    write_view_head(w, view);
    write_texts(w, &view.lines);
    w.count(view.gutter.len());
    for cell in &view.gutter {
        write_cell(w, cell);
    }
    w.count(view.highlights.len());
    for highlight in &view.highlights {
        w.count(highlight.row);
        write_run(w, highlight);
    }
}

fn read_view(r: &mut Reader) -> Result<RenderableWindowView, WireError> {
    let mut view = read_view_head(r)?;
    view.lines = read_texts(r)?;
    let count = r.count()?;
    view.gutter = Vec::with_capacity(count);
    for _ in 0..count {
        view.gutter.push(read_cell(r)?);
    }
    let count = r.count()?;
    view.highlights = Vec::with_capacity(count);
    for _ in 0..count {
        let row = read_size(r)?;
        view.highlights.push(read_run(r, row)?);
    }
    Ok(view)
}

/// Writes what a view has besides its rows: written whole in a difference
/// too, since it is small.
fn write_view_head(w: &mut Writer, view: &RenderableWindowView) {
    // Every field named, as in `write_head`.
    let RenderableWindowView {
        anchor,
        rect,
        buffer_name,
        title,
        is_focused,
        cursor_rel_pos,
        cursor_shape,
        lines: _,
        mode_line,
        mode_line_spans,
        highlights: _,
        has_border,
        gutter: _,
        gutter_width,
        scale,
    } = view;
    write_option(w, anchor.as_ref(), |w, id| { w.count(id.0); });
    write_rect(w, rect);
    w.text(buffer_name);
    write_option(w, title.as_ref(), |w, title| {
        w.text(title);
    });
    w.bool(*is_focused);
    write_option(w, cursor_rel_pos.as_ref(), |w, (column, row)| {
        w.count(*column).count(*row);
    });
    write_option(w, cursor_shape.as_ref(), |w, shape| {
        w.u8(index_of(&CURSORS, *shape));
    });
    write_option(w, mode_line.as_ref(), |w, line| {
        w.text(line);
    });
    w.count(mode_line_spans.len());
    for span in mode_line_spans {
        w.count(span.start).count(span.end);
        write_face(w, span.face);
    }
    w.bool(*has_border).count(*gutter_width);
    // Its bits, which give back the very number composed.
    w.u32(scale.to_bits());
}

fn read_view_head(r: &mut Reader) -> Result<RenderableWindowView, WireError> {
    let mut view = RenderableWindowView {
        anchor: read_option(r, |r| Ok(crate::ui::WindowId(read_size(r)?)))?,
        rect: read_rect(r)?,
        buffer_name: r.text()?,
        title: read_option(r, Reader::text)?,
        is_focused: r.bool()?,
        cursor_rel_pos: read_option(r, |r| Ok((read_size(r)?, read_size(r)?)))?,
        cursor_shape: read_option(r, |r| read_kind(r, &CURSORS, "a cursor of no known shape"))?,
        lines: Vec::new(),
        mode_line: read_option(r, Reader::text)?,
        mode_line_spans: Vec::new(),
        highlights: Vec::new(),
        gutter: Vec::new(),
        ..Default::default()
    };
    let mut end = 0;
    for _ in 0..r.count()? {
        let start = read_size(r)?;
        let stop = read_size(r)?;
        if start < end || start >= stop {
            return Err(WireError::Invalid("overlapping or empty mode line spans"));
        }
        view.mode_line_spans.push(crate::ui::ModeLineSpan {
            start,
            end: stop,
            face: read_face(r)?,
        });
        end = stop;
    }
    view.has_border = r.bool()?;
    view.gutter_width = read_size(r)?;
    view.scale = read_scale(r)?;
    if end > view.rect.width.saturating_add(view.gutter_width)
        || (end > 0 && view.mode_line.as_deref().map_or(0, crate::ui::width::cells) < end)
    {
        return Err(WireError::Invalid("face outside the mode line"));
    }
    Ok(view)
}

/// Reads the scale of a view: a number above zero, which a front end divides
/// by.
fn read_scale(r: &mut Reader) -> Result<f32, WireError> {
    let scale = f32::from_bits(r.u32()?);
    if scale.is_finite() && scale > 0.0 {
        Ok(scale)
    } else {
        Err(WireError::Invalid("a view of no usable scale"))
    }
}

// -- a view, as the rows that differ ------------------------------------------

/// Writes NEW as its difference from BEFORE, the view at its index in the
/// snapshot the reader holds: the head, then the text, the gutter and the
/// highlights of the rows that differ. The highlights are drawn in order, and
/// the order across rows is kept too, as runs of rows, when it changed.
fn write_rows(w: &mut Writer, before: &RenderableWindowView, new: &RenderableWindowView) {
    write_view_head(w, new);

    w.count(new.lines.len());
    let changed: Vec<usize> = (0..new.lines.len())
        .filter(|&row| before.lines.get(row) != Some(&new.lines[row]))
        .collect();
    w.count(changed.len());
    for row in changed {
        w.count(row).text(&new.lines[row]);
    }

    w.count(new.gutter.len());
    let changed: Vec<usize> = (0..new.gutter.len())
        .filter(|&row| before.gutter.get(row) != Some(&new.gutter[row]))
        .collect();
    w.count(changed.len());
    for row in changed {
        w.count(row);
        write_cell(w, &new.gutter[row]);
    }

    if before.highlights == new.highlights {
        w.bool(false);
        return;
    }
    w.bool(true);
    let old_rows = by_row(&before.highlights);
    let new_rows = by_row(&new.highlights);
    let changed: Vec<_> = new_rows
        .iter()
        .filter(|(row, runs)| old_rows.get(*row) != Some(*runs))
        .collect();
    w.count(changed.len());
    for (row, runs) in changed {
        w.count(*row).count(runs.len());
        for run in runs {
            write_run(w, run);
        }
    }
    let order = row_runs(&new.highlights);
    if order == row_runs(&before.highlights) {
        w.bool(false);
    } else {
        w.bool(true).count(order.len());
        for (row, length) in order {
            w.count(row).count(length);
        }
    }
}

fn read_rows(
    r: &mut Reader,
    before: &RenderableWindowView,
) -> Result<RenderableWindowView, WireError> {
    let mut view = read_view_head(r)?;

    view.lines = before.lines.clone();
    let len = read_rows_len(r, before.lines.len())?;
    view.lines.resize(len, String::new());
    for _ in 0..r.count()? {
        let row = read_row(r, len)?;
        view.lines[row] = r.text()?;
    }

    view.gutter = before.gutter.clone();
    let len = read_rows_len(r, before.gutter.len())?;
    view.gutter.resize(len, GutterCell::default());
    for _ in 0..r.count()? {
        let row = read_row(r, len)?;
        view.gutter[row] = read_cell(r)?;
    }

    if !r.bool()? {
        view.highlights = before.highlights.clone();
        return Ok(view);
    }
    let mut queues: HashMap<usize, VecDeque<Highlight>> = HashMap::new();
    for highlight in &before.highlights {
        queues
            .entry(highlight.row)
            .or_default()
            .push_back(highlight.clone());
    }
    for _ in 0..r.count()? {
        let row = read_size(r)?;
        let count = r.count()?;
        let mut runs = VecDeque::with_capacity(count);
        for _ in 0..count {
            runs.push_back(read_run(r, row)?);
        }
        queues.insert(row, runs);
    }
    let order = if r.bool()? {
        let count = r.count()?;
        let mut order = Vec::with_capacity(count);
        for _ in 0..count {
            order.push((read_size(r)?, read_size(r)?));
        }
        order
    } else {
        row_runs(&before.highlights)
    };
    for (row, length) in order {
        for _ in 0..length {
            let highlight = queues
                .get_mut(&row)
                .and_then(VecDeque::pop_front)
                .ok_or(WireError::Invalid("a highlight on a row that has no more"))?;
            view.highlights.push(highlight);
        }
    }
    Ok(view)
}

/// Reads how many rows a view has now, which only the rows of the difference
/// can take past the BEFORE it had.
fn read_rows_len(r: &mut Reader, before: usize) -> Result<usize, WireError> {
    let len = read_size(r)?;
    if len <= before + r.remaining() {
        Ok(len)
    } else {
        Err(WireError::Invalid("more rows than the difference holds"))
    }
}

/// Reads the index of a row of a view of LEN rows.
fn read_row(r: &mut Reader, len: usize) -> Result<usize, WireError> {
    let row = read_size(r)?;
    if row < len {
        Ok(row)
    } else {
        Err(WireError::Invalid("a row past the end of its view"))
    }
}

/// Returns the highlights of each row, in the order they are drawn.
fn by_row(highlights: &[Highlight]) -> BTreeMap<usize, Vec<&Highlight>> {
    let mut rows: BTreeMap<usize, Vec<&Highlight>> = BTreeMap::new();
    for highlight in highlights {
        rows.entry(highlight.row).or_default().push(highlight);
    }
    rows
}

/// Returns the rows of HIGHLIGHTS in order, as runs: each row and how many
/// highlights in a row are on it.
fn row_runs(highlights: &[Highlight]) -> Vec<(usize, usize)> {
    let mut runs: Vec<(usize, usize)> = Vec::new();
    for highlight in highlights {
        match runs.last_mut() {
            Some((row, length)) if *row == highlight.row => *length += 1,
            _ => runs.push((highlight.row, 1)),
        }
    }
    runs
}

// -- the theme, faces, menus and the small fields -----------------------------

fn write_theme(w: &mut Writer, theme: &Theme) {
    w.count(theme.styles().len());
    for style in theme.styles() {
        write_style(w, style);
    }
    for (red, green, blue) in theme.palette() {
        w.u8(*red).u8(*green).u8(*blue);
    }
}

fn read_theme(r: &mut Reader) -> Result<Theme, WireError> {
    let count = r.count()?;
    let mut styles = Vec::with_capacity(count);
    for _ in 0..count {
        styles.push(read_style(r)?);
    }
    let mut theme = Theme::from_styles(styles);
    for index in 0..16 {
        theme.set_palette(index, (r.u8()?, r.u8()?, r.u8()?));
    }
    Ok(theme)
}

fn write_style(w: &mut Writer, style: &Style) {
    // Every field named, as in `write_head`.
    let Style {
        fg,
        bg,
        bold,
        italic,
        underline,
        underline_style,
        underline_color,
        reverse,
        dim,
        strike,
        blink,
        hidden,
    } = *style;
    for color in [fg, bg, underline_color] {
        write_option(w, color.as_ref(), write_color);
    }
    let mut bits = 0;
    for (on, bit) in [
        (bold, 1),
        (italic, 2),
        (underline, 4),
        (reverse, 8),
        (dim, 16),
        (strike, 32),
        (blink, 64),
        (hidden, 128),
    ] {
        if on {
            bits |= bit;
        }
    }
    w.u8(bits).u8(index_of(&UNDERLINES, underline_style));
}

fn read_style(r: &mut Reader) -> Result<Style, WireError> {
    let fg = read_option(r, read_color)?;
    let bg = read_option(r, read_color)?;
    let underline_color = read_option(r, read_color)?;
    let bits = r.u8()?;
    Ok(Style {
        fg,
        bg,
        bold: bits & 1 != 0,
        italic: bits & 2 != 0,
        underline: bits & 4 != 0,
        underline_style: read_kind(r, &UNDERLINES, "an underline of no known kind")?,
        underline_color,
        reverse: bits & 8 != 0,
        dim: bits & 16 != 0,
        strike: bits & 32 != 0,
        blink: bits & 64 != 0,
        hidden: bits & 128 != 0,
    })
}

/// Writes COLOR: an RGB as 0 and its three bytes, an index as 1 and the
/// index.
fn write_color(w: &mut Writer, color: &Color) {
    match *color {
        Color::Rgb(red, green, blue) => w.u8(0).u8(red).u8(green).u8(blue),
        Color::Indexed(index) => w.u8(1).u8(index),
    };
}

fn read_color(r: &mut Reader) -> Result<Color, WireError> {
    match r.u8()? {
        0 => Ok(Color::rgb(r.u8()?, r.u8()?, r.u8()?)),
        1 => Ok(Color::Indexed(r.u8()?)),
        _ => Err(WireError::Invalid("a colour of no known kind")),
    }
}

/// Returns the index of KIND in KINDS, as it is written.
fn index_of<T: PartialEq>(kinds: &[T], kind: T) -> u8 {
    kinds
        .iter()
        .position(|k| *k == kind)
        .expect("every kind is listed") as u8
}

/// Reads the index of one of KINDS; WHAT says what is wrong with any other.
fn read_kind<T: Copy>(r: &mut Reader, kinds: &[T], what: &'static str) -> Result<T, WireError> {
    kinds
        .get(usize::from(r.u8()?))
        .copied()
        .ok_or(WireError::Invalid(what))
}

/// Writes FACE by its id: the theme it is drawn with comes from the same
/// process, so the name is not needed.
fn write_face(w: &mut Writer, face: Face) {
    w.u32(face.index() as u32);
}

fn read_face(r: &mut Reader) -> Result<Face, WireError> {
    Ok(Face::from_id(r.u32()?))
}

fn write_cell(w: &mut Writer, cell: &GutterCell) {
    w.text(&cell.text);
    write_face(w, cell.face);
    for sign in &cell.signs {
        write_option(w, sign.as_ref(), |w, sign| write_face(w, *sign));
    }
}

fn read_cell(r: &mut Reader) -> Result<GutterCell, WireError> {
    let mut cell = GutterCell {
        text: r.text()?,
        face: read_face(r)?,
        ..GutterCell::default()
    };
    for sign in &mut cell.signs {
        *sign = read_option(r, read_face)?;
    }
    Ok(cell)
}

/// Writes a highlight but its row, which the caller writes or implies.
fn write_run(w: &mut Writer, highlight: &Highlight) {
    w.count(highlight.start_col).count(highlight.end_col);
    write_face(w, highlight.face);
    write_option(w, highlight.style.as_ref(), write_style);
}

fn read_run(r: &mut Reader, row: usize) -> Result<Highlight, WireError> {
    Ok(Highlight {
        row,
        start_col: read_size(r)?,
        end_col: read_size(r)?,
        face: read_face(r)?,
        style: read_option(r, read_style)?,
    })
}

fn write_menu_request(w: &mut Writer, request: &MenuRequest) {
    match request.kind {
        MenuKind::Context => {
            w.u8(0);
        }
        MenuKind::Bar { open } => {
            w.u8(1).count(open);
        }
    }
    write_menu(w, &request.menu);
    write_option(w, request.at.as_ref(), |w, (column, row)| {
        w.count(*column).count(*row);
    });
}

fn read_menu_request(r: &mut Reader) -> Result<MenuRequest, WireError> {
    let kind = match r.u8()? {
        0 => MenuKind::Context,
        1 => MenuKind::Bar {
            open: read_size(r)?,
        },
        _ => return Err(WireError::Invalid("a menu of no known kind")),
    };
    Ok(MenuRequest {
        kind,
        menu: read_menu(r, 0)?,
        at: read_option(r, |r| Ok((read_size(r)?, read_size(r)?)))?,
    })
}

pub(super) fn write_menu(w: &mut Writer, menu: &Menu) {
    w.count(menu.items.len());
    for item in &menu.items {
        match item {
            MenuItem::Action {
                label,
                enabled,
                keys,
                id,
            } => {
                w.u8(0)
                    .text(label)
                    .bool(*enabled)
                    .text(keys)
                    .u64(id.generation)
                    .count(id.index);
            }
            MenuItem::Submenu { label, menu } => {
                w.u8(1).text(label);
                write_menu(w, menu);
            }
            MenuItem::Separator => {
                w.u8(2);
            }
        }
    }
}

pub(super) fn read_menu(r: &mut Reader, depth: usize) -> Result<Menu, WireError> {
    if depth > MAX_MENU_DEPTH {
        return Err(WireError::Invalid("menus nested too deep"));
    }
    let count = r.count()?;
    let mut items = Vec::with_capacity(count);
    for _ in 0..count {
        items.push(match r.u8()? {
            0 => MenuItem::Action {
                label: r.text()?,
                enabled: r.bool()?,
                keys: r.text()?,
                id: MenuItemId {
                    generation: r.u64()?,
                    index: read_size(r)?,
                },
            },
            1 => MenuItem::Submenu {
                label: r.text()?,
                menu: read_menu(r, depth + 1)?,
            },
            2 => MenuItem::Separator,
            _ => return Err(WireError::Invalid("a menu entry of no known kind")),
        });
    }
    Ok(Menu { items })
}

/// Writes BAR: for each tab its number, name, label, buffer and whether it
/// is the selected one.
fn write_tab_bar(w: &mut Writer, bar: &TabBar) {
    let TabBar { tabs } = bar;
    w.count(tabs.len());
    for label in tabs {
        let TabLabel {
            tab,
            name,
            text,
            buffer,
            selected,
        } = label;
        w.count(tab.0)
            .text(name)
            .text(text)
            .text(buffer)
            .bool(*selected);
    }
}

fn read_tab_bar(r: &mut Reader) -> Result<TabBar, WireError> {
    let count = r.count()?;
    let mut tabs = Vec::with_capacity(count);
    for _ in 0..count {
        tabs.push(TabLabel {
            tab: TabId(read_size(r)?),
            name: r.text()?,
            text: r.text()?,
            buffer: r.text()?,
            selected: r.bool()?,
        });
    }
    Ok(TabBar { tabs })
}

/// Writes RECT: its corner as two `i32`, its size as two `u32`.
fn write_rect(w: &mut Writer, rect: &Rect) {
    let corner = |at: isize| i32::try_from(at).unwrap_or(if at < 0 { i32::MIN } else { i32::MAX });
    w.i32(corner(rect.x))
        .i32(corner(rect.y))
        .count(rect.width)
        .count(rect.height);
}

fn read_rect(r: &mut Reader) -> Result<Rect, WireError> {
    Ok(Rect {
        x: r.i32()? as isize,
        y: r.i32()? as isize,
        width: read_size(r)?,
        height: read_size(r)?,
    })
}

/// Reads a size, a column or a row, which the writer wrote as a `u32` with
/// `Writer::count`.
fn read_size(r: &mut Reader) -> Result<usize, WireError> {
    Ok(r.u32()? as usize)
}

fn write_texts(w: &mut Writer, texts: &[String]) {
    w.count(texts.len());
    for text in texts {
        w.text(text);
    }
}

fn read_texts(r: &mut Reader) -> Result<Vec<String>, WireError> {
    let count = r.count()?;
    let mut texts = Vec::with_capacity(count);
    for _ in 0..count {
        texts.push(r.text()?);
    }
    Ok(texts)
}

/// Writes VALUE as a flag, then the value if there is one.
fn write_option<T>(w: &mut Writer, value: Option<&T>, write: impl FnOnce(&mut Writer, &T)) {
    w.bool(value.is_some());
    if let Some(value) = value {
        write(w, value);
    }
}

fn read_option<'a, T>(
    r: &mut Reader<'a>,
    read: impl FnOnce(&mut Reader<'a>) -> Result<T, WireError>,
) -> Result<Option<T>, WireError> {
    if r.bool()? { read(r).map(Some) } else { Ok(None) }
}
