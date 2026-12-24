//! Moving point by characters, lines, words and paragraphs, to the ends of
//! the line and of the buffer, or to a position; and where point is. The
//! answers to where a word, a line or a paragraph ends are here, for the
//! commands that delete or change those units as well.
//!
//! Design: `doc/architettura-editor.typ, <movimento>`.
use super::*;
use crate::buffer::Mark;
use crate::primitives::args::{self, movement_count};
use crate::primitives::edits::{edited, insert_text};
use crate::text::positions::{self, Unit};
use std::cell::Cell;

/// Moves point to OFFSET, clamped to the text.
pub(crate) fn goto_offset<B: BufferTrait>(text: &mut B, offset: usize) {
    let target = offset.min(text.len());
    let (line, col) = text.cursor_1d_to_2d(target);
    text.cursor_move(line, col);
}

/// Returns whether C belongs to a word: a letter, a digit or an underscore,
/// which is what most modes mean, with no syntax table to ask.
pub(crate) fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Returns whether LINE has nothing but whitespace on it, which is what
/// separates paragraphs; a line past the end is blank.
pub(crate) fn is_blank_line<B: BufferTrait>(text: &B, line: usize) -> bool {
    text.get_lines(line, line + 1)
        .first()
        .map(|l| l.trim().is_empty())
        .unwrap_or(true)
}

/// Returns the offset COUNT words forward of FROM, each word reached past the
/// characters that are not part of one and left at its end.
///
/// The ordinary word commands and verbs ask here; subword motion delegates
/// here when its mode is off.
pub(crate) fn word_forward<B: BufferTrait>(text: &B, from: usize, count: usize) -> usize {
    let len = text.len();
    let mut pos = from;
    for _ in 0..count {
        if pos >= len {
            break;
        }
        while pos < len && !text.at(pos).map(is_word_char).unwrap_or(false) {
            pos += 1;
        }
        while pos < len && text.at(pos).map(is_word_char).unwrap_or(false) {
            pos += 1;
        }
    }
    pos
}

/// Returns the offset COUNT words back of FROM, at the start of the last word
/// reached.
pub(crate) fn word_backward<B: BufferTrait>(text: &B, from: usize, count: usize) -> usize {
    let mut pos = from;
    for _ in 0..count {
        if pos == 0 {
            break;
        }
        while pos > 0 && !text.at(pos - 1).map(is_word_char).unwrap_or(false) {
            pos -= 1;
        }
        while pos > 0 && text.at(pos - 1).map(is_word_char).unwrap_or(false) {
            pos -= 1;
        }
    }
    pos
}

/// Returns the line `forward-paragraph` lands on from LINE: past any blank
/// lines, then to the blank line after the paragraph, or to the last line.
pub(super) fn paragraph_forward<B: BufferTrait>(text: &B, line: usize) -> usize {
    let last = text.line_count().saturating_sub(1);
    let mut line = line;
    while line < last && is_blank_line(text, line) {
        line += 1;
    }
    while line < last && !is_blank_line(text, line) {
        line += 1;
    }
    line
}

/// Returns the line `backward-paragraph` lands on from LINE: back past any
/// blank lines, then to the blank line before the paragraph, or to the first.
pub(super) fn paragraph_backward<B: BufferTrait>(text: &B, line: usize) -> usize {
    let mut line = line;
    while line > 0 && is_blank_line(text, line) {
        line -= 1;
    }
    while line > 0 && !is_blank_line(text, line) {
        line -= 1;
    }
    line
}

/// Returns how many characters LINE has, its newline not counted; 0 for a
/// line past the end.
pub(crate) fn line_length<B: BufferTrait>(text: &B, line: usize) -> usize {
    text.line_length(line)
}

/// Returns the offsets where LINE starts and ends, its newline not counted.
///
/// A line past the end of the buffer gives the clamped offset twice, so the
/// span is empty rather than invalid.
pub(crate) fn line_bounds<B: BufferTrait>(text: &B, line: usize) -> (usize, usize) {
    let start = text.cursor_2d_to_1d(line, 0);
    (start, start + line_length(text, line))
}

// ---------------------------------------------------------------------------
// Characters and lines
// ---------------------------------------------------------------------------

pub const FORWARD_CHAR_DOC: &str = "(forward-char &optional N): Move point forward N characters, \
         1 by default, across line ends, stopping at the end of the buffer. A negative N moves \
         back.";

primitive!(forward_char, args, _env, ctx, {
    ctx.with_current_buffer_mut(|buf| {
        let step = movement_count(args)?;
        // By offset, so that it crosses a line end as C-f does.
        let target = buf.text.cursor_pos_1d().saturating_add_signed(step);
        goto_offset(&mut buf.text, target);
        Ok(ELispExp::nil())
    })
});

pub const BACKWARD_CHAR_DOC: &str = "(backward-char &optional N): Move point back N characters, 1 \
         by default, across line ends, stopping at the start of the buffer. A negative N moves \
         forward.";

primitive!(backward_char, args, _env, ctx, {
    ctx.with_current_buffer_mut(|buf| {
        let step = movement_count(args)?.saturating_neg();
        let target = buf.text.cursor_pos_1d().saturating_add_signed(step);
        goto_offset(&mut buf.text, target);
        Ok(ELispExp::nil())
    })
});

