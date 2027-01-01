//! What the host is told: the snapshot of a frame, the echo area, the size of
//! the screen, and how long the host may wait before it draws again; and what
//! a frame draws for the moment, the delimiters paired at point, the matches
//! of a search and the findings.
//!
//! Design: `doc/architettura-editor.typ, <snapshot>`, and
//! `doc/architettura-editor.typ, <evidenziazioni>` for what a frame draws for
//! the moment.

use super::*;
use crate::modes::sexp;
use crate::ui::{DialogLayout, float_rect, scaled_cells, window_scale};

/// The name of the minor mode that pairs the delimiter at point, in the
/// buffers where it is on.
pub(crate) const SHOW_PAREN_MODE: &str = "show-paren-mode";

/// The name of the Lisp variable that turns drawing every match of a search
/// or a replace off.
pub(crate) const HIGHLIGHT_ALL_MATCHES: &str = "highlight-all-matches";

/// The buffer property, as `buffer-put` keeps it, that says the cursor stands
/// on the character at point, as Vim's Normal state has it, and not between
/// two: the delimiter paired is then the one under it, and only that one.
pub(crate) const SHOW_PAREN_UNDER_CURSOR: &str = "lisp:show-paren-under-cursor";

/// Returns whether every match of a search or a replace is drawn, as Lisp has
/// it now; unset counts as on.
fn highlighting_matches<B: BufferTrait>(env: &Arc<Env<EditorState<B>>>) -> bool {
    env.flag(HIGHLIGHT_ALL_MATCHES, true)
}

/// What the focused window's delimiter is paired with: its buffer, the mode
/// read when the table was, and the table. Read before the frame's locks, and
/// used under them only while the buffer is still in that mode.
struct ParenTable {
    buffer: String,
    mode: String,
    table: SyntaxTable,
}

/// Returns the delimiters to draw in the focused window, FOCUSED, from
/// PARENS: the one next to point, or under it where the buffer has
/// [`SHOW_PAREN_UNDER_CURSOR`], and the one it pairs with, in
/// [`Face::SHOW_PAREN_MATCH`], or in [`Face::SHOW_PAREN_MISMATCH`] when the
/// two are of different kinds or there is no partner; none when the buffer
/// has changed its major mode since PARENS was read, or has
/// [`SHOW_PAREN_MODE`] off. Under the frame's locks, from BUFFERS.
fn paren_spots<B: BufferTrait>(
    parens: Option<&ParenTable>,
    focused: WindowId,
    focused_buffer: Option<&str>,
    buffers: &Buffers<B>,
) -> Option<SpotMarks> {
    let parens = parens.filter(|parens| focused_buffer == Some(parens.buffer.as_str()))?;
    let buf = buffers.handle(&parens.buffer)?;
    let buf = buf
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if buf.current_mode != parens.mode || !buf.minor_mode_enabled(SHOW_PAREN_MODE) {
        return None;
    }
    let point = buf.text.cursor_pos_1d();
    let resume = buf.scan_resume(point, &parens.table);
    let resume = resume.as_ref();
    let under = buf
        .data::<ELispExp<B>>(SHOW_PAREN_UNDER_CURSOR)
        .is_some_and(|value| !value.is_nil());
    let pair = if under {
        sexp::pairing_under(&buf.text, &parens.table, resume, point, sexp::REACH)
    } else {
        sexp::pairing(&buf.text, &parens.table, resume, point, sexp::REACH)
    }?;
    let face = if pair.matched {
        Face::SHOW_PAREN_MATCH
    } else {
        Face::SHOW_PAREN_MISMATCH
    };
    let mut spots = vec![(pair.at, face)];
    spots.extend(pair.partner.map(|partner| (partner, face)));
    Some(SpotMarks {
        window: focused,
        spots,
    })
}

