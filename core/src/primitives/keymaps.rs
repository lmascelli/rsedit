//! Binding keys from Lisp: the global, mode and buffer keymaps, the
//! transient keymap a question puts up, and the repeat keys, with `repeat`.
//!
//! Design: `doc/architettura-editor.typ, <keymap>`.
use super::*;

/// Returns EXP, the command of a binding, as the expression its key runs: a
/// symbol naming a function becomes a call, `(next-line)`, and anything else
/// runs as written, which is what lets a binding be `'(insert "x")`.
/// `define-key` and `set-transient-keymap` both bind through here.
fn command_ast<B: BufferTrait>(
    exp: &ELispExp<B>,
    env: &std::sync::Arc<Env<EditorState<B>>>,
) -> ELispExp<B> {
    match exp {
        // Only when it names one: a symbol that is not a function is a
        // variable reference, and wrapping it would call something that does
        // not exist rather than reading what does.
        ELispExp::Symbol(name) if env.get_function(name).is_some() => {
            ELispExp::form(vec![exp.clone()])
        }
        other => other.clone(),
    }
}

/// Returns t when the binding was made in the keymap of MODE, or the global
/// one; otherwise the error that MODE does not exist, which a binding nobody
/// sees take would otherwise be.
fn bound_or_no_mode<B: BufferTrait>(
    bound: bool,
    mode: Option<&str>,
) -> Result<ELispExp<B>, EvalError<EditorState<B>>> {
    if bound {
        return Ok(ELispExp::t());
    }
    Err(EvalError::RuntimeMessage(format!(
        "define-key: no mode named {}",
        mode.unwrap_or_default()
    )))
}

pub const DEFINE_KEY_DOC: &str = "(define-key MODE KEY COMMAND): Bind KEY, a key sequence such as \
         \"C-x C-f\" or \"<ret>\", to COMMAND in the global keymap when MODE is nil, or in the \
         keymap of the mode MODE. COMMAND is the name of a function, run with no arguments, an \
         expression, evaluated as written, or nil, which takes KEY's binding away. Return t; a KEY \
         that is no key, or a MODE that does not exist, is an error. Modifiers come in any order, \
         each once: \"M-C-x\" is \"C-M-x\", and \"C-S-a\" is \"C-A\". The KEY \"<char>\" binds the \
         characters the keymap does not: COMMAND is then a function, given the character as a \
         string, or nil to take it away.\n\n\
         Example:\n\
         (define-key nil \"C-c l\" 'goto-line)\n\
         (define-key 'rust-mode \"C-c d\" '(insert \"dbg!()\"))";

primitive!(define_key, args, env, ctx, {
    if args.len() != 3 {
        Err(EvalError::WrongNumberOfArguments {
            expected: 3,
            got: args.len(),
        })
    } else {
        if let (mode, ELispExp::String(key_str), ast) = (&args[0], &args[1], &args[2]) {
            let mode_name: Option<String> = match mode {
                ELispExp::Symbol(mode_name) | ELispExp::String(mode_name) => {
                    if mode_name.as_str() == "nil" {
                        None
                    } else {
                        Some(mode_name.to_string())
                    }
                }
                _ => {
                    return Err(EvalError::WrongArgumentType {
                        expected: "Symbol, String, Symbol".into(),
                        got: ELispExp::string(format!(
                            "{:?}, {:?}, {:?}",
                            &args[0], &args[1], &args[2]
                        )),
                    });
                }
            };

            if key_str.as_str() == "<char>" {
                if !ast.is_nil() && !matches!(ast, ELispExp::Symbol(_) | ELispExp::Lambda(_)) {
                    return Err(EvalError::WrongArgumentType {
                        expected: "Function name, lambda or nil for <char>".into(),
                        got: ast.clone(),
                    });
                }
                let bound = ctx.modes_mut(|modes| match &mode_name {
                    Some(name) => {
                        modes.edit(name, |mode| mode.keymaps.set_character_handler(ast.clone()))
                    }
                    None => {
                        modes.global_keymap_mut().set_character_handler(ast.clone());
                        true
                    }
                });
                return bound_or_no_mode(bound, mode_name.as_deref());
            }

            let actual_ast = command_ast(ast, &env);
            if let Some(keys) = parse_key_sequence(key_str) {
                if ast.is_nil() {
                    // nil takes the binding away, so that the key is free
                    // again -- to a lower keymap, or for a prefix it kept.
                    let found = ctx.modes_mut(|modes| match &mode_name {
                        Some(name) => modes.edit(name, |mode| {
                            mode.keymaps.remove(&keys);
                        }),
                        None => {
                            modes.global_keymap_mut().remove(&keys);
                            true
                        }
                    });
                    return bound_or_no_mode(found, mode_name.as_deref());
                }
                let bound = ctx.modes_mut(|modes| match &mode_name {
                    Some(name) => modes.edit(name, |mode| mode.keymaps.insert(keys, actual_ast)),
                    None => {
                        modes.global_keymap_mut().insert(keys, actual_ast);
                        true
                    }
                });
                bound_or_no_mode(bound, mode_name.as_deref())
            } else {
                // An error, not a line in the log: a binding that does not
                // take is one the user is waiting to see work.
                Err(EvalError::RuntimeMessage(format!(
                    "Invalid key sequence: {key_str}"
                )))
            }
        } else {
            Err(EvalError::WrongArgumentType {
                expected: "String, Symbol".into(),
                got: ELispExp::string(format!("{:?}, {:?}", &args[0], &args[1])),
            })
        }
    }
});

