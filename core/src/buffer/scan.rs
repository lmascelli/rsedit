//! The scan cache: checkpoints of the syntax-table scan, which `forward-sexp`,
//! the indenter, `syntax-ppss` and electric-pair carry on from. One every
//! [`LINES_PER_CHECKPOINT`] lines or so, written by the prescanner and by the
//! queries that scan past its frontier. An edit keeps the checkpoints above
//! it, and those below it as well once the scan comes to one of them in the
//! state it had. Behind a lock of its own, so that writing them needs only
//! the read lock of the text.
//!
//! Design: `doc/architettura-editor.typ, <cache-testo>`.
use crate::buffer::splice::Edit;
use crate::modes::sexp::Resume;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// How many lines apart the snapshots are taken; those that lines have been
/// inserted between can be up to twice as far.
///
/// The trade is memory against the length of the fixup: a query resuming from
/// the nearest checkpoint scans at most this many lines to reach its position.
/// Sixty-four lines of scanning is a few microseconds and a snapshot every
/// sixty-four lines is a few kilobytes for a large file.
pub const LINES_PER_CHECKPOINT: usize = 64;

/// How many edits, each in a place of its own, a checkpoint below them may
/// have to be moved by when it is read.
const MAX_MOVES: usize = 64;

/// A buffer's [`ScanCache`], behind a lock of its own rather than the
/// buffer's: the prescanner and the queries add checkpoints while others read
/// the text, and the text is not changed by it. The lock is taken only for
/// moments, never across a scan; it is always taken after the buffer's, since
/// it is reached through the buffer.
#[derive(Debug, Default)]
pub struct SharedScan(Mutex<ScanCache>);

