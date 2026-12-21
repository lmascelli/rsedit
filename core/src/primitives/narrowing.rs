//! Narrowing: making a part of the buffer the only one that can be seen,
//! moved through and changed, and making the whole of it accessible again.
//! The state is the buffer's: see [`crate::buffer::restriction`].
//!
//! Design: `doc/architettura-editor.typ, <restrizione>`.
use super::folds::{Block, Lines, Method, block_lines, indentation, tab_width};
use super::*;
use crate::jobs::prescan::scan_resume_catching_up;
use crate::text::search::{Part, Pattern};
use std::cmp::Reverse;
use std::collections::HashMap;
use std::sync::Arc;

/// The name of the mode's property, and of the variable, holding the regexp
/// a page ends at: the line a Control-L starts, unless it says otherwise.
pub(crate) const PAGE_DELIMITER: &str = "page-delimiter";

/// What a page ends at when nothing says otherwise: Emacs' own.
pub(crate) const DEFAULT_PAGE_DELIMITER: &str = "^\x0c";

/// The mode's properties `narrow-to-defun' reads: how its blocks are found,
/// as folding finds them, and the regexps that the first line of a
/// definition, the lines above it that belong to it, and the line that
/// closes it match at their start.
const FOLD_METHOD: &str = "fold-method";
const DEFUN_START: &str = "defun-start";
const DEFUN_PREFIX: &str = "defun-prefix";
const DEFUN_END: &str = "defun-end";

/// The variable that says whether `narrow-to-defun' takes the comments right
/// above a definition with it, when it is given no argument.
pub(crate) const NARROW_TO_DEFUN_INCLUDE_COMMENTS: &str = "narrow-to-defun-include-comments";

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

const SET_BUFFER_EDITABLE_RANGES_DOC: &str = "(set-buffer-editable-ranges RANGES): Allow text \
    changes only within the given ((START END) ...) in the current buffer. Positions are character \
    offsets. Give ordered, non-overlapping fields separated by at least one protected character. \
    Insertions at either edge belong to the field. An empty field can be refilled. Pass nil to \
    clear the restriction. Does not override narrowing or read-only mode. Return nil.";

primitive!(set_buffer_editable_ranges, args, _env, ctx, {
    exact_arity(args, 1)?;
    let (items, tail) = args[0].split_list();
    if !tail.is_nil() {
        return Err(args::out_of_range(args));
    }
    ctx.consume_fuel(u32::try_from(items.len()).unwrap_or(u32::MAX))?;
    let mut fields = Vec::with_capacity(items.len());
    let mut previous = None;
    for item in items {
        let (pair, tail) = item.split_list();
        let [ELispExp::Number(start), ELispExp::Number(end)] = pair.as_slice() else {
            return Err(args::out_of_range(args));
        };
        if !tail.is_nil()
            || start.fract() != 0.0
            || end.fract() != 0.0
            || *start < 0.0
            || start > end
            || previous.is_some_and(|last| last >= *start)
        {
            return Err(args::out_of_range(args));
        }
        previous = Some(*end);
        fields.push(*start as usize..*end as usize);
    }
    ctx.with_current_buffer_mut(|buf| {
        if fields
            .last()
            .is_some_and(|field| field.end > buf.text.len())
        {
            return Err(args::out_of_range(args));
        }
        buf.editable.0 = fields;
        Ok(ELispExp::nil())
    })
});

const BUFFER_EDITABLE_RANGES_DOC: &str = "(buffer-editable-ranges): Return the current positions \
    of fields set by set-buffer-editable-ranges, or nil if no such constraint is active.";

primitive!(buffer_editable_ranges, args, _env, ctx, {
    exact_arity(args, 0)?;
    let ranges = ctx.with_current_buffer(|buf| buf.editable.0.clone());
    ctx.consume_fuel(u32::try_from(ranges.len()).unwrap_or(u32::MAX))?;
    Ok(ELispExp::proper_list(
        ranges
            .into_iter()
            .map(|r| {
                ELispExp::proper_list(vec![
                    ELispExp::number(r.start as f64),
                    ELispExp::number(r.end as f64),
                ])
            })
            .collect(),
    ))
});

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

/// A block, with the blocks it shares a line with before and after it: a
/// signature over several lines and the body after it, `if` and its `} else
/// {`. The lines are counted from 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Group {
    start: usize,
    end: usize,
    head: usize,
    last: usize,
}

