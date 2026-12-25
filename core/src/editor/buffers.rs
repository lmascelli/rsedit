//! The buffers' half of the facade: making a buffer, showing one, closing one
//! -- with the windows repointed and the mode's hooks run -- and reaching into
//! one under its own lock.
//!
//! Design: `doc/architettura-editor.typ, <coppie>`.

use super::*;
use crate::buffer::BufferRole;
use std::collections::HashSet;

impl<B: BufferTrait> EditorState<B> {
    /// Makes a buffer NAME in START_MODE: empty, or holding the text of the
    /// file at PATH, with point where it was last left in that file, and then
    /// shown in the focused window, in the mode its name picks unless
    /// START_MODE says. Returns the buffer's name if the file could be read
    /// and the buffer still exists after the mode's feature loads.
    pub(crate) fn new_buffer(
        &self,
        name: &str,
        path: Option<&str>,
        start_mode: Option<String>,
        env: &Arc<Env<EditorState<B>>>,
    ) -> Option<String> {
        self.new_buffer_as(name, path, start_mode, BufferRole::Editing, env)
    }

    /// Makes the buffer NAME as [`Self::new_buffer`] does, for ROLE: given
    /// before the buffer joins the table, so that its first hook already
    /// runs in it, and kept for the buffer's whole life.
    pub(crate) fn new_buffer_as(
        &self,
        name: &str,
        path: Option<&str>,
        start_mode: Option<String>,
        role: BufferRole,
        env: &Arc<Env<EditorState<B>>>,
    ) -> Option<String> {
        if let Some(file_path) = path {
            let (host, there) = self.host_of(file_path);
            match host.read_stable(&there) {
                Ok((content, coding, eol, stamp)) => {
                    let mut new_buf = Buffer::from_text(name, &content).with_role(role);
                    new_buf.coding = coding;
                    new_buf.eol = eol;
                    new_buf.file_path = Some(file_path.to_string());
                    // Before the hooks, which see point where the file was
                    // left, and may move it.
                    if let Some(place) = self.place_for(file_path, env) {
                        goto_offset(&mut new_buf.text, place);
                    }
                    // read_stable checks the stamp before and after reading;
                    // a changed snapshot is rejected instead of adopted.
                    new_buf.file_stamp = Some(stamp);

                    self.buffers_mut(|buffers| buffers.insert(name, new_buf));
                    self.place_findings(name);
                    self.show_in_focused_window(name);
                    self.initialize_file_buffer(name, file_path, start_mode, env)
                }
                // Only a file that cannot be read at all, since what is in
                // one always decodes: said where it is seen.
                Err(why) => {
                    let mut issue = crate::buffer::io_status::FileIssue::from_io(&why);
                    issue.message = format!("reading {file_path}: {why}");
                    self.with_current_buffer_mut(|buf| buf.put_data(super::file_io::ERROR, issue));
                    self.set_echo_message(&format!("Cannot read {file_path}: {why}"));
                    self.log_diagnostic(&format!("Cannot read {file_path}: {why}"));
                    None
                }
            }
        } else {
            let mut new_buf = Buffer::new(name).with_role(role);
            // As in Emacs, a buffer with no file starts in the directory of
            // the one it was made from: a listing, a prompt or an output made
            // from a file's buffer reads names next to that file.
            new_buf.directory = Some(self.default_directory());
            if let Some(mode_name) = start_mode {
                new_buf.current_mode = mode_name;
            }
            self.buffers_mut(|buffers| buffers.insert(name, new_buf));
            self.initialize_buffer(name, false, env);
            Some(name.to_string())
        }
    }

