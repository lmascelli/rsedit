//! Narrowing: making a part of the buffer the only one that can be seen,
//! moved through and changed, and making the whole of it accessible again.
//! The state is the buffer's: see [`crate::buffer::restriction`].
//!
//! Design: `doc/architettura-editor.typ, <restrizione>`.
use super::*;

/// Returns EXP as a position, a number not below zero.
fn position<B: BufferTrait>(exp: Option<&ELispExp<B>>) -> Result<usize, EvalError<EditorState<B>>> {
    match exp {
        Some(ELispExp::Number(n)) if n.is_finite() && *n >= 0.0 => Ok(*n as usize),
        other => Err(EvalError::WrongArgumentType {
            expected: "a non-negative Number".into(),
            got: other.cloned().unwrap_or_else(ELispExp::nil),
        }),
    }
}

pub const NARROW_TO_REGION_DOC: &str = "(narrow-to-region START END): Restrict the current buffer \
         to the text between START and END, which may come in either order: the rest of it is \
         not shown, point cannot leave the part left, nothing outside it can be changed, and \
         `point-min' and `point-max' are its ends. Text inserted at either end goes inside. \
         Positions are still counted from the start of the whole buffer. `widen' makes all of \
         it accessible again. Interactively, the region. Return nil.\n\n\
         Example:\n\
         (narrow-to-region (point) (+ (point) 200))";

primitive!(narrow_to_region, args, _env, ctx, {
    exact_arity(args, 2)?;
    let (start, end) = (position(args.first())?, position(args.get(1))?);
    ctx.with_current_buffer_mut(|buf| {
        buf.narrow(start, end);
        // As every command that is given the region and is done with it.
        if let Some(mark) = buf.mark.as_mut() {
            mark.active = false;
        }
    });
    Ok(ELispExp::nil())
});

pub const WIDEN_DOC: &str = "(widen): Make the whole of the current buffer accessible again, \
         after `narrow-to-region'. Return nil; nothing happens in a buffer that is not \
         narrowed.";

primitive!(widen, args, _env, ctx, {
    exact_arity(args, 0)?;
    ctx.with_current_buffer_mut(|buf| buf.widen());
    Ok(ELispExp::nil())
});

pub const BUFFER_NARROWED_P_DOC: &str = "(buffer-narrowed-p): Return t when the current buffer \
         is narrowed to less than all of its text, nil when all of it is accessible.\n\n\
         Example:\n\
         (if (buffer-narrowed-p) (widen) (narrow-to-region (region-beginning) (region-end)))";

primitive!(buffer_narrowed_p, args, _env, ctx, {
    exact_arity(args, 0)?;
    Ok(ELispExp::boolean(
        ctx.with_current_buffer(|buf| buf.narrowed()),
    ))
});

pub(super) fn install<B: BufferTrait>(into: &Registry<B>) {
    into.command(
        "narrow-to-region",
        narrow_to_region,
        &["r"],
        NARROW_TO_REGION_DOC,
    );
    into.command("widen", widen, &[], WIDEN_DOC);
    into.function(
        "buffer-narrowed-p",
        buffer_narrowed_p,
        BUFFER_NARROWED_P_DOC,
    );
}
