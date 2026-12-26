//! The machine code of the kernels, the functions of `defkernel`, kept on the
//! disk from one run to the next: which directory it is in, what may be read
//! there, and how much of it stays. Compiling a kernel, and telling whether a
//! code is that kernel's and whole, is Risp's.
//!
//! What is read here is run, so it must be the user's own. Whatever goes wrong
//! is said in the log, once, and the kernel is compiled again: no command sees
//! it.
//!
//! Design: `doc/architettura-editor.typ, <kernel-compilati>`.
use super::*;
use crate::host::disk::{remove, write_private};
use crate::paths::{AppDir, DirError, app_dir_path, expand_path_from_start};
#[cfg(unix)]
use crate::paths::{TO_WRITE, ensure_private_dir, why_not_private};
use std::io::{ErrorKind, Read};
use std::path::Path;

/// The folder of the code in the cache directory: where it is unless
/// [`KERNEL_CACHE_DIRECTORY`] says otherwise.
const FOLDER: &str = "kernels";

/// What the name of a file ends with, after the key Risp gives its kernels.
const EXTENSION: &str = "kernel";

/// The longest file read, in bytes. The code of a kernel takes a few thousand.
const LONGEST: u64 = 16 << 20;

/// How many files there may be, and how many of them, the last written, are
/// left when there are more: a kernel that is changed, or an editor that is
/// updated, leaves behind files that nothing asks for again.
pub(crate) const MOST_FILES: usize = 512;
pub(crate) const FILES_LEFT: usize = 256;

impl<B: BufferTrait> EditorState<B> {
    /// Returns the machine code kept under KEY, or `None`: there is none, or it
    /// may not be read. ROOT is the root environment, for the settings.
    pub(super) fn read_kernel(&self, root: &Env<Self>, key: &str) -> Option<Vec<u8>> {
        let read = match directory(root, false) {
            Ok(directory) => read(&file(&directory, key)),
            Err(DirError::NotFound(_)) => Ok(None),
            Err(why) => Err(why.to_string()),
        };
        read.unwrap_or_else(|why| {
            self.log_kernel_failure(why);
            None
        })
    }

    /// Keeps CODE, the machine code of a kernel, under KEY, and takes away the
    /// oldest files when there are too many. ROOT is the root environment, for
    /// the settings.
    pub(super) fn keep_kernel(&self, root: &Env<Self>, key: &str, code: &[u8]) {
        let kept = directory(root, true)
            .map_err(|why| why.to_string())
            .and_then(|directory| {
                write_private(&file(&directory, key), code)
                    .and_then(|()| take_away_the_oldest(&directory))
                    // Without the name of the file: what stops one stops all.
                    .map_err(|why| format!("in {}: {why}", directory.display()))
            });
        if let Err(why) = kept {
            self.log_kernel_failure(why);
        }
    }

    /// Writes in the log WHY the code of a kernel was not read or not kept,
    /// unless it has said so before: the reason is most often the same for all
    /// of them.
    fn log_kernel_failure(&self, why: String) {
        let message = format!("[WARNING] Keeping compiled kernels: {why}");
        let new = self
            .kernel_failures
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(why);
        if new {
            self.log_diagnostic(&message);
        }
    }
}

/// Returns the directory of the code, made when it is missing and CREATE is
/// set: the one ROOT's [`KERNEL_CACHE_DIRECTORY`] names, or [`FOLDER`] in the
/// cache directory. On Unix only the user can write in it, or it is an error;
/// on Windows a directory of the user's is as private as Windows makes it.
fn directory<B: BufferTrait>(
    root: &Env<EditorState<B>>,
    create: bool,
) -> Result<PathBuf, DirError> {
    let path = match root.get_variable(KERNEL_CACHE_DIRECTORY) {
        Some(ELispExp::String(path)) if !path.is_empty() => {
            PathBuf::from(expand_path_from_start(&path))
        }
        _ => app_dir_path(AppDir::Cache)?.join(FOLDER),
    };
    #[cfg(unix)]
    {
        ensure_private_dir(path, create, TO_WRITE)
    }
    #[cfg(not(unix))]
    {
        crate::paths::ensure_dir(path, create)
    }
}

/// Returns the file in DIRECTORY of the code kept under KEY.
fn file(directory: &Path, key: &str) -> PathBuf {
    directory.join(format!("{key}.{EXTENSION}"))
}

/// Returns the bytes of the file at PATH, `None` when there is none, or why
/// they may not be read: it is not a file, or not the user's alone, or longer
/// than [`LONGEST`].
fn read(path: &Path) -> Result<Option<Vec<u8>>, String> {
    let refused = |why: &str| Err(format!("{}: {why}", path.display()));
    // Before it is opened, since a pipe would wait for who writes in it; and
    // without following a link, which the file opened no longer tells.
    match std::fs::symlink_metadata(path) {
        Ok(metadata) if !metadata.is_file() => return refused("it is not a regular file"),
        Err(why) if why.kind() == ErrorKind::NotFound => return Ok(None),
        _ => {}
    }
    let mut bytes = Vec::new();
    let read = std::fs::File::open(path).and_then(|file| {
        #[cfg(unix)]
        if let Some(why) = why_not_private(&file.metadata()?, TO_WRITE) {
            return Err(std::io::Error::other(why));
        }
        file.take(LONGEST + 1).read_to_end(&mut bytes)
    });
    match read {
        Err(why) => refused(&why.to_string()),
        Ok(_) if bytes.len() as u64 > LONGEST => refused("it is too long"),
        Ok(_) => Ok(Some(bytes)),
    }
}

/// Removes the files of DIRECTORY written before the others, once there are
/// more than [`MOST_FILES`], until [`FILES_LEFT`] are left. Only those whose
/// name is a key of Risp's: the directory may be one that the user keeps other
/// things in.
fn take_away_the_oldest(directory: &Path) -> std::io::Result<()> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(directory)? {
        let entry = entry?;
        if is_ours(&entry.path()) {
            files.push(entry);
        }
    }
    if files.len() <= MOST_FILES {
        return Ok(());
    }
    let mut files: Vec<_> = files
        .iter()
        // One that another editor has just taken away has no time.
        .map(|entry| {
            (
                entry.metadata().and_then(|it| it.modified()).ok(),
                entry.path(),
            )
        })
        .collect();
    files.sort();
    let too_many = files.len() - FILES_LEFT;
    files[..too_many]
        .iter()
        .try_for_each(|(_, path)| remove(path))
}

/// Returns whether PATH is named as [`file`] names one: sixteen digits, in
/// hexadecimal, and the extension.
fn is_ours(path: &Path) -> bool {
    let key = path.file_stem().and_then(|stem| stem.to_str());
    path.extension().is_some_and(|it| it == EXTENSION)
        && key.is_some_and(|key| key.len() == 16 && key.bytes().all(|b| b.is_ascii_hexdigit()))
}
