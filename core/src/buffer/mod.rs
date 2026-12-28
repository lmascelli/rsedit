//! A buffer: its text, behind [`BufferTrait`], and everything kept about it
//! -- the file and its coding, the mode, the undo history, the mark, overlays and virtual
//! text, the caches. The text is changed through the two doors in
//! `primitives::edits`, which keep the rest in step with it.
//!
//! Design: `doc/architettura-editor.typ, <buffer>`.
mod buffer_trait;
pub mod coding;
pub mod disk;
pub mod fold;
pub mod gap_buffer;
pub(crate) mod io_status;
pub mod mark;
pub mod markers;
pub mod overlay;
pub mod restriction;
pub mod role;
pub mod scan;
pub mod splice;
pub mod syntax;
pub mod touched;
pub mod undo;
pub mod utf8_gap_buffer;
pub mod virtual_text;

pub use buffer_trait::{BufferTrait, Haystack, Utf8Text};
pub use coding::{Coding, Eol};
pub use disk::{FileStamp, OnDisk};
pub use fold::FoldTable;
pub use mark::Mark;
pub use markers::Markers;
pub use overlay::OverlayTable;
pub use restriction::Restriction;
pub use role::BufferRole;
pub use touched::Watchers;
pub use undo::UndoHistory;
pub use virtual_text::VirtualTextTable;

use crate::work::{Topic, WorkId};
use std::any::Any;
use std::collections::HashMap;

/// A buffer: its name and text, the file it visits, and everything worked out
/// about it or hung on it.
pub struct Buffer<B: BufferTrait> {
    pub name: String,
    pub text: B,
    pub file_path: Option<String>,
    /// The directory this buffer's relative names are read in, when it has
    /// one of its own: a command's output, for the paths it prints. `None`
    /// follows the editor's working directory. See
    /// [`crate::editor::EditorState::directory_of`].
    pub directory: Option<String>,
    /// How the file's bytes are its text: what it was read in, and what it is
    /// written in. UTF-8 for a buffer that has never read a file.
    pub coding: Coding,
    /// How the file's lines end: what each was read with, and what each "\n"
    /// is written as. LF for a buffer that has never read a file.
    pub eol: Eol,
    pub is_modified: bool,
    pub current_mode: String,
    /// This buffer's edit history: recorded changes for undo and redo.
    pub undo: UndoHistory,
    /// Faces put on this buffer's text by something other than its mode: see
    /// [`crate::buffer::overlay`]. The two doors move them with the text.
    pub overlays: OverlayTable,

    /// Text shown in a window at positions in this buffer, without being in
    /// it: see [`crate::buffer::virtual_text`], and [`crate::ui::layout`] for
    /// how a window draws it and takes clicks on it.
    pub virtual_text: VirtualTextTable,

    /// Spans whose lines a window does not draw while they are closed: see
    /// [`crate::buffer::fold`]. The three doors move them with the text.
    pub folds: FoldTable,

    /// Places that follow the text: see [`crate::buffer::markers`]. The three
    /// doors move them, as they move the overlays.
    pub markers: Markers,

    /// What the edits have reached since each watcher started watching,
    /// empty when nobody is: see [`crate::buffer::touched`]. The three doors
    /// tell every watcher of each edit.
    pub touched: Watchers,

