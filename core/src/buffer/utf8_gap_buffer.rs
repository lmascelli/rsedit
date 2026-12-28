//! [`Utf8GapBuffer`]: the text as UTF-8 bytes with a gap at the cursor, an
//! index of its newlines, and marks that turn characters into bytes.
//!
//! Design: `doc/architettura-editor.typ, <gap-buffer-utf8>`.
use crate::buffer::gap_buffer::Utf8Copy;
use crate::buffer::{BufferTrait, Haystack, Utf8Text};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, PoisonError};

/// How many characters apart the marks are put down: a conversion between
/// characters and bytes reads at most twice this many, and none at all in a
/// stretch without multi-byte characters.
const STRIDE: usize = 256;

/// How many characters past the last one a conversion landed on are walked
/// to from there, before the marks are looked at.
const NEAR: usize = 8;

/// How many bytes of gap a new buffer has, and the least a full one grows by.
const BASE_GAP: usize = 4096;

/// How many bytes the longest character has.
const WIDEST: usize = 4;

/// The start of the text, where character 0 begins at byte 0.
const START: Mark = Mark { chars: 0, bytes: 0 };

/// Which stretch between marks the last conversion fell in, and on which side
/// of the gap: the next conversion tries it, and the stretch after it, before
/// searching, since a walk over the text asks for one character after another.
/// Only a guess, checked before it is used, so threads that read the text at
/// once can overwrite each other's.
#[derive(Default)]
struct Hint(AtomicUsize);

impl Clone for Hint {
    fn clone(&self) -> Self {
        Self(AtomicUsize::new(self.0.load(Ordering::Relaxed)))
    }
}

/// The last stretch without multi-byte characters a conversion fell in: its
/// first character, how many characters it has, and how many bytes before it
/// are not first bytes of a character. A walk over the text answers from it,
/// and looks at the marks once a stretch. In two words, each holding the first
/// character, so that a reader can tell halves of two stretches written by two
/// threads at once; positions past four billion are not kept. Emptied by every
/// change to the text: moving the gap moves no character.
#[derive(Default)]
struct Run([AtomicU64; 2]);

impl Clone for Run {
    fn clone(&self) -> Self {
        Self([
            AtomicU64::new(self.0[0].load(Ordering::Relaxed)),
            AtomicU64::new(self.0[1].load(Ordering::Relaxed)),
        ])
    }
}

impl Run {
    /// Returns the first character of the stretch, its length, and the bytes
    /// before it that do not begin characters.
    #[inline]
    fn get(&self) -> (usize, usize, usize) {
        let (head, tail) = (
            self.0[0].load(Ordering::Relaxed),
            self.0[1].load(Ordering::Relaxed),
        );
        if head >> 32 != tail >> 32 {
            return (0, 0, 0);
        }
        let low = |word: u64| (word & u64::from(u32::MAX)) as usize;
        ((head >> 32) as usize, low(head), low(tail))
    }

    fn set(&self, first: usize, length: usize, extra: usize) {
        let (Ok(first), Ok(length), Ok(extra)) = (
            u32::try_from(first),
            u32::try_from(length),
            u32::try_from(extra),
        ) else {
            return;
        };
        let first = u64::from(first) << 32;
        self.0[0].store(first | u64::from(length), Ordering::Relaxed);
        self.0[1].store(first | u64::from(extra), Ordering::Relaxed);
    }

    /// Keeps the stretch from FIRST, joined to the one kept if the two touch
    /// and have as many bytes before them that do not begin characters: then
    /// nothing between them has more than one byte. A walk over a long text
    /// without multi-byte characters, forwards or backwards, looks at the
    /// marks once a stretch the first time only.
    fn join(&self, first: usize, length: usize, extra: usize) {
        let (kept, kept_length, kept_extra) = self.get();
        if kept_length > 0 && kept_extra == extra {
            if first == kept + kept_length {
                return self.set(kept, kept_length + length, extra);
            }
            if first + length == kept {
                return self.set(first, length + kept_length, extra);
            }
        }
        self.set(first, length, extra);
    }

    fn forget(&mut self) {
        *self.0[0].get_mut() = 0;
        *self.0[1].get_mut() = 0;
    }
}

/// The last character a conversion through the marks landed on, and its
/// byte, in one word: the next conversion in the same stretch counts from
/// there rather than from the stretch's mark, so that reading a text with a
/// multi-byte character in every line, one character after another, costs a
/// character a step. Character 0 at byte 0 when nothing is kept, which is
/// always true; positions past four billion are not kept. Back to that by
/// every change to the text.
#[derive(Default)]
struct Spot(AtomicU64);

impl Clone for Spot {
    fn clone(&self) -> Self {
        Self(AtomicU64::new(self.0.load(Ordering::Relaxed)))
    }
}

impl Spot {
    fn get(&self) -> Mark {
        let word = self.0.load(Ordering::Relaxed);
        Mark {
            chars: (word >> 32) as usize,
            bytes: (word & u64::from(u32::MAX)) as usize,
        }
    }

    fn set(&self, spot: Mark) {
        if let (Ok(chars), Ok(bytes)) = (u32::try_from(spot.chars), u32::try_from(spot.bytes)) {
            self.0
                .store(u64::from(chars) << 32 | u64::from(bytes), Ordering::Relaxed);
        }
    }

