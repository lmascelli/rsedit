//! `compare-texts`: the blocks by which two texts differ, each a string or
//! the text of a buffer.
//!
//! Design: `doc/architettura-editor.typ, <confronto>`.
use super::*;
use crate::text::compare::{Blanks, Block, Options, Unit, compare};

/// How many steps of the search are worth one unit of fuel: a step takes a
/// few nanoseconds, a unit of evaluation about 110.
const STEPS_PER_FUEL: usize = 32;

/// The fuel each block answered costs: a list of eight numbers.
const FUEL_PER_BLOCK: u32 = 8;

/// The keywords `compare-texts` takes.
const COMPARE_KEYWORDS: &[&str] = &[":ignore-space", ":ignore-case"];

/// One of the two texts, and where it begins in the buffer it was read from:
/// at the start of its first line, for a string.
struct Text {
    text: String,
    /// The position of its first character.
    from: usize,
    /// The line of its first character, counted from 0.
    line: usize,
}

/// Returns the text ARG gives: a string is its own, and a list (BUFFER
/// &optional START END) is what the buffer has between the two, or in the
/// part that narrowing leaves.
fn text_arg<B: BufferTrait>(
    arg: &ELispExp<B>,
    ctx: &EditorState<B>,
) -> Result<Text, EvalError<EditorState<B>>> {
    let refused = || EvalError::WrongArgumentType {
        expected: "String or (BUFFER &optional START END)".into(),
        got: arg.clone(),
    };
    if let ELispExp::String(text) = arg {
        return Ok(Text {
            text: text.to_string(),
            from: 0,
            line: 0,
        });
    }
    let parts = args::list(arg);
    let name = match parts.first() {
        Some(ELispExp::String(name)) | Some(ELispExp::Symbol(name)) => name.to_string(),
        _ => return Err(refused()),
    };
    let bound = |index: usize| match parts.get(index) {
        None => Ok(None),
        Some(value) if value.is_nil() => Ok(None),
        Some(ELispExp::Number(at)) if at.is_finite() => Ok(Some(at.max(0.0) as usize)),
        Some(_) => Err(refused()),
    };
    let (start, end) = (bound(1)?, bound(2)?);
    if parts.len() > 3 {
        return Err(refused());
    }
    ctx.with_buffer(&name, |buf| {
        let end = end.map_or(buf.zv(), |end| end.min(buf.text.len()));
        let start = start.map_or(buf.begv(), |start| start.min(end));
        Text {
            text: buf.text.slice(start, end),
            from: start,
            line: buf.text.cursor_1d_to_2d(start).0,
        }
    })
    .ok_or_else(|| EvalError::RuntimeMessage(format!("compare-texts: no buffer called {name}")))
}

/// Returns the unit ARG names, a line when there is none.
fn unit_arg<B: BufferTrait>(arg: Option<&ELispExp<B>>) -> Result<Unit, EvalError<EditorState<B>>> {
    match args::optional_name(arg, "line, word or char")?.as_deref() {
        None | Some("line") => Ok(Unit::Line),
        Some("word") => Ok(Unit::Word),
        Some("char") => Ok(Unit::Char),
        Some(_) => Err(EvalError::WrongArgumentType {
            expected: "line, word or char".into(),
            got: arg.cloned().unwrap_or_else(ELispExp::nil),
        }),
    }
}

/// Returns which blanks count when ARG is the value of `:ignore-space`.
fn blanks_arg<B: BufferTrait>(
    arg: Option<&ELispExp<B>>,
) -> Result<Blanks, EvalError<EditorState<B>>> {
    match args::optional_name(arg, "trailing, change or all")?.as_deref() {
        None => Ok(Blanks::Count),
        Some("trailing") => Ok(Blanks::Trailing),
        Some("change") => Ok(Blanks::Amount),
        Some("all") => Ok(Blanks::Ignored),
        Some(_) => Err(EvalError::WrongArgumentType {
            expected: "trailing, change or all".into(),
            got: arg.cloned().unwrap_or_else(ELispExp::nil),
        }),
    }
}

/// Returns BLOCK as Lisp sees it: where it is in OLD and in NEW, and, when
/// LINES, the line it begins at and how many it takes in each.
fn block_form<B: BufferTrait>(block: &Block, old: &Text, new: &Text, lines: bool) -> ELispExp<B> {
    let mut numbers = vec![
        old.from + block.old.from,
        old.from + block.old.to,
        new.from + block.new.from,
        new.from + block.new.to,
    ];
    if lines {
        numbers.extend([
            old.line + block.old.first + 1,
            block.old.count,
            new.line + block.new.first + 1,
            block.new.count,
        ]);
    }
    ELispExp::proper_list(
        numbers
            .into_iter()
            .map(|number| ELispExp::number(number as f64))
            .collect(),
    )
}

pub const COMPARE_TEXTS_DOC: &str = "(compare-texts OLD NEW &optional UNIT &key :ignore-space \
         :ignore-case): Return the blocks by which NEW differs from OLD, in order, nil when they \
         are the same. Each text is a string, or a list (BUFFER &optional START END). A block is \
         (OLD-START OLD-END NEW-START NEW-END), positions; by lines, OLD-LINE OLD-COUNT NEW-LINE \
         NEW-COUNT follow. A part with nothing in it is where the other text has more. UNIT is \
         line, the default, word or char. :ignore-space is trailing, change or all, as the \
         options of diff; :ignore-case t takes upper and lower case as the same.\n\n\
         Example:\n\
         (compare-texts \"a\\nb\\n\" \"a\\nc\\nd\\n\") => ((2 4 2 6 2 1 2 2))";

primitive!(compare_texts, args, _env, ctx, {
    let (positional, keywords) =
        args::with_keywords("compare-texts", args, 2, 3, COMPARE_KEYWORDS)?;
    let options = Options {
        unit: unit_arg(positional.get(2))?,
        blanks: blanks_arg(keywords.get(":ignore-space"))?,
        fold_case: keywords
            .get(":ignore-case")
            .is_some_and(|value| value.is_truthy()),
    };
    let old = text_arg(&positional[0], ctx)?;
    let new = text_arg(&positional[1], ctx)?;
    // The walk that cuts the texts in units, and then the search as it goes:
    // what it costs depends on how much the two differ, and a C-g stops it.
    ctx.consume_fuel(walk_fuel(old.text.len() + new.text.len()))?;
    let blocks = compare(&old.text, &new.text, options, &mut |steps| {
        let fuel = u32::try_from(steps.div_ceil(STEPS_PER_FUEL)).unwrap_or(u32::MAX);
        ctx.consume_fuel(fuel)
    })?;
    let count = u32::try_from(blocks.len()).unwrap_or(u32::MAX);
    ctx.consume_fuel(count.saturating_mul(FUEL_PER_BLOCK))?;
    let lines = options.unit == Unit::Line;
    Ok(ELispExp::proper_list(
        blocks
            .iter()
            .map(|block| block_form(block, &old, &new, lines))
            .collect(),
    ))
});

/// Registers `compare-texts`.
///
/// Called by [`super::install_primitives`].
pub(super) fn install<B: BufferTrait>(into: &Registry<B>) {
    into.function("compare-texts", compare_texts, COMPARE_TEXTS_DOC);
}
