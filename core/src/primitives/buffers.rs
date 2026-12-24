//! Buffers from Lisp: making, switching, reading and killing them, the
//! values a module keeps with one, and what a buffer answers about itself.
//!
//! Design: `doc/architettura-editor.typ, <primitive-buffer>`.
use super::*;
use risp::{Lambda, eval};

pub const RENAME_BUFFER_DOC: &str = "(rename-buffer NEWNAME &optional UNIQUE): Give the \
         current buffer the name NEWNAME, and return it. A NEWNAME another buffer has is an \
         error, unless UNIQUE, a prefix argument at M-x rename-buffer, is non-nil: then the \
         first of NEWNAME<2>, NEWNAME<3>, ... that is free is taken, and returned. The windows \
         that show the buffer follow it, and `after-rename-buffer-hook' runs with it current, \
         `renamed-buffer-old-name' holding the name it had.\n\n\
         Example:\n\
         (rename-buffer \"*notes*\" t)";

primitive!(rename_buffer, args, env, ctx, {
    let new = match args.first() {
        Some(ELispExp::String(name)) if !name.is_empty() => name.to_string(),
        other => {
            return Err(EvalError::WrongArgumentType {
                expected: "String, not empty".into(),
                got: other.cloned().unwrap_or_else(ELispExp::nil),
            });
        }
    };
    let unique = args.get(1).is_some_and(|exp| !exp.is_nil());
    let old = ctx.get_current_buffer_name();
    if new == old {
        return Ok(ELispExp::string(new));
    }
    if old == crate::feature::minibuffer::PROMPT_BUFFER {
        return Err(EvalError::RuntimeMessage(
            "The minibuffer cannot be renamed".into(),
        ));
    }
    let new = if ctx.has_buffer(&new) {
        if !unique {
            return Err(EvalError::RuntimeMessage(format!(
                "Buffer name {new} is in use"
            )));
        }
        ctx.free_name_for_work(&new)
    } else {
        new
    };
    if ctx.rename_buffer_running_hook(&old, &new, &env) {
        ctx.named_by_user(&new, &env);
        Ok(ELispExp::string(new))
    } else {
        Err(EvalError::RuntimeMessage(format!(
            "Buffer name {new} is in use"
        )))
    }
});

pub const CURRENT_BUFFER_DOC: &str = "(current-buffer): Return the name of the current buffer.";

primitive!(current_buffer, _args, _env, ctx, {
    Ok(ELispExp::string(ctx.get_current_buffer_name()))
});

pub const BUFFER_CREATE_DOC: &str = "(buffer-create NAME &optional MODE &key :mode :role): Make \
         an empty buffer called NAME in MODE, fundamental-mode by default, without showing it, \
         and return NAME. MODE goes either after NAME or after :mode, not both. :role is what the \
         buffer is for, editing by default: prompt, completion, view or document-view, which \
         `buffer-role' tells, given before any of the buffer's hooks runs and kept for its \
         whole life. A buffer of that name that exists already is left as it is, mode \
         included, and returned, unless :role names a role it is not, nor derives from: that is \
         an error, and nothing is made.\n\n\
         Example:\n\
         (buffer-create \"*report*\")\n\
         (buffer-create \"*listing*\" :mode 'occur-mode :role 'view)";

/// The keywords `buffer-create` takes.
const BUFFER_CREATE_KEYWORDS: &[&str] = &[":mode", ":role"];