pub const PREVIOUS_LINE_DOC: &str = "(previous-line &optional N): Move point up N lines, 1 by \
         default, keeping its column where the line is long enough, and stopping at the first \
         line. A negative N moves down. The lines a closed fold hides are stepped over.";

primitive!(previous_line, args, _env, ctx, {
    move_line(ctx, movement_count(args)?.saturating_neg())
});

pub const NEXT_LINE_DOC: &str = "(next-line &optional N): Move point down N lines, 1 by default, \
         keeping its column where the line is long enough. A negative N moves up. The lines a \
         closed fold hides are stepped over.";

primitive!(next_line, args, _env, ctx, {
    move_line(ctx, movement_count(args)?)
});

/// Moves point DELTA lines down, up when negative, keeping the column the
/// user is aiming for.
///
/// The goal column is kept across a run of vertical moves, and read again
/// from point when the command before was something else (`last-command`):
/// read on every move, a short line on the way would clamp it for good. The
/// keys' own commands, `move-next-line` and `move-previous-line`, count as a
/// logical move where the buffer does not wrap: there they moved by lines.
pub(super) fn move_line<B: BufferTrait>(
    ctx: &EditorState<B>,
    delta: isize,
) -> Result<ELispExp<B>, EvalError<EditorState<B>>> {
    // Both asked before the buffer is locked: they are other compartments,
    // and the closure holds the buffer's work and nothing else.
    let continuing = ctx.last_command_is("next-line")
        || ctx.last_command_is("previous-line")
        || ctx.last_command_is(SHIFT_SELECT)
        || (super::visual_lines::after_ordinary_vertical_move(ctx)
            && !super::visual_lines::wrapping(ctx));
    let remembered = ctx.goal_column();
    let goal = ctx.with_current_buffer_mut(|buf| {
        let (line, col) = buf.text.cursor_pos();
        let goal = match (continuing, remembered) {
            (true, Some(goal)) => goal,
            _ => col,
        };

        let last_line = buf.text.line_count().saturating_sub(1);
        let shown = crate::ui::Visibility::of(buf);
        let target = if !shown.is_whole() {
            // Counted in the lines drawn: a move steps over a closed fold as
            // over one line, onto the line after it.
            let rank = shown.rank(line);
            shown.line_at(if delta < 0 {
                rank.saturating_sub(delta.unsigned_abs())
            } else {
                rank.saturating_add(delta as usize)
            })
        } else if delta < 0 {
            line.saturating_sub(delta.unsigned_abs())
        } else {
            line.saturating_add(delta as usize).min(last_line)
        };
        // `cursor_move` clamps the column to the line, so a short line in the
        // middle of a run does not disturb the goal we are steering by.
        buf.text.cursor_move(target, goal);
        goal
    });
    ctx.set_goal_column(Some(goal));
    Ok(ELispExp::nil())
}

pub const BEGINNING_OF_LINE_DOC: &str = "(beginning-of-line): Move point to the start of the line \
         it is on.";

primitive!(beginning_of_line, _args, _env, ctx, {
    line_edge(ctx, false)
});

/// Moves point to the start of its line, or with END to its end, before the
/// newline.
pub(super) fn line_edge<B: BufferTrait>(
    ctx: &EditorState<B>,
    end: bool,
) -> Result<ELispExp<B>, EvalError<EditorState<B>>> {
    ctx.with_current_buffer_mut(|buf| {
        let (line, _) = buf.text.cursor_pos();
        let column = if end { line_length(&buf.text, line) } else { 0 };
        buf.text.cursor_move(line, column);
        Ok(ELispExp::nil())
    })
}

pub const END_OF_LINE_DOC: &str = "(end-of-line): Move point to the end of the line it is on, \
         before the newline.";

primitive!(end_of_line, _args, _env, ctx, { line_edge(ctx, true) });

// ---------------------------------------------------------------------------
// Words, paragraphs and the whole buffer
// ---------------------------------------------------------------------------

pub const FORWARD_WORD_DOC: &str = "(forward-word &optional N): Move point past the end of the \
         Nth word after it, 1 by default; a negative N moves back. A word is a run of letters, \
         digits and underscores; with `subword-mode' on, identifier parts are separate.";

primitive!(forward_word, args, env, ctx, {
    let separators = super::subword::separators(&env);
    ctx.with_current_buffer_mut(|buf| {
        let count = movement_count(args)?;
        let from = buf.text.cursor_pos_1d();
        let target = if count < 0 {
            super::subword::backward(buf, from, count.unsigned_abs(), &separators)
        } else {
            super::subword::forward(buf, from, count as usize, &separators)
        };
        goto_offset(&mut buf.text, target);
        Ok(ELispExp::nil())
    })
});

pub const BACKWARD_WORD_DOC: &str = "(backward-word &optional N): Move point back to the start of \
         the Nth word before it, 1 by default; a negative N moves forward. With `subword-mode' \
         on, move by identifier parts.";

