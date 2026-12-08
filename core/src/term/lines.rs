//! What the bytes a program writes mean in a buffer of lines rather than on a
//! grid: SGR colours the text, CR and BS go back along the line, which what
//! follows writes over, EL erases it; OSC 7 is read, and every other sequence
//! goes. eshell, compile and shell-command show their output so.
//!
//! Design: `doc/architettura-editor.typ, <term-righe>`.
use super::parser::{Params, Parser, Perform};
use super::style::CellStyle;
use super::terminal::rendition;
use std::borrow::Cow;

/// What one read of the output becomes in the buffer.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Rendered {
    /// How many characters before the end of the output go first: the part
    /// of its last line that the read wrote over or erased.
    pub(crate) delete: usize,
    /// The text that goes in their place.
    pub(crate) text: String,
    /// The runs of TEXT not in the default style: their first and their end
    /// characters, from the start of TEXT, and their style.
    pub(crate) spans: Vec<(usize, usize, CellStyle)>,
    /// What each OSC 7 said after `7;`, in order: where the program is.
    pub(crate) directories: Vec<String>,
}

/// Where the bytes read are with respect to an OSC: what tells one whose ST
/// lost its `\`, as a shell may write its prompt, from the next sequence.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Osc {
    #[default]
    Out,
    /// After an ESC.
    Escape,
    In,
    /// After an ESC in the string.
    InEscape,
}

/// A program's output, read a line at a time: the last line is kept, with
/// its styles, until a newline ends it, so that a CR can write over it.
#[derive(Default)]
pub(crate) struct Lines {
    parser: Parser,
    osc: Osc,
    line: Line,
}

/// The last line, and what is being rendered of the read.
#[derive(Default)]
struct Line {
    /// The style SGR gave the characters written.
    pen: CellStyle,
    /// The characters of the line, each with its style.
    cells: Vec<(char, CellStyle)>,
    /// Where the next character goes.
    column: usize,
    /// How many of CELLS the buffer has, as they were last rendered.
    shown: usize,
    /// The first cell changed since: the buffer has those before it right.
    changed: usize,
    out: Rendered,
    /// How many characters `out.text` has.
    out_chars: usize,
}

impl Lines {
    /// Reads BYTES, which carry on from the last read, and returns what they
    /// change in the buffer.
    pub(crate) fn feed(&mut self, bytes: &[u8]) -> Rendered {
        let bytes = self.mend(bytes);
        self.parser.advance(&bytes, &mut self.line);
        self.line.flush(false);
        self.line.out_chars = 0;
        std::mem::take(&mut self.line.out)
    }

    /// Whether the last line is empty: what was rendered ends a line, or
    /// there is none.
    pub(crate) fn at_line_start(&self) -> bool {
        self.line.cells.is_empty()
    }

    /// Starts a new line, keeping the style and a sequence cut short, when
    /// the buffer's line before the end of the output, COLUMN characters
    /// long, is not the one last rendered: something else has written there.
    pub(crate) fn follow(&mut self, column: usize) {
        if column != self.line.shown {
            self.line.cells.clear();
            self.line.column = 0;
            self.line.shown = 0;
            self.line.changed = 0;
        }
    }

    /// BYTES with the `\` put back after the ESC that ends an OSC without
    /// it: what follows is text, not a sequence the ESC would start, unless
    /// it starts a CSI or another OSC.
    fn mend<'a>(&mut self, bytes: &'a [u8]) -> Cow<'a, [u8]> {
        let mut mended: Option<Vec<u8>> = None;
        for (at, &byte) in bytes.iter().enumerate() {
            self.osc = match (self.osc, byte) {
                (Osc::InEscape, b'\\' | b'[') => Osc::Out,
                (Osc::InEscape, b']') => Osc::In,
                (Osc::InEscape, _) => {
                    mended.get_or_insert_with(|| bytes[..at].to_vec()).push(b'\\');
                    if byte == 0x1B { Osc::Escape } else { Osc::Out }
                }
                (Osc::In, 0x1B) => Osc::InEscape,
                (Osc::In, 0x07 | 0x18 | 0x1A) => Osc::Out,
                (Osc::In, _) => Osc::In,
                (_, 0x1B) => Osc::Escape,
                (Osc::Escape, b']') => Osc::In,
                _ => Osc::Out,
            };
            if let Some(mended) = &mut mended {
                mended.push(byte);
            }
        }
        mended.map_or(Cow::Borrowed(bytes), Cow::Owned)
    }
}

