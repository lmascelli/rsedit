//! The Lisp call stack, one per thread: the frames the evaluator pushes on
//! the way into a call and pops on the way out, kept after an uncaught error
//! for its backtrace.
//!
//! Per thread because a call stack is a thread's: a job's step, on a worker,
//! must not see the command's frames, nor leave its own in the command's
//! backtrace. And so taken without a lock: every call pushes and pops, and
//! that was a write of the runtime's lock each time.
//!
//! A thread holds the stack of one editor, the last that evaluated on it: an
//! editor of its own, by an id every clone shares, starts it again from
//! empty. Two editors evaluating in turn on one thread, as no front end does,
//! would lose each other's backtrace.
//!
//! Design: `doc/architettura-editor.typ, <compartimenti>`.
use std::cell::RefCell;
use std::sync::atomic::{AtomicU64, Ordering};

/// The next editor's id. 0 is no editor's: the stack a thread starts with.
static NEXT_EDITOR: AtomicU64 = AtomicU64::new(1);

/// How many frames' strings an empty stack keeps for the next calls: a deep
/// recursion is not to keep its own for the rest of the thread.
const KEPT: usize = 256;

/// Returns an id no other editor has.
pub(crate) fn new_editor() -> u64 {
    NEXT_EDITOR.fetch_add(1, Ordering::Relaxed)
}

/// The frames of one editor on this thread. `frames[..depth]` is the stack,
/// outermost first; the strings past it are kept to be written over, so that
/// a call allocates only when it goes deeper than any before it.
struct CallStack {
    editor: u64,
    frames: Vec<String>,
    depth: usize,
}

thread_local! {
    static STACK: RefCell<CallStack> = const {
        RefCell::new(CallStack { editor: 0, frames: Vec::new(), depth: 0 })
    };
}

/// Runs F on this thread's stack of EDITOR, emptied first if the thread held
/// another editor's.
fn with<R>(editor: u64, f: impl FnOnce(&mut CallStack) -> R) -> R {
    STACK.with_borrow_mut(|stack| {
        if stack.editor != editor {
            stack.editor = editor;
            stack.depth = 0;
        }
        f(stack)
    })
}

/// Pushes FRAME onto EDITOR's stack on this thread.
pub(crate) fn push(editor: u64, frame: &str) {
    with(editor, |stack| {
        match stack.frames.get_mut(stack.depth) {
            Some(slot) => {
                slot.clear();
                slot.push_str(frame);
            }
            None => stack.frames.push(frame.to_owned()),
        }
        stack.depth += 1;
    });
}

/// Pops the innermost frame, if there is one.
pub(crate) fn pop(editor: u64) {
    with(editor, |stack| stack.depth = stack.depth.saturating_sub(1));
}

/// Returns how many frames the stack holds.
pub(crate) fn depth(editor: u64) -> usize {
    with(editor, |stack| stack.depth)
}

/// Drops the frames beyond the first DEPTH.
pub(crate) fn truncate(editor: u64, depth: usize) {
    with(editor, |stack| stack.depth = stack.depth.min(depth));
}

/// Returns the stack, innermost frame first.
pub(crate) fn backtrace(editor: u64) -> Vec<String> {
    with(editor, |stack| {
        stack.frames[..stack.depth].iter().rev().cloned().collect()
    })
}

/// Empties the stack.
pub(crate) fn clear(editor: u64) {
    with(editor, |stack| {
        stack.depth = 0;
        stack.frames.truncate(KEPT);
    });
}
