//! From a key to a command: the sequence being typed, the keymaps that resolve
//! it, the prefix argument's reader, the help key, and a sequence captured
//! instead of run.
//!
//! Design: `doc/architettura-editor.typ, <tasto>`.

use super::mouse::mouse_form;
use super::*;

/// The variable naming what is waiting to be told the next key sequence, and
/// nil when nothing is.
///
/// Setting it is what arms a capture: one fact in one place, which Lisp reads
/// and sets like any other variable, for one lookup per key.
pub const KEY_CAPTURE_FUNCTION: &str = "*key-capture-function*";

/// The variable naming the key that opens help, and that, half-way through a
/// sequence, asks what the prefix so far goes on with. Read only once a
/// sequence has turned out to be bound to nothing.
pub const HELP_KEY: &str = "help-key";

/// What `help-key` is when nothing says otherwise.
const DEFAULT_HELP_KEY: &str = "C-h";

/// The function asked to describe a prefix. Without a help module it is not
/// there, and a prefix followed by the help key is undefined like any other
/// sequence: the feature missing, not broken.
const DESCRIBE_PREFIX: &str = "describe-prefix-keys";

/// The keys typed so far of a sequence that is not yet a whole binding, and
/// where the hint about them stands.
///
/// One lock for the two, so that the hint cannot outlive its keys: whatever
/// ends or lengthens the sequence passes through [`Self::push`] or
/// [`Self::clear`], which settle the hint too.
#[derive(Default)]
pub(super) struct PendingKeys {
    keys: Vec<KeyEvent>,
    hint: PrefixHint,
    // A module may read a prefix as several commands. Its keys describe
    // the hint only: never prepend them to input or record them twice.
    plugin: Option<PluginHint>,
}

struct PluginHint {
    keys: Vec<KeyEvent>,
    entries: Vec<(String, String)>,
}

/// Where the hint of the sequence pending stands.
#[derive(Default)]
enum PrefixHint {
    /// There is no sequence pending.
    #[default]
    Inactive,
    /// Waits `prefix-hint-delay` from the last key in the sequence.
    Unasked(Instant),
    /// Not asked, and to be asked at once: the shorter sequence this one grew
    /// from had a hint on screen, which would otherwise go and come back.
    Following,
    /// Asked: the text to show, empty when there is none.
    Answered(String),
}

impl PrefixHint {
    fn due_in(&self, now: Instant, delay: Duration) -> Option<Duration> {
        match self {
            Self::Inactive | Self::Answered(_) => None,
            Self::Unasked(since) => {
                Some(delay.saturating_sub(now.saturating_duration_since(*since)))
            }
            Self::Following => Some(Duration::ZERO),
        }
    }
}

impl PendingKeys {
    /// Returns the keys typed so far.
    fn keys(&self) -> &[KeyEvent] {
        &self.keys
    }

    fn hint_keys(&self) -> &[KeyEvent] {
        self.plugin.as_ref().map_or(&self.keys, |hint| &hint.keys)
    }

    /// Adds EVENT to the sequence. A hint about the shorter sequence no longer
    /// holds, and one on screen is followed at once.
    fn push(&mut self, event: KeyEvent, now: Instant) {
        self.plugin = None;
        self.keys.push(event);
        self.hint = match &self.hint {
            PrefixHint::Answered(text) if !text.is_empty() => PrefixHint::Following,
            _ => PrefixHint::Unasked(now),
        };
    }

    /// Ends the sequence, and its hint with it.
    fn clear(&mut self) {
        self.plugin = None;
        self.keys.clear();
        self.hint = PrefixHint::Inactive;
    }
}

/// What the keymaps say of the sequence typed so far.
enum Bound<B: BufferTrait> {
    /// Run this.
    Command(ELispExp<B>),
    /// Part of a longer sequence: the keys are kept.
    Prefix,
    /// Bound to nothing, and nothing is to be said: a transient map's
    /// `Refuse`.
    Refused,
    /// Bound to nothing: say so.
    Unbound,
}

/// What to do once a sequence has resolved.
enum Dispatch<B: BufferTrait> {
    /// Run this.
    Run(ELispExp<B>),
    /// Nothing to do, and nothing to say.
    Nothing,
    /// Bound to nothing. Whether that is a question or a mistake is the
    /// caller's to tell, since it needs the environment.
    Unbound {
        /// The whole sequence, written as a binding is.
        described: String,
        /// The sequence without its last key, when that much is a live prefix:
        /// `C-x` and then the help key asks about `C-x`. `None` when the
        /// sequence was going nowhere from its start.
        prefix: Option<String>,
        /// The key that ended it.
        last: KeyEvent,
    },
}

/// What a click or a notch of the wheel came to in the keymaps.
pub(super) enum MouseBinding<B: BufferTrait> {
    /// Run this, which the key is bound to.
    Run(ELispExp<B>, KeyEvent),
    /// Nothing more to do: it began a sequence, or ended one bound to nothing,
    /// or was given to what was waiting for a key.
    Taken,
}