primitive!(backward_word, args, env, ctx, {
    let separators = super::subword::separators(&env);
    ctx.with_current_buffer_mut(|buf| {
        let count = movement_count(args)?;
        let from = buf.text.cursor_pos_1d();
        let target = if count < 0 {
            super::subword::forward(buf, from, count.unsigned_abs(), &separators)
        } else {
            super::subword::backward(buf, from, count as usize, &separators)
        };
        goto_offset(&mut buf.text, target);
        Ok(ELispExp::nil())
    })
});

pub const FORWARD_PARAGRAPH_DOC: &str = "(forward-paragraph &optional N): Move point forward N \
         paragraphs, 1 by default, to the blank line after each, or to the last line. A negative \
         N moves back.";

primitive!(forward_paragraph, args, _env, ctx, {
    move_paragraph(ctx, movement_count(args)?)
});

pub const BACKWARD_PARAGRAPH_DOC: &str = "(backward-paragraph &optional N): Move point back N \
         paragraphs, 1 by default, to the blank line before each, or to the first line. A \
         negative N moves forward.";

primitive!(backward_paragraph, args, _env, ctx, {
    move_paragraph(ctx, movement_count(args)?.saturating_neg())
});

/// Moves point DELTA paragraphs forward, back when negative, to the start of
/// the line the last one lands on; at either end of the buffer it stops.
fn move_paragraph<B: BufferTrait>(
    ctx: &EditorState<B>,
    delta: isize,
) -> Result<ELispExp<B>, EvalError<EditorState<B>>> {
    if delta == 0 {
        return Ok(ELispExp::nil());
    }
    ctx.with_current_buffer_mut(|buf| {
        let mut line = buf.text.cursor_pos().0;
        for _ in 0..delta.unsigned_abs() {
            let target = if delta < 0 {
                paragraph_backward(&buf.text, line)
            } else {
                paragraph_forward(&buf.text, line)
            };
            if target == line {
                break;
            }
            line = target;
        }
        buf.text.cursor_move(line, 0);
        Ok(ELispExp::nil())
    })
}

pub const BEGINNING_OF_BUFFER_DOC: &str = "(beginning-of-buffer): Move point to the start of the \
         buffer, or of the part it is narrowed to.";

primitive!(beginning_of_buffer, _args, _env, ctx, {
    ctx.with_current_buffer_mut(|buf| {
        let start = buf.begv();
        goto_offset(&mut buf.text, start);
        Ok(ELispExp::nil())
    })
});

pub const END_OF_BUFFER_DOC: &str = "(end-of-buffer): Move point to the end of the buffer, or of \
         the part it is narrowed to.";

primitive!(end_of_buffer, _args, _env, ctx, {
    ctx.with_current_buffer_mut(|buf| {
        let end = buf.zv();
        goto_offset(&mut buf.text, end);
        Ok(ELispExp::nil())
    })
});

pub const GOTO_LINE_DOC: &str = "(goto-line N): Move point to the start of line N, counting from \
         1; a number past the end goes to the last line. M-x goto-line asks for N.\n\n\
         Example:\n\
         (goto-line 42)";

primitive!(goto_line, args, _env, ctx, {
    let requested = match args.first() {
        Some(ELispExp::Number(n)) => *n,
        Some(other) => {
            return Err(EvalError::WrongArgumentType {
                expected: "Number".into(),
                got: other.clone(),
            });
        }
        None => {
            return Err(EvalError::WrongNumberOfArguments {
                expected: 1,
                got: 0,
            });
        }
    };
    ctx.with_current_buffer_mut(|buf| {
        // 1-based for the user, 0-based inside, and clamped so that a number
        // past the end lands on the last line rather than failing.
        let last = buf.text.line_count().saturating_sub(1);
        let line = (requested.max(1.0) as usize - 1).min(last);
        buf.text.cursor_move(line, 0);
        Ok(ELispExp::nil())
    })
});

// ---------------------------------------------------------------------------
// Selecting with Shift held
// ---------------------------------------------------------------------------

/// The command the keys with Shift held run, wrapping the motion of the same
/// key without it.
pub(crate) const SHIFT_SELECT: &str = "shift-select";

thread_local! {
    /// Whether `shift-select` has run on this thread since the last
    /// [`take_shift_selected`]. Asked rather than the command's name, which a
    /// key bound to an expression does not give.
    static SHIFT_SELECTED: Cell<bool> = const { Cell::new(false) };
}

/// Returns whether `shift-select` has run on this thread since the last
/// call, and forgets it.
///
/// `run_command_form` asks before a command, to start clean, and after it:
/// a command that moved point without it ends a region begun with Shift.
pub(crate) fn take_shift_selected() -> bool {
    SHIFT_SELECTED.with(|selected| selected.replace(false))
}

/// The motions that move by lines, whose goal column a run of Shift moves
/// keeps as a run of plain ones does.
const VERTICAL_MOTIONS: [&str; 4] = [
    "next-line",
    "previous-line",
    "move-next-line",
    "move-previous-line",
];

pub const SHIFT_SELECT_DOC: &str = "(shift-select COMMAND): Run the motion COMMAND, a symbol, as \
         a key bound to it would, with its prefix argument, and select the text it moves over, as \
         Emacs does with shift-select-mode on. Unless a region is active already, the mark is set \
         where point was, and the region it begins ends at the first command that moves point \
         without Shift. What the motion keys run with Shift held.\n\n\
         Example:\n\
         (define-key nil \"S-<next>\" '(shift-select 'scroll-up-command))";