primitive!(buffer_create, args, env, ctx, {
    // Everything is read before anything is looked at, so that a call that
    // is wrong anywhere makes nothing.
    let (positional, keywords) =
        args::with_keywords("buffer-create", args, 1, 2, BUFFER_CREATE_KEYWORDS)?;
    let name = match &positional[0] {
        ELispExp::String(name) => name.to_string(),
        ELispExp::Symbol(name) => name.to_string(),
        _ => {
            return Err(EvalError::WrongArgumentType {
                expected: "String or Symbol".into(),
                got: positional[0].clone(),
            });
        }
    };
    let mode = args::optional_name(
        args::positional_or_keyword("buffer-create", positional, 1, &keywords, ":mode")?,
        "String or Symbol naming a mode",
    )?;
    let role = args::optional_role("buffer-create", keywords.get(":role"), ctx)?;
    match ctx.with_buffer(&name, |buf| buf.role()) {
        // A buffer is the role it was made with: asked to be another, it
        // cannot become it, and handing it back as though it were would
        // leave the caller with modes it did not ask for.
        Some(existing) => {
            if let Some(wanted) = role
                && !existing.derives_from(wanted)
            {
                return Err(EvalError::RuntimeMessage(format!(
                    "buffer-create: {name} exists, as a buffer of role {}, not {}",
                    existing.name(),
                    wanted.name()
                )));
            }
        }
        None => {
            ctx.new_buffer_as(&name, None, mode, role.unwrap_or_default(), &env);
        }
    }
    Ok(ELispExp::string(name))
});

pub const SET_BUFFER_READ_ONLY_DOC: &str = "(set-buffer-read-only FLAG): Make the current buffer \
         refuse every change to its text when FLAG is non-nil, or accept changes again when it is \
         nil, and return FLAG: turn `read-only-mode' on or off there, running no hook. Point \
         still moves.\n\n\
         Example:\n\
         (set-buffer-read-only t)";

primitive!(set_buffer_read_only, args, _env, ctx, {
    exact_arity(args, 1)?;
    let flag = args[0].is_truthy();
    ctx.with_current_buffer_mut(|buf| buf.set_read_only(flag));
    Ok(args[0].clone())
});

pub const READ_ONLY_MODE_DOC: &str = "(read-only-mode &optional ARG): Make the current buffer \
         refuse every change to its text, or accept changes again: the minor mode a read-only \
         buffer has on. With no ARG the other way from how it is, with a positive one on, with \
         zero, a negative one or a lone - off. Return t when it is left on.\n\n\
         Example:\n\
         (read-only-mode 1)";

primitive!(read_only_mode, args, env, ctx, {
    if args.len() > 1 {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 1,
            got: args.len(),
        });
    }
    let buffer = ctx.get_current_buffer_name();
    let wanted = match args.first() {
        None => !ctx.with_current_buffer(|buf| buf.read_only()),
        Some(arg) if arg.is_nil() => !ctx.with_current_buffer(|buf| buf.read_only()),
        Some(ELispExp::Number(n)) => *n > 0.0,
        Some(ELispExp::Symbol(name)) if &**name == "-" => false,
        Some(_) => true,
    };
    let mode = crate::buffer::READ_ONLY_MODE;
    if wanted {
        // Every role admits it: see `MinorPolicies::decide`.
        let _ = ctx.minor_mode_on(&buffer, mode, &env);
    } else {
        ctx.minor_mode_off(&buffer, mode, &env);
    }
    ctx.set_echo_message(&format!("{mode} {}", if wanted { "on" } else { "off" }));
    Ok(ELispExp::boolean(wanted))
});

// The values a module keeps with one buffer: ordinary Lisp values, in the
// table `crate::buffer::Buffer::data` reads, and freed with the buffer.

/// Returns the name a Lisp value is filed under inside the buffer's table.
///
/// Prefixed so that a Lisp key and a Rust one cannot collide: a module
/// putting `"results"` and a Rust feature attaching its own `"results"` are
/// two different things, and the one that looked second would find a value of
/// a type it did not expect.
pub(super) fn lisp_key(key: &str) -> String {
    format!("lisp:{key}")
}

fn data_key<B: BufferTrait>(args: &[ELispExp<B>]) -> Result<String, EvalError<EditorState<B>>> {
    match args.first() {
        Some(ELispExp::String(key)) | Some(ELispExp::Symbol(key)) => Ok(lisp_key(key)),
        other => Err(EvalError::WrongArgumentType {
            expected: "String or Symbol".into(),
            got: other.cloned().unwrap_or_else(ELispExp::nil),
        }),
    }
}

