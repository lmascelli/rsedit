//! The modes' half of the facade: changing a buffer's major mode, changing a
//! grammar or a syntax table and saying so to the jobs, running hooks, and the
//! completion sources, file-name patterns and keymaps the modes hold.
//!
//! Design: `doc/architettura-editor.typ, <coppie>`.

use super::*;
use crate::buffer::BufferRole;
use crate::managers::{Admission, AutoMode, HookScope, PolicyOrigin, Refusal};

/// How far [`EditorState::run_hook_with`] goes through the functions of a
/// hook, and what it answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HookRun {
    /// Every function, whatever each returns; the answer is nil.
    All,
    /// Until one returns something other than nil, which is the answer; nil
    /// when none does.
    UntilSuccess,
    /// Until one returns nil, which is the answer; t when none does.
    UntilFailure,
}

/// The hook a minor mode runs, with the buffer current, each time it is
/// turned on or off there.
pub(crate) const MINOR_MODE_HOOK: &str = "minor-mode-hook";

/// What asking for a minor mode in a buffer came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum MinorModeOn {
    /// Turned on, and its hook run.
    TurnedOn,
    /// On already: nothing done.
    AlreadyOn,
    /// The buffer's role does not admit it: nothing done, and why.
    Refused(Refusal),
    /// No such buffer, or no such minor mode.
    Missing,
}

impl MinorModeOn {
    /// Returns whether the mode came on now: what `minor-mode-on` answers t
    /// for.
    pub(crate) fn turned_on(&self) -> bool {
        *self == MinorModeOn::TurnedOn
    }
}

impl<B: BufferTrait> EditorState<B> {
    /// Makes MODE the major mode of the buffer NAME, keeping what the buffer
    /// holds, and runs the mode's hooks when that is a change -- once the
    /// buffer's lock has been given back. The minor modes on go, with no hook
    /// run, all but `read-only-mode`, and those `minor-mode-enable` asks for in
    /// MODE come on.
    pub(crate) fn change_major_mode(&self, name: &str, mode: &str, env: &Arc<Env<EditorState<B>>>) {
        if self.set_buffer_major_mode(name, mode) {
            self.run_buffer_hook(name, "major-mode-hook", env);
            self.apply_minor_rules(name, env);
            self.run_buffer_hook(name, "after-change-major-mode-hook", env);
        }
    }

    /// Sets the major mode, returning whether it changed, before running any hooks.
    pub(super) fn set_buffer_major_mode(&self, name: &str, mode: &str) -> bool {
        self.with_buffer_mut(name, |buf| {
            if buf.current_mode == mode {
                return false;
            }
            buf.current_mode = mode.to_string();
            // A buffer that refuses changes goes on refusing them.
            buf.minor_modes
                .retain(|on| on.name == crate::buffer::READ_ONLY_MODE);
            buf.syntax.invalidate_from(buf.version, 0);
            buf.scan.get_mut().invalidate_from(buf.version, 0);
            // The text is the same, but what it means is not: everything
            // worked out about it is to be worked out again.
            buf.changed.emit();
            true
        }) == Some(true)
    }

    // ------------------------------------------------------------------
    // Minor modes
    // ------------------------------------------------------------------

    /// Turns the minor mode MINOR on in the buffer NAME, last of those on, and
    /// runs its `minor-mode-hook` with NAME current, once every lock is given
    /// back. Does nothing, and says why, when MINOR is on there already, when
    /// the buffer's role does not admit it -- the one place that is asked, for
    /// a command, a rule of `minor-mode-enable` and a global mode alike -- or
    /// when NAME or MINOR is not there.
    pub(crate) fn minor_mode_on(
        &self,
        name: &str,
        minor: &str,
        env: &Arc<Env<EditorState<B>>>,
    ) -> MinorModeOn {
        // The buffer's lock and the registry's one after the other, never one
        // inside the other: the role does not change, so reading it first
        // cannot go out of date.
        let Some((role, on)) =
            self.with_buffer(name, |buf| (buf.role(), buf.minor_mode_enabled(minor)))
        else {
            return MinorModeOn::Missing;
        };
        let Some((lighter, decision)) = self.modes(|modes| {
            modes
                .lighter_of(minor)
                .map(|lighter| (lighter, modes.minor_decision(role, minor)))
        }) else {
            return MinorModeOn::Missing;
        };
        if on {
            return MinorModeOn::AlreadyOn;
        }
        if !decision.admitted {
            return MinorModeOn::Refused(Refusal {
                minor: minor.to_string(),
                buffer: name.to_string(),
                role,
                by: decision.by,
            });
        }
        let turned = self.with_buffer_mut(name, |buf| {
            if buf.minor_modes.iter().any(|on| on.name == minor) {
                return false;
            }
            buf.minor_modes.push(crate::buffer::ActiveMinor {
                name: minor.to_string(),
                lighter,
            });
            true
        });
        match turned {
            Some(true) => {
                self.run_minor_mode_hook(name, minor, env);
                MinorModeOn::TurnedOn
            }
            Some(false) => MinorModeOn::AlreadyOn,
            None => MinorModeOn::Missing,
        }
    }