/// How often the host draws again while something changes the screen behind
/// its back -- colour arriving, a shell command's output, a background job --
/// and how long a Lisp worker's `(yield)` waits when it names no interval.
///
/// Short enough that colour follows typing without a visible lag, long enough
/// that a burst of keystrokes is one frame's work rather than twenty.
pub const TURN_INTERVAL: Duration = Duration::from_millis(40);

/// How soon the host draws again after a terminal's grid has changed: the
/// echo of a key in the frame after it, rather than a turn later.
pub const TERMINAL_INTERVAL: Duration = Duration::from_millis(8);

impl<B: BufferTrait> EditorState<B> {
    /// Returns everything the host needs to draw one frame of SCREEN_WIDTH by
    /// SCREEN_HEIGHT cells: each window's rectangle, text, highlights, cursor
    /// and status line, the separators, the echo area and what is being typed,
    /// the theme, the text owed to the system clipboard, and whether the
    /// window is to be maximized, to fill the screen or to be given back its
    /// size.
    ///
    /// Taken at once, holding the locks and doing no I/O, so that a frame is a
    /// state the editor was in: the jobs, the threads of the shell commands and
    /// those of `spawn` change it while the host draws. The Lisp variables are
    /// read before any lock, the small fields one at a time, and then the
    /// windows and the buffers together, the windows for writing: composing a
    /// window scrolls it to keep point in view.
    pub fn snapshot(
        &self,
        env: &Arc<Env<EditorState<B>>>,
        screen_width: usize,
        screen_height: usize,
    ) -> FrameSnapshot {
        // Before anything is read: what the jobs changed up to here is in this
        // frame, and a step that ends while it is composed raises the flag
        // again, for the next.
        self.background_change.taken();
        // Before the first of the editor's locks: the environment has locks of
        // its own, and taking one under an editor's lock would add an edge to
        // the order that nothing else keeps.
        let stored_message = self.visible_message(env).unwrap_or_default();
        // The tabs' names in the order of the bar, from their compartment, a
        // leaf, before the windows; whether the bar is shown, and what its
        // labels say. The bar takes no row of the frame: where it goes is the
        // front end's.
        let tab_names = self.tabs(|tabs| {
            tabs.ids()
                .into_iter()
                .map(|id| (id, tabs.name(id).unwrap_or_default()))
                .collect::<Vec<_>>()
        });
        let label_format =
            tab_bar_shown(env, tab_names.len()).then(|| tab_bar_label_format(env));
        let echo_limit = echo_area_limit(env, screen_height);
        // Before the windows and never with them: an `Arc`, cloned out, and the
        // lock given straight back.
        let theme = self.theme();
        let pending_input = self.pending_input();
        let prompt = self.transient_message();
        // The question whose answers are buttons, copied out: the modes are
        // not taken under the windows.
        let dialog = self.modes(|modes| {
            modes.dialog().map(|dialog| {
                let labels: Vec<String> = dialog
                    .buttons
                    .iter()
                    .map(|(label, _)| label.clone())
                    .collect();
                (dialog.question.clone(), labels, dialog.selected)
            })
        });
        let hint = self.prefix_hint();
        let mode_line_format = mode_line_format(env);
        let mode_line_directory = crate::ui::ModeLineDirectory {
            fallback: self.working_directory(),
            home: std::env::var("HOME")
                .or_else(|_| std::env::var("USERPROFILE"))
                .ok(),
            style: mode_line_directory_style(env),
        };
        let separator_char = window_separator(env);
        let gutter = line_numbers(env);
        let scroll_conservatively = scroll_conservatively(env);
        // Asked only of a front end that draws scaled text: for any other, a
        // buffer's text scale changes nothing it is sent.
        let text_scale_step = self
            .capabilities()
            .scaled_text
            .then(|| text_scale_step(env));
        let bar_layout = menu_bar_mode(env).then(|| super::menus::BarLayout::read(env));
        // The names out of the registry and its lock given back, then each
        // mode's property read from the environment: no lock of the editor is
        // held while the environment's is taken.
        let mode_names = self.modes(|modes| modes.names().cloned().collect::<Vec<_>>());
        let tabs = tab_widths(env, mode_names);
        let fill_guide = self.fill_column_guide(env);
        // With the reads before the windows: it takes the buffers and the
        // registry of the modes, which has no place in the order below.
        let colouring_pending = self.colouring_pending();
        // The same: the focused buffer's mode, and then the registry.
        let parens = self.paren_table();
        let matches = highlighting_matches(env)
            .then(|| self.search_marks())
            .flatten();
        // The findings and the windows, then the buffers: one at a time.
        let findings = self.finding_marks();
        // The terminals' screens out of their table: each read under its own
        // lock, a leaf, while its windows are composed.
        let terminals = self.terminal_screens();
        // The modes of the buffer the bar is for, and then the menus, a leaf:
        // their labels copied out, and the request taken.
        let menu_bar = bar_layout
            .map(|layout| self.menu_bar_labels(&layout))
            .unwrap_or_default();
        let menu = self.take_menu_request();

        // The tiled tree, the floats and the focus in one acquisition, with
        // the buffers they show.
        let (mut views, separators, focused_window_id, echo_message, echo_area, tab_bar, drawn) =
            self.windows_mut_with_buffers(|windows, buffers| {
                let focused_window_id = windows.focused();
                // The bar under the windows' lock, so that the tab it shows
                // selected is the one whose windows are composed below.
                let tab_bar = label_format.map(|format| {
                    let in_view = windows.tab();
                    let tab_buffers = windows.tab_buffers();
                    let mut counts = std::collections::HashMap::new();
                    if format.is_none() {
                        for buffer in tab_buffers.values() {
                            *counts.entry(buffer.as_str()).or_insert(0usize) += 1;
                        }
                    }
                    let tabs = tab_names
                        .into_iter()
                        .enumerate()
                        .map(|(index, (tab, name))| {
                            let buffer = tab_buffers.get(&tab).map_or("", String::as_str);
                            let label = format.as_deref().unwrap_or_else(|| {
                                if counts.get(buffer).is_some_and(|&n| n > 1) {
                                    "%n · %b"
                                } else {
                                    crate::ui::DEFAULT_TAB_BAR_LABEL_FORMAT
                                }
                            });
                            crate::ui::TabLabel {
                                tab,
                                text: crate::ui::expand_tab_label(label, &name, index + 1, buffer),
                                name,
                                buffer: buffer.to_owned(),
                                selected: tab == in_view,
                            }
                        })
                        .collect();
                    crate::ui::TabBar { tabs }
                });
                let mut views = Vec::new();
                let mut separator_rects = Vec::new();
                let focus = Focus {
                    id: focused_window_id,
                    origin: windows.edited(),
                };
                let spots = paren_spots(
                    parens.as_ref(),
                    focused_window_id,
                    windows.focused_buffer().as_deref(),
                    buffers,
                );
                let settings = ComposeSettings {
                    mode_line_format: &mode_line_format,
                    mode_line_directory: &mode_line_directory,
                    gutter,
                    tabs: &tabs,
                    fill_guide: fill_guide.as_ref(),
                    matches: matches.as_ref(),
                    spots: spots.as_ref(),
                    findings: findings.as_ref(),
                    scroll_conservatively,
                    terminals: Some(&terminals),
                    text_scale_step,
                };
                // The finding at point is said when the echo area has nothing
                // else to say, and stops being said when point leaves it: the
                // focused tiled window's, since a prompt or a float has the
                // keyboard for something else. Found before the windows are
                // composed, which moves no point, because how many rows it
                // takes is how many the windows give up.
                let echo_message = if stored_message.is_empty() {
                    windows
                        .focused_buffer()
                        .and_then(|buffer| {
                            crate::ui::finding_message_at(buffers, &buffer, findings.as_ref())
                        })
                        .unwrap_or_default()
                } else {
                    stored_message
                };
                let echo_rows = |said: &str| crate::ui::echo_rows(said, echo_limit, screen_width);
                let above = |echo_area: &[String]| Rect {
                    x: 0,
                    y: 0,
                    width: screen_width,
                    // The bottom rows are the echo area's, one for each line
                    // it shows, drawn over what is under them: a window's
                    // status line there would share a row with a message.
                    height: screen_height.saturating_sub(echo_area.len().max(1)),
                };
                // A question first, then what the keys being typed go on
                // with, then the message: each is about something more
                // recent than the next. A question with a window of its own
                // is not said twice; one whose window has no room is asked
                // here, as though it had none.
                let under = if hint.is_empty() {
                    &echo_message
                } else {
                    &hint
                };
                let drawn = dialog.as_ref().and_then(|(question, labels, _)| {
                    DialogLayout::new(question, labels, above(&echo_rows(under)))
                });
                let said = if prompt.is_empty() || drawn.is_some() {
                    under
                } else {
                    &prompt
                };
                let echo_area = echo_rows(said);
                let tiled = above(&echo_area);
                windows.root_mut().compute_tiled_views(
                    tiled,
                    focus,
                    buffers,
                    settings,
                    &mut views,
                    &mut separator_rects,
                );

                let separators: Vec<Separator> = separator_rects
                    .into_iter()
                    .map(|rect| Separator {
                        rect,
                        ch: separator_char,
                        face: Face::WINDOW_SEPARATOR,
                    })
                    .collect();

                for float in windows.floating_mut().iter_mut() {
                    let is_focused = float.window.id == focused_window_id;
                    // A float holds as many of its buffer's cells as it asked
                    // for of the frame's: when that buffer's text is scaled,
                    // it is drawn larger or smaller about its middle, within
                    // the tiled windows' rectangle, and composed on a grid of
                    // its own cells, cut where the frame cut it.
                    let scale = window_scale(&float.window, buffers, settings);
                    let (asked, base) = float.placement.unwrap_or((float.rect, 1.0));
                    let rect = float_rect(asked, scale / base, tiled, float.has_border);
                    let rect = if float.placement.is_some() {
                        float.constrain(rect, tiled)
                    } else {
                        rect
                    };
                    let mut grid = Rect {
                        width: scaled_cells(rect.width, scale),
                        height: scaled_cells(rect.height, scale),
                        ..rect
                    };
                    if float.placement.is_none() {
                        grid.width = grid.width.min(float.rect.width);
                        grid.height = grid.height.min(float.rect.height);
                    }
                    // Where the mouse finds it, until the next frame.
                    float.window.rect = rect;
                    float.window.scale = scale;
                    // A float is not scrolled to follow the cursor: its offsets
                    // are what whoever opened it set. Its rows are composed as
                    // a tiled window's are, since a prompt can carry virtual
                    // text as a file can.
                    let layout = compose_layout(&float.window, &grid, buffers, &tabs);
                    float.window.text_height = grid.height;
                    float.window.text_frame_rows = rect.height;
                    if let Some(buf) = buffers.handle(&float.window.buffer_name) {
                        let buf = buf.read().unwrap_or_else(std::sync::PoisonError::into_inner);
                        float.window.rows = Some(crate::ui::WindowRows {
                            row: float.window.top().row,
                            layout: layout.clone(),
                            width: grid.width,
                            tab_width: tabs.of(&buf.current_mode),
                            version: buf.version,
                        });
                    }
                    let scroll_x = if layout.is_wrapped() {
                        0
                    } else {
                        float.window.scroll_x
                    };
                    let cursor_rel_pos = is_focused
                        .then(|| buffers.handle(&float.window.buffer_name))
                        .flatten()
                        .and_then(|buf| {
                            let (c_line, c_col) = buf
                                .read()
                                .unwrap_or_else(std::sync::PoisonError::into_inner)
                                .text
                                .cursor_pos();
                            layout.row_of_position(c_line, c_col).map(|(index, row)| {
                                (row.to_screen(c_col).saturating_sub(scroll_x), index)
                            })
                        });
                    // What a tiled window draws, in the same order, and then
                    // the virtual text's own faces.
                    let in_buffer = window_highlights(
                        &float.window,
                        &grid,
                        buffers,
                        settings,
                        is_focused,
                        &layout,
                    );
                    let mut highlights = crate::ui::hl_line_highlights(
                        &float.window,
                        &layout,
                        buffers,
                        is_focused,
                        grid.width,
                    );
                    highlights.extend(layout::place(&layout, in_buffer, scroll_x, grid.width));
                    highlights.extend(layout.virtual_highlights(scroll_x, grid.width));

                    views.push(RenderableWindowView {
                        rect,
                        buffer_name: float.window.buffer_name.clone(),
                        title: float.title.clone(),
                        is_focused,
                        cursor_rel_pos,
                        lines: layout.visible_text(scroll_x, grid.width),
                        highlights,
                        // A float says what it is on its border, and a status
                        // line would say it again.
                        mode_line: None,
                        mode_line_spans: Vec::new(),
                        anchor: float.movable.then_some(float.window.id),
                        has_border: float.has_border,
                        // No gutter on a float: a prompt or a strip of choices
                        // is a few rows read and dismissed, whose numbers say
                        // nothing, in a window only as wide as what it shows.
                        gutter: Vec::new(),
                        gutter_width: 0,
                        cursor_shape: None,
                        scale,
                    });
                }

                (
                    views,
                    separators,
                    focused_window_id,
                    echo_message,
                    echo_area,
                    tab_bar,
                    drawn,
                )
            });
        if let Some((_, _, selected)) = dialog {
            // Over everything, and with the cursor, which one view has.
            if let Some(drawn) = &drawn {
                for view in &mut views {
                    view.is_focused = false;
                }
                views.push(drawn.view(selected));
            }
            // Where the mouse finds it, until the next frame.
            self.modes_mut(|modes| modes.set_dialog_drawn(drawn));
        }
        // Each terminal the size of its window, now that the locks are given
        // back: its pty is told, and the next frame shows it.
        self.follow_terminal_windows(&terminals);

        FrameSnapshot {
            views,
            echo_message,
            pending_input,
            prompt,
            echo_area,
            theme,
            focused_window_id,
            width: screen_width,
            height: screen_height,
            colouring_pending,
            separators,
            clipboard: self.take_pending_clipboard(),
            menu_bar,
            menu,
            toggle_maximized: self.toggle_maximized.swap(false, Ordering::SeqCst),
            toggle_fullscreen: self.toggle_fullscreen.swap(false, Ordering::SeqCst),
            tab_bar,
        }
    }

