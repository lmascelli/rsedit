//! What Emacs Lisp reads and moves over around point: the searches of a
//! buffer (`re-search-forward`, `re-search-backward`, `search-forward`,
//! `search-backward`, `looking-at`, `looking-back`), the characters either
//! side of a position, where a line begins and ends, `forward-line`, the
//! tests of where point is (`bolp`, `eolp`, `bobp`, `eobp`), and
//! `skip-chars-forward` and `skip-chars-backward`. They answer as Emacs's do,
//! in the editor's positions, counted from 0, and with the regexp syntax of
//! its other searches. A narrowed buffer is searched and walked in its part.
//!
//! Design: `doc/architettura-editor.typ, <intorno-punto>`.
use super::*;
use crate::primitives::match_data;
use crate::primitives::movement::goto_offset;
use crate::text::search::{Spans, buffer_regexp, ending_regexp};
use std::sync::Arc;

/// Returns ARG as a whole number, or DEFAULT when it is absent or nil.
fn integer_or<B: BufferTrait>(
    arg: Option<&ELispExp<B>>,
    default: i64,
) -> Result<i64, EvalError<EditorState<B>>> {
    match arg {
        None => Ok(default),
        Some(value) if value.is_nil() => Ok(default),
        // `as` saturates, and takes NaN to 0.
        Some(ELispExp::Number(n)) => Ok(n.floor() as i64),
        Some(other) => Err(EvalError::WrongArgumentType {
            expected: "Number".into(),
            got: other.clone(),
        }),
    }
}

/// Returns POSITION when it lies in `[low, high]`: a negative number, or one
/// past the end, is no position of the part.
fn within(position: i64, low: usize, high: usize) -> Option<usize> {
    usize::try_from(position)
        .ok()
        .filter(|at| (low..=high).contains(at))
}

// ---------------------------------------------------------------------------
// Searching the buffer
// ---------------------------------------------------------------------------

/// Which way a search goes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Direction {
    Forward,
    Backward,
}

/// Returns the error a search that found nothing signals, naming SOURCE.
fn search_failed<B: BufferTrait>(source: &str) -> EvalError<EditorState<B>> {
    EvalError::Signal {
        symbol: ELispExp::symbol("search-failed".into()),
        data: ELispExp::proper_list(vec![ELispExp::string(source.to_string())]),
    }
}

/// Returns the error a pattern that does not compile signals, as
/// `string-match` does.
fn invalid_regexp<B: BufferTrait>(why: String) -> EvalError<EditorState<B>> {
    EvalError::Signal {
        symbol: ELispExp::symbol("invalid-regexp".into()),
        data: ELispExp::proper_list(vec![ELispExp::string(why)]),
    }
}

/// What a search looks for: a regexp, or a string as it is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Sought {
    Regexp,
    Literal,
}