    /// Returns why the buffer NAME would not admit the minor mode MINOR, or
    /// `None` when it would, or there is no such buffer: what
    /// [`Self::minor_mode_on`] asks, for a caller that wants to know before
    /// asking for it, or to say why.
    pub(crate) fn minor_mode_refusal(&self, name: &str, minor: &str) -> Option<Refusal> {
        let role = self.with_buffer(name, |buf| buf.role())?;
        let decision = self.modes(|modes| modes.minor_decision(role, minor));
        (!decision.admitted).then(|| Refusal {
            minor: minor.to_string(),
            buffer: name.to_string(),
            role,
            by: decision.by,
        })
    }

    /// Makes ORIGIN say RULE of the minor mode MINOR in the buffers of ROLE,
    /// or forget what ORIGIN said there when RULE is `None` -- `inherit` --
    /// and returns whether that changed anything. A permit counts from the next time MINOR is asked for; where
    /// MINOR is on and is no longer admitted -- in ROLE or in a role that
    /// derives from it -- it is turned off, with its `minor-mode-hook` run as
    /// for any other way off. `minor-mode--distributed-policy` gives the
    /// rules of the modules the editor ships with, `set-minor-mode-policy`
    /// the user's.
    pub(crate) fn set_minor_policy(
        &self,
        role: BufferRole,
        minor: &str,
        origin: PolicyOrigin,
        rule: Option<Admission>,
        env: &Arc<Env<EditorState<B>>>,
    ) -> bool {
        let changed = self.modes_mut(|modes| match rule {
            Some(admission) => modes.set_minor_policy(role, minor, origin, admission),
            None => modes.clear_minor_policy(role, minor, origin),
        });
        if !changed {
            return false;
        }
        for name in self.buffer_names() {
            let on = self.with_buffer(&name, |buf| buf.minor_mode_enabled(minor));
            if on == Some(true) && self.minor_mode_refusal(&name, minor).is_some() {
                self.minor_mode_off(&name, minor, env);
            }
        }
        true
    }

    /// Turns the minor mode MINOR off in the buffer NAME, and runs its
    /// `minor-mode-hook` with NAME current. Returns false, doing nothing,
    /// when it was not on there.
    pub(crate) fn minor_mode_off(
        &self,
        name: &str,
        minor: &str,
        env: &Arc<Env<EditorState<B>>>,
    ) -> bool {
        let turned = self.with_buffer_mut(name, |buf| {
            let before = buf.minor_modes.len();
            buf.minor_modes.retain(|on| on.name != minor);
            buf.minor_modes.len() != before
        });
        if turned == Some(true) {
            self.run_minor_mode_hook(name, minor, env);
            return true;
        }
        false
    }

    /// Returns the minor modes on in the buffer NAME, in the order they were
    /// turned on; none for a buffer that is not there.
    pub(crate) fn minor_modes_of(&self, name: &str) -> Vec<String> {
        self.with_buffer(name, |buf| {
            buf.minor_modes.iter().map(|on| on.name.clone()).collect()
        })
        .unwrap_or_default()
    }

    /// Turns on in the buffer NAME every minor mode `minor-mode-enable` asks
    /// for in its major mode and the buffer's role admits. One the role keeps
    /// out is passed over without a word: nobody asked for it in this buffer.
    pub(crate) fn apply_minor_rules(&self, name: &str, env: &Arc<Env<EditorState<B>>>) {
        let Some(major) = self.with_buffer(name, |buf| buf.current_mode.clone()) else {
            return;
        };
        for minor in self.modes(|modes| modes.minors_for(&major)) {
            // Refused or on already, it is all the same here.
            let _ = self.minor_mode_on(name, &minor, env);
        }
    }

