//! The commands' half of the facade: running a command, with what that does to
//! the editor around it -- the undo group, the hooks, the flags rolled over,
//! the argument used up -- and collecting the arguments a command needs.
//!
//! Design: `doc/architettura-editor.typ, <esecuzione>`.

use super::*;

impl<B: BufferTrait> EditorState<B> {
    // ------------------------------------------------------------------
    // Running a command
    // ------------------------------------------------------------------

    /// Runs AST as a command: one undo group, `pre-command-hook` before it and
    /// `post-command-hook` after, and one entry in `last-command`.
    ///
    /// Every way of running a command comes through here -- a key, a paste, a
    /// mouse event, a captured sequence, a replayed macro -- so that each is
    /// grouped, hooked and remembered as a key is.
    pub(super) fn run_command_form(&self, mut ast: ELispExp<B>, env: &Arc<Env<EditorState<B>>>) {
        // What the command before said goes as this one starts, as in Emacs.
        self.clear_echo_message_before(Instant::now());
        // A binding that supplies no arguments -- `next-line`, `(next-line)` --
        // names a command that may declare some, and goes through
        // `call-interactively`, which collects them. One that supplies its own,
        // `(self-insert "a")` as every ordinary key does, runs as it is.
        let collects_arguments = matches!(&ast, ELispExp::Symbol(_))
            || matches!(&ast, ELispExp::Form(items) if items.len() == 1);
        // The command the binding names, whether or not it supplies the
        // arguments: `(self-insert "a")` names `self-insert` as much as
        // `next-line` does, and the undo group and `last-command` want it.
        let mut this_command = match &ast {
            ELispExp::Symbol(name) => Some(name.clone()),
            ELispExp::Form(items) => items.first().and_then(|head| match head {
                ELispExp::Symbol(name) => Some(name.clone()),
                _ => None,
            }),
            _ => None,
        };
        // A typed character runs as it is, so the prefix argument is handed to
        // it here: `C-u 3 x` inserts three, as in Emacs. Only to the form a key
        // runs, never to a `self-insert` some other command calls, which a
        // count meant for that command must not multiply.
        if this_command.as_deref().map(String::as_str) == Some("self-insert")
            && let ELispExp::Form(items) = &ast
            && items.len() == 2
            && let Some(arg) = self.prefix_argument()
        {
            let mut items = items.to_vec();
            items.push(ELispExp::number(arg.count() as f64));
            ast = ELispExp::form(items);
        }
        // An expression bound to a key, `'(shift-select 'forward-char)`, is a
        // list, and names no command: its head is what can be remapped, and
        // the command put in its place is named.
        let original_command = this_command.clone().or_else(|| match &ast {
            ELispExp::Cons(pair) => match &pair.car {
                ELispExp::Symbol(name) => Some(name.clone()),
                _ => None,
            },
            _ => None,
        });
        if let Some(name) = original_command
            .as_ref()
            .and_then(|name| self.remapped_command(name))
        {
            match &ast {
                ELispExp::Form(items) if !collects_arguments => {
                    let mut items = items.to_vec();
                    items[0] = ELispExp::Symbol(name.clone());
                    ast = ELispExp::form(items);
                }
                ELispExp::Cons(pair) => {
                    ast = ELispExp::cons(ELispExp::Symbol(name.clone()), pair.cdr.clone());
                }
                _ => {}
            }
            this_command = Some(name);
        }
        // All edits of the command land in one group.
        crate::buffer::undo::begin_command(
            this_command.as_deref().map(String::as_str) == Some("self-insert"),
        );
        self.roll_over_command_flags();
        if collects_arguments && let Some(name) = &this_command {
            // The name as a string, which evaluates to itself: no `quote`, and
            // no chance of its being read as a variable.
            ast = ELispExp::form(vec![
                ELispExp::symbol("call-interactively".into()),
                ELispExp::String(name.clone()),
            ]);
        }

        // What `this-command` says while the command and the hooks after it
        // run, as in Emacs: a hook on `post-self-insert-hook` can then tell
        // Return's newline from a typed character.
        for (variable, command) in [
            (THIS_COMMAND, &this_command),
            (THIS_ORIGINAL_COMMAND, &original_command),
        ] {
            let value = match command {
                Some(name) => ELispExp::Symbol(name.clone()),
                None => ELispExp::nil(),
            };
            crate::feature::minibuffer::setq(env, variable, value);
        }

        // Forgotten before the command, so that what a refusal before it left
        // is not said after it.
        crate::primitives::edits::take_refusal();
        crate::primitives::movement::take_shift_selected();
        // Where point is in a buffer with a region begun with Shift, which
        // the first command to move point without Shift ends.
        let shift_region = self.with_current_buffer(|buf| {
            buf.mark
                .is_some_and(|mark| mark.active && mark.shift)
                .then(|| (buf.name.clone(), buf.text.cursor_pos_1d()))
        });
        self.apply_command_fuel(env);
        let outcome = {
            let _command = self.begin_command();
            let mode = self.with_current_buffer(|buf| buf.current_mode.clone());
            self.run_command_hook(&mode, "pre-command-hook", env);
            eval(&ast, env.clone(), self)
        };
        // Before the error is looked at: a command that fails still uses its
        // argument up.
        self.clear_prefix_argument();
        // Asked whatever the outcome, so that it is forgotten either way.
        let refused = crate::primitives::edits::take_refusal();
        // Said, and the command goes on to its hooks and its place in
        // `last-command` as one that succeeded does, as in Emacs. Named by
        // `this-command`, which M-x sets to the command it runs, and not by the
        // `call-interactively` or the Return that ran it.
        let failed = outcome.is_err();
        if let Err(e) = outcome {
            let command = match env.get_variable(THIS_COMMAND) {
                Some(ELispExp::Symbol(name)) if name.as_str() != "nil" => name.to_string(),
                _ => format!("{ast:?}"),
            };
            self.report_error(&command, &e, env);
        }
        // A command that tried to change a read-only buffer and said nothing
        // about it -- a kill, a verb, a comment -- looked broken rather than
        // refused.
        if let Some(why) = refused
            && !failed
        {
            self.set_echo_message(why.message());
        }
        // A move with Shift goes on with the region; any other move ends it.
        let shift_selected = crate::primitives::movement::take_shift_selected();
        // Named by `shift-select', which an expression bound to a key does
        // not name, so that a run of them is one for `last-command'.
        let this_command = match this_command {
            None if shift_selected => Some(Arc::new(
                crate::primitives::movement::SHIFT_SELECT.to_string(),
            )),
            named => named,
        };
        if let Some((name, point)) = shift_region
            && !shift_selected
        {
            self.with_current_buffer_mut(|buf| {
                if buf.name == name
                    && buf.text.cursor_pos_1d() != point
                    && let Some(mark) = buf.mark.as_mut().filter(|mark| mark.shift)
                {
                    mark.active = false;
                }
            });
        }

        // Point inside the part the current buffer is narrowed to, whatever
        // the command did with it: a primitive that wrote the buffer through
        // its lock rather than through `with_current_buffer_mut`, which
        // clamps, is caught here, before the hooks look at point.
        self.with_current_buffer_mut(|buf| buf.clamp_point());
        // And where it is seen: a fold the command left point in -- a jump to
        // a line, a search, an undo, a step right past the end of a folded
        // line -- opens. A move a line at a time steps over the folds.
        self.with_current_buffer_mut(|buf| buf.reveal_point());

        let current_mode_name = self.with_current_buffer(|buf| buf.current_mode.clone());
        // Only after a typed character, Return's newline among them, as in
        // Emacs, and before `post-command-hook`: electric-pair hangs here, and
        // pairs before a mode looks at the line, and electric-indent indents
        // the line Return opened. A paste arrives as `insert-pasted-text`, and
        // is not paired again. Not after a refusal or a failure: nothing was
        // inserted for the hook to act on.
        if refused.is_none()
            && !failed
            && runs_post_self_insert_hook(this_command.as_deref().map(String::as_str))
        {
            self.run_hook(&current_mode_name, "post-self-insert-hook", env);
        }
        self.run_command_hook(&current_mode_name, "post-command-hook", env);
        // After the hooks of the command, which may have changed buffers and
        // moved windows too.
        self.run_change_signals(env);
        self.run_state_change_hooks(env);
        self.run_window_change_hooks(env);
        // Not for `repeat` itself, which would then repeat the repeating.
        if this_command.as_deref().map(String::as_str) != Some("repeat") {
            self.commands_mut(|commands| commands.set_last_form(Some(ast)));
        }
        // For the next command: during this one, `last-command` names the one
        // before, which is what lets a command ask whether it repeats itself.
        self.set_last_command(this_command);
    }