/// Returns the buffer a data primitive was asked about: the named one, or the
/// current one.
fn data_buffer<B: BufferTrait>(args: &[ELispExp<B>], index: usize, ctx: &EditorState<B>) -> String {
    match args.get(index) {
        Some(ELispExp::String(name)) if !name.is_empty() => name.to_string(),
        Some(ELispExp::Symbol(name)) => name.to_string(),
        _ => ctx.get_current_buffer_name(),
    }
}

pub const BUFFER_PUT_DOC: &str = "(buffer-put KEY VALUE &optional BUFFER): Keep VALUE with \
         BUFFER, the current one by default, under KEY, and return VALUE. The value goes when the \
         buffer goes, and a VALUE of nil removes it. A BUFFER that does not exist gives nil.\n\n\
         Example:\n\
         (buffer-put 'occur-pattern \"TODO\")";

primitive!(buffer_put, args, _env, ctx, {
    if args.len() < 2 {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 2,
            got: args.len(),
        });
    }
    let key = data_key(args)?;
    let value = args[1].clone();
    let name = data_buffer(args, 2, ctx);
    let stored = ctx.with_buffer_mut(&name, |buf| {
        if value.is_nil() {
            buf.forget_data(&key);
        } else {
            buf.put_data(&key, value.clone());
        }
    });
    if stored.is_none() {
        ctx.log_diagnostic(&format!("buffer-put: no buffer called {name}"));
        return Ok(ELispExp::nil());
    }
    Ok(args[1].clone())
});

pub const BUFFER_GET_DOC: &str = "(buffer-get KEY &optional BUFFER): Return the value kept with \
         BUFFER, the current one by default, under KEY, or nil.\n\n\
         Example:\n\
         (buffer-get 'occur-pattern)";

primitive!(buffer_get, args, _env, ctx, {
    let key = data_key(args)?;
    let name = data_buffer(args, 1, ctx);
    Ok(ctx
        .with_buffer(&name, |buf| {
            buf.data::<ELispExp<B>>(&key)
                .cloned()
                .unwrap_or_else(ELispExp::nil)
        })
        .unwrap_or_else(ELispExp::nil))
});

pub const BUFFER_READ_ONLY_P_DOC: &str = "(buffer-read-only-p &optional BUFFER): Return t when \
         BUFFER, the current one by default, refuses changes to its text. Return nil for a \
         writable or missing buffer.";

primitive!(buffer_read_only_p, args, _env, ctx, {
    let name = buffer_argument(args, ctx)?;
    let read_only = ctx.with_buffer(&name, |buf| buf.read_only()) == Some(true);
    Ok(if read_only {
        ELispExp::t()
    } else {
        ELispExp::nil()
    })
});

pub const BUFFER_SIZE_DOC: &str = "(buffer-size &optional BUFFER): Return the character count of \
         BUFFER, the current one by default, including text outside any narrowing. Return nil \
         if the buffer does not exist.";

primitive!(buffer_size, args, _env, ctx, {
    let name = buffer_argument(args, ctx)?;
    Ok(match ctx.with_buffer(&name, |buf| buf.text.len()) {
        Some(size) => ELispExp::number(size as f64),
        None => ELispExp::nil(),
    })
});

pub const CLOSE_BUFFER_DOC: &str = "(close-buffer &optional BUFFER-OR-NAME): Kill the buffer \
         named BUFFER-OR-NAME, the current one by default: `kill-buffer' under another name.";

pub const KILL_BUFFER_DOC: &str = "(kill-buffer &optional BUFFER-OR-NAME): Kill the buffer named \
         BUFFER-OR-NAME, the current one by default or when the name is empty, and return t when \
         it is gone. A buffer with unsaved changes to a file asks first, with yes typed in full, \
         and returns nil: it is killed when the answer comes. Each window that showed it, in any \
         tab, goes back to the buffer it showed before.\n\n\
         Example:\n\
         (kill-buffer \"*report*\")";

