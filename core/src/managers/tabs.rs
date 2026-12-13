//! Every tab the editor has -- in the order of the bar, which one is selected,
//! which were selected lately -- and each one's name and data: one fact in
//! several pieces, kept so that there is always a tab, the selected one is one
//! of them, and no two share a name. A tab's windows are not here: `Windows`
//! keeps a tree for each.
//!
//! Design: `doc/architettura-editor.typ, <le-tab>`.
use crate::ELispExp;
use crate::buffer::BufferTrait;
use crate::ui::TabId;
use std::collections::{HashMap, HashSet};

/// One tab: its number, its name, and the values the modules keep with it.
struct Tab<B: BufferTrait> {
    id: TabId,
    name: String,
    /// Lisp values by key, kept and never evaluated, as a buffer's are.
    data: HashMap<String, ELispExp<B>>,
}

/// The tabs, the selected one, the order they were selected in, and the next
/// id.
pub struct Tabs<B: BufferTrait> {
    /// In the order of the bar.
    tabs: Vec<Tab<B>>,
    selected: TabId,
    /// Every tab, most recently selected first; one never selected, at the
    /// end in the order it was made.
    recent: Vec<TabId>,
    /// The id the next tab will get.
    next_id: usize,
    /// Keys local to a running instance, excluded from portable tab states.
    pub(crate) transient: HashSet<String>,
}

/// What [`Tabs::remove`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabRemoved {
    /// Nothing: there was no such tab, or it was the last one.
    No,
    /// Gone, and another tab was selected all along.
    Yes,
    /// Gone, and it was selected: the named tab, the most recently selected
    /// of the others, is selected now; bringing its windows into view is the
    /// caller's half of that.
    Reselect(TabId),
}

/// One tab, `"1"`, the one the editor starts with.
impl<B: BufferTrait> Default for Tabs<B> {
    fn default() -> Self {
        Self {
            tabs: vec![Tab {
                id: TabId(0),
                name: "1".to_string(),
                data: HashMap::new(),
            }],
            selected: TabId(0),
            recent: vec![TabId(0)],
            next_id: 1,
            transient: HashSet::new(),
        }
    }
}

impl<B: BufferTrait> Tabs<B> {
    // ------------------------------------------------------------------
    // Asking
    // ------------------------------------------------------------------

    /// Start a replacement set of tabs. Old tab ids must never refer to a new tab.
    pub(crate) fn restart(&mut self, name: String) {
        let id = TabId(self.next_id);
        self.next_id += 1;
        self.tabs = vec![Tab {
            id,
            name,
            data: HashMap::new(),
        }];
        self.recent = vec![id];
        self.selected = id;
    }

    /// Returns the tabs' ids, in the order of the bar.
    pub fn ids(&self) -> Vec<TabId> {
        self.tabs.iter().map(|tab| tab.id).collect()
    }

    /// Returns the tabs' ids, the most recently selected first.
    pub fn recent(&self) -> Vec<TabId> {
        self.recent.clone()
    }

    /// Returns the selected tab.
    pub fn selected(&self) -> TabId {
        self.selected
    }

    /// Returns how many tabs there are: one at least.
    pub fn count(&self) -> usize {
        self.tabs.len()
    }

    /// Returns where tab ID is on the bar, from 0.
    pub fn position(&self, id: TabId) -> Option<usize> {
        self.tabs.iter().position(|tab| tab.id == id)
    }

    /// Returns tab ID's name.
    pub fn name(&self, id: TabId) -> Option<String> {
        self.tab(id).map(|tab| tab.name.clone())
    }

    /// Returns the tab called NAME.
    pub fn find(&self, name: &str) -> Option<TabId> {
        self.tabs
            .iter()
            .find(|tab| tab.name == name)
            .map(|tab| tab.id)
    }

    /// Returns the most recently selected tab that is not ID, or `None` when
    /// ID is the only one.
    pub fn most_recent_but(&self, id: TabId) -> Option<TabId> {
        self.recent.iter().copied().find(|other| *other != id)
    }

    /// Returns the value tab ID keeps under KEY.
    pub fn get(&self, id: TabId, key: &str) -> Option<ELispExp<B>> {
        self.tab(id)?.data.get(key).cloned()
    }

