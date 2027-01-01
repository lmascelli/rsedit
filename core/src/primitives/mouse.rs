//! What a click, a drag and a wheel notch do: the commands that
//! `EditorState::handle_mouse_event` runs once it knows where the pointer
//! is, or that a key of the mouse is bound to. Their arguments come from the
//! pointer, not from a prompt: `e` gives them to those a key can run.
//!
//! Design: `doc/architettura-editor.typ, <mouse>`.
use super::*;
use crate::buffer::Mark;
use crate::ui::WindowId;
use crate::{
    editor::{MOUSE_MODE, mouse_mode},
    managers::MouseDrag,
};

/// How many lines one notch of the wheel moves.
///
/// Three, which is what a terminal's own scrollback does and therefore what
/// the hand already expects. Not a screenful: the wheel is for nudging, and
/// `C-v` is for pages.
const MOUSE_WHEEL_LINES: isize = 3;

fn number_arg<B: BufferTrait>(
    args: &[ELispExp<B>],
    index: usize,
) -> Result<f64, EvalError<EditorState<B>>> {
    match args.get(index) {
        Some(ELispExp::Number(n)) => Ok(*n),
        Some(other) => Err(EvalError::WrongArgumentType {
            expected: "Number".into(),
            got: other.clone(),
        }),
        None => Err(EvalError::WrongNumberOfArguments {
            expected: index + 1,
            got: args.len(),
        }),
    }
}

pub const MOUSE_SET_POINT_DOC: &str = "(mouse-set-point WINDOW LINE COLUMN): Give WINDOW the \
         focus, put point at LINE and COLUMN, kept within the buffer, and end any selection; \
         return t, or nil when there is no such window. What a click runs.";

primitive!(mouse_set_point, args, _env, ctx, {
    Ok(ELispExp::boolean(click_at(args, ctx, Selecting::No)?))
});

pub const MOUSE_SELECT_WORD_DOC: &str = "(mouse-select-word WINDOW LINE COLUMN): Give WINDOW \
         the focus and select the word at LINE and COLUMN, or the one ending there: the mark at \
         its start, point at its end. Off a word, put point there and set the mark, to select \
         from it. Return t, or nil when there is no such window. What a double click runs.";

primitive!(mouse_select_word, args, _env, ctx, {
    Ok(ELispExp::boolean(click_at(args, ctx, Selecting::Yes)?))
});

/// Returns the word AT is in, or the one that ends at AT, as offsets; `None`
/// when neither character beside AT belongs to a word.
fn word_around<B: BufferTrait>(text: &B, at: usize) -> Option<(usize, usize)> {
    let in_word = |pos: usize| text.at(pos).is_some_and(movement::is_word_char);
    if !in_word(at) && !(at > 0 && in_word(at - 1)) {
        return None;
    }
    let mut start = at;
    while start > 0 && in_word(start - 1) {
        start -= 1;
    }
    let mut end = at;
    while in_word(end) {
        end += 1;
    }
    Some((start, end))
}

/// Whether the click that lands here begins a region or ends one.
#[derive(Clone, Copy, PartialEq)]
enum Selecting {
    Yes,
    No,
}

