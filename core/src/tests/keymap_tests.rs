//! Tests for configurable keymap definitions.

#[cfg(test)]
mod tests {
    use crate::{
        ELispExp,
        buffer::gap_buffer::GapBuffer,
        input::{Keymap, KeyEvent, fill_default_keymaps, parse_key_sequence},
        keymap::{
            BindingDefinition,
            KeymapCompileError,
            KeymapDefinition,
            KeymapRegistry,
        },
        managers::{BindingSource, Modes},
        modes::MajorMode,
    };

    type Definition = KeymapDefinition<GapBuffer>;
    type Registry = KeymapRegistry<GapBuffer>;

    fn keys(sequence: &str) -> Vec<KeyEvent> {
        parse_key_sequence(sequence)
            .expect("valid test key sequence")
    }

    #[test]
    fn new_definition_is_empty() {
        let map = Definition::new();

        assert!(map.is_empty());
        assert_eq!(map.len(), 0);
    }

    #[test]
    fn a_definition_can_hold_a_command() {
        let mut map = Definition::new();

        map.bind_command(
            keys("C-x C-f"),
            ELispExp::symbol("find-file".into()),
        );

        assert!(matches!(
            map.get(&keys("C-x C-f")),
            Some(BindingDefinition::Command(_))
        ));

        assert_eq!(map.len(), 1);
    }

    #[test]
    fn a_definition_can_reference_a_named_keymap() {
        let mut map = Definition::new();

        map.bind_prefix(
            keys("C-c"),
            "command-map".into(),
        );

        assert!(matches!(
            map.get(&keys("C-c")),
            Some(BindingDefinition::Prefix(name))
                if name == "command-map"
        ));
    }

    #[test]
    fn a_prefix_can_be_replaced_by_a_command() {
        let mut map = Definition::new();

        map.bind_prefix(
            keys("C-c"),
            "command-map".into(),
        );

        let previous = map.bind_command(
            keys("C-c"),
            ELispExp::symbol("copy-region".into()),
        );

        assert!(matches!(
            previous,
            Some(BindingDefinition::Prefix(name))
                if name == "command-map"
        ));

        assert!(matches!(
            map.get(&keys("C-c")),
            Some(BindingDefinition::Command(_))
        ));

        assert_eq!(map.len(), 1);
    }

    #[test]
    fn removing_a_prefix_returns_its_definition() {
        let mut map = Definition::new();

        map.bind_prefix(
            keys("C-c"),
            "command-map".into(),
        );

        let removed = map.remove(&keys("C-c"));

        assert!(matches!(
            removed,
            Some(BindingDefinition::Prefix(name))
                if name == "command-map"
        ));

        assert!(map.is_empty());
    }

    #[test]
    fn multiple_prefixes_can_reference_the_same_map() {
        let mut map = Definition::new();

        map.bind_prefix(
            keys("C-c"),
            "command-map".into(),
        );

        map.bind_prefix(
            keys("C-z"),
            "command-map".into(),
        );

        assert_eq!(map.len(), 2);

        for (_, binding) in map.iter() {
            assert!(matches!(
                binding,
                BindingDefinition::Prefix(name)
                    if name == "command-map"
            ));
        }
    }

    #[test]
    fn implicit_prefixes_are_not_stored_as_definitions() {
        let mut map = Definition::new();

        map.bind_command(
            keys("C-x r s"),
            ELispExp::symbol("copy-to-register".into()),
        );

        assert!(map.get(&keys("C-x")).is_none());
        assert!(map.get(&keys("C-x r")).is_none());

        assert!(matches!(
            map.get(&keys("C-x r s")),
            Some(BindingDefinition::Command(_))
        ));

        assert_eq!(map.len(), 1);
    }

    // ----------------------------------------------------------------
    // Named keymap registry
    // ----------------------------------------------------------------

    #[test]
    fn a_new_registry_is_empty() {
        let registry = Registry::new();

        assert!(registry.is_empty());
        assert_eq!(registry.len(), 0);
    }

    #[test]
    fn ensuring_a_keymap_creates_it() {
        let mut registry = Registry::new();

        registry.ensure("command-map");

        assert!(registry.contains("command-map"));
        assert_eq!(registry.len(), 1);

        let map = registry.get("command-map").unwrap();

        assert!(map.is_empty());
    }

    #[test]
    fn ensuring_an_existing_keymap_preserves_its_bindings() {
        let mut registry = Registry::new();

        registry.ensure("command-map").bind_command(
            keys("c"),
            ELispExp::symbol("compile".into()),
        );

        registry.ensure("command-map");

        let map = registry.get("command-map").unwrap();

        assert_eq!(registry.len(), 1);
        assert_eq!(map.len(), 1);

        assert!(matches!(
            map.get(&keys("c")),
            Some(BindingDefinition::Command(_))
        ));
    }

    #[test]
    fn independent_modules_can_extend_the_same_keymap() {
        let mut registry = Registry::new();

        // compile.lisp
        registry.ensure("command-map").bind_command(
            keys("c"),
            ELispExp::symbol("compile".into()),
        );

        // theme.lisp
        registry.ensure("command-map").bind_command(
            keys("t"),
            ELispExp::symbol("theme-list".into()),
        );

        // shell.lisp
        registry.ensure("command-map").bind_command(
            keys("!"),
            ELispExp::symbol("shell-command-on-region".into()),
        );

        let map = registry.get("command-map").unwrap();

        assert_eq!(map.len(), 3);

        assert!(map.get(&keys("c")).is_some());
        assert!(map.get(&keys("t")).is_some());
        assert!(map.get(&keys("!")).is_some());
    }

