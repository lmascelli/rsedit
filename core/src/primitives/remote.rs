//! The connections to other machines, as Lisp asks for them: `remote-connect`
//! opens the one of a remote name, without waiting, and calls back once it
//! is open or could not be; `remote-connections` lists them,
//! `remote-disconnect` closes one, and `remote-forget-cache` has them forget
//! the answers they keep. `file-remote-p` and `file-local-name` take a remote
//! name apart; the `host-` primitives answer for the machine of the working
//! directory, this one or another.
//!
//! Design: `doc/architettura-editor.typ, <remoto-connessione>`.
use super::*;
use crate::host::remote::connection::{Connection, RemoteError, State};
use crate::wire::{Op, Reader, SshHost, WireError};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// How long a wait for a connection lasts before it looks whether it was
/// stopped.
const SLICE: Duration = Duration::from_millis(100);

/// The number of the next wait for a connection: each has a name of its own,
/// so that two waits for one machine both call back.
static WAITS: AtomicU64 = AtomicU64::new(1);

fn connect_answer<B: BufferTrait>(
    result: Result<(), String>,
    report_error: bool,
) -> Vec<ELispExp<B>> {
    let mut args = vec![ELispExp::boolean(result.is_ok())];
    if report_error {
        args.push(result.err().map_or_else(ELispExp::nil, ELispExp::string));
    }
    args
}

/// Calls AFTER with the result of opening the connection. An error it raises
/// goes to the log.
fn call_after<B: BufferTrait>(
    ctx: &EditorState<B>,
    env: &std::sync::Arc<Env<EditorState<B>>>,
    after: &ELispExp<B>,
    result: Result<(), String>,
    report_error: bool,
) {
    if after.is_truthy()
        && let Err(why) =
            risp::call_callable(after, &connect_answer(result, report_error), env.clone(), ctx)
    {
        ctx.log_diagnostic(&format!("[ERROR] remote-connect callback: {why:?}"));
    }
}

pub const REMOTE_CONNECT_DOC: &str = "(remote-connect NAME &optional AFTER REPORT-ERROR): Open the \
         connection of NAME, a remote name as /ssh:dev: or a file there, and return t without \
         waiting for it. AFTER is called with t once it is open, or nil when it could not be. \
         With REPORT-ERROR, AFTER also receives a second argument, the error message or nil on \
         success, and errors before the wait call AFTER at once. For one already open, and for \
         a local NAME, which returns nil, AFTER is called at once with t. One that has ended \
         is opened again. See the `remote' page.\n\n\
         Example:\n\
         (remote-connect \"/ssh:dev:\" (lambda (open) (message (if open \"dev\" \"no dev\"))))";

primitive!(remote_connect, args, env, ctx, {
    let Some(ELispExp::String(name)) = args.first() else {
        return Err(EvalError::WrongArgumentType {
            expected: "String".into(),
            got: args.first().cloned().unwrap_or_else(ELispExp::nil),
        });
    };
    let after = args.get(1).cloned().unwrap_or_else(ELispExp::nil);
    let report_error = args.get(2).is_some_and(ELispExp::is_truthy);
    let name = ctx.expand_path(name);
    let Some((prefix, _)) = crate::paths::split_remote(&name) else {
        call_after(ctx, &env, &after, Ok(()), report_error);
        return Ok(ELispExp::nil());
    };
    let connection = match ctx.connection(prefix) {
        Ok(connection) => connection,
        Err(why) if report_error && after.is_truthy() => {
            call_after(ctx, &env, &after, Err(why), report_error);
            return Ok(ELispExp::nil());
        }
        Err(why) => return Err(EvalError::RuntimeMessage(format!("remote-connect: {why}"))),
    };
    match connection.state() {
        State::Connecting => {
            if after.is_truthy() {
                let name = format!("remote-connect-{}", WAITS.fetch_add(1, Ordering::Relaxed));
                let waiting = name.clone();
                let callback = after.clone();
                let started = ctx.spawn_work(&name, move |state, stop, id| {
                    let result = loop {
                        match connection.ready(SLICE) {
                            Err(RemoteError::TimedOut) if !stop.is_cancelled() => {}
                            answer => break answer.map(|_| ()).map_err(|why| why.to_string()),
                        }
                    };
                    state.owe_callback(&waiting, id, callback, connect_answer(result, report_error));
                });
                if started.is_none() {
                    call_after(
                        ctx,
                        &env,
                        &after,
                        Err("could not wait for the connection".into()),
                        report_error,
                    );
                }
            }
        }
        _ => {
            let result = connection.end_reason().map_or(Ok(()), |why| Err(why.to_string()));
            call_after(ctx, &env, &after, result, report_error);
        }
    }
    Ok(ELispExp::t())
});