/// `re-search-forward`, `re-search-backward`, `search-forward` and
/// `search-backward`, the way DIRECTION and SOUGHT say: (REGEXP-OR-STRING
/// &optional BOUND NOERROR COUNT).
fn re_search<B: BufferTrait>(
    args: &[ELispExp<B>],
    env: &Arc<Env<EditorState<B>>>,
    ctx: &EditorState<B>,
    direction: Direction,
    sought: Sought,
) -> Result<ELispExp<B>, EvalError<EditorState<B>>> {
    if args.is_empty() || args.len() > 4 {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 1,
            got: args.len(),
        });
    }
    let source = args::text(args.first())?;
    let count = integer_or(args.get(3), 1)?;
    // A negative count searches the other way, as in Emacs.
    let direction = match (direction, count < 0) {
        (way, false) => way,
        (Direction::Forward, true) => Direction::Backward,
        (Direction::Backward, true) => Direction::Forward,
    };
    let count = count.unsigned_abs();
    // A string is searched for as the expression that matches it and nothing
    // else: the same search, with the same bound, count and case.
    let pattern = match sought {
        Sought::Regexp => source.clone(),
        Sought::Literal => regex::escape(&source),
    };
    let regexp =
        buffer_regexp(&pattern, crate::feature::isearch::case_fold(env)).map_err(invalid_regexp)?;

    // The search reads the text under the buffer's read lock; point moves
    // afterwards, under the write lock.
    let (outcome, walked) = ctx.with_current_buffer(|buf| {
        let point = buf.text.cursor_pos_1d();
        let (begv, zv) = (buf.begv(), buf.zv());
        let bound = match (args.get(1), direction) {
            (Some(bound), _) if !bound.is_nil() => {
                let bound = integer_or(Some(bound), 0)?;
                let wrong_side = match direction {
                    Direction::Forward => bound < point as i64,
                    Direction::Backward => bound > point as i64,
                };
                if wrong_side {
                    return Err(EvalError::RuntimeMessage(
                        "Invalid search bound (wrong side of point)".into(),
                    ));
                }
                (bound.max(0) as usize).clamp(begv, zv)
            }
            (_, Direction::Forward) => zv,
            (_, Direction::Backward) => begv,
        };
        let mut at = point;
        let mut found: Option<Spans> = None;
        buf.text
            .with_haystack(point.min(bound), point.max(bound), |text| {
                for _ in 0..count {
                    found = match direction {
                        Direction::Forward => regexp.forward(text, at, bound),
                        Direction::Backward => regexp.backward(text, at, bound),
                    };
                    let Some(spans) = &found else {
                        break;
                    };
                    let (start, end) = spans[0].expect("a match has a group zero");
                    at = if direction == Direction::Forward {
                        end
                    } else {
                        start
                    };
                }
            });
        let reached = if found.is_some() { at } else { bound };
        Ok::<_, EvalError<EditorState<B>>>((
            found.map(|spans| (at, spans)).ok_or(bound),
            reached.abs_diff(point),
        ))
    })?;
    // Priced by the characters the search went over, as `scan-buffer` is.
    ctx.consume_fuel(walk_fuel(walked))?;

    match outcome {
        Ok((at, spans)) => {
            match_data::record(spans);
            ctx.with_current_buffer_mut(|buf| goto_offset(&mut buf.text, at));
            Ok(ELispExp::number(at as f64))
        }
        Err(bound) => match args.get(2) {
            None => Err(search_failed(&source)),
            Some(noerror) if noerror.is_nil() => Err(search_failed(&source)),
            Some(ELispExp::Symbol(name)) if name.as_str() == "t" => Ok(ELispExp::nil()),
            // Anything else: to the bound, as Emacs goes.
            Some(_) => {
                ctx.with_current_buffer_mut(|buf| goto_offset(&mut buf.text, bound));
                Ok(ELispExp::nil())
            }
        },
    }
}

pub const RE_SEARCH_FORWARD_DOC: &str = "(re-search-forward REGEXP &optional BOUND NOERROR \
         COUNT): Search forward from point for REGEXP, and move point to the end of the match. \
         Return point, and record where the match and its groups are for `match-beginning', \
         `match-end' and `match-string'. The match must end by BOUND, the end of the buffer when \
         nil. With COUNT, find the COUNTth match; a negative COUNT searches backward. Found \
         nothing: signal `search-failed' when NOERROR is nil, return nil when it is t, and \
         otherwise move to BOUND and return nil. ^ and $ match at every line, and case follows \
         `case-fold-search'.\n\n\
         Example:\n\
         (while (re-search-forward \"TODO: (.*)$\" nil t)\n  (message (match-string 1)))";

primitive!(re_search_forward, args, env, ctx, {
    re_search(args, &env, ctx, Direction::Forward, Sought::Regexp)
});

pub const RE_SEARCH_BACKWARD_DOC: &str = "(re-search-backward REGEXP &optional BOUND NOERROR \
         COUNT): Search backward from point for REGEXP, and move point to the start of the \
         match: the match that starts last before point and ends by it. BOUND is the first \
         position the match may start at, the start of the buffer when nil; NOERROR and COUNT \
         are as in `re-search-forward'.\n\n\
         Example:\n\
         (re-search-backward \"^fn \" nil t)";

primitive!(re_search_backward, args, env, ctx, {
    re_search(args, &env, ctx, Direction::Backward, Sought::Regexp)
});

pub const SEARCH_FORWARD_DOC: &str = "(search-forward STRING &optional BOUND NOERROR COUNT): \
         Search forward from point for STRING, as it is, and move point to the end of the \
         occurrence. Return point, and record where the occurrence is for `match-beginning' \
         and `match-end'. BOUND, NOERROR and COUNT are as in `re-search-forward', and case \
         follows `case-fold-search'.\n\n\
         Example:\n\
         (when (search-forward \"(defun \" nil t)\n  (point))";

primitive!(search_forward, args, env, ctx, {
    re_search(args, &env, ctx, Direction::Forward, Sought::Literal)
});

