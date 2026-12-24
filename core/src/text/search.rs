//! Finding text: what to look for ([`Pattern`]), the next match from a
//! position, every match in one pass ([`Pattern::scan`]), or in the part of
//! a text a narrowed buffer leaves accessible ([`Part`]), and the regular
//! expressions `string-match` compiles once. Positions are characters; the
//! regexp engine's bytes are converted here, and nowhere else.
//!
//! Design: `doc/architettura-editor.typ, <ricerca>`.
use crate::buffer::{BufferTrait, Utf8Text};
use regex::{Regex, RegexBuilder};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

/// One match, in character offsets, together with what its groups captured.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Match {
    pub start: usize,
    pub end: usize,
    /// What each capture group matched, group 0 being the whole match. Empty
    /// for a literal pattern, which has no groups -- so a `\1` in a literal
    /// replacement expands to nothing rather than to something arbitrary.
    pub groups: Vec<Option<String>>,
}

impl Match {
    /// Returns a match from START to END with no groups, as a literal finds.
    fn literal(start: usize, end: usize) -> Self {
        Self {
            start,
            end,
            groups: Vec::new(),
        }
    }

    /// Returns whether this match covers no characters.
    ///
    /// A regexp like `x*` matches the empty string anywhere: a loop over
    /// matches has to step past an empty one by hand, or it stays on one
    /// position for ever.
    pub fn is_empty(&self) -> bool {
        self.start == self.end
    }
}

/// What to look for.
#[derive(Clone, Debug)]
pub enum Pattern {
    /// A plain string, compared character by character.
    Literal { chars: Vec<char>, fold: bool },
    /// A regular expression, compiled once and reused for every step of a
    /// replace loop.
    Regex(Regex),
}

impl Pattern {
    /// Compiles SOURCE, as a regexp when REGEXP is set and as a literal
    /// string otherwise, folding case when FOLD is set.
    ///
    /// The empty pattern is refused: it would match at every position, so a
    /// search would never move and a replace would never end.
    pub fn new(source: &str, regexp: bool, fold: bool) -> Result<Self, String> {
        if source.is_empty() {
            return Err("Searching for the empty string would never finish".into());
        }
        if regexp {
            // `multi_line`, so that `^` and `$` mean the beginning and end of
            // a line, as anyone typing a pattern into an editor expects.
            RegexBuilder::new(source)
                .case_insensitive(fold)
                .multi_line(true)
                .build()
                .map(Pattern::Regex)
                .map_err(|why| format!("Invalid regexp: {why}"))
        } else {
            Ok(Pattern::Literal {
                chars: source.chars().collect(),
                fold,
            })
        }
    }

    /// Returns the first match that starts at or after FROM and ends at or
    /// before LIMIT.
    ///
    /// LIMIT is what confines a replace to the region: the caller passes the
    /// region's end rather than the buffer's. A regexp is matched against the
    /// text up to LIMIT, as Emacs matches against a search's bound, so that
    /// `a+` finds the `aa` of a region that ends inside `aaaa` rather than
    /// nothing; there `$` and `\b` see LIMIT as the end of the text.
    pub fn search_forward<B: BufferTrait>(
        &self,
        text: &B,
        from: usize,
        limit: usize,
    ) -> Option<Match> {
        let limit = limit.min(text.len());
        if from > limit {
            return None;
        }
        match self {
            Pattern::Literal { chars, fold } => {
                // Inclusive: a match may start at the last possible offset --
                // "ab" in "ab" starts at 0, which is `limit - len`.
                let last_start = limit.checked_sub(chars.len())?;
                (from..=last_start)
                    .find(|&start| matches_at(text, start, chars, *fold))
                    .map(|start| Match::literal(start, start + chars.len()))
            }
            Pattern::Regex(regex) => {
                // `regex` matches a `&str`: the text's UTF-8 copy, made once
                // for every search of this text until it changes, cut at
                // LIMIT. Copying it at each search cost a key of an
                // incremental search the whole text up to LIMIT.
                let copy = text.utf8();
                let haystack = &copy.as_str()[..copy.byte_of(limit)?];
                // `captures_at` rather than a slice from FROM: it starts at the
                // given byte while still seeing what came before it, so `^`
                // and a look-behind mean what they should.
                let byte_from = copy.byte_of(from)?;
                let captures = regex.captures_at(haystack, byte_from)?;
                Some(to_match(&copy, &captures))
            }
        }
    }