    fn forget(&mut self) {
        *self.0.get_mut() = 0;
    }
}

/// A character and the byte where it begins.
///
/// Before the gap both count from the start of the text; after it, from the
/// end, so that neither an edit at the gap nor its growth moves them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Mark {
    chars: usize,
    bytes: usize,
}

/// A text kept as UTF-8 with a gap at the cursor, as [`GapBuffer`] keeps its
/// characters: a character costs its bytes, one for most source code, rather
/// than four.
///
/// Positions still count characters, so a position becomes a byte through
/// marks, put down at most 256 characters apart: the byte is the nearest
/// mark's, plus the bytes of the characters after it, or plus their count
/// where the stretch up to the next mark has no multi-byte character, and the
/// position itself in a text that has none at all. Lines are found
/// through an index of the newlines' bytes. Behind both indexes is the trick
/// of [`GapBuffer`]: what lies after the gap is recorded from the end of the
/// text, which an edit at the gap does not move.
///
/// [`GapBuffer`]: crate::GapBuffer
///
/// # Examples
///
/// ```
/// use rsedit_core::{BufferTrait, Utf8GapBuffer};
///
/// let mut text = Utf8GapBuffer::from("é\nb\nc");
/// assert_eq!(text.get_lines(1, 3), ["b", "c"]);
/// assert_eq!(text.cursor_1d_to_2d(4), (2, 0));
/// text.cursor_move(1, 1);
/// text.insert('✓');
/// assert_eq!(text.to_string(), "é\nb✓\nc");
/// ```
#[derive(Clone)]
pub struct Utf8GapBuffer {
    /// The text either side of the gap, which repeats at each edge the
    /// character across it, so that a [`Side`] of the text is one string.
    bytes: Vec<u8>,
    gap_start: usize,
    gap_end: usize,
    /// How many characters are before the gap: the cursor.
    chars_before: usize,
    /// And after it.
    chars_after: usize,
    /// Whether every character is one byte, so that a position is its byte:
    /// as many bytes as characters, read in one field.
    ascii: bool,

    /// The bytes of the newlines before the gap, ascending.
    newlines_before: Vec<usize>,
    /// Those after it, each as how many bytes from it to the end of the text:
    /// ascending, so that the one nearest the gap is last, where the gap
    /// pushes and pops them.
    newlines_after: Vec<usize>,

    /// Marks before the gap, ascending; none at the start, which is always
    /// character 0 at byte 0.
    marks_before: Vec<Mark>,
    /// Marks at the gap and after it, counted from the end of the text, the
    /// one nearest the gap last.
    marks_after: Vec<Mark>,

    /// The stretch of the last conversion.
    hint: Hint,
    /// And the last one without multi-byte characters.
    run: Run,
    /// And the character it landed on.
    spot: Spot,

    /// The text as a `String`, kept from one search to the next: see
    /// [`BufferTrait::utf8`]. Dropped by every change to the text; moving the
    /// gap is not one.
    utf8: Utf8Copy,
}

impl Default for Utf8GapBuffer {
    fn default() -> Self {
        Self {
            bytes: vec![0; BASE_GAP],
            gap_start: 0,
            gap_end: BASE_GAP,
            chars_before: 0,
            chars_after: 0,
            ascii: true,
            newlines_before: Vec::new(),
            newlines_after: Vec::new(),
            marks_before: Vec::new(),
            marks_after: Vec::new(),
            hint: Hint::default(),
            run: Run::default(),
            spot: Spot::default(),
            utf8: Utf8Copy::default(),
        }
    }
}

impl std::fmt::Display for Utf8GapBuffer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for block in blocks(self.front()).chain(blocks(self.back())) {
            f.write_str(block)?;
        }
        Ok(())
    }
}

impl<'input> From<&'input str> for Utf8GapBuffer {
    /// The text after a gap at the start, its indexes made in two passes over
    /// the bytes, rather than a character inserted at a time. The gap is a
    /// sixty-fourth of the text, so that the first keys typed in a large file
    /// do not copy it.
    fn from(text: &'input str) -> Self {
        let text = text.as_bytes();
        let gap = BASE_GAP.max(text.len() / 64);
        let mut bytes = Vec::with_capacity(gap + text.len());
        bytes.resize(gap, 0);
        bytes.extend_from_slice(text);
        let mut newlines = Vec::with_capacity(text.len() / 32);
        newlines_in(text, &mut newlines);
        // A mark every STRIDE bytes, moved back to where a character begins:
        // at most STRIDE characters apart, and counted a stretch at a time.
        let mut marks = Vec::with_capacity(text.len() / STRIDE + 1);
        let mut chars = 0;
        let mut at = 0;
        while at < text.len() {
            let mut end = (at + STRIDE).min(text.len());
            while end < text.len() && !is_char_start(text[end]) {
                end -= 1;
            }
            chars += char_count(&text[at..end]);
            if end < text.len() {
                marks.push(Mark { chars, bytes: end });
            }
            at = end;
        }
        // From the end, in place, the one nearest the gap last.
        let length = text.len();
        for newline in newlines.iter_mut() {
            *newline = length - *newline;
        }
        newlines.reverse();
        for mark in marks.iter_mut() {
            *mark = Mark {
                chars: chars - mark.chars,
                bytes: length - mark.bytes,
            };
        }
        marks.reverse();
        let mut built = Self {
            bytes,
            gap_start: 0,
            gap_end: gap,
            chars_before: 0,
            chars_after: chars,
            ascii: chars == length,
            newlines_before: Vec::new(),
            newlines_after: newlines,
            marks_before: Vec::new(),
            marks_after: marks,
            hint: Hint::default(),
            run: Run::default(),
            spot: Spot::default(),
            utf8: Utf8Copy::default(),
        };
        built.repeat_the_next();
        built
    }
}