pub const REMOTE_CONNECTIONS_DOC: &str = "(remote-connections &optional REPORT-ERROR): Return the connections to other \
         machines, open or ended, one list each, sorted by prefix: (PREFIX STATE DELAY RECEIVED \
         SENT PROCESSES). STATE is connecting, ready, unresponsive, lost or closed; DELAY the \
         seconds the last heartbeat took, or nil; RECEIVED and SENT the bytes read and written; \
         PROCESSES how many run there. With REPORT-ERROR, append the error that prevented the \
         connection from opening, or nil. `remote-list' shows them. See the `remote' page.\n\n\
         Example:\n\
         (mapcar 'car (remote-connections)) => (\"/ssh:dev:\")";

primitive!(remote_connections, args, _env, ctx, {
    let report_error = args.first().is_some_and(ELispExp::is_truthy);
    let listed = ctx
        .all_connections()
        .into_iter()
        .map(|(prefix, connection)| {
            let (received, sent) = connection.bytes();
            let state = connection.state();
            let mut fields = vec![
                ELispExp::string(prefix),
                ELispExp::symbol(state.name().into()),
                connection
                    .delay()
                    .map_or_else(ELispExp::nil, |delay| ELispExp::number(delay.as_secs_f64())),
                ELispExp::number(received as f64),
                ELispExp::number(sent as f64),
                ELispExp::number(connection.processes() as f64),
            ];
            if report_error {
                fields.push(match (state, connection.end_reason()) {
                    (State::Lost, Some(RemoteError::Opening(why))) => ELispExp::string(why),
                    _ => ELispExp::nil(),
                });
            }
            ELispExp::proper_list(fields)
        })
        .collect();
    Ok(ELispExp::proper_list(listed))
});

pub const REMOTE_DISCONNECT_DOC: &str = "(remote-disconnect NAME): Close the connection of NAME, a \
         remote name as /ssh:dev: or a file there: what waits on it fails, and its processes end. \
         Return t, or nil when NAME has none open. The next operation there opens it again. See \
         the `remote' page.\n\n\
         Example:\n\
         (remote-disconnect \"/ssh:dev:\")";

primitive!(remote_disconnect, args, _env, ctx, {
    let Some(ELispExp::String(name)) = args.first() else {
        return Err(EvalError::WrongArgumentType {
            expected: "String".into(),
            got: args.first().cloned().unwrap_or_else(ELispExp::nil),
        });
    };
    let name = ctx.expand_path(name);
    let Some((prefix, _)) = crate::paths::split_remote(&name) else {
        return Ok(ELispExp::nil());
    };
    let open = ctx
        .connections(|connections| connections.get(prefix))
        .filter(|connection| !connection.state().is_over());
    Ok(match open {
        Some(connection) => {
            connection.close();
            ELispExp::t()
        }
        None => ELispExp::nil(),
    })
});

pub const REMOTE_FORGET_CACHE_DOC: &str = "(remote-forget-cache &optional NAME): Forget what \
         the connections to other machines keep of what they were told -- which files there are \
         and what they are, for `remote-cache-ttl' seconds -- about NAME, a remote name, what is \
         under it and its directory; without NAME, or for a prefix alone as /ssh:dev:, all of \
         it. The next question asks the machine again. For what a command run over there \
         changed: what the editor itself changes is forgotten already. Return nil. See the \
         `remote' page.\n\n\
         Example:\n\
         (remote-forget-cache \"/ssh:dev:~/build\")";

primitive!(remote_forget_cache, args, _env, ctx, {
    let name = match args.first() {
        None => None,
        Some(name) if name.is_nil() => None,
        Some(ELispExp::String(name)) => Some(ctx.expand_path(name)),
        Some(other) => {
            return Err(EvalError::WrongArgumentType {
                expected: "String or nil".into(),
                got: other.clone(),
            });
        }
    };
    for (prefix, connection) in ctx.all_connections() {
        let Some(name) = name.as_deref() else {
            connection.cache.forget_all();
            continue;
        };
        match crate::paths::split_remote(name) {
            Some((there, "")) if there == prefix => connection.cache.forget_all(),
            Some((there, path)) if there == prefix => {
                // Kept as the questions ask it: `~` read from the home.
                let name = match connection.hello() {
                    Some(hello) => super::files::at_home(name, &hello.home),
                    None => name.to_string(),
                };
                connection
                    .cache
                    .forget(crate::paths::split_remote(&name).map_or(path, |(_, path)| path));
            }
            _ => {}
        }
    }
    Ok(ELispExp::nil())
});