/// Returns the modes whose keymaps are BUF's: see
/// [`EditorState::keymap_modes`].
fn keymaps_of<B: BufferTrait>(buf: &Buffer<B>) -> Vec<String> {
    let mut names = Vec::with_capacity(2 + buf.minor_modes.len());
    if let Some(ELispExp::Symbol(name) | ELispExp::String(name)) =
        buf.data::<ELispExp<B>>("lisp:local-keymap")
        && name.as_str() != "nil"
    {
        names.push(name.to_string());
    }
    names.extend(buf.minor_modes.iter().rev().map(|on| on.name.clone()));
    names.push(buf.current_mode.clone());
    names
}

impl<B: BufferTrait> EditorState<B> {
    /// Returns the keymaps of the buffer the keys are typed into, the ones
    /// after the transient keymap: the buffer's local keymap, when
    /// `set-local-keymap` gave it one, then its minor modes', the one turned
    /// on last first, then its major mode's.
    ///
    /// The buffer is read, and let go, before the modes are taken: buffers
    /// come before modes.
    pub(crate) fn keymap_modes(&self) -> Vec<String> {
        self.with_current_buffer(keymaps_of)
    }

    /// Returns the same of the buffer WINDOW shows, which is where a click is
    /// looked up; `None` when there is no such window.
    fn keymap_modes_in(&self, window: WindowId) -> Option<Vec<String>> {
        let name = self.windows(|windows| windows.buffer_of(window))?;
        self.with_buffer(&name, keymaps_of)
    }

    /// Returns whether the transient keymap up binds EVENT itself, and so
    /// claims it from the prefix argument's reader: C-- in the offer C-x C--
    /// leaves, which makes the text smaller again, as in Emacs, where a
    /// transient map is looked in before `negative-argument' is found.
    fn transient_key_claims(&self, event: &KeyEvent) -> bool {
        self.modes(|registry| {
            registry
                .transient()
                .is_some_and(|map| map.keymap.get(std::slice::from_ref(event)).is_some())
        })
    }

    /// Returns whether the buffer's local keymap binds EVENT itself, and so
    /// claims it from the prefix argument's reader.
    ///
    /// Asked below the transient keymap, where the local keymap is: a map that
    /// refuses the key does not stop the buffer from claiming it from the
    /// reader, and then refuses it itself.
    fn local_key_claims(&self, event: &KeyEvent) -> bool {
        let names = self.keymap_modes();
        let modes: Vec<&str> = names.iter().map(String::as_str).collect();
        self.modes(|registry| registry.binding_below_transient(&modes, std::slice::from_ref(event)))
            .is_some_and(|binding| binding.source == crate::managers::BindingSource::Local)
    }

    /// Returns what KEYS would run if typed now, and the keymap it comes from.
    ///
    /// The walk the editor itself takes -- see [`Modes::binding_for`] -- so
    /// that what this reports and what would happen agree. `None` when nothing
    /// would run, a sequence that only starts a longer one included.
    pub(crate) fn key_binding(&self, keys: &[KeyEvent]) -> Option<Binding<B>> {
        self.key_binding_in(&self.keymap_modes(), keys)
    }

    /// Returns the same where the keymaps of the modes NAMES are in force.
    fn key_binding_in(&self, names: &[String], keys: &[KeyEvent]) -> Option<Binding<B>> {
        let modes: Vec<&str> = names.iter().map(String::as_str).collect();
        self.modes(|registry| registry.binding_for(&modes, keys))
    }

    /// Returns whether KEYS start a longer binding, where the keymaps of the
    /// modes NAMES are in force.
    fn key_is_prefix_in(&self, names: &[String], keys: &[KeyEvent]) -> bool {
        let modes: Vec<&str> = names.iter().map(String::as_str).collect();
        self.modes(|registry| registry.is_prefix(&modes, keys))
    }

    /// Returns every binding in force in the current buffer, sorted, each
    /// sequence once.
    pub(crate) fn key_bindings(&self) -> Vec<Binding<B>> {
        let names = self.keymap_modes();
        let modes: Vec<&str> = names.iter().map(String::as_str).collect();
        self.modes(|registry| registry.bindings(&modes))
    }

    /// Returns what a character no map binds runs in the current buffer, and
    /// from which map. See [`Modes::character_binding`].
    pub(crate) fn character_binding(&self) -> Option<(ELispExp<B>, BindingSource)> {
        let names = self.keymap_modes();
        let modes: Vec<&str> = names.iter().map(String::as_str).collect();
        self.modes(|registry| registry.character_binding(&modes))
    }