    #[test]
    fn named_keymaps_are_independent() {
        let mut registry = Registry::new();

        registry.ensure("command-map").bind_command(
            keys("c"),
            ELispExp::symbol("compile".into()),
        );

        registry.ensure("help-map");

        let command = registry.get("command-map").unwrap();
        let help = registry.get("help-map").unwrap();

        assert_eq!(registry.len(), 2);

        assert!(command.get(&keys("c")).is_some());
        assert!(help.get(&keys("c")).is_none());
    }

    #[test]
    fn looking_up_a_missing_keymap_does_not_create_it() {
        let mut registry = Registry::new();

        assert!(registry.get("missing-map").is_none());
        assert!(registry.get_mut("missing-map").is_none());

        assert!(!registry.contains("missing-map"));
        assert!(registry.is_empty());
    }

    #[test]
    fn a_named_keymap_can_reference_another_keymap() {
        let mut registry = Registry::new();

        registry.ensure("register-map").bind_command(
            keys("s"),
            ELispExp::symbol("copy-to-register".into()),
        );

        registry.ensure("ctl-x-map").bind_prefix(
            keys("r"),
            "register-map".into(),
        );

        let parent = registry.get("ctl-x-map").unwrap();

        let Some(BindingDefinition::Prefix(name)) =
            parent.get(&keys("r"))
        else {
            panic!("expected a prefix binding");
        };

        let child = registry.get(name).unwrap();

        assert!(matches!(
            child.get(&keys("s")),
            Some(BindingDefinition::Command(_))
        ));
    }

    // ----------------------------------------------------------------
    // Keymap compilation
    // ----------------------------------------------------------------

    #[test]
    fn compilation_preserves_existing_key_sequences() {
        let registry = Registry::new();
        let mut root = Definition::new();

        let command = ELispExp::symbol("find-file".into());

        root.bind_command(
            keys("C-x C-f"),
            command.clone(),
        );

        let compiled = registry.compile(&root).unwrap();

        assert_eq!(
            compiled.get(&keys("C-x C-f")),
            Some(&command)
        );

        assert!(compiled.is_prefix(&keys("C-x")));
        assert_eq!(compiled.len(), 1);
    }

    #[test]
    fn compilation_expands_a_named_prefix() {
        let mut registry = Registry::new();
        let mut root = Definition::new();

        let command = ELispExp::symbol("compile".into());

        registry.ensure("command-map").bind_command(
            keys("c"),
            command.clone(),
        );

        root.bind_prefix(
            keys("C-c"),
            "command-map".into(),
        );

        let compiled = registry.compile(&root).unwrap();

        assert!(compiled.is_prefix(&keys("C-c")));

        assert_eq!(
            compiled.get(&keys("C-c c")),
            Some(&command)
        );

        assert!(compiled.get(&keys("c")).is_none());
    }

    #[test]
    fn compilation_expands_nested_prefixes() {
        let mut registry = Registry::new();
        let mut root = Definition::new();

        let command =
            ELispExp::symbol("copy-to-register".into());

        registry.ensure("register-map").bind_command(
            keys("s"),
            command.clone(),
        );

        registry.ensure("ctl-x-map").bind_prefix(
            keys("r"),
            "register-map".into(),
        );

        root.bind_prefix(
            keys("C-x"),
            "ctl-x-map".into(),
        );

        let compiled = registry.compile(&root).unwrap();

        assert!(compiled.is_prefix(&keys("C-x")));
        assert!(compiled.is_prefix(&keys("C-x r")));

        assert_eq!(
            compiled.get(&keys("C-x r s")),
            Some(&command)
        );
    }

    #[test]
    fn compilation_allows_shared_keymaps() {
        let mut registry = Registry::new();
        let mut root = Definition::new();

        let command = ELispExp::symbol("compile".into());

        registry.ensure("command-map").bind_command(
            keys("c"),
            command.clone(),
        );

        root.bind_prefix(
            keys("C-c"),
            "command-map".into(),
        );

        root.bind_prefix(
            keys("C-z"),
            "command-map".into(),
        );

        let compiled = registry.compile(&root).unwrap();

        assert_eq!(
            compiled.get(&keys("C-c c")),
            Some(&command)
        );

        assert_eq!(
            compiled.get(&keys("C-z c")),
            Some(&command)
        );

        assert_eq!(compiled.len(), 2);
    }

    #[test]
    fn compilation_rejects_unknown_keymaps() {
        let registry = Registry::new();
        let mut root = Definition::new();

        root.bind_prefix(
            keys("C-c"),
            "missing-map".into(),
        );

        assert!(matches!(
            registry.compile(&root),
            Err(KeymapCompileError::UnknownKeymap(name))
            if name == "missing-map"
        ));
    }

    #[test]
    fn compilation_rejects_circular_references() {
        let mut registry = Registry::new();
        let mut root = Definition::new();

        registry.ensure("map-a").bind_prefix(
            keys("a"),
            "map-b".into(),
        );

        registry.ensure("map-b").bind_prefix(
            keys("b"),
            "map-a".into(),
        );

        root.bind_prefix(
            keys("C-c"),
            "map-a".into(),
        );

        assert!(matches!(
            registry.compile(&root),
            Err(KeymapCompileError::CircularReference(path))
            if path == ["map-a", "map-b", "map-a"]
        ));
    }