/// Returns BLOCK grown by the blocks of BLOCKS that end on the line it starts,
/// before it, and that start on the line it ends, after it, until none
/// does.
fn grown(
    blocks: &[Block],
    by_head: &HashMap<usize, Vec<usize>>,
    by_last: &HashMap<usize, Vec<usize>>,
    block: &Block,
) -> Group {
    let mut group = Group {
        start: block.start,
        end: block.end,
        head: block.head,
        last: block.last,
    };
    loop {
        let before = by_last
            .get(&group.head)
            .into_iter()
            .flatten()
            .map(|&at| &blocks[at])
            .filter(|other| other.end <= group.start && other.head < group.head)
            .min_by_key(|other| other.head);
        let after = by_head
            .get(&group.last)
            .into_iter()
            .flatten()
            .map(|&at| &blocks[at])
            .filter(|other| other.start >= group.end && other.last > group.last)
            .max_by_key(|other| other.last);
        if before.is_none() && after.is_none() {
            return group;
        }
        if let Some(other) = before {
            (group.start, group.head) = (other.start, other.head);
        }
        if let Some(other) = after {
            (group.end, group.last) = (other.end, other.last);
        }
    }
}

/// What a mode says a definition is, besides its blocks: the regexps that
/// its first line, the lines above it that belong to it, and the line that
/// closes it when it is indented, each match at their start.
#[derive(Default)]
struct Shape {
    /// `defun-start': `fn', `def'.
    starts: Option<Arc<regex::Regex>>,
    /// `defun-prefix': an attribute, a decorator.
    prefix: Option<Arc<regex::Regex>>,
    /// `defun-end': MATLAB's `end'.
    ends: Option<Arc<regex::Regex>>,
}

/// Returns whether PATTERN, when there is one, matches TEXT at its start.
fn starts_with(pattern: Option<&regex::Regex>, text: &str) -> bool {
    pattern.is_some_and(|pattern| pattern.find(text).is_some_and(|found| found.start() == 0))
}

/// Returns whether LINE has nothing but blanks.
fn blank(line: &str) -> bool {
    line.trim().is_empty()
}

/// Returns LAST, the last line of a block from HEAD, or the line after it
/// that closes the block: the first with text on it, when ENDS matches it at
/// its start and it is indented as deep as HEAD, as MATLAB's `end' is under
/// its `function'.
fn closed_by(
    lines: &Lines,
    head: usize,
    last: usize,
    ends: &regex::Regex,
    tab_width: usize,
) -> usize {
    let depth = |line: usize| indentation(lines.text(line), tab_width);
    match (last + 1..lines.after_last()).find(|&line| !blank(lines.text(line))) {
        Some(line) if depth(line) == depth(head) && starts_with(Some(ends), lines.text(line)) => {
            line
        }
        _ => last,
    }
}

/// Returns the definition `narrow-to-defun' narrows to from LINE, of the
/// blocks of LINES: the innermost of those around LINE whose first line the
/// shape's start matches, or the outermost around it when it has none; else
/// the next one, else the one before. ABOVE gives the line a definition
/// starting on a line really starts on, the lines above it that belong to
/// it included: a definition is around LINE when those are.
fn defun(
    lines: &Lines,
    blocks: &[Block],
    line: usize,
    shape: &Shape,
    tab_width: usize,
    above: impl Fn(usize) -> usize,
) -> Option<Group> {
    let mut by_head: HashMap<usize, Vec<usize>> = HashMap::new();
    let mut by_last: HashMap<usize, Vec<usize>> = HashMap::new();
    for (at, block) in blocks.iter().enumerate() {
        by_head.entry(block.head).or_default().push(at);
        by_last.entry(block.last).or_default().push(at);
    }
    let starts = shape.starts.as_deref();
    // Only those that start below LINE, with nothing but text between, can
    // reach it with the lines above them.
    let reach = (line..lines.after_last())
        .find(|&line| blank(lines.text(line)))
        .unwrap_or(lines.after_last());
    let groups: Vec<Group> = blocks
        .iter()
        .map(|block| grown(blocks, &by_head, &by_last, block))
        .filter(|group| starts.is_none() || starts_with(starts, lines.text(group.head)))
        .map(|mut group| {
            if let Some(ends) = shape.ends.as_deref() {
                group.last = closed_by(lines, group.head, group.last, ends, tab_width);
            }
            if group.head > line && group.head <= reach {
                let first = above(group.head);
                if first <= line {
                    group.head = first;
                }
            }
            group
        })
        .collect();
    let around = groups
        .iter()
        .filter(|group| group.head <= line && line <= group.last);
    let found = match starts {
        // Of those that start on one line, the outermost: the body, not
        // the list of parameters, nor a block that opens after it.
        Some(_) => around.max_by_key(|group| (group.head, group.last)),
        None => around.min_by_key(|group| (group.head, Reverse(group.last))),
    };
    found
        .or_else(|| {
            groups
                .iter()
                .filter(|group| group.head > line)
                .min_by_key(|group| (group.head, Reverse(group.last)))
        })
        .or_else(|| {
            groups
                .iter()
                .filter(|group| group.last < line)
                .max_by_key(|group| (group.last, Reverse(group.head)))
        })
        .copied()
        .map(|mut group| {
            group.head = above(group.head);
            group
        })
}

