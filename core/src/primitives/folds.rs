//! Folds from Lisp: spans of the buffer whose lines a window does not draw
//! while they are closed, and the blocks of a buffer a fold can be made of.
//! The table is [`crate::buffer::fold`]; which lines are drawn,
//! [`crate::ui::visibility`].
//!
//! Design: `doc/architettura-editor.typ, <fold>`.
use super::*;
use crate::buffer::fold::DEFAULT_PLACEHOLDER;
use crate::jobs::prescan::scan_resume_catching_up;
use crate::modes::{SyntaxTable, sexp};
use std::sync::Arc;

/// The category a fold made without one belongs to.
const DEFAULT_CATEGORY: &str = "fold";

/// Returns EXP as a buffer position, which must be a number not below 0.
fn position<B: BufferTrait>(exp: Option<&ELispExp<B>>) -> Result<usize, EvalError<EditorState<B>>> {
    match exp {
        Some(ELispExp::Number(n)) if n.is_finite() && *n >= 0.0 => Ok(*n as usize),
        other => Err(EvalError::WrongArgumentType {
            expected: "a non-negative Number".into(),
            got: other.cloned().unwrap_or_else(ELispExp::nil),
        }),
    }
}

/// Returns EXP as the handle of a fold.
fn handle<B: BufferTrait>(exp: Option<&ELispExp<B>>) -> Result<usize, EvalError<EditorState<B>>> {
    match exp {
        Some(ELispExp::Number(n)) if n.is_finite() && *n >= 0.0 => Ok(*n as usize),
        other => Err(EvalError::WrongArgumentType {
            expected: "a handle from `make-fold'".into(),
            got: other.cloned().unwrap_or_else(ELispExp::nil),
        }),
    }
}

/// Returns a list of the handles IDS.
fn handles<B: BufferTrait>(ids: impl IntoIterator<Item = usize>) -> ELispExp<B> {
    ELispExp::proper_list(
        ids.into_iter()
            .map(|id| ELispExp::number(id as f64))
            .collect(),
    )
}

pub const MAKE_FOLD_DOC: &str = "(make-fold START END &optional CATEGORY PLACEHOLDER): Fold the \
         text between START and END of the current buffer, closed, and return a handle to the \
         fold, or nil when both are on one line. A closed fold hides the lines after the one it \
         starts on, up to and including the one it ends on, and shows PLACEHOLDER, \"...\" \
         unless given, at the end of the line it starts on: made from the end of a block's first \
         line to the end of its last, it leaves the first line in sight. Its text stays in the \
         buffer, for the search and the edits. When it hides point, point goes to the end of \
         the line above. CATEGORY is a symbol naming whatever made it, `fold' unless given, for \
         `remove-folds'.\n\n\
         Example:\n\
         (make-fold (point) (+ (point) 200) 'my-folds \" [+]\")";

primitive!(make_fold, args, _env, ctx, {
    if args.len() < 2 || args.len() > 4 {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 2,
            got: args.len(),
        });
    }
    let start = position(args.first())?;
    let end = position(args.get(1))?;
    let category = args::optional_name(args.get(2), "Symbol naming a category")?
        .unwrap_or_else(|| DEFAULT_CATEGORY.to_string());
    let placeholder = match args.get(3) {
        None => DEFAULT_PLACEHOLDER.to_string(),
        Some(exp) if exp.is_nil() => DEFAULT_PLACEHOLDER.to_string(),
        Some(ELispExp::String(text)) => text.to_string(),
        Some(other) => {
            return Err(EvalError::WrongArgumentType {
                expected: "String".into(),
                got: other.clone(),
            });
        }
    };
    let made = ctx.with_current_buffer_mut(|buf| buf.add_fold(start, end, &placeholder, &category));
    Ok(match made {
        Some(id) => ELispExp::number(id as f64),
        None => ELispExp::nil(),
    })
});

pub const DELETE_FOLD_DOC: &str = "(delete-fold HANDLE): Remove the fold HANDLE names from the \
         current buffer, showing its lines again. Return t, or nil when there is none: a fold \
         goes by itself when all its text is deleted, and a handle is never used again.";