    /// Returns the target of NAME in the current buffer's command remappings.
    fn remapped_command(&self, name: &str) -> Option<Arc<String>> {
        self.with_current_buffer(|buf| {
            buf.data::<ELispExp<B>>("lisp:command-remapping")?
                .iter()
                .find_map(|entry| match entry {
                    ELispExp::Cons(pair) => match (&pair.car, &pair.cdr) {
                        (ELispExp::Symbol(from), ELispExp::Symbol(to))
                            if from.as_str() == name && !pair.cdr.is_nil() =>
                        {
                            Some(to.clone())
                        }
                        _ => None,
                    },
                    _ => None,
                })
        })
    }

    /// Runs command NAME as a key bound to it would, for a host that has the
    /// name and no key: a shortcut of the platform, a menu of its own.
    ///
    /// Through `run_command_form`, with its hooks, its undo group and
    /// `last-command`; a keyboard macro being recorded keeps it as the
    /// `M-x NAME RET` that runs it again. A transient keymap up meets it as it
    /// meets a key it does not bind: a question refuses it, and returns false,
    /// an offer goes away, a filter lets it through.
    pub fn run_named_command(&self, name: &str, env: &Arc<Env<EditorState<B>>>) -> bool {
        self.note_input_activity();
        let unbound = self.modes(|modes| modes.transient().map(|map| map.on_unbound));
        match unbound {
            Some(OnUnbound::Refuse) => return false,
            Some(OnUnbound::Release) => self.clear_transient_keymap(),
            Some(OnUnbound::Pass) | None => {}
        }
        if self.macros(|macros| macros.is_recording()) {
            let mut keys = vec![KeyEvent {
                code: crate::input::KeyCode::Char('x'),
                modifiers: crate::input::KeyModifiers {
                    alt: true,
                    ..Default::default()
                },
            }];
            keys.extend(
                name.chars()
                    .map(|c| KeyEvent::new(crate::input::KeyCode::Char(c))),
            );
            keys.push(KeyEvent::new(crate::input::KeyCode::Enter));
            self.record_keys(&keys, Some(name));
        }
        self.run_command_form(ELispExp::symbol(name.into()), env);
        self.end_replace_left_behind();
        true
    }

