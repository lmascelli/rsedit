//! What a mode is, what keys do, and where completions come from: the
//! registry of major modes, the global halves of what a mode holds -- keymap,
//! completion sources, hooks -- the hooks declared, the transient keymap, the
//! repeat keys and the file-name patterns. Every accessor copies Lisp out.
//!
//! Design: `doc/architettura-editor.typ, <compartimenti>`.
use super::minor_policies::{
    Admission, Decision, MinorPolicies, PolicyOrigin, RoleDefinitionError, RoleRegistry,
};
use crate::{
    ELispExp,
    buffer::{BufferRole, BufferTrait},
    input::{Dialog, KeyEvent, Keymap, OnUnbound, TransientKeymap, describe_keys},
    keymap::{
        BindingDefinition, CompiledKeymap, KeymapCompileError, KeymapDefinition, KeymapPaths,
        KeymapRegistry, MAX_EXPANSIONS,
    },
    modes::{MajorMode, SyntaxTable},
    ui::DialogLayout,
};
use std::collections::{BTreeMap, HashMap};

/// Whose functions a hook runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HookScope {
    /// Those of the modes of the buffer it is about, then those added for
    /// every mode.
    Buffer,
    /// Only those added for every mode, with nil: the hook is about no
    /// buffer, as the tabs' and the exit's are.
    Global,
}

/// What is known of a hook declared, by the editor or by a module.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HookDeclaration {
    /// What `describe-variable` shows for it.
    pub doc: String,
    /// The names of the arguments its functions are called with, none for a
    /// hook whose name ends in `-hook`.
    pub arguments: Vec<String>,
    /// Whose functions it runs.
    pub scope: HookScope,
    /// Whether the editor declared it, rather than a module: a module cannot
    /// declare it again.
    pub editor: bool,
}

/// Who is on a hook: the mode a function was added for, `None` for every
/// mode, and the function.
pub type HookEntry<B> = (Option<String>, ELispExp<B>);

/// Which map a binding came from, in the order the maps are consulted: what
/// somebody looking a key up wants to know beside what it runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BindingSource {
    /// A map installed for one question and taken down after it.
    Transient,
    /// A buffer-local map layered above its minor modes.
    Local,
    /// A minor mode on in the buffer.
    Minor,
    /// The current buffer's mode.
    Mode,
    /// In force everywhere.
    Global,
}

impl BindingSource {
    /// Returns the name Lisp sees.
    pub fn name(self) -> &'static str {
        match self {
            BindingSource::Transient => "transient",
            BindingSource::Local => "local",
            BindingSource::Minor => "minor",
            BindingSource::Mode => "mode",
            BindingSource::Global => "global",
        }
    }
}

/// One binding in effect: what to press, what it runs, and where it is from.
#[derive(Clone, Debug)]
pub struct Binding<B: BufferTrait> {
    pub keys: Vec<KeyEvent>,
    pub target: ELispExp<B>,
    pub source: BindingSource,
}

impl<B: BufferTrait> Binding<B> {
    /// Creates the binding of KEYS to TARGET, found in SOURCE.
    fn new(keys: &[KeyEvent], target: ELispExp<B>, source: BindingSource) -> Self {
        Self {
            keys: keys.to_vec(),
            target,
            source,
        }
    }

    /// Returns the keys, spelt the way a binding is written.
    pub fn described(&self) -> String {
        describe_keys(&self.keys)
    }
}

/// The major mode a file pattern selects and the feature that supplies it.
#[derive(Clone, Debug)]
pub(crate) struct AutoMode {
    pub(crate) mode: String,
    pub(crate) feature: Option<String>,
}

/// The mode registry, the global keymap, completion sources and hooks, the
/// file-name patterns, the transient keymap and the repeat keys.
pub struct Modes<B: BufferTrait> {
    registry: HashMap<String, MajorMode<B>>,
    /// Named keymaps shared by prefix bindings.
    keymap_registry: KeymapRegistry<B>,
    /// The paths through which the global configuration reaches named
    /// keymaps. Mode extensions follow these paths.
    keymap_paths: KeymapPaths,
    /// The configured global bindings, including references to named
    /// keymaps: what `global_keymap` is compiled from.
    global_definition: KeymapDefinition<B>,
    /// Full global recompilations performed by this editor.
    #[cfg(test)]
    global_recompilations: usize,
    /// Number of definitions visited when expanding the current global
    /// configuration, including named prefix references.
    global_expansions: usize,
    /// The keymap in force in every buffer, whatever its mode -- the global
    /// half of what `MajorMode::keymaps` holds per mode. Its explicit
    /// bindings are replaced after each successful compilation, while its
    /// character and key handlers are kept.
    global_keymap: Keymap<B>,
    /// Where completions come from in any buffer, whatever its mode -- the
    /// global half of `MajorMode::completion_functions`, and the same
    /// relationship `global_keymap` has to `MajorMode::keymaps`.
    global_completions: Vec<ELispExp<B>>,
    /// The priority each completion source has been given: the higher are
    /// asked first, and a source never given one has 0.
    completion_priorities: Vec<(ELispExp<B>, f64)>,
    /// Which file names get which major mode, in the order they were
    /// declared: patterns overlap, and the first declared wins.
    auto_modes: Vec<(regex::Regex, AutoMode)>,
    /// A keymap consulted before every other, for as long as it is
    /// installed: see [`TransientKeymap`].
    transient: Option<TransientKeymap<B>>,
    /// Taken out before invoking Lisp so a callback never runs under the lock.
    pub(crate) mouse_tracker: Option<ELispExp<B>>,
    /// Where the last frame drew the buttons of the transient keymap, for the
    /// mouse to find: `None` until a frame has, so that no click presses a
    /// button nobody has seen.
    dialog_drawn: Option<DialogLayout>,
    /// Which commands offer to repeat, and with which key.
    repeat_keys: HashMap<String, KeyEvent>,
    /// Hooks that run in every major mode, by hook name: the global half of
    /// `MajorMode::hooks`.
    global_hooks: HashMap<String, Vec<ELispExp<B>>>,
    /// The hooks declared, by name: those the editor runs, and those the
    /// modules declare with `define-hook`.
    declared_hooks: BTreeMap<String, HookDeclaration>,
    /// Which minor modes a buffer gets with its major mode: the major mode,
    /// or `None` for every one, and the minor mode, in the order they were
    /// asked for.
    minor_rules: Vec<(Option<String>, String)>,
    /// Which minor modes each buffer role admits.
    policies: MinorPolicies,
    /// The buffer roles known by name.
    roles: RoleRegistry,
}