primitive!(shift_select, args, env, ctx, {
    let name = match args.first() {
        Some(ELispExp::Symbol(name)) | Some(ELispExp::String(name)) => name.to_string(),
        Some(other) => {
            return Err(EvalError::WrongArgumentType {
                expected: "Symbol".into(),
                got: other.clone(),
            });
        }
        None => {
            return Err(EvalError::WrongNumberOfArguments {
                expected: 1,
                got: 0,
            });
        }
    };
    SHIFT_SELECTED.with(|selected| selected.set(true));
    // Set before the motion, where it starts. An active region, one of
    // Shift's or one `set-mark' began, is extended rather than replaced.
    ctx.with_current_buffer_mut(|buf| {
        if !buf.mark.is_some_and(|mark| mark.active) {
            buf.mark = Some(Mark {
                shift: true,
                ..Mark::new(buf.text.cursor_pos_1d())
            });
        }
    });
    // A run of these is one `last-command' for `move_line', so the goal
    // column a sideways move left behind is forgotten here.
    if !VERTICAL_MOTIONS.contains(&name.as_str()) {
        ctx.set_goal_column(None);
    }
    risp::eval(
        &ELispExp::form(vec![
            ELispExp::symbol("call-interactively".into()),
            ELispExp::string(name),
        ]),
        env.clone(),
        ctx,
    )
});

// ---------------------------------------------------------------------------
// Point, as a number
// ---------------------------------------------------------------------------
//
// For code that has computed a position rather than described a move: a
// search result, a saved place. In characters, as point, the mark, the
// region and the undo history all are.

pub const LINE_NUMBER_AT_POINT_DOC: &str = "(line-number-at-point): Return the number of the line \
         point is on, counting from 1 as `goto-line' does.\n\n\
         Example:\n\
         (goto-line (+ (line-number-at-point) 10))";

primitive!(line_number_at_point, _args, _env, ctx, {
    ctx.with_current_buffer(|buf| {
        let point = buf.text.cursor_pos_1d();
        let line = buf.text.cursor_1d_to_2d(point).0;
        Ok(ELispExp::number(line as f64 + 1.0))
    })
});

pub const CURRENT_LINE_DOC: &str = "(current-line): Return the text of the line point is on, \
         without its newline, or \"\" in an empty buffer.\n\n\
         Example:\n\
         (current-line) => \"src/\"";

primitive!(current_line, _args, _env, ctx, {
    ctx.with_current_buffer(|buf| {
        let point = buf.text.cursor_pos_1d();
        let line = buf.text.cursor_1d_to_2d(point).0;
        let text = buf
            .text
            .get_lines(line, line + 1)
            .into_iter()
            .next()
            .unwrap_or_default();
        Ok(ELispExp::string(text))
    })
});

pub const POINT_DOC: &str = "(point): Return the position of point: the number of characters \
         before it, so the first position is 0.";

primitive!(point, _args, _env, ctx, {
    ctx.with_current_buffer(|buf| Ok(ELispExp::number(buf.text.cursor_pos_1d() as f64)))
});

pub const POINT_MIN_DOC: &str = "(point-min): Return the first position in the buffer, which is \
         0, or the first of the part it is narrowed to.";

primitive!(point_min, _args, _env, ctx, {
    ctx.with_current_buffer(|buf| Ok(ELispExp::number(buf.begv() as f64)))
});

pub const POINT_MAX_DOC: &str = "(point-max): Return the position after the last character in the \
         buffer, or in the part it is narrowed to.";

primitive!(point_max, _args, _env, ctx, {
    ctx.with_current_buffer(|buf| Ok(ELispExp::number(buf.zv() as f64)))
});

pub const GOTO_CHAR_DOC: &str = "(goto-char POSITION): Move point to POSITION, a number of \
         characters from the start of the buffer, and return where it went. A position outside \
         the buffer, or the part it is narrowed to, goes to its nearer end.\n\n\
         Example:\n\
         (goto-char (point-max))";

primitive!(goto_char, args, _env, ctx, {
    let requested = match args.first() {
        Some(ELispExp::Number(n)) => *n,
        Some(other) => {
            return Err(EvalError::WrongArgumentType {
                expected: "Number".into(),
                got: other.clone(),
            });
        }
        None => {
            return Err(EvalError::WrongNumberOfArguments {
                expected: 1,
                got: 0,
            });
        }
    };
    Ok(ELispExp::number(ctx.with_current_buffer_mut(|buf| {
        // Clamped at both ends: a position outside the buffer is almost
        // always one computed before an edit, and putting point somewhere
        // real is more useful than refusing.
        let target = requested.max(0.0) as usize;
        let target = target.clamp(buf.begv(), buf.zv());
        let (line, col) = buf.text.cursor_1d_to_2d(target);
        buf.text.cursor_move(line, col);
        target as f64
    })))
});

pub const CURRENT_COLUMN_DOC: &str = "(current-column): Return the column point is on, counting \
         from 0. Every character is one column, a tab included.";

