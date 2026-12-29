//! One frame, captured for a front end to draw: owned data, taken under the
//! editor's locks and drawn without them.
//!
//! Design: `doc/architettura-editor.typ, <snapshot>`.
use super::{RenderableWindowView, Separator, TabBar, Theme, WindowId};

/// Everything a front end needs to draw one frame, owned outright: no lock,
/// no `Arc` into the editor's state and no borrow, so it can be drawn on
/// another thread, kept to compare with the next, or asserted on in a test.
///
/// Something new to draw is a field here, filled in by
/// [`EditorState::snapshot`], and never a lock the renderer takes. `Default`
/// is an empty frame, for the tests that care about a field or two.
///
/// [`EditorState::snapshot`]: crate::EditorState::snapshot
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FrameSnapshot {
    /// The tiled windows, in layout order, then the floating ones in the
    /// order they are drawn, then the question whose answers are buttons, if
    /// one is up: later entries paint over earlier ones.
    pub views: Vec<RenderableWindowView>,

    /// The rules between windows side by side, in the order they are drawn.
    pub separators: Vec<Separator>,

    /// The echo area's text, or empty when there is nothing to show.
    pub echo_message: String,

    /// What the editor is part-way through reading -- a key sequence begun, a
    /// prefix argument being built -- or empty when it is waiting for nothing.
    pub pending_input: String,

    /// What a transient keymap is offering or asking, or empty when none is
    /// installed. Shown in place of [`Self::echo_message`]: they share the
    /// echo area, and this is what the editor is waiting on. A question drawn
    /// as the last of [`Self::views`] leaves the echo area to the message.
    pub prompt: String,

    /// The rows of the echo area, top to bottom, as the front end draws them
    /// at the bottom of the frame: the lines of [`Self::prompt`] when there
    /// is one with no window of its own, else those of what `prefix-hint-function` said of the keys
    /// being typed, else those of [`Self::echo_message`], as many as
    /// `max-echo-area-height` lets them take, cut by
    /// `echo_rows`. The windows were composed in the rows
    /// above them. One empty row when there is nothing to say.
    pub echo_area: Vec<String>,

    /// How each face is drawn, as the theme stood at capture time.
    pub theme: std::sync::Arc<Theme>,

    /// The window with focus at capture time, on screen or not.
    pub focused_window_id: WindowId,

    /// The size the frame was composed for: a renderer that finds the
    /// terminal resized since knows the frame is stale.
    pub width: usize,
    pub height: usize,

    /// Whether colouring is still being worked out, so that this frame will
    /// be superseded with nothing typed. The renderer asks
    /// [`EditorState::next_redraw_in`] how long it may sleep.
    ///
    /// [`EditorState::next_redraw_in`]: crate::EditorState::next_redraw_in
    pub colouring_pending: bool,

    /// Text the editor owes to the system clipboard, or `None`. Taken from
    /// the editor by the capture, so it is on one frame only; a renderer
    /// with no clipboard to offer ignores it.
    pub clipboard: Option<String>,

    /// The labels of the menu bar's menus, in order, while `menu-bar-mode` is
    /// on; empty when it is off. They are the editor's menus, then those of
    /// the major mode of the buffer the bar is for, then those of its minor
    /// modes, then the menus kept for the end, such as Help: a label that
    /// [`is_menu_separator`](super::is_menu_separator) stands for the line
    /// between two of those groups. Where and how the bar is drawn is the
    /// front end's: what each menu holds it asks
    /// [`EditorState::menu_bar`](crate::EditorState::menu_bar) when one
    /// opens, whose entry at an index is the one labelled at that index.
    pub menu_bar: Vec<String>,

    /// A menu the editor asks the front end to open -- after a right click,
    /// or `menu-bar-open` -- or `None`. Taken from the editor by the capture,
    /// as [`Self::clipboard`] is, so it is on one frame only.
    pub menu: Option<super::MenuRequest>,

    /// Whether the editor asks the front end to maximize its window, or to
    /// give it back its size when it is: `toggle-frame-maximized`. Taken from
    /// the editor by the capture, as [`Self::clipboard`] is, so it is on one
    /// frame only; asked only of a front end that declared
    /// [`Capabilities::maximize`](super::Capabilities::maximize).
    pub toggle_maximized: bool,

    /// Whether the editor asks the front end to fill the screen with its
    /// window, or to give it back its size when it does:
    /// `toggle-frame-fullscreen`. On one frame only, as
    /// [`Self::toggle_maximized`], and asked only of a front end that declared
    /// [`Capabilities::fullscreen`](super::Capabilities::fullscreen).
    pub toggle_fullscreen: bool,

    /// The tab bar, every tab with its label, or `None` when `tab-bar-show`
    /// hides it. It takes no row of the frame: the front end gives it a row
    /// or a panel above, and draws it as it likes.
    pub tab_bar: Option<TabBar>,
}

impl FrameSnapshot {
    /// Returns the view that had focus, if it is on screen.
    pub fn focused_view(&self) -> Option<&RenderableWindowView> {
        self.views.iter().find(|v| v.is_focused)
    }

    /// Returns how many rows at the bottom of the frame are the echo area's:
    /// one for each of [`Self::echo_area`], and one at least, which a frame
    /// built by hand, with none, has all the same.
    pub fn echo_height(&self) -> usize {
        self.echo_area.len().max(1)
    }

    /// Returns the row of the frame the echo area starts on.
    pub fn echo_top(&self) -> usize {
        self.height.saturating_sub(self.echo_height())
    }
}
