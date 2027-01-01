//! The windows' half of the facade: splitting, closing, focusing and scrolling,
//! with what each needs of a buffer -- a scroll needs a line count, a move of
//! focus makes a buffer current -- and what the mouse asks of the windows.
//!
//! Design: `doc/architettura-editor.typ, <coppie>`.

use super::*;
use crate::buffer::BufferRole;
use crate::ui::visual_lines::VisualLines;
use crate::ui::{ScrollGroup, scroll_groups};

impl<B: BufferTrait> EditorState<B> {
    /// Splits the focused window, the halves divided by DIVISION, and returns
    /// the new window's id. See [`Windows::split_focused`].
    ///
    /// `Division::Ratio(0.5)` is `C-x 2` and `C-x 3`. A window that keeps its
    /// size -- a listing beside the file it lists -- is split with
    /// `Division::FirstFixed`, the first half being the window split.
    pub(crate) fn split_focused_window(
        &self,
        orientation: Orientation,
        division: Division,
    ) -> Option<WindowId> {
        self.windows_mut(|windows| {
            let new_id = windows.split_focused(orientation, division)?;
            // The copy would share the marker of the window split, and the
            // two would have one point: it is given its own when composed.
            // Nor does it scroll with the windows that one scrolls with: it is
            // opened to look somewhere else.
            if let Some(window) = windows.root_mut().window_mut(new_id) {
                window.point = None;
                window.scroll_group = None;
            }
            Some(new_id)
        })
    }

    /// Opens a window as wide as the frame and HEIGHT rows high at its bottom,
    /// showing BUFFER, and returns its id. Focus stays where it is: see
    /// [`Windows::open_bottom`].
    pub(crate) fn open_bottom_window(&self, buffer: &str, height: usize) -> WindowId {
        self.windows_mut(|windows| windows.open_bottom(buffer, height))
    }

    /// Scrolls the focused window so that point's line sits WHERE_TO of the
    /// way down it, without moving point; false when nothing moved. See
    /// [`Windows::recenter_focused`].
    ///
    /// The buffer is read first, and the compartment is told the two numbers
    /// it needs: the two locks are never held together.
    pub(crate) fn recenter_focused_window(&self, where_to: f64) -> bool {
        if let Some(result) = self.recenter_rows(self.get_focused_window_id(), where_to) {
            return result;
        }
        let Some(name) = self.focused_window_buffer() else {
            return false;
        };
        let Some((lines, point_line)) = self.with_buffer(&name, |buf| {
            (crate::ui::Visibility::of(buf), buf.text.cursor_pos().0)
        }) else {
            return false;
        };
        self.windows_mut(|windows| windows.recenter_focused(where_to, &lines, point_line))
    }

    /// Moves the focused window's view by AMOUNT screens, forward when AMOUNT
    /// is positive, and takes point along when it would be left outside. See
    /// [`Windows::scroll_focused`].
    ///
    /// False when the view could not move -- at the end going forward, at the
    /// start going back -- so that the caller can say so.
    pub(crate) fn scroll_focused_window(&self, amount: isize) -> bool {
        if let Some(result) = self.scroll_rows(self.get_focused_window_id(), amount, true) {
            return result;
        }
        let Some(name) = self.focused_window_buffer() else {
            return false;
        };
        let Some((lines, point_line, point_column)) = self.with_buffer(&name, |buf| {
            let (line, column) = buf.text.cursor_pos();
            (crate::ui::Visibility::of(buf), line, column)
        }) else {
            return false;
        };
        // The windows are let go before point moves: moving point changes a
        // buffer, and the compartment, which holds none, only names the line.
        let Scrolled::Yes { drag_point_to } =
            self.windows_mut(|windows| windows.scroll_focused(amount, &lines, point_line))
        else {
            return false;
        };
        if let Some(line) = drag_point_to {
            self.with_buffer_mut(&name, |buf| buf.text.cursor_move(line, point_column));
        }
        true
    }

    /// Closes the window ID, whichever window has focus; false when there is
    /// no such window, or it is the only one.
    ///
    /// For a strip, which whatever opened it closes while working in another
    /// window: focusing the strip first would make its buffer current.
    pub(crate) fn delete_window_by_id(&self, id: WindowId) -> bool {
        // `Refocus` means the compartment has moved focus. What is left is the
        // buffer's half of the move, which needs the lock given back first.
        let (removed, points) = self.windows_mut(|windows| {
            let points = window_points(windows, &[id]);
            (windows.remove(id), points)
        });
        match removed {
            WindowRemoved::No => false,
            WindowRemoved::Yes => {
                self.forget_window_points(points);
                true
            }
            WindowRemoved::Refocus(survivor) => {
                self.forget_window_points(points);
                self.follow_focus(survivor);
                true
            }
        }
    }

