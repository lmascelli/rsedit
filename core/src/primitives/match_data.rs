//! `string-match` and the match data, as Emacs has them: the match answers
//! where it starts, and `match-beginning`, `match-end` and `match-string` read
//! its groups afterwards, in characters. The data is per thread, and the
//! searches of a buffer (`around_point.rs`) record theirs here too, in
//! positions of the buffer. And `regexp-opt`, which makes one pattern of a
//! list of words, `regexp-quote`, which makes one of a string, and
//! `replace-regexp-in-string`.
//!
//! Design: `doc/architettura-editor.typ, <dati-corrispondenza>`.
use super::*;
use crate::primitives::args::out_of_range;
use risp::call_callable;
use std::cell::RefCell;

/// Where each group of the last match began and ended, in characters.
/// Group 0 is the whole match; a group that did not take part is `None`.
pub(super) type Groups = Vec<Option<(usize, usize)>>;

thread_local! {
    /// The groups of the last match on this thread: a Lisp job's step, on the
    /// executor's thread, cannot change what a command reads.
    static MATCH_DATA: RefCell<Groups> = const { RefCell::new(Vec::new()) };
}

/// Makes GROUPS the match data of this thread.
pub(super) fn record(groups: Groups) {
    MATCH_DATA.with(|data| *data.borrow_mut() = groups);
}

/// Returns the error for an argument that is not EXPECTED: GOT, or nil when
/// nothing came.
fn wrong_type<B: BufferTrait>(
    expected: &str,
    got: Option<&ELispExp<B>>,
) -> EvalError<EditorState<B>> {
    EvalError::WrongArgumentType {
        expected: expected.into(),
        got: got.cloned().unwrap_or_else(ELispExp::nil),
    }
}

/// Returns ARG as a whole number, or the error when it is not one.
fn integer<B: BufferTrait>(arg: Option<&ELispExp<B>>) -> Result<i64, EvalError<EditorState<B>>> {
    match arg {
        Some(ELispExp::Number(n)) if n.fract() == 0.0 => Ok(*n as i64),
        other => Err(wrong_type("Integer", other)),
    }
}

/// Returns the byte offset of character index CHAR in TEXT, or `None` past
/// the end.
fn byte_of(text: &str, char: usize) -> Option<usize> {
    text.char_indices()
        .map(|(byte, _)| byte)
        .chain(std::iter::once(text.len()))
        .nth(char)
}

/// Runs REGEXP against STRING from character START, the three taken from
/// ARGS, and returns every group's span in characters, or `None` for no match.
///
/// An expression that does not compile signals `invalid-regexp`, as in Emacs:
/// answering nil would make a broken pattern look like a string that did not
/// match.
fn search<B: BufferTrait>(
    args: &[ELispExp<B>],
) -> Result<Option<Groups>, EvalError<EditorState<B>>> {
    if !(2..=3).contains(&args.len()) {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 2,
            got: args.len(),
        });
    }
    let pattern = args::text(args.first())?;
    let subject = args::text(args.get(1))?;

    let length = subject.chars().count() as i64;
    let start = match args.get(2) {
        None => 0,
        Some(arg) if arg.is_nil() => 0,
        // Negative counts back from the end, as in Emacs.
        Some(arg) => {
            let given = integer(Some(arg))?;
            let start = if given < 0 { length + given } else { given };
            if !(0..=length).contains(&start) {
                return Err(out_of_range(&[ELispExp::string(subject), arg.clone()]));
            }
            start as usize
        }
    };

    // Compiled once per pattern, not once per call: the modules call this per
    // file or per line of output, and compiling costs a hundred times what
    // matching does.
    let compiled = crate::text::search::compiled(&pattern).map_err(|why| EvalError::Signal {
        symbol: ELispExp::symbol("invalid-regexp".into()),
        data: ELispExp::proper_list(vec![ELispExp::string(why.to_string())]),
    })?;

    // From START, but with `^` still meaning the start of the *string*: the
    // engine is handed the whole of it and told where to begin, which is the
    // behaviour Emacs has.
    let from = byte_of(&subject, start).unwrap_or(subject.len());
    let Some(captures) = compiled.captures_at(&subject, from) else {
        return Ok(None);
    };

    // Bytes to characters, counted from the front for each position: linear
    // in the string per group, and the strings matched are lines and names.
    let to_char = |byte: usize| subject[..byte].chars().count();
    Ok(Some(
        captures
            .iter()
            .map(|group| group.map(|m| (to_char(m.start()), to_char(m.end()))))
            .collect(),
    ))
}

