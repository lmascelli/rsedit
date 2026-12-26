//! Where the editor keeps what it keeps on disk: its configuration, its data,
//! its cache and its state, its own data among the data, and the sockets of
//! its sessions. [`app_dir`] is asked
//! for a directory by what it is for, and answers with where that is on this
//! system, making it when asked to.
//!
//! And file names, shaped without asking the disk: a path made absolute
//! against a directory, taken apart. Listing a directory, and the candidates
//! file-name completion offers, are in [`crate::host::local`]. Which directory a typed name is read in is the editor's to say, in
//! [`crate::editor::EditorState::expand_path`].
//!
//! Design: `doc/architettura-editor.typ, <directory>`, and
//! `doc/architettura-editor.typ, <nomi-file>` for the names.
use std::ffi::OsString;
use std::fmt;
use std::path::PathBuf;

/// The variable that names the configuration directory outright: the
/// directory holding `init.lisp`, with nothing joined onto it.
pub const CONFIG_DIR: &str = "RSEDIT_CONFIG_DIR";

/// The variable that names the cache directory outright.
pub const CACHE_DIR: &str = "RSEDIT_CACHE_DIR";

/// The variable that names the data directory outright.
pub const DATA_DIR: &str = "RSEDIT_DATA_DIR";

/// The variable that names the state directory outright.
pub const STATE_DIR: &str = "RSEDIT_STATE_DIR";

/// The variable that names the runtime directory outright.
pub const RUNTIME_DIR: &str = "RSEDIT_RUNTIME_DIR";

/// The freedesktop parent of every application's configuration, honoured on
/// Unix only: on Windows, `%APPDATA%` is where Windows programs look.
pub const XDG_CONFIG_HOME: &str = "XDG_CONFIG_HOME";

/// The freedesktop parent of every application's cache, honoured on Unix.
pub const XDG_CACHE_HOME: &str = "XDG_CACHE_HOME";

/// The freedesktop parent of every application's data, honoured on Unix.
pub const XDG_DATA_HOME: &str = "XDG_DATA_HOME";

/// The freedesktop parent of every application's state, honoured on Unix.
pub const XDG_STATE_HOME: &str = "XDG_STATE_HOME";

/// The freedesktop directory of a user's sockets, honoured on Unix.
pub const XDG_RUNTIME_DIR: &str = "XDG_RUNTIME_DIR";

/// Which of the editor's directories.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppDir {
    /// Where `init.lisp` is: what the person writes, and the editor reads at
    /// every start.
    Config,
    /// What the editor keeps that it can make again, such as its log.
    /// Deleting it loses nothing that matters.
    Cache,
    /// What is installed for the editor rather than written for it: its
    /// plugins, and its own modules, themes and manual pages, which it
    /// writes out there from the executable.
    Data,
    /// What the editor remembers from one run to the next, such as the
    /// answers given at its prompts. Deleting it loses that memory and
    /// nothing else.
    State,
    /// Where the sockets of the sessions are: this user's alone, `0700`, and
    /// refused when it is a link, another's, or open to others. Unix only.
    Runtime,
}

impl AppDir {
    /// Returns what it is called in a message.
    fn describe(self) -> &'static str {
        match self {
            AppDir::Config => "the configuration directory",
            AppDir::Cache => "the cache directory",
            AppDir::Data => "the data directory",
            AppDir::State => "the state directory",
            AppDir::Runtime => "the runtime directory",
        }
    }

    /// Returns the variable that names it outright, and the freedesktop one.
    fn variables(self) -> (&'static str, &'static str) {
        match self {
            AppDir::Config => (CONFIG_DIR, XDG_CONFIG_HOME),
            AppDir::Cache => (CACHE_DIR, XDG_CACHE_HOME),
            AppDir::Data => (DATA_DIR, XDG_DATA_HOME),
            AppDir::State => (STATE_DIR, XDG_STATE_HOME),
            AppDir::Runtime => (RUNTIME_DIR, XDG_RUNTIME_DIR),
        }
    }
}

/// What [`app_dir`] is asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DirOptions {
    pub dir: AppDir,
    /// Make it, with any parent that is missing, when it is not there.
    pub create: bool,
}

