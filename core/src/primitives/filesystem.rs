//! Asking the disk and changing it: whether a path exists, deleting and
//! renaming, walking a tree, keeping an index of one, looking upwards for a
//! name, reading a file whole. A failure is logged and answered with nil, and nothing here asks
//! the user anything. The disk itself is reached through the host of each
//! path, `EditorState::host_of`. Emacs's functions on local files,
//! `directory-files`, `insert-file-contents` and `write-region`, signal
//! Emacs's file errors instead, and refuse a remote name.
//!
//! Design: `doc/architettura-editor.typ, <disco>`.
use super::*;
use crate::editor::file_index::{self, Progress};
use crate::editor::locate::{self, Located, Question};
use crate::host::local::Placement;
use crate::host::{Host, Refusal, Rules};

pub const FILE_EXISTS_P_DOC: &str = "(file-exists-p PATH): Return t when something is at PATH, a \
         broken symbolic link included, nil otherwise. A leading ~ is expanded.";

primitive!(file_exists_p, args, _env, ctx, {
    let (host, path) = ctx.host_of(&path_arg(ctx, args.first())?);
    Ok(bool_exp(host.exists(&path)))
});

pub const FILE_DIRECTORY_P_DOC: &str = "(file-directory-p PATH): Return t when PATH is a \
         directory, or a symbolic link to one, nil otherwise. A leading ~ is expanded.";

primitive!(file_directory_p, args, _env, ctx, {
    let (host, path) = ctx.host_of(&path_arg(ctx, args.first())?);
    Ok(bool_exp(host.is_dir(&path)))
});

pub const DIRECTORY_ENTRY_COUNT_DOC: &str = "(directory-entry-count PATH): Return how many \
         entries the directory PATH holds, not counting . and .. nor what is in its \
         subdirectories, or nil when it is not a readable directory.\n\n\
         Example:\n\
         (directory-entry-count \"/etc\")";

primitive!(directory_entry_count, args, _env, ctx, {
    let path = path_arg(ctx, args.first())?;
    let (host, there) = ctx.host_of(&path);
    match host.entry_count(&there) {
        Ok(count) => Ok(ELispExp::number(count as f64)),
        Err(why) => {
            ctx.log_diagnostic(&format!("Cannot count {path}: {why}"));
            Ok(ELispExp::nil())
        }
    }
});

pub const DELETE_FILE_DOC: &str = "(delete-file PATH &optional RECURSIVE): Delete the file, \
         symbolic link or empty directory at PATH, and return t, or nil when it could not be \
         deleted. A directory with something in it is deleted, with everything under it, only \
         when RECURSIVE is non-nil. A symbolic link is removed, never what it points to. A \
         leading ~ is expanded.\n\n\
         Example:\n\
         (delete-file \"~/build\" t)";

primitive!(delete_file, args, _env, ctx, {
    if args.is_empty() || args.len() > 2 {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 1,
            got: args.len(),
        });
    }
    let path = path_arg(ctx, args.first())?;
    let recursive = args.get(1).is_some_and(|flag| flag.is_truthy());
    let Some((host, there)) = reached(ctx, &path, &format!("Cannot delete {path}")) else {
        return Ok(ELispExp::nil());
    };
    match host.delete(&there, recursive) {
        Ok(()) => Ok(ELispExp::t()),
        Err(why) => {
            ctx.log_diagnostic(&format!("Cannot delete {path}: {why}"));
            Ok(ELispExp::nil())
        }
    }
});

pub const RENAME_FILE_DOC: &str = "(rename-file FROM TO): Rename FROM to TO, which may be in \
         another directory of the same filesystem, never on another machine, and return t, or \
         nil when it failed. An existing TO is not replaced: the rename is refused. A leading ~ \
         is expanded in both.\n\n\
         Example:\n\
         (rename-file \"~/notes.txt\" \"~/notes.md\")";

primitive!(rename_file, args, _env, ctx, {
    exact_arity(args, 2)?;
    let from = path_arg(ctx, args.first())?;
    let to = path_arg(ctx, args.get(1))?;
    let failing = format!("Cannot rename {from} to {to}");
    let (Some((host, from_there)), Some((to_host, to_there))) =
        (reached(ctx, &from, &failing), reached(ctx, &to, &failing))
    else {
        return Ok(ELispExp::nil());
    };
    if !host.same_machine(&to_host) {
        ctx.log_diagnostic(&format!("{failing}: they are on two machines"));
        return Ok(ELispExp::nil());
    }
    match host.rename(&from_there, &to_there) {
        Ok(()) => Ok(ELispExp::t()),
        Err(refusal) => {
            ctx.log_diagnostic(&match refusal {
                Refusal::Failed(why) => format!("Cannot rename {from} to {to}: {why}"),
                _ => format!("Cannot rename {from} to {to}: it already exists"),
            });
            Ok(ELispExp::nil())
        }
    }
});

const RENAME_FILE_CHECKED_DOC: &str = "(rename-file-checked FROM TO VERSION): Rename a local \
    entry only after rechecking VERSION from file-attributes. Return (ok t) or (error KIND MESSAGE). \
    The filesystem must support atomic refusal to replace TO, even a dangling link. The version \
    check precedes the rename and cannot exclude a concurrent replacement of FROM. Linux, macOS and Windows only.";

