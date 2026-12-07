//! The semantics of xterm: what the text, controls and sequences the parser
//! reads do to a terminal's grid. A `Terminal` is a terminal without a
//! process: bytes go in; the grid, the modes the input and the drawing read,
//! the answers for the program and the events for the editor come out.
//!
//! Design: `doc/architettura-editor.typ, <term-semantica>`.
use std::collections::{HashMap, VecDeque};
use std::mem;

use crate::term::grid::{Cursor, Erase, Grid, Reflow, char_cells};
use crate::term::parser::{Params, Parser, Perform};
use crate::term::style::{CellStyle, Color, Palette, Underline};

/// A tab stop every so many columns, until a program sets its own.
const TAB_WIDTH: usize = 8;

/// The most events the queue holds, and the most bytes of text: past
/// either, the oldest go.
pub(crate) const EVENT_LIMIT: usize = 1024;
pub(crate) const EVENT_BYTES: usize = 4 << 20;

/// The longest text OSC 52 puts in the clipboard, decoded; a longer one is
/// dropped.
pub(crate) const CLIPBOARD_LIMIT: usize = 1 << 19;

/// The most links of OSC 8 the cells can carry, and the longest URI of one.
const LINK_LIMIT: usize = 4096;
const URI_LIMIT: usize = 2083;

/// What the mouse reports, as a program asked with modes 1000, 1002 and 1003.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum MouseMode {
    #[default]
    Off,
    /// 1000: the presses and releases of the buttons.
    Click,
    /// 1002: those, and the motion with a button down.
    Drag,
    /// 1003: those, and all the motion.
    Motion,
}

/// The shape of the cursor, as DECSCUSR sets it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum CursorShape {
    #[default]
    Block,
    Underline,
    Bar,
}

/// The modes a program sets that the input and the drawing read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Modes {
    /// DECCKM: the arrows send `ESC O` rather than `CSI`.
    pub(crate) cursor_keys: bool,
    /// LNM: Return sends CR LF, and LF, VT and FF go to the start of the row.
    pub(crate) newline: bool,
    /// DECTCEM: whether the cursor shows.
    pub(crate) cursor_visible: bool,
    pub(crate) cursor_shape: CursorShape,
    pub(crate) cursor_blink: bool,
    /// 2004: a paste comes between `CSI 200 ~` and `CSI 201 ~`.
    pub(crate) bracketed_paste: bool,
    /// 1004: the program hears when the terminal gains and loses the focus.
    pub(crate) focus: bool,
    pub(crate) mouse: MouseMode,
    /// 1006: the mouse reports in the form of SGR.
    pub(crate) mouse_sgr: bool,
    /// 2026: the program is drawing a frame, not to be shown half done.
    pub(crate) synchronized: bool,
    /// DECKPAM, or 66: the keypad sends `ESC O` and a letter rather than its
    /// characters.
    pub(crate) keypad: bool,
}

impl Default for Modes {
    fn default() -> Self {
        Modes {
            cursor_keys: false,
            newline: false,
            cursor_visible: true,
            cursor_shape: CursorShape::Block,
            cursor_blink: false,
            bracketed_paste: false,
            focus: false,
            mouse: MouseMode::Off,
            mouse_sgr: false,
            synchronized: false,
            keypad: false,
        }
    }
}

/// What a program tells the editor rather than the screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Event {
    /// OSC 0 and 2: the title.
    Title(String),
    /// OSC 7, `file://HOST/PATH`: the working directory, its host perhaps
    /// empty and its path decoded.
    Directory { host: String, path: String },
    /// OSC 8: the URI of a link that starts. The cells written until it ends
    /// carry it.
    Hyperlink(String),
    /// OSC 52: the selections named, as `c` or `p`, and the text to put in
    /// them; `None` when the program asks what they hold.
    Clipboard {
        targets: String,
        text: Option<String>,
    },
    /// OSC 133: a mark of the prompt or of a command.
    Prompt(PromptMark),
    /// BEL.
    Bell,
    /// OSC 51 `E`, as vterm's: the call a shell function asks for.
    Eval(String),
    /// Any other OSC or DCS, as it came between its start and its end: `]`
    /// and the string of an OSC, `P` and the rest of a DCS, whose missing
    /// parameters are 0.
    Sequence(String),
}

impl Event {
    /// The bytes of text the event holds.
    fn size(&self) -> usize {
        match self {
            Event::Title(text)
            | Event::Hyperlink(text)
            | Event::Eval(text)
            | Event::Sequence(text) => text.len(),
            Event::Directory { host, path } => host.len() + path.len(),
            Event::Clipboard { targets, text } => {
                targets.len() + text.as_ref().map_or(0, String::len)
            }
            Event::Prompt(_) | Event::Bell => 0,
        }
    }
}

/// A mark of OSC 133, as a shell sets them around its prompt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PromptMark {
    /// `A`: the prompt starts.
    Prompt,
    /// `B`: the prompt ends, and the command the user writes starts.
    Command,
    /// `C`: the command runs, and its output starts.
    Output,
    /// `D`: the command is over, with its status if the shell gave it.
    Done(Option<i32>),
}