primitive!(current_column, _args, _env, ctx, {
    ctx.with_current_buffer(|buf| Ok(ELispExp::number(buf.text.cursor_pos().1 as f64)))
});

// ---------------------------------------------------------------------------
// Lines and columns as Emacs counts them
// ---------------------------------------------------------------------------

/// Returns ARG as a position of the whole buffer, from 0 to LEN, rounded
/// down; `None` outside it, for the caller to answer args-out-of-range with
/// the arguments it was given, as Emacs does.
fn position_in<B: BufferTrait>(
    arg: &ELispExp<B>,
    len: usize,
) -> Result<Option<usize>, EvalError<EditorState<B>>> {
    match arg {
        ELispExp::Number(n) if n.is_finite() => {
            let n = n.floor();
            Ok((n >= 0.0 && n <= len as f64).then_some(n as usize))
        }
        other => Err(EvalError::WrongArgumentType {
            expected: "Number".into(),
            got: other.clone(),
        }),
    }
}

pub const COUNT_LINES_DOC: &str = "(count-lines START END &optional IGNORE-INVISIBLE-LINES): \
         Return how many lines the text between START and END has, in either order, as Emacs \
         counts them: its newlines, and one more when it is not empty and does not end in one. \
         The part the buffer is narrowed to does not matter; a position outside the buffer is \
         out of range. IGNORE-INVISIBLE-LINES is accepted and changes nothing.\n\n\
         Example:\n\
         (count-lines (point-min) (point-max))";

primitive!(count_lines, args, _env, ctx, {
    if !(2..=3).contains(&args.len()) {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 2,
            got: args.len(),
        });
    }
    ctx.with_current_buffer(|buf| {
        let len = buf.text.len();
        let (Some(a), Some(b)) = (position_in(&args[0], len)?, position_in(&args[1], len)?) else {
            return Err(args::out_of_range(&args[..2]));
        };
        let (start, end) = (a.min(b), a.max(b));
        let first = buf.text.cursor_1d_to_2d(start).0;
        let (last, column) = buf.text.cursor_1d_to_2d(end);
        let unfinished = usize::from(end > start && column > 0);
        Ok(ELispExp::number((last - first + unfinished) as f64))
    })
});

pub const LINE_NUMBER_AT_POS_DOC: &str = "(line-number-at-pos &optional POSITION ABSOLUTE): Return \
         the number of the line POSITION is on, point by default, counting from 1 at the start \
         of the part the buffer is narrowed to, or of the buffer when ABSOLUTE is non-nil. A \
         POSITION outside the buffer is out of range; one outside the narrowed part counts as \
         its nearer end.\n\n\
         Example:\n\
         (line-number-at-pos (point-max))";

primitive!(line_number_at_pos, args, _env, ctx, {
    if args.len() > 2 {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 2,
            got: args.len(),
        });
    }
    let absolute = args.get(1).is_some_and(|arg| !arg.is_nil());
    ctx.with_current_buffer(|buf| {
        let len = buf.text.len();
        let pos = match args.first().filter(|arg| !arg.is_nil()) {
            None => buf.text.cursor_pos_1d(),
            Some(arg) => position_in(arg, len)?.ok_or_else(|| {
                args::out_of_range(&[
                    arg.clone(),
                    ELispExp::number(0.0),
                    ELispExp::number(len as f64),
                ])
            })?,
        };
        let (start, pos) = if absolute {
            (0, pos)
        } else {
            (buf.begv(), pos.clamp(buf.begv(), buf.zv()))
        };
        let line = buf.text.cursor_1d_to_2d(pos).0 - buf.text.cursor_1d_to_2d(start).0;
        Ok(ELispExp::number(line as f64 + 1.0))
    })
});

/// Returns ARG as a column, a whole number not below 0, as Emacs's
/// `wholenump` wants it.
fn natural<B: BufferTrait>(arg: Option<&ELispExp<B>>) -> Result<usize, EvalError<EditorState<B>>> {
    match arg {
        // `as` saturates a column past what a `usize` holds.
        Some(ELispExp::Number(n)) if n.fract() == 0.0 && *n >= 0.0 => Ok(*n as usize),
        other => Err(EvalError::WrongArgumentType {
            expected: "Natural number".into(),
            got: other.cloned().unwrap_or_else(ELispExp::nil),
        }),
    }
}

pub const MOVE_TO_COLUMN_DOC: &str = "(move-to-column COLUMN &optional FORCE): Move point to \
         COLUMN of its line, counted from 0 as `current-column' counts, every character one \
         column, or to the line's end when it is shorter, and return the column reached. When \
         FORCE is t a shorter line is made long enough with spaces; a COLUMN past a million is \
         then out of range, and a read-only buffer refuses and says so.\n\n\
         Example:\n\
         (move-to-column 40 t)";