primitive!(rename_file_checked, args, _env, ctx, {
    use super::file_attributes::{failure, problem, success};
    use crate::paths::{split_remote, without_trailing_separator};
    exact_arity(args, 3)?;
    let from = without_trailing_separator(&path_arg(ctx, args.first())?);
    let to = without_trailing_separator(&path_arg(ctx, args.get(1))?);
    let version = args::text(args.get(2))?;
    if split_remote(&from).is_some()
        || split_remote(&to).is_some()
        || !cfg!(any(windows, target_os = "linux", target_os = "macos"))
    {
        return Ok(problem(
            "unsupported",
            "Checked rename is unavailable on this host",
        ));
    }
    if from == to {
        return Ok(problem(
            "already-exists",
            "Source and destination are identical",
        ));
    }
    let current = match Host::Local.attributes(&from) {
        Ok(a) => a,
        Err(e) => return Ok(failure(e)),
    };
    if current.version.as_deref() != Some(version.as_str()) {
        return Ok(problem("stale", "Source version changed"));
    }
    Ok(match Host::Local.rename(&from, &to) {
        Ok(()) => success(ELispExp::t()),
        Err(Refusal::Exists) => problem("already-exists", "Destination already exists"),
        Err(Refusal::Failed(why)) => failure(why),
        Err(Refusal::Directory | Refusal::IntoItself) => {
            problem("invalid-input", "Invalid destination")
        }
    })
});

pub const COPY_FILE_DOC: &str = "(copy-file FROM TO &optional RECURSIVE): Copy the file FROM \
         to TO, and return t, or nil when it failed. A directory is copied, with everything \
         under it, only when RECURSIVE is non-nil; a symbolic link inside one is copied as a \
         link where the platform has them, never followed. An existing TO is not replaced: the \
         copy is refused. FROM and TO may be on two machines: a file is then read on one and \
         written on the other, and a directory is not copied. A leading ~ is expanded in both.\n\n\
         Example:\n\
         (copy-file \"~/notes.txt\" \"~/notes.bak\")";

primitive!(copy_file, args, _env, ctx, {
    if args.len() < 2 || args.len() > 3 {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 2,
            got: args.len(),
        });
    }
    let from = path_arg(ctx, args.first())?;
    let to = path_arg(ctx, args.get(1))?;
    let recursive = args.get(2).is_some_and(|flag| flag.is_truthy());
    let failing = format!("Cannot copy {from} to {to}");
    let (Some((host, from_there)), Some((to_host, to_there))) =
        (reached(ctx, &from, &failing), reached(ctx, &to, &failing))
    else {
        return Ok(ELispExp::nil());
    };
    let copied = if host.same_machine(&to_host) {
        host.copy(&from_there, &to_there, recursive)
    } else {
        host.copy_to(&from_there, &to_host, &to_there)
    };
    match copied {
        Ok(()) => Ok(ELispExp::t()),
        Err(refusal) => {
            ctx.log_diagnostic(&match refusal {
                Refusal::Exists => format!("Cannot copy {from} to {to}: it already exists"),
                Refusal::Directory => {
                    format!("Cannot copy {from}: it is a directory, and the copy was not recursive")
                }
                Refusal::IntoItself => format!("Cannot copy {from} into itself"),
                Refusal::Failed(why) => format!("Cannot copy {from} to {to}: {why}"),
            });
            Ok(ELispExp::nil())
        }
    }
});

const SET_FILE_MODES_DOC: &str = "(set-file-modes PATH MODE): Set the Unix permission bits of a \
    readable local regular file or directory. Reject symbolic links. MODE is an integer from \
    0 to 4095. On Windows only 0444 (read-only) and 0666 (clear read-only) are supported \
    on regular files. Return (ok t) or (error KIND MESSAGE).";

primitive!(set_file_modes, args, _env, ctx, {
    exact_arity(args, 2)?;
    let path = crate::paths::without_trailing_separator(&path_arg(ctx, args.first())?);
    let mode = match args[1] {
        ELispExp::Number(n) if (0.0..=4095.0).contains(&n) && n.fract() == 0.0 => n as u32,
        _ => return Err(args::out_of_range(args)),
    };
    Ok(set_modes(&path, mode))
});

fn set_modes<B: BufferTrait>(path: &str, mode: u32) -> ELispExp<B> {
    #[cfg(any(unix, windows))]
    if crate::paths::split_remote(path).is_none() {
        return mutation(crate::host::local::set_modes(path, mode));
    }
    #[cfg(not(any(unix, windows)))]
    let _ = (path, mode);
    super::file_attributes::problem(
        "unsupported",
        "Changing permissions requires a local Unix or Windows path",
    )
}

#[cfg(any(unix, windows))]
fn mutation<B: BufferTrait>(result: std::io::Result<()>) -> ELispExp<B> {
    match result {
        Ok(()) => super::file_attributes::success(ELispExp::t()),
        Err(e) => super::file_attributes::failure(e),
    }
}

