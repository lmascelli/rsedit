//! What names a tab outside the compartment that holds it, [`TabId`], the
//! number the windows file a hidden tree under and Lisp is given; and the tab
//! bar, [`TabBar`]: what a front end is told of the tabs to draw them as it
//! likes -- each one's name, its label, its buffer and whether it is the
//! selected one -- and [`TabBarAction`], what it asks back when one is
//! clicked.
//!
//! Design: `doc/architettura-editor.typ, <le-tab>`, and
//! `doc/architettura-editor.typ, <barra-tab>` for the bar.
use super::{Face, Theme};
use crate::ELispExp;
use crate::buffer::BufferTrait;

/// A tab's identity: a number never given again, as a window's is, so that a
/// number a module keeps cannot come to name a tab made after.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TabId(pub usize);

impl std::fmt::Display for TabId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl<B: BufferTrait> From<TabId> for ELispExp<B> {
    fn from(id: TabId) -> Self {
        ELispExp::number(id.0 as f64)
    }
}

/// What a tab's label says when nothing sets `tab-bar-label-format`: the
/// room around it is the front end's.
pub const DEFAULT_TAB_BAR_LABEL_FORMAT: &str = "%n";

/// One tab as the bar tells it to the front end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TabLabel {
    /// The tab, which a [`TabBarAction`] names.
    pub tab: TabId,
    /// Its name.
    pub name: String,
    /// What its label says: `tab-bar-label-format` written out for it.
    pub text: String,
    /// The buffer of its window with focus.
    pub buffer: String,
    /// Whether it is the tab whose windows are drawn.
    pub selected: bool,
}

/// The tab bar, while `tab-bar-show` wants it: every tab, in the order of
/// the bar. Where it stands and how it looks are the front end's.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct TabBar {
    /// The tabs, in the order of the bar.
    pub tabs: Vec<TabLabel>,
}

impl TabBar {
    /// Returns the tab COUNT places after the selected one along the bar,
    /// round its ends, before it when COUNT is negative: what the wheel on
    /// the bar goes to. `None` when there is no other tab.
    pub fn beside(&self, count: isize) -> Option<TabId> {
        let len = self.tabs.len() as isize;
        let at = self.tabs.iter().position(|tab| tab.selected)? as isize;
        (len > 1).then(|| self.tabs[(at + count).rem_euclid(len) as usize].tab)
    }
}

/// What a front end asks of the editor from the tab bar it drew: each runs
/// as the command of the same name, as if typed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabBarAction {
    /// `tab-select`: the tab clicked.
    Select(TabId),
    /// `tab-close`: the tab closed with its button or the middle button.
    Close(TabId),
    /// `tab-new`: a new tab, after the selected one.
    New,
}

/// The three faces of the bar, each as the theme draws it, or as the status
/// line's when the theme gives it no style at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TabBarFaces {
    /// The row: `tab-bar`, else `mode-line-inactive`.
    pub bar: Face,
    /// The selected tab: `tab-bar-tab`, else `mode-line`.
    pub selected: Face,
    /// The other tabs: `tab-bar-tab-inactive`, else `mode-line-inactive`.
    pub other: Face,
}

impl TabBarFaces {
    /// Returns the faces the bar is drawn in under THEME.
    pub fn of(theme: &Theme) -> Self {
        let or = |face: Face, fallback: Face| {
            if theme.style(face).is_plain() {
                fallback
            } else {
                face
            }
        };
        TabBarFaces {
            bar: or(Face::TAB_BAR, Face::MODE_LINE_INACTIVE),
            selected: or(Face::TAB_BAR_TAB, Face::MODE_LINE),
            other: or(Face::TAB_BAR_TAB_INACTIVE, Face::MODE_LINE_INACTIVE),
        }
    }
}

/// Returns FORMAT written out for the tab called NAME, at place INDEX from 1,
/// whose window with focus shows BUFFER: `%n` the name, `%i` the place, `%b`
/// the buffer, `%%` a per cent sign. Any other `%` sequence stays as written,
/// as in the status line.
pub fn expand_tab_label(format: &str, name: &str, index: usize, buffer: &str) -> String {
    let mut out = String::new();
    let mut chars = format.chars();
    while let Some(c) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push_str(name),
            Some('i') => out.push_str(&index.to_string()),
            Some('b') => out.push_str(buffer),
            Some('%') => out.push('%'),
            Some(other) => {
                out.push('%');
                out.push(other);
            }
            None => out.push('%'),
        }
    }
    // A label is one row: a name or a buffer with a line break in it would
    // break the bar.
    out.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}
