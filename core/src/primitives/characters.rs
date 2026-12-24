//! Unicode lookups, scalar values and UTF-8 conversion for Lisp.
//! Design: `doc/architettura-editor.typ, <mod-characters>`.
use super::*;
use std::sync::LazyLock;

// Unicode 1.0 names are frozen. Extracted from Unicode 17.0 UnicodeData.txt
// (see core/data/LICENSE-UNICODE) with:
// awk -F';' '$11 != "" {print $1 ";" $11}' UnicodeData.txt
static OLD_NAMES: LazyLock<Vec<(char, &str)>> = LazyLock::new(|| {
    include_str!("../../data/Unicode1Names.txt")
        .lines()
        .map(|line| {
            let (hex, name) = line.split_once(';').unwrap();
            (
                char::from_u32(u32::from_str_radix(hex, 16).unwrap()).unwrap(),
                // The old name BELL now belongs to U+1F514.
                if hex == "0007" { "BELL (BEL)" } else { name },
            )
        })
        .collect()
});

fn unicode_name(c: char) -> Option<String> {
    // unicode_names2 derives CJK and Hangul names but skips the two
    // Tangut ranges encoded as First/Last pairs in UnicodeData.txt.
    match c {
        '\u{17000}'..='\u{187ff}' | '\u{18d00}'..='\u{18d1e}' => {
            Some(format!("TANGUT IDEOGRAPH-{:X}", c as u32))
        }
        _ => unicode_names2::name(c).map(|name| name.to_string()),
    }
}

// Build once, only when a name is requested or completed. A sorted table
// gives both exact lookup and a prefix range without scanning on each key.
static NAMES: LazyLock<Vec<(String, char)>> = LazyLock::new(|| {
    let mut names = Vec::new();
    for c in char::MIN..=char::MAX {
        if let Some(name) = unicode_name(c) {
            // Emacs also accepts the traditional spelling of Greek lambda.
            if let Some(stem) = name.strip_suffix(" LAMDA") {
                names.push((format!("{stem} LAMBDA"), c));
            }
            names.push((name, c));
        }
    }
    names.extend(OLD_NAMES.iter().map(|&(c, name)| (name.to_owned(), c)));
    // Stable sort keeps the current name when an old one collides.
    names.sort_by(|a, b| a.0.cmp(&b.0));
    names.dedup_by(|a, b| a.0 == b.0);
    names
});

fn scalar(n: f64) -> Option<char> {
    if n >= 0.0 && n.fract() == 0.0 {
        char::from_u32(n as u32)
    } else {
        None
    }
}

const CHAR_TO_STRING_DOC: &str = "(char-to-string CODE): Return the one-character string for the \
    integer Unicode scalar CODE, or nil for an invalid code.";

primitive!(char_to_string, args, _env, _ctx, {
    exact_arity(args, 1)?;
    let c = match &args[0] {
        ELispExp::Number(n) => scalar(*n),
        _ => None,
    };
    Ok(c.map_or_else(ELispExp::nil, |c| ELispExp::string(c.to_string())))
});

const CHAR_EQUAL_DOC: &str = "(char-equal C1 C2): Return t if C1 and C2 are the same \
    character, or the same but for case while `case-fold-search' is non-nil, as the searches \
    compare them; nil otherwise.\n\n\
    Example:\n\
    (char-equal 97 65)                               ; t\n\
    (let ((case-fold-search nil)) (char-equal 97 65)) ; nil";

/// Returns ARG as a character, or `wrong-type-argument` for anything that
/// is not the code of one.
fn character<B: BufferTrait>(arg: &ELispExp<B>) -> Result<char, EvalError<EditorState<B>>> {
    match arg {
        ELispExp::Number(n) => scalar(*n),
        _ => None,
    }
    .ok_or_else(|| EvalError::WrongArgumentType {
        expected: "Character".into(),
        got: arg.clone(),
    })
}

primitive!(char_equal, args, env, _ctx, {
    exact_arity(args, 2)?;
    let (a, b) = (character(&args[0])?, character(&args[1])?);
    let fold = crate::feature::isearch::case_fold(&env);
    Ok(ELispExp::boolean(crate::text::search::chars_equal(
        a, b, fold,
    )))
});

const STRING_TO_CHAR_DOC: &str = "(string-to-char STRING): Return the Unicode code of the first \
    character in STRING, or zero for an empty string.";

primitive!(string_to_char, args, _env, _ctx, {
    exact_arity(args, 1)?;
    let s = args::text(args.first())?;
    Ok(ELispExp::number(
        s.chars().next().map_or(0, u32::from) as f64
    ))
});

const UTF8_BYTES_DOC: &str =
    "(utf8-bytes STRING): Return the UTF-8 bytes of STRING as a list of integers.";