    #[test]
    fn compilation_rejects_duplicate_bindings() {
        let mut registry = Registry::new();
        let mut root = Definition::new();

        registry.ensure("command-map").bind_command(
            keys("c"),
            ELispExp::symbol("compile".into()),
        );

        root.bind_prefix(
            keys("C-c"),
            "command-map".into(),
        );

        root.bind_command(
            keys("C-c c"),
            ELispExp::symbol("another-command".into()),
        );

        assert!(matches!(
            registry.compile(&root),
            Err(KeymapCompileError::DuplicateBinding(sequence))
            if sequence == keys("C-c c")
        ));
    }

    #[test]
    fn an_exact_binding_can_temporarily_hide_a_prefix() {
        let registry = Registry::new();
        let mut root = Definition::new();

        let command = ELispExp::symbol("find-file".into());

        root.bind_command(
            keys("C-x C-f"),
            command.clone(),
        );

        root.bind_command(
            keys("C-x"),
            ELispExp::symbol("some-command".into()),
        );

        let compiled = registry.compile(&root).unwrap();

        assert!(compiled.get(&keys("C-x")).is_some());
        assert!(compiled.is_prefix(&keys("C-x")));

        assert_eq!(
            compiled.get(&keys("C-x C-f")),
            Some(&command)
        );

        root.remove(&keys("C-x"));

        let compiled = registry.compile(&root).unwrap();

        assert!(compiled.get(&keys("C-x")).is_none());
        assert!(compiled.is_prefix(&keys("C-x")));

        assert_eq!(
            compiled.get(&keys("C-x C-f")),
            Some(&command)
        );
    }

    #[test]
    fn compilation_rejects_empty_sequences() {
        let registry = Registry::new();
        let mut root = Definition::new();

        root.bind_command(
            Vec::new(),
            ELispExp::symbol("some-command".into()),
        );

        assert!(matches!(
            registry.compile(&root),
            Err(KeymapCompileError::EmptySequence)
        ));
    }

    #[test]
    fn moving_a_prefix_moves_all_its_bindings() {
        let mut registry = Registry::new();
        let mut root = Definition::new();

        let commands = registry.ensure("command-map");

        commands.bind_command(
            keys("c"),
            ELispExp::symbol("compile".into()),
        );

        commands.bind_command(
            keys("t"),
            ELispExp::symbol("theme-list".into()),
        );

        root.bind_prefix(
            keys("C-c"),
            "command-map".into(),
        );

        let before = registry.compile(&root).unwrap();

        assert!(before.get(&keys("C-c c")).is_some());
        assert!(before.get(&keys("C-c t")).is_some());

        // Move the prefix without changing the named map.
        root.remove(&keys("C-c"));

        root.bind_prefix(
            keys("C-z"),
            "command-map".into(),
        );

        let after = registry.compile(&root).unwrap();

        assert!(after.get(&keys("C-c c")).is_none());
        assert!(after.get(&keys("C-c t")).is_none());

        assert!(!after.is_prefix(&keys("C-c")));
        assert!(after.is_prefix(&keys("C-z")));

        assert_eq!(
            after.get(&keys("C-z c")),
            before.get(&keys("C-c c"))
        );

        assert_eq!(
            after.get(&keys("C-z t")),
            before.get(&keys("C-c t"))
        );

        assert_eq!(registry.get("command-map").unwrap().len(), 2);
    }

    // ----------------------------------------------------------------
    // Integration with Modes
    // ----------------------------------------------------------------

    #[test]
    fn global_compilation_preserves_bootstrap_bindings() {
        let mut original = Keymap::<GapBuffer>::new();

        fill_default_keymaps(&mut original);

        let mut modes = Modes::new(original.clone());

        modes.bind_global_command(
            keys("C-c c"),
            ELispExp::symbol("compile".into()),
        ).unwrap();

        let compiled = modes.global_keymap();

        for (sequence, command) in original.iter() {
            assert_eq!(
                compiled.get(sequence),
                Some(command)
            );
        }

        assert!(compiled.get(&keys("C-c c")).is_some());
    }

    #[test]
    fn recompilation_preserves_both_fallback_handlers() {
        let mut original = Keymap::<GapBuffer>::new();

        let character =
            ELispExp::symbol("self-insert".into());

        let key =
            ELispExp::symbol("handle-other-key".into());

        original.set_character_handler(character.clone());
        original.set_key_handler(key.clone());

        let mut modes = Modes::new(original);

        modes.bind_global_command(
            keys("C-c c"),
            ELispExp::symbol("compile".into()),
        ).unwrap();

        modes.unbind_global(
            &keys("C-c c"),
        ).unwrap();

        let compiled = modes.global_keymap();

        assert_eq!(
            compiled.character_handler(),
            Some(&character)
        );

        assert_eq!(
            compiled.key_handler(),
            Some(&key)
        );
    }

    #[test]
    fn global_recompilation_preserves_character_input() {
        let mut original = Keymap::<GapBuffer>::new();

        fill_default_keymaps(&mut original);

        let mut modes = Modes::new(original);

        let before = modes
            .global_keymap()
            .binding(&keys("è"))
            .expect("character handler");

        modes.bind_global_command(
            keys("C-c t"),
            ELispExp::symbol("theme-list".into()),
        ).unwrap();

        let after = modes
            .global_keymap()
            .binding(&keys("è"))
            .expect("character handler after compilation");

        assert_eq!(before, after);
    }

    #[test]
    fn modes_can_compile_a_named_global_prefix() {
        let mut modes =
            Modes::<GapBuffer>::new(Keymap::new());

        let command = ELispExp::symbol("compile".into());

        modes.edit_global_keymaps(|root, registry| {
            registry.ensure("command-map").bind_command(
                keys("c"),
                command.clone(),
            );

            root.bind_prefix(
                keys("C-c"),
                "command-map".into(),
            );

            Ok(())
        }).unwrap();

        let compiled = modes.global_keymap();

        assert!(compiled.is_prefix(&keys("C-c")));

        assert_eq!(
            compiled.get(&keys("C-c c")),
            Some(&command)
        );
    }

