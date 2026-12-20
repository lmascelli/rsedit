//! Keymap definitions and named prefix bindings.
//!
//! A definition describes the bindings configured by the editor
//! and its Lisp modules. Named prefixes refer to other definitions.
//!
//! These definitions will be compiled into executable keymaps
//! before being used by the input resolver.

use crate::{
    ELispExp,
    buffer::BufferTrait,
    input::{KeyEvent, Keymap, describe_keys},
};

use std::collections::HashMap;
use std::fmt;

/// Maximum number of definitions visited per compilation.
pub const MAX_EXPANSIONS: usize = 100_000;

/// The key sequences through which named keymaps can be reached.
///
/// A named keymap may have several paths, and a path may itself
/// contain several keys when prefixes are nested.
///
/// Paths are collected during compilation and used to expand
/// mode-specific bindings relative to their named keymaps.
#[derive(Clone, Debug, Default)]
pub struct KeymapPaths {
    paths: HashMap<String, Vec<Vec<KeyEvent>>>,
}

impl KeymapPaths {
    /// Create an empty collection of paths.
    pub fn new() -> Self {
        Self::default()
    }

    /// Record one path to a named keymap.
    fn record(
        &mut self,
        name: &str,
        keys: &[KeyEvent],
    ) {
        self.paths
            .entry(name.to_owned())
            .or_default()
            .push(keys.to_vec());
    }

    /// Return every path leading to NAME.
    ///
    /// An unbound or unknown keymap has no paths.
    pub fn get(
        &self,
        name: &str,
    ) -> &[Vec<KeyEvent>] {
        self.paths
            .get(name)
            .map(Vec::as_slice)
            .unwrap_or_default()
    }

    /// Whether NAME can be reached through at least one path.
    pub fn contains(&self, name: &str) -> bool {
        self.paths.contains_key(name)
    }

    /// Number of reachable named keymaps.
    pub fn len(&self) -> usize {
        self.paths.len()
    }

    /// Whether no named keymaps are reachable.
    pub fn is_empty(&self) -> bool {
        self.paths.is_empty()
    }

    /// Return the names of all keymaps reached through KEYS.
    ///
    /// A path must match the complete sequence. A longer path
    /// sharing the same prefix is a different association.
    ///
    /// Names are sorted to make help output deterministic.
    pub fn names_for(
        &self,
        keys: &[KeyEvent],
    ) -> Vec<String> {
        let mut names: Vec<String> = self.paths
            .iter()
            .filter(|(_, paths)| {
            paths.iter().any(|path| {
                path.as_slice() == keys
            })
        })
            .map(|(name, _)| name.clone())
            .collect();

        names.sort();

        names
    }
}

/// Commands a mode contributes to named keymaps.
///
/// Each binding is relative to the named keymap. Its physical
/// key sequences are determined by the paths through which
/// that keymap is reachable.
#[derive(Clone, Debug, Default)]
pub struct ModeKeymapExtensions<B: BufferTrait> {
    bindings: HashMap<
        String,
        HashMap<Vec<KeyEvent>, ELispExp<B>>,
    >,
}

impl<B: BufferTrait> ModeKeymapExtensions<B> {
    /// Create an empty collection of mode extensions.
    pub fn new() -> Self {
        Self::default()
    }

    /// Define a command relative to a named keymap.
    pub fn bind(
        &mut self,
        name: &str,
        keys: Vec<KeyEvent>,
        command: ELispExp<B>,
    ) {
        self.bindings
            .entry(name.to_owned())
            .or_default()
            .insert(keys, command);
    }

    /// Remove a relative binding, dropping the empty
    /// extension when it has no commands left.
    pub fn remove(
        &mut self,
        name: &str,
        keys: &[KeyEvent],
    ) {
        if let Some(bindings) = self.bindings.get_mut(name) {
            bindings.remove(keys);

            if bindings.is_empty() {
                self.bindings.remove(name);
            }
        }
    }

    /// Whether this mode contributes any named bindings.
    pub fn is_empty(&self) -> bool {
        self.bindings.is_empty()
    }

    /// Whether any relevant named keymap changed its paths.
    pub fn paths_changed(
        &self,
        old: &KeymapPaths,
        new: &KeymapPaths,
    ) -> bool {
        self.bindings.keys().any(|name| {
            old.get(name) != new.get(name)
        })
    }