impl<B: BufferTrait> Modes<B> {
    /// Creates the compartment, with GLOBAL_KEYMAP in force everywhere.
    pub fn new(global_keymap: Keymap<B>) -> Self {
        let global_definition = KeymapDefinition::from(&global_keymap);
        Self {
            registry: HashMap::new(),
            keymap_registry: KeymapRegistry::new(),
            keymap_paths: KeymapPaths::default(),
            #[cfg(test)]
            global_recompilations: 0,
            global_expansions: global_definition.len(),
            global_definition,
            global_keymap,
            global_completions: Vec::new(),
            completion_priorities: Vec::new(),
            auto_modes: Vec::new(),
            transient: None,
            mouse_tracker: None,
            dialog_drawn: None,
            repeat_keys: HashMap::new(),
            global_hooks: HashMap::new(),
            declared_hooks: BTreeMap::new(),
            minor_rules: Vec::new(),
            policies: MinorPolicies::default(),
            roles: RoleRegistry::default(),
        }
    }

    // ------------------------------------------------------------------
    // The registry
    // ------------------------------------------------------------------

    /// Returns the names of the modes there are.
    pub fn names(&self) -> impl Iterator<Item = &String> {
        self.registry.keys()
    }

    /// Returns the mode called NAME.
    pub fn get(&self, name: &str) -> Option<&MajorMode<B>> {
        self.registry.get(name)
    }

    /// Adds MODE as NAME, in place of any mode of that name, whole. What
    /// `make-mode` does to a mode that exists is not this: see
    /// `EditorState::make_mode`, which keeps what others gave it.
    pub fn insert(&mut self, name: &str, mode: MajorMode<B>) {
        self.registry.insert(name.to_string(), mode);
    }

    /// Changes the mode called NAME with EDIT, and returns whether it was
    /// there.
    pub fn edit(&mut self, name: &str, edit: impl FnOnce(&mut MajorMode<B>)) -> bool {
        match self.registry.get_mut(name) {
            Some(mode) => {
                edit(mode);
                true
            }
            None => false,
        }
    }

    /// Returns MODE's syntax table, or the default one, cloned out: a scan
    /// with it reads a whole buffer, far too long to hold this lock.
    pub fn syntax_table(&self, mode: &str) -> SyntaxTable {
        self.registry
            .get(mode)
            .and_then(|mode| mode.syntax_table.clone())
            .unwrap_or_default()
    }

    // ------------------------------------------------------------------
    // Keymaps
    // ------------------------------------------------------------------

    /// Returns the global keymap itself, for tests only: the editor asks
    /// [`Modes::binding_for`] and its relatives, which walk the maps as key
    /// resolution does.
    #[cfg(test)]
    pub fn global_keymap(&self) -> &Keymap<B> {
        &self.global_keymap
    }

    /// Returns which kind of map MODE's is, at INDEX among MODES, the maps of
    /// a buffer: a minor mode's, the major mode's, which comes last, or the
    /// local one.
    fn source_of(&self, mode: &str, index: usize, modes: &[&str]) -> BindingSource {
        if self.registry.get(mode).is_some_and(MajorMode::is_minor) {
            BindingSource::Minor
        } else if index + 1 < modes.len() {
            BindingSource::Local
        } else {
            BindingSource::Mode
        }
    }

    /// Returns whether NAME is a minor mode.
    pub fn is_minor(&self, name: &str) -> bool {
        self.registry.get(name).is_some_and(MajorMode::is_minor)
    }

    /// Returns what the status line shows for the minor mode NAME, or `None`
    /// when NAME is no minor mode.
    pub fn lighter_of(&self, name: &str) -> Option<String> {
        self.registry
            .get(name)
            .and_then(|mode| mode.lighter.clone())
    }