impl BufferTrait for Utf8GapBuffer {
    #[inline]
    fn len(&self) -> usize {
        self.chars_before + self.chars_after
    }

    fn chars_from(&self, pos: usize) -> impl Iterator<Item = char> + '_ {
        let byte = self.byte_of(pos.min(self.len()));
        let back_from = byte.saturating_sub(self.gap_start);
        Decoded(&self.front()[byte.min(self.gap_start)..]).chain(Decoded(&self.back()[back_from..]))
    }

    fn slice(&self, from: usize, to: usize) -> String {
        let end = to.min(self.len());
        if from >= end {
            return String::new();
        }
        self.text_between(self.byte_of(from), self.byte_of(end))
    }

    #[inline]
    fn at(&self, pos: usize) -> Option<char> {
        if pos >= self.len() {
            return None;
        }
        if self.ascii {
            return Some(char::from(self.bytes[self.physical(pos)]));
        }
        let physical = self.physical(self.byte_of(pos));
        let lead = self.bytes[physical];
        if lead.is_ascii() {
            Some(char::from(lead))
        } else {
            self.decode(physical)
        }
    }

    fn cursor_pos(&self) -> (usize, usize) {
        let line = self.newlines_before.len();
        let start = self
            .newlines_before
            .last()
            .map_or(0, |&newline| newline + 1);
        (line, self.chars_before - self.char_of(start))
    }

    fn cursor_pos_1d(&self) -> usize {
        self.chars_before
    }

    fn cursor_1d_to_2d(&self, pos: usize) -> (usize, usize) {
        let byte = self.byte_of(pos.min(self.len()));
        let line = self.newlines_below(byte);
        let start = self.line_start(line).unwrap_or(0);
        (line, pos - self.char_of(start))
    }

    fn cursor_2d_to_1d(&self, line: usize, col: usize) -> usize {
        let Some(start) = self.line_start(line) else {
            return self.len();
        };
        let end = self.line_end(line);
        let first = self.char_of(start);
        // A line has no more characters than bytes, so a column at or past
        // its bytes is its end; a short column is walked to, as the line
        // could end before it.
        if col >= end - start || col > 2 * STRIDE {
            return (first + col).min(self.char_of(end));
        }
        let mut byte = start;
        let mut chars = 0;
        while chars < col && byte < end {
            byte += char_width(self.bytes[self.physical(byte)]);
            chars += 1;
        }
        first + chars
    }

    fn cursor_move_forward(&mut self) -> bool {
        if self.chars_after == 0 {
            return false;
        }
        let width = char_width(self.bytes[self.gap_end]);
        self.move_gap_to(self.chars_before + 1, self.gap_start + width);
        true
    }

    fn cursor_move_backward(&mut self) -> bool {
        if self.chars_before == 0 {
            return false;
        }
        let start = self.char_start_before(self.gap_start);
        self.move_gap_to(self.chars_before - 1, start);
        true
    }

    fn cursor_move(&mut self, line: usize, col: usize) {
        let target = self.cursor_2d_to_1d(line, col);
        self.move_gap(target);
    }

    fn find_backward(&mut self, c: char) -> Option<usize> {
        let mut encoded = [0; 4];
        let needle = c.encode_utf8(&mut encoded).as_bytes();
        // UTF-8 never begins a character inside another, so the bytes of C
        // are found only where C is.
        let found = self
            .front()
            .windows(needle.len())
            .rposition(|window| window == needle)?;
        Some(self.char_of(found))
    }

    fn find_forward(&mut self, c: char) -> Option<usize> {
        let back = self.back();
        let skip = char_width(*back.first()?);
        let mut encoded = [0; 4];
        let needle = c.encode_utf8(&mut encoded).as_bytes();
        let found = back[skip..]
            .windows(needle.len())
            .position(|window| window == needle)?;
        Some(self.char_of(self.gap_start + skip + found))
    }

    fn insert(&mut self, c: char) {
        self.forget_utf8();
        self.run.forget();
        self.spot.forget();
        let mut encoded = [0; 4];
        let encoded = c.encode_utf8(&mut encoded).as_bytes();
        if self.gap_end - self.gap_start < encoded.len() + 2 * WIDEST {
            self.grow(encoded.len() + 2 * WIDEST);
        }
        self.ascii &= c.is_ascii();
        // The character typed is marked once the last mark is STRIDE behind.
        let last = self.marks_before.last().map_or(0, |mark| mark.chars);
        if self.chars_before - last >= STRIDE {
            self.marks_before.push(Mark {
                chars: self.chars_before,
                bytes: self.gap_start,
            });
        }
        if c == '\n' {
            self.newlines_before.push(self.gap_start);
        }
        // At the start of the gap, and repeated at its end.
        let edge = self.gap_end - encoded.len();
        if let [byte] = encoded {
            self.bytes[self.gap_start] = *byte;
            self.bytes[edge] = *byte;
        } else {
            self.bytes[self.gap_start..self.gap_start + encoded.len()].copy_from_slice(encoded);
            self.bytes[edge..self.gap_end].copy_from_slice(encoded);
        }
        self.gap_start += encoded.len();
        self.chars_before += 1;
        self.repeat_the_next();
    }

    fn delete(&mut self) {
        self.forget_utf8();
        self.run.forget();
        self.spot.forget();
        if self.chars_before == 0 {
            return;
        }
        let start = self.char_start_before(self.gap_start);
        if self.bytes[start] == b'\n' {
            self.newlines_before.pop();
        }
        self.gap_start = start;
        self.chars_before -= 1;
        // The character deleted may have been the last of several bytes.
        self.ascii = self.byte_len() == self.len();
        if self
            .marks_before
            .last()
            .is_some_and(|mark| mark.chars >= self.chars_before)
        {
            self.marks_before.pop();
        }
        self.repeat_the_last();
        self.repeat_the_next();
    }

    fn line_count(&self) -> usize {
        self.newline_count() + 1
    }

    fn line_length(&self, line: usize) -> usize {
        self.line_start(line).map_or(0, |start| {
            self.char_of(self.line_end(line)) - self.char_of(start)
        })
    }

    fn get_lines(&self, start_line: usize, end_line: usize) -> Vec<String> {
        (start_line..end_line)
            .map(|line| match self.line_start(line) {
                Some(start) => self.text_between(start, self.line_end(line)),
                None => String::new(),
            })
            .collect()
    }

    fn clear(&mut self) {
        *self = Self::default();
    }

    fn utf8(&self) -> Arc<Utf8Text> {
        if let Some(copy) = &*self.utf8.0.lock().unwrap_or_else(PoisonError::into_inner) {
            return copy.clone();
        }
        // The two halves copied whole, and the copy's marks made in one pass
        // over its bytes: no character is decoded.
        let copy = Arc::new(Utf8Text::of_string(self.to_string()));
        *self.utf8.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(copy.clone());
        copy
    }

    fn with_haystack<R>(&self, from: usize, to: usize, f: impl FnOnce(&dyn Haystack) -> R) -> R {
        if from >= self.chars_before {
            f(&self.after_the_gap())
        } else if to <= self.chars_before {
            f(&self.before_the_gap())
        } else {
            f(&*self.utf8())
        }
    }
}