primitive!(utf8_bytes, args, _env, ctx, {
    exact_arity(args, 1)?;
    let text = args::text(args.first())?;
    ctx.consume_fuel(text.len() as u32)?;
    Ok(ELispExp::proper_list(
        text.bytes().map(|b| ELispExp::number(b as f64)).collect(),
    ))
});

const UTF8_DECODE_DOC: &str = "(utf8-decode BYTES): Decode a list of byte values as UTF-8. \
    Return nil for an invalid byte or malformed UTF-8.";

primitive!(utf8_decode, args, _env, ctx, {
    exact_arity(args, 1)?;
    let mut bytes = Vec::new();
    let mut rest = &args[0];
    while let ELispExp::Cons(cell) = rest {
        ctx.consume_fuel(1)?;
        match &cell.car {
            ELispExp::Number(n) if (0.0..=255.0).contains(n) && n.fract() == 0.0 => {
                bytes.push(*n as u8)
            }
            _ => return Ok(ELispExp::nil()),
        }
        rest = &cell.cdr;
    }
    if !rest.is_nil() {
        return Ok(ELispExp::nil());
    }
    Ok(String::from_utf8(bytes).map_or_else(|_| ELispExp::nil(), ELispExp::string))
});

const UNICODE_CHARACTER_NAME_DOC: &str = "(unicode-character-name CODE): Return the Unicode name \
    of CODE, falling back to its historical name, or nil if unknown.";

primitive!(unicode_character_name, args, _env, _ctx, {
    exact_arity(args, 1)?;
    let Some(c) = (match &args[0] {
        ELispExp::Number(n) => scalar(*n),
        _ => None,
    }) else {
        return Ok(ELispExp::nil());
    };
    let name = unicode_name(c).or_else(|| {
        let index = OLD_NAMES.binary_search_by_key(&c, |entry| entry.0).ok()?;
        Some(OLD_NAMES[index].1.to_owned())
    });
    Ok(name.map_or_else(ELispExp::nil, ELispExp::string))
});

const UNICODE_CHARACTER_CODE_DOC: &str = "(unicode-character-code NAME &optional IGNORE-CASE): \
    Return the Unicode code of NAME or nil. With IGNORE-CASE, accept lowercase letters.";

primitive!(unicode_character_code, args, _env, _ctx, {
    if !(1..=2).contains(&args.len()) {
        return Err(EvalError::WrongNumberOfArguments {
            expected: args.len().clamp(1, 2),
            got: args.len(),
        });
    }
    let mut name = args::text(args.first())?;
    if args.get(1).is_some_and(ELispExp::is_truthy) {
        name.make_ascii_uppercase();
    }
    Ok(match NAMES.binary_search_by(|entry| entry.0.cmp(&name)) {
        Ok(index) => ELispExp::number(NAMES[index].1 as u32 as f64),
        Err(_) => ELispExp::nil(),
    })
});

const UNICODE_NAME_CANDIDATES_DOC: &str = "(unicode-name-candidates PREFIX LIMIT): Return up to \
    LIMIT Unicode names starting with PREFIX, in alphabetical order. Case matters.";

primitive!(unicode_name_candidates, args, _env, ctx, {
    exact_arity(args, 2)?;
    let prefix = args::text(args.first())?;
    let limit = match &args[1] {
        ELispExp::Number(n) if *n >= 0.0 && n.fract() == 0.0 => *n as usize,
        _ => return Err(args::out_of_range(args)),
    };
    let start = NAMES.partition_point(|(name, _)| name < &prefix);
    let mut items = Vec::new();
    for (name, _) in NAMES[start..].iter().take(limit) {
        if !name.starts_with(&prefix) {
            break;
        }
        ctx.consume_fuel(1)?;
        items.push(ELispExp::string(name.clone()));
    }
    Ok(ELispExp::proper_list(items))
});

pub(super) fn install<B: BufferTrait>(into: &Registry<B>) {
    into.function("char-equal", char_equal, CHAR_EQUAL_DOC);
    into.function("char-to-string", char_to_string, CHAR_TO_STRING_DOC);
    into.function("string-to-char", string_to_char, STRING_TO_CHAR_DOC);
    into.function("utf8-bytes", utf8_bytes, UTF8_BYTES_DOC);
    into.function("utf8-decode", utf8_decode, UTF8_DECODE_DOC);
    into.function(
        "unicode-character-name",
        unicode_character_name,
        UNICODE_CHARACTER_NAME_DOC,
    );
    into.function(
        "unicode-character-code",
        unicode_character_code,
        UNICODE_CHARACTER_CODE_DOC,
    );
    into.function(
        "unicode-name-candidates",
        unicode_name_candidates,
        UNICODE_NAME_CANDIDATES_DOC,
    );
}
