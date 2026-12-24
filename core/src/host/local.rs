//! The disk of this machine, for the user's files: whether a path is there
//! and what it is, deleting, renaming and copying, making a directory,
//! listing a directory and walking a tree, the walk of an index under its
//! rules, reading a file whole or to search it, writing to one where
//! `write-region` asks; starting a process, or
//! another program in place of this one; the machine's name, the programs
//! of a `PATH`. The one place they are done, with `disk.rs` for the files
//! the user visits and `process.rs` for the processes started; what the
//! editor keeps for itself is in `paths.rs` and its neighbours.
//!
//! Design: `doc/architettura-editor.typ, <smistamento>`.
use super::ignore::{self, Pattern, Verdict};
use super::process::{in_own_group, in_own_session};
use crate::buffer::io_status::is_missing;
use crate::paths::{expand_path_in, split_for_completion};
use crate::wire::{FileKind, FileTime, Status};
use std::collections::{BTreeSet, VecDeque};
use std::ffi::{OsStr, OsString};
use std::io::PipeReader;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How many files a first walk finds before it shows them, at most.
const BATCH: usize = 512;

/// How long a first walk goes without showing what it found, at most.
const BATCH_EVERY: Duration = Duration::from_millis(20);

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

/// Whether something is at PATH, a link that points nowhere included: what a
/// climb asks of each directory it passes.
pub(crate) fn holds(path: &Path) -> bool {
    // `symlink_metadata`, so that a link that points nowhere counts as there.
    std::fs::symlink_metadata(path).is_ok()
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

#[cfg(windows)]
use super::windows_files::rename_exclusive;
#[cfg(windows)]
pub(crate) use super::windows_files::set_modes;

/// Set permissions on an opened regular file or directory. The descriptor
/// keeps a later substitution of the name from redirecting the change.
#[cfg(unix)]
pub(crate) fn set_modes(path: &str, mode: u32) -> std::io::Result<()> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    use std::{fs, io};
    let allowed = |m: &fs::Metadata| {
        if m.is_file() || m.is_dir() {
            Ok(())
        } else {
            Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "expected a regular file or directory",
            ))
        }
    };
    allowed(&fs::symlink_metadata(path)?)?;
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_NOCTTY)
        .open(path)?;
    allowed(&file.metadata()?)?;
    file.set_permissions(fs::Permissions::from_mode(mode))
}

/// Create a new directory entry. For a symbolic link TARGET is the text to
/// store, including any relative components, independent of the working directory.
#[cfg(unix)]
pub(crate) fn create_link(target: &str, name: &str, symbolic: bool) -> std::io::Result<()> {
    if symbolic {
        std::os::unix::fs::symlink(target, name)
    } else {
        if !std::fs::symlink_metadata(target)?.is_file() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "expected a regular file",
            ));
        }
        std::fs::hard_link(target, name)
    }
}

/// Makes the directory PATH; with PARENTS, the ones above it that are not
/// there too, and a directory already there is no error.
pub(crate) fn make_dir(path: &str, parents: bool) -> std::io::Result<()> {
    if parents {
        std::fs::create_dir_all(path)
    } else {
        std::fs::create_dir(path)
    }
}

/// Renames FROM to TO, which may be in another directory of the same
/// filesystem; an existing TO is not replaced.
pub(crate) fn rename(from: &str, to: &str) -> Result<(), Refusal> {
    // Distinct links to the same file are distinct entries. Only the
    // identical name of an existing entry is a successful no-op.
    if from == to {
        return std::fs::symlink_metadata(from)
            .map(|_| ())
            .map_err(Refusal::Failed);
    }
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    let result = rename_exclusive(from, to);
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    let result = {
        // Preserve the legacy operation on other hosts. Checked callers
        // never use this path.
        match std::fs::symlink_metadata(to) {
            Ok(_) => return Err(Refusal::Exists),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => std::fs::rename(from, to),
            Err(e) => Err(e),
        }
    };
    result.map_err(|e| match e.kind() {
        std::io::ErrorKind::AlreadyExists => Refusal::Exists,
        _ => Refusal::Failed(e),
    })
}