/// Returns the buffer a close command was asked about.
///
/// An empty answer is not the buffer called "": the prompt is offered with a
/// default of "this one", and Return without typing is how that default is
/// taken.
fn close_target<B: BufferTrait>(
    args: &[ELispExp<B>],
    ctx: &EditorState<B>,
) -> Result<String, EvalError<EditorState<B>>> {
    Ok(match args.first() {
        None => ctx.get_current_buffer_name(),
        Some(ELispExp::String(name)) if name.is_empty() => ctx.get_current_buffer_name(),
        Some(exp) if exp.is_nil() => ctx.get_current_buffer_name(),
        Some(ELispExp::String(name)) => name.to_string(),
        Some(ELispExp::Symbol(name)) => name.to_string(),
        Some(other) => {
            return Err(EvalError::WrongArgumentType {
                expected: "String".into(),
                got: other.clone(),
            });
        }
    })
}

primitive!(close_buffer, args, env, ctx, {
    let target = close_target(args, ctx)?;
    if super::quit::has_unsaved_work(ctx, &target) {
        // The question is asked and this command is over: the answer arrives
        // later, in another command, and closes the buffer then. See
        // `primitives::ask` for why nothing here can wait for it.
        //
        // A lambda with the name already in it, rather than a note of which
        // buffer was being asked about kept somewhere: two questions open at
        // once would be two lambdas, where a slot would be one of them
        // overwriting the other.
        let kill = ELispExp::lambda(Lambda::new(
            Vec::new(),
            vec![ELispExp::form(vec![
                ELispExp::symbol("close-buffer--confirmed".into()),
                ELispExp::string(target.clone()),
            ])],
            env.clone(),
        ));
        eval(
            &ELispExp::form(vec![
                ELispExp::symbol("yes-or-no".into()),
                ELispExp::string(format!("{target} is unsaved. Kill it anyway?")),
                ELispExp::form(vec![ELispExp::symbol("quote".into()), kill]),
            ]),
            env,
            ctx,
        )?;
        // Not killed -- not yet, and perhaps not at all. A caller told `t`
        // here would go on to act as though the buffer were gone.
        return Ok(ELispExp::nil());
    }
    Ok(if ctx.close_buffer(&target, &env) {
        ELispExp::t()
    } else {
        ELispExp::nil()
    })
});

pub const KILL_BUFFER_WITHOUT_SAVING_DOC: &str = "(kill-buffer-without-saving &optional \
         BUFFER-OR-NAME): Kill the buffer, asking nothing and saving nothing, nor asking the \
         functions on close-buffer-query-functions, and return t if there was one.";

primitive!(kill_buffer_without_saving, args, env, ctx, {
    let target = close_target(args, ctx)?;
    Ok(if ctx.close_buffer_unasked(&target, &env) {
        ELispExp::t()
    } else {
        ELispExp::nil()
    })
});

pub const CLOSE_BUFFER_CONFIRMED_DOC: &str = "(close-buffer--confirmed NAME): Close the buffer \
         NAME, its unsaved changes given up, asking close-buffer-query-functions still. Not \
         called directly -- the yes of `kill-buffer' about unsaved changes runs it.";

primitive!(close_buffer_confirmed, args, env, ctx, {
    let target = close_target(args, ctx)?;
    Ok(if ctx.close_buffer(&target, &env) {
        ELispExp::t()
    } else {
        ELispExp::nil()
    })
});

pub const BUFFER_STRING_DOC: &str = "(buffer-string): Return the whole text of the current \
         buffer, or of the part it is narrowed to.";

primitive!(buffer_string, _args, _env, ctx, {
    Ok(ELispExp::string(ctx.with_current_buffer(|buf| {
        if buf.narrowed() {
            buf.text.slice(buf.begv(), buf.zv())
        } else {
            // In one pass, where `slice` pays a lookup per character.
            buf.text.to_string()
        }
    })))
});

pub const BUFFER_SUBSTRING_DOC: &str = "(buffer-substring START END): Return the current buffer's \
         text between START and END, which may come in either order and are kept within the \
         buffer, or the part it is narrowed to.\n\n\
         Example:\n\
         (buffer-substring (point-min) (point))";