    #[test]
    fn failed_compilation_preserves_configuration_and_bindings() {
        let mut modes =
            Modes::<GapBuffer>::new(Keymap::new());

        let command = ELispExp::symbol("compile".into());

        modes.bind_global_command(
            keys("C-c c"),
            command.clone(),
        ).unwrap();

        let result = modes.edit_global_keymaps(|root, registry| {
            registry.ensure("temporary-map");

            root.bind_prefix(
                keys("C-z"),
                "missing-map".into(),
            );

            Ok(())
        });

        assert!(matches!(
            result,
            Err(KeymapCompileError::UnknownKeymap(_))
        ));

        assert_eq!(
            modes.global_keymap().get(&keys("C-c c")),
            Some(&command)
        );

        assert!(!modes.global_keymap().is_prefix(
            &keys("C-z")
        ));

        modes.edit_global_keymaps(|root, registry| {
            assert!(!registry.contains("temporary-map"));
            assert!(root.get(&keys("C-z")).is_none());

            Ok(())
        }).unwrap();
    }

    #[test]
    fn removing_a_global_command_exposes_its_prefix() {
        let mut modes =
            Modes::<GapBuffer>::new(Keymap::new());

        let command = ELispExp::symbol("find-file".into());

        modes.bind_global_command(
            keys("C-x C-f"),
            command.clone(),
        ).unwrap();

        modes.bind_global_command(
            keys("C-x"),
            ELispExp::symbol("some-command".into()),
        ).unwrap();

        assert!(
            modes.global_keymap().get(&keys("C-x")).is_some()
        );

        modes.unbind_global(&keys("C-x")).unwrap();

        let compiled = modes.global_keymap();

        assert!(compiled.get(&keys("C-x")).is_none());
        assert!(compiled.is_prefix(&keys("C-x")));

        assert_eq!(
            compiled.get(&keys("C-x C-f")),
            Some(&command)
        );
    }

    #[test]
    fn modes_can_move_a_global_prefix_atomically() {
        let mut modes =
            Modes::<GapBuffer>::new(Keymap::new());

        let command = ELispExp::symbol("compile".into());

        modes.edit_global_keymaps(|root, registry| {
            registry.ensure("command-map").bind_command(
                keys("c"),
                command.clone(),
            );

            root.bind_prefix(
                keys("C-c"),
                "command-map".into(),
            );

            Ok(())
        }).unwrap();

        modes.edit_global_keymaps(|root, _| {
            root.remove(&keys("C-c"));

            root.bind_prefix(
                keys("C-z"),
                "command-map".into(),
            );

            Ok(())
        }).unwrap();

        let compiled = modes.global_keymap();

        assert!(!compiled.is_prefix(&keys("C-c")));
        assert!(compiled.is_prefix(&keys("C-z")));

        assert!(compiled.get(&keys("C-c c")).is_none());

        assert_eq!(
            compiled.get(&keys("C-z c")),
            Some(&command)
        );
    }

    #[test]
    fn direct_bindings_do_not_recompile_the_global_keymap() {
        let mut modes =
            Modes::<GapBuffer>::new(Keymap::new());

        for i in 0..1000 {
            let sequence = format!(
                "C-c {} {} {}",
                i / 100,
                (i / 10) % 10,
                i % 10,
            );

            modes.bind_global_command(
                keys(&sequence),
                ELispExp::symbol("some-command".into()),
            ).unwrap();
        }

        assert_eq!(modes.global_keymap().len(), 1000);
        assert_eq!(modes.global_expansions(), 1000);
        assert_eq!(modes.global_recompilations(), 0);
    }

    #[test]
    fn replacing_a_direct_command_is_incremental() {
        let mut modes =
            Modes::<GapBuffer>::new(Keymap::new());

        modes.bind_global_command(
            keys("C-a"),
            ELispExp::symbol("first-command".into()),
        ).unwrap();

        let replacement =
            ELispExp::symbol("second-command".into());

        modes.bind_global_command(
            keys("C-a"),
            replacement.clone(),
        ).unwrap();

        assert_eq!(modes.global_expansions(), 1);
        assert_eq!(modes.global_recompilations(), 0);

        assert_eq!(
            modes.global_keymap().get(&keys("C-a")),
            Some(&replacement)
        );
    }

    #[test]
    fn removing_a_direct_command_is_incremental() {
        let mut modes =
            Modes::<GapBuffer>::new(Keymap::new());

        modes.bind_global_command(
            keys("C-c a"),
            ELispExp::symbol("first-command".into()),
        ).unwrap();

        modes.bind_global_command(
            keys("C-c b"),
            ELispExp::symbol("second-command".into()),
        ).unwrap();

        modes.unbind_global(&keys("C-c a")).unwrap();

        assert_eq!(modes.global_expansions(), 1);
        assert_eq!(modes.global_recompilations(), 0);

        assert!(modes.global_keymap().is_prefix(
            &keys("C-c")
        ));

        modes.unbind_global(&keys("C-c b")).unwrap();

        assert_eq!(modes.global_expansions(), 0);
        assert_eq!(modes.global_recompilations(), 0);

        assert!(!modes.global_keymap().is_prefix(
            &keys("C-c")
        ));
    }