    /// Returns the last match that ends at or before TO and starts at or after
    /// FLOOR.
    pub fn search_backward<B: BufferTrait>(
        &self,
        text: &B,
        to: usize,
        floor: usize,
    ) -> Option<Match> {
        let to = to.min(text.len());
        if floor > to {
            return None;
        }
        match self {
            Pattern::Literal { chars, fold } => {
                let last_start = to.checked_sub(chars.len())?;
                (floor..=last_start)
                    .rev()
                    .find(|&start| matches_at(text, start, chars, *fold))
                    .map(|start| Match::literal(start, start + chars.len()))
            }
            Pattern::Regex(regex) => {
                // The engine only searches forwards, so the last match is
                // found by walking every one and keeping the final one: over
                // one copy of the text up to TO, in one pass, with the offsets
                // of the one kept turned into characters at the end. A copy
                // per step made the walk quadratic in the length of the text;
                // the copy is the text's, shared by every search until it
                // changes.
                let copy = text.utf8();
                let haystack = &copy.as_str()[..copy.byte_of(to)?];
                let mut at = copy.byte_of(floor)?;
                let mut best = None;
                while at <= haystack.len() {
                    let Some(captures) = regex.captures_at(haystack, at) else {
                        break;
                    };
                    let whole = captures.get(0).expect("a capture set has a group zero");
                    at = if whole.is_empty() {
                        match haystack[whole.end()..].chars().next() {
                            Some(c) => whole.end() + c.len_utf8(),
                            None => haystack.len() + 1,
                        }
                    } else {
                        whole.end()
                    };
                    best = Some(captures);
                }
                best.map(|captures| to_match(&copy, &captures))
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Scanning for every match
// ---------------------------------------------------------------------------
//
// One pass over a text already copied, with each match's line worked out as
// the pass goes by -- where `search_forward` in a loop would copy the text once
// per match.

/// One match, with where it sits in the text it was found in. Offsets are
/// characters, as everywhere in the editor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    /// Character offsets of the match in the whole text.
    pub start: usize,
    pub end: usize,
    /// Line the match begins on, counting from 1 -- the numbering `goto-line`
    /// takes, so the two compose.
    pub line: usize,
    /// Character column the match begins at, counting from 0, like
    /// `current-column`.
    pub column: usize,
    /// The whole line the match begins on, without its newline. What a view
    /// shows, so that showing one costs no further reading of the text.
    pub line_text: String,
    /// What each group captured, group 0 being the whole match. Empty for a
    /// literal pattern, which has none.
    pub groups: Vec<Option<String>>,
}

impl Found {
    /// Returns where the match starts within [`Found::line_text`], in
    /// characters: [`Found::column`], named for what a view does with it.
    pub fn in_line(&self) -> usize {
        self.column
    }

    /// Returns where the match ends within [`Found::line_text`], clamped to
    /// it: a match may run past the end of its first line.
    pub fn end_in_line(&self) -> usize {
        let length = self.line_text.chars().count();
        (self.column + (self.end - self.start)).min(length)
    }
}

/// What a scan found, and whether a limit stopped it before the end. A caller
/// that ignores `truncated` shows a partial list as though it were everything.
#[derive(Clone, Debug, Default)]
pub struct Scan {
    pub found: Vec<Found>,
    pub truncated: bool,
}

/// Walks a string once, turning byte offsets into character offsets, lines and
/// columns as it goes. Matches arrive in order, so the cursor only moves
/// forward, and a whole scan counts each character once.
struct Cursor<'a> {
    haystack: &'a str,
    byte: usize,
    chars: usize,
    line: usize,
    /// Byte offset of the first character of the line the cursor is on.
    line_start: usize,
    /// Characters between the start of the line and the cursor, counted as
    /// the cursor moves: counted again at every match, one long line with
    /// many matches cost its length once per match.
    column: usize,
}

impl<'a> Cursor<'a> {
    /// Returns a cursor at the start of HAYSTACK.
    fn new(haystack: &'a str) -> Self {
        Self {
            haystack,
            byte: 0,
            chars: 0,
            line: 1,
            line_start: 0,
            column: 0,
        }
    }

    /// Moves to BYTE, which must be at or after the cursor.
    fn advance_to(&mut self, byte: usize) {
        for (at, c) in self.haystack[self.byte..byte].char_indices() {
            self.chars += 1;
            if c == '\n' {
                self.line += 1;
                self.line_start = self.byte + at + c.len_utf8();
                self.column = 0;
            } else {
                self.column += 1;
            }
        }
        self.byte = byte;
    }

    /// Returns how many characters lie between the start of this line and the
    /// cursor.
    fn column(&self) -> usize {
        self.column
    }

    /// Returns the line the cursor is on, without its newline.
    fn line_text(&self) -> &'a str {
        let rest = &self.haystack[self.line_start..];
        match rest.find('\n') {
            Some(at) => &rest[..at],
            None => rest,
        }
    }
}

impl Pattern {
    /// Returns every match in HAYSTACK, in order, at most LIMIT of them.
    ///
    /// Matches do not overlap: the scan resumes at the end of the one it
    /// found, and one character past an empty one, or a pattern like `x*`
    /// would keep it at one position for ever.
    pub fn scan(&self, haystack: &str, limit: usize) -> Scan {
        let mut scan = Scan::default();
        if limit == 0 || haystack.is_empty() {
            return scan;
        }
        let mut cursor = Cursor::new(haystack);
        // The line whose text was last built, so that twenty matches on one
        // line do not cost twenty walks to its end.
        let mut cached: Option<(usize, String)> = None;
        let mut at = 0usize;
        while at <= haystack.len() {
            let Some((start, end, groups)) = self.next_match(haystack, at) else {
                break;
            };
            if scan.found.len() >= limit {
                scan.truncated = true;
                break;
            }
            cursor.advance_to(start);
            let column = cursor.column();
            let line = cursor.line;
            let line_text = match &cached {
                Some((cached_line, text)) if *cached_line == line => text.clone(),
                _ => {
                    let text = cursor.line_text().to_string();
                    cached = Some((line, text.clone()));
                    text
                }
            };
            let start_chars = cursor.chars;
            let end_chars = start_chars + haystack[start..end].chars().count();
            scan.found.push(Found {
                start: start_chars,
                end: end_chars,
                line,
                column,
                line_text,
                groups,
            });
            // Past this match, and past *something* when it was empty.
            at = if end > start {
                end
            } else {
                match haystack[end..].chars().next() {
                    Some(c) => end + c.len_utf8(),
                    None => break,
                }
            };
        }
        scan
    }