    /// Offers the repeat key of the command TYPED has just run, if it has one,
    /// as a `Release` keymap that binds the key to the command.
    ///
    /// Run after every key that ran a command, so that a command reached by
    /// its repeat key offers it again.
    fn install_repeat_keymap(&self, typed: &KeyEvent) {
        let command = self.commands(|commands| commands.last_name());
        let command = command.as_deref().map(String::as_str);
        // Only when TYPED is the key offered, modifiers aside: `u` after
        // `C-x u`, `d` after `M-d`. After `C-z`, which is pressed again to undo
        // again, `u` is the first letter of a word.
        let Some(key) = command
            .and_then(|name| self.repeat_key(name))
            .filter(|key| key.code == typed.code)
        else {
            // Nothing to offer, and nothing to take down: a `Release` map has
            // gone already, when key resolution handed the key on, which is
            // what ends a run of `C-x o o o`. Taking a map down here would be
            // wrong: a `Refuse` map, a question, is answered by its own
            // commands, and this runs after each of them.
            return;
        };
        // Nor in place of a filter, the completion strip, or a question: the
        // repeat key would take their keys away while they are still up.
        if self.transient_holds_keys() {
            return;
        }
        self.set_transient_keymap(TransientKeymap::repeating(
            key,
            command.expect("a repeat key was found, so there is a command"),
        ));
    }

    /// Returns whether the transient keymap up, if one is, is a filter or a
    /// question, `Pass` or `Refuse`, whose keys an offer put up in its place
    /// would take away while it is still being typed at or answered.
    pub(crate) fn transient_holds_keys(&self) -> bool {
        matches!(
            self.modes(|registry| registry.transient().map(|map| map.on_unbound)),
            Some(OnUnbound::Pass | OnUnbound::Refuse)
        )
    }

    /// Abandons what is half-typed: a key sequence, a prefix argument.
    ///
    /// What `keyboard-quit` does to the keys. A command already running is
    /// stopped by C-g before it is a key: keys are handled on the thread that
    /// runs commands, between one command and the next, and the front end's
    /// reader asks its [`crate::QuitHandle`] first (@interruzione).
    pub(crate) fn abandon_pending_input(&self) {
        self.pending_keys
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
        self.clear_prefix_argument();
    }

    /// Schedule a hint without changing what the next keystroke runs.
    pub(crate) fn set_plugin_hint(&self, keys: Vec<KeyEvent>, entries: Vec<(String, String)>) {
        let now = self.work.now();
        let mut pending = self
            .pending_keys
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !pending.keys.is_empty() {
            return;
        }
        if entries.is_empty() {
            pending.clear();
        } else {
            pending.plugin = Some(PluginHint { keys, entries });
            pending.hint = PrefixHint::Unasked(now);
        }
    }

    pub(crate) fn plugin_hint_entries(&self, keys: &[KeyEvent]) -> Vec<(String, String)> {
        let pending = self
            .pending_keys
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        pending
            .plugin
            .as_ref()
            .filter(|hint| hint.keys == keys)
            .map(|hint| hint.entries.clone())
            .unwrap_or_default()
    }

    /// Returns how long until the sequence typed part-way is to be asked about,
    /// or `None` when nothing is to be: no sequence, no
    /// `prefix-hint-function`, or an answer for this sequence already.
    pub(super) fn prefix_hint_due_in(&self, env: &Arc<Env<EditorState<B>>>) -> Option<Duration> {
        prefix_hint_function(env)?;
        let delay = prefix_hint_delay(env);
        let now = self.work.now();
        self.pending_keys
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .hint
            .due_in(now, delay)
    }

    /// Asks `prefix-hint-function` about the sequence typed part-way, when it
    /// is due -- it has waited `prefix-hint-delay`, or grew from one with a
    /// hint on screen -- and keeps the answer for the frames to come, until
    /// the sequence ends or grows. Returns whether it asked.
    ///
    /// The function is called with no lock held, as a command is: it reads
    /// the keymaps, and may fail, which the log is told.
    pub(super) fn ask_prefix_hint(&self, env: &Arc<Env<EditorState<B>>>) -> bool {
        let Some(function) = prefix_hint_function(env) else {
            return false;
        };
        let delay = prefix_hint_delay(env);
        let (columns, rows) = {
            let size = |name: &str, fallback: f64| match env.get_variable(name) {
                Some(ELispExp::Number(n)) if n.is_finite() && n >= 1.0 => n,
                _ => fallback,
            };
            let columns = size("frame-width", 80.0);
            let height = size("frame-height", 24.0);
            (columns, echo_area_limit(env, height as usize) as f64)
        };
        let now = self.work.now();
        let keys = {
            let pending = self
                .pending_keys
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if pending.hint.due_in(now, delay) != Some(Duration::ZERO) {
                return false;
            }
            pending.hint_keys().to_vec()
        };
        let arguments = [
            ELispExp::string(describe_keys(&keys)),
            ELispExp::number(columns),
            ELispExp::number(rows),
        ];
        let text = {
            let _command = self.begin_command();
            match call_callable(&function, &arguments, env.clone(), self) {
                Ok(ELispExp::String(text)) => text.to_string(),
                Ok(_) => String::new(),
                Err(why) => {
                    let backtrace = self.take_backtrace_suffix();
                    self.log_diagnostic(&format!(
                        "[ERROR] {PREFIX_HINT_FUNCTION}: {why:?}{backtrace}"
                    ));
                    String::new()
                }
            }
        };
        let mut pending = self
            .pending_keys
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // An answer is about the keys it was asked with: kept only while they
        // are still the ones pending. A failure is kept as nothing to show, so
        // that it is not asked again until the sequence changes.
        if pending.hint_keys() != keys.as_slice() {
            return false;
        }
        pending.hint = PrefixHint::Answered(text);
        true
    }