/// Ask the kernel to test the destination within the rename itself.
/// Do not fall back to a check followed by a replacing rename.
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(super) fn rename_exclusive(from: &str, to: &str) -> std::io::Result<()> {
    use std::{ffi::CString, io};
    let from = CString::new(from)?;
    let to = CString::new(to)?;
    // SAFETY: both pointers are live, NUL-terminated strings for the call.
    #[cfg(target_os = "linux")]
    let result = unsafe {
        libc::syscall(
            libc::SYS_renameat2,
            libc::AT_FDCWD,
            from.as_ptr(),
            libc::AT_FDCWD,
            to.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };
    #[cfg(target_os = "macos")]
    let result = unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_EXCL) };
    if result == 0 {
        return Ok(());
    }
    let e = io::Error::last_os_error();
    match e.raw_os_error() {
        Some(libc::ENOSYS | libc::EOPNOTSUPP) => Err(io::Error::new(io::ErrorKind::Unsupported, e)),
        _ => Err(e),
    }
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

/// Whether PATH can be read: a file opened, a directory listed. A FIFO or a
/// device, which opening may wait on, is readable when it is there.
pub(crate) fn readable(path: &str) -> bool {
    match std::fs::metadata(path) {
        Ok(found) if found.is_file() => std::fs::File::open(path).is_ok(),
        Ok(found) if found.is_dir() => std::fs::read_dir(path).is_ok(),
        Ok(_) => true,
        Err(_) => false,
    }
}

/// Returns the names in DIRECTORY, in the order the directory gives them,
/// `.` and `..` not among them; a name that is not UTF-8 with its bytes
/// replaced.
pub(crate) fn entry_names(directory: &str) -> std::io::Result<Vec<String>> {
    std::fs::read_dir(directory)?
        .map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()))
        .collect()
}

/// Where `write_region` puts its bytes in the file.
pub(crate) enum Placement {
    /// In place of what the file holds.
    Replace,
    /// After it.
    Append,
    /// From this byte on, over what is there.
    At(u64),
}

/// Writes CONTENTS to the file at PATH, made when it is not there, where
/// PLACEMENT says; when EXCLUSIVE, only to a file it makes.
pub(crate) fn write_region(
    path: &str,
    contents: &[u8],
    placement: Placement,
    exclusive: bool,
) -> std::io::Result<()> {
    use std::io::{Seek, Write};
    let mut options = std::fs::OpenOptions::new();
    options.write(true);
    if exclusive {
        options.create_new(true);
    } else {
        options.create(true);
    }
    match placement {
        Placement::Replace => {
            options.truncate(true);
        }
        Placement::Append => {
            options.append(true);
        }
        Placement::At(_) => {}
    }
    let mut file = options.open(path)?;
    if let Placement::At(at) = placement {
        file.seek(std::io::SeekFrom::Start(at))?;
    }
    file.write_all(contents)
}

/// Returns the text of the file at PATH, read in its coding as `find-file`
/// reads it, so that a place found is where the file opens; `None` for a
/// file that cannot be read or looks binary. Skipped rather than reported:
/// every repository has some, and a page of "cannot read" between the
/// matches would be worse than silence.
pub(crate) fn file_text(path: &Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    if crate::buffer::coding::looks_binary(&bytes) {
        return None;
    }
    Some(crate::buffer::coding::decode(&bytes).0)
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

/// What a walk leaves out, and where it stops.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Rules {
    /// Lines in the syntax of a .gitignore, for the root of the walk, below
    /// what the ignore files say.
    pub(crate) exclude: Vec<String>,
    /// The names of the files whose lines are patterns for the directory
    /// they are in and the ones under it.
    pub(crate) ignore_files: Vec<String>,
    /// How many files the walk keeps before it stops.
    pub(crate) limit: usize,
}

/// What a walk ended with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Walked {
    Complete,
    Truncated,
    /// KEEP_GOING said no.
    Stopped,
    /// The root is not a directory that can be read.
    NotADirectory,
}

/// The patterns of one directory of a walk, and those of the directories
/// above it, nearest first.
struct Scope {
    /// The directory, relative to the root and written with `/`; empty for
    /// the root.
    base: String,
    patterns: Vec<Pattern>,
    above: Option<Arc<Scope>>,
}

impl Scope {
    /// Whether PATH, relative to the root, whose last part is NAME, is left
    /// out: the nearest directory whose patterns name it decides.
    fn excludes(self: &Arc<Self>, path: &str, name: &str, directory: bool) -> bool {
        let mut scope = Some(self);
        while let Some(here) = scope {
            let relative = if here.base.is_empty() {
                Some(path)
            } else {
                path.strip_prefix(here.base.as_str())
                    .and_then(|rest| rest.strip_prefix('/'))
            };
            if let Some(relative) = relative
                && let Some(verdict) = ignore::verdict(&here.patterns, relative, name, directory)
            {
                return verdict == Verdict::Excluded;
            }
            scope = here.above.as_ref();
        }
        false
    }
}

