//! The hooks from Lisp: declaring one, as a module does for the hooks it
//! runs, running one, and looking at what is declared and who is on each.
//!
//! Design: `doc/architettura-editor.typ, <hook>`.
use super::*;
use crate::editor::{EditorState, HookRun, misnamed_hook};
use crate::managers::{HookDeclaration, HookScope};
use crate::primitives::args;
use std::sync::Arc;

/// The keywords `define-hook` takes.
const DEFINE_HOOK_KEYWORDS: &[&str] = &[":arguments", ":scope"];

/// Returns the string at INDEX of ARGS, the name of a hook or its
/// documentation as WHAT says.
fn string_arg<B: BufferTrait>(
    args: &[ELispExp<B>],
    index: usize,
    what: &str,
) -> Result<String, EvalError<EditorState<B>>> {
    match args.get(index) {
        Some(ELispExp::String(text)) => Ok(text.to_string()),
        other => Err(EvalError::WrongArgumentType {
            expected: what.into(),
            got: other.cloned().unwrap_or_else(ELispExp::nil),
        }),
    }
}

/// Returns SCOPE as the symbol Lisp knows it by.
fn scope_symbol<B: BufferTrait>(scope: HookScope) -> ELispExp<B> {
    ELispExp::symbol(
        match scope {
            HookScope::Buffer => "buffer",
            HookScope::Global => "global",
        }
        .into(),
    )
}

pub const DEFINE_HOOK_DOC: &str = "(define-hook NAME DOC &key :arguments :scope): Declare the \
         hook NAME, a string, with what it is for, DOC, as a module does for a hook it runs with \
         `run-hooks'. :arguments is the list of the names of the arguments its functions are \
         called with; a name that ends in -hook takes none, one that ends in -functions takes \
         them or is run until a function answers. :scope is buffer, the default, for a hook \
         that runs the functions of the current buffer's modes and then those for every mode, \
         or global, for one that runs only those for every mode. Declared again, as a module \
         loaded again does, it takes the new declaration; a hook of the editor's own cannot be. \
         Return NAME.\n\n\
         Example:\n\
         (define-hook \"my-build-done-functions\" \"Run when a build ends.\" :arguments '(buffer status))";

primitive!(define_hook, args, _env, ctx, {
    let (positional, keywords) =
        args::with_keywords("define-hook", args, 2, 2, DEFINE_HOOK_KEYWORDS)?;
    let name = string_arg(positional, 0, "String naming a hook")?;
    let doc = string_arg(positional, 1, "String saying what the hook is for")?;
    let arguments: Vec<String> = match keywords.get(":arguments") {
        None => Vec::new(),
        Some(list) => list
            .iter()
            .map(|item| match item {
                ELispExp::Symbol(name) => Ok(name.to_string()),
                other => Err(EvalError::WrongArgumentType {
                    expected: "Symbol naming an argument".into(),
                    got: other.clone(),
                }),
            })
            .collect::<Result<_, _>>()?,
    };
    let scope = match keywords.get(":scope") {
        None => HookScope::Buffer,
        Some(ELispExp::Symbol(scope)) if scope.as_str() == "buffer" => HookScope::Buffer,
        Some(ELispExp::Symbol(scope)) if scope.as_str() == "global" => HookScope::Global,
        Some(other) => {
            return Err(EvalError::WrongArgumentType {
                expected: "buffer or global".into(),
                got: other.clone(),
            });
        }
    };
    if let Some(why) = misnamed_hook(&name, &arguments) {
        return Err(EvalError::RuntimeMessage(format!("define-hook: {why}")));
    }
    if ctx
        .hook_declaration(&name)
        .is_some_and(|declared| declared.editor)
    {
        return Err(EvalError::RuntimeMessage(format!(
            "define-hook: {name} is a hook of the editor's own"
        )));
    }
    ctx.modes_mut(|modes| {
        modes.declare_hook(
            &name,
            HookDeclaration {
                doc,
                arguments,
                scope,
                editor: false,
            },
        )
    });
    Ok(ELispExp::string(name))
});

pub const HOOK_INFO_DOC: &str = "(hook-info HOOK): Return what the hook HOOK, a string, was \
         declared as: a list (DOC ARGUMENTS SCOPE), DOC what it is for, ARGUMENTS the names of \
         the arguments its functions are called with, and SCOPE buffer or global, as \
         `define-hook' takes them. nil when nobody has declared it.\n\n\
         Example:\n\
         (car (hook-info \"after-save-hook\"))";

primitive!(hook_info, args, _env, ctx, {
    if args.len() != 1 {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 1,
            got: args.len(),
        });
    }
    let name = string_arg(args, 0, "String naming a hook")?;
    Ok(match ctx.hook_declaration(&name) {
        None => ELispExp::nil(),
        Some(declared) => ELispExp::proper_list(vec![
            ELispExp::string(declared.doc),
            ELispExp::proper_list(
                declared
                    .arguments
                    .into_iter()
                    .map(ELispExp::symbol)
                    .collect(),
            ),
            scope_symbol(declared.scope),
        ]),
    })
});

pub const ALL_HOOKS_DOC: &str = "(all-hooks): Return the names of the hooks declared, the \
         editor's and those the modules declare with `define-hook', in order.\n\n\
         Example:\n\
         (length (all-hooks))";