primitive!(move_to_column, args, _env, ctx, {
    if args.is_empty() || args.len() > 2 {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 1,
            got: args.len(),
        });
    }
    let column = natural(args.first())?;
    let force = matches!(args.get(1), Some(ELispExp::Symbol(force)) if force.as_str() == "t");
    let (reached, happened) = ctx.with_current_buffer_mut(|buf| {
        let line = buf.text.cursor_pos().0;
        let length = buf.text.line_length(line);
        let end = buf.text.cursor_2d_to_1d(line, 0) + length;
        if column <= length || !force {
            goto_offset(&mut buf.text, end - length + column.min(length));
            return Ok((column.min(length), true));
        }
        let column = args::width::<B>(column as f64)?;
        if !insert_text(buf, end, &" ".repeat(column - length)) {
            goto_offset(&mut buf.text, end);
            return Ok((length, false));
        }
        goto_offset(&mut buf.text, end + column - length);
        Ok((column, true))
    })?;
    if !happened {
        edited(ctx, false);
    }
    Ok(ELispExp::number(reached as f64))
});

// ---------------------------------------------------------------------------
// Lines and columns in other units
// ---------------------------------------------------------------------------

/// Returns ARG as a position, a line or a column: rounded down, 0 when
/// negative, and as large as a `usize` goes when it is larger.
fn whole_number<B: BufferTrait>(
    arg: Option<&ELispExp<B>>,
) -> Result<usize, EvalError<EditorState<B>>> {
    match arg {
        // `as` saturates, and takes NaN to 0.
        Some(ELispExp::Number(n)) => Ok(n.max(0.0).floor() as usize),
        other => Err(EvalError::WrongArgumentType {
            expected: "Number".into(),
            got: other.cloned().unwrap_or_else(ELispExp::nil),
        }),
    }
}

/// Returns ARG as what a column counts: characters when it is absent or nil.
pub(super) fn column_unit<B: BufferTrait>(
    arg: Option<&ELispExp<B>>,
) -> Result<Unit, EvalError<EditorState<B>>> {
    let expected = "char, utf-16 or utf-8";
    match args::optional_name(arg, expected)?.as_deref() {
        None | Some("char") => Ok(Unit::Char),
        Some("utf-16") => Ok(Unit::Utf16),
        Some("utf-8") => Ok(Unit::Utf8),
        Some(_) => Err(EvalError::WrongArgumentType {
            expected: expected.into(),
            got: arg.cloned().unwrap_or_else(ELispExp::nil),
        }),
    }
}

pub const POSITION_TO_LINE_COLUMN_DOC: &str = "(position-to-line-column POSITION &optional \
         UNIT): Return (LINE COLUMN) for POSITION in the current buffer: LINE counted from 1, as \
         `goto-line' does, and COLUMN from 0, in UNIT: char, the default, utf-16 for UTF-16 code \
         units, or utf-8 for bytes. A position past the end is the end.\n\n\
         Example:\n\
         (position-to-line-column (point) 'utf-16)";

primitive!(position_to_line_column, args, _env, ctx, {
    let pos = whole_number(args.first())?;
    let unit = column_unit(args.get(1))?;
    let (line, column) =
        ctx.with_current_buffer(|buf| positions::line_column(&buf.text, pos, unit));
    Ok(ELispExp::proper_list(vec![
        ELispExp::number(line as f64 + 1.0),
        ELispExp::number(column as f64),
    ]))
});

pub const LINE_COLUMN_TO_POSITION_DOC: &str = "(line-column-to-position LINE COLUMN &optional \
         UNIT): Return the position in the current buffer at LINE, counted from 1, and COLUMN, \
         counted from 0 in UNIT as `position-to-line-column' counts it. A column past the end of \
         its line is the line's end, one inside a character the position before it, and a line \
         past the last the end of the buffer.\n\n\
         Example:\n\
         (goto-char (line-column-to-position 3 10 'utf-8))";

primitive!(line_column_to_position, args, _env, ctx, {
    let line = whole_number(args.first())?.max(1) - 1;
    let column = whole_number(args.get(1))?;
    let unit = column_unit(args.get(2))?;
    let pos = ctx.with_current_buffer(|buf| positions::position(&buf.text, line, column, unit));
    Ok(ELispExp::number(pos as f64))
});

pub const STRING_LINE_COLUMN_DOC: &str = "(string-line-column STRING &optional UNIT): Return \
         (NEWLINES COLUMN) for STRING: how many newlines it holds, and the column of its end, \
         counted from 0 in UNIT, as `position-to-line-column' counts it, from its last newline \
         or its start. Inserted at line L and column C, STRING ends at line L + NEWLINES, and at \
         column C + COLUMN when NEWLINES is 0, COLUMN otherwise.\n\n\
         Example:\n\
         (string-line-column \"ab\\nè😀\" 'utf-16)  ; (1 3)";

primitive!(string_line_column, args, _env, _ctx, {
    let text = args::text(args.first())?;
    let unit = column_unit(args.get(1))?;
    let (newlines, column) = positions::string_line_column(&text, unit);
    Ok(ELispExp::proper_list(vec![
        ELispExp::number(newlines as f64),
        ELispExp::number(column as f64),
    ]))
});

pub const STRING_WIDTH_DOC: &str = "(string-width STRING): Return how many columns of the screen \
         STRING takes: two for an ideogram or an emoji, none for a combining accent, one for the \
         rest, a tab included. What lines text up on screen, where `length' counts characters.\n\n\
         Example:\n\
         (string-width \"città 日本\")  ; 10";