primitive!(delete_fold, args, _env, ctx, {
    exact_arity(args, 1)?;
    let id = handle(args.first())?;
    Ok(ELispExp::boolean(
        ctx.with_current_buffer_mut(|buf| buf.folds.remove(id)),
    ))
});

pub const REMOVE_FOLDS_DOC: &str = "(remove-folds &optional CATEGORY): Remove the folds of \
         CATEGORY from the current buffer, or all of them, and return how many went.\n\n\
         Example:\n\
         (remove-folds 'my-folds)";

primitive!(remove_folds, args, _env, ctx, {
    let category = args::optional_name(args.first(), "Symbol naming a category")?;
    let removed = ctx.with_current_buffer_mut(|buf| buf.folds.remove_category(category.as_deref()));
    Ok(ELispExp::number(removed as f64))
});

pub const FOLDS_AT_DOC: &str = "(folds-at POSITION): Return the handles of the folds of the \
         current buffer that cover POSITION, the outermost first, open or closed. A fold covers \
         both its ends: the end of the line it starts on is in it.\n\n\
         Example:\n\
         (folds-at (save-excursion (end-of-line) (point)))";

primitive!(folds_at, args, _env, ctx, {
    exact_arity(args, 1)?;
    let at = position(args.first())?;
    let found = ctx.with_current_buffer(|buf| {
        buf.folds
            .at(at)
            .into_iter()
            .map(|fold| fold.id)
            .collect::<Vec<_>>()
    });
    Ok(handles(found))
});

pub const FOLDS_IN_DOC: &str = "(folds-in START END &optional CATEGORY): Return the handles of \
         the folds of the current buffer that start between START and END, both included, in \
         the order they start; with CATEGORY, only those made in it.\n\n\
         Example:\n\
         (mapcar 'open-fold (folds-in (point-min) (point-max) 'folding))";

primitive!(folds_in, args, _env, ctx, {
    if args.len() < 2 || args.len() > 3 {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 2,
            got: args.len(),
        });
    }
    let (from, to) = (position(args.first())?, position(args.get(1))?);
    let category = args::optional_name(args.get(2), "Symbol naming a category")?;
    let found = ctx.with_current_buffer(|buf| {
        buf.folds
            .starting_in(from.min(to), from.max(to))
            .into_iter()
            .filter(|fold| {
                category
                    .as_deref()
                    .is_none_or(|wanted| &*fold.category == wanted)
            })
            .map(|fold| fold.id)
            .collect::<Vec<_>>()
    });
    Ok(handles(found))
});

pub const FOLD_START_DOC: &str = "(fold-start HANDLE): Return where the fold HANDLE names \
         starts in the current buffer, or nil when there is no such fold.";

primitive!(fold_start, args, _env, ctx, {
    exact_arity(args, 1)?;
    let id = handle(args.first())?;
    Ok(ctx
        .with_current_buffer(|buf| buf.folds.get(id).map(|fold| fold.start))
        .map_or_else(ELispExp::nil, |at| ELispExp::number(at as f64)))
});

pub const FOLD_END_DOC: &str = "(fold-end HANDLE): Return where the fold HANDLE names ends in \
         the current buffer, or nil when there is no such fold.";

primitive!(fold_end, args, _env, ctx, {
    exact_arity(args, 1)?;
    let id = handle(args.first())?;
    Ok(ctx
        .with_current_buffer(|buf| buf.folds.get(id).map(|fold| fold.end))
        .map_or_else(ELispExp::nil, |at| ELispExp::number(at as f64)))
});

pub const FOLD_CLOSED_P_DOC: &str = "(fold-closed-p HANDLE): Return t when the fold HANDLE names \
         is closed, hiding its lines, and nil when it is open or there is no such fold.";

primitive!(fold_closed_p, args, _env, ctx, {
    exact_arity(args, 1)?;
    let id = handle(args.first())?;
    Ok(ELispExp::boolean(ctx.with_current_buffer(|buf| {
        buf.folds.get(id).is_some_and(|fold| fold.closed)
    })))
});

pub const OPEN_FOLD_DOC: &str = "(open-fold HANDLE): Show the lines the fold HANDLE names hides, \
         keeping the fold, to be closed again. Return t, or nil when there is no such fold.";