primitive!(buffer_substring, args, _env, ctx, {
    exact_arity(args, 2)?;
    let bound = |exp: &ELispExp<B>| match exp {
        ELispExp::Number(n) if n.is_finite() && *n >= 0.0 => Ok(*n as usize),
        other => Err(EvalError::WrongArgumentType {
            expected: "Number".into(),
            got: other.clone(),
        }),
    };
    let (from, to) = (bound(&args[0])?, bound(&args[1])?);

    Ok(ELispExp::string(ctx.with_current_buffer(|buf| {
        let (begv, zv) = (buf.begv(), buf.zv());
        buf.text
            .slice(from.min(to).clamp(begv, zv), from.max(to).clamp(begv, zv))
    })))
});

pub const CLEAR_BUFFER_DOC: &str = "(clear-buffer): Delete the whole text of the current buffer, \
         narrowed or not: a narrowed buffer is widened first, as Emacs does.";

primitive!(clear_buffer, _args, _env, ctx, {
    let happened = ctx.with_current_buffer_mut(|buf| {
        // Through the door rather than straight to `clear`, so that emptying
        // a buffer is undoable like any other deletion. The door uses `clear`
        // underneath for a whole-buffer range, so this costs one pass rather
        // than one deletion per character.
        if !buf.read_only() {
            buf.widen();
        }
        let len = buf.text.len();
        super::edits::delete_range(buf, 0, len)
    });

    Ok(super::edits::edited(ctx, happened))
});

/// Returns ARG as the name of a buffer: a string, as Emacs's `stringp`
/// wants it.
fn buffer_name_argument<B: BufferTrait>(
    arg: &ELispExp<B>,
) -> Result<String, EvalError<EditorState<B>>> {
    match arg {
        ELispExp::String(name) => Ok(name.to_string()),
        other => Err(EvalError::WrongArgumentType {
            expected: "String".into(),
            got: other.clone(),
        }),
    }
}

pub const BUFFER_NAME_DOC: &str = "(buffer-name &optional BUFFER): Return the name of BUFFER, the \
         current buffer by default, or nil when no buffer has that name any more. A buffer is \
         its name here, the string `current-buffer' answers, so BUFFER names itself.\n\n\
         Example:\n\
         (buffer-name)   ; \"*scratch*\"";

primitive!(buffer_name, args, _env, ctx, {
    if args.len() > 1 {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 1,
            got: args.len(),
        });
    }
    match args.first().filter(|arg| !arg.is_nil()) {
        None => Ok(ELispExp::string(ctx.get_current_buffer_name())),
        Some(arg) => {
            let name = buffer_name_argument(arg)?;
            Ok(if ctx.has_buffer(&name) {
                ELispExp::string(name)
            } else {
                ELispExp::nil()
            })
        }
    }
});

pub const GET_BUFFER_DOC: &str = "(get-buffer BUFFER-OR-NAME): Return the buffer named \
         BUFFER-OR-NAME, which is that name here, or nil when there is none.\n\n\
         Example:\n\
         (when (get-buffer \"*compilation*\") (switch-to-buffer \"*compilation*\"))";

primitive!(get_buffer, args, _env, ctx, {
    exact_arity(args, 1)?;
    let name = buffer_name_argument(&args[0])?;
    Ok(if ctx.has_buffer(&name) {
        ELispExp::string(name)
    } else {
        ELispExp::nil()
    })
});

pub const GET_BUFFER_CREATE_DOC: &str = "(get-buffer-create BUFFER-OR-NAME &optional \
         INHIBIT-BUFFER-HOOKS): Return the buffer named BUFFER-OR-NAME, first making it in \
         fundamental-mode, without showing it, when there is none, as `buffer-create' makes \
         one. An empty name is an error; INHIBIT-BUFFER-HOOKS is accepted and changes \
         nothing.\n\n\
         Example:\n\
         (with-current-buffer (get-buffer-create \"*log*\") (lambda () (insert \"done\\n\")))";