    #[test]
    fn direct_commands_remain_incremental_with_named_maps() {
        let mut modes =
            Modes::<GapBuffer>::new(Keymap::new());

        modes.edit_global_keymaps(|root, registry| {
            registry.ensure("command-map").bind_command(
                keys("c"),
                ELispExp::symbol("compile".into()),
            );

            root.bind_prefix(
                keys("C-c"),
                "command-map".into(),
            );

            Ok(())
        }).unwrap();

        assert_eq!(modes.global_recompilations(), 1);
        assert_eq!(modes.global_expansions(), 2);

        modes.bind_global_command(
            keys("C-a"),
            ELispExp::symbol("beginning-of-line".into()),
        ).unwrap();

        assert_eq!(modes.global_recompilations(), 1);
        assert_eq!(modes.global_expansions(), 3);

        assert!(
            modes.global_keymap().get(&keys("C-c c")).is_some()
        );

        assert!(
            modes.global_keymap().get(&keys("C-a")).is_some()
        );
    }

    #[test]
    fn incremental_binding_cannot_overwrite_an_expanded_command() {
        let mut modes =
            Modes::<GapBuffer>::new(Keymap::new());

        let command = ELispExp::symbol("compile".into());

        modes.edit_global_keymaps(|root, registry| {
            registry.ensure("command-map").bind_command(
                keys("c"),
                command.clone(),
            );

            root.bind_prefix(
                keys("C-c"),
                "command-map".into(),
            );

            Ok(())
        }).unwrap();

        let result = modes.bind_global_command(
            keys("C-c c"),
            ELispExp::symbol("another-command".into()),
        );

        assert!(matches!(
            result,
            Err(KeymapCompileError::DuplicateBinding(sequence))
            if sequence == keys("C-c c")
        ));

        assert_eq!(
            modes.global_keymap().get(&keys("C-c c")),
            Some(&command)
        );

        assert_eq!(modes.global_expansions(), 2);

        // The configuration must still compile successfully.
        modes.edit_global_keymaps(|_, _| Ok(())).unwrap();
    }

    #[test]
    fn removing_a_named_prefix_recompiles_the_keymap() {
        let mut modes =
            Modes::<GapBuffer>::new(Keymap::new());

        modes.edit_global_keymaps(|root, registry| {
            registry.ensure("command-map").bind_command(
                keys("c"),
                ELispExp::symbol("compile".into()),
            );

            root.bind_prefix(
                keys("C-c"),
                "command-map".into(),
            );

            Ok(())
        }).unwrap();

        assert_eq!(modes.global_recompilations(), 1);

        modes.unbind_global(&keys("C-c")).unwrap();

        assert_eq!(modes.global_recompilations(), 2);
        assert_eq!(modes.global_expansions(), 0);

        assert!(modes.global_keymap().is_empty());
    }

    #[test]
    fn incremental_bindings_survive_full_recompilation() {
        let mut modes =
            Modes::<GapBuffer>::new(Keymap::new());

        for sequence in [
            "C-a",
            "C-c c",
            "C-x C-f",
            "C-x r s",
            "C-x r i",
        ] {
            modes.bind_global_command(
                keys(sequence),
                ELispExp::symbol("some-command".into()),
            ).unwrap();
        }

        modes.unbind_global(&keys("C-x r i")).unwrap();

        let before = modes.global_keymap().clone();
        let expansions = modes.global_expansions();

        // Force a full compilation without changing definitions.
        modes.edit_global_keymaps(|_, _| Ok(())).unwrap();

        let after = modes.global_keymap();

        assert_eq!(before.len(), after.len());
        assert_eq!(expansions, modes.global_expansions());

        for (sequence, command) in before.iter() {
            assert_eq!(
                after.get(sequence),
                Some(command)
            );

            for len in 1..sequence.len() {
                assert!(after.is_prefix(&sequence[..len]));
            }
        }

        assert!(after.get(&keys("C-x r i")).is_none());
    }

    // ----------------------------------------------------------------
    // Named keymap paths
    // ----------------------------------------------------------------

    #[test]
    fn compilation_records_named_keymap_paths() {
        let mut registry = Registry::new();
        let mut root = Definition::new();

        registry.ensure("command-map");

        root.bind_prefix(
            keys("C-c"),
            "command-map".into(),
        );

        let compiled = registry.compile_full(&root).unwrap();

        let paths = compiled.paths.get("command-map");

        assert_eq!(paths.len(), 1);
        assert_eq!(paths[0], keys("C-c"));
    }

    #[test]
    fn compilation_records_complete_nested_paths() {
        let mut registry = Registry::new();
        let mut root = Definition::new();

        registry.ensure("register-map");

        registry.ensure("ctl-x-map").bind_prefix(
            keys("r"),
            "register-map".into(),
        );

        root.bind_prefix(
            keys("C-x"),
            "ctl-x-map".into(),
        );

        let compiled = registry.compile_full(&root).unwrap();

        assert_eq!(
            compiled.paths.get("ctl-x-map")[0],
            keys("C-x")
        );

        assert_eq!(
            compiled.paths.get("register-map")[0],
            keys("C-x r")
        );

        assert_eq!(compiled.paths.len(), 2);
    }

    #[test]
    fn a_shared_keymap_has_multiple_paths() {
        let mut registry = Registry::new();
        let mut root = Definition::new();

        registry.ensure("command-map");

        root.bind_prefix(
            keys("C-c"),
            "command-map".into(),
        );

        root.bind_prefix(
            keys("C-z"),
            "command-map".into(),
        );

        let compiled = registry.compile_full(&root).unwrap();

        let paths = compiled.paths.get("command-map");

        assert_eq!(paths.len(), 2);

        assert!(paths.contains(&keys("C-c")));
        assert!(paths.contains(&keys("C-z")));
    }