pub const SEARCH_BACKWARD_DOC: &str = "(search-backward STRING &optional BOUND NOERROR COUNT): \
         Search backward from point for STRING, as it is, and move point to the start of the \
         occurrence: the one that starts last and ends by point. BOUND, NOERROR and COUNT are \
         as in `re-search-backward'.\n\n\
         Example:\n\
         (search-backward \"TODO\" (line-beginning-position) t)";

primitive!(search_backward, args, env, ctx, {
    re_search(args, &env, ctx, Direction::Backward, Sought::Literal)
});

pub const LOOKING_AT_DOC: &str = "(looking-at REGEXP &optional INHIBIT-MODIFY): Return t if the \
         text after point matches REGEXP, which has to match from point, and nil otherwise. A \
         match is recorded for `match-beginning', `match-end' and `match-string', unless \
         INHIBIT-MODIFY is non-nil. Point does not move.\n\n\
         Example:\n\
         (looking-at \"[ \\t]*$\")";

primitive!(looking_at, args, env, ctx, {
    if args.is_empty() || args.len() > 2 {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 1,
            got: args.len(),
        });
    }
    let source = args::text(args.first())?;
    let regexp =
        buffer_regexp(&source, crate::feature::isearch::case_fold(&env)).map_err(invalid_regexp)?;
    let found = ctx.with_current_buffer(|buf| {
        let (point, zv) = (buf.text.cursor_pos_1d(), buf.zv());
        buf.text
            .with_haystack(point, zv, |text| regexp.at(text, point, zv))
    });
    let Some(spans) = found else {
        return Ok(ELispExp::nil());
    };
    if let Some((start, end)) = spans[0] {
        ctx.consume_fuel(walk_fuel(end - start))?;
    }
    if args.get(1).is_none_or(|inhibit| inhibit.is_nil()) {
        match_data::record(spans);
    }
    Ok(ELispExp::boolean(true))
});

pub const LOOKING_AT_P_DOC: &str = "(looking-at-p REGEXP): Like `looking-at', but leave the \
         match data alone.\n\n\
         Example:\n\
         (looking-at-p \"[ \\t]*$\")";

primitive!(looking_at_p, args, env, ctx, {
    exact_arity(args, 1)?;
    looking_at(&[args[0].clone(), ELispExp::boolean(true)], env, ctx)
});

pub const LOOKING_BACK_DOC: &str = "(looking-back REGEXP &optional LIMIT GREEDY): Return t if \
         the text before point matches REGEXP, which has to end at point, and nil otherwise, \
         recording the match for `match-beginning', `match-end' and `match-string'. The match \
         found is the one that starts last: LIMIT, when given, is the first position it may \
         start at, and saves walking back to the start of the buffer when nothing matches. With \
         GREEDY, the match is then stretched back one character at a time while it still \
         matches. Point does not move.\n\n\
         Example:\n\
         (looking-back \"^[ \\t]*\" (line-beginning-position))";

primitive!(looking_back, args, env, ctx, {
    if args.is_empty() || args.len() > 3 {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 1,
            got: args.len(),
        });
    }
    let source = args::text(args.first())?;
    let regexp =
        ending_regexp(&source, crate::feature::isearch::case_fold(&env)).map_err(invalid_regexp)?;
    let greedy = args.get(2).is_some_and(ELispExp::is_truthy);
    let (found, walked) = ctx.with_current_buffer(
        |buf| -> Result<(Option<Spans>, usize), EvalError<EditorState<B>>> {
            let point = buf.text.cursor_pos_1d();
            let begv = buf.begv();
            // As the bound of a backward search: a LIMIT past point leaves no
            // room, and one before the part is the part's start.
            let limit = (integer_or(args.get(1), begv as i64)?.max(0) as usize).max(begv);
            if limit > point {
                return Ok((None, 0));
            }
            Ok(buf.text.with_haystack(begv, point, |text| {
                let (found, mut walked) = regexp.ending_at(text, point, limit, false);
                let Some(mut spans) = found else {
                    return (None, walked);
                };
                if greedy {
                    // Emacs's own way: back one character while a match that
                    // ends at point still begins there, down to the start of
                    // the part whatever LIMIT was, with the text after point
                    // cut away.
                    let mut start = spans[0].expect("a match has a group zero").0;
                    while start > begv && regexp.narrowed_from(text, start - 1, point).is_some() {
                        start -= 1;
                    }
                    walked = walked.max(point - start);
                    if let Some(stretched) = regexp.narrowed_from(text, start, point) {
                        spans = stretched;
                    }
                }
                (Some(spans), walked)
            }))
        },
    )?;
    ctx.consume_fuel(walk_fuel(walked))?;
    Ok(match found {
        Some(spans) => {
            match_data::record(spans);
            ELispExp::t()
        }
        None => ELispExp::nil(),
    })
});

