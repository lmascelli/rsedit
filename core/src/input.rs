//! Keys and mouse events as the editor takes them in, how a key sequence is
//! written and read back, and keymaps: what a sequence is bound to, which
//! sequences lead to longer ones, and the transient maps consulted first. A
//! binding is a Lisp expression, `ELispExp`.
//!
//! Design: `doc/architettura-editor.typ, <tasti>`.
use crate::{ELispExp, buffer::BufferTrait};
use std::collections::{HashMap, HashSet};

/// A key, without its modifiers: a character, or one of the named keys.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum KeyCode {
    /// No key at all. Nothing in the editor or its front-ends makes one.
    None,
    Char(char),
    Backspace,
    Enter,
    Esc,
    Tab,
    Left,
    Right,
    Up,
    Down,
    /// The key that deletes forward, Delete or Del, as `<delete>` names it.
    Delete,
    Insert,
    Home,
    End,
    /// Page Up, which Emacs calls `<prior>`.
    PageUp,
    /// Page Down, which Emacs calls `<next>`.
    PageDown,
    /// A function key, F1 and on.
    F(u8),
    /// A button of the mouse going down, or a notch of its wheel, where a
    /// keymap is asked about it. The editor makes one from a [`MouseEvent`];
    /// no front-end sends one.
    Mouse(MouseKey),
}

/// What the mouse does that a keymap can bind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MouseKey {
    Button(MouseButton),
    /// The second left click of a pair.
    Double,
    WheelUp,
    WheelDown,
}

impl MouseKey {
    /// Every one of them, as a binding writes it: Emacs' names.
    const NAMES: [(MouseKey, &'static str); 6] = [
        (MouseKey::Button(MouseButton::Left), "<mouse-1>"),
        (MouseKey::Button(MouseButton::Middle), "<mouse-2>"),
        (MouseKey::Button(MouseButton::Right), "<mouse-3>"),
        (MouseKey::Double, "<double-mouse-1>"),
        (MouseKey::WheelUp, "<wheel-up>"),
        (MouseKey::WheelDown, "<wheel-down>"),
    ];

    /// Returns what KIND is in a keymap, or `None` for a drag and a release,
    /// which belong to the press before them.
    pub(crate) fn of(kind: MouseKind) -> Option<Self> {
        match kind {
            MouseKind::Down(button) => Some(MouseKey::Button(button)),
            MouseKind::ScrollUp => Some(MouseKey::WheelUp),
            MouseKind::ScrollDown => Some(MouseKey::WheelDown),
            MouseKind::Up(_) | MouseKind::Drag(_) => None,
        }
    }

    fn name(self) -> &'static str {
        Self::NAMES
            .iter()
            .find(|(key, _)| *key == self)
            .map_or("<none>", |(_, name)| name)
    }

    fn named(name: &str) -> Option<Self> {
        Self::NAMES
            .iter()
            .find(|(_, known)| *known == name)
            .map(|(key, _)| *key)
    }
}

/// The highest function key a binding can name: as far as a keyboard or a
/// terminal goes.
const LAST_FUNCTION_KEY: u8 = 35;

/// Which button, for the events that have one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MouseButton {
    Left,
    Middle,
    Right,
}

/// What the mouse did.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MouseKind {
    Down(MouseButton),
    Up(MouseButton),
    Drag(MouseButton),
    ScrollUp,
    ScrollDown,
}

/// A mouse event, in cells of the frame: what a front-end hands to
/// `handle_mouse_event`.
///
/// # Examples
///
/// ```
/// use rsedit_core::{KeyModifiers, MouseButton, MouseEvent, MouseKind};
///
/// // A left click on the third cell of the first row.
/// let click = MouseEvent {
///     kind: MouseKind::Down(MouseButton::Left),
///     column: 2,
///     row: 0,
///     modifiers: KeyModifiers::default(),
/// };
/// assert_eq!(click.kind, MouseKind::Down(MouseButton::Left));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MouseEvent {
    pub kind: MouseKind,
    /// Zero-based cell coordinates within the frame.
    pub column: u16,
    pub row: u16,
    pub modifiers: KeyModifiers,
}

/// The modifiers held down with a key or a mouse event.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct KeyModifiers {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}

