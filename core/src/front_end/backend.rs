//! What a front end's loop asks of the editor it draws: [`Backend`], done by
//! [`Local`], the editor in this process, and by whatever reaches one
//! elsewhere, as rsedit's client reaches a session's across its socket.
//!
//! Design: `doc/architettura-editor.typ, <remoto-schermo>`.
use crate::{
    ELispExp,
    buffer::BufferTrait,
    editor::{EditorState, QuitHandle, menu_bar_mode, mouse_mode, window_font},
    input::{KeyEvent, MouseEvent},
    ui::{Capabilities, FrameSnapshot, Menu, MenuItemId, TabBarAction, WindowFont},
};
use risp::{Env, LispContext, eval};
use std::{path::Path, sync::Arc, time::Duration};

/// The editor, as a front end's loop reaches it: the events handed on, the
/// snapshot to draw, how long to wait, the menus, and what the front end
/// reads besides the snapshot.
pub trait Backend {
    /// Tells the editor what the front end can draw, before the first size:
    /// the frames are composed for it.
    fn declare(&self, capabilities: Capabilities);
    /// Gives the frame its first size, before its first snapshot.
    fn first_size(&self, width: usize, height: usize);
    /// Returns whether the editor still runs.
    fn is_running(&self) -> bool;
    /// Returns the snapshot to draw, WIDTH by HEIGHT cells.
    fn snapshot(&self, width: usize, height: usize) -> FrameSnapshot;
    /// Gives the frame WIDTH by HEIGHT cells.
    fn resize(&self, width: usize, height: usize);
    /// Does what is due once the wait is over.
    fn tick(&self);
    /// Returns how long to wait at most after FRAME, or `None` for as long as
    /// anything takes.
    fn next_redraw_in(&self, frame: &FrameSnapshot) -> Option<Duration>;
    /// Returns how soon a selection dragged past a window's edge scrolls.
    fn drag_scroll_in(&self) -> Option<Duration>;
    /// Calls WAKE when something changed that the loop is not waiting for.
    fn on_background_change(&self, wake: impl Fn() + Send + Sync + 'static);
    /// Ends the local editor's wait for input when the front end sees activity.
    fn note_input_activity(&self) {}
    fn handle_key_event(&self, event: KeyEvent);
    fn handle_paste(&self, text: String);
    /// The terminal or the window has gained the focus, or lost it.
    fn focus_changed(&self, focused: bool);
    /// Returns whether a frame is owed now for EVENT.
    fn handle_mouse_event(&self, event: MouseEvent) -> bool;
    fn anchor_drag(&self, event: crate::ui::AnchorDrag) -> bool;
    /// Returns the menu bar, resolved now.
    fn menu_bar(&self) -> Menu;
    fn run_menu_item(&self, id: MenuItemId);
    /// Runs command NAME as a key bound to it does.
    fn run_named_command(&self, name: &str);
    /// Does what the tab bar the front end drew was asked.
    fn tab_bar_action(&self, action: TabBarAction);
    /// Quits as `C-x C-c` does, closing a question and a prompt first.
    fn request_quit(&self);
    /// Visits PATH with `find-file`; refused while a prompt is open.
    fn open(&self, path: &Path) -> Result<(), String>;
    fn set_echo_message(&self, message: &str);
    fn log_diagnostic(&self, message: &str);
    /// `menu-bar-mode`: a row for the bar above the frame.
    fn menu_bar_mode(&self) -> bool;
    /// Whether the tab bar is shown: a row for it above the frame, under the
    /// menu bar's.
    fn tab_bar_shown(&self) -> bool;
    /// `mouse-mode`: the mouse is the editor's.
    fn mouse_mode(&self) -> bool;
    /// Returns whether a prompt is open, or a question with buttons.
    fn prompt_open(&self) -> bool;
    /// Returns the current buffer's Vim state, or empty when it has none.
    fn vim_state(&self) -> String;
    /// Returns the font the settings ask a window to draw in.
    fn window_font(&self) -> WindowFont;
    /// The window is being closed: returns whether it may close now.
    fn close(&self) -> bool;
    /// Returns what the front end's reader asks on C-g, from its own thread,
    /// to stop the command that runs; `None` when the keys go to an editor
    /// elsewhere, whose own reader asks.
    fn quit_handle(&self) -> Option<QuitHandle> {
        None
    }
}

/// The editor in this process, as a host that made one with
/// [`create_global_env`](crate::create_global_env) holds it.
pub struct Local<'editor, B: BufferTrait> {
    pub state: &'editor EditorState<B>,
    pub env: Arc<Env<EditorState<B>>>,
}

impl<'editor, B: BufferTrait> Local<'editor, B> {
    /// Returns the editor STATE, with ENV, for a front end to draw.
    pub fn new(state: &'editor EditorState<B>, env: Arc<Env<EditorState<B>>>) -> Self {
        Self { state, env }
    }