    /// Returns where each match in HAYSTACK starts, in characters and in
    /// order, as [`Pattern::scan`] finds them, at most LIMIT of them, with
    /// whether there were more; `None` when KEEP_GOING, asked before each
    /// match, answers false.
    ///
    /// What counting needs, and no more: no line, no column, no text copied
    /// for each match.
    pub fn starts(
        &self,
        haystack: &str,
        limit: usize,
        keep_going: impl Fn() -> bool,
    ) -> Option<(Vec<usize>, bool)> {
        let mut starts = Vec::new();
        // The characters before `counted_to`, a byte: each is counted once.
        let (mut counted_to, mut chars) = (0usize, 0usize);
        let mut at = 0usize;
        while at <= haystack.len() {
            if !keep_going() {
                return None;
            }
            let Some((start, end, _)) = self.next_match(haystack, at) else {
                break;
            };
            if starts.len() >= limit {
                return Some((starts, true));
            }
            chars += haystack[counted_to..start].chars().count();
            counted_to = start;
            starts.push(chars);
            at = if end > start {
                end
            } else {
                match haystack[end..].chars().next() {
                    Some(c) => end + c.len_utf8(),
                    None => break,
                }
            };
        }
        Some((starts, false))
    }

    /// Returns every match within PART, as [`Pattern::scan`] finds them in
    /// a whole text: offsets in the whole text, lines counted from its
    /// first, each match's whole line, at most LIMIT of them.
    pub fn scan_part(&self, part: &Part, limit: usize) -> Scan {
        let mut scan = self.scan(&part.text, limit.saturating_add(part.slack()));
        scan.found.retain_mut(|found| {
            found.start += part.start;
            found.end += part.start;
            found.line += part.line;
            part.from <= found.start && found.end <= part.to
        });
        // Asked for more than LIMIT, for those outside the part: past
        // LIMIT once they are dropped, there were more than it.
        if scan.found.len() > limit {
            scan.found.truncate(limit);
            scan.truncated = true;
        }
        scan
    }

