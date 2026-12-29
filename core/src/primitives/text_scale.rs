//! A buffer's text scale: how many steps larger or smaller its text is drawn,
//! read and set, by a buffer's name or by the window under the pointer; and
//! whether the front end draws it at all.
//!
//! Design: `doc/architettura-editor.typ, <zoom>`.
use super::*;
use crate::editor::text_scale_step;
use crate::ui::{WindowId, text_scale_steps_within};

pub const BUFFER_TEXT_SCALE_DOC: &str = "(buffer-text-scale &optional BUFFER): Return how many \
         steps of `text-scale-mode-step' the text of BUFFER, the current one by default, is drawn \
         larger, below zero smaller, 0 for the frame's size; nil when BUFFER does not exist. \
         Emacs' `text-scale-mode-amount'.\n\n\
         Example:\n\
         (buffer-text-scale \"*scratch*\")";

primitive!(buffer_text_scale, args, _env, ctx, {
    if args.len() > 1 {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 1,
            got: args.len(),
        });
    }
    let name = args::optional_name(args.first(), "String naming a buffer")?
        .unwrap_or_else(|| ctx.get_current_buffer_name());
    Ok(ctx
        .with_buffer(&name, |buf| buf.text_scale)
        .map_or_else(ELispExp::nil, |steps| ELispExp::number(f64::from(steps))))
});

pub const SET_BUFFER_TEXT_SCALE_DOC: &str = "(set-buffer-text-scale STEPS &optional BUFFER): \
         Draw the text of BUFFER, the current one by default, STEPS steps of \
         `text-scale-mode-step' larger, below zero smaller, 0 at the frame's size, in every \
         window that shows it, and return the steps it is now. STEPS is rounded down, and kept \
         where the text is between a quarter and four times the frame's size. Seen only in a \
         front end that draws text at any size, the GUI: elsewhere the status line says it, \
         and the text keeps the frame's size. A buffer that does not exist is refused.\n\n\
         Example:\n\
         (set-buffer-text-scale 2)";

primitive!(set_buffer_text_scale, args, env, ctx, {
    if args.is_empty() || args.len() > 2 {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 1,
            got: args.len(),
        });
    }
    let steps = match &args[0] {
        ELispExp::Number(n) if n.is_finite() => {
            n.floor().clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32
        }
        other => {
            return Err(EvalError::WrongArgumentType {
                expected: "finite Number".into(),
                got: other.clone(),
            });
        }
    };
    let name = args::optional_name(args.get(1), "String naming a buffer")?
        .unwrap_or_else(|| ctx.get_current_buffer_name());
    let steps = text_scale_steps_within(text_scale_step(&env), steps);
    ctx.with_buffer_mut(&name, |buf| buf.text_scale = steps)
        .ok_or_else(|| EvalError::RuntimeMessage(format!("No buffer named {name}")))?;
    Ok(ELispExp::number(f64::from(steps)))
});

pub const MOUSE_WHEEL_TEXT_SCALE_DOC: &str = "(mouse-wheel-text-scale WINDOW STEPS): Make the \
         text of the buffer WINDOW shows STEPS steps larger, smaller when STEPS is negative, as \
         `text-scale-increase' does, without moving the focus or point; return the steps it is \
         now, or nil when there is no such window. What Ctrl and the wheel run.";

primitive!(mouse_wheel_text_scale, args, env, ctx, {
    exact_arity(args, 2)?;
    let window = match &args[0] {
        ELispExp::Number(n) => WindowId(n.max(0.0) as usize),
        other => {
            return Err(EvalError::WrongArgumentType {
                expected: "Number".into(),
                got: other.clone(),
            });
        }
    };
    let by = match &args[1] {
        ELispExp::Number(n) if n.is_finite() => n.clamp(-64.0, 64.0) as i32,
        other => {
            return Err(EvalError::WrongArgumentType {
                expected: "finite Number".into(),
                got: other.clone(),
            });
        }
    };
    let Some(name) = ctx.windows(|windows| windows.buffer_of(window)) else {
        return Ok(ELispExp::nil());
    };
    let step = text_scale_step(&env);
    let steps = ctx.with_buffer_mut(&name, |buf| {
        buf.text_scale = text_scale_steps_within(step, buf.text_scale.saturating_add(by));
        buf.text_scale
    });
    Ok(steps.map_or_else(ELispExp::nil, |steps| ELispExp::number(f64::from(steps))))
});

pub const FRAME_CAPABILITY_DOC: &str = "(frame-capability CAPABILITY): Return t when the front \
         end can do what CAPABILITY names, nil when it cannot or the name is not known. In a \
         session, t only when every front end attached does. scaled-text: a buffer's text drawn \
         larger or smaller than the frame's, as `text-scale-increase' asks. maximize: a window \
         that `toggle-frame-maximized' maximizes. fullscreen: one that \
         `toggle-frame-fullscreen' fills the screen with. The GUI does all three, a terminal \
         none.\n\n\
         Example:\n\
         (frame-capability 'scaled-text)";

primitive!(frame_capability, args, _env, ctx, {
    exact_arity(args, 1)?;
    let name = args::name(args.first())?;
    let capabilities = ctx.capabilities();
    let on = match name.as_str() {
        "scaled-text" => capabilities.scaled_text,
        "maximize" => capabilities.maximize,
        "fullscreen" => capabilities.fullscreen,
        _ => false,
    };
    Ok(if on { ELispExp::t() } else { ELispExp::nil() })
});

/// Registers the primitives of a buffer's text scale.
///
/// Called by [`super::install_primitives`].
pub(super) fn install<B: BufferTrait>(into: &Registry<B>) {
    into.function(
        "buffer-text-scale",
        buffer_text_scale,
        BUFFER_TEXT_SCALE_DOC,
    );
    into.function(
        "set-buffer-text-scale",
        set_buffer_text_scale,
        SET_BUFFER_TEXT_SCALE_DOC,
    );
    into.function("frame-capability", frame_capability, FRAME_CAPABILITY_DOC);
    // A command, as the wheel's other commands are: one undo step, and the
    // `post-command-hook'.
    into.command(
        "mouse-wheel-text-scale",
        mouse_wheel_text_scale,
        &[],
        MOUSE_WHEEL_TEXT_SCALE_DOC,
    );
}