pub const STRING_MATCH_DOC: &str = "(string-match REGEXP STRING &optional START): Return where in \
         STRING the first match of REGEXP starts, or nil, and record where its groups matched for \
         `match-beginning', `match-end' and `match-string'. The search begins at character START, \
         a negative one counting from the end, but ^ still means the start of STRING. Case is \
         matched exactly. A failed match leaves the match data alone, and a REGEXP that is not \
         valid signals `invalid-regexp'.\n\n\
         Example:\n\
         (string-match \"([a-z.]+):([0-9]+)\" \"see main.rs:42\") => 4";

primitive!(string_match, args, _env, _ctx, {
    match search(args)? {
        Some(groups) => {
            let start = groups[0].map(|(start, _)| start).unwrap_or(0);
            MATCH_DATA.with(|data| *data.borrow_mut() = groups);
            Ok(ELispExp::number(start as f64))
        }
        None => Ok(ELispExp::nil()),
    }
});

pub const STRING_MATCH_P_DOC: &str = "(string-match-p REGEXP STRING &optional START): Like \
         `string-match', but leave the match data alone.\n\n\
         Example:\n\
         (string-match-p \"[.]rs$\" \"main.rs\") => 4";

primitive!(string_match_p, args, _env, _ctx, {
    Ok(match search(args)? {
        Some(groups) => ELispExp::number(groups[0].map(|(start, _)| start).unwrap_or(0) as f64),
        None => ELispExp::nil(),
    })
});

/// Returns the span of the group the first of ARGS numbers, if it took part
/// in the last match; an error for a negative number.
fn group<B: BufferTrait>(
    args: &[ELispExp<B>],
) -> Result<Option<(usize, usize)>, EvalError<EditorState<B>>> {
    let n = integer(args.first())?;
    if n < 0 {
        return Err(out_of_range(&args[..1]));
    }
    Ok(MATCH_DATA.with(|data| data.borrow().get(n as usize).copied().flatten()))
}

pub const MATCH_BEGINNING_DOC: &str = "(match-beginning N): Return where group N of the last \
         match started, or nil if the group took no part. Group 0 is the whole match.";

primitive!(match_beginning, args, _env, _ctx, {
    exact_arity(args, 1)?;
    Ok(match group(args)? {
        Some((start, _)) => ELispExp::number(start as f64),
        None => ELispExp::nil(),
    })
});

pub const MATCH_END_DOC: &str = "(match-end N): Return where group N of the last match ended, \
         just past its last character, or nil if the group took no part.";

primitive!(match_end, args, _env, _ctx, {
    exact_arity(args, 1)?;
    Ok(match group(args)? {
        Some((_, end)) => ELispExp::number(end as f64),
        None => ELispExp::nil(),
    })
});

pub const MATCH_STRING_DOC: &str = "(match-string N &optional STRING): Return the text group N \
         of the last match covered in STRING, which has to be the string matched, or in the \
         current buffer when STRING is nil, after a search of the buffer; nil if the group took no \
         part.\n\n\
         Example:\n\
         (string-match \"([a-z.]+):([0-9]+)\" \"main.rs:42\")\n\
         (match-string 2 \"main.rs:42\") => \"42\"";

primitive!(match_string, args, _env, ctx, {
    if !(1..=2).contains(&args.len()) {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 2,
            got: args.len(),
        });
    }
    let Some((start, end)) = group(args)? else {
        return Ok(ELispExp::nil());
    };
    if args.get(1).is_none_or(|arg| arg.is_nil()) {
        // The buffer as it is now: an edit since the search moves the text
        // under the positions, as it does in Emacs.
        return ctx.with_current_buffer(|buf| {
            if start > end || end > buf.text.len() {
                return Err(out_of_range(&args[..1]));
            }
            Ok(ELispExp::string(buf.text.slice(start, end)))
        });
    }
    let subject = args::text(args.get(1))?;
    // Checked rather than trusted: a string that is not the one matched may
    // be shorter than the positions recorded against the other.
    let (Some(from), Some(to)) = (byte_of(&subject, start), byte_of(&subject, end)) else {
        return Err(out_of_range(args));
    };
    Ok(ELispExp::string(subject[from..to].to_string()))
});