pub const SET_LOCAL_KEYMAP_DOC: &str = "(set-local-keymap MODE): Give the current buffer the \
         keymap of the mode MODE, looked in after a transient keymap and before the buffer's own \
         mode, which stays as it is; nil takes it away. Return MODE; an unknown mode is refused. \
         (buffer-get 'local-keymap) reads it back.";

primitive!(set_local_keymap, args, _env, ctx, {
    exact_arity(args, 1)?;
    if !args[0].is_nil() {
        let name = args::name(args.first())?;
        if !ctx.modes(|modes| modes.get(&name).is_some()) {
            return Err(EvalError::RuntimeMessage(format!(
                "Unknown keymap mode: {name}"
            )));
        }
    }
    ctx.with_current_buffer_mut(|buf| {
        if args[0].is_nil() {
            buf.forget_data("lisp:local-keymap");
        } else {
            buf.put_data("lisp:local-keymap", args[0].clone());
        }
    });
    // A lifecycle hook may install a map in a hidden buffer while the user
    // has a partial key sequence in the focused one.
    if ctx.focused_window_buffer().as_deref() == Some(ctx.get_current_buffer_name().as_str()) {
        ctx.abandon_pending_input();
    }
    Ok(args[0].clone())
});

pub const SET_TRANSIENT_KEYMAP_DOC: &str = "(set-transient-keymap BINDINGS &optional MESSAGE \
         PASS-THROUGH): Put up a keymap looked in before every other, until \
         `clear-transient-keymap' takes it down, and return t. BINDINGS is a list of (KEY . \
         COMMAND), written as for `define-key'; MESSAGE shows in the echo area while it stands. A \
         key it does not bind does nothing, or, with PASS-THROUGH, goes on to the other keymaps \
         while the keymap stays. Nothing but its own bindings takes it down.\n\n\
         With PASS-THROUGH the symbol release, the keymap is an offer, as Emacs' \
         `set-transient-map': it stays while its own keys are pressed, and the first key it \
         does not bind takes it down and goes on to the other keymaps. An offer is not put up \
         over a keymap that asks a question or filters what is typed, and nil is returned.\n\n\
         Example:\n\
         (set-transient-keymap (list (cons \"C-g\" 'clear-transient-keymap)) \"C-g to go on\")";

primitive!(set_transient_keymap, args, env, ctx, {
    if args.is_empty() || args.len() > 3 {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 1,
            got: args.len(),
        });
    }
    let mut keymap = Keymap::new();
    let mut bound = 0;
    for binding in args[0].iter() {
        let (key, command) = match &binding {
            ELispExp::Cons(cell) => (cell.car.clone(), cell.cdr.clone()),
            other => {
                return Err(EvalError::WrongArgumentType {
                    expected: "a (KEY . COMMAND) pair".into(),
                    got: other.clone(),
                });
            }
        };
        let ELispExp::String(key) = &key else {
            return Err(EvalError::WrongArgumentType {
                expected: "String naming a key".into(),
                got: key.clone(),
            });
        };
        // A key that does not parse fails the whole call rather than being
        // dropped: a modal map with a missing binding is a map the user cannot
        // get out of, and finding that out by pressing Escape and having
        // nothing happen is the worst possible time.
        let Some(keys) = super::parse_key_sequence(key) else {
            return Err(EvalError::RuntimeMessage(format!(
                "{key:?} is not a key sequence"
            )));
        };
        // Through the same rule `define-key` uses, so that a binding written
        // one way means what it means written the other.
        keymap.insert(keys, command_ast(&command, &env));
        bound += 1;
    }
    if bound == 0 {
        return Err(EvalError::RuntimeMessage(
            "A transient keymap with no bindings could never be dismissed".into(),
        ));
    }
    let message = match args.get(1) {
        Some(ELispExp::String(message)) => message.to_string(),
        _ => String::new(),
    };
    let on_unbound = match args.get(2) {
        Some(ELispExp::Symbol(name)) if name.as_str() == "release" => OnUnbound::Release,
        Some(flag) if flag.is_truthy() => OnUnbound::Pass,
        _ => OnUnbound::Refuse,
    };
    // An offer does not take the keys of a question or of a filter, as the
    // repeat keys do not: see `install_repeat_keymap'.
    if on_unbound == OnUnbound::Release && ctx.transient_holds_keys() {
        return Ok(ELispExp::nil());
    }
    ctx.set_transient_keymap(TransientKeymap {
        keymap,
        on_unbound,
        message,
        owner: None,
    });
    Ok(ELispExp::t())
});