/// Why a directory could not be had.
#[derive(Debug)]
pub enum DirError {
    /// Nothing in the environment says where it is: no variable naming it,
    /// and no home to put it under -- `HOME` unset, or on Windows `APPDATA`,
    /// `LOCALAPPDATA` for the cache, the data and the state.
    Undetermined(AppDir),
    /// It is not there, and making it was not asked for.
    NotFound(PathBuf),
    /// Something that is not a directory is where it should be.
    NotADirectory(PathBuf),
    /// It is not there, and it could not be made.
    CannotCreate {
        path: PathBuf,
        source: std::io::Error,
    },
    /// It is there, but not this user's alone, as the runtime directory and
    /// that of the compiled kernels must be: why not.
    NotPrivate { path: PathBuf, why: &'static str },
}

impl fmt::Display for DirError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DirError::Undetermined(dir) => write!(
                f,
                "nowhere for {}: nothing in the environment says where it goes",
                dir.describe()
            ),
            DirError::NotFound(path) => write!(f, "{} does not exist", path.display()),
            DirError::NotADirectory(path) => {
                write!(f, "{} is not a directory", path.display())
            }
            DirError::CannotCreate { path, source } => {
                write!(f, "{} could not be created: {source}", path.display())
            }
            DirError::NotPrivate { path, why } => {
                write!(f, "{} is not private to this user: {why}", path.display())
            }
        }
    }
}

impl std::error::Error for DirError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            DirError::CannotCreate { source, .. } => Some(source),
            _ => None,
        }
    }
}

/// Returns the directory `options.dir` names on this system, creating it and
/// its parents first when it is missing and `options.create` is set.
///
/// Where each directory is: the `configuration` manual page.
///
/// # Errors
///
/// [`DirError::Undetermined`] when nothing in the environment says where the
/// directory is; [`DirError::NotFound`] when it is missing and `create` is
/// false; [`DirError::NotADirectory`] or [`DirError::CannotCreate`] otherwise,
/// and for the runtime directory [`DirError::NotPrivate`].
///
/// # Examples
///
/// ```no_run
/// use rsedit_core::{AppDir, DirOptions, app_dir};
///
/// let cache = app_dir(DirOptions { dir: AppDir::Cache, create: true })?;
/// # Ok::<(), rsedit_core::DirError>(())
/// ```
pub fn app_dir(options: DirOptions) -> Result<PathBuf, DirError> {
    let path = app_dir_path(options.dir)?;
    #[cfg(unix)]
    if options.dir == AppDir::Runtime {
        return ensure_private_dir(path, options.create, TO_OPEN);
    }
    ensure_dir(path, options.create)
}

/// Resolves a configured directory without filesystem I/O. Recovery uses
/// this at boot and creates the directory on its own worker when first needed.
pub(crate) fn app_dir_path(dir: AppDir) -> Result<PathBuf, DirError> {
    locate(dir).ok_or(DirError::Undetermined(dir))
}

/// Returns the directory the editor's own data is written out in -- its
/// modules, themes and manual pages, carried in the executable -- whether or
/// not it is there yet: the data directory. `None` when nothing in the
/// environment says where that is.
///
/// What is written there, and when: [`crate::shipped_data`].
pub(crate) fn shipped_data_dir() -> Option<PathBuf> {
    app_dir_path(AppDir::Data).ok()
}

/// Returns where DIR is, from the environment, whether or not it is there.
fn locate(dir: AppDir) -> Option<PathBuf> {
    let (named, xdg) = dir.variables();
    let named = env_path(named);
    #[cfg(unix)]
    let xdg = xdg_parent(std::env::var_os(xdg));
    // Set on Windows only by somebody carrying a Unix habit across, and
    // deliberately not acted on: the platform has its own answer below.
    #[cfg(not(unix))]
    let xdg: Option<PathBuf> = {
        let _ = xdg;
        None
    };
    choose_dir(named, xdg, platform_dir(dir))
}