    /// Makes an empty buffer NAME that saves to PATH, for a file that does not
    /// exist yet and shows it in the focused window. Returns the buffer's name
    /// if it still exists after the mode's feature loads.
    ///
    /// Not modified: nothing has been written, so leaving it loses nothing and
    /// asks nothing, and `C-x C-s` creates the file, since saving writes
    /// whether or not anything was typed.
    pub(crate) fn new_file_buffer(
        &self,
        name: &str,
        path: &str,
        start_mode: Option<String>,
        env: &Arc<Env<EditorState<B>>>,
    ) -> Option<String> {
        let mut new_buf = Buffer::new(name);
        new_buf.file_path = Some(path.to_string());
        new_buf.put_data(
            super::file_io::ERROR,
            crate::buffer::io_status::FileIssue::from_io(&std::io::Error::from(
                std::io::ErrorKind::NotFound,
            )),
        );
        self.buffers_mut(|buffers| buffers.insert(name, new_buf));
        self.place_findings(name);
        self.show_in_focused_window(name);
        self.initialize_file_buffer(name, path, start_mode, env)
    }

    /// Picks the mode of a newly registered file buffer before any of its
    /// hooks run. A feature that opens the same file finds the existing buffer.
    pub(crate) fn initialize_file_buffer(
        &self,
        name: &str,
        path: &str,
        start_mode: Option<String>,
        env: &Arc<Env<Self>>,
    ) -> Option<String> {
        let handle = self.file_handle(name)?;
        if let Some(mode) = start_mode {
            self.set_buffer_major_mode(name, &mode);
        } else if let Some(selection) = self.auto_mode_for(path)
            && let Some((name, mode)) = self.prepare_file_mode(&handle, path, selection, env)
        {
            self.set_buffer_major_mode(&name, &mode);
        }
        self.name_file_buffers(&handle, path, None, env);
        let name = self.file_handle_visiting(&handle, path)?;
        self.initialize_buffer(&name, true, env);
        self.file_handle_visiting(&handle, path)
    }

    /// Runs the hooks of the buffer NAME, just made, in its mode and with it
    /// current, changing no window: `buffer-created-hook`, `major-mode-hook`,
    /// `after-change-major-mode-hook`, and `find-file-hook` when VISITING_FILE.
    /// Once per buffer made, never when one is selected; no lock is held while
    /// they run.
    pub(crate) fn initialize_buffer(
        &self,
        name: &str,
        visiting_file: bool,
        env: &Arc<Env<EditorState<B>>>,
    ) {
        // Not for what a question makes, a prompt or its list of candidates,
        // at every question: nobody opened them. Their mode's hooks still run,
        // which a prompt needs, as vim's state in it does.
        let asked = self
            .with_buffer(name, |buf| {
                let role = buf.role();
                role.derives_from(BufferRole::Prompt) || role.derives_from(BufferRole::Completion)
            })
            .unwrap_or(false);
        if !asked {
            self.run_buffer_hook(name, "buffer-created-hook", env);
        }
        self.run_buffer_hook(name, "major-mode-hook", env);
        self.apply_minor_rules(name, env);
        self.run_buffer_hook(name, "after-change-major-mode-hook", env);
        if visiting_file {
            self.run_buffer_hook(name, "find-file-hook", env);
        }
    }

    /// Runs the hook HOOK of the buffer NAME's mode with NAME current, and
    /// then makes current again the buffer that was.
    pub(crate) fn run_buffer_hook(&self, name: &str, hook: &str, env: &Arc<Env<EditorState<B>>>) {
        let Some(previous) = self.set_current_buffer(name) else {
            return; // An earlier callback may have closed the new buffer.
        };
        let mode = self.with_current_buffer(|buf| buf.current_mode.clone());
        self.run_hook(&mode, hook, env);
        self.set_current_buffer(&previous);
    }

    /// Renames the buffer OLD to NEW wherever it is known: in the table, in the
    /// buffer, in the windows. False when there is no OLD, or NEW belongs to
    /// another buffer.
    ///
    /// The table moves the entry and what is current, and answers; the windows
    /// follow before anything else can run, so that none names a buffer gone
    /// from under that name.
    pub(crate) fn rename_buffer(&self, old: &str, new: &str) -> bool {
        if self.buffers_mut(|buffers| buffers.rename(old, new)) == BufferRenamed::No {
            return false;
        }
        // The buffer's own idea of its name, which the table left alone: a
        // buffer's lock taken under the table's would put the table in the way
        // of whatever is writing to the buffer.
        self.with_buffer_mut(new, |buf| buf.name = new.to_string());
        self.windows_mut(|windows| windows.rename_buffer(old, new));
        true
    }