fn link<B: BufferTrait>(target: &str, name: &str, symbolic: bool) -> ELispExp<B> {
    #[cfg(unix)]
    if crate::paths::split_remote(target).is_none() && crate::paths::split_remote(name).is_none() {
        return mutation(crate::host::local::create_link(target, name, symbolic));
    }
    #[cfg(not(unix))]
    let _ = (target, name, symbolic);
    super::file_attributes::problem("unsupported", "Creating links requires local Unix paths")
}

const MAKE_SYMBOLIC_LINK_DOC: &str = "(make-symbolic-link TARGET NAME): Make a local Unix symbolic \
    link NAME containing TARGET verbatim. Relative targets are relative to the link. Never replace \
    any entry. Return (ok t) or (error KIND MESSAGE).";

primitive!(make_symbolic_link, args, _env, ctx, {
    exact_arity(args, 2)?;
    let target = args::text(args.first())?;
    let name = path_arg(ctx, args.get(1))?;
    Ok(link(&target, &name, true))
});

const ADD_NAME_TO_FILE_DOC: &str = "(add-name-to-file FILE NAME): Make NAME a hard link to an \
    existing local Unix regular file FILE. Never replace an entry. Return (ok t) or (error KIND MESSAGE).";

primitive!(add_name_to_file, args, _env, ctx, {
    exact_arity(args, 2)?;
    let target = path_arg(ctx, args.first())?;
    let name = path_arg(ctx, args.get(1))?;
    Ok(link(&target, &name, false))
});

pub const MAKE_DIRECTORY_DOC: &str = "(make-directory PATH &optional PARENTS): Make the \
         directory PATH, and return t, or nil when it could not be made. With PARENTS non-nil \
         the directories above it that are missing are made too, and a directory already at \
         PATH is no error. A leading ~ is expanded.\n\n\
         Example:\n\
         (make-directory \"~/build/out\" t)";

primitive!(make_directory, args, _env, ctx, {
    if args.is_empty() || args.len() > 2 {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 1,
            got: args.len(),
        });
    }
    let path = path_arg(ctx, args.first())?;
    let parents = args.get(1).is_some_and(|flag| flag.is_truthy());
    let Some((host, there)) = reached(ctx, &path, &format!("Cannot make {path}")) else {
        return Ok(ELispExp::nil());
    };
    match host.make_dir(&there, parents) {
        Ok(()) => Ok(ELispExp::t()),
        Err(why) => {
            ctx.log_diagnostic(&format!("Cannot make {path}: {why}"));
            Ok(ELispExp::nil())
        }
    }
});

/// The host PATH is on and its path there, its `~` that host's home; `None`,
/// logged after FAILING, while the host is connecting, which these do not
/// wait for (`files::connected_host`).
fn reached<B: BufferTrait>(
    ctx: &EditorState<B>,
    path: &str,
    failing: &str,
) -> Option<(Host, String)> {
    match super::files::connected_host(ctx, path) {
        Ok((_, host, there)) => Some((host, there)),
        Err(why) => {
            ctx.log_diagnostic(&format!("{failing}: {why}"));
            None
        }
    }
}

/// Reads a path argument: a string, expanded, so that every one of these
/// takes `~`.
pub(super) fn path_arg<B: BufferTrait>(
    ctx: &EditorState<B>,
    arg: Option<&ELispExp<B>>,
) -> Result<String, EvalError<EditorState<B>>> {
    match arg {
        Some(ELispExp::String(path)) => Ok(ctx.expand_path(path)),
        other => Err(EvalError::WrongArgumentType {
            expected: "String".into(),
            got: other.cloned().unwrap_or_else(ELispExp::nil),
        }),
    }
}

/// Returns `t` or `nil`, since Lisp has no booleans of its own.
fn bool_exp<B: BufferTrait>(yes: bool) -> ELispExp<B> {
    if yes { ELispExp::t() } else { ELispExp::nil() }
}

pub const DIRECTORY_FILES_RECURSIVE_DOC: &str = "(directory-files-recursive &optional DIRECTORY \
         LIMIT PRUNE SUFFIXES): Return (TRUNCATED PATHS): the files under DIRECTORY, the working \
         directory by default, as a sorted list of paths relative to it, and whether the walk \
         stopped at LIMIT files, 10000 by default. The directory names in PRUNE are not entered \
         at any depth, and files ending in one of SUFFIXES are left out and not counted. \
         Directories that cannot be read are skipped, and symbolic links are listed, not \
         followed.\n\n\
         Example:\n\
         (directory-files-recursive \".\" 5000 '(\".git\" \"target\") '(\".o\"))";

