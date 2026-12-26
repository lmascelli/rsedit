//! The disk of this machine, for the files the user visits: one `stat` for a
//! file's stamp, reading its bytes, writing it whole or not at all, and
//! removing the editor's recovery copies. What the bytes say is
//! `buffer/coding.rs`'s to decide, and what a stamp is, `buffer/disk.rs`'s.
//!
//! Design: `doc/architettura-editor.typ, <file-su-disco>`.
use crate::buffer::FileStamp;
use crate::buffer::io_status::is_missing;
use crate::wire::FileTime;
use std::fs::{File, Metadata, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

/// What one `stat` finds at a path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Stat {
    pub stamp: FileStamp,
    /// A directory, or a symbolic link to one.
    pub is_dir: bool,
}

/// Returns what is at PATH, following a symbolic link, or `None` when nothing
/// is. Only NotFound means absent. Network and permission errors stay errors.
pub(crate) fn stat(path: impl AsRef<Path>) -> std::io::Result<Option<Stat>> {
    match std::fs::metadata(path) {
        Ok(metadata) => Ok(Some(Stat {
            stamp: stamp_from(&metadata),
            is_dir: metadata.is_dir(),
        })),
        Err(why) if is_missing(&why) => Ok(None),
        Err(why) => Err(why),
    }
}

/// Returns the stamp of the file at PATH, `None` when there is none. Only
/// NotFound means absent. Network and permission errors stay errors.
pub(crate) fn try_stamp(path: impl AsRef<Path>) -> std::io::Result<Option<FileStamp>> {
    Ok(stat(path)?.map(|found| found.stamp))
}

/// Returns the bytes of the file at PATH, for `coding::decode` to make text of.
pub(crate) fn read(path: impl AsRef<Path>) -> std::io::Result<Vec<u8>> {
    std::fs::read(path)
}

/// Opens the file at PATH to be read, and returns it with its stamp, taken
/// from the file opened: a rename over PATH after this changes neither.
pub(crate) fn open(path: impl AsRef<Path>) -> std::io::Result<(File, FileStamp)> {
    let file = File::open(path)?;
    let stamp = stamp_of(&file)?;
    Ok((file, stamp))
}

/// Returns the stamp of FILE, an open file.
pub(crate) fn stamp_of(file: &File) -> std::io::Result<FileStamp> {
    Ok(stamp_from(&file.metadata()?))
}

/// Returns the stamp METADATA describes.
fn stamp_from(metadata: &Metadata) -> FileStamp {
    FileStamp {
        modified: metadata.modified().ok().map(FileTime::from),
        len: metadata.len(),
    }
}

/// Removes the file at PATH. One that is already gone is not an error: what
/// was asked for is so.
pub(crate) fn remove(path: impl AsRef<Path>) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Err(why) if is_missing(&why) => Ok(()),
        result => result,
    }
}

/// Reads the bytes of the file at PATH, and its stamp, to be decoded by the
/// caller. A snapshot is adopted only when its stamp stayed stable across the
/// read.
pub(crate) fn read_stable_bytes(path: &str) -> std::io::Result<(Vec<u8>, FileStamp)> {
    let before = try_stamp(path)?;
    let bytes = read(path)?;
    let after = try_stamp(path)?;
    match (before, after) {
        (Some(before), Some(after)) if before == after => Ok((bytes, after)),
        _ => Err(std::io::Error::new(
            std::io::ErrorKind::WouldBlock,
            "file changed while being read; try again",
        )),
    }
}

/// Writes CONTENTS to the file at PATH so that what is there afterwards is the
/// old file or the new one, never one cut short: a write that stops halfway --
/// a full disk, the editor killed, the power gone -- leaves the old file.
///
/// The new text goes into a file of its own beside the old one, which is
/// given the old one's permissions, flushed to the disk, and then renamed
/// over it, a step the system does whole. Where a rename would change what
/// the file is, it is written in place instead, as `std::fs::write` does:
///
/// - through a symbolic link, the file it names is written, and the link
///   stays a link;
/// - a file with other names (hard links) is written in place, or the other
///   names would keep the old text;
/// - so is one owned by another user or group, which a new file would not be;
/// - and so is one in a directory the editor may not write in, where no new
///   file can be made beside it.
pub fn write_atomically(path: impl AsRef<Path>, contents: &[u8]) -> std::io::Result<()> {
    write_with_check(path.as_ref(), contents, &mut || Ok(()))
}

/// A changed file needs confirmation; an uncertain write must retain both
/// the modified flag and its recovery copy.
#[derive(Debug)]
pub(crate) enum WriteFailure {
    Conflict(Option<FileStamp>),
    Io(std::io::Error),
    Uncertain(String),
}

#[derive(Debug)]
struct Changed(Option<FileStamp>);
impl std::fmt::Display for Changed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "file changed since it was read")
    }
}
impl std::error::Error for Changed {}

pub(crate) fn write_checked(
    path: impl AsRef<Path>,
    contents: &[u8],
    expected: Option<FileStamp>,
) -> Result<FileStamp, WriteFailure> {
    let path = path.as_ref();
    let check = &mut || {
        let found = try_stamp(path)?;
        if found != expected {
            Err(std::io::Error::new(
                ErrorKind::AlreadyExists,
                Changed(found),
            ))
        } else {
            Ok(())
        }
    };
    if let Err(why) = check().and_then(|()| write_with_check(path, contents, check)) {
        return Err(
            match why
                .get_ref()
                .and_then(|inner| inner.downcast_ref::<Changed>())
            {
                Some(Changed(found)) => WriteFailure::Conflict(*found),
                None => WriteFailure::Io(why),
            },
        );
    }
    match try_stamp(path) {
        Ok(Some(stamp)) if stamp.len == contents.len() as u64 => Ok(stamp),
        Ok(_) => Err(WriteFailure::Uncertain(
            "write returned, but the file cannot be verified".into(),
        )),
        Err(why) => Err(WriteFailure::Uncertain(format!(
            "write returned, but verification failed: {why}"
        ))),
    }
}

