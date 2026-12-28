//! The prescanner: the job that walks each buffer's scan of expressions
//! forward, a chunk of lines at a step, and keeps a snapshot every few lines
//! for the motions to carry on from. It scans a copy of the lines with no lock
//! held, stores a turn only if the buffer is still the text and mode it read,
//! and stamps the snapshots with the table they were taken with.
//!
//! Design: `doc/architettura-editor.typ, <riprendere>`.
use crate::{
    BufferTrait, EditorState, Utf8GapBuffer,
    buffer::Buffer,
    buffer::syntax::LINES_PER_TURN,
    editor::{BUFFER_CHANGED, SYNTAX_CHANGED},
    modes::{
        SyntaxTable,
        sexp::{Resume, Scan},
    },
    work::{Class, Exit, Job, JobError, Spec, Step, StepContext},
};

/// Walks whichever buffer's scan has fallen behind, a chunk at a time, for as
/// long as one is behind -- then waits for the next change.
pub struct Prescanner;

impl Prescanner {
    /// Returns how it is scheduled: in the high class, as the highlighter,
    /// since a motion waits on what it works out, and woken by the same two
    /// topics: an edit moves the text under the checkpoints, and a change of
    /// syntax table the lexer that took them.
    pub(crate) fn spec() -> Spec {
        Spec::new("prescanner")
            .class(Class::High)
            .unit("lines")
            .on(BUFFER_CHANGED)
            .on(SYNTAX_CHANGED)
    }
}

impl<B: BufferTrait> Job<EditorState<B>> for Prescanner {
    fn step(&mut self, cx: &mut StepContext<'_, EditorState<B>>) -> Result<Step, JobError> {
        match cx.state.prescan_one_turn() {
            Some((buffer, lines)) => {
                cx.worked(lines as u64, &buffer);
                Ok(Step::Continue)
            }
            None => Ok(Step::Wait),
        }
    }

    fn exit(&mut self, state: &EditorState<B>, why: Exit) {
        if why == Exit::Panicked {
            state.restart_after_panic("scan of expressions", || {
                (Prescanner::spec(), Box::new(Prescanner))
            });
        }
    }
}

/// One turn's work for one buffer: which checkpoints, of what, under what, and
/// the text to scan for them, copied out from under the lock, so that the scan
/// touches nothing shared.
pub(crate) struct PrescanTurn {
    pub(crate) buffer: String,
    pub(crate) version: u64,
    pub(crate) mode: String,
    pub(crate) table: SyntaxTable,
    /// The checkpoint this turn carries on from, and the line it enters: `None`
    /// and 0 at the top.
    pub(crate) from: Option<Resume>,
    pub(crate) first_line: usize,
    /// The lines it takes a checkpoint at, in order: one or more.
    pub(crate) lines: Vec<usize>,
    /// The buffer's text from the start of `first_line`, as far as the scan
    /// reads for these checkpoints, and the offset it begins at.
    pub(crate) text: String,
    pub(crate) base: usize,
}

impl PrescanTurn {
    /// Returns the checkpoints the turn asks for, by line, with no lock held.
    pub(crate) fn run(&self) -> Vec<(usize, Resume)> {
        let text = Utf8GapBuffer::from(self.text.as_str());
        let part = (self.first_line, self.base);
        checkpoints_at(&text, part, &self.table, self.from.as_ref(), &self.lines)
    }
}

/// Returns the checkpoints entering each of LINES, in order, scanning with
/// TABLE from FROM, a checkpoint above them, or from the top. TEXT is the
/// buffer's from FIRST_LINE on, which begins at offset BASE. The prescanner's
/// turn and a query catching up compute them here, so that the two write the
/// same states.
fn checkpoints_at<B: BufferTrait>(
    text: &B,
    (first_line, base): (usize, usize),
    table: &SyntaxTable,
    from: Option<&Resume>,
    lines: &[usize],
) -> Vec<(usize, Resume)> {
    let mut scan = Scan::of_part(text, base, table, from);
    let mut entering = |line| {
        scan.run_to(base + text.cursor_2d_to_1d(line - first_line, 0));
        (line, scan.snapshot())
    };
    lines.iter().map(|line| entering(*line)).collect()
}

