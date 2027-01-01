//! Turning pointer events into commands. Where a click landed is worked out
//! here, against the layout and each window's scroll; what it means is a
//! command: the one the keymaps give it, as they do a key, or what the mouse
//! does by itself.
//!
//! Design: `doc/architettura-editor.typ, <mouse>`.

use super::keys::{MouseBinding, command_named_by};
use super::*;
use crate::ui::MenuKind;
use crate::ui::layout::Layout;

/// Returns the command form NAME with the numbers ARGS, built rather than
/// parsed: the numbers have just been worked out, and the parser would only
/// read back the text they were written into.
pub(super) fn mouse_form<B: BufferTrait>(name: &str, args: &[f64]) -> ELispExp<B> {
    let mut items = vec![ELispExp::symbol(name.into())];
    items.extend(args.iter().copied().map(ELispExp::number));
    ELispExp::form(items)
}

/// The commands a drag goes on with when a press is bound to one: they leave
/// point where the button went down, and say that a selection is meant.
const DRAG_FOLLOWS: [&str; 3] = [
    "mouse-set-point",
    "mouse-select-word",
    "mouse-extend-region",
];

/// Returns what KIND does in the text of a window when no keymap binds it, as
/// C-h k says it, or `None` for what does nothing.
fn default_command(kind: MouseKind) -> Option<&'static str> {
    match kind {
        MouseKind::Down(MouseButton::Left) => Some("mouse-set-point"),
        MouseKind::Down(MouseButton::Right) => Some("context-menu-open"),
        _ => None,
    }
}

impl<B: BufferTrait> EditorState<B> {
    /// Returns where in WINDOW's buffer the cell (X, Y) is, clamped to what
    /// the window shows: a drag that leaves the window selects to its edge.
    /// Scrolling after the pointer is [`Self::drag_scroll_tick`]'s.
    fn position_in(
        &self,
        window: WindowId,
        x: isize,
        y: isize,
        env: &Arc<Env<EditorState<B>>>,
    ) -> Option<(usize, usize)> {
        let (line, screen_column) = self.windows(|windows| windows.position_in(window, x, y))?;
        Some((line, self.buffer_column(window, line, screen_column, env)))
    }

    /// Returns the buffer column that SCREEN_COLUMN is on, for LINE in WINDOW.
    ///
    /// The two differ wherever the row shows what the buffer does not hold --
    /// an inlay hint, a preview -- and wherever a column takes more than one
    /// cell, a Tab or a wide character. The compartment that knows the
    /// geometry cannot reach the buffer, and the buffer does not know the
    /// geometry, so the translation is here, which reaches both. One row is
    /// composed, since a click is on one row, with the Tab as wide as the
    /// frame drew it; the windows are let go before the buffer is taken, and
    /// the buffer before the environment is read.
    fn buffer_column(
        &self,
        window: WindowId,
        line: usize,
        screen_column: usize,
        env: &Arc<Env<EditorState<B>>>,
    ) -> usize {
        let Some(name) = self.windows(|windows| windows.buffer_of(window)) else {
            return screen_column;
        };
        let Some(mode) = self.with_buffer(&name, |buf| buf.current_mode.clone()) else {
            return screen_column;
        };
        let tab_width = tab_widths(env, [mode.clone()]).of(&mode);
        self.with_buffer(&name, |buf| {
            // The row as the window drew it: cut where a narrowing starts.
            let shown = crate::ui::Visibility::of(buf);
            // A long line around the cell clicked, as the frame composed it
            // around the view.
            let sideways = crate::ui::layout::Sideways {
                scroll_x: screen_column,
                width: 1,
                point: None,
            };
            let layout = Layout::compose_shown_within(
                &buf.text,
                &buf.virtual_text,
                &shown,
                line,
                1,
                tab_width,
                Some(&sideways),
            );
            layout
                .row(0)
                .filter(|row| row.line == line)
                .map(|row| row.to_buffer(screen_column))
                .unwrap_or(screen_column)
        })
        .unwrap_or(screen_column)
    }