    /// Renames the buffer OLD to NEW as [`Self::rename_buffer`] does, and then
    /// runs `after-rename-buffer-hook` with NEW current and
    /// `renamed-buffer-old-name` holding OLD, put back afterwards. False, and
    /// no hook, when the rename is refused.
    pub(crate) fn rename_buffer_running_hook(
        &self,
        old: &str,
        new: &str,
        env: &Arc<Env<EditorState<B>>>,
    ) -> bool {
        if !self.rename_buffer(old, new) {
            return false;
        }
        let before = env
            .get_variable(RENAMED_BUFFER_OLD_NAME)
            .unwrap_or_else(ELispExp::nil);
        crate::feature::minibuffer::setq(
            env,
            RENAMED_BUFFER_OLD_NAME,
            ELispExp::string(old.to_string()),
        );
        self.run_buffer_hook(new, "after-rename-buffer-hook", env);
        crate::feature::minibuffer::setq(env, RENAMED_BUFFER_OLD_NAME, before);
        true
    }

    /// Shows the buffer NAME in the focused window, and makes it current;
    /// false, with a line in the log, when there is no such buffer. For
    /// `switch-to-buffer`, and for the minibuffer's cleanup.
    pub(crate) fn switch_to_buffer(&self, name: &str) -> bool {
        if !self.has_buffer(name) {
            self.log_diagnostic(&format!("[LOG] buffer {} does not exist.", name));
            return false;
        }
        if self.windows(|windows| {
            windows
                .root()
                .window(windows.focused())
                .is_some_and(|window| window.is_prompt() && window.buffer_name != name)
        }) {
            self.log_diagnostic("[LOG] the minibuffer's window cannot show another buffer.");
            return false;
        }
        self.show_in_focused_window(name);
        true
    }

    /// Runs F on the buffer NAME, under its read lock; `None` when there is no
    /// such buffer.
    ///
    /// The table's lock is given back before the buffer's is taken: the
    /// highlighter and the prescanner walk the table from their own threads,
    /// and must not wait for whoever is typing. F gets the buffer locked, and
    /// cannot keep it.
    pub(crate) fn with_buffer<R>(&self, name: &str, f: impl FnOnce(&Buffer<B>) -> R) -> Option<R> {
        let handle = self.buffers(|buffers| buffers.handle(name))?;
        let guard = handle
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Some(f(&guard))
    }

    /// Runs F on the buffer NAME, under its write lock; `None` when there is no
    /// such buffer.
    ///
    /// Point is put back inside the part the buffer is narrowed to when F
    /// left it outside: as in Emacs, nothing leaves point where the person
    /// cannot see it, and this is the one place a primitive that moves point
    /// without looking gets it right (`Buffer::clamp_point`).
    pub(crate) fn with_buffer_mut<R>(
        &self,
        name: &str,
        f: impl FnOnce(&mut Buffer<B>) -> R,
    ) -> Option<R> {
        let handle = self.buffers(|buffers| buffers.handle(name))?;
        let mut guard = handle
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let result = f(&mut guard);
        guard.clamp_point();
        Some(result)
    }

    /// Runs F on the current buffer, under its read lock. There is always one:
    /// [`Buffers`] makes sure of it.
    pub(crate) fn with_current_buffer<R>(&self, f: impl FnOnce(&Buffer<B>) -> R) -> R {
        let handle = self.buffers(|buffers| buffers.current_handle());
        let guard = handle
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        f(&guard)
    }

    /// Runs F on the current buffer, under its write lock, and puts point
    /// back inside the part it is narrowed to, as [`Self::with_buffer_mut`]
    /// does.
    pub(crate) fn with_current_buffer_mut<R>(&self, f: impl FnOnce(&mut Buffer<B>) -> R) -> R {
        let handle = self.buffers(|buffers| buffers.current_handle());
        let mut guard = handle
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let result = f(&mut guard);
        guard.clamp_point();
        result
    }

    /// Returns whether there is a buffer NAME.
    pub(crate) fn has_buffer(&self, name: &str) -> bool {
        self.buffers(|buffers| buffers.contains(name))
    }