/// The text on one side of the gap of a [`Utf8GapBuffer`], with the character
/// across it: what a regular expression is matched against with no copy.
struct Side<'text> {
    text: &'text str,
    /// The byte of the whole text where `text` begins.
    first: usize,
    of: &'text Utf8GapBuffer,
}

impl Haystack for Side<'_> {
    fn as_str(&self) -> &str {
        self.text
    }

    fn byte_of(&self, chars: usize) -> Option<usize> {
        (chars <= self.of.len())
            .then(|| self.of.byte_of(chars).checked_sub(self.first))
            .flatten()
            .filter(|&byte| byte <= self.text.len())
    }

    fn char_of(&self, byte: usize) -> usize {
        self.of.char_of(self.first + byte)
    }
}

impl Utf8GapBuffer {
    // ---- the storage ----------------------------------------------------

    /// Returns the character of several bytes at PHYSICAL in the storage.
    fn decode(&self, physical: usize) -> Option<char> {
        let width = char_width(self.bytes[physical]);
        std::str::from_utf8(&self.bytes[physical..physical + width])
            .ok()?
            .chars()
            .next()
    }

    /// Returns the bytes before the gap.
    fn front(&self) -> &[u8] {
        &self.bytes[..self.gap_start]
    }

    /// Returns the bytes after the gap.
    fn back(&self) -> &[u8] {
        &self.bytes[self.gap_end..]
    }