    /// Returns whether (LINE, COLUMN) of WINDOW is inside the selection: the
    /// window has the focus, and its buffer an active region around them.
    pub(super) fn in_active_region(&self, window: WindowId, line: usize, column: usize) -> bool {
        if window != self.get_focused_window_id() {
            return false;
        }
        self.with_current_buffer(|buf| {
            let len = buf.text.len();
            let Some((start, end)) =
                crate::buffer::mark::region_bounds(buf.mark, buf.text.cursor_pos_1d(), len)
            else {
                return false;
            };
            let line = line.min(buf.text.line_count().saturating_sub(1));
            let column = column.min(crate::primitives::movement::line_length(&buf.text, line));
            let at = buf.text.cursor_2d_to_1d(line, column);
            (start..end).contains(&at)
        })
    }

    /// Returns the command the modes of WINDOW's buffer name with PROPERTY,
    /// `double-click-command` or `wheel-command` -- a minor mode's first, the
    /// last turned on before the others, then the major mode's -- or `None`
    /// when none has one.
    fn mode_command(
        &self,
        window: WindowId,
        property: &str,
        env: &Arc<Env<EditorState<B>>>,
    ) -> Option<ELispExp<B>> {
        let name = self.windows(|windows| windows.buffer_of(window))?;
        // The names out of the buffer, and its lock given back, before the
        // environment is read.
        let modes = self.with_buffer(&name, |buf| {
            buf.minor_modes
                .iter()
                .rev()
                .map(|on| on.name.clone())
                .chain(std::iter::once(buf.current_mode.clone()))
                .collect::<Vec<_>>()
        })?;
        modes.iter().find_map(|mode| {
            env.get_property(mode, property)
                .filter(|command| !command.is_nil())
                .and_then(|command| menus::menu_command(&command))
        })
    }

    /// Returns the form that calls what the modes of WINDOW's buffer name for
    /// the wheel with WINDOW and NOTCHES, as `mouse-scroll` is called; `None`
    /// when none names anything.
    fn wheel_form(
        &self,
        window: WindowId,
        notches: f64,
        env: &Arc<Env<EditorState<B>>>,
    ) -> Option<ELispExp<B>> {
        let mut items = match self.mode_command(window, WHEEL_COMMAND, env)? {
            ELispExp::Form(items) => items.to_vec(),
            name => vec![name],
        };
        items.push(ELispExp::number(window.0 as f64));
        items.push(ELispExp::number(notches));
        Some(ELispExp::form(items))
    }

    /// Scrolls a drag that has left its window by one line, and moves the
    /// selection with it; false when there was nothing to do.
    ///
    /// One line a turn, however far outside the pointer is: a selection that
    /// ran faster the further the hand strayed would be hard to stop where it
    /// was meant to, and a turn is short enough for the scroll to look smooth.
    pub fn drag_scroll_tick(&self, env: &Arc<Env<EditorState<B>>>) -> bool {
        let Some(MouseDrag::Text { window, at: (x, y) }) = self.mouse_drag() else {
            return false;
        };
        let Some(step) = self.drag_scroll_step(window, y) else {
            return false;
        };
        if !self.scroll_window_by(window, step) {
            // As far as the buffer goes, and the selection is there already.
            return false;
        }
        let Some((line, column)) = self.position_in(window, x, y, env) else {
            return false;
        };
        self.run_command_form(
            mouse_form(
                "mouse-drag-to",
                &[window.0 as f64, line as f64, column as f64],
            ),
            env,
        );
        true
    }

    /// Takes one more event, at (X, Y), of the drag in progress, and returns
    /// whether it ran a command.
    fn continue_drag(&self, x: isize, y: isize, env: &Arc<Env<EditorState<B>>>) -> bool {
        let form = match self.mouse_drag() {
            Some(MouseDrag::Text { window, .. }) => {
                self.set_mouse_drag(Some(MouseDrag::Text { window, at: (x, y) }));
                // Against the window the drag began in, not the one under the
                // pointer: a selection does not change buffers half-way.
                self.position_in(window, x, y, env).map(|(line, column)| {
                    mouse_form(
                        "mouse-drag-to",
                        &[window.0 as f64, line as f64, column as f64],
                    )
                })
            }
            Some(MouseDrag::Divider {
                path,
                orientation,
                last,
            }) => {
                // How far the pointer has come since the last event, along the
                // axis the boundary moves on. A running position, so that a
                // boundary that could not move as far as the pointer does not
                // lag behind it for the rest of the drag.
                let now = match orientation {
                    Orientation::Horizontal => y,
                    Orientation::Vertical => x,
                };
                self.set_mouse_drag(Some(MouseDrag::Divider {
                    path,
                    orientation,
                    last: now,
                }));
                (now != last).then(|| mouse_form("mouse-resize", &[(now - last) as f64]))
            }
            Some(MouseDrag::Anchor { .. }) | None => None,
        };
        let Some(form) = form else {
            return false;
        };
        self.run_command_form(form, env);
        true
    }