    /// Appends TEXT to the buffer NAME, read-only or not; false when there is
    /// no such buffer, or the write was refused. Point stays at the end when
    /// it is there, and otherwise where it is.
    ///
    /// A transcript is read-only so that nobody types into it. It is made
    /// writable and read-only again inside one write lock, so that it is
    /// never writable while anybody else can see it.
    pub(crate) fn append_to_buffer(&self, name: &str, text: &str) -> bool {
        self.with_buffer_mut(name, |buf| append(buf, text)) == Some(true)
    }

    /// Appends TEXT to the buffer NAME as [`Self::append_to_buffer`] does, for
    /// the work WRITER, and only while the buffer is still the one it writes
    /// into.
    ///
    /// A name is given out again: close a command's output and start another,
    /// and the new buffer may take the old one's name while the old command,
    /// stopping, has a last line to write. Asking under the write's own lock
    /// keeps that line out of the new output.
    pub(crate) fn append_as_writer(&self, name: &str, writer: WorkId, text: &str) -> bool {
        self.with_buffer_mut(name, |buf| buf.writer == Some(writer) && append(buf, text))
            == Some(true)
    }

    /// Puts what a line reader RENDERED at the end of the buffer NAME, for the
    /// work WRITER, as [`Self::append_as_writer`] appends text.
    pub(crate) fn render_as_writer(
        &self,
        name: &str,
        writer: WorkId,
        rendered: &crate::term::lines::Rendered,
    ) -> bool {
        self.with_buffer_mut(name, |buf| {
            if buf.writer != Some(writer) {
                return false;
            }
            let was_modified = buf.is_modified;
            let written = buf.writable(|buf| {
                let at = buf.text.len();
                crate::primitives::shell::render_lines(buf, at, rendered).is_some()
            });
            buf.is_modified = was_modified;
            written
        }) == Some(true)
    }

    /// Records that the work WRITER has stopped writing into NAME, if it was.
    pub(crate) fn release_writer(&self, name: &str, writer: WorkId) {
        self.with_buffer_mut(name, |buf| {
            if buf.writer == Some(writer) {
                buf.writer = None;
            }
        });
    }

    /// Shows the buffer NAME in the focused window, and makes it current.
    ///
    /// The mirror of [`Self::set_focused_window_id`], which moves focus and
    /// brings the current buffer along: between them they are every way the
    /// focused window and the current buffer change, and they keep the two in
    /// step.
    fn show_in_focused_window(&self, name: &str) {
        // The point the window had in the buffer it showed, which nothing
        // gives back once it shows another.
        let left = self.windows_mut(|windows| {
            let left = windows
                .root()
                .window(windows.focused())
                .and_then(|window| Some((window.buffer_name.clone(), window.point?)));
            windows.show_in_focused(name);
            left
        });
        if let Some((buffer, marker)) = left {
            self.with_buffer_mut(&buffer, |buf| buf.markers.remove(marker));
        }
        // Once the windows are let go: a door's closure does not call back
        // into the editor.
        self.set_current_buffer_name(name);
    }

    /// Closes the buffer NAME, and returns false when there is no such buffer
    /// or a function on `close-buffer-query-functions` keeps it open.
    ///
    /// Those functions are asked first, with the buffer current, and then
    /// `before-close-hook` runs; [`Self::close_buffer_unasked`] does not ask
    /// them. A float showing it closes, giving focus back to the window that had it.
    /// Every tiled window showing it, in every tab, shows instead the most
    /// recent buffer of its own history that is still there, or the buffer
    /// most recently current but the minibuffer's, or `*scratch*`; when it was
    /// current, what the window with focus shows now is. The buffer leaves
    /// the table, a fresh `*scratch*` taking the place of the last one but the
    /// minibuffer's. The work writing into it
    /// stops, and its mode's `after-close-hook` runs, `closed-buffer-name` and
    /// `closed-buffer-file` saying which buffer it was. Its auto-save file is
    /// deleted, unless it has unsaved changes, and where point was in its
    /// file is remembered.
    pub fn close_buffer(&self, name: &str, env: &Arc<Env<EditorState<B>>>) -> bool {
        self.close_buffer_asking(name, true, env)
    }