    /// Returns what `prefix-hint-function` said of the sequence typed
    /// part-way, or an empty string when it said nothing, or nothing is
    /// pending.
    pub(super) fn prefix_hint(&self) -> String {
        let pending = self
            .pending_keys
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match &pending.hint {
            PrefixHint::Answered(text) if !pending.hint_keys().is_empty() => text.clone(),
            _ => String::new(),
        }
    }

    /// Returns what the editor is part-way through reading, written as a
    /// binding is and ending in a dash for the key to come: `C-u 4 C-x-`.
    ///
    /// The argument and the sequence together, since they compose: one without
    /// the other would misreport what the next key does.
    pub(crate) fn pending_input(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        if let Some(arg) = self.prefix_argument() {
            parts.push(arg.describe());
        }
        let pending = self
            .pending_keys
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !pending.hint_keys().is_empty() {
            parts.push(describe_keys(pending.hint_keys()));
        }
        if parts.is_empty() {
            return String::new();
        }
        format!("{}-", parts.join(" "))
    }

    /// Adds EVENT to the sequence being typed, where the keymaps of the modes
    /// NAMES are in force, and returns what to do: run a
    /// command; nothing, when more keys are to come or the key was refused;
    /// or report a sequence bound to nothing. The sequence is cleared unless
    /// it is a prefix.
    ///
    /// It returns rather than dispatching: a key that only lengthens a
    /// sequence is not a command, and must not reach the undo group, the flags
    /// rolled over or `last-command`, which are all past the point where this
    /// returns.
    fn resolve_key_sequence(&self, event: KeyEvent, names: &[String]) -> Dispatch<B> {
        let now = self.work.now();
        let mut pending = self
            .pending_keys
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        pending.push(event, now);

        let current_modes: Vec<&str> = names.iter().map(String::as_ref).collect();

        // One acquisition answers the whole question: the transient keymap,
        // the buffer's, and the global one.
        let mut release_transient = false;
        let bound = self.modes(|modes| {
            // A transient keymap comes before every other, for as long as it is
            // installed. See `TransientKeymap`.
            if let Some(map) = modes.transient() {
                let hit = map.keymap.binding(pending.keys());
                let prefix = map.keymap.is_prefix(pending.keys());
                match (hit, prefix, map.on_unbound) {
                    (Some(ast), _, _) => return Bound::Command(ast),
                    // Part-way through one of the map's own sequences.
                    (None, true, _) => return Bound::Prefix,
                    // Refused, and nothing said: the map's message is in the
                    // frame, and anything written to the echo area would be
                    // drawn under it.
                    (None, false, OnUnbound::Refuse) => return Bound::Refused,
                    // Handed on, and the map stays: the key goes on to the
                    // keymaps below, and the map is asked again next time --
                    // how the completion strip is typed at without its
                    // swallowing the letter or going away.
                    (None, false, OnUnbound::Pass) => {}
                    // Handed on, and the map goes: the key goes on as though
                    // the map had never been there, which makes the offer free
                    // to ignore. Taken down once this lock is given back, since
                    // that needs the write side.
                    (None, false, OnUnbound::Release) => release_transient = true,
                }
            }

            let hit = modes.binding_below_transient(&current_modes, pending.keys());
            let prefix = modes.is_prefix_below_transient(&current_modes, pending.keys());
            match (hit, prefix) {
                (Some(binding), _) => Bound::Command(binding.target),
                (None, true) => Bound::Prefix,
                (None, false) => Bound::Unbound,
            }
        });
        if release_transient {
            // The bindings of a map nobody can reach would stay until the next
            // map came.
            self.clear_transient_keymap();
        }

        // What the keymaps had to say is said, and their lock given back:
        // reporting writes the echo area, under none of it.
        let described = describe_keys(pending.keys());
        // The sequence without its last key, when that much leads somewhere:
        // worked out now, while the keys are at hand, so that `C-x` and then
        // the help key is a question about `C-x`.
        let reaching_past = match (&bound, pending.keys().len()) {
            (Bound::Unbound, len) if len >= 2 => {
                let prefix = pending.keys()[..len - 1].to_vec();
                self.modes(|modes| modes.is_prefix(&current_modes, &prefix))
                    .then(|| describe_keys(&prefix))
            }
            _ => None,
        };
        let last = pending.keys().last().cloned();
        if !matches!(bound, Bound::Prefix) {
            pending.clear();
        }
        drop(pending);

        match bound {
            Bound::Command(ast) => Dispatch::Run(ast),
            // Nothing to say: the sequence is in `pending_input`, which the
            // frame carries, and which does not expire as a message does.
            Bound::Prefix | Bound::Refused => Dispatch::Nothing,
            Bound::Unbound => match last {
                Some(last) => Dispatch::Unbound {
                    described,
                    prefix: reaching_past,
                    last,
                },
                None => Dispatch::Nothing,
            },
        }
    }