    /// Closes the focused window; false when it is the only one.
    pub(crate) fn delete_focused_window(&self) -> bool {
        self.delete_window_by_id(self.get_focused_window_id())
    }

    /// Closes every window but the focused one.
    pub(crate) fn delete_other_windows(&self) -> bool {
        let (deleted, points) = self.windows_mut(|windows| {
            // Read before they close, kept for those that did.
            let points: Vec<_> = windows
                .root()
                .window_ids()
                .into_iter()
                .map(|id| (id, window_points(windows, &[id])))
                .collect();
            if !windows.delete_others() {
                return (false, Vec::new());
            }
            let closed = points
                .into_iter()
                .filter(|(id, _)| windows.root().window(*id).is_none())
                .flat_map(|(_, points)| points)
                .collect();
            (true, closed)
        });
        self.forget_window_points(points);
        deleted
    }

    /// Removes the markers of POINTS, those of windows closed: nothing gives
    /// them back to a buffer, and every edit moves them.
    pub(super) fn forget_window_points(&self, points: Vec<(String, u64)>) {
        for (buffer, marker) in points {
            self.with_buffer_mut(&buffer, |buf| buf.markers.remove(marker));
        }
    }

    /// Moves focus COUNT windows on, round the end; a negative count goes the
    /// other way, so that one command serves `C-x o` both ways.
    pub(crate) fn focus_other_window(&self, count: isize) -> bool {
        self.keep_point_of(self.windows(|windows| windows.edited()));
        // As in `delete_window_by_id`: the compartment moves focus, and the
        // buffer's half of the move comes once the lock is back.
        let Some(landed) = self.windows_mut(|windows| windows.focus_other(count)) else {
            return false;
        };
        self.follow_focus(landed);
        true
    }

    /// Returns how many tiled windows the frame holds.
    pub(crate) fn window_count(&self) -> usize {
        self.windows(|windows| windows.count())
    }

    /// Returns the buffer the focused window shows. Not always the current
    /// one: a prompt takes the current buffer without taking a tiled window's
    /// place.
    pub(crate) fn focused_window_buffer(&self) -> Option<String> {
        self.windows(|windows| windows.focused_buffer())
    }

    /// Returns the buffer window ID shows, tiled or floating, or `None` when
    /// there is no such window.
    pub(crate) fn window_buffer_of(&self, id: WindowId) -> Option<String> {
        self.windows(|windows| windows.buffer_of(id))
    }

    /// Returns the ids of the tiled windows that are not prompts, in layout
    /// order.
    pub(crate) fn tiled_window_ids(&self) -> Vec<WindowId> {
        self.windows(|windows| windows.tiled_ids())
    }

    /// Puts window ID in the group of windows that scroll together named
    /// GROUP, for as long as it shows the buffer it shows now, or in none;
    /// false when there is no such tiled window.
    pub(crate) fn set_window_scroll_group(&self, id: WindowId, group: Option<String>) -> bool {
        self.windows_mut(|windows| {
            let Some(window) = windows.root_mut().window_mut(id) else {
                return false;
            };
            window.scroll_group = group.map(|name| ScrollGroup {
                name,
                buffer: window.buffer_name.clone(),
                settled: None,
            });
            true
        })
    }

    /// Returns the group of windows window ID scrolls with now, if any.
    pub(crate) fn window_scroll_group(&self, id: WindowId) -> Option<String> {
        self.windows(|windows| {
            let group = windows.root().window(id)?.active_group()?;
            Some(group.name.clone())
        })
    }

    /// Returns the buffers window ID showed before the one it shows, the
    /// most recent first, or `None` when there is no such window.
    pub(crate) fn window_history(&self, id: WindowId) -> Option<Vec<String>> {
        self.windows(|windows| windows.history_of(id))
    }

