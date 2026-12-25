//! The hooks: those the editor runs, declared here with what they are for,
//! and how a hook is run -- the functions of the buffer's modes, then those
//! for every mode, each with the arguments, until one answers when asked.
//!
//! Design: `doc/architettura-editor.typ, <hook>`.

use super::*;
use crate::managers::{HookDeclaration, HookScope};

/// A hook the editor runs, as `describe-variable` documents it.
pub struct HookSpec {
    /// The hook's name.
    pub name: &'static str,
    /// The names of the arguments its functions are called with.
    pub arguments: &'static [&'static str],
    /// Whose functions it runs.
    pub scope: HookScope,
    /// What it is for.
    pub doc: &'static str,
}

/// The hooks the editor runs, with their documentation. A hook run by the
/// editor and missing here is a hook nobody can look up.
pub const HOOKS: &[HookSpec] = &[
    HookSpec {
        name: "pre-command-hook",
        arguments: &[],
        scope: HookScope::Buffer,
        doc: "Run before every command, in the buffer the command runs in: `this-command' \
              names the command. A function that fails is taken off it. See the `hooks' \
              page.",
    },
    HookSpec {
        name: "post-command-hook",
        arguments: &[],
        scope: HookScope::Buffer,
        doc: "Run after every command, one that failed too, in the buffer current when it \
              ended: `this-command' still names the command. A function that fails is taken \
              off it. See the `hooks' page.",
    },
    HookSpec {
        name: "post-self-insert-hook",
        arguments: &[],
        scope: HookScope::Buffer,
        doc: "Run after a key that types itself, and after Return, before \
              `post-command-hook'; not after a paste, nor after a key refused or failed.",
    },
    HookSpec {
        name: "buffer-created-hook",
        arguments: &[],
        scope: HookScope::Buffer,
        doc: "Run in a buffer just made, before `major-mode-hook': every buffer but a \
              prompt's and a list of candidates, made at each question; the lists and the help \
              included, which `buffer-role' tells apart. See the `hooks' page.",
    },
    HookSpec {
        name: "major-mode-hook",
        arguments: &[],
        scope: HookScope::Buffer,
        doc: "Run in a buffer that has its major mode: one just made, or one whose mode has \
              just changed.",
    },
    HookSpec {
        name: "after-change-major-mode-hook",
        arguments: &[],
        scope: HookScope::Buffer,
        doc: "Run after `major-mode-hook', once the minor modes `minor-mode-enable' asks for \
              are on.",
    },
    HookSpec {
        name: "minor-mode-hook",
        arguments: &[],
        scope: HookScope::Buffer,
        doc: "Run in a buffer each time a minor mode is turned on or off there: the \
              functions added for that minor mode, then those added for every mode. \
              `minor-mode-p' says which way it went. See the `hooks' page.",
    },
    HookSpec {
        name: "find-file-hook",
        arguments: &[],
        scope: HookScope::Buffer,
        doc: "Run in a buffer a file has just been opened in, after the hooks of a new \
              buffer; not when the file is asked for again and its buffer is there.",
    },
    HookSpec {
        name: "before-save-hook",
        arguments: &[],
        scope: HookScope::Buffer,
        doc: "Run before a manual save copies the text, in the buffer saved: what its \
              functions change is saved. The first that fails stops the others and the \
              save. See the `files-from-lisp' page.",
    },
    HookSpec {
        name: "after-save-hook",
        arguments: &[],
        scope: HookScope::Buffer,
        doc: "Run once a manual save has written the file, C-x C-w included, in the buffer \
              saved; not after a save that wrote nothing. See the `files-from-lisp' page.",
    },
    HookSpec {
        name: "after-revert-hook",
        arguments: &[],
        scope: HookScope::Buffer,
        doc: "Run in a buffer that has read its file again: after M-x revert-buffer, or on \
              its own when the file changed. See the `files-from-lisp' page.",
    },
    HookSpec {
        name: "after-set-visited-file-name-hook",
        arguments: &[],
        scope: HookScope::Buffer,
        doc: "Run in a buffer C-x C-w has written to a file it was not visiting.",
    },
    HookSpec {
        name: "after-rename-buffer-hook",
        arguments: &[],
        scope: HookScope::Buffer,
        doc: "Run in a buffer that has a new name, by M-x rename-buffer or C-x C-w: \
              `renamed-buffer-old-name' holds the old one.",
    },
    HookSpec {
        name: "after-set-buffer-directory-hook",
        arguments: &[],
        scope: HookScope::Buffer,
        doc: "Run in a buffer whose own directory `cd' or `set-buffer-directory' has just \
              changed, with it current. See the `paths-from-lisp' page.",
    },
    HookSpec {
        name: "minibuffer-setup-hook",
        arguments: &[],
        scope: HookScope::Buffer,
        doc: "Run as a prompt of `minibuffer-read' opens, with its buffer current and its \
              initial text, default and history set: the functions of its mode, \
              minibuffer-mode or read-passwd-mode, then those for every mode. See the \
              `asking-from-lisp' page.",
    },
    HookSpec {
        name: "minibuffer-exit-hook",
        arguments: &[],
        scope: HookScope::Buffer,
        doc: "Run as a prompt closes, answered, cancelled or closed, with its buffer still \
              current. See the `asking-from-lisp' page.",
    },
    HookSpec {
        name: "close-buffer-query-functions",
        arguments: &[],
        scope: HookScope::Buffer,
        doc: "Asked, with no arguments and the buffer about to close current, until a \
              function answers nil: one that does keeps it open, and says why or asks. After \
              the question about unsaved changes. See the `hooks' page.",
    },
    HookSpec {
        name: "before-close-hook",
        arguments: &[],
        scope: HookScope::Buffer,
        doc: "Run as a buffer is about to close, with it current and still all there, once \
              close-buffer-query-functions has agreed. See the `hooks' page.",
    },
    HookSpec {
        name: "after-close-hook",
        arguments: &[],
        scope: HookScope::Buffer,
        doc: "Run once a buffer is closed, with the functions of its modes: \
              `closed-buffer-name' and `closed-buffer-file' say which it was, the file nil \
              for a buffer that visited none.",
    },
    HookSpec {
        name: "after-init-hook",
        arguments: &[],
        scope: HookScope::Global,
        doc: "Run once as the editor starts, after init.lisp and the session are read: a \
              module finds there the values the last run left. See the `configuration' \
              page.",
    },
    HookSpec {
        name: "editor-startup-hook",
        arguments: &[],
        scope: HookScope::Global,
        doc: "Run once as the editor starts, after `after-init-hook', once each file named on \
              the command line has been opened, or has failed to. See the `configuration' \
              page.",
    },
    HookSpec {
        name: "shell-command-end-functions",
        arguments: &["buffer", "status"],
        scope: HookScope::Global,
        doc: "Run when a command of `shell-command-start' has ended -- M-!, a build, a \
              command of a module -- once the last line of its output says how, with the \
              output's name and how it ended: (exit CODE), killed, lost, or (error WHY). \
              Between commands, on the editor's thread. See the `shell' page.",
    },
    HookSpec {
        name: "kill-editor-query-functions",
        arguments: &[],
        scope: HookScope::Global,
        doc: "Asked, with no arguments, as C-x C-c is about to leave the editor, once the \
              buffers and the processes are accounted for, until a function answers nil: one \
              that does keeps the editor open, and says why. `quit-without-saving' does not \
              ask them. See the `files' page.",
    },
    HookSpec {
        name: "window-buffer-change-functions",
        arguments: &["window"],
        scope: HookScope::Global,
        doc: "Run for each window that shows another buffer than at the last look, or is new, \
              with the window: once a command has ended, and between commands for what \
              changed there. See the `windows-from-lisp' page.",
    },
    HookSpec {
        name: "window-selection-change-functions",
        arguments: &["window", "previous"],
        scope: HookScope::Global,
        doc: "Run when another window is selected than at the last look, with it and the one \
              selected before, nil at first; a prompt taking the focus does not count. See \
              the `windows-from-lisp' page.",
    },
    HookSpec {
        name: "window-layout-change-functions",
        arguments: &["previous"],
        scope: HookScope::Global,
        doc: "Run just after a permanent layout operation changes the selected tab, with the previous live configuration. See the `windows-from-lisp' page.",
    },
    HookSpec {
        name: "window-configuration-change-hook",
        arguments: &[],
        scope: HookScope::Global,
        doc: "Run when windows have been made, closed or resized since the last look: once a \
              command has ended, and between commands. See the `windows-from-lisp' page.",
    },
    HookSpec {
        name: "after-focus-change-functions",
        arguments: &["focused"],
        scope: HookScope::Global,
        doc: "Run when the terminal, the editor's window or a client of the session gains the \
              focus, with t, or loses it, with nil. A terminal that does not say is never \
              told. See the `windows-from-lisp' page.",
    },
    HookSpec {
        name: "before-session-save-hook",
        arguments: &[],
        scope: HookScope::Global,
        doc: "Run before the session is written, every `session-save-interval' seconds and at \
              exit, on the editor's thread: the moment to set with `set-session-value' what a \
              module keeps. See the `session' page.",
    },
    HookSpec {
        name: "first-change-hook",
        arguments: &[],
        scope: HookScope::Buffer,
        doc: "Run in a buffer that had no unsaved changes and has one now, with it current: \
              once the command that changed it has ended, or between commands for a change \
              made there. See the `hooks' page.",
    },
    HookSpec {
        name: "activate-mark-hook",
        arguments: &[],
        scope: HookScope::Buffer,
        doc: "Run in a buffer whose mark has been made active, with it current, once the \
              command has ended. See the `hooks' page.",
    },
    HookSpec {
        name: "deactivate-mark-hook",
        arguments: &[],
        scope: HookScope::Buffer,
        doc: "Run in a buffer whose mark is no longer active, with it current, once the \
              command has ended. See the `hooks' page.",
    },
    HookSpec {
        name: "isearch-mode-hook",
        arguments: &[],
        scope: HookScope::Buffer,
        doc: "Run as an incremental search begins, with the buffer searched current. See the \
              `searching' page.",
    },
    HookSpec {
        name: "isearch-mode-end-hook",
        arguments: &[],
        scope: HookScope::Buffer,
        doc: "Run as an incremental search ends, by Return or by C-g, with the buffer searched \
              current. See the `searching' page.",
    },
    HookSpec {
        name: "findings-changed-functions",
        arguments: &["producer", "file"],
        scope: HookScope::Global,
        doc: "Run once a producer has said again what it finds about a file, with the \
              producer and the file, nil when it forgot every file. See the `findings' page.",
    },
    HookSpec {
        name: "remote-connection-functions",
        arguments: &["prefix", "state"],
        scope: HookScope::Global,
        doc: "Run when a connection to another machine has changed state, with its prefix, as \
              /ssh:dev:, and the state: connecting, ready, unresponsive, lost or closed. See the \
              `remote' page.",
    },
    HookSpec {
        name: "after-rename-tab-functions",
        arguments: &["tab", "old-name"],
        scope: HookScope::Global,
        doc: "Run once a tab has a new name, with the tab and the name it had. See the `tabs' \
              page.",
    },
    HookSpec {
        name: "kill-editor-hook",
        arguments: &[],
        scope: HookScope::Global,
        doc: "Run as the editor exits, before the processes still running are stopped: one \
              second for all the functions together, and for the processes they tell to \
              finish. `module-unload-all' is on it from the start, and runs after the \
              others. See the `hooks' page.",
    },
    HookSpec {
        name: "after-make-tab-hook",
        arguments: &[],
        scope: HookScope::Global,
        doc: "Run with a tab just made selected, after `after-select-tab-hook': \
              `previous-tab' is the tab it was made from. See the `tabs' page.",
    },
    HookSpec {
        name: "after-select-tab-hook",
        arguments: &[],
        scope: HookScope::Global,
        doc: "Run when another tab has been selected, with it selected: `previous-tab' is \
              the tab left. See the `tabs' page.",
    },
    HookSpec {
        name: "before-close-tab-hook",
        arguments: &[],
        scope: HookScope::Global,
        doc: "Run before a tab closes, with it still there: `closing-tab' says which, and it \
              may not be the one selected. See the `tabs' page.",
    },
    HookSpec {
        name: "window-size-change-functions",
        arguments: &["width", "height"],
        scope: HookScope::Global,
        doc: "Run when the terminal has been resized, with its new width and height in \
              columns and rows, once `frame-width' and `frame-height' hold them. See the \
              `windows-from-lisp' page.",
    },
];

