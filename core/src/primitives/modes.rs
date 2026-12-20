//! Modes from Lisp: making a major mode, the hooks it runs, and the file
//! names that choose it; making a minor mode, turning it on and off in a
//! buffer, and the major modes that turn it on.
//!
//! Design: `doc/architettura-editor.typ, <modi>`, and
//! `doc/architettura-editor.typ, <modi-minori>` for the minor modes.
use super::*;
use crate::managers::{Admission, PolicyOrigin};
use crate::primitives::args;
use crate::primitives::grammar::compile;

/// Returns the hook and the function `add-hook` and `remove-hook` take, as
/// the hook's name and the function to call, or an error naming the wrong one.
fn hook_and_function<B: BufferTrait>(
    args: &[ELispExp<B>],
) -> Result<(String, ELispExp<B>), EvalError<EditorState<B>>> {
    let ELispExp::String(hook) = &args[1] else {
        return Err(EvalError::WrongArgumentType {
            expected: "String naming a hook, such as \"post-command-hook\"".into(),
            got: args[1].clone(),
        });
    };
    let ELispExp::Symbol(function) = &args[2] else {
        return Err(EvalError::WrongArgumentType {
            expected: "Symbol naming a function".into(),
            got: args[2].clone(),
        });
    };
    Ok((hook.to_string(), ELispExp::symbol(function.to_string())))
}

pub const MAKE_MODE_DOC: &str = "(make-mode NAME): Make a major mode called NAME, a symbol, with \
         no keys, hooks, colouring or syntax of its own, and return t. A mode that exists already \
         keeps its keys, hooks and completion, whoever gave them, and starts its colouring and \
         syntax table again: its file can be loaded again, after a change, without each rule \
         coming twice.\n\n\
         Example:\n\
         (make-mode 'conf-mode)";

primitive!(make_mode, args, _env, ctx, {
    if args.len() != 1 {
        Err(EvalError::WrongNumberOfArguments {
            expected: 1,
            got: args.len(),
        })
    } else {
        if let Some(ELispExp::Symbol(mode_name)) = args.get(0) {
            ctx.make_mode(mode_name);
            Ok(ELispExp::symbol("t".into()))
        } else {
            Err(EvalError::WrongArgumentType {
                expected: "Symbol".into(),
                got: args.first().cloned().unwrap_or_else(ELispExp::nil),
            })
        }
    }
});

pub const ADD_HOOK_DOC: &str = "(add-hook MODE HOOK FUNCTION): Call FUNCTION, the name of a \
         function, at HOOK -- a string, such as \"find-file-hook\" -- in the buffers of major \
         or minor mode MODE, or in every buffer when MODE is nil. Return t, or nil when there is \
         no such mode. A function already there is not added again. The log says when HOOK is \
         not declared, and when MODE is given for a hook that runs only the functions for every \
         mode: `hook-info' says what a hook is.\n\n\
         Example:\n\
         (add-hook 'rust-mode \"find-file-hook\" 'my-rust-setup)";

primitive!(add_hook, args, _env, ctx, {
    exact_arity(args, 3)?;
    // nil for the mode means every mode, the way it does in `define-key'.
    let mode = args::optional_name(args.first(), "Symbol naming a mode, or nil")?;
    let (hook, function) = hook_and_function(args)?;
    if let ELispExp::Symbol(name) = &function {
        ctx.check_hook_added(&hook, mode.as_deref(), name.as_str());
    }
    let Some(mode) = mode else {
        ctx.add_global_hook(&hook, function);
        return Ok(ELispExp::t());
    };
    // Reported outside the closure: the diagnostic writes the echo area,
    // which is a compartment of its own.
    let added = ctx.modes_mut(|modes| {
        modes.edit(&mode, |major| {
            let hooks = major.hooks.entry(hook).or_default();
            if !hooks.contains(&function) {
                hooks.push(function);
            }
        })
    });
    if added {
        Ok(ELispExp::t())
    } else {
        ctx.log_diagnostic(&format!("Mode {mode} does not exist"));
        Ok(ELispExp::nil())
    }
});

pub const REMOVE_HOOK_DOC: &str = "(remove-hook MODE HOOK FUNCTION): Take FUNCTION off HOOK in \
         major mode MODE, or off the hook for every mode when MODE is nil: the arguments \
         `add-hook' took. Return t, or nil when there is no such mode.";