impl Line {
    /// Writes C at the column, over what is there, with the pen.
    fn put(&mut self, c: char) {
        // Past the end, after EL has erased it: blanks up to the column.
        while self.cells.len() < self.column {
            self.cells.push((' ', CellStyle::default()));
        }
        let cell = (c, self.pen);
        if self.column == self.cells.len() {
            self.cells.push(cell);
        } else if self.cells[self.column] != cell {
            self.cells[self.column] = cell;
            self.changed = self.changed.min(self.column);
        }
        self.column += 1;
    }

    /// EL: erases from the column to the end of the line, MODE 0; from its
    /// start to the column, 1; all of it, 2.
    fn erase(&mut self, mode: u16) {
        match mode {
            0 if self.column < self.cells.len() => {
                self.cells.truncate(self.column);
                self.changed = self.changed.min(self.column);
            }
            1 => {
                let end = (self.column + 1).min(self.cells.len());
                self.cells[..end].fill((' ', CellStyle::default()));
                self.changed = 0;
            }
            2 => {
                self.cells.clear();
                self.changed = 0;
            }
            _ => {}
        }
    }

    /// Renders what changed of the line, and the newline that ends it if
    /// NEWLINE.
    fn flush(&mut self, newline: bool) {
        let from = self.changed.min(self.cells.len());
        // Only the first line of a read is one the buffer has.
        self.out.delete += self.shown - from;
        let mut run: Option<(usize, CellStyle)> = None;
        for at in from..self.cells.len() {
            let (c, style) = self.cells[at];
            if run.is_some_and(|(_, current)| current != style) {
                self.end_run(run.take());
            }
            run.get_or_insert((self.out_chars, style));
            self.out.text.push(c);
            self.out_chars += 1;
        }
        self.end_run(run);
        if newline {
            self.out.text.push('\n');
            self.out_chars += 1;
            self.cells.clear();
            self.column = 0;
            self.shown = 0;
        } else {
            self.shown = self.cells.len();
        }
        self.changed = self.shown;
    }

    /// Keeps RUN, which ends where the text rendered does, if it is styled.
    fn end_run(&mut self, run: Option<(usize, CellStyle)>) {
        if let Some((start, style)) = run
            && style != CellStyle::default()
        {
            self.out.spans.push((start, self.out_chars, style));
        }
    }
}

impl Perform for Line {
    fn print(&mut self, text: &str) {
        for c in text.chars() {
            self.put(c);
        }
    }

    fn execute(&mut self, control: u8) {
        match control {
            b'\n' => self.flush(true),
            b'\r' => self.column = 0,
            0x08 => self.column = self.column.saturating_sub(1),
            b'\t' => self.put('\t'),
            _ => {}
        }
    }

    fn esc_dispatch(&mut self, _intermediates: &[u8], _final_byte: u8) {}

    fn csi_dispatch(&mut self, params: &Params, intermediates: &[u8], final_byte: u8) {
        match (intermediates, final_byte) {
            ([], b'm') => self.pen = rendition(self.pen, params),
            ([], b'K') => self.erase(params.iter().next().map_or(0, |param| param[0])),
            _ => {}
        }
    }

    fn osc_dispatch(&mut self, data: &[u8], _bell: bool) {
        if let Some(path) = data.strip_prefix(b"7;") {
            self.out
                .directories
                .push(String::from_utf8_lossy(path).into_owned());
        }
    }

    fn dcs_dispatch(&mut self, _: &Params, _: &[u8], _: u8, _: &[u8]) {}
}
