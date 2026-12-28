//! [`BufferTrait`]: what the rest of the editor may assume about a buffer's
//! text.
//!
//! Design: `doc/architettura-editor.typ, <gap-buffer>`.
use std::sync::Arc;

/// What a regular expression is matched against: a text in UTF-8, or a side
/// of it with the character next to it, and where the text's characters are
/// in it. The engine looks at no more than one character either side of a
/// match, for `^`, `$` and `\b`, so it finds in the side what it finds in the
/// whole.
pub trait Haystack {
    /// Returns the UTF-8.
    fn as_str(&self) -> &str;
    /// Returns the byte offset in it of the text's character CHARS, or its
    /// length for the character after its last; `None` outside it.
    fn byte_of(&self, chars: usize) -> Option<usize>;
    /// Returns the text's character that begins at byte offset BYTE of it, a
    /// boundary between characters.
    fn char_of(&self, byte: usize) -> usize;
}

/// A copy of a text in UTF-8, with the byte offset of every
/// [`Utf8Text::STRIDE`]th character: what a regular expression is matched
/// against, the engine reading `&str`, and how its byte offsets become the
/// editor's character offsets without counting from the top.
#[derive(Debug)]
pub struct Utf8Text {
    text: String,
    /// `marks[i]` is the byte where character `i * STRIDE` begins.
    marks: Vec<usize>,
    /// How many characters `text` holds.
    chars: usize,
}

impl Utf8Text {
    /// How many characters apart the marks are: a conversion counts at most
    /// this many, and the marks of ten megabytes take some 300 kilobytes.
    pub const STRIDE: usize = 256;

    /// Returns the copy of CHARS.
    pub fn of(chars: impl Iterator<Item = char>) -> Self {
        let mut text = String::new();
        let mut marks = Vec::new();
        let mut count = 0;
        for c in chars {
            if count % Self::STRIDE == 0 {
                marks.push(text.len());
            }
            text.push(c);
            count += 1;
        }
        Self {
            text,
            marks,
            chars: count,
        }
    }

    /// Returns TEXT as a copy, its marks made in one pass over its bytes:
    /// what a text kept as UTF-8 already has to hand.
    pub(crate) fn of_string(text: String) -> Self {
        let mut marks = Vec::with_capacity(text.len() / Self::STRIDE + 1);
        let mut count = 0;
        for (at, &byte) in text.as_bytes().iter().enumerate() {
            // Not a continuation byte: a character begins here.
            if byte & 0xC0 != 0x80 {
                if count % Self::STRIDE == 0 {
                    marks.push(at);
                }
                count += 1;
            }
        }
        Self {
            text,
            marks,
            chars: count,
        }
    }

    /// Returns the text.
    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// Returns the byte offset of character CHARS, or the length of the
    /// text when CHARS is exactly its count; `None` past that.
    pub fn byte_of(&self, chars: usize) -> Option<usize> {
        if chars >= self.chars {
            return (chars == self.chars).then_some(self.text.len());
        }
        let mark = self.marks[chars / Self::STRIDE];
        let rest = chars % Self::STRIDE;
        self.text[mark..]
            .char_indices()
            .nth(rest)
            .map(|(byte, _)| mark + byte)
    }

    /// Returns the character offset of BYTE, a boundary between characters.
    pub fn char_of(&self, byte: usize) -> usize {
        let index = self
            .marks
            .partition_point(|&mark| mark <= byte)
            .saturating_sub(1);
        let Some(&mark) = self.marks.get(index) else {
            return 0;
        };
        index * Self::STRIDE + self.text[mark..byte].chars().count()
    }
}

impl Haystack for Utf8Text {
    fn as_str(&self) -> &str {
        self.as_str()
    }

    fn byte_of(&self, chars: usize) -> Option<usize> {
        self.byte_of(chars)
    }

    fn char_of(&self, byte: usize) -> usize {
        self.char_of(byte)
    }
}