/// Returns where a scan of BUF with TABLE, to be asked about POS, may carry
/// on from, as [`Buffer::scan_resume`] does, after computing and keeping the
/// checkpoints from the cache's frontier down to POS's line: the prescanner's
/// work, done by a query that would scan that far anyway. Keeping what it
/// passes lets the next query, and the prescanner, carry on from a few lines
/// above ([`crate::buffer::scan::LINES_PER_CHECKPOINT`]), rather than scan it
/// all again at every key until the prescanner gets there.
///
/// The caller holds BUF's read lock, which keeps the text as it is while it
/// is scanned; the cache's own lock is taken only to read the frontier and
/// to store.
pub(crate) fn scan_resume_catching_up<B: BufferTrait>(
    buf: &Buffer<B>,
    pos: usize,
    table: &SyntaxTable,
) -> Option<Resume> {
    let line = buf.text.cursor_1d_to_2d(pos.min(buf.text.len())).0;
    let (mode, edition) = (&buf.current_mode, table.edition());
    // Again after each stretch: it may have ended at a checkpoint from before
    // the last edits, with those below it holding again, or to be scanned.
    loop {
        let frontier = buf.scan.lock().frontier_for(mode, buf.version, edition);
        let lines = frontier.lines(line + 1);
        if lines.is_empty() {
            return buf.scan_resume(pos, table);
        }
        let from = frontier.from.as_ref();
        let scanned = checkpoints_at(&buf.text, (0, 0), table, from, &lines);
        buf.scan.lock().store(buf.version, mode, edition, scanned);
    }
}

impl<B: BufferTrait> EditorState<B> {
    /// Advances one buffer's scan by at most [`LINES_PER_TURN`] lines, and
    /// returns which buffer and how many lines the turn covered, or `None`
    /// when every buffer is up to date.
    pub(crate) fn prescan_one_turn(&self) -> Option<(String, usize)> {
        let turn = self.next_prescan_turn()?;
        let scanned = turn.run();
        self.store_prescan(&turn, scanned);
        let reached = turn.lines.last().copied().unwrap_or(turn.first_line);
        Some((turn.buffer, reached - turn.first_line))
    }

    /// Stores what TURN produced, if the buffer is still the text and mode the
    /// turn read. Apart from the scanning, so that a test can change the
    /// buffer between the two.
    ///
    /// Under the buffer's read lock, the cache having its own: a command
    /// reading the text through a long scan does not hold the store up, nor
    /// the store the command.
    pub(crate) fn store_prescan(&self, turn: &PrescanTurn, scanned: Vec<(usize, Resume)>) {
        self.with_buffer(&turn.buffer, |buf| {
            // Checked here, not only when the text was copied: the lock was
            // given back since, and the text or the mode may have changed.
            if buf.version != turn.version || buf.current_mode != turn.mode {
                return;
            }
            // A cache describing something else is cleared: this turn
            // started from the top, as `frontier_for` says in that case.
            buf.scan
                .lock()
                .store(turn.version, &turn.mode, turn.table.edition(), scanned);
        });
    }

    /// Returns the next chunk of work, the focused buffer's first, or `None`
    /// when every buffer is up to date.
    fn next_prescan_turn(&self) -> Option<PrescanTurn> {
        for name in self.buffer_names_focused_first() {
            if let Some(turn) = self.prescan_turn_for(&name) {
                return Some(turn);
            }
        }
        None
    }

    /// Returns NAME's next chunk of work, if it has one.
    pub(crate) fn prescan_turn_for(&self, name: &str) -> Option<PrescanTurn> {
        let mode = self.with_buffer(name, |buf| buf.current_mode.clone())?;
        // The table comes from the mode registry, another lock, so the
        // buffer's is given back first.
        let table = self.syntax_table(&mode);

        self.with_buffer(name, |buf| {
            // Read again: the lock was given back in between, and the buffer
            // may be in another mode now.
            if buf.current_mode != mode {
                return None;
            }
            let scan = buf.scan.lock();
            let frontier = scan.frontier_for(&mode, buf.version, table.edition());
            drop(scan);
            let first_line = frontier.line;
            let lines = frontier.lines((first_line + LINES_PER_TURN).min(buf.text.line_count()));
            // Down to the last checkpoint, and as far into the line it enters
            // as knowing its state takes.
            let last = *lines.last()?;
            let base = buf.text.cursor_2d_to_1d(first_line, 0);
            let end = table
                .lookahead()
                .map_or(usize::MAX, |more| buf.text.cursor_2d_to_1d(last, 0) + more);
            Some(PrescanTurn {
                buffer: name.to_string(),
                version: buf.version,
                mode,
                from: frontier.from,
                first_line,
                lines,
                text: buf.text.slice(base, end),
                base,
                table,
            })
        })?
    }
}