    /// Where the mark is, when this buffer has one. The region is the text
    /// between it and point -- see [`crate::buffer::mark::region_bounds`].
    pub mark: Option<Mark>,
    /// Bumped by every change to the text: at the two doors, and by undo and
    /// redo. Work done with the buffer's lock given back -- the highlighter's,
    /// the prescanner's -- stores its result only if the version has not
    /// moved since it read the text.
    pub version: u64,
    /// Emitted at every change to the text, beside the version: what wakes the
    /// work that has to look at it again. See [`crate::work::topic`].
    ///
    /// A topic of its own until the buffer joins an editor, which hands it the
    /// editor's `buffer-changed` -- see `managers::Buffers::insert`. Emitting
    /// is an atomic increment, cheap under the buffer's lock.
    pub changed: Topic,
    /// What has been worked out about reading this buffer as balanced
    /// expressions. See [`crate::buffer::scan::ScanCache`].
    pub scan: scan::SharedScan,
    /// What has been worked out about colouring this buffer. See
    /// [`crate::buffer::syntax::SyntaxCache`].
    pub syntax: syntax::SyntaxCache,
    /// What the file this buffer is visiting looked like when this editor last
    /// read or wrote it: see [`crate::buffer::disk`]. Recorded at a write too,
    /// or every save would look like somebody else's change.
    ///
    /// `None` for a buffer visiting no file, and for one whose file was not
    /// there when it was opened.
    pub file_stamp: Option<FileStamp>,
    /// Whether the file has been seen to differ from [`Self::file_stamp`] in a
    /// way that could not be taken silently: the buffer has unsaved edits, or
    /// the file has gone. The next save asks before writing over it.
    ///
    /// Set by the file watcher; cleared by reading the file again, by saving
    /// over it, or by being told to stop worrying.
    pub stale: bool,
    /// The version whose contents were last written to this buffer's
    /// auto-save file, or `None` when there is no such file. A version and
    /// not a flag, so that a buffer not edited since is not written again.
    pub auto_saved_at: Option<u64>,
    /// Whether the last attempt to write the auto-save file failed: what keeps
    /// the log from hearing about it again at every turn until one works.
    pub auto_save_failing: bool,
    /// Things other parts of the editor have hung on this buffer, by name: a
    /// list of search results shown in it, a parsed table, the state of a
    /// view. A value lives exactly as long as the buffer, whose killing runs
    /// the value's own `Drop`.
    ///
    /// Not cleared by [`Buffer::adopt_text`], unlike the undo history and the
    /// overlays: an attachment describes whatever its owner says it does, and
    /// only its owner knows whether a reverted file invalidates it.
    pub data: HashMap<String, Box<dyn Any + Send + Sync>>,
    /// The work writing into this buffer from a thread of its own -- a shell
    /// command, a search -- for as long as it runs. Closing the buffer stops
    /// it.
    ///
    /// A number rather than a name, so that renaming the buffer does not lose
    /// track of it; once the work has finished, stopping the number does
    /// nothing, since a [`WorkId`] is never used twice.
    pub writer: Option<WorkId>,
    /// The minor modes on in this buffer, in the order they were turned on.
    pub minor_modes: Vec<ActiveMinor>,
    /// How many steps of `text-scale-mode-step` this buffer's text is drawn
    /// larger, below zero smaller, in every window that shows it, by a front
    /// end that can: Emacs' `text-scale-mode-amount`. 0, the frame's size,
    /// for a new buffer; kept when the text is read again and when the mode
    /// changes. How large that is, is the composition's business.
    pub text_scale: i32,
    /// What this buffer is for: given with [`Buffer::with_role`] before the
    /// buffer joins the table, and read with [`Buffer::role`]. Private, so
    /// that nothing changes it once the buffer is behind its lock.
    role: BufferRole,
    /// The accessible part of the text, when the buffer is narrowed: see
    /// [`crate::buffer::restriction`]. Private, so that it is read through
    /// [`Buffer::begv`] and [`Buffer::zv`], which clamp it to the text.
    restriction: Option<Restriction>,
    /// Optional editable fields. Unlike narrowing, this does not hide text.
    pub(crate) editable: restriction::EditableRanges,
}

/// The name of the minor mode a buffer that refuses to have its text changed
/// has on. The one minor mode the core makes itself, since it is the core
/// that protects a transcript or a list of results, with no module loaded.
pub const READ_ONLY_MODE: &str = "read-only-mode";

/// What the status line shows for [`READ_ONLY_MODE`].
pub const READ_ONLY_LIGHTER: &str = "RO";

/// A minor mode on in a buffer: its name, and what the status line shows for
/// it, copied when it was turned on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActiveMinor {
    pub name: String,
    pub lighter: String,
}

impl<B: BufferTrait> Buffer<B> {
    /// Returns whether a minor mode is enabled in this buffer.
    pub fn minor_mode_enabled(&self, name: &str) -> bool {
        self.minor_modes.iter().any(|mode| mode.name == name)
    }

