//! Layout primitives and the desktop file.
//! Design: `doc/architettura-editor.typ, <primitive-finestre>`.
use super::*;
use crate::editor::configuration::Capture;

primitive!(current_window_configuration, args, _env, ctx, {
    exact_arity(args, 0)?;
    Ok(ctx
        .capture(ctx.selected_tab(), Capture::Live)
        .unwrap_or_else(ELispExp::nil))
});

primitive!(window_state_get, args, _env, ctx, {
    exact_arity(args, 0)?;
    Ok(ctx
        .capture(ctx.selected_tab(), Capture::Writable)
        .unwrap_or_else(ELispExp::nil))
});

primitive!(window_configuration_ready_p, args, _env, ctx, {
    exact_arity(args, 0)?;
    Ok(ELispExp::boolean(ctx.permanent_layout()))
});

primitive!(set_window_configuration, args, env, ctx, {
    exact_arity(args, 1)?;
    super::windows::changed(ctx, &env, || {
        Ok(ELispExp::boolean(ctx.apply_configuration(&args[0], true)))
    })
});

primitive!(window_state_put, args, env, ctx, {
    exact_arity(args, 1)?;
    super::windows::changed(ctx, &env, || {
        Ok(ELispExp::boolean(ctx.apply_configuration(&args[0], false)))
    })
});

primitive!(desktop_store, args, env, ctx, {
    exact_arity(args, 1)?;
    let name = args::text(args.first())?;
    ctx.desktop_save(&name, &env)
        .map_err(EvalError::RuntimeMessage)?;
    Ok(ELispExp::t())
});
primitive!(desktop_load, args, _env, ctx, {
    exact_arity(args, 1)?;
    let name = if args[0].is_nil() {
        None
    } else {
        Some(args::text(args.first())?)
    };
    ctx.desktop_read(name.as_deref())
        .map_err(EvalError::RuntimeMessage)
});
primitive!(desktop_apply, args, env, ctx, {
    exact_arity(args, 1)?;
    ctx.desktop_apply(&args[0], &env)
        .map_err(EvalError::RuntimeMessage)
});
primitive!(desktop_busy, args, _env, ctx, {
    exact_arity(args, 0)?;
    Ok(ELispExp::boolean(ctx.desktop_busy()))
});
primitive!(desktop_names, args, _env, ctx, {
    exact_arity(args, 0)?;
    Ok(ctx.desktop_names())
});
primitive!(desktop_resolve, args, env, ctx, {
    exact_arity(args, 2)?;
    ctx.desktop_resolve(&args::text(args.first())?, &args::text(args.get(1))?, &env);
    Ok(ELispExp::t())
});

pub(super) fn install<B: BufferTrait>(into: &Registry<B>) {
    into.function(
        "desktop--store",
        desktop_store,
        "(desktop--store NAME): Write the named desktop atomically.",
    );
    into.function(
        "desktop--load",
        desktop_load,
        "(desktop--load NAME): Read and check NAME, returning nil if missing. With nil import old tabs.",
    );
    into.function(
        "desktop--apply",
        desktop_apply,
        "(desktop--apply DATA): Install validated desktop data and return visible and deferred paths.",
    );
    into.function(
        "desktop--busy-p",
        desktop_busy,
        "(desktop--busy-p): Whether applying a desktop needs confirmation.",
    );
    into.function(
        "desktop--names",
        desktop_names,
        "(desktop--names): Return the names of saved desktops.",
    );
    into.function(
        "desktop--resolve",
        desktop_resolve,
        "(desktop--resolve PATH BUFFER): Fill the remaining views waiting for PATH with BUFFER.",
    );
    into.function(
        "desktop--open",
        super::file_io::desktop_open,
        "(desktop--open PATH AFTER): Open an existing file without selecting it. Call AFTER with the buffer or nil.",
    );
    into.function(
        "current-window-configuration",
        current_window_configuration,
        "(current-window-configuration): Capture the selected tab's tiled windows using live buffer identities.",
    );
    into.function(
        "set-window-configuration",
        set_window_configuration,
        "(set-window-configuration CONFIG): Restore CONFIG in this tab, returning nil if its buffers are gone or the layout is invalid.",
    );
    into.function(
        "window-state-get",
        window_state_get,
        "(window-state-get): Return the current tab as readable data, with file paths and character offsets.",
    );
    into.function(
        "window-state-put",
        window_state_put,
        "(window-state-put STATE): Apply STATE to this tab. Return nil without changing the layout if invalid or a buffer is unavailable.",
    );
    into.function(
        "window-configuration-ready-p",
        window_configuration_ready_p,
        "(window-configuration-ready-p): Whether the tab has no temporary windows preventing a layout change.",
    );
}