    /// Returns where each match within PART starts, as [`Pattern::starts`]
    /// does for a whole text, in offsets of the whole text. The text is
    /// matched up to the part's end, as [`Pattern::search_forward`] matches
    /// it up to its limit, so that what is counted is what a search finds.
    pub fn starts_part(
        &self,
        part: &Part,
        limit: usize,
        keep_going: impl Fn() -> bool,
    ) -> Option<(Vec<usize>, bool)> {
        // Nothing to cut when the part reaches the end of what was copied,
        // as a buffer not narrowed does.
        let cut = if part.to == part.end {
            part.text.len()
        } else {
            char_to_byte(&part.text, part.to - part.start).unwrap_or(part.text.len())
        };
        let before = part.from - part.start;
        let (mut starts, mut truncated) = self.starts(
            &part.text[..cut],
            limit.saturating_add(before + 1),
            keep_going,
        )?;
        starts.retain_mut(|start| {
            *start += part.start;
            *start >= part.from
        });
        if starts.len() > limit {
            starts.truncate(limit);
            truncated = true;
        }
        Some((starts, truncated))
    }

    /// Returns the next match at or after byte FROM, as (start, end, groups)
    /// in bytes.
    fn next_match(
        &self,
        haystack: &str,
        from: usize,
    ) -> Option<(usize, usize, Vec<Option<String>>)> {
        match self {
            Pattern::Regex(regex) => {
                // `captures_at` rather than a slice, so `^` and a look-behind
                // still see what came before the resume point.
                let captures = regex.captures_at(haystack, from)?;
                let whole = captures.get(0)?;
                Some((
                    whole.start(),
                    whole.end(),
                    captures
                        .iter()
                        .map(|group| group.map(|m| m.as_str().to_string()))
                        .collect(),
                ))
            }
            Pattern::Literal { chars, fold } => {
                let mut at = from;
                while at <= haystack.len() {
                    if !haystack.is_char_boundary(at) {
                        at += 1;
                        continue;
                    }
                    if let Some(end) = literal_at(&haystack[at..], chars, *fold) {
                        return Some((at, at + end, Vec::new()));
                    }
                    match haystack[at..].chars().next() {
                        Some(c) => at += c.len_utf8(),
                        None => break,
                    }
                }
                None
            }
        }
    }
}

/// The part of a text a scan may find matches in, FROM to TO, copied with
/// the whole lines it starts and ends in: so that a match's line is the
/// whole of it, its column counted from where the line starts, and `^`
/// means what it means in the whole text. What a narrowed buffer is
/// scanned as; with nothing narrowed, the whole text.
#[derive(Clone, Debug, Default)]
pub struct Part {
    /// The lines, from the start of the one FROM is on to the end of the
    /// one TO is on.
    pub text: String,
    /// Where `text` starts and ends in the whole text, in characters.
    pub start: usize,
    pub end: usize,
    /// The line `text` starts on, counted from 0.
    pub line: usize,
    /// The characters a match must lie within.
    pub from: usize,
    pub to: usize,
}

impl Part {
    /// Returns the part of TEXT from FROM to TO, both kept within it.
    pub fn of<B: BufferTrait>(text: &B, from: usize, to: usize) -> Self {
        let len = text.len();
        let (from, to) = (from.min(len), to.min(len).max(from.min(len)));
        let line = text.cursor_1d_to_2d(from).0;
        let start = text.cursor_2d_to_1d(line, 0);
        let last = text.cursor_1d_to_2d(to).0;
        let end = if last + 1 < text.line_count() {
            text.cursor_2d_to_1d(last + 1, 0).saturating_sub(1).max(to)
        } else {
            len
        };
        Self {
            text: text.slice(start, end),
            start,
            end,
            line,
            from,
            to,
        }
    }

