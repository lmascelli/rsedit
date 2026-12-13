//! Tabs: listing, making, selecting, renaming, moving and closing them, and
//! the values the modules keep with each. A TAB argument is a tab's number or
//! its name; nil, or none, is the selected tab.
//!
//! Design: `doc/architettura-editor.typ, <le-tab>`.
use super::*;
use crate::ui::TabId;

/// Returns the tab ARG names: the one with that number, or that name, or the
/// selected one when ARG is nil or left off; `None` when no tab answers to
/// it.
fn tab_of<B: BufferTrait>(
    arg: Option<&ELispExp<B>>,
    ctx: &EditorState<B>,
) -> Result<Option<TabId>, EvalError<EditorState<B>>> {
    match arg {
        None => Ok(Some(ctx.selected_tab())),
        Some(exp) if exp.is_nil() => Ok(Some(ctx.selected_tab())),
        Some(ELispExp::Number(n)) if *n >= 0.0 && n.fract() == 0.0 => {
            let id = TabId(*n as usize);
            Ok(ctx.tabs(|tabs| tabs.position(id).is_some()).then_some(id))
        }
        Some(ELispExp::String(name)) | Some(ELispExp::Symbol(name)) => {
            Ok(ctx.tabs(|tabs| tabs.find(name)))
        }
        Some(other) => Err(EvalError::WrongArgumentType {
            expected: "Number or String naming a tab".into(),
            got: other.clone(),
        }),
    }
}

/// Returns KEY, the first of ARGS, a string or a symbol.
fn data_key<B: BufferTrait>(args: &[ELispExp<B>]) -> Result<String, EvalError<EditorState<B>>> {
    args::name(args.first())
}

/// Returns at most MAX arguments, or the error that says there were more.
fn at_most<B: BufferTrait>(
    args: &[ELispExp<B>],
    max: usize,
) -> Result<(), EvalError<EditorState<B>>> {
    if args.len() > max {
        return Err(EvalError::WrongNumberOfArguments {
            expected: max,
            got: args.len(),
        });
    }
    Ok(())
}

pub const TAB_LIST_DOC: &str = "(tab-list &optional RECENT): Return the numbers of the tabs, in \
         the order of the bar or, with RECENT non-nil, the most recently selected first.\n\n\
         Example:\n\
         (mapcar 'tab-name (tab-list)) => (\"1\" \"rsedit\")";

primitive!(tab_list, args, _env, ctx, {
    at_most(args, 1)?;
    let recent = args.first().is_some_and(|arg| !arg.is_nil());
    Ok(ELispExp::proper_list(
        ctx.tab_ids(recent).into_iter().map(Into::into).collect(),
    ))
});

pub const SELECTED_TAB_DOC: &str = "(selected-tab): Return the number of the selected tab, the \
         one whose windows are on the screen.";

primitive!(selected_tab, args, _env, ctx, {
    exact_arity(args, 0)?;
    Ok(ctx.selected_tab().into())
});

pub const TAB_NAME_DOC: &str = "(tab-name &optional TAB): Return the name of TAB, the selected \
         tab by default, or nil when there is no such tab.\n\n\
         Example:\n\
         (tab-name) => \"1\"";

primitive!(tab_name, args, _env, ctx, {
    at_most(args, 1)?;
    let name = tab_of(args.first(), ctx)?.and_then(|id| ctx.tabs(|tabs| tabs.name(id)));
    Ok(name.map_or_else(ELispExp::nil, ELispExp::string))
});

pub const TAB_NEW_DOC: &str = "(tab-new &optional NAME): Make a tab called NAME, or by the \
         smallest number free, after the selected one, select it, and return its number. Its \
         one window shows the current buffer. Nil, making nothing, when NAME is already a \
         tab's, and while the minibuffer is open.\n\n\
         Example:\n\
         (tab-new \"notes\")";

primitive!(tab_new, args, env, ctx, {
    at_most(args, 1)?;
    let name = args::optional_name(args.first(), "String naming a tab, or nil")?;
    Ok(ctx
        .make_tab(name.as_deref(), &env)
        .map_or_else(ELispExp::nil, Into::into))
});

