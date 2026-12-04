//! The connections to other machines, as Lisp asks for them: `remote-connect`
//! opens the one of a remote name, without waiting, and calls back once it
//! is open or could not be.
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

/// Registers the primitives of the connections to other machines.
///
/// Called by [`super::install_primitives`].
pub(super) fn install<B: BufferTrait>(into: &Registry<B>) {
    into.function("remote-connect", remote_connect, REMOTE_CONNECT_DOC);
}
