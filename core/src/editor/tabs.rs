//! The tabs' half of the facade: making, selecting and closing a tab, which
//! change the tabs and the windows together and run the tabs' hooks.
//!
//! Design: `doc/architettura-editor.typ, <le-tab>`.

use super::*;
use crate::ui::{TabBarAction, TabId};

/// Run once a tab has been made and selected.
pub(crate) const AFTER_MAKE_TAB_HOOK: &str = "after-make-tab-hook";
/// Run once another tab has been selected.
pub(crate) const AFTER_SELECT_TAB_HOOK: &str = "after-select-tab-hook";
/// Run before a tab is closed.
pub(crate) const BEFORE_CLOSE_TAB_HOOK: &str = "before-close-tab-hook";

/// The name the tabs are kept under among the session's values.
pub(crate) const TABS_VALUE: &str = "tabs";

/// A tab as the session gives it back: its name, whether it was selected, and
/// its data by key.
type SavedTab<B> = (String, bool, Vec<(String, ELispExp<B>)>);

impl<B: BufferTrait> EditorState<B> {
    /// Does what a front end asks from the tab bar it drew: ACTION runs as
    /// the command of its name with the tab's number, `(tab-select N)`,
    /// `(tab-close N)` or `(tab-new)`, with the command hooks and an undo
    /// group, as a menu entry does: a tab no longer there, or the
    /// minibuffer's prompt open, changes nothing, as for the command typed.
    pub fn tab_bar_action(&self, action: TabBarAction, env: &Arc<Env<EditorState<B>>>) {
        self.note_input_activity();
        let (name, tab) = match action {
            TabBarAction::Select(tab) => ("tab-select", Some(tab)),
            TabBarAction::Close(tab) => ("tab-close", Some(tab)),
            TabBarAction::New => ("tab-new", None),
        };
        let mut form = vec![ELispExp::symbol(name.into())];
        form.extend(tab.map(|tab| ELispExp::number(tab.0 as f64)));
        self.run_command_form(ELispExp::form(form), env);
    }

    /// Returns whether the tab bar is shown, as `tab-bar-show` decides for
    /// the tabs there are now: what a front end gives a row or a panel to,
    /// above the frame, before it asks for the frame.
    pub fn tab_bar_shown(&self, env: &Arc<Env<EditorState<B>>>) -> bool {
        tab_bar_shown(env, self.tabs(|tabs| tabs.count()))
    }

    /// Returns the tabs' ids: in the order of the bar, or with RECENT the
    /// most recently selected first.
    pub(crate) fn tab_ids(&self, recent: bool) -> Vec<TabId> {
        self.tabs(|tabs| if recent { tabs.recent() } else { tabs.ids() })
    }

    /// Returns the selected tab.
    pub(crate) fn selected_tab(&self) -> TabId {
        self.tabs(|tabs| tabs.selected())
    }

    /// Makes a tab called NAME, or by the smallest number free, right after
    /// the selected one, and selects it, its one window showing the current
    /// buffer; returns its id. `after-select-tab-hook` and then
    /// `after-make-tab-hook` run, with the new tab selected and
    /// `previous-tab` naming the one it was made from.
    ///
    /// `None`, making nothing, while the minibuffer's prompt is open, and
    /// when NAME is empty or already a tab's.
    pub(crate) fn make_tab(&self, name: Option<&str>, env: &Arc<Env<Self>>) -> Option<TabId> {
        if self.refuses_switch() {
            return None;
        }
        let previous = self.selected_tab();
        let Some(id) = self.tabs_mut(|tabs| tabs.add(name)) else {
            self.set_echo_message(&match name {
                Some("") => "A tab's name cannot be empty".to_string(),
                _ => format!("There is already a tab called {}", name.unwrap_or_default()),
            });
            return None;
        };
        self.bring_tab_into_view(id);
        self.run_tab_hook(AFTER_SELECT_TAB_HOOK, PREVIOUS_TAB, previous, env);
        self.run_tab_hook(AFTER_MAKE_TAB_HOOK, PREVIOUS_TAB, previous, env);
        Some(id)
    }