    #[test]
    fn an_empty_named_keymap_still_has_a_path() {
        let mut registry = Registry::new();
        let mut root = Definition::new();

        registry.ensure("empty-map");

        root.bind_prefix(
            keys("C-c"),
            "empty-map".into(),
        );

        let compiled = registry.compile_full(&root).unwrap();

        assert!(compiled.keymap.is_empty());

        assert!(compiled.paths.contains("empty-map"));

        assert_eq!(
            compiled.paths.get("empty-map")[0],
            keys("C-c")
        );
    }

    #[test]
    fn moving_a_prefix_updates_its_recorded_paths() {
        let mut modes =
            Modes::<GapBuffer>::new(Keymap::new());

        modes.edit_global_keymaps(|root, registry| {
            registry.ensure("command-map");

            root.bind_prefix(
                keys("C-c"),
                "command-map".into(),
            );

            Ok(())
        }).unwrap();

        assert_eq!(
            modes.keymap_paths("command-map")[0],
            keys("C-c")
        );

        modes.edit_global_keymaps(|root, _| {
            root.remove(&keys("C-c"));

            root.bind_prefix(
                keys("C-z"),
                "command-map".into(),
            );

            Ok(())
        }).unwrap();

        let paths = modes.keymap_paths("command-map");

        assert_eq!(paths.len(), 1);
        assert_eq!(paths[0], keys("C-z"));
    }

    #[test]
    fn failed_compilation_preserves_named_keymap_paths() {
        let mut modes =
            Modes::<GapBuffer>::new(Keymap::new());

        modes.edit_global_keymaps(|root, registry| {
            registry.ensure("command-map");

            root.bind_prefix(
                keys("C-c"),
                "command-map".into(),
            );

            Ok(())
        }).unwrap();

        let result = modes.edit_global_keymaps(|root, _| {
            root.remove(&keys("C-c"));

            root.bind_prefix(
                keys("C-z"),
                "missing-map".into(),
            );

            Ok(())
        });

        assert!(result.is_err());

        let paths = modes.keymap_paths("command-map");

        assert_eq!(paths.len(), 1);
        assert_eq!(paths[0], keys("C-c"));

        assert!(
            modes.keymap_paths("missing-map").is_empty()
        );
    }

    // ----------------------------------------------------------------
    // Mode-specific named keymap extensions
    // ----------------------------------------------------------------

    fn modes_with_command_map() -> Modes<GapBuffer> {
        let mut modes =
            Modes::<GapBuffer>::new(Keymap::new());

        modes.insert(
            "rust-mode",
            MajorMode::new("rust-mode"),
        );

        modes.insert(
            "python-mode",
            MajorMode::new("python-mode"),
        );

        modes.edit_global_keymaps(|root, registry| {
            registry.ensure("command-map").bind_command(
                keys("c"),
                ELispExp::symbol("compile".into()),
            );

            root.bind_prefix(
                keys("C-c"),
                "command-map".into(),
            );

            Ok(())
        }).unwrap();

        modes
    }

    #[test]
    fn a_mode_can_extend_a_named_keymap() {
        let mut modes = modes_with_command_map();

        let command =
            ELispExp::symbol("cargo-build".into());

        assert!(modes.set_mode_map_key(
            "rust-mode",
            "command-map",
            keys("b"),
            Some(command.clone()),
        ).unwrap());

        let binding = modes.binding_for(
            &["rust-mode"],
            &keys("C-c b"),
        ).unwrap();

        assert_eq!(binding.target, command);
        assert_eq!(binding.source, BindingSource::Mode);

        let global = modes.binding_for(
            &["rust-mode"],
            &keys("C-c c"),
        ).unwrap();

        assert_eq!(global.source, BindingSource::Global);
    }

    #[test]
    fn named_extensions_are_local_to_their_mode() {
        let mut modes = modes_with_command_map();

        modes.set_mode_map_key(
            "rust-mode",
            "command-map",
            keys("b"),
            Some(ELispExp::symbol("cargo-build".into())),
        ).unwrap();

        assert!(modes.binding_for(
            &["rust-mode"],
            &keys("C-c b"),
        ).is_some());

        assert!(modes.binding_for(
            &["python-mode"],
            &keys("C-c b"),
        ).is_none());

        assert!(modes.binding_for(
            &[],
            &keys("C-c b"),
        ).is_none());
    }

    #[test]
    fn moving_a_prefix_moves_all_mode_extensions() {
        let mut modes = modes_with_command_map();

        modes.set_mode_map_key(
            "rust-mode",
            "command-map",
            keys("b"),
            Some(ELispExp::symbol("cargo-build".into())),
        ).unwrap();

        modes.set_mode_map_key(
            "python-mode",
            "command-map",
            keys("r"),
            Some(ELispExp::symbol("python-run".into())),
        ).unwrap();

        modes.edit_global_keymaps(|root, _| {
            root.remove(&keys("C-c"));

            root.bind_prefix(
                keys("C-z"),
                "command-map".into(),
            );

            Ok(())
        }).unwrap();

        for (mode, suffix, command) in [
            ("rust-mode", "b", "cargo-build"),
            ("python-mode", "r", "python-run"),
        ] {
            let old = keys(&format!("C-c {suffix}"));
            let new = keys(&format!("C-z {suffix}"));

            assert!(modes.binding_for(
                &[mode],
                &old,
            ).is_none());

            let binding = modes.binding_for(
                &[mode],
                &new,
            ).unwrap();

            assert_eq!(
                binding.target,
                ELispExp::symbol(command.into())
            );

            assert_eq!(
                binding.source,
                BindingSource::Mode
            );
        }

        assert!(modes.binding_for(
            &[],
            &keys("C-z c"),
        ).is_some());
    }