    /// Returns whether KEY is the last key of `help-key`: a help key of two
    /// keys -- `C-c h`, for a terminal that sends Backspace as `C-h` -- still
    /// has one key to press half-way through a sequence.
    ///
    /// Asked only of a sequence already bound to nothing, so the variable is
    /// read on a mistyped key and never on a typed one.
    fn is_help_key(&self, key: &KeyEvent, env: &Arc<Env<EditorState<B>>>) -> bool {
        let spelling = match env.get_variable(HELP_KEY) {
            Some(ELispExp::String(text)) => text.to_string(),
            _ => DEFAULT_HELP_KEY.to_string(),
        };
        crate::input::parse_key_sequence(&spelling)
            .and_then(|keys| keys.last().cloned())
            .is_some_and(|help| &help == key)
    }

    /// Reads the next key sequence and hands it to WATCHER instead of running
    /// it, as (WATCHER KEYS TARGET SOURCE): KEYS written as a binding is,
    /// TARGET the form that would have run, quoted, or nil, and SOURCE the
    /// name of the keymap it came from, or nil when nothing is bound.
    ///
    /// The sequence goes down the real resolution -- the same pending keys, so
    /// that a half-typed `C-x` shows as always, and the same questions of the
    /// same keymaps -- and turns aside only where it would be run: what a key
    /// does has one true answer, the one the editor would act on.
    ///
    /// The keymaps are those of the modes NAMES. UNBOUND is the command a
    /// click runs by itself, TARGET with the SOURCE `mouse` when no keymap
    /// binds it.
    fn capture_key_sequence(
        &self,
        event: KeyEvent,
        names: &[String],
        unbound: Option<&str>,
        watcher: ELispExp<B>,
        env: &Arc<Env<EditorState<B>>>,
    ) {
        let now = self.work.now();
        let mut pending = self
            .pending_keys
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        pending.push(event, now);
        let keys = pending.keys().to_vec();
        let described = describe_keys(&keys);

        // `C-u`, `M-3` or `M--` reaches no keymap, since the argument's reader
        // takes it first, and that is what is worth reporting. Asked with the
        // reader's own predicate, so that the two agree.
        let prefix_argument = keys.len() == 1
            && Commands::<B>::is_prefix_argument_key(&keys[0])
            && !self.local_key_claims(&keys[0]);

        let binding = if prefix_argument {
            None
        } else {
            self.key_binding_in(names, &keys)
        };
        if binding.is_none() && !prefix_argument && self.key_is_prefix_in(names, &keys) {
            // Part-way through a sequence: the keys are kept, and the next one
            // awaited, as the editor would.
            return;
        }
        pending.clear();
        drop(pending);
        let unbound = unbound.filter(|_| keys.len() == 1);

        // Disarmed before the watcher runs: a watcher that opens a buffer,
        // prompts or fails must not leave the next key captured too.
        env.set_root_variable(KEY_CAPTURE_FUNCTION.into(), ELispExp::nil());

        let source = match (&binding, prefix_argument) {
            (Some(binding), _) => ELispExp::string(binding.source.name().to_string()),
            (None, true) => ELispExp::string("prefix-argument".to_string()),
            (None, false) if unbound.is_some() => ELispExp::string("mouse".to_string()),
            (None, false) => ELispExp::nil(),
        };
        let target = match &binding {
            // Quoted, and as data: the target is a form like `(find-file)`, the
            // watcher wants the form and not the file it would open, and a
            // keymap holds syntax, which the Lisp given it could not take
            // apart. See `binding_form`.
            Some(binding) => ELispExp::form(vec![
                ELispExp::symbol("quote".into()),
                risp::form_to_data(&binding.target),
            ]),
            None => unbound.map_or_else(ELispExp::nil, |command| {
                ELispExp::form(vec![
                    ELispExp::symbol("quote".into()),
                    ELispExp::proper_list(vec![ELispExp::symbol(command.into())]),
                ])
            }),
        };
        self.run_command_form(
            ELispExp::form(vec![
                ELispExp::symbol("funcall".into()),
                // Quoted too: a watcher named by a symbol --
                // `(read-key-sequence 'describe-this)` -- would otherwise be
                // evaluated as a variable, and fail as unbound. A lambda
                // passed by value works either way.
                ELispExp::form(vec![ELispExp::symbol("quote".into()), watcher]),
                ELispExp::string(described),
                target,
                source,
            ]),
            env,
        );
    }