primitive!(get_buffer_create, args, env, ctx, {
    if args.is_empty() || args.len() > 2 {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 1,
            got: args.len(),
        });
    }
    let name = buffer_name_argument(&args[0])?;
    if name.is_empty() {
        return Err(EvalError::Signal {
            symbol: ELispExp::symbol("error".into()),
            data: ELispExp::proper_list(vec![ELispExp::string(
                "Empty string for buffer name is not allowed".into(),
            )]),
        });
    }
    if !ctx.has_buffer(&name) {
        ctx.new_buffer_as(&name, None, None, Default::default(), &env);
    }
    Ok(ELispExp::string(name))
});

pub const ERASE_BUFFER_DOC: &str = "(erase-buffer): Delete the whole text of the current buffer \
         as `clear-buffer' does, narrowed or not: a narrowed buffer is widened first. A \
         read-only buffer refuses and says so, where Emacs signals buffer-read-only.";

pub const BUFFER_SUBSTRING_NO_PROPERTIES_DOC: &str = "(buffer-substring-no-properties START \
         END): Return the text between START and END as `buffer-substring' does: a buffer's \
         text has no properties here, so the two are the same.";

pub const SWITCH_TO_BUFFER_DOC: &str = "(switch-to-buffer BUFFER-NAME): Show the buffer named \
         BUFFER-NAME in the focused window, make it current, and return the name; nil when there \
         is no such buffer, since this does not make one.";

primitive!(switch_to_buffer, args, _env, ctx, {
    if args.len() != 1 {
        Err(EvalError::WrongNumberOfArguments {
            expected: 1,
            got: args.len(),
        })
    } else {
        let buffer_name = match &args[0] {
            ELispExp::String(name) => Some(name.to_string()),
            ELispExp::Symbol(name) => Some(name.to_string()),
            _ => None,
        };
        if let Some(buffer_name) = buffer_name {
            if ctx.switch_to_buffer(&buffer_name) {
                Ok(args[0].clone())
            } else {
                Ok(ELispExp::nil())
            }
        } else {
            Err(EvalError::WrongArgumentType {
                expected: "String".into(),
                got: args.first().cloned().unwrap_or_else(ELispExp::nil),
            })
        }
    }
});

pub const WITH_CURRENT_BUFFER_DOC: &str = "(with-current-buffer NAME FUNCTION): Call FUNCTION \
         with no arguments while the buffer NAME is current, without showing it, and make the one \
         before current again, even when FUNCTION fails. Return what FUNCTION returns. A NAME \
         that is no buffer is an error.\n\n\
         Example:\n\
         (with-current-buffer \"*scratch*\" (lambda () (buffer-string)))";

primitive!(with_current_buffer, args, env, ctx, {
    exact_arity(args, 2)?;
    let name = match &args[0] {
        ELispExp::String(name) | ELispExp::Symbol(name) => name.to_string(),
        other => {
            return Err(EvalError::WrongArgumentType {
                expected: "String".into(),
                got: other.clone(),
            });
        }
    };
    let Some(previous) = ctx.set_current_buffer(&name) else {
        return Err(EvalError::RuntimeMessage(format!("No such buffer: {name}")));
    };

    // The call is not allowed to leave the editor pointing somewhere the caller
    // did not ask for, so the result is caught rather than propagated with `?`
    // and the buffer is put back either way. An error that escaped here would
    // strand every later command on whatever buffer this one happened to be
    // visiting.
    let result = risp::call_callable(&args[1], &[], env.clone(), ctx);
    ctx.set_current_buffer(&previous);
    result
});

pub const MAJOR_MODE_DOC: &str = "(major-mode &optional BUFFER): Return the major mode of BUFFER, \
         the current one by default, as a symbol, or nil when it does not exist.\n\n\
         Example:\n\
         (get (major-mode) 'tab-width)";

primitive!(major_mode, args, _env, ctx, {
    let name = buffer_argument(args, ctx)?;
    let Some(mode) = ctx.with_buffer(&name, |buf| buf.current_mode.clone()) else {
        return Ok(ELispExp::nil());
    };
    Ok(ELispExp::symbol(mode))
});

