//! The terminal front end: its event loop, which draws a frame when something
//! changed and waits for the terminal, the background work or the time the
//! editor names, whichever comes first.
//!
//! Design: `doc/architettura-editor.typ, <ciclo-tui>`.
pub(crate) mod colour;
pub(crate) mod input;
pub(crate) mod menu;
pub(crate) mod render;
pub(crate) mod tab_bar;

use colour::ColorDepth;
use input::{translate_key, translate_mouse};
use menu::{OpenMenus, Outcome, bar_label_at};
use render::{Bars, Screen, render_frame};
use tab_bar::action_at;

use crossterm::event::{
    DisableBracketedPaste, DisableFocusChange, DisableMouseCapture, EnableBracketedPaste,
    EnableFocusChange, EnableMouseCapture, Event, KeyEventKind, MouseButton as CrossMouseButton,
    MouseEventKind as CrossMouseKind, read,
};
use crossterm::{cursor, execute, terminal};
use rsedit_core::{
    Backend, FrameSnapshot, FrontEnd, KeyCode, KeyEvent, MenuKind, MenuRequest, QuitHandle,
};
use std::{
    io::stdout,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    time::{Duration, Instant},
};

/// What wakes the event loop.
enum Wakeup {
    /// An event read from the terminal, or the error reading ended with.
    Terminal(std::io::Result<Event>),
    /// A job in the background changed something: the editor is asked again
    /// how long to wait.
    Background,
}

/// The terminal as a front end: a grid of cells and nothing more, of the
/// terminal's size less the bars' rows, and the channel its loop waits on.
struct TerminalFront {
    size: (usize, usize),
    wakeups: Sender<Wakeup>,
}

impl FrontEnd for TerminalFront {
    fn first_size(&self) -> (usize, usize) {
        self.size
    }

    fn waker(&self) -> Box<dyn Fn() + Send + Sync + 'static> {
        let wakeups = self.wakeups.clone();
        Box::new(move || {
            // Only a message: the loop composes the frame.
            let _ = wakeups.send(Wakeup::Background);
        })
    }
}

/// Starts the thread that reads the terminal and sends what it reads to
/// SINK, so that the loop waits on one channel for the terminal and the
/// background work. The only reader of crossterm's events; never joined, it
/// ends at its first error or its first event after the loop has gone.
///
/// A C-g is asked of QUIT first, here, while the loop may be running a
/// command: if one runs, it stops, and the key is spent on it.
fn read_terminal(sink: Sender<Wakeup>, quit: Option<QuitHandle>) -> std::io::Result<()> {
    std::thread::Builder::new()
        .name("terminal input".into())
        .spawn(move || {
            loop {
                let event = read();
                let failed = event.is_err();
                if let (Ok(Event::Key(key)), Some(quit)) = (&event, &quit)
                    && key.kind == KeyEventKind::Press
                    && translate_key(*key).is_some_and(|key| key.is_quit())
                    && quit.quit()
                {
                    continue;
                }
                if sink.send(Wakeup::Terminal(event)).is_err() || failed {
                    break;
                }
            }
        })
        .map(drop)
}

/// How old the screen gets while events keep coming.
pub(crate) const OLDEST_SCREEN: Duration = Duration::from_millis(33);

/// Returns what already waits in INBOX, to be handled before a frame is drawn,
/// so that keys that come together are drawn once: nothing, and the frame is
/// drawn, once the screen is [`OLDEST_SCREEN`] old, which AGE says.
pub(crate) fn already_waiting<T>(inbox: &Receiver<T>, age: Duration) -> Option<T> {
    if age >= OLDEST_SCREEN {
        return None;
    }
    inbox.try_recv().ok()
}

/// Whether the terminal is the editor's: in raw mode, with bracketed paste
/// and maybe the mouse, and not yet given back.
static TERMINAL_TAKEN: AtomicBool = AtomicBool::new(false);

/// Whether something else wrote on the terminal, a panic's message on another
/// thread: the next frame is drawn whole.
static SCREEN_SPOILED: AtomicBool = AtomicBool::new(false);

/// Gives the terminal back as the shell expects it, once: the mouse and
/// bracketed paste off, the cursor shown in its own shape, the main screen
/// back with what was on it before the editor started, raw mode left. Every
/// step is tried whatever the one before did, since there is nobody left to
/// tell of a failure.
fn restore_terminal() {
    if !TERMINAL_TAKEN.swap(false, Ordering::SeqCst) {
        return;
    }
    let _ = execute!(
        stdout(),
        DisableMouseCapture,
        DisableBracketedPaste,
        DisableFocusChange,
        cursor::SetCursorStyle::DefaultUserShape,
        cursor::Show,
        terminal::LeaveAlternateScreen
    );
    let _ = terminal::disable_raw_mode();
}