    /// Returns how many matches the ends of the lines copied, outside the
    /// part, can hold at most, one that runs across each end of it
    /// included: what a scan asks for beyond its limit, so that dropping
    /// them leaves it the matches it was asked for.
    fn slack(&self) -> usize {
        (self.from - self.start) + self.end.saturating_sub(self.to) + 2
    }
}

/// Returns the byte length of CHARS at the start of TEXT, or `None` if they
/// are not there.
fn literal_at(text: &str, chars: &[char], fold: bool) -> Option<usize> {
    let mut walked = text.chars();
    let mut bytes = 0;
    for &wanted in chars {
        let got = walked.next()?;
        if !chars_equal(got, wanted, fold) {
            return None;
        }
        bytes += got.len_utf8();
    }
    Some(bytes)
}

// ---------------------------------------------------------------------------
// Compiling the same pattern twice
// ---------------------------------------------------------------------------

/// Returns PATTERN compiled, from this thread's cache when it has been compiled
/// before: `string-match` asks at every call, and modules call it for every
/// element of a list.
///
/// Thread-local, so that matching takes no lock. Cleared whole past
/// [`CACHE_LIMIT`]: the patterns a program uses are tens, and the limit only
/// stops one that makes patterns from its input from growing it without
/// bound.
pub fn compiled(pattern: &str) -> Result<Arc<Regex>, String> {
    CACHE.with(|cache| {
        if let Some(found) = cache.borrow().get(pattern) {
            return Ok(found.clone());
        }
        let compiled = Arc::new(Regex::new(pattern).map_err(|why| why.to_string())?);
        let mut cache = cache.borrow_mut();
        if cache.len() >= CACHE_LIMIT {
            cache.clear();
        }
        cache.insert(pattern.to_string(), compiled.clone());
        Ok(compiled)
    })
}

/// How many compiled patterns one thread keeps. See [`compiled`].
const CACHE_LIMIT: usize = 512;

thread_local! {
    /// This thread's compiled patterns, by source.
    static CACHE: RefCell<HashMap<String, Arc<Regex>>> = RefCell::new(HashMap::new());
}

/// Returns whether CHARS appears in TEXT at offset AT.
fn matches_at<B: BufferTrait>(text: &B, at: usize, chars: &[char], fold: bool) -> bool {
    chars.iter().enumerate().all(|(offset, &wanted)| {
        text.at(at + offset)
            .is_some_and(|got| chars_equal(got, wanted, fold))
    })
}

/// Returns whether two characters are equal, ignoring case when FOLD is set.
///
/// `to_lowercase` rather than `eq_ignore_ascii_case`, so that "straße" or
/// "ÅNGSTRÖM" folds as the rest of the text does; one character can lower-case
/// to several.
pub(crate) fn chars_equal(a: char, b: char, fold: bool) -> bool {
    a == b || (fold && a.to_lowercase().eq(b.to_lowercase()))
}

/// Returns the byte offset of the CHARS'th character, or the string's length
/// when CHARS is exactly its character count. `None` past that: a search
/// resumed beyond the end of the text has nothing to find.
fn char_to_byte(haystack: &str, chars: usize) -> Option<usize> {
    if chars == 0 {
        return Some(0);
    }
    haystack
        .char_indices()
        .nth(chars)
        .map(|(byte, _)| byte)
        .or_else(|| (haystack.chars().count() == chars).then_some(haystack.len()))
}

/// Returns a regexp capture set, found in COPY, as the character-offset
/// [`Match`] the rest of the editor speaks.
fn to_match(copy: &Utf8Text, captures: &regex::Captures<'_>) -> Match {
    let whole = captures
        .get(0)
        .expect("a capture set always has a group zero");
    Match {
        start: copy.char_of(whole.start()),
        end: copy.char_of(whole.end()),
        groups: captures
            .iter()
            .map(|group| group.map(|m| m.as_str().to_string()))
            .collect(),
    }
}

// ---------------------------------------------------------------------------
// The searches Emacs Lisp writes
// ---------------------------------------------------------------------------
//
// `re-search-forward`, `re-search-backward` and `looking-at` answer as Emacs
// does: a backward search finds the match that starts last before the origin,
// trying each position back from it, not the last of the matches a forward
// walk would find, which in "aaa" are one. A match that has to begin at a
// position is tried with an anchored form of the expression, matched from the
// character before the position, so that `^` and `\b` still see what precedes
// it; the engine's own `\A` would see the start of the text there.

/// Where each group of a match began and ended, in characters, group 0 being
/// the whole match; `None` for a group that took no part.
pub type Spans = Vec<Option<(usize, usize)>>;

/// A regular expression as the buffer searches of Emacs Lisp use it: `^` and
/// `$` at every line, as [`Pattern::new`] compiles one, and the two anchored
/// forms a match at a given position is tried with.
#[derive(Debug)]
pub struct BufferRegexp {
    /// The expression, to search forward with.
    search: Regex,
    /// The expression anchored at the start of the text, for a match that
    /// begins at the first position.
    at_start: Regex,
    /// The expression anchored one character in, for a match that begins at
    /// any other: matched from the character before it.
    after_one: Regex,
}

/// How many bytes before the origin a backward search walks first. Each
/// further window is twice as wide, so that a search costs what the distance
/// to its match costs, and not what the text before it does.
const BACKWARD_WINDOW: usize = 4096;

/// Compiles SOURCE with `^` and `$` at every line, folding case when FOLD.
fn buffer_regex(source: &str, fold: bool) -> Result<Regex, String> {
    RegexBuilder::new(source)
        .case_insensitive(fold)
        .multi_line(true)
        .build()
        .map_err(|why| why.to_string())
}

impl BufferRegexp {
    /// Compiles SOURCE, folding case when FOLD, and its anchored forms.
    pub fn new(source: &str, fold: bool) -> Result<Self, String> {
        let search = buffer_regex(source, fold)?;
        // In groups that capture nothing, so that SOURCE's groups keep their
        // numbers.
        let anchored = |prefix: &str| {
            buffer_regex(&format!("{prefix}(?:{source})"), fold)
                .map_err(|why| format!("{source} cannot be anchored: {why}"))
        };
        Ok(Self {
            search,
            at_start: anchored(r"\A")?,
            after_one: anchored(r"\A(?s:.)")?,
        })
    }