/// A key and its modifiers: what a front-end hands to `handle_key_event`.
///
/// # Examples
///
/// ```
/// use rsedit_core::{KeyCode, KeyEvent, KeyModifiers};
///
/// // C-x, as a front-end builds it.
/// let ctrl_x = KeyEvent {
///     code: KeyCode::Char('x'),
///     modifiers: KeyModifiers { ctrl: true, ..KeyModifiers::default() },
/// };
/// assert_ne!(ctrl_x, KeyEvent::new(KeyCode::Char('x')));
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct KeyEvent {
    pub code: KeyCode,
    pub modifiers: KeyModifiers,
}

impl KeyEvent {
    /// Creates CODE, with no modifiers.
    pub fn new(code: KeyCode) -> Self {
        Self {
            code,
            modifiers: KeyModifiers::default(),
        }
    }

    /// Returns whether this is C-g, which a front end's reader hands to the
    /// editor's [`crate::QuitHandle`] before it is a key.
    pub fn is_quit(&self) -> bool {
        self.code == KeyCode::Char('g')
            && self.modifiers
                == KeyModifiers {
                    ctrl: true,
                    ..KeyModifiers::default()
                }
    }

    /// Returns whether a terminal sends this key too, and not another in its
    /// place: with Control, the letters, the space and the named keys but
    /// Return, Tab, Escape and Backspace. The table in the `keymaps' manual
    /// page says what arrives instead of the others.
    ///
    /// C-i and C-m, which arrive as Tab and Return, count as sent: what is
    /// bound to one is bound to the key it arrives as too. A click with Shift
    /// does not: most terminals keep it for a selection of their own.
    pub(crate) fn arrives_from_a_terminal(&self) -> bool {
        if matches!(self.code, KeyCode::Mouse(_)) {
            return !self.modifiers.shift;
        }
        if !self.modifiers.ctrl {
            return !(self.modifiers.shift && self.code == KeyCode::Enter);
        }
        match self.code {
            KeyCode::Char(c) => c == ' ' || c.is_ascii_lowercase(),
            KeyCode::Enter | KeyCode::Tab | KeyCode::Esc | KeyCode::Backspace => false,
            _ => true,
        }
    }
}

/// Returns KEYS as a binding writes them and the echo area shows them:
/// `C-x C-f`. The inverse of `parse_key_sequence`, so a half-typed sequence
/// is spelt as the binding that completes it was written.
pub fn describe_keys(keys: &[KeyEvent]) -> String {
    keys.iter().map(describe_key).collect::<Vec<_>>().join(" ")
}

/// Returns KEY as a binding writes it.
fn describe_key(key: &KeyEvent) -> String {
    let mut out = String::new();
    if key.modifiers.ctrl {
        out.push_str("C-");
    }
    if key.modifiers.alt {
        out.push_str("M-");
    }
    // Only ever set on a key that is not a character: a frontend folds Shift
    // into the character itself, so `A` is never spelt `S-a`.
    if key.modifiers.shift {
        out.push_str("S-");
    }
    out.push_str(&match key.code {
        KeyCode::Char(' ') => "<space>".to_string(),
        KeyCode::Char(c) => c.to_string(),
        KeyCode::Backspace => "<backspace>".to_string(),
        KeyCode::Enter => "<ret>".to_string(),
        KeyCode::Esc => "<esc>".to_string(),
        KeyCode::Tab => "<tab>".to_string(),
        KeyCode::Left => "<left>".to_string(),
        KeyCode::Right => "<right>".to_string(),
        KeyCode::Up => "<up>".to_string(),
        KeyCode::Down => "<down>".to_string(),
        KeyCode::Delete => "<delete>".to_string(),
        KeyCode::Insert => "<insert>".to_string(),
        KeyCode::Home => "<home>".to_string(),
        KeyCode::End => "<end>".to_string(),
        KeyCode::PageUp => "<prior>".to_string(),
        KeyCode::PageDown => "<next>".to_string(),
        KeyCode::F(n) => format!("<f{n}>"),
        KeyCode::Mouse(key) => key.name().to_string(),
        KeyCode::None => "<none>".to_string(),
    });
    out
}

