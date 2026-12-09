//! What the file a buffer is visiting looked like when the editor last read
//! or wrote it: a stamp of its modification time and length, taken with one
//! `stat` and compared for difference. The file watcher compares them. The
//! `stat` itself, and reading and writing the file, are `host/disk.rs`'s.
//!
//! Design: `doc/architettura-editor.typ, <file-su-disco>`.
use crate::wire::FileTime;

/// A file's modification time and length, as of some moment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileStamp {
    /// To the nanosecond the file's own system gave, and not as this
    /// system's clock would round it: a stamp read on another machine goes
    /// back to it unchanged, to be compared there (see [`FileTime`]).
    ///
    /// `None` when the platform or filesystem would not say, in which case the
    /// length is the whole of what there is to compare. Rare, and better than
    /// refusing to watch the file at all.
    pub modified: Option<FileTime>,
    pub len: u64,
}

/// What a check of the file found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OnDisk {
    /// The same file the editor last read or wrote.
    Unchanged,
    /// Something else wrote it.
    Changed,
    /// It is no longer there.
    Gone,
    /// Nothing was ever recorded, so there is nothing to compare against.
    ///
    /// Not the same as `Changed`: a buffer that was never stamped has not been
    /// seen to differ from anything, and treating "I do not know" as "it
    /// changed" would revert a buffer on the strength of never having looked.
    Unknown,
}

/// Returns what RECORDED, the stamp kept, and FOUND, the stamp on disk now,
/// say about the file.
///
/// A function of two values rather than a method that reads the filesystem,
/// so the decision can be tested against every combination -- including the
/// ones that are awkward to arrange on a real disk, like a timestamp that went
/// backwards.
pub fn compare(recorded: Option<FileStamp>, found: Option<FileStamp>) -> OnDisk {
    match (recorded, found) {
        (None, _) => OnDisk::Unknown,
        (Some(_), None) => OnDisk::Gone,
        (Some(recorded), Some(found)) => {
            if recorded == found {
                OnDisk::Unchanged
            } else {
                OnDisk::Changed
            }
        }
    }
}

// Typed buffer attachments, shared with rendering without depending on EditorState.
pub(crate) const IO_ERROR: &str = "file-io:error";
pub(crate) const IO_MARK: &str = "file-io:pending";
#[derive(Clone)]
pub(crate) struct IoMark {
    pub id: u64,
    pub label: String,
    pub slow: bool,
}
