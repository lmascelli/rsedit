//! Drawing a frame in the window: a grid of cells as the terminal has, the
//! faces' styles as egui draws them, and a view with its border, rows,
//! gutter, status line and cursor.
//!
//! Design: `doc/architettura-editor.typ, <gui>`.
use super::fonts::TextFont;
use super::keys::mods;
use eframe::egui::{self, Color32, Pos2, Rect, Stroke, Vec2};
use eframe::epaint::FontColorTransferFunction;
use rsedit_core::width::{cells, char_cells, cut};
use rsedit_core::{
    CursorShape, Face, FrameSnapshot, MouseEvent, MouseKind, RenderableWindowView, Style, Theme,
    UnderlineStyle,
};

/// The cells the window is drawn in: where the first is, how big one is, and
/// how many fit.
#[derive(Clone, Copy)]
pub(super) struct Grid {
    pub(super) origin: Pos2,
    pub(super) cell: Vec2,
    pub(super) columns: usize,
    pub(super) rows: usize,
}

impl Grid {
    /// Returns the grid of cells of size CELL that fit in AREA, at least one
    /// column and two rows.
    pub(super) fn new(area: Rect, cell: Vec2) -> Self {
        Self {
            origin: area.min,
            cell,
            columns: ((area.width() / cell.x).floor() as usize).clamp(1, 8192),
            rows: ((area.height() / cell.y).floor() as usize).clamp(2, 4096),
        }
    }

    /// Returns where cell (X, Y) begins.
    pub(super) fn at(self, x: isize, y: isize) -> Pos2 {
        self.origin + Vec2::new(x as f32 * self.cell.x, y as f32 * self.cell.y)
    }

    /// Returns the rectangle of WIDTH by HEIGHT cells from cell (X, Y).
    pub(super) fn rect(self, x: isize, y: isize, width: usize, height: usize) -> Rect {
        Rect::from_min_size(
            self.at(x, y),
            self.cell * Vec2::new(width as f32, height as f32),
        )
    }

    /// Returns the editor's mouse event KIND, with MODIFIERS, in the cell
    /// under AT.
    pub(super) fn mouse(self, at: Pos2, kind: MouseKind, modifiers: egui::Modifiers) -> MouseEvent {
        let offset = (at - self.origin) / self.cell;
        MouseEvent {
            column: offset.x.floor().clamp(0., u16::MAX as f32) as u16,
            row: offset.y.floor().clamp(0., u16::MAX as f32) as u16,
            kind,
            modifiers: mods(modifiers),
        }
    }
}

/// Returns the cell of text WIDTH by HEIGHT with SPACING under each row, all in
/// points, where a point is PIXELS of the screen's: a whole number of pixels
/// each way, so that every letter is as far from the next. egui draws one from
/// a whole pixel, and a cell of 12.5 would put them 12 and 13 apart in turn.
pub(super) fn cell_size(width: f32, height: f32, spacing: f32, pixels: f32) -> Vec2 {
    // What a whole number of pixels is off by, once turned into points.
    const ROUNDING: f32 = 0.01;
    let up = |points: f32| (points * pixels - ROUNDING).ceil().max(1.);
    Vec2::new(up(width), up(height) + (spacing * pixels).round()) / pixels
}

/// Returns AREA from the first whole pixel in it, where a point is PIXELS of
/// them: what is above the grid may end half-way through one.
pub(super) fn from_a_pixel(area: Rect, pixels: f32) -> Rect {
    let up = |points: f32| (points * pixels - 0.01).ceil() / pixels;
    Rect::from_min_max(Pos2::new(up(area.min.x), up(area.min.y)), area.max)
}

/// Returns how egui is to smooth the letters drawn on BACKGROUND: thickened
/// where they are light on dark, which the eye sees thinner than they are,
/// and as they are on a light one, where that would make all of them bold.
pub(super) fn smoothing(background: Color32) -> FontColorTransferFunction {
    let [r, g, b, _] = background.to_array().map(f32::from);
    if 0.299 * r + 0.587 * g + 0.114 * b > 127.5 {
        FontColorTransferFunction::LIGHT_MODE_DEFAULT
    } else {
        FontColorTransferFunction::DARK_MODE_DEFAULT
    }
}