/// Returns the keys of a binding written as SEQ: one or more keys, separated
/// by spaces.
///
/// A part that does not parse fails the whole sequence: binding `C-x` when
/// `"C-x C-"` was written would define a prefix that swallows the real binding
/// underneath it.
pub(crate) fn parse_key_sequence(seq: &str) -> Option<Vec<KeyEvent>> {
    let parts: Vec<&str> = seq.split_whitespace().collect();
    if parts.is_empty() {
        return None;
    }
    let keys: Vec<KeyEvent> = parts.iter().filter_map(|part| parse_key(part)).collect();
    if keys.len() != parts.len() {
        return None;
    }
    Some(keys)
}

/// Returns the key written as SEQ: any of the modifiers `C-`, `M-` and `S-`,
/// in any order, each once, then a key name.
///
/// `M-C-x` is `C-M-x`, as in Emacs. With a character, `S-` is its capital,
/// since that is how a shifted character arrives -- `C-S-a` is `C-A` -- and
/// with a character that has none it is no key; with a named key, `S-<tab>`,
/// it is Shift held.
pub(crate) fn parse_key(seq: &str) -> Option<KeyEvent> {
    let mut modifiers = KeyModifiers::default();
    let mut rest = seq;
    // A prefix only where something follows it: `C--` is Control and `-`.
    while rest.len() > 2 {
        let Some(prefix) = rest.get(..2) else { break };
        let held = match prefix {
            "C-" => &mut modifiers.ctrl,
            "M-" => &mut modifiers.alt,
            "S-" => &mut modifiers.shift,
            _ => break,
        };
        if *held {
            // `C-C-x` says Control twice, which is a mistake, not a key.
            return None;
        }
        *held = true;
        rest = &rest[2..];
    }

    let key_code = match rest {
        "<ret>" | "<Return>" => KeyCode::Enter,
        "<esc>" | "<Escape>" => KeyCode::Esc,
        "tab" | "<tab>" | "<Tab>" => KeyCode::Tab,
        // What terminals call Shift-Tab, accepted under that name too.
        "<backtab>" => {
            modifiers.shift = true;
            KeyCode::Tab
        }
        "<backspace>" => KeyCode::Backspace,
        // Spelt out because a bare space is impossible to see in a key name,
        // and `C-<space>` is how `set-mark` is bound.
        "<space>" | " " => KeyCode::Char(' '),
        "<up>" => KeyCode::Up,
        "<down>" => KeyCode::Down,
        "<left>" => KeyCode::Left,
        "<right>" => KeyCode::Right,
        // Emacs' names first, and the names on the keys too.
        "<delete>" | "<deletechar>" => KeyCode::Delete,
        "<insert>" => KeyCode::Insert,
        "<home>" => KeyCode::Home,
        "<end>" => KeyCode::End,
        "<prior>" | "<pageup>" => KeyCode::PageUp,
        "<next>" | "<pagedown>" => KeyCode::PageDown,
        s if function_key(s).is_some() => KeyCode::F(function_key(s)?),
        s if MouseKey::named(s).is_some() => KeyCode::Mouse(MouseKey::named(s)?),
        s if s.chars().count() == 1 => {
            let c = s.chars().next()?;
            if modifiers.shift {
                // The capital, which is what arrives: no Shift left over.
                let mut upper = c.to_uppercase();
                let capital = upper.next().filter(|u| *u != c && upper.next().is_none())?;
                modifiers.shift = false;
                KeyCode::Char(capital)
            } else {
                KeyCode::Char(c)
            }
        }
        _ => return None,
    };

    Some(KeyEvent {
        code: key_code,
        modifiers,
    })
}

/// Returns the number of the function key NAME writes, `<f1>` to `<f35>`.
fn function_key(name: &str) -> Option<u8> {
    let digits = name.strip_prefix("<f")?.strip_suffix('>')?;
    // Digits only, and no leading zero: `<f01>` is not a name anybody writes,
    // and parsing would quietly take `+1` too.
    if digits.is_empty() || digits.starts_with('0') || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits
        .parse::<u8>()
        .ok()
        .filter(|n| (1..=LAST_FUNCTION_KEY).contains(n))
}

