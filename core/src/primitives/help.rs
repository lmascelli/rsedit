//! What the editor can be asked about itself: what a key runs, where a
//! command is bound, what arguments it collects, and the next key sequence,
//! read for a page to describe. The answers are the editor's own, and the
//! pages that show them are `help.lisp`.
//!
//! Design: `doc/architettura-editor.typ, <aiuto>`.
use super::*;
use crate::editor::KEY_CAPTURE_FUNCTION;
use crate::input::describe_keys;
use crate::managers::BindingSource;

/// Returns a binding as Lisp sees it, `(KEYS TARGET SOURCE)`, with TARGET
/// turned from the syntax a keymap stores into data: a `Form` is no list to
/// `car`, and the command inside it could not be reached.
fn binding_form<B: BufferTrait>(
    keys: String,
    target: ELispExp<B>,
    source: BindingSource,
) -> ELispExp<B> {
    ELispExp::proper_list(vec![
        ELispExp::string(keys),
        risp::form_to_data(&target),
        ELispExp::string(source.name().to_string()),
    ])
}

/// Returns, as `keymap-bindings` lists it, what a character typed alone runs
/// when no keymap binds it: under the key `<char>`, as `define-key` takes it,
/// since it stands for all of those characters. `None` when nothing does.
fn character_rule<B: BufferTrait>(ctx: &EditorState<B>) -> Option<ELispExp<B>> {
    ctx.character_binding()
        .map(|(target, source)| binding_form("<char>".into(), target, source))
}

fn key_argument<B: BufferTrait>(args: &[ELispExp<B>]) -> Option<Vec<KeyEvent>> {
    match args.first() {
        Some(ELispExp::String(text)) => parse_key_sequence(text),
        _ => None,
    }
}

pub const KEY_BINDING_DOC: &str = "(key-binding KEYS): Return what pressing KEYS would run in the \
         current buffer, as (KEYS TARGET SOURCE), or nil for keys bound to nothing or the start \
         of a longer sequence. SOURCE names the keymap: \"transient\", \"local\", \"minor\", \
         \"mode\" or \"global\". The answer comes from the lookup a key press makes.\n\n\
         Example:\n\
         (key-binding \"C-x C-f\")   ; (\"C-x C-f\" (find-file) \"global\")";

primitive!(key_binding, args, _env, ctx, {
    exact_arity(args, 1)?;
    let Some(keys) = key_argument(args) else {
        ctx.log_diagnostic(&format!("key-binding: bad key sequence {:?}", args[0]));
        return Ok(ELispExp::nil());
    };
    Ok(match ctx.key_binding(&keys) {
        Some(binding) => binding_form(binding.described(), binding.target, binding.source),
        None => ELispExp::nil(),
    })
});

pub const KEYS_WITH_PREFIX_DOC: &str = "(keys-with-prefix KEYS): Return every binding in effect \
         that begins with KEYS and is longer, sorted, each as (KEYS TARGET SOURCE). Empty when \
         KEYS begins none; the empty string gives every binding.\n\n\
         Example:\n\
         (keys-with-prefix \"C-x r\")";

primitive!(keys_with_prefix, args, _env, ctx, {
    exact_arity(args, 1)?;
    let ELispExp::String(text) = &args[0] else {
        return Err(EvalError::WrongArgumentType {
            expected: "String".into(),
            got: args[0].clone(),
        });
    };
    let prefix = if text.trim().is_empty() {
        Vec::new()
    } else {
        match parse_key_sequence(text) {
            Some(keys) => keys,
            None => {
                ctx.log_diagnostic(&format!("keys-with-prefix: bad key sequence {text}"));
                return Ok(ELispExp::nil());
            }
        }
    };

    // The rule for the characters begins with no key, so only the empty
    // prefix, which asks for everything, has it.
    let rule = prefix.is_empty().then(|| character_rule(ctx)).flatten();
    let found: Vec<ELispExp<B>> = rule
        .into_iter()
        .chain(
            ctx.key_bindings()
                .into_iter()
                .filter(|binding| {
                    binding.keys.len() > prefix.len() && binding.keys.starts_with(&prefix)
                })
                .map(|binding| binding_form(binding.described(), binding.target, binding.source)),
        )
        .collect();
    Ok(ELispExp::proper_list(found))
});