/// Collects the files under ROOT that RULES keep, breadth first, as paths
/// relative to it written with `/`, and returns them sorted, with how the
/// walk ended.
///
/// A directory a pattern leaves out is not entered, so a `!` line cannot
/// bring back what is under it. KEEP_GOING is asked before each directory is
/// read; SHOW is given the files found since it was last called, at most
/// every [`BATCH`] files or [`BATCH_EVERY`], and at the end. Symbolic links
/// are listed, not followed, and a directory that cannot be read is skipped.
pub(crate) fn walk(
    root: &std::path::Path,
    rules: &Rules,
    keep_going: &dyn Fn() -> bool,
    show: &mut dyn FnMut(&[Arc<str>]),
) -> (Vec<Arc<str>>, Walked) {
    let mut found: Vec<Arc<str>> = Vec::new();
    let mut shown = 0;
    let mut last_shown = Instant::now();
    let given = Arc::new(Scope {
        base: String::new(),
        patterns: rules
            .exclude
            .iter()
            .filter_map(|line| ignore::parse_line(line))
            .collect(),
        above: None,
    });
    let mut pending = VecDeque::from([(root.to_path_buf(), String::new(), given)]);
    let mut first = true;
    let outcome = loop {
        let Some((directory, prefix, scope)) = pending.pop_front() else {
            break Walked::Complete;
        };
        if !keep_going() {
            break Walked::Stopped;
        }
        let entries = match std::fs::read_dir(&directory) {
            Ok(entries) => entries,
            Err(_) if first => break Walked::NotADirectory,
            Err(_) => continue,
        };
        first = false;
        let mut entries: Vec<_> = entries
            .flatten()
            .filter_map(|entry| {
                let kind = entry.file_type().ok()?;
                Some((entry.file_name().to_string_lossy().to_string(), kind, entry))
            })
            .collect();
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        let mut patterns = Vec::new();
        for (name, kind, entry) in &entries {
            if !kind.is_dir() && rules.ignore_files.iter().any(|file| file == name) {
                // Read as bytes: an ignore file that is not UTF-8 still has
                // its ASCII lines.
                if let Ok(bytes) = std::fs::read(entry.path()) {
                    patterns.extend(ignore::parse(&String::from_utf8_lossy(&bytes)));
                }
            }
        }
        let scope = if patterns.is_empty() {
            scope
        } else {
            Arc::new(Scope {
                base: prefix.clone(),
                patterns,
                above: Some(scope),
            })
        };
        let mut truncated = false;
        for (name, kind, entry) in entries {
            let relative = if prefix.is_empty() {
                name.clone()
            } else {
                format!("{prefix}/{name}")
            };
            let directory = kind.is_dir();
            if scope.excludes(&relative, &name, directory) {
                continue;
            }
            if directory {
                pending.push_back((entry.path(), relative, scope.clone()));
            } else if found.len() >= rules.limit {
                truncated = true;
                break;
            } else {
                found.push(relative.into());
            }
        }
        if found.len() - shown >= BATCH
            || (found.len() > shown && last_shown.elapsed() >= BATCH_EVERY)
        {
            show(&found[shown..]);
            shown = found.len();
            last_shown = Instant::now();
        }
        if truncated {
            break Walked::Truncated;
        }
    };
    if shown < found.len() {
        show(&found[shown..]);
    }
    found.sort();
    (found, outcome)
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

/// Returns what is at PATH, following a symbolic link, or `None` when nothing
/// is: what an agent answers a `Stat` with.
pub(crate) fn status(path: &Path) -> std::io::Result<Option<Status>> {
    match std::fs::metadata(path) {
        Ok(metadata) => Ok(Some(status_of(&metadata))),
        Err(why) if is_missing(&why) => Ok(None),
        Err(why) => Err(why),
    }
}

/// Returns the names in DIRECTORY, sorted, each with what it is: a symbolic
/// link as a link, not followed. A name gone before it could be asked about
/// is left out.
pub(crate) fn list(directory: &Path) -> std::io::Result<Vec<(OsString, Status)>> {
    let mut entries = Vec::new();
    for entry in std::fs::read_dir(directory)? {
        let entry = entry?;
        match entry.metadata() {
            Ok(metadata) => entries.push((entry.file_name(), status_of(&metadata))),
            Err(why) if is_missing(&why) => {}
            Err(why) => return Err(why),
        }
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(entries)
}

/// Returns what METADATA says of a path: its kind, its stamp, its permissions.
pub(super) fn status_of(metadata: &std::fs::Metadata) -> Status {
    let file_type = metadata.file_type();
    let kind = if file_type.is_symlink() {
        FileKind::Link
    } else if file_type.is_dir() {
        FileKind::Directory
    } else if file_type.is_file() {
        FileKind::File
    } else {
        FileKind::Other
    };
    #[cfg(unix)]
    let mode = {
        use std::os::unix::fs::PermissionsExt;
        metadata.permissions().mode() & 0o7777
    };
    #[cfg(not(unix))]
    let mode = if metadata.permissions().readonly() {
        0o444
    } else {
        0o666
    };
    Status {
        kind,
        len: metadata.len(),
        modified: metadata.modified().ok().map(FileTime::from),
        mode,
    }
}

/// Returns the name of this machine, as its system knows it: empty when it
/// will not say.
pub(crate) fn machine_name() -> String {
    #[cfg(unix)]
    {
        unsafe extern "C" {
            fn gethostname(name: *mut std::ffi::c_char, len: usize) -> i32;
        }
        let mut name = [0u8; 256];
        // SAFETY: `gethostname` writes at most LEN bytes into NAME, which has
        // them, and touches nothing else.
        if unsafe { gethostname(name.as_mut_ptr().cast(), name.len()) } != 0 {
            return String::new();
        }
        let end = name.iter().position(|b| *b == 0).unwrap_or(name.len());
        String::from_utf8_lossy(&name[..end]).into_owned()
    }
    #[cfg(not(unix))]
    {
        std::env::var("COMPUTERNAME").unwrap_or_default()
    }
}

/// Returns the names of the programs in the directories of PATH, a list as
/// `PATH` writes it: the files that may be run, links followed, sorted and
/// each once. A directory that cannot be read, or a name that is not UTF-8,
/// is left out. What the agent's `Executables` answers.
pub(crate) fn executables(path: &OsStr) -> Vec<String> {
    let mut names = BTreeSet::new();
    for directory in std::env::split_paths(path) {
        let Ok(entries) = std::fs::read_dir(&directory) else {
            continue;
        };
        for entry in entries.flatten() {
            if let Ok(name) = entry.file_name().into_string()
                && !names.contains(&name)
                && runnable(&entry.path())
            {
                names.insert(name);
            }
        }
    }
    names.into_iter().collect()
}

/// Returns where PROGRAM is in the directories of PATH, a list as `PATH`
/// writes it: the first file there by that name that may be run, or, on
/// Windows, by that name and an extension of `PATHEXT`. `None` when none is.
pub(crate) fn find_executable(program: &str, path: &OsStr) -> Option<std::path::PathBuf> {
    let extensions: Vec<String> = if cfg!(windows) && Path::new(program).extension().is_none() {
        std::env::var("PATHEXT")
            .unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into())
            .split(';')
            .filter(|extension| !extension.is_empty())
            .map(str::to_string)
            .collect()
    } else {
        Vec::new()
    };
    std::env::split_paths(path)
        .filter(|directory| !directory.as_os_str().is_empty())
        .flat_map(|directory| {
            std::iter::once(directory.join(program)).chain(
                extensions
                    .iter()
                    .map(move |extension| directory.join(format!("{program}{extension}"))),
            )
        })
        .find(|candidate| runnable(candidate))
}

/// Whether PATH is a file that may be run: one with a bit to run it on Unix,
/// one with an extension of `PATHEXT` elsewhere.
pub(crate) fn runnable(path: &Path) -> bool {
    let Ok(metadata) = std::fs::metadata(path) else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        let known = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into());
        metadata.is_file()
            && path
                .extension()
                .and_then(OsStr::to_str)
                .is_some_and(|extension| {
                    known.split(';').any(|known| {
                        known
                            .trim_start_matches('.')
                            .eq_ignore_ascii_case(extension)
                    })
                })
    }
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
///
/// After `/ssh:` the host is completed, among HOSTS, asked only then: each
/// one's prefix, `/ssh:dev:`, which goes on in its home.
pub(crate) fn file_completions(
    prefix: &str,
    base: &str,
    hosts: impl FnOnce() -> Vec<String>,
) -> Vec<String> {
    match split_for_completion(prefix) {
        (directory, typed) if directory == crate::paths::METHOD => hosts()
            .into_iter()
            .filter(|host| host.starts_with(typed))
            .map(|host| format!("{directory}{host}:"))
            .collect(),
        _ => completions_in(prefix, base, directory_entries),
    }
}

