//! The window's application: egui's events turned into the editor's keys,
//! clicks and pastes, and a frame drawn at every update, with the editor
//! saying how soon the next one is due.
//!
//! Design: `doc/architettura-editor.typ, <gui>`.
use super::Core;
use super::fonts::{MainFont, TextFont, fallback_fonts, find, font_definitions};
use super::keys::{character, character_shortcut, is_modifier, mods, special_key};
use super::menus::{PopupMenu, beside_in_bar, entries};
use super::paint::{Grid, cell_size, colors, from_a_pixel, paint_view, row, smoothing};
use super::tabs::show_tab_bar;
use eframe::egui::containers::menu::menu_style;
use eframe::egui::{self, FontData, Rect, Stroke, Vec2};
use rsedit_core::{
    Backend, Capabilities, Face, FrameSnapshot, FrontEnd, MAX_FONT_SIZE, MIN_FONT_SIZE, Menu,
    MenuItem, MenuItemId, MenuKind, MenuRequest, MouseButton, MouseKind, TabBar, Theme, WindowFont,
    is_menu_separator,
};
use std::path::PathBuf;
use std::sync::Arc;

/// The frame's size before the window has measured its grid: what the editor
/// composes for until the first update resizes it.
const FIRST_SIZE: (usize, usize) = (100, 32);

/// The window as a front end, with the context that wakes it.
pub(super) struct WindowFront {
    pub(super) ctx: egui::Context,
}

impl FrontEnd for WindowFront {
    /// Text in cells of any size: a buffer's text scale, `C-x C-+`, is drawn
    /// with a font as much larger. And a window of its own to maximize
    /// and to fill the screen with.
    fn capabilities(&self) -> Capabilities {
        Capabilities::default()
            .with_scaled_text(true)
            .with_maximize(true)
            .with_fullscreen(true)
    }

    fn first_size(&self) -> (usize, usize) {
        FIRST_SIZE
    }

    /// What a job changes wakes the window, as it wakes the terminal's loop:
    /// the update that follows asks the editor what is due, and a still
    /// window is not updated at all.
    fn waker(&self) -> Box<dyn Fn() + Send + Sync + 'static> {
        let ctx = self.ctx.clone();
        Box::new(move || ctx.request_repaint())
    }

    /// As the window's own button does, from what the system last said of the
    /// window: one maximized by hand is given back its size.
    fn toggle_maximized(&self) {
        let maximized = self.ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        self.ctx
            .send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
    }

    /// From what the system last said of the window, as above.
    fn toggle_fullscreen(&self) {
        let fullscreen = self.ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
        self.ctx
            .send_viewport_cmd(egui::ViewportCommand::Fullscreen(!fullscreen));
    }
}

/// The editor in a window: what the window remembers between two updates.
pub(super) struct EditorApp<K: Backend> {
    pub(super) core: K,
    /// The size of the monospace font: `gui-font-size`, and from there what
    /// the − and + buttons of the menu bar make of it: the whole window's.
    /// Ctrl with the wheel scales the text of one buffer, which is the
    /// editor's to do.
    pub(super) font_size: f32,
    /// The font the settings asked for, as this window last followed them.
    pub(super) font: WindowFont,
    /// Whether `--font` gave the font, which `gui-font-family` then leaves.
    pub(super) font_given: bool,
    /// The fonts for what the window's own has no glyph for.
    pub(super) fallbacks: Vec<Arc<FontData>>,
    /// The frame's size in cells, as the editor was last told.
    pub(super) size: (usize, usize),
    /// What an input method is composing, drawn at the cursor until it is
    /// committed.
    pub(super) preedit: String,
    /// Whether the left button went down in the editor and is still down.
    pub(super) anchors: crate::anchor::Anchors,
    pub(super) dragging: bool,
    /// The wheel's motion, in lines, not yet turned into a scroll.
    pub(super) wheel: f32,
    /// Whether the editor is part-way through a key sequence, which disables
    /// the menu bar.
    pub(super) pending: bool,
    /// Whether this press of Ctrl-V arrived as a paste: if not, the release
    /// stands for it.
    pub(super) clipboard_v_seen: bool,
    /// The frame whose input was read, so that an update is not read twice.
    pub(super) last_input_frame: Option<u64>,
    /// The labels of the menu bar, as the last frame named them, a separator
    /// between two groups of menus among them: empty while `menu-bar-mode` is
    /// off.
    pub(super) bar_labels: Vec<String>,
    /// The menu bar resolved when one of its menus opened, kept while one is
    /// open: what the editor answers holds for as long as the menu is seen.
    pub(super) bar_menu: Option<Menu>,
    /// Where each label of the bar was drawn, a separator's included, for a
    /// menu of the bar the keys open.
    pub(super) bar_rects: Vec<Rect>,
    /// A menu the editor asked for, open as a popup.
    pub(super) popup: Option<PopupMenu>,
    /// How many popups have been opened, which names the next.
    pub(super) popups: u64,
    /// Where the right button went down in the grid, while it is down: the
    /// context menu opens there on its release.
    pub(super) right_press: Option<egui::Pos2>,
    /// The tab bar as the last frame told it, with the theme it is drawn in:
    /// `None` while it is not shown.
    pub(super) tab_bar: Option<(TabBar, Arc<Theme>)>,
    /// The wheel's motion over the tab bar, in lines, not yet turned into a
    /// move to the tab beside.
    pub(super) tab_wheel: f32,
}

