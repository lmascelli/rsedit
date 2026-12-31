//! Overlays from Lisp: a face on a span of text, or a sign in the margin
//! beside it, for what a mode's patterns cannot say, as a search's matches or
//! a diagnostic. An overlay is, with virtual text, a position the buffer keeps
//! and the two doors move; the table is [`crate::buffer::overlay`].
//!
//! Design: `doc/architettura-editor.typ, <mark-overlay>`.
use super::*;
use crate::buffer::overlay::{Look, Sign};
use crate::ui::{Face, width};
use std::sync::Arc;

/// The category an overlay made without one belongs to.
const DEFAULT_CATEGORY: &str = "overlay";

/// Returns EXP as a buffer position, which must be a number not below 0.
fn position<B: BufferTrait>(exp: &ELispExp<B>) -> Result<usize, EvalError<EditorState<B>>> {
    match exp {
        ELispExp::Number(n) if n.is_finite() && *n >= 0.0 => Ok(*n as usize),
        other => Err(EvalError::WrongArgumentType {
            expected: "a non-negative Number".into(),
            got: other.clone(),
        }),
    }
}

/// Returns the face EXP names.
fn face<B: BufferTrait>(exp: &ELispExp<B>) -> Result<Face, EvalError<EditorState<B>>> {
    match exp {
        ELispExp::Symbol(name) | ELispExp::String(name) => Ok(Face::intern(name)),
        other => Err(EvalError::WrongArgumentType {
            expected: "Symbol naming a face".into(),
            got: other.clone(),
        }),
    }
}

/// Returns the sign EXP asks for, a string of one character one cell wide, or
/// a list of one and a face; by itself in FACE, or in the face of the line
/// numbers when the overlay has none.
fn sign<B: BufferTrait>(
    exp: &ELispExp<B>,
    face: Option<Face>,
) -> Result<Sign, EvalError<EditorState<B>>> {
    let refused = || EvalError::WrongArgumentType {
        expected: "a sign: a string of one character, one cell wide, or (STRING FACE)".into(),
        got: exp.clone(),
    };
    let (text, face) = match exp {
        ELispExp::String(text) => (text.clone(), face.unwrap_or(Face::LINE_NUMBER)),
        ELispExp::Cons(_) | ELispExp::Form(_) => {
            let items: Vec<ELispExp<B>> = exp.iter().collect();
            let [ELispExp::String(text), named] = items.as_slice() else {
                return Err(refused());
            };
            (text.clone(), self::face(named)?)
        }
        _ => return Err(refused()),
    };
    let mut chars = text.chars();
    match (chars.next(), chars.next()) {
        (Some(ch), None) if !ch.is_control() && width::char_cells(ch) == 1 => Ok(Sign { ch, face }),
        _ => Err(refused()),
    }
}

/// The keywords `make-overlay` takes.
const MAKE_OVERLAY_KEYWORDS: [&str; 2] = [":extend", ":sign"];

pub const MAKE_OVERLAY_DOC: &str = "(make-overlay START END FACE &optional PRIORITY CATEGORY \
         &key :extend :sign): Draw the text between START and END of the current buffer in FACE, \
         or as it is when nil, and return a handle to the overlay, or nil when the span is empty. \
         Of two that overlap, the one with the higher PRIORITY shows, 0 unless given. CATEGORY is \
         a symbol naming whatever made it, for `remove-overlays'. :extend t draws FACE to the \
         window's edge on each line covered to its end. :sign is a character for the margin \
         beside each line covered, as a string or (STRING FACE).\n\n\
         Example:\n\
         (make-overlay (point) (+ (point) 10) 'error 5 'my-marks :sign \"!\")";

primitive!(make_overlay, args, _env, ctx, {
    let (args, keywords) = args::with_keywords("make-overlay", args, 3, 5, &MAKE_OVERLAY_KEYWORDS)?;
    let start = position(&args[0])?;
    let end = position(&args[1])?;
    let face = if args[2].is_nil() {
        None
    } else {
        Some(self::face(&args[2])?)
    };
    let look = Look {
        face,
        style: None,
        extend: keywords.get(":extend").is_some_and(|value| !value.is_nil()),
        sign: match keywords.get(":sign") {
            Some(exp) if !exp.is_nil() => Some(sign(exp, face)?),
            _ => None,
        },
    };
    let priority = match args.get(3) {
        None => 0,
        Some(exp) if exp.is_nil() => 0,
        Some(ELispExp::Number(n)) if n.is_finite() => *n as i32,
        Some(other) => {
            return Err(EvalError::WrongArgumentType {
                expected: "Number".into(),
                got: other.clone(),
            });
        }
    };
    let category: Arc<str> = match args.get(4) {
        None => Arc::from(DEFAULT_CATEGORY),
        Some(exp) if exp.is_nil() => Arc::from(DEFAULT_CATEGORY),
        Some(ELispExp::Symbol(name)) | Some(ELispExp::String(name)) => Arc::from(name.as_str()),
        Some(other) => {
            return Err(EvalError::WrongArgumentType {
                expected: "Symbol naming a category".into(),
                got: other.clone(),
            });
        }
    };
    // Clamped to the buffer, so a caller working from stale offsets marks
    // something wrong rather than nothing at all -- and never marks past the
    // end, where there is no text to draw over.
    let made = ctx.with_current_buffer_mut(|buf| {
        let limit = buf.text.len();
        buf.overlays
            .add_look(start.min(limit), end.min(limit), look, priority, category)
    });
    Ok(match made {
        Some(id) => ELispExp::number(id as f64),
        None => ELispExp::nil(),
    })
});

