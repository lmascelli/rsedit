//! File names from Lisp: `list-dir`, `file-name-completions`,
//! `expand-file-name` and the functions that take a name apart, over the
//! helpers in [`crate::paths`]; and the
//! working directory, `working-directory`, `cd`, `pwd` and `with-directory`,
//! over [`crate::editor::EditorState::working_directory`].
//!
//! Design: `doc/architettura-editor.typ, <nomi-file>`.
use super::*;
use crate::editor::DirectoryScope;
use crate::paths::{
    as_directory, directory_part, expand_path_in, last_component, without_trailing_separator,
};

pub const LIST_DIR_DOC: &str = "(list-dir &optional DIRECTORY ORDER): Return the names in \
         DIRECTORY, the working directory by default, as a sorted list of strings with a / after \
         each subdirectory; . and .. are left out. ORDER is name, the default, for one \
         alphabetical run, or type for the subdirectories first. A leading ~ is expanded, and a \
         directory that cannot be read gives nil.\n\n\
         Example:\n\
         (list-dir \"/etc\" 'type)";

primitive!(list_dir, args, _env, ctx, {
    if args.len() > 2 {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 2,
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
    let dirs_first = match args.get(1) {
        None => false,
        Some(exp) if exp.is_nil() => false,
        Some(ELispExp::Symbol(order)) if order.as_str() == "type" => true,
        Some(ELispExp::Symbol(order)) if order.as_str() == "name" => false,
        Some(other) => {
            return Err(EvalError::WrongArgumentType {
                expected: "'name or 'type".into(),
                got: other.clone(),
            });
        }
    };
    let (host, there) = ctx.host_of(&ctx.expand_path(&directory));
    match host.list_dir(&there, dirs_first) {
        Ok(names) => Ok(ELispExp::proper_list(
            names.into_iter().map(ELispExp::string).collect(),
        )),
        Err(why) => {
            ctx.log_diagnostic(&format!("Cannot list {directory}: {why}"));
            Ok(ELispExp::nil())
        }
    }
});

pub const FILE_NAME_COMPLETIONS_DOC: &str = "(file-name-completions PREFIX &optional \
         DIRECTORY): Return the paths PREFIX completes to, as Tab offers them for a file name: \
         the entries of PREFIX's directory that begin with the name after it, each after that \
         directory as PREFIX writes it, sorted, a / after each subdirectory, those that begin \
         with a dot once the name typed does; after /ssh:, the hosts `remote-hosts' names. A \
         relative PREFIX is read in DIRECTORY, or the working directory; a leading ~ is \
         expanded, and a directory that cannot be read gives nil.\n\n\
         Example:\n\
         (file-name-completions \"src/ma\")   => (\"src/main.rs\" \"src/managers/\")";

// What `f` in a command's spec completes with, for any other prompt or
// source: one rule for which files a part-typed name can become.
primitive!(file_name_completions, args, env, ctx, {
    if args.is_empty() || args.len() > 2 {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 2,
            got: args.len(),
        });
    }
    let ELispExp::String(prefix) = &args[0] else {
        return Err(EvalError::WrongArgumentType {
            expected: "String".into(),
            got: args[0].clone(),
        });
    };
    let base = match args.get(1) {
        None => ctx.default_directory(),
        Some(exp) if exp.is_nil() => ctx.default_directory(),
        // Expanded, as `expand-file-name' expands its own: a relative or
        // `~' DIRECTORY is read from the working directory too.
        Some(ELispExp::String(directory)) => ctx.expand_path(directory),
        Some(other) => {
            return Err(EvalError::WrongArgumentType {
                expected: "String or nil".into(),
                got: other.clone(),
            });
        }
    };
    let (host, _) = ctx.host_of(&expand_path_in(prefix, std::path::Path::new(&base)));
    Ok(ELispExp::proper_list(
        host.file_completions(prefix, &base, || remote_hosts(&env, ctx))
            .into_iter()
            .map(ELispExp::string)
            .collect(),
    ))
});