    /// Runs MINOR's own `minor-mode-hook`, and the one of every mode, with the
    /// buffer NAME current.
    fn run_minor_mode_hook(&self, name: &str, minor: &str, env: &Arc<Env<EditorState<B>>>) {
        let Some(previous) = self.set_current_buffer(name) else {
            return;
        };
        self.run_hook_of(minor, &[], MINOR_MODE_HOOK, env);
        self.set_current_buffer(&previous);
    }

    // ------------------------------------------------------------------
    // Completion sources: one list per mode, and one for every mode
    // ------------------------------------------------------------------

    /// Returns every completion source to try in MODE, from the highest
    /// priority down, and of one priority the mode's own before the global
    /// ones: in a Lisp buffer the interpreter's names are the good
    /// answer and the words of other buffers the fallback, and only the mode
    /// can say so.
    ///
    /// Copied out, since each is about to be called, and a source is Lisp.
    pub(crate) fn completion_sources(&self, mode: &str) -> Vec<ELispExp<B>> {
        self.modes(|modes| modes.completion_sources(mode))
    }

    /// Adds FUNCTION to MODE's sources, or to the global ones when MODE is
    /// `None`. False when MODE names no mode.
    pub(crate) fn add_completion_function(
        &self,
        mode: Option<&str>,
        function: ELispExp<B>,
    ) -> bool {
        self.modes_mut(|modes| modes.add_completion(mode, function))
    }

    /// Gives FUNCTION PRIORITY as a completion source: a buffer's sources are
    /// asked from the highest priority down.
    pub(crate) fn set_completion_priority(&self, function: ELispExp<B>, priority: f64) {
        self.modes_mut(|modes| modes.set_completion_priority(function, priority))
    }

    /// Returns the priority FUNCTION has as a completion source, 0 when it was
    /// never given one.
    pub(crate) fn completion_priority(&self, function: &ELispExp<B>) -> f64 {
        self.modes(|modes| modes.completion_priority(function))
    }

    /// Replaces MODE's sources, or the global ones, with FUNCTIONS: how a
    /// source is taken out, or the order changed --
    /// `(set-completion-functions nil (list ...))`.
    pub(crate) fn set_completion_functions(
        &self,
        mode: Option<&str>,
        functions: Vec<ELispExp<B>>,
        global: Option<bool>,
    ) -> bool {
        self.modes_mut(|modes| modes.set_completions(mode, functions, global))
    }

    /// Returns MODE's own sources, or the global ones, unmerged: `None` when
    /// MODE names no mode.
    pub(crate) fn completion_function_list(&self, mode: Option<&str>) -> Option<Vec<ELispExp<B>>> {
        self.modes(|modes| modes.completion_list(mode))
    }

    // ------------------------------------------------------------------
    // The mode a file opens in
    // ------------------------------------------------------------------

    /// Associates matching file paths with MODE and its optional FEATURE.
    pub(crate) fn add_auto_mode(
        &self,
        pattern: regex::Regex,
        mode: String,
        feature: Option<String>,
    ) {
        self.modes_mut(|modes| modes.add_auto_mode(pattern, AutoMode { mode, feature }));
    }

    /// Returns the mode a file at PATH opens in, if a pattern claims it.
    /// Matched against the whole path, so a pattern can name a directory as
    /// well as an extension.
    pub(crate) fn auto_mode_for(&self, path: &str) -> Option<AutoMode> {
        self.modes(|modes| modes.auto_mode_for(path))
    }

    /// Loads the selected rule's feature with the buffer current, then returns
    /// the live buffer name and the mode to assign to it.
    pub(crate) fn prepare_file_mode(
        &self,
        handle: &super::file_io::Handle<B>,
        path: &str,
        selection: AutoMode,
        env: &Arc<Env<Self>>,
    ) -> Option<(String, String)> {
        let name = self.file_handle_visiting(handle, path)?;
        let AutoMode { mode, feature } = selection;
        let Some(feature) = feature else {
            return Some((name, mode));
        };

        let previous = self.set_current_buffer(&name)?;
        let depth = self.call_frame_depth();
        let loaded = self.require(&feature, None, env);
        self.truncate_call_frames(depth);
        self.set_current_buffer(&previous);
        match loaded {
            Ok(value) if value.is_truthy() => {}
            Ok(_) => return None,
            Err(error) => {
                self.log_diagnostic(&format!(
                    "[ERROR] auto mode {mode} from {feature}: {error:?}"
                ));
                return None;
            }
        }
        if !self.modes(|modes| modes.get(&mode).is_some_and(|mode| !mode.is_minor())) {
            self.log_diagnostic(&format!(
                "[ERROR] {feature} did not define major mode {mode}"
            ));
            return None;
        }
        // Loading Lisp can rename, close or repoint the buffer.
        Some((self.file_handle_visiting(handle, path)?, mode))
    }