/// Returns whether LINE of BUF, one of LINES, is a comment and nothing
/// else: one that starts with an opener of TABLE, or that a comment begun
/// above runs through, as the inside of a block comment does.
fn comment_line<B: BufferTrait>(
    buf: &crate::buffer::Buffer<B>,
    lines: &Lines,
    table: &crate::modes::SyntaxTable,
    line: usize,
) -> bool {
    let text = lines.text(line);
    let indent = text.chars().take_while(|c| c.is_whitespace()).count();
    let at = lines.start(line) + indent;
    let context = crate::modes::sexp::context_at(
        &buf.text,
        table,
        scan_resume_catching_up(buf, at, table).as_ref(),
        at,
    );
    if context.string_start.is_some() {
        return false;
    }
    if context.comment_start.is_some() {
        return true;
    }
    let rest: String = text.chars().skip(indent).collect();
    table.comments().iter().any(|style| match style {
        crate::modes::CommentStyle::Line { opener } => rest.starts_with(opener.as_str()),
        crate::modes::CommentStyle::Block { opener, .. } => rest.starts_with(opener.as_str()),
    })
}

/// Returns HEAD, the first line of a definition, moved up over the lines
/// right above it that belong to it: those PREFIX matches at their start,
/// attributes and decorators, with the lines of a list one of them opens,
/// and with COMMENTS the comments. A blank line stops it.
fn with_lines_above<B: BufferTrait>(
    buf: &crate::buffer::Buffer<B>,
    lines: &Lines,
    blocks: &[Block],
    table: &crate::modes::SyntaxTable,
    prefix: Option<&regex::Regex>,
    comments: bool,
    head: usize,
) -> usize {
    let mut head = head;
    while head > 0 && !blank(lines.text(head - 1)) {
        let line = head - 1;
        // An attribute over several lines: a list that closes on the line
        // above, opened on a line PREFIX matches.
        let list = blocks
            .iter()
            .filter(|block| block.last == line && block.head < line)
            .filter(|block| starts_with(prefix, lines.text(block.head)))
            .map(|block| block.head)
            .min();
        head = match list {
            Some(first) => first,
            None if starts_with(prefix, lines.text(line)) => line,
            None if comments && comment_line(buf, lines, table, line) => line,
            None => break,
        };
    }
    head
}

pub const NARROW_TO_DEFUN_DOC: &str = "(narrow-to-defun &optional INCLUDE-COMMENTS): Narrow the \
         current buffer to the definition point is in, whole lines: the function, the section \
         of a document; between two, the next one; after the last, the last. A definition is a \
         block as folding finds them, by the mode's `fold-method': with a `defun-start' regexp, \
         the innermost whose first line it matches, without one the outermost. The lines above \
         it that `defun-prefix' matches go with it, attributes and decorators, and the comments \
         above it with INCLUDE-COMMENTS, or else when `narrow-to-defun-include-comments' is \
         set; so does the line after it that `defun-end' matches, MATLAB's end. The buffer is \
         widened first. Return nil. The `narrowing' page says more.\n\n\
         Example:\n\
         (put 'my-mode 'defun-start \"\\\\s*(def|class)\\\\b\")";

/// Returns the regexp the property NAME of MODE holds, compiled, or `None`
/// when it holds no string.
fn mode_regexp<B: BufferTrait>(
    env: &Env<EditorState<B>>,
    mode: &str,
    name: &str,
) -> Result<Option<Arc<regex::Regex>>, EvalError<EditorState<B>>> {
    match env.get_property(mode, name) {
        Some(ELispExp::String(source)) => crate::text::search::compiled(&source)
            .map(Some)
            .map_err(EvalError::RuntimeMessage),
        _ => Ok(None),
    }
}