/// Focuses a window, moves point, and either starts a selection or ends one.
///
/// Both clicks come here: they differ in a single line, and everything before
/// it -- the window, the clamping, the order the two happen in -- is the part
/// that is easy to get subtly wrong.
fn click_at<B: BufferTrait>(
    args: &[ELispExp<B>],
    ctx: &EditorState<B>,
    selecting: Selecting,
) -> Result<bool, EvalError<EditorState<B>>> {
    let window = number_arg(args, 0)?.max(0.0) as usize;
    let line = number_arg(args, 1)?.max(0.0) as usize;
    let column = number_arg(args, 2)?.max(0.0) as usize;
    if !ctx.select_window(WindowId(window)) {
        return Ok(false);
    }
    ctx.with_current_buffer_mut(|buf| {
        // Clamped against the buffer rather than against the window: the
        // screen has no opinion about how long a line is, and a click in the
        // blank space to the right of a short one means its end.
        let line = line.min(buf.text.line_count().saturating_sub(1));
        let column = column.min(movement::line_length(&buf.text, line));
        buf.text.cursor_move(line, column);
        match selecting {
            // Set *after* point has moved, so the region is anchored where the
            // click landed rather than where the cursor used to be: around
            // the word there, or at the click.
            Selecting::Yes => {
                let at = buf.text.cursor_pos_1d();
                let (start, end) = word_around(&buf.text, at).unwrap_or((at, at));
                movement::goto_offset(&mut buf.text, end);
                buf.mark = Some(Mark::new(start));
            }
            // A click ends the selection, which would otherwise stretch to
            // wherever the click landed. Deactivated rather than forgotten:
            // `exchange-point-and-mark' can still go back to it.
            Selecting::No => {
                if let Some(mark) = buf.mark.as_mut() {
                    mark.active = false;
                }
            }
        }
    });
    Ok(true)
}

pub const MOUSE_SCROLL_DOC: &str = "(mouse-scroll WINDOW NOTCHES): Scroll WINDOW three lines for \
         each of NOTCHES, towards the end of the buffer when NOTCHES is positive, without moving \
         the focus or point; return t if the view moved. What the wheel runs.";

primitive!(mouse_scroll, args, _env, ctx, {
    let window = number_arg(args, 0)?.max(0.0) as usize;
    let notches = number_arg(args, 1)? as isize;
    let moved = ctx.scroll_window_by(WindowId(window), notches * MOUSE_WHEEL_LINES);
    Ok(if moved {
        ELispExp::symbol("t".into())
    } else {
        ELispExp::nil()
    })
});

pub const MOUSE_MODE_TOGGLE_DOC: &str = "(mouse-mode-toggle): Turn `mouse-mode' on or off, say \
         which, and return t when it is now on.";

primitive!(mouse_mode_toggle, _args, env, ctx, {
    let now_on = !mouse_mode(&env);
    env.set_variable(
        MOUSE_MODE.into(),
        if now_on {
            ELispExp::symbol("t".into())
        } else {
            ELispExp::nil()
        },
    );
    ctx.set_echo_message(if now_on { "Mouse on" } else { "Mouse off" });
    Ok(if now_on {
        ELispExp::symbol("t".into())
    } else {
        ELispExp::nil()
    })
});

pub const MOUSE_DRAG_TO_DOC: &str = "(mouse-drag-to WINDOW LINE COLUMN): Extend the selection in \
         WINDOW to LINE and COLUMN, setting the mark where the drag began; return t, or nil when \
         there is no such window. What a drag runs.";

primitive!(mouse_drag_to, args, _env, ctx, {
    Ok(ELispExp::boolean(extend_to(args, ctx)?))
});

pub const MOUSE_EXTEND_REGION_DOC: &str = "(mouse-extend-region WINDOW LINE COLUMN): Extend the \
         selection in WINDOW to LINE and COLUMN, or select from point to there when there is \
         none, and give WINDOW the focus; return t, or nil when there is no such window. What \
         S-<mouse-1> runs.";

primitive!(mouse_extend_region, args, _env, ctx, {
    let window = WindowId(number_arg(args, 0)?.max(0.0) as usize);
    // Another window's own point is where its selection starts from.
    if window != ctx.get_focused_window_id() && !ctx.select_window(window) {
        return Ok(ELispExp::nil());
    }
    Ok(ELispExp::boolean(extend_to(args, ctx)?))
});