/// The terminal while the editor has it: given back when this is dropped,
/// however `tui_main` is left -- a quit, a `?` on an I/O error, or a panic
/// unwinding through it.
struct TakenTerminal;

impl TakenTerminal {
    /// Puts the terminal in raw mode, on its alternate screen, with bracketed
    /// paste: a paste arrives as one event, not as keystrokes, one step of
    /// undo, and the way the system clipboard comes in.
    ///
    /// The alternate screen, as every full-screen program uses: what the
    /// terminal showed before -- the output of the last command -- is there
    /// again when the editor exits, where drawing on the main screen and
    /// clearing it at the end lost it.
    fn take() -> std::io::Result<Self> {
        terminal::enable_raw_mode()?;
        TERMINAL_TAKEN.store(true, Ordering::SeqCst);
        // From here on the terminal is given back however this is left.
        let taken = TakenTerminal;
        execute!(
            stdout(),
            terminal::EnterAlternateScreen,
            EnableBracketedPaste,
            // A terminal that does not report the focus ignores the request.
            EnableFocusChange
        )?;
        Ok(taken)
    }
}

impl Drop for TakenTerminal {
    fn drop(&mut self) {
        restore_terminal();
    }
}

/// Makes a panic on this thread, the one that draws, give the terminal back
/// before its message is printed: the guard's drop comes only as the panic
/// unwinds, after the message, which raw mode would print in steps across
/// the screen. A panic on another thread leaves the terminal alone: the
/// background work catches its own, and the editor goes on.
fn give_back_terminal_on_panic() {
    let drawing_thread = std::thread::current().id();
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if std::thread::current().id() == drawing_thread {
            restore_terminal();
        } else {
            SCREEN_SPOILED.store(true, Ordering::SeqCst);
        }
        previous(info);
    }));
}

/// Returns the rows the bars take above the windows: the menu bar's while
/// `menu-bar-mode` is on, and the tab bar's while it is shown.
fn bar_rows(editor: &impl Backend) -> Bars {
    Bars {
        menu: editor.menu_bar_mode(),
        tabs: editor.tab_bar_shown(),
    }
}

/// Returns the menus REQUEST asks for, opened on a screen SCREEN cells large
/// whose frame, FRAME, starts at row TOP: a context menu where the request
/// says, or else at the cursor, and the bar's menus under the bar.
pub(crate) fn open_requested(
    request: MenuRequest,
    frame: &FrameSnapshot,
    top: u16,
    screen: (usize, usize),
) -> OpenMenus {
    match request.kind {
        MenuKind::Bar { open } => OpenMenus::bar(request.menu, open, screen, true),
        MenuKind::Context => {
            let keyboard = request.at.is_none();
            let (x, y) = request.at.unwrap_or_else(|| {
                frame
                    .focused_view()
                    .and_then(|view| {
                        let (cx, cy) = view.cursor_rel_pos?;
                        let x = view.rect.x + cx as isize;
                        let y = view.rect.y + cy as isize + 1;
                        Some((x.max(0) as usize, y.max(0) as usize))
                    })
                    .unwrap_or((0, 0))
            });
            OpenMenus::context(request.menu, (x, y + top as usize), screen, keyboard)
        }
    }
}

