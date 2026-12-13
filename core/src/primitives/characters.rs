//! Unicode character names for Lisp. Lookup and completion use the same
//! spelling table so that every candidate can be passed to char-from-name.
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
                name,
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
    names.push(("BELL (BEL)".into(), '\x07'));
    // Stable sort keeps the current name when an old one collides (BELL).
    names.sort_by(|a, b| a.0.cmp(&b.0));
    names.dedup_by(|a, b| a.0 == b.0);
    names
});

const CHAR_TO_NAME_DOC: &str = "(char-to-name CHAR): Return the Unicode name of CHAR. \
    CHAR can be an integer code point or a one-character string. Use the old Unicode \
    name when there is no current name. Return nil for an unnamed or invalid character.\n\n\
    (char-to-name 65) => \"LATIN CAPITAL LETTER A\"";

primitive!(char_to_name, args, _env, _ctx, {
    exact_arity(args, 1)?;
    let c = match &args[0] {
        ELispExp::Number(n) if *n >= 0.0 && n.fract() == 0.0 => char::from_u32(*n as u32),
        ELispExp::String(s) => {
            let mut chars = s.chars();
            chars.next().filter(|_| chars.next().is_none())
        }
        _ => None,
    };
    let Some(c) = c else {
        return Ok(ELispExp::nil());
    };
    let name = unicode_name(c).or_else(|| {
        let index = OLD_NAMES.binary_search_by_key(&c, |entry| entry.0).ok()?;
        Some(OLD_NAMES[index].1.to_owned())
    });
    Ok(name.map_or_else(ELispExp::nil, ELispExp::string))
});

const CHAR_FROM_NAME_DOC: &str = "(char-from-name &optional NAME IGNORE-CASE): Return the numeric \
    Unicode code point named by NAME, or nil if unknown. A non-nil IGNORE-CASE allows \
    lower-case letters.\n\n\
    With no arguments, return a function for minibuffer-read. It takes a prefix and \
    returns up to 256 matching names in alphabetical order, ignoring case.\n\n\
    (char-from-name \"SNOWMAN\") => 9731\n\
    (funcall (char-from-name) \"snowm\")";

primitive!(char_from_name, args, _env, _ctx, {
    if args.is_empty() {
        return Ok(ELispExp::primitive(
            complete_char_name,
            Some("(complete-char-name PREFIX): Complete Unicode names ignoring case.".into()),
        ));
    }
    if args.len() > 2 {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 2,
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

primitive!(complete_char_name, args, _env, ctx, {
    exact_arity(args, 1)?;
    let mut prefix = args::text(args.first())?;
    prefix.make_ascii_uppercase();
    let start = NAMES.partition_point(|(name, _)| name < &prefix);
    // An empty prompt would otherwise allocate the entire Unicode database
    // as a Lisp list. The minibuffer requests a fresh list on every edit.
    let items: Vec<_> = NAMES[start..]
        .iter()
        .take_while(|(name, _)| name.starts_with(&prefix))
        .take(256)
        .map(|(name, _)| ELispExp::string(name.clone()))
        .collect();
    ctx.consume_fuel(items.len() as u32)?;
    Ok(ELispExp::proper_list(items))
});

pub(super) fn install<B: BufferTrait>(into: &Registry<B>) {
    into.function("char-from-name", char_from_name, CHAR_FROM_NAME_DOC);
    into.function("char-to-name", char_to_name, CHAR_TO_NAME_DOC);
}
