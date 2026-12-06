//! The tab bar in the terminal: a row of its own above the windows, under the
//! menu bar's. The editor says which tabs there are, what each label says and
//! which is selected; where each stands, how it looks and what a click on it
//! asks is here.
//!
//! Design: `doc/architettura-editor.typ, <barra-tab>`.
use super::colour::ColorDepth;
use super::render::{Clip, apply_style, draw_clipped_row, page, reset};
use crossterm::event::{MouseButton, MouseEventKind};
use rsedit_core::width::{cells, cut};
use rsedit_core::{Face, TabBar, TabBarAction, TabBarFaces, TabId, Theme};
use std::io::Write;

/// What stands at the left end of the row when tabs before it are left out.
pub const MORE_BEFORE: &str = "<";

/// What stands after the last label when tabs after it are left out.
pub const MORE_AFTER: &str = ">";

/// What stands between two labels, and before the button that makes a tab.
pub const SEPARATOR: &str = "│";

/// The button on the selected tab that closes it.
pub const CLOSE: &str = "× ";

/// The button after the labels that makes a tab.
pub const NEW: &str = " + ";

/// The row the button that makes a tab needs at least, separator included:
/// narrower, the labels have it.
const NEW_FROM: usize = 16;

/// What a run of cells of the row is, and what a click on it asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// A tab's label: a click selects it, the middle button closes it.
    Label(TabId),
    /// The selected tab's button that closes it.
    Close(TabId),
    /// The button that makes a tab.
    New,
    /// The arrow of the tabs left out before: a click goes to the one before.
    Before,
    /// The arrow of the tabs left out after: a click goes to the one after.
    After,
    /// A separator, which asks nothing.
    Separator,
}

/// A run of cells of the row: what it shows, what it is, and the face it is
/// drawn in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Piece {
    pub text: String,
    pub part: Part,
    pub face: Face,
}

/// Returns the pieces of the row, left to right, for BAR on WIDTH cells with
/// FACES: each tab's label with a space on either side, the selected one
/// with its button that closes it, a separator between two, and the button
/// that makes a tab after the last.
///
/// When the labels do not fit, the row shows a run of them that holds the
/// selected one: from the first tab while it fits, else from as far left as
/// lets it end with the selected one; then as many after it as fit. An arrow
/// stands at either end of the run where tabs are left out, and a label wider
/// than the room left is cut. The button that makes a tab gives its cells to
/// the labels on a row narrower than [`NEW_FROM`].
pub fn layout(bar: &TabBar, width: usize, faces: TabBarFaces) -> Vec<Piece> {
    let count = bar.tabs.len();
    if count == 0 {
        return Vec::new();
    }
    // A label's spaces are the bar's: those the format writes at the ends go.
    let labels: Vec<String> = bar
        .tabs
        .iter()
        .map(|tab| format!(" {} ", tab.text.trim()))
        .collect();
    let slot = |index: usize| {
        cells(&labels[index]) + if bar.tabs[index].selected { cells(CLOSE) } else { 0 }
    };
    let chosen = bar.tabs.iter().position(|tab| tab.selected).unwrap_or(0);
    let new = if width >= NEW_FROM {
        cells(SEPARATOR) + cells(NEW)
    } else {
        0
    };
    // The cells the tabs from FIRST to LAST may take, separators between
    // them included, after the arrows the tabs left out on either side need
    // and the button that makes a tab.
    let room = |first: usize, last: usize| {
        width
            .saturating_sub(new)
            .saturating_sub(usize::from(first > 0) * cells(MORE_BEFORE))
            .saturating_sub(usize::from(last + 1 < count) * cells(MORE_AFTER))
    };
    let span = |first: usize, last: usize| {
        (first..=last).map(slot).sum::<usize>() + (last - first) * cells(SEPARATOR)
    };
    let mut first = 0;
    while first < chosen && span(first, chosen) > room(first, chosen) {
        first += 1;
    }
    let mut last = chosen;
    while last + 1 < count && span(first, last + 1) <= room(first, last + 1) {
        last += 1;
    }

    let mut pieces = Vec::new();
    let mut left = room(first, last);
    if first > 0 {
        pieces.push(Piece {
            text: MORE_BEFORE.into(),
            part: Part::Before,
            face: faces.bar,
        });
    }
    let shown = bar.tabs.iter().zip(&labels).enumerate();
    for (index, (tab, text)) in shown.take(last + 1).skip(first) {
        if index > first {
            put(&mut pieces, &mut left, SEPARATOR, Part::Separator, faces.bar);
        }
        if tab.selected {
            // The button before the label when both do not fit: the label is
            // cut, the button stays.
            let keep = cells(CLOSE).min(left);
            left -= keep;
            let label = Part::Label(tab.tab);
            put(&mut pieces, &mut left, text, label, faces.selected);
            left += keep;
            let close = Part::Close(tab.tab);
            put(&mut pieces, &mut left, CLOSE, close, faces.selected);
        } else {
            let label = Part::Label(tab.tab);
            put(&mut pieces, &mut left, text, label, faces.other);
        }
    }
    if last + 1 < count {
        pieces.push(Piece {
            text: MORE_AFTER.into(),
            part: Part::After,
            face: faces.bar,
        });
    }
    if new > 0 {
        for (text, part) in [(SEPARATOR, Part::Separator), (NEW, Part::New)] {
            pieces.push(Piece {
                text: text.into(),
                part,
                face: faces.bar,
            });
        }
    }
    pieces
}