/// Key sequences bound to Lisp expressions, the prefixes that lead to them,
/// and two fallbacks: one for plain characters, one for any key.
///
/// The prefixes are kept rather than searched for, since every key asks
/// whether its sequence begins a binding; and one `insert` records both, so a
/// binding can never be left out of reach behind a prefix nobody registered.
#[derive(Clone, Debug)]
pub struct Keymap<B: BufferTrait> {
    bindings: HashMap<Vec<KeyEvent>, ELispExp<B>>,
    prefixes: HashSet<Vec<KeyEvent>>,
    character_handler: Option<ELispExp<B>>,
    key_handler: Option<ELispExp<B>>,
}

impl<B: BufferTrait> Default for Keymap<B> {
    fn default() -> Self {
        Self {
            bindings: HashMap::new(),
            prefixes: HashSet::new(),
            character_handler: None,
            key_handler: None,
        }
    }
}

impl<B: BufferTrait> Keymap<B> {
    /// Creates an empty keymap.
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the fallback for unmodified characters, if this map has one.
    pub fn character_handler(&self) -> Option<&ELispExp<B>> {
        self.character_handler.as_ref()
    }

    /// Sets the fallback for unmodified characters, Unicode included, or
    /// removes it when HANDLER is nil. This map's bindings and prefixes come
    /// before it.
    pub fn set_character_handler(&mut self, handler: ELispExp<B>) {
        self.character_handler = (!handler.is_nil()).then_some(handler);
    }

    /// Returns the fallback for every key this map leaves unbound, if it has
    /// one.
    pub fn key_handler(&self) -> Option<&ELispExp<B>> {
        self.key_handler.as_ref()
    }

    /// Sets the fallback for a single key, with or without modifiers, that
    /// this map neither binds nor begins a binding with, or removes it when
    /// HANDLER is nil. For an unmodified character the character handler,
    /// when there is one, comes first.
    pub fn set_key_handler(&mut self, handler: ELispExp<B>) {
        self.key_handler = (!handler.is_nil()).then_some(handler);
    }

    /// Returns what KEYS runs: its binding or, for a single key that begins
    /// no binding, a fallback called with it -- the character handler with
    /// an unmodified character, the key handler with the key as
    /// [`describe_keys`] writes it. The mouse goes to neither: a click no map
    /// binds does what a click does.
    pub fn binding(&self, keys: &[KeyEvent]) -> Option<ELispExp<B>> {
        if let Some(binding) = self.get(keys) {
            return Some(binding.clone());
        }
        let [event] = keys else {
            return None;
        };
        if self.is_prefix(keys) || matches!(event.code, KeyCode::Mouse(_)) {
            return None;
        }
        let character = match event.code {
            KeyCode::Char(c) if !event.modifiers.ctrl && !event.modifiers.alt => Some(c),
            _ => None,
        };
        let (handler, argument) = match (character, &self.character_handler) {
            (Some(c), Some(handler)) => (handler, c.to_string()),
            _ => (self.key_handler.as_ref()?, describe_key(event)),
        };
        Some(match handler {
            ELispExp::Symbol(name) => ELispExp::form(vec![
                ELispExp::symbol(name.to_string()),
                ELispExp::string(argument),
            ]),
            other => ELispExp::form(vec![
                ELispExp::symbol("funcall".into()),
                ELispExp::form(vec![ELispExp::symbol("quote".into()), other.clone()]),
                ELispExp::string(argument),
            ]),
        })
    }

    /// Binds KEYS to AST, and registers every proper prefix of KEYS: not the
    /// sequence itself, which a lookup finds with `get` first anyway.
    pub fn insert(&mut self, keys: Vec<KeyEvent>, ast: ELispExp<B>) {
        for len in 1..keys.len() {
            self.prefixes.insert(keys[..len].to_vec());
        }
        self.bindings.insert(keys, ast);
    }

    /// Binds a single key.
    pub fn insert_key(&mut self, key: KeyEvent, ast: ELispExp<B>) {
        self.insert(vec![key], ast);
    }

    /// Removes the binding of KEYS, and the prefixes only it needed. Returns
    /// whether there was one.
    pub fn remove(&mut self, keys: &[KeyEvent]) -> bool {
        if self.bindings.remove(keys).is_none() {
            return false;
        }
        // Built again from what is left: a prefix may be shared by other
        // bindings, and taking one away is rare.
        self.prefixes = self
            .bindings
            .keys()
            .flat_map(|keys| (1..keys.len()).map(move |len| keys[..len].to_vec()))
            .collect();
        true
    }

