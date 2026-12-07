//! The parser of what a program writes to a terminal: the state machine Paul
//! Williams drew for DEC's terminals, written by hand. Bytes go in; text,
//! controls and sequences come out, to a `Perform`, in the order the bytes
//! said them. It knows nothing of a grid or of an editor.
//!
//! Design: `doc/architettura-editor.typ, <term-parser>`.

/// The most numbers the parameters of a sequence hold, sub-parameters
/// included: a sequence with more is dropped.
pub(crate) const MAX_PARAMS: usize = 32;

/// The most intermediate bytes of a sequence, a private marker included: a
/// sequence with more is dropped.
pub(crate) const MAX_INTERMEDIATES: usize = 2;

/// The longest string of an OSC or a DCS. A megabyte holds a clipboard of some
/// 750 KB in base64, for OSC 52; a longer string is read to its end and
/// dropped, so that one that never ends cannot make the memory grow.
pub(crate) const STRING_LIMIT: usize = 1 << 20;

/// What the string buffer keeps of its memory once a string is over.
const STRING_KEPT: usize = 4096;

/// The bytes that end a run of text: the C0 controls, DEL, and 0xC2, which
/// starts the C1 controls written in UTF-8 as well as characters as `°`.
const ENDS_TEXT: [bool; 256] = {
    let mut ends = [false; 256];
    let mut byte = 0;
    while byte < 256 {
        ends[byte] = byte < 0x20 || byte == 0x7F || byte == 0xC2;
        byte += 1;
    }
    ends
};

/// What the parser hands on: the semantics of a terminal implements it.
pub(crate) trait Perform {
    /// Text to show: the characters between two controls, whole, as far as
    /// the read brought them. None of them is a control; an invalid byte has
    /// become U+FFFD.
    fn print(&mut self, text: &str);

    /// A C0 control but ESC: BEL, BS, HT, LF, CR and the others. CAN and SUB
    /// come here too, once they have cancelled the sequence they cut short.
    fn execute(&mut self, control: u8);

    /// `ESC` INTERMEDIATES FINAL, as `ESC ( B` or `ESC 7`. The `\` of ST
    /// comes here, after the string it ended.
    fn esc_dispatch(&mut self, intermediates: &[u8], final_byte: u8);

    /// `CSI` PARAMS INTERMEDIATES FINAL. A private marker, as the `?` of
    /// `CSI ? 1049 h`, is among the intermediates.
    fn csi_dispatch(&mut self, params: &Params, intermediates: &[u8], final_byte: u8);

    /// The string of an OSC, whole and as it came -- `0;title` --, and
    /// whether BEL ended it rather than ESC.
    fn osc_dispatch(&mut self, data: &[u8], bell: bool);

    /// `DCS` PARAMS INTERMEDIATES FINAL and the string after it, whole.
    fn dcs_dispatch(&mut self, params: &Params, intermediates: &[u8], final_byte: u8, data: &[u8]);
}

/// The parameters of a CSI or a DCS: numbers between `;`, each perhaps with
/// sub-parameters after `:`, as in `38:2::255:128:0`. A missing number is 0,
/// and one past 65535 is 65535.
#[derive(Default)]
pub(crate) struct Params {
    values: [u16; MAX_PARAMS],
    /// Bit N is set when value N follows a `:`: a sub-parameter.
    sub: u32,
    len: usize,
}

impl Params {
    /// Returns each parameter with its sub-parameters: `38:2::255:128:0` is
    /// one, `[38, 2, 0, 255, 128, 0]`.
    pub(crate) fn iter(&self) -> impl Iterator<Item = &[u16]> {
        let mut start = 0;
        std::iter::from_fn(move || {
            if start == self.len {
                return None;
            }
            let mut end = start + 1;
            while end < self.len && self.sub & (1 << end) != 0 {
                end += 1;
            }
            let parameter = &self.values[start..end];
            start = end;
            Some(parameter)
        })
    }

    fn is_full(&self) -> bool {
        self.len == MAX_PARAMS
    }

