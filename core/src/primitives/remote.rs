//! The connections to other machines, as Lisp asks for them: `remote-connect`
//! opens the one of a remote name, without waiting, and calls back once it
//! is open or could not be; `remote-connections` lists them,
//! `remote-disconnect` closes one, and `remote-forget-cache` has them forget
//! the answers they keep.
//!
//! Design: `doc/architettura-editor.typ, <remoto-connessione>`.
use super::*;
use crate::host::remote::connection::{RemoteError, State};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// How long a wait for a connection lasts before it looks whether it was
/// stopped.
const SLICE: Duration = Duration::from_millis(100);

/// The number of the next wait for a connection: each has a name of its own,
/// so that two waits for one machine both call back.
static WAITS: AtomicU64 = AtomicU64::new(1);

/// Calls AFTER, when it is a function, with t when OPEN and nil otherwise;
/// an error it raises goes to the log.
fn call_after<B: BufferTrait>(
    ctx: &EditorState<B>,
    env: &std::sync::Arc<Env<EditorState<B>>>,
    after: &ELispExp<B>,
    open: bool,
) {
    let open = if open { ELispExp::t() } else { ELispExp::nil() };
    if after.is_truthy()
        && let Err(why) = risp::call_callable(after, &[open], env.clone(), ctx)
    {
        ctx.log_diagnostic(&format!("[ERROR] remote-connect callback: {why:?}"));
    }
}

pub const REMOTE_CONNECT_DOC: &str = "(remote-connect NAME &optional AFTER): Open the \
         connection of NAME, a remote name as /ssh:dev: or a file there, and return t without \
         waiting for it. AFTER is called with t once it is open, or nil when it could not be: \
         the log says why. For one already open, and for a local NAME, which returns nil, AFTER \
         is called at once with t. One that has ended is opened again. See the `remote' page.\n\n\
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
    let name = ctx.expand_path(name);
    let Some((prefix, _)) = crate::paths::split_remote(&name) else {
        call_after(ctx, &env, &after, true);
        return Ok(ELispExp::nil());
    };
    let connection = ctx
        .connection(prefix)
        .map_err(|why| EvalError::RuntimeMessage(format!("remote-connect: {why}")))?;
    match connection.state() {
        State::Connecting => {
            if after.is_truthy() {
                let name = format!("remote-connect-{}", WAITS.fetch_add(1, Ordering::Relaxed));
                let waiting = name.clone();
                ctx.spawn_work(&name, move |state, stop, id| {
                    let open = loop {
                        match connection.ready(SLICE) {
                            Ok(_) => break true,
                            Err(RemoteError::TimedOut) if !stop.is_cancelled() => {}
                            Err(_) => break false,
                        }
                    };
                    let open = if open { ELispExp::t() } else { ELispExp::nil() };
                    state.owe_callback(&waiting, id, after, vec![open]);
                });
            }
        }
        state => call_after(ctx, &env, &after, !state.is_over()),
    }
    Ok(ELispExp::t())
});

pub const REMOTE_CONNECTIONS_DOC: &str = "(remote-connections): Return the connections to other \
         machines, open or ended, one list each, sorted by prefix: (PREFIX STATE DELAY RECEIVED \
         SENT PROCESSES). STATE is connecting, ready, unresponsive, lost or closed; DELAY the \
         seconds the last heartbeat took, or nil; RECEIVED and SENT the bytes read and written; \
         PROCESSES how many run there. `remote-list' shows them. See the `remote' page.\n\n\
         Example:\n\
         (mapcar 'car (remote-connections)) => (\"/ssh:dev:\")";

primitive!(remote_connections, _args, _env, ctx, {
    let listed = ctx
        .all_connections()
        .into_iter()
        .map(|(prefix, connection)| {
            let (received, sent) = connection.bytes();
            ELispExp::proper_list(vec![
                ELispExp::string(prefix),
                ELispExp::symbol(connection.state().name().into()),
                connection
                    .delay()
                    .map_or_else(ELispExp::nil, |delay| ELispExp::number(delay.as_secs_f64())),
                ELispExp::number(received as f64),
                ELispExp::number(sent as f64),
                ELispExp::number(connection.processes() as f64),
            ])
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

/// Registers the primitives of the connections to other machines.
///
/// Called by [`super::install_primitives`].
pub(super) fn install<B: BufferTrait>(into: &Registry<B>) {
    into.function("remote-connect", remote_connect, REMOTE_CONNECT_DOC);
    into.function("remote-connections", remote_connections, REMOTE_CONNECTIONS_DOC);
    into.function("remote-disconnect", remote_disconnect, REMOTE_DISCONNECT_DOC);
    into.function("remote-forget-cache", remote_forget_cache, REMOTE_FORGET_CACHE_DOC);
}