// ---------------------------------------------------------------------------
// Characters and lines
// ---------------------------------------------------------------------------

pub const CHAR_AFTER_DOC: &str = "(char-after &optional POS): Return the character after POS, \
         point when nil, as its code, or nil when POS is at the end of the buffer or outside it, \
         or outside the part it is narrowed to.\n\n\
         Example:\n\
         (eq (char-after) 10)   ; at the end of a line\n\
         (char-to-string (char-after (point-min)))";

primitive!(char_after, args, _env, ctx, {
    if args.len() > 1 {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 1,
            got: args.len(),
        });
    }
    ctx.with_current_buffer(|buf| -> Result<ELispExp<B>, EvalError<EditorState<B>>> {
        let pos = integer_or(args.first(), buf.text.cursor_pos_1d() as i64)?;
        Ok(within(pos, buf.begv(), buf.zv())
            .filter(|&at| at < buf.zv())
            .and_then(|at| buf.text.at(at))
            .map_or_else(ELispExp::nil, |c| ELispExp::number(f64::from(u32::from(c)))))
    })
});

pub const CHAR_BEFORE_DOC: &str = "(char-before &optional POS): Return the character before \
         POS, point when nil, as its code, or nil when POS is at the start of the buffer or \
         outside it, or outside the part it is narrowed to.\n\n\
         Example:\n\
         (char-before)";

primitive!(char_before, args, _env, ctx, {
    if args.len() > 1 {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 1,
            got: args.len(),
        });
    }
    ctx.with_current_buffer(|buf| -> Result<ELispExp<B>, EvalError<EditorState<B>>> {
        let pos = integer_or(args.first(), buf.text.cursor_pos_1d() as i64)?;
        Ok(within(pos, buf.begv(), buf.zv())
            .filter(|&at| at > buf.begv())
            .and_then(|at| buf.text.at(at - 1))
            .map_or_else(ELispExp::nil, |c| ELispExp::number(f64::from(u32::from(c)))))
    })
});

/// Which end of a line [`line_position`] answers.
#[derive(Clone, Copy, PartialEq, Eq)]
enum LineEnd {
    Beginning,
    End,
}

/// Returns where the line N - 1 lines from point's begins or ends, as N in
/// ARGS asks, within the part of the buffer narrowing leaves: past the last
/// line the end of the part, and before the first, the first line's
/// beginning or end, where `forward-line' stops in Emacs.
fn line_position<B: BufferTrait>(
    args: &[ELispExp<B>],
    ctx: &EditorState<B>,
    end: LineEnd,
) -> Result<ELispExp<B>, EvalError<EditorState<B>>> {
    if args.len() > 1 {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 1,
            got: args.len(),
        });
    }
    let n = integer_or(args.first(), 1)?;
    ctx.with_current_buffer(|buf| -> Result<ELispExp<B>, EvalError<EditorState<B>>> {
        let text = &buf.text;
        let (begv, zv) = (buf.begv(), buf.zv());
        let first = text.cursor_1d_to_2d(begv).0 as i64;
        let last = text.cursor_1d_to_2d(zv).0 as i64;
        let point_line = text.cursor_1d_to_2d(text.cursor_pos_1d()).0 as i64;
        let target = point_line.saturating_add(n.saturating_sub(1));
        // Where the next line starts, less its newline; the last line ends
        // with the text.
        let line_end = |line: i64| {
            let line = line as usize;
            let end = if line + 1 < text.line_count() {
                text.cursor_2d_to_1d(line + 1, 0) - 1
            } else {
                text.len()
            };
            end.min(zv)
        };
        let position = if target > last {
            zv
        } else if target < first {
            match end {
                LineEnd::Beginning => begv,
                LineEnd::End => line_end(first),
            }
        } else {
            match end {
                LineEnd::Beginning => text.cursor_2d_to_1d(target as usize, 0).max(begv),
                LineEnd::End => line_end(target),
            }
        };
        Ok(ELispExp::number(position as f64))
    })
}