    // ------------------------------------------------------------------
    // Grammars and syntax tables
    // ------------------------------------------------------------------

    /// Defines MODE as MODE_NAME, replacing what was defined under that name.
    ///
    /// The replacement brings its own grammar -- an empty one, usually, since
    /// `make-mode` is the first line of a mode's file -- so for what is already
    /// coloured, this is a change of grammar.
    pub fn set_mode(&self, mode_name: &str, mode: MajorMode<B>) {
        self.modes_mut(|modes| {
            modes.insert(mode_name, mode);
            self.grammar_changed();
        });
    }

    /// Makes the mode NAME, empty; or, when there is one, keeps it with its
    /// keys, hooks and completion sources and starts its grammar and syntax
    /// table again. Returns whether it was there.
    ///
    /// Kept, because what other modules gave it -- electric-pair's hook, a
    /// key bound in `init.lisp` -- would otherwise go each time the mode's
    /// file is loaded again. The grammar and the table start again because
    /// the file builds them by adding to them, and loaded twice would add
    /// each rule twice; and, as for [`Self::set_mode`], what was coloured
    /// under the old grammar hears about it.
    pub(crate) fn make_mode(&self, name: &str) -> bool {
        self.modes_mut(|modes| {
            let existed = modes.edit(name, |mode| {
                mode.grammar = crate::modes::Grammar::default();
                mode.syntax_table = None;
            });
            if !existed {
                modes.insert(name, MajorMode::new(name));
            }
            self.grammar_changed();
            existed
        })
    }

    /// Makes NAME a minor mode, shown as LIGHTER, and returns whether it was
    /// there already; one that was keeps its keys and hooks.
    pub(crate) fn make_minor_mode(&self, name: &str, lighter: &str) -> bool {
        self.modes_mut(|modes| {
            let existed = modes.edit(name, |mode| mode.lighter = Some(lighter.to_string()));
            if !existed {
                let mut mode = MajorMode::new(name);
                mode.lighter = Some(lighter.to_string());
                modes.insert(name, mode);
            }
            existed
        })
    }

    /// Changes MODE's grammar with EDIT. False when there is no such mode.
    ///
    /// Every change of a grammar goes through here or [`Self::set_mode`],
    /// which move [`Self::grammar_epoch`] while the registry is still locked,
    /// so that nothing reads a grammar with the wrong edition, and emit
    /// `syntax-changed`.
    pub(crate) fn edit_grammar(&self, mode: &str, edit: impl FnOnce(&mut Grammar)) -> bool {
        self.modes_mut(|modes| {
            let found = modes.edit(mode, |found| edit(&mut found.grammar));
            if found {
                self.grammar_changed();
            }
            found
        })
    }

    /// Changes MODE's syntax table with EDIT, making one from the default when
    /// the mode has none. False when there is no such mode.
    ///
    /// Every change of a syntax table goes through here, and emits
    /// `syntax-changed`: what was scanned under the old table is out of date.
    /// The grammar epoch stays where it is, since no colouring reads the table.
    pub(crate) fn edit_syntax_table(
        &self,
        mode: &str,
        edit: impl FnOnce(&mut SyntaxTable),
    ) -> bool {
        self.modes_mut(|modes| {
            let found = modes.edit(mode, |found| {
                edit(found.syntax_table.get_or_insert_with(SyntaxTable::default))
            });
            if found {
                self.syntax_changed.emit();
            }
            found
        })
    }

    /// Returns which edition of the grammars is in force: how many times one
    /// has changed.
    pub(crate) fn grammar_epoch(&self) -> u64 {
        self.grammar_epoch.load(Ordering::Relaxed)
    }

    /// Moves the grammar epoch on, and emits `syntax-changed`. Called inside
    /// the modes' door, with the registry's write lock held, by the methods
    /// above: it takes no lock.
    fn grammar_changed(&self) {
        self.grammar_epoch.fetch_add(1, Ordering::Relaxed);
        self.syntax_changed.emit();
    }

