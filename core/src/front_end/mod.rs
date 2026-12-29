//! What a front end is to the editor it draws, whichever [`Backend`] that
//! editor is reached through: what it can draw, the frame's first size, what
//! wakes its loop, what it can do when the editor asks; and the calls that
//! start the editor on it, in the order the editor needs them.
//!
//! Design: `doc/architettura-editor.typ, <front-end>`.
mod backend;

pub use backend::{Backend, Local};

use crate::ui::{Capabilities, FrameSnapshot};

/// A front end: what draws the editor's frames and hands it the user's
/// events, the terminal's loop or the window. What the editor asks of it is
/// what this trait says; what it asks of the editor is [`Backend`].
///
/// The trait grows only with methods that have a default, which is what a
/// front end that says nothing about the matter does: a front end written
/// before a method is added keeps working, and keeps being treated as it
/// was.
pub trait FrontEnd {
    /// Returns what this front end can draw. By default nothing beyond a
    /// grid of cells of one size, each a character.
    fn capabilities(&self) -> Capabilities {
        Capabilities::default()
    }

    /// Returns the frame's first size, in cells: what the editor composes
    /// for until the front end resizes it.
    fn first_size(&self) -> (usize, usize);

    /// Returns what wakes this front end's loop when the editor changes
    /// something the loop is not waiting for: a job's colour, a process's
    /// output. Called from the editor's threads.
    fn waker(&self) -> Box<dyn Fn() + Send + Sync + 'static>;

    /// Maximizes this front end's window, or gives it back the size it had
    /// when it is maximized: `toggle-frame-maximized`. By default nothing, as
    /// in a front end that has no window of its own; one that does it says so
    /// with [`Capabilities::maximize`], or it is never asked.
    fn toggle_maximized(&self) {}

    /// Fills the screen with this front end's window, or gives it back the
    /// size it had when it does: `toggle-frame-fullscreen`. By default
    /// nothing, as [`Self::toggle_maximized`]; one that does it says so with
    /// [`Capabilities::fullscreen`].
    fn toggle_fullscreen(&self) {}

    /// Does what FRAME asks of the front end once, each thing with its own
    /// method here. The loop calls it with every snapshot it takes, one time
    /// each. The clipboard's text and a menu to open stay the loop's, which
    /// draws them with the rest.
    fn carry_out(&self, frame: &FrameSnapshot) {
        if frame.toggle_maximized {
            self.toggle_maximized();
        }
        if frame.toggle_fullscreen {
            self.toggle_fullscreen();
        }
    }

    /// Starts CORE on this front end, before its first snapshot: tells it
    /// what the front end can draw, since the first frame is composed for
    /// that, then gives the frame its first size, which attaches a session's
    /// client, then hands it the waker.
    fn start(&self, core: &impl Backend) {
        core.declare(self.capabilities());
        let (width, height) = self.first_size();
        core.first_size(width, height);
        core.on_background_change(self.waker());
    }
}