primitive!(open_fold, args, _env, ctx, {
    exact_arity(args, 1)?;
    let id = handle(args.first())?;
    Ok(ELispExp::boolean(ctx.with_current_buffer_mut(|buf| {
        buf.folds.set_closed(id, false)
    })))
});

pub const CLOSE_FOLD_DOC: &str = "(close-fold HANDLE): Hide the lines of the fold HANDLE names \
         again; when that hides point, point goes to the end of the line above, where the \
         placeholder is. Return t, or nil when there is no such fold.";

primitive!(close_fold, args, _env, ctx, {
    exact_arity(args, 1)?;
    let id = handle(args.first())?;
    Ok(ELispExp::boolean(
        ctx.with_current_buffer_mut(|buf| buf.close_fold(id)),
    ))
});

/// How a buffer's blocks are found: what a mode's `fold-method` names.
pub(super) enum Method {
    /// Lists between delimiters of the mode's syntax table: braces,
    /// brackets, parentheses.
    Brackets,
    /// A line and the lines after it indented further.
    Indentation,
    /// A heading and what comes before the next heading as high, a heading
    /// being a line the expression matches from its start, the longer the
    /// match the lower.
    Headings(Arc<regex::Regex>),
}

impl Method {
    /// Returns the method EXP names: nil or `brackets', `indentation', or a
    /// regexp for the headings.
    pub(super) fn of<B: BufferTrait>(
        exp: Option<&ELispExp<B>>,
    ) -> Result<Self, EvalError<EditorState<B>>> {
        match exp {
            None => Ok(Method::Brackets),
            Some(exp) if exp.is_nil() => Ok(Method::Brackets),
            Some(ELispExp::Symbol(name)) if name.as_str() == "brackets" => Ok(Method::Brackets),
            Some(ELispExp::Symbol(name)) if name.as_str() == "indentation" => {
                Ok(Method::Indentation)
            }
            Some(ELispExp::String(source)) => Ok(Method::Headings(
                crate::text::search::compiled(source).map_err(EvalError::RuntimeMessage)?,
            )),
            Some(other) => Err(EvalError::WrongArgumentType {
                expected: "`brackets', `indentation' or a regexp".into(),
                got: other.clone(),
            }),
        }
    }
}

/// Returns how many columns a Tab is worth in a buffer of MODE: the mode's
/// `tab-width' property, else the variable, else 4.
pub(super) fn tab_width<B: BufferTrait>(env: &Env<EditorState<B>>, mode: &str) -> usize {
    env.get_property(mode, "tab-width")
        .filter(|value| value.is_truthy())
        .or_else(|| env.get_variable("tab-width"))
        .and_then(|value| match value {
            ELispExp::Number(n) if n.is_finite() && n >= 1.0 => Some(n as usize),
            _ => None,
        })
        .unwrap_or(4)
}

/// The lines of a span of a buffer, each with the offset it starts at: what
/// its blocks are found in.
pub(super) struct Lines {
    /// The number of the first line.
    first: usize,
    /// Each line, from the first, with where it starts.
    lines: Vec<(usize, String)>,
    /// Where the span starts and ends: no line is taken before or after.
    from: usize,
    to: usize,
}

impl Lines {
    /// Returns the lines of TEXT that FROM to TO is on.
    pub(super) fn of<B: BufferTrait>(text: &B, from: usize, to: usize) -> Self {
        let first = text.cursor_1d_to_2d(from).0;
        let last = text.cursor_1d_to_2d(to).0;
        let mut at = text.cursor_2d_to_1d(first, 0);
        let lines = text
            .get_lines(first, last + 1)
            .into_iter()
            .map(|line| {
                let start = at;
                at += line.chars().count() + 1;
                (start, line)
            })
            .collect();
        Lines {
            first,
            lines,
            from,
            to,
        }
    }

    /// Returns the text of LINE.
    pub(super) fn text(&self, line: usize) -> &str {
        &self.lines[line - self.first].1
    }

    /// Returns where LINE starts, within the span.
    pub(super) fn start(&self, line: usize) -> usize {
        self.lines[line - self.first].0.max(self.from)
    }

    /// Returns the number of the line after the last.
    pub(super) fn after_last(&self) -> usize {
        self.first + self.lines.len()
    }