/// The hosts a name after `/ssh:` is completed among: what `remote-hosts`
/// answers, its strings; none when it is not defined, or fails.
pub(super) fn remote_hosts<B: BufferTrait>(
    env: &std::sync::Arc<Env<EditorState<B>>>,
    ctx: &EditorState<B>,
) -> Vec<String> {
    const REMOTE_HOSTS: &str = "remote-hosts";
    if env.get_function(REMOTE_HOSTS).is_none() {
        return Vec::new();
    }
    let hosts = risp::call_callable(
        &ELispExp::symbol(REMOTE_HOSTS.into()),
        &[],
        env.clone(),
        ctx,
    );
    hosts.map_or_else(
        |_| Vec::new(),
        |hosts| {
            hosts
                .split_list()
                .0
                .iter()
                .filter_map(|host| match host {
                    ELispExp::String(host) => Some(host.to_string()),
                    _ => None,
                })
                .collect()
        },
    )
}

pub const MATCH_LIST_DOC: &str = "(match-list LIST PATTERN): Return the strings in LIST that \
         contain PATTERN, in their order; anything that is not a string is left out.\n\n\
         Example:\n\
         (match-list (list-dir \"/etc\") \".conf\")";

primitive!(match_list, args, _env, _ctx, {
    exact_arity(args, 2)?;
    let ELispExp::String(pattern) = &args[1] else {
        return Err(EvalError::WrongArgumentType {
            expected: "String".into(),
            got: args[1].clone(),
        });
    };
    Ok(ELispExp::proper_list(
        args[0]
            .iter()
            .filter(|item| match item {
                ELispExp::String(s) => s.contains(pattern.as_str()),
                _ => false,
            })
            .collect(),
    ))
});

pub const EXPAND_FILE_NAME_DOC: &str = "(expand-file-name PATH &optional DIRECTORY): Return PATH \
         made absolute: a leading ~ becomes the home directory, a relative PATH is taken from \
         DIRECTORY or from the working directory, and . and .. are resolved by \
         name, without looking at the disk.\n\n\
         Example:\n\
         (expand-file-name \"~/notes.txt\")    => \"/home/me/notes.txt\"\n\
         (expand-file-name \"..\" \"/a/b/c/\")   => \"/a/b\"";

primitive!(expand_file_name, args, _env, ctx, {
    let path = match args.first() {
        Some(ELispExp::String(path)) => path.to_string(),
        other => {
            return Err(EvalError::WrongArgumentType {
                expected: "String".into(),
                got: other.cloned().unwrap_or_else(ELispExp::nil),
            });
        }
    };
    Ok(ELispExp::string(match args.get(1) {
        None => ctx.expand_path(&path),
        Some(exp) if exp.is_nil() => ctx.expand_path(&path),
        Some(ELispExp::String(base)) => {
            // The base is expanded too, so that a relative or `~`-prefixed
            // DIRECTORY does not quietly produce a relative answer -- the
            // whole point of this function is that what comes out is absolute.
            expand_path_in(&path, std::path::Path::new(&ctx.expand_path(base)))
        }
        Some(other) => {
            return Err(EvalError::WrongArgumentType {
                expected: "String".into(),
                got: other.clone(),
            });
        }
    }))
});

pub const FILE_NAME_AS_DIRECTORY_DOC: &str = "(file-name-as-directory PATH): Return PATH with a \
         separator at its end, adding one only when it has none, ready for a name to be joined on \
         with `concat'.\n\n\
         Example:\n\
         (concat (file-name-as-directory \"/etc\") \"hosts\") => \"/etc/hosts\"";

primitive!(file_name_as_directory, args, _env, _ctx, {
    let path = path_string(args.first())?;
    Ok(ELispExp::string(as_directory(&path)))
});