    /// Returns the text before the gap, with the character after it.
    fn before_the_gap(&self) -> Side<'_> {
        let next = self.back().first().map_or(0, |&lead| char_width(lead));
        Side {
            text: self.string(0..self.gap_start + next),
            first: 0,
            of: self,
        }
    }

    /// Returns the text after the gap, with the character before it.
    fn after_the_gap(&self) -> Side<'_> {
        let first = match self.gap_start {
            0 => 0,
            start => self.char_start_before(start),
        };
        let last = self.gap_start - first;
        Side {
            text: self.string(self.gap_end - last..self.bytes.len()),
            first,
            of: self,
        }
    }

    /// Returns RANGE of the storage, one side of the gap and the character
    /// repeated at its edge, as a string: not checked, or every search would
    /// read the whole side first.
    fn string(&self, range: std::ops::Range<usize>) -> &str {
        let bytes = &self.bytes[range];
        debug_assert!(std::str::from_utf8(bytes).is_ok(), "a side is UTF-8");
        // SAFETY: every byte of the text was written from a `char` or a
        // `&str`, the gap lies between two characters, and every change to
        // the text or to where the gap is ends by repeating at its edges the
        // whole characters across it.
        unsafe { std::str::from_utf8_unchecked(bytes) }
    }

    /// Repeats the character before the gap at the gap's end: [`WIDEST`]
    /// bytes whatever its width, in one move save at the start of the text.
    #[inline]
    fn repeat_the_last(&mut self) {
        let (start, end) = (self.gap_start, self.gap_end);
        if let Some(&last) = self.bytes[..start].last_chunk::<WIDEST>() {
            self.bytes[end - WIDEST..end].copy_from_slice(&last);
        } else {
            self.bytes.copy_within(..start, end - start);
        }
    }

    /// Repeats the character after the gap at the gap's start, the same way.
    #[inline]
    fn repeat_the_next(&mut self) {
        let (start, end) = (self.gap_start, self.gap_end);
        if let Some(&next) = self.bytes[end..].first_chunk::<WIDEST>() {
            self.bytes[start..start + WIDEST].copy_from_slice(&next);
        } else {
            self.bytes.copy_within(end.., start);
        }
    }

    /// Returns how many bytes the text holds.
    #[inline]
    fn byte_len(&self) -> usize {
        self.bytes.len() - (self.gap_end - self.gap_start)
    }

    /// Returns where the byte BYTE of the text is in the storage.
    #[inline]
    fn physical(&self, byte: usize) -> usize {
        if byte < self.gap_start {
            byte
        } else {
            byte + self.gap_end - self.gap_start
        }
    }

    /// Returns the byte where the character that ends at BYTE begins: a
    /// character is at most four bytes, its first not a continuation byte.
    fn char_start_before(&self, byte: usize) -> usize {
        let mut start = byte - 1;
        while !is_char_start(self.bytes[start]) {
            start -= 1;
        }
        start
    }

    /// Returns the text between two bytes, both between characters.
    fn text_between(&self, from: usize, to: usize) -> String {
        let mut text = Vec::with_capacity(to - from);
        if from < self.gap_start {
            text.extend_from_slice(&self.bytes[from..to.min(self.gap_start)]);
        }
        if to > self.gap_start {
            let width = self.gap_end - self.gap_start;
            text.extend_from_slice(&self.bytes[from.max(self.gap_start) + width..to + width]);
        }
        String::from_utf8(text).expect("the text is UTF-8, cut between characters")
    }

    /// Makes room for at least NEEDED more bytes: an eighth of the text, so
    /// that the copy is paid once every so many bytes typed without a large
    /// file doubling in memory as [`GapBuffer`](crate::GapBuffer) does. The
    /// indexes do not change: nothing moves but what is after the gap, which
    /// they count from the end.
    fn grow(&mut self, needed: usize) {
        let gap = needed.max(BASE_GAP).max(self.byte_len() / 8);
        let mut bytes = Vec::with_capacity(self.byte_len() + gap);
        bytes.extend_from_slice(self.front());
        bytes.resize(self.gap_start + gap, 0);
        bytes.extend_from_slice(self.back());
        self.gap_end = self.gap_start + gap;
        self.bytes = bytes;
    }

    /// Drops the UTF-8 copy, which no longer is the text.
    fn forget_utf8(&mut self) {
        *self
            .utf8
            .0
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner) = None;
    }

    // ---- from characters to bytes and back ------------------------------

    /// Returns the mark after the gap at INDEX, counting from the gap, as a
    /// mark counted from the start.
    fn mark_after(&self, index: usize) -> Mark {
        self.counted_from_start(self.marks_after[self.marks_after.len() - 1 - index])
    }

    /// Returns MARK, counted from the end, counted from the start.
    fn counted_from_start(&self, mark: Mark) -> Mark {
        Mark {
            chars: self.len() - mark.chars,
            bytes: self.byte_len() - mark.bytes,
        }
    }

    /// Returns the gap as a mark: the cursor and its byte.
    fn gap_mark(&self) -> Mark {
        Mark {
            chars: self.chars_before,
            bytes: self.gap_start,
        }
    }

    /// Returns the end of the text as a mark.
    fn end_mark(&self) -> Mark {
        Mark {
            chars: self.len(),
            bytes: self.byte_len(),
        }
    }

    /// Returns the marks either side of character POS, at most the length of
    /// the text: on the same side of the gap, the gap itself being one.
    fn marks_around_char(&self, pos: usize) -> (Mark, Mark) {
        self.stretch(pos < self.chars_before, |mark| mark.chars <= pos)
    }

    /// The same for the character that begins at byte BYTE.
    fn marks_around_byte(&self, byte: usize) -> (Mark, Mark) {
        self.stretch(byte < self.gap_start, |mark| mark.bytes <= byte)
    }

    /// Returns the marks either side of a place, before the gap when FRONT,
    /// BELOW telling the marks at or before it from those after it: the
    /// stretch of the last conversion first, then the one after it, then the
    /// one at the gap, and only then a binary search.
    fn stretch(&self, front: bool, below: impl Fn(Mark) -> bool) -> (Mark, Mark) {
        let (count, side) = if front {
            (self.marks_before.len(), 0)
        } else {
            (self.marks_after.len(), 1)
        };
        // Stretch INDEX lies between mark INDEX - 1 and mark INDEX, or the
        // start, the gap or the end where there is no such mark.
        let bounds = |index: usize| {
            let low = match index.checked_sub(1) {
                Some(before) if front => self.marks_before[before],
                Some(before) => self.mark_after(before),
                None if front => START,
                None => self.gap_mark(),
            };
            let high = match index < count {
                true if front => self.marks_before[index],
                true => self.mark_after(index),
                false if front => self.gap_mark(),
                false => self.end_mark(),
            };
            (low, high)
        };
        // A guess from before an edit may be past the last stretch.
        let fits = |index: usize| {
            if index > count {
                return None;
            }
            let (low, high) = bounds(index);
            (below(low) && (index == count || !below(high))).then_some((low, high))
        };
        let hint = self.hint.0.load(Ordering::Relaxed);
        if hint & 1 == side {
            let guess = hint >> 1;
            if let Some(found) = fits(guess) {
                return found;
            }
            if let Some(found) = fits(guess + 1) {
                self.hint
                    .0
                    .store((guess + 1) << 1 | side, Ordering::Relaxed);
                return found;
            }
        }
        let near_gap = if front { count } else { 0 };
        let index = if fits(near_gap).is_some() {
            near_gap
        } else if front {
            self.marks_before.partition_point(|&mark| below(mark))
        } else {
            // Those at or before the place are the last ones.
            count
                - self
                    .marks_after
                    .partition_point(|&mark| !below(self.counted_from_start(mark)))
        };
        self.hint.0.store(index << 1 | side, Ordering::Relaxed);
        bounds(index)
    }

    /// Returns the byte where character POS begins, at most the length of the
    /// text.
    #[inline]
    fn byte_of(&self, pos: usize) -> usize {
        if self.ascii {
            return pos;
        }
        let (first, length, extra) = self.run.get();
        if pos >= first && pos < first + length {
            return pos + extra;
        }
        // A few characters after the last one landed on: walked from there.
        let spot = self.spot.get();
        if pos >= spot.chars && pos - spot.chars <= NEAR {
            let mut byte = spot.bytes;
            for _ in spot.chars..pos {
                byte += char_width(self.bytes[self.physical(byte)]);
            }
            self.spot.set(Mark {
                chars: pos,
                bytes: byte,
            });
            return byte;
        }
        self.byte_by_marks(pos)
    }

    /// The same, through the marks, in a text with multi-byte characters.
    #[inline(never)]
    fn byte_by_marks(&self, pos: usize) -> usize {
        let (low, high) = self.marks_around_char(pos);
        if high.chars - low.chars == high.bytes - low.bytes {
            self.run
                .join(low.chars, high.chars - low.chars, low.bytes - low.chars);
            return low.bytes + (pos - low.chars);
        }
        // From the last character landed on, when it is in this stretch and
        // not past POS.
        let spot = self.spot.get();
        let from = if spot.chars >= low.chars && spot.chars <= pos && spot.bytes >= low.bytes {
            spot
        } else {
            low
        };
        let mut byte = from.bytes;
        for _ in from.chars..pos {
            byte += char_width(self.bytes[self.physical(byte)]);
        }
        self.spot.set(Mark {
            chars: pos,
            bytes: byte,
        });
        byte
    }

    /// Returns the character that begins at byte BYTE, at most the length of
    /// the text.
    #[inline]
    fn char_of(&self, byte: usize) -> usize {
        if self.ascii {
            return byte;
        }
        let (first, length, extra) = self.run.get();
        if byte >= first + extra && byte < first + extra + length {
            byte - extra
        } else {
            self.char_by_marks(byte)
        }
    }

    /// The same, through the marks, in a text with multi-byte characters.
    #[inline(never)]
    fn char_by_marks(&self, byte: usize) -> usize {
        let (low, high) = self.marks_around_byte(byte);
        if high.chars - low.chars == high.bytes - low.bytes {
            self.run
                .join(low.chars, high.chars - low.chars, low.bytes - low.chars);
            return low.chars + (byte - low.bytes);
        }
        let spot = self.spot.get();
        let low = if spot.bytes >= low.bytes && spot.bytes <= byte && spot.chars >= low.chars {
            spot
        } else {
            low
        };
        // `low` and BYTE are on the same side of the gap.
        let (from, to) = (self.physical(low.bytes), self.physical(byte));
        let chars = low.chars + char_count(&self.bytes[from..to]);
        self.spot.set(Mark { chars, bytes: byte });
        chars
    }

    // ---- lines ----------------------------------------------------------

    /// Returns how many newlines the text holds.
    fn newline_count(&self) -> usize {
        self.newlines_before.len() + self.newlines_after.len()
    }

    /// Returns the byte of the K-th newline of the text, from 0.
    fn newline(&self, k: usize) -> usize {
        match k.checked_sub(self.newlines_before.len()) {
            None => self.newlines_before[k],
            Some(after) => {
                self.byte_len() - self.newlines_after[self.newlines_after.len() - 1 - after]
            }
        }
    }

    /// Returns how many newlines are before byte BYTE.
    fn newlines_below(&self, byte: usize) -> usize {
        if byte <= self.gap_start {
            self.newlines_before
                .partition_point(|&newline| newline < byte)
        } else {
            let from_end = self.byte_len() - byte;
            self.newlines_before.len() + self.newlines_after.len()
                - self
                    .newlines_after
                    .partition_point(|&newline| newline <= from_end)
        }
    }

    /// Returns the byte where LINE begins, or `None` past the last line.
    fn line_start(&self, line: usize) -> Option<usize> {
        match line {
            0 => Some(0),
            _ if line > self.newline_count() => None,
            _ => Some(self.newline(line - 1) + 1),
        }
    }

    /// Returns the byte where LINE ends, before its newline.
    fn line_end(&self, line: usize) -> usize {
        if line < self.newline_count() {
            self.newline(line)
        } else {
            self.byte_len()
        }
    }

    // ---- moving the gap -------------------------------------------------

    /// Moves the gap, and with it the cursor, to character POS. A position
    /// past the end of the text is ignored.
    pub fn move_gap(&mut self, pos: usize) {
        if pos <= self.len() {
            self.move_gap_to(pos, self.byte_of(pos));
        }
    }

    /// Moves the gap to character CHARS, which begins at byte BYTE. What the
    /// gap passes over changes sides, and so do its newlines and marks, from
    /// counting from the start to counting from the end or back.
    fn move_gap_to(&mut self, chars: usize, byte: usize) {
        if byte != self.gap_start {
            self.mark_the_gap_if_far();
        }
        let (length, byte_length) = (self.len(), self.byte_len());
        if byte < self.gap_start {
            while let Some(&newline) = self.newlines_before.last() {
                if newline < byte {
                    break;
                }
                self.newlines_before.pop();
                self.newlines_after.push(byte_length - newline);
            }
            while let Some(&mark) = self.marks_before.last() {
                if mark.chars < chars {
                    break;
                }
                self.marks_before.pop();
                self.marks_after.push(Mark {
                    chars: length - mark.chars,
                    bytes: byte_length - mark.bytes,
                });
            }
            let range = self.gap_start - byte;
            self.bytes
                .copy_within(byte..self.gap_start, self.gap_end - range);
            self.gap_start -= range;
            self.gap_end -= range;
        } else if byte > self.gap_start {
            while let Some(&newline) = self.newlines_after.last() {
                let newline = byte_length - newline;
                if newline >= byte {
                    break;
                }
                self.newlines_after.pop();
                self.newlines_before.push(newline);
            }
            while let Some(&mark) = self.marks_after.last() {
                let mark = Mark {
                    chars: length - mark.chars,
                    bytes: byte_length - mark.bytes,
                };
                if mark.chars >= chars {
                    break;
                }
                self.marks_after.pop();
                self.marks_before.push(mark);
            }
            let range = byte - self.gap_start;
            self.bytes
                .copy_within(self.gap_end..self.gap_end + range, self.gap_start);
            self.gap_start += range;
            self.gap_end += range;
        }
        self.chars_before = chars;
        self.chars_after = length - chars;
        self.repeat_the_last();
        self.repeat_the_next();
    }

    /// Puts a mark at the gap, as it is left, if the marks either side of it
    /// are more than twice [`STRIDE`] apart: typing in the middle of a stretch
    /// adds marks behind it, at most [`STRIDE`] apart, but the stretch ahead
    /// of it keeps its length, and a deletion takes the mark of the character
    /// deleted. Without this, a stretch could grow by a little at each visit.
    fn mark_the_gap_if_far(&mut self) {
        let low = self.marks_before.last().map_or(0, |mark| mark.chars);
        let high = self
            .marks_after
            .last()
            .map_or(self.len(), |mark| self.len() - mark.chars);
        if high - low > 2 * STRIDE && high != self.chars_before && self.chars_after > 0 {
            self.marks_after.push(Mark {
                chars: self.chars_after,
                bytes: self.byte_len() - self.gap_start,
            });
        }
    }

    // ---- checking the indexes -------------------------------------------

    /// Returns how many bytes the storage holds, gap included. Only for
    /// tests.
    #[cfg(test)]
    pub(crate) fn storage_len(&self) -> usize {
        self.bytes.len()
    }

    /// Returns whether the text has been copied as it is now. Only for tests.
    #[cfg(test)]
    pub(crate) fn is_copied(&self) -> bool {
        self.utf8.0.lock().is_ok_and(|copy| copy.is_some())
    }

    /// Checks every index against a reading of the text, and panics where
    /// they disagree. Only for tests.
    #[cfg(test)]
    pub(crate) fn assert_index_valid(&self) {
        let text = self.to_string();
        assert_eq!(text.len(), self.byte_len(), "the bytes");
        assert_eq!(text.chars().count(), self.len(), "the characters");
        assert_eq!(
            self.ascii,
            text.is_ascii(),
            "whether every character is a byte"
        );
        assert_eq!(
            text[..self.gap_start].chars().count(),
            self.chars_before,
            "the characters before the gap"
        );
        let (front, back) = text.split_at(self.gap_start);
        let next = back.chars().next().map_or(0, char::len_utf8);
        let last = front.chars().next_back().map_or(0, char::len_utf8);
        let (before, after) = (self.before_the_gap(), self.after_the_gap());
        assert_eq!(before.text, &text[..front.len() + next], "up to the gap");
        assert_eq!(after.text, &text[front.len() - last..], "from the gap on");
        assert_eq!((before.first, after.first), (0, front.len() - last));
        let scanned: Vec<usize> = text.match_indices('\n').map(|(at, _)| at).collect();
        let indexed: Vec<usize> = (0..self.newline_count()).map(|k| self.newline(k)).collect();
        assert_eq!(indexed, scanned, "the newlines");
        let mut marks: Vec<Mark> = vec![START];
        marks.extend(self.marks_before.iter().copied());
        marks.push(self.gap_mark());
        marks.extend((0..self.marks_after.len()).map(|i| self.mark_after(i)));
        marks.push(self.end_mark());
        for pair in marks.windows(2) {
            assert!(pair[0].chars <= pair[1].chars, "marks in order: {pair:?}");
            assert!(
                pair[1].chars - pair[0].chars <= 2 * STRIDE,
                "marks close enough: {pair:?}"
            );
        }
        assert!(
            self.marks_before
                .iter()
                .all(|mark| mark.chars < self.chars_before),
            "the marks before the gap are before it"
        );
        assert!(
            self.marks_after
                .iter()
                .all(|mark| mark.chars <= self.chars_after),
            "the marks after the gap are after it"
        );
        let starts: Vec<usize> = text
            .char_indices()
            .map(|(at, _)| at)
            .chain([text.len()])
            .collect();
        for mark in marks {
            assert_eq!(starts[mark.chars], mark.bytes, "the mark {mark:?}");
        }
    }
}