primitive!(remove_hook, args, _env, ctx, {
    exact_arity(args, 3)?;
    let mode = args::optional_name(args.first(), "Symbol naming a mode, or nil")?;
    let (hook, function) = hook_and_function(args)?;
    Ok(ELispExp::boolean(ctx.modes_mut(|modes| {
        modes.remove_hook(mode.as_deref(), &hook, &function)
    })))
});

pub const ADD_AUTO_MODE_DOC: &str = "(add-auto-mode PATTERN MODE &optional FEATURE): Open in major mode MODE a file \
         whose whole path the regular expression PATTERN matches. Of the patterns that match a \
         file, the one added first is used. If FEATURE is given, load it when this rule wins, \
         before setting MODE and running its hooks. A failed load leaves the buffer in its \
         previous mode. Return t, or nil when PATTERN is wrong, which the log says.\n\n\
         Example:\n\
         (add-auto-mode \"\\\\.ino$\" 'cpp-mode 'cc-mode)";

primitive!(add_auto_mode, args, _env, ctx, {
    if !(2..=3).contains(&args.len()) {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 2,
            got: args.len(),
        });
    }
    let ELispExp::String(pattern) = &args[0] else {
        return Err(EvalError::WrongArgumentType {
            expected: "String".into(),
            got: args[0].clone(),
        });
    };
    let mode = match &args[1] {
        ELispExp::Symbol(name) | ELispExp::String(name) => name.to_string(),
        other => {
            return Err(EvalError::WrongArgumentType {
                expected: "Symbol or String naming a mode".into(),
                got: other.clone(),
            });
        }
    };
    let feature = args::optional_name(args.get(2), "Name of a feature or nil")?;
    let Some(pattern) = compile(ctx, pattern) else {
        return Ok(ELispExp::nil());
    };
    ctx.add_auto_mode(pattern, mode, feature);
    Ok(ELispExp::t())
});

pub const AUTO_MODE_FOR_DOC: &str = "(auto-mode-for PATH): Return the major mode a file at \
         PATH would open in, as (MODE FEATURE): the mode of the first `add-auto-mode' pattern \
         that matches the whole path, and the feature that rule loads, or nil when it loads \
         none. Return nil when no pattern matches. Nothing is opened and nothing is loaded: \
         a module that shows a file's text in a buffer of its own requires FEATURE and sets \
         MODE there.\n\n\
         Example:\n\
         (auto-mode-for \"src/main.rs\")";

primitive!(auto_mode_for, args, _env, ctx, {
    let [ELispExp::String(path)] = args else {
        return Err(EvalError::WrongArgumentType {
            expected: "String".into(),
            got: args.first().cloned().unwrap_or_else(ELispExp::nil),
        });
    };
    Ok(match ctx.auto_mode_for(path) {
        None => ELispExp::nil(),
        Some(selection) => ELispExp::proper_list(vec![
            ELispExp::symbol(selection.mode),
            selection
                .feature
                .map_or_else(ELispExp::nil, ELispExp::symbol),
        ]),
    })
});

pub const MAKE_MINOR_MODE_DOC: &str = "(make-minor-mode NAME &optional LIGHTER): Make a minor \
         mode called NAME, a symbol, which the status line shows as LIGHTER, a string, while it \
         is on, nothing when LIGHTER is nil, and return t. Its keys are given with `define-key' \
         and its hooks with `add-hook', as a major mode's; a mode that exists already keeps \
         them. `define-minor-mode' makes one with its command.\n\n\
         Example:\n\
         (make-minor-mode 'my-mode \"My\")";

primitive!(make_minor_mode, args, _env, ctx, {
    if args.is_empty() || args.len() > 2 {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 1,
            got: args.len(),
        });
    }
    let name = args::name(args.first())?;
    let lighter = match args.get(1) {
        None => String::new(),
        Some(value) if value.is_nil() => String::new(),
        Some(ELispExp::String(text)) => text.to_string(),
        Some(other) => {
            return Err(EvalError::WrongArgumentType {
                expected: "String, or nil".into(),
                got: other.clone(),
            });
        }
    };
    ctx.make_minor_mode(&name, &lighter);
    Ok(ELispExp::t())
});