/// Moves point, in the window that has the focus, and sets the mark where it
/// was unless there is a selection already; false when ARGS name another.
fn extend_to<B: BufferTrait>(
    args: &[ELispExp<B>],
    ctx: &EditorState<B>,
) -> Result<bool, EvalError<EditorState<B>>> {
    let window = number_arg(args, 0)?.max(0.0) as usize;
    let line = number_arg(args, 1)?.max(0.0) as usize;
    let column = number_arg(args, 2)?.max(0.0) as usize;
    // Checked rather than selected. `select_window` restores the point that
    // window remembered, which during a drag is precisely the wrong thing: the
    // click already focused it and already put point where the button went
    // down, and that position is what the region is about to be anchored to.
    if WindowId(window) != ctx.get_focused_window_id() {
        return Ok(false);
    }
    ctx.with_current_buffer_mut(|buf| {
        // The first event of the drag: point is still where the button went
        // down, so that is where the region starts.
        if !buf.mark.as_ref().is_some_and(|mark| mark.active) {
            buf.mark = Some(Mark::new(buf.text.cursor_pos_1d()));
        }
        let line = line.min(buf.text.line_count().saturating_sub(1));
        let column = column.min(movement::line_length(&buf.text, line));
        buf.text.cursor_move(line, column);
    });
    Ok(true)
}

pub const MOUSE_RESIZE_DOC: &str = "(mouse-resize DELTA): Move the border being dragged by DELTA \
         cells, towards the second window when DELTA is positive, and return t if it moved. What \
         dragging a border runs.";

primitive!(mouse_resize, args, env, ctx, {
    let delta = number_arg(args, 0)? as isize;
    let Some(MouseDrag::Divider { path, .. }) = ctx.mouse_drag() else {
        return Ok(ELispExp::nil());
    };
    super::windows::changed(ctx, &env, || {
        Ok(if ctx.resize_dragged_split(&path, delta) {
            ELispExp::symbol("t".into())
        } else {
            ELispExp::nil()
        })
    })
});

primitive!(mouse_position, args, _env, ctx, {
    if !args.is_empty() {
        return Err(EvalError::WrongNumberOfArguments { expected: 0, got: args.len() });
    }
    Ok(match ctx.windows(|w| w.mouse_position) {
        Some((x, y)) => ELispExp::proper_list(vec![
            ELispExp::number(x as f64), ELispExp::number(y as f64),
        ]),
        None => ELispExp::nil(),
    })
});

primitive!(mouse_track, args, _env, ctx, {
    if args.len() != 1 {
        return Err(EvalError::WrongNumberOfArguments { expected: 1, got: args.len() });
    }
    if !ctx.windows(|w| w.left_command && w.click().is_some()) {
        return Err(EvalError::RuntimeMessage("mouse-track needs a left click".into()));
    }
    ctx.windows_mut(|w| w.set_drag(None));
    ctx.modes_mut(|m| m.mouse_tracker = Some(args[0].clone()));
    Ok(ELispExp::boolean(true))
});

/// Registers the primitives of the mouse: clicks, drags and the wheel.
///
/// Called by [`super::install_primitives`].
pub(super) fn install<B: BufferTrait>(into: &Registry<B>) {
    into.function("mouse-position", mouse_position,
        "(mouse-position): Return the last mouse cell (X Y) in the frame, or nil before the first event.");
    into.function("mouse-track", mouse_track,
        "(mouse-track FUNCTION): From a left click command, call FUNCTION with X Y DONE on motion and release. DONE is t on release or cancellation.");
    // Commands, as keys are: each click is one undo step and runs the
    // `post-command-hook'.
    into.command(
        "mouse-set-point",
        mouse_set_point,
        &["e"],
        MOUSE_SET_POINT_DOC,
    );
    into.command(
        "mouse-select-word",
        mouse_select_word,
        &["e"],
        MOUSE_SELECT_WORD_DOC,
    );
    into.command(
        "mouse-extend-region",
        mouse_extend_region,
        &["e"],
        MOUSE_EXTEND_REGION_DOC,
    );
    into.command("mouse-drag-to", mouse_drag_to, &[], MOUSE_DRAG_TO_DOC);
    into.command("mouse-resize", mouse_resize, &[], MOUSE_RESIZE_DOC);
    into.command(
        "mouse-mode-toggle",
        mouse_mode_toggle,
        &[],
        MOUSE_MODE_TOGGLE_DOC,
    );
    into.command("mouse-scroll", mouse_scroll, &[], MOUSE_SCROLL_DOC);
}