/// Returns the platform's own place for DIR, already complete.
#[cfg(windows)]
pub(crate) fn platform_dir(dir: AppDir) -> Option<PathBuf> {
    match dir {
        AppDir::Config => env_path("APPDATA").map(|appdata| appdata.join("rsedit")),
        AppDir::Cache => env_path("LOCALAPPDATA").map(|local| local.join("rsedit").join("cache")),
        AppDir::Data => env_path("LOCALAPPDATA").map(|local| local.join("rsedit").join("data")),
        AppDir::State => env_path("LOCALAPPDATA").map(|local| local.join("rsedit").join("state")),
        AppDir::Runtime => None,
    }
}

/// Returns the platform's own place for DIR, already complete.
#[cfg(not(windows))]
pub(crate) fn platform_dir(dir: AppDir) -> Option<PathBuf> {
    // In the directory every user can write in, by the user's number, as
    // tmux has it: the checks of `ensure_private_dir` make it safe there.
    #[cfg(unix)]
    if dir == AppDir::Runtime {
        return Some(PathBuf::from("/tmp").join(format!("rsedit-{}", user_id())));
    }
    let home = env_path("HOME")?;
    Some(match dir {
        AppDir::Config => home.join(".config").join("rsedit"),
        AppDir::Cache => home.join(".cache").join("rsedit"),
        AppDir::Data => home.join(".local").join("share").join("rsedit"),
        AppDir::State => home.join(".local").join("state").join("rsedit"),
        AppDir::Runtime => return None,
    })
}

/// Returns the user this process runs as, by number: the owner of what it
/// makes.
#[cfg(unix)]
fn user_id() -> u32 {
    unsafe extern "C" {
        fn geteuid() -> u32;
    }
    // SAFETY: it takes nothing, touches no memory of ours, and cannot fail.
    unsafe { geteuid() }
}

/// Returns the variable NAME as a path, or `None` when it is not set or is
/// empty. Read as an `OsString`, not a `String`: a home directory whose name
/// is not UTF-8 is still a home directory.
fn env_path(name: &str) -> Option<PathBuf> {
    path_from(std::env::var_os(name))
}

/// Returns VALUE, a variable's, as a path: `None` when it is not set or is
/// empty.
pub(crate) fn path_from(value: Option<OsString>) -> Option<PathBuf> {
    value.filter(|value| !value.is_empty()).map(PathBuf::from)
}

/// Returns VALUE, a freedesktop variable's, as the parent it names: also
/// `None` when it is not absolute, which the specification calls invalid and
/// has ignored.
#[cfg_attr(not(unix), allow(dead_code))]
pub(crate) fn xdg_parent(value: Option<OsString>) -> Option<PathBuf> {
    path_from(value).filter(|path| path.is_absolute())
}

/// Returns the candidate that wins: NAMED as given, since it names the
/// directory itself; else XDG with the application's name joined on, since
/// it is a parent of application directories; else PLATFORM, which is
/// already complete.
///
/// Takes its inputs rather than reading them, so that the precedence can be
/// tested without writing to the environment, which every test can see.
pub(crate) fn choose_dir(
    named: Option<PathBuf>,
    xdg: Option<PathBuf>,
    platform: Option<PathBuf>,
) -> Option<PathBuf> {
    named
        .or_else(|| xdg.map(|xdg| xdg.join("rsedit")))
        .or(platform)
}

/// Returns PATH, if it is a directory, creating it first when it is missing
/// and CREATE is set.
///
/// Apart from [`app_dir`] so that what is done on the disk can be tested on a
/// directory of the test's own, rather than on the person's.
pub(crate) fn ensure_dir(path: PathBuf, create: bool) -> Result<PathBuf, DirError> {
    // TODO(improve): whether the directory can be written is not checked. One
    // that is there but read-only is answered as usable, and the first write
    // into it fails -- which, for the log, the caller ignores.
    if path.is_dir() {
        return Ok(path);
    }
    if path.exists() {
        return Err(DirError::NotADirectory(path));
    }
    if !create {
        return Err(DirError::NotFound(path));
    }
    // Fine if somebody else makes it meanwhile: `create_dir_all` succeeds on a
    // directory that is already there.
    match std::fs::create_dir_all(&path) {
        Ok(()) => Ok(path),
        Err(source) => Err(DirError::CannotCreate { path, source }),
    }
}