    /// Asks the editor to quit as `C-x C-c` does, whatever it was waiting
    /// for: a question is given the answer of its C-g, any other transient
    /// keymap is taken down, a prompt is cancelled and a sequence typed
    /// halfway forgotten, so that what the quit asks is not answered by what
    /// was left.
    pub fn request_quit(&self, env: &Arc<Env<EditorState<B>>>) {
        let quit_key = KeyEvent {
            code: crate::input::KeyCode::Char('g'),
            modifiers: crate::input::KeyModifiers {
                ctrl: true,
                ..Default::default()
            },
        };
        let cancel = self.modes(|modes| {
            modes
                .transient()
                .filter(|map| map.on_unbound == OnUnbound::Refuse)
                .and_then(|map| map.keymap.binding(&[quit_key]))
        });
        if let Some(cancel) = cancel {
            self.run_command_form(cancel, env);
        }
        self.clear_transient_keymap();
        self.end_replace_left_behind();
        if self.minibuffer_is_open() {
            self.run_command_form(ELispExp::symbol("minibuffer-cancel".into()), env);
        }
        self.abandon_pending_input();
        self.run_named_command("quit", env);
    }

    // ------------------------------------------------------------------
    // The prefix argument
    // ------------------------------------------------------------------

    /// Offers EVENT to the prefix argument's reader, and returns whether it
    /// took it. The key handler asks before any keymap sees the key.
    pub(super) fn read_prefix_argument(&self, event: &KeyEvent) -> bool {
        self.commands_mut(|commands| commands.read_prefix_argument(event))
    }

    /// Returns the argument waiting for the next command, if any.
    pub(crate) fn prefix_argument(&self) -> Option<PrefixArg> {
        self.commands(|commands| commands.prefix_argument())
    }

    /// Forgets the argument: after every command, whether or not it used it,
    /// since an argument belongs to one command, and one that failed must not
    /// leave it to the next.
    pub(crate) fn clear_prefix_argument(&self) {
        self.commands_mut(|commands| commands.clear_prefix_argument());
    }

    /// Gives the next command ARG, as though it had been typed.
    pub(crate) fn set_prefix_argument(&self, arg: Option<PrefixArg>) {
        self.commands_mut(|commands| commands.set_prefix_argument(arg));
    }

    // ------------------------------------------------------------------
    // The arguments of a command in flight
    // ------------------------------------------------------------------

    /// Starts collecting the arguments of NAME: REMAINING, for INVOCATION.
    pub(crate) fn push_pending_command(
        &self,
        name: String,
        remaining: Vec<ArgSpec>,
        invocation: Invocation,
    ) {
        self.commands_mut(|commands| commands.push_pending(name, remaining, invocation));
    }