/// What G0 or G1 holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Charset {
    #[default]
    Ascii,
    /// DEC's special graphics: the lines of a box in place of `j` to `x`.
    DecGraphics,
}

/// What DECSC keeps and DECRC gives back. The default is what DECRC gives
/// when nothing was saved: the home, the default style, no DECOM, ASCII.
#[derive(Clone, Copy, Default)]
struct SavedCursor {
    cursor: Cursor,
    pen: CellStyle,
    origin: bool,
    charsets: [Charset; 2],
    shift: usize,
}

/// A terminal without a process: the bytes a program writes go through the
/// parser and do to the grid what they would do in xterm.
pub(crate) struct Terminal {
    parser: Parser,
    grid: Grid,
    modes: Modes,
    /// The style of the characters written, which SGR changes.
    pen: CellStyle,
    /// DECOM: the rows of CUP and VPA count from the top of the scrolling
    /// region, and the cursor stays in it.
    origin: bool,
    /// The tab stops, by column.
    tabs: Vec<bool>,
    /// G0 and G1, and which of the two SI and SO made the one in use.
    charsets: [Charset; 2],
    shift: usize,
    /// What DECSC saved on the main screen, and on the alternate one.
    saved: [SavedCursor; 2],
    /// The last character written, as it came, before G0 or G1 made it
    /// another: REP repeats it in the set in use. A control forgets it.
    last: Option<char>,
    /// The colors OSC 4, 10 and 11 answer with.
    palette: Palette,
    /// The answers to the program's questions, to be written to it at once.
    responses: Vec<u8>,
    /// The events for the editor, the oldest first, and the bytes of text
    /// they hold.
    events: VecDeque<Event>,
    event_bytes: usize,
    /// The URIs of the links of OSC 8, the first being link 1, and the link
    /// of each id and URI.
    links: Vec<String>,
    link_ids: HashMap<(String, String), u16>,
    /// OSC 133 `A` came, and the next cell written starts a prompt.
    prompt_pending: bool,
}

impl Terminal {
    /// Returns a blank terminal of COLS by ROWS, whose scrollback keeps at
    /// most SCROLLBACK lines.
    pub(crate) fn new(cols: usize, rows: usize, scrollback: usize) -> Terminal {
        let grid = Grid::new(cols, rows, scrollback);
        Terminal {
            parser: Parser::default(),
            tabs: default_tabs(grid.cols()),
            grid,
            modes: Modes::default(),
            pen: CellStyle::default(),
            origin: false,
            charsets: [Charset::Ascii; 2],
            shift: 0,
            saved: [SavedCursor::default(); 2],
            last: None,
            palette: Palette::default(),
            responses: Vec::new(),
            events: VecDeque::new(),
            event_bytes: 0,
            links: Vec::new(),
            link_ids: HashMap::new(),
            prompt_pending: false,
        }
    }

    /// Reads BYTES, which carry on from the last read, and does what they
    /// say.
    pub(crate) fn advance(&mut self, bytes: &[u8]) {
        let mut parser = mem::take(&mut self.parser);
        parser.advance(bytes, self);
        self.parser = parser;
    }

    pub(crate) fn grid(&self) -> &Grid {
        &self.grid
    }

    pub(crate) fn modes(&self) -> &Modes {
        &self.modes
    }

    /// Makes PALETTE the colors OSC 4, 10 and 11 answer with.
    pub(crate) fn set_palette(&mut self, palette: Palette) {
        self.palette = palette;
    }

    /// Returns the answers to the program's questions since the last call,
    /// to be written to it.
    pub(crate) fn take_responses(&mut self) -> Vec<u8> {
        mem::take(&mut self.responses)
    }

    /// Returns whether events for the editor are waiting.
    pub(crate) fn has_events(&self) -> bool {
        !self.events.is_empty()
    }

    /// Returns the events for the editor since the last call, the oldest
    /// first.
    pub(crate) fn take_events(&mut self) -> Vec<Event> {
        self.event_bytes = 0;
        self.events.drain(..).collect()
    }

    /// Returns the URI of LINK, as `CellStyle::link` names it.
    pub(crate) fn link(&self, link: u16) -> Option<&str> {
        let n = usize::from(link).checked_sub(1)?;
        self.links.get(n).map(String::as_str)
    }

    /// Makes the terminal COLS by ROWS, as `Grid::resize` does. The new
    /// columns have a tab stop every 8.
    pub(crate) fn resize(&mut self, cols: usize, rows: usize, reflow: Reflow) {
        self.grid.resize(cols, rows, reflow);
        let old = self.tabs.len();
        self.tabs.truncate(self.grid.cols());
        self.tabs
            .extend((old..self.grid.cols()).map(|col| col % TAB_WIDTH == 0));
    }

    /// Moves the cursor to ROW and COL; with DECOM, ROW counts from the top
    /// of the scrolling region, and the cursor stays in it.
    fn goto_origin(&mut self, row: usize, col: usize) {
        let (top, bottom) = if self.origin {
            self.grid.scroll_region()
        } else {
            (0, self.grid.rows())
        };
        self.grid.goto((top + row).min(bottom - 1), col);
    }