pub const MATCH_DATA_DOC: &str = "(match-data): Return the last match as a list of positions: the \
         start and end of group 0, then of group 1, and so on, nil for both ends of a group that \
         took no part. Groups at the end that took no part are left off.\n\n\
         Example:\n\
         (progn (string-match \"(a)|(b)\" \"b\") (match-data)) => (0 1 nil nil 0 1)";

primitive!(match_data, args, _env, _ctx, {
    exact_arity(args, 0)?;
    let groups = MATCH_DATA.with(|data| data.borrow().clone());
    let used = groups
        .iter()
        .rposition(Option::is_some)
        .map_or(0, |last| last + 1);
    let positions = groups[..used]
        .iter()
        .flat_map(|group| match group {
            Some((start, end)) => [
                ELispExp::number(*start as f64),
                ELispExp::number(*end as f64),
            ],
            None => [ELispExp::nil(), ELispExp::nil()],
        })
        .collect();
    Ok(ELispExp::proper_list(positions))
});

pub const SET_MATCH_DATA_DOC: &str = "(set-match-data LIST): Make LIST, in the shape `match-data' \
         returns, the match data; nil clears it.";

primitive!(set_match_data, args, _env, _ctx, {
    exact_arity(args, 1)?;
    let list = &args[0];
    if !list.is_nil() && !matches!(list, ELispExp::Cons(_)) {
        return Err(wrong_type("List", Some(list)));
    }
    let positions: Vec<ELispExp<B>> = list.iter().collect();
    let position = |item: &ELispExp<B>| match item {
        ELispExp::Number(n) if *n >= 0.0 && n.fract() == 0.0 => Ok(Some(*n as usize)),
        other if other.is_nil() => Ok(None),
        other => Err(wrong_type("Integer or nil", Some(other))),
    };
    let mut groups = Vec::with_capacity(positions.len() / 2);
    for pair in positions.chunks(2) {
        let start = position(&pair[0])?;
        let end = match pair.get(1) {
            Some(end) => position(end)?,
            None => None,
        };
        groups.push(start.zip(end));
    }
    MATCH_DATA.with(|data| *data.borrow_mut() = groups);
    Ok(ELispExp::nil())
});

pub const REGEXP_OPT_DOC: &str = "(regexp-opt WORDS): Return a regular expression that matches \
         any of WORDS, a list of strings or symbols, every character special to a pattern \
         escaped, in a group that is not numbered. An empty list gives a pattern that matches \
         nothing.\n\n\
         Example:\n\
         (regexp-opt '(\"fn\" \"let\"))   ; \"(?:fn|let)\"";

primitive!(regexp_opt, args, _env, _ctx, {
    exact_arity(args, 1)?;
    let words = args::list(&args[0]);
    let mut parts = Vec::with_capacity(words.len());
    for word in &words {
        let (ELispExp::String(text) | ELispExp::Symbol(text)) = word else {
            return Err(EvalError::WrongArgumentType {
                expected: "String".into(),
                got: word.clone(),
            });
        };
        parts.push(regex::escape(text));
    }
    // No words, a pattern that matches nothing: an empty alternation matches
    // everywhere, and a rule made of it would colour every position. A class
    // of no character, since the engine has no look-ahead to write `(?!)`.
    if parts.is_empty() {
        return Ok(ELispExp::string("[^\\s\\S]".into()));
    }
    Ok(ELispExp::string(format!("(?:{})", parts.join("|"))))
});

pub const REGEXP_QUOTE_DOC: &str = "(regexp-quote STRING): Return a regular expression that \
         matches STRING exactly and nothing else, every character special to a pattern escaped, \
         in the editor's syntax of patterns.\n\n\
         Example:\n\
         (regexp-quote \"main.rs\")   ; \"main\\\\.rs\"";

primitive!(regexp_quote, args, _env, _ctx, {
    exact_arity(args, 1)?;
    Ok(ELispExp::string(regex::escape(&args::text(args.first())?)))
});