pub const DIRECTORY_FILE_NAME_DOC: &str = "(directory-file-name PATH): Return PATH without the \
         separator at its end; a root comes back as it is.\n\n\
         Example:\n\
         (file-name-directory (directory-file-name \"/a/b/\")) => \"/a/\"";

primitive!(directory_file_name, args, _env, _ctx, {
    let path = path_string(args.first())?;
    Ok(ELispExp::string(without_trailing_separator(&path)))
});

pub const FILE_NAME_DIRECTORY_DOC: &str = "(file-name-directory PATH): Return the directory part \
         of PATH, up to and including its last separator, or nil when it has none. It reads the \
         name, not the disk.\n\n\
         Example:\n\
         (file-name-directory \"/a/b/c\") => \"/a/b/\"";

primitive!(file_name_directory, args, _env, _ctx, {
    let path = path_string(args.first())?;
    Ok(match directory_part(&path) {
        Some(directory) => ELispExp::string(directory),
        None => ELispExp::nil(),
    })
});

pub const FILE_NAME_NONDIRECTORY_DOC: &str = "(file-name-nondirectory PATH): Return the part of \
         PATH after its last separator, or all of PATH when it has none.\n\n\
         Example:\n\
         (file-name-nondirectory \"/a/b/notes.txt\") => \"notes.txt\"";

primitive!(file_name_nondirectory, args, _env, _ctx, {
    let path = path_string(args.first())?;
    Ok(ELispExp::string(last_component(&path)))
});

/// Reads a string argument, unexpanded: the name-shaping functions above work
/// on the name they are given and must not quietly make it absolute.
fn path_string<B: BufferTrait>(
    arg: Option<&ELispExp<B>>,
) -> Result<String, EvalError<EditorState<B>>> {
    match arg {
        Some(ELispExp::String(path)) => Ok(path.to_string()),
        other => Err(EvalError::WrongArgumentType {
            expected: "String".into(),
            got: other.cloned().unwrap_or_else(ELispExp::nil),
        }),
    }
}

// ---------------------------------------------------------------------------
// The parts of a name as Emacs names them
// ---------------------------------------------------------------------------

/// Returns NAME without what Emacs's `file-name-version-regexp` matches at
/// its end: a backup's `~`, `.~1~` or `.~HEAD~1~`.
fn sans_versions(name: &str) -> &str {
    static VERSION: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?:~|\.~[-\w:#@^.]+(?:~[0-9]+)?~)\z").expect("the pattern compiles")
    });
    VERSION
        .find(name)
        .map_or(name, |found| &name[..found.start()])
}

/// Where the extension of FILE, a name without its directory, begins: at
/// its last period, unless that is the first character.
fn extension_start(file: &str) -> Option<usize> {
    file.rfind('.').filter(|&at| at > 0)
}

