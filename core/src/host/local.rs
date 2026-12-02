//! The disk of this machine, for the user's files: whether a path is there,
//! deleting, renaming and copying, listing a directory and walking a tree,
//! reading a file whole. The one place they are done, with `disk.rs` for the
//! files the user visits; what the editor keeps for itself is in `paths.rs`
//! and its neighbours.
//!
//! Design: `doc/architettura-editor.typ, <smistamento>`.
use crate::paths::{expand_path_in, split_for_completion};
use std::path::Path;

/// Why a rename or a copy did not happen.
#[derive(Debug)]
pub(crate) enum Refusal {
    /// TO is there already, and is not replaced.
    Exists,
    /// FROM is a directory, and the copy was not recursive.
    Directory,
    /// TO is inside FROM, so the copy would never end.
    IntoItself,
    /// The disk said no.
    Failed(std::io::Error),
}

/// Whether something is at PATH, a broken symbolic link included.
pub(crate) fn exists(path: &str) -> bool {
    // `symlink_metadata` rather than `exists`, which follows the link and so
    // calls a dangling symlink absent -- when in fact it is there, and is
    // exactly the kind of thing a file manager is asked to delete.
    std::fs::symlink_metadata(path).is_ok() || Path::new(path).exists()
}

/// Whether PATH is there and, when it is a symbolic link, so is what it
/// points to.
pub(crate) fn resolves(path: &str) -> bool {
    Path::new(path).exists()
}

/// Whether PATH is a directory, or a symbolic link to one.
pub(crate) fn is_dir(path: &str) -> bool {
    Path::new(path).is_dir()
}

/// How many entries the directory PATH holds, `.` and `..` not counted.
pub(crate) fn entry_count(path: &str) -> std::io::Result<usize> {
    Ok(std::fs::read_dir(path)?.count())
}

/// Deletes the file, symbolic link or directory at PATH; a directory with
/// something in it, with everything under it, only when RECURSIVE.
pub(crate) fn delete(path: &str, recursive: bool) -> std::io::Result<()> {
    let as_given = Path::new(path);
    // The link itself, not its target: `is_dir` follows symlinks, and a link
    // to a directory removed with `remove_dir_all` would take the target's
    // contents with it. `symlink_metadata` is what distinguishes them.
    let is_symlink = std::fs::symlink_metadata(as_given)
        .map(|meta| meta.file_type().is_symlink())
        .unwrap_or(false);
    if as_given.is_dir() && !is_symlink {
        if recursive {
            std::fs::remove_dir_all(as_given)
        } else {
            // Not `remove_dir_all` with a pre-flight emptiness check: between
            // the check and the call the directory could have gained a file.
            // `remove_dir` refuses a non-empty directory itself, so the
            // decision is made by the one call that acts on it.
            std::fs::remove_dir(as_given)
        }
    } else {
        std::fs::remove_file(as_given)
    }
}

/// Renames FROM to TO, which may be in another directory of the same
/// filesystem; an existing TO is not replaced.
pub(crate) fn rename(from: &str, to: &str) -> Result<(), Refusal> {
    let from_path = Path::new(from);
    let to_path = Path::new(to);
    // Same file, so there is nothing to refuse and nothing to do. Checked
    // before the existence test below, which would otherwise reject
    // `(rename-file "a" "a")` as clobbering a file that is the one being
    // renamed.
    let same = std::fs::canonicalize(from_path)
        .ok()
        .zip(std::fs::canonicalize(to_path).ok())
        .is_some_and(|(a, b)| a == b);
    if same {
        return Ok(());
    }
    if std::fs::symlink_metadata(to_path).is_ok() {
        return Err(Refusal::Exists);
    }
    std::fs::rename(from_path, to_path).map_err(Refusal::Failed)
}

