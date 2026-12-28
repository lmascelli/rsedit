//! The window front end, on egui: the editor reached through [`Core`], the
//! keys translated in `keys`, the events and the frame loop in `app`, the
//! drawing in `paint`, the menus in `menus`, the tab bar in `tabs` and the
//! fonts in `fonts`.
//!
//! Design: `doc/architettura-editor.typ, <gui>`.
mod app;
mod fonts;
mod keys;
mod menus;
mod paint;
mod tabs;
#[cfg(test)]
mod tests;

use crate::backend::Backend;
pub use fonts::system_families;
use keys::character_shortcut;
use rsedit_core::{KeyCode, KeyEvent, KeyModifiers};
use std::path::PathBuf;

/// The editor, as the window reaches it beyond what the loop asks of any
/// [`Backend`]: the keys pressed and the text typed through the key path,
/// as they would be from the terminal, and the commands of the platform's
/// shortcuts.
trait Core: Backend {
    /// Presses CODE with MODIFIERS.
    fn key(&self, code: KeyCode, modifiers: KeyModifiers) {
        self.handle_key_event(KeyEvent { code, modifiers });
    }

    /// Presses Ctrl and C.
    fn control(&self, c: char) {
        self.key(
            KeyCode::Char(c),
            KeyModifiers {
                ctrl: true,
                ..Default::default()
            },
        );
    }

    /// Types TEXT, a key for each character, through the keymaps, so that
    /// Vim, macros and the modes see it; control characters but Return and
    /// Tab are dropped.
    fn text(&self, text: &str) {
        for c in text.chars() {
            let code = match c {
                '\r' | '\n' => KeyCode::Enter,
                '\t' => KeyCode::Tab,
                c if c.is_control() => continue,
                c => KeyCode::Char(c),
            };
            self.key(code, KeyModifiers::default());
        }
    }

    /// Types TEXT, or presses it as a shortcut when MODIFIERS hold Ctrl or
    /// Alt.
    fn text_input(&self, text: &str, modifiers: KeyModifiers) {
        if let Some(event) = character_shortcut(None, modifiers, Some(text)) {
            self.handle_key_event(event);
        } else {
            self.text(text);
        }
    }

    /// Runs command NAME as a key bound to it does, with its hooks, its undo
    /// step and the macro being recorded; refused while a prompt or a
    /// question is open.
    fn command(&self, name: &str) {
        if self.prompt_open() {
            self.set_echo_message("Finish the current prompt, or cancel it with Escape");
            return;
        }
        self.run_named_command(name);
    }
}

impl<K: Backend> Core for K {}

/// Runs the editor CORE in a window until it quits, or until the window
/// leaves the session CORE is, drawing with FONT when one is given, and
/// with FALLBACK_FONTS where it has no glyph.
pub fn gui_main<K: Backend>(
    core: K,
    font: Option<PathBuf>,
    fallback_fonts: Vec<PathBuf>,
) -> Result<(), Box<dyn std::error::Error>> {
    let native = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1000., 720.])
            .with_min_inner_size([360., 240.]),
        renderer: eframe::Renderer::Glow,
        multisampling: 0,
        depth_buffer: 0,
        stencil_buffer: 0,
        vsync: true,
        ..Default::default()
    };
    eframe::run_native(
        "rsedit",
        native,
        Box::new(move |cc| {
            Ok(Box::new(app::EditorApp::new(
                cc,
                core,
                font,
                fallback_fonts,
            )?))
        }),
    )
    .map_err(|error| error.to_string().into())
}
