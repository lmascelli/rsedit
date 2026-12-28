//! The colouring cache: per line, the spans to draw and the lexer state
//! entering the line, filled by the highlighter [`LINES_PER_TURN`] lines at a
//! time. After an edit the old spans are drawn until new ones replace them,
//! and those of the lines below it stand once the colouring comes to one of
//! them in the state it had. Past where the colouring has reached, a window
//! can be given provisional spans, lexed from a little above it, which the
//! full pass replaces.
//!
//! Design: `doc/architettura-editor.typ, <cache-testo>`.
use crate::buffer::splice::Splice;
use crate::modes::{SyntaxSpan, SyntaxState};
use std::iter::repeat_n;
use std::ops::Range;

/// How many lines one turn of the highlighter, or of the prescanner, goes
/// through before yielding: a large file costs many short turns rather than
/// one long one.
pub const LINES_PER_TURN: usize = 500;

/// How many edits that add or take away lines, with no line coloured between
/// them, move the lines below them.
const MAX_MOVES: usize = 64;

/// A buffer's colouring, as far as it has been computed.
#[derive(Clone, Debug, Default)]
pub struct SyntaxCache {
    /// The buffer version this was computed from. A result arriving from the
    /// highlighter for any other version describes text that no longer exists.
    version: u64,
    /// The major mode this was computed in, and which edition of the editor's
    /// grammars it was computed under. See [`Self::describes`].
    mode: String,
    grammar: u64,
    /// Interned lexer state entering each computed line.
    states: Vec<u32>,
    /// Spans for each computed line, in character columns.
    spans: Vec<Vec<SyntaxSpan>>,
    /// The lines before this one have been computed against the current
    /// version. From this one on, a line may still hold older spans, which
    /// are drawn until replaced.
    valid_to: usize,
    /// The state entering line `valid_to`: the one the next line to be
    /// computed starts in. See [`Self::frontier`].
    frontier: SyntaxState,
    /// Lines computed before the last edits, all in one pass, and below them
    /// all: past `valid_to`, once the pass comes to one of them in the state
    /// it has, they are what it would compute from there on.
    old: Range<usize>,
    /// The state the last of `old` was left in.
    old_frontier: SyntaxState,
    /// How many edits have moved lines since one was last recorded.
    moves: usize,
    /// The distinct states seen so far: interned because almost every line is
    /// entered in the empty state, and a state stored per line would make the
    /// cache grow with the file.
    table: Vec<SyntaxState>,
    /// What the focused window was coloured with ahead of the full pass,
    /// when it showed lines far past `valid_to`. See [`Self::drawn_spans`].
    provisional: Provisional,
}

/// Spans lexed for some lines past where the colouring has reached, from a
/// little above them in the empty state: the lexer may be inside a comment
/// or a string it does not know of, and the full pass, which knows, replaces
/// them as it gets there.
#[derive(Clone, Debug, Default)]
struct Provisional {
    /// The buffer version, the mode and the edition of the grammars they were
    /// lexed for: spans of an older text would be drawn at moved columns.
    version: u64,
    mode: String,
    grammar: u64,
    /// The line the first of `spans` is.
    first_line: usize,
    spans: Vec<Vec<SyntaxSpan>>,
}

impl Provisional {
    /// Returns the line after the last one held.
    fn end(&self) -> usize {
        self.first_line + self.spans.len()
    }
}

impl SyntaxCache {
    /// Returns the spans for LINE, or nothing if it has never been computed.
    ///
    /// Whether the line is still valid does not matter: what has been computed
    /// is drawn until something better arrives.
    pub fn spans(&self, line: usize) -> &[SyntaxSpan] {
        self.spans.get(line).map(Vec::as_slice).unwrap_or_default()
    }