    /// Records that buffers in MAJOR, or in every major mode when it is
    /// `None`, get MINOR on; asking twice records once.
    pub fn add_minor_rule(&mut self, major: Option<&str>, minor: &str) {
        let rule = (major.map(str::to_string), minor.to_string());
        if !self.minor_rules.contains(&rule) {
            self.minor_rules.push(rule);
        }
    }

    /// Forgets that buffers in MAJOR, or in every major mode when it is
    /// `None`, get MINOR on: the rule [`Self::add_minor_rule`] recorded for
    /// the same two. Returns whether there was one.
    pub fn remove_minor_rule(&mut self, major: Option<&str>, minor: &str) -> bool {
        let before = self.minor_rules.len();
        self.minor_rules.retain(|(rule_major, rule_minor)| {
            rule_major.as_deref() != major || rule_minor != minor
        });
        self.minor_rules.len() != before
    }

    /// Returns the minor modes a buffer in MAJOR gets, in the order they were
    /// asked for, each once.
    pub fn minors_for(&self, major: &str) -> Vec<String> {
        let mut minors: Vec<String> = Vec::new();
        for (rule_major, minor) in &self.minor_rules {
            let applies = rule_major.as_deref().is_none_or(|rule| rule == major);
            if applies && !minors.contains(minor) {
                minors.push(minor.clone());
            }
        }
        minors
    }

    // ------------------------------------------------------------------
    // Named keymaps
    // ------------------------------------------------------------------

    /// Apply structural changes to the global configuration.
    ///
    /// The global bindings and every affected mode extension are compiled
    /// before any new result becomes visible.
    pub fn edit_global_keymaps(
        &mut self,
        edit: impl FnOnce(
            &mut KeymapDefinition<B>,
            &mut KeymapRegistry<B>,
        ) -> Result<(), KeymapCompileError>,
    ) -> Result<(), KeymapCompileError> {
        self.edit_checked(edit, |_| Ok(()))
    }

    /// The same, with CHECK asked of the compiled candidate before anything
    /// is published.
    fn edit_checked(
        &mut self,
        edit: impl FnOnce(
            &mut KeymapDefinition<B>,
            &mut KeymapRegistry<B>,
        ) -> Result<(), KeymapCompileError>,
        check: impl FnOnce(&CompiledKeymap<B>) -> Result<(), KeymapCompileError>,
    ) -> Result<(), KeymapCompileError> {
        let mut definition = self.global_definition.clone();
        let mut registry = self.keymap_registry.clone();
        edit(&mut definition, &mut registry)?;
        #[cfg(test)]
        {
            self.global_recompilations += 1;
        }
        let compiled = registry.compile_full(&definition)?;
        check(&compiled)?;

        let mut pending = Vec::new();
        let mut prefixes = Vec::new();
        for mode in self.registry.values_mut() {
            if mode.expanded_prefixes.is_some() {
                let expanded = registry.compile_full(&mode.prefixes)?;
                prefixes.push((&mut mode.expanded_prefixes, expanded));
            }
            let extensions = &mode.keymap_extensions;
            if extensions.paths_changed(&self.keymap_paths, &compiled.paths) {
                let expanded = extensions.compile(&compiled.paths)?;
                pending.push((&mut mode.expanded_extensions, expanded));
            }
        }
        // Every compilation succeeded: nothing below can fail.
        for (destination, expanded) in pending {
            *destination = expanded;
        }
        for (destination, expanded) in prefixes {
            *destination = Some(expanded);
        }
        self.global_definition = definition;
        self.keymap_registry = registry;
        self.global_expansions = compiled.expansions;
        self.keymap_paths = compiled.paths;
        self.global_keymap.replace_bindings(compiled.keymap);
        Ok(())
    }

    /// Define or replace a global command binding.
    ///
    /// A direct command updates both representations incrementally.
    /// Replacing a named prefix recompiles, because every command reached
    /// through it may disappear.
    pub fn bind_global_command(
        &mut self,
        keys: Vec<KeyEvent>,
        command: ELispExp<B>,
    ) -> Result<(), KeymapCompileError> {
        if keys.is_empty() {
            return Err(KeymapCompileError::EmptySequence);
        }
        match self.global_definition.get(&keys) {
            Some(BindingDefinition::Prefix(_)) => {
                return self.edit_global_keymaps(|definition, _| {
                    definition.bind_command(keys, command);
                    Ok(())
                });
            }
            // Replacing a direct command visits as many definitions as before.
            Some(BindingDefinition::Command(_)) => {}
            None => {
                // An executable binding without a direct definition came
                // from a named prefix.
                if self.global_keymap.get(&keys).is_some() {
                    return Err(KeymapCompileError::DuplicateBinding(keys));
                }
                if self.global_expansions >= MAX_EXPANSIONS {
                    return Err(KeymapCompileError::ExpansionLimit);
                }
                self.global_expansions += 1;
            }
        }
        self.global_definition
            .bind_command(keys.clone(), command.clone());
        self.global_keymap.insert(keys, command);
        Ok(())
    }

    /// Remove a directly configured global binding.
    ///
    /// Removing a command updates the executable keymap directly; removing
    /// a named prefix recompiles what remains.
    pub fn unbind_global(&mut self, keys: &[KeyEvent]) -> Result<(), KeymapCompileError> {
        match self.global_definition.get(keys) {
            None => Ok(()),
            Some(BindingDefinition::Command(_)) => {
                self.global_definition.remove(keys);
                self.global_keymap.remove(keys);
                self.global_expansions -= 1;
                Ok(())
            }
            Some(BindingDefinition::Prefix(_)) => self.edit_global_keymaps(|definition, _| {
                definition.remove(keys);
                Ok(())
            }),
        }
    }

