//! The functions on lists and strings that Lisp written for Emacs calls and
//! the interpreter does not have: `mapconcat`, `plist-get`, `plist-put`,
//! `alist-get`, `nreverse`, `nconc`, `delete`, `remove`, `delq`, `remq`,
//! `number-sequence`, `string-search`, `string-replace`, and `fboundp`.
//! They answer as Emacs's do. The interpreter's lists cannot be changed in
//! place, so the functions Emacs calls destructive return a new list and
//! leave the old one as it was: code that uses their value, as Emacs's
//! manual asks, works unchanged.
//!
//! Design: `doc/architettura-editor.typ, <liste-stringhe>`.
use super::*;
use risp::call_callable;
use std::sync::Arc;

/// Charges UNITS of fuel, in pieces a single charge can hold.
fn charge<B: BufferTrait>(
    ctx: &EditorState<B>,
    mut units: usize,
) -> Result<(), EvalError<EditorState<B>>> {
    while units > 0 {
        let part = units.min(u32::MAX as usize);
        ctx.consume_fuel(part as u32)?;
        units -= part;
    }
    Ok(())
}

/// Returns the error for VALUE, which is not EXPECTED.
fn wrong_type<B: BufferTrait>(expected: &str, value: &ELispExp<B>) -> EvalError<EditorState<B>> {
    EvalError::WrongArgumentType {
        expected: expected.into(),
        got: value.clone(),
    }
}

/// Returns the error for a call with GOT arguments where EXPECTED is the
/// fewest it takes.
fn arity<B: BufferTrait>(expected: usize, got: usize) -> EvalError<EditorState<B>> {
    EvalError::WrongNumberOfArguments { expected, got }
}

/// Returns the elements of LIST, a proper list, at a unit of fuel each.
fn elements<B: BufferTrait>(
    list: &ELispExp<B>,
    ctx: &EditorState<B>,
) -> Result<Vec<ELispExp<B>>, EvalError<EditorState<B>>> {
    if let ELispExp::Form(items) = list {
        charge(ctx, items.len())?;
        return Ok(items.to_vec());
    }
    let (items, tail) = list.split_list();
    if !tail.is_nil() {
        return Err(wrong_type("List", list));
    }
    charge(ctx, items.len())?;
    Ok(items)
}

/// What a sequence is made of, to give back a sequence of the same kind.
enum Kind {
    List,
    Vector,
    String,
}

/// The elements of a sequence and its kind.
type Elements<B> = (Vec<ELispExp<B>>, Kind);

/// Returns the elements of SEQUENCE, a list, a vector or a string, whose
/// characters are their codes, and its kind.
fn sequence<B: BufferTrait>(
    sequence: &ELispExp<B>,
    ctx: &EditorState<B>,
) -> Result<Elements<B>, EvalError<EditorState<B>>> {
    match sequence {
        ELispExp::Vector(items) => {
            charge(ctx, items.len())?;
            Ok((items.to_vec(), Kind::Vector))
        }
        ELispExp::String(text) => {
            let codes: Vec<_> = text
                .chars()
                .map(|c| ELispExp::number(f64::from(u32::from(c))))
                .collect();
            charge(ctx, codes.len())?;
            Ok((codes, Kind::String))
        }
        other => Ok((elements(other, ctx)?, Kind::List)),
    }
}

/// Returns ITEMS as a sequence of KIND. For a string, each item is a
/// character code: what `delete' leaves of a string is characters.
fn rebuilt<B: BufferTrait>(
    items: Vec<ELispExp<B>>,
    kind: Kind,
) -> Result<ELispExp<B>, EvalError<EditorState<B>>> {
    Ok(match kind {
        Kind::List => ELispExp::proper_list(items),
        Kind::Vector => ELispExp::vec(items),
        Kind::String => {
            let mut text = String::with_capacity(items.len());
            for item in &items {
                text.push(character(item)?);
            }
            ELispExp::string(text)
        }
    })
}

/// Returns ITEM, a character code, as the character.
fn character<B: BufferTrait>(item: &ELispExp<B>) -> Result<char, EvalError<EditorState<B>>> {
    match item {
        ELispExp::Number(n) if n.fract() == 0.0 && *n >= 0.0 => {
            char::from_u32(*n as u32).ok_or_else(|| wrong_type("Character", item))
        }
        other => Err(wrong_type("Character", other)),
    }
}

/// How two values are compared: by a function, the interpreter's `eq` or
/// `equal`, or one the caller gave.
struct Test<B: BufferTrait>(ELispExp<B>);