    /// Expand relative commands through every reachable path
    /// of the named keymaps extended by this mode.
    pub fn compile(
        &self,
        paths: &KeymapPaths,
    ) -> Result<Keymap<B>, KeymapCompileError> {
        let mut output = Keymap::new();
        let mut remaining = MAX_EXPANSIONS;

        for (name, bindings) in &self.bindings {
            for prefix in paths.get(name) {
                for (keys, command) in bindings {
                    if remaining == 0 {
                        return Err(
                            KeymapCompileError::ExpansionLimit
                        );
                    }

                    remaining -= 1;

                    if keys.is_empty() {
                        return Err(
                            KeymapCompileError::EmptySequence
                        );
                    }

                    let mut sequence = Vec::with_capacity(
                        prefix.len() + keys.len(),
                    );

                    sequence.extend_from_slice(prefix);
                    sequence.extend_from_slice(keys);

                    if output.get(&sequence).is_some() {
                        return Err(
                            KeymapCompileError::DuplicateBinding(
                                sequence,
                            )
                        );
                    }

                    output.insert(
                        sequence,
                        command.clone(),
                    );
                }
            }
        }

        Ok(output)
    }
}

/// A keymap definition could not be expanded into an
/// executable keymap.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeymapCompileError {
    /// A prefix refers to a map that has not been declared.
    UnknownKeymap(String),

    /// Following a chain of prefixes leads back to a map
    /// already being expanded.
    CircularReference(Vec<String>),

    /// Two definitions produce the same key sequence.
    DuplicateBinding(Vec<KeyEvent>),

    /// The requested source sequence is not associated with
    /// a named keymap.
    NotNamedPrefix(Vec<KeyEvent>),

    /// The destination of a prefix move is already occupied.
    PrefixDestinationOccupied(Vec<KeyEvent>),

    /// A binding contains no key events.
    EmptySequence,

    /// Expansion exceeded its safety limits.
    ExpansionLimit,
}

impl fmt::Display for KeymapCompileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownKeymap(name) => {
                write!(f, "Unknown keymap '{name}'")
            }

            Self::CircularReference(path) => {
                write!(
                    f,
                    "Circular keymap reference: {}",
                    path.join(" -> ")
                )
            }

            Self::DuplicateBinding(keys) => {
                write!(
                    f,
                    "Duplicate binding for {}",
                    describe_keys(keys)
                )
            }

            Self::NotNamedPrefix(keys) => {
                write!(
                    f,
                    "{} is not a named keymap prefix",
                    describe_keys(keys)
                )
            }

            Self::PrefixDestinationOccupied(keys) => {
                write!(
                    f,
                    "Cannot move prefix to {}: already bound",
                    describe_keys(keys)
                )
            }

            Self::EmptySequence => {
                write!(f, "Empty key sequence")
            }

            Self::ExpansionLimit => {
                write!(f, "Keymap expansion limit exceeded")
            }
        }
    }
}

impl std::error::Error for KeymapCompileError {}

/// The configured destination of a key sequence.
#[derive(Clone, Debug)]
pub enum BindingDefinition<B: BufferTrait> {
    /// A Lisp expression to execute.
    Command(ELispExp<B>),

    /// The name of another keymap.
    Prefix(String),
}

/// A collection of configured key bindings.
///
/// Each sequence has exactly one destination, either a command
/// or a reference to a named keymap.
///
/// Sequences may contain more than one key. Intermediate
/// prefixes are derived when the definition is compiled.
#[derive(Clone, Debug)]
pub struct KeymapDefinition<B: BufferTrait> {
    bindings: HashMap<Vec<KeyEvent>, BindingDefinition<B>>,
}

impl<B: BufferTrait> Default for KeymapDefinition<B> {
    fn default() -> Self {
        Self {
            bindings: HashMap::new(),
        }
    }
}

/// Import the explicit commands of an executable keymap.
///
/// Used during startup to preserve bindings installed by Rust.
/// Character and key handlers remain on the executable map.
///
/// Named prefix relationships cannot be reconstructed from
/// an already expanded keymap.
impl<B: BufferTrait> From<&Keymap<B>> for KeymapDefinition<B> {
    fn from(keymap: &Keymap<B>) -> Self {
        let mut definition = Self::new();

        for (keys, command) in keymap.iter() {
            definition.bind_command(
                keys.clone(),
                command.clone(),
            );
        }

        definition
    }
}

impl<B: BufferTrait> KeymapDefinition<B> {
    /// Create an empty keymap definition.
    pub fn new() -> Self {
        Self::default()
    }

    /// Associate a key sequence with a command.
    ///
    /// Return the previous definition, if any.
    pub fn bind_command(
        &mut self,
        keys: Vec<KeyEvent>,
        command: ELispExp<B>,
    ) -> Option<BindingDefinition<B>> {
        self.bindings.insert(
            keys,
            BindingDefinition::Command(command),
        )
    }