/// Adds to PIECES the piece TEXT, cut to the LEFT cells there are, which it
/// takes from them; nothing when none are.
fn put(pieces: &mut Vec<Piece>, left: &mut usize, text: &str, part: Part, face: Face) {
    let shown = cut(text, 0, *left);
    *left -= cells(&shown);
    if !shown.is_empty() {
        pieces.push(Piece {
            text: shown,
            part,
            face,
        });
    }
}

/// Returns what the cell X of the row is, laid out as [`layout`] does for
/// BAR on WIDTH cells; `None` past the last piece.
pub fn part_at(bar: &TabBar, width: usize, faces: TabBarFaces, x: usize) -> Option<Part> {
    let mut start = 0;
    for piece in layout(bar, width, faces) {
        let end = start + cells(&piece.text);
        if x < end {
            return Some(piece.part);
        }
        start = end;
    }
    None
}

/// Returns what the mouse event KIND in the cell X of the row asks of the
/// editor, BAR laid out on WIDTH cells under THEME: a click selects the tab
/// under it, closes it on its button or makes one on the button after the
/// labels, an arrow goes to the tab beside; the middle button closes the tab
/// under it; the wheel goes along the tabs. `None` for anything else.
pub fn action_at(
    bar: &TabBar,
    width: usize,
    theme: &Theme,
    kind: MouseEventKind,
    x: usize,
) -> Option<TabBarAction> {
    let part = || part_at(bar, width, TabBarFaces::of(theme), x);
    match kind {
        MouseEventKind::ScrollUp => bar.beside(-1).map(TabBarAction::Select),
        MouseEventKind::ScrollDown => bar.beside(1).map(TabBarAction::Select),
        MouseEventKind::Down(MouseButton::Left) => match part()? {
            Part::Label(tab) => Some(TabBarAction::Select(tab)),
            Part::Close(tab) => Some(TabBarAction::Close(tab)),
            Part::New => Some(TabBarAction::New),
            Part::Before => bar.beside(-1).map(TabBarAction::Select),
            Part::After => bar.beside(1).map(TabBarAction::Select),
            Part::Separator => None,
        },
        MouseEventKind::Down(MouseButton::Middle) => match part()? {
            Part::Label(tab) | Part::Close(tab) => Some(TabBarAction::Close(tab)),
            _ => None,
        },
        _ => None,
    }
}

/// Draws BAR on row ROW of a terminal WIDTH cells wide, for DEPTH colours:
/// the row in the bar's face, then each piece of [`layout`] in its own, the
/// selected tab's label in bold besides, so that it stands out under a theme
/// that draws the two faces alike.
pub fn draw_tab_bar<W: Write>(
    out: &mut W,
    bar: &TabBar,
    theme: &Theme,
    depth: ColorDepth,
    width: usize,
    row: u16,
) -> std::io::Result<()> {
    let faces = TabBarFaces::of(theme);
    let base = page(theme);
    let clip = Clip {
        width: width as isize,
        height: 1,
        top: row as isize,
    };
    apply_style(out, &theme.style(faces.bar), depth)?;
    draw_clipped_row(out, 0, 0, &" ".repeat(width), clip)?;
    reset(out, &base, depth)?;
    let mut column = 0;
    let selected = bar.tabs.iter().find(|tab| tab.selected).map(|tab| Part::Label(tab.tab));
    for piece in layout(bar, width, faces) {
        let mut style = theme.style(piece.face);
        style.bold |= Some(piece.part) == selected;
        apply_style(out, &style, depth)?;
        draw_clipped_row(out, column as isize, 0, &piece.text, clip)?;
        reset(out, &base, depth)?;
        column += cells(&piece.text);
    }
    Ok(())
}
