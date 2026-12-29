//! The window the front end draws the frame in, asked to change: the request
//! goes out with the next snapshot, to a front end that can do it.
//!
//! Design: `doc/architettura-editor.typ, <massimizza>`.
use super::*;

pub const TOGGLE_FRAME_MAXIMIZED_DOC: &str = "(toggle-frame-maximized): Maximize the window the \
         editor is drawn in, or give it back the size it had when it is maximized; return t, or \
         nil when the front end cannot, as a terminal cannot, which the echo area then says. In a \
         session, every window attached to it does it, and only while every front end attached \
         can: (frame-capability 'maximize) says whether they can.";

primitive!(toggle_frame_maximized, args, _env, ctx, {
    exact_arity(args, 0)?;
    let asked = ctx.request_toggle_maximized();
    if !asked {
        ctx.set_echo_message("This front end has no window it can maximize");
    }
    Ok(ELispExp::boolean(asked))
});

pub const TOGGLE_FRAME_FULLSCREEN_DOC: &str = "(toggle-frame-fullscreen): Fill the screen with \
         the window the editor is drawn in, without its title or borders, or give it back the \
         size it had when it fills it; return t, or nil when the front end cannot, as \
         `toggle-frame-maximized' does, in a session too: (frame-capability 'fullscreen) says \
         whether it can.";

primitive!(toggle_frame_fullscreen, args, _env, ctx, {
    exact_arity(args, 0)?;
    let asked = ctx.request_toggle_fullscreen();
    if !asked {
        ctx.set_echo_message("This front end has no window that can fill the screen");
    }
    Ok(ELispExp::boolean(asked))
});

/// Registers the primitives of the front end's window.
///
/// Called by [`super::install_primitives`].
pub(super) fn install<B: BufferTrait>(into: &Registry<B>) {
    into.command(
        "toggle-frame-maximized",
        toggle_frame_maximized,
        &[],
        TOGGLE_FRAME_MAXIMIZED_DOC,
    );
    into.command(
        "toggle-frame-fullscreen",
        toggle_frame_fullscreen,
        &[],
        TOGGLE_FRAME_FULLSCREEN_DOC,
    );
}