pub const DELETE_OVERLAY_DOC: &str = "(delete-overlay HANDLE): Remove the overlay HANDLE names \
         from the current buffer. Return t, or nil when there is none: an overlay goes by itself \
         when all its text is deleted, and a handle is never used again.";

primitive!(delete_overlay, args, _env, ctx, {
    let id = match args.first() {
        Some(ELispExp::Number(n)) if n.is_finite() && *n >= 0.0 => *n as usize,
        other => {
            return Err(EvalError::WrongArgumentType {
                expected: "a handle from `make-overlay'".into(),
                got: other.cloned().unwrap_or_else(ELispExp::nil),
            });
        }
    };
    let removed = ctx.with_current_buffer_mut(|buf| buf.overlays.remove(id));
    Ok(if removed {
        ELispExp::t()
    } else {
        ELispExp::nil()
    })
});

pub const REMOVE_OVERLAYS_DOC: &str = "(remove-overlays &optional CATEGORY START END): Remove the \
         overlays of CATEGORY from the current buffer, or those of any when it is nil, and return \
         how many went. With START and END, only those with a character between the two, removed \
         whole.\n\n\
         Example:\n\
         (remove-overlays 'my-marks)\n\
         (remove-overlays 'my-marks (point-min) (point))";

primitive!(remove_overlays, args, _env, ctx, {
    let category = args::optional_name(args.first(), "Symbol naming a category")?;
    let range = match args.len() {
        0 | 1 => None,
        3 => Some((position(&args[1])?, position(&args[2])?)),
        got => return Err(EvalError::WrongNumberOfArguments { expected: 3, got }),
    };
    let removed = ctx.with_current_buffer_mut(|buf| match range {
        Some((start, end)) => {
            buf.overlays
                .remove_overlapping(category.as_deref(), start.min(end), start.max(end))
        }
        None => buf.overlays.remove_category(category.as_deref()),
    });
    Ok(ELispExp::number(removed as f64))
});

pub const OVERLAYS_AT_DOC: &str = "(overlays-at POSITION): Return the handles of the overlays \
         that cover POSITION in the current buffer, lowest priority first. An overlay covers its \
         start and not its end.\n\n\
         Example:\n\
         (overlays-at (point))";

primitive!(overlays_at, args, _env, ctx, {
    let position = position(args.first().unwrap_or(&ELispExp::Number(0.0)))?;
    let found = ctx.with_current_buffer(|buf| {
        buf.overlays
            .at(position)
            .into_iter()
            .map(|overlay| ELispExp::number(overlay.id as f64))
            .collect::<Vec<_>>()
    });
    Ok(ELispExp::proper_list(found))
});

pub const OVERLAY_FACE_DOC: &str = "(overlay-face HANDLE): Return the face the overlay HANDLE \
         names is drawn in, as a symbol, or nil when it has none or there is no such overlay.\n\n\
         Example:\n\
         (mapcar 'overlay-face (overlays-at (point)))";

primitive!(overlay_face, args, _env, ctx, {
    let id = match args.first() {
        Some(ELispExp::Number(n)) if n.is_finite() && *n >= 0.0 => *n as usize,
        other => {
            return Err(EvalError::WrongArgumentType {
                expected: "a handle from `make-overlay'".into(),
                got: other.cloned().unwrap_or_else(ELispExp::nil),
            });
        }
    };
    let face = ctx.with_current_buffer(|buf| {
        buf.overlays
            .iter()
            .find(|overlay| overlay.id == id)
            .and_then(|overlay| overlay.look.face)
            .map(|face| face.name())
    });
    Ok(match face {
        Some(name) => ELispExp::symbol(name.to_string()),
        None => ELispExp::nil(),
    })
});

/// Registers the primitives of overlays.
///
/// Called by [`super::install_primitives`].
pub(super) fn install<B: BufferTrait>(into: &Registry<B>) {
    into.function("make-overlay", make_overlay, MAKE_OVERLAY_DOC);
    into.function("delete-overlay", delete_overlay, DELETE_OVERLAY_DOC);
    into.function("remove-overlays", remove_overlays, REMOVE_OVERLAYS_DOC);
    into.function("overlays-at", overlays_at, OVERLAYS_AT_DOC);
    into.function("overlay-face", overlay_face, OVERLAY_FACE_DOC);
}