primitive!(string_width, args, _env, _ctx, {
    exact_arity(args, 1)?;
    let text = args::text(args.first())?;
    Ok(ELispExp::number(crate::ui::width::cells(&text) as f64))
});

pub const STRING_PAD_DOC: &str = "(string-pad STRING LENGTH &optional PADDING START): Return \
         STRING padded with spaces to LENGTH columns of the screen, as `string-width' counts them, \
         at its end, or at its start when START is non-nil. PADDING, a string, pads with its \
         first character instead. A STRING as wide as LENGTH or wider comes back as it is. \
         Emacs's counts characters, where this counts columns.\n\n\
         Example:\n\
         (string-pad \"日本\" 6)          ; \"日本  \"\n\
         (string-pad \"7\" 3 nil t)       ; \"  7\"";

primitive!(string_pad, args, _env, _ctx, {
    if args.len() < 2 || args.len() > 4 {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 2,
            got: args.len(),
        });
    }
    let text = args::text(args.first())?;
    let length = match args.get(1) {
        Some(ELispExp::Number(n)) => args::width(*n)?,
        other => {
            return Err(EvalError::WrongArgumentType {
                expected: "Number".into(),
                got: other.cloned().unwrap_or_else(ELispExp::nil),
            });
        }
    };
    let padding = match args.get(2) {
        None => ' ',
        Some(exp) if exp.is_nil() => ' ',
        Some(ELispExp::String(pad)) => pad.chars().next().unwrap_or(' '),
        Some(other) => {
            return Err(EvalError::WrongArgumentType {
                expected: "String".into(),
                got: other.clone(),
            });
        }
    };
    let at_start = args.get(3).is_some_and(|exp| !exp.is_nil());
    let width = crate::ui::width::cells(&text);
    if width >= length {
        return Ok(ELispExp::string(text));
    }
    // A padding character wider than one column is put in as many times as
    // fit, so that the result is never wider than LENGTH.
    let count = (length - width) / crate::ui::width::char_cells(padding).max(1);
    let fill: String = std::iter::repeat_n(padding, count).collect();
    Ok(ELispExp::string(if at_start {
        fill + &text
    } else {
        text + &fill
    }))
});

pub const TRUNCATE_STRING_TO_WIDTH_DOC: &str = "(truncate-string-to-width STR END-COLUMN \
         &optional START-COLUMN PADDING ELLIPSIS ELLIPSIS-TEXT-PROPERTY): Return the part of STR \
         on the columns of the screen from START-COLUMN, 0 by default, to END-COLUMN, as \
         `string-width' counts them. PADDING, a character, fills where a wide character is cut \
         and the columns STR does not reach. ELLIPSIS, a string, ends a STR cut short, unless STR \
         is no wider than it; any other non-nil ELLIPSIS is \"…\". ELLIPSIS-TEXT-PROPERTY changes \
         nothing: there are no text properties.\n\n\
         Example:\n\
         (truncate-string-to-width \"abcdef\" 4 nil nil t)   ; \"abc…\"\n\
         (truncate-string-to-width \"日本語\" 3 nil 120)     ; \"日x\"";

/// Returns ARG as the character `truncate-string-to-width` pads with, or
/// `None` for nil.
fn padding_char<B: BufferTrait>(
    arg: Option<&ELispExp<B>>,
) -> Result<Option<char>, EvalError<EditorState<B>>> {
    match arg {
        None => Ok(None),
        Some(exp) if exp.is_nil() => Ok(None),
        Some(ELispExp::Number(n)) if n.fract() == 0.0 && *n >= 0.0 && *n <= u32::MAX as f64 => {
            char::from_u32(*n as u32)
                .map(Some)
                .ok_or_else(|| EvalError::WrongArgumentType {
                    expected: "Character".into(),
                    got: ELispExp::number(*n),
                })
        }
        Some(other) => Err(EvalError::WrongArgumentType {
            expected: "Character".into(),
            got: other.clone(),
        }),
    }
}

/// Returns ARG as a column: 0 for nil, as `args::width` reads a number.
fn column_arg<B: BufferTrait>(
    arg: Option<&ELispExp<B>>,
) -> Result<usize, EvalError<EditorState<B>>> {
    match arg {
        None => Ok(0),
        Some(exp) if exp.is_nil() => Ok(0),
        Some(ELispExp::Number(n)) => args::width(*n),
        Some(other) => Err(EvalError::WrongArgumentType {
            expected: "Number".into(),
            got: other.clone(),
        }),
    }
}