    /// Returns MODE's syntax table, or the default one when it has none.
    pub(crate) fn syntax_table(&self, mode: &str) -> SyntaxTable {
        self.modes(|modes| modes.syntax_table(mode))
    }

    /// Returns the syntax table in force in the current buffer.
    pub(crate) fn current_syntax_table(&self) -> SyntaxTable {
        // The buffer's lock is given back before the registry's is taken.
        let mode = self.with_current_buffer(|buf| buf.current_mode.clone());
        self.syntax_table(&mode)
    }

    // ------------------------------------------------------------------
    // Hooks
    // ------------------------------------------------------------------

    /// Adds FUNCTION to the hook HOOK_NAME of every major mode.
    pub(crate) fn add_global_hook(&self, hook_name: &str, function: ELispExp<B>) {
        self.modes_mut(|modes| modes.add_global_hook(hook_name, function));
    }

    /// Runs the functions of the hook HOOK_NAME, the mode MODE_NAME's, then
    /// those of the minor modes on in the current buffer, then those of every
    /// mode, in the order they were added, each with no arguments, in a scope
    /// of [`Self::begin_command`]. One that fails is logged, and the others
    /// still run.
    pub(crate) fn run_hook(
        &self,
        mode_name: &str,
        hook_name: &str,
        env: &Arc<Env<EditorState<B>>>,
    ) {
        let minors = self.with_current_buffer(|buf| {
            buf.minor_modes
                .iter()
                .map(|on| on.name.clone())
                .collect::<Vec<_>>()
        });
        self.run_hook_of(mode_name, &minors, hook_name, env);
    }

    /// Runs the hook HOOK_NAME as [`Self::run_hook`] does, with MINORS for the
    /// minor modes: for a buffer no longer current, or no longer there.
    pub(crate) fn run_hook_of(
        &self,
        mode_name: &str,
        minors: &[String],
        hook_name: &str,
        env: &Arc<Env<EditorState<B>>>,
    ) {
        // Copied out, all of them in one acquisition, and the registry let go
        // before any of them runs: a hook may add a hook or define a key, which
        // needs the write lock this thread would otherwise be holding.
        let hooks = self.modes(|modes| modes.hooks_for(mode_name, minors, hook_name));
        self.call_hook_functions(hook_name, hooks, &[], HookRun::All, env);
    }

    /// Runs the hook HOOK_NAME, `pre-command-hook` or `post-command-hook`,
    /// as [`Self::run_hook`] does, except that a function that fails is
    /// taken off the hook, for the mode it was added for or for every mode,
    /// as Emacs does: these run at every key, and a function that fails once
    /// would most likely fail at every key after. The echo area says which,
    /// and the log has the whole error.
    pub(crate) fn run_command_hook(
        &self,
        mode_name: &str,
        hook_name: &str,
        env: &Arc<Env<EditorState<B>>>,
    ) {
        let minors = self.with_current_buffer(|buf| {
            buf.minor_modes
                .iter()
                .map(|on| on.name.clone())
                .collect::<Vec<_>>()
        });
        // Each with the mode it was added for: what taking it off needs.
        let entries = self.modes(|modes| modes.hook_entries(mode_name, &minors, hook_name));
        for (added_for, function) in entries {
            let _command = self.begin_command();
            let Err(e) = eval(&ELispExp::form(vec![function.clone()]), env.clone(), self) else {
                continue;
            };
            self.modes_mut(|modes| modes.remove_hook(added_for.as_deref(), hook_name, &function));
            let name = match &function {
                ELispExp::Symbol(name) => name.to_string(),
                other => format!("{other:?}"),
            };
            self.log_diagnostic(&format!(
                "Hook {hook_name} ({name}) failed, and is taken off it: {e:?}"
            ));
            self.set_echo_message(&format!(
                "Error in {hook_name} ({name}): {}; taken off the hook",
                super::log::error_text(&e)
            ));
        }
    }