pub const SET_MAJOR_MODE_DOC: &str = "(set-major-mode MODE): Put the current buffer in MODE, \
         which must be a major mode the editor knows, and return MODE. A different mode runs the hooks \
         the `hooks' page describes; the same one changes nothing.\n\n\
         Example:\n\
         (set-major-mode 'rust-mode)";

primitive!(set_major_mode, args, env, ctx, {
    exact_arity(args, 1)?;
    let mode = crate::primitives::args::name(args.first())?;
    if !ctx.modes(|modes| modes.get(&mode).is_some_and(|found| !found.is_minor())) {
        return Err(EvalError::RuntimeMessage(format!(
            "No such major mode: {mode}"
        )));
    }
    let name = ctx.get_current_buffer_name();
    ctx.change_major_mode(&name, &mode, &env);
    Ok(ELispExp::symbol(mode))
});

/// Returns the name of the buffer the first argument names, or of the
/// current one when it is omitted.
///
/// Every per-buffer accessor takes its argument the same way -- `major-mode`,
/// `buffer-modified-p`, `buffer-modified-tick`, `buffer-file-name` -- so that
/// a listing can ask all of them about the same name without any of them being
/// the odd one out.
///
/// A *name* rather than a handle. Whether a buffer by that name exists is then
/// answered by the accessor that goes looking, one lock later, instead of
/// here: there is no point resolving it twice, and a handle resolved here
/// could go stale before its caller used it.
fn buffer_argument<B: BufferTrait>(
    args: &[ELispExp<B>],
    ctx: &EditorState<B>,
) -> Result<String, EvalError<EditorState<B>>> {
    Ok(args::optional_name(args.first(), "String naming a buffer")?
        .unwrap_or_else(|| ctx.get_current_buffer_name()))
}

pub const BUFFER_MODIFIED_P_DOC: &str = "(buffer-modified-p &optional BUFFER): Return t when \
         BUFFER, the current one by default, has changes that have not been saved, nil when it \
         has none or does not exist.";

pub const SET_BUFFER_MODIFIED_P_DOC: &str = "(set-buffer-modified-p FLAG): Say whether the \
         current buffer has unsaved changes, as nil does not and anything else does, and return \
         FLAG. For a listing, which writes its own text and has nothing to save, as dired and the \
         buffer list do after drawing; the text is left as it is.\n\n\
         Example:\n\
         (set-buffer-modified-p nil)";

primitive!(set_buffer_modified_p, args, _env, ctx, {
    exact_arity(args, 1)?;
    let flag = args[0].is_truthy();
    ctx.with_current_buffer_mut(|buf| buf.is_modified = flag);
    Ok(args[0].clone())
});

primitive!(buffer_modified_p, args, _env, ctx, {
    let name = buffer_argument(args, ctx)?;
    let modified = ctx.with_buffer(&name, |buf| buf.is_modified) == Some(true);
    Ok(if modified {
        ELispExp::t()
    } else {
        ELispExp::nil()
    })
});

pub const BUFFER_MODIFIED_TICK_DOC: &str = "(buffer-modified-tick &optional BUFFER): Return \
         a number that changes at every change to the text of BUFFER, the current one by \
         default, or nil when it does not exist.\n\n\
         Saving does not change it, nor does `set-buffer-modified-p'. Keep the number beside \
         something computed from the text: while the number is the same, so is the text.\n\n\
         Example:\n\
         (setq seen (buffer-modified-tick))";

primitive!(buffer_modified_tick, args, _env, ctx, {
    let name = buffer_argument(args, ctx)?;
    // A float holds every integer up to 2^53: more changes than a buffer sees.
    Ok(match ctx.with_buffer(&name, |buf| buf.version) {
        Some(version) => ELispExp::number(version as f64),
        None => ELispExp::nil(),
    })
});

pub const BUFFER_FILE_NAME_DOC: &str = "(buffer-file-name &optional BUFFER): Return the file \
         BUFFER, the current one by default, is visiting, or nil when it has none or does not \
         exist.";