    /// Makes a buffer BUF_NAME, in MODE or `fundamental-mode` and of ROLE,
    /// shows it in a floating window at (X, Y), WIDTH by HEIGHT and titled TITLE,
    /// with a border when BORDER,
    /// gives that window focus, and returns its id. Closing the window gives
    /// focus back to the one that had it.
    ///
    /// The `make-floating-window` primitive and the minibuffer both open their
    /// windows here.
    pub(crate) fn open_floating_window(
        &self,
        buf_name: &str,
        x: isize,
        y: isize,
        width: usize,
        height: usize,
        title: Option<String>,
        mode: Option<String>,
        role: BufferRole,
        border: bool,
        env: &Arc<Env<EditorState<B>>>,
    ) -> WindowId {
        let previous_focused_window_id = self.get_focused_window_id();
        self.new_buffer_as(buf_name, None, mode, role, env);

        // The id and the push in one acquisition: no other thread sees an id
        // handed out and not yet used.
        let new_id = self.windows_mut(|windows| {
            let new_id = windows.next_id();
            windows.floating_mut().push(FloatingWindow {
                window: Window::new(new_id, buf_name),
                rect: Rect {
                    x,
                    y,
                    width,
                    height,
                },
                movable: false,
                placement: None,
                has_border: border,
                title,
                previous_focused_window_id,
            });
            new_id
        });

        // The float is in the list before focus moves, so following the focus
        // makes its buffer current: setting it here too would be a second
        // answer to "what window N shows".
        self.set_focused_window_id(new_id);
        new_id
    }

    /// Makes a buffer BUF_NAME, in MODE or `fundamental-mode` and of ROLE, a
    /// [`BufferRole::Prompt`] or one derived from it, shows it in the
    /// minibuffer's window, LINES rows across the bottom of the frame with
    /// PROMPT in front of the answer, gives that window focus, and returns its
    /// id. Closing the buffer closes the window and gives focus back to the
    /// one that had it: see [`EditorState::close_buffer`].
    ///
    /// `default-minibuffer-prompt` opens its window here.
    pub(crate) fn open_prompt_window(
        &self,
        buf_name: &str,
        lines: usize,
        prompt: &str,
        mode: Option<String>,
        role: BufferRole,
        env: &Arc<Env<EditorState<B>>>,
    ) -> WindowId {
        debug_assert!(role.derives_from(BufferRole::Prompt), "{role:?}");
        let return_to = self.get_focused_window_id();
        self.new_buffer_as(buf_name, None, mode, role, env);
        let new_id =
            self.windows_mut(|windows| windows.open_prompt(buf_name, lines, prompt, return_to));
        // As for a float: the window is in the tree before focus moves, so
        // following the focus makes its buffer current.
        self.set_focused_window_id(new_id);
        new_id
    }

    /// Scrolls WINDOW by LINES, toward the end of the buffer when LINES is
    /// positive, without moving focus; false when there is no such window, or
    /// the view was already as far as it goes. Point moves only when it is the
    /// focused window's and its line goes out of sight -- in WINDOW, or in the
    /// focused one when the two scroll together.
    pub(crate) fn scroll_window_by(&self, window: WindowId, lines: isize) -> bool {
        let moved = self.scroll_one_window(window, lines);
        if moved {
            self.scroll_edited_with(window);
        }
        moved
    }

    /// Scrolls WINDOW alone, as [`Self::scroll_window_by`] does.
    ///
    /// The two locks are taken one after the other, never together: the line
    /// count from the buffer, then the scroll into the window.
    fn scroll_one_window(&self, window: WindowId, lines: isize) -> bool {
        if let Some(result) = self.scroll_rows(window, lines, false) {
            return result;
        }
        // A terminal's window scrolls its scrollback, not its buffer.
        if let Some(result) = self.scroll_terminal_window(window, lines) {
            return result;
        }
        let Some(name) = self.windows(|windows| windows.buffer_of(window)) else {
            return false;
        };
        let Some((shown, point_line, point_column)) = self.with_buffer(&name, |buf| {
            let (line, column) = buf.text.cursor_pos();
            (crate::ui::Visibility::of(buf), line, column)
        }) else {
            return false;
        };
        // As in `scroll_focused_window`: the windows are let go before point
        // moves.
        let Scrolled::Yes { drag_point_to } =
            self.windows_mut(|windows| windows.scroll_by(window, lines, &shown, point_line))
        else {
            return false;
        };
        if let Some(line) = drag_point_to {
            self.with_buffer_mut(&name, |buf| buf.text.cursor_move(line, point_column));
        }
        true
    }