    /// Moves the cursor N rows up: no further than the top of the scrolling
    /// region, if it starts there or below.
    fn cursor_up(&mut self, n: usize) {
        let (top, _) = self.grid.scroll_region();
        let Cursor { row, col, .. } = self.grid.cursor();
        let limit = if row >= top { top } else { 0 };
        self.grid.goto(row.saturating_sub(n).max(limit), col);
    }

    /// Moves the cursor N rows down: no further than the bottom of the
    /// scrolling region, if it starts there or above.
    fn cursor_down(&mut self, n: usize) {
        let (_, bottom) = self.grid.scroll_region();
        let Cursor { row, col, .. } = self.grid.cursor();
        let limit = if row < bottom {
            bottom - 1
        } else {
            self.grid.rows() - 1
        };
        self.grid.goto(row.saturating_add(n).min(limit), col);
    }

    fn goto_col(&mut self, col: usize) {
        let row = self.grid.cursor().row;
        self.grid.goto(row, col);
    }

    /// Takes the cursor out of the wrap in suspense: an erase does.
    fn reset_wrap(&mut self) {
        let Cursor { row, col, .. } = self.grid.cursor();
        self.grid.goto(row, col);
    }

    /// Moves the cursor to the Nth tab stop on its right, or to the last
    /// column. At the last column, it stays as it is.
    fn tab_forward(&mut self, n: usize) {
        let col = self.grid.cursor().col;
        let last = self.grid.cols() - 1;
        let mut to = col;
        for _ in 0..n {
            to = (to + 1..last).find(|&c| self.tabs[c]).unwrap_or(last);
            if to == last {
                break;
            }
        }
        if to != col {
            self.goto_col(to);
        }
    }

    /// Moves the cursor to the Nth tab stop on its left, or to the first
    /// column.
    fn tab_backward(&mut self, n: usize) {
        let mut to = self.grid.cursor().col;
        for _ in 0..n {
            to = (0..to).rev().find(|&c| self.tabs[c]).unwrap_or(0);
        }
        self.goto_col(to);
    }

    /// Inserts N rows at the cursor's, or deletes them, if it is in the
    /// scrolling region; the cursor goes to the first column.
    fn edit_lines(&mut self, n: usize, insert: bool) {
        let (top, bottom) = self.grid.scroll_region();
        let row = self.grid.cursor().row;
        if !(top..bottom).contains(&row) {
            return;
        }
        if insert {
            self.grid.insert_lines(n);
        } else {
            self.grid.delete_lines(n);
        }
        self.grid.goto(row, 0);
    }

    fn set_pen(&mut self, pen: CellStyle) {
        self.pen = pen;
        self.grid.set_style(pen);
    }

    /// DECSC: keeps the cursor, the pen, DECOM and the character sets, one
    /// copy for each screen.
    fn save_cursor(&mut self) {
        self.saved[usize::from(self.grid.is_alternate())] = SavedCursor {
            cursor: self.grid.cursor(),
            pen: self.pen,
            origin: self.origin,
            charsets: self.charsets,
            shift: self.shift,
        };
    }

    /// DECRC: gives back what DECSC kept on the screen shown, the wrap in
    /// suspense included.
    fn restore_cursor(&mut self) {
        let saved = self.saved[usize::from(self.grid.is_alternate())];
        self.set_pen(CellStyle {
            link: self.pen.link,
            ..saved.pen
        });
        self.origin = saved.origin;
        self.charsets = saved.charsets;
        self.shift = saved.shift;
        let mut cursor = saved.cursor;
        if self.origin {
            let (top, bottom) = self.grid.scroll_region();
            cursor.row = cursor.row.clamp(top, bottom - 1);
        }
        self.grid.set_cursor(cursor);
    }

    /// RIS: the terminal as it starts, the main screen blank; the scrollback
    /// stays.
    fn reset(&mut self) {
        self.grid.leave_alternate();
        self.grid.autowrap = true;
        self.grid.insert = false;
        self.set_pen(CellStyle::default());
        let rows = self.grid.rows();
        self.grid.set_scroll_region(0, rows);
        self.grid.erase_in_display(Erase::All);
        self.grid.goto(0, 0);
        self.modes = Modes::default();
        self.origin = false;
        self.tabs = default_tabs(self.grid.cols());
        self.charsets = [Charset::Ascii; 2];
        self.shift = 0;
        self.saved = [SavedCursor::default(); 2];
        self.last = None;
    }

    /// DECALN: fills the screen with `E` in the default style, makes the
    /// whole screen the scrolling region and takes the cursor home.
    fn align(&mut self) {
        let (cols, rows) = (self.grid.cols(), self.grid.rows());
        self.grid.set_scroll_region(0, rows);
        let insert = mem::replace(&mut self.grid.insert, false);
        self.grid.set_style(CellStyle::default());
        let line = "E".repeat(cols);
        for row in 0..rows {
            self.grid.goto(row, 0);
            self.grid.print(&line);
        }
        self.grid.set_style(self.pen);
        self.grid.insert = insert;
        self.grid.goto(0, 0);
    }