    /// Returns the spans to draw on LINE of the text at VERSION: what has been
    /// computed, as [`Self::spans`], but past where the colouring is current
    /// the provisional spans, when there are some for this text.
    pub fn drawn_spans(&self, line: usize, version: u64) -> &[SyntaxSpan] {
        let provisional = &self.provisional;
        if line >= self.valid_to
            && provisional.version == version
            && line >= provisional.first_line
            && let Some(spans) = provisional.spans.get(line - provisional.first_line)
        {
            return spans;
        }
        self.spans(line)
    }

    /// Returns whether the lines from FIRST to END, excluded, have provisional
    /// spans for the text at VERSION, in MODE under GRAMMAR.
    pub fn provisional_covers(
        &self,
        version: u64,
        mode: &str,
        grammar: u64,
        first: usize,
        end: usize,
    ) -> bool {
        let provisional = &self.provisional;
        provisional.version == version
            && provisional.grammar == grammar
            && provisional.mode == mode
            && first >= provisional.first_line
            && end <= provisional.end()
    }

    /// Keeps SPANS, from FIRST_LINE on, as the provisional colouring of the
    /// text at VERSION in MODE under GRAMMAR, in place of any before.
    pub fn set_provisional(
        &mut self,
        version: u64,
        mode: &str,
        grammar: u64,
        first_line: usize,
        spans: Vec<Vec<SyntaxSpan>>,
    ) {
        self.provisional = Provisional {
            version,
            mode: mode.to_string(),
            grammar,
            first_line,
            spans,
        };
    }

    /// Returns how far the colouring is known to be current.
    pub fn valid_to(&self) -> usize {
        self.valid_to
    }

    /// Returns the line a turn that colours from [`Self::valid_to`] on is to
    /// stop before: [`LINES_PER_TURN`] further, or the first line below the last
    /// edits, where the pass may find that the rest still holds.
    pub fn turn_end(&self) -> usize {
        let end = self.valid_to + LINES_PER_TURN;
        if self.valid_to < self.old.start {
            end.min(self.old.start)
        } else {
            end
        }
    }

    /// Returns whether the lines from FIRST to END, excluded, were computed
    /// before the last edits, and are below them.
    pub fn old_covers(&self, first: usize, end: usize) -> bool {
        first >= self.old.start && end <= self.old.end
    }

    /// Returns the buffer version this was computed from.
    pub fn version(&self) -> u64 {
        self.version
    }

    /// Returns the state entering LINE, when it is known.
    pub fn state_at(&self, line: usize) -> Option<SyntaxState> {
        let id = *self.states.get(line)?;
        self.table.get(id as usize).cloned()
    }

    /// Returns the state the first line not yet computed is entered in: the
    /// one the next turn of the highlighter starts from.
    ///
    /// Kept rather than looked up: `states` holds the state *entering* each
    /// line, and the next turn needs the state *leaving* the line above, which
    /// differs on a line that opens or closes a region.
    pub fn frontier(&self) -> &SyntaxState {
        &self.frontier
    }

    /// Returns whether this was computed in MODE, under the edition of the
    /// grammars the editor calls GRAMMAR.
    ///
    /// The version is not enough: putting a buffer into another mode does not
    /// touch its text, and neither does adding a rule to a mode's grammar. It
    /// also keeps a state from another grammar out of the lexer: a state names
    /// regions by their place in its grammar.
    pub fn describes(&self, mode: &str, grammar: u64) -> bool {
        self.grammar == grammar && self.mode == mode
    }

    /// Starts again in MODE under GRAMMAR, from the top.
    ///
    /// The spans are kept, for the reason [`Self::invalidate_from`] keeps them:
    /// the old colour is drawn until the new arrives, rather than the whole
    /// buffer flashing to plain text while a mode's file is being loaded.
    pub fn restamp(&mut self, version: u64, mode: &str, grammar: u64) {
        self.invalidate_from(version, 0);
        mode.clone_into(&mut self.mode);
        self.grammar = grammar;
    }

    /// Forgets everything: a different buffer version entirely, or a mode
    /// change that means the old colouring describes the wrong grammar.
    pub fn reset(&mut self, version: u64) {
        *self = Self {
            version,
            ..Self::default()
        };
    }