/// The permissions that the group and the others may not have on what is this
/// user's alone, for [`ensure_private_dir`] and [`why_not_private`]: any of
/// them, so that they cannot open it.
#[cfg(unix)]
pub(crate) const TO_OPEN: u32 = 0o077;

/// Those to write it, for what they may read.
#[cfg(unix)]
pub(crate) const TO_WRITE: u32 = 0o022;

/// Returns PATH, made `0700` first when it is missing and CREATE is set, if it
/// is this user's alone: a directory and not a link to one, owned by the user,
/// on which the group and the others have none of the permissions REFUSED. With
/// [`TO_OPEN`], as for the runtime directory, a socket in it is then the user's
/// alone too.
#[cfg(unix)]
pub(crate) fn ensure_private_dir(
    path: PathBuf,
    create: bool,
    refused: u32,
) -> Result<PathBuf, DirError> {
    use std::io::ErrorKind;
    use std::os::unix::fs::DirBuilderExt;
    let mut found = std::fs::symlink_metadata(&path);
    if create && matches!(&found, Err(e) if e.kind() == ErrorKind::NotFound) {
        // Fine if somebody else makes it meanwhile: it is checked below.
        if let Err(source) = std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&path)
        {
            return Err(DirError::CannotCreate { path, source });
        }
        found = std::fs::symlink_metadata(&path);
    }
    let metadata = match found {
        Ok(metadata) => metadata,
        Err(e) if e.kind() == ErrorKind::NotFound => return Err(DirError::NotFound(path)),
        Err(source) => return Err(DirError::CannotCreate { path, source }),
    };
    if !metadata.is_dir() && !metadata.file_type().is_symlink() {
        return Err(DirError::NotADirectory(path));
    }
    match why_not_private(&metadata, refused) {
        Some(why) => Err(DirError::NotPrivate { path, why }),
        None => Ok(path),
    }
}

/// Returns why the directory or the file METADATA describes is not this user's
/// alone, or `None` when it is: not a link, owned by the user, and one on which
/// the group and the others have none of the permissions REFUSED.
#[cfg(unix)]
pub(crate) fn why_not_private(metadata: &std::fs::Metadata, refused: u32) -> Option<&'static str> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    if metadata.file_type().is_symlink() {
        Some("it is a symbolic link")
    } else if metadata.uid() != user_id() {
        Some("it belongs to another user")
    } else if metadata.permissions().mode() & refused == 0 {
        None
    } else if refused == TO_WRITE {
        Some("the group or the others can write it")
    } else {
        Some("the group or the others can open it")
    }
}

/// Returns PATH as an absolute, normalised path, read in the directory the
/// editor was started in: for a setting, such as `auto-save-directory`, whose
/// meaning must not move with `cd`, and for a file named on the command line.
/// A name the user types in the editor is read in the working directory
/// instead, by [`crate::editor::EditorState::expand_path`].
pub(crate) fn expand_path_from_start(path: &str) -> String {
    expand_path_in(path, &starting_directory())
}

/// Returns PATH made absolute against BASE rather than against the working
/// directory.
///
/// What `expand-file-name`'s second argument is for: a relative name typed into
/// a directory listing means "in the directory being listed", which is not
/// where the editor happens to have been started.
///
/// A remote name, `/ssh:HOST:PATH`, is shaped by the rules of its path, POSIX
/// or Windows (see [`is_windows`]), and a relative name read in a remote
/// directory is remote; an absolute one, or
/// one from `~`, is local even there, because a name written absolute is
/// absolute.
pub(crate) fn expand_path_in(path: &str, base: &std::path::Path) -> String {
    if let Some((host, rest)) = split_remote(path) {
        return format!("{host}{}", normalise_remote(rest));
    }
    if let Some((host, directory)) = base.to_str().and_then(split_remote) {
        let home = path
            .strip_prefix('~')
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(std::path::is_separator));
        let relative = matches!(
            std::path::Path::new(path).components().next(),
            None | Some(
                std::path::Component::Normal(_)
                    | std::path::Component::CurDir
                    | std::path::Component::ParentDir
            )
        );
        if relative && !home {
            let joined = if directory.is_empty()
                || directory.ends_with(|character| separates(directory, character))
            {
                format!("{directory}{path}")
            } else {
                format!("{directory}/{path}")
            };
            return format!("{host}{}", normalise_remote(&joined));
        }
    }
    // The base is made absolute too, which is what lets everything below
    // assume it is working on an absolute path. A relative base would hand
    // back a relative answer -- from a function whose whole purpose is that
    // what comes out is absolute -- and the caller would be no better off than
    // before.
    let base = if base.is_absolute() {
        base.to_path_buf()
    } else {
        starting_directory().join(base)
    };
    let expanded = expand_tilde(path);
    let joined = if std::path::Path::new(&expanded).is_absolute() {
        std::path::PathBuf::from(expanded)
    } else {
        base.join(expanded)
    };
    normalise(&joined)
}