    /// Closes the buffer NAME as [`Self::close_buffer`] does, but without
    /// asking `close-buffer-query-functions`: what `kill-buffer-without-saving`
    /// and the prompts closing do, which must not be kept open.
    pub fn close_buffer_unasked(&self, name: &str, env: &Arc<Env<EditorState<B>>>) -> bool {
        self.close_buffer_asking(name, false, env)
    }

    fn close_buffer_asking(&self, name: &str, ask: bool, env: &Arc<Env<EditorState<B>>>) -> bool {
        if let Some(handle) = self.file_handle(name)
            && self.buffer_write_pending(&handle)
        {
            self.set_echo_message(
                "A file write is still pending; keep this buffer open until its outcome is known",
            );
            return false;
        }
        if !self.has_buffer(name) {
            return false;
        }
        // Asked first, with the buffer current and still all there: whether
        // it may go, and then what must be done before it does. Not again for
        // a buffer whose closing is asking already: a function that closes
        // the buffer it is asked about would ask for ever.
        {
            let Some(_closing) = ClosingGuard::enter(self, name) else {
                return false;
            };
            let prompt_was_open = self.minibuffer_is_open();
            let Some(previous) = self.set_current_buffer(name) else {
                return false;
            };
            let agreed = !ask
                || self
                    .run_hook_with(
                        "close-buffer-query-functions",
                        &[],
                        HookRun::UntilFailure,
                        env,
                    )
                    .is_truthy();
            if agreed {
                self.run_hook_with("before-close-hook", &[], HookRun::All, env);
            }
            if !prompt_was_open && self.minibuffer_is_open() {
                // A function asked a question, as eshell's does while its
                // shell runs. Its prompt stays current, for the keys typed to
                // answer it to reach it, and gives back, when it closes, the
                // buffer current before this close: the prompt opened with
                // this buffer current, and would show it again in the window
                // when it closes, over the one the person was in.
                if self.has_buffer(&previous) {
                    crate::feature::minibuffer::setq(
                        env,
                        crate::feature::minibuffer::PREVIOUS_BUFFER,
                        ELispExp::string(previous.to_string()),
                    );
                }
            } else if self.has_buffer(&previous) {
                self.set_current_buffer(&previous);
            }
            if !agreed {
                return false;
            }
        }
        // A function on the hooks may have closed it itself.
        let Some((closing_mode, writer, closing_file)) = self.with_buffer(name, |buf| {
            (buf.current_mode.clone(), buf.writer, buf.file_path.clone())
        }) else {
            return true;
        };
        let closing_minors = self.minor_modes_of(name);
        self.record_place(name, env);

        // A buffer with unsaved changes keeps its copy. This asks nothing, and
        // neither do `close-buffer` and `kill-buffer-without-saving`, which
        // call it: the copy may be all that is left of the work. It goes when
        // what it held is in the file -- on a save, and here when nothing is
        // outstanding.
        let unsaved = self
            .with_buffer(name, |buf| buf.is_modified && buf.file_path.is_some())
            .unwrap_or(false);
        if !unsaved {
            if let Ok(directory) = auto_save_directory(env) {
                if let Some(handle) = self.file_handle(name) {
                    let (path, version) = {
                        let buf = handle
                            .read()
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        (buf.file_path.clone(), buf.version)
                    };
                    if let Some(path) = path {
                        self.queue_recovery_cleanup(
                            handle,
                            crate::jobs::autosave::auto_save_path(&path, directory.as_deref()),
                            version,
                            super::file_io::timeout(env),
                        );
                    }
                }
            }
        }
        // A listing that goes takes its markers with it, out of the buffers
        // its places are in: nothing will visit them again.
        crate::primitives::results::forget_markers(self, name);
        // The findings about its file go back to where their producers said.
        self.unplace_findings(name);

        // Found and removed in one acquisition: between the two, another
        // thread opening or closing a float would shift the indices. Every
        // float showing it goes, since one left would name a buffer that is
        // gone; focus returns to where the first of them took it from, which
        // was opened before the others and so is none of them.
        let (edited, restore_id) = self.windows_mut(|windows| {
            let edited = windows.edited();
            let mut restore = None;
            windows.floating_mut().retain(|f| {
                if f.window.buffer_name != name {
                    true
                } else {
                    restore.get_or_insert(f.previous_focused_window_id);
                    false
                }
            });
            // And the minibuffer's split, which a tiled window showing
            // another buffer would leave behind at the bottom of the frame.
            if let Some(return_to) = windows.remove_prompts_showing(name) {
                restore.get_or_insert(return_to);
            }
            (edited, restore)
        });

        // Outside the closure: moving focus makes a buffer current, which takes
        // the windows' lock again.
        if let Some(restore_id) = restore_id {
            self.keep_point_of(edited);
            self.set_focused_window_id(restore_id);
        }

        // Every tiled window showing it, in every tab, not only the focused
        // one: a window left naming a closed buffer would make it current
        // again once focused. What remains, and the fallback for a window
        // whose history has nothing left, are found before the windows are
        // taken: a door's closure does not call back into the editor.
        let prompt = crate::feature::minibuffer::PROMPT_BUFFER;
        let (remaining, fallback) = self.buffers(|buffers| {
            let remaining: HashSet<String> = buffers
                .names()
                .into_iter()
                .filter(|other| other != name && other != prompt)
                .collect();
            (remaining, buffers.most_recent_but(&[name, prompt]))
        });
        let fallback = fallback.unwrap_or_else(|| "*scratch*".to_string());
        let shown = self.windows_mut(|windows| {
            windows.show_instead_of(name, &remaining, &fallback);
            windows.focused_buffer()
        });

        // Removing it and settling what is current in one acquisition: between
        // two, another thread could read a current name naming a buffer that
        // had just gone.
        self.note_released(name);
        // The minibuffer's is not counted: no window can fall back to it, so
        // with only it left the windows get a fresh `*scratch*`.
        let last_buffer = self.buffers(|buffers| {
            buffers.names().iter().all(|other| {
                other == name || other == crate::feature::minibuffer::PROMPT_BUFFER
            })
        });
        let removed = self.buffers_mut(|buffers| {
            let removed = buffers.remove(name);
            if last_buffer && !buffers.contains("*scratch*") {
                buffers.insert("*scratch*", Buffer::new("*scratch*"));
            }
            removed
        });
        if let BufferRemoved::Current(successor) = removed {
            // The table picked the most recent survivor. What is current should
            // be what the window with focus shows now, when that is still
            // there.
            if let Some(shown) = shown.filter(|shown| *shown != successor) {
                self.set_current_buffer_name(&shown);
            }
        }

        if last_buffer {
            self.initialize_buffer("*scratch*", false, env);
        }

        // The work writing into it from a thread of its own stops with it:
        // output with nowhere to go is a process nobody can see or stop. Asked
        // once the buffer has left the table, so that nothing written from then
        // on can land.
        if let Some(writer) = writer {
            self.work.cancel(writer);
        }

        // What the hook is told of the buffer gone, put back afterwards: a
        // hook that closes another buffer leaves the outer one's in place.
        let told = [
            (CLOSED_BUFFER_NAME, ELispExp::string(name.to_string())),
            (
                CLOSED_BUFFER_FILE,
                closing_file.clone().map_or_else(ELispExp::nil, ELispExp::string),
            ),
        ];
        let before = told.map(|(variable, value)| {
            let before = env.get_variable(variable).unwrap_or_else(ELispExp::nil);
            crate::feature::minibuffer::setq(env, variable, value);
            (variable, before)
        });
        self.run_hook_of(&closing_mode, &closing_minors, "after-close-hook", env);
        for (variable, value) in before {
            crate::feature::minibuffer::setq(env, variable, value);
        }
        if let Some(path) = closing_file {
            self.shorten_file_names(&path, env);
        }
        true
    }