impl<B: BufferTrait> Test<B> {
    /// The interpreter's own NAME, `eq` or `equal`, as the environment has it.
    fn named(
        name: &str,
        env: &Arc<Env<EditorState<B>>>,
    ) -> Result<Self, EvalError<EditorState<B>>> {
        env.get_function(name)
            .map(Test)
            .ok_or_else(|| EvalError::RuntimeMessage(format!("{name} is not defined")))
    }

    /// Returns `eq`, or the function PREDICATE when it is given and not nil.
    fn eq_or(
        predicate: Option<&ELispExp<B>>,
        env: &Arc<Env<EditorState<B>>>,
    ) -> Result<Self, EvalError<EditorState<B>>> {
        match predicate {
            Some(function) if !function.is_nil() => Ok(Test(function.clone())),
            _ => Self::named("eq", env),
        }
    }

    /// Returns whether A and B are the same, A first to the function.
    fn same(
        &self,
        a: &ELispExp<B>,
        b: &ELispExp<B>,
        env: &Arc<Env<EditorState<B>>>,
        ctx: &EditorState<B>,
    ) -> Result<bool, EvalError<EditorState<B>>> {
        Ok(call_callable(&self.0, &[a.clone(), b.clone()], env.clone(), ctx)?.is_truthy())
    }
}

pub const MAPCONCAT_DOC: &str = "(mapconcat FUNCTION SEQUENCE &optional SEPARATOR): Call \
         FUNCTION on each element of SEQUENCE, a list, a vector or a string, whose characters \
         are passed as their codes, and return the strings it answers joined into one, with \
         SEPARATOR between them, nothing when it is nil. An answer of nil counts as an empty \
         string.\n\n\
         Example:\n\
         (mapconcat #'symbol-name '(a b c) \", \")   ; \"a, b, c\"";

primitive!(mapconcat, args, env, ctx, {
    if !(2..=3).contains(&args.len()) {
        return Err(arity(2, args.len()));
    }
    let separator = match args.get(2) {
        None => String::new(),
        Some(value) if value.is_nil() => String::new(),
        Some(ELispExp::String(text)) => text.to_string(),
        Some(other) => return Err(wrong_type("String", other)),
    };
    let (items, _) = sequence(&args[1], ctx)?;
    let mut joined = String::new();
    for (index, item) in items.into_iter().enumerate() {
        if index > 0 {
            joined.push_str(&separator);
        }
        match call_callable(&args[0], &[item], env.clone(), ctx)? {
            ELispExp::String(text) => joined.push_str(&text),
            value if value.is_nil() => {}
            other => return Err(wrong_type("String", &other)),
        }
    }
    Ok(ELispExp::string(joined))
});

pub const PLIST_GET_DOC: &str = "(plist-get PLIST PROP &optional PREDICATE): Return the value \
         after PROP in PLIST, a property list (PROP1 VALUE1 PROP2 VALUE2 ...), or nil when PROP \
         is not one of its properties. Properties are compared with `eq', or with PREDICATE, \
         called with a property of PLIST and PROP. A PLIST that is not a property list is read \
         as far as it is one, without an error.\n\n\
         Example:\n\
         (plist-get '(:width 80 :height 24) :height)   ; 24";

primitive!(plist_get, args, env, ctx, {
    if !(2..=3).contains(&args.len()) {
        return Err(arity(2, args.len()));
    }
    let test = Test::eq_or(args.get(2), &env)?;
    let mut cursor = args[0].clone();
    while let ELispExp::Cons(cell) = cursor {
        ctx.consume_fuel(1)?;
        let ELispExp::Cons(value) = &cell.cdr else {
            break;
        };
        if test.same(&cell.car, &args[1], &env, ctx)? {
            return Ok(value.car.clone());
        }
        cursor = value.cdr.clone();
    }
    Ok(ELispExp::nil())
});

pub const PLIST_PUT_DOC: &str = "(plist-put PLIST PROP VAL &optional PREDICATE): Return PLIST \
         with VAL as the value of PROP: in place of the value it had, or with PROP and VAL added \
         at the end. Properties are compared as in `plist-get'. The list is a new one, and PLIST \
         stays as it was: keep the value, as in (setq plist (plist-put plist PROP VAL)).\n\n\
         Example:\n\
         (plist-put '(:width 80) :height 24)   ; (:width 80 :height 24)";

