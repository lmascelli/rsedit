//! The gutter: the line numbers left of a window's text, how many columns
//! they take, and what each row of them says; and in front of them the signs,
//! a column for the findings' (`ui/findings.rs`) and one for the overlays'.
//!
//! Design: `doc/architettura-editor.typ, <margine>`.
use crate::buffer::{Buffer, BufferTrait};
use crate::ui::Face;
use crate::ui::layout::Layout;
use crate::ui::visibility::DrawnLines;
use std::collections::HashMap;

/// One row of a window's gutter.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct GutterCell {
    /// Exactly [`RenderableWindowView::gutter_width`] characters, padded: a
    /// renderer prints it without measuring.
    ///
    /// [`RenderableWindowView::gutter_width`]:
    /// crate::ui::RenderableWindowView::gutter_width
    pub text: String,
    pub face: Face,
    /// The faces of the signs `text` starts with, one for each of its first
    /// characters; `None` where the character is no sign.
    pub signs: [Option<Face>; SIGN_KINDS],
}

/// How many kinds of signs there are, a column each: the findings', then the
/// overlays'.
pub const SIGN_KINDS: usize = 2;

/// The signs of one kind, by the line they are beside: a character one cell
/// wide, and its face.
pub type LineSigns = HashMap<usize, (char, Face)>;

/// The buffer property, as `buffer-put` keeps it, that keeps the column of
/// the overlays' signs while no overlay has one, so that the text does not
/// move when the first comes.
pub(crate) const SIGN_COLUMN: &str = "lisp:sign-column";

/// The name of the minor mode that gives the windows showing a buffer their
/// gutter of line numbers.
pub(crate) const MODE: &str = "display-line-numbers-mode";

/// What a window's gutter shows: nothing, or the numbers
/// `display-line-numbers-type` asks for where [`MODE`] is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum LineNumbers {
    /// No gutter at all: the text starts at the window's left edge.
    #[default]
    Off,
    /// Each line's own number, counted from one.
    Absolute,
    /// How far each line is from point's, with point's own line showing its
    /// own number rather than a nought.
    Relative,
}

/// How the gutters are configured, read from Lisp before composition takes
/// any lock: what a window numbers its lines with when its buffer has
/// [`MODE`] on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct GutterSpec {
    pub numbers: LineNumbers,
    /// The fewest columns the numbers take, without the space after them: a
    /// minimum, so that the text does not shift as a file grows; more when a
    /// number needs them.
    pub min_digits: usize,
}

/// The narrowest a window's text may be left by a gutter: a window narrower
/// than this and the gutter draws no numbers.
pub const MIN_TEXT_WIDTH_FOR_GUTTER: usize = 8;

/// Returns how many digits N has in base ten.
fn decimal_width(n: usize) -> usize {
    let mut width = 1;
    let mut rest = n / 10;
    while rest > 0 {
        width += 1;
        rest /= 10;
    }
    width
}

/// Returns how many columns the gutter takes in a window WIDTH columns wide
/// showing LINE_COUNT lines, as SPEC says: zero when SPEC asks for none, or
/// when the window cannot spare them.
pub fn gutter_columns(spec: GutterSpec, line_count: usize, width: usize) -> usize {
    if spec.numbers == LineNumbers::Off {
        return 0;
    }
    // An empty buffer still has a line one.
    let digits = decimal_width(line_count.max(1)).max(spec.min_digits);
    // One more for the space between the numbers and the text.
    let wanted = digits + 1;
    if width < wanted + MIN_TEXT_WIDTH_FOR_GUTTER {
        return 0;
    }
    wanted
}

/// Returns how many columns the signs of KINDS kinds take: one each, and a
/// space before the numbers or the text; none when there is no kind.
pub fn sign_columns(kinds: usize) -> usize {
    if kinds == 0 { 0 } else { kinds + 1 }
}