/// Returns the error for a replacement text with a `\` that Emacs does not
/// take after it.
fn bad_replacement<B: BufferTrait>() -> EvalError<EditorState<B>> {
    EvalError::RuntimeMessage("Invalid use of `\\' in replacement text".into())
}

/// Returns TEMPLATE with `\&` replaced by the whole match in SUBJECT, `\N` by
/// group N, nothing when it took no part, and `\\` by a backslash, as Emacs's
/// `replace-match` reads a replacement.
fn expanded<B: BufferTrait>(
    template: &str,
    captures: &regex::Captures<'_>,
) -> Result<String, EvalError<EditorState<B>>> {
    let mut out = String::with_capacity(template.len());
    let mut chars = template.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('&') => out.push_str(captures.get(0).map_or("", |m| m.as_str())),
            Some('\\') => out.push('\\'),
            Some(digit @ '0'..='9') => {
                let group = digit.to_digit(10).expect("a digit") as usize;
                out.push_str(captures.get(group).map_or("", |m| m.as_str()));
            }
            _ => return Err(bad_replacement()),
        }
    }
    Ok(out)
}

/// Returns NEW in the case of REPLACED, as Emacs's `replace-match` makes it
/// when not told to keep it: in capitals when REPLACED has no small letter and
/// a word of more than one letter, or a single capital and nothing else that
/// begins a word; with each word's initial a capital when every word of
/// REPLACED begins with one and one has more than one letter.
fn in_case_of(replaced: &str, new: String) -> String {
    let word = |c: char| c.is_alphanumeric();
    let mut multiletter_word = false;
    let mut lowercase = false;
    let mut nonuppercase_initial = false;
    let mut uppercase = false;
    let mut before: Option<char> = None;
    for c in replaced.chars() {
        let after_word = before.is_some_and(word);
        if c.is_lowercase() {
            lowercase = true;
            if after_word {
                multiletter_word = true;
            } else {
                nonuppercase_initial = true;
            }
        } else if c.is_uppercase() {
            uppercase = true;
            multiletter_word |= after_word;
        } else if !after_word && word(c) {
            nonuppercase_initial = true;
        }
        before = Some(c);
    }
    if (!lowercase && multiletter_word) || (!nonuppercase_initial && !multiletter_word && uppercase)
    {
        new.to_uppercase()
    } else if !nonuppercase_initial && multiletter_word {
        let mut out = String::with_capacity(new.len());
        let mut before: Option<char> = None;
        for c in new.chars() {
            if word(c) && !before.is_some_and(word) {
                out.extend(c.to_uppercase());
            } else {
                out.push(c);
            }
            before = Some(c);
        }
        out
    } else {
        new
    }
}

pub const REPLACE_REGEXP_IN_STRING_DOC: &str = "(replace-regexp-in-string REGEXP REP STRING \
         &optional FIXEDCASE LITERAL SUBEXP START): Return STRING with every match of REGEXP \
         replaced, the matches taken from the left. REP is the replacement: a string, in which \
         \\& stands for the whole match, \\N for group N and \\\\ for a backslash, \
         unless LITERAL is non-nil; or a function, called with the text matched, the match data \
         set on it, whose answer is taken as a string REP would be. Unless FIXEDCASE, the case \
         of the replacement follows the text it replaces, as in Emacs: all capitals for a match \
         in capitals, capital initials for one whose words have them. With SUBEXP, only that \
         group of each match is replaced. With START, the search begins at that character, and \
         the part of STRING before it is left out of the value, as in Emacs. Case is matched \
         exactly, as in `string-match', and the match data is left as it was.\n\n\
         Example:\n\
         (replace-regexp-in-string \"[0-9]+\" \"<\\\\&>\" \"a1b22\")   ; \"a<1>b<22>\"\n\
         (replace-regexp-in-string \"-\" \"_\" \"a-b-c\")";