primitive!(narrow_to_defun, args, env, ctx, {
    if args.len() > 1 {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 1,
            got: args.len(),
        });
    }
    let comments = match args.first() {
        Some(value) => value.is_truthy(),
        None => env
            .get_variable(NARROW_TO_DEFUN_INCLUDE_COMMENTS)
            .is_some_and(|value| value.is_truthy()),
    };
    let mode = ctx.with_current_buffer(|buf| buf.current_mode.clone());
    let method = Method::of(env.get_property(&mode, FOLD_METHOD).as_ref())?;
    let shape = Shape {
        starts: mode_regexp(&env, &mode, DEFUN_START)?,
        prefix: mode_regexp(&env, &mode, DEFUN_PREFIX)?,
        ends: mode_regexp(&env, &mode, DEFUN_END)?,
    };
    // Read before the buffer is: the table and the width are the mode's.
    let table = ctx.current_syntax_table();
    let tab_width = tab_width(&env, &mode);
    let narrowed = ctx.with_current_buffer_mut(|buf| {
        let lines = Lines::of(&buf.text, 0, buf.text.len());
        let blocks = block_lines(buf, &lines, &method, &table, tab_width);
        let line = buf.text.cursor_1d_to_2d(buf.text.cursor_pos_1d()).0;
        let found = {
            let buf = &*buf;
            let above = |head: usize| {
                with_lines_above(
                    buf,
                    &lines,
                    &blocks,
                    &table,
                    shape.prefix.as_deref(),
                    comments,
                    head,
                )
            };
            defun(&lines, &blocks, line, &shape, tab_width, above)
        };
        let group = found?;
        let start = lines.start(group.head);
        let end = buf.text.cursor_2d_to_1d(group.last + 1, 0);
        buf.narrow(start, end);
        Some(())
    });
    match narrowed {
        Some(()) => Ok(ELispExp::nil()),
        None => Err(EvalError::RuntimeMessage("No definition here".into())),
    }
});

/// Returns the bounds of page PAGE of TEXT, counted from 0, whose pages end
/// at the matches DELIMITERS of the page delimiter: from after the one
/// before, and the newline it ends a line with, to the start of the next.
fn page_bounds<B: BufferTrait>(
    text: &B,
    delimiters: &[(usize, usize)],
    page: usize,
) -> (usize, usize) {
    let mut start = match page {
        0 => 0,
        _ => delimiters[page - 1].1,
    };
    let end = delimiters.get(page).map_or(text.len(), |&(start, _)| start);
    let (line, column) = text.cursor_1d_to_2d(start);
    if start > 0 && column == super::movement::line_length(text, line) {
        start = text.cursor_2d_to_1d(line + 1, 0);
    }
    (start.min(end), end)
}

pub const NARROW_TO_PAGE_DOC: &str = "(narrow-to-page &optional ARG): Narrow the current \
         buffer to the page point is on: the text between two lines that start with a \
         Control-L, as `page-delimiter' says, the delimiters left out. With ARG, the page ARG \
         pages after it, or before it when ARG is negative; interactively, the prefix \
         argument. The buffer is widened first, as for `narrow-to-region'. Return nil.\n\n\
         Example:\n\
         (narrow-to-page 1)";

/// Returns the regexp a page of the current buffer ends at, compiled: the
/// mode's `page-delimiter' property, or the variable, or Emacs' own.
fn page_pattern<B: BufferTrait>(
    env: &Env<EditorState<B>>,
    ctx: &EditorState<B>,
) -> Result<Pattern, EvalError<EditorState<B>>> {
    let mode = ctx.with_current_buffer(|buf| buf.current_mode.clone());
    let source = env
        .get_property(&mode, PAGE_DELIMITER)
        .or_else(|| env.get_variable(PAGE_DELIMITER))
        .and_then(|value| match value {
            ELispExp::String(source) => Some(source.to_string()),
            _ => None,
        })
        .unwrap_or_else(|| DEFAULT_PAGE_DELIMITER.into());
    Pattern::new(&source, true, false).map_err(EvalError::RuntimeMessage)
}

/// Returns where PATTERN matches in TEXT from FROM to TO, as (START . END).
fn delimiters<B: BufferTrait>(
    text: &B,
    pattern: &Pattern,
    from: usize,
    to: usize,
) -> Vec<(usize, usize)> {
    pattern
        .scan_part(&Part::of(text, from, to), usize::MAX)
        .found
        .into_iter()
        .map(|found| (found.start, found.end))
        .collect()
}