pub const TAB_SELECT_DOC: &str = "(tab-select TAB): Select TAB, a tab's number or name, bringing \
         its windows into view, and return its number. Nil, changing nothing, when there is no \
         such tab, and while the minibuffer is open.\n\n\
         Example:\n\
         (tab-select \"notes\")";

primitive!(tab_select, args, env, ctx, {
    exact_arity(args, 1)?;
    let Some(id) = tab_of(args.first(), ctx)? else {
        return Ok(ELispExp::nil());
    };
    Ok(if ctx.select_tab(id, &env) {
        id.into()
    } else {
        ELispExp::nil()
    })
});

pub const TAB_CLOSE_DOC: &str = "(tab-close &optional TAB): Close TAB, the selected tab by \
         default, and return t; its buffers stay. Nil for the last tab, which does not close.";

primitive!(tab_close, args, env, ctx, {
    at_most(args, 1)?;
    let Some(id) = tab_of(args.first(), ctx)? else {
        return Ok(ELispExp::nil());
    };
    Ok(ELispExp::boolean(ctx.close_tab(id, &env)))
});

pub const TAB_RENAME_DOC: &str = "(tab-rename NAME &optional TAB): Call TAB, the selected tab by \
         default, NAME, and return NAME; after-rename-tab-functions then runs with the tab and \
         its old name. Nil, changing nothing, when NAME is empty or another tab's.\n\n\
         Example:\n\
         (tab-rename \"notes\")";

primitive!(tab_rename, args, env, ctx, {
    at_most(args, 2)?;
    let name = args::name(args.first())?;
    let Some(id) = tab_of(args.get(1), ctx)? else {
        return Ok(ELispExp::nil());
    };
    let old = ctx.tabs(|tabs| tabs.name(id));
    if !ctx.tabs_mut(|tabs| tabs.rename(id, &name)) {
        ctx.set_echo_message(&format!("There is already a tab called {name}"));
        return Ok(ELispExp::nil());
    }
    if old.as_deref() != Some(name.as_str()) {
        ctx.run_hook_with(
            "after-rename-tab-functions",
            &[
                ELispExp::number(id.0 as f64),
                old.map_or_else(ELispExp::nil, ELispExp::string),
            ],
            crate::editor::HookRun::All,
            &env,
        );
    }
    Ok(ELispExp::string(name))
});

pub const TAB_MOVE_DOC: &str = "(tab-move N): Move the selected tab N places along the bar, to \
         the left when N is negative, round the end, and return t.\n\n\
         Example:\n\
         (tab-move -1)";

primitive!(tab_move, args, _env, ctx, {
    exact_arity(args, 1)?;
    let ELispExp::Number(n) = &args[0] else {
        return Err(EvalError::WrongArgumentType {
            expected: "Number".into(),
            got: args[0].clone(),
        });
    };
    let steps = *n as i64;
    ctx.tabs_mut(|tabs| {
        let id = tabs.selected();
        let count = tabs.count() as i64;
        let from = tabs.position(id).unwrap_or(0) as i64;
        tabs.move_to(id, (from + steps).rem_euclid(count) as usize)
    });
    Ok(ELispExp::t())
});

pub const TAB_PUT_DOC: &str = "(tab-put KEY VALUE &optional TAB): Keep VALUE with TAB, the \
         selected tab by default, under KEY, and return VALUE. The value goes when the tab \
         closes, and a VALUE of nil removes it. Nil when there is no such tab.\n\n\
         Example:\n\
         (tab-put 'project-root \"~/src/rsedit/\")";

primitive!(tab_put, args, _env, ctx, {
    if !(2..=3).contains(&args.len()) {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 2,
            got: args.len(),
        });
    }
    let key = data_key(args)?;
    let value = args[1].clone();
    let Some(id) = tab_of(args.get(2), ctx)? else {
        return Ok(ELispExp::nil());
    };
    let kept = (!value.is_nil()).then(|| value.clone());
    ctx.tabs_mut(|tabs| tabs.put(id, &key, kept));
    Ok(value)
});