/// A buffer's text: characters by position, and a cursor where edits happen.
///
/// A position counts characters, not bytes, from 0 to [`Self::len`]. A line
/// ends at a newline, and a text that ends in one has an empty last line.
/// [`Utf8GapBuffer`](crate::Utf8GapBuffer) is the implementation the front
/// ends give the editor, [`GapBuffer`](crate::GapBuffer) the other one;
/// `buffer_conformance_tests` checks what every implementation has to do.
///
/// # Examples
///
/// ```
/// use rsedit_core::{BufferTrait, GapBuffer};
///
/// let mut text = GapBuffer::from("one\ntwo");
/// assert_eq!(text.line_count(), 2);
/// text.cursor_move(1, 0);
/// text.insert('>');
/// assert_eq!(text.to_string(), "one\n>two");
/// ```
pub trait BufferTrait:
    Clone + Default + ToString + Send + Sync + 'static + for<'input> From<&'input str>
{
    /// Returns how many characters the text holds.
    fn len(&self) -> usize;
    /// Returns whether the text is empty.
    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Returns every character from POS onwards, in order: nothing when POS
    /// is at or past the end.
    ///
    /// What the scanner, the highlighter and search walk the text with: a
    /// stream lets an implementation walk its own storage once, rather than be
    /// asked for each character.
    fn chars_from(&self, pos: usize) -> impl Iterator<Item = char> + '_ {
        (pos..).map_while(move |i| self.at(i))
    }

    /// Returns the characters in `[from, to)`, as a string.
    ///
    /// A stale offset gives a short answer rather than an error: `to` past the
    /// end stops at the end, and `from` at or past `to` gives nothing.
    fn slice(&self, from: usize, to: usize) -> String {
        let end = to.min(self.len());
        if from >= end {
            return String::new();
        }
        self.chars_from(from).take(end - from).collect()
    }

    /// Returns the character at POS, or `None` at or past the end.
    fn at(&self, pos: usize) -> Option<char>;
    /// Returns the cursor's line and column.
    fn cursor_pos(&self) -> (usize, usize);
    /// Returns the cursor's position.
    fn cursor_pos_1d(&self) -> usize;
    /// Returns the line and column of POS.
    fn cursor_1d_to_2d(&self, pos: usize) -> (usize, usize);
    /// Returns the position at LINE and COL. A column past the end of its line
    /// stops at the line's end, and a line past the last at the end of the
    /// text.
    fn cursor_2d_to_1d(&self, line: usize, col: usize) -> usize;
    /// Moves the cursor one character forward. False at the end of the text.
    fn cursor_move_forward(&mut self) -> bool;
    /// Moves the cursor one character back. False at the start of the text.
    fn cursor_move_backward(&mut self) -> bool;
    /// Moves the cursor to LINE and COL, clamped as
    /// [`Self::cursor_2d_to_1d`] clamps them.
    fn cursor_move(&mut self, line: usize, col: usize);
    /// Returns the position of the nearest C before the cursor.
    fn find_backward(&mut self, c: char) -> Option<usize>;
    /// Returns the position of the nearest C after the character at the
    /// cursor.
    fn find_forward(&mut self, c: char) -> Option<usize>;
    /// Inserts C at the cursor, and leaves the cursor after it.
    fn insert(&mut self, c: char);
    /// Deletes the character before the cursor, if there is one.
    fn delete(&mut self);
    /// Returns how many lines the text has: one more than its newlines.
    fn line_count(&self) -> usize;
    /// Returns how many characters LINE has, its newline not counted; 0 for
    /// a line past the end. Read from the line here; an implementation that
    /// indexes its lines answers without reading the line, as
    /// [`GapBuffer`](crate::GapBuffer) does, so that a line of megabytes
    /// costs no more than a short one.
    fn line_length(&self, line: usize) -> usize {
        self.get_lines(line, line + 1)
            .first()
            .map_or(0, |text| text.chars().count())
    }
    /// Returns the lines from START_LINE up to but not including END_LINE,
    /// without their newlines. A line past the end of the text comes back
    /// empty, so there are always `end_line - start_line` of them.
    fn get_lines(&self, start_line: usize, end_line: usize) -> Vec<String>;
    /// Removes all the text, leaving the cursor at the start: in one step,
    /// not a character at a time.
    fn clear(&mut self);

    /// Returns the text as UTF-8, for a regular expression to be matched
    /// against. Copied at every call here; an implementation may keep the
    /// copy until its text changes, as [`GapBuffer`](crate::GapBuffer) does,
    /// so that the searches of one text -- each key of an incremental
    /// search, each `C-s` after it -- share one copy.
    fn utf8(&self) -> Arc<Utf8Text> {
        Arc::new(Utf8Text::of(self.chars_from(0)))
    }

    /// Runs F on what a regular expression is matched against to look
    /// between FROM and TO: the UTF-8 copy ([`Self::utf8`]), or the text
    /// itself where an implementation has that stretch of it in one piece,
    /// as [`Utf8GapBuffer`](crate::Utf8GapBuffer) has what lies on one side
    /// of the cursor.
    fn with_haystack<R>(&self, _from: usize, _to: usize, f: impl FnOnce(&dyn Haystack) -> R) -> R {
        f(&*self.utf8())
    }
}