/// What a remote name begins with, before its host.
pub(crate) const METHOD: &str = "/ssh:";

/// Splits NAME into the prefix that names its host, `/ssh:[USER@]HOST[#PORT]:`
/// up to its second `:`, and the path on that host; `None` for a local name.
/// An IPv6 address goes between brackets, `/ssh:[::1]:/tmp`, so a `:` between
/// them does not end the host.
pub(crate) fn split_remote(name: &str) -> Option<(&str, &str)> {
    let rest = name.strip_prefix(METHOD)?;
    let mut bracketed = false;
    for (at, character) in rest.char_indices() {
        match character {
            '[' => bracketed = true,
            ']' => bracketed = false,
            ':' if !bracketed => {
                if at == 0 {
                    return None;
                }
                let cut = METHOD.len() + at + 1;
                return Some((&name[..cut], &name[cut..]));
            }
            _ => {}
        }
    }
    None
}

/// Returns NAME made absolute as a name that came from the host DIRECTORY is
/// on: the output of a build, a line of `grep`. Read in a remote directory, an
/// absolute name, or one from `~`, is of that host and takes its prefix, and
/// so is one from a drive, `C:\src\a.rs`, on Windows; anything else is read
/// as [`expand_path_in`] reads it.
pub(crate) fn on_host_of(name: &str, directory: &str) -> String {
    match split_remote(directory) {
        Some((host, there))
            if split_remote(name).is_none()
                && (name.starts_with('/')
                    || name == "~"
                    || name.starts_with("~/")
                    || (is_windows(name) && is_windows(there))) =>
        {
            format!("{host}{}", normalise_remote(name))
        }
        _ => expand_path_in(name, std::path::Path::new(directory)),
    }
}

/// Whether PATH, the path of a remote name, is a Windows one: it starts with a
/// drive, `C:`, followed by a separator or by nothing. The shape decides, not
/// the platform: `std::path` follows the rules of the local system, not those
/// of the host. On a POSIX host only a name in the home whose first
/// directory is called `C:` has that shape.
pub(crate) fn is_windows(path: &str) -> bool {
    match path.as_bytes() {
        [drive, b':', rest @ ..] => {
            drive.is_ascii_alphabetic() && matches!(rest.first(), None | Some(b'/' | b'\\'))
        }
        _ => false,
    }
}

/// Whether CHARACTER separates names in PATH, a remote path: `/`, and `\` too
/// on Windows.
fn separates(path: &str, character: char) -> bool {
    character == '/' || (character == '\\' && is_windows(path))
}

/// Collapses `.` and `..` in PATH, a remote path, by the rules of its kind.
fn normalise_remote(path: &str) -> String {
    if is_windows(path) {
        normalise_windows(path)
    } else {
        normalise_posix(path)
    }
}

/// Collapses `.` and `..` in PATH, a Windows path from its drive, written
/// back with `/` and the drive letter in capitals: `c:\a\..\b` is `C:/b`.
/// `..` stops at the root of the drive.
fn normalise_windows(path: &str) -> String {
    let (drive, rest) = path.split_at(2);
    let mut kept: Vec<&str> = Vec::new();
    for name in rest.split(['/', '\\']) {
        match name {
            "" | "." => {}
            ".." => {
                kept.pop();
            }
            other => kept.push(other),
        }
    }
    format!("{}/{}", drive.to_ascii_uppercase(), kept.join("/"))
}