primitive!(directory_files_recursive, args, _env, ctx, {
    if args.len() > 4 {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 4,
            got: args.len(),
        });
    }
    let directory = match args.first() {
        None => ".".to_string(),
        Some(exp) if exp.is_nil() => ".".to_string(),
        Some(ELispExp::String(path)) => path.to_string(),
        Some(other) => {
            return Err(EvalError::WrongArgumentType {
                expected: "String".into(),
                got: other.clone(),
            });
        }
    };
    let limit = match args.get(1) {
        None => 10000,
        Some(exp) if exp.is_nil() => 10000,
        Some(ELispExp::Number(n)) if *n >= 0.0 => *n as usize,
        Some(other) => {
            return Err(EvalError::WrongArgumentType {
                expected: "a non-negative Number".into(),
                got: other.clone(),
            });
        }
    };
    let mut prune = std::collections::HashSet::new();
    if let Some(list) = args.get(2)
        && !list.is_nil()
    {
        for name in list.iter() {
            match name {
                ELispExp::String(s) => {
                    prune.insert(s.to_string());
                }
                other => {
                    return Err(EvalError::WrongArgumentType {
                        expected: "String".into(),
                        got: other.clone(),
                    });
                }
            }
        }
    }

    let mut suffixes: Vec<String> = Vec::new();
    if let Some(list) = args.get(3)
        && !list.is_nil()
    {
        for suffix in list.iter() {
            match suffix {
                ELispExp::String(s) => suffixes.push(s.to_string()),
                other => {
                    return Err(EvalError::WrongArgumentType {
                        expected: "String".into(),
                        got: other.clone(),
                    });
                }
            }
        }
    }

    let (host, root) = ctx.host_of(&ctx.expand_path(&directory));
    if !host.is_dir(&root) {
        ctx.log_diagnostic(&format!("Cannot walk {directory}: not a directory"));
        return Ok(ELispExp::nil());
    }
    let (paths, truncated) = host.walk_files(&root, &prune, &suffixes, limit, &|| true);
    // Charged for what it found, not for the one call it was: fuel is there
    // to bound time, and a walk the meter does not see makes a loop of walks
    // that the guard never stops. The rule is written at `expect_list`, in
    // `risp::base`.
    ctx.consume_fuel(u32::try_from(paths.len()).unwrap_or(u32::MAX))?;
    Ok(ELispExp::proper_list(vec![
        bool_exp(truncated),
        ELispExp::proper_list(paths.into_iter().map(ELispExp::string).collect()),
    ]))
});

pub const READ_FILE_TO_STRING_DOC: &str = "(read-file-to-string PATH): Return the contents of the \
         file at PATH as a string, without making a buffer for it, or nil when it cannot be read \
         or its host is still connecting. A file that is not UTF-8 is read as windows-1252. A leading ~ is expanded.\n\n\
         Example:\n\
         (read-file-to-string \"~/.gitignore\")";

primitive!(read_file_to_string, args, _env, ctx, {
    let path = path_arg(ctx, args.first())?;
    let (host, there) = match super::files::connected_host(ctx, &path) {
        Ok((_, host, there)) => (host, there),
        Err(why) => {
            ctx.log_diagnostic(&format!("Cannot read {path}: {why}"));
            return Ok(ELispExp::nil());
        }
    };
    match host.read_to_string(&there) {
        Ok(contents) => Ok(ELispExp::string(contents)),
        Err(why) => {
            ctx.log_diagnostic(&format!("Cannot read {path}: {why}"));
            Ok(ELispExp::nil())
        }
    }
});

pub const LOCATE_DOMINATING_FILE_DOC: &str = "(locate-dominating-file DIRECTORY NAMES &optional \
         WHICH): Return the nearest directory, from DIRECTORY upwards and DIRECTORY included, \
         that holds one of NAMES, or nil when none does up to the root. NAMES is a file name or \
         a list of them, and DIRECTORY the working directory when nil. WHICH 'topmost asks for \
         the highest such directory instead. The answer ends in a separator and is remembered \
         until `locate-dominating-file-forget'. A disk that does not answer within \
         `locate-dominating-file-timeout' seconds gives 'timeout.\n\n\
         Example:\n\
         (locate-dominating-file \"~/src/app/lib\" '(\".git\" \"Makefile\"))";

primitive!(locate_dominating_file, args, env, ctx, {
    if args.is_empty() || args.len() > 3 {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 2,
            got: args.len(),
        });
    }
    let start = match args.first() {
        Some(exp) if exp.is_nil() => ctx.expand_path("."),
        other => path_arg(ctx, other)?,
    };
    let mut names = Vec::new();
    match args.get(1) {
        Some(name @ ELispExp::String(_)) => names.push(marker_name(name)?),
        Some(list) if list.is_nil() || matches!(list, ELispExp::Cons(..)) => {
            for name in list.iter() {
                names.push(marker_name(&name)?);
            }
        }
        other => {
            return Err(EvalError::WrongArgumentType {
                expected: "a String or a list of them".into(),
                got: other.cloned().unwrap_or_else(ELispExp::nil),
            });
        }
    }
    let topmost = match args.get(2) {
        None => false,
        Some(exp) if exp.is_nil() => false,
        Some(ELispExp::Symbol(which)) if &**which == "nearest" => false,
        Some(ELispExp::Symbol(which)) if &**which == "topmost" => true,
        Some(other) => {
            return Err(EvalError::WrongArgumentType {
                expected: "nearest or topmost".into(),
                got: other.clone(),
            });
        }
    };
    if names.is_empty() {
        return Ok(ELispExp::nil());
    }
    let question = Question {
        start,
        names,
        topmost,
    };
    let (host, _) = ctx.host_of(&question.start);
    Ok(match ctx.locate(question, locate::timeout(&env), host) {
        Located::Known(Some(directory)) => ELispExp::string(directory),
        Located::Known(None) => ELispExp::nil(),
        Located::Unanswered => ELispExp::symbol("timeout".into()),
    })
});