pub const LINE_BEGINNING_POSITION_DOC: &str = "(line-beginning-position &optional N): Return \
         the position at the beginning of point's line, without moving point. With N not nil or \
         1, of the line N - 1 lines away, forward or backward; past the end of the buffer, its \
         end.\n\n\
         Example:\n\
         (buffer-substring (line-beginning-position) (point))";

primitive!(line_beginning_position, args, _env, ctx, {
    line_position(args, ctx, LineEnd::Beginning)
});

pub const LINE_END_POSITION_DOC: &str = "(line-end-position &optional N): Return the position at \
         the end of point's line, before its newline, without moving point. With N not nil or 1, \
         of the line N - 1 lines away, forward or backward; past the end of the buffer, its \
         end.\n\n\
         Example:\n\
         (buffer-substring (point) (line-end-position))";

primitive!(line_end_position, args, _env, ctx, {
    line_position(args, ctx, LineEnd::End)
});

pub const FORWARD_LINE_DOC: &str = "(forward-line &optional N): Move point to the start of the \
         line N lines forward, 1 when N is nil, or backward when N is negative; 0 is the start \
         of point's line. Where there are not enough lines, go as far as the buffer goes, its \
         end or its start, and return how many lines were left to go, negative backward; \
         otherwise 0. Going forward, a last line that is not empty counts as one gone over.\n\n\
         Example:\n\
         (forward-line 1)\n\
         (while (= (forward-line 1) 0) (setq lines (1+ lines)))";

primitive!(forward_line, args, _env, ctx, {
    if args.len() > 1 {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 1,
            got: args.len(),
        });
    }
    let n = integer_or(args.first(), 1)?;
    ctx.with_current_buffer_mut(|buf| {
        let (begv, zv) = (buf.begv(), buf.zv());
        let text = &buf.text;
        let point = text.cursor_pos_1d();
        let first = text.cursor_1d_to_2d(begv).0 as i64;
        let last = text.cursor_1d_to_2d(zv).0 as i64;
        let wanted = (text.cursor_1d_to_2d(point).0 as i64).saturating_add(n);
        let start = |line: i64| text.cursor_2d_to_1d(line as usize, 0);
        // What Emacs's `forward-line' answers: the newlines it did not find,
        // less one where reaching the end of the part counts as a line.
        let (target, left) = if n > 0 {
            if wanted <= last {
                (start(wanted), 0)
            } else {
                let unfinished = zv != point && zv > begv && text.at(zv - 1) != Some('\n');
                (zv, wanted - last - i64::from(unfinished))
            }
        } else if wanted >= first {
            // The first line's start may lie before the part's.
            (start(wanted).max(begv), 0)
        } else {
            (begv, wanted - first)
        };
        goto_offset(&mut buf.text, target);
        Ok(ELispExp::number(left as f64))
    })
});

pub const BOLP_DOC: &str = "(bolp): Return t if point is at the start of a line: after a \
         newline, or at the start of the buffer or of the part it is narrowed to.\n\n\
         Example:\n\
         (unless (bolp) (insert \"\\n\"))";

primitive!(bolp, args, _env, ctx, {
    exact_arity(args, 0)?;
    Ok(ELispExp::boolean(ctx.with_current_buffer(|buf| {
        let point = buf.text.cursor_pos_1d();
        point == buf.begv() || buf.text.at(point - 1) == Some('\n')
    })))
});

pub const EOLP_DOC: &str = "(eolp): Return t if point is at the end of a line: before a \
         newline, or at the end of the buffer or of the part it is narrowed to.\n\n\
         Example:\n\
         (while (not (eolp)) (forward-char 1))";

primitive!(eolp, args, _env, ctx, {
    exact_arity(args, 0)?;
    Ok(ELispExp::boolean(ctx.with_current_buffer(|buf| {
        let point = buf.text.cursor_pos_1d();
        point == buf.zv() || buf.text.at(point) == Some('\n')
    })))
});

pub const BOBP_DOC: &str = "(bobp): Return t if point is at the start of the buffer, or of the \
         part it is narrowed to.\n\n\
         Example:\n\
         (while (not (bobp)) (forward-line -1))";

primitive!(bobp, args, _env, ctx, {
    exact_arity(args, 0)?;
    Ok(ELispExp::boolean(ctx.with_current_buffer(|buf| {
        buf.text.cursor_pos_1d() == buf.begv()
    })))
});