/// Runs EDITOR in the terminal until it quits, or until the session it is
/// ends: raw mode, the alternate screen, bracketed paste, the mouse while
/// `mouse-mode` asks for it, and the loop.
pub fn tui_main(editor: &impl Backend) -> Result<(), Box<dyn std::error::Error>> {
    give_back_terminal_on_panic();
    let _terminal = TakenTerminal::take()?;

    // Asked once: the terminal does not change while it runs.
    let depth = ColorDepth::detect();
    // The rows above the frame that are the bars', which `menu-bar-mode` and
    // `tab-bar-show` decide at every turn of the loop.
    let mut bars = bar_rows(editor);
    let mut top = bars.rows();
    // What the loop waits for: the terminal's events, and the editor's word
    // that a job changed something.
    let (wakeups, inbox) = mpsc::channel();
    // The editor started on the terminal, whose size less the bars' rows is
    // the frame's first.
    let front = {
        let (cols, rows) = terminal::size()?;
        TerminalFront {
            size: (cols as usize, rows.saturating_sub(top) as usize),
            wakeups: wakeups.clone(),
        }
    };
    front.start(editor);
    // The menus open over the frame, which take the keys and the mouse while
    // they are.
    let mut menus: Option<OpenMenus> = None;

    // Whether the terminal reports the mouse: it follows `mouse-mode` at every
    // turn of the loop.
    let mut capturing = false;

    read_terminal(wakeups, editor.quit_handle())?;

    // Whether something happened that the screen may not show: an event that
    // changed nothing, as most mouse motion, composes no frame.
    let mut dirty = true;
    // Whether the next frame is drawn even if it is the one on screen: after
    // anything the user did, since the menus are not in it. Only the rows
    // that differ from the screen's are written. One composed because time
    // passed is drawn only if it differs.
    let mut forced = true;
    // Whether the frame is still to be drawn, and when the last one was. One
    // is composed after every event, since composing it is what scrolls a
    // window after point, and drawn once no other event waits.
    let mut owed = false;
    let mut drawn = Instant::now();
    // What the terminal shows, row by row; `None` when it is not known -- at
    // the start, after a resize, after something else wrote on it -- and the
    // next frame is drawn whole.
    let mut on_screen: Option<Screen> = None;
    let (cols, rows) = terminal::size()?;
    let mut anchors = crate::anchor::Anchors::default();
    let mut frame = editor.snapshot(cols as usize, rows.saturating_sub(top) as usize);

    while editor.is_running() {
        // A bar given its row, or the row given back, as the frame's size.
        let wanted_bars = bar_rows(editor);
        if wanted_bars != bars {
            bars = wanted_bars;
            top = bars.rows();
            let (cols, rows) = terminal::size()?;
            editor.resize(cols as usize, rows.saturating_sub(top) as usize);
            on_screen = None;
            dirty = true;
            forced = true;
        }
        if SCREEN_SPOILED.swap(false, Ordering::SeqCst) {
            on_screen = None;
            dirty = true;
            forced = true;
        }
        // Before the frame, so that the capture is on for the next click.
        let wanted = editor.mouse_mode();
        if wanted != capturing {
            if wanted {
                execute!(stdout(), EnableMouseCapture)?;
            } else {
                execute!(stdout(), DisableMouseCapture)?;
            }
            capturing = wanted;
        }
        if dirty {
            let (cols, rows) = terminal::size()?;
            // The capture holds locks and does no I/O; the drawing, the other
            // way round.
            let next = editor.snapshot(cols as usize, rows.saturating_sub(top) as usize);
            front.carry_out(&next);
            if let Some(request) = next.menu.clone() {
                menus = Some(open_requested(
                    request,
                    &next,
                    top,
                    (cols as usize, rows as usize),
                ));
                forced = true;
            }
            owed |= forced || next != frame || next.clipboard.is_some();
            frame = next;
            dirty = false;
            forced = false;
        }
        // A frame with text for the clipboard is drawn: the only way out for
        // the text the capture took.
        let waiting = if owed && frame.clipboard.is_none() {
            already_waiting(&inbox, drawn.elapsed())
        } else {
            None
        };
        if owed && waiting.is_none() {
            on_screen = Some(render_frame(
                &frame,
                depth,
                bars,
                menus.as_ref(),
                on_screen.as_ref(),
            )?);
            owed = false;
            drawn = Instant::now();
        }

        let wakeup = if let Some(wakeup) = waiting {
            wakeup
        } else {
            // The editor says how long to wait at most -- a message expiring,
            // colour arriving, a selection dragged past a window's edge -- and
            // `None` for as long as anything takes.
            let wake = [editor.next_redraw_in(&frame), editor.drag_scroll_in()]
                .into_iter()
                .flatten()
                .min();
            match wake {
                Some(remaining) => match inbox.recv_timeout(remaining) {
                    Ok(wakeup) => wakeup,
                    // The time is up: what the editor waited for is due.
                    Err(RecvTimeoutError::Timeout) => {
                        editor.tick();
                        dirty = true;
                        continue;
                    }
                    Err(RecvTimeoutError::Disconnected) => break,
                },
                // The editor holds a sender, so this only ends with it.
                None => match inbox.recv() {
                    Ok(wakeup) => wakeup,
                    Err(_) => break,
                },
            }
        };

        let event = match wakeup {
            // Back to the top, where the editor says how long to wait.
            Wakeup::Background => continue,
            Wakeup::Terminal(event) => event?,
        };
        let screen = {
            let (cols, rows) = terminal::size()?;
            (cols as usize, rows as usize)
        };
        match event {
            Event::Key(key_event) => match translate_key(key_event) {
                Some(event) => {
                    if key_event.kind == KeyEventKind::Press {
                        match menus.as_mut().map(|open| open.key(&event, screen)) {
                            Some(outcome) => {
                                editor.note_input_activity();
                                if outcome != Outcome::Stay {
                                    menus = None;
                                }
                                if let Outcome::Run(id) = outcome {
                                    editor.run_menu_item(id);
                                }
                            }
                            None => editor.handle_key_event(event),
                        }
                        dirty = true;
                        forced = true;
                    }
                }
                None => editor.log_diagnostic(&format!(
                    "[INFO] no translation for the key {:?}",
                    key_event.code
                )),
            },

            Event::Resize(width, height) => {
                // The boxes were placed for the old size.
                menus = None;
                editor.resize(width as usize, height.saturating_sub(top) as usize);
                on_screen = None;
                dirty = true;
                forced = true;
            }

            Event::Paste(text) => {
                editor.handle_paste(text);
                dirty = true;
                forced = true;
            }

            Event::FocusGained | Event::FocusLost => {
                editor.focus_changed(matches!(event, Event::FocusGained));
                dirty = true;
            }

            Event::Mouse(mouse_event) => {
                let (x, y) = (mouse_event.column as usize, mouse_event.row as usize);
                use rsedit_core::AnchorPhase::*;
                let phase = match mouse_event.kind {
                    CrossMouseKind::Down(CrossMouseButton::Left) => Some(Start),
                    CrossMouseKind::Drag(CrossMouseButton::Left) => Some(Move),
                    CrossMouseKind::Up(CrossMouseButton::Left) => Some(End),
                    _ => None,
                };
                if phase == Some(Start) {
                    anchors.update(&frame.views);
                }
                if let Some(event) = phase.and_then(|phase| anchors.event(
                    phase, x as isize, y as isize - top as isize,
                    menus.is_none() && mouse_event.row >= top && editor.mouse_mode(),
                )) {
                    dirty |= editor.anchor_drag(event);
                    forced |= dirty;
                    continue;
                }
                // A text press may have installed a Lisp tracker. Its release
                // must reach the editor even over a bar.
                if menus.is_none() && mouse_event.row < top && matches!(phase, Some(Move | End)) {
                    let mut moved = mouse_event;
                    moved.row = 0;
                    if let Some(event) = translate_mouse(moved) {
                        dirty |= editor.handle_mouse_event(event);
                    }
                    continue;
                }
                if let Some(open) = menus.as_mut() {
                    // The menus have the mouse while they are open: a press
                    // chooses or closes, a move selects what it is over.
                    let outcome = match mouse_event.kind {
                        CrossMouseKind::Down(CrossMouseButton::Left) => open.click(x, y, screen),
                        CrossMouseKind::Down(_) => Outcome::Close,
                        CrossMouseKind::ScrollUp => open.key(&KeyEvent::new(KeyCode::Up), screen),
                        CrossMouseKind::ScrollDown => open.key(&KeyEvent::new(KeyCode::Down), screen),
                        CrossMouseKind::Moved | CrossMouseKind::Drag(_) => {
                            open.hover(x, y);
                            Outcome::Stay
                        }
                        _ => continue,
                    };
                    editor.note_input_activity();
                    if outcome != Outcome::Stay {
                        menus = None;
                    }
                    if let Outcome::Run(id) = outcome {
                        editor.run_menu_item(id);
                    }
                    dirty = true;
                    forced = true;
                } else if bars.tab_row().is_some_and(|row| y == row as usize) {
                    // The tab bar's row: what the mouse asks of the tabs.
                    if let Some(action) = frame.tab_bar.as_ref().and_then(|bar| {
                        action_at(bar, frame.width, &frame.theme, mouse_event.kind, x)
                    }) {
                        editor.tab_bar_action(action);
                        dirty = true;
                        forced = true;
                    }
                } else if bars.menu && y == 0 {
                    // The menu bar's row: a press on a label opens its menu.
                    if mouse_event.kind == CrossMouseKind::Down(CrossMouseButton::Left)
                        && let Some(index) = bar_label_at(&frame.menu_bar, x)
                    {
                        editor.note_input_activity();
                        let open = OpenMenus::bar(editor.menu_bar(), index, screen, false);
                        match open.bar_action() {
                            // A label that is an action of its own runs it.
                            Some(id) => {
                                editor.run_menu_item(id);
                            }
                            None => menus = Some(open),
                        }
                        dirty = true;
                        forced = true;
                    }
                } else {
                    // The frame's cells start below the bar.
                    let mut moved = mouse_event;
                    moved.row = moved.row.saturating_sub(top);
                    // A frame only for a mouse event the editor acted on.
                    if let Some(event) = translate_mouse(moved)
                        && editor.handle_mouse_event(event)
                    {
                        dirty = true;
                        forced = true;
                    }
                }
            }
        }
    }

    // The terminal is given back as `_terminal` goes.
    Ok(())
}