    /// Returns where LINE ends, before its newline, within the span.
    pub(super) fn end(&self, line: usize) -> usize {
        let (start, text) = &self.lines[line - self.first];
        (start + text.chars().count()).min(self.to)
    }
}

/// A block of a buffer, by its offsets and by the lines it is on, each
/// counted from the start of the buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Block {
    /// Where it starts: at its opener, for a list; at the start of its first
    /// line, for the others.
    pub start: usize,
    /// Where it ends: after its closer, for a list; at the end of its last
    /// line, for the others.
    pub end: usize,
    /// The line it starts on.
    pub head: usize,
    /// The last line a fold of it hides: the one above a closer that
    /// starts its line, the last that is not blank in a section.
    pub tail: usize,
    /// The line it ends on: its closer's, or a section's last before the
    /// next heading, blank lines included.
    pub last: usize,
}

/// Returns whether LINE has nothing but blanks.
fn blank(line: &str) -> bool {
    line.chars().all(char::is_whitespace)
}

/// Returns how many columns the blanks LINE starts with reach, a Tab to the
/// next multiple of TAB_WIDTH.
pub(super) fn indentation(line: &str, tab_width: usize) -> usize {
    let mut column = 0;
    for c in line.chars() {
        match c {
            ' ' => column += 1,
            '\t' => column += tab_width - column % tab_width,
            _ => break,
        }
    }
    column
}

/// Returns every block of BUF in LINES, those on one line included, in no
/// particular order: what folds and `narrow-to-defun' are made of.
pub(super) fn block_lines<B: BufferTrait>(
    buf: &crate::buffer::Buffer<B>,
    lines: &Lines,
    method: &Method,
    table: &SyntaxTable,
    tab_width: usize,
) -> Vec<Block> {
    let text = &buf.text;
    let (from, to) = (lines.from, lines.to);
    let first = lines.first;
    let mut found = Vec::new();
    match method {
        Method::Brackets => {
            for (open, close) in sexp::lists(
                text,
                table,
                scan_resume_catching_up(buf, from, table).as_ref(),
                from,
                to,
            ) {
                let head = text.cursor_1d_to_2d(open).0;
                let (last, column) = text.cursor_1d_to_2d(close);
                // A closer that starts its line stays in sight, under the
                // first: `}` below `fn main() {...`.
                let alone = last > head
                    && lines
                        .text(last)
                        .chars()
                        .take(column)
                        .all(char::is_whitespace);
                found.push(Block {
                    start: open,
                    end: close + 1,
                    head,
                    tail: if alone { last - 1 } else { last },
                    last,
                });
            }
        }
        Method::Indentation => {
            let depths: Vec<Option<usize>> = lines
                .lines
                .iter()
                .map(|(_, line)| (!blank(line)).then(|| indentation(line, tab_width)))
                .collect();
            for (head, depth) in depths.iter().enumerate() {
                let Some(depth) = depth else { continue };
                let mut tail = head;
                for (offset, below) in depths[head + 1..].iter().enumerate() {
                    match below {
                        None => {}
                        Some(deeper) if deeper > depth => tail = head + 1 + offset,
                        Some(_) => break,
                    }
                }
                let (head, tail) = (first + head, first + tail);
                found.push(Block {
                    start: lines.start(head),
                    end: lines.end(tail),
                    head,
                    tail,
                    last: tail,
                });
            }
        }
        Method::Headings(heading) => {
            let levels: Vec<Option<usize>> = lines
                .lines
                .iter()
                .map(|(_, line)| {
                    heading
                        .find(line)
                        .filter(|found| found.start() == 0 && !found.as_str().is_empty())
                        .map(|found| found.as_str().chars().count())
                })
                .collect();
            for (head, level) in levels.iter().enumerate() {
                let Some(level) = level else { continue };
                let next = levels[head + 1..]
                    .iter()
                    .position(|other| other.is_some_and(|other| other <= *level))
                    .map_or(levels.len(), |offset| head + 1 + offset);
                // The blank lines before the next heading stay in sight.
                let tail = (head + 1..next)
                    .rev()
                    .find(|line| !blank(&lines.lines[*line].1))
                    .unwrap_or(head);
                let (head, tail, last) = (first + head, first + tail, first + next - 1);
                found.push(Block {
                    start: lines.start(head),
                    end: lines.end(last),
                    head,
                    tail,
                    last,
                });
            }
        }
    }
    found
}