    /// Runs the hook HOOK_NAME for the current buffer as `run-hooks` and its
    /// kin do: the functions of the buffer's modes and then those of every
    /// mode, or those of every mode alone for a hook declared
    /// [`HookScope::Global`], each called with ARGS, as far as HOW says.
    /// Returns what HOW says: nil for [`HookRun::All`].
    pub(crate) fn run_hook_with(
        &self,
        hook_name: &str,
        args: &[ELispExp<B>],
        how: HookRun,
        env: &Arc<Env<EditorState<B>>>,
    ) -> ELispExp<B> {
        let global = self
            .hook_declaration(hook_name)
            .is_some_and(|declared| declared.scope == HookScope::Global);
        let (mode, minors) = if global {
            (String::new(), Vec::new())
        } else {
            self.with_current_buffer(|buf| {
                let minors = buf.minor_modes.iter().map(|on| on.name.clone()).collect();
                (buf.current_mode.clone(), minors)
            })
        };
        let hooks = self.modes(|modes| modes.hooks_for(&mode, &minors, hook_name));
        self.call_hook_functions(hook_name, hooks, args, how, env)
    }

    /// Calls each of HOOKS, the functions of the hook HOOK_NAME, with ARGS,
    /// each in a scope of [`Self::begin_command`], as far as HOW says. One
    /// that fails is logged and passed over: it neither answers nor refuses.
    fn call_hook_functions(
        &self,
        hook_name: &str,
        hooks: Vec<ELispExp<B>>,
        args: &[ELispExp<B>],
        how: HookRun,
        env: &Arc<Env<EditorState<B>>>,
    ) -> ELispExp<B> {
        for hook in hooks {
            // Quoted: the arguments are values already, not forms to evaluate.
            let mut call = vec![hook.clone()];
            call.extend(
                args.iter()
                    .map(|arg| ELispExp::form(vec![ELispExp::symbol("quote".into()), arg.clone()])),
            );
            let _command = self.begin_command();
            match eval(&ELispExp::form(call), env.clone(), self) {
                Err(e) => self.log_diagnostic(&format!(
                    "Hook {hook_name} ({:?}) execution failed: {:?}",
                    hook, e
                )),
                Ok(answer) => match how {
                    HookRun::UntilSuccess if !answer.is_nil() => return answer,
                    HookRun::UntilFailure if answer.is_nil() => return answer,
                    _ => {}
                },
            }
        }
        match how {
            HookRun::UntilFailure => ELispExp::t(),
            HookRun::All | HookRun::UntilSuccess => ELispExp::nil(),
        }
    }

    // ------------------------------------------------------------------
    // The transient keymap, and the repeat keys
    // ------------------------------------------------------------------

    /// Installs MAP, consulted before every other keymap until it goes. See
    /// [`TransientKeymap`].
    pub(crate) fn set_transient_keymap(&self, map: TransientKeymap<B>) {
        self.modes_mut(|modes| modes.set_transient(map));
    }

    /// Takes the transient keymap down, if one is up: a command that ends one
    /// need not ask first.
    pub(crate) fn clear_transient_keymap(&self) {
        self.modes_mut(|modes| modes.clear_transient());
    }

    /// Returns what the transient keymap up is the question of, if anything.
    pub(crate) fn transient_owner(&self) -> Option<&'static str> {
        self.modes(|modes| modes.transient_owner())
    }

    /// Returns what the transient keymap wants shown, or an empty string when
    /// none is up.
    pub(crate) fn transient_message(&self) -> String {
        self.modes(|modes| modes.transient_message())
    }

    /// Returns whether a transient keymap is up: a one-key question waits
    /// for its answer, and a question of ssh's waits for it to go.
    pub(crate) fn transient_keymap_active(&self) -> bool {
        self.modes(|modes| modes.transient_active())
    }

    /// Returns whether a question whose answers are buttons is up: until it is
    /// answered the mouse is its own.
    pub(crate) fn dialog_is_open(&self) -> bool {
        self.modes(|modes| modes.dialog().is_some())
    }

    /// Returns whether something with a window of its own waits for an answer,
    /// the minibuffer or a question with buttons: a menu, a tab or a file
    /// from the front end waits with it, since the answer is about the buffer
    /// it was asked in.
    pub fn prompt_open(&self) -> bool {
        self.minibuffer_is_open() || self.dialog_is_open()
    }

    /// Lets COMMAND be repeated by pressing KEY alone after it.
    pub(crate) fn set_repeat_key(&self, command: &str, key: KeyEvent) {
        self.modes_mut(|modes| modes.set_repeat_key(command, key));
    }

    /// Returns the key that repeats COMMAND, if it has one.
    pub(super) fn repeat_key(&self, command: &str) -> Option<KeyEvent> {
        self.modes(|modes| modes.repeat_key(command))
    }
}