/// Reads one of the names `locate-dominating-file' looks for: a string that
/// is not empty and not absolute, since it is joined to each directory.
fn marker_name<B: BufferTrait>(name: &ELispExp<B>) -> Result<String, EvalError<EditorState<B>>> {
    match name {
        ELispExp::String(name) if !name.is_empty() && !std::path::Path::new(&**name).has_root() => {
            Ok(name.to_string())
        }
        other => Err(EvalError::WrongArgumentType {
            expected: "a relative file name".into(),
            got: other.clone(),
        }),
    }
}

pub const LOCATE_DOMINATING_FILE_FORGET_DOC: &str = "(locate-dominating-file-forget &optional \
         DIRECTORY): Forget what `locate-dominating-file' remembers for the searches that \
         started in DIRECTORY or under it, or for all of them when DIRECTORY is nil, and \
         return how many answers were forgotten. To call after creating or deleting one of the \
         names searched for.\n\n\
         Example:\n\
         (locate-dominating-file-forget \"~/src/app\")";

primitive!(locate_dominating_file_forget, args, _env, ctx, {
    if args.len() > 1 {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 1,
            got: args.len(),
        });
    }
    let directory = match args.first() {
        None => None,
        Some(exp) if exp.is_nil() => None,
        some => Some(path_arg(ctx, some)?),
    };
    let forgotten = ctx.forget_located(directory.as_deref());
    Ok(ELispExp::number(forgotten as f64))
});

pub const LOCATE_DOMINATING_FILE_GENERATION_DOC: &str = "(locate-dominating-file-generation): \
         Return a number that changes each time `locate-dominating-file-forget' is called. Keep \
         it beside something computed from what `locate-dominating-file' answered: while the \
         number is the same, so are the answers.\n\n\
         Example:\n\
         (setq roots-seen (locate-dominating-file-generation))";

primitive!(locate_dominating_file_generation, args, _env, ctx, {
    if !args.is_empty() {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 0,
            got: args.len(),
        });
    }
    // A float holds every integer up to 2^53: more forgettings than a run sees.
    Ok(ELispExp::number(ctx.located_generation() as f64))
});

pub const FILE_INDEX_DOC: &str = "(file-index DIRECTORY &optional EXCLUDE IGNORE-FILES LIMIT): \
         Return (STATE PATHS), the files found so far under DIRECTORY, the working directory \
         when nil, as paths relative to it, without waiting for the disk. The first call starts \
         a walk in the background: STATE is walking until it ends, then complete, or truncated \
         at LIMIT files, 100000 by default. EXCLUDE is a list of lines in the syntax of a \
         .gitignore; IGNORE-FILES names the files whose lines count in their directory and \
         below. The index is kept, and walked again after `file-index-max-age' seconds.\n\n\
         Example:\n\
         (file-index \"~/src\" '(\".git/\" \"*.o\") '(\".gitignore\"))";

primitive!(file_index, args, env, ctx, {
    if args.is_empty() || args.len() > 4 {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 1,
            got: args.len(),
        });
    }
    let root = match args.first() {
        Some(exp) if exp.is_nil() => ctx.expand_path("."),
        other => path_arg(ctx, other)?,
    };
    let limit = match args.get(3) {
        None => file_index::DEFAULT_LIMIT,
        Some(exp) if exp.is_nil() => file_index::DEFAULT_LIMIT,
        Some(ELispExp::Number(n)) if *n >= 0.0 => *n as usize,
        Some(other) => {
            return Err(EvalError::WrongArgumentType {
                expected: "a non-negative Number".into(),
                got: other.clone(),
            });
        }
    };
    let rules = Rules {
        exclude: strings(args.get(1))?,
        ignore_files: strings(args.get(2))?,
        limit,
    };
    let indexed = ctx.file_index(&root, &rules, file_index::max_age(&env));
    // Charged for what it hands over, as `directory-files-recursive' is.
    ctx.consume_fuel(u32::try_from(indexed.paths.len()).unwrap_or(u32::MAX))?;
    let state = match indexed.progress {
        Progress::Walking => "walking",
        Progress::Complete => "complete",
        Progress::Truncated => "truncated",
    };
    Ok(ELispExp::proper_list(vec![
        ELispExp::symbol(state.into()),
        ELispExp::proper_list(
            indexed
                .paths
                .iter()
                .map(|path| ELispExp::string(path.to_string()))
                .collect(),
        ),
    ]))
});

/// Reads a list of strings, nil or absent being the empty one.
fn strings<B: BufferTrait>(
    list: Option<&ELispExp<B>>,
) -> Result<Vec<String>, EvalError<EditorState<B>>> {
    let mut out = Vec::new();
    if let Some(list) = list
        && !list.is_nil()
    {
        if !matches!(list, ELispExp::Cons(..)) {
            return Err(EvalError::WrongArgumentType {
                expected: "a list of Strings".into(),
                got: list.clone(),
            });
        }
        for item in list.iter() {
            match item {
                ELispExp::String(s) => out.push(s.to_string()),
                other => {
                    return Err(EvalError::WrongArgumentType {
                        expected: "String".into(),
                        got: other,
                    });
                }
            }
        }
    }
    Ok(out)
}