/// Declares every hook of [`HOOKS`], as the editor's own.
pub(crate) fn declare_editor_hooks<B: BufferTrait>(state: &EditorState<B>) {
    state.modes_mut(|modes| {
        for spec in HOOKS {
            modes.declare_hook(
                spec.name,
                HookDeclaration {
                    doc: spec.doc.to_string(),
                    arguments: spec.arguments.iter().map(|name| name.to_string()).collect(),
                    scope: spec.scope,
                    editor: true,
                },
            );
        }
    });
}

/// Returns why NAME cannot name a hook with ARGUMENTS, or `None` when it can:
/// a name ends in `-hook`, for a hook called with no arguments, or in
/// `-functions`, for one called with some or run until a function answers.
pub(crate) fn misnamed(name: &str, arguments: &[String]) -> Option<String> {
    if name.ends_with("-hook") {
        if arguments.is_empty() {
            None
        } else {
            Some(format!(
                "{name} takes arguments: its name ends in -functions, not -hook"
            ))
        }
    } else if name.ends_with("-functions") {
        None
    } else {
        Some(format!(
            "{name} is not the name of a hook: it ends in -hook, or in -functions for one \
             with arguments"
        ))
    }
}

impl<B: BufferTrait> EditorState<B> {
    /// Returns what the hook NAME was declared as, or `None` when it was not.
    pub(crate) fn hook_declaration(&self, name: &str) -> Option<HookDeclaration> {
        self.modes(|modes| modes.hook_declaration(name))
    }

    /// Writes in the log what is wrong with adding a function to HOOK for
    /// MODE, `None` for every mode: a hook nobody has declared, which nothing
    /// may run, or a mode given for a hook that runs only the functions
    /// added for every mode. Nothing when all is well.
    pub(crate) fn check_hook_added(&self, hook: &str, mode: Option<&str>, function: &str) {
        match (self.hook_declaration(hook), mode) {
            (None, _) => self.log_diagnostic(&format!(
                "add-hook: no hook called {hook} is declared: {function} runs only if \
                 something runs {hook}"
            )),
            (Some(declared), Some(mode)) if declared.scope == HookScope::Global => self
                .log_diagnostic(&format!(
                    "add-hook: {hook} runs only the functions added for every mode, with nil: \
                     {function}, added for {mode}, will not run"
                )),
            _ => {}
        }
    }
}