    /// Tells the editor that the screen is now NEW_SCREEN_WIDTH by
    /// NEW_SCREEN_HEIGHT cells: sets `frame-width` and `frame-height`, and
    /// runs `window-size-change-functions` with the two, each function with
    /// a budget of its own (`begin_command`). One that fails is logged.
    pub fn resize(&self, env: Arc<Env<Self>>, new_screen_width: usize, new_screen_height: usize) {
        let width = ELispExp::number(new_screen_width as f64);
        let height = ELispExp::number(new_screen_height as f64);
        env.set_variable("frame-width".into(), width.clone());
        env.set_variable("frame-height".into(), height.clone());
        self.run_hook_with(
            "window-size-change-functions",
            &[width, height],
            HookRun::All,
            &env,
        );
    }

    /// Takes CAPABILITIES as what the front end can draw: the frames from the
    /// next on are composed for them. A front end declares them once, before
    /// its first frame; a session declares what its clients have in common
    /// whenever that changes.
    pub fn set_capabilities(&self, capabilities: Capabilities) {
        *self
            .capabilities
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = capabilities;
    }

    /// Returns what the front end can draw, as it last declared: nothing
    /// beyond a grid of cells until it has declared anything.
    pub fn capabilities(&self) -> Capabilities {
        *self
            .capabilities
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Asks the front end, with the next snapshot, to maximize its window, or
    /// to give it back its size when it is maximized; asked twice before that
    /// snapshot, it is asked nothing. Returns whether it was asked: a front
    /// end that did not declare [`Capabilities::maximize`] is not.
    pub(crate) fn request_toggle_maximized(&self) -> bool {
        let can = self.capabilities().maximize;
        if can {
            self.toggle_maximized.fetch_xor(true, Ordering::SeqCst);
        }
        can
    }

    /// Asks the front end to fill the screen with its window, or to give it
    /// back its size, as [`Self::request_toggle_maximized`] asks it to
    /// maximize it: only one that declared [`Capabilities::fullscreen`].
    pub(crate) fn request_toggle_fullscreen(&self) -> bool {
        let can = self.capabilities().fullscreen;
        if can {
            self.toggle_fullscreen.fetch_xor(true, Ordering::SeqCst);
        }
        can
    }

    /// The unexpired message, shared by Lisp readers and the frame.
    pub(crate) fn visible_message(&self, env: &Arc<Env<Self>>) -> Option<String> {
        let timeout = echo_timeout(env);
        let echo = self
            .echo_message
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        echo.visible_for(timeout).map(|_| echo.text.clone())
    }

    /// Returns the echo area's text as stored, whether or not it is still
    /// shown: when it stops being shown is a question for the view, which
    /// [`Self::snapshot`] answers.
    pub fn get_echo_message(&self) -> String {
        self.echo_message
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .text
            .clone()
    }

    /// Returns how long until the echo area's message stops being shown, or
    /// `None` when nothing is waiting to expire: no message, no timeout, or a
    /// message already expired.
    ///
    /// A host waiting for input asks, so as to redraw when the message goes,
    /// and not at whatever key comes next.
    pub fn echo_expiry_in(&self, env: &Arc<Env<EditorState<B>>>) -> Option<Duration> {
        let timeout = echo_timeout(env)?;
        let elapsed = self
            .echo_message
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .visible_for(Some(timeout))?;
        timeout.checked_sub(elapsed).filter(|left| !left.is_zero())
    }

    /// Returns how long the host may wait for input before FRAME, the frame it
    /// has just drawn, wants drawing again, or `None` when it may wait for
    /// ever: the soonest of the echo message expiring, the colouring going on,
    /// a change made in the background, a terminal's frame held back too
    /// long, a callback owed, and the next idle timer.
    ///
    /// The editor knows which of these are pending and how soon each matters,
    /// so the host asks rather than knowing them; an idle editor answers
    /// `None`, and costs nothing. A host that waits for input also registers
    /// [`Self::on_background_change`], which wakes it when a job has changed
    /// something, and asks again here.
    pub fn next_redraw_in(
        &self,
        env: &Arc<Env<EditorState<B>>>,
        frame: &FrameSnapshot,
    ) -> Option<Duration> {
        // Colour arrives a step of the highlighter at a time: coming back
        // every interval shows it as it lands.
        let colouring = frame.colouring_pending.then_some(TURN_INTERVAL);
        // Something has changed in the background since the frame was composed
        // -- a job's step, a line of a command's output -- and is drawn a turn
        // after the last frame at the soonest.
        let stepped = self.background_change.due_in();
        // A callback owed is work to do now, not something to wait for: zero,
        // and the host calls `tick`.
        let owed = self.callbacks_owed().then_some(Duration::ZERO);
        [
            self.echo_expiry_in(env),
            colouring,
            stepped,
            self.terminal_held_due_in(),
            owed,
            self.file_io_due_in(),
            self.idle_timer_due_in(),
            self.timer_due_in(),
            self.prefix_hint_due_in(env),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    /// Returns what the focused window's delimiter is paired with: its
    /// buffer, its mode and the mode's table, read one lock at a time.
    /// `None` when the buffer has [`SHOW_PAREN_MODE`] off.
    fn paren_table(&self) -> Option<ParenTable> {
        let buffer = self.focused_window_buffer()?;
        let mode = self.with_buffer(&buffer, |buf| {
            buf.minor_mode_enabled(SHOW_PAREN_MODE)
                .then(|| buf.current_mode.clone())
        })??;
        let table = self.syntax_table(&mode);
        Some(ParenTable {
            buffer,
            mode,
            table,
        })
    }

    /// Read buffer data, then Lisp, one lock at a time. Composition only sees
    /// resolved columns and a validated single-cell character.
    fn fill_column_guide(&self, env: &Arc<Env<Self>>) -> Option<crate::ui::FillColumnGuide> {
        use crate::primitives::fill;
        use crate::ui::fill_column::{DEFAULT_CHARACTER, GUIDE_CHARACTER, SHOW_GUIDE};
        if !env.flag(SHOW_GUIDE, true) {
            return None;
        }
        let character = match env.get_variable(GUIDE_CHARACTER) {
            Some(ELispExp::String(text)) => {
                let mut chars = text.chars();
                chars.next().filter(|c| {
                    chars.next().is_none()
                        && !c.is_control()
                        && !c.is_whitespace()
                        && crate::ui::width::char_cells(*c) == 1
                })
            }
            _ => None,
        }
        .unwrap_or(DEFAULT_CHARACTER);
        let key = fill::buffer_key();
        let columns = self
            .buffer_names()
            .into_iter()
            .filter_map(|name| {
                let (mode, own) = self.with_buffer(&name, |buf| {
                    (buf.minor_mode_enabled("auto-fill-mode")
                        || buf.minor_mode_enabled("auto-fill-column"))
                    .then(|| {
                        (
                            buf.current_mode.clone(),
                            buf.data::<ELispExp<B>>(&key).cloned(),
                        )
                    })
                })??;
                let column = fill::column_for(env, &mode, own);
                Some((name, column))
            })
            .collect();
        Some(crate::ui::FillColumnGuide { columns, character })
    }

    /// Returns the matches to draw: those of the search in progress, in the
    /// whole of its buffer, or else those of the replace in progress, in what
    /// is left of its region; `None` when neither has a pattern.
    fn search_marks(&self) -> Option<SearchMarks> {
        self.runtime(|runtime| {
            if let Some(search) = runtime.isearch() {
                return search.pattern.clone().map(|pattern| SearchMarks {
                    buffer: search.buffer.clone(),
                    current_region: search.found.is_some(),
                    pattern,
                    from: 0,
                    to: usize::MAX,
                });
            }
            let replace = runtime.replace().filter(|replace| !replace.done)?;
            Some(SearchMarks {
                buffer: replace.buffer.clone(),
                current_region: false,
                pattern: replace.pattern.clone(),
                from: replace.from,
                to: replace.limit,
            })
        })
    }

    /// Shows MSG in the echo area, and starts its timeout.
    pub fn set_echo_message(&self, msg: &str) {
        *self
            .echo_message
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = EchoMessage::new(msg);
    }

    /// Empties the echo area when its message was written before STARTED,
    /// the instant a command begins: what a command said lasts until the
    /// next one, as in Emacs, and `Zap to char:` goes with the character. A
    /// message a job writes as the command begins is still shown.
    pub(crate) fn clear_echo_message_before(&self, started: Instant) {
        let mut echo = self
            .echo_message
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if echo.written_before(started) {
            *echo = EchoMessage::new("");
        }
    }
}