pub const FILE_INDEX_FORGET_DOC: &str = "(file-index-forget &optional DIRECTORY): Drop the \
         indexes `file-index' keeps for DIRECTORY and the directories under it, or all of them \
         when DIRECTORY is nil, stopping their walks, and return how many were dropped. The \
         next `file-index' walks again from the start.\n\n\
         Example:\n\
         (file-index-forget \"~/src\")";

primitive!(file_index_forget, args, _env, ctx, {
    if args.len() > 1 {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 1,
            got: args.len(),
        });
    }
    let directory = match args.first() {
        None => None,
        Some(exp) if exp.is_nil() => None,
        some => Some(path_arg(ctx, some)?),
    };
    Ok(ELispExp::number(
        ctx.forget_file_index(directory.as_deref()) as f64,
    ))
});

// ---------------------------------------------------------------------------
// Emacs's functions on local files, synchronous and with Emacs's errors
// ---------------------------------------------------------------------------

/// Returns the message of WHY without the number the system gives it:
/// "No such file or directory", as Emacs writes it.
fn io_message(why: &std::io::Error) -> String {
    let text = why.to_string();
    match text.rfind(" (os error ") {
        Some(at) => text[..at].to_string(),
        None => text,
    }
}

/// Returns Emacs's error for DOING to the file NAME, which failed with WHY:
/// `file-missing` when nothing is there, `file-already-exists` when
/// something is and should not be, `file-error` otherwise; with (DOING
/// MESSAGE NAME) as data.
fn file_error<B: BufferTrait>(
    doing: &str,
    why: &std::io::Error,
    name: &str,
) -> EvalError<EditorState<B>> {
    let (condition, message) = match why.kind() {
        std::io::ErrorKind::NotFound => ("file-missing", io_message(why)),
        std::io::ErrorKind::AlreadyExists => ("file-already-exists", "File exists".into()),
        _ => ("file-error", io_message(why)),
    };
    let name = ELispExp::string(name.into());
    let data = match condition {
        "file-already-exists" => vec![ELispExp::string(message), name],
        _ => vec![
            ELispExp::string(doing.into()),
            ELispExp::string(message),
            name,
        ],
    };
    EvalError::Signal {
        symbol: ELispExp::symbol(condition.into()),
        data: ELispExp::proper_list(data),
    }
}

/// Refuses a remote NAME: these functions read and write the disk where the
/// editor runs, at once, which a remote host cannot be asked to do.
fn local_only<B: BufferTrait>(name: &str, doing: &str) -> Result<(), EvalError<EditorState<B>>> {
    if crate::paths::split_remote(name).is_none() {
        return Ok(());
    }
    Err(EvalError::Signal {
        symbol: ELispExp::symbol("file-error".into()),
        data: ELispExp::proper_list(vec![
            ELispExp::string(doing.into()),
            ELispExp::string("Not a local file".into()),
            ELispExp::string(name.into()),
        ]),
    })
}

/// Fails with `wrong-number-of-arguments` unless ARGS holds from LEAST to
/// MOST of them.
fn arity<B: BufferTrait>(
    args: &[ELispExp<B>],
    least: usize,
    most: usize,
) -> Result<(), EvalError<EditorState<B>>> {
    if (least..=most).contains(&args.len()) {
        Ok(())
    } else {
        Err(EvalError::WrongNumberOfArguments {
            expected: least,
            got: args.len(),
        })
    }
}

/// Returns ARG as a count or an offset, a whole number not below 0; `None`
/// when it is absent or nil.
fn natural_or_nil<B: BufferTrait>(
    arg: Option<&ELispExp<B>>,
) -> Result<Option<usize>, EvalError<EditorState<B>>> {
    match arg {
        None => Ok(None),
        Some(nil) if nil.is_nil() => Ok(None),
        // `as` saturates a number past what a `usize` holds.
        Some(ELispExp::Number(n)) if n.fract() == 0.0 && *n >= 0.0 => Ok(Some(*n as usize)),
        Some(other) => Err(EvalError::WrongArgumentType {
            expected: "Natural number".into(),
            got: other.clone(),
        }),
    }
}

pub const FILE_READABLE_P_DOC: &str = "(file-readable-p FILENAME): Return t when the file or \
         directory FILENAME can be read, nil otherwise. On a remote host, t when it is there. \
         A leading ~ is expanded.";

primitive!(file_readable_p, args, _env, ctx, {
    exact_arity(args, 1)?;
    let (host, path) = ctx.host_of(&path_arg(ctx, args.first())?);
    Ok(bool_exp(match host {
        Host::Local => crate::host::local::readable(&path),
        Host::Remote(_) => host.exists(&path),
    }))
});

pub const DIRECTORY_FILES_DOC: &str = "(directory-files DIRECTORY &optional FULL MATCH NOSORT \
         COUNT): Return the names in the local DIRECTORY, . and .. included, sorted: in full \
         when FULL is non-nil, only those MATCH matches, in `string-match''s syntax, when it is \
         given, in the order the system lists them when NOSORT is non-nil, and no more than \
         COUNT of them. A directory that cannot be listed signals file-error, file-missing when \
         it is not there.\n\n\
         Example:\n\
         (directory-files \"~/notes\" nil \"\\\\.txt$\")";