    /// Takes an event of KIND at (X, Y) while a question whose answers are
    /// buttons is up, and returns whether it did anything; `None` when the
    /// event is not the question's.
    ///
    /// A left click on a button answers, as its key does. Every other click is
    /// swallowed: the answer is about the buffer the question was asked in,
    /// and a click behind it would leave that buffer. The wheel goes on
    /// scrolling the windows, to look at what the question is about.
    fn mouse_on_dialog(
        &self,
        kind: MouseKind,
        x: isize,
        y: isize,
        env: &Arc<Env<EditorState<B>>>,
    ) -> Option<bool> {
        let (over, button) = self.modes(|modes| {
            let dialog = modes.dialog()?;
            let drawn = modes.dialog_drawn();
            Some((
                drawn.is_some_and(|drawn| drawn.contains(x, y)),
                drawn
                    .and_then(|drawn| drawn.button_at(x, y))
                    .and_then(|index| dialog.buttons.get(index))
                    .map(|(_, form)| form.clone()),
            ))
        })?;
        match kind {
            MouseKind::ScrollUp | MouseKind::ScrollDown if !over => None,
            MouseKind::Down(MouseButton::Left) => {
                // The second click of a pair answers nothing: one question
                // often follows another, drawn in the same place, and a
                // double click would answer both, the second unread.
                let single = self.register_click(x, y) == ClickCount::Single;
                let Some(form) = button.filter(|_| single) else {
                    return Some(false);
                };
                self.run_command_form(form, env);
                // With no other question in its place, the next click is on
                // what was under this one, and no half of a double click.
                if !self.dialog_is_open() {
                    self.forget_click();
                }
                Some(true)
            }
            _ => Some(false),
        }
    }

    /// The front end has identified a handle. Only the editor moves its window.
    pub fn anchor_drag(&self, event: crate::ui::AnchorDrag, env: &Arc<Env<EditorState<B>>>) -> bool {
        use crate::ui::AnchorPhase::*;
        let crate::ui::AnchorDrag { window, phase, column, row } = event;
        let finished = phase == Start && self.finish_tracking(env);
        self.windows_mut(|w| w.mouse_position = Some((column, row)));
        let rect = self.windows(|w| w.floating().iter()
            .find(|f| f.window.id == window && f.movable).map(|f| f.drawn_rect()));
        if !mouse_mode(env) || self.modes(|m| m.dialog().is_some()) || rect.is_none() {
            if matches!(self.mouse_drag(), Some(MouseDrag::Anchor { .. })) {
                self.take_mouse_drag();
            }
            return false;
        }
        let rect = rect.unwrap();
        self.note_input_activity();
        if phase == Start {
            self.set_mouse_drag(Some(MouseDrag::Anchor {
                window, dx: column.saturating_sub(rect.x), dy: row.saturating_sub(rect.y),
            }));
            return finished;
        }
        let Some(MouseDrag::Anchor { window: id, dx, dy }) = self.mouse_drag() else {
            return false;
        };
        if id != window { return false; }
        if phase == End {
            self.take_mouse_drag();
            return false;
        }
        self.run_command_form(mouse_form("move-floating-window", &[
            id.0 as f64, column.saturating_sub(dx) as f64, row.saturating_sub(dy) as f64,
        ]), env);
        true
    }

    pub(super) fn finish_tracking(&self, env: &Arc<Env<EditorState<B>>>) -> bool {
        let at = self.windows(|w| w.mouse_position);
        at.is_some_and(|at| self.track(at, true, true, env))
    }