    /// Returns the first match in COPY that starts at or after FROM and ends
    /// at or before BOUND: the text is cut at BOUND, as Emacs cuts it at a
    /// search's bound.
    pub fn forward(&self, copy: &Utf8Text, from: usize, bound: usize) -> Option<Spans> {
        if from > bound {
            return None;
        }
        let haystack = &copy.as_str()[..copy.byte_of(bound)?];
        let captures = self.search.captures_at(haystack, copy.byte_of(from)?)?;
        Some(spans(copy, &captures, 0, None))
    }

    /// Returns the match in COPY that starts last at or after FLOOR and ends
    /// at or before ORIGIN: the one Emacs finds, trying each position back
    /// from ORIGIN.
    ///
    /// Not by trying each position: in windows back from ORIGIN, each walked
    /// forwards from its start. The match wanted starts inside the last one
    /// the walk of the first window that has any finds: none starts where
    /// the walk went on searching, past that one's end. Only that match's
    /// positions are tried, anchored.
    pub fn backward(&self, copy: &Utf8Text, origin: usize, floor: usize) -> Option<Spans> {
        if floor > origin {
            return None;
        }
        let haystack = &copy.as_str()[..copy.byte_of(origin)?];
        let floor = copy.byte_of(floor)?;
        // Matches starting in [low, high); the first window takes in an empty
        // match at the origin itself.
        let mut high = haystack.len() + 1;
        let mut width = BACKWARD_WINDOW;
        loop {
            let mut low = high.saturating_sub(width).max(floor);
            while !haystack.is_char_boundary(low) {
                low -= 1;
            }
            if let Some((start, end)) = self.last_walked(haystack, low, high) {
                let top = end.min(high).min(haystack.len());
                let later = haystack[start..top]
                    .char_indices()
                    .rev()
                    .map(|(offset, _)| start + offset)
                    .take_while(|&at| at > start)
                    .find(|&at| self.begins_at(haystack, at));
                return match later {
                    Some(at) => self.anchored_spans(copy, haystack, at),
                    // The walk's own match: found again from its start, which
                    // gives the match an anchored search there would.
                    None => {
                        let captures = self.search.captures_at(haystack, start)?;
                        Some(spans(copy, &captures, 0, None))
                    }
                };
            }
            if low == floor {
                return None;
            }
            high = low;
            width = width.saturating_mul(2);
        }
    }

    /// Returns the match in COPY that begins at POS and ends at or before
    /// LIMIT, if there is one.
    pub fn at(&self, copy: &Utf8Text, pos: usize, limit: usize) -> Option<Spans> {
        if pos > limit {
            return None;
        }
        let haystack = &copy.as_str()[..copy.byte_of(limit)?];
        self.anchored_spans(copy, haystack, copy.byte_of(pos)?)
    }

    /// Returns the start and end, in bytes, of the last match a walk forward
    /// from LOW finds that starts before HIGH: each match searched for from
    /// the end of the one before, or a character past it when it was empty.
    fn last_walked(&self, haystack: &str, low: usize, high: usize) -> Option<(usize, usize)> {
        let mut at = low;
        let mut last = None;
        while at <= haystack.len() {
            let Some(found) = self.search.find_at(haystack, at) else {
                break;
            };
            if found.start() >= high {
                break;
            }
            last = Some((found.start(), found.end()));
            at = if found.is_empty() {
                haystack[found.end()..]
                    .chars()
                    .next()
                    .map_or(haystack.len() + 1, |c| found.end() + c.len_utf8())
            } else {
                found.end()
            };
        }
        last
    }