    /// `ESC (` and `ESC )`: makes G0 or G1, by SLOT, ASCII for `B` or DEC's
    /// special graphics for `0`. Other sets are not known, and change
    /// nothing.
    fn designate(&mut self, slot: usize, set: u8) {
        match set {
            b'B' => self.charsets[slot] = Charset::Ascii,
            b'0' => self.charsets[slot] = Charset::DecGraphics,
            _ => {}
        }
    }

    /// DECSTBM: rows TOP to BOTTOM, from 1, become the scrolling region, and
    /// the cursor goes home. A region of less than two rows changes nothing.
    fn set_region(&mut self, params: &Params) {
        let rows = self.grid.rows();
        let top = count(params, 0);
        let bottom = match arg(params, 1) {
            0 => rows,
            bottom => bottom.min(rows),
        };
        if bottom > top {
            self.grid.set_scroll_region(top - 1, bottom);
            self.goto_origin(0, 0);
        }
    }

    /// SM and RM: the modes of ANSI.
    fn set_ansi_mode(&mut self, mode: u16, on: bool) {
        match mode {
            4 => self.grid.insert = on,
            20 => self.modes.newline = on,
            _ => {}
        }
    }

    /// DECSET and DECRST: the private modes of DEC and of xterm.
    fn set_dec_mode(&mut self, mode: u16, on: bool) {
        match mode {
            1 => self.modes.cursor_keys = on,
            6 => {
                self.origin = on;
                self.goto_origin(0, 0);
            }
            7 => self.grid.autowrap = on,
            25 => self.modes.cursor_visible = on,
            47 | 1047 if on => self.grid.enter_alternate(),
            47 | 1047 => self.grid.leave_alternate(),
            66 => self.modes.keypad = on,
            1049 if on => {
                self.save_cursor();
                if self.grid.is_alternate() {
                    self.grid.erase_in_display(Erase::All);
                } else {
                    self.grid.enter_alternate();
                }
            }
            1049 => {
                self.grid.leave_alternate();
                self.restore_cursor();
            }
            1000 | 1002 | 1003 => {
                self.modes.mouse = match (on, mode) {
                    (false, _) => MouseMode::Off,
                    (true, 1000) => MouseMode::Click,
                    (true, 1002) => MouseMode::Drag,
                    (true, _) => MouseMode::Motion,
                }
            }
            1004 => self.modes.focus = on,
            1006 => self.modes.mouse_sgr = on,
            2004 => self.modes.bracketed_paste = on,
            2026 => self.modes.synchronized = on,
            _ => {}
        }
    }

    /// DECSCUSR: the shape of the cursor, and whether it blinks.
    fn set_cursor_style(&mut self, style: usize) {
        let (shape, blink) = match style {
            0 | 1 => (CursorShape::Block, true),
            2 => (CursorShape::Block, false),
            3 => (CursorShape::Underline, true),
            4 => (CursorShape::Underline, false),
            5 => (CursorShape::Bar, true),
            6 => (CursorShape::Bar, false),
            _ => return,
        };
        self.modes.cursor_shape = shape;
        self.modes.cursor_blink = blink;
    }

    /// SGR: changes the pen as PARAMS say, one after the other; none is 0.
    /// The link of OSC 8 stays.
    fn set_rendition(&mut self, params: &Params) {
        let mut pen = self.pen;
        let plain = CellStyle {
            link: pen.link,
            ..CellStyle::default()
        };
        let mut params = params.iter().peekable();
        if params.peek().is_none() {
            pen = plain;
        }
        while let Some(param) = params.next() {
            match param[0] {
                0 => pen = plain,
                1 => pen.bold = true,
                2 => pen.dim = true,
                3 => pen.italic = true,
                4 => {
                    pen.underline = match param.get(1) {
                        None | Some(1) => Underline::Single,
                        Some(0) => Underline::None,
                        Some(2) => Underline::Double,
                        Some(3) => Underline::Curly,
                        Some(4) => Underline::Dotted,
                        Some(5) => Underline::Dashed,
                        Some(_) => pen.underline,
                    }
                }
                5 | 6 => pen.blink = true,
                7 => pen.reverse = true,
                8 => pen.hidden = true,
                9 => pen.strike = true,
                21 => pen.underline = Underline::Double,
                22 => (pen.bold, pen.dim) = (false, false),
                23 => pen.italic = false,
                24 => pen.underline = Underline::None,
                25 => pen.blink = false,
                27 => pen.reverse = false,
                28 => pen.hidden = false,
                29 => pen.strike = false,
                n @ 30..=37 => pen.fg = Color::Indexed((n - 30) as u8),
                38 => pen.fg = extended_color(param, &mut params).unwrap_or(pen.fg),
                39 => pen.fg = Color::Default,
                n @ 40..=47 => pen.bg = Color::Indexed((n - 40) as u8),
                48 => pen.bg = extended_color(param, &mut params).unwrap_or(pen.bg),
                49 => pen.bg = Color::Default,
                58 => {
                    pen.underline_color =
                        extended_color(param, &mut params).unwrap_or(pen.underline_color)
                }
                59 => pen.underline_color = Color::Default,
                n @ 90..=97 => pen.fg = Color::Indexed((n - 90 + 8) as u8),
                n @ 100..=107 => pen.bg = Color::Indexed((n - 100 + 8) as u8),
                _ => {}
            }
        }
        self.set_pen(pen);
    }