primitive!(plist_put, args, env, ctx, {
    if !(3..=4).contains(&args.len()) {
        return Err(arity(3, args.len()));
    }
    let test = Test::eq_or(args.get(3), &env)?;
    let mut items = elements(&args[0], ctx)?;
    if items.len() % 2 != 0 {
        return Err(wrong_type("Property list", &args[0]));
    }
    let mut found = false;
    for pair in items.chunks_exact_mut(2) {
        if test.same(&pair[0], &args[1], &env, ctx)? {
            pair[1] = args[2].clone();
            found = true;
            break;
        }
    }
    if !found {
        items.push(args[1].clone());
        items.push(args[2].clone());
    }
    Ok(ELispExp::proper_list(items))
});

pub const ALIST_GET_DOC: &str = "(alist-get KEY ALIST &optional DEFAULT REMOVE TESTFN): Return \
         the value associated with KEY in ALIST, the cdr of its first element whose car is KEY, \
         or DEFAULT when there is none. Keys are compared with `eq', or with TESTFN, called with \
         a car of ALIST and KEY. REMOVE is taken and means nothing here: it is for `setf', which \
         this Lisp does not have.\n\n\
         Example:\n\
         (alist-get 'b '((a . 1) (b . 2)))            ; 2\n\
         (alist-get \"b\" '((\"b\" . 2)) nil nil #'equal) ; 2";

primitive!(alist_get, args, env, ctx, {
    if !(2..=5).contains(&args.len()) {
        return Err(arity(2, args.len()));
    }
    let test = Test::eq_or(args.get(4), &env)?;
    let (items, _) = args[1].split_list();
    for item in items {
        ctx.consume_fuel(1)?;
        // Elements that are not pairs are passed over, as `assq' passes them.
        let ELispExp::Cons(pair) = &item else {
            continue;
        };
        if test.same(&pair.car, &args[0], &env, ctx)? {
            return Ok(pair.cdr.clone());
        }
    }
    Ok(args.get(2).cloned().unwrap_or_else(ELispExp::nil))
});

pub const NREVERSE_DOC: &str = "(nreverse SEQUENCE): Return SEQUENCE, a list, a vector or a \
         string, reversed. In Emacs the list itself is reversed; here lists cannot be changed in \
         place, and the value is a new one, as `reverse' gives: use the value, as Emacs's manual \
         asks.\n\n\
         Example:\n\
         (setq items (nreverse items))";

primitive!(nreverse, args, _env, ctx, {
    exact_arity(args, 1)?;
    let (mut items, kind) = sequence(&args[0], ctx)?;
    items.reverse();
    rebuilt(items, kind)
});

pub const NCONC_DOC: &str = "(nconc &rest LISTS): Return the elements of LISTS one after the \
         other, in one list, the last of LISTS as its tail, which need not be a list. nil \
         arguments are passed over. In Emacs the lists themselves are joined; here they cannot \
         be changed in place, and the value is a new list, as `append' gives: use the value.\n\n\
         Example:\n\
         (setq items (nconc items (list 'last)))";

primitive!(nconc, args, _env, ctx, {
    let Some((last, before)) = args
        .iter()
        .rposition(|arg| !arg.is_nil())
        .map(|at| (&args[at], &args[..at]))
    else {
        return Ok(ELispExp::nil());
    };
    let mut items = Vec::new();
    for list in before {
        items.extend(elements(list, ctx)?);
    }
    Ok(ELispExp::improper_list(items, last.clone()))
});

/// `delete`, `remove`, `delq` and `remq`: SEQUENCE without the elements TEST
/// finds the same as ELT. Only lists when LISTS_ONLY.
fn without<B: BufferTrait>(
    args: &[ELispExp<B>],
    env: &Arc<Env<EditorState<B>>>,
    ctx: &EditorState<B>,
    test: &Test<B>,
    lists_only: bool,
) -> Result<ELispExp<B>, EvalError<EditorState<B>>> {
    exact_arity(args, 2)?;
    let (items, kind) = if lists_only {
        (elements(&args[1], ctx)?, Kind::List)
    } else {
        sequence(&args[1], ctx)?
    };
    let mut kept = Vec::with_capacity(items.len());
    for item in items {
        if !test.same(&args[0], &item, env, ctx)? {
            kept.push(item);
        }
    }
    rebuilt(kept, kind)
}

pub const DELETE_DOC: &str = "(delete ELT SEQUENCE): Return SEQUENCE, a list, a vector or a \
         string, without the elements `equal' to ELT; of a string, ELT is a character code. In \
         Emacs a list is changed in place; here it cannot be, and the value is a new list: use \
         the value, as in (setq items (delete x items)).\n\n\
         Example:\n\
         (delete \"b\" '(\"a\" \"b\" \"c\"))   ; (\"a\" \"c\")";

primitive!(delete, args, env, ctx, {
    let test = Test::named("equal", &env)?;
    without(args, &env, ctx, &test, false)
});