primitive!(narrow_to_page, args, env, ctx, {
    if args.len() > 1 {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 1,
            got: args.len(),
        });
    }
    let arg = args::raw_prefix_argument(args)?.map_or(0, |arg| arg.count());
    let pattern = page_pattern(&env, ctx)?;
    ctx.with_current_buffer_mut(|buf| {
        let delimiters = delimiters(&buf.text, &pattern, 0, buf.text.len());
        let point = buf.text.cursor_pos_1d();
        let here = delimiters.iter().filter(|&&(_, end)| end <= point).count();
        let page = (here as i64 + arg as i64).clamp(0, delimiters.len() as i64) as usize;
        let (start, end) = page_bounds(&buf.text, &delimiters, page);
        buf.narrow(start, end);
    });
    Ok(ELispExp::nil())
});

/// Returns where `forward-page' goes from POINT, COUNT pages forward, or
/// back when COUNT is negative, with DELIMITERS the matches of the page
/// delimiter between START and END: past the end of the next delimiter, or
/// to END; back to the end of the one before the page, or to START.
fn page_step<B: BufferTrait>(
    text: &B,
    delimiters: &[(usize, usize)],
    start: usize,
    end: usize,
    point: usize,
    count: isize,
) -> usize {
    let mut point = point;
    for _ in 0..count.max(0) {
        if point >= end {
            break;
        }
        // From past the start of a line, so that a delimiter that matches
        // there is not found again without moving.
        let from = if text.cursor_1d_to_2d(point).1 == 0 {
            point + 1
        } else {
            point
        };
        point = delimiters
            .iter()
            .find(|&&(at, _)| at >= from)
            .map_or(end, |&(_, after)| after);
    }
    for _ in 0..count.min(0).unsigned_abs() {
        if point <= start {
            break;
        }
        // Back over the delimiter the page starts after, when point is
        // right after it, and then over one character more.
        let before = |point: usize| delimiters.iter().rev().find(|&&(_, after)| after <= point);
        if let Some(&(at, after)) = before(point)
            && after == point
        {
            point = at;
        }
        point = point.saturating_sub(1).max(start);
        point = before(point).map_or(start, |&(_, after)| after);
    }
    point
}

/// Moves point COUNT pages in the current buffer, within the part it is
/// narrowed to: what `forward-page' and `backward-page' do, the second with
/// the count turned round.
fn move_pages<B: BufferTrait>(
    env: &Env<EditorState<B>>,
    ctx: &EditorState<B>,
    count: isize,
) -> Result<ELispExp<B>, EvalError<EditorState<B>>> {
    let pattern = page_pattern(env, ctx)?;
    ctx.with_current_buffer_mut(|buf| {
        let (begv, zv) = (buf.begv(), buf.zv());
        let delimiters = delimiters(&buf.text, &pattern, begv, zv);
        let point = page_step(
            &buf.text,
            &delimiters,
            begv,
            zv,
            buf.text.cursor_pos_1d(),
            count,
        );
        super::movement::goto_offset(&mut buf.text, point);
    });
    Ok(ELispExp::nil())
}

pub const FORWARD_PAGE_DOC: &str = "(forward-page &optional COUNT): Move point past the next \
         page delimiter, the line that starts with a Control-L as `page-delimiter' says, or to \
         the end of the buffer when there is none; COUNT times, or back when COUNT is negative, \
         as `backward-page'. Within the part a buffer is narrowed to. Return nil.\n\n\
         Example:\n\
         (forward-page 2)";

primitive!(forward_page, args, env, ctx, {
    let count = args::movement_count(args)?;
    move_pages(&env, ctx, count)
});

pub const BACKWARD_PAGE_DOC: &str = "(backward-page &optional COUNT): Move point to the start of \
         the page it is on, right after the delimiter before it, or to the start of the one \
         before when it is there already, or to the start of the buffer; COUNT times, or forward \
         when COUNT is negative, as `forward-page'. Return nil.";

primitive!(backward_page, args, env, ctx, {
    let count = args::movement_count(args)?;
    move_pages(&env, ctx, -count)
});