    /// Associate a key sequence with a named keymap.
    ///
    /// Return the previous definition, if any.
    pub fn bind_prefix(
        &mut self,
        keys: Vec<KeyEvent>,
        name: String,
    ) -> Option<BindingDefinition<B>> {
        self.bindings.insert(
            keys,
            BindingDefinition::Prefix(name),
        )
    }

    /// Look up the exact definition of a key sequence.
    pub fn get(
        &self,
        keys: &[KeyEvent],
    ) -> Option<&BindingDefinition<B>> {
        self.bindings.get(keys)
    }

    /// Remove a binding and return its previous definition.
    pub fn remove(
        &mut self,
        keys: &[KeyEvent],
    ) -> Option<BindingDefinition<B>> {
        self.bindings.remove(keys)
    }

    /// Iterate over all configured bindings.
    pub fn iter(
        &self,
    ) -> impl Iterator<Item = (&[KeyEvent], &BindingDefinition<B>)> {
        self.bindings
            .iter()
            .map(|(keys, binding)| (keys.as_slice(), binding))
    }

    /// Number of configured bindings.
    pub fn len(&self) -> usize {
        self.bindings.len()
    }

    /// Whether this definition contains no bindings.
    pub fn is_empty(&self) -> bool {
        self.bindings.is_empty()
    }

    /// Move a named prefix from OLD to NEW.
    ///
    /// The referenced keymap keeps its identity and contents.
    /// Other prefixes leading to the same map are unaffected.
    ///
    /// All checks precede the mutation, so a failed move leaves
    /// the definition unchanged.
    pub fn remap_prefix(
        &mut self,
        old: &[KeyEvent],
        new: Vec<KeyEvent>,
    ) -> Result<(), KeymapCompileError> {
        if old.is_empty() || new.is_empty() {
            return Err(KeymapCompileError::EmptySequence);
        }

        let name = match self.bindings.get(old) {
            Some(BindingDefinition::Prefix(name)) => {
                name.clone()
            }

            _ => {
                return Err(
                    KeymapCompileError::NotNamedPrefix(
                        old.to_vec(),
                    )
                );
            }
        };

        if old == new.as_slice() {
            return Ok(());
        }

        if self.bindings.contains_key(&new) {
            return Err(
                KeymapCompileError::PrefixDestinationOccupied(
                    new,
                )
            );
        }

        self.bindings.remove(old);

        self.bindings.insert(
            new,
            BindingDefinition::Prefix(name),
        );

        Ok(())
    }
}

/// Named keymap definitions shared by prefix bindings.
///
/// A keymap exists independently of the prefixes that lead to it.
/// Several prefixes may refer to the same definition, and removing
/// a prefix leaves that definition available to other bindings.
#[derive(Clone, Debug)]
pub struct KeymapRegistry<B: BufferTrait> {
    maps: HashMap<String, KeymapDefinition<B>>,
}

impl<B: BufferTrait> Default for KeymapRegistry<B> {
    fn default() -> Self {
        Self {
            maps: HashMap::new(),
        }
    }
}

impl<B: BufferTrait> KeymapRegistry<B> {
    /// Create an empty registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Return the named keymap, creating it if necessary.
    ///
    /// Declaring an existing keymap again preserves its bindings,
    /// so independent Lisp modules can contribute to the same map.
    pub fn ensure(
        &mut self,
        name: &str,
    ) -> &mut KeymapDefinition<B> {
        self.maps.entry(name.to_owned()).or_default()
    }

    /// Look up a named keymap without creating it.
    pub fn get(
        &self,
        name: &str,
    ) -> Option<&KeymapDefinition<B>> {
        self.maps.get(name)
    }

    /// Mutably access an existing keymap.
    pub fn get_mut(
        &mut self,
        name: &str,
    ) -> Option<&mut KeymapDefinition<B>> {
        self.maps.get_mut(name)
    }

    /// Whether a keymap has been declared under this name.
    pub fn contains(&self, name: &str) -> bool {
        self.maps.contains_key(name)
    }

    /// Iterate over all named keymap definitions.
    pub fn iter(
        &self,
    ) -> impl Iterator<Item = (&str, &KeymapDefinition<B>)> {
        self.maps
            .iter()
            .map(|(name, map)| (name.as_str(), map))
    }

    /// Number of registered keymaps.
    pub fn len(&self) -> usize {
        self.maps.len()
    }

    /// Whether the registry contains no keymaps.
    pub fn is_empty(&self) -> bool {
        self.maps.is_empty()
    }

