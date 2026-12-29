//! What a front end can draw, which the editor composes its frames for:
//! declared by the front end when it starts, kept by the editor, and, for a
//! session, what every client attached can draw. Today text in cells of
//! another size, a buffer's text scale; and, though nothing is composed for
//! it, a window of its own to maximize and to fill the screen with.
//!
//! Design: `doc/architettura-editor.typ, <capacita>`.

/// What a front end can draw beyond a grid of cells of one size, each a
/// character: declared once, when the front end starts on the editor, and
/// read by the editor whenever it composes a frame.
///
/// Every capability is off in [`Default`], which is what a front end that
/// declares nothing is. A new capability is a new field, off by default, so
/// that a front end written before it is composed for as it was; the struct
/// is `non_exhaustive` so that one outside this crate starts from
/// [`Capabilities::default`].
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Capabilities {
    /// Whether it draws a window's text in cells larger or smaller than the
    /// frame's, as large as the view's `scale` says: what lets a buffer's
    /// text scale, `C-x C-+`, be seen. Off, every window is composed in the
    /// frame's cells, whatever its buffer's scale.
    pub scaled_text: bool,
    /// Whether it has a window it can maximize and give back its size when a
    /// frame asks, [`FrameSnapshot::toggle_maximized`]. Off, no frame asks:
    /// `toggle-frame-maximized` says that it cannot.
    ///
    /// [`FrameSnapshot::toggle_maximized`]: crate::FrameSnapshot::toggle_maximized
    pub maximize: bool,
    /// Whether it has a window that can fill the screen, and be given back its
    /// size, when a frame asks, [`FrameSnapshot::toggle_fullscreen`]. Off, no
    /// frame asks: `toggle-frame-fullscreen` says that it cannot.
    ///
    /// [`FrameSnapshot::toggle_fullscreen`]: crate::FrameSnapshot::toggle_fullscreen
    pub fullscreen: bool,
}

impl Capabilities {
    /// Returns what both these and OTHER can draw: what a session composes
    /// for while two front ends are attached to it, which draw the same
    /// frames.
    pub fn common(self, other: Capabilities) -> Capabilities {
        Capabilities {
            scaled_text: self.scaled_text && other.scaled_text,
            maximize: self.maximize && other.maximize,
            fullscreen: self.fullscreen && other.fullscreen,
        }
    }

    /// Returns these, with text drawn at any scale when SCALED_TEXT: how a
    /// front end outside this crate, which cannot write the struct, says it.
    pub fn with_scaled_text(self, scaled_text: bool) -> Capabilities {
        Capabilities {
            scaled_text,
            ..self
        }
    }

    /// Returns these, with a window to maximize when MAXIMIZE.
    pub fn with_maximize(self, maximize: bool) -> Capabilities {
        Capabilities { maximize, ..self }
    }

    /// Returns these, with a window that can fill the screen when FULLSCREEN.
    pub fn with_fullscreen(self, fullscreen: bool) -> Capabilities {
        Capabilities { fullscreen, ..self }
    }
}
