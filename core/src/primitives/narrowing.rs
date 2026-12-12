//! Narrowing: making a part of the buffer the only one that can be seen,
//! moved through and changed, and making the whole of it accessible again.
//! The state is the buffer's: see [`crate::buffer::restriction`].
//!
//! Design: `doc/architettura-editor.typ, <restrizione>`.
use super::folds::{Block, Lines, Method, block_lines, tab_width};
use super::*;
use crate::text::search::{Part, Pattern};
use std::cmp::Reverse;
use std::collections::HashMap;

/// The name of the mode's property, and of the variable, holding the regexp
/// a page ends at: the line a Control-L starts, unless it says otherwise.
pub(crate) const PAGE_DELIMITER: &str = "page-delimiter";

/// What a page ends at when nothing says otherwise: Emacs' own.
pub(crate) const DEFAULT_PAGE_DELIMITER: &str = "^\x0c";

/// The mode's properties `narrow-to-defun' reads: how its blocks are found,
/// as folding finds them, and the regexp the first line of a definition
/// matches at its start.
const FOLD_METHOD: &str = "fold-method";
const DEFUN_START: &str = "defun-start";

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

/// Returns the definition `narrow-to-defun' narrows to from LINE, of the
/// blocks of LINES: the innermost of those around LINE whose first line
/// STARTS matches at its start, or the outermost around it when there is
/// no STARTS; else the next one, else the one before.
fn defun(
    lines: &Lines,
    blocks: &[Block],
    line: usize,
    starts: Option<&regex::Regex>,
) -> Option<Group> {
    let mut by_head: HashMap<usize, Vec<usize>> = HashMap::new();
    let mut by_last: HashMap<usize, Vec<usize>> = HashMap::new();
    for (at, block) in blocks.iter().enumerate() {
        by_head.entry(block.head).or_default().push(at);
        by_last.entry(block.last).or_default().push(at);
    }
    let opens = |group: &Group| {
        starts.is_none_or(|starts| {
            starts
                .find(lines.text(group.head))
                .is_some_and(|found| found.start() == 0)
        })
    };
    let groups: Vec<Group> = blocks
        .iter()
        .map(|block| grown(blocks, &by_head, &by_last, block))
        .filter(opens)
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
}

pub const NARROW_TO_DEFUN_DOC: &str = "(narrow-to-defun): Narrow the current buffer to the \
         definition point is in, whole lines from its first to its last: the function, the \
         section of a document. Between two, the next one; after the last, the last. A \
         definition is a block as folding finds them, by the major mode's `fold-method' \
         property: brackets, the indentation or the headings. When the mode has a \
         `defun-start' property, a regexp, it is the innermost block whose first line that \
         matches at its start, a function and not the if inside it; without one, the outermost, as \
         a form at the top of a Lisp file. A block whose closer starts a line another block \
         opens on goes with it, so `} else {' and a signature over several lines are taken \
         whole. The buffer is widened first, as for `narrow-to-region'. Return nil.\n\n\
         Example:\n\
         (put 'my-mode 'defun-start \"\\\\s*(def|class)\\\\b\")";

primitive!(narrow_to_defun, args, env, ctx, {
    exact_arity(args, 0)?;
    let mode = ctx.with_current_buffer(|buf| buf.current_mode.clone());
    let method = Method::of(env.get_property(&mode, FOLD_METHOD).as_ref())?;
    let starts = match env.get_property(&mode, DEFUN_START) {
        Some(ELispExp::String(source)) => {
            Some(crate::text::search::compiled(&source).map_err(EvalError::RuntimeMessage)?)
        }
        _ => None,
    };
    // Read before the buffer is: the table and the width are the mode's.
    let table = ctx.current_syntax_table();
    let tab_width = tab_width(&env, &mode);
    let narrowed = ctx.with_current_buffer_mut(|buf| {
        let lines = Lines::of(&buf.text, 0, buf.text.len());
        let blocks = block_lines(buf, &lines, &method, &table, tab_width);
        let line = buf.text.cursor_1d_to_2d(buf.text.cursor_pos_1d()).0;
        let group = defun(&lines, &blocks, line, starts.as_deref())?;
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

primitive!(narrow_to_page, args, env, ctx, {
    if args.len() > 1 {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 1,
            got: args.len(),
        });
    }
    let arg = args::raw_prefix_argument(args)?.map_or(0, |arg| arg.count());
    let mode = ctx.with_current_buffer(|buf| buf.current_mode.clone());
    let source = env
        .get_property(&mode, PAGE_DELIMITER)
        .or_else(|| env.get_variable(PAGE_DELIMITER))
        .and_then(|value| match value {
            ELispExp::String(source) => Some(source.to_string()),
            _ => None,
        })
        .unwrap_or_else(|| DEFAULT_PAGE_DELIMITER.into());
    let pattern = Pattern::new(&source, true, false).map_err(EvalError::RuntimeMessage)?;
    ctx.with_current_buffer_mut(|buf| {
        let part = Part::of(&buf.text, 0, buf.text.len());
        let delimiters: Vec<(usize, usize)> = pattern
            .scan_part(&part, usize::MAX)
            .found
            .into_iter()
            .map(|found| (found.start, found.end))
            .collect();
        let point = buf.text.cursor_pos_1d();
        let here = delimiters.iter().filter(|&&(_, end)| end <= point).count();
        let page = (here as i64 + arg as i64).clamp(0, delimiters.len() as i64) as usize;
        let (start, end) = page_bounds(&buf.text, &delimiters, page);
        buf.narrow(start, end);
    });
    Ok(ELispExp::nil())
});

pub(super) fn install<B: BufferTrait>(into: &Registry<B>) {
    into.command(
        "narrow-to-region",
        narrow_to_region,
        &["r"],
        NARROW_TO_REGION_DOC,
    );
    into.command("narrow-to-defun", narrow_to_defun, &[], NARROW_TO_DEFUN_DOC);
    into.command("narrow-to-page", narrow_to_page, &["P"], NARROW_TO_PAGE_DOC);
    into.command("widen", widen, &[], WIDEN_DOC);
    into.function(
        "buffer-narrowed-p",
        buffer_narrowed_p,
        BUFFER_NARROWED_P_DOC,
    );
}