/// Collapses `.` and `..` in PATH, a path on a remote host, by POSIX rules
/// whatever the platform: only `/` separates, and `\` is a character.
///
/// An absolute path keeps its root, so `..` stops at the remote root and never
/// climbs into the local disk. Any other is read from the remote home -- `~`,
/// `~/src`, or nothing at all -- which only the host knows: it stays as it is,
/// and a `..` above it is kept.
fn normalise_posix(path: &str) -> String {
    let absolute = path.starts_with('/');
    let mut kept: Vec<&str> = Vec::new();
    for name in path.split('/') {
        match name {
            "" | "." => {}
            ".." => {
                let home = !absolute && kept.len() == 1 && kept[0].starts_with('~');
                match kept.last() {
                    Some(&last) if last != ".." && !home => {
                        kept.pop();
                    }
                    _ if absolute => {}
                    _ => kept.push(".."),
                }
            }
            other => kept.push(other),
        }
    }
    let joined = kept.join("/");
    if absolute {
        format!("/{joined}")
    } else {
        joined
    }
}

/// Returns the directory the editor was started in, or the root if even that
/// cannot be had. The process's directory, which nothing changes: `cd` moves
/// the editor's own, in [`crate::editor::EditorState::working_directory`].
///
/// A failure here means the directory was deleted out from under the
/// process. The root is a poor answer but a usable one, and better than
/// refusing to expand anything for the rest of the session.
pub(crate) fn starting_directory() -> std::path::PathBuf {
    std::env::current_dir()
        .unwrap_or_else(|_| std::path::PathBuf::from(std::path::MAIN_SEPARATOR_STR))
}

/// Expands a leading `~`, leaving anything else alone.
///
/// Only `~` and `~/...`, deliberately: `~other-user` needs the password
/// database, which is a platform question this editor has no business
/// answering. A path that cannot be expanded is returned unchanged rather than
/// rejected -- a file really can be called `~weird`, and failing to open it
/// would be worse than trying.
fn expand_tilde(path: &str) -> String {
    let Some(rest) = path.strip_prefix('~') else {
        return path.to_string();
    };
    if !(rest.is_empty() || rest.starts_with(std::path::is_separator)) {
        return path.to_string();
    }
    // `USERPROFILE` as well as `HOME`, because Windows sets that one and
    // frequently not the other -- and a `~` that silently stayed a `~` would
    // make every path built from it name a directory called `~`.
    let home = std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .ok();
    match home {
        Some(home) => format!("{home}{rest}"),
        None => path.to_string(),
    }
}

/// Collapses `.` and `..` without touching the filesystem.
///
/// Walks `std::path::Component`s rather than splitting on a character, which is
/// what makes this right on Windows: a `Prefix` (`C:`) and a `RootDir` are
/// components the platform's own parser produced, so a drive letter is never
/// mistaken for a directory name and a backslash is recognised as a separator.
///
/// PATH is always absolute here -- its only caller makes it so -- which is what
/// lets the result be returned without a case for having nothing left. An
/// absolute path keeps its root through every step below: `..` refuses to
/// remove one, and that is the only thing that removes anything.
fn normalise(path: &std::path::Path) -> String {
    use std::path::Component;
    let mut kept: Vec<Component> = Vec::new();
    for component in path.components() {
        match component {
            // `.` says nothing about where the path goes. Mostly redundant:
            // `Components` already drops these, except one at the very start of
            // a relative path -- and by here the path is absolute, so there is
            // no start for one to be at. Kept so that this function is correct
            // on its own terms rather than on a neighbour's.
            Component::CurDir => {}
            Component::ParentDir => match kept.last() {
                // The only thing `..` may remove is a name.
                Some(Component::Normal(_)) => {
                    kept.pop();
                }
                // Above a root there is nothing, so the root is its own parent
                // -- which is what stops `^` held down from producing a path
                // made of `..`.
                Some(_) => {}
                None => kept.push(component),
            },
            other => kept.push(other),
        }
    }
    let out: std::path::PathBuf = kept.iter().collect();
    out.to_string_lossy().to_string()
}