/// Copies FROM to TO; a directory, with everything under it, only when
/// RECURSIVE. An existing TO is not replaced.
pub(crate) fn copy(from: &str, to: &str, recursive: bool) -> Result<(), Refusal> {
    let from_path = Path::new(from);
    let to_path = Path::new(to);
    // Refused before anything is written, as a rename is: a copy that
    // replaced what was there could not be taken back.
    if std::fs::symlink_metadata(to_path).is_ok() {
        return Err(Refusal::Exists);
    }
    let is_dir = std::fs::symlink_metadata(from_path)
        .map(|meta| meta.is_dir())
        .unwrap_or(false);
    if is_dir && !recursive {
        return Err(Refusal::Directory);
    }
    // A directory into itself would never end.
    if is_dir
        && let (Ok(source), Some(parent)) = (
            std::fs::canonicalize(from_path),
            to_path.parent().and_then(|p| std::fs::canonicalize(p).ok()),
        )
        && parent.starts_with(&source)
    {
        return Err(Refusal::IntoItself);
    }
    copy_tree(from_path, to_path).map_err(Refusal::Failed)
}

/// Copies FROM to TO: a file's contents, a directory with everything under
/// it, a symbolic link as a link where the platform has them.
fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    let meta = std::fs::symlink_metadata(from)?;
    if meta.file_type().is_symlink() {
        // The link, not what it points to: following one inside a tree could
        // copy the disk, or loop.
        #[cfg(unix)]
        {
            let target = std::fs::read_link(from)?;
            return std::os::unix::fs::symlink(target, to);
        }
        #[cfg(not(unix))]
        {
            std::fs::copy(from, to)?;
            return Ok(());
        }
    }
    if meta.is_dir() {
        std::fs::create_dir(to)?;
        for entry in std::fs::read_dir(from)? {
            let entry = entry?;
            copy_tree(&entry.path(), &to.join(entry.file_name()))?;
        }
        Ok(())
    } else {
        std::fs::copy(from, to).map(|_| ())
    }
}

/// Returns the contents of the file at PATH; one that is not UTF-8 is read as
/// windows-1252.
pub(crate) fn read_to_string(path: &str) -> std::io::Result<String> {
    super::disk::read(path).map(|bytes| crate::buffer::coding::decode(&bytes).0)
}

/// Collects every file under ROOT, depth-first, as paths relative to it, and
/// answers whether the walk stopped early.
///
/// PRUNE is a set of directory *names* -- not paths -- that the walk never
/// descends into. A file whose relative path ends in one of SUFFIXES is left
/// out, and not counted. LIMIT is how many files the walk collects before it
/// gives up.
///
/// KEEP_GOING is asked before each directory is read, since reading one is
/// what can be slow: when it says no, the walk ends there as if the limit had
/// stopped it. What a search on a thread of its own passes, so that being
/// asked to stop is heard during the walk too.
pub(crate) fn walk_files(
    root: &Path,
    prune: &std::collections::HashSet<String>,
    suffixes: &[String],
    limit: usize,
    keep_going: &dyn Fn() -> bool,
) -> (Vec<String>, bool) {
    let mut found = Vec::new();
    // Explicit stack rather than recursion: a deep tree -- or a symlink loop
    // that `read_dir` happens to follow -- would otherwise overflow, and an
    // editor should not be able to be crashed by a directory.
    let mut pending = vec![(root.to_path_buf(), String::new())];
    while let Some((directory, prefix)) = pending.pop() {
        if !keep_going() {
            return (found, true);
        }
        let Ok(entries) = std::fs::read_dir(&directory) else {
            // Unreadable directories are skipped rather than reported: a walk
            // from the home directory crosses several, and a permission error
            // for one of them is not a failure of the search.
            continue;
        };
        // Sorted per directory rather than at the end, so the order is stable
        // across filesystems -- `read_dir` promises nothing about it.
        let mut names: Vec<_> = entries
            .flatten()
            .map(|entry| (entry.file_name().to_string_lossy().to_string(), entry))
            .collect();
        names.sort_by(|a, b| a.0.cmp(&b.0));
        for (name, entry) in names {
            let relative = if prefix.is_empty() {
                name.clone()
            } else {
                format!("{prefix}/{name}")
            };
            // `file_type` rather than `metadata`: it does not follow symlinks,
            // so a link to a parent directory is listed as the link it is
            // instead of sending the walk round in a circle.
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                if !prune.contains(&name) {
                    pending.push((entry.path(), relative));
                }
            } else {
                // Dropped here rather than by the caller: filtering in Lisp
                // costs an evaluation per file per suffix, and a 5,000-file
                // tree with forty `*.ext` patterns in its .gitignore would
                // spend a whole command's fuel on it and return nothing.
                if suffixes.iter().any(|suffix| relative.ends_with(suffix)) {
                    continue;
                }
                // Counted against LIMIT only once it is kept, so the limit
                // bounds what the caller is offered rather than what the walk
                // happened to step over.
                if found.len() >= limit {
                    return (found, true);
                }
                found.push(relative);
            }
        }
    }
    found.sort();
    (found, false)
}