/// Eight bytes, each with only its high bit set.
const HIGH_BITS: u64 = 0x8080_8080_8080_8080;
/// Eight bytes, each with every bit but the high one.
const LOW_BITS: u64 = 0x7F7F_7F7F_7F7F_7F7F;

/// Returns the eight bytes of WORD that are zero, as their high bits: exact,
/// unlike the shorter test that may also mark a byte above a zero one.
fn zero_bytes(word: u64) -> u64 {
    !(((word & LOW_BITS) + LOW_BITS) | word | LOW_BITS)
}

/// Pushes onto NEWLINES the offset of each newline in TEXT, eight bytes at a
/// time: most words of a text have none.
fn newlines_in(text: &[u8], newlines: &mut Vec<usize>) {
    const NEWLINES: u64 = 0x0A0A_0A0A_0A0A_0A0A;
    let (words, tail) = text.as_chunks::<8>();
    for (index, &word) in words.iter().enumerate() {
        let word = u64::from_le_bytes(word);
        let mut found = zero_bytes(word ^ NEWLINES);
        while found != 0 {
            newlines.push(index * 8 + found.trailing_zeros() as usize / 8);
            found &= found - 1;
        }
    }
    let start = text.len() - tail.len();
    newlines.extend(
        tail.iter()
            .enumerate()
            .filter_map(|(at, &byte)| (byte == b'\n').then_some(start + at)),
    );
}