    /// Returns the anchored form for a match that begins at byte AT, which is
    /// matched from [`before`] it.
    fn anchored(&self, at: usize) -> &Regex {
        if at == 0 {
            &self.at_start
        } else {
            &self.after_one
        }
    }

    /// Returns whether a match of HAYSTACK begins at byte AT.
    fn begins_at(&self, haystack: &str, at: usize) -> bool {
        self.anchored(at)
            .is_match(&haystack[before(haystack, at)..])
    }

    /// Returns the match that begins at byte AT of HAYSTACK, found in COPY,
    /// if there is one.
    fn anchored_spans(&self, copy: &Utf8Text, haystack: &str, at: usize) -> Option<Spans> {
        let from = before(haystack, at);
        let captures = self.anchored(at).captures(&haystack[from..])?;
        Some(spans(copy, &captures, from, Some(at)))
    }
}

/// Returns where an anchored form is matched from, for a match that begins at
/// byte AT: the character before it, or AT itself at the start.
fn before(haystack: &str, at: usize) -> usize {
    haystack[..at]
        .chars()
        .next_back()
        .map_or(at, |c| at - c.len_utf8())
}

/// Returns CAPTURES, of a haystack that begins at byte OFFSET of COPY, as
/// character spans; group 0 begins at START when given, past the character
/// an anchored form matched before it.
fn spans(
    copy: &Utf8Text,
    captures: &regex::Captures<'_>,
    offset: usize,
    start: Option<usize>,
) -> Spans {
    captures
        .iter()
        .enumerate()
        .map(|(group, found)| {
            found.map(|m| {
                let begin = match (group, start) {
                    (0, Some(start)) => start,
                    _ => offset + m.start(),
                };
                (copy.char_of(begin), copy.char_of(offset + m.end()))
            })
        })
        .collect()
}

/// Returns SOURCE compiled for the buffer searches of Emacs Lisp, folding
/// case when FOLD: once per pattern and per thread, as [`compiled`] keeps the
/// patterns of `string-match`, since a module calls these in a loop.
pub fn buffer_regexp(source: &str, fold: bool) -> Result<Arc<BufferRegexp>, String> {
    BUFFER_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        let kept = &mut cache[usize::from(fold)];
        if let Some(found) = kept.get(source) {
            return Ok(found.clone());
        }
        let compiled = Arc::new(BufferRegexp::new(source, fold)?);
        if kept.len() >= CACHE_LIMIT {
            kept.clear();
        }
        kept.insert(source.to_string(), compiled.clone());
        Ok(compiled)
    })
}

thread_local! {
    /// This thread's buffer patterns, by source: those matched exactly, then
    /// those that fold case.
    static BUFFER_CACHE: RefCell<[HashMap<String, Arc<BufferRegexp>>; 2]> =
        RefCell::new([HashMap::new(), HashMap::new()]);
}

/// A regular expression as `looking-back` tries it: a match has to end at
/// point. Each form takes in the character before the start and the one after
/// point, when there are, so that `^`, `$` and `\b` see the text that is there
/// and not the ends of a cut.
#[derive(Debug)]
pub struct EndingRegexp {
    /// `(?:R)\z`, then `(?:R)(?s:.)\z` for a point with a character after it:
    /// searched for from a floor, to find the first start of a match that
    /// ends at point.
    ends: [Regex; 2],
    /// The same anchored at the start, by the same two ends: `\A(?:R)` for a
    /// match that begins at the first position, `\A(?s:.)(?:R)` for the rest,
    /// matched from the character before.
    at_start: [Regex; 2],
    after_one: [Regex; 2],
}

impl EndingRegexp {
    /// Compiles SOURCE, folding case when FOLD, in the six forms.
    pub fn new(source: &str, fold: bool) -> Result<Self, String> {
        let form = |prefix: &str, suffix: &str| {
            buffer_regex(&format!("{prefix}(?:{source}){suffix}"), fold)
                .map_err(|why| format!("{source} cannot be anchored: {why}"))
        };
        let ends = |prefix: &str| -> Result<[Regex; 2], String> {
            Ok([form(prefix, r"\z")?, form(prefix, r"(?s:.)\z")?])
        };
        Ok(Self {
            ends: ends("")?,
            at_start: ends(r"\A")?,
            after_one: ends(r"\A(?s:.)")?,
        })
    }