/// Returns the minor mode the first argument names and the buffer the second
/// names, the current one when it is nil or left out; refused when the first
/// is no minor mode.
fn minor_and_buffer<B: BufferTrait>(
    args: &[ELispExp<B>],
    ctx: &EditorState<B>,
) -> Result<(String, String), EvalError<EditorState<B>>> {
    if args.is_empty() || args.len() > 2 {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 1,
            got: args.len(),
        });
    }
    let minor = args::name(args.first())?;
    if !ctx.modes(|modes| modes.is_minor(&minor)) {
        return Err(EvalError::RuntimeMessage(format!(
            "No such minor mode: {minor}"
        )));
    }
    let buffer = match args.get(1) {
        Some(ELispExp::String(name)) if !name.is_empty() => name.to_string(),
        _ => ctx.get_current_buffer_name(),
    };
    Ok((minor, buffer))
}

pub const MINOR_MODE_ON_DOC: &str = "(minor-mode-on MODE &optional BUFFER): Turn the minor mode \
         MODE on in BUFFER, the current one by default, and run its \"minor-mode-hook\" there. \
         Return t, or nil when it was on already or BUFFER's role does not admit it, which \
         `minor-mode-refusal' explains.";

primitive!(minor_mode_on, args, env, ctx, {
    let (minor, buffer) = minor_and_buffer(args, ctx)?;
    Ok(ELispExp::boolean(
        ctx.minor_mode_on(&buffer, &minor, &env).turned_on(),
    ))
});

pub const MINOR_MODE_REFUSAL_DOC: &str = "(minor-mode-refusal MODE &optional BUFFER): Return \
         nil when the role of BUFFER, the current one by default, admits the minor mode MODE, \
         and otherwise a sentence that says why it does not: what `minor-mode-on' would refuse. \
         Whether MODE is on already does not matter.\n\n\
         Example:\n\
         (minor-mode-refusal 'hl-line-mode)";

primitive!(minor_mode_refusal, args, _env, ctx, {
    let (minor, buffer) = minor_and_buffer(args, ctx)?;
    Ok(ctx
        .minor_mode_refusal(&buffer, &minor)
        .map_or_else(ELispExp::nil, |refusal| ELispExp::string(refusal.reason())))
});

pub const BUFFER_ROLE_DOC: &str = "(buffer-role &optional BUFFER): Return what BUFFER, the \
         current one by default, is for, as a symbol: editing, prompt, completion, view, \
         document-view, or a role made with `define-buffer-role'. A buffer's role is given when \
         it is made and never changes; it decides which minor modes the buffer admits. nil when \
         there is no such buffer.";

primitive!(buffer_role, args, _env, ctx, {
    if args.len() > 1 {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 1,
            got: args.len(),
        });
    }
    let buffer = match args.first() {
        Some(ELispExp::String(name)) if !name.is_empty() => name.to_string(),
        _ => ctx.get_current_buffer_name(),
    };
    Ok(ctx
        .with_buffer(&buffer, |buf| buf.role())
        .map_or_else(ELispExp::nil, |role| ELispExp::symbol(role.name().into())))
});

pub const BUFFER_ROLE_DERIVED_P_DOC: &str = "(buffer-role-derived-p ROLE ANCESTOR): Return t when \
         the buffer role ROLE is ANCESTOR or derives from it, as document-view derives from \
         view, and nil otherwise. A name that is no role, for either, is an error.\n\n\
         Example:\n\
         (buffer-role-derived-p (buffer-role) 'view)";

primitive!(buffer_role_derived_p, args, _env, ctx, {
    exact_arity(args, 2)?;
    let role = |at: usize| args::role("buffer-role-derived-p", args.get(at), ctx);
    Ok(ELispExp::boolean(role(0)?.derives_from(role(1)?)))
});

pub const MINOR_MODE_DISTRIBUTED_POLICY_DOC: &str = "(minor-mode--distributed-policy MODE \
         POLICY ROLE): For the modules the editor ships with: say whether the buffers of ROLE, \
         and of the roles that derive from it and have no rule of their own, admit the minor \
         mode MODE. POLICY is allow, deny, or inherit to drop the rule given before, so that \
         the nearest role ROLE derives from decides. A rule of the user's for the same role \
         wins over this one. An allow counts from the next time MODE is asked for; a deny turns \
         MODE off where it is on and no longer admitted, running its hook. Return t, or nil \
         when the rule was already so. MODE must be a minor mode and ROLE a role.\n\n\
         Example:\n\
         (minor-mode--distributed-policy 'visual-line-mode 'allow 'document-view)";

