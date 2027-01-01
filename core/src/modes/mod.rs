//! What a major mode is, and how its text is read: the grammar that colours
//! it, the syntax table that says what its characters mean, and the scanner
//! that reads the table to find its expressions.
//!
//! Design: `doc/architettura-editor.typ, <modi>`.
use crate::{
    ELispExp,
    buffer::BufferTrait,
    input::{KeyEvent, Keymap},
    keymap::{CompiledKeymap, KeymapDefinition, ModeKeymapExtensions},
};
use std::collections::HashMap;

pub mod grammar;
pub mod sexp;
pub mod syntax_table;
pub use grammar::{Grammar, SyntaxRegion, SyntaxRule, SyntaxSpan, SyntaxState, highlight_line};
pub use syntax_table::{CommentStyle, StringStyle, SyntaxClass, SyntaxTable};

/// A mode: the keymap, grammar, hooks, completion sources and syntax table
/// of the buffers in it, under the mode's name. A major mode is what a buffer
/// is in, one at a time; a minor mode, one with a lighter, is turned on and
/// off in a buffer on top of it, and lends it its keymap and its hooks.
#[derive(Clone, Debug)]
pub struct MajorMode<B: BufferTrait> {
    /// The name the mode is registered and asked for under.
    pub name: String,
    /// The mode's bindings, consulted before the global ones.
    pub keymaps: Keymap<B>,
    /// Named prefixes rooted in this mode alone, and their current expansion.
    pub(crate) prefixes: KeymapDefinition<B>,
    pub(crate) expanded_prefixes: Option<CompiledKeymap<B>>,
    /// Commands contributed by this mode to named keymaps.
    pub(crate) keymap_extensions: ModeKeymapExtensions<B>,
    /// Executable bindings obtained by expanding this mode's
    /// contributions through the current global prefix paths.
    pub(crate) expanded_extensions: Keymap<B>,
    /// How this mode colours its language. See [`Grammar`].
    pub grammar: Grammar,
    /// The functions of each of the mode's hooks, by the hook's name.
    pub hooks: HashMap<String, Vec<ELispExp<B>>>,
    /// Where completions come from in a buffer in this mode, tried before the
    /// global ones. See `crate::primitives::completion`.
    pub completion_functions: Vec<ELispExp<B>>,
    /// Whether the global sources are asked after the mode's own: false for a
    /// mode whose sources are all a buffer in it is to be completed from.
    pub completion_global: bool,
    /// What the scanner reads to find this mode's expressions, or `None` for
    /// the default table.
    pub syntax_table: Option<SyntaxTable>,
    /// For a minor mode, what the status line shows while it is on, which may
    /// be empty; `None` for a major mode.
    pub lighter: Option<String>,
}

impl<B: BufferTrait> MajorMode<B> {
    /// Returns a mode called NAME with nothing of its own: no bindings,
    /// grammar, hooks or completion sources, and the default syntax table.
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_string(),
            keymaps: Keymap::new(),
            prefixes: KeymapDefinition::new(),
            expanded_prefixes: None,
            keymap_extensions: ModeKeymapExtensions::default(),
            expanded_extensions: Keymap::new(),
            grammar: Grammar::default(),
            hooks: HashMap::new(),
            completion_functions: Vec::new(),
            completion_global: true,
            syntax_table: None,
            lighter: None,
        }
    }

    /// Returns whether this is a minor mode.
    pub fn is_minor(&self) -> bool {
        self.lighter.is_some()
    }

    /// Whether any binding of this mode continues beyond KEYS.
    pub fn is_key_prefix(&self, keys: &[KeyEvent]) -> bool {
        self.keymaps.is_prefix(keys)
            || self.expanded_extensions.is_prefix(keys)
            || self
                .expanded_prefixes
                .as_ref()
                .is_some_and(|map| map.keymap.is_prefix(keys))
    }

    /// Resolve a key sequence within this mode.
    ///
    /// Direct bindings take precedence over named extensions.
    /// Fallback handlers apply only when no explicit binding
    /// or pending prefix claims the key.
    pub fn key_binding(&self, keys: &[KeyEvent], allow_fallback: bool) -> Option<ELispExp<B>> {
        if let Some(command) = self.keymaps.get(keys) {
            return Some(command.clone());
        }

        if let Some(command) = self.expanded_extensions.get(keys) {
            return Some(command.clone());
        }

        if let Some(command) = self
            .expanded_prefixes
            .as_ref()
            .and_then(|map| map.keymap.get(keys))
        {
            return Some(command.clone());
        }

        if !allow_fallback || self.is_key_prefix(keys) {
            return None;
        }

        self.keymaps.binding(keys)
    }
}