    /// Returns whether a minibuffer prompt is open.
    pub(crate) fn minibuffer_is_open(&self) -> bool {
        self.has_buffer(crate::feature::minibuffer::PROMPT_BUFFER)
    }

    /// Returns every buffer's name, sorted, for completing a buffer's name.
    pub(crate) fn buffer_names(&self) -> Vec<String> {
        self.buffers(|buffers| buffers.names())
    }

    /// Returns every buffer's name, the focused window's first: the background
    /// walkers reach what is on screen before what is not.
    ///
    /// The focused window is asked before the table is taken: one compartment
    /// at a time.
    pub(crate) fn buffer_names_focused_first(&self) -> Vec<String> {
        let focused = self.focused_window_buffer();
        self.buffers(|buffers| buffers.names_with_first(focused.as_deref()))
    }

    /// Returns the current buffer's name.
    pub(crate) fn get_current_buffer_name(&self) -> String {
        self.current_buffer_name_shared().to_string()
    }

    /// Returns the current buffer's name, without copying it.
    fn current_buffer_name_shared(&self) -> Arc<str> {
        self.buffers(|buffers| buffers.current_name())
    }

    /// Makes NAME the current buffer; nothing when there is no such buffer,
    /// the refusal that keeps the current name naming a buffer of the table.
    pub(crate) fn set_current_buffer_name(&self, name: &str) {
        self.buffers_mut(|buffers| buffers.make_current(name));
    }

