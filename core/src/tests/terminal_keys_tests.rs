//! The default keys as a terminal sends them, which are fewer than a window
//! receives: what the `keymaps' page says is lost there is what
//! `KeyEvent::arrives_from_a_terminal` says, and every command with a key has
//! one that arrives.
//!
//! Design: `doc/architettura-editor.typ, <mod-common-keymaps>`.
#[cfg(test)]
mod tests {
    use crate::buffer::gap_buffer::GapBuffer;
    use crate::editor::{EditorState, create_global_env};
    use crate::input::{KeyCode, KeyEvent, KeyModifiers, describe_keys, parse_key};
    use crate::tests::shipped::{load_default_modules, man_page};
    use risp::{Env, LispExp};
    use std::collections::{BTreeMap, HashMap};
    use std::sync::Arc;

    type Ctx = EditorState<GapBuffer>;

    /// The commands with a key in a window alone: a terminal draws text at one
    /// size, `M-- C-M-k` kills an expression backwards, and most terminals
    /// keep a click with Shift for a selection of their own.
    const WINDOW_ONLY: [&str; 3] = [
        "backward-kill-sexp",
        "mouse-extend-region",
        "text-scale-adjust",
    ];

    /// The keys the global keymap of the default configuration binds, each
    /// with the name of the command it runs.
    fn default_keys() -> HashMap<Vec<KeyEvent>, String> {
        let (ctx, env): (Ctx, Arc<Env<Ctx>>) =
            create_global_env::<GapBuffer>().expect("global env");
        load_default_modules(&env, &ctx);
        ctx.modes(|modes| modes.bindings(&[]))
            .into_iter()
            .filter_map(|binding| Some((binding.keys, command_of(&binding.target)?)))
            .collect()
    }

    /// The name of the command TARGET, what keys are bound to, runs.
    fn command_of(target: &LispExp<Ctx>) -> Option<String> {
        let head = match target {
            LispExp::Form(items) => items.first().cloned(),
            LispExp::Cons(_) => target.iter().next(),
            other => Some(other.clone()),
        };
        match head {
            Some(LispExp::Symbol(name)) => Some(name.to_string()),
            _ => None,
        }
    }

    /// The key a terminal sends for KEY when it is C-i or C-m, which count as
    /// sent, and KEY itself otherwise.
    fn as_sent(key: &KeyEvent) -> KeyEvent {
        let code = match key.code {
            KeyCode::Char('i') if key.modifiers.ctrl => KeyCode::Tab,
            KeyCode::Char('m') if key.modifiers.ctrl => KeyCode::Enter,
            _ => return key.clone(),
        };
        KeyEvent {
            code,
            modifiers: KeyModifiers {
                ctrl: false,
                ..key.modifiers
            },
        }
    }

    #[test]
    fn the_page_lists_what_does_not_arrive() {
        let page = man_page("keymaps");
        let section = page
            .split("\nKEYS A TERMINAL CANNOT SEND\n")
            .nth(1)
            .expect("the section");
        // The rows of the table: the keys pressed, and from column 32 on what
        // arrives in their place.
        let rows: Vec<&str> = section
            .lines()
            .skip_while(|line| !line.starts_with("        "))
            .take_while(|line| line.starts_with("        "))
            .collect();
        assert!(rows.len() > 5, "{rows:?}");
        for key in rows.iter().flat_map(|row| row[..32].split_whitespace()) {
            let event = parse_key(key).unwrap_or_else(|| panic!("{key} is no key"));
            assert_eq!(
                event.arrives_from_a_terminal(),
                matches!(key, "C-i" | "C-m"),
                "{key}"
            );
        }
        for key in ["C-a", "C-<space>", "C-<left>", "C-M-z", "M-%", "M-<next>"] {
            let event = parse_key(key).expect("a key");
            assert!(event.arrives_from_a_terminal(), "{key}");
        }
    }

    #[test]
    fn every_command_with_a_default_key_has_one_that_a_terminal_sends() {
        let keys = default_keys();
        let mut commands: BTreeMap<&str, Vec<&Vec<KeyEvent>>> = BTreeMap::new();
        for (sequence, command) in &keys {
            commands.entry(command).or_default().push(sequence);
        }
        assert!(commands.len() > 100, "{} commands", commands.len());
        let unreachable: Vec<&str> = commands
            .iter()
            .filter(|(_, sequences)| {
                !sequences
                    .iter()
                    .any(|keys| keys.iter().all(KeyEvent::arrives_from_a_terminal))
            })
            .map(|(command, _)| *command)
            .collect();
        assert_eq!(unreachable, WINDOW_ONLY);
    }

    #[test]
    fn what_is_on_control_i_or_m_is_on_tab_or_return_too() {
        let keys = default_keys();
        for (sequence, command) in &keys {
            let sent: Vec<KeyEvent> = sequence.iter().map(as_sent).collect();
            if sent != *sequence {
                assert_eq!(
                    keys.get(&sent),
                    Some(command),
                    "{} arrives as {}",
                    describe_keys(sequence),
                    describe_keys(&sent)
                );
            }
        }
    }
}