/// Returns PATH without the extension of its last part, nor a backup's
/// version, its directory kept as it is written, as Emacs's
/// `file-name-sans-extension` does.
fn sans_extension(path: &str) -> String {
    let name = last_component(path);
    let file = sans_versions(&name);
    match extension_start(file) {
        Some(at) => format!(
            "{}{}",
            directory_part(path).unwrap_or_default(),
            &file[..at]
        ),
        None => path.to_string(),
    }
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

pub const FILE_NAME_EXTENSION_DOC: &str = "(file-name-extension FILENAME &optional PERIOD): Return \
         the extension of the last part of FILENAME, what follows its last period unless that \
         period comes first, without a backup's version, as ~ or .~1~: nil when there is none, \
         \"\" with PERIOD, which also keeps the period.\n\n\
         Example:\n\
         (file-name-extension \"src/main.rs\")    ; \"rs\"\n\
         (file-name-extension \"notes.txt~\" t)   ; \".txt\"";

primitive!(file_name_extension, args, _env, _ctx, {
    arity(args, 1, 2)?;
    let path = path_string(args.first())?;
    let period = args.get(1).is_some_and(|period| !period.is_nil());
    let name = last_component(&path);
    let file = sans_versions(&name);
    Ok(match extension_start(file) {
        Some(at) => ELispExp::string(file[at + usize::from(!period)..].to_string()),
        None if period => ELispExp::string(String::new()),
        None => ELispExp::nil(),
    })
});

pub const FILE_NAME_SANS_EXTENSION_DOC: &str = "(file-name-sans-extension FILENAME): Return \
         FILENAME without the extension `file-name-extension' finds, nor a backup's version, \
         its directory kept as it is written.\n\n\
         Example:\n\
         (file-name-sans-extension \"/a/notes.txt\")   ; \"/a/notes\"";

primitive!(file_name_sans_extension, args, _env, _ctx, {
    exact_arity(args, 1)?;
    Ok(ELispExp::string(sans_extension(&path_string(
        args.first(),
    )?)))
});

pub const FILE_NAME_BASE_DOC: &str = "(file-name-base &optional FILENAME): Return the last part of \
         FILENAME, the current buffer's file by default, without its extension.\n\n\
         Example:\n\
         (file-name-base \"/a/notes.txt\")   ; \"notes\"";

primitive!(file_name_base, args, _env, ctx, {
    arity(args, 0, 1)?;
    let path = match args.first().filter(|arg| !arg.is_nil()) {
        Some(arg) => path_string(Some(arg))?,
        None => ctx
            .with_current_buffer(|buf| buf.file_path.clone())
            .ok_or_else(|| EvalError::WrongArgumentType {
                expected: "String".into(),
                got: ELispExp::nil(),
            })?,
    };
    Ok(ELispExp::string(sans_extension(&last_component(&path))))
});

/// Returns FILENAME as Emacs's `file-relative-name` names it from
/// DIRECTORY, both absolute and DIRECTORY ending in a separator: climbing
/// with `..` as far as their common directory, the root included; FILENAME
/// itself when the two are on different hosts or drives.
fn relative_name(filename: &str, mut directory: String) -> String {
    let host = |name: &str| crate::paths::split_remote(name).map(|(host, _)| host.to_string());
    let drive = |name: &str| crate::paths::is_windows(name).then(|| name[..2].to_ascii_lowercase());
    if host(filename) != host(&directory) || drive(filename) != drive(&directory) {
        return filename.to_string();
    }
    let filename_directory = as_directory(filename);
    let mut ancestor = String::from(".");
    while !(filename_directory.starts_with(&directory) || filename.starts_with(&directory)) {
        match directory_part(&directory[..directory.len() - 1]) {
            Some(above) if above.len() < directory.len() => directory = above,
            _ => return filename.to_string(),
        }
        ancestor = if ancestor == "." {
            "..".into()
        } else {
            format!("../{ancestor}")
        };
    }
    match filename.strip_prefix(directory.as_str()) {
        Some(rest) if ancestor == "." && !rest.is_empty() => rest.to_string(),
        Some(rest) => format!("{}{rest}", as_directory(&ancestor)),
        None => ancestor,
    }
}

pub const FILE_RELATIVE_NAME_DOC: &str = "(file-relative-name FILENAME &optional DIRECTORY): Return \
         FILENAME as a name read in DIRECTORY, the working directory by default, both expanded \
         first: climbing with .. to the directory they share, the root included, as Emacs \
         does. A FILENAME on another host, or on another drive, comes back expanded.\n\n\
         Example:\n\
         (file-relative-name \"/a/b/c\" \"/a/x\")   ; \"../b/c\"";

primitive!(file_relative_name, args, _env, ctx, {
    arity(args, 1, 2)?;
    let filename = ctx.expand_path(&path_string(args.first())?);
    let directory = match args.get(1).filter(|arg| !arg.is_nil()) {
        Some(arg) => ctx.expand_path(&path_string(Some(arg))?),
        None => ctx.expand_path(&ctx.default_directory()),
    };
    Ok(ELispExp::string(relative_name(
        &filename,
        as_directory(&directory),
    )))
});

/// Returns NAME with HOME, at its start and followed by a separator or by
/// nothing, written ~; as it is when HOME is a root. A remote name, which
/// begins with /ssh:, never begins with a local home.
fn abbreviated(name: &str, home: &str) -> String {
    let root = std::path::Path::new(home).parent().is_none();
    if root {
        return name.to_string();
    }
    match name.strip_prefix(home) {
        Some("") => "~".into(),
        Some(rest) if rest.starts_with(std::path::is_separator) => format!("~{rest}"),
        _ => name.to_string(),
    }
}

pub const ABBREVIATE_FILE_NAME_DOC: &str = "(abbreviate-file-name FILENAME): Return FILENAME with \
         the home directory at its start written ~, unless the home is a root. The name is not \
         expanded first, and a remote one comes back as it is.\n\n\
         Example:\n\
         (abbreviate-file-name (expand-file-name \"~/notes\"))   ; \"~/notes\"";

primitive!(abbreviate_file_name, args, _env, _ctx, {
    exact_arity(args, 1)?;
    let name = path_string(args.first())?;
    let home = crate::paths::expand_path_from_start("~");
    Ok(ELispExp::string(abbreviated(&name, &home)))
});

pub const FILE_NAME_CONCAT_DOC: &str = "(file-name-concat DIRECTORY &rest COMPONENTS): Return \
         DIRECTORY and COMPONENTS joined, with a separator after each but the last unless it \
         ends in one already; nil and \"\" are left out. Nothing is expanded, nor any doubled \
         separator taken away.\n\n\
         Example:\n\
         (file-name-concat \"src\" \"lib/\" \"main.rs\")   ; \"src/lib/main.rs\"";

primitive!(file_name_concat, args, _env, _ctx, {
    if args.is_empty() {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 1,
            got: 0,
        });
    }
    let mut parts = Vec::with_capacity(args.len());
    for arg in args.iter().filter(|arg| !arg.is_nil()) {
        match arg {
            ELispExp::String(part) if part.is_empty() => {}
            ELispExp::String(part) => parts.push(part.to_string()),
            other => {
                return Err(EvalError::WrongArgumentType {
                    expected: "String".into(),
                    got: other.clone(),
                });
            }
        }
    }
    let mut joined = String::new();
    for (at, part) in parts.iter().enumerate() {
        joined.push_str(part);
        if at + 1 < parts.len() && !part.ends_with(std::path::is_separator) {
            joined.push('/');
        }
    }
    Ok(ELispExp::string(joined))
});