/// Readies egui's context for the editor: the window dark, and Ctrl, Cmd on
/// a Mac, with +, =, - and 0 left to the keymaps, where C-x C-+ and the keys
/// after it scale a buffer's text, rather than taken by egui at the end of
/// the frame to zoom the whole window as well. The window's size is the menu
/// bar's - and + buttons'.
pub(super) fn set_up_context(ctx: &egui::Context) {
    ctx.set_visuals(egui::Visuals::dark());
    ctx.options_mut(|options| options.zoom_with_keyboard = false);
}

impl<K: Backend> EditorApp<K> {
    /// Returns the application for CORE, its window dark and drawn with FONT
    /// when one is given, or with the font `gui-font-family` names, then with
    /// FALLBACK_FONTS_GIVEN where it has no glyph.
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        core: K,
        font: Option<PathBuf>,
        fallback_fonts_given: Vec<PathBuf>,
    ) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        set_up_context(&cc.egui_ctx);
        WindowFront {
            ctx: cc.egui_ctx.clone(),
        }
        .start(&core);
        let main = font.map(std::fs::read).transpose()?;
        let font_given = main.is_some();
        let fallbacks = fallback_fonts(&fallback_fonts_given)?;
        cc.egui_ctx
            .set_fonts(font_definitions(main.map(MainFont::from_file), &fallbacks));
        let mut app = Self {
            core,
            font_size: WindowFont::default().size,
            font: WindowFont::default(),
            font_given,
            fallbacks,
            size: (0, 0),
            preedit: String::new(),
            anchors: Default::default(),
            dragging: false,
            wheel: 0.,
            pending: false,
            clipboard_v_seen: false,
            last_input_frame: None,
            bar_labels: Vec::new(),
            bar_menu: None,
            bar_rects: Vec::new(),
            popup: None,
            popups: 0,
            right_press: None,
            tab_bar: None,
            tab_wheel: 0.,
        };
        // What init.lisp asked for, from the first frame.
        app.follow_font(&cc.egui_ctx);
        Ok(app)
    }

    /// Draws, from the next frame of CTX on, with the font the settings ask
    /// for, when they have changed since this window followed them last. A
    /// family there is none of leaves the font as it is, and says so.
    pub(super) fn follow_font(&mut self, ctx: &egui::Context) {
        let font = self.core.window_font();
        if font == self.font {
            return;
        }
        if font.size != self.font.size {
            self.font_size = font.size;
        }
        if font.families != self.font.families && !self.font_given {
            let main = find(&font.families);
            if main.is_none() && !font.families.is_empty() {
                self.core.set_echo_message(&format!(
                    "No font to draw with is called {}: see font-family-list",
                    font.families.join(", ")
                ));
            } else {
                ctx.set_fonts(font_definitions(main, &self.fallbacks));
            }
        }
        self.font = font;
        ctx.request_repaint();
    }

    /// Opens the menu REQUEST asks for as a popup: a context menu at its
    /// cell of GRID, or at point when it names none; a menu of the bar under
    /// its label, or at the top of AREA while the bar is hidden.
    pub(super) fn open_requested(
        &mut self,
        request: MenuRequest,
        grid: Grid,
        area: Rect,
        cursor: Option<Rect>,
    ) {
        let (menu, beside, bar) = match request.kind {
            MenuKind::Context => {
                let beside = match request.at {
                    Some((x, y)) => grid.rect(x as isize, y as isize, 1, 1),
                    None => cursor.unwrap_or(Rect::from_min_size(area.min, grid.cell)),
                };
                (request.menu, beside, None)
            }
            MenuKind::Bar { open } => {
                let beside = self
                    .bar_rects
                    .get(open)
                    .copied()
                    .unwrap_or(Rect::from_min_size(area.min, Vec2::ZERO));
                let bar = Some((request.menu.clone(), open));
                match request.menu.items.into_iter().nth(open) {
                    Some(MenuItem::Submenu { menu, .. }) => (menu, beside, bar),
                    Some(action @ MenuItem::Action { .. }) => (
                        Menu {
                            items: vec![action],
                        },
                        beside,
                        bar,
                    ),
                    _ => return,
                }
            }
        };
        self.popups += 1;
        self.popup = Some(PopupMenu {
            menu,
            beside,
            serial: self.popups,
            open: true,
            bar,
        });
    }

    /// Takes from SNAPSHOT, a frame of GRID in AREA, what it says of the
    /// menus: the labels of the bar, and a menu to open.
    pub(super) fn take_menus(&mut self, snapshot: &FrameSnapshot, grid: Grid, area: Rect) {
        self.anchors.update(&snapshot.views);
        self.bar_labels.clone_from(&snapshot.menu_bar);
        if let Some(request) = snapshot.menu.clone() {
            let cursor = snapshot.focused_view().and_then(|view| {
                let (x, y) = view.cursor_rel_pos?;
                Some(grid.rect(view.rect.x + x as isize, view.rect.y + y as isize, 1, 1))
            });
            self.open_requested(request, grid, area, cursor);
        }
    }

    /// Shows the popup in CTX, while it is open, and runs what is chosen in
    /// it.
    pub(super) fn show_popup(&mut self, ctx: &egui::Context) {
        let Some(popup) = self.popup.as_mut() else {
            return;
        };
        let chosen = popup.show(ctx);
        if !popup.open {
            self.popup = None;
        } else if let Some((_, open)) = popup.bar
            && let Some(label) = self.bar_rects.get(open)
        {
            // Under the label of the menu it shows, which the arrows change.
            popup.beside = *label;
        }
        if let Some(id) = chosen {
            self.core.run_menu_item(id);
        }
    }

    /// Makes the text STEPS sizes larger, or smaller for a negative STEPS,
    /// within what can be read.
    pub(super) fn zoom(&mut self, steps: f32) {
        self.font_size = (self.font_size + steps).clamp(MIN_FONT_SIZE, MAX_FONT_SIZE);
    }

    /// Draws the menu bar in UI, its menus resolved when one opens and
    /// greyed out unless ENABLED, a separator as egui's rule between two
    /// groups of menus, with the − and + buttons at its right end; the left
    /// and right arrows close the menu open and open the one beside it;
    /// returns the action chosen in it, if any, and by how many sizes the
    /// buttons asked for the text to change.
    pub(super) fn menu_bar(
        &mut self,
        ui: &mut egui::Ui,
        enabled: bool,
    ) -> (Option<MenuItemId>, f32) {
        let mut chosen = None;
        let mut zoom = 0.;
        let mut any_open = false;
        let mut rects = Vec::with_capacity(self.bar_labels.len());
        let mut popups = Vec::with_capacity(self.bar_labels.len());
        let mut step = None;
        // With a menu open, the one whose label the pointer comes to takes its
        // place. egui's own do so wherever the pointer already is, and bring
        // back the one the arrows leave. Where the pointer comes from:
        let from = self
            .bar_menu
            .as_ref()
            .and_then(|_| ui.input(|i| Some(i.pointer.hover_pos()? - i.pointer.delta())));
        let core = &self.core;
        let cache = &mut self.bar_menu;
        let labels = &self.bar_labels;
        egui::MenuBar::new().ui(ui, |ui| {
            ui.add_enabled_ui(enabled, |ui| {
                for (index, label) in labels.iter().enumerate() {
                    if is_menu_separator(label) {
                        rects.push(ui.separator().rect);
                        popups.push(None);
                        continue;
                    }
                    let response = ui.button(label.as_str());
                    let mut popup = egui::Popup::menu(&response).style(menu_style);
                    if response.hovered()
                        && !response.clicked()
                        && from.is_some_and(|from| !response.rect.contains(from))
                    {
                        popup = popup.open_memory(Some(egui::SetOpenCommand::Bool(true)));
                    }
                    popup.show(|ui| {
                        any_open = true;
                        let bar = cache.get_or_insert_with(|| core.menu_bar());
                        let moved = match bar.items.get(index) {
                            Some(MenuItem::Submenu { menu, .. }) => entries(ui, menu, &mut chosen),
                            Some(action @ MenuItem::Action { .. }) => entries(
                                ui,
                                &Menu {
                                    items: vec![action.clone()],
                                },
                                &mut chosen,
                            ),
                            _ => 0,
                        };
                        if moved != 0 {
                            step = Some((index, moved));
                        }
                    });
                    rects.push(response.rect);
                    popups.push(Some(egui::Popup::default_response_id(&response)));
                }
                if let Some((open, moved)) = step {
                    // egui keeps one popup open: opening this one closes the other.
                    let next = beside_in_bar(popups.len(), open, moved, |at| popups[at].is_none());
                    if let Some(id) = popups[next] {
                        egui::Popup::open_id(ui.ctx(), id);
                    }
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("+").clicked() {
                    zoom += 1.;
                }
                if ui.small_button("−").clicked() {
                    zoom -= 1.;
                }
            });
        });
        if !any_open {
            // Resolved again when a menu opens next: what it holds may have
            // changed since.
            self.bar_menu = None;
        }
        self.bar_rects = rects;
        (chosen, zoom)
    }

    /// Hands the editor this update's events from CTX: keys and text, the
    /// clipboard keys egui takes for itself, the input method, the mouse in
    /// AREA, laid out as GRID, and the files dropped on the window.
    pub(super) fn input(&mut self, ctx: &egui::Context, area: Rect, grid: Grid) {
        let (events, modifiers, pointer) =
            ctx.input(|i| (i.events.clone(), i.modifiers, i.pointer.hover_pos()));
        let mut suppress_text: Option<char> = None;
        let mut text_modifiers = modifiers;
        let mut clipboard_keys = Vec::new();
        for event in &events {
            match event {
                egui::Event::Copy => clipboard_keys.push(egui::Key::C),
                egui::Event::Cut => clipboard_keys.push(egui::Key::X),
                egui::Event::Paste(_) => clipboard_keys.push(egui::Key::V),
                _ => (),
            }
        }
        for (at, event) in events.iter().enumerate() {
            if !self.core.is_running() {
                break;
            }
            use rsedit_core::AnchorPhase::*;
            let motion = match event {
                egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, .. } =>
                    Some((if *pressed { Start } else { End }, *pos)),
                egui::Event::PointerMoved(pos) => Some((Move, *pos)),
                egui::Event::WindowFocused(false) => Some((End, area.min)),
                _ => None,
            };
            if let Some((phase, pos)) = motion {
                let offset = (pos - grid.origin) / grid.cell;
                let available = phase == Start && area.contains(pos)
                    && self.popup.is_none() && self.bar_menu.is_none() && self.core.mouse_mode();
                if let Some(drag) = self.anchors.event(phase, offset.x.floor() as isize,
                    offset.y.floor() as isize, available)
                {
                    self.dragging = false;
                    self.core.anchor_drag(drag);
                    continue;
                }
            }
            // An open menu has the keyboard and the buttons: egui closes it on
            // Escape or a click elsewhere, and neither reaches the buffer
            // under it.
            if (self.popup.is_some() || self.bar_menu.is_some())
                && matches!(
                    event,
                    egui::Event::Key { .. }
                        | egui::Event::Text(_)
                        | egui::Event::Paste(_)
                        | egui::Event::Copy
                        | egui::Event::Cut
                        | egui::Event::PointerButton { .. }
                )
            {
                continue;
            }
            match event {
                // A modifier pressed by itself, which every event after it
                // tells of: no key of the editor's.
                egui::Event::Key { key, .. } if is_modifier(*key) => (),
                egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } => {
                    suppress_text = None;
                    text_modifiers = *modifiers;
                    if clipboard_keys.contains(key) && modifiers.command {
                        continue;
                    }
                    if modifiers.mac_cmd {
                        match key {
                            egui::Key::O => self.core.command("find-file"),
                            egui::Key::S if modifiers.shift => self.core.command("write-file"),
                            egui::Key::S => self.core.command("save-buffer"),
                            egui::Key::Q => self.core.request_quit(),
                            egui::Key::A => self.core.command("mark-whole-buffer"),
                            egui::Key::Z if modifiers.shift => self.core.command("redo"),
                            egui::Key::Z => self.core.command("undo"),
                            _ => (),
                        }
                    } else if let Some(code) = special_key(*key) {
                        self.core.key(code, mods(*modifiers));
                    } else if modifiers.ctrl || modifiers.alt {
                        let text = events[at + 1..]
                            .iter()
                            .take_while(|event| !matches!(event, egui::Event::Key { .. }))
                            .find_map(|event| match event {
                                egui::Event::Text(text) => Some(text.as_str()),
                                _ => None,
                            });
                        if let Some(event) =
                            character_shortcut(character(*key), mods(*modifiers), text)
                        {
                            self.core.handle_key_event(event);
                            suppress_text = text.and_then(|text| text.chars().next());
                        }
                    }
                }
                egui::Event::Text(text) => {
                    let duplicated = suppress_text.take().is_some_and(|c| {
                        text.chars().count() == 1
                            && text
                                .chars()
                                .next()
                                .is_some_and(|t| t.eq_ignore_ascii_case(&c))
                    });
                    if !duplicated && self.preedit.is_empty() && !text_modifiers.mac_cmd {
                        self.core.text_input(text, mods(text_modifiers));
                    }
                    text_modifiers = modifiers;
                }
                egui::Event::Copy | egui::Event::Cut => {
                    if cfg!(target_os = "macos") || modifiers.mac_cmd || modifiers.shift {
                        self.core.command(if matches!(event, egui::Event::Copy) {
                            "kill-ring-save"
                        } else {
                            "kill-region"
                        });
                    } else {
                        // egui takes Ctrl-C and Ctrl-X: they are the editor's
                        // C-c and C-x again.
                        self.core.control(if matches!(event, egui::Event::Copy) {
                            'c'
                        } else {
                            'x'
                        });
                    }
                }
                egui::Event::Paste(text) => {
                    self.clipboard_v_seen = true;
                    if modifiers.ctrl && !modifiers.mac_cmd && !modifiers.shift {
                        self.core.control('v');
                    } else {
                        self.core.handle_paste(text.clone());
                    }
                }
                egui::Event::Key {
                    key: egui::Key::V,
                    pressed: false,
                    modifiers,
                    ..
                } => {
                    // With the clipboard empty or out of reach, egui-winit
                    // sends no press: the release stands for C-v.
                    if !self.clipboard_v_seen
                        && modifiers.ctrl
                        && !modifiers.mac_cmd
                        && !modifiers.shift
                    {
                        self.core.control('v');
                    }
                    self.clipboard_v_seen = false;
                }
                egui::Event::Ime(egui::ImeEvent::Preedit { text, .. }) => {
                    self.preedit.clone_from(text);
                }
                egui::Event::Ime(egui::ImeEvent::Commit(text)) => {
                    self.preedit.clear();
                    let state = self.core.vim_state();
                    if !state.is_empty() && state != "insert" {
                        self.core.text(text);
                    } else {
                        self.core.handle_paste(text.clone());
                    }
                }
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers,
                } => {
                    if *pressed && area.contains(*pos) {
                        self.dragging = true;
                        self.core.handle_mouse_event(
                            grid.mouse(*pos, MouseKind::Down(MouseButton::Left), *modifiers),
                        );
                    } else if !pressed && self.dragging {
                        self.dragging = false;
                        self.core.handle_mouse_event(
                            grid.mouse(*pos, MouseKind::Up(MouseButton::Left), *modifiers),
                        );
                    }
                }
                // The middle button, which closes a tab on the tab bar.
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Middle,
                    pressed: true,
                    modifiers,
                } if area.contains(*pos) => {
                    self.core.handle_mouse_event(
                        grid.mouse(*pos, MouseKind::Down(MouseButton::Middle), *modifiers),
                    );
                }
                // The menu opens on the release, as egui's own do: opened on
                // the press, the release that ends the same click is a click
                // outside it, which closes it the frame after.
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Secondary,
                    pressed: true,
                    ..
                } => self.right_press = area.contains(*pos).then_some(*pos),
                egui::Event::PointerButton {
                    button: egui::PointerButton::Secondary,
                    pressed: false,
                    modifiers,
                    ..
                } => {
                    if let Some(at) = self.right_press.take() {
                        self.core.handle_mouse_event(
                            grid.mouse(at, MouseKind::Down(MouseButton::Right), *modifiers),
                        );
                    }
                }
                egui::Event::PointerMoved(pos) if self.dragging => {
                    self.core.handle_mouse_event(
                        grid.mouse(*pos, MouseKind::Drag(MouseButton::Left), modifiers),
                    );
                }
                egui::Event::MouseWheel {
                    unit,
                    delta,
                    modifiers,
                    ..
                } if pointer.is_some_and(|pos| area.contains(pos)) => {
                    let lines = match unit {
                        egui::MouseWheelUnit::Point => delta.y / grid.cell.y,
                        egui::MouseWheelUnit::Line => delta.y,
                        egui::MouseWheelUnit::Page => delta.y * grid.rows as f32,
                    };
                    self.wheel = (self.wheel + lines).clamp(-32., 32.);
                    let steps = (self.wheel.trunc() as i32).clamp(-32, 32);
                    self.wheel -= steps as f32;
                    let kind = if steps > 0 {
                        MouseKind::ScrollUp
                    } else {
                        MouseKind::ScrollDown
                    };
                    // Ctrl and the wheel size the text of the buffer under
                    // the pointer, as in Emacs: the editor's to do, told with
                    // the wheel. Command on a Mac is its Ctrl here.
                    let mut modifiers = *modifiers;
                    modifiers.ctrl |= modifiers.mac_cmd;
                    for _ in 0..steps.unsigned_abs() {
                        self.core.handle_mouse_event(
                            grid.mouse(pointer.unwrap_or(area.min), kind, modifiers),
                        );
                    }
                }
                egui::Event::WindowFocused(false) => {
                    self.preedit.clear();
                    self.clipboard_v_seen = false;
                    if self.dragging {
                        self.dragging = false;
                        self.core.handle_mouse_event(
                            grid.mouse(area.min, MouseKind::Up(MouseButton::Left), modifiers),
                        );
                    }
                }
                _ => (),
            }
        }
        let files = ctx.input(|i| i.raw.dropped_files.clone());
        for file in files {
            if let Err(error) = self.core.open(file.path()) {
                self.core.set_echo_message(&error);
            }
        }
    }

    /// Does with the window of CTX what SNAPSHOT asks once: its size, and what
    /// goes to the clipboard.
    fn carry_out(&self, ctx: &egui::Context, snapshot: &FrameSnapshot) {
        if let Some(text) = &snapshot.clipboard {
            ctx.copy_text(text.clone());
        }
        WindowFront { ctx: ctx.clone() }.carry_out(snapshot);
    }

    /// Asks CTX for an update when the editor says that one is due after
    /// SNAPSHOT -- a message expiring, colour arriving, a drag past a window's
    /// edge -- and for none otherwise: a key, the mouse or a job's change
    /// wakes the window on its own.
    fn ask_for_the_next(&self, ctx: &egui::Context, snapshot: &FrameSnapshot) {
        if let Some(wake) = [
            self.core.next_redraw_in(snapshot),
            self.core.drag_scroll_in(),
        ]
        .into_iter()
        .flatten()
        .min()
        {
            ctx.request_repaint_after(wake);
        }
    }
}

