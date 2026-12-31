//! Windows that scroll together: the same row at the top of each, and the same
//! column at its left edge. For two versions of a text side by side, whose
//! lines rows of virtual text have made to stand one beside the other.
//!
//! A frame follows one window of a group and brings the others where it is,
//! once every view has settled and before any is drawn, so that no frame
//! shows two of them apart. Which way a window was scrolled -- a command, the
//! wheel, point walking off its edge -- makes no difference. A frame moves
//! no buffer's point, so the command that scrolls a window from another of
//! its group brings that one along itself.
//!
//! Design: `doc/architettura-editor.typ, <scorrimento-insieme>`.
use super::compose::{TextWindow, compose_layout};
use super::layout::TabWidths;
use super::visual_lines::{MODE, VisualLines};
use super::windows::{Rect, Window};
use crate::buffer::{Buffer, BufferTrait};
use crate::managers::Buffers;

/// Returns where WIN is in BUF, drawn on WIDTH of its cells: how many rows
/// come before the one at its top, a wrapped line counted as one, and the
/// first column it shows.
pub(crate) fn place<B: BufferTrait>(
    win: &Window,
    buf: &Buffer<B>,
    width: usize,
    tab_width: usize,
) -> (usize, usize) {
    let rows = VisualLines::of(win, buf, width, tab_width);
    (rows.rank(win.top()), win.scroll_x)
}

/// Scrolls WIN, drawn on WIDTH of its cells, to PLACE in BUF, or as near as
/// there are rows for, and returns whether it was anywhere else. Its rows are
/// left to compose again.
pub(crate) fn scroll_to<B: BufferTrait>(
    win: &mut Window,
    buf: &Buffer<B>,
    (rank, column): (usize, usize),
    width: usize,
    tab_width: usize,
) -> bool {
    let rows = VisualLines::of(win, buf, width, tab_width);
    let from = (rows.normalize(win.top()), win.scroll_x);
    let top = rows.at_rank(rank);
    // A window that wraps is never scrolled sideways.
    let column = if buf.minor_mode_enabled(MODE) {
        0
    } else {
        column
    };
    win.scroll_y = top.line;
    win.scroll_x = column;
    if let Some(rows) = &mut win.rows {
        rows.row = top.row;
    }
    from != (top, column)
}

/// Brings the windows of WINDOWS that scroll together to the same place.
///
/// The window whose point its view follows is the one the others go after: the
/// one being edited never moves by itself. In a group without it, the first
/// that is not where the group had left it, and nothing moves when all are.
pub(super) fn align<B: BufferTrait>(
    mut windows: Vec<&mut TextWindow<'_>>,
    buffers: &Buffers<B>,
    tabs: &TabWidths,
) {
    let mut names: Vec<String> = Vec::new();
    for window in &windows {
        if let Some(group) = window.win.active_group()
            && !names.contains(&group.name)
        {
            names.push(group.name.clone());
        }
    }
    for name in names {
        let mut group: Vec<_> = windows
            .iter_mut()
            .filter(|window| {
                window
                    .win
                    .active_group()
                    .is_some_and(|group| group.name == name)
            })
            .collect();
        if group.len() < 2 {
            continue;
        }
        let places: Vec<_> = group
            .iter()
            .map(|window| window.place(buffers, tabs))
            .collect();
        let leader = group
            .iter()
            .position(|window| window.follows_point)
            .or_else(|| {
                group.iter().zip(&places).position(|(window, place)| {
                    window
                        .win
                        .scroll_group
                        .as_ref()
                        .is_some_and(|group| group.settled != *place)
                })
            });
        let Some(leader) = leader else { continue };
        let Some(place) = places[leader] else {
            continue;
        };
        for (index, window) in group.iter_mut().enumerate() {
            if index != leader && places[index] != Some(place) {
                window.follow(place, buffers, tabs);
            }
            if !window.follows_point {
                window.keep_point_in_sight(buffers);
            }
            let settled = window.place(buffers, tabs);
            if let Some(group) = &mut window.win.scroll_group {
                group.settled = settled;
            }
        }
    }
}

impl TextWindow<'_> {
    /// Returns where the window is, or `None` when its buffer has gone.
    fn place<B: BufferTrait>(
        &self,
        buffers: &Buffers<B>,
        tabs: &TabWidths,
    ) -> Option<(usize, usize)> {
        let buf = buffers.handle(&self.win.buffer_name)?;
        let buf = buf
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let tab_width = tabs.of(&buf.current_mode);
        Some(place(self.win, &buf, self.grid.width, tab_width))
    }

    /// Scrolls the window to PLACE.
    fn follow<B: BufferTrait>(
        &mut self,
        place: (usize, usize),
        buffers: &Buffers<B>,
        tabs: &TabWidths,
    ) {
        let Some(handle) = buffers.handle(&self.win.buffer_name) else {
            return;
        };
        let moved = {
            let buf = handle
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let tab_width = tabs.of(&buf.current_mode);
            scroll_to(self.win, &buf, place, self.grid.width, tab_width)
        };
        if !moved {
            return;
        }
        let Rect { width, height, .. } = self.grid;
        self.layout = compose_layout(
            self.win,
            &Rect {
                width,
                height,
                ..Rect::default()
            },
            buffers,
            tabs,
        );
        if let Some(rows) = &mut self.win.rows {
            rows.layout = self.layout.clone();
        }
    }

    /// Moves the point the window keeps onto a line it shows, when it is on
    /// none: the focus coming here does not take the group back to where this
    /// window was left.
    fn keep_point_in_sight<B: BufferTrait>(&self, buffers: &Buffers<B>) {
        let Some((handle, marker)) = buffers.handle(&self.win.buffer_name).zip(self.win.point)
        else {
            return;
        };
        // Read first: a frame does not wait for a reader on another thread to
        // change nothing.
        let moved_to = {
            let buf = handle
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            buf.markers.get(marker).and_then(|at| {
                let (line, column) = buf.text.cursor_1d_to_2d(at.min(buf.text.len()));
                let (line, column) = self.layout.nearest_to((line, column), column)?;
                Some(buf.text.cursor_2d_to_1d(line, column))
            })
        };
        if let Some(at) = moved_to {
            handle
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .markers
                .set(marker, at);
        }
    }
}