    /// Brings the window being edited to where SCROLLED, just scrolled, is,
    /// when the two scroll together, and point along when its line goes out of
    /// sight. A frame brings the others of the group after the one edited, and
    /// moves no point: this is the one window it cannot do it for.
    fn scroll_edited_with(&self, scrolled: WindowId) {
        let Some((ahead, mut behind)) = self.windows(|windows| {
            let ahead = windows.root().window(scrolled)?;
            let behind = windows.root().window(windows.edited())?;
            let together = ahead.id != behind.id
                && ahead.active_group()?.name == behind.active_group()?.name;
            together.then(|| (ahead.clone(), behind.clone()))
        }) else {
            return;
        };
        let (width, tab_width) = ahead.composed_for();
        let Some(place) = self.with_buffer(&ahead.buffer_name, |buf| {
            scroll_groups::place(&ahead, buf, width, tab_width)
        }) else {
            return;
        };
        let (width, tab_width) = behind.composed_for();
        let height = behind.text_height.max(1);
        let buffer = behind.buffer_name.clone();
        self.with_buffer_mut(&buffer, |buf| {
            scroll_groups::scroll_to(&mut behind, buf, place, width, tab_width);
            let (line, column) = buf.text.cursor_pos();
            let shown = VisualLines::of(&behind, buf, width, tab_width)
                .compose(behind.top(), height)
                .nearest_to((line, column), column);
            if let Some((line, column)) = shown {
                buf.text.cursor_move(line, column);
            }
            // Where the scroll left it is not somewhere it has gone.
            behind.followed = Some(buf.text.cursor_pos_1d());
        });
        self.windows_mut(|windows| {
            if let Some(window) = windows.root_mut().window_mut(behind.id) {
                window.scroll_x = behind.scroll_x;
                window.scroll_y = behind.scroll_y;
                window.rows = behind.rows;
                window.followed = behind.followed;
            }
        });
    }

    /// Returns the id of the window with focus.
    pub fn get_focused_window_id(&self) -> WindowId {
        self.windows(|windows| windows.focused())
    }

    /// Gives window ID focus, and makes what it shows the current buffer;
    /// false when there is no such window, which a window remembered earlier
    /// may have become.
    pub(crate) fn select_window(&self, id: WindowId) -> bool {
        // Tiled or floating: a prompt is a float, and selecting one works as
        // selecting a tiled window does.
        let exists = self.windows(|windows| windows.buffer_of(id).is_some());
        if exists {
            self.set_focused_window_id(id);
        }
        exists
    }

    /// Gives window ID focus, makes what it shows the current buffer, and
    /// puts point back where that window left it.
    pub(crate) fn set_focused_window_id(&self, id: WindowId) {
        self.keep_point_of(self.windows(|windows| windows.edited()));
        // The window that has focus now, which is ID unless ID is gone.
        let focused = self.windows_mut(|windows| {
            windows.set_focused(id);
            windows.focused()
        });
        self.follow_focus(focused);
    }

    /// The buffer's half of a move of focus: makes what window ID shows the
    /// current buffer, and puts point back where the window edited now left
    /// it.
    ///
    /// Apart from [`EditorState::set_focused_window_id`] because
    /// `Windows::focus_other` and `Windows::remove` move focus themselves,
    /// holding the list of survivors, and cannot touch a buffer. Every move of
    /// focus ends here, with no lock held.
    pub(super) fn follow_focus(&self, id: WindowId) {
        if let Some(name) = self.window_buffer(id) {
            self.set_current_buffer_name(&name);
        }
        self.restore_edited_point();
    }

    /// Records in window ID, the one being edited, where point is, as a marker
    /// in the buffer it shows: before focus moves, and when a prompt or a popup
    /// has closed, ID read while it was there to say what it was opened from.
    /// Does nothing when there is no such tiled window.
    ///
    /// A frame records it too, but the keys of a macro and the forms of a
    /// function have no frame between them: where the last one had point is
    /// not where it is.
    pub(crate) fn keep_point_of(&self, id: WindowId) {
        let Some((buffer, marker)) = self.windows(|windows| {
            let window = windows.root().window(id)?;
            Some((window.buffer_name.clone(), window.point))
        }) else {
            return;
        };
        // Read first, as a frame does: a prompt opening does not wait for a
        // reader on another thread to change nothing.
        let moved_to = self.with_buffer(&buffer, |buf| {
            let at = buf.text.cursor_pos_1d();
            (marker.and_then(|marker| buf.markers.get(marker)) != Some(at)).then_some(at)
        });
        let Some(at) = moved_to.flatten() else {
            return;
        };
        let kept = self.with_buffer_mut(&buffer, |buf| match marker {
            Some(marker) if buf.markers.set(marker, at) => marker,
            _ => buf.markers.add_window(at),
        });
        if kept.is_some() && kept != marker {
            self.windows_mut(|windows| {
                if let Some(window) = windows.root_mut().window_mut(id) {
                    window.point = kept;
                }
            });
        }
    }