pub const WORKING_DIRECTORY_DOC: &str = "(working-directory): Return the directory a relative \
         file name is read in, as Emacs' default-directory: the one `with-directory' gives the \
         call running, or else the current buffer's, which `buffer-directory' returns.\n\n\
         Example:\n\
         (expand-file-name \"notes.txt\" (working-directory))";

primitive!(working_directory, args, _env, ctx, {
    if !args.is_empty() {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 0,
            got: args.len(),
        });
    }
    Ok(ELispExp::string(ctx.default_directory()))
});

pub const SET_BUFFER_DIRECTORY_DOC: &str = "(set-buffer-directory DIRECTORY): Give the current \
         buffer DIRECTORY as a directory of its own, read in the working directory, and return \
         it: relative file names are read in it there, and shell commands started from it run \
         in it, as in a dired listing. nil takes it away, and the buffer goes by its file's \
         folder again, or by the editor's starting directory when it has no file. A DIRECTORY \
         that is not one is refused.\n\n\
         Example:\n\
         (set-buffer-directory \"~/src\")";

primitive!(set_buffer_directory, args, env, ctx, {
    let directory = match args.first() {
        Some(exp) if exp.is_nil() => None,
        Some(ELispExp::String(path)) => Some(
            ctx.existing_directory(path)
                .map_err(EvalError::RuntimeMessage)?,
        ),
        other => {
            return Err(EvalError::WrongArgumentType {
                expected: "String naming a directory, or nil".into(),
                got: other.cloned().unwrap_or_else(ELispExp::nil),
            });
        }
    };
    let answer = directory
        .clone()
        .map(ELispExp::string)
        .unwrap_or_else(ELispExp::nil);
    let before =
        ctx.with_current_buffer_mut(|buf| std::mem::replace(&mut buf.directory, directory));
    ctx.directory_set(before, &env);
    Ok(answer)
});