    /// Handles a key pressed: the host calls it for each key event, in order,
    /// on the thread that runs the commands.
    ///
    /// The key is offered to a capture, if one is armed, then to the prefix
    /// argument's reader, then to the keymaps; what it completes runs as a
    /// command. A keyboard macro being recorded gets the key wherever it is
    /// used up, even when it runs nothing.
    pub fn handle_key_event(&self, event: KeyEvent, env: &Arc<Env<EditorState<B>>>) {
        self.note_input_activity();
        if event.modifiers.ctrl && event.code == KeyCode::Char('g') {
            self.finish_tracking(env);
        }
        // A password that has expired is overwritten at the next key, rather
        // than kept until the cache is next looked at.
        self.passwords_mut(|cache| {
            if !cache.is_empty() {
                cache.purge(std::time::Instant::now());
            }
        });
        // A plugin prefix lives for one key. When the plugin extends it,
        // follow an already visible hint without another delay.
        let (in_sequence, previous) = {
            let mut pending = self
                .pending_keys
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let previous = pending.plugin.take().and_then(|hint| {
                let shown = matches!(&pending.hint, PrefixHint::Answered(text) if !text.is_empty());
                pending.clear();
                shown.then_some(hint.keys)
            });
            (!pending.keys.is_empty(), previous)
        };
        self.dispatch_key_event(event, in_sequence, env);
        if let Some(keys) = previous {
            let mut pending = self
                .pending_keys
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if pending
                .plugin
                .as_ref()
                .is_some_and(|hint| hint.keys.starts_with(&keys))
            {
                pending.hint = PrefixHint::Following;
                drop(pending);
                self.ask_prefix_hint(env);
            }
        }
        // After the key, whatever it did, and outside its resolution: a
        // question it took down may leave a session behind.
        self.end_replace_left_behind();
    }

    /// Returns whether EVENT, typed into a search's prompt, ends the search: a
    /// key it does not use, which is neither a character, typed into the
    /// pattern, nor bound by the prompt's own keymaps, `isearch-mode`'s among
    /// them. `C-n`, the arrows, `M-x`, and `C-x`, the start of a sequence.
    fn ends_isearch(&self, event: &KeyEvent) -> bool {
        if !self.isearch_active()
            || self.with_current_buffer(|buf| buf.current_mode != "isearch-mode")
        {
            return false;
        }
        if matches!(event.code, crate::input::KeyCode::Char(_))
            && !event.modifiers.ctrl
            && !event.modifiers.alt
        {
            return false;
        }
        !self
            .key_binding(std::slice::from_ref(event))
            .is_some_and(|binding| binding.source != BindingSource::Global)
    }

    /// Handles EVENT for [`Self::handle_key_event`]: everything a key does.
    fn dispatch_key_event(
        &self,
        event: KeyEvent,
        in_sequence: bool,
        env: &Arc<Env<EditorState<B>>>,
    ) {
        // Something is waiting to be told the next sequence instead of having
        // it run. See `capture_key_sequence`.
        if let Some(watcher) = env.get_variable(KEY_CAPTURE_FUNCTION)
            && watcher.is_truthy()
        {
            // Recorded though it runs no command, which is why a macro records
            // keys and not commands: `zap-to-char` reads its character this
            // way, and a recorder of commands would replay a wait for a
            // character that never came.
            self.record_keys(std::slice::from_ref(&event), None);
            self.capture_key_sequence(event, &self.keymap_modes(), None, watcher, env);
            return;
        }

        // The prefix argument's reader comes next, unless the transient
        // keymap or the buffer's own claims the key, or a sequence has begun:
        // a key the reader takes -- C-u, M-3, M-- -- is not a command, and
        // reaches no keymap, but a C-u after C-c is the second key of C-c C-u,
        // as in Emacs.
        if !in_sequence
            && !(Commands::<B>::is_prefix_argument_key(&event)
                && (self.transient_key_claims(&event) || self.local_key_claims(&event)))
            && self.read_prefix_argument(&event)
        {
            // Recorded too: without it a macro would replay `C-u 5 C-n` as a
            // bare `C-n`.
            self.record_keys(std::slice::from_ref(&event), None);
            return;
        }

        // A key the search does not use ends it as Return does, and then does
        // what it does in the buffer searched, as in Emacs: `C-s foo C-n` goes
        // to the line after the match.
        if !in_sequence && self.ends_isearch(&event) {
            // The argument typed before the key, `C-u 3 C-n`, is the key's,
            // and the confirm, a command too, would use it up.
            let argument = self.prefix_argument();
            self.run_command_form(ELispExp::symbol("minibuffer-confirm".into()), env);
            self.set_prefix_argument(argument);
        }

        // The keys of the sequence this one completes, read before resolving
        // it, which uses them up: a recorder wants the sequence whole, so that
        // `C-x )` is one thing to leave out rather than two.
        let mut sequence = self.pending_key_events();
        sequence.push(event.clone());

        // A key may be a whole binding, the start of a longer one, or neither:
        // see `resolve_key_sequence`.
        let ast = match self.resolve_key_sequence(event.clone(), &self.keymap_modes()) {
            Dispatch::Run(ast) => {
                self.record_keys(&sequence, command_named_by(&ast).as_deref());
                ast
            }
            // Part of a sequence: its keys are pending, and arrive with the one
            // that completes it. A hint on screen follows the sequence now,
            // before the frame: drawn after it, the echo area would shrink and
            // grow again.
            Dispatch::Nothing => {
                self.ask_prefix_hint(env);
                return;
            }
            Dispatch::Unbound {
                described,
                prefix,
                last,
            } => {
                // A prefix and then the help key is a question -- what does
                // `C-x` go on with? -- which a command of the help module
                // answers. Without one the sequence is undefined like any
                // other: the feature absent, not broken.
                if let Some(prefix) = prefix
                    && self.is_help_key(&last, env)
                    && env.get_function(DESCRIBE_PREFIX).is_some()
                {
                    self.run_command_form(
                        ELispExp::form(vec![
                            ELispExp::symbol(DESCRIBE_PREFIX.into()),
                            ELispExp::string(prefix),
                        ]),
                        env,
                    );
                } else {
                    // Recorded though it does nothing: a macro does what was
                    // pressed, and a replay that left the mistake out would
                    // differ from the recording without saying so.
                    self.record_keys(&sequence, None);
                    self.set_echo_message(&format!("{described} is undefined"));
                    self.log_diagnostic(&format!("[INFO] Keymap not bound {described}"));
                }
                return;
            }
        };

        if self.run_binding(ast, &event, env) {
            self.install_repeat_keymap(&event);
        }
    }