pub const KEYMAP_PREFIXES_DOC: &str = "(keymap-prefixes NAME): Return the configured prefixes \
     leading to the named keymap NAME, sorted as strings. An empty list means no prefix \
     currently leads to the map. Paths include the complete sequence through any enclosing \
     named keymaps.\n\n\
     Example:\n\
     (keymap-prefixes 'tools-map)";

primitive!(keymap_prefixes, args, _env, ctx, {
    exact_arity(args, 1)?;
    let name = args::name(args.first())?;
    let active = ctx.keymap_modes();
    let mut prefixes: Vec<String> = ctx.modes(|modes| {
        modes
            .keymap_paths(&name)
            .iter()
            .chain(modes.mode_paths(&active).flat_map(|paths| paths.get(&name)))
            .map(|keys| describe_keys(keys))
            .collect()
    });
    prefixes.sort();
    prefixes.dedup();
    Ok(ELispExp::proper_list(
        prefixes.into_iter().map(ELispExp::string).collect(),
    ))
});

pub const PREFIX_KEYMAPS_DOC: &str = "(prefix-keymaps KEYS): Return the named keymaps reached \
     through the complete key sequence KEYS, sorted by name. Each name is a symbol. Return nil \
     when KEYS is not associated with a named keymap.\n\n\
     Example:\n\
     (prefix-keymaps \"<f8>\")";

primitive!(prefix_keymaps, args, _env, ctx, {
    exact_arity(args, 1)?;
    let keys = super::keymaps::keymap_sequence(args.first())?;
    let active = ctx.keymap_modes();
    let mut names = ctx.modes(|modes| {
        let mut names = modes.keymaps_for_prefix(&keys);
        names.extend(
            modes
                .mode_paths(&active)
                .flat_map(|paths| paths.names_for(&keys)),
        );
        names
    });
    names.sort();
    names.dedup();
    Ok(ELispExp::proper_list(
        names.into_iter().map(ELispExp::symbol).collect(),
    ))
});

pub const KEYMAP_BINDINGS_DOC: &str = "(keymap-bindings): Return every binding in effect in the \
         current buffer, sorted by key, each as (KEYS TARGET SOURCE) under the keymap that wins \
         it; a binding another keymap hides is left out. First, as (\"<char>\" TARGET SOURCE), \
         what a character typed alone runs when no keymap binds it, if anything does.";

primitive!(keymap_bindings, _args, _env, ctx, {
    // The rule first: it stands for many keys, so it sorts with none of them.
    Ok(ELispExp::proper_list(
        character_rule(ctx)
            .into_iter()
            .chain(
                ctx.key_bindings().into_iter().map(|binding| {
                    binding_form(binding.described(), binding.target, binding.source)
                }),
            )
            .collect(),
    ))
});

pub const WHERE_IS_DOC: &str = "(where-is COMMAND): Return the keys that run COMMAND in the \
         current buffer, sorted, as strings; empty when none does. Only a binding that names \
         COMMAND and gives it no arguments of its own counts.\n\n\
         Example:\n\
         (where-is 'find-file)   ; (\"C-x C-f\")";

primitive!(where_is, args, _env, ctx, {
    exact_arity(args, 1)?;
    let name = match &args[0] {
        ELispExp::Symbol(name) | ELispExp::String(name) => name.to_string(),
        other => {
            return Err(EvalError::WrongArgumentType {
                expected: "Symbol".into(),
                got: other.clone(),
            });
        }
    };
    // A binding is what `define-key` was handed: a symbol, a form, or the
    // list a quoted `'(quit)` evaluates to. Key resolution runs the three
    // alike, so here all three name the command.
    let names_command = |target: &ELispExp<B>| match target {
        ELispExp::Symbol(bound) => bound.as_str() == name,
        ELispExp::Form(items) => match items.as_slice() {
            [ELispExp::Symbol(bound)] => bound.as_str() == name,
            _ => false,
        },
        other if !other.is_nil() => {
            let items: Vec<ELispExp<B>> = other.iter().collect();
            match items.as_slice() {
                [ELispExp::Symbol(bound)] => bound.as_str() == name,
                _ => false,
            }
        }
        _ => false,
    };
    let found: Vec<ELispExp<B>> = ctx
        .key_bindings()
        .into_iter()
        .filter(|binding| names_command(&binding.target))
        .map(|binding| ELispExp::string(binding.described()))
        .collect();
    Ok(ELispExp::proper_list(found))
});