primitive!(directory_files, args, _env, ctx, {
    arity(args, 1, 5)?;
    let directory = path_arg(ctx, args.first())?;
    local_only(&directory, "Opening directory")?;
    let full = args.get(1).is_some_and(|full| !full.is_nil());
    let pattern = match args.get(2) {
        Some(ELispExp::String(pattern)) => Some(super::match_data::compiled(pattern)?),
        Some(nil) if nil.is_nil() => None,
        None => None,
        Some(other) => {
            return Err(EvalError::WrongArgumentType {
                expected: "String".into(),
                got: other.clone(),
            });
        }
    };
    let sorted = !args.get(3).is_some_and(|nosort| !nosort.is_nil());
    let count = natural_or_nil(args.get(4))?;
    let entries = crate::host::local::entry_names(&directory)
        .map_err(|why| file_error("Opening directory", &why, &directory))?;
    let mut names = vec![".".to_string(), "..".to_string()];
    names.extend(entries);
    ctx.consume_fuel(u32::try_from(names.len()).unwrap_or(u32::MAX))?;
    if let Some(pattern) = pattern {
        names.retain(|name| pattern.is_match(name));
    }
    if let Some(count) = count {
        names.truncate(count);
    }
    if sorted {
        names.sort_unstable();
    }
    let base = crate::paths::as_directory(&directory);
    Ok(ELispExp::proper_list(
        names
            .into_iter()
            .map(|name| ELispExp::string(if full { format!("{base}{name}") } else { name }))
            .collect(),
    ))
});

/// Refuses VISIT: a buffer visits a file through `find-file` and
/// `write-file`, which keep what visiting a file needs.
fn no_visit<B: BufferTrait>(
    function: &str,
    visit: Option<&ELispExp<B>>,
    refused: impl Fn(&ELispExp<B>) -> bool,
) -> Result<(), EvalError<EditorState<B>>> {
    match visit.filter(|visit| refused(visit)) {
        Some(_) => Err(EvalError::Signal {
            symbol: ELispExp::symbol("error".into()),
            data: ELispExp::proper_list(vec![ELispExp::string(format!(
                "{function}: VISIT is not taken here; find-file and write-file visit a file"
            ))]),
        }),
        None => Ok(()),
    }
}

pub const INSERT_FILE_CONTENTS_DOC: &str = "(insert-file-contents FILENAME &optional VISIT BEG END \
         REPLACE): Insert the text of the local file FILENAME after point, read as `find-file' \
         reads it, UTF-8 or else windows-1252 with its line ends made newlines, and return \
         (ABSOLUTE-NAME CHARACTERS). BEG and END are byte offsets in the file, from 0; with \
         REPLACE the text replaces the accessible part of the buffer, point kept within it. \
         VISIT is not taken: find-file visits a file. A file that cannot be read signals \
         file-error, file-missing when it is not there; a read-only buffer refuses and says \
         so.\n\n\
         Example:\n\
         (insert-file-contents \"~/.signature\")";

primitive!(insert_file_contents, args, _env, ctx, {
    arity(args, 1, 5)?;
    let path = path_arg(ctx, args.first())?;
    no_visit("insert-file-contents", args.get(1), |visit| !visit.is_nil())?;
    local_only(&path, "Opening input file")?;
    let begin = natural_or_nil(args.get(2))?;
    let end = natural_or_nil(args.get(3))?;
    let replace = args.get(4).is_some_and(|replace| !replace.is_nil());
    let bytes = crate::host::disk::read(&path)
        .map_err(|why| file_error("Opening input file", &why, &path))?;
    let to = end.map_or(bytes.len(), |end| end.min(bytes.len()));
    let from = begin.unwrap_or(0).min(to);
    let text = crate::buffer::coding::decode(&bytes[from..to]).0;
    ctx.consume_fuel(walk_fuel(text.len()))?;
    let inserted = text.chars().count();
    let happened = ctx.with_current_buffer_mut(|buf| {
        let point = buf.text.cursor_pos_1d();
        if replace {
            let (begv, zv) = (buf.begv(), buf.zv());
            if !super::edits::delete_range(buf, begv, zv)
                || !super::edits::insert_text(buf, begv, &text)
            {
                return false;
            }
            super::movement::goto_offset(&mut buf.text, point.min(begv + inserted));
        } else {
            if !super::edits::insert_text(buf, point, &text) {
                return false;
            }
            super::movement::goto_offset(&mut buf.text, point);
        }
        true
    });
    if !happened {
        return Ok(super::edits::edited(ctx, false));
    }
    Ok(ELispExp::proper_list(vec![
        ELispExp::string(path),
        ELispExp::number(inserted as f64),
    ]))
});

/// Returns ARG as a position of the current buffer's text, from 0 to LEN,
/// rounded down; `None` outside it.
fn region_bound<B: BufferTrait>(
    arg: &ELispExp<B>,
    len: usize,
) -> Result<Option<usize>, EvalError<EditorState<B>>> {
    match arg {
        ELispExp::Number(n) if n.is_finite() => {
            let n = n.floor();
            Ok((n >= 0.0 && n <= len as f64).then_some(n as usize))
        }
        other => Err(EvalError::WrongArgumentType {
            expected: "Number".into(),
            got: other.clone(),
        }),
    }
}

