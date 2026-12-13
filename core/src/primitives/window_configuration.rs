//! Live and portable window configurations.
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

pub(super) fn install<B: BufferTrait>(into: &Registry<B>) {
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