primitive!(minor_mode_distributed_policy, args, env, ctx, {
    exact_arity(args, 3)?;
    const NAME: &str = "minor-mode--distributed-policy";
    let (minor, rule) = minor_and_policy(NAME, args, ctx)?;
    let role = args::role(NAME, args.get(2), ctx)?;
    Ok(ELispExp::boolean(ctx.set_minor_policy(
        role,
        &minor,
        PolicyOrigin::Distributed,
        rule,
        &env,
    )))
});

/// Returns the minor mode the first of ARGS names and the rule the second
/// does -- allow, deny, or inherit for `None` -- or an error naming FUNCTION
/// when the first is no minor mode or the second no policy.
fn minor_and_policy<B: BufferTrait>(
    function: &str,
    args: &[ELispExp<B>],
    ctx: &EditorState<B>,
) -> Result<(String, Option<Admission>), EvalError<EditorState<B>>> {
    let minor = args::name(args.first())?;
    if !ctx.modes(|modes| modes.is_minor(&minor)) {
        return Err(EvalError::RuntimeMessage(format!(
            "{function}: No such minor mode: {minor}"
        )));
    }
    let rule = match args::name(args.get(1))?.as_str() {
        "allow" => Some(Admission::Permit),
        "deny" => Some(Admission::Revoke),
        "inherit" => None,
        other => {
            return Err(EvalError::RuntimeMessage(format!(
                "{function}: the policy is allow, deny or inherit, not {other}"
            )));
        }
    };
    Ok((minor, rule))
}

pub const SET_MINOR_MODE_POLICY_DOC: &str = "(set-minor-mode-policy MODE POLICY :role ROLE): Say, \
         in the user's configuration, whether the buffers of ROLE admit the minor mode MODE, and \
         so do the roles that derive from ROLE and have no rule of their own. POLICY is allow, \
         deny, or inherit to take back the user's rule for ROLE, so that the rule the editor \
         ships for ROLE, if any, or else the role ROLE derives from, decides. The rule of the \
         nearest role decides, and for the same role the user's wins over the one the editor \
         ships. An allow counts from the next time MODE is asked for, and turns nothing on; a \
         deny turns MODE off, running its \"minor-mode-hook\", in every buffer where it is on \
         and no longer admitted. MODE must be a minor mode and ROLE a role, shipped or made with \
         `define-buffer-role'; a call that is wrong anywhere changes nothing. Return t, or nil \
         when the rule was already so.\n\n\
         Example:\n\
         (set-minor-mode-policy 'hl-line-mode 'allow :role 'view)";

primitive!(set_minor_mode_policy, args, env, ctx, {
    const NAME: &str = "set-minor-mode-policy";
    let (positional, keywords) = args::with_keywords(NAME, args, 2, 2, &[":role"])?;
    let (minor, rule) = minor_and_policy(NAME, positional, ctx)?;
    let Some(role) = args::optional_role(NAME, keywords.get(":role"), ctx)? else {
        return Err(EvalError::RuntimeMessage(format!(
            "{NAME}: say which role the rule is for, with :role"
        )));
    };
    Ok(ELispExp::boolean(ctx.set_minor_policy(
        role,
        &minor,
        PolicyOrigin::User,
        rule,
        &env,
    )))
});

pub const MINOR_MODE_ALLOWED_P_DOC: &str = "(minor-mode-allowed-p MODE &optional BUFFER &key \
         :role): Return t when the role of BUFFER, the current one by default, admits the minor \
         mode MODE, so that `minor-mode-on' would turn it on there, and nil when it does not, \
         which `minor-mode-refusal' explains. With :role, ask of the role ROLE instead of a \
         buffer's; BUFFER and :role do not go together. Whether MODE is on already does not \
         matter. nil when there is no such buffer.\n\n\
         Example:\n\
         (minor-mode-allowed-p 'hl-line-mode :role 'document-view)";