    /// Returns whether this buffer refuses to have its text changed: whether
    /// it has [`READ_ONLY_MODE`] on. Checked at the two doors; point still
    /// moves.
    pub fn read_only(&self) -> bool {
        self.minor_mode_enabled(READ_ONLY_MODE)
    }

    /// Turns [`READ_ONLY_MODE`] on in this buffer, last of its minor modes,
    /// or off, running no hook: the caller holds the buffer's lock.
    pub fn set_read_only(&mut self, read_only: bool) {
        if !read_only {
            self.minor_modes.retain(|mode| mode.name != READ_ONLY_MODE);
        } else if !self.read_only() {
            self.minor_modes.push(ActiveMinor {
                name: READ_ONLY_MODE.to_string(),
                lighter: READ_ONLY_LIGHTER.to_string(),
            });
        }
    }

    /// Returns what EDIT returns, called with this buffer accepting changes,
    /// read-only or not, narrowed or not, and left afterwards as read-only
    /// and as narrowed as it was, with [`READ_ONLY_MODE`] where it was among
    /// the minor modes.
    ///
    /// What the writers of a transcript use, who append at its end whatever
    /// the person has done to the buffer: see [`Self::widened`].
    pub(crate) fn writable<R>(&mut self, edit: impl FnOnce(&mut Self) -> R) -> R {
        let at = self
            .minor_modes
            .iter()
            .position(|mode| mode.name == READ_ONLY_MODE);
        let held = at.map(|at| self.minor_modes.remove(at));
        let result = self.widened(edit);
        if let (Some(at), Some(held)) = (at, held) {
            self.minor_modes
                .insert(at.min(self.minor_modes.len()), held);
        }
        result
    }

    /// Returns what this buffer is for. The same for the buffer's whole life.
    pub fn role(&self) -> BufferRole {
        self.role
    }

    /// Returns this buffer with the role ROLE: taken by value, so that a role
    /// is given only to a buffer not yet in the table, before its hooks run.
    pub fn with_role(mut self, role: BufferRole) -> Self {
        self.role = role;
        self
    }