    #[test]
    fn direct_mode_bindings_take_precedence_over_extensions() {
        let mut modes = modes_with_command_map();

        modes.set_mode_map_key(
            "rust-mode",
            "command-map",
            keys("b"),
            Some(ELispExp::symbol("cargo-build".into())),
        ).unwrap();

        modes.edit("rust-mode", |mode| {
            mode.keymaps.insert(
                keys("C-c b"),
                ELispExp::symbol("special-build".into()),
            );
        });

        let binding = modes.binding_for(
            &["rust-mode"],
            &keys("C-c b"),
        ).unwrap();

        assert_eq!(
            binding.target,
            ELispExp::symbol("special-build".into())
        );

        modes.edit("rust-mode", |mode| {
            mode.keymaps.remove(&keys("C-c b"));
        });

        let binding = modes.binding_for(
            &["rust-mode"],
            &keys("C-c b"),
        ).unwrap();

        assert_eq!(
            binding.target,
            ELispExp::symbol("cargo-build".into())
        );
    }

    #[test]
    fn minor_mode_extensions_take_precedence() {
        let mut modes = modes_with_command_map();

        let mut minor = MajorMode::new("build-mode");

        minor.lighter = Some(" Build".into());

        modes.insert("build-mode", minor);

        modes.set_mode_map_key(
            "rust-mode",
            "command-map",
            keys("b"),
            Some(ELispExp::symbol("cargo-build".into())),
        ).unwrap();

        modes.set_mode_map_key(
            "build-mode",
            "command-map",
            keys("b"),
            Some(ELispExp::symbol("build-project".into())),
        ).unwrap();

        let binding = modes.binding_for(
            &["build-mode", "rust-mode"],
            &keys("C-c b"),
        ).unwrap();

        assert_eq!(
            binding.target,
            ELispExp::symbol("build-project".into())
        );

        assert_eq!(
            binding.source,
            BindingSource::Minor
        );
    }

    #[test]
    fn an_empty_named_map_can_have_mode_extensions() {
        let mut modes = modes_with_command_map();

        modes.edit_global_keymaps(|root, registry| {
            registry.ensure("tools-map");

            root.bind_prefix(
                keys("C-z"),
                "tools-map".into(),
            );

            Ok(())
        }).unwrap();

        modes.set_mode_map_key(
            "rust-mode",
            "tools-map",
            keys("f"),
            Some(ELispExp::symbol("cargo-fmt".into())),
        ).unwrap();

        assert!(modes.is_prefix(
            &["rust-mode"],
            &keys("C-z"),
        ));

        assert!(!modes.is_prefix(
            &["python-mode"],
            &keys("C-z"),
        ));

        assert!(modes.binding_for(
            &["rust-mode"],
            &keys("C-z f"),
        ).is_some());
    }

    #[test]
    fn binding_listing_includes_mode_extensions() {
        let mut modes = modes_with_command_map();

        modes.set_mode_map_key(
            "rust-mode",
            "command-map",
            keys("b"),
            Some(ELispExp::symbol("cargo-build".into())),
        ).unwrap();

        let bindings = modes.bindings(&["rust-mode"]);

        assert!(bindings.iter().any(|binding| {
            binding.keys == keys("C-c b")
                && binding.source == BindingSource::Mode
        }));

        assert!(bindings.iter().any(|binding| {
            binding.keys == keys("C-c c")
                && binding.source == BindingSource::Global
        }));
    }

    #[test]
    fn removing_an_extension_preserves_global_bindings() {
        let mut modes = modes_with_command_map();

        modes.set_mode_map_key(
            "rust-mode",
            "command-map",
            keys("c"),
            Some(ELispExp::symbol("cargo-check".into())),
        ).unwrap();

        let local = modes.binding_for(
            &["rust-mode"],
            &keys("C-c c"),
        ).unwrap();

        assert_eq!(local.source, BindingSource::Mode);

        modes.set_mode_map_key(
            "rust-mode",
            "command-map",
            keys("c"),
            None,
        ).unwrap();

        let global = modes.binding_for(
            &["rust-mode"],
            &keys("C-c c"),
        ).unwrap();

        assert_eq!(global.source, BindingSource::Global);

        assert_eq!(
            global.target,
            ELispExp::symbol("compile".into())
        );
    }

    #[test]
    fn extension_collision_rolls_back_a_global_remap() {
        let mut modes = modes_with_command_map();

        modes.edit_global_keymaps(|root, registry| {
            registry.ensure("tools-map");

            root.bind_prefix(
                keys("C-z"),
                "tools-map".into(),
            );

            Ok(())
        }).unwrap();

        modes.set_mode_map_key(
            "rust-mode",
            "command-map",
            keys("r f"),
            Some(ELispExp::symbol("first".into())),
        ).unwrap();

        modes.set_mode_map_key(
            "rust-mode",
            "tools-map",
            keys("f"),
            Some(ELispExp::symbol("second".into())),
        ).unwrap();

        let result = modes.edit_global_keymaps(|root, _| {
            root.remove(&keys("C-z"));

            root.bind_prefix(
                keys("C-c r"),
                "tools-map".into(),
            );

            Ok(())
        });

        assert!(matches!(
            result,
            Err(KeymapCompileError::DuplicateBinding(sequence))
            if sequence == keys("C-c r f")
        ));

        assert_eq!(
            modes.keymap_paths("tools-map")[0],
            keys("C-z")
        );

        assert_eq!(
            modes.binding_for(
                &["rust-mode"],
                &keys("C-z f"),
            ).unwrap().target,
            ELispExp::symbol("second".into())
        );

        assert_eq!(
            modes.binding_for(
                &["rust-mode"],
                &keys("C-c r f"),
            ).unwrap().target,
            ELispExp::symbol("first".into())
        );
    }