/// Returns PATH named from the directory BASE, both absolute: what follows the
/// part they share, after a `..` for each name of BASE beyond it --
/// `src/main.rs`, `../other/notes.txt`, or `.` for BASE itself. `None` when
/// they share no more than a root, as `/etc/hosts` and `/home/me` do, or
/// nothing at all, as two drives on Windows: a name that climbs to the top of
/// the disk says less than the absolute path it stands for.
///
/// Read by name, as `expand_path_in` reads: `.` and `..` are collapsed first,
/// and no link is followed. Two remote names on the same host are compared by
/// the rules of their paths, where a drive is a root; a remote name and a
/// local one, or two hosts, share nothing.
pub(crate) fn relative_path(path: &std::path::Path, base: &std::path::Path) -> Option<String> {
    use std::path::{Component, PathBuf};
    let (name, from) = (path.to_string_lossy(), base.to_string_lossy());
    match (split_remote(&name), split_remote(&from)) {
        (None, None) => {}
        (Some((host, path)), Some((other, base))) if host == other => {
            let (path, base) = (normalise_remote(path), normalise_remote(base));
            let root = |path: &str| match path {
                _ if is_windows(path) => path[..2].to_string(),
                _ if path.starts_with('/') => "/".to_string(),
                _ => String::new(),
            };
            let (from, to) = (root(&path), root(&base));
            if from != to {
                return None;
            }
            let names = |path: &str, root: &str| -> Vec<String> {
                path[root.len()..]
                    .split('/')
                    .filter(|name| !name.is_empty())
                    .map(str::to_string)
                    .collect()
            };
            let (path, base) = (names(&path, &from), names(&base, &to));
            let shared = path
                .iter()
                .zip(base.iter())
                .take_while(|(one, other)| one == other)
                .count();
            if shared == 0 {
                return None;
            }
            let mut out = vec!["..".to_string(); base.len() - shared];
            out.extend_from_slice(&path[shared..]);
            if out.is_empty() {
                return Some(".".into());
            }
            return Some(out.join("/"));
        }
        _ => return None,
    }
    let path = PathBuf::from(normalise(path));
    let base = PathBuf::from(normalise(base));
    let path: Vec<Component> = path.components().collect();
    let base: Vec<Component> = base.components().collect();
    let shared = path
        .iter()
        .zip(base.iter())
        .take_while(|(one, other)| one == other)
        .count();
    // A root, or a drive, in common is not a place in common.
    let named = path[..shared]
        .iter()
        .any(|component| matches!(component, Component::Normal(_)));
    if !named {
        return None;
    }
    let mut out = PathBuf::new();
    for _ in shared..base.len() {
        out.push(Component::ParentDir);
    }
    for component in &path[shared..] {
        out.push(component);
    }
    if out.as_os_str().is_empty() {
        return Some(".".into());
    }
    Some(out.to_string_lossy().to_string())
}

/// Returns the file at PATH, absolute, as a list of places names it: from
/// BASE, the directory the list was made in, when there is one and
/// [`relative_path`] can name it from there, and in full otherwise. BASE is
/// `None` when `results-path-style` asks for names in full; see
/// [`crate::editor::EditorState::listing_base`].
pub(crate) fn listed_name(path: &str, base: Option<&str>) -> String {
    base.and_then(|base| relative_path(std::path::Path::new(path), std::path::Path::new(base)))
        .unwrap_or_else(|| path.to_string())
}

/// Returns PATH with a trailing separator, so that a name can be joined onto
/// it. A remote home, `/ssh:HOST:`, is a directory already.
pub(crate) fn as_directory(path: &str) -> String {
    if let Some((_, rest)) = split_remote(path) {
        if rest.is_empty() || rest.ends_with(|character| separates(rest, character)) {
            return path.to_string();
        }
        return format!("{path}/");
    }
    if path.ends_with(std::path::is_separator) {
        return path.to_string();
    }
    format!("{path}{}", std::path::MAIN_SEPARATOR)
}