    fn track(&self, at: (isize, isize), done: bool, changed: bool,
        env: &Arc<Env<EditorState<B>>>) -> bool
    {
        if !done && !changed { return false; }
        let Some(function) = self.modes_mut(|m| m.mouse_tracker.take()) else {
            return false;
        };
        let args = [
            ELispExp::number(at.0 as f64), ELispExp::number(at.1 as f64), ELispExp::boolean(done),
        ];
        match call_callable(&function, &args, env.clone(), self) {
            Err(why) => self.log_diagnostic(&format!("mouse-track: {why:?}")),
            Ok(_) if !done => self.modes_mut(|m| m.mouse_tracker = Some(function)),
            Ok(_) => (),
        }
        true
    }

    /// Acts on a mouse event from the host, and returns whether it did
    /// anything: a terminal reporting the mouse sends motion by the dozen a
    /// second, and the host redraws only for an event that changed something.
    ///
    /// Where the event landed is worked out here. What it means is a command,
    /// run as a key's is: one undo step, one `post-command-hook`, a name that
    /// `M-x` and the log know. In the text of a window the keymaps are asked
    /// for it first, and what follows is for what they do not bind.
    pub fn handle_mouse_event(&self, event: MouseEvent, env: &Arc<Env<EditorState<B>>>) -> bool {
        self.note_input_activity();
        let at = (event.column as isize, event.row as isize);
        let finished = matches!(event.kind, MouseKind::Down(_)) && self.finish_tracking(env);
        let changed = self.windows_mut(|w| w.mouse_position.replace(at) != Some(at));
        if matches!(event.kind, MouseKind::Up(MouseButton::Left)) && self.finish_tracking(env) {
            return true;
        }
        // Asked here and not only where the terminal turns the mouse on, so
        // that the setting means the same to every host: a GUI that always
        // delivers the mouse obeys it too.
        if !mouse_mode(env) {
            return false;
        }
        if event.kind == MouseKind::Drag(MouseButton::Left)
            && self.track(at, false, changed, env)
        {
            return true;
        }
        self.dispatch_mouse(event, env) || finished
    }

