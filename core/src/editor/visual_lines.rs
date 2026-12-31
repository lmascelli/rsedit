//! Scrolling windows whose rows are not their lines, one each -- those that
//! wrap, and those with rows of virtual text -- in the same rows used for
//! drawing and motion.
use super::*;
use crate::ui::WindowRows;
use crate::ui::visual_lines::{MODE, VisualLines, rows_are_not_lines};

enum Change {
    Lines(isize),
    Pages(isize),
    Recenter(f64),
}

impl<B: BufferTrait> EditorState<B> {
    /// Scrolls window ID by AMOUNT rows, or screenfuls with PAGE, and returns
    /// whether it moved; `None` when its rows are its lines, which
    /// [`Windows::scroll_by`] counts.
    pub(crate) fn scroll_rows(&self, id: WindowId, amount: isize, page: bool) -> Option<bool> {
        self.change_rows(
            id,
            if page {
                Change::Pages(amount)
            } else {
                Change::Lines(amount)
            },
        )
    }

    /// Scrolls window ID so that point's row sits POSITION of the way down it,
    /// as [`Self::scroll_rows`] does.
    pub(crate) fn recenter_rows(&self, id: WindowId, position: f64) -> Option<bool> {
        self.change_rows(id, Change::Recenter(position))
    }

    fn change_rows(&self, id: WindowId, change: Change) -> Option<bool> {
        let (win, focused) =
            self.windows(|windows| (windows.root().window(id).cloned(), windows.focused() == id));
        let win = win?;
        let (width, tab_width) = win.composed_for();
        let height = win.text_height.max(1);
        let result = self.with_buffer_mut(&win.buffer_name, |buf| {
            if !rows_are_not_lines(buf) {
                return None;
            }
            let visual = VisualLines::of(&win, buf, width, tab_width);
            let old = visual.normalize(win.top());
            let (line, column) = buf.text.cursor_pos();
            let (point, screen) = visual.position(line, column);
            let rows = height.saturating_sub(1).min(isize::MAX as usize) as isize;
            let top = match change {
                Change::Lines(delta) => visual.advance(old, delta),
                Change::Pages(amount) => {
                    let step = height.saturating_sub(2).max(1).min(isize::MAX as usize) as isize;
                    visual
                        .advance(old, amount.saturating_mul(step))
                        .min(visual.advance(visual.end(), -rows))
                }
                Change::Recenter(at) => visual.advance(
                    point,
                    -((rows as f64 * at.clamp(0.0, 1.0)).round() as isize),
                ),
            };
            let layout = visual.compose(top, height);
            let target = if focused && !matches!(change, Change::Recenter(_)) {
                layout.nearest_to((line, column), screen)
            } else {
                None
            };
            if let Some((line, column)) = target {
                buf.text.cursor_move(line, column);
            }
            Some((
                top,
                layout,
                buf.version,
                buf.text.cursor_pos_1d(),
                old != top,
                buf.minor_mode_enabled(MODE),
            ))
        })??;
        let (top, layout, version, point, changed, wraps) = result;
        self.windows_mut(|windows| {
            if let Some(win) = windows.root_mut().window_mut(id) {
                win.scroll_y = top.line;
                if wraps {
                    win.scroll_x = 0;
                }
                win.rows = Some(WindowRows {
                    row: top.row,
                    layout,
                    width,
                    tab_width,
                    version,
                });
                if focused {
                    win.followed = Some(point);
                }
            }
        });
        Some(changed)
    }
}