pub const EOBP_DOC: &str = "(eobp): Return t if point is at the end of the buffer, or of the \
         part it is narrowed to.\n\n\
         Example:\n\
         (while (not (eobp)) (forward-line 1))";

primitive!(eobp, args, _env, ctx, {
    exact_arity(args, 0)?;
    Ok(ELispExp::boolean(ctx.with_current_buffer(|buf| {
        buf.text.cursor_pos_1d() == buf.zv()
    })))
});

// ---------------------------------------------------------------------------
// Skipping characters
// ---------------------------------------------------------------------------

/// A set of characters, written as `skip-chars-forward` takes one: single
/// characters, ranges `a-z`, classes `[:alpha:]`, a `\` quoting the next
/// character, and all of it complemented when it begins with `^`.
struct CharSet {
    complemented: bool,
    chars: Vec<char>,
    ranges: Vec<(char, char)>,
    classes: Vec<fn(char) -> bool>,
}

/// Returns the test of the class Emacs calls NAME, as in `[:NAME:]`.
fn class(name: &str) -> Option<fn(char) -> bool> {
    let test: fn(char) -> bool = match name {
        "alpha" => char::is_alphabetic,
        "alnum" => char::is_alphanumeric,
        "digit" => |c| c.is_ascii_digit(),
        "xdigit" => |c| c.is_ascii_hexdigit(),
        "upper" => char::is_uppercase,
        "lower" => char::is_lowercase,
        "space" => char::is_whitespace,
        "blank" => |c| c == ' ' || c == '\t' || (c.is_whitespace() && !"\n\r\x0b\x0c".contains(c)),
        "punct" => |c| {
            c.is_ascii_punctuation()
                || (!c.is_ascii() && !c.is_alphanumeric() && !c.is_whitespace() && !c.is_control())
        },
        "cntrl" => char::is_control,
        "graph" => |c| !c.is_whitespace() && !c.is_control(),
        "print" => |c| !c.is_control(),
        "word" => char::is_alphanumeric,
        "ascii" => |c| c.is_ascii(),
        "nonascii" => |c| !c.is_ascii(),
        _ => return None,
    };
    Some(test)
}

impl CharSet {
    /// Reads SPEC, or says why it cannot.
    fn parse(spec: &str) -> Result<Self, String> {
        let mut set = CharSet {
            complemented: false,
            chars: Vec::new(),
            ranges: Vec::new(),
            classes: Vec::new(),
        };
        let mut rest = spec;
        if let Some(after) = rest.strip_prefix('^') {
            set.complemented = true;
            rest = after;
        }
        // The next character, with a `\` quoting the one after it.
        fn next(rest: &mut &str) -> Option<char> {
            let mut chars = rest.chars();
            let first = chars.next()?;
            let c = if first == '\\' {
                chars.next().unwrap_or('\\')
            } else {
                first
            };
            *rest = chars.as_str();
            Some(c)
        }
        while !rest.is_empty() {
            if let Some(after) = rest.strip_prefix("[:")
                && let Some(close) = after.find(":]")
            {
                let name = &after[..close];
                set.classes
                    .push(class(name).ok_or_else(|| format!("Invalid character class: {name}"))?);
                rest = &after[close + 2..];
                continue;
            }
            let Some(low) = next(&mut rest) else {
                break;
            };
            // A `-` between two characters makes a range; first or last, it
            // is itself.
            if rest.len() > 1 && rest.starts_with('-') {
                let mut after = &rest[1..];
                if let Some(high) = next(&mut after) {
                    rest = after;
                    // Backwards, as `z-a`, a range of nothing, as in Emacs.
                    if low <= high {
                        set.ranges.push((low, high));
                    }
                    continue;
                }
            }
            set.chars.push(low);
        }
        Ok(set)
    }

    /// Returns whether C is in the set.
    fn contains(&self, c: char) -> bool {
        let inside = self.chars.contains(&c)
            || self
                .ranges
                .iter()
                .any(|&(low, high)| (low..=high).contains(&c))
            || self.classes.iter().any(|test| test(c));
        inside != self.complemented
    }
}