    /// Puts EVENT in the queue, after dropping the oldest ones if it is full.
    fn event(&mut self, event: Event) {
        let size = event.size();
        while self.events.len() >= EVENT_LIMIT || self.event_bytes + size > EVENT_BYTES {
            let Some(old) = self.events.pop_front() else {
                break;
            };
            self.event_bytes -= old.size();
        }
        self.event_bytes += size;
        self.events.push_back(event);
    }

    /// DSR 5 and 6, and DECXCPR if DEC: the status, and where the cursor is,
    /// from 1, its row counted from the region with DECOM.
    fn report_status(&mut self, what: usize, dec: bool) {
        match what {
            5 if !dec => self.responses.extend_from_slice(b"\x1b[0n"),
            6 => {
                let Cursor { row, col, .. } = self.grid.cursor();
                let top = if self.origin {
                    self.grid.scroll_region().0
                } else {
                    0
                };
                let marker = if dec { "?" } else { "" };
                let row = row.saturating_sub(top) + 1;
                let report = format!("\x1b[{marker}{row};{}R", col + 1);
                self.responses.extend_from_slice(report.as_bytes());
            }
            _ => {}
        }
    }

    /// DECRQM: whether the mode the first of PARAMS names, of DEC or of
    /// ANSI, is set (1), reset (2) or not known (0).
    fn report_mode(&mut self, params: &Params, dec: bool) {
        let mode = arg(params, 0);
        let set = if dec {
            match mode {
                1 => self.modes.cursor_keys,
                6 => self.origin,
                7 => self.grid.autowrap,
                25 => self.modes.cursor_visible,
                47 | 1047 | 1049 => self.grid.is_alternate(),
                66 => self.modes.keypad,
                1000 => self.modes.mouse == MouseMode::Click,
                1002 => self.modes.mouse == MouseMode::Drag,
                1003 => self.modes.mouse == MouseMode::Motion,
                1004 => self.modes.focus,
                1006 => self.modes.mouse_sgr,
                2004 => self.modes.bracketed_paste,
                2026 => self.modes.synchronized,
                _ => return self.mode_report(mode, dec, 0),
            }
        } else {
            match mode {
                4 => self.grid.insert,
                20 => self.modes.newline,
                _ => return self.mode_report(mode, dec, 0),
            }
        };
        self.mode_report(mode, dec, if set { 1 } else { 2 });
    }

    fn mode_report(&mut self, mode: usize, dec: bool, state: u8) {
        let marker = if dec { "?" } else { "" };
        let report = format!("\x1b[{marker}{mode};{state}$y");
        self.responses.extend_from_slice(report.as_bytes());
    }

    /// Answers WHAT, as `4;1` or `10`, with the color RGB, the answer ended
    /// by END as the question was.
    fn report_color(&mut self, what: &str, (r, g, b): (u8, u8, u8), end: &[u8]) {
        let report = format!("\x1b]{what};rgb:{r:02x}{r:02x}/{g:02x}{g:02x}/{b:02x}{b:02x}");
        self.responses.extend_from_slice(report.as_bytes());
        self.responses.extend_from_slice(end);
    }

    /// OSC 4 with only questions, `1;?;2;?`: the colors of the palette.
    fn query_palette(&mut self, rest: &[u8], end: &[u8]) -> bool {
        let fields: Vec<&[u8]> = rest.split(|&b| b == b';').collect();
        let indexes: Option<Vec<u8>> = fields
            .chunks(2)
            .map(|pair| match pair {
                [index, b"?"] => str::from_utf8(index).ok()?.parse().ok(),
                _ => None,
            })
            .collect();
        let Some(indexes) = indexes else {
            return false;
        };
        for index in indexes {
            let rgb = self.palette.rgb(index);
            self.report_color(&format!("4;{index}"), rgb, end);
        }
        true
    }

    /// OSC 10 and 11 with only questions: the foreground, then the
    /// background, from FIRST on.
    fn query_colors(&mut self, first: usize, rest: &[u8], end: &[u8]) -> bool {
        let questions = rest.split(|&b| b == b';').count();
        if first + questions > 12 || rest.split(|&b| b == b';').any(|spec| spec != b"?") {
            return false;
        }
        for n in first..first + questions {
            let rgb = if n == 10 {
                self.palette.fg
            } else {
                self.palette.bg
            };
            self.report_color(&n.to_string(), rgb, end);
        }
        true
    }

    /// OSC 7: the directory of a `file://` URI.
    fn directory(&mut self, rest: &[u8]) -> bool {
        let Some(uri) = rest.strip_prefix(b"file://") else {
            return false;
        };
        let Some(at) = uri.iter().position(|&b| b == b'/') else {
            return false;
        };
        let (host, path) = uri.split_at(at);
        self.event(Event::Directory {
            host: lossy(host),
            path: lossy(&percent_decoded(path)),
        });
        true
    }