    /// Returns the form `'NAME`.
    pub fn quote(name: &str) -> ELispExp<B> {
        ELispExp::form(vec![
            ELispExp::symbol("quote".into()),
            ELispExp::symbol(name.into()),
        ])
    }

    /// Returns the value of `(NAME ARGS...)`, or the error with its backtrace.
    pub fn value(&self, name: &str, args: Vec<ELispExp<B>>) -> Result<ELispExp<B>, String> {
        let mut form = vec![ELispExp::symbol(name.into())];
        form.extend(args);
        eval(&ELispExp::form(form), self.env.clone(), self.state)
            .map_err(|e| format!("{e:?}{}", self.state.take_backtrace_suffix()))
    }
}

impl<B: BufferTrait> Backend for Local<'_, B> {
    fn declare(&self, capabilities: Capabilities) {
        self.state.set_capabilities(capabilities);
    }

    /// Tells the editor in `frame-width` and `frame-height`.
    fn first_size(&self, width: usize, height: usize) {
        self.env
            .set_variable("frame-width".into(), ELispExp::number(width as f64));
        self.env
            .set_variable("frame-height".into(), ELispExp::number(height as f64));
    }

    fn is_running(&self) -> bool {
        self.state.is_running()
    }

    fn quit_handle(&self) -> Option<QuitHandle> {
        Some(self.state.quit_handle())
    }

    fn snapshot(&self, width: usize, height: usize) -> FrameSnapshot {
        self.state.snapshot(&self.env, width, height)
    }

    fn resize(&self, width: usize, height: usize) {
        self.state.resize(self.env.clone(), width, height);
    }

    fn tick(&self) {
        self.state.tick(&self.env);
    }

    fn next_redraw_in(&self, frame: &FrameSnapshot) -> Option<Duration> {
        self.state.next_redraw_in(&self.env, frame)
    }

    fn drag_scroll_in(&self) -> Option<Duration> {
        self.state.drag_scroll_in()
    }

    fn on_background_change(&self, wake: impl Fn() + Send + Sync + 'static) {
        self.state.on_background_change(wake);
    }

    fn note_input_activity(&self) {
        self.state.note_input_activity();
    }

    fn handle_key_event(&self, event: KeyEvent) {
        self.state.handle_key_event(event, &self.env);
    }

    fn handle_paste(&self, text: String) {
        self.state.handle_paste(text, &self.env);
    }

    fn focus_changed(&self, focused: bool) {
        self.state.focus_changed(focused, &self.env);
    }

    fn anchor_drag(&self, event: crate::ui::AnchorDrag) -> bool {
        self.state.anchor_drag(event, &self.env)
    }

    fn handle_mouse_event(&self, event: MouseEvent) -> bool {
        self.state.handle_mouse_event(event, &self.env)
    }

    fn menu_bar(&self) -> Menu {
        self.state.menu_bar(&self.env)
    }

    fn run_menu_item(&self, id: MenuItemId) {
        self.state.run_menu_item(id, &self.env);
    }

    fn run_named_command(&self, name: &str) {
        self.state.run_named_command(name, &self.env);
    }

    fn tab_bar_action(&self, action: TabBarAction) {
        self.state.tab_bar_action(action, &self.env);
    }

    fn request_quit(&self) {
        self.state.request_quit(&self.env);
    }

    fn open(&self, path: &Path) -> Result<(), String> {
        if self.prompt_open() {
            return Err("Finish the current prompt before opening another file".into());
        }
        let path = path.to_str().ok_or("rsedit requires a UTF-8 file path")?;
        if self
            .value("find-file-async", vec![ELispExp::string(path.into())])?
            .is_nil()
        {
            return Err(format!("Could not open {path}"));
        }
        Ok(())
    }

    fn set_echo_message(&self, message: &str) {
        self.state.set_echo_message(message);
    }

    fn log_diagnostic(&self, message: &str) {
        self.state.log_diagnostic(message);
    }

    fn menu_bar_mode(&self) -> bool {
        menu_bar_mode(&self.env)
    }

    fn tab_bar_shown(&self) -> bool {
        self.state.tab_bar_shown(&self.env)
    }

    fn mouse_mode(&self) -> bool {
        mouse_mode(&self.env)
    }

    fn prompt_open(&self) -> bool {
        self.state.prompt_open()
    }

    fn vim_state(&self) -> String {
        match self.value("buffer-get", vec![Self::quote("vim-state")]) {
            Ok(ELispExp::Symbol(name)) if name.as_str() != "nil" => name.to_string(),
            _ => String::new(),
        }
    }

    fn window_font(&self) -> WindowFont {
        window_font(&self.env)
    }

    /// Asks the editor to quit, as `C-x C-c` does: the window stays for the
    /// questions about the modified buffers.
    fn close(&self) -> bool {
        self.request_quit();
        false
    }
}
