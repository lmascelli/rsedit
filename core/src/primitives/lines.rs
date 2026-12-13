//! Commands over whole lines: sorting them, moving them past the lines next
//! to them, and lining them up on a regexp. Each takes the lines a region
//! touches, whole, or point's own line.
//!
//! Design: `doc/architettura-editor.typ, <righe-intere>`.
use super::*;
use crate::buffer::{Buffer, Mark, mark::region_bounds};
use crate::primitives::args::{self, movement_count};
use crate::primitives::comments::{Edit, apply};
use crate::primitives::edits::Refusal;
use crate::primitives::movement::line_bounds;
use crate::primitives::verbs::replace_span;
use crate::text::fill::Measure;
use std::borrow::Cow;

/// The name of the Lisp variable that makes `sort-lines` ignore case.
pub(crate) const SORT_FOLD_CASE: &str = "sort-fold-case";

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

/// Returns the first and the last line that FROM to TO, in either order,
/// touches. A TO at the start of a line after FROM's has not reached that
/// line, as a region ending there has not: it is left out.
fn touched_lines<B: BufferTrait>(text: &B, from: usize, to: usize) -> (usize, usize) {
    let len = text.len();
    let (low, high) = (from.min(to).min(len), from.max(to).min(len));
    let first = text.cursor_1d_to_2d(low).0;
    let (last, column) = text.cursor_1d_to_2d(high);
    let last = if column == 0 && last > first {
        last - 1
    } else {
        last
    };
    (first, last)
}

// ---------------------------------------------------------------------------
// Sorting
// ---------------------------------------------------------------------------

/// Returns LINES sorted by their characters, or by their lower-case letters
/// with FOLD, in reverse with REVERSE. Stable either way: equal lines keep
/// the order they had, as in Emacs.
fn sorted_lines(lines: &[String], reverse: bool, fold: bool) -> Vec<String> {
    let keys: Vec<Cow<str>> = lines
        .iter()
        .map(|line| {
            if fold {
                Cow::Owned(line.to_lowercase())
            } else {
                Cow::Borrowed(line.as_str())
            }
        })
        .collect();
    let mut order: Vec<usize> = (0..lines.len()).collect();
    order.sort_by(|&a, &b| {
        let ordering = keys[a].cmp(&keys[b]);
        if reverse {
            ordering.reverse()
        } else {
            ordering
        }
    });
    order.into_iter().map(|at| lines[at].clone()).collect()
}

pub const SORT_LINES_DOC: &str = "(sort-lines REVERSE START END): Sort the lines from the one \
         START is on to the one END is on, by the codes of their characters, so capitals before \
         small letters; in reverse when REVERSE is non-nil. An END at the start of a line leaves \
         that line out, and equal lines keep their order. `sort-fold-case' non-nil ignores case. \
         Return t if the buffer changed. M-x sort-lines sorts the region's lines, C-u M-x \
         sort-lines in reverse.\n\n\
         Example:\n\
         (sort-lines nil (point-min) (point-max))";