primitive!(minor_mode_allowed_p, args, _env, ctx, {
    const NAME: &str = "minor-mode-allowed-p";
    let (positional, keywords) = args::with_keywords(NAME, args, 1, 2, &[":role"])?;
    let role = args::optional_role(NAME, keywords.get(":role"), ctx)?;
    let buffer = positional.get(1).filter(|given| !given.is_nil());
    if let (Some(_), Some(_)) = (buffer, role) {
        return Err(EvalError::RuntimeMessage(format!(
            "{NAME}: ask of a BUFFER or of a :role, not both"
        )));
    }
    let (minor, buffer) = minor_and_buffer(positional, ctx)?;
    let role = match role {
        Some(role) => role,
        None => match ctx.with_buffer(&buffer, |buf| buf.role()) {
            Some(role) => role,
            None => return Ok(ELispExp::nil()),
        },
    };
    Ok(ELispExp::boolean(
        ctx.modes(|modes| modes.minor_decision(role, &minor))
            .admitted,
    ))
});

pub const DEFINE_BUFFER_ROLE_DOC: &str = "(define-buffer-role NAME &key :parent): Make NAME, a \
         symbol, a buffer role deriving from the role :parent names, and return NAME. A buffer \
         of NAME admits a minor mode as the nearest role of its lineage with a rule for it \
         says, NAME itself first; with no rule anywhere, a role deriving from editing admits \
         it and any other does not. Without :parent, NAME is a root of its own, which admits \
         only what is permitted for it. A role is given to a buffer when it is made, with \
         :role, and kept for its life: defining NAME again the same way changes nothing, and \
         defining it with another parent is an error, the shipped roles included. A parent \
         that is no role, a keyword given twice, or one this does not take is an error too, \
         and nothing is defined.\n\n\
         Example:\n\
         (define-buffer-role 'log-view :parent 'view)";

primitive!(define_buffer_role, args, _env, ctx, {
    const NAME: &str = "define-buffer-role";
    let (positional, keywords) = args::with_keywords(NAME, args, 1, 1, &[":parent"])?;
    let name = match &positional[0] {
        ELispExp::Symbol(name) if !args::is_keyword(&positional[0]) => name.to_string(),
        other => {
            return Err(EvalError::WrongArgumentType {
                expected: "Symbol naming the role, not a keyword".into(),
                got: other.clone(),
            });
        }
    };
    if positional[0].is_nil() || name == "t" {
        return Err(EvalError::RuntimeMessage(format!(
            "{NAME}: {name} cannot name a buffer role"
        )));
    }
    let parent = args::optional_role(NAME, keywords.get(":parent"), ctx)?;
    ctx.modes_mut(|modes| modes.define_role(&name, parent))
        .map_err(|why| EvalError::RuntimeMessage(format!("{NAME}: {}", why.reason())))?;
    Ok(ELispExp::symbol(name))
});

pub const MINOR_MODE_OFF_DOC: &str = "(minor-mode-off MODE &optional BUFFER): Turn the minor \
         mode MODE off in BUFFER, the current one by default, and run its \"minor-mode-hook\" \
         there. Return t, or nil when it was not on.";

primitive!(minor_mode_off, args, env, ctx, {
    let (minor, buffer) = minor_and_buffer(args, ctx)?;
    Ok(ELispExp::boolean(ctx.minor_mode_off(&buffer, &minor, &env)))
});

pub const MINOR_MODE_P_DOC: &str = "(minor-mode-p MODE &optional BUFFER): Return t when the minor \
         mode MODE is on in BUFFER, the current one by default.\n\n\
         Example:\n\
         (minor-mode-p 'auto-fill-mode)";

primitive!(minor_mode_p, args, _env, ctx, {
    let (minor, buffer) = minor_and_buffer(args, ctx)?;
    Ok(ELispExp::boolean(
        ctx.minor_modes_of(&buffer).contains(&minor),
    ))
});

pub const MINOR_MODES_DOC: &str = "(minor-modes &optional BUFFER): Return the minor modes on in \
         BUFFER, the current one by default, as a list of symbols in the order they were turned \
         on.";

primitive!(minor_modes, args, _env, ctx, {
    let buffer = match args.first() {
        Some(ELispExp::String(name)) if !name.is_empty() => name.to_string(),
        _ => ctx.get_current_buffer_name(),
    };
    Ok(ELispExp::proper_list(
        ctx.minor_modes_of(&buffer)
            .into_iter()
            .map(ELispExp::symbol)
            .collect(),
    ))
});

pub const MINOR_MODE_ENABLE_DOC: &str = "(minor-mode-enable MODE &optional MAJOR): Turn the minor \
         mode MODE on in every buffer that gets the major mode MAJOR from now on, or every major \
         mode when MAJOR is nil, after its \"major-mode-hook\". Buffers already in it are left \
         as they are. Return t.\n\n\
         Example:\n\
         (minor-mode-enable 'auto-fill-mode 'fundamental-mode)";