    fn push(&mut self, value: u16, sub: bool) {
        self.values[self.len] = value;
        if sub {
            self.sub |= 1 << self.len;
        }
        self.len += 1;
    }

    fn clear(&mut self) {
        self.sub = 0;
        self.len = 0;
    }
}

/// Where in the parameters and intermediates of a CSI or a DCS the parser is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Step {
    /// Right after the introducer: a private marker may come.
    Entry,
    Param,
    Intermediate,
    /// Malformed: read to its final byte, and dropped.
    Ignore,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Introducer {
    Csi,
    Dcs,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
enum State {
    /// Text and controls.
    #[default]
    Ground,
    Escape,
    EscapeIntermediate,
    /// The parameters and intermediates of a CSI or a DCS.
    Header(Introducer, Step),
    DcsString,
    OscString,
    /// SOS, PM, APC and a malformed DCS: read to their end, and dropped.
    IgnoredString,
}

/// The parser of one terminal's output. It keeps, between two reads, the
/// sequence it is in and the start of a character cut in two.
#[derive(Default)]
pub(crate) struct Parser {
    state: State,
    params: Params,
    /// The number being read, not yet among PARAMS.
    param: u16,
    /// Whether PARAM follows a `:`.
    param_is_sub: bool,
    intermediates: [u8; MAX_INTERMEDIATES],
    intermediates_len: usize,
    /// Whether the sequence being read has too many parameters or
    /// intermediates, and is to be dropped.
    too_long: bool,
    /// The final byte of the DCS whose string is being read.
    dcs_final: u8,
    /// The string of an OSC or a DCS, as far as it has come.
    string: Vec<u8>,
    /// Whether that string went past `STRING_LIMIT`.
    string_too_long: bool,
    /// The start of a character the end of the last read cut in two.
    partial: [u8; 4],
    partial_len: usize,
}

impl Parser {
    /// Reads BYTES, which carry on from the last read, and hands PERFORM what
    /// they say.
    pub(crate) fn advance<P: Perform>(&mut self, bytes: &[u8], perform: &mut P) {
        let mut at = 0;
        if self.partial_len > 0 {
            at = self.complete_char(bytes, perform);
        }
        while at < bytes.len() {
            at += match self.state {
                State::Ground => self.ground(&bytes[at..], perform),
                _ => {
                    self.sequence_byte(bytes[at], perform);
                    1
                }
            };
        }
    }

    /// Reads, from the start of BYTES, a run of text and the control that
    /// ends it, and returns how many bytes that was.
    fn ground<P: Perform>(&mut self, bytes: &[u8], perform: &mut P) -> usize {
        let mut end = 0;
        while end < bytes.len() {
            let byte = bytes[end];
            if !ENDS_TEXT[usize::from(byte)]
                || (byte == 0xC2 && !matches!(bytes.get(end + 1), Some(0x80..=0x9F)))
            {
                end += 1;
            } else {
                break;
            }
        }
        self.text(&bytes[..end], end == bytes.len(), perform);
        match bytes.get(end) {
            None => end,
            // A C1 control written in UTF-8: not a control, and not text.
            Some(0xC2) => end + 2,
            Some(0x1B) => {
                self.escape();
                end + 1
            }
            Some(0x7F) => end + 1,
            Some(&control) => {
                perform.execute(control);
                end + 1
            }
        }
    }

    /// Hands PERFORM the characters of RUN, in which there is no control: an
    /// invalid byte as U+FFFD, a C1 byte not at all. A character the end of
    /// RUN cuts short waits for the next read if AT_END, the end of RUN being
    /// the end of the read; cut by a control, it is invalid.
    fn text<P: Perform>(&mut self, mut run: &[u8], at_end: bool, perform: &mut P) {
        while !run.is_empty() {
            let error = match std::str::from_utf8(run) {
                Ok(text) => return perform.print(text),
                Err(error) => error,
            };
            let (valid, rest) = run.split_at(error.valid_up_to());
            if let Ok(text) = std::str::from_utf8(valid)
                && !text.is_empty()
            {
                perform.print(text);
            }
            let Some(invalid) = error.error_len() else {
                if at_end {
                    self.partial[..rest.len()].copy_from_slice(rest);
                    self.partial_len = rest.len();
                } else {
                    perform.print("\u{FFFD}");
                }
                return;
            };
            if !(invalid == 1 && (0x80..=0x9F).contains(&rest[0])) {
                perform.print("\u{FFFD}");
            }
            run = &rest[invalid..];
        }
    }

    /// Completes, with the first bytes of BYTES, the character the last read
    /// cut in two, hands it to PERFORM, and returns how many bytes of BYTES
    /// it took.
    fn complete_char<P: Perform>(&mut self, bytes: &[u8], perform: &mut P) -> usize {
        let had = self.partial_len;
        let took = bytes.len().min(self.partial.len() - had);
        let mut buffer = self.partial;
        buffer[had..had + took].copy_from_slice(&bytes[..took]);
        let buffer = &buffer[..had + took];
        let (valid, invalid) = match std::str::from_utf8(buffer) {
            Ok(_) => (buffer.len(), None),
            Err(error) => (error.valid_up_to(), error.error_len()),
        };
        if let Some(c) = std::str::from_utf8(&buffer[..valid])
            .ok()
            .and_then(|text| text.chars().next())
        {
            if !matches!(c, '\u{80}'..='\u{9F}') {
                perform.print(c.encode_utf8(&mut [0; 4]));
            }
            self.partial_len = 0;
            return c.len_utf8() - had;
        }
        match invalid {
            Some(invalid) => {
                perform.print("\u{FFFD}");
                self.partial_len = 0;
                invalid - had
            }
            // Still cut short: BYTES were too few.
            None => {
                self.partial[had..had + took].copy_from_slice(&bytes[..took]);
                self.partial_len = had + took;
                took
            }
        }
    }

    /// Reads BYTE, in a sequence or a string.
    fn sequence_byte<P: Perform>(&mut self, byte: u8, perform: &mut P) {
        match byte {
            // CAN and SUB cancel whatever was being read.
            0x18 | 0x1A => {
                self.end_string();
                self.state = State::Ground;
                return perform.execute(byte);
            }
            // ESC ends a string -- it starts ST -- and starts over.
            0x1B => {
                self.dispatch_string(perform);
                return self.escape();
            }
            _ => {}
        }
        match self.state {
            State::Ground => unreachable!("text is read a run at a time"),
            State::Escape | State::EscapeIntermediate => self.escape_byte(byte, perform),
            State::Header(introducer, step) => self.header_byte(introducer, step, byte, perform),
            State::OscString => match byte {
                0x07 => {
                    if !self.string_too_long {
                        perform.osc_dispatch(&self.string, true);
                    }
                    self.end_string();
                    self.state = State::Ground;
                }
                0x00..=0x1F => {}
                _ => self.put(byte),
            },
            State::DcsString => match byte {
                0x7F => {}
                _ => self.put(byte),
            },
            State::IgnoredString => {}
        }
    }

    /// Starts reading an escape sequence, forgetting what the last one
    /// collected.
    fn escape(&mut self) {
        self.state = State::Escape;
        self.params.clear();
        self.param = 0;
        self.param_is_sub = false;
        self.intermediates_len = 0;
        self.too_long = false;
    }

    /// Reads BYTE after ESC.
    fn escape_byte<P: Perform>(&mut self, byte: u8, perform: &mut P) {
        let first = self.state == State::Escape;
        match byte {
            0x00..=0x1F => perform.execute(byte),
            0x20..=0x2F => {
                self.collect(byte);
                self.state = State::EscapeIntermediate;
            }
            b'[' if first => self.state = State::Header(Introducer::Csi, Step::Entry),
            b'P' if first => self.state = State::Header(Introducer::Dcs, Step::Entry),
            b']' if first => {
                self.string_too_long = false;
                self.state = State::OscString;
            }
            b'X' | b'^' | b'_' if first => self.state = State::IgnoredString,
            0x30..=0x7E => {
                if !self.too_long {
                    perform.esc_dispatch(&self.intermediates[..self.intermediates_len], byte);
                }
                self.state = State::Ground;
            }
            // DEL, and the bytes of 8 bits.
            _ => {}
        }
    }

    /// Reads BYTE in the parameters and intermediates of a CSI or a DCS, at
    /// STEP.
    fn header_byte<P: Perform>(
        &mut self,
        introducer: Introducer,
        step: Step,
        byte: u8,
        perform: &mut P,
    ) {
        let next = match (step, byte) {
            // Carried out in a CSI, where they are; ignored in a DCS.
            (_, 0x00..=0x1F) => {
                if introducer == Introducer::Csi {
                    perform.execute(byte);
                }
                step
            }
            (Step::Ignore, 0x40..=0x7E) => {
                self.state = State::Ground;
                return;
            }
            (Step::Ignore, _) => step,
            (Step::Entry | Step::Param, b'0'..=b'9') => {
                if self.params.is_full() {
                    self.too_long = true;
                } else {
                    let digit = u16::from(byte - b'0');
                    self.param = self.param.saturating_mul(10).saturating_add(digit);
                }
                Step::Param
            }
            (Step::Entry | Step::Param, b':' | b';') => {
                self.end_param();
                self.param_is_sub = byte == b':';
                Step::Param
            }
            (Step::Entry, 0x3C..=0x3F) => {
                self.collect(byte);
                Step::Param
            }
            (_, 0x20..=0x2F) => {
                self.collect(byte);
                Step::Intermediate
            }
            (_, 0x30..=0x3F) => Step::Ignore,
            (_, 0x40..=0x7E) => return self.end_header(introducer, byte, perform),
            // DEL, and the bytes of 8 bits.
            _ => step,
        };
        self.state = match (introducer, next) {
            (Introducer::Dcs, Step::Ignore) => State::IgnoredString,
            _ => State::Header(introducer, next),
        };
    }

    /// Ends the parameters of a CSI, handing it to PERFORM, or of a DCS,
    /// whose string comes next.
    fn end_header<P: Perform>(&mut self, introducer: Introducer, final_byte: u8, perform: &mut P) {
        self.end_param();
        let intermediates = &self.intermediates[..self.intermediates_len];
        self.state = match introducer {
            Introducer::Csi => {
                if !self.too_long {
                    perform.csi_dispatch(&self.params, intermediates, final_byte);
                }
                State::Ground
            }
            Introducer::Dcs if self.too_long => State::IgnoredString,
            Introducer::Dcs => {
                self.dcs_final = final_byte;
                self.string_too_long = false;
                State::DcsString
            }
        };
    }

    /// Ends the number being read.
    fn end_param(&mut self) {
        if self.params.is_full() {
            self.too_long = true;
        } else {
            self.params.push(self.param, self.param_is_sub);
            self.param = 0;
        }
    }

    fn collect(&mut self, byte: u8) {
        if self.intermediates_len == MAX_INTERMEDIATES {
            self.too_long = true;
        } else {
            self.intermediates[self.intermediates_len] = byte;
            self.intermediates_len += 1;
        }
    }

    /// Adds BYTE to the string being read, unless it is too long already.
    fn put(&mut self, byte: u8) {
        if self.string.len() == STRING_LIMIT {
            self.string_too_long = true;
        } else {
            self.string.push(byte);
        }
    }

    /// Hands PERFORM the OSC or the DCS that ESC ends, if one is being read.
    fn dispatch_string<P: Perform>(&mut self, perform: &mut P) {
        if !self.string_too_long {
            let intermediates = &self.intermediates[..self.intermediates_len];
            match self.state {
                State::OscString => perform.osc_dispatch(&self.string, false),
                State::DcsString => {
                    perform.dcs_dispatch(&self.params, intermediates, self.dcs_final, &self.string)
                }
                _ => {}
            }
        }
        self.end_string();
    }

    /// Forgets the string being read, giving back the memory a long one took.
    fn end_string(&mut self) {
        self.string.clear();
        self.string.shrink_to(STRING_KEPT);
    }
}