primitive!(buffer_file_name, args, _env, ctx, {
    let name = buffer_argument(args, ctx)?;
    let path = ctx
        .with_buffer(&name, |buf| buf.file_path.clone())
        .flatten();
    Ok(match path {
        Some(path) => ELispExp::string(path),
        None => ELispExp::nil(),
    })
});

/// Registers the primitives of the buffers: making, switching, reading and
/// killing them.
///
/// Called by [`super::install_primitives`].
pub(super) fn install<B: BufferTrait>(into: &Registry<B>) {
    // Remembering something about one buffer, for as long as it exists.
    into.function("buffer-put", buffer_put, BUFFER_PUT_DOC);
    into.command(
        "rename-buffer",
        rename_buffer,
        &["sRename buffer (to new name): ", "P"],
        RENAME_BUFFER_DOC,
    );
    into.function("buffer-get", buffer_get, BUFFER_GET_DOC);
    into.function("buffer-substring", buffer_substring, BUFFER_SUBSTRING_DOC);
    into.function(
        "buffer-substring-no-properties",
        buffer_substring,
        BUFFER_SUBSTRING_NO_PROPERTIES_DOC,
    );
    into.function("buffer-name", buffer_name, BUFFER_NAME_DOC);
    into.function("get-buffer", get_buffer, GET_BUFFER_DOC);
    into.function(
        "get-buffer-create",
        get_buffer_create,
        GET_BUFFER_CREATE_DOC,
    );
    into.function("switch-to-buffer", switch_to_buffer, SWITCH_TO_BUFFER_DOC);
    into.function("current-buffer", current_buffer, CURRENT_BUFFER_DOC);
    into.function("buffer-create", buffer_create, BUFFER_CREATE_DOC);
    into.function("close-buffer", close_buffer, CLOSE_BUFFER_DOC);
    // The same function under Emacs' name, and *this* is the one registered as
    // a command: `M-x close-buffer` would be a second way to reach one thing,
    // named what no Emacs user would look for.
    into.command(
        "kill-buffer",
        close_buffer,
        &["bKill buffer: "],
        KILL_BUFFER_DOC,
    );
    into.command(
        "kill-buffer-without-saving",
        kill_buffer_without_saving,
        &["bKill buffer without saving: "],
        KILL_BUFFER_WITHOUT_SAVING_DOC,
    );
    into.function(
        "close-buffer--confirmed",
        close_buffer_confirmed,
        CLOSE_BUFFER_CONFIRMED_DOC,
    );
    into.function("buffer-size", buffer_size, BUFFER_SIZE_DOC);
    into.function("buffer-string", buffer_string, BUFFER_STRING_DOC);
    into.function("clear-buffer", clear_buffer, CLEAR_BUFFER_DOC);
    into.function("erase-buffer", clear_buffer, ERASE_BUFFER_DOC);
    into.function(
        "with-current-buffer",
        with_current_buffer,
        WITH_CURRENT_BUFFER_DOC,
    );
    into.function(
        "set-buffer-read-only",
        set_buffer_read_only,
        SET_BUFFER_READ_ONLY_DOC,
    );
    into.command("read-only-mode", read_only_mode, &["P"], READ_ONLY_MODE_DOC);
    into.function(
        "buffer-read-only-p",
        buffer_read_only_p,
        BUFFER_READ_ONLY_P_DOC,
    );
    into.function(
        "buffer-modified-p",
        buffer_modified_p,
        BUFFER_MODIFIED_P_DOC,
    );
    into.function(
        "buffer-modified-tick",
        buffer_modified_tick,
        BUFFER_MODIFIED_TICK_DOC,
    );
    into.function(
        "set-buffer-modified-p",
        set_buffer_modified_p,
        SET_BUFFER_MODIFIED_P_DOC,
    );
    into.function("buffer-file-name", buffer_file_name, BUFFER_FILE_NAME_DOC);
    into.function("major-mode", major_mode, MAJOR_MODE_DOC);
    into.function("set-major-mode", set_major_mode, SET_MAJOR_MODE_DOC);
}