/// Returns PATH without its trailing separator: the directory named as a
/// *file*, which is the form whose parent can be asked for.
///
/// A root keeps its separator: `/` without it is the empty string, and `C:\`
/// without it is `C:`, which names the drive's working directory rather than
/// its root. A remote one too: `/ssh:HOST:/`, `/ssh:HOST:C:/`.
pub(crate) fn without_trailing_separator(path: &str) -> String {
    if let Some((host, rest)) = split_remote(path) {
        let trimmed = rest.trim_end_matches(|character| separates(rest, character));
        if trimmed.is_empty() || (is_windows(rest) && trimmed.len() == 2) {
            return path.to_string();
        }
        return format!("{host}{trimmed}");
    }
    let trimmed = path.trim_end_matches(std::path::is_separator);
    if trimmed.is_empty() || std::path::Path::new(trimmed).parent().is_none() {
        return path.to_string();
    }
    trimmed.to_string()
}

/// Returns the directory part of PATH -- everything up to and including its
/// last separator -- or nothing when PATH names no directory at all.
///
/// Lexical, like Emacs's `file-name-directory`: `"/a/b"` gives `"/a/"` and
/// `"/a/b/"` gives itself, because the question is about the *name*, not about
/// what is on disk. A remote name with no `/` in its path is in the remote
/// home: `"/ssh:dev:x"` gives `"/ssh:dev:"`.
pub(crate) fn directory_part(path: &str) -> Option<String> {
    if let Some((host, rest)) = split_remote(path) {
        let directory = rest
            .rfind(|character| separates(rest, character))
            .map_or("", |cut| &rest[..=cut]);
        return Some(format!("{host}{directory}"));
    }
    let cut = path.rfind(std::path::is_separator)?;
    Some(path[..=cut].to_string())
}

/// Returns the last component of PATH: everything after its last separator.
pub(crate) fn last_component(path: &str) -> String {
    if let Some((_, rest)) = split_remote(path) {
        return rest
            .rfind(|character| separates(rest, character))
            .map_or(rest, |cut| &rest[cut + 1..])
            .to_string();
    }
    match path.rfind(std::path::is_separator) {
        Some(cut) => path[cut + 1..].to_string(),
        None => path.to_string(),
    }
}

/// Splits a part-typed path into the directory to list and the name to match
/// inside it.
///
/// `"/etc/ho"` lists `/etc` looking for `ho`; `"/etc/"` lists `/etc` looking
/// for everything; `"ho"` lists the current directory. The split is on the last
/// separator rather than on `Path::parent`, because a path that ends in a
/// separator means "inside this directory" and `parent` would climb out of it.
/// A remote name splits after its prefix, on `/` alone, or `\` too on
/// Windows: `"/ssh:dev:no"` lists the home over there. One whose host is still typed, `"/ssh:de"`, splits
/// after [`METHOD`], which lists the hosts.
pub(crate) fn split_for_completion(prefix: &str) -> (String, &str) {
    if let Some((host, rest)) = split_remote(prefix) {
        let cut = rest
            .rfind(|character| separates(rest, character))
            .map_or(0, |cut| cut + 1);
        return (format!("{host}{}", &rest[..cut]), &rest[cut..]);
    }
    if let Some(host) = prefix.strip_prefix(METHOD)
        && !host.contains('/')
    {
        return (METHOD.to_string(), host);
    }
    // Any separator the platform recognises, not the character `/`: on Windows
    // a path typed as `C:\\Users\\me\\doc` has no `/` in it at all, and
    // splitting on one would offer completions from the working directory for
    // every path the user typed.
    match prefix.rfind(std::path::is_separator) {
        // Keeping the separator matters at the root: the directory part of
        // `/us` is `/`, and dropping the slash would list the working
        // directory instead.
        Some(cut) => (prefix[..=cut].to_string(), &prefix[cut + 1..]),
        None => (String::new(), prefix),
    }
}

/// Whether a stored path identifies a file without a working directory.
pub(crate) fn absolute_file_name(path: &str) -> bool {
    !path.contains('\0') && (std::path::Path::new(path).is_absolute() || split_remote(path).is_some())
}