    /// Selects tab ID, its windows coming into view and the buffer of the
    /// one with focus becoming current, and runs `after-select-tab-hook`
    /// with `previous-tab` naming the tab left; true, and no hook, when ID
    /// is already selected.
    ///
    /// False, changing nothing, when there is no such tab, and while the
    /// minibuffer's prompt is open: its answer belongs where the question
    /// was asked.
    pub(crate) fn select_tab(&self, id: TabId, env: &Arc<Env<Self>>) -> bool {
        let (previous, exists) = self.tabs(|tabs| (tabs.selected(), tabs.position(id).is_some()));
        if !exists {
            return false;
        }
        if id == previous {
            return true;
        }
        if self.refuses_switch() {
            return false;
        }
        self.bring_tab_into_view(id);
        self.run_tab_hook(AFTER_SELECT_TAB_HOOK, PREVIOUS_TAB, previous, env);
        true
    }

    /// Closes tab ID, and returns whether it was closed. Its buffers stay.
    ///
    /// `before-close-tab-hook` runs first, with `closing-tab` naming it; then,
    /// when it is the selected one, the most recently selected of the others
    /// is selected, as [`Self::select_tab`] does. False, closing nothing, for
    /// the last tab, a tab that is not there, and the selected one while the
    /// minibuffer's prompt is open.
    pub(crate) fn close_tab(&self, id: TabId, env: &Arc<Env<Self>>) -> bool {
        let closable =
            |editor: &Self| editor.tabs(|tabs| tabs.count() > 1 && tabs.position(id).is_some());
        if !closable(self) {
            if self.tabs(|tabs| tabs.count() < 2) {
                self.set_echo_message("The last tab cannot be closed");
            }
            return false;
        }
        if id == self.selected_tab() && self.refuses_switch() {
            return false;
        }
        self.run_tab_hook(BEFORE_CLOSE_TAB_HOOK, CLOSING_TAB, id, env);
        // The hook may have closed it, or every other.
        if !closable(self) {
            return false;
        }
        let other = self.tabs(|tabs| {
            (tabs.selected() == id)
                .then(|| tabs.most_recent_but(id))
                .flatten()
        });
        if let Some(other) = other
            && !self.select_tab(other, env)
        {
            return false;
        }
        let Some(points) = self.windows_mut(|windows| windows.drop_tab(id)) else {
            return false;
        };
        self.forget_window_points(points);
        // Not the selected one by now, so no `Reselect`.
        self.tabs_mut(|tabs| tabs.remove(id)) != TabRemoved::No
    }

    /// Returns whether a change of tab is refused now, saying so: while the
    /// minibuffer's prompt is open.
    fn refuses_switch(&self) -> bool {
        let open = self.minibuffer_is_open();
        if open {
            self.set_echo_message("The tab cannot change while the minibuffer is open");
        }
        open
    }

    /// Brings tab ID into view: the floats close, giving focus back as they
    /// do, the window with focus keeps point as a marker, the windows switch
    /// trees, the tabs select ID, and the buffer of the window with focus in
    /// the tree arrived becomes current, point where that window left it.
    /// One lock at a time.
    fn bring_tab_into_view(&self, id: TabId) {
        let restore = self.windows_mut(|windows| {
            let first = windows
                .floating()
                .first()
                .map(|float| float.previous_focused_window_id);
            windows.floating_mut().clear();
            first
        });
        if let Some(restore) = restore {
            self.set_focused_window_id(restore);
        }
        self.keep_focused_point();
        // A tab just made shows the current buffer.
        let current = self.get_current_buffer_name();
        let focused = self.windows_mut(|windows| windows.switch_tab(id, &current));
        self.tabs_mut(|tabs| tabs.select(id));
        self.follow_focus(focused);
    }

    /// Returns the tabs as the session keeps them, written to be read back:
    /// a list with an entry for each, in the order of the bar, (NAME
    /// SELECTED DATA), SELECTED t for the selected tab and nil for the
    /// others, DATA an alist of the values the tab keeps, by key, but those
    /// that cannot be written to be read back. Its windows are not in it.
    pub(crate) fn tabs_text(&self) -> String {
        let value = self.tabs(|tabs| {
            let selected = tabs.selected();
            ELispExp::proper_list(
                tabs.ids()
                    .into_iter()
                    .map(|id| {
                        let data = tabs
                            .data(id)
                            .into_iter()
                            .filter(|(_, value)| risp::write_readable(value).is_ok())
                            .map(|(key, value)| ELispExp::cons(ELispExp::string(key), value))
                            .collect();
                        ELispExp::proper_list(vec![
                            ELispExp::string(tabs.name(id).unwrap_or_default()),
                            if id == selected {
                                ELispExp::t()
                            } else {
                                ELispExp::nil()
                            },
                            ELispExp::proper_list(data),
                        ])
                    })
                    .collect(),
            )
        });
        risp::write_readable(&value).unwrap_or_default()
    }