    /// Returns what KEYS is bound to, if it is a complete binding.
    pub fn get(&self, keys: &[KeyEvent]) -> Option<&ELispExp<B>> {
        self.bindings.get(keys)
    }

    /// Returns whether KEYS begins some longer binding, and so is worth
    /// waiting on rather than reporting as undefined.
    pub fn is_prefix(&self, keys: &[KeyEvent]) -> bool {
        self.prefixes.contains(keys)
    }

    /// Returns every binding in the map, in no particular order: whatever
    /// shows them sorts them.
    pub fn iter(&self) -> impl Iterator<Item = (&Vec<KeyEvent>, &ELispExp<B>)> {
        self.bindings.iter()
    }

    /// Returns how many bindings there are.
    pub fn len(&self) -> usize {
        self.bindings.len()
    }

    /// Returns whether there are none.
    pub fn is_empty(&self) -> bool {
        self.bindings.is_empty()
    }

    /// Replace the executable bindings and their derived prefixes.
    ///
    /// Character and key handlers belong to the keymap itself
    /// and survive recompilation of its configured bindings.
    pub fn replace_bindings(&mut self, compiled: Self) {
        self.bindings = compiled.bindings;
        self.prefixes = compiled.prefixes;
    }
}

/// Fills KEYMAPS with the bindings written in Rust: the keys whose meaning is
/// printed on them, `C-g`, `M-x`, and `self-insert` as the character handler,
/// for every character typed alone. They are enough to correct an `init.lisp`
/// that loads no module, `M-x` opening and saving it; keys that are a matter
/// of taste, `C-x C-s` among them, come from `common-keymaps.lisp` and the
/// modules. `init.lisp` can change or take away each of these too.
pub fn fill_default_keymaps<B: BufferTrait>(keymaps: &mut Keymap<B>) {
    let none = KeyModifiers::default();
    let ctrl = KeyModifiers { ctrl: true, ..none };
    let alt = KeyModifiers { alt: true, ..none };
    for (code, modifiers, command) in [
        (KeyCode::Char('x'), alt, "command-execute-prompt"),
        (KeyCode::Char('g'), ctrl, "keyboard-quit"),
        (KeyCode::Left, none, "backward-char"),
        (KeyCode::Right, none, "forward-char"),
        // By visual rows where the buffer wraps.
        (KeyCode::Up, none, "move-previous-line"),
        (KeyCode::Down, none, "move-next-line"),
        (KeyCode::Home, none, "move-beginning-of-line"),
        (KeyCode::End, none, "move-end-of-line"),
        (KeyCode::Home, ctrl, "beginning-of-buffer"),
        (KeyCode::End, ctrl, "end-of-buffer"),
        (KeyCode::PageUp, none, "scroll-down-command"),
        (KeyCode::PageDown, none, "scroll-up-command"),
        // `indent.lisp` takes Return over, and `parens.lisp` the two that
        // delete.
        (KeyCode::Enter, none, "newline"),
        (KeyCode::Tab, none, "indent-for-tab-command"),
        (KeyCode::Backspace, none, "delete-backward-char"),
        (KeyCode::Delete, none, "delete-char"),
    ] {
        keymaps.insert_key(
            KeyEvent { code, modifiers },
            ELispExp::form(vec![ELispExp::symbol(command.into())]),
        );
    }

    // Every character typed alone -- `a`, `è`, `€` -- is inserted: the
    // character handler, as `(define-key nil "<char>" 'self-insert)` would
    // set it, and not a binding for each, since there are too many to bind
    // one by one. A binding of one of them, here or in a mode, still wins.
    // The call made, `(self-insert "x")`, carries its own argument; the
    // prefix argument is added to it when the command runs.
    keymaps.set_character_handler(ELispExp::symbol("self-insert".into()));
}

// ---------------------------------------------------------------------------
// Transient keymaps
// ---------------------------------------------------------------------------

/// What a transient keymap does with a key it does not bind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OnUnbound {
    /// Swallows it, and stays up until one of its own keys takes it down: a
    /// map that asks a question, which must bind an answer meaning "stop",
    /// `C-g` included.
    Refuse,

    /// Goes away, and lets the key through to the keymaps underneath: a map
    /// that offers something, as a bare `o` after `C-x o` does.
    Release,

    /// Lets the key through, and stays up: a map that filters, as the
    /// completion strip does, which is typed at while it narrows. It still has
    /// to bind a way out.
    Pass,
}