    fn dispatch_mouse(&self, event: MouseEvent, env: &Arc<Env<EditorState<B>>>) -> bool {
        let (x, y) = (event.column as isize, event.row as isize);

        // A drag is answered before what is under the pointer is asked: a drag
        // is about where it began, and a few rows on the pointer is often over
        // another window, or off the frame, where the hit test finds nothing.
        match event.kind {
            MouseKind::Drag(MouseButton::Left) => return self.continue_drag(x, y, env),
            MouseKind::Up(MouseButton::Left) => {
                self.take_mouse_drag();
                return false;
            }
            _ => (),
        }

        if let Some(acted) = self.mouse_on_dialog(event.kind, x, y, env) {
            return acted;
        }

        let Some(hit) = self.hit_test(x, y) else {
            return false;
        };
        // One press or the second of a pair: a terminal reports presses and no
        // more, and only the editor keeps the first. See
        // `Windows::register_click`.
        let double = event.kind == MouseKind::Down(MouseButton::Left)
            && matches!(hit, Hit::Text { .. })
            && self.register_click(x, y) == ClickCount::Double;
        let place = match &hit {
            Hit::Text { window, line, column } => Some((*window, *line, *column)),
            Hit::Floating { window } if matches!(event.kind, MouseKind::Down(_)) =>
                self.windows(|w| w.position_in(*window, x, y))
                    .map(|(line, column)| (*window, line, column)),
            _ => None,
        };
        if let Some((window, line, column)) = place
            && let Some(mut code) = MouseKey::of(event.kind)
        {
            if double {
                code = MouseKey::Double;
            }
            let key = KeyEvent {
                code: KeyCode::Mouse(code),
                modifiers: event.modifiers,
            };
            let click = Click {
                window: window.0,
                line,
                column: self.buffer_column(window, line, column, env),
            };
            match self.mouse_binding(key, click, default_command(event.kind), env) {
                Some(MouseBinding::Run(ast, key)) => {
                    if event.kind == MouseKind::Down(MouseButton::Left)
                        && command_named_by(&ast)
                            .is_some_and(|name| DRAG_FOLLOWS.contains(&name.as_str()))
                    {
                        self.set_mouse_drag(Some(MouseDrag::Text { window, at: (x, y) }));
                    }
                    self.run_mouse_binding(ast, &key, click, env);
                    return true;
                }
                Some(MouseBinding::Taken) => {
                    self.forget_click();
                    return true;
                }
                None => (),
            }
        }
        // Ctrl and the wheel make the text of the buffer under the pointer
        // larger or smaller, as in Emacs, over a terminal or a float as over
        // any other.
        if let (
            MouseKind::ScrollUp | MouseKind::ScrollDown,
            Hit::Text { window, .. } | Hit::Floating { window },
        ) = (event.kind, &hit)
            && event.modifiers.ctrl
        {
            let steps = if event.kind == MouseKind::ScrollUp {
                1.0
            } else {
                -1.0
            };
            self.run_command_form(
                mouse_form("mouse-wheel-text-scale", &[window.0 as f64, steps]),
                env,
            );
            return true;
        }
        // The wheel over a terminal whose program asked for the mouse goes to
        // the program; with Shift it stays the editor's.
        if let (MouseKind::ScrollUp | MouseKind::ScrollDown, Hit::Text { window, .. }) =
            (event.kind, &hit)
            && !event.modifiers.shift
            && self.wheel_to_terminal(*window, x, y, event.kind == MouseKind::ScrollUp)
        {
            return true;
        }
        let form = match (event.kind, hit) {
            (
                MouseKind::Down(MouseButton::Left),
                Hit::Text {
                    window,
                    line,
                    column,
                },
            ) => {
                self.set_mouse_drag(Some(MouseDrag::Text { window, at: (x, y) }));
                let command = if double {
                    // In a list, the entry the first click put point on is
                    // chosen, as Return chooses it; anywhere else, the word
                    // under the pointer is selected.
                    if let Some(command) = self.mode_command(window, DOUBLE_CLICK_COMMAND, env) {
                        self.run_command_form(command, env);
                        return true;
                    }
                    "mouse-select-word"
                } else {
                    "mouse-set-point"
                };
                Some(mouse_form(
                    command,
                    &[
                        window.0 as f64,
                        line as f64,
                        self.buffer_column(window, line, column, env) as f64,
                    ],
                ))
            }
            (
                MouseKind::Down(MouseButton::Right),
                Hit::Text {
                    window,
                    line,
                    column,
                },
            ) => {
                let column = self.buffer_column(window, line, column, env);
                // A right click in the selection keeps it, for the menu's Copy
                // and Cut; anywhere else it is a click, and the menu is about
                // where it landed.
                if !self.in_active_region(window, line, column) {
                    self.run_command_form(
                        mouse_form(
                            "mouse-set-point",
                            &[window.0 as f64, line as f64, column as f64],
                        ),
                        env,
                    );
                }
                self.request_menu(
                    MenuKind::Context,
                    Some((x.max(0) as usize, y.max(0) as usize)),
                    env,
                );
                return true;
            }
            (MouseKind::Down(MouseButton::Left), Hit::Separator { path, orientation }) => {
                self.set_mouse_drag(Some(MouseDrag::Divider {
                    path,
                    orientation,
                    last: x,
                }));
                None
            }
            (MouseKind::Down(MouseButton::Left), Hit::ModeLine { window }) => {
                // A status line divides a stacked pair, and which pair is asked
                // of the tree here, once, not at every event of the drag.
                let divider = self.windows(|windows| windows.root().mode_line_divider(window));
                if let Some(path) = divider {
                    self.set_mouse_drag(Some(MouseDrag::Divider {
                        path,
                        orientation: Orientation::Horizontal,
                        last: y,
                    }));
                }
                None
            }
            (
                kind @ (MouseKind::ScrollUp | MouseKind::ScrollDown),
                hit @ (Hit::Text { window, .. } | Hit::Floating { window }),
            ) => {
                let notches = if kind == MouseKind::ScrollUp {
                    -1.0
                } else {
                    1.0
                };
                // A buffer that shows a part of a longer list, as a picker's
                // does, has nothing for the window to scroll: its mode says
                // what the wheel does. A float whose mode does not is left
                // alone.
                self.wheel_form(window, notches, env).or_else(|| {
                    matches!(hit, Hit::Text { .. })
                        .then(|| mouse_form("mouse-scroll", &[window.0 as f64, notches]))
                })
            }
            // Everything else is swallowed on purpose: every click on a float,
            // the wheel on one whose mode has no use for it, a right click off
            // the text, and the middle button.
            _ => None,
        };
        let Some(form) = form else {
            return false;
        };
        self.run_command_form(form, env);
        true
    }
}