impl<K: Backend> eframe::App for EditorApp<K> {
    /// Hands the editor what became of the window, and the time that passed,
    /// once per frame, before the frame is drawn. Closing the window asks the
    /// editor to quit, as `C-x C-c` does, or leaves a session.
    ///
    /// For a window that is minimized or covered this is all egui calls, with
    /// the events of the last frame drawn, those since kept for the next: what
    /// the editor asks of the window is done here then, and the next update
    /// asked for, as its jobs, timers and sessions wait for no window.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let unseen = ctx.input(|i| i.viewport().visible()) == Some(false);
        if !unseen && self.last_input_frame == Some(ctx.cumulative_frame_nr()) {
            return;
        }
        if ctx.input(|i| i.viewport().close_requested())
            && self.core.is_running()
            && !self.core.close()
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        if !unseen {
            // End the idle interval before ticking if there is input to dispatch.
            if ctx.input(|i| !i.events.is_empty() || !i.raw.dropped_files.is_empty()) {
                self.core.note_input_activity();
            }
            // The window gaining the focus, or losing it, as the editor's
            // after-focus-change-functions hears it.
            let focus: Vec<bool> = ctx.input(|i| {
                i.events
                    .iter()
                    .filter_map(|event| match event {
                        egui::Event::WindowFocused(focused) => Some(*focused),
                        _ => None,
                    })
                    .collect()
            });
            for focused in focus {
                self.core.focus_changed(focused);
            }
        }
        self.core.tick();
        if !self.core.is_running() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        } else if unseen {
            let snapshot = self.core.snapshot(self.size.0, self.size.1);
            self.carry_out(ctx, &snapshot);
            self.ask_for_the_next(ctx, &snapshot);
        }
    }

    /// Reads the events, once per frame, draws the menu bar and the frame the
    /// editor composes, and asks for the next update when the editor says.
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = &ui.ctx().clone();
        let frame_number = ctx.cumulative_frame_nr();
        let accept_input = self.last_input_frame != Some(frame_number);
        self.follow_font(ctx);
        if !self.core.is_running() {
            return;
        }
        let mut chosen = None;
        if self.bar_labels.is_empty() {
            self.bar_rects.clear();
            self.bar_menu = None;
        } else {
            let mut zoom = 0.;
            egui::Panel::top("menu-bar").show(ui, |ui| {
                let enabled = !self.core.prompt_open() && !self.pending;
                (chosen, zoom) = self.menu_bar(ui, enabled);
            });
            if accept_input {
                self.zoom(zoom);
            }
        }
        // Under the menu bar, as the last frame told it.
        let mut tab_asked = None;
        if let Some((bar, theme)) = &self.tab_bar {
            (tab_asked, _) = show_tab_bar(ui, bar, theme, &mut self.tab_wheel);
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| {
                let area = ui.available_rect_before_wrap();
                let (_, response) =
                    ui.allocate_exact_size(area.size(), egui::Sense::click_and_drag());
                // The keyboard is the editor's, but an open menu's: its
                // prompts are its buffers.
                if self.popup.is_none() && self.bar_menu.is_none() {
                    response.request_focus();
                }
                let font = TextFont::of(ctx, self.font_size);
                let (width, height) = ctx.fonts_mut(|fonts| {
                    let face = font.regular();
                    (fonts.glyph_width(&face, 'M'), fonts.row_height(&face))
                });
                let pixels = ctx.pixels_per_point();
                let cell = cell_size(width, height, self.font.line_spacing, pixels);
                let grid = Grid::new(from_a_pixel(area, pixels), cell);
                if self.size != (grid.columns, grid.rows) {
                    self.size = (grid.columns, grid.rows);
                    self.core.resize(grid.columns, grid.rows);
                }
                if let Some(id) = chosen
                    && accept_input
                {
                    self.core.run_menu_item(id);
                }
                if let Some(action) = tab_asked
                    && accept_input
                {
                    self.core.tab_bar_action(action);
                }
                if accept_input {
                    self.input(ctx, area, grid);
                    self.last_input_frame = Some(frame_number);
                }
                let snapshot = self.core.snapshot(grid.columns, grid.rows);
                self.carry_out(ctx, &snapshot);
                // The bars' panels were shown before the frame was taken: a
                // bar that changed is shown at the next update, which comes
                // now.
                let tab_bar = snapshot.tab_bar.clone();
                if self.bar_labels != snapshot.menu_bar
                    || self.tab_bar.as_ref().map(|(bar, _)| bar) != tab_bar.as_ref()
                {
                    ctx.request_repaint();
                }
                self.take_menus(&snapshot, grid, area);
                self.tab_bar = tab_bar.map(|bar| (bar, snapshot.theme.clone()));
                self.pending = !snapshot.pending_input.is_empty();
                let default = snapshot.theme.style(Face::DEFAULT);
                let theme = &snapshot.theme;
                let (_, background) = colors(default, default, theme);
                let smooth = smoothing(background);
                let now = ctx.global_style().visuals.text_options;
                if now.color_transfer_function != smooth {
                    // egui draws its letters anew at its next pass.
                    ctx.all_styles_mut(|style| {
                        style.visuals.text_options.color_transfer_function = smooth;
                    });
                    ctx.request_repaint();
                }
                let painter = ui.painter().with_clip_rect(area);
                painter.rect_filled(area, 0., background);
                for separator in &snapshot.separators {
                    let style = snapshot.theme.style(separator.face);
                    let rect = separator.rect;
                    let (_, bg) = colors(style, default, theme);
                    let (fg, _) = colors(style, default, theme);
                    let area = grid.rect(rect.x, rect.y, rect.width, rect.height);
                    painter.rect_filled(area, 0., bg);
                    let ends = if rect.width > rect.height {
                        [area.left_center(), area.right_center()]
                    } else {
                        [area.center_top(), area.center_bottom()]
                    };
                    painter.line_segment(ends, Stroke::new(1_f32, fg));
                }
                let state = self.core.vim_state();
                let block = !state.is_empty() && !matches!(state.as_str(), "insert" | "replace");
                for view in &snapshot.views {
                    if let Some(caret) =
                        paint_view(&painter, grid, view, &snapshot, &font, block, &self.preedit)
                    {
                        ctx.output_mut(|output| {
                            output.ime = Some(egui::output::IMEOutput {
                                purpose: egui::IMEPurpose::Normal,
                                rect: area,
                                cursor_rect: caret,
                                should_interrupt_composition: false,
                            })
                        });
                    }
                    if let Some((x, y)) = crate::anchor::Surface::new(view).mark() {
                        painter.rect_filled(grid.rect(x, y, 1, 1), 0., background);
                        super::paint::label(&painter, grid.at(x, y), "+", &font, default, default, theme);
                    }
                }
                // The echo area's rows, as the editor cut them, at the bottom;
                // what is being typed after the last of them.
                let echo_top = snapshot.echo_top();
                let echo_height = snapshot.echo_height();
                for index in 0..echo_height {
                    let mut text = snapshot.echo_area.get(index).cloned().unwrap_or_default();
                    if index + 1 == echo_height && !snapshot.pending_input.is_empty() {
                        if !text.is_empty() {
                            text.push_str("   ");
                        }
                        text.push_str(&snapshot.pending_input);
                    }
                    row(
                        &painter,
                        grid,
                        0,
                        (echo_top + index) as isize,
                        grid.columns,
                        &text,
                        &[],
                        &font,
                        default,
                        theme,
                    );
                }
                self.ask_for_the_next(ctx, &snapshot);
            });
        self.show_popup(ctx);
    }
}