    /// Gives back the tabs TEXT holds, as [`Self::tabs_text`] wrote them --
    /// their names, their order, their data and the one selected -- when the
    /// editor has only the tab it starts with, and that one keeps nothing:
    /// the first takes its place, the others come after it, and the window
    /// of each shows the current buffer, as a tab just made does. No hook
    /// runs. Returns whether they were given back; an entry that is not
    /// (NAME SELECTED DATA), or whose name another has, is left out.
    pub(crate) fn restore_tabs(&self, text: &str) -> bool {
        let Ok(value) = risp::Parser::for_data(text).next::<EditorState<B>>() else {
            return false;
        };
        let mut entries: Vec<SavedTab<B>> = Vec::new();
        for entry in value.iter() {
            let fields: Vec<ELispExp<B>> = entry.iter().collect();
            let [ELispExp::String(name), selected, data] = fields.as_slice() else {
                continue;
            };
            let data = data
                .iter()
                .filter_map(|pair| match pair {
                    ELispExp::Cons(cell) => match &cell.car {
                        ELispExp::String(key) => Some((key.to_string(), cell.cdr.clone())),
                        _ => None,
                    },
                    _ => None,
                })
                .collect();
            if !entries.iter().any(|(known, _, _)| *known == **name) {
                entries.push((name.to_string(), selected.is_truthy(), data));
            }
        }
        let fresh = self.tabs(|tabs| tabs.count() == 1 && tabs.data(tabs.selected()).is_empty());
        if entries.is_empty() || !fresh {
            return false;
        }
        let first = self.selected_tab();
        let (chosen, restored) = self.tabs_mut(|tabs| {
            let mut chosen = first;
            let mut at = 0;
            for (name, selected, data) in entries {
                let id = if at == 0 {
                    tabs.rename(first, &name);
                    first
                } else {
                    match tabs.add(Some(&name)) {
                        Some(id) => id,
                        None => continue,
                    }
                };
                // Made right after the selected one, the first: moved to
                // where it was.
                tabs.move_to(id, at);
                for (key, value) in data {
                    tabs.put(id, &key, Some(value));
                }
                if selected {
                    chosen = id;
                }
                at += 1;
            }
            (chosen, tabs.ids())
        });
        let buffer = self.get_current_buffer_name();
        self.windows_mut(|windows| {
            for id in restored.into_iter().skip(1) {
                windows.add_hidden_tab(id, &buffer);
            }
        });
        if chosen != first {
            self.bring_tab_into_view(chosen);
        }
        true
    }

    /// Gives the window with focus a marker at its buffer's point, as a
    /// window has one when it is not focused: hidden with its tab, it keeps
    /// its place while the other tabs edit the buffer.
    fn keep_focused_point(&self) {
        let Some((id, buffer, marker)) = self.windows(|windows| {
            let window = windows.root().window(windows.focused())?;
            Some((window.id, window.buffer_name.clone(), window.point))
        }) else {
            return;
        };
        let kept = self.with_buffer_mut(&buffer, |buf| {
            let at = buf.text.cursor_pos_1d();
            match marker {
                Some(marker) if buf.markers.set(marker, at) => marker,
                _ => buf.markers.add_kind(at, false),
            }
        });
        if let Some(kept) = kept.filter(|kept| marker != Some(*kept)) {
            self.windows_mut(|windows| {
                if let Some(window) = windows.root_mut().window_mut(id) {
                    window.point = Some(kept);
                }
            });
        }
    }

    /// Runs HOOK, the functions added to it for every mode, with VARIABLE
    /// holding TAB's number while it runs, and put back afterwards: a hook
    /// that changes tab leaves the outer one's in place.
    fn run_tab_hook(&self, hook: &str, variable: &str, tab: TabId, env: &Arc<Env<Self>>) {
        let before = env.get_variable(variable).unwrap_or_else(ELispExp::nil);
        crate::feature::minibuffer::setq(env, variable, tab.into());
        self.run_hook_of("", &[], hook, env);
        crate::feature::minibuffer::setq(env, variable, before);
    }
}