    /// Puts point back where the window being edited left it, where its marker
    /// has been moved to by the edits made since, in any window. That is where
    /// point is already when the window is the one edited before focus moved:
    /// a prompt opening or closing moves nothing, and what a search has found
    /// stays found.
    ///
    /// Only a tiled window remembers one: a float answers `None`, and a
    /// prompt's point is the prompt's own.
    fn restore_edited_point(&self) {
        let Some((buffer_name, marker)) = self.windows(|windows| {
            let window = windows.root().window(windows.edited())?;
            Some((window.buffer_name.clone(), window.point?))
        }) else {
            return;
        };
        // The windows are let go before the buffer is written. Holding both
        // would keep to the order, windows before buffers, but every other
        // path here copies out and lets go.
        let left_at = self.with_buffer(&buffer_name, |buf| {
            let offset = buf.markers.get(marker)?;
            (offset != buf.text.cursor_pos_1d()).then_some(offset)
        });
        if let Some(offset) = left_at.flatten() {
            self.with_buffer_mut(&buffer_name, |buf| goto_offset(&mut buf.text, offset));
        }
    }

    /// Returns what window ID shows, tiled or floating: a prompt is a float,
    /// and focusing one makes its buffer current as with any window.
    fn window_buffer(&self, id: WindowId) -> Option<String> {
        self.windows(|windows| windows.buffer_of(id))
    }

    // ------------------------------------------------------------------
    // What the mouse asks of the windows
    // ------------------------------------------------------------------

    /// Returns what the pointer at (X, Y) is over, in cells of the last frame;
    /// `None` over the echo area, or a gap no window claims.
    pub(crate) fn hit_test(&self, x: isize, y: isize) -> Option<Hit> {
        self.windows(|windows| windows.hit_test(x, y))
    }

    /// Records a left button going down at (X, Y), and returns whether it is
    /// the second of a pair.
    pub(super) fn register_click(&self, x: isize, y: isize) -> ClickCount {
        self.windows_mut(|windows| windows.register_click(x, y))
    }

    /// Records CLICK for the command about to run: see [`Windows::set_click`].
    pub(super) fn set_click(&self, click: Option<Click>) {
        self.windows_mut(|windows| windows.set_click(click));
    }

    /// Forgets the last click: see [`Windows::forget_click`].
    pub(super) fn forget_click(&self) {
        self.windows_mut(|windows| windows.forget_click());
    }

    /// Ends the drag in progress, and returns it.
    pub(super) fn take_mouse_drag(&self) -> Option<MouseDrag> {
        self.windows_mut(|windows| windows.take_drag())
    }

    /// Moves the boundary of the split at PATH by DELTA cells; false when it
    /// could not move.
    pub(crate) fn resize_dragged_split(&self, path: &[Side], delta: isize) -> bool {
        self.windows_mut(|windows| windows.resize_split(path, delta))
    }

    /// Records DRAG as the drag in progress, or that there is none.
    pub(super) fn set_mouse_drag(&self, drag: Option<MouseDrag>) {
        self.windows_mut(|windows| windows.set_drag(drag));
    }

    /// Returns the drag in progress, if any.
    pub(crate) fn mouse_drag(&self) -> Option<MouseDrag> {
        self.windows(|windows| windows.drag())
    }

    /// Returns which way a drag that has left WINDOW, at row Y, wants the view
    /// to move: up or down only, since off a side the clamping already selects
    /// to the end of the lines.
    pub(super) fn drag_scroll_step(&self, window: WindowId, y: isize) -> Option<isize> {
        self.windows(|windows| windows.drag_scroll_step(window, y))
    }

    /// Returns how long until a drag that has left its window should scroll
    /// again, or `None` when none is waiting to. A pointer held still outside
    /// a window sends nothing, and the selection must go on growing all the
    /// same: the host waits this long, then calls [`Self::tick`].
    pub fn drag_scroll_in(&self) -> Option<Duration> {
        self.windows(|windows| windows.drag_scroll_in())
    }
}

/// Returns the buffer and the point's marker of each of the tiled windows
/// IDS that has one.
fn window_points(windows: &Windows, ids: &[WindowId]) -> Vec<(String, u64)> {
    ids.iter()
        .filter_map(|id| windows.root().window(*id))
        .filter_map(|window| Some((window.buffer_name.clone(), window.point?)))
        .collect()
}