/// `skip-chars-forward` and `skip-chars-backward`, the way DIRECTION says:
/// (STRING &optional LIM). Returns the distance moved, negative backward.
fn skip_chars<B: BufferTrait>(
    args: &[ELispExp<B>],
    ctx: &EditorState<B>,
    direction: Direction,
) -> Result<ELispExp<B>, EvalError<EditorState<B>>> {
    if args.is_empty() || args.len() > 2 {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 1,
            got: args.len(),
        });
    }
    let set = CharSet::parse(&args::text(args.first())?).map_err(EvalError::RuntimeMessage)?;
    let moved = ctx.with_current_buffer_mut(|buf| {
        let point = buf.text.cursor_pos_1d();
        let (begv, zv) = (buf.begv(), buf.zv());
        let default = match direction {
            Direction::Forward => zv as i64,
            Direction::Backward => begv as i64,
        };
        let limit = (integer_or(args.get(1), default)?.max(0) as usize).clamp(begv, zv);
        let reached = match direction {
            Direction::Forward => {
                let span = limit.saturating_sub(point);
                point
                    + buf
                        .text
                        .chars_from(point)
                        .take(span)
                        .take_while(|&c| set.contains(c))
                        .count()
            }
            Direction::Backward => {
                let mut at = point;
                while at > limit && buf.text.at(at - 1).is_some_and(|c| set.contains(c)) {
                    at -= 1;
                }
                at
            }
        };
        goto_offset(&mut buf.text, reached);
        Ok::<_, EvalError<EditorState<B>>>(reached as i64 - point as i64)
    })?;
    ctx.consume_fuel(walk_fuel(moved.unsigned_abs() as usize))?;
    Ok(ELispExp::number(moved as f64))
}

pub const SKIP_CHARS_FORWARD_DOC: &str = "(skip-chars-forward STRING &optional LIM): Move point \
         forward over the characters STRING describes, stopping before the first that is not one \
         of them, or at LIM, and return how far it moved. STRING lists characters, ranges as \
         a-z, and classes as [:alpha:] or [:space:]; a leading ^ means every character but \
         those, and \\\\ quotes the next one.\n\n\
         Example:\n\
         (skip-chars-forward \" \\t\")      ; over blanks\n\
         (skip-chars-forward \"^\\n\")       ; to the end of the line";

primitive!(skip_chars_forward, args, _env, ctx, {
    skip_chars(args, ctx, Direction::Forward)
});

pub const SKIP_CHARS_BACKWARD_DOC: &str = "(skip-chars-backward STRING &optional LIM): Like \
         `skip-chars-forward', moving backward, and return the distance moved, zero or \
         negative.\n\n\
         Example:\n\
         (skip-chars-backward \"[:alnum:]_\")";

primitive!(skip_chars_backward, args, _env, ctx, {
    skip_chars(args, ctx, Direction::Backward)
});

/// Registers the searches and the walks of Emacs Lisp around point.
///
/// Called by [`super::install_primitives`].
pub(super) fn install<B: BufferTrait>(into: &Registry<B>) {
    into.function(
        "re-search-forward",
        re_search_forward,
        RE_SEARCH_FORWARD_DOC,
    );
    into.function(
        "re-search-backward",
        re_search_backward,
        RE_SEARCH_BACKWARD_DOC,
    );
    into.function("search-forward", search_forward, SEARCH_FORWARD_DOC);
    into.function("search-backward", search_backward, SEARCH_BACKWARD_DOC);
    into.function("looking-at", looking_at, LOOKING_AT_DOC);
    into.function("looking-at-p", looking_at_p, LOOKING_AT_P_DOC);
    into.function("looking-back", looking_back, LOOKING_BACK_DOC);
    into.function("char-after", char_after, CHAR_AFTER_DOC);
    into.function("char-before", char_before, CHAR_BEFORE_DOC);
    into.function(
        "line-beginning-position",
        line_beginning_position,
        LINE_BEGINNING_POSITION_DOC,
    );
    into.function(
        "line-end-position",
        line_end_position,
        LINE_END_POSITION_DOC,
    );
    into.function("forward-line", forward_line, FORWARD_LINE_DOC);
    into.function("bolp", bolp, BOLP_DOC);
    into.function("eolp", eolp, EOLP_DOC);
    into.function("bobp", bobp, BOBP_DOC);
    into.function("eobp", eobp, EOBP_DOC);
    into.function(
        "skip-chars-forward",
        skip_chars_forward,
        SKIP_CHARS_FORWARD_DOC,
    );
    into.function(
        "skip-chars-backward",
        skip_chars_backward,
        SKIP_CHARS_BACKWARD_DOC,
    );
}