/// Returns whether the windows showing BUF keep a column for the signs of its
/// overlays: while one has a sign, and always where the buffer has
/// [`SIGN_COLUMN`].
pub(crate) fn has_overlay_signs<B: BufferTrait>(buf: &Buffer<B>) -> bool {
    buf.data.contains_key(SIGN_COLUMN) || buf.overlays.has_signs()
}

/// Returns the signs of the overlays of BUF on the lines DRAWN: an overlay's
/// is beside every line it covers a character of, and of several on a line
/// the one drawn last shows.
pub(crate) fn overlay_signs<B: BufferTrait>(buf: &Buffer<B>, drawn: &DrawnLines) -> LineSigns {
    let mut signs = LineSigns::new();
    if drawn.first >= drawn.end {
        return signs;
    }
    let from = buf.text.cursor_2d_to_1d(drawn.first, 0);
    let to = if drawn.end < buf.text.line_count() {
        buf.text.cursor_2d_to_1d(drawn.end, 0)
    } else {
        buf.text.len()
    };
    for overlay in buf.overlays.overlapping(from, to) {
        let Some(sign) = overlay.look.sign else {
            continue;
        };
        let (first, _) = buf.text.cursor_1d_to_2d(overlay.start);
        let (last, _) = buf.text.cursor_1d_to_2d(overlay.end - 1);
        for line in first.max(drawn.first)..=last.min(drawn.end - 1) {
            signs.insert(line, (sign.ch, sign.face));
        }
    }
    signs
}

/// Returns the gutter of ROWS rows of LAYOUT with the signs of KINDS in front
/// of NUMBERS, the cells of the line numbers, which may be none: each kind in
/// its column, in order, on the row its line starts on, and blanks elsewhere.
pub(crate) fn with_signs(
    layout: &Layout,
    kinds: &[LineSigns],
    numbers: Vec<GutterCell>,
    rows: usize,
) -> Vec<GutterCell> {
    let mut numbers = numbers.into_iter();
    (0..rows)
        .map(|index| {
            let mut cell = numbers.next().unwrap_or(GutterCell {
                face: Face::LINE_NUMBER,
                ..GutterCell::default()
            });
            let line = layout
                .row(index)
                .filter(|row| row.starts_line())
                .map(|row| row.line);
            let mut text = String::new();
            for (kind, signs) in kinds.iter().enumerate() {
                match line.and_then(|line| signs.get(&line)) {
                    Some(&(sign, face)) => {
                        text.push(sign);
                        cell.signs[kind] = Some(face);
                    }
                    None => text.push(' '),
                }
            }
            text.push(' ');
            text.push_str(&cell.text);
            cell.text = text;
            cell
        })
        .collect()
}

/// Returns the gutter, WIDTH columns wide, of ROWS rows of a window showing
/// LINE_COUNT lines from FIRST_LINE, with point on POINT_LINE: a cell for
/// every row, blank past the end of the buffer, so that cells and rows pair
/// by index.
pub fn gutter_cells(
    spec: GutterSpec,
    width: usize,
    first_line: usize,
    rows: usize,
    line_count: usize,
    point_line: usize,
) -> Vec<GutterCell> {
    if width == 0 {
        return Vec::new();
    }
    (0..rows)
        .map(|row| {
            let line = first_line + row;
            if line >= line_count {
                return GutterCell {
                    text: " ".repeat(width),
                    face: Face::LINE_NUMBER,
                    signs: [None; SIGN_KINDS],
                };
            }
            let current = line == point_line;
            let shown = match spec.numbers {
                LineNumbers::Relative if !current => line.abs_diff(point_line),
                // Counted from one, as a person reads them.
                _ => line + 1,
            };
            // Right-aligned, with the last column for the space; a number too
            // wide loses its left end rather than shift the row.
            let mut text = format!("{:>pad$} ", shown, pad = width - 1);
            if text.chars().count() > width {
                text = text.chars().skip(text.chars().count() - width).collect();
            }
            GutterCell {
                text,
                face: if current {
                    Face::LINE_NUMBER_CURRENT
                } else {
                    Face::LINE_NUMBER
                },
                signs: [None; SIGN_KINDS],
            }
        })
        .collect()
}