pub const MARK_PAGE_DOC: &str = "(mark-page &optional ARG): Make the page point is on the \
         region: point at its start, after the delimiter before it, and the mark after the \
         delimiter that ends it. With ARG, the page ARG pages after it, or before it when ARG is \
         negative; interactively, the prefix argument. Return nil.";

primitive!(mark_page, args, env, ctx, {
    if args.len() > 1 {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 1,
            got: args.len(),
        });
    }
    let arg = args::raw_prefix_argument(args)?.map_or(0, |arg| arg.count()) as isize;
    let pattern = page_pattern(&env, ctx)?;
    ctx.with_current_buffer_mut(|buf| {
        let (begv, zv) = (buf.begv(), buf.zv());
        let delimiters = delimiters(&buf.text, &pattern, begv, zv);
        let step = |point, count| page_step(&buf.text, &delimiters, begv, zv, point, count);
        let point = buf.text.cursor_pos_1d();
        // As Emacs: to the page asked for, then past its end and back.
        let point = match arg {
            0 => point,
            n if n > 0 => step(point, n),
            n => step(point, n - 1),
        };
        let end = step(point, 1);
        let start = step(end, -1);
        buf.mark = Some(crate::buffer::Mark::new(end));
        super::movement::goto_offset(&mut buf.text, start);
    });
    Ok(ELispExp::nil())
});

/// Returns how many lines there are from FROM to TO, as Emacs counts them:
/// the newlines between, and one more when TO is past FROM and not at the
/// start of a line.
fn count_lines<B: BufferTrait>(text: &B, from: usize, to: usize) -> usize {
    let (first, (last, column)) = (text.cursor_1d_to_2d(from).0, text.cursor_1d_to_2d(to));
    last - first + usize::from(to > from && column > 0)
}

pub const COUNT_LINES_PAGE_DOC: &str = "(count-lines-page): Say in the echo area how many lines \
         the page point is on has, and how many of them are before point and after it. Return \
         the message.";

primitive!(count_lines_page, args, env, ctx, {
    exact_arity(args, 0)?;
    let pattern = page_pattern(&env, ctx)?;
    let message = ctx.with_current_buffer(|buf| {
        let (begv, zv) = (buf.begv(), buf.zv());
        let delimiters = delimiters(&buf.text, &pattern, begv, zv);
        let point = buf.text.cursor_pos_1d();
        // Up to the start of the next delimiter's line, and from the end of
        // the one before.
        let next = page_step(&buf.text, &delimiters, begv, zv, point, 1);
        let end = match delimiters.iter().find(|&&(_, after)| after == next) {
            Some(&(at, _)) => buf.text.cursor_2d_to_1d(buf.text.cursor_1d_to_2d(at).0, 0),
            None => next,
        };
        let start = page_step(&buf.text, &delimiters, begv, zv, end, -1);
        let (total, before, after) = (
            count_lines(&buf.text, start, end),
            count_lines(&buf.text, start, point),
            count_lines(&buf.text, point, end),
        );
        let lines = if total == 1 { "line" } else { "lines" };
        format!("Page has {total} {lines} ({before} + {after})")
    });
    ctx.set_echo_message(&message);
    Ok(ELispExp::string(message))
});

pub(super) fn install<B: BufferTrait>(into: &Registry<B>) {
    into.function(
        "set-buffer-editable-ranges",
        set_buffer_editable_ranges,
        SET_BUFFER_EDITABLE_RANGES_DOC,
    );
    into.function(
        "buffer-editable-ranges",
        buffer_editable_ranges,
        BUFFER_EDITABLE_RANGES_DOC,
    );
    into.command(
        "narrow-to-region",
        narrow_to_region,
        &["r"],
        NARROW_TO_REGION_DOC,
    );
    into.command("narrow-to-defun", narrow_to_defun, &[], NARROW_TO_DEFUN_DOC);
    into.command("narrow-to-page", narrow_to_page, &["P"], NARROW_TO_PAGE_DOC);
    into.command("forward-page", forward_page, &["p"], FORWARD_PAGE_DOC);
    into.command("backward-page", backward_page, &["p"], BACKWARD_PAGE_DOC);
    into.command("mark-page", mark_page, &["P"], MARK_PAGE_DOC);
    into.command(
        "count-lines-page",
        count_lines_page,
        &[],
        COUNT_LINES_PAGE_DOC,
    );
    into.command("widen", widen, &[], WIDEN_DOC);
    into.function(
        "buffer-narrowed-p",
        buffer_narrowed_p,
        BUFFER_NARROWED_P_DOC,
    );
}