/// Returns everything in DIRECTORY, sorted, with the platform's separator
/// after each subdirectory. DIRECTORY is read as it is given: the caller
/// makes it absolute, in the directory it means.
///
/// The trailing separator is the whole reason this is useful for completion:
/// it is what tells the caller -- and the user reading a cycled candidate --
/// that pressing Tab again will descend rather than confirm, and it is what
/// makes a completed directory name a legal prefix for the next component.
///
/// `.` and `..` are not listed. They are always there, they are never what
/// somebody is looking for, and they would sit at the top of every listing.
pub(crate) fn directory_entries(directory: &str) -> Result<Vec<String>, std::io::Error> {
    directory_entries_ordered(directory, false)
}

/// Returns the same, with directories gathered before files when DIRS_FIRST.
///
/// Ordered here rather than by the caller because the answer is already in
/// hand: `file_type` has been asked for anyway, to decide the trailing
/// separator. A caller sorting afterwards would work out what each entry is
/// all over again, at a `stat` and an evaluation apiece from Lisp, which on a
/// large tree is more than `find-file-recursive` can afford.
///
/// Reading the separator back off the name would be cheaper still and is
/// wrong: which character it is depends on the platform, and `dired--visit`
/// already declines to do it for that reason. The separator is there to be
/// read by a person.
pub(crate) fn directory_entries_ordered(
    directory: &str,
    dirs_first: bool,
) -> Result<Vec<String>, std::io::Error> {
    let mut names: Vec<(bool, String)> = Vec::new();
    for entry in std::fs::read_dir(directory)? {
        let entry = entry?;
        let mut name = entry.file_name().to_string_lossy().to_string();
        // `file_type` rather than `metadata`, so a symlink to a directory is
        // reported as the link it is instead of failing when it dangles.
        let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
        if is_dir {
            name.push(std::path::MAIN_SEPARATOR);
        }
        // `false` sorts before `true`, so the flag is "is this a file" when
        // directories are wanted first, and a constant when they are not.
        names.push((dirs_first && !is_dir, name));
    }
    names.sort();
    Ok(names.into_iter().map(|(_, name)| name).collect())
}

/// Returns the file names that could complete PREFIX, read in BASE when it is
/// relative, as whole paths ready to be confirmed.
///
/// Whole paths rather than bare names because the minibuffer replaces its
/// entire contents with the candidate it is showing: handing back `hosts` for
/// `/etc/ho` would complete the prompt to `hosts` and open the wrong file.
///
/// Hidden files are offered only once the typed name starts with a dot, which
/// is the convention every shell uses and the reason a listing of a home
/// directory is readable at all.
pub(crate) fn file_completions(prefix: &str, base: &str) -> Vec<String> {
    let (directory, name) = split_for_completion(prefix);
    let listed = directory_entries(&expand_path_in(
        if directory.is_empty() {
            "."
        } else {
            &directory
        },
        Path::new(base),
    ));
    listed
        .unwrap_or_default()
        .into_iter()
        .filter(|entry| entry.starts_with(name))
        .filter(|entry| name.starts_with('.') || !entry.starts_with('.'))
        .map(|entry| format!("{directory}{entry}"))
        .collect()
}