fn write_with_check(
    path: &Path,
    contents: &[u8],
    check: &mut impl FnMut() -> std::io::Result<()>,
) -> std::io::Result<()> {
    let target = match std::fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() => match std::fs::canonicalize(path) {
            Ok(target) => target,
            // A link to nothing yet: writing through it makes the file.
            Err(why) if is_missing(&why) => {
                check()?;
                return std::fs::write(path, contents);
            }
            Err(why) => return Err(why),
        },
        Ok(_) => path.to_path_buf(),
        Err(why) if is_missing(&why) => path.to_path_buf(),
        Err(why) => return Err(why),
    };
    let existing = match std::fs::metadata(&target) {
        Ok(metadata) => Some(metadata),
        Err(why) if is_missing(&why) => None,
        Err(why) => return Err(why),
    };
    if existing.as_ref().is_some_and(has_other_names) {
        check()?;
        return std::fs::write(&target, contents);
    }
    let directory = match target.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        _ => PathBuf::from("."),
    };
    let (temporary, file) = match create_beside(&directory, &target, false) {
        Ok(created) => created,
        Err(why) if why.kind() == ErrorKind::PermissionDenied => {
            check()?;
            return std::fs::write(&target, contents);
        }
        Err(why) => return Err(why),
    };
    if let Some(existing) = &existing
        && !same_owner(existing, &file)
    {
        drop(file);
        let _ = std::fs::remove_file(&temporary);
        check()?;
        return std::fs::write(&target, contents);
    }
    let written = fill(file, contents, existing.as_ref()).and_then(|()| {
        check()?;
        std::fs::rename(&temporary, &target)
    });
    if written.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    written?;
    sync_directory(&directory);
    Ok(())
}

/// Writes CONTENTS to the file at PATH, which becomes this user's alone,
/// `0600`, whatever was there: for what the editor can make again, such as the
/// code of a kernel. Whoever opens it finds the old file or the new one, as
/// with [`write_atomically`], but nothing waits for the disk: after a power cut
/// the file may be cut short, and its reader must be able to tell.
pub(crate) fn write_private(path: &Path, contents: &[u8]) -> std::io::Result<()> {
    let directory = path.parent().unwrap_or(Path::new("."));
    let (temporary, mut file) = create_beside(directory, path, true)?;
    let written = file.write_all(contents);
    // Closed first: a file still open cannot be renamed over another on
    // Windows.
    drop(file);
    let written = written.and_then(|()| std::fs::rename(&temporary, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    written
}

/// Tells the files [`create_beside`] makes apart within one process.
static NEXT_TEMPORARY: AtomicUsize = AtomicUsize::new(0);

/// Makes a new, empty file in DIRECTORY for the next contents of TARGET, named
/// after it, hidden, and never one that is there already. PRIVATE, only this
/// user can open it, from the moment it is there: one opened by somebody else
/// before its permissions were taken away could still be written.
fn create_beside(
    directory: &Path,
    target: &Path,
    private: bool,
) -> std::io::Result<(PathBuf, File)> {
    let name = target
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    if private {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    // On Windows a file is as private as its directory.
    #[cfg(not(unix))]
    let _ = private;
    loop {
        let number = NEXT_TEMPORARY.fetch_add(1, Ordering::Relaxed);
        let temporary = directory.join(format!(".{name}.{}-{number}.tmp", std::process::id()));
        match options.open(&temporary) {
            Ok(file) => return Ok((temporary, file)),
            Err(why) if why.kind() == ErrorKind::AlreadyExists => continue,
            Err(why) => return Err(why),
        }
    }
}

/// Writes CONTENTS into FILE, gives it the permissions of the file it is to
/// replace, if there is one, and flushes it to the disk. Closed before it
/// returns: a file still open cannot be renamed over another on Windows.
fn fill(mut file: File, contents: &[u8], existing: Option<&Metadata>) -> std::io::Result<()> {
    file.write_all(contents)?;
    if let Some(existing) = existing {
        file.set_permissions(existing.permissions())?;
    }
    file.sync_all()
}

/// Answers whether the file METADATA describes has names besides this one.
#[cfg(unix)]
fn has_other_names(metadata: &Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    metadata.nlink() > 1
}

#[cfg(not(unix))]
fn has_other_names(_metadata: &Metadata) -> bool {
    false
}

/// Answers whether the new FILE has the owner and the group of the file
/// EXISTING describes, which it must have to take its place.
#[cfg(unix)]
fn same_owner(existing: &Metadata, file: &File) -> bool {
    use std::os::unix::fs::MetadataExt;
    file.metadata()
        .is_ok_and(|new| new.uid() == existing.uid() && new.gid() == existing.gid())
}

#[cfg(not(unix))]
fn same_owner(_existing: &Metadata, _file: &File) -> bool {
    true
}

/// Flushes DIRECTORY's own entries, so that the rename is on the disk too.
/// Best effort: where a directory cannot be opened, as on Windows, the rename
/// is still done.
fn sync_directory(directory: &Path) {
    #[cfg(unix)]
    if let Ok(handle) = File::open(directory) {
        let _ = handle.sync_all();
    }
    #[cfg(not(unix))]
    let _ = directory;
}