    /// Define, or with no COMMAND remove, a mode's contribution to the
    /// named keymap NAME.
    ///
    /// Returns false when MODE does not exist. Changes become visible only
    /// after successful expansion.
    pub fn set_mode_map_key(
        &mut self,
        mode: &str,
        name: &str,
        keys: Vec<KeyEvent>,
        command: Option<ELispExp<B>>,
    ) -> Result<bool, KeymapCompileError> {
        let Some(mode) = self.registry.get_mut(mode) else {
            return Ok(false);
        };
        if !self.keymap_registry.contains(name) {
            return Err(KeymapCompileError::UnknownKeymap(name.to_owned()));
        }
        if keys.is_empty() {
            return Err(KeymapCompileError::EmptySequence);
        }
        let mut extensions = mode.keymap_extensions.clone();
        match command {
            Some(command) => extensions.bind(name, keys, command),
            None => extensions.remove(name, &keys),
        }
        mode.expanded_extensions = extensions.compile(&self.keymap_paths)?;
        mode.keymap_extensions = extensions;
        Ok(true)
    }

    /// Return the configured paths leading to a named keymap.
    pub fn keymap_paths(&self, name: &str) -> &[Vec<KeyEvent>] {
        self.keymap_paths.get(name)
    }

    /// Return the named keymaps associated with KEYS.
    pub fn keymaps_for_prefix(&self, keys: &[KeyEvent]) -> Vec<String> {
        self.keymap_paths.names_for(keys)
    }

    /// Set or remove the global character handler, which the compiled key
    /// sequences leave alone.
    pub fn set_global_character_handler(&mut self, handler: ELispExp<B>) {
        self.global_keymap.set_character_handler(handler);
    }

    /// Declare a named keymap, preserving any existing bindings.
    ///
    /// A new, empty keymap changes no executable binding until a prefix
    /// refers to it.
    pub fn make_keymap(&mut self, name: &str) {
        self.keymap_registry.ensure(name);
    }

    /// Associate KEYS in PARENT with the named keymap TARGET.
    ///
    /// A missing parent denotes the global map. A missing target removes
    /// the prefix association while preserving the map.
    pub fn define_prefix(
        &mut self,
        parent: Option<&str>,
        keys: Vec<KeyEvent>,
        target: Option<&str>,
    ) -> Result<(), KeymapCompileError> {
        self.edit_global_keymaps(|root, registry| {
            let definition = match parent {
                Some(name) => registry.named_mut(name)?,
                None => root,
            };
            match (target, definition.get(&keys)) {
                (Some(name), Some(BindingDefinition::Prefix(existing))) if existing == name => {}
                (Some(_), Some(_)) => return Err(KeymapCompileError::DuplicateBinding(keys)),
                (Some(name), None) => {
                    definition.bind_prefix(keys, name.to_owned());
                }
                (None, Some(BindingDefinition::Prefix(_))) => {
                    definition.remove(&keys);
                }
                (None, _) => {}
            }
            // An unknown or empty target is found by the compilation, global
            // or, for a parent no prefix reaches yet, this one.
            if let Some(name) = parent {
                registry.compile_named(name)?;
            }
            Ok(())
        })
    }

    /// Attach a named map to one mode. Keep the definition so edits to
    /// descendant maps (including remaps) also reach this path.
    pub fn define_mode_prefix(
        &mut self,
        mode: &str,
        keys: Vec<KeyEvent>,
        target: Option<&str>,
    ) -> Result<bool, KeymapCompileError> {
        let Some(mode) = self.registry.get_mut(mode) else {
            return Ok(false);
        };
        let mut root = mode.prefixes.clone();
        if let Some(name) = target {
            root.bind_prefix(keys, name.to_owned());
        } else {
            root.remove(&keys);
        }
        mode.expanded_prefixes = if root.len() == 0 {
            None
        } else {
            Some(self.keymap_registry.compile_full(&root)?)
        };
        mode.prefixes = root;
        Ok(true)
    }

    /// Paths contributed by the active modes in addition to the global ones.
    pub fn mode_paths<'a>(&'a self, modes: &'a [String]) -> impl Iterator<Item = &'a KeymapPaths> {
        modes.iter().filter_map(|name| {
            self.registry
                .get(name)?
                .expanded_prefixes
                .as_ref()
                .map(|map| &map.paths)
        })
    }

    /// Define, or with no COMMAND remove, a command relative to the named
    /// keymap NAME.
    ///
    /// Every reachable occurrence of that map is updated by recompiling the
    /// global configuration.
    pub fn set_named_map_key(
        &mut self,
        name: &str,
        keys: Vec<KeyEvent>,
        command: Option<ELispExp<B>>,
    ) -> Result<(), KeymapCompileError> {
        self.edit_global_keymaps(|_, registry| {
            let definition = registry.named_mut(name)?;
            if let Some(BindingDefinition::Prefix(_)) = definition.get(&keys) {
                return Err(KeymapCompileError::DuplicateBinding(keys));
            }
            match command {
                Some(command) => {
                    definition.bind_command(keys, command);
                }
                None => {
                    definition.remove(&keys);
                }
            }
            registry.compile_named(name).map(drop)
        })
    }