pub const FILE_REMOTE_P_DOC: &str = "(file-remote-p NAME &optional PART): Return nil when NAME, \
         read in the working directory, is on this machine, and the prefix of its machine, as \
         /ssh:dev:, when it is on another. PART asks for a piece of it instead, as in Emacs: \
         method, user -- nil when the name has none --, host, with its #PORT, or localname, \
         what `file-local-name' returns. Nothing is connected. See the `remote' page.\n\n\
         Example:\n\
         (file-remote-p \"/ssh:leo@dev:/tmp/x\" 'host) => \"dev\"";

primitive!(file_remote_p, args, _env, ctx, {
    let Some(ELispExp::String(name)) = args.first() else {
        return Err(EvalError::WrongArgumentType {
            expected: "String".into(),
            got: args.first().cloned().unwrap_or_else(ELispExp::nil),
        });
    };
    let name = ctx.expand_path(name);
    let Some((prefix, path)) = crate::paths::split_remote(&name) else {
        return Ok(ELispExp::nil());
    };
    let machine = SshHost::parse(&prefix[crate::paths::METHOD.len()..prefix.len() - 1]).ok();
    let part = match args.get(1) {
        Some(ELispExp::Symbol(part)) => part.to_string(),
        _ => String::new(),
    };
    Ok(match part.as_str() {
        "method" => ELispExp::string(crate::paths::METHOD.trim_matches(['/', ':']).to_string()),
        "user" => machine
            .and_then(|machine| machine.user)
            .map_or_else(ELispExp::nil, ELispExp::string),
        "host" => match machine {
            Some(SshHost {
                host,
                port: Some(port),
                ..
            }) => ELispExp::string(format!("{host}#{port}")),
            Some(SshHost { host, .. }) => ELispExp::string(host),
            None => ELispExp::nil(),
        },
        "localname" => ELispExp::string(path.to_string()),
        _ => ELispExp::string(prefix.to_string()),
    })
});

pub const FILE_LOCAL_NAME_DOC: &str = "(file-local-name NAME): Return the path NAME names on its \
         own machine: a remote name, read in the working directory, without its prefix, what a \
         program started over there is given; a name on this machine as it is. See the \
         `remote' page.\n\n\
         Example:\n\
         (file-local-name \"/ssh:dev:/tmp/x\") => \"/tmp/x\"";

primitive!(file_local_name, args, _env, ctx, {
    let Some(ELispExp::String(name)) = args.first() else {
        return Err(EvalError::WrongArgumentType {
            expected: "String".into(),
            got: args.first().cloned().unwrap_or_else(ELispExp::nil),
        });
    };
    let expanded = ctx.expand_path(name);
    Ok(match crate::paths::split_remote(&expanded) {
        Some((_, path)) => ELispExp::string(path.to_string()),
        None => ELispExp::string(name.to_string()),
    })
});

/// The machine of the working directory.
enum Machine {
    /// The one the editor runs on.
    Here,
    /// Another, through its connection, opened when it was not and not
    /// waited for.
    There(Arc<Connection>),
}

/// Returns the machine of the working directory; an error says why the
/// connection to it could not be opened.
fn machine<B: BufferTrait>(ctx: &EditorState<B>) -> Result<Machine, String> {
    match crate::paths::split_remote(&ctx.default_directory()) {
        None => Ok(Machine::Here),
        Some((prefix, _)) => ctx.connection(prefix).map(Machine::There),
    }
}

/// Asks CONNECTION for OP, which takes no arguments and answers without
/// `Part`s, as a question answered at once, and returns what READ reads of
/// the whole reply: on a connection that is connecting, or does not respond,
/// it fails at once; otherwise it waits at most `remote-timeout`.
fn ask<T>(
    connection: &Connection,
    op: Op,
    read: impl FnOnce(&mut Reader) -> Result<T, WireError>,
) -> Result<T, String> {
    if connection.state() == State::Connecting {
        return Err(RemoteError::Connecting.to_string());
    }
    let answer = connection
        .call(op, |_| {}, connection.timeout())
        .map_err(|why| why.to_string())?;
    let mut r = Reader::new(&answer.reply);
    let value = read(&mut r).map_err(|why| why.to_string())?;
    r.finish().map_err(|why| why.to_string())?;
    Ok(value)
}