/// Returns the minor mode the first argument names and the major mode the
/// second names, `None` when it is nil or left out; refused when the first is
/// no minor mode.
fn minor_and_major<B: BufferTrait>(
    args: &[ELispExp<B>],
    ctx: &EditorState<B>,
) -> Result<(String, Option<String>), EvalError<EditorState<B>>> {
    if args.is_empty() || args.len() > 2 {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 1,
            got: args.len(),
        });
    }
    let minor = args::name(args.first())?;
    if !ctx.modes(|modes| modes.is_minor(&minor)) {
        return Err(EvalError::RuntimeMessage(format!(
            "No such minor mode: {minor}"
        )));
    }
    let major = args::optional_name(args.get(1), "Symbol naming a major mode, or nil")?;
    Ok((minor, major))
}

primitive!(minor_mode_enable, args, _env, ctx, {
    let (minor, major) = minor_and_major(args, ctx)?;
    ctx.modes_mut(|modes| modes.add_minor_rule(major.as_deref(), &minor));
    Ok(ELispExp::t())
});

pub const MINOR_MODE_DISABLE_DOC: &str = "(minor-mode-disable MODE &optional MAJOR): Stop \
         turning the minor mode MODE on in the buffers that get the major mode MAJOR, or every \
         major mode when MAJOR is nil: take back what `minor-mode-enable' asked for with the \
         same arguments. Buffers where MODE is on are left as they are. Return t, or nil when \
         nothing had asked for it.\n\n\
         Example:\n\
         (minor-mode-disable 'show-paren-mode)";

primitive!(minor_mode_disable, args, _env, ctx, {
    let (minor, major) = minor_and_major(args, ctx)?;
    Ok(ELispExp::boolean(ctx.modes_mut(|modes| {
        modes.remove_minor_rule(major.as_deref(), &minor)
    })))
});

/// Registers the primitives of major modes and their hooks.
///
/// Called by [`super::install_primitives`].
pub(super) fn install<B: BufferTrait>(into: &Registry<B>) {
    into.function("make-mode", make_mode, MAKE_MODE_DOC);
    into.function("add-hook", add_hook, ADD_HOOK_DOC);
    into.function("remove-hook", remove_hook, REMOVE_HOOK_DOC);
    into.function("add-auto-mode", add_auto_mode, ADD_AUTO_MODE_DOC);
    into.function("auto-mode-for", auto_mode_for, AUTO_MODE_FOR_DOC);
    into.function("make-minor-mode", make_minor_mode, MAKE_MINOR_MODE_DOC);
    into.function("minor-mode-on", minor_mode_on, MINOR_MODE_ON_DOC);
    into.function("minor-mode-off", minor_mode_off, MINOR_MODE_OFF_DOC);
    into.function(
        "minor-mode-refusal",
        minor_mode_refusal,
        MINOR_MODE_REFUSAL_DOC,
    );
    into.function("buffer-role", buffer_role, BUFFER_ROLE_DOC);
    into.function(
        "minor-mode--distributed-policy",
        minor_mode_distributed_policy,
        MINOR_MODE_DISTRIBUTED_POLICY_DOC,
    );
    into.function(
        "set-minor-mode-policy",
        set_minor_mode_policy,
        SET_MINOR_MODE_POLICY_DOC,
    );
    into.function(
        "minor-mode-allowed-p",
        minor_mode_allowed_p,
        MINOR_MODE_ALLOWED_P_DOC,
    );
    into.function(
        "define-buffer-role",
        define_buffer_role,
        DEFINE_BUFFER_ROLE_DOC,
    );
    into.function(
        "buffer-role-derived-p",
        buffer_role_derived_p,
        BUFFER_ROLE_DERIVED_P_DOC,
    );
    into.function("minor-mode-p", minor_mode_p, MINOR_MODE_P_DOC);
    into.function("minor-modes", minor_modes, MINOR_MODES_DOC);
    into.function(
        "minor-mode-enable",
        minor_mode_enable,
        MINOR_MODE_ENABLE_DOC,
    );
    into.function(
        "minor-mode-disable",
        minor_mode_disable,
        MINOR_MODE_DISABLE_DOC,
    );
}