pub const WRITE_REGION_DOC: &str = "(write-region START END FILENAME &optional APPEND VISIT \
         LOCKNAME MUSTBENEW): Write the current buffer's text from START to END, the whole \
         buffer when START is nil, narrowed or not, or START itself when it is a string, to the \
         local file FILENAME, in UTF-8 with newlines, and return nil. APPEND non-nil adds to \
         the end of the file, a number writes from that byte offset; MUSTBENEW non-nil refuses \
         a file that exists, with file-already-exists, where Emacs may ask. Wrote FILENAME is \
         said unless VISIT is non-nil; VISIT t or a string is not taken, write-file visits a \
         file. LOCKNAME is accepted and changes nothing. A file that cannot be written \
         signals file-error.\n\n\
         Example:\n\
         (write-region (point-min) (point-max) \"/tmp/copy.txt\")";

primitive!(write_region, args, _env, ctx, {
    arity(args, 3, 7)?;
    let path = path_arg(ctx, args.get(2))?;
    no_visit("write-region", args.get(4), |visit| {
        matches!(visit, ELispExp::String(_))
            || matches!(visit, ELispExp::Symbol(visit) if visit.as_str() == "t")
    })?;
    local_only(&path, "Opening output file")?;
    let text = match &args[0] {
        ELispExp::String(text) => text.to_string(),
        start if start.is_nil() => ctx.with_current_buffer(|buf| buf.text.to_string()),
        start => ctx.with_current_buffer(|buf| {
            let len = buf.text.len();
            match (region_bound(start, len)?, region_bound(&args[1], len)?) {
                (Some(a), Some(b)) => Ok(buf.text.slice(a.min(b), a.max(b))),
                _ => Err(super::args::out_of_range(&args[..2])),
            }
        })?,
    };
    ctx.consume_fuel(walk_fuel(text.len()))?;
    let at = match args.get(3) {
        Some(ELispExp::Number(_)) => natural_or_nil(args.get(3))?,
        _ => None,
    };
    let placement = match at {
        Some(at) => Placement::At(at as u64),
        None if args.get(3).is_some_and(|append| !append.is_nil()) => Placement::Append,
        None => Placement::Replace,
    };
    let exclusive = args.get(6).is_some_and(|new| !new.is_nil());
    let written = crate::host::local::write_region(&path, text.as_bytes(), placement, exclusive);
    written.map_err(|why| file_error("Opening output file", &why, &path))?;
    if args.get(4).is_none_or(|visit| visit.is_nil()) {
        ctx.set_echo_message(&format!("Wrote {path}"));
    }
    Ok(ELispExp::nil())
});

/// Registers the primitives that ask the disk and change it.
///
/// Called by [`super::install_primitives`].
pub(super) fn install<B: BufferTrait>(into: &Registry<B>) {
    // Functions, not commands: a person deletes files from a listing, which
    // shows what is there and asks about it.
    into.function("file-exists-p", file_exists_p, FILE_EXISTS_P_DOC);
    into.function("file-directory-p", file_directory_p, FILE_DIRECTORY_P_DOC);
    into.function("file-readable-p", file_readable_p, FILE_READABLE_P_DOC);
    into.function("directory-files", directory_files, DIRECTORY_FILES_DOC);
    into.function(
        "insert-file-contents",
        insert_file_contents,
        INSERT_FILE_CONTENTS_DOC,
    );
    into.function("write-region", write_region, WRITE_REGION_DOC);
    into.function(
        "directory-entry-count",
        directory_entry_count,
        DIRECTORY_ENTRY_COUNT_DOC,
    );
    into.function("delete-file", delete_file, DELETE_FILE_DOC);
    into.function(
        "rename-file-checked",
        rename_file_checked,
        RENAME_FILE_CHECKED_DOC,
    );
    into.function("rename-file", rename_file, RENAME_FILE_DOC);
    into.function("copy-file", copy_file, COPY_FILE_DOC);
    into.function("set-file-modes", set_file_modes, SET_FILE_MODES_DOC);
    into.function(
        "make-symbolic-link",
        make_symbolic_link,
        MAKE_SYMBOLIC_LINK_DOC,
    );
    into.function("add-name-to-file", add_name_to_file, ADD_NAME_TO_FILE_DOC);
    into.function("make-directory", make_directory, MAKE_DIRECTORY_DOC);
    into.function(
        "directory-files-recursive",
        directory_files_recursive,
        DIRECTORY_FILES_RECURSIVE_DOC,
    );
    into.function("file-index", file_index, FILE_INDEX_DOC);
    into.function(
        "file-index-forget",
        file_index_forget,
        FILE_INDEX_FORGET_DOC,
    );
    into.function(
        "locate-dominating-file",
        locate_dominating_file,
        LOCATE_DOMINATING_FILE_DOC,
    );
    into.function(
        "locate-dominating-file-forget",
        locate_dominating_file_forget,
        LOCATE_DOMINATING_FILE_FORGET_DOC,
    );
    into.function(
        "locate-dominating-file-generation",
        locate_dominating_file_generation,
        LOCATE_DOMINATING_FILE_GENERATION_DOC,
    );
    into.function(
        "read-file-to-string",
        read_file_to_string,
        READ_FILE_TO_STRING_DOC,
    );
}