    /// Move a named prefix within the global map or a named parent map.
    ///
    /// The move and the recompilation of affected mode extensions form a
    /// single transaction.
    pub fn remap_prefix(
        &mut self,
        parent: Option<&str>,
        old: &[KeyEvent],
        new: Vec<KeyEvent>,
    ) -> Result<(), KeymapCompileError> {
        let moved = old != new.as_slice();
        self.edit_checked(
            |root, registry| {
                let Some(name) = parent else {
                    return root.remap_prefix(old, new.clone());
                };
                registry.named_mut(name)?.remap_prefix(old, new.clone())?;
                // A detached parent is invisible to the global compilation.
                let compiled = registry.compile_named(name)?;
                if moved {
                    Self::check_destination(&compiled, &new)?;
                }
                Ok(())
            },
            |candidate| {
                if !moved {
                    return Ok(());
                }
                let Some(name) = parent else {
                    return Self::check_destination(&candidate.keymap, &new);
                };
                candidate.paths.get(name).iter().try_for_each(|base| {
                    Self::check_destination(&candidate.keymap, &[base.as_slice(), &new].concat())
                })
            },
        )
    }

    /// Fails when MAP binds a command to PATH or to any sequence it starts
    /// with: input stops as soon as an exact command wins, even at the last
    /// key of the proposed prefix. Explicit commands only, never fallbacks.
    fn check_destination(map: &Keymap<B>, path: &[KeyEvent]) -> Result<(), KeymapCompileError> {
        match (1..=path.len()).find(|&end| map.get(&path[..end]).is_some()) {
            Some(end) => Err(KeymapCompileError::PrefixDestinationOccupied(
                path[..end].to_vec(),
            )),
            None => Ok(()),
        }
    }

    #[cfg(test)]
    pub fn global_recompilations(&self) -> usize {
        self.global_recompilations
    }

    #[cfg(test)]
    pub fn global_expansions(&self) -> usize {
        self.global_expansions
    }

    // ------------------------------------------------------------------
    // What each role admits
    // ------------------------------------------------------------------

    /// Returns whether a buffer of ROLE admits the minor mode MINOR, and why:
    /// see [`MinorPolicies::decide`].
    pub fn minor_decision(&self, role: BufferRole, minor: &str) -> Decision {
        self.policies.decide(role, minor)
    }

    /// Records that ORIGIN says ADMISSION of MINOR in ROLE; returns whether
    /// that changed anything. The buffers it now keeps MINOR out of are the
    /// caller's: see `EditorState::set_minor_policy`.
    pub fn set_minor_policy(
        &mut self,
        role: BufferRole,
        minor: &str,
        origin: PolicyOrigin,
        admission: Admission,
    ) -> bool {
        self.policies.set(role, minor, origin, admission)
    }

    /// Forgets what ORIGIN said of MINOR in ROLE, so that the other origin's
    /// rule for ROLE, or else the nearest role ROLE derives from, decides;
    /// returns whether it had said anything.
    pub fn clear_minor_policy(
        &mut self,
        role: BufferRole,
        minor: &str,
        origin: PolicyOrigin,
    ) -> bool {
        self.policies.clear(role, minor, origin)
    }

    /// Returns the buffer role called NAME, shipped or defined.
    pub fn role_named(&self, name: &str) -> Option<BufferRole> {
        self.roles.named(name)
    }

    /// Defines the buffer role NAME: see [`RoleRegistry::define`].
    pub fn define_role(
        &mut self,
        name: &str,
        parent: Option<BufferRole>,
    ) -> Result<(BufferRole, bool), RoleDefinitionError> {
        self.roles.define(name, parent)
    }

    /// Returns every buffer role known, shipped first.
    pub fn roles(&self) -> Vec<BufferRole> {
        self.roles.all()
    }