pub const CD_DOC: &str = "(cd DIRECTORY &optional GLOBAL): Make DIRECTORY, read in the working \
         directory, the current buffer's directory, and return it; nil, and a message, when it \
         is not a directory. Relative file names are read in it from then on in this buffer, \
         shell commands start in it, and buffers made from this one start there too; no other \
         buffer moves, and a command already running stays where it started. Inside \
         `with-directory' it moves that call's directory instead, until the call returns. With \
         GLOBAL non-nil, a prefix argument at M-x cd, it moves the editor's working directory \
         too: the one a buffer with neither a file nor a directory of its own goes by, as \
         *scratch* at startup.\n\n\
         Example:\n\
         (cd \"~/src/rsedit\")\n\
         (cd \"~/src/rsedit\" t)";

primitive!(cd, args, env, ctx, {
    let Some(ELispExp::String(path)) = args.first() else {
        return Err(EvalError::WrongArgumentType {
            expected: "String".into(),
            got: args.first().cloned().unwrap_or_else(ELispExp::nil),
        });
    };
    let global = args.get(1).is_some_and(|exp| !exp.is_nil());
    let before = ctx.with_current_buffer(|buf| buf.directory.clone());
    let moved = if global {
        ctx.change_editor_directory(path)
    } else {
        ctx.change_directory(path)
    };
    match moved {
        Ok(directory) => {
            let whose = if global { " (editor-wide)" } else { "" };
            ctx.set_echo_message(&format!("Directory {directory}{whose}"));
            ctx.directory_set(before, &env);
            Ok(ELispExp::string(directory))
        }
        Err(why) => {
            ctx.set_echo_message(&why);
            Ok(ELispExp::nil())
        }
    }
});

pub const WITH_DIRECTORY_DOC: &str = "(with-directory DIRECTORY FUNCTION): Call FUNCTION with \
         no arguments with DIRECTORY, read in the working directory, as the one relative file \
         names are read in and commands start in, and return what it returns. Neither the \
         editor's working directory nor any buffer's changes, and the one before comes back \
         when FUNCTION returns or fails. A job started inside keeps DIRECTORY. A DIRECTORY that \
         is not one is an error.\n\n\
         Example:\n\
         (with-directory \"~/src/rsedit\" (lambda () (compile \"cargo test\")))";

primitive!(with_directory, args, env, ctx, {
    exact_arity(args, 2)?;
    let directory = ctx
        .existing_directory(&path_string(args.first())?)
        .map_err(EvalError::RuntimeMessage)?;
    // A guard rather than a reset after the call: an error, or a panic, must
    // not leave the thread in DIRECTORY.
    let _scope = DirectoryScope::enter(Some(directory));
    risp::call_callable(&args[1], &[], env.clone(), ctx)
});

pub const BUFFER_DIRECTORY_DOC: &str = "(buffer-directory &optional BUFFER): Return the \
         directory relative file names are read in in BUFFER, the current one by default: its \
         own, which `cd' and `set-buffer-directory' give it, or else the folder of the file it \
         visits, or else the editor's starting directory. Unlike `working-directory', the \
         directory `with-directory' gives a call does not count. nil when there is no BUFFER.\n\n\
         Example:\n\
         (buffer-directory \"*eshell*\")";