    /// OSC 8, `PARAMS;URI`: the cells written from now on carry the link,
    /// one for each `id=` and URI; an empty URI ends it.
    fn hyperlink(&mut self, rest: &[u8]) -> bool {
        let Some((params, uri)) = split_field(rest) else {
            return false;
        };
        let mut link = 0;
        if !uri.is_empty() && uri.len() <= URI_LIMIT {
            let id = params
                .split(|&b| b == b':')
                .find_map(|param| param.strip_prefix(b"id="))
                .unwrap_or_default();
            let uri = lossy(uri);
            let key = (lossy(id), uri.clone());
            link = match self.link_ids.get(&key) {
                Some(&link) => link,
                None if self.links.len() < LINK_LIMIT => {
                    self.links.push(uri.clone());
                    let link = self.links.len() as u16;
                    self.link_ids.insert(key, link);
                    link
                }
                None => 0,
            };
            self.event(Event::Hyperlink(uri));
        }
        self.set_pen(CellStyle { link, ..self.pen });
        true
    }

    /// OSC 52, `TARGETS;DATA`: DATA in base64 for the clipboard, or `?` to
    /// ask for it. A text past `CLIPBOARD_LIMIT`, or not in base64, is
    /// dropped.
    fn clipboard(&mut self, rest: &[u8]) -> bool {
        let Some((targets, data)) = split_field(rest) else {
            return false;
        };
        let text = if data == b"?" {
            None
        } else {
            match base64_decoded(data) {
                Some(bytes) if bytes.len() <= CLIPBOARD_LIMIT => Some(lossy(&bytes)),
                _ => return true,
            }
        };
        self.event(Event::Clipboard {
            targets: lossy(targets),
            text,
        });
        true
    }

    /// OSC 133: `A`, `B`, `C`, or `D` and the status.
    fn prompt_mark(&mut self, rest: &[u8]) -> bool {
        let mut fields = rest.split(|&b| b == b';');
        let mark = match fields.next() {
            Some(b"A") => PromptMark::Prompt,
            Some(b"B") => PromptMark::Command,
            Some(b"C") => PromptMark::Output,
            Some(b"D") => PromptMark::Done(
                fields
                    .next()
                    .and_then(|status| str::from_utf8(status).ok()?.parse().ok()),
            ),
            _ => return false,
        };
        if matches!(mark, PromptMark::Prompt) {
            self.prompt_pending = true;
        }
        self.event(Event::Prompt(mark));
        true
    }
}

impl Perform for Terminal {
    fn print(&mut self, text: &str) {
        if let Some(c) = text.chars().rev().find(|&c| char_cells(c) > 0) {
            self.last = Some(c);
        }
        let mapped: String;
        let text = if self.charsets[self.shift] == Charset::DecGraphics {
            mapped = text.chars().map(dec_graphic).collect();
            &mapped
        } else {
            text
        };
        match text.chars().next() {
            // The cell a prompt starts at carries it in its style, which the
            // scrollback and the reflow keep with it.
            Some(first) if self.prompt_pending => {
                self.prompt_pending = false;
                let (head, rest) = text.split_at(first.len_utf8());
                self.grid.set_style(CellStyle {
                    prompt: true,
                    ..self.pen
                });
                self.grid.print(head);
                self.grid.set_style(self.pen);
                self.grid.print(rest);
            }
            _ => self.grid.print(text),
        }
    }

    fn execute(&mut self, control: u8) {
        self.last = None;
        match control {
            0x08 => self.grid.backspace(),
            0x09 => self.tab_forward(1),
            0x0A..=0x0C => {
                if self.modes.newline {
                    self.grid.carriage_return();
                }
                self.grid.linefeed();
            }
            0x07 => self.event(Event::Bell),
            0x0D => self.grid.carriage_return(),
            0x0E => self.shift = 1,
            0x0F => self.shift = 0,
            _ => {}
        }
    }

    fn esc_dispatch(&mut self, intermediates: &[u8], final_byte: u8) {
        match (intermediates, final_byte) {
            ([], b'7') => self.save_cursor(),
            ([], b'8') => self.restore_cursor(),
            ([], b'D') => self.grid.linefeed(),
            ([], b'E') => {
                self.grid.carriage_return();
                self.grid.linefeed();
            }
            ([], b'H') => {
                let col = self.grid.cursor().col;
                self.tabs[col] = true;
            }
            ([], b'M') => self.grid.reverse_index(),
            ([], b'=') => self.modes.keypad = true,
            ([], b'>') => self.modes.keypad = false,
            ([], b'c') => self.reset(),
            ([b'#'], b'8') => self.align(),
            ([b'('], set) => self.designate(0, set),
            ([b')'], set) => self.designate(1, set),
            _ => {}
        }
    }