pub const REMOVE_DOC: &str = "(remove ELT SEQUENCE): Return a copy of SEQUENCE, a list, a \
         vector or a string, without the elements `equal' to ELT; of a string, ELT is a \
         character code.\n\n\
         Example:\n\
         (remove (string-to-char \"a\") \"banana\")   ; \"bnn\"";

primitive!(remove, args, env, ctx, {
    let test = Test::named("equal", &env)?;
    without(args, &env, ctx, &test, false)
});

pub const DELQ_DOC: &str = "(delq ELT LIST): Return LIST without the elements `eq' to ELT. In \
         Emacs the list is changed in place; here it cannot be, and the value is a new list: use \
         the value, as in (setq items (delq x items)).\n\n\
         Example:\n\
         (delq 'b '(a b c b))   ; (a c)";

primitive!(delq, args, env, ctx, {
    let test = Test::named("eq", &env)?;
    without(args, &env, ctx, &test, true)
});

pub const REMQ_DOC: &str = "(remq ELT LIST): Return a copy of LIST without the elements `eq' to \
         ELT.\n\n\
         Example:\n\
         (remq 'b '(a b c b))   ; (a c)";

primitive!(remq, args, env, ctx, {
    let test = Test::named("eq", &env)?;
    without(args, &env, ctx, &test, true)
});

pub const NUMBER_SEQUENCE_DOC: &str = "(number-sequence FROM &optional TO INC): Return the list \
         of numbers from FROM to TO, INC apart, 1 when INC is nil: FROM, FROM + INC, FROM + 2 * \
         INC, and so on while they do not pass TO, down when INC is negative. With TO nil or \
         equal to FROM, the list of FROM alone; with TO on the other side of FROM from where INC \
         goes, nil. An INC of 0 signals `args-out-of-range'.\n\n\
         Example:\n\
         (number-sequence 1 5)        ; (1 2 3 4 5)\n\
         (number-sequence 10 0 -5)    ; (10 5 0)";

primitive!(number_sequence, args, _env, ctx, {
    if !(1..=3).contains(&args.len()) {
        return Err(arity(1, args.len()));
    }
    let number = |value: &ELispExp<B>| match value {
        ELispExp::Number(n) => Ok(*n),
        other => Err(wrong_type("Number", other)),
    };
    let from = number(&args[0])?;
    let to = match args.get(1) {
        None => return Ok(ELispExp::proper_list(vec![args[0].clone()])),
        Some(to) if to.is_nil() => return Ok(ELispExp::proper_list(vec![args[0].clone()])),
        Some(to) => number(to)?,
    };
    if from == to {
        return Ok(ELispExp::proper_list(vec![args[0].clone()]));
    }
    let inc = match args.get(2) {
        Some(inc) if !inc.is_nil() => number(inc)?,
        _ => 1.0,
    };
    if inc == 0.0 {
        return Err(args::out_of_range(args));
    }
    // Each from FROM, not from the one before, as Emacs counts them: a
    // fractional INC does not add up its rounding.
    let mut numbers = Vec::new();
    let mut next = from;
    while (inc > 0.0 && next <= to) || (inc < 0.0 && next >= to) {
        ctx.consume_fuel(1)?;
        numbers.push(ELispExp::number(next));
        next = from + numbers.len() as f64 * inc;
    }
    Ok(ELispExp::proper_list(numbers))
});

/// Returns the character START, from ARGS at AT, of TEXT, as a byte offset:
/// 0 when absent or nil, and `args-out-of-range` outside the string.
fn start_in<B: BufferTrait>(
    text: &str,
    args: &[ELispExp<B>],
    at: usize,
) -> Result<usize, EvalError<EditorState<B>>> {
    match args.get(at) {
        None => Ok(0),
        Some(value) if value.is_nil() => Ok(0),
        Some(ELispExp::Number(n)) if n.fract() == 0.0 && *n >= 0.0 => text
            .char_indices()
            .map(|(byte, _)| byte)
            .chain(std::iter::once(text.len()))
            .nth(*n as usize)
            .ok_or_else(|| args::out_of_range(&[args[at - 1].clone(), args[at].clone()])),
        Some(ELispExp::Number(_)) => Err(args::out_of_range(&[
            args[at - 1].clone(),
            args[at].clone(),
        ])),
        Some(other) => Err(wrong_type("Integer", other)),
    }
}

pub const STRING_SEARCH_DOC: &str = "(string-search NEEDLE HAYSTACK &optional START-POS): Return \
         where in HAYSTACK the first occurrence of NEEDLE, a string as it is, begins, at or \
         after character START-POS, or nil. Case is matched exactly, and the match data is left \
         alone. A START-POS outside HAYSTACK signals `args-out-of-range'.\n\n\
         Example:\n\
         (string-search \"rs\" \"main.rs\")   ; 5";