    /// Returns the buffer most recently current that is not EXCEPT, nor the
    /// minibuffer's, which no window but the prompt's shows; `None` when there
    /// is none. Falling back to `*scratch*` is the caller's choice.
    pub(crate) fn most_recent_buffer(&self, except: &str) -> Option<String> {
        self.buffers(|buffers| {
            buffers.most_recent_but(&[except, crate::feature::minibuffer::PROMPT_BUFFER])
        })
    }

    /// Returns every buffer's name but the minibuffer's, the most recently
    /// current first, and those never current after them, sorted.
    pub(crate) fn recent_buffer_names(&self) -> Vec<String> {
        self.buffers(|buffers| {
            buffers.names_by_recency(&[crate::feature::minibuffer::PROMPT_BUFFER])
        })
    }

    /// Makes NAME the current buffer without showing it, and returns the one
    /// current before; `None`, changing nothing, when there is no such buffer.
    ///
    /// Emacs' `set-buffer`. `switch-to-buffer` also points the focused window
    /// at the buffer, which is right when somebody asked to see it and wrong
    /// when Lisp only means to act on it.
    pub(crate) fn set_current_buffer(&self, name: &str) -> Option<Arc<str>> {
        self.buffers_mut(|buffers| buffers.bind_current(name))
    }
}

/// Appends TEXT to BUF, read-only or not, and returns whether it was written.
/// The buffer is writable, and read-only again, under the caller's lock: see
/// [`EditorState::append_to_buffer`].
///
/// What is appended is the editor's output -- a command's, a search's -- and
/// not unsaved changes: the buffer is as modified afterwards as it was
/// before, so that an output buffer is never shown as one that needs saving.
fn append<B: BufferTrait>(buf: &mut Buffer<B>, text: &str) -> bool {
    let was_modified = buf.is_modified;
    // `insert_output` refuses only a read-only buffer, and this one is writable
    // under this same lock. Checked all the same: a new reason to refuse is
    // reported rather than the text going missing.
    let written = buf.writable(|buf| {
        let at = buf.text.len();
        crate::primitives::shell::insert_output(buf, at, text).is_some()
    });
    buf.is_modified = was_modified;
    written
}

/// Marks the buffer NAME as asking whether it may close, while it lasts: what
/// keeps `close_buffer`, called again for it from its own hooks, from asking
/// again.
struct ClosingGuard<'a, B: BufferTrait> {
    state: &'a EditorState<B>,
    name: String,
}

impl<'a, B: BufferTrait> ClosingGuard<'a, B> {
    /// Marks NAME, or returns `None` when it is marked already.
    fn enter(state: &'a EditorState<B>, name: &str) -> Option<Self> {
        let fresh = state
            .buffers_closing
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(name.to_string());
        fresh.then(|| ClosingGuard {
            state,
            name: name.to_string(),
        })
    }
}

impl<B: BufferTrait> Drop for ClosingGuard<'_, B> {
    fn drop(&mut self) {
        self.state
            .buffers_closing
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&self.name);
    }
}