/// Returns the login environment of CONNECTION's machine, what its `Env`
/// answers: the variables whose name is UTF-8, each with its value, `None`
/// when that is not.
fn login_environment(connection: &Connection) -> Result<BTreeMap<String, Option<String>>, String> {
    ask(connection, Op::Env, |r| {
        let mut variables = BTreeMap::new();
        for _ in 0..r.count()? {
            let name = r.bytes()?.to_vec();
            let value = r.bytes()?.to_vec();
            if let Ok(name) = String::from_utf8(name) {
                variables.insert(name, String::from_utf8(value).ok());
            }
        }
        Ok(variables)
    })
}

/// Says in the log why WHO has no answer from the machine of the working
/// directory, and returns what it returns then: nil.
fn unanswered<B: BufferTrait>(ctx: &EditorState<B>, who: &str, why: &str) -> ELispExp<B> {
    ctx.log_diagnostic(&format!("{who}: {why}"));
    ELispExp::nil()
}

/// Returns Emacs' `system-type` of OS, a system as Rust names it: the name
/// itself for one Emacs has no name for.
fn system_type(os: &str) -> &str {
    match os {
        "linux" => "gnu/linux",
        "macos" => "darwin",
        "windows" => "windows-nt",
        "freebsd" | "openbsd" | "netbsd" | "dragonfly" => "berkeley-unix",
        other => other,
    }
}

pub const HOST_SYSTEM_TYPE_DOC: &str = "(host-system-type): Return the system of the machine of \
         the working directory, a symbol, as Emacs' system-type names it: gnu/linux, darwin, \
         berkeley-unix or windows-nt, or the system's own name for another. nil while a remote \
         machine is connecting. See the `remote' page.\n\n\
         Example:\n\
         (eq (host-system-type) 'windows-nt)";

primitive!(host_system_type, args, _env, ctx, {
    exact_arity(args, 0)?;
    let os = match machine(ctx) {
        Ok(Machine::Here) => std::env::consts::OS.to_string(),
        Ok(Machine::There(connection)) => match connection.hello() {
            Some(hello) => hello.os,
            None => {
                let why = RemoteError::Connecting.to_string();
                return Ok(unanswered(ctx, "host-system-type", &why));
            }
        },
        Err(why) => return Ok(unanswered(ctx, "host-system-type", &why)),
    };
    Ok(ELispExp::symbol(system_type(&os).into()))
});

pub const HOST_GETENV_DOC: &str = "(host-getenv NAME): Return the value of the environment \
         variable NAME on the machine of the working directory, as the programs started there \
         are given it: `getenv''s here, the login environment's over there. nil when it is not \
         set, is not valid Unicode, or the machine does not answer at once: the log says why. \
         See the `remote' page.\n\n\
         Example:\n\
         (host-getenv \"SHELL\")";

primitive!(host_getenv, args, _env, ctx, {
    let Some(ELispExp::String(name)) = args.first() else {
        return Err(EvalError::WrongArgumentType {
            expected: "String".into(),
            got: args.first().cloned().unwrap_or_else(ELispExp::nil),
        });
    };
    let name: &str = name;
    let value = match machine(ctx) {
        Ok(Machine::Here) => ctx.getenv(name),
        Ok(Machine::There(connection)) => match login_environment(&connection) {
            Ok(mut variables) => variables.remove(name).flatten(),
            Err(why) => return Ok(unanswered(ctx, "host-getenv", &why)),
        },
        Err(why) => return Ok(unanswered(ctx, "host-getenv", &why)),
    };
    Ok(value.map_or_else(ELispExp::nil, ELispExp::string))
});

pub const HOST_GETENV_NAMES_DOC: &str = "(host-getenv-names): Return the names of the environment \
         variables of the machine of the working directory, sorted: `getenv-names' here, the \
         login environment's over there. nil when the machine does not answer at once: the log \
         says why. See the `remote' page.\n\n\
         Example:\n\
         (member \"PATH\" (host-getenv-names))";

primitive!(host_getenv_names, args, _env, ctx, {
    exact_arity(args, 0)?;
    let names = match machine(ctx) {
        Ok(Machine::Here) => ctx.getenv_names(),
        Ok(Machine::There(connection)) => match login_environment(&connection) {
            Ok(variables) => variables.into_keys().collect(),
            Err(why) => return Ok(unanswered(ctx, "host-getenv-names", &why)),
        },
        Err(why) => return Ok(unanswered(ctx, "host-getenv-names", &why)),
    };
    Ok(ELispExp::proper_list(
        names.into_iter().map(ELispExp::string).collect(),
    ))
});