    /// Returns what the editor can answer for the user as a command starts:
    /// the prefix argument, the region, and where a click was. Read once, then: see
    /// [`Invocation`].
    pub(crate) fn capture_invocation(&self) -> Invocation {
        // The argument is read before the buffer is locked: one compartment at
        // a time.
        let prefix_arg = self.prefix_argument();
        let region = self.with_current_buffer(|buf| {
            crate::buffer::mark::region_bounds(buf.mark, buf.text.cursor_pos_1d(), buf.text.len())
        });
        let click = self.windows(|windows| windows.click());
        Invocation {
            prefix_arg,
            region,
            click,
        }
    }

    /// Answers every argument the editor can answer itself, in order, and
    /// returns the first that needs the user: `None` when the command has
    /// everything it needs.
    ///
    /// One loop with the prompted ones, since a list of specs interleaves the
    /// two kinds: `["p", "sReplace with: "]`.
    pub(crate) fn fill_answerable_args(&self) -> Option<ArgSpec> {
        self.commands_mut(|commands| commands.fill_answerable_args())
    }

    /// Returns how far the innermost pending command has got: its name, the
    /// position of the argument being read, from 1, and how many there are.
    /// It titles the prompt, so that the second of two questions says whose
    /// it is and which.
    pub(crate) fn pending_progress(&self) -> Option<(String, usize, usize)> {
        self.commands(|commands| commands.pending_progress())
    }

    /// Returns the argument the innermost pending command is waiting for.
    pub(crate) fn pending_current_spec(&self) -> Option<ArgSpec> {
        self.commands(|commands| commands.pending_current_spec())
    }

    /// Records VALUE as the innermost pending command's next argument. What
    /// comes next is [`Self::fill_answerable_args`]'s to say.
    pub(crate) fn accept_pending_arg(&self, value: ELispExp<B>) {
        self.commands_mut(|commands| commands.accept_pending_arg(value));
    }

    /// Removes the innermost pending command, and returns its name and its
    /// arguments.
    pub(crate) fn take_pending_command(&self) -> Option<(String, Vec<ELispExp<B>>)> {
        self.commands_mut(|commands| commands.take_pending())
    }

    /// Drops every pending command. Called when a command starts with no
    /// prompt open: a command left by a prompt closed some other way than by
    /// confirming or cancelling must not be fed the next command's input.
    pub(crate) fn clear_pending_commands(&self) {
        self.commands_mut(|commands| commands.clear_pending());
    }

    // ------------------------------------------------------------------
    // The last command, and the registry
    // ------------------------------------------------------------------

    /// Returns whether the previous command was NAME: a question rather than a
    /// copy of the name, which would allocate between a key and its character
    /// appearing.
    pub(crate) fn last_command_is(&self, name: &str) -> bool {
        self.commands(|commands| commands.last_was(name))
    }

    /// Returns the previous command as a form that runs it again, for
    /// `repeat`.
    pub(crate) fn last_command_form(&self) -> Option<ELispExp<B>> {
        self.commands(|commands| commands.last_form())
    }

    /// Records NAME as the command that ran last.
    pub(crate) fn set_last_command(&self, name: Option<Arc<String>>) {
        self.commands_mut(|commands| commands.set_last_name(name));
    }

    /// Registers NAME as a command taking SPECS, replacing the specs it had: a
    /// command's prompts can change without a restart.
    pub(crate) fn register_command(&self, name: &str, specs: Vec<ArgSpec>) {
        self.commands_mut(|commands| commands.register(name, specs));
    }

    /// Returns the arguments NAME collects, or `None` when it is not a command.
    ///
    /// Owned, like everything here: `call-interactively` looks a command up and
    /// then evaluates Lisp, which may register one.
    pub(crate) fn command_specs(&self, name: &str) -> Option<Vec<ArgSpec>> {
        self.commands(|commands| commands.specs(name))
    }

    /// Returns whether NAME is a command.
    pub(crate) fn is_command(&self, name: &str) -> bool {
        self.commands(|commands| commands.is_command(name))
    }

    /// Returns every command's name, sorted, for `M-x` to complete.
    pub(crate) fn command_names(&self) -> Vec<String> {
        self.commands(|commands| commands.names())
    }
}

/// Returns whether the command THIS_COMMAND inserted what a key typed, and so
/// is followed by `post-self-insert-hook`: a character, or Return's newline.
/// Not for the undo history, which runs typed characters together but keeps
/// each Return a step of its own.
fn runs_post_self_insert_hook(this_command: Option<&str>) -> bool {
    matches!(this_command, Some("self-insert") | Some("newline"))
}