    /// Returns the match in COPY that ends at POINT and starts last, at or
    /// after FLOOR: the one Emacs finds, trying each position back from
    /// POINT, and how far back the search went, in characters. With NARROWED,
    /// the text after POINT is not looked at, as Emacs narrows it away for
    /// the greedy extension.
    ///
    /// In windows back from POINT, 4 KiB and then doubling: a search forward
    /// from a window's start finds the first start of a match ending at
    /// POINT, if there is one, and only the positions from POINT down to it
    /// are tried, anchored. A failure costs a walk of the text back to FLOOR.
    pub fn ending_at(
        &self,
        copy: &Utf8Text,
        point: usize,
        floor: usize,
        narrowed: bool,
    ) -> (Option<Spans>, usize) {
        let text = copy.as_str();
        let (Some(origin), Some(low_floor)) = (copy.byte_of(point), copy.byte_of(floor)) else {
            return (None, 0);
        };
        if low_floor > origin {
            return (None, 0);
        }
        let after = if narrowed {
            None
        } else {
            text[origin..].chars().next()
        };
        let haystack = &text[..origin + after.map_or(0, char::len_utf8)];
        let suffix = usize::from(after.is_some());
        let mut width = BACKWARD_WINDOW;
        loop {
            let mut low = origin.saturating_sub(width).max(low_floor);
            while !haystack.is_char_boundary(low) {
                low -= 1;
            }
            if let Some(first) = self.ends[suffix].find_at(haystack, low) {
                let first = first.start();
                let walked = point - copy.char_of(low);
                // The first start ends at POINT, so the walk stops by it.
                let start = std::iter::once(origin)
                    .chain(
                        haystack[first..origin]
                            .char_indices()
                            .rev()
                            .map(|(offset, _)| first + offset),
                    )
                    .find(|&at| {
                        self.anchored(at, suffix)
                            .is_match(&haystack[before(haystack, at)..])
                    })
                    .unwrap_or(first);
                return (
                    self.spans_from(copy, haystack, start, origin, suffix),
                    walked,
                );
            }
            if low == low_floor {
                return (None, point - floor);
            }
            width = width.saturating_mul(2);
        }
    }

    /// Returns whether a match that ends at POINT begins at START, the text
    /// after POINT not looked at: the test of Emacs's greedy extension.
    pub fn narrowed_from(&self, copy: &Utf8Text, start: usize, point: usize) -> Option<Spans> {
        let (Some(at), Some(origin)) = (copy.byte_of(start), copy.byte_of(point)) else {
            return None;
        };
        let haystack = &copy.as_str()[..origin];
        self.spans_from(copy, haystack, at, origin, 0)
    }

    /// Returns the form for a match that begins at byte AT, with SUFFIX the
    /// character after point or not.
    fn anchored(&self, at: usize, suffix: usize) -> &Regex {
        if at == 0 {
            &self.at_start[suffix]
        } else {
            &self.after_one[suffix]
        }
    }

    /// Returns the spans of the match from byte AT to byte ORIGIN, in
    /// characters of COPY, if it is one: group 0 from AT to ORIGIN, past the
    /// characters the form matched either side of it.
    fn spans_from(
        &self,
        copy: &Utf8Text,
        haystack: &str,
        at: usize,
        origin: usize,
        suffix: usize,
    ) -> Option<Spans> {
        let from = before(haystack, at);
        let captures = self.anchored(at, suffix).captures(&haystack[from..])?;
        Some(
            captures
                .iter()
                .enumerate()
                .map(|(group, found)| {
                    found.map(|m| match group {
                        0 => (copy.char_of(at), copy.char_of(origin)),
                        _ => (copy.char_of(from + m.start()), copy.char_of(from + m.end())),
                    })
                })
                .collect(),
        )
    }
}

/// Returns SOURCE compiled for `looking-back`, folding case when FOLD, once
/// per pattern and per thread, as [`buffer_regexp`] keeps the others.
pub fn ending_regexp(source: &str, fold: bool) -> Result<Arc<EndingRegexp>, String> {
    ENDING_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        let kept = &mut cache[usize::from(fold)];
        if let Some(found) = kept.get(source) {
            return Ok(found.clone());
        }
        let compiled = Arc::new(EndingRegexp::new(source, fold)?);
        if kept.len() >= CACHE_LIMIT {
            kept.clear();
        }
        kept.insert(source.to_string(), compiled.clone());
        Ok(compiled)
    })
}

thread_local! {
    /// This thread's `looking-back` patterns, by source, as [`BUFFER_CACHE`].
    static ENDING_CACHE: RefCell<[HashMap<String, Arc<EndingRegexp>>; 2]> =
        RefCell::new([HashMap::new(), HashMap::new()]);
}