primitive!(string_search, args, _env, ctx, {
    if !(2..=3).contains(&args.len()) {
        return Err(arity(2, args.len()));
    }
    let needle = args::text(args.first())?;
    let haystack = args::text(args.get(1))?;
    let from = start_in::<B>(&haystack, args, 2)?;
    let found = haystack[from..].find(&needle).map(|at| from + at);
    // By the bytes walked, a little over the characters where they are not
    // ASCII, rather than a second pass to count them.
    ctx.consume_fuel(walk_fuel(found.unwrap_or(haystack.len()) - from))?;
    Ok(found.map_or_else(ELispExp::nil, |at| {
        ELispExp::number(haystack[..at].chars().count() as f64)
    }))
});

pub const STRING_REPLACE_DOC: &str = "(string-replace FROM-STRING TO-STRING IN-STRING): Return \
         IN-STRING with every occurrence of FROM-STRING, a string as it is, replaced by \
         TO-STRING, the occurrences taken from the left without overlapping. Case is matched \
         exactly. An empty FROM-STRING signals `wrong-length-argument'.\n\n\
         Example:\n\
         (string-replace \"-\" \"_\" \"a-b-c\")   ; \"a_b_c\"";

primitive!(string_replace, args, _env, ctx, {
    exact_arity(args, 3)?;
    let from = args::text(args.first())?;
    let to = args::text(args.get(1))?;
    let text = args::text(args.get(2))?;
    if from.is_empty() {
        return Err(EvalError::Signal {
            symbol: ELispExp::symbol("wrong-length-argument".into()),
            data: ELispExp::proper_list(vec![ELispExp::number(0.0)]),
        });
    }
    ctx.consume_fuel(walk_fuel(text.chars().count()))?;
    Ok(ELispExp::string(text.replace(&from, &to)))
});

/// The interpreter's special forms, which are neither functions nor macros
/// and which `fboundp` answers t for, as Emacs answers for its own.
const SPECIAL_FORMS: &[&str] = &[
    "and",
    "backquote",
    "catch",
    "cond",
    "condition-case",
    "defconst",
    "defmacro",
    "defun",
    "defvar",
    "dolist",
    "dotimes",
    "fiber",
    "function",
    "if",
    "lambda",
    "let",
    "let*",
    "or",
    "prog1",
    "prog2",
    "progn",
    "quote",
    "setq",
    "spawn",
    "unless",
    "unwind-protect",
    "when",
    "while",
    "yield",
];

pub const FBOUNDP_DOC: &str = "(fboundp SYMBOL): Return t if SYMBOL names something that can be \
         called: a function, a macro, or one of the special forms of the Lisp, such as `if'; \
         nil otherwise.\n\n\
         Example:\n\
         (when (fboundp 'treesit-available-p) (treesit-available-p))";

primitive!(fboundp, args, env, _ctx, {
    exact_arity(args, 1)?;
    let name = match &args[0] {
        ELispExp::Symbol(name) if !args[0].is_nil() => name.clone(),
        value if value.is_nil() => return Ok(ELispExp::nil()),
        other => return Err(wrong_type("Symbol", other)),
    };
    Ok(ELispExp::boolean(
        env.get_function(&name).is_some()
            || env.get_macro(&name).is_some()
            || SPECIAL_FORMS.contains(&name.as_str()),
    ))
});

/// Registers the functions on lists and strings, and `fboundp`.
///
/// Called by [`super::install_primitives`].
pub(super) fn install<B: BufferTrait>(into: &Registry<B>) {
    into.function("mapconcat", mapconcat, MAPCONCAT_DOC);
    into.function("plist-get", plist_get, PLIST_GET_DOC);
    into.function("plist-put", plist_put, PLIST_PUT_DOC);
    into.function("alist-get", alist_get, ALIST_GET_DOC);
    into.function("nreverse", nreverse, NREVERSE_DOC);
    into.function("nconc", nconc, NCONC_DOC);
    into.function("delete", delete, DELETE_DOC);
    into.function("remove", remove, REMOVE_DOC);
    into.function("delq", delq, DELQ_DOC);
    into.function("remq", remq, REMQ_DOC);
    into.function("number-sequence", number_sequence, NUMBER_SEQUENCE_DOC);
    into.function("string-search", string_search, STRING_SEARCH_DOC);
    into.function("string-replace", string_replace, STRING_REPLACE_DOC);
    into.function("fboundp", fboundp, FBOUNDP_DOC);
}