    fn csi_dispatch(&mut self, params: &Params, intermediates: &[u8], final_byte: u8) {
        let n = count(params, 0);
        match (intermediates, final_byte) {
            ([], b'@') => self.grid.insert_chars(n),
            ([], b'A') => self.cursor_up(n),
            ([], b'B' | b'e') => self.cursor_down(n),
            ([], b'C' | b'a') => {
                let col = self.grid.cursor().col;
                self.goto_col(col.saturating_add(n));
            }
            ([], b'D') => {
                let col = self.grid.cursor().col;
                self.goto_col(col.saturating_sub(n));
            }
            ([], b'E') => {
                self.cursor_down(n);
                self.grid.carriage_return();
            }
            ([], b'F') => {
                self.cursor_up(n);
                self.grid.carriage_return();
            }
            ([], b'G' | b'`') => self.goto_col(n - 1),
            ([], b'H' | b'f') => self.goto_origin(n - 1, count(params, 1) - 1),
            ([], b'I') => self.tab_forward(n),
            ([] | [b'?'], b'J') if arg(params, 0) == 3 => self.grid.clear_scrollback(),
            ([] | [b'?'], b'J') => {
                if let Some(how) = erase(params) {
                    self.grid.erase_in_display(how);
                    self.reset_wrap();
                }
            }
            ([] | [b'?'], b'K') => {
                if let Some(how) = erase(params) {
                    self.grid.erase_in_line(how);
                    self.reset_wrap();
                }
            }
            ([], b'L') => self.edit_lines(n, true),
            ([], b'M') => self.edit_lines(n, false),
            ([], b'P') => self.grid.delete_chars(n),
            ([], b'S') => self.grid.scroll_up(n),
            // With five parameters, `CSI T` is xterm's highlight tracking.
            ([], b'T') if params.iter().nth(1).is_none() => self.grid.scroll_down(n),
            ([], b'X') => {
                self.grid.erase_chars(n);
                self.reset_wrap();
            }
            ([], b'Z') => self.tab_backward(n),
            ([], b'c') if arg(params, 0) == 0 => self.responses.extend_from_slice(b"\x1b[?62;22c"),
            ([b'>'], b'c') if arg(params, 0) == 0 => {
                let version = |part: &str| part.parse::<u32>().unwrap_or(0);
                let number = version(env!("CARGO_PKG_VERSION_MAJOR")) * 10000
                    + version(env!("CARGO_PKG_VERSION_MINOR")) * 100
                    + version(env!("CARGO_PKG_VERSION_PATCH"));
                let report = format!("\x1b[>1;{number};0c");
                self.responses.extend_from_slice(report.as_bytes());
            }
            ([], b'b') => {
                if let Some(c) = self.last {
                    self.print(&c.to_string().repeat(n));
                }
            }
            ([], b'd') => {
                let col = self.grid.cursor().col;
                self.goto_origin(n - 1, col);
            }
            ([], b'g') => match arg(params, 0) {
                0 => {
                    let col = self.grid.cursor().col;
                    self.tabs[col] = false;
                }
                3 => self.tabs.fill(false),
                _ => {}
            },
            ([], b'h' | b'l') => {
                for mode in params.iter() {
                    self.set_ansi_mode(mode[0], final_byte == b'h');
                }
            }
            ([b'?'], b'h' | b'l') => {
                for mode in params.iter() {
                    self.set_dec_mode(mode[0], final_byte == b'h');
                }
            }
            ([], b'm') => self.set_rendition(params),
            ([], b'n') => self.report_status(arg(params, 0), false),
            ([b'?'], b'n') => self.report_status(arg(params, 0), true),
            ([b'$'], b'p') => self.report_mode(params, false),
            ([b'?', b'$'], b'p') => self.report_mode(params, true),
            ([b'>'], b'q') if arg(params, 0) == 0 => {
                let report = format!("\x1bP>|rsedit({})\x1b\\", env!("CARGO_PKG_VERSION"));
                self.responses.extend_from_slice(report.as_bytes());
            }
            ([], b'r') => self.set_region(params),
            ([b' '], b'q') => self.set_cursor_style(arg(params, 0)),
            _ => {}
        }
    }

    /// The questions of OSC 4, 10 and 11 have their answer, ended as they
    /// were; the others are events.
    fn osc_dispatch(&mut self, data: &[u8], bell: bool) {
        let end: &[u8] = if bell { b"\x07" } else { b"\x1b\\" };
        let (number, rest) = split_field(data).unwrap_or((data, &[]));
        let handled = match number {
            b"0" | b"2" => {
                self.event(Event::Title(lossy(rest)));
                true
            }
            b"4" => self.query_palette(rest, end),
            b"7" => self.directory(rest),
            b"8" => self.hyperlink(rest),
            b"10" => self.query_colors(10, rest, end),
            b"11" => self.query_colors(11, rest, end),
            b"51" => match rest.split_first() {
                Some((b'E', call)) => {
                    self.event(Event::Eval(lossy(call)));
                    true
                }
                _ => false,
            },
            b"52" => self.clipboard(rest),
            b"133" => self.prompt_mark(rest),
            _ => false,
        };
        if !handled {
            self.event(Event::Sequence(format!("]{}", lossy(data))));
        }
    }