primitive!(buffer_directory, args, _env, ctx, {
    let name = match args.first() {
        None => ctx.get_current_buffer_name(),
        Some(exp) if exp.is_nil() => ctx.get_current_buffer_name(),
        Some(ELispExp::String(name)) => name.to_string(),
        Some(other) => {
            return Err(EvalError::WrongArgumentType {
                expected: "String naming a buffer, or nil".into(),
                got: other.clone(),
            });
        }
    };
    if !ctx.has_buffer(&name) {
        return Ok(ELispExp::nil());
    }
    Ok(ELispExp::string(ctx.directory_of(&name)))
});

pub const PWD_DOC: &str = "(pwd): Say in the echo area which directory relative file names are \
         read in, the value of `working-directory', and return it.";

primitive!(pwd, _args, _env, ctx, {
    let directory = ctx.default_directory();
    ctx.set_echo_message(&format!("Directory {directory}"));
    Ok(ELispExp::string(directory))
});

primitive!(file_name_absolute_p, args, _env, _ctx, {
    exact_arity(args, 1)?;
    let path = args::text(args.first())?;
    Ok(ELispExp::boolean(crate::paths::absolute_file_name(&path)))
});

/// Registers the primitives that shape a file name and list a directory.
///
/// Called by [`super::install_primitives`].
pub(super) fn install<B: BufferTrait>(into: &Registry<B>) {
    into.function("file-name-absolute-p", file_name_absolute_p,
        "(file-name-absolute-p PATH): Whether PATH is absolute or identifies a file on a remote host.");
    into.function(
        "working-directory",
        working_directory,
        WORKING_DIRECTORY_DOC,
    );
    into.command("cd", cd, &["fChange directory: ", "P"], CD_DOC);
    into.function(
        "set-buffer-directory",
        set_buffer_directory,
        SET_BUFFER_DIRECTORY_DOC,
    );
    into.command("pwd", pwd, &[], PWD_DOC);
    into.function("buffer-directory", buffer_directory, BUFFER_DIRECTORY_DOC);
    into.function("with-directory", with_directory, WITH_DIRECTORY_DOC);
    into.function("list-dir", list_dir, LIST_DIR_DOC);
    into.function(
        "file-name-completions",
        file_name_completions,
        FILE_NAME_COMPLETIONS_DOC,
    );
    into.function("match-list", match_list, MATCH_LIST_DOC);
    into.function("expand-file-name", expand_file_name, EXPAND_FILE_NAME_DOC);
    into.function(
        "file-name-extension",
        file_name_extension,
        FILE_NAME_EXTENSION_DOC,
    );
    into.function(
        "file-name-sans-extension",
        file_name_sans_extension,
        FILE_NAME_SANS_EXTENSION_DOC,
    );
    into.function("file-name-base", file_name_base, FILE_NAME_BASE_DOC);
    into.function(
        "file-relative-name",
        file_relative_name,
        FILE_RELATIVE_NAME_DOC,
    );
    into.function(
        "abbreviate-file-name",
        abbreviate_file_name,
        ABBREVIATE_FILE_NAME_DOC,
    );
    into.function("file-name-concat", file_name_concat, FILE_NAME_CONCAT_DOC);
    // In Rust, not in a module: what a separator and a root are is the
    // platform's to say.
    into.function(
        "file-name-as-directory",
        file_name_as_directory,
        FILE_NAME_AS_DIRECTORY_DOC,
    );
    into.function(
        "directory-file-name",
        directory_file_name,
        DIRECTORY_FILE_NAME_DOC,
    );
    into.function(
        "file-name-directory",
        file_name_directory,
        FILE_NAME_DIRECTORY_DOC,
    );
    into.function(
        "file-name-nondirectory",
        file_name_nondirectory,
        FILE_NAME_NONDIRECTORY_DOC,
    );
}
