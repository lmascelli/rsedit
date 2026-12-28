//! The fonts a window can draw with, by name: listed by the front end, which
//! gave the editor the means.
//!
//! Design: `doc/architettura-editor.typ, <gui-font>`.
use super::*;
use crate::ui::font_families;

pub const FONT_FAMILY_LIST_DOC: &str = "(font-family-list &optional MONOSPACED): Return the names \
         of the font families the system has, as strings, sorted: the names `gui-font-family' \
         takes. With MONOSPACED non-nil, only the families whose characters are all as wide, \
         which are those that suit the window. nil in a terminal and in a session, where the \
         editor has no window of its own. The fonts are looked for once, at the first call.\n\n\
         Example:\n\
         (when (member \"JetBrains Mono\" (font-family-list t))\n\
         \x20 (setq gui-font-family \"JetBrains Mono\"))";

primitive!(font_family_list, args, _env, _ctx, {
    if args.len() > 1 {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 1,
            got: args.len(),
        });
    }
    let monospaced = args.first().is_some_and(|only| only.is_truthy());
    Ok(ELispExp::proper_list(
        font_families()
            .into_iter()
            .filter(|family| family.monospaced || !monospaced)
            .map(|family| ELispExp::string(family.name))
            .collect(),
    ))
});

/// Registers the primitive of the fonts.
///
/// Called by [`super::install_primitives`].
pub(super) fn install<B: BufferTrait>(into: &Registry<B>) {
    into.function("font-family-list", font_family_list, FONT_FAMILY_LIST_DOC);
}
