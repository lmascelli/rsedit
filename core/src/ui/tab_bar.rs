//! What names a tab outside the compartment that holds it, [`TabId`], the
//! number the windows file a hidden tree under and Lisp is given; and the tab
//! bar, [`TabBar`]: each tab's label, where it stands on the row, and the
//! faces it is drawn in, composed for the snapshot.
//!
//! Design: `doc/architettura-editor.typ, <le-tab>`, and
//! `doc/architettura-editor.typ, <barra-tab>` for the bar.
use super::width::{cells, cut};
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

/// What a tab's label says when nothing sets `tab-bar-label-format`.
pub const DEFAULT_TAB_BAR_LABEL_FORMAT: &str = " %n ";

/// What stands at the left end of the bar when tabs before it are left out.
pub const MORE_BEFORE: char = '<';

/// What stands at the right end of the bar when tabs after it are left out.
pub const MORE_AFTER: char = '>';

/// One tab as the bar shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TabLabel {
    /// The tab.
    pub tab: TabId,
    /// What the label says, cut to [`Self::width`] cells.
    pub text: String,
    /// The cell of the row it starts on.
    pub column: usize,
    /// How many cells it takes.
    pub width: usize,
    /// Whether it is the tab whose windows are drawn.
    pub selected: bool,
    /// The face it is drawn in.
    pub face: Face,
}

/// The tab bar, the first row of the frame while it is shown: the labels
/// that fit, left to right, and whether tabs are left out on either side.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct TabBar {
    /// The labels on the row, in the order of the tabs.
    pub labels: Vec<TabLabel>,
    /// Tabs before the first label are left out: [`MORE_BEFORE`] is drawn
    /// in the first cell.
    pub more_before: bool,
    /// Tabs after the last label are left out: [`MORE_AFTER`] is drawn in
    /// the last cell.
    pub more_after: bool,
    /// The face of the row, where no label is.
    pub face: Face,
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

impl TabBar {
    /// Composes the bar of WIDTH cells from TABS, each tab with its label in
    /// the order of the bar, SELECTED the one whose windows are drawn.
    ///
    /// When the labels do not fit, the row shows a run of them that holds
    /// the selected one: from the first tab while it fits, else from as far
    /// left as lets it end with the selected one; then as many after it as
    /// fit. A cell at either end gives way to [`MORE_BEFORE`] or
    /// [`MORE_AFTER`] when tabs are left out there, and a label wider than
    /// the row is cut.
    pub fn compose(
        tabs: Vec<(TabId, String)>,
        selected: TabId,
        width: usize,
        faces: TabBarFaces,
    ) -> TabBar {
        let widths: Vec<usize> = tabs.iter().map(|(_, label)| cells(label)).collect();
        let count = tabs.len();
        let chosen = tabs
            .iter()
            .position(|(tab, _)| *tab == selected)
            .unwrap_or(0);
        // The cells the labels from FIRST to LAST may take, after the
        // arrows the tabs left out on either side need.
        let room = |first: usize, last: usize| {
            width
                .saturating_sub(usize::from(first > 0))
                .saturating_sub(usize::from(last + 1 < count))
        };
        let span = |first: usize, last: usize| widths[first..=last].iter().sum::<usize>();
        let mut first = 0;
        while first < chosen && span(first, chosen) > room(first, chosen) {
            first += 1;
        }
        let mut last = chosen.min(count.saturating_sub(1));
        while last + 1 < count && span(first, last + 1) <= room(first, last + 1) {
            last += 1;
        }
        let mut bar = TabBar {
            labels: Vec::new(),
            more_before: count > 0 && first > 0,
            more_after: last + 1 < count,
            face: faces.bar,
        };
        if count == 0 {
            return bar;
        }
        let mut left = room(first, last);
        let mut column = usize::from(bar.more_before);
        for (index, (tab, label)) in tabs.into_iter().enumerate().take(last + 1).skip(first) {
            let shown = widths[index].min(left);
            left -= shown;
            let is_selected = index == chosen;
            bar.labels.push(TabLabel {
                tab,
                text: cut(&label, 0, shown),
                column,
                width: shown,
                selected: is_selected,
                face: if is_selected {
                    faces.selected
                } else {
                    faces.other
                },
            });
            column += shown;
        }
        bar
    }

    /// Returns the tabs and the cells each label takes, as
    /// [`Windows::hit_test`](crate::managers::Windows::hit_test) asks them:
    /// what was drawn is what is clicked.
    pub fn columns(&self) -> Vec<(TabId, usize, usize)> {
        self.labels
            .iter()
            .map(|label| (label.tab, label.column, label.width))
            .collect()
    }
}