/// The exact blocks, or just their foldable portions, in source order.
/// Equal starts put outer blocks first.
fn blocks<B: BufferTrait>(
    buf: &crate::buffer::Buffer<B>,
    method: &Method,
    table: &SyntaxTable,
    tab_width: usize,
    full: bool,
) -> Vec<(usize, usize)> {
    let lines = Lines::of(&buf.text, buf.begv(), buf.zv());
    let mut found: Vec<(usize, usize)> = block_lines(buf, &lines, method, table, tab_width)
        .into_iter()
        .filter(|block| full || block.tail > block.head)
        .map(|block| {
            if full {
                (block.start, block.end)
            } else {
                (lines.end(block.head), lines.end(block.tail))
            }
        })
        .collect();
    if !full && matches!(method, Method::Brackets) {
        // Of the lists that open on one line and fold the same way, one;
        // and of those that start together the innermost, which leaves
        // the closers of the others in sight: `})` under `f({...`.
        found.sort_unstable_by_key(|&(start, end)| (start, end));
        found.dedup_by_key(|(start, _)| *start);
    }
    found.sort_unstable_by_key(|&(start, end)| (start, std::cmp::Reverse(end)));
    found
}

pub const FOLD_BLOCKS_DOC: &str = "(fold-blocks &optional METHOD FULL): Return the blocks of the \
         accessible part of the current buffer that span more than one line, as conses (START . \
         END) from the end of a block's first line to the end of its last, ready for \
         `make-fold', in the order they start, the outermost first. METHOD says what a block \
         is: `brackets', the default, a list between the delimiters of the mode's syntax table, \
         whose closer stays in sight when it starts its line; `indentation', a line and the \
         lines after it indented further; or a regexp, a heading it matches at the start of a \
         line and what follows up to the next heading whose match is as short or shorter. Blank \
         lines at the end of a fold are not in it. With FULL non-nil return exact block bounds, \
         including delimiters and single-line blocks, instead of the region to hide.\n\n\
         Example:\n\
         (fold-blocks \"#+\")";

primitive!(fold_blocks, args, env, ctx, {
    if args.len() > 2 {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 2,
            got: args.len(),
        });
    }
    let method = Method::of(args.first())?;
    // Read before the buffer is: the table and the width are the mode's.
    let table = ctx.current_syntax_table();
    let mode = ctx.with_current_buffer(|buf| buf.current_mode.clone());
    let tab_width = tab_width(&env, &mode);
    let full = args.get(1).is_some_and(|arg| arg.is_truthy());
    let found = ctx.with_current_buffer(|buf| blocks(buf, &method, &table, tab_width, full));
    Ok(ELispExp::proper_list(
        found
            .into_iter()
            .map(|(start, end)| {
                ELispExp::cons(ELispExp::number(start as f64), ELispExp::number(end as f64))
            })
            .collect(),
    ))
});

/// Registers the primitives of folds.
///
/// Called by [`super::install_primitives`].
pub(super) fn install<B: BufferTrait>(into: &Registry<B>) {
    into.function("make-fold", make_fold, MAKE_FOLD_DOC);
    into.function("delete-fold", delete_fold, DELETE_FOLD_DOC);
    into.function("remove-folds", remove_folds, REMOVE_FOLDS_DOC);
    into.function("folds-at", folds_at, FOLDS_AT_DOC);
    into.function("folds-in", folds_in, FOLDS_IN_DOC);
    into.function("fold-start", fold_start, FOLD_START_DOC);
    into.function("fold-end", fold_end, FOLD_END_DOC);
    into.function("fold-closed-p", fold_closed_p, FOLD_CLOSED_P_DOC);
    into.function("open-fold", open_fold, OPEN_FOLD_DOC);
    into.function("close-fold", close_fold, CLOSE_FOLD_DOC);
    into.function("fold-blocks", fold_blocks, FOLD_BLOCKS_DOC);
}