pub const COMMAND_SPECS_DOC: &str = "(command-specs NAME): Return the argument codes the command \
         NAME was registered with, as strings such as \"fFind file: \", or nil when it takes none \
         or is no command.\n\n\
         Example:\n\
         (command-specs \"find-file\")";

primitive!(command_specs, args, _env, ctx, {
    exact_arity(args, 1)?;
    let name = match &args[0] {
        ELispExp::Symbol(name) | ELispExp::String(name) => name.to_string(),
        other => {
            return Err(EvalError::WrongArgumentType {
                expected: "Symbol".into(),
                got: other.clone(),
            });
        }
    };
    Ok(match ctx.command_specs(&name) {
        Some(specs) => ELispExp::proper_list(
            specs
                .into_iter()
                .map(|spec| ELispExp::string(spec.code()))
                .collect(),
        ),
        None => ELispExp::nil(),
    })
});

pub const READ_KEY_SEQUENCE_DOC: &str = "(read-key-sequence FUNCTION): Hand the next key sequence \
         to FUNCTION instead of running it, and return t. FUNCTION is called as (FUNCTION KEYS \
         TARGET SOURCE): KEYS written as a binding writes them, TARGET the form they would run, \
         quoted, and SOURCE the keymap as `key-binding' names it, \"prefix-argument\" for C-u, \
         \"mouse\" for a click that no keymap binds and that does TARGET by itself, or nil for \
         keys bound to nothing. A prefix waits for the rest of its sequence. This sets \
         `*key-capture-function*', and setting that to nil cancels it.\n\n\
         Example:\n\
         (read-key-sequence (lambda (keys target source) (message \"%s runs %s\" keys target)))";

primitive!(read_key_sequence, args, env, _ctx, {
    exact_arity(args, 1)?;
    if args[0].is_nil() {
        return Err(EvalError::WrongArgumentType {
            expected: "a function to call with the key sequence".into(),
            got: args[0].clone(),
        });
    }
    // The root, not here: this is read on a *later* keystroke, and a binding
    // made in the calling function's scope is gone by then -- silently, with
    // the capture simply never happening.
    env.set_root_variable(KEY_CAPTURE_FUNCTION.into(), args[0].clone());
    Ok(ELispExp::t())
});

pub const FUNCTION_SOURCE_DOC: &str = "(function-source NAME): Return (FILE LINE COLUMN) for the \
         current definition of NAME, a symbol or string. Both numbers start at 1 and columns \
         count characters. As in describe-function, a macro takes precedence. Return nil when \
         there is no known source file for this definition. Never loads a module.\n\n\
         Example:\n\
         (function-source 'describe-function)";

primitive!(function_source, args, env, ctx, {
    exact_arity(args, 1)?;
    let name = args::name(args.first())?;
    let Some(ELispExp::Lambda(lambda)) = env.get_macro(&name).or_else(|| env.get_function(&name))
    else {
        return Ok(ELispExp::nil());
    };
    let Some(at) = ctx.loader(|loader| loader.definition_source(&lambda)) else {
        return Ok(ELispExp::nil());
    };
    // Only help and explicit queries touch the filesystem, outside the lock.
    let path = std::path::Path::new(at.file.as_ref());
    if !path.is_absolute() || !path.is_file() {
        return Ok(ELispExp::nil());
    }
    Ok(ELispExp::proper_list(vec![
        ELispExp::string(at.file.to_string()),
        ELispExp::number(at.line.into()),
        ELispExp::number(at.column.into()),
    ]))
});

pub const HELP_INITIAL_NAME_DOC: &str = "(help--initial-name KIND NAME): Return the string NAME \
         if it names a function or macro for KIND function, or a bound or documented variable \
         or declared hook for KIND variable. Return nil for an unknown name or no name at point.";