/// Returns COLOR as egui's, an index as THEME's palette has it.
fn rgb(color: rsedit_core::Color, theme: &Theme) -> Color32 {
    let (r, g, b) = theme.rgb(color);
    Color32::from_rgb(r, g, b)
}

/// Returns the foreground and background STYLE draws in, DEFAULT's where it
/// sets none, a dark scheme's where neither does, swapped when it is reverse;
/// the foreground halfway to the background when dim, and the background
/// when hidden. An index is THEME's.
pub(super) fn colors(style: Style, default: Style, theme: &Theme) -> (Color32, Color32) {
    let mut foreground = style
        .fg
        .or(default.fg)
        .map(|color| rgb(color, theme))
        .unwrap_or(Color32::from_rgb(215, 220, 229));
    let mut background = style
        .bg
        .or(default.bg)
        .map(|color| rgb(color, theme))
        .unwrap_or(Color32::from_rgb(23, 26, 33));
    if style.reverse {
        std::mem::swap(&mut foreground, &mut background);
    }
    if style.hidden {
        foreground = background;
    } else if style.dim {
        let half = |a: u8, b: u8| ((u16::from(a) + u16::from(b)) / 2) as u8;
        foreground = Color32::from_rgb(
            half(foreground.r(), background.r()),
            half(foreground.g(), background.g()),
            half(foreground.b(), background.b()),
        );
    }
    (foreground, background)
}

/// Draws TEXT at AT in STYLE, bold in the font's own bold, or drawn twice, a
/// little apart, when it has none. Blinking text is drawn steady.
pub(super) fn label(
    painter: &egui::Painter,
    at: Pos2,
    text: &str,
    font: &TextFont,
    style: Style,
    default: Style,
    theme: &Theme,
) {
    let format = text_format(font, style, default, theme);
    let color = format.color;
    let mut job = egui::text::LayoutJob::default();
    job.append(text, 0., format);
    let galley = painter.layout_job(job);
    if style.underline && !style.hidden {
        let line = style.underline_color.map_or(color, |c| rgb(c, theme));
        let from = at + Vec2::new(0., galley.size().y - 1.);
        painter.extend(underline(
            style.underline_style,
            from,
            galley.size().x,
            line,
        ));
    }
    painter.galley(at, galley.clone(), color);
    if style.bold && font.face(true, style.italic).embolden {
        // Whole pixels: egui rounds to one, and less would be no step at all.
        let pixels = painter.pixels_per_point();
        let apart = (font.size() * pixels / 24.).round().max(1.) / pixels;
        painter.galley(at + Vec2::new(apart, 0.), galley, color);
    }
}

/// Returns how text in STYLE is laid out: its face, its colour, slanted when
/// FONT has no italic, struck through. The underline is [`underline`]'s.
pub(super) fn text_format(
    font: &TextFont,
    style: Style,
    default: Style,
    theme: &Theme,
) -> egui::TextFormat {
    let (color, _) = colors(style, default, theme);
    let face = font.face(style.bold, style.italic);
    egui::TextFormat {
        font_id: face.id,
        color,
        italics: face.slant,
        strikethrough: if style.strike {
            Stroke::new(1_f32, color)
        } else {
            Stroke::NONE
        },
        ..Default::default()
    }
}

/// Returns the shapes of an underline of kind STYLE in COLOR, WIDTH long
/// from FROM, its left end: two lines for double, a wave for curly.
pub(super) fn underline(
    style: UnderlineStyle,
    from: Pos2,
    width: f32,
    color: Color32,
) -> Vec<egui::Shape> {
    let stroke = Stroke::new(1_f32, color);
    let to = from + Vec2::new(width, 0.);
    match style {
        UnderlineStyle::Single => vec![egui::Shape::line_segment([from, to], stroke)],
        UnderlineStyle::Double => {
            let up = Vec2::new(0., 2.);
            vec![
                egui::Shape::line_segment([from, to], stroke),
                egui::Shape::line_segment([from - up, to - up], stroke),
            ]
        }
        UnderlineStyle::Curly => {
            // Up and down every two pixels.
            let steps = (width / 2.).ceil().max(1.) as usize;
            let wave = (0..=steps)
                .map(|step| {
                    let rise = if step % 2 == 0 { 0. } else { 1.5 };
                    from + Vec2::new((step as f32 * 2.).min(width), -rise)
                })
                .collect();
            vec![egui::Shape::line(wave, stroke)]
        }
        UnderlineStyle::Dotted => egui::Shape::dotted_line(&[from, to], color, 2., 0.5),
        UnderlineStyle::Dashed => egui::Shape::dashed_line(&[from, to], stroke, 3., 2.),
    }
}