pub const HOST_EXECUTABLES_DOC: &str = "(host-executables): Return the names of the programs in \
         the directories of the PATH of the machine of the working directory, sorted, each once: \
         the files that may be run, by their bits on Unix, by PATHEXT on Windows. The PATH is \
         `getenv''s here, the login one over there. nil when the machine does not answer at \
         once: the log says why. See the `remote' page.\n\n\
         Example:\n\
         (member \"git\" (host-executables))";

primitive!(host_executables, args, _env, ctx, {
    exact_arity(args, 0)?;
    let names = match machine(ctx) {
        Ok(Machine::Here) => {
            let path = ctx.getenv("PATH").unwrap_or_default();
            crate::host::local::executables(std::ffi::OsStr::new(&path))
        }
        Ok(Machine::There(connection)) => {
            let names = ask(&connection, Op::Executables, |r| {
                (0..r.count()?).map(|_| r.text()).collect()
            });
            match names {
                Ok(names) => names,
                Err(why) => return Ok(unanswered(ctx, "host-executables", &why)),
            }
        }
        Err(why) => return Ok(unanswered(ctx, "host-executables", &why)),
    };
    Ok(ELispExp::proper_list(
        names.into_iter().map(ELispExp::string).collect(),
    ))
});

pub const EXECUTABLE_FIND_DOC: &str = "(executable-find PROGRAM): Return where the program \
         PROGRAM is on the machine of the working directory: here, its absolute file name, the \
         first in the directories of PATH that may be run, as for `host-executables'; on \
         another machine, PROGRAM itself when that machine's PATH has it. nil when it is not \
         found, or the machine does not answer at once. A PROGRAM with a directory in it is the \
         file it names, read in the working directory, and is looked for here only. See the \
         `processes' page.\n\n\
         Example:\n\
         (executable-find \"rust-analyzer\")   ; \"/home/me/.cargo/bin/rust-analyzer\"";

primitive!(executable_find, args, _env, ctx, {
    exact_arity(args, 1)?;
    let ELispExp::String(program) = &args[0] else {
        return Err(EvalError::WrongArgumentType {
            expected: "String naming a program".into(),
            got: args[0].clone(),
        });
    };
    if program.is_empty() {
        return Ok(ELispExp::nil());
    }
    let named_by_path = program.contains('/') || (cfg!(windows) && program.contains('\\'));
    let found = match machine(ctx) {
        Ok(Machine::Here) if named_by_path => {
            let file = ctx.expand_path(program);
            crate::host::local::runnable(std::path::Path::new(&file)).then_some(file)
        }
        Ok(Machine::Here) => {
            let path = ctx.getenv("PATH").unwrap_or_default();
            crate::host::local::find_executable(program, std::ffi::OsStr::new(&path))
                .map(|file| file.to_string_lossy().into_owned())
        }
        // Over there the agent says which programs the PATH has, and not
        // where: the name is what runs it.
        Ok(Machine::There(_)) if named_by_path => None,
        Ok(Machine::There(connection)) => {
            let names = ask(&connection, Op::Executables, |r| {
                (0..r.count()?).map(|_| r.text()).collect::<Result<Vec<String>, _>>()
            });
            match names {
                Ok(names) => names.contains(&program.to_string()).then(|| program.to_string()),
                Err(why) => return Ok(unanswered(ctx, "executable-find", &why)),
            }
        }
        Err(why) => return Ok(unanswered(ctx, "executable-find", &why)),
    };
    Ok(found.map_or_else(ELispExp::nil, ELispExp::string))
});

/// Registers the primitives of the connections to other machines, and of
/// the machine of the working directory.
///
/// Called by [`super::install_primitives`].
pub(super) fn install<B: BufferTrait>(into: &Registry<B>) {
    into.function("remote-connect", remote_connect, REMOTE_CONNECT_DOC);
    into.function("remote-connections", remote_connections, REMOTE_CONNECTIONS_DOC);
    into.function("remote-disconnect", remote_disconnect, REMOTE_DISCONNECT_DOC);
    into.function("remote-forget-cache", remote_forget_cache, REMOTE_FORGET_CACHE_DOC);
    into.function("file-remote-p", file_remote_p, FILE_REMOTE_P_DOC);
    into.function("file-local-name", file_local_name, FILE_LOCAL_NAME_DOC);
    into.function("host-system-type", host_system_type, HOST_SYSTEM_TYPE_DOC);
    into.function("host-getenv", host_getenv, HOST_GETENV_DOC);
    into.function("host-getenv-names", host_getenv_names, HOST_GETENV_NAMES_DOC);
    into.function("host-executables", host_executables, HOST_EXECUTABLES_DOC);
    into.function("executable-find", executable_find, EXECUTABLE_FIND_DOC);
}