primitive!(sort_lines, args, env, ctx, {
    exact_arity(args, 3)?;
    let reverse = args[0].is_truthy();
    let (from, to) = (position(args.get(1))?, position(args.get(2))?);
    let fold = env.flag(SORT_FOLD_CASE, false);
    let changed = ctx.with_current_buffer_mut(|buf| {
        let (first, last) = touched_lines(&buf.text, from, to);
        let lines = buf.text.get_lines(first, last + 1);
        let sorted = sorted_lines(&lines, reverse, fold);
        // Only the lines that moved are replaced, so that what is anchored
        // to the others -- markers, overlays, folds -- stays on them.
        let front = lines
            .iter()
            .zip(&sorted)
            .take_while(|(a, b)| a == b)
            .count();
        if front == lines.len() {
            return false;
        }
        let back = lines
            .iter()
            .rev()
            .zip(sorted.iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        let (start, _) = line_bounds(&buf.text, first + front);
        let (_, end) = line_bounds(&buf.text, last - back);
        let text = sorted[front..sorted.len() - back].join("\n");
        // The text is as long as it was, so point's offset is still in it.
        let point = buf.text.cursor_pos_1d();
        replace_span(buf, start, end, &text, point)
    });
    Ok(ELispExp::boolean(changed))
});

// ---------------------------------------------------------------------------
// Moving
// ---------------------------------------------------------------------------

/// Returns the first and the last line of BUF that are whole in the part it
/// is narrowed to, or in the whole of it: the lines a line can be moved past.
/// The empty line after a final newline is not one, as Emacs does not count
/// it: moving a line past it would take the newline from the end of the file.
fn whole_lines<B: BufferTrait>(buf: &Buffer<B>) -> Option<(usize, usize)> {
    let (begv, zv) = (buf.begv(), buf.zv());
    let (top, column) = buf.text.cursor_1d_to_2d(begv);
    let top = if column > 0 { top + 1 } else { top };
    let (bottom, column) = buf.text.cursor_1d_to_2d(zv);
    let (_, end) = line_bounds(&buf.text, bottom);
    let bottom = if end > zv || (column == 0 && zv > begv) {
        bottom.checked_sub(1)?
    } else {
        bottom
    };
    (top <= bottom).then_some((top, bottom))
}

/// Why a move of lines did not happen, as the echo area says it.
const NOTHING_TO_MOVE: &str = "No whole line here to move";
const NOTHING_ABOVE: &str = "No line above to move past";
const NOTHING_BELOW: &str = "No line below to move past";

/// Moves point's line, or the lines the region touches, COUNT lines down,
/// or up for a negative COUNT, as far as there are lines; keeps point and
/// the region on the lines moved, and answers whether the buffer changed.
fn move_lines<B: BufferTrait>(ctx: &EditorState<B>, count: isize) -> ELispExp<B> {
    if count == 0 {
        return ELispExp::nil();
    }
    let up = count < 0;
    let outcome = ctx.with_current_buffer_mut(|buf| {
        let point = buf.text.cursor_pos_1d();
        let region = region_bounds(buf.mark, point, buf.text.len());
        let (first, last) = match region {
            Some((from, to)) => touched_lines(&buf.text, from, to),
            None => {
                let line = buf.text.cursor_pos().0;
                (line, line)
            }
        };
        let Some((top, bottom)) =
            whole_lines(buf).filter(|(top, bottom)| first >= *top && last <= *bottom)
        else {
            return Err(NOTHING_TO_MOVE);
        };
        let room = if up { first - top } else { bottom - last };
        let steps = count.unsigned_abs().min(room);
        if steps == 0 {
            return Err(if up { NOTHING_ABOVE } else { NOTHING_BELOW });
        }
        // The lines moved and those they move past trade places; the
        // newlines between the lines stay where they are, so that a last
        // line with none keeps having none.
        let block = buf.text.get_lines(first, last + 1).join("\n");
        let (span_first, span_last, others) = if up {
            let others = buf.text.get_lines(first - steps, first).join("\n");
            (first - steps, last, others)
        } else {
            let others = buf.text.get_lines(last + 1, last + 1 + steps).join("\n");
            (first, last + steps, others)
        };
        let (start, _) = line_bounds(&buf.text, span_first);
        let (_, end) = line_bounds(&buf.text, span_last);
        let shift = others.chars().count() + 1;
        let text = if up {
            format!("{block}\n{others}")
        } else {
            format!("{others}\n{block}")
        };
        // Point and the mark are on the lines moved, or at the start of the
        // line after them, where a region over whole lines ends: either way
        // they go as far as the lines do. Past the end of the buffer, where
        // the lines moved are the last and have no newline, is its end.
        let follow = |at: usize| if up { at - shift } else { at + shift };
        let same = buf.text.slice(start, end) == text;
        let mark = buf.mark;
        let changed = replace_span(buf, start, end, &text, follow(point));
        // The edit ended the region; it is put back over the lines it was
        // on, so that the key can be pressed again. Not as one of Shift's,
        // which the first move without Shift would end.
        if (changed || same)
            && region.is_some()
            && let Some(mark) = mark
        {
            buf.mark = Some(Mark {
                at: follow(mark.at).min(buf.text.len()),
                active: true,
                shift: false,
                ..mark
            });
        }
        Ok(changed)
    });
    match outcome {
        Ok(changed) => ELispExp::boolean(changed),
        Err(why) => {
            ctx.set_echo_message(why);
            ELispExp::nil()
        }
    }
}

pub const MOVE_LINE_UP_DOC: &str = "(move-line-up &optional N): Move this line up past the N \
         lines above it, 1 by default, point going with it; with a region, move every line the \
         region touches and keep the region on them. A negative N moves down. With fewer lines \
         above, move past those there are; with none, say so. Return t if the buffer changed.";

primitive!(move_line_up, args, _env, ctx, {
    let count = movement_count(args)?;
    Ok(move_lines(ctx, count.saturating_neg()))
});

pub const MOVE_LINE_DOWN_DOC: &str = "(move-line-down &optional N): Move this line down past the \
         N lines below it, 1 by default, point going with it; with a region, move every line the \
         region touches and keep the region on them. A negative N moves up. With fewer lines \
         below, move past those there are; with none, say so. Return t if the buffer changed.";

primitive!(move_line_down, args, _env, ctx, {
    let count = movement_count(args)?;
    Ok(move_lines(ctx, count))
});

// ---------------------------------------------------------------------------
// Aligning
// ---------------------------------------------------------------------------

/// Returns the edits that align LINES, the first of which starts at offset
/// START of the buffer: the text group GROUP of PATTERN takes on each line
/// replaced by the spaces that bring what follows it to one column, SPACING
/// past the furthest the group starts at. With REPEAT, every match of a line
/// is a column of its own: the first matches are aligned, then the second,
/// each measured on the lines as the ones before left them.
///
/// The matches are found on the lines as they are: aligning changes only the
/// text of the groups, which comes before what the next match is looked for
/// in.
fn alignment<F: Fn(char) -> usize>(
    lines: &[String],
    start: usize,
    pattern: &regex::Regex,
    group: usize,
    spacing: usize,
    repeat: bool,
    measure: &Measure<F>,
) -> Vec<Edit> {
    // Each line's groups, in bytes of the line.
    let groups: Vec<Vec<(usize, usize)>> = lines
        .iter()
        .map(|line| {
            let found = pattern
                .captures_iter(line)
                .filter_map(|captures| captures.get(group))
                .map(|span| (span.start(), span.end()));
            if repeat {
                found.collect()
            } else {
                found.take(1).collect()
            }
        })
        .collect();
    let mut starts = Vec::with_capacity(lines.len());
    let mut at = start;
    for line in lines {
        starts.push(at);
        at += line.chars().count() + 1;
    }
    // Each line as aligned so far, and how many bytes its earlier columns
    // have added to it.
    let mut aligned: Vec<String> = lines.to_vec();
    let mut grown = vec![0isize; lines.len()];
    let mut edits = Vec::new();
    let columns = groups.iter().map(Vec::len).max().unwrap_or(0);
    for column in 0..columns {
        let here: Vec<(usize, usize, usize, usize)> = groups
            .iter()
            .enumerate()
            .filter_map(|(line, spans)| {
                let &(from, to) = spans.get(column)?;
                let shifted = from.saturating_add_signed(grown[line]);
                let reached = measure.column_after(&aligned[line][..shifted], 0);
                Some((line, from, to, reached))
            })
            .collect();
        let Some(furthest) = here.iter().map(|&(_, _, _, reached)| reached).max() else {
            continue;
        };
        let goal = furthest + spacing;
        for (line, from, to, reached) in here {
            let blanks = " ".repeat(goal - reached);
            let shifted = from.saturating_add_signed(grown[line]);
            let ends = to.saturating_add_signed(grown[line]);
            aligned[line].replace_range(shifted..ends, &blanks);
            grown[line] += blanks.len() as isize - (to - from) as isize;
            let original = &lines[line];
            if original[from..to] == blanks {
                continue;
            }
            let group_start = starts[line] + original[..from].chars().count();
            let group_end = group_start + original[from..to].chars().count();
            if group_start < group_end {
                edits.push(Edit::Delete {
                    from: group_start,
                    to: group_end,
                });
            }
            // At the group's end, as `replace-regions' inserts: point there
            // stays before what follows, and point inside goes to the start.
            if !blanks.is_empty() {
                edits.push(Edit::Insert {
                    at: group_end,
                    text: blanks,
                });
            }
        }
    }
    // Made column by column, and wanted in the order of the text. Stable: a
    // group that starts where the one before it ended has its deletion there
    // after that one's insertion, as they were made.
    edits.sort_by_key(|edit| match edit {
        Edit::Delete { from, .. } => *from,
        Edit::Insert { at, .. } => *at,
    });
    edits
}

/// Returns `(invalid-regexp WHY)`, what a pattern that does not compile
/// signals.
fn invalid_regexp<B: BufferTrait>(why: String) -> EvalError<EditorState<B>> {
    EvalError::Signal {
        symbol: ELispExp::symbol("invalid-regexp".into()),
        data: ELispExp::proper_list(vec![ELispExp::string(why)]),
    }
}

pub const ALIGN_REGEXP_DOC: &str = "(align-regexp START END REGEXP &optional GROUP SPACING \
         REPEAT): Align the lines from START to END on REGEXP: on each line it matches, the \
         text its group GROUP took becomes the spaces that put what follows at one column, \
         SPACING columns, 1 by default, past the furthest the group starts. Without GROUP, the \
         group is the blanks before the match. With REPEAT, align every match on a line, the \
         first ones together, then the second, and so on. Return t if the buffer changed.\n\n\
         Example:\n\
         (align-regexp (point-min) (point-max) \"=\")";

primitive!(align_regexp, args, env, ctx, {
    if !(3..=6).contains(&args.len()) {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 3,
            got: args.len(),
        });
    }
    let (from, to) = (position(args.first())?, position(args.get(1))?);
    let regexp = args::text(args.get(2))?;
    let group = match args.get(3) {
        None => None,
        Some(exp) if exp.is_nil() => None,
        Some(ELispExp::Number(n)) if n.is_finite() && *n >= 1.0 && n.fract() == 0.0 => {
            Some(*n as usize)
        }
        Some(other) => {
            return Err(EvalError::WrongArgumentType {
                expected: "a group number, from 1".into(),
                got: other.clone(),
            });
        }
    };
    let spacing = match args.get(4) {
        None => 1,
        Some(exp) if exp.is_nil() => 1,
        Some(ELispExp::Number(n)) if *n >= 0.0 => args::width(*n)?,
        Some(other) => {
            return Err(EvalError::WrongArgumentType {
                expected: "a non-negative Number".into(),
                got: other.clone(),
            });
        }
    };
    let repeat = args.get(5).is_some_and(|exp| exp.is_truthy());
    if regexp.is_empty() {
        ctx.set_echo_message("No regexp to align on");
        return Ok(ELispExp::nil());
    }
    // Compiled alone first, so that a mistake is reported in what was
    // written rather than in the pattern built around it.
    crate::text::search::compiled(&regexp).map_err(invalid_regexp)?;
    let (source, group) = match group {
        Some(group) => (regexp, group),
        None => (format!("([ \\t]*)(?:{regexp})"), 1),
    };
    let pattern = crate::text::search::compiled(&source).map_err(invalid_regexp)?;
    if group >= pattern.captures_len() {
        return Err(args::out_of_range(&[args[2].clone(), args[3].clone()]));
    }
    let mode = ctx.with_current_buffer(|buf| buf.current_mode.clone());
    let measure = Measure {
        width: 0,
        tab: crate::editor::tab_widths(&env, [mode.clone()]).of(&mode),
        cells: crate::ui::width::char_cells,
    };
    let outcome = ctx.with_current_buffer_mut(|buf| {
        let (first, last) = touched_lines(&buf.text, from, to);
        let (start, _) = line_bounds(&buf.text, first);
        let lines = buf.text.get_lines(first, last + 1);
        let edits = alignment(&lines, start, &pattern, group, spacing, repeat, &measure);
        let span = edits.first().zip(edits.last()).map(|(low, high)| {
            let low = match low {
                Edit::Delete { from, .. } => *from,
                Edit::Insert { at, .. } => *at,
            };
            let high = match high {
                Edit::Delete { to, .. } => *to,
                Edit::Insert { at, .. } => *at,
            };
            (low, high)
        });
        // Asked of all of them before any is made: the doors would refuse
        // only those outside, and leave the rest aligned.
        match span {
            None => Ok(false),
            Some((low, high)) if !buf.accessible(low, high) => Err(Refusal::Restricted),
            Some(_) => Ok(apply(buf, &edits)),
        }
    });
    match outcome {
        Ok(changed) => Ok(ELispExp::boolean(changed)),
        Err(why) => {
            ctx.set_echo_message(why.message());
            Ok(ELispExp::nil())
        }
    }
});

/// Registers the commands over whole lines.
///
/// Called by [`super::install_primitives`].
pub(super) fn install<B: BufferTrait>(into: &Registry<B>) {
    into.command("sort-lines", sort_lines, &["P", "r"], SORT_LINES_DOC);
    into.command("move-line-up", move_line_up, &["p"], MOVE_LINE_UP_DOC);
    into.command("move-line-down", move_line_down, &["p"], MOVE_LINE_DOWN_DOC);
    into.command(
        "align-regexp",
        align_regexp,
        &["r", "sAlign regexp: "],
        ALIGN_REGEXP_DOC,
    );
}