    /// Returns what ORIGIN says of MINOR in ROLE itself, nothing inherited.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn minor_policy(
        &self,
        role: BufferRole,
        minor: &str,
        origin: PolicyOrigin,
    ) -> Option<Admission> {
        self.policies.rule(role, minor, origin)
    }

    /// Returns MODE's own keymap, when it has one.
    fn mode_keymap(&self, mode: &str) -> Option<&Keymap<B>> {
        self.registry.get(mode).map(|mode| &mode.keymaps)
    }

    // ------------------------------------------------------------------
    // Reading the keymaps back
    // ------------------------------------------------------------------
    //
    // About the bindings in effect rather than any one keymap: the transient
    // map, then the buffer's modes, then the global map. Written once, here,
    // and asked by key resolution and by help alike, so that the two agree.

    /// Returns what KEYS would run now, and from which map, in a buffer whose
    /// keymaps are MODES' -- the local ones first, the major mode's last.
    ///
    /// `None` for a sequence bound to nothing, a prefix of a binding included:
    /// [`Modes::is_prefix`] tells the two apart. Under a transient map that
    /// refuses what it does not bind, only its own bindings run, as in key
    /// resolution.
    pub fn binding_for(&self, modes: &[&str], keys: &[KeyEvent]) -> Option<Binding<B>> {
        if let Some(map) = self.transient() {
            if let Some(target) = map.keymap.get(keys) {
                return Some(Binding::new(keys, target.clone(), BindingSource::Transient));
            }
            if map.on_unbound == OnUnbound::Refuse {
                return None;
            }
        }
        self.binding_below_transient(modes, keys)
    }

    /// Returns what KEYS runs in the maps below the transient one: MODES'
    /// keymaps, with what each extends named keymaps with, then the global
    /// one. Key resolution asks this after handling the transient map
    /// itself, where a miss may mean refusing the key.
    pub fn binding_below_transient(&self, modes: &[&str], keys: &[KeyEvent]) -> Option<Binding<B>> {
        // A higher map may reserve a printable prefix. Lower maps may
        // still supply an explicit binding (including terminal exceptions),
        // but a catch-all character or key handler must not swallow it.
        let mut prefix = false;
        for (index, name) in modes.iter().enumerate() {
            let Some(mode) = self.registry.get(*name) else {
                continue;
            };
            if let Some(target) = mode.key_binding(keys, !prefix) {
                return Some(Binding::new(
                    keys,
                    target,
                    self.source_of(name, index, modes),
                ));
            }
            prefix |= keys.len() == 1 && mode.is_key_prefix(keys);
        }
        if prefix {
            self.global_keymap.get(keys).cloned()
        } else {
            self.global_keymap.binding(keys)
        }
        .map(|target| Binding::new(keys, target, BindingSource::Global))
    }

    /// Returns what a character typed alone runs when no map in effect binds
    /// it, and from which map: the first character handler, in the order key
    /// resolution reads the maps. `None` when none has one, or under a
    /// transient map that refuses what it does not bind.
    pub fn character_binding(&self, modes: &[&str]) -> Option<(ELispExp<B>, BindingSource)> {
        if self
            .transient()
            .is_some_and(|map| map.on_unbound == OnUnbound::Refuse)
        {
            return None;
        }
        for (index, mode) in modes.iter().enumerate() {
            if let Some(handler) = self.mode_keymap(mode).and_then(Keymap::character_handler) {
                return Some((handler.clone(), self.source_of(mode, index, modes)));
            }
        }
        self.global_keymap
            .character_handler()
            .map(|handler| (handler.clone(), BindingSource::Global))
    }

    /// Returns whether KEYS begins a longer binding in a map in effect, which
    /// keeps a half-typed sequence alive. Under a transient map that refuses,
    /// only its own sequences count.
    pub fn is_prefix(&self, modes: &[&str], keys: &[KeyEvent]) -> bool {
        match self.transient() {
            Some(map) if map.on_unbound == OnUnbound::Refuse => map.keymap.is_prefix(keys),
            Some(map) => map.keymap.is_prefix(keys) || self.is_prefix_below_transient(modes, keys),
            None => self.is_prefix_below_transient(modes, keys),
        }
    }

    /// Returns the same, asked of MODES' keymaps and the global one alone.
    pub fn is_prefix_below_transient(&self, modes: &[&str], keys: &[KeyEvent]) -> bool {
        modes.iter().any(|mode| {
            self.registry
                .get(*mode)
                .is_some_and(|mode| mode.is_key_prefix(keys))
        }) || self.global_keymap.is_prefix(keys)
    }

    /// Returns every binding in effect, each sequence once under the map that
    /// wins it, sorted by keys. A binding a higher map hides cannot run, and
    /// is not listed.
    pub fn bindings(&self, modes: &[&str]) -> Vec<Binding<B>> {
        // Lowest priority first, so a later insert overwrites a lower map's
        // claim on the same sequence -- the same order resolution reads them
        // in, run backwards. Under a transient map that refuses what it does
        // not bind, the walk at the end leaves the lower maps' bindings out.
        let mut found: HashMap<Vec<KeyEvent>, Binding<B>> = HashMap::new();
        for (keys, target) in self.global_keymap.iter() {
            found.insert(
                keys.clone(),
                Binding::new(keys, target.clone(), BindingSource::Global),
            );
        }
        for (index, name) in modes.iter().enumerate().rev() {
            let Some(mode) = self.registry.get(*name) else {
                continue;
            };
            let source = self.source_of(name, index, modes);
            let prefixes = mode
                .expanded_prefixes
                .iter()
                .flat_map(|map| map.keymap.iter());
            for (keys, target) in prefixes
                .chain(mode.expanded_extensions.iter())
                .chain(mode.keymaps.iter())
            {
                found.insert(keys.clone(), Binding::new(keys, target.clone(), source));
            }
        }
        if let Some(map) = self.transient() {
            for (keys, target) in map.keymap.iter() {
                found.insert(
                    keys.clone(),
                    Binding::new(keys, target.clone(), BindingSource::Transient),
                );
            }
        }
        // A character fallback in a higher map can override an explicit
        // binding below it. Attribute each listed key through the same walk
        // used for dispatch, including those generated bindings.
        let mut bindings: Vec<Binding<B>> = found
            .into_values()
            .filter_map(|binding| self.binding_for(modes, &binding.keys))
            .collect();

        bindings.sort_by(|a, b| describe_keys(&a.keys).cmp(&describe_keys(&b.keys)));
        bindings
    }

    // ------------------------------------------------------------------
    // The transient keymap
    // ------------------------------------------------------------------

    /// Installs MAP, consulted before every other until it goes, in place of
    /// any map already installed: two maps cannot both win a key, and the
    /// newer is what was asked for last.
    pub fn set_transient(&mut self, map: TransientKeymap<B>) {
        self.transient = Some(map);
        self.dialog_drawn = None;
    }

    /// Takes the map down, if one is installed.
    pub fn clear_transient(&mut self) {
        self.transient = None;
        self.dialog_drawn = None;
    }

    /// Returns whether a map is installed: a one-key question is up.
    pub fn transient_active(&self) -> bool {
        self.transient.is_some()
    }

    /// Returns what the installed map is the question of, if anything.
    pub fn transient_owner(&self) -> Option<&'static str> {
        self.transient.as_ref().and_then(|map| map.owner)
    }

    /// Returns what the installed map wants shown, or nothing.
    pub fn transient_message(&self) -> String {
        self.transient
            .as_ref()
            .map(|map| map.message.clone())
            .unwrap_or_default()
    }

    /// Returns the question of the installed map whose answers are buttons, if
    /// it is one.
    pub fn dialog(&self) -> Option<&Dialog<B>> {
        self.transient.as_ref()?.dialog.as_ref()
    }

    /// Returns the same question, to select a button of it.
    pub fn dialog_mut(&mut self) -> Option<&mut Dialog<B>> {
        self.transient.as_mut()?.dialog.as_mut()
    }

    /// Keeps where a frame drew the buttons, `None` when it had no room.
    pub fn set_dialog_drawn(&mut self, layout: Option<DialogLayout>) {
        self.dialog_drawn = layout;
    }

    /// Returns where the last frame drew the buttons of the question up.
    pub fn dialog_drawn(&self) -> Option<&DialogLayout> {
        self.dialog_drawn.as_ref()
    }

    /// Returns the installed map, if any.
    pub fn transient(&self) -> Option<&TransientKeymap<B>> {
        self.transient.as_ref()
    }

    // ------------------------------------------------------------------
    // Completion sources
    // ------------------------------------------------------------------

    /// Returns MODE's completion sources, then the global ones unless MODE
    /// asks for its own alone, from the highest priority down, copied out:
    /// each is about to be called, and is arbitrary Lisp.
    pub fn completion_sources(&self, mode: &str) -> Vec<ELispExp<B>> {
        let (mut sources, global) = self
            .registry
            .get(mode)
            .map(|mode| (mode.completion_functions.clone(), mode.completion_global))
            .unwrap_or_else(|| (Vec::new(), true));
        if global {
            sources.extend(self.global_completions.iter().cloned());
        }
        // Stable, so that sources of one priority keep the order of their
        // lists, the mode's before the global ones.
        sources.sort_by(|a, b| {
            self.completion_priority(b)
                .total_cmp(&self.completion_priority(a))
        });
        sources
    }

    /// Returns the priority FUNCTION has as a completion source: the one it
    /// was last given, or 0.
    pub fn completion_priority(&self, function: &ELispExp<B>) -> f64 {
        self.completion_priorities
            .iter()
            .find(|(source, _)| source == function)
            .map_or(0.0, |(_, priority)| *priority)
    }

    /// Gives FUNCTION PRIORITY as a completion source, in every list it is in.
    pub fn set_completion_priority(&mut self, function: ELispExp<B>, priority: f64) {
        match self
            .completion_priorities
            .iter_mut()
            .find(|(source, _)| *source == function)
        {
            Some(entry) => entry.1 = priority,
            None => self.completion_priorities.push((function, priority)),
        }
    }

    /// Returns one list on its own: MODE's, or the global one for `None`;
    /// `None` if MODE is unknown.
    pub fn completion_list(&self, mode: Option<&str>) -> Option<Vec<ELispExp<B>>> {
        match mode {
            None => Some(self.global_completions.clone()),
            Some(name) => self
                .registry
                .get(name)
                .map(|mode| mode.completion_functions.clone()),
        }
    }

    /// Appends FUNCTION to MODE's sources, or to the global ones for `None`,
    /// and returns false if MODE is unknown.
    pub fn add_completion(&mut self, mode: Option<&str>, function: ELispExp<B>) -> bool {
        match mode {
            None => {
                self.global_completions.push(function);
                true
            }
            Some(name) => self.edit(name, |mode| mode.completion_functions.push(function)),
        }
    }

    /// Replaces a whole list, which is how a source is removed or the order
    /// changed, and, for a MODE, says whether the global sources follow its
    /// own when GLOBAL is given; false if MODE is unknown.
    pub fn set_completions(
        &mut self,
        mode: Option<&str>,
        functions: Vec<ELispExp<B>>,
        global: Option<bool>,
    ) -> bool {
        match mode {
            None => {
                self.global_completions = functions;
                true
            }
            Some(name) => self.edit(name, |mode| {
                mode.completion_functions = functions;
                if let Some(global) = global {
                    mode.completion_global = global;
                }
            }),
        }
    }

    // ------------------------------------------------------------------
    // File names, and repeat keys
    // ------------------------------------------------------------------

    /// Associates PATTERN with the selected mode and its optional feature.
    pub(crate) fn add_auto_mode(&mut self, pattern: regex::Regex, selection: AutoMode) {
        self.auto_modes.push((pattern, selection));
    }

    /// Returns the mode a file at PATH opens in: the first declared pattern
    /// matching the whole path, so that a pattern can name a directory.
    pub(crate) fn auto_mode_for(&self, path: &str) -> Option<AutoMode> {
        self.auto_modes
            .iter()
            .find(|(pattern, _)| pattern.is_match(path))
            .map(|(_, selection)| selection.clone())
    }

    /// Says that COMMAND may be repeated by pressing KEY on its own
    /// afterwards. Declared, not inferred from the binding: after `C-x C-f`,
    /// a bare `f` must not open another file.
    pub fn set_repeat_key(&mut self, command: &str, key: KeyEvent) {
        self.repeat_keys.insert(command.to_string(), key);
    }

    /// Returns the key that repeats COMMAND, if it has one.
    pub fn repeat_key(&self, command: &str) -> Option<KeyEvent> {
        self.repeat_keys.get(command).cloned()
    }

    // ------------------------------------------------------------------
    // Hooks
    // ------------------------------------------------------------------

    /// Registers FUNCTION under HOOK_NAME in every major mode, once.
    pub fn add_global_hook(&mut self, hook_name: &str, function: ELispExp<B>) {
        let hooks = self.global_hooks.entry(hook_name.to_string()).or_default();
        if !hooks.contains(&function) {
            hooks.push(function);
        }
    }

    /// Removes FUNCTION from HOOK in MODE, or from the global hooks for
    /// `None`, and returns false if MODE is unknown.
    pub fn remove_hook(&mut self, mode: Option<&str>, hook: &str, function: &ELispExp<B>) -> bool {
        if let Some(mode) = mode {
            return self.edit(mode, |mode| {
                if let Some(hooks) = mode.hooks.get_mut(hook) {
                    hooks.retain(|entry| entry != function);
                }
            });
        }
        if let Some(hooks) = self.global_hooks.get_mut(hook) {
            hooks.retain(|entry| entry != function);
        }
        true
    }

    /// Returns what is registered under HOOK_NAME for MODE and the minor
    /// modes MINORS: the major mode's own first, then each minor mode's in
    /// the order they were turned on, then the global ones.
    ///
    /// Copied out, and the caller gives this lock back before running them: a
    /// hook may call `add-hook` or `define-key`, which take it to write.
    pub fn hooks_for(&self, mode: &str, minors: &[String], hook_name: &str) -> Vec<ELispExp<B>> {
        self.hook_entries(mode, minors, hook_name)
            .into_iter()
            .map(|(_, function)| function)
            .collect()
    }

    /// Returns what [`Self::hooks_for`] returns, each function with the mode
    /// it was added for, `None` for the global ones: what taking one off
    /// again needs.
    pub fn hook_entries(
        &self,
        mode: &str,
        minors: &[String],
        hook_name: &str,
    ) -> Vec<HookEntry<B>> {
        let mut hooks: Vec<HookEntry<B>> = Vec::new();
        for name in std::iter::once(mode).chain(minors.iter().map(String::as_str)) {
            if let Some(functions) = self
                .registry
                .get(name)
                .and_then(|mode| mode.hooks.get(hook_name))
            {
                hooks.extend(
                    functions
                        .iter()
                        .map(|function| (Some(name.to_string()), function.clone())),
                );
            }
        }
        if let Some(functions) = self.global_hooks.get(hook_name) {
            hooks.extend(functions.iter().map(|function| (None, function.clone())));
        }
        hooks
    }

    /// Returns who is on HOOK_NAME in every mode: first the functions added
    /// for every mode, under `None`, then those of each mode that has some,
    /// by the mode's name. Lists that are empty are left out.
    pub fn hook_functions(&self, hook_name: &str) -> Vec<(Option<String>, Vec<ELispExp<B>>)> {
        let mut out = Vec::new();
        if let Some(functions) = self.global_hooks.get(hook_name)
            && !functions.is_empty()
        {
            out.push((None, functions.clone()));
        }
        let mut modes: Vec<(&String, &Vec<ELispExp<B>>)> = self
            .registry
            .iter()
            .filter_map(|(name, mode)| Some((name, mode.hooks.get(hook_name)?)))
            .filter(|(_, functions)| !functions.is_empty())
            .collect();
        modes.sort_by(|a, b| a.0.cmp(b.0));
        out.extend(
            modes
                .into_iter()
                .map(|(name, functions)| (Some(name.clone()), functions.clone())),
        );
        out
    }

    /// Declares the hook NAME as DECLARATION says, in place of what it was
    /// declared as before.
    pub fn declare_hook(&mut self, name: &str, declaration: HookDeclaration) {
        self.declared_hooks.insert(name.to_string(), declaration);
    }

    /// Returns what the hook NAME was declared as, or `None` when it was not.
    pub fn hook_declaration(&self, name: &str) -> Option<HookDeclaration> {
        self.declared_hooks.get(name).cloned()
    }

    /// Returns the names of the hooks declared, in order.
    pub fn declared_hook_names(&self) -> Vec<String> {
        self.declared_hooks.keys().cloned().collect()
    }
}