/// Draws TEXT in row Y of GRID, from column X, WIDTH cells, each in its style
/// in STYLES or in DEFAULT: a character in as many cells as the editor counts
/// it, two for a wide one, and a combining one over the character before it.
pub(super) fn row(
    painter: &egui::Painter,
    grid: Grid,
    x: isize,
    y: isize,
    width: usize,
    text: &str,
    styles: &[Style],
    font: &TextFont,
    default: Style,
    theme: &Theme,
) {
    // Cells as the editor counts them, so that a click, a highlight and the
    // cursor fall on the same ones: the backgrounds first, cell by cell, then
    // each character at the first of its cells.
    let (_, base_background) = colors(default, default, theme);
    painter.rect_filled(grid.rect(x, y, width, 1), 0., base_background);
    for column in 0..width {
        let style = styles.get(column).copied().unwrap_or(default);
        let (_, background) = colors(style, default, theme);
        if background != base_background {
            painter.rect_filled(grid.rect(x + column as isize, y, 1, 1), 0., background);
        }
    }
    let mut next = 0;
    let mut last = 0;
    for c in text.chars() {
        let cells = char_cells(c);
        let column = if cells == 0 { last } else { next };
        if column >= width {
            break;
        }
        if cells > 0 {
            last = next;
            next += cells;
        }
        let style = styles.get(column).copied().unwrap_or(default);
        let cell = grid.rect(x + column as isize, y, 1, 1);
        if c != ' ' && !c.is_control() {
            let mut encoded = [0; 4];
            label(
                painter,
                cell.min,
                c.encode_utf8(&mut encoded),
                font,
                style,
                default,
                theme,
            );
        }
    }
}