impl SharedScan {
    /// Returns the cache, locked.
    pub fn lock(&self) -> MutexGuard<'_, ScanCache> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Returns the cache, to change without locking: the buffer's write lock
    /// already shuts everyone else out.
    pub fn get_mut(&mut self) -> &mut ScanCache {
        self.0.get_mut().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A snapshot, and the line it enters.
#[derive(Clone, Debug)]
struct Checkpoint {
    line: usize,
    resume: Resume,
    /// How many of the cache's `moves` the two take in already.
    moves: usize,
}

impl Checkpoint {
    /// Returns the line this enters after MOVES, the cache's.
    fn line(&self, moves: &[Edit]) -> usize {
        let unseen = &moves[self.moves..];
        unseen
            .iter()
            .fold(self.line, |at, edit| edit.line_start(at))
    }

    /// Takes in those of MOVES, the cache's, that it has not yet.
    fn catch_up(&mut self, moves: &[Edit]) {
        for edit in &moves[self.moves..] {
            // The first line edited is entered as it was.
            if self.line > edit.lines.head {
                self.line = edit.line_start(self.line);
                self.resume.follow(&edit.chars);
            }
        }
        self.moves = moves.len();
    }

    /// Returns the snapshot after MOVES, the cache's.
    fn resume(&self, moves: &[Edit]) -> Resume {
        let mut now = self.clone();
        now.catch_up(moves);
        now.resume
    }
}

/// A buffer's scan checkpoints, as far as they have been computed.
#[derive(Clone, Debug, Default)]
pub struct ScanCache {
    /// The buffer version these were computed from.
    version: u64,
    /// The major mode they were computed under, whose syntax table they were
    /// taken with: under another table a checkpoint is a wrong answer that
    /// looks like a right one. Changing a buffer's mode does not touch its
    /// text, so the version would not notice.
    mode: String,
    /// The edition of the syntax table they were computed with: see
    /// [`crate::modes::SyntaxTable::edition`]. A mode's table can change while
    /// the buffer stays in the mode.
    table: u64,
    /// In the order of the lines they enter. Those past `valid` were taken
    /// before the last edits, all in one scan, and are of lines below them
    /// all: once the scan comes to the first in the state it has, they are
    /// what it would find from there on.
    points: Vec<Checkpoint>,
    /// How many of `points` describe the current version of the text.
    valid: usize,
    /// The edits that moved the text under some of `points`, oldest first. A
    /// checkpoint takes them in as it is read, so that a key does not go
    /// through every one below it.
    moves: Vec<Edit>,
    /// How many of `moves` the last checkpoint recorded took in.
    seen: usize,
}

/// Where a buffer's scan is to be carried on from.
#[derive(Clone, Debug, Default)]
pub struct Frontier {
    /// The last checkpoint, and the line it enters: `None` and 0 at the top,
    /// whose state needs no remembering.
    pub from: Option<Resume>,
    pub line: usize,
    /// The line entered by the first of the checkpoints taken before the last
    /// edits, when some are left.
    old: Option<usize>,
}

impl Frontier {
    /// Returns the lines before END to take the next checkpoints at: one every
    /// [`LINES_PER_CHECKPOINT`], up to the first of those taken before the
    /// last edits, where the scan may find that all of them still hold.
    pub fn lines(&self, end: usize) -> Vec<usize> {
        let mut lines = Vec::new();
        let mut line = self.line;
        while self.old != Some(line) {
            line = match self.old {
                Some(old) if old < line + 2 * LINES_PER_CHECKPOINT => old,
                _ => line + LINES_PER_CHECKPOINT,
            };
            if line >= end {
                break;
            }
            lines.push(line);
        }
        lines
    }
}

impl ScanCache {
    /// Returns the buffer version these were computed from.
    pub fn version(&self) -> u64 {
        self.version
    }

    /// Returns the major mode these were computed under.
    pub fn mode(&self) -> &str {
        &self.mode
    }

    /// Returns the edition of the syntax table these were computed with.
    pub fn table(&self) -> u64 {
        self.table
    }

    /// Returns whether these describe VERSION of the text, scanned in MODE
    /// with edition TABLE of its table.
    ///
    /// The three are checked here rather than trusted from the caller: this is
    /// the one place a wrong answer could get in, and refusing costs a full
    /// scan.
    fn describes(&self, mode: &str, version: u64, table: u64) -> bool {
        version == self.version && mode == self.mode && table == self.table
    }

    /// Returns how many checkpoints currently describe the text.
    pub fn checkpoints(&self) -> usize {
        self.valid
    }

    /// Returns how far down the buffer the checkpoints reach.
    pub fn valid_to(&self) -> usize {
        let last = self.valid.checked_sub(1);
        last.map_or(0, |last| self.points[last].line(&self.moves))
    }

    /// Returns how many checkpoints enter a line before LINE.
    fn before(&self, line: usize) -> usize {
        self.points
            .partition_point(|point| point.line(&self.moves) < line)
    }

    /// Forgets everything, for another version entirely, another mode or
    /// another edition of its syntax table.
    pub fn reset(&mut self, version: u64, mode: &str, table: u64) {
        self.invalidate_from(version, 0);
        mode.clone_into(&mut self.mode);
        self.table = table;
    }

    /// Keeps the checkpoints above LINE, and drops the rest.
    ///
    /// "Above it" includes a checkpoint entering LINE itself. It was computed
    /// from the text strictly before that line, and a change *on* the line did
    /// not touch any of it.
    pub fn invalidate_from(&mut self, version: u64, line: usize) {
        self.version = version;
        self.valid = self.valid.min(self.before(line + 1));
        self.points.truncate(self.valid);
        self.take_in_moves();
    }

    /// Follows EDIT, which left the text at VERSION. The checkpoints above it
    /// stand, as in [`Self::invalidate_from`], and those below it wait for the
    /// scan to come to them.
    pub fn edited(&mut self, version: u64, edit: &Edit) {
        self.version = version;
        let above = self.before(edit.lines.head + 1);
        let mut below = self.before(edit.lines.below());
        if self.valid < self.points.len() {
            // Some wait already, and what has been scanned since is not of
            // the same scan.
            below = below.max(self.valid);
        }
        self.valid = self.valid.min(above);
        self.points.drain(self.valid..below);
        if self.points.len() == self.valid {
            // Nothing below it, and nothing above it moved.
            return;
        }
        // Typing goes on where the last edit was, and is one with it unless a
        // checkpoint has been taken in between.
        if self.moves.len() > self.seen
            && let Some(last) = self.moves.last_mut()
            && let Some(joined) = last.joined(edit)
        {
            *last = joined;
        } else if self.moves.len() < MAX_MOVES {
            self.moves.push(*edit);
        } else {
            // One edit after another with no scan between, as in replacing
            // every match: following each would cost more than the scan.
            self.points.truncate(self.valid);
            self.take_in_moves();
        }
    }

    /// Has every checkpoint take in the edits it has not yet, and forgets
    /// them.
    fn take_in_moves(&mut self) {
        for point in &mut self.points {
            point.catch_up(&self.moves);
            point.moves = 0;
        }
        self.moves.clear();
        self.seen = 0;
    }

    /// Records the checkpoint entering LINE. When there is one for it from
    /// before the last edits, in the same state, that one and all those below
    /// it hold again.
    ///
    /// Only one below the last is accepted. Each is computed by carrying on
    /// from the one before it, and the lines above the last have theirs.
    pub fn record(&mut self, line: usize, resume: Resume) -> Result<(), ()> {
        if line <= self.valid_to() {
            return Err(());
        }
        // The scan has gone past these, and cannot tell any more.
        self.points.drain(self.valid..self.before(line));
        let old = self.points.get(self.valid);
        let old = old.filter(|old| old.line(&self.moves) == line);
        if old.is_some_and(|old| old.resume(&self.moves) == resume) {
            self.valid = self.points.len();
            if self.moves.len() > MAX_MOVES / 2 {
                self.take_in_moves();
            }
            return Ok(());
        }
        let replaced = self.valid..self.valid + usize::from(old.is_some());
        self.seen = self.moves.len();
        let point = Checkpoint {
            line,
            resume,
            moves: self.seen,
        };
        self.points.splice(replaced, [point]);
        self.valid += 1;
        Ok(())
    }

    /// Returns the checkpoint a scan that will be asked about LINE may carry
    /// on from, the last that enters it or a line above it, when the cache
    /// describes this exact text, in this exact mode, scanned with this edition
    /// of its table.
    pub fn resume_for(&self, mode: &str, version: u64, table: u64, line: usize) -> Option<Resume> {
        if !self.describes(mode, version, table) {
            return None;
        }
        let index = self.before(line + 1).min(self.valid).checked_sub(1)?;
        Some(self.points[index].resume(&self.moves))
    }

    /// Stores SCANNED, checkpoints by line computed for VERSION of the text
    /// in MODE with edition TABLE of its table, carrying on from where the
    /// cache stood: what [`Self::frontier_for`] answered. A cache describing
    /// something else is cleared first, since the frontier was then the top; a
    /// checkpoint already there is left, since it was computed from the same
    /// text.
    pub fn store(
        &mut self,
        version: u64,
        mode: &str,
        table: u64,
        scanned: impl IntoIterator<Item = (usize, Resume)>,
    ) {
        if !self.describes(mode, version, table) {
            self.reset(version, mode, table);
        }
        for (line, resume) in scanned {
            // Refused when it is there already.
            let _ = self.record(line, resume);
        }
    }

    /// Returns where the prescanner's next turn carries on from.
    ///
    /// The top when the cache describes another version, another mode or
    /// another edition of the table, rather than a frontier reached under a
    /// table that is no longer in force. The prescanner's store step resets the
    /// cache in the same case, so the two agree about what the top means.
    pub fn frontier_for(&self, mode: &str, version: u64, table: u64) -> Frontier {
        if !self.describes(mode, version, table) {
            return Frontier::default();
        }
        let last = self.valid.checked_sub(1).map(|last| &self.points[last]);
        let old = self.points.get(self.valid);
        Frontier {
            from: last.map(|last| last.resume(&self.moves)),
            line: self.valid_to(),
            old: old.map(|old| old.line(&self.moves)),
        }
    }
}