    /// Returns the non-transient values tab ID keeps, by key, in the order of the keys.
    pub fn data(&self, id: TabId) -> Vec<(String, ELispExp<B>)> {
        let mut data: Vec<(String, ELispExp<B>)> = self
            .tab(id)
            .map(|tab| {
                tab.data
                    .iter()
                    .filter(|(key, _)| !self.transient.contains(*key))
                    .map(|(key, value)| (key.clone(), value.clone()))
                    .collect()
            })
            .unwrap_or_default();
        data.sort_by(|a, b| a.0.cmp(&b.0));
        data
    }

    fn tab(&self, id: TabId) -> Option<&Tab<B>> {
        self.tabs.iter().find(|tab| tab.id == id)
    }

    fn tab_mut(&mut self, id: TabId) -> Option<&mut Tab<B>> {
        self.tabs.iter_mut().find(|tab| tab.id == id)
    }

    /// Returns the smallest number, written out, that no tab is called.
    fn free_name(&self) -> String {
        (1..)
            .map(|n: usize| n.to_string())
            .find(|name| self.find(name).is_none())
            .unwrap_or_default()
    }

    // ------------------------------------------------------------------
    // Changing
    // ------------------------------------------------------------------

    /// Adds a tab called NAME, or by the smallest number free, right after
    /// the selected one, and returns its id; `None`, adding nothing, when
    /// NAME is empty or already a tab's. Selecting it is the caller's: its
    /// windows have to come into view too.
    pub fn add(&mut self, name: Option<&str>) -> Option<TabId> {
        let name = match name {
            Some(name) if name.is_empty() || self.find(name).is_some() => return None,
            Some(name) => name.to_string(),
            None => self.free_name(),
        };
        let id = TabId(self.next_id);
        self.next_id += 1;
        let at = self
            .position(self.selected)
            .map_or(self.tabs.len(), |at| at + 1);
        self.tabs.insert(
            at,
            Tab {
                id,
                name,
                data: HashMap::new(),
            },
        );
        self.recent.push(id);
        Some(id)
    }

    /// Selects tab ID, and returns whether there is such a tab.
    pub fn select(&mut self, id: TabId) -> bool {
        if self.tab(id).is_none() {
            return false;
        }
        self.selected = id;
        self.recent.retain(|other| *other != id);
        self.recent.insert(0, id);
        true
    }

    /// Removes tab ID and its data. The last tab is not removed: the editor
    /// always has one.
    pub fn remove(&mut self, id: TabId) -> TabRemoved {
        if self.tabs.len() < 2 {
            return TabRemoved::No;
        }
        let Some(at) = self.position(id) else {
            return TabRemoved::No;
        };
        self.tabs.remove(at);
        self.recent.retain(|other| *other != id);
        if self.selected != id {
            return TabRemoved::Yes;
        }
        // There is another by the check above, and every tab is in the list.
        let successor = self.recent.first().copied().unwrap_or(self.tabs[0].id);
        self.select(successor);
        TabRemoved::Reselect(successor)
    }

    /// Calls tab ID NAME, and returns whether it was: an empty name, and one
    /// that is another tab's, are refused.
    pub fn rename(&mut self, id: TabId, name: &str) -> bool {
        if name.is_empty() || self.find(name).is_some_and(|other| other != id) {
            return false;
        }
        match self.tab_mut(id) {
            Some(tab) => {
                name.clone_into(&mut tab.name);
                true
            }
            None => false,
        }
    }

    /// Moves tab ID to place AT on the bar, the last when AT is past it, and
    /// returns whether there is such a tab.
    pub fn move_to(&mut self, id: TabId, at: usize) -> bool {
        let Some(from) = self.position(id) else {
            return false;
        };
        let tab = self.tabs.remove(from);
        let at = at.min(self.tabs.len());
        self.tabs.insert(at, tab);
        true
    }

    /// Keeps VALUE with tab ID under KEY, or forgets what is there when VALUE
    /// is `None`; false when there is no such tab.
    pub fn put(&mut self, id: TabId, key: &str, value: Option<ELispExp<B>>) -> bool {
        let Some(tab) = self.tab_mut(id) else {
            return false;
        };
        match value {
            Some(value) => {
                tab.data.insert(key.to_string(), value);
            }
            None => {
                tab.data.remove(key);
            }
        }
        true
    }
}