primitive!(truncate_string_to_width, args, _env, ctx, {
    if !(2..=6).contains(&args.len()) {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 2,
            got: args.len(),
        });
    }
    let text = args::text(args.first())?;
    let mut end_column = match args.get(1) {
        Some(ELispExp::Number(n)) => args::width(*n)?,
        other => {
            return Err(EvalError::WrongArgumentType {
                expected: "Number".into(),
                got: other.cloned().unwrap_or_else(ELispExp::nil),
            });
        }
    };
    let start_column = column_arg(args.get(2))?;
    let padding = padding_char(args.get(3))?;
    let mut ellipsis = match args.get(4) {
        None => String::new(),
        Some(exp) if exp.is_nil() => String::new(),
        Some(ELispExp::String(given)) => given.to_string(),
        Some(_) => "…".to_string(),
    };
    let chars: Vec<char> = text.chars().collect();
    ctx.consume_fuel(walk_fuel(chars.len()))?;
    let cells = crate::ui::width::char_cells;
    let fill =
        |count: usize| -> String { padding.map_or(String::new(), |p| p.to_string().repeat(count)) };

    // Emacs's algorithm, step by step: past START-COLUMN, then up to
    // END-COLUMN less the ellipsis, never into the middle of a character.
    let (mut index, mut column) = (0, 0);
    while column < start_column && index < chars.len() {
        column += cells(chars[index]);
        index += 1;
    }
    if column < start_column {
        return Ok(ELispExp::string(fill(end_column)));
    }
    let head = fill(column - start_column);
    let from = index;
    let mut tail = String::new();
    if end_column >= column {
        let width = crate::ui::width::cells(&text);
        let ellipsis_width = crate::ui::width::cells(&ellipsis);
        if end_column < width && width > ellipsis_width {
            // Emacs goes below zero here, and then answers all of STR
            // before the ellipsis; this answers the ellipsis alone.
            end_column = end_column.saturating_sub(ellipsis_width);
        } else {
            ellipsis.clear();
        }
        let mut last = (index, column);
        while column < end_column && index < chars.len() {
            last = (index, column);
            column += cells(chars[index]);
            index += 1;
        }
        if column > end_column {
            (index, column) = last;
        }
        tail = fill(end_column.saturating_sub(column));
    }
    let kept: String = chars[from..index.max(from)].iter().collect();
    Ok(ELispExp::string(head + &kept + &tail + &ellipsis))
});

/// Registers the primitives that move point and say where it is.
///
/// Called by [`super::install_primitives`].
pub(super) fn install<B: BufferTrait>(into: &Registry<B>) {
    into.command("backward-char", backward_char, &["p"], BACKWARD_CHAR_DOC);
    into.command("forward-char", forward_char, &["p"], FORWARD_CHAR_DOC);
    into.command("previous-line", previous_line, &["p"], PREVIOUS_LINE_DOC);
    into.command("next-line", next_line, &["p"], NEXT_LINE_DOC);
    into.command(
        "beginning-of-line",
        beginning_of_line,
        &[],
        BEGINNING_OF_LINE_DOC,
    );
    into.command("end-of-line", end_of_line, &[], END_OF_LINE_DOC);
    into.command("forward-word", forward_word, &["p"], FORWARD_WORD_DOC);
    into.command("backward-word", backward_word, &["p"], BACKWARD_WORD_DOC);
    into.command(
        "forward-paragraph",
        forward_paragraph,
        &["p"],
        FORWARD_PARAGRAPH_DOC,
    );
    into.command(
        "backward-paragraph",
        backward_paragraph,
        &["p"],
        BACKWARD_PARAGRAPH_DOC,
    );
    into.command(
        "beginning-of-buffer",
        beginning_of_buffer,
        &[],
        BEGINNING_OF_BUFFER_DOC,
    );
    into.command("end-of-buffer", end_of_buffer, &[], END_OF_BUFFER_DOC);
    into.command("goto-line", goto_line, &["nGoto line: "], GOTO_LINE_DOC);
    // Bound to an expression that names its motion, so it takes no prompt.
    into.command(SHIFT_SELECT, shift_select, &[], SHIFT_SELECT_DOC);
    // Point as a number: functions, since nothing is usefully reached by
    // typing `M-x point', and every move by a described amount is a command.
    into.function("point", point, POINT_DOC);
    into.function("point-min", point_min, POINT_MIN_DOC);
    into.function("point-max", point_max, POINT_MAX_DOC);
    into.function("goto-char", goto_char, GOTO_CHAR_DOC);
    into.function(
        "line-number-at-point",
        line_number_at_point,
        LINE_NUMBER_AT_POINT_DOC,
    );
    into.function("current-line", current_line, CURRENT_LINE_DOC);
    into.function("current-column", current_column, CURRENT_COLUMN_DOC);
    into.function("count-lines", count_lines, COUNT_LINES_DOC);
    into.function(
        "line-number-at-pos",
        line_number_at_pos,
        LINE_NUMBER_AT_POS_DOC,
    );
    into.function("move-to-column", move_to_column, MOVE_TO_COLUMN_DOC);
    into.function(
        "position-to-line-column",
        position_to_line_column,
        POSITION_TO_LINE_COLUMN_DOC,
    );
    into.function(
        "line-column-to-position",
        line_column_to_position,
        LINE_COLUMN_TO_POSITION_DOC,
    );
    into.function(
        "string-line-column",
        string_line_column,
        STRING_LINE_COLUMN_DOC,
    );
    into.function("string-width", string_width, STRING_WIDTH_DOC);
    into.function("string-pad", string_pad, STRING_PAD_DOC);
    into.function(
        "truncate-string-to-width",
        truncate_string_to_width,
        TRUNCATE_STRING_TO_WIDTH_DOC,
    );
}