    /// Compile ROOT into an executable keymap.
    pub fn compile(
        &self,
        root: &KeymapDefinition<B>,
    ) -> Result<Keymap<B>, KeymapCompileError> {
        self.compile_full(root)
            .map(|compiled| compiled.keymap)
    }

    /// Compile ROOT and retain the information needed to update
    /// the editor's global bindings and mode-specific extensions.
    pub fn compile_full(
        &self,
        root: &KeymapDefinition<B>,
    ) -> Result<CompiledKeymap<B>, KeymapCompileError> {
        let mut compiler = KeymapCompiler::new(self);

        compiler.expand(root, &[])?;

        Ok(CompiledKeymap {
            keymap: compiler.output,
            paths: compiler.paths,
            expansions: MAX_EXPANSIONS - compiler.remaining,
        })
    }
}

/// The complete result of compiling a keymap definition.
///
/// The executable bindings serve the input resolver, the paths
/// locate named keymaps for mode extensions, and the expansion
/// count keeps incremental changes within the compiler's limit.
#[derive(Clone, Debug)]
pub struct CompiledKeymap<B: BufferTrait> {
    /// Expanded commands ready for key resolution.
    pub keymap: Keymap<B>,

    /// Every reachable path to a named keymap.
    pub paths: KeymapPaths,

    /// Number of definitions visited during expansion.
    pub expansions: usize,
}

/// Temporary state used while expanding a keymap definition.
///
/// A compiler belongs to a single compilation. Its output is
/// returned only after every reachable definition succeeds.
struct KeymapCompiler<'a, B: BufferTrait> {
    registry: &'a KeymapRegistry<B>,

    output: Keymap<B>,

    paths: KeymapPaths,

    active: Vec<String>,

    remaining: usize,
}

impl<'a, B: BufferTrait> KeymapCompiler<'a, B> {
    /// Maximum number of nested named keymaps.
    const MAX_DEPTH: usize = 64;

    fn new(registry: &'a KeymapRegistry<B>) -> Self {
        Self {
            registry,
            output: Keymap::new(),
            paths: KeymapPaths::new(),
            active: Vec::new(),
            remaining: MAX_EXPANSIONS,
        }
    }

    /// Insert an expanded command.
    ///
    /// An exact binding may coexist with longer sequences.
    /// The resolver gives the exact binding precedence, and
    /// removing it makes the longer sequences reachable again.
    ///
    /// Two definitions expanding to exactly the same sequence
    /// remain ambiguous and are rejected.
    fn insert_command(
        &mut self,
        keys: Vec<KeyEvent>,
        command: &ELispExp<B>,
    ) -> Result<(), KeymapCompileError> {
        if self.output.get(&keys).is_some() {
            return Err(
                KeymapCompileError::DuplicateBinding(keys)
            );
        }

        self.output.insert(keys, command.clone());

        Ok(())
    }

    /// Expand every binding in DEFINITION beneath PREFIX.
    fn expand(
        &mut self,
        definition: &KeymapDefinition<B>,
        prefix: &[KeyEvent],
    ) -> Result<(), KeymapCompileError> {
        for (keys, binding) in definition.iter() {
            if self.remaining == 0 {
                return Err(KeymapCompileError::ExpansionLimit);
            }

            self.remaining -= 1;

            if keys.is_empty() {
                return Err(KeymapCompileError::EmptySequence);
            }

            let mut sequence = Vec::with_capacity(
                prefix.len() + keys.len(),
            );

            sequence.extend_from_slice(prefix);
            sequence.extend_from_slice(keys);

            match binding {
                BindingDefinition::Command(command) => {
                    self.insert_command(sequence, command)?;
                }

                BindingDefinition::Prefix(name) => {
                    self.expand_prefix(name, &sequence)?;
                }
            }
        }

        Ok(())
    }

    /// Follow a named prefix while tracking the current
    /// expansion path.
    fn expand_prefix(
        &mut self,
        name: &str,
        prefix: &[KeyEvent],
    ) -> Result<(), KeymapCompileError> {
        if let Some(start) = self.active
            .iter()
            .position(|entry| entry == name)
        {
            let mut cycle = self.active[start..].to_vec();

            cycle.push(name.to_owned());

            return Err(
                KeymapCompileError::CircularReference(cycle)
            );
        }

        if self.active.len() >= Self::MAX_DEPTH {
            return Err(KeymapCompileError::ExpansionLimit);
        }

        let registry = self.registry;

        let definition = registry.get(name).ok_or_else(|| {
            KeymapCompileError::UnknownKeymap(name.to_owned())
        })?;

        self.paths.record(name, prefix);

        self.active.push(name.to_owned());

        let result = self.expand(definition, prefix);

        self.active.pop();

        result
    }
}