/// The same, with the directory listed by LIST, which is given its name made
/// absolute and answers as `directory_entries` does: for another machine.
pub(crate) fn completions_in(
    prefix: &str,
    base: &str,
    list: impl FnOnce(&str) -> std::io::Result<Vec<String>>,
) -> Vec<String> {
    let (directory, name) = split_for_completion(prefix);
    let listed = list(&expand_path_in(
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

/// Variables given to one process over the environment of this one: a
/// value, or `None` to take the variable away. In order: of two for the same
/// name, the later wins.
pub(crate) type Variables = Vec<(String, Option<String>)>;

/// What a process leads, so that stopping it reaches all it starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Leads {
    /// Nothing: it stays in the editor's group.
    Nothing,
    /// A group of its own: see `in_own_group`.
    Group,
    /// A session of its own, and so a group, with no terminal: see
    /// `in_own_session`.
    Session,
}

/// A process to start: its program, with its arguments as they are and no
/// shell between, the directory it starts in, the variables it is given, and
/// how its pipes and its group are made.
pub(crate) struct Spec {
    pub(crate) program: String,
    pub(crate) arguments: Vec<String>,
    /// Where it starts, and stays whatever the editor does next.
    pub(crate) directory: String,
    pub(crate) variables: Variables,
    /// Its standard input is a pipe. Otherwise it is nothing, never the
    /// terminal: a program that reads it would fight the editor for keys.
    pub(crate) input: bool,
    /// Its standard error goes into the pipe of its output, in the order it
    /// was written, rather than a pipe of its own.
    pub(crate) merged: bool,
    pub(crate) leads: Leads,
}

/// Starts on this machine the process SPEC describes, with pipes for its
/// output and its errors -- one for both when SPEC merges them -- and returns
/// it, with the reading end of that one pipe when there is one. The other
/// pipes are left in the process, as the standard library gives them.
pub(crate) fn spawn(spec: Spec) -> std::io::Result<(Child, Option<PipeReader>)> {
    let mut command = Command::new(&spec.program);
    command.args(&spec.arguments);
    spawn_with(spec, command)
}

#[cfg(not(windows))]
pub(crate) use spawn as spawn_shell;

/// Only the explicit shell command line uses cmd's quoting rules. The
/// ordinary argument encoder would turn quoted Dired paths into \"path\".
#[cfg(windows)]
pub(crate) fn spawn_shell(spec: Spec) -> std::io::Result<(Child, Option<PipeReader>)> {
    use std::os::windows::process::CommandExt;
    let mut command = Command::new(&spec.program);
    let [flag, line] = spec.arguments.as_slice() else {
        return Err(std::io::ErrorKind::InvalidInput.into());
    };
    // /S strips exactly the outer pair of quotes following /C.
    command.args(["/S", flag]).raw_arg(format!(r#""{line}""#));
    spawn_with(spec, command)
}

fn spawn_with(spec: Spec, mut command: Command) -> std::io::Result<(Child, Option<PipeReader>)> {
    command.current_dir(&spec.directory).stdin(if spec.input {
        Stdio::piped()
    } else {
        Stdio::null()
    });
    let merged = if spec.merged {
        let (reader, writer) = std::io::pipe()?;
        command.stdout(writer.try_clone()?).stderr(writer);
        Some(reader)
    } else {
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
        None
    };
    for (name, value) in &spec.variables {
        match value {
            Some(value) => command.env(name, value),
            None => command.env_remove(name),
        };
    }
    match spec.leads {
        Leads::Nothing => {}
        Leads::Group => in_own_group(&mut command),
        Leads::Session => {
            in_own_session(&mut command);
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                // A console program started from the graphical editor would
                // open a console window of its own: nobody types at it.
                const CREATE_NO_WINDOW: u32 = 0x0800_0000;
                command.creation_flags(CREATE_NO_WINDOW);
            }
        }
    }
    let child = command.spawn()?;
    // The writing ends of a merged pipe that the command still holds go with
    // it: until they have, the pipe never ends, however long ago the process
    // did.
    drop(command);
    Ok((child, merged))
}

/// Runs PROGRAM with ARGUMENTS in place of this process, which keeps its
/// number, its standard input and its standard output: `exec`, which returns
/// only if it fails. For the agent an `Install` replaces. Unix only.
#[cfg(unix)]
pub(crate) fn exec(
    program: &Path,
    arguments: impl IntoIterator<Item = OsString>,
) -> std::io::Error {
    use std::os::unix::process::CommandExt;
    Command::new(program).args(arguments).exec()
}
