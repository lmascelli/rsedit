//! A buffer's text scale as the frame draws it: how large a cell of a window
//! is, in the frame's cells, for the steps its buffer is scaled by, how many
//! such cells fit where the frame has so many of its own, and where a
//! floating window of scaled text goes.
//!
//! Design: `doc/architettura-editor.typ, <zoom>`.
use super::Rect;

/// How much larger each step makes the text when `text-scale-mode-step` says
/// nothing usable, as in Emacs.
pub const DEFAULT_TEXT_SCALE_STEP: f32 = 1.2;

/// The largest a step may be: past it, a step is taken as
/// [`DEFAULT_TEXT_SCALE_STEP`].
pub const MAX_TEXT_SCALE_STEP: f32 = 4.0;

/// The smallest and the largest a window's cells may be, in the frame's: a
/// quarter, at which four times as many columns are composed, and four times.
pub const MIN_TEXT_SCALE: f32 = 0.25;
pub const MAX_TEXT_SCALE: f32 = 4.0;

/// Below a whole number by less than this, a quotient of cells counts as the
/// whole number: 120 columns at 1.2 are 100, not the 99.99999 an `f32` makes
/// of them.
const ROUNDING: f32 = 1e-3;

/// Returns how large the cells of a buffer scaled by STEPS steps of STEP are,
/// in the frame's: STEP to the power of STEPS, kept between
/// [`MIN_TEXT_SCALE`] and [`MAX_TEXT_SCALE`].
pub fn text_scale(step: f32, steps: i32) -> f32 {
    if steps == 0 {
        return 1.0;
    }
    step.powi(steps).clamp(MIN_TEXT_SCALE, MAX_TEXT_SCALE)
}

/// Returns STEPS, or the nearest number of steps of STEP that keeps the
/// scale between [`MIN_TEXT_SCALE`] and [`MAX_TEXT_SCALE`]: a scale asked for
/// past either end stops there, and taking a step back from it is seen at
/// once.
pub fn text_scale_steps_within(step: f32, steps: i32) -> i32 {
    // As many steps as stay within the larger end, and as many the other
    // way: the two ends are each other's inverse.
    let most = (MAX_TEXT_SCALE.ln() / step.ln() + ROUNDING).floor();
    let most = if most.is_finite() {
        most.clamp(0.0, i32::MAX as f32) as i32
    } else {
        0
    };
    steps.clamp(-most, most)
}

/// Returns how many cells SCALE times as large as the frame's fit in CELLS of
/// the frame's, in one direction: at least one where CELLS has any, so that a
/// window of one row still has a row of text, drawn past its edge and cut
/// there by the front end.
pub fn scaled_cells(cells: usize, scale: f32) -> usize {
    if cells == 0 {
        return 0;
    }
    if scale == 1.0 {
        return cells;
    }
    ((cells as f32 / scale + ROUNDING).floor() as usize).max(1)
}

/// Returns how many of the frame's cells CELLS cells SCALE times as large as
/// them take, in one direction: all those they reach into.
pub fn frame_cells(cells: usize, scale: f32) -> usize {
    if scale == 1.0 {
        return cells;
    }
    (cells as f32 * scale - ROUNDING).ceil().max(0.0) as usize
}

/// Returns where a floating window asked for at ASKED, in the frame's cells,
/// is drawn when its buffer's cells are SCALE times the frame's: grown, or
/// shrunk, about its middle until as many of its own cells fit in it as ASKED
/// has of the frame's, then moved, and at last cut, to stay within BOUNDS,
/// with a column and a row to spare on each side for a BORDER, which is drawn
/// around it. ASKED itself at the frame's scale.
pub fn float_rect(asked: Rect, scale: f32, bounds: Rect, border: bool) -> Rect {
    if scale == 1.0 {
        return asked;
    }
    let margin = usize::from(border);
    let (x, width) = about_middle(asked.x, asked.width, scale, bounds.x, bounds.width, margin);
    let (y, height) = about_middle(
        asked.y,
        asked.height,
        scale,
        bounds.y,
        bounds.height,
        margin,
    );
    Rect {
        x,
        y,
        width,
        height,
    }
}

/// One direction of [`float_rect`]: where the CELLS cells from START begin,
/// and how many of the frame's they take, once SCALE times as large about
/// their middle and kept in the ROOM cells from FROM, MARGIN in from each end.
/// An odd cell grown goes before the middle, an odd cell shrunk after it.
fn about_middle(
    start: isize,
    cells: usize,
    scale: f32,
    from: isize,
    room: usize,
    margin: usize,
) -> (isize, usize) {
    // A frame too small for the margins still holds a cell.
    let room = room.saturating_sub(2 * margin).max(1);
    let length = frame_cells(cells, scale).min(room);
    let start = start + (cells as isize - length as isize).div_euclid(2);
    let first = from + margin as isize;
    let last = first + (room - length) as isize;
    (start.clamp(first, last), length)
}
