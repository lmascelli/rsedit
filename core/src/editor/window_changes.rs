//! What changed in the windows since the last look: the buffer a window
//! shows, the window selected, the windows there are and how they are laid
//! out. Compared once a command has ended and once between commands, and
//! told to the hooks `window-buffer-change-functions`,
//! `window-selection-change-functions` and `window-configuration-change-hook`.
//! And the focus of the screen, which the front end tells, to
//! `after-focus-change-functions`.
//!
//! Design: `doc/architettura-editor.typ, <hook>`.
use super::*;
use crate::ui::LayoutNode;

/// The windows as the hooks see them: what each tiled window shows, which is
/// selected and the shape of the layout.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct WindowSnapshot {
    /// The tiled windows that are not prompts, in layout order, with the
    /// buffer each shows.
    buffers: Vec<(WindowId, String)>,
    /// The window selected among them: a prompt taking the focus is not a
    /// change of window.
    selected: Option<WindowId>,
    /// The splits and the windows in them, by id, with how each divides its
    /// space: what a split, a close or a resize changes.
    shape: String,
}

/// Writes the shape of NODE into OUT: each split with its orientation and
/// division, each window by its id.
fn shape_of(node: &LayoutNode, out: &mut String) {
    match node {
        LayoutNode::Leaf(window) => out.push_str(&format!("{:?}", window.id)),
        LayoutNode::Split {
            orientation,
            division,
            left,
            right,
        } => {
            out.push_str(&format!("({orientation:?} {division:?} "));
            shape_of(left, out);
            out.push(' ');
            shape_of(right, out);
            out.push(')');
        }
    }
}

impl<B: BufferTrait> EditorState<B> {
    /// Tells the editor that its front end has, FOCUSED, or has lost the
    /// focus of the screen: the terminal, the window or a client. Runs
    /// `after-focus-change-functions` with t or nil when that is news: not
    /// for a second gain without a loss between.
    pub fn focus_changed(&self, focused: bool, env: &Arc<Env<EditorState<B>>>) {
        let news = self
            .focused
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .replace(focused)
            != Some(focused);
        if news {
            self.run_hook_with(
                "after-focus-change-functions",
                &[ELispExp::boolean(focused)],
                HookRun::All,
                env,
            );
        }
    }

    /// Returns the windows as they are now; a prompt that has the focus
    /// leaves the window selected as it was in BEFORE.
    fn window_snapshot(&self, before: Option<&WindowSnapshot>) -> WindowSnapshot {
        self.windows(|windows| {
            let buffers: Vec<(WindowId, String)> = windows
                .tiled_ids()
                .into_iter()
                .filter_map(|id| windows.buffer_of(id).map(|buffer| (id, buffer)))
                .collect();
            let focused = windows.focused();
            let selected = if buffers.iter().any(|(id, _)| *id == focused) {
                Some(focused)
            } else {
                before.and_then(|before| before.selected)
            };
            let mut shape = String::new();
            shape_of(windows.root(), &mut shape);
            WindowSnapshot {
                buffers,
                selected,
                shape,
            }
        })
    }

    /// Takes the windows as they are as the ones to compare with: at the
    /// start, so that what `init.lisp` changes is told at the first look.
    pub(crate) fn note_windows(&self) {
        let now = self.window_snapshot(None);
        *self
            .window_snapshot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(now);
    }

    /// Compares the windows with the last look, keeps them as the next one's
    /// starting point, and runs the hooks for what changed:
    /// `window-buffer-change-functions` for each window that shows another
    /// buffer, or is new, with the window; `window-selection-change-functions`
    /// with the window selected and the one before; and
    /// `window-configuration-change-hook` when windows were made, closed or
    /// resized. What the functions change is told at the next look. Returns
    /// whether a hook ran.
    pub(crate) fn run_window_change_hooks(&self, env: &Arc<Env<EditorState<B>>>) -> bool {
        let before = self
            .window_snapshot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        let now = self.window_snapshot(before.as_ref());
        if before.as_ref() == Some(&now) {
            return false;
        }
        *self
            .window_snapshot
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(now.clone());
        let Some(before) = before else {
            return false;
        };
        let mut ran = false;
        for (id, buffer) in &now.buffers {
            let showed = before
                .buffers
                .iter()
                .find(|(was, _)| was == id)
                .map(|(_, buffer)| buffer);
            if showed != Some(buffer) {
                self.run_hook_with(
                    "window-buffer-change-functions",
                    &[(*id).into()],
                    HookRun::All,
                    env,
                );
                ran = true;
            }
        }
        if now.selected != before.selected
            && let Some(selected) = now.selected
        {
            let previous = before.selected.map_or_else(ELispExp::nil, Into::into);
            self.run_hook_with(
                "window-selection-change-functions",
                &[selected.into(), previous],
                HookRun::All,
                env,
            );
            ran = true;
        }
        if now.shape != before.shape {
            self.run_hook_with("window-configuration-change-hook", &[], HookRun::All, env);
            ran = true;
        }
        ran
    }
}