    /// Stops trusting anything from LINE on.
    ///
    /// The spans are *kept*: wrong for a few milliseconds beats blank, and the
    /// highlighter is already on its way.
    pub fn invalidate_from(&mut self, version: u64, line: usize) {
        self.version = version;
        self.old = 0..0;
        if line < self.valid_to {
            // The state entering LINE was worked out from the lines above it,
            // which are as they were.
            self.frontier = self.state_at(line).unwrap_or_default();
            self.valid_to = line;
        }
    }

    /// Follows an edit, to LINES of the text, which left it at VERSION. The
    /// lines above it stand, as in [`Self::invalidate_from`], and those below
    /// it, moved by as many as it added, wait for the pass to come to them.
    pub fn edited(&mut self, version: u64, lines: &Splice) {
        // Of one pass: what has been computed since the edits before is not of
        // the pass that computed the lines below them.
        let (mut old, frontier) = if self.valid_to < self.old.end {
            let start = self.old.start.max(self.valid_to);
            (start..self.old.end, self.old_frontier.clone())
        } else {
            (0..self.valid_to, self.frontier.clone())
        };
        self.invalidate_from(version, lines.head);
        if lines.before != lines.after {
            self.moves += 1;
            if self.moves > MAX_MOVES {
                // One after another, as in replacing every match: moving the
                // rest of the file each time would cost more than colouring it.
                self.states.truncate(lines.after);
                self.spans.truncate(lines.after);
                return;
            }
            // The first line edited keeps its colour until it has another.
            let from = (lines.head + 1).min(self.states.len());
            let to = lines.below().clamp(from, self.states.len());
            let new = lines.after - lines.tail - (lines.head + 1);
            self.states.splice(from..to, repeat_n(0, new));
            self.spans.splice(from..to, repeat_n(Vec::new(), new));
        }
        old.start = old.start.max(lines.below());
        if old.start < old.end {
            let moved = |line: usize| line + lines.after - lines.before;
            self.old = moved(old.start)..moved(old.end);
            self.old_frontier = frontier;
        }
    }

    /// Records the colouring of LINE, computed from the state entering it and
    /// yielding the state leaving it.
    ///
    /// Lines have to arrive in order -- each one's entering state is the
    /// previous one's exit -- so anything out of order is refused rather than
    /// written somewhere misleading. And so is a line entered in any state but
    /// the one the cache says it is entered in: it was lexed from a start that
    /// is not this text's.
    pub fn record(
        &mut self,
        line: usize,
        entering: &SyntaxState,
        spans: Vec<SyntaxSpan>,
        leaving: &SyntaxState,
    ) -> Result<(), ()> {
        if line != self.valid_to || *entering != self.frontier {
            return Err(());
        }
        let id = self.intern(entering);
        if self.states.len() <= line {
            self.states.resize(line + 1, 0);
            self.spans.resize(line + 1, Vec::new());
        }
        self.states[line] = id;
        self.spans[line] = spans;
        self.valid_to = line + 1;
        leaving.clone_into(&mut self.frontier);
        self.moves = 0;
        if self.old.contains(&self.valid_to)
            && self.table[self.states[self.valid_to] as usize] == self.frontier
        {
            self.valid_to = self.old.end;
            self.frontier.clone_from(&self.old_frontier);
            self.old = 0..0;
        }
        // The full pass has got past what was coloured ahead of it.
        if !self.provisional.spans.is_empty() && self.valid_to >= self.provisional.end() {
            self.provisional = Provisional::default();
        }
        Ok(())
    }

    /// Returns STATE's number in the table, adding it when it is new.
    fn intern(&mut self, state: &SyntaxState) -> u32 {
        if let Some(id) = self.table.iter().position(|known| known == state) {
            return id as u32;
        }
        self.table.push(state.clone());
        (self.table.len() - 1) as u32
    }

    /// Returns how many distinct states have been seen. For the tests.
    pub fn distinct_states(&self) -> usize {
        self.table.len()
    }
}