/// A keymap consulted before every other, for as long as it is installed: a
/// question ("press `y` or `n`") or an offer ("press `o` again"). Its answers
/// are ordinary commands, bound as everything else is.
///
/// An [`OnUnbound::Release`] map has no exit hook: it goes away inside key
/// resolution, with the sequence still locked, where the interpreter must not
/// be called. A map with a session behind it names it in `owner`, and the
/// session is ended once the key has been handled, when its map is no longer
/// the one up: `query-replace`'s question is such a map.
#[derive(Clone, Debug)]
pub struct TransientKeymap<B: BufferTrait> {
    pub keymap: Keymap<B>,
    pub on_unbound: OnUnbound,
    /// What to show while the map is live -- `[o]` for a repeat map, a question
    /// for a modal one. Empty to show nothing.
    pub message: String,
    /// What the map is the question of, when something stays open behind it
    /// and has to end with it; `None` for a map that leaves nothing behind.
    pub owner: Option<&'static str>,
    /// The buttons the answers are shown as, in a window of their own; `None`
    /// for a map whose message goes to the echo area.
    pub dialog: Option<Dialog<B>>,
}

/// A question whose answers are buttons, to press with the mouse or with the
/// keys of the map it belongs to: it lives as long as the map does, so that a
/// question answered, replaced or taken down leaves no window behind.
#[derive(Clone, Debug)]
pub struct Dialog<B: BufferTrait> {
    pub question: String,
    /// Each button's label, and what pressing it runs.
    pub buttons: Vec<(String, ELispExp<B>)>,
    /// Which of them Return presses.
    pub selected: usize,
    /// Which of them was selected to begin with.
    first: usize,
    /// The answer being typed out, where one letter is not enough to give it.
    typed: String,
}

impl<B: BufferTrait> Dialog<B> {
    /// Returns QUESTION with BUTTONS, the one at SELECTED selected.
    pub fn new(question: String, buttons: Vec<(String, ELispExp<B>)>, selected: usize) -> Self {
        Self {
            question,
            buttons,
            selected,
            first: selected,
            typed: String::new(),
        }
    }

    /// Selects the button COUNT after the one selected, round the ends, and
    /// forgets what was being typed.
    pub fn select_next(&mut self, count: isize) {
        let buttons = self.buttons.len().max(1) as isize;
        self.selected = (self.selected as isize + count % buttons).rem_euclid(buttons) as usize;
        self.typed.clear();
    }

    /// Takes one more letter of an answer typed out, or takes the last one
    /// back with `None`: the button whose label has been typed whole is
    /// selected, and until one is, the first selected.
    pub fn type_letter(&mut self, letter: Option<char>) {
        match letter {
            Some(letter) => self.typed.extend(letter.to_lowercase()),
            None => drop(self.typed.pop()),
        }
        self.selected = self.typed_button().unwrap_or(self.first);
    }

    /// Returns the button whose label is what has been typed.
    fn typed_button(&self) -> Option<usize> {
        self.buttons
            .iter()
            .position(|(label, _)| label.to_lowercase() == self.typed)
    }

    /// Returns what pressing the selected button runs, or `None` when what
    /// has been typed is no answer: it is forgotten, to be typed again.
    pub fn press(&mut self) -> Option<ELispExp<B>> {
        if !self.typed.is_empty() && self.typed_button().is_none() {
            self.typed.clear();
            return None;
        }
        self.buttons
            .get(self.selected)
            .map(|(_, form)| form.clone())
    }
}

impl<B: BufferTrait> TransientKeymap<B> {
    /// Returns a map offering KEY, which runs COMMAND and offers it again: not
    /// rebuilt by the command, but reinstalled after every command that has a
    /// repeat key.
    pub fn repeating(key: KeyEvent, command: &str) -> Self {
        let mut keymap = Keymap::new();
        keymap.insert_key(key.clone(), ELispExp::symbol(command.into()));
        Self {
            keymap,
            on_unbound: OnUnbound::Release,
            message: format!("[{}]", describe_keys(&[key])),
            owner: None,
            dialog: None,
        }
    }
}