    // ----------------------------------------------------------------
    // Moving named prefixes
    // ----------------------------------------------------------------

    #[test]
    fn remapping_a_prefix_moves_its_definition() {
        let mut root = Definition::new();

        root.bind_prefix(
            keys("C-c"),
            "command-map".into(),
        );

        root.remap_prefix(
            &keys("C-c"),
            keys("C-z"),
        ).unwrap();

        assert!(root.get(&keys("C-c")).is_none());

        assert!(matches!(
            root.get(&keys("C-z")),
            Some(BindingDefinition::Prefix(name))
            if name == "command-map"
        ));

        assert_eq!(root.len(), 1);
    }

    #[test]
    fn remapping_a_missing_prefix_is_an_error() {
        let mut root = Definition::new();

        let result = root.remap_prefix(
            &keys("C-c"),
            keys("C-z"),
        );

        assert!(matches!(
            result,
            Err(KeymapCompileError::NotNamedPrefix(_))
        ));

        assert!(root.is_empty());
    }

    #[test]
    fn a_command_cannot_be_moved_as_a_named_prefix() {
        let mut root = Definition::new();

        root.bind_command(
            keys("C-a"),
            ELispExp::symbol("beginning-of-line".into()),
        );

        let result = root.remap_prefix(
            &keys("C-a"),
            keys("C-z"),
        );

        assert!(matches!(
            result,
            Err(KeymapCompileError::NotNamedPrefix(_))
        ));

        assert!(matches!(
            root.get(&keys("C-a")),
            Some(BindingDefinition::Command(_))
        ));
    }

    #[test]
    fn remapping_preserves_an_occupied_destination() {
        let mut root = Definition::new();

        root.bind_prefix(
            keys("C-c"),
            "command-map".into(),
        );

        root.bind_command(
            keys("C-a"),
            ELispExp::symbol("beginning-of-line".into()),
        );

        let result = root.remap_prefix(
            &keys("C-c"),
            keys("C-a"),
        );

        assert!(matches!(
            result,
            Err(
                KeymapCompileError::PrefixDestinationOccupied(_)
            )
        ));

        assert!(matches!(
            root.get(&keys("C-c")),
            Some(BindingDefinition::Prefix(_))
        ));

        assert!(matches!(
            root.get(&keys("C-a")),
            Some(BindingDefinition::Command(_))
        ));
    }

    #[test]
    fn remapping_cannot_replace_another_prefix() {
        let mut root = Definition::new();

        root.bind_prefix(
            keys("C-c"),
            "command-map".into(),
        );

        root.bind_prefix(
            keys("C-x"),
            "ctl-x-map".into(),
        );

        let result = root.remap_prefix(
            &keys("C-c"),
            keys("C-x"),
        );

        assert!(matches!(
            result,
            Err(
                KeymapCompileError::PrefixDestinationOccupied(_)
            )
        ));

        assert_eq!(root.len(), 2);

        assert!(matches!(
            root.get(&keys("C-x")),
            Some(BindingDefinition::Prefix(name))
            if name == "ctl-x-map"
        ));
    }

    #[test]
    fn moving_a_prefix_to_itself_is_harmless() {
        let mut root = Definition::new();

        root.bind_prefix(
            keys("C-c"),
            "command-map".into(),
        );

        root.remap_prefix(
            &keys("C-c"),
            keys("C-c"),
        ).unwrap();

        assert_eq!(root.len(), 1);

        assert!(matches!(
            root.get(&keys("C-c")),
            Some(BindingDefinition::Prefix(name))
            if name == "command-map"
        ));
    }

    #[test]
    fn remapping_preserves_other_paths_to_the_same_map() {
        let mut modes = modes_with_command_map();

        modes.define_prefix(
            None,
            keys("<f8>"),
            Some("command-map"),
        ).unwrap();

        modes.remap_prefix(
            None,
            &keys("C-c"),
            keys("C-z"),
        ).unwrap();

        let paths = modes.keymap_paths("command-map");

        assert_eq!(paths.len(), 2);

        assert!(paths.contains(&keys("C-z")));
        assert!(paths.contains(&keys("<f8>")));

        assert!(modes.binding_for(
            &[],
            &keys("C-z c"),
        ).is_some());

        assert!(modes.binding_for(
            &[],
            &keys("<f8> c"),
        ).is_some());

        assert!(modes.binding_for(
            &[],
            &keys("C-c c"),
        ).is_none());
    }

    #[test]
    fn a_remap_rolls_back_on_an_expanded_binding_collision() {
        let mut modes = modes_with_command_map();

        modes.bind_global_command(
            keys("C-z c"),
            ELispExp::symbol("existing-command".into()),
        ).unwrap();

        let result = modes.remap_prefix(
            None,
            &keys("C-c"),
            keys("C-z"),
        );

        assert!(matches!(
            result,
            Err(KeymapCompileError::DuplicateBinding(_))
        ));

        assert_eq!(
            modes.keymap_paths("command-map")[0],
            keys("C-c")
        );

        assert_eq!(
            modes.binding_for(
                &[],
                &keys("C-c c"),
            ).unwrap().target,
            ELispExp::symbol("compile".into())
        );

        assert_eq!(
            modes.binding_for(
                &[],
                &keys("C-z c"),
            ).unwrap().target,
            ELispExp::symbol("existing-command".into())
        );
    }
}
