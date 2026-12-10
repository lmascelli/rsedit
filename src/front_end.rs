//! What a front end is to the editor it draws, whichever [`Backend`] that
//! editor is reached through: what it can draw, the frame's first size, what
//! wakes its loop; and the calls that start the editor on it, in the order
//! the editor needs them.
//!
//! Design: `doc/architettura-editor.typ, <front-end>`.
use crate::backend::Backend;
use rsedit_core::Capabilities;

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