primitive!(replace_regexp_in_string, args, env, ctx, {
    if !(3..=7).contains(&args.len()) {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 3,
            got: args.len(),
        });
    }
    let pattern = args::text(args.first())?;
    let rep = &args[1];
    if !matches!(rep, ELispExp::String(_)) && !super::workers::is_callable(rep) {
        return Err(wrong_type("String or function", Some(rep)));
    }
    let subject = args::text(args.get(2))?;
    let flag = |at: usize| args.get(at).is_some_and(ELispExp::is_truthy);
    let (fixedcase, literal) = (flag(3), flag(4));
    let subexp = match args.get(5) {
        Some(arg) if !arg.is_nil() => usize::try_from(integer(Some(arg))?)
            .map_err(|_| out_of_range(std::slice::from_ref(arg)))?,
        _ => 0,
    };
    let length = subject.chars().count();
    let start = match args.get(6) {
        Some(arg) if !arg.is_nil() => usize::try_from(integer(Some(arg))?)
            .ok()
            .filter(|start| *start <= length)
            .ok_or_else(|| out_of_range(&[ELispExp::string(subject.clone()), arg.clone()]))?,
        _ => 0,
    };
    let compiled = crate::text::search::compiled(&pattern).map_err(|why| EvalError::Signal {
        symbol: ELispExp::symbol("invalid-regexp".into()),
        data: ELispExp::proper_list(vec![ELispExp::string(why)]),
    })?;
    ctx.consume_fuel(walk_fuel(length - start))?;

    // The match data REP sees is its own: the caller's is put back after.
    let saved = MATCH_DATA.with(|data| data.borrow().clone());
    let replaced = (|| {
        let mut at = byte_of(&subject, start).unwrap_or(subject.len());
        let mut out = String::new();
        while at < subject.len() {
            let Some(captures) = compiled.captures_at(&subject, at) else {
                break;
            };
            let whole = captures.get(0).expect("a match has a group zero");
            // An empty match is replaced in front of the character after it,
            // which is kept, as Emacs steps past one.
            let end = if whole.is_empty() {
                subject[whole.end()..]
                    .chars()
                    .next()
                    .map_or(subject.len(), |c| whole.end() + c.len_utf8())
            } else {
                whole.end()
            };
            let replacement = match rep {
                ELispExp::String(text) => text.to_string(),
                function => {
                    // In characters of the text matched, as Emacs moves the
                    // data onto it before it calls REP.
                    let chars = |byte: usize| subject[whole.start()..byte].chars().count();
                    record(
                        captures
                            .iter()
                            .map(|group| group.map(|m| (chars(m.start()), chars(m.end()))))
                            .collect(),
                    );
                    let matched = ELispExp::string(whole.as_str().to_string());
                    match call_callable(function, &[matched], env.clone(), ctx)? {
                        ELispExp::String(text) => text.to_string(),
                        other => return Err(wrong_type("String", Some(&other))),
                    }
                }
            };
            let replacement = if literal {
                replacement
            } else {
                expanded(&replacement, &captures)?
            };
            let Some(group) = captures.get(subexp) else {
                return Err(out_of_range(&[ELispExp::number(subexp as f64)]));
            };
            let replacement = if fixedcase {
                replacement
            } else {
                in_case_of(group.as_str(), replacement)
            };
            out.push_str(&subject[at..group.start()]);
            out.push_str(&replacement);
            out.push_str(&subject[group.end()..end]);
            at = end;
        }
        out.push_str(&subject[at.min(subject.len())..]);
        Ok(out)
    })();
    MATCH_DATA.with(|data| *data.borrow_mut() = saved);
    Ok(ELispExp::string(replaced?))
});

/// Registers `string-match`, the primitives of the match data, `regexp-opt`,
/// `regexp-quote` and `replace-regexp-in-string`.
///
/// Called by [`super::install_primitives`].
pub(super) fn install<B: BufferTrait>(into: &Registry<B>) {
    into.function("string-match", string_match, STRING_MATCH_DOC);
    into.function("string-match-p", string_match_p, STRING_MATCH_P_DOC);
    into.function("match-beginning", match_beginning, MATCH_BEGINNING_DOC);
    into.function("match-end", match_end, MATCH_END_DOC);
    into.function("match-string", match_string, MATCH_STRING_DOC);
    into.function("match-data", match_data, MATCH_DATA_DOC);
    into.function("set-match-data", set_match_data, SET_MATCH_DATA_DOC);
    into.function("regexp-opt", regexp_opt, REGEXP_OPT_DOC);
    into.function("regexp-quote", regexp_quote, REGEXP_QUOTE_DOC);
    into.function(
        "replace-regexp-in-string",
        replace_regexp_in_string,
        REPLACE_REGEXP_IN_STRING_DOC,
    );
}