/// Returns how many characters begin in BYTES, eight bytes at a time: a byte
/// that continues a character has its high bit set and the next one clear.
fn char_count(bytes: &[u8]) -> usize {
    let (words, tail) = bytes.as_chunks::<8>();
    let continuing: u32 = words
        .iter()
        .map(|&word| {
            let word = u64::from_le_bytes(word);
            (word & !(word << 1) & HIGH_BITS).count_ones()
        })
        .sum();
    bytes.len() - continuing as usize - tail.iter().filter(|&&byte| !is_char_start(byte)).count()
}

/// Returns whether BYTE begins a character, rather than continue one.
fn is_char_start(byte: u8) -> bool {
    byte & 0xC0 != 0x80
}

/// Returns how many bytes the character that begins with LEAD has.
fn char_width(lead: u8) -> usize {
    match lead {
        0x00..=0x7F => 1,
        0xC0..=0xDF => 2,
        0xE0..=0xEF => 3,
        _ => 4,
    }
}

/// The characters of some UTF-8 cut between characters, decoded one at a time:
/// the text is UTF-8 by construction, every byte of it written from a `char`
/// or a `&str`, so it is not checked again at each read.
struct Decoded<'text>(&'text [u8]);

impl Iterator for Decoded<'_> {
    type Item = char;

    #[inline]
    fn next(&mut self) -> Option<char> {
        let (&lead, rest) = self.0.split_first()?;
        if lead.is_ascii() {
            self.0 = rest;
            return Some(char::from(lead));
        }
        let width = char_width(lead).min(self.0.len());
        let (head, rest) = self.0.split_at(width);
        self.0 = rest;
        let code = head[1..]
            .iter()
            .fold(u32::from(lead & (0x7F >> width)), |code, &byte| {
                code << 6 | u32::from(byte & 0x3F)
            });
        Some(char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER))
    }
}

/// Returns BYTES, UTF-8 cut between characters, as strings that grow from a
/// few dozen bytes to some kilobytes, checked as UTF-8 a piece at a time:
/// what `Display` writes, in one pass.
fn blocks(bytes: &[u8]) -> impl Iterator<Item = &str> {
    let mut rest = bytes;
    let mut size = 64;
    std::iter::from_fn(move || {
        if rest.is_empty() {
            return None;
        }
        let mut end = rest.len().min(size);
        while end < rest.len() && !is_char_start(rest[end]) {
            end -= 1;
        }
        let (block, after) = rest.split_at(end);
        rest = after;
        size = (size * 2).min(16 * 1024);
        Some(std::str::from_utf8(block).expect("the text is UTF-8, cut between characters"))
    })
}