primitive!(help_initial_name, args, env, ctx, {
    exact_arity(args, 2)?;
    let ELispExp::String(name) = &args[1] else {
        return Ok(ELispExp::nil());
    };
    // Probe the exact name without interning arbitrary buffer text, listing
    // all completions or logging missing documentation for ordinary words.
    let known = match args::name(args.first())?.as_str() {
        "function" => {
            matches!(
                env.get_function(name),
                Some(ELispExp::Lambda(_) | ELispExp::Primitive { .. } | ELispExp::Native { .. })
            ) || matches!(env.get_macro(name), Some(ELispExp::Lambda(_)))
        }
        "variable" => {
            env.get_variable(name).is_some()
                || env
                    .get_property(name, risp::VARIABLE_DOCUMENTATION)
                    .is_some()
                || ctx.hook_declaration(name).is_some()
        }
        _ => false,
    };
    Ok(if known {
        args[1].clone()
    } else {
        ELispExp::nil()
    })
});

pub const HELP_MACRO_DOC_DOC: &str = "(help--macro-doc SYMBOL): Return (ARGLIST DOC) for the \
         macro SYMBOL names, its parameters as strings and its docstring or nil, or nil when it \
         names no macro.";

primitive!(help_macro_doc, args, env, _ctx, {
    exact_arity(args, 1)?;
    let name = match &args[0] {
        ELispExp::Symbol(name) | ELispExp::String(name) => name.to_string(),
        other => {
            return Err(EvalError::WrongArgumentType {
                expected: "Symbol".into(),
                got: other.clone(),
            });
        }
    };
    let Some(ELispExp::Lambda(lambda)) = env.get_macro(&name) else {
        return Ok(ELispExp::nil());
    };
    let mut arglist: Vec<ELispExp<B>> = lambda
        .params
        .iter()
        .map(|param| ELispExp::string(param.to_string()))
        .collect();
    if !lambda.optionals.is_empty() {
        arglist.push(ELispExp::string("&optional".into()));
        arglist.extend(
            lambda
                .optionals
                .iter()
                .map(|param| ELispExp::string(param.to_string())),
        );
    }
    if let Some(rest) = &lambda.rest {
        arglist.push(ELispExp::string("&rest".into()));
        arglist.push(ELispExp::string(rest.to_string()));
    }
    // `defmacro' leaves the docstring as the first form of the body, where
    // `defun' keeps it apart; a string followed by more body is one.
    let doc = match (&lambda.doc, lambda.body.first()) {
        (Some(doc), _) => Some(doc.to_string()),
        (None, Some(ELispExp::String(text))) if lambda.body.len() > 1 => Some(text.to_string()),
        _ => None,
    };
    Ok(ELispExp::proper_list(vec![
        ELispExp::proper_list(arglist),
        doc.map_or_else(ELispExp::nil, ELispExp::string),
    ]))
});

/// Registers the primitives the help commands are built on.
///
/// Called by [`super::install_primitives`].
pub(super) fn install<B: BufferTrait>(into: &Registry<B>) {
    into.function("key-binding", key_binding, KEY_BINDING_DOC);
    into.function("keys-with-prefix", keys_with_prefix, KEYS_WITH_PREFIX_DOC);
    into.function("keymap-prefixes", keymap_prefixes, KEYMAP_PREFIXES_DOC);
    into.function("prefix-keymaps", prefix_keymaps, PREFIX_KEYMAPS_DOC);
    into.function("keymap-bindings", keymap_bindings, KEYMAP_BINDINGS_DOC);
    into.function("where-is", where_is, WHERE_IS_DOC);
    into.function("command-specs", command_specs, COMMAND_SPECS_DOC);
    into.function("function-source", function_source, FUNCTION_SOURCE_DOC);
    into.function(
        "help--initial-name",
        help_initial_name,
        HELP_INITIAL_NAME_DOC,
    );
    into.function("help--macro-doc", help_macro_doc, HELP_MACRO_DOC_DOC);
    into.function(
        "read-key-sequence",
        read_key_sequence,
        READ_KEY_SEQUENCE_DOC,
    );
}