    /// No DCS is handled: each is an event.
    fn dcs_dispatch(&mut self, params: &Params, intermediates: &[u8], final_byte: u8, data: &[u8]) {
        let (markers, others): (Vec<u8>, Vec<u8>) = intermediates
            .iter()
            .partition(|&&b| (0x3C..=0x3F).contains(&b));
        let params: Vec<String> = params
            .iter()
            .map(|param| {
                let subs: Vec<String> = param.iter().map(u16::to_string).collect();
                subs.join(":")
            })
            .collect();
        self.event(Event::Sequence(format!(
            "P{}{}{}{}{}",
            lossy(&markers),
            params.join(";"),
            lossy(&others),
            final_byte as char,
            lossy(data)
        )));
    }
}

/// Returns BYTES as text, an invalid one as U+FFFD.
fn lossy(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// Returns what of BYTES comes before the first `;` and what after it; `None`
/// without one.
fn split_field(bytes: &[u8]) -> Option<(&[u8], &[u8])> {
    let at = bytes.iter().position(|&b| b == b';')?;
    Some((&bytes[..at], &bytes[at + 1..]))
}

/// Returns BYTES with each `%` and two hex digits made the byte they say.
fn percent_decoded(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut n = 0;
    while n < bytes.len() {
        let hex = bytes
            .get(n + 1..n + 3)
            .filter(|hex| hex.iter().all(u8::is_ascii_hexdigit))
            .and_then(|hex| u8::from_str_radix(str::from_utf8(hex).ok()?, 16).ok());
        match (bytes[n], hex) {
            (b'%', Some(byte)) => {
                out.push(byte);
                n += 3;
            }
            (byte, _) => {
                out.push(byte);
                n += 1;
            }
        }
    }
    out
}

/// Returns the bytes TEXT says in base64, up to its first `=`; `None` if a
/// character is not of base64.
fn base64_decoded(text: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut bits, mut held) = (0u32, 0);
    for &byte in text.iter().take_while(|&&b| b != b'=') {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        bits = (bits << 6 | u32::from(value)) & 0xFFFF;
        held += 6;
        if held >= 8 {
            held -= 8;
            out.push((bits >> held) as u8);
        }
    }
    Some(out)
}

/// Returns parameter N of PARAMS, 0 if it is missing.
fn arg(params: &Params, n: usize) -> usize {
    params
        .iter()
        .nth(n)
        .map_or(0, |param| usize::from(param[0]))
}

/// Returns parameter N of PARAMS as a count: 1 if it is missing or 0.
fn count(params: &Params, n: usize) -> usize {
    arg(params, n).max(1)
}

/// Returns what of the row or of the screen the first of PARAMS says an
/// erase reaches.
fn erase(params: &Params) -> Option<Erase> {
    match arg(params, 0) {
        0 => Some(Erase::ToEnd),
        1 => Some(Erase::ToStart),
        2 => Some(Erase::All),
        _ => None,
    }
}

/// Returns the color of a 38, 48 or 58: from the sub-parameters of PARAM, as
/// in `38:2::255:128:0`, or from the parameters after it, taken from REST,
/// as in `38;5;208`. None for a color that is not one.
fn extended_color<'a>(param: &[u16], rest: &mut impl Iterator<Item = &'a [u16]>) -> Option<Color> {
    let indexed = |index: u16| u8::try_from(index).ok().map(Color::Indexed);
    let rgb = |r: u16, g: u16, b: u16| {
        Some(Color::Rgb(
            u8::try_from(r).ok()?,
            u8::try_from(g).ok()?,
            u8::try_from(b).ok()?,
        ))
    };
    match param[1..] {
        [] => {}
        [5, index, ..] => return indexed(index),
        [2, r, g, b] => return rgb(r, g, b),
        // The color space, then the color.
        [2, _, r, g, b, ..] => return rgb(r, g, b),
        _ => return None,
    }
    match rest.next()?[0] {
        5 => indexed(rest.next()?[0]),
        2 => {
            let r = rest.next()?[0];
            let g = rest.next()?[0];
            let b = rest.next()?[0];
            rgb(r, g, b)
        }
        _ => None,
    }
}

/// Returns a tab stop every `TAB_WIDTH` of COLS columns.
fn default_tabs(cols: usize) -> Vec<bool> {
    (0..cols).map(|col| col % TAB_WIDTH == 0).collect()
}

/// Returns what C is in DEC's special graphics, which put the lines of a box
/// and a few signs in place of the ASCII from `_` to `~`.
fn dec_graphic(c: char) -> char {
    match c {
        '_' => ' ',
        '`' => '◆',
        'a' => '▒',
        'b' => '␉',
        'c' => '␌',
        'd' => '␍',
        'e' => '␊',
        'f' => '°',
        'g' => '±',
        'h' => '␤',
        'i' => '␋',
        'j' => '┘',
        'k' => '┐',
        'l' => '┌',
        'm' => '└',
        'n' => '┼',
        'o' => '⎺',
        'p' => '⎻',
        'q' => '─',
        'r' => '⎼',
        's' => '⎽',
        't' => '├',
        'u' => '┤',
        'v' => '┴',
        'w' => '┬',
        'x' => '│',
        'y' => '≤',
        'z' => '≥',
        '{' => 'π',
        '|' => '≠',
        '}' => '£',
        '~' => '·',
        _ => c,
    }
}
