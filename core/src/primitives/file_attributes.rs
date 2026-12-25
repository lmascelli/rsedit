//! Queries with explicit success and failure results, including an empty
//! directory on success. A file name is always separate from its metadata.
use super::filesystem::path_arg;
use super::*;
use crate::host::attributes::Attributes;
use crate::wire::FileKind;
use std::io;

pub(super) fn success<B: BufferTrait>(value: ELispExp<B>) -> ELispExp<B> {
    ELispExp::proper_list(vec![ELispExp::symbol("ok".into()), value])
}

pub(super) fn failure<B: BufferTrait>(why: io::Error) -> ELispExp<B> {
    let kind = match why.kind() {
        io::ErrorKind::NotFound => "not-found",
        io::ErrorKind::PermissionDenied => "permission-denied",
        io::ErrorKind::AlreadyExists => "already-exists",
        io::ErrorKind::NotADirectory => "not-directory",
        io::ErrorKind::InvalidData => "invalid-data",
        io::ErrorKind::InvalidInput => "invalid-input",
        io::ErrorKind::Unsupported => "unsupported",
        io::ErrorKind::NotConnected => "not-connected",
        io::ErrorKind::TimedOut => "timeout",
        _ => "io-error",
    };
    problem(kind, &why.to_string())
}

pub(super) fn problem<B: BufferTrait>(kind: &str, message: &str) -> ELispExp<B> {
    ELispExp::proper_list(vec![
        ELispExp::symbol("error".into()),
        ELispExp::symbol(kind.into()),
        ELispExp::string(message.into()),
    ])
}

fn attributes<B: BufferTrait>(a: Attributes) -> ELispExp<B> {
    let kind = match a.status.kind {
        FileKind::Directory => "directory",
        FileKind::File => "file",
        FileKind::Link => "link",
        FileKind::Other => "other",
    };
    let mut fields = Vec::new();
    let mut put =
        |name: &str, value| fields.push(ELispExp::cons(ELispExp::symbol(name.into()), value));
    put("type", ELispExp::symbol(kind.into()));
    put("size", ELispExp::number(a.status.len as f64));
    put("mode", ELispExp::number(a.status.mode as f64));
    #[cfg(windows)]
    if let Some(readonly) = a.windows_read_only {
        put(
            "windows-read-only",
            if readonly {
                ELispExp::t()
            } else {
                ELispExp::nil()
            },
        );
    }
    if let Some(time) = a.status.modified {
        let (seconds, nanos) = time.parts();
        put("modified", ELispExp::number(seconds as f64));
        put("modified-ns", ELispExp::number(nanos as f64));
    }
    #[cfg(unix)]
    if let Some(owner) = a.owner {
        for (number, id, field, name) in [
            ("uid", owner.uid, "user", owner.user),
            ("gid", owner.gid, "group", owner.group),
        ] {
            put(number, ELispExp::number(id as f64));
            if let Some(name) = name {
                put(field, ELispExp::string(name.to_string()));
            }
        }
    }
    for (field, value) in [("id", a.id), ("version", a.version), ("target", a.target)] {
        if let Some(value) = value {
            put(field, ELispExp::string(value));
        }
    }
    ELispExp::proper_list(fields)
}

const FILE_ATTRIBUTES_DOC: &str = "(file-attributes PATH): Return (ok ALIST) for the entry itself, \
    including a dangling symbolic link, or (error KIND MESSAGE). Fields are type (file, directory, \
    link or other), size in bytes, mode (permission bits), modified (whole Unix seconds), \
    modified-ns (fractional nanoseconds), uid and gid (numbers), user and group (their names), \
    id (identity within one host), version (opaque change token), target (unexpanded link text) and windows-read-only (local Windows attribute). \
    Unavailable fields are omitted.";

primitive!(file_attributes, args, _env, ctx, {
    exact_arity(args, 1)?;
    let path = crate::paths::without_trailing_separator(&path_arg(ctx, args.first())?);
    let result = super::files::connected_host(ctx, &path)
        .map_err(|e| io::Error::new(io::ErrorKind::NotConnected, e))
        .and_then(|(_, host, there)| host.attributes(&there));
    Ok(match result {
        Ok(a) => success(attributes(a)),
        Err(why) => failure(why),
    })
});

const DIRECTORY_FILES_AND_ATTRIBUTES_DOC: &str = "(directory-files-and-attributes DIRECTORY): \
    Return (ok ((NAME . ALIST) ...)) sorted by name, without . and .. or trailing separators. \
    See file-attributes for the fields. One remote listing, without cached names. An empty \
    directory gives (ok nil), a failure (error KIND MESSAGE).";

primitive!(directory_files_and_attributes, args, _env, ctx, {
    exact_arity(args, 1)?;
    let path = path_arg(ctx, args.first())?;
    let result = super::files::connected_host(ctx, &path)
        .map_err(|e| io::Error::new(io::ErrorKind::NotConnected, e))
        .and_then(|(_, host, there)| host.entries_with_attributes(&there));
    let entries = match result {
        Ok(entries) => entries,
        Err(why) => return Ok(failure(why)),
    };
    ctx.consume_fuel(u32::try_from(entries.len()).unwrap_or(u32::MAX))?;
    Ok(success(ELispExp::proper_list(
        entries
            .into_iter()
            .map(|(name, a)| ELispExp::cons(ELispExp::string(name), attributes(a)))
            .collect(),
    )))
});

const FORMAT_TIME_UTC_DOC: &str = "(format-time-utc SECONDS): Format Unix time in whole seconds \
    as YYYY-MM-DD HH:MM:SS UTC. Negative times precede the Unix epoch.";

primitive!(format_time_utc, args, _env, _ctx, {
    exact_arity(args, 1)?;
    match &args[0] {
        ELispExp::Number(n) if n.fract() == 0.0 && n.abs() < 9007199254740992.0 => Ok(
            ELispExp::string(crate::buffer::io_status::utc_seconds(*n as i128)),
        ),
        other => Err(EvalError::WrongArgumentType {
            expected: "exact integer seconds".into(),
            got: other.clone(),
        }),
    }
});

pub(super) fn install<B: BufferTrait>(into: &Registry<B>) {
    into.function("file-attributes", file_attributes, FILE_ATTRIBUTES_DOC);
    into.function(
        "directory-files-and-attributes",
        directory_files_and_attributes,
        DIRECTORY_FILES_AND_ATTRIBUTES_DOC,
    );
    into.function("format-time-utc", format_time_utc, FORMAT_TIME_UTC_DOC);
}