pub const TAB_GET_DOC: &str = "(tab-get KEY &optional TAB): Return the value kept with TAB, the \
         selected tab by default, under KEY, or nil.\n\n\
         Example:\n\
         (tab-get 'project-root)";

primitive!(tab_get, args, _env, ctx, {
    at_most(args, 2)?;
    let key = data_key(args)?;
    let Some(id) = tab_of(args.get(1), ctx)? else {
        return Ok(ELispExp::nil());
    };
    Ok(ctx
        .tabs(|tabs| tabs.get(id, &key))
        .unwrap_or_else(ELispExp::nil))
});

primitive!(tab_set_transient, args, _env, ctx, {
    exact_arity(args, 2)?;
    let key = data_key(args)?;
    ctx.tabs_mut(|tabs| {
        if args[1].is_truthy() {
            tabs.transient.insert(key);
        } else {
            tabs.transient.remove(&key);
        }
    });
    Ok(args[1].clone())
});

primitive!(tab_state_get, args, _env, ctx, {
    exact_arity(args, 0)?;
    ctx.tab_state().map_err(EvalError::RuntimeMessage)
});

primitive!(tab_state_valid_p, args, _env, ctx, {
    exact_arity(args, 1)?;
    Ok(ELispExp::boolean(ctx.valid_tab_state(&args[0])))
});

primitive!(tab_state_put, args, env, ctx, {
    if !(1..=2).contains(&args.len()) {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 1,
            got: args.len(),
        });
    }
    let label = if args.len() == 2 {
        args::text(args.get(1))?
    } else {
        "Pending".into()
    };
    ctx.put_tab_state(&args[0], &label, &env)
        .map_err(EvalError::RuntimeMessage)
});

primitive!(resolve_file_views, args, env, ctx, {
    exact_arity(args, 2)?;
    ctx.resolve_file_views(&args::text(args.first())?, &args::text(args.get(1))?, &env);
    Ok(ELispExp::t())
});

/// Registers the primitives of the tabs.
///
/// Called by [`super::install_primitives`].
pub(super) fn install<B: BufferTrait>(into: &Registry<B>) {
    into.function(
        "tab-set-transient",
        tab_set_transient,
        "(tab-set-transient KEY FLAG): Exclude KEY from tab state export and import for every tab while FLAG is true.",
    );
    into.function("tab-state-get", tab_state_get,
        "(tab-state-get): Return all tabs as (NAME SELECTED DATA WINDOW-STATE) rows, omitting transient and unreadable values.");
    into.function("tab-state-valid-p", tab_state_valid_p,
        "(tab-state-valid-p STATE): Check tab names, data, selection and window trees without changing any tabs.");
    into.function("tab-state-put", tab_state_put,
        "(tab-state-put STATE &optional LABEL): Replace tabs. Return (PATH SELECTED VISIBLE) rows for deferred views named using LABEL.");
    into.function("resolve-file-views", resolve_file_views,
        "(resolve-file-views PATH BUFFER): Fill deferred views still waiting for PATH with its visiting BUFFER without taking focus.");
    into.function("tab-list", tab_list, TAB_LIST_DOC);
    into.function("selected-tab", selected_tab, SELECTED_TAB_DOC);
    into.function("tab-name", tab_name, TAB_NAME_DOC);
    // Commands as well as functions: `M-x tab-new` makes a tab by number,
    // and `C-u -1 M-x tab-move` moves it left.
    into.command("tab-new", tab_new, &[], TAB_NEW_DOC);
    into.function("tab-select", tab_select, TAB_SELECT_DOC);
    into.command("tab-close", tab_close, &[], TAB_CLOSE_DOC);
    into.command(
        "tab-rename",
        tab_rename,
        &["sNew name for the tab: "],
        TAB_RENAME_DOC,
    );
    into.command("tab-move", tab_move, &["p"], TAB_MOVE_DOC);
    into.function("tab-put", tab_put, TAB_PUT_DOC);
    into.function("tab-get", tab_get, TAB_GET_DOC);
}
