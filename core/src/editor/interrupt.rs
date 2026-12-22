//! C-g while a command runs: the thread that reads the keys asks, and the
//! command stops at its next step of evaluation, with the error `quit`.
//!
//! Keys are handled on the thread that runs commands, between one command and
//! the next, so a C-g handled there comes after the command it was meant to
//! stop. The front end's reader thread sees it first: it asks here, and if a
//! command is running the key is spent on stopping it, and never reaches the
//! keymaps; with nothing running it goes on as a key, to `keyboard-quit`.
//!
//! The command thread checks at every step, in `consume_fuel`, with one
//! relaxed load, and only a thread inside an entry into the interpreter stops:
//! a job's step on a worker evaluates for the same editor and goes on. The
//! quit holds until the outermost entry closes, so that a handler that catches
//! every error, as `error` does here, cannot carry the command on, while the
//! cleanups of `unwind-protect` run to their end.
//!
//! Design: `doc/architettura-editor.typ, <interruzione>`.
use std::cell::Cell;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

/// No entry into the interpreter is open on the command thread.
const IDLE: u8 = 0;
/// One is: a C-g now stops it.
const BUSY: u8 = 1;
/// One is, and has been asked to stop.
const QUIT: u8 = 2;

/// Whether a command runs, and whether it has been asked to stop: one per
/// editor, shared by every clone and by the front end's readers.
#[derive(Debug, Default)]
pub(crate) struct Interrupt {
    state: AtomicU8,
}

thread_local! {
    /// How many entries into the interpreter are open on this thread: the
    /// outermost marks the editor busy, and closing it ends the quit.
    static OPEN: Cell<u32> = const { Cell::new(0) };
    /// How many cleanups are running on this thread, which a quit lets end.
    static CLEANING: Cell<u32> = const { Cell::new(0) };
}

impl Interrupt {
    /// Opens an entry into the interpreter on this thread, for as long as the
    /// guard it returns lives. The outermost one marks a command running.
    pub(crate) fn enter(self: &Arc<Self>) -> Entry {
        let outermost = OPEN.get() == 0;
        OPEN.set(OPEN.get() + 1);
        if outermost {
            self.state.store(BUSY, Ordering::Relaxed);
        }
        Entry {
            interrupt: self.clone(),
        }
    }

    /// Returns whether this thread is to stop: a quit was asked, the thread is
    /// inside an entry, and no cleanup is running on it. One load when no
    /// quit was asked.
    pub(crate) fn stops_here(&self) -> bool {
        self.state.load(Ordering::Relaxed) == QUIT && OPEN.get() > 0 && CLEANING.get() == 0
    }

    /// Asks the command that runs to stop. Returns whether one runs: if so the
    /// key that asked is spent.
    fn quit(&self) -> bool {
        match self
            .state
            .compare_exchange(BUSY, QUIT, Ordering::Relaxed, Ordering::Relaxed)
        {
            Ok(_) => true,
            Err(state) => state == QUIT,
        }
    }

    /// Returns whether an entry into the interpreter is open on this thread.
    pub(crate) fn in_entry() -> bool {
        OPEN.get() > 0
    }
}

/// Runs CLEANUP to its end, whatever a quit asks: the cleanups of
/// `unwind-protect`, which put back what the command changed.
pub(crate) fn cleaning<R>(cleanup: impl FnOnce() -> R) -> R {
    struct Cleaning;
    impl Drop for Cleaning {
        fn drop(&mut self) {
            CLEANING.set(CLEANING.get() - 1);
        }
    }
    CLEANING.set(CLEANING.get() + 1);
    let _cleaning = Cleaning;
    cleanup()
}

/// An open entry into the interpreter; see [`Interrupt::enter`].
pub(crate) struct Entry {
    interrupt: Arc<Interrupt>,
}

impl Drop for Entry {
    fn drop(&mut self) {
        let open = OPEN.get() - 1;
        OPEN.set(open);
        if open == 0 {
            self.interrupt.state.store(IDLE, Ordering::Relaxed);
        }
    }
}

/// What a front end's key reader holds to stop the command that runs, from
/// its own thread: [`crate::EditorState::quit_handle`].
#[derive(Clone, Debug)]
pub struct QuitHandle(pub(crate) Arc<Interrupt>);

impl QuitHandle {
    /// Asks the command that runs to stop, and answers whether one runs: if
    /// it does, the key that asked is spent on it, and is not handed on as a
    /// key; if not, it is an ordinary C-g.
    pub fn quit(&self) -> bool {
        self.0.quit()
    }
}