pub const CLEAR_TRANSIENT_KEYMAP_DOC: &str = "(clear-transient-keymap): Take down the keymap \
         `set-transient-keymap' put up, so that keys reach the buffer's keymaps again, and return \
         t. The binding of that keymap that ends what it was put up for calls this: the keymap \
         does not go by itself.";

primitive!(clear_transient_keymap, _args, _env, ctx, {
    ctx.clear_transient_keymap();
    Ok(ELispExp::t())
});

pub const DEFINE_REPEAT_KEY_DOC: &str = "(define-repeat-key COMMAND KEY): Offer KEY, a single \
         key, after COMMAND runs: pressing it runs COMMAND again, and offers it again. The offer \
         shows in the echo area, and any other key ends it and does what it always does. Return \
         t.\n\n\
         Example:\n\
         (define-repeat-key 'kill-word \"d\")   ; M-d d d kills three words";

primitive!(define_repeat_key, args, _env, ctx, {
    exact_arity(args, 2)?;
    let command = match &args[0] {
        ELispExp::Symbol(name) | ELispExp::String(name) => name.to_string(),
        other => {
            return Err(EvalError::WrongArgumentType {
                expected: "Symbol or String".into(),
                got: other.clone(),
            });
        }
    };
    let ELispExp::String(key) = &args[1] else {
        return Err(EvalError::WrongArgumentType {
            expected: "String".into(),
            got: args[1].clone(),
        });
    };
    // One key, not a sequence: a repeat key that took two presses would not be
    // saving anybody anything, and the map would have to stay up between them.
    let parsed = super::parse_key_sequence(key).filter(|keys| keys.len() == 1);
    let Some(keys) = parsed else {
        return Err(EvalError::RuntimeMessage(format!(
            "{key:?} is not a single key, so it cannot repeat a command"
        )));
    };
    ctx.set_repeat_key(&command, keys[0].clone());
    Ok(ELispExp::t())
});

pub const REPEAT_DOC: &str = "(repeat): Run the last command again, and return what it returned. \
         A command that asks for arguments asks again. With nothing run yet, say so and return \
         nil. C-x z, and z after it.\n\n\
         Example:\n\
         (define-key nil \"C-c r\" 'repeat)";

primitive!(repeat, _args, env, ctx, {
    let Some(form) = ctx.last_command_form() else {
        ctx.set_echo_message("No command to repeat");
        return Ok(ELispExp::nil());
    };
    // Evaluated here rather than pushed back through the key handler: this is
    // already running inside a command, so it inherits that command's undo
    // group and hooks. Re-entering the dispatcher would open a second one
    // inside the first.
    risp::eval(&form, env.clone(), ctx)
});

/// Registers the primitives of keymaps and of repetition.
///
/// Called by [`super::install_primitives`].
pub(super) fn install<B: BufferTrait>(into: &Registry<B>) {
    into.function("define-key", define_key, DEFINE_KEY_DOC);
    into.function("set-local-keymap", set_local_keymap, SET_LOCAL_KEYMAP_DOC);
    // A keymap that is a question. Not commands: `M-x set-transient-keymap`
    // would put the editor into a state whose way out is in an argument the
    // user was never asked for.
    into.function(
        "set-transient-keymap",
        set_transient_keymap,
        SET_TRANSIENT_KEYMAP_DOC,
    );
    into.function(
        "clear-transient-keymap",
        clear_transient_keymap,
        CLEAR_TRANSIENT_KEYMAP_DOC,
    );
    into.function(
        "define-repeat-key",
        define_repeat_key,
        DEFINE_REPEAT_KEY_DOC,
    );
    into.command("repeat", repeat, &[], REPEAT_DOC);
}