    /// Runs AST, what EVENT is bound to, and returns whether it could.
    fn run_binding(
        &self,
        mut ast: ELispExp<B>,
        event: &KeyEvent,
        env: &Arc<Env<EditorState<B>>>,
    ) -> bool {
        // A key bound to a lambda calls it, with no arguments, since a key has
        // none to give.
        if let ELispExp::Lambda(ref lambda) = ast {
            if lambda.params.len() != 0 {
                self.log_diagnostic(&format!("Keymap {event:?} associated to a lambda with some parameters. Associate it to a lambda with 0 parameters."));
                return false;
            } else {
                ast = ELispExp::form(vec![ELispExp::symbol("funcall".into()), ast]);
            }
        }

        self.run_command_form(ast, env);
        true
    }

    /// Takes KEY, a button of the mouse pressed or a notch of its wheel turned
    /// at CLICK, to the keymaps, as a key typed there would be, and returns
    /// what it came to; `None` when the mouse is to do what it does by itself,
    /// which is the command UNBOUND.
    ///
    /// The keymaps are those of the buffer under the pointer. The second click
    /// of a pair that they do not bind is asked about as one more first click,
    /// as in Emacs. A click that nothing binds still ends a sequence begun and
    /// an offer up, as a key does; the wheel leaves both: it is turned to look
    /// before the next key.
    pub(super) fn mouse_binding(
        &self,
        key: KeyEvent,
        click: Click,
        unbound: Option<&str>,
        env: &Arc<Env<EditorState<B>>>,
    ) -> Option<MouseBinding<B>> {
        let names = self.keymap_modes_in(WindowId(click.window))?;
        let wheel = matches!(
            key.code,
            KeyCode::Mouse(MouseKey::WheelUp | MouseKey::WheelDown)
        );
        let pending = self.pending_key_events();
        let single = KeyEvent {
            code: KeyCode::Mouse(MouseKey::Button(MouseButton::Left)),
            modifiers: key.modifiers,
        };
        let again = (key.code == KeyCode::Mouse(MouseKey::Double)).then_some(single);
        if self.windows(|w| w.floating().iter().any(|f| f.window.id.0 == click.window)) {
            use crate::managers::BindingSource;
            let modes: Vec<_> = names.iter().map(String::as_str).collect();
            for candidate in std::iter::once(key.clone()).chain(again) {
                let mut keys = pending.clone();
                keys.push(candidate.clone());
                if let Some(binding) = self.modes(|m| m.binding_below_transient(&modes, &keys))
                    && matches!(binding.source, BindingSource::Mode | BindingSource::Minor)
                {
                    if !pending.is_empty() { self.abandon_pending_input(); }
                    return Some(MouseBinding::Run(binding.target, candidate));
                }
            }
            return None;
        }
        let bound = std::iter::once(key.clone()).chain(again).find(|key| {
            let mut keys = pending.clone();
            keys.push(key.clone());
            self.key_binding_in(&names, &keys).is_some() || self.key_is_prefix_in(&names, &keys)
        });
        if bound.is_none() && wheel {
            return None;
        }

        if let Some(watcher) = env.get_variable(KEY_CAPTURE_FUNCTION)
            && watcher.is_truthy()
        {
            self.capture_key_sequence(bound.unwrap_or(key), &names, unbound, watcher, env);
            return Some(MouseBinding::Taken);
        }
        if let Some(key) = bound {
            return Some(match self.resolve_key_sequence(key.clone(), &names) {
                Dispatch::Run(ast) => MouseBinding::Run(ast, key),
                Dispatch::Nothing | Dispatch::Unbound { .. } => {
                    self.ask_prefix_hint(env);
                    MouseBinding::Taken
                }
            });
        }
        if !pending.is_empty() {
            self.abandon_pending_input();
            let mut keys = pending;
            keys.push(key);
            self.set_echo_message(&format!("{} is undefined", describe_keys(&keys)));
            return Some(MouseBinding::Taken);
        }
        let offered = self.modes(|modes| {
            modes
                .transient()
                .is_some_and(|map| map.on_unbound == OnUnbound::Release)
        });
        if offered {
            self.clear_transient_keymap();
            self.end_replace_left_behind();
        }
        None
    }

