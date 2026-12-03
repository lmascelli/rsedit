//! The machine a file is on, and what can be done to it there: `Host`, for
//! now only this one, whose operations are in `local.rs` and, for the files
//! the user visits, `disk.rs`; the patterns of ignore files are read in
//! `ignore.rs`, and what is done to a process started in `process.rs`;
//! another machine is reached through its agent, in `remote/`. A
//! primitive that touches the user's files asks `EditorState::host_of` which
//! host a name is on, and acts through what it answers; nothing here knows
//! the editor.
//!
//! Design: `doc/architettura-editor.typ, <smistamento>`.
pub mod disk;
pub mod ignore;
pub mod local;
pub mod process;
// Only the tests open a connection yet. The expectation fails, and is taken
// away, when the editor does.
#[cfg_attr(not(test), expect(dead_code))]
pub mod remote;

use crate::buffer::{Eol, FileStamp, coding::Coding};
pub(crate) use disk::{Stat, WriteFailure};
pub(crate) use local::{Refusal, Rules, Walked};
use std::sync::Arc;

/// The machine a file is on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Host {
    /// The one the editor runs on.
    Local,
}

impl Host {
    /// Whether something is at PATH, a broken symbolic link included.
    pub(crate) fn exists(&self, path: &str) -> bool {
        match self {
            Host::Local => local::exists(path),
        }
    }

    /// Whether PATH is there and, when it is a symbolic link, so is what it
    /// points to.
    pub(crate) fn resolves(&self, path: &str) -> bool {
        match self {
            Host::Local => local::resolves(path),
        }
    }

    /// Whether PATH is a directory, or a symbolic link to one.
    pub(crate) fn is_dir(&self, path: &str) -> bool {
        match self {
            Host::Local => local::is_dir(path),
        }
    }

    /// How many entries the directory PATH holds.
    pub(crate) fn entry_count(&self, path: &str) -> std::io::Result<usize> {
        match self {
            Host::Local => local::entry_count(path),
        }
    }

    /// Deletes what is at PATH; a full directory only when RECURSIVE.
    pub(crate) fn delete(&self, path: &str, recursive: bool) -> std::io::Result<()> {
        match self {
            Host::Local => local::delete(path, recursive),
        }
    }

    /// Renames FROM to TO, never over something that is there.
    pub(crate) fn rename(&self, from: &str, to: &str) -> Result<(), Refusal> {
        match self {
            Host::Local => local::rename(from, to),
        }
    }

    /// Copies FROM to TO, never over something that is there; a directory
    /// only when RECURSIVE.
    pub(crate) fn copy(&self, from: &str, to: &str, recursive: bool) -> Result<(), Refusal> {
        match self {
            Host::Local => local::copy(from, to, recursive),
        }
    }

    /// The files under ROOT, as `local::walk_files` collects them.
    pub(crate) fn walk_files(
        &self,
        root: &str,
        prune: &std::collections::HashSet<String>,
        suffixes: &[String],
        limit: usize,
        keep_going: &dyn Fn() -> bool,
    ) -> (Vec<String>, bool) {
        match self {
            Host::Local => local::walk_files(
                std::path::Path::new(root),
                prune,
                suffixes,
                limit,
                keep_going,
            ),
        }
    }

    /// The files under ROOT that RULES keep, and how the walk ended, as
    /// `local::walk` finds them.
    pub(crate) fn index(
        &self,
        root: &str,
        rules: &Rules,
        keep_going: &dyn Fn() -> bool,
        show: &mut dyn FnMut(&[Arc<str>]),
    ) -> (Vec<Arc<str>>, Walked) {
        match self {
            Host::Local => local::walk(std::path::Path::new(root), rules, keep_going, show),
        }
    }

    /// Whether something is at PATH, a broken symbolic link included: what a
    /// climb asks of each directory.
    pub(crate) fn holds(&self, path: &std::path::Path) -> bool {
        match self {
            Host::Local => local::holds(path),
        }
    }

    /// The contents of the file at PATH, decoded.
    pub(crate) fn read_to_string(&self, path: &str) -> std::io::Result<String> {
        match self {
            Host::Local => local::read_to_string(path),
        }
    }

    /// The text of the file at PATH to search, as `local::file_text` reads
    /// it; `None` for one that cannot be read or looks binary.
    pub(crate) fn file_text(&self, path: &str) -> Option<String> {
        match self {
            Host::Local => local::file_text(std::path::Path::new(path)),
        }
    }

    /// What is at PATH, as `disk::stat` finds it.
    pub(crate) fn stat(&self, path: &str) -> std::io::Result<Option<Stat>> {
        match self {
            Host::Local => disk::stat(path),
        }
    }

    /// The stamp of the file at PATH, `None` when there is none.
    pub(crate) fn try_stamp(&self, path: &str) -> std::io::Result<Option<FileStamp>> {
        match self {
            Host::Local => disk::try_stamp(path),
        }
    }

    /// The bytes of the file at PATH and its stamp, as
    /// `disk::read_stable_bytes` reads them.
    pub(crate) fn read_stable_bytes(&self, path: &str) -> std::io::Result<(Vec<u8>, FileStamp)> {
        match self {
            Host::Local => disk::read_stable_bytes(path),
        }
    }

    /// The file at PATH as text, its coding, how its lines end and its stamp:
    /// the bytes read there, decoded here.
    pub(crate) fn read_stable(
        &self,
        path: &str,
    ) -> std::io::Result<(String, Coding, Eol, FileStamp)> {
        let (bytes, stamp) = self.read_stable_bytes(path)?;
        let (text, coding, eol) = crate::buffer::coding::decode(&bytes);
        Ok((text, coding, eol, stamp))
    }

    /// Writes CONTENTS over the file at PATH, as `disk::write_checked` does,
    /// if its stamp is still EXPECTED.
    pub(crate) fn write_checked(
        &self,
        path: &str,
        contents: &[u8],
        expected: Option<FileStamp>,
    ) -> Result<FileStamp, WriteFailure> {
        match self {
            Host::Local => disk::write_checked(path, contents, expected),
        }
    }

    /// The names in DIRECTORY, as `local::directory_entries_ordered` lists
    /// them.
    pub(crate) fn list_dir(
        &self,
        directory: &str,
        dirs_first: bool,
    ) -> std::io::Result<Vec<String>> {
        match self {
            Host::Local => local::directory_entries_ordered(directory, dirs_first),
        }
    }

    /// The paths PREFIX, read in BASE, can be completed to, as
    /// `local::file_completions` finds them.
    pub(crate) fn file_completions(&self, prefix: &str, base: &str) -> Vec<String> {
        match self {
            Host::Local => local::file_completions(prefix, base),
        }
    }
}