    /// Creates an empty buffer called NAME, in `fundamental-mode`.
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_string(),
            text: B::default(),
            file_path: None,
            directory: None,
            coding: Coding::Utf8,
            eol: Eol::Lf,
            is_modified: false,
            current_mode: "fundamental-mode".into(),
            undo: UndoHistory::default(),
            mark: None,
            overlays: OverlayTable::default(),
            virtual_text: VirtualTextTable::default(),
            folds: FoldTable::default(),
            markers: Markers::default(),
            touched: Watchers::default(),
            version: 0,
            scan: scan::SharedScan::default(),
            syntax: syntax::SyntaxCache::default(),
            file_stamp: None,
            stale: false,
            auto_saved_at: None,
            auto_save_failing: false,
            data: HashMap::new(),
            changed: Topic::detached(),
            writer: None,
            minor_modes: Vec::new(),
            text_scale: 0,
            role: BufferRole::Editing,
            restriction: None,
            editable: Default::default(),
        }
    }

    // ------------------------------------------------------------------
    // Things hung on this buffer
    // ------------------------------------------------------------------

    /// Attaches VALUE under KEY, replacing whatever was there. A caller that
    /// wants the old value asks for it first.
    pub fn put_data<T: Any + Send + Sync>(&mut self, key: &str, value: T) {
        self.data.insert(key.to_string(), Box::new(value));
    }

    /// Returns what is attached under KEY, if it is a `T`: `None` both when
    /// nothing is there and when something else is.
    pub fn data<T: Any + Send + Sync>(&self, key: &str) -> Option<&T> {
        self.data.get(key)?.downcast_ref::<T>()
    }

    /// Returns what is attached under KEY, if it is a `T`, to be changed in
    /// place.
    pub fn data_mut<T: Any + Send + Sync>(&mut self, key: &str) -> Option<&mut T> {
        self.data.get_mut(key)?.downcast_mut::<T>()
    }

    /// Removes whatever is attached under KEY. True when there was something.
    pub fn forget_data(&mut self, key: &str) -> bool {
        self.data.remove(key).is_some()
    }

    /// Returns where a scan of this buffer with TABLE, to be asked about POS,
    /// may carry on from, or `None` when it has to start at the top.
    ///
    /// Here because three of the four things that decide it -- the version,
    /// the mode and the line POS is on -- live on the buffer. The fourth is
    /// TABLE: a checkpoint is a shortcut only for a scan with the table it was
    /// taken with.
    pub fn scan_resume(
        &self,
        pos: usize,
        table: &crate::modes::SyntaxTable,
    ) -> Option<crate::modes::sexp::Resume> {
        let line = self.text.cursor_1d_to_2d(pos.min(self.text.len())).0;
        self.scan
            .lock()
            .resume_for(&self.current_mode, self.version, table.edition(), line)
    }

    /// Replaces everything in this buffer with TEXT, as though it had just
    /// been read from the file.
    ///
    /// The undo history, the mark, the overlays, the virtual text, the folds
    /// and the restriction go: they describe positions in text that no longer exists.
    /// The mode stays, as does the undo history's limit, which is a setting;
    /// point keeps its line and column, clamped to the new text.
    pub fn adopt_text(&mut self, text: &str) {
        // Taken before the text is replaced: a fresh `B` starts with its cursor
        // at the top, so asking afterwards would always answer line zero.
        let (line, column) = self.text.cursor_pos();
        // The restriction described the old text: whatever it bounded may
        // not be there any more.
        self.widen();
        self.editable = Default::default();
        self.text = B::from(text);
        self.version = self.version.wrapping_add(1);
        // From line zero: every line is new.
        self.syntax.invalidate_from(self.version, 0);
        self.scan.get_mut().invalidate_from(self.version, 0);
        self.overlays = OverlayTable::default();
        self.virtual_text = VirtualTextTable::default();
        self.folds = FoldTable::default();
        self.mark = None;
        // Still watching, with every character changed: what was being
        // watched for is no longer in the text.
        self.touched.note_all();
        let limit = self.undo.limit();
        self.undo = UndoHistory::default();
        self.undo.set_limit(limit);
        // By line and column rather than by offset, so that text changed above
        // point does not move it onto another line. `cursor_move` clamps both:
        // a column past its line's end lands on that end, a line past the last
        // lands at the end of the text.
        self.text.cursor_move(line, column);
        self.is_modified = false;
        self.stale = false;
        self.changed.emit();
    }

    /// Replaces everything in this buffer with TEXT, read again from its
    /// file, as [`Self::adopt_text`] does but as one change undo takes back:
    /// the history stays, with a group that puts the old text back, and the
    /// new text is the one the history knows as saved.
    pub fn reread_text(&mut self, text: &str) {
        let old = self.text.to_string();
        let point = self.text.cursor_pos_1d();
        let history = std::mem::take(&mut self.undo);
        self.adopt_text(text);
        self.undo = history;
        if old != text {
            // A group of its own, not a part of what this command edited
            // before. The markers have kept their offsets.
            let markers = self.markers.within(0, old.chars().count());
            self.undo.boundary();
            self.undo.record_delete(0, old, markers, point);
            self.undo.record_insert(0, self.text.len(), point);
        }
        self.undo.mark_saved();
    }

    /// Creates a buffer called NAME holding TEXT, in `fundamental-mode`.
    pub fn from_text(name: &str, text: &str) -> Self {
        Self {
            name: name.to_string(),
            text: B::from(text),
            file_path: None,
            directory: None,
            coding: Coding::Utf8,
            eol: Eol::Lf,
            is_modified: false,
            current_mode: "fundamental-mode".into(),
            undo: UndoHistory::default(),
            mark: None,
            overlays: OverlayTable::default(),
            virtual_text: VirtualTextTable::default(),
            folds: FoldTable::default(),
            markers: Markers::default(),
            touched: Watchers::default(),
            version: 0,
            scan: scan::SharedScan::default(),
            syntax: syntax::SyntaxCache::default(),
            file_stamp: None,
            stale: false,
            auto_saved_at: None,
            auto_save_failing: false,
            data: HashMap::new(),
            changed: Topic::detached(),
            writer: None,
            minor_modes: Vec::new(),
            text_scale: 0,
            role: BufferRole::Editing,
            restriction: None,
            editable: Default::default(),
        }
    }
}