primitive!(all_hooks, args, _env, ctx, {
    if !args.is_empty() {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 0,
            got: args.len(),
        });
    }
    let names = ctx.modes(|modes| modes.declared_hook_names());
    Ok(ELispExp::proper_list(
        names.into_iter().map(ELispExp::string).collect(),
    ))
});

pub const HOOK_FUNCTIONS_DOC: &str = "(hook-functions HOOK): Return who is on the hook HOOK, a \
         string: a list of (MODE FUNCTION...), first with MODE nil for the functions added for \
         every mode, then for each mode that has some, by name. nil when nobody is on it, \
         declared or not.\n\n\
         Example:\n\
         (hook-functions \"post-command-hook\")";

primitive!(hook_functions, args, _env, ctx, {
    if args.len() != 1 {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 1,
            got: args.len(),
        });
    }
    let name = string_arg(args, 0, "String naming a hook")?;
    let on = ctx.modes(|modes| modes.hook_functions(&name));
    Ok(ELispExp::proper_list(
        on.into_iter()
            .map(|(mode, functions)| {
                let mut entry = vec![match mode {
                    Some(mode) => ELispExp::symbol(mode),
                    None => ELispExp::nil(),
                }];
                entry.extend(functions);
                ELispExp::proper_list(entry)
            })
            .collect(),
    ))
});

/// Runs the hook named by the first of ARGS with the rest as its
/// arguments, as far as HOW says: what the three `run-hook-with-args`
/// share.
fn run_with_args<B: BufferTrait>(
    args: &[ELispExp<B>],
    how: HookRun,
    env: &Arc<Env<EditorState<B>>>,
    ctx: &EditorState<B>,
) -> Result<ELispExp<B>, EvalError<EditorState<B>>> {
    if args.is_empty() {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 1,
            got: 0,
        });
    }
    let name = string_arg(args, 0, "String naming a hook")?;
    Ok(ctx.run_hook_with(&name, &args[1..], how, env))
}

pub const RUN_HOOKS_DOC: &str = "(run-hooks &rest HOOKS): Run each of HOOKS, strings naming \
         hooks, in order: call each function on it with no arguments, those added for the \
         current buffer's modes and then those for every mode, or those for every mode alone \
         for a hook declared global. A function that fails is reported in the log, and the \
         others still run. Return nil.\n\n\
         Example:\n\
         (run-hooks \"my-build-done-hook\")";

primitive!(run_hooks, args, env, ctx, {
    let names = (0..args.len())
        .map(|index| string_arg(args, index, "String naming a hook"))
        .collect::<Result<Vec<_>, _>>()?;
    for name in names {
        ctx.run_hook_with(&name, &[], HookRun::All, &env);
    }
    Ok(ELispExp::nil())
});

pub const RUN_HOOK_WITH_ARGS_DOC: &str = "(run-hook-with-args HOOK &rest ARGS): Run the hook \
         HOOK, a string, as `run-hooks' does, calling each function on it with ARGS. Return \
         nil.\n\n\
         Example:\n\
         (run-hook-with-args \"my-build-done-functions\" (current-buffer) 0)";

primitive!(run_hook_with_args, args, env, ctx, {
    run_with_args(args, HookRun::All, &env, ctx)
});

pub const RUN_HOOK_WITH_ARGS_UNTIL_SUCCESS_DOC: &str = "(run-hook-with-args-until-success HOOK \
         &rest ARGS): Call the functions on the hook HOOK with ARGS, as `run-hook-with-args' \
         does, until one returns something other than nil, and return that; nil when none \
         does. A function that fails is reported in the log and passed over.\n\n\
         Example:\n\
         (run-hook-with-args-until-success \"my-find-root-functions\" (working-directory))";

primitive!(run_hook_with_args_until_success, args, env, ctx, {
    run_with_args(args, HookRun::UntilSuccess, &env, ctx)
});

pub const RUN_HOOK_WITH_ARGS_UNTIL_FAILURE_DOC: &str = "(run-hook-with-args-until-failure HOOK \
         &rest ARGS): Call the functions on the hook HOOK with ARGS, as `run-hook-with-args' \
         does, until one returns nil, and return nil; t when none does, and when there are \
         none. A function that fails is reported in the log and passed over.\n\n\
         Example:\n\
         (run-hook-with-args-until-failure \"my-may-quit-functions\" 'quit)";

primitive!(run_hook_with_args_until_failure, args, env, ctx, {
    run_with_args(args, HookRun::UntilFailure, &env, ctx)
});

/// Registers the primitives of the hooks.
///
/// Called by [`super::install_primitives`].
pub(super) fn install<B: BufferTrait>(into: &Registry<B>) {
    into.function("define-hook", define_hook, DEFINE_HOOK_DOC);
    into.function("hook-info", hook_info, HOOK_INFO_DOC);
    into.function("all-hooks", all_hooks, ALL_HOOKS_DOC);
    into.function("hook-functions", hook_functions, HOOK_FUNCTIONS_DOC);
    into.function("run-hooks", run_hooks, RUN_HOOKS_DOC);
    into.function(
        "run-hook-with-args",
        run_hook_with_args,
        RUN_HOOK_WITH_ARGS_DOC,
    );
    into.function(
        "run-hook-with-args-until-success",
        run_hook_with_args_until_success,
        RUN_HOOK_WITH_ARGS_UNTIL_SUCCESS_DOC,
    );
    into.function(
        "run-hook-with-args-until-failure",
        run_hook_with_args_until_failure,
        RUN_HOOK_WITH_ARGS_UNTIL_FAILURE_DOC,
    );
}