/// Draws VIEW of FRAME: its border and title, its rows with the highlights'
/// styles merged, its gutter, its status line and, when it has focus, the
/// cursor, in the shape VIEW asks for, or else a box when BLOCK and a bar
/// otherwise, with PREEDIT after it. The text, the gutter and the cursor are
/// drawn at VIEW's scale, in cells and a font as much larger than GRID's and
/// FONT; the border and the status line at GRID's.
/// Returns the cursor's rectangle, for the input method.
pub(super) fn paint_view(
    painter: &egui::Painter,
    grid: Grid,
    view: &RenderableWindowView,
    frame: &FrameSnapshot,
    font: &TextFont,
    block: bool,
    preedit: &str,
) -> Option<Rect> {
    let rect = view.rect;
    let theme = &frame.theme;
    let default = theme.style(Face::DEFAULT);
    let (_, background) = colors(default, default, theme);
    if view.has_border {
        let outer = grid.rect(rect.x - 1, rect.y - 1, rect.width + 2, rect.height + 2);
        painter.rect_filled(outer, 3., background);
        let (color, _) = colors(theme.style(Face::WINDOW_SEPARATOR), default, theme);
        painter.rect_stroke(
            outer.shrink(0.5),
            3.,
            Stroke::new(1_f32, color),
            egui::StrokeKind::Inside,
        );
        let title = view.title.as_deref().unwrap_or(&view.buffer_name);
        let title = cut(title, 0, rect.width);
        label(
            painter,
            grid.at(rect.x, rect.y - 1),
            &title,
            font,
            default,
            default,
            theme,
        );
    }
    // The text and the gutter in the window's own cells, as many times as
    // large as the frame's as its scale says, in a font as much larger; the
    // border and the status line in the frame's. Each cut to the frame's
    // cells it has, which a row of larger text can reach past.
    let (columns, rows) = view.text_size();
    let scaled = |x: isize| Grid {
        origin: grid.at(x, rect.y),
        cell: grid.cell * view.scale,
        columns,
        rows,
    };
    let text_grid = scaled(rect.x);
    let text_font = if view.scale == 1. {
        font.clone()
    } else {
        font.scaled(view.scale)
    };
    let text_area = grid
        .rect(rect.x, rect.y, rect.width, rect.height)
        .intersect(painter.clip_rect());
    let clipped = painter.with_clip_rect(text_area);
    clipped.rect_filled(text_area, 0., background);
    for line in 0..rows {
        let mut styles = vec![default; columns];
        for highlight in view
            .highlights
            .iter()
            .filter(|highlight| highlight.row == line)
        {
            let end = highlight.end_col.min(styles.len());
            let start = highlight.start_col.min(end);
            for style in &mut styles[start..end] {
                style.merge(
                    highlight
                        .style
                        .unwrap_or_else(|| theme.style(highlight.face)),
                );
            }
        }
        row(
            &clipped,
            text_grid,
            0,
            line as isize,
            columns,
            view.lines.get(line).map(String::as_str).unwrap_or(""),
            &styles,
            &text_font,
            default,
            theme,
        );
    }
    let gutter_x = rect.x - view.gutter_width as isize;
    let gutter_grid = scaled(gutter_x);
    let gutter_columns = view.gutter_size();
    let gutter_painter = painter.with_clip_rect(
        grid.rect(gutter_x, rect.y, view.gutter_width, rect.height)
            .intersect(painter.clip_rect()),
    );
    for (line, cell) in view.gutter.iter().enumerate() {
        let mut styles = vec![frame.theme.style(cell.face); gutter_columns];
        // The signs start the cell, each in a face of its own.
        for (sign, style) in cell.signs.iter().zip(&mut styles) {
            if let Some(face) = sign {
                *style = frame.theme.style(*face);
            }
        }
        row(
            &gutter_painter,
            gutter_grid,
            0,
            line as isize,
            gutter_columns,
            &cell.text,
            &styles,
            &text_font,
            default,
            theme,
        );
    }
    if let Some(text) = &view.mode_line {
        let style = frame.theme.style(if view.is_focused {
            Face::MODE_LINE
        } else {
            Face::MODE_LINE_INACTIVE
        });
        let width = rect.width + view.gutter_width;
        let mut styles = vec![style; width];
        for span in &view.mode_line_spans {
            for cell in &mut styles[span.start..span.end] {
                cell.merge(frame.theme.style(span.face));
            }
        }
        row(
            painter,
            grid,
            rect.x - view.gutter_width as isize,
            rect.y + rect.height as isize,
            width,
            text,
            &styles,
            font,
            default,
            theme,
        );
    }
    if view.is_focused {
        if let Some((column, line)) = view.cursor_rel_pos {
            let caret = text_grid.rect(column as isize, line as isize, 1, 1);
            let (color, _) = colors(default, default, theme);
            let own = if block {
                CursorShape::Block
            } else {
                CursorShape::Bar
            };
            match view.cursor_shape.unwrap_or(own) {
                CursorShape::Block => {
                    clipped.rect_stroke(
                        caret.shrink(0.5),
                        0.,
                        Stroke::new(1.5_f32, color),
                        egui::StrokeKind::Inside,
                    );
                }
                CursorShape::Underline => {
                    let bottom = caret.shrink(0.75);
                    clipped.line_segment(
                        [bottom.left_bottom(), bottom.right_bottom()],
                        Stroke::new(1.5_f32, color),
                    );
                }
                CursorShape::Bar => {
                    clipped.line_segment(
                        [caret.left_top(), caret.left_bottom()],
                        Stroke::new(1.5_f32, color),
                    );
                }
            }
            if !preedit.is_empty() {
                let composition = Rect::from_min_size(
                    caret.min,
                    Vec2::new(
                        (cells(preedit) + 1) as f32 * text_grid.cell.x,
                        text_grid.cell.y,
                    ),
                );
                clipped.rect_filled(composition, 0., background);
                let style = Style {
                    underline: true,
                    ..default
                };
                label(
                    &clipped, caret.min, preedit, &text_font, style, default, theme,
                );
            }
            return Some(caret);
        }
    }
    None
}