    /// Runs AST, which KEY pressed at CLICK is bound to.
    ///
    /// A command that asks for the place with `e` is given it, and does what
    /// it wants with point. Any other is about what was clicked, as
    /// `lsp-find-definition` is, so a click puts point there first. The wheel
    /// moves neither point nor the focus, whatever it is bound to.
    pub(super) fn run_mouse_binding(
        &self,
        ast: ELispExp<B>,
        key: &KeyEvent,
        click: Click,
        env: &Arc<Env<EditorState<B>>>,
    ) {
        let takes_place = command_named_by(&ast)
            .and_then(|name| self.command_specs(&name))
            .is_some_and(|specs| specs.contains(&ArgSpec::Click));
        let button = match key.code {
            KeyCode::Mouse(MouseKey::Button(button)) => Some(button),
            KeyCode::Mouse(MouseKey::Double) => Some(MouseButton::Left),
            _ => None,
        };
        // A right click in the selection keeps it, bound or not.
        let keeps = button == Some(MouseButton::Right)
            && self.in_active_region(WindowId(click.window), click.line, click.column);
        if button.is_some() && !takes_place && !keeps {
            // The argument typed before the click is the command's.
            let argument = self.prefix_argument();
            self.run_command_form(mouse_form("mouse-set-point", &click.values()), env);
            self.set_prefix_argument(argument);
        }
        self.windows_mut(|w| w.left_command = button == Some(MouseButton::Left));
        self.set_click(Some(click));
        self.run_binding(ast, key, env);
        self.set_click(None);
        self.windows_mut(|w| w.left_command = false);
        self.end_replace_left_behind();
    }

    /// Inserts TEXT, a bracketed paste, as one command: one undo group, one
    /// `post-command-hook`, and no `post-self-insert-hook`.
    ///
    /// The terminal says a paste is a paste, and typed key by key it would be
    /// undone a character at a time, and paired bracket by bracket. At a
    /// password prompt TEXT goes into the password instead, without its line
    /// breaks; in a terminal's buffer, whose text is never shown, to the
    /// program, as its keys do; while a question has its buttons up it goes
    /// nowhere, as a key that is no answer does not.
    pub fn handle_paste(&self, text: String, env: &Arc<Env<EditorState<B>>>) {
        if text.is_empty() {
            return;
        }
        self.note_input_activity();
        if self.dialog_is_open() {
            return;
        }
        // Into the password, at a password prompt, and not as a command: a
        // command's form, with the text in it, is kept as the last one run.
        if crate::feature::password::is_password_prompt(self) {
            let mut text = text;
            crate::primitives::password::insert_typed(self, env, &text);
            crate::feature::password::wipe_string(&mut text);
            return;
        }
        let text = match crate::primitives::edits::normalize_line_endings(&text) {
            std::borrow::Cow::Owned(normalized) => normalized,
            std::borrow::Cow::Borrowed(_) => text,
        };
        let command = match self.current_terminal() {
            Some(_) => "term-send-string",
            None => "insert-pasted-text",
        };
        self.run_command_form(
            ELispExp::form(vec![
                ELispExp::symbol(command.into()),
                ELispExp::string(text),
            ]),
            env,
        );
    }

    /// Returns the keys of the sequence being typed. Cloned out: the one
    /// caller is on the key path, and takes the same lock again to resolve the
    /// sequence.
    fn pending_key_events(&self) -> Vec<KeyEvent> {
        self.pending_keys
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .keys()
            .to_vec()
    }
}

/// Returns the command a key's binding names, if it names one: a bare symbol,
/// or a form whose head is one. The shapes `run_command_form` reads for the
/// command it runs; here they decide whether a recorder keeps the keys.
pub(super) fn command_named_by<B: BufferTrait>(ast: &ELispExp<B>) -> Option<String> {
    match ast {
        ELispExp::Symbol(name) => Some(name.to_string()),
        ELispExp::Form(items) => items.first().and_then(|head| match head {
            ELispExp::Symbol(name) => Some(name.to_string()),
            _ => None,
        }),
        _ => None,
    }
}
