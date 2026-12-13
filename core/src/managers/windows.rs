//! Every window the editor has -- the tiled tree in view and those of the
//! hidden tabs, the floats over it, which one has focus, the next id -- and
//! what the mouse is in the middle of doing: one fact in several pieces, and
//! the only code that changes it. A window names a buffer and knows nothing
//! else of it: what an operation needs from the buffer is passed in as a
//! number.
//!
//! Design: `doc/architettura-editor.typ, <compartimenti>`.
use crate::ui::{
    Division, FloatingWindow, LayoutNode, Orientation, Prompt, Rect, Side, SplitPath, TabId,
    Visibility, Window, WindowId,
};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

/// How often a drag held outside its window scrolls it.
///
/// Fast enough to feel continuous, slow enough that a line is still a unit you
/// can stop on.
pub const DRAG_SCROLL_INTERVAL: Duration = Duration::from_millis(60);

/// How long after a click a second one in the same cell counts as a double: a
/// little under Emacs' `double-click-time`.
pub const DOUBLE_CLICK_INTERVAL: Duration = Duration::from_millis(400);

/// Whether a press is on its own or the second of a pair: two is as far as
/// counting goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClickCount {
    Single,
    Double,
}

/// What the pointer is over.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Hit {
    /// Inside a tiled window's text. LINE is a buffer line, scroll included.
    /// COLUMN is a *screen* column, scroll included, which `editor/mouse.rs`
    /// turns into a buffer column with
    /// [`Row::to_buffer`](crate::ui::layout::Row::to_buffer): a row showing
    /// virtual text is wider than its line, and the buffer is not this
    /// compartment's. COLUMN may lie past the end of the row; the command
    /// clamps it against the buffer.
    Text {
        window: WindowId,
        line: usize,
        column: usize,
    },
    /// A tiled window's status line, named by its window: only a drag needs
    /// the split it divides, and asks the tree then.
    ModeLine { window: WindowId },
    /// The rule drawn between two windows side by side, and the split it
    /// divides.
    Separator {
        path: SplitPath,
        orientation: Orientation,
    },
    /// A floating window -- a prompt, a completion strip -- reported so that a
    /// click on it is swallowed rather than falling through to the window
    /// drawn under it.
    Floating { window: WindowId },
}

/// What a held mouse button is in the middle of doing: where a drag started
/// decides what the events after it mean, wherever the pointer has gone since.
#[derive(Clone, Debug)]
pub enum MouseDrag {
    /// Extending a selection inside one window. `at` is where the pointer
    /// was last seen, in frame cells: a pointer held still outside the window
    /// sends no events, and the drag keeps scrolling from there.
    Text {
        window: WindowId,
        at: (isize, isize),
    },
    /// Moving the boundary of one split. `last` is the position along the axis
    /// the boundary moves in, so each event can ask how far it has come since
    /// the one before it.
    Divider {
        path: SplitPath,
        orientation: Orientation,
        last: isize,
    },
}

/// What a scroll did, and what it leaves the caller to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scrolled {
    /// The view was already as far as it goes.
    No,
    /// It moved. `drag_point_to` names a line when point would otherwise have
    /// been left outside the new view -- moving it is the caller's job, since
    /// that is a change to a buffer and nothing here touches one.
    Yes { drag_point_to: Option<usize> },
}

/// What [`Windows::remove`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowRemoved {
    /// Nothing: there was no such window, or it was the last one -- a frame
    /// with no windows has nowhere to draw a cursor.
    No,
    /// Gone, and focus was somewhere else all along.
    Yes,
    /// Gone, and it held focus. Focus has moved to the named survivor here;
    /// making its buffer current is the caller's half of that.
    Refocus(WindowId),
}

/// Two lines of overlap, as Emacs keeps: a screenful with nothing in common
/// with the last one gives the reader nothing to place themselves by.
const NEXT_SCREEN_CONTEXT_LINES: usize = 2;

/// A hidden tab's tiled windows, put aside until the tab is selected again.
struct HiddenTree {
    root: LayoutNode,
    /// The window that had focus when the tab was hidden.
    focused: WindowId,
}

/// A tab's bounded history of permanent tiled layouts. Never keep live
/// markers, text layouts, completion strips or prompts here.
#[derive(Default)]
struct LayoutHistory {
    undo: Vec<HiddenTree>,
    redo: Vec<HiddenTree>,
}

impl LayoutHistory {
    fn record(&mut self, tree: HiddenTree) {
        if self.undo.len() == 32 {
            self.undo.remove(0);
        }
        self.undo.push(tree);
        self.redo.clear();
    }
}

/// A saved leaf has a scroll, last known offset and buffer history, but no
/// ownership of the live window's point. A temporary window vetoes the save.
fn saved_tree(node: &LayoutNode) -> Option<LayoutNode> {
    Some(match node {
        LayoutNode::Leaf(w) => {
            if w.is_prompt() || !w.show_mode_line {
                return None;
            }
            LayoutNode::Leaf(Window {
                scroll_x: w.scroll_x,
                scroll_y: w.scroll_y,
                followed: w.followed,
                history: w.history.clone(),
                ..Window::new(w.id, &w.buffer_name)
            })
        }
        LayoutNode::Split {
            orientation,
            division,
            left,
            right,
        } => LayoutNode::Split {
            orientation: *orientation,
            division: *division,
            left: Box::new(saved_tree(left)?),
            right: Box::new(saved_tree(right)?),
        },
    })
}

impl Windows {
    fn checkpoint(&self) -> Option<HiddenTree> {
        if !self.floating.is_empty() {
            return None;
        }
        Some(HiddenTree {
            root: saved_tree(&self.root)?,
            focused: self.focused,
        })
    }

    fn remember(&mut self, before: Option<HiddenTree>) {
        if let Some(tree) = before {
            self.layouts.entry(self.tab).or_default().record(tree);
        }
    }

    /// Restore the shape and the buffers of this tab. The editor supplies
    /// new markers for the restored views and releases the old ones.
    pub(crate) fn restore_layout(&mut self, redo: bool) -> Option<WindowId> {
        let current = self.checkpoint()?;
        let history = self.layouts.get_mut(&self.tab)?;
        let (from, to) = if redo {
            (&mut history.redo, &mut history.undo)
        } else {
            (&mut history.undo, &mut history.redo)
        };
        let mut saved = from.pop()?;
        to.push(current);
        // Keep surviving ids. A delayed operation for a deleted window
        // must never reach the new one in the same place.
        saved.root.each_window_mut(&mut |w| {
            if self.root.window(w.id).is_none() {
                let fresh = self.next_id();
                if saved.focused == w.id {
                    saved.focused = fresh;
                }
                w.id = fresh;
            }
        });
        self.root = saved.root;
        self.focused = saved.focused;
        self.drag = None;
        Some(self.focused)
    }

    /// Pick the closest ordinary neighbour in the given half-plane. Across
    /// a divided edge prefer the view whose centre is closest to ours.
    pub(crate) fn neighbour(
        &self,
        horizontal: bool,
        positive: bool,
        fallback: Rect,
    ) -> Option<WindowId> {
        fn collect(node: &LayoutNode, area: Rect, out: &mut Vec<(WindowId, Rect)>) {
            match node {
                LayoutNode::Leaf(w) => {
                    if w.show_mode_line && !w.is_prompt() && area.width > 0 && area.height > 0 {
                        out.push((w.id, area));
                    }
                }
                LayoutNode::Split {
                    orientation,
                    division,
                    left,
                    right,
                } => {
                    let (a, b, _) = crate::ui::split_rects(orientation, division, area);
                    collect(left, a, out);
                    collect(right, b, out);
                }
            }
        }
        let bounds = self.bounds();
        let mut rects = Vec::new();
        collect(
            &self.root,
            if bounds.width == 0 || bounds.height == 0 {
                fallback
            } else {
                bounds
            },
            &mut rects,
        );
        let axes = |r: Rect| {
            let x = (r.x, r.x + r.width as isize);
            let y = (r.y, r.y + r.height as isize);
            if horizontal { (x, y) } else { (y, x) }
        };
        let ((start, end), (a, b)) = axes(rects.iter().find(|(id, _)| *id == self.focused)?.1);
        rects
            .into_iter()
            .filter_map(|(id, r)| {
                let ((lo, hi), (c, d)) = axes(r);
                let gap = if positive { lo - end } else { start - hi };
                (gap >= 0 && a < d && c < b).then_some((id, (gap, (a + b).abs_diff(c + d))))
            })
            .min_by_key(|(_, rank)| *rank)
            .map(|(id, _)| id)
    }
}

/// The window tree in view and the hidden ones, the floats, focus, the next
/// id, and the mouse's state.
pub struct Windows {
    root: LayoutNode,
    /// The tab whose tree `root` is.
    tab: TabId,
    /// Every other tab's tree. The ids of their windows are taken from
    /// `next_id` too: a window id names one window in the whole editor.
    hidden: HashMap<TabId, HiddenTree>,
    layouts: HashMap<TabId, LayoutHistory>,
    floating: Vec<FloatingWindow>,
    focused: WindowId,
    /// The id the next window will get.
    next_id: usize,
    /// What a held button is doing, if anything.
    drag: Option<MouseDrag>,
    /// When and where the last left button went down, for telling the second
    /// click of a pair: a terminal reports presses, not double clicks.
    /// Cleared once a pair is complete, so that three presses are a pair and
    /// then a single.
    last_click: Option<(Instant, isize, isize)>,
}

impl Default for Windows {
    fn default() -> Self {
        Self {
            root: LayoutNode::Leaf(Window::new(WindowId(0), "*scratch*")),
            tab: TabId(0),
            hidden: HashMap::new(),
            layouts: HashMap::new(),
            floating: Vec::new(),
            focused: WindowId(0),
            next_id: 1,
            drag: None,
            last_click: None,
        }
    }
}

/// The lines a window scrolls through, counted as the scroll counts them:
/// by rank among those drawn, so that the arithmetic of a screenful is the
/// same in a narrowed buffer as in a whole one. With every line drawn, a
/// line's rank is its number.
struct Shown<'a> {
    lines: &'a Visibility,
    /// How many lines are drawn.
    count: usize,
    /// The rank of the window's first line.
    top: usize,
}

impl<'a> Shown<'a> {
    fn new(lines: &'a Visibility, win: &Window) -> Self {
        let mut shown = Self {
            lines,
            count: lines.count(),
            top: 0,
        };
        shown.top = shown.rank(win.scroll_y);
        shown
    }

    /// Returns the rank of LINE.
    fn rank(&self, line: usize) -> usize {
        if self.lines.is_whole() {
            line
        } else {
            self.lines.rank(line)
        }
    }

    /// Returns the line whose rank is RANK.
    fn line_at(&self, rank: usize) -> usize {
        if self.lines.is_whole() {
            rank
        } else {
            self.lines.line_at(rank)
        }
    }
}

/// Returns which column of WIN's text the screen column X is over: zero in
/// the gutter, where a click means the start of the line, and to the left of
/// the window. One function for the click and the drag, which must agree.
fn text_position(win: &Window, index: usize, column: usize) -> (usize, usize) {
    if let Some(wrap) = &win.wrap {
        if let Some(row) = wrap.layout.row(index) {
            return (row.line, row.line_screen(column));
        }
        if let Some(row) = wrap.layout.rows().last() {
            return (row.line, row.line_screen(row.to_screen(row.last_column())));
        }
    }
    // Rows that skip the lines a fold hides: below the last, the last.
    if let Some(&line) = win.row_lines.get(index).or(win.row_lines.last()) {
        return (line, win.scroll_x + column);
    }
    (win.scroll_y + index, win.scroll_x + column)
}

fn text_column(win: &Window, x: isize) -> usize {
    in_cells(x - win.rect.x - win.gutter_width as isize, win.scale)
}

/// Returns which of WIN's rows of text the screen row Y is on, the last for
/// one below them: what is left of the frame's rows under the last whole
/// row of a scaled window is still its text.
fn text_row(win: &Window, y: isize) -> usize {
    in_cells(y - win.rect.y, win.scale).min(win.text_height.saturating_sub(1))
}

/// Returns which cell SCALE times as large as the frame's the frame's cell
/// OFFSET cells from the first is on: the one under its middle, so that a
/// cell of the frame across two of the window's counts as the one it is
/// more over. Zero before the first.
fn in_cells(offset: isize, scale: f32) -> usize {
    if offset <= 0 {
        return 0;
    }
    if scale == 1.0 {
        return offset as usize;
    }
    ((offset as f32 + 0.5) / scale).floor() as usize
}

/// Returns how many windows NODE lines up along ORIENTATION: a split the
/// other way counts as one, since each of its windows spans the whole of it.
fn windows_along(node: &LayoutNode, orientation: Orientation) -> usize {
    match node {
        LayoutNode::Split {
            orientation: divides,
            left,
            right,
            ..
        } if *divides == orientation => {
            windows_along(left, orientation) + windows_along(right, orientation)
        }
        _ => 1,
    }
}

/// Shares every split by a ratio under NODE out by the windows on each side,
/// and returns whether one changed. See [`Windows::balance`].
fn balance(node: &mut LayoutNode) -> bool {
    let LayoutNode::Split {
        orientation,
        division,
        left,
        right,
    } = node
    else {
        return false;
    };
    let mut changed = balance(left);
    changed |= balance(right);
    if let Division::Ratio(ratio) = division {
        let first = windows_along(left, *orientation) as f32;
        let wanted = first / (first + windows_along(right, *orientation) as f32);
        if *ratio != wanted {
            *ratio = wanted;
            changed = true;
        }
    }
    changed
}

impl Windows {
    // ------------------------------------------------------------------
    // The pieces, for the operations that still live on the facade
    // ------------------------------------------------------------------

    /// Returns the tree of tiled windows.
    pub fn root(&self) -> &LayoutNode {
        &self.root
    }

    /// Returns the tree of tiled windows, to change.
    pub fn root_mut(&mut self) -> &mut LayoutNode {
        &mut self.root
    }

    /// Returns the floating windows, oldest first.
    pub fn floating(&self) -> &[FloatingWindow] {
        &self.floating
    }

    /// Returns the floating windows, to change.
    pub fn floating_mut(&mut self) -> &mut Vec<FloatingWindow> {
        &mut self.floating
    }

    /// Returns the window with focus.
    pub fn focused(&self) -> WindowId {
        self.focused
    }

    /// Gives window ID focus, and returns whether there is such a window.
    ///
    /// One that is not there is refused, and focus goes instead to the first
    /// tiled window when the one that had it is gone too: a window remembered
    /// earlier -- the one a float was opened from -- may have been closed
    /// since, and focus on a window that is not there could neither be split
    /// nor left with `other-window`.
    pub fn set_focused(&mut self, id: WindowId) -> bool {
        if self.buffer_of(id).is_some() {
            self.focused = id;
            return true;
        }
        if self.buffer_of(self.focused).is_none()
            && let Some(first) = self.root.window_ids().first()
        {
            self.focused = *first;
        }
        false
    }

    /// Takes the id the next window gets.
    pub fn next_id(&mut self) -> WindowId {
        let id = self.next_id;
        self.next_id += 1;
        WindowId(id)
    }

    /// Returns what a held button is doing.
    pub fn drag(&self) -> Option<MouseDrag> {
        self.drag.clone()
    }

    /// Records what a held button is doing.
    pub fn set_drag(&mut self, drag: Option<MouseDrag>) {
        self.drag = drag;
    }

    /// Takes what a held button was doing, leaving nothing.
    pub fn take_drag(&mut self) -> Option<MouseDrag> {
        self.drag.take()
    }

    /// Points every window showing or remembering OLD at NEW, tiled and
    /// floating, in view and in the hidden tabs: a window holds the names of
    /// what it shows and showed, and any of them may be the buffer renamed.
    pub fn rename_buffer(&mut self, old: &str, new: &str) {
        self.each_tiled_window_mut(&mut |window| window.rename_buffer(old, new));
        for h in self.layouts.values_mut() {
            for saved in h.undo.iter_mut().chain(&mut h.redo) {
                saved
                    .root
                    .each_window_mut(&mut |w| w.rename_buffer(old, new));
            }
        }
        for float in self.floating.iter_mut() {
            float.window.rename_buffer(old, new);
        }
    }

    /// Calls VISIT on every tiled window, the tree in view first and then
    /// the hidden ones.
    fn each_tiled_window_mut(&mut self, visit: &mut impl FnMut(&mut Window)) {
        self.root.each_window_mut(visit);
        for tree in self.hidden.values_mut() {
            tree.root.each_window_mut(visit);
        }
    }

    // ------------------------------------------------------------------
    // The tabs' trees
    // ------------------------------------------------------------------

    /// Returns the tab whose windows are in view.
    pub fn tab(&self) -> TabId {
        self.tab
    }

    /// Gives a restored tab its first window without bringing it into view.
    pub(crate) fn add_hidden_tab(&mut self, tab: TabId, buffer: &str) {
        if tab != self.tab && !self.hidden.contains_key(&tab) {
            let tree = self.single_window_tree(buffer);
            self.hidden.insert(tab, tree);
        }
    }

    fn single_window_tree(&mut self, buffer: &str) -> HiddenTree {
        let id = self.next_id();
        HiddenTree {
            root: LayoutNode::Leaf(Window::new(id, buffer)),
            focused: id,
        }
    }

    /// Puts the tree in view aside under its tab and brings TAB's into view,
    /// or makes TAB a tree of one window showing BUFFER when it has none yet,
    /// a tab just made; returns the window with focus in it, whose buffer the
    /// caller makes current.
    ///
    /// A drag in progress ends: it names a window or a split of the tree
    /// that has gone. The floats are the caller's to close first, since each
    /// gives focus back to a window of that tree.
    pub fn switch_tab(&mut self, tab: TabId, buffer: &str) -> WindowId {
        if tab == self.tab {
            return self.focused;
        }
        let arriving = self
            .hidden
            .remove(&tab)
            .unwrap_or_else(|| self.single_window_tree(buffer));
        let leaving = HiddenTree {
            root: std::mem::replace(&mut self.root, arriving.root),
            focused: std::mem::replace(&mut self.focused, arriving.focused),
        };
        self.hidden.insert(self.tab, leaving);
        self.tab = tab;
        self.drag = None;
        self.focused
    }

    /// Returns the buffer of the window with focus in each tab, the one in
    /// view and the hidden ones, for the labels of the tab bar. In view, a
    /// prompt or a float with focus gives way to the first tiled window.
    pub fn tab_buffers(&self) -> HashMap<TabId, String> {
        let in_view = self.focused_buffer().or_else(|| {
            let first = *self.root.window_ids().first()?;
            self.root.window(first).map(|window| window.buffer_name.clone())
        });
        let mut buffers: HashMap<TabId, String> = self
            .hidden
            .iter()
            .filter_map(|(tab, tree)| {
                let window = tree.root.window(tree.focused)?;
                Some((*tab, window.buffer_name.clone()))
            })
            .collect();
        if let Some(buffer) = in_view {
            buffers.insert(self.tab, buffer);
        }
        buffers
    }

    /// Throws away the tree of TAB, a tab closed, and returns the buffer and
    /// the point's marker of each of its windows that has one, for the caller
    /// to take out of the buffers; `None` for the tab in view, whose tree
    /// cannot go.
    pub fn drop_tab(&mut self, tab: TabId) -> Option<Vec<(String, u64)>> {
        if tab == self.tab {
            return None;
        }
        let mut points = Vec::new();
        self.layouts.remove(&tab);
        if let Some(mut tree) = self.hidden.remove(&tab) {
            tree.root.each_window_mut(&mut |window| {
                if let Some(marker) = window.point {
                    points.push((window.buffer_name.clone(), marker));
                }
            });
        }
        Some(points)
    }

    /// Points every tiled window showing CLOSING, in view and in the hidden
    /// tabs, at the most recent buffer of its history that is in REMAINING,
    /// or at FALLBACK when none is, and takes CLOSING out of every history.
    pub fn show_instead_of(
        &mut self,
        closing: &str,
        remaining: &HashSet<String>,
        fallback: &str,
    ) {
        for h in self.layouts.values_mut() {
            for stack in [&mut h.undo, &mut h.redo] {
                stack.retain_mut(|saved| {
                    let mut valid = true;
                    saved.root.each_window_mut(&mut |w| {
                        w.forget_buffer(closing);
                        valid &= w.buffer_name != closing;
                    });
                    valid
                });
            }
        }
        self.each_tiled_window_mut(&mut |window| {
            window.forget_buffer(closing);
            if window.buffer_name != closing {
                return;
            }
            let instead = window
                .previous_buffer(|name| remaining.contains(name))
                .unwrap_or(fallback)
                .to_string();
            window.show(&instead);
            // `show` has just put the buffer it left at the front.
            window.forget_buffer(closing);
        });
    }

    /// Records a left button going down at (X, Y), and returns whether it is
    /// the second of a pair: in the same cell, within `DOUBLE_CLICK_INTERVAL`.
    /// The same cell and not a neighbour, since a click just beside the last
    /// one moves the cursor along.
    pub fn register_click(&mut self, x: isize, y: isize) -> ClickCount {
        let now = Instant::now();
        let doubled = self.last_click.is_some_and(|(when, last_x, last_y)| {
            last_x == x && last_y == y && now.duration_since(when) <= DOUBLE_CLICK_INTERVAL
        });
        // Forgotten on a double so that a third press starts a fresh pair
        // rather than completing a second one with the press before it.
        self.last_click = if doubled { None } else { Some((now, x, y)) };
        if doubled {
            ClickCount::Double
        } else {
            ClickCount::Single
        }
    }

    // ------------------------------------------------------------------
    // Asking
    // ------------------------------------------------------------------

    /// Returns how many tiled windows the frame holds, the minibuffer's not
    /// counted, as Emacs' `count-windows` does not count it.
    pub fn count(&self) -> usize {
        self.ordinary_ids().len()
    }

    /// Returns the ids of the tiled windows that are not the prompts, in
    /// layout order.
    fn ordinary_ids(&self) -> Vec<WindowId> {
        self.root
            .window_ids()
            .into_iter()
            .filter(|id| self.root.window(*id).is_some_and(|w| !w.is_prompt()))
            .collect()
    }

    /// Returns whether window ID is a prompt.
    pub fn is_prompt(&self, id: WindowId) -> bool {
        self.root.window(id).is_some_and(Window::is_prompt)
    }

    /// Returns the buffer the focused tiled window shows, which is not always
    /// the current one: a floating prompt takes the current buffer, not a
    /// tiled window.
    pub fn focused_buffer(&self) -> Option<String> {
        self.root
            .window(self.focused)
            .filter(|window| !window.is_prompt())
            .map(|window| window.buffer_name.clone())
    }

    /// Returns the ids of the tiled windows that are not prompts, in layout
    /// order: the windows of the frame, as a person counts them.
    pub fn tiled_ids(&self) -> Vec<WindowId> {
        self.ordinary_ids()
    }

    /// Returns the buffers window ID showed before the one it shows, the
    /// most recent first, tiled or floating; `None` when there is no such
    /// window.
    pub fn history_of(&self, id: WindowId) -> Option<Vec<String>> {
        if let Some(window) = self.root.window(id) {
            return Some(window.history.clone());
        }
        self.floating
            .iter()
            .find(|float| float.window.id == id)
            .map(|float| float.window.history.clone())
    }

    /// Returns what window ID shows, tiled or floating: focusing a prompt,
    /// which is a float, makes its buffer current like any other window's.
    pub fn buffer_of(&self, id: WindowId) -> Option<String> {
        if let Some(window) = self.root.window(id) {
            return Some(window.buffer_name.clone());
        }
        self.floating
            .iter()
            .find(|float| float.window.id == id)
            .map(|float| float.window.buffer_name.clone())
    }

    /// Returns the rectangle the tiled windows were last laid out in, rebuilt
    /// from their own: the caller of `compute_tiled_views` decides it, and
    /// the rules between windows, which belong to splits, need it.
    pub fn bounds(&self) -> Rect {
        // Every tiled window sits inside it, so its bounds are theirs put
        // together -- which is what the last frame decided, whatever the
        // terminal has done since.
        let mut bounds: Option<Rect> = None;
        for rect in self
            .root
            .window_ids()
            .into_iter()
            .filter_map(|id| self.root.window(id).map(|win| win.rect))
        {
            bounds = Some(match bounds {
                None => rect,
                Some(so_far) => {
                    let x = so_far.x.min(rect.x);
                    let y = so_far.y.min(rect.y);
                    Rect {
                        x,
                        y,
                        width: ((so_far.x + so_far.width as isize)
                            .max(rect.x + rect.width as isize)
                            - x) as usize,
                        height: ((so_far.y + so_far.height as isize)
                            .max(rect.y + rect.height as isize)
                            - y) as usize,
                    }
                }
            });
        }
        bounds.unwrap_or_default()
    }

    /// Returns what the pointer at (X, Y) is over, in cells of the last frame;
    /// `None` over the echo area, or a gap no window claims.
    pub fn hit_test(&self, x: isize, y: isize) -> Option<Hit> {
        // Floats first and in reverse, because later ones paint over earlier
        // ones and the last drawn is the one the pointer is really on.
        if let Some(float) = self
            .floating
            .iter()
            .rev()
            .find(|float| float.drawn_rect().contains(x, y))
        {
            return Some(Hit::Floating {
                window: float.window.id,
            });
        }
        // A rule occupies a column no window claims, so this can be asked
        // before them without stealing anything.
        if let Some((path, orientation)) = self.root.separator_at(self.bounds(), x, y) {
            return Some(Hit::Separator { path, orientation });
        }
        let win = self.root.window_at(x, y)?;
        // The status line is in the frame's rows, whatever the text's are.
        if (y - win.rect.y) as usize >= win.text_frame_rows {
            return Some(Hit::ModeLine { window: win.id });
        }
        let (line, column) = text_position(win, text_row(win, y), text_column(win, x));
        Some(Hit::Text {
            window: win.id,
            line,
            column,
        })
    }

    /// Returns the line and the *screen* column of WINDOW that the cell
    /// (X, Y) is on, as `Hit::Text` gives them, clamped to what the window
    /// shows: this answers a drag, and a drag past an edge selects to the
    /// edge. Scrolling after the pointer is [`Windows::drag_scroll_step`]'s.
    pub fn position_in(&self, window: WindowId, x: isize, y: isize) -> Option<(usize, usize)> {
        let win = self.root.window(window)?;
        Some(text_position(win, text_row(win, y), text_column(win, x)))
    }

    /// Returns which of WINDOW's own cells the frame's cell (X, Y) is on: its
    /// column after the gutter and its row, from the corner of its text, in
    /// cells as large as its text's. What a terminal's program is told the
    /// pointer is over.
    pub fn cell_in(&self, window: WindowId, x: isize, y: isize) -> Option<(usize, usize)> {
        let win = self.root.window(window)?;
        Some((text_column(win, x), text_row(win, y)))
    }

    /// Returns which way a drag that has left WINDOW wants the view to move,
    /// if it has left it: vertically only, since off a side clamping already
    /// selects to the ends of the lines.
    pub fn drag_scroll_step(&self, window: WindowId, y: isize) -> Option<isize> {
        let win = self.root.window(window)?;
        let top = win.rect.y;
        let bottom = top + win.text_frame_rows.max(1) as isize;
        // Below the text: the status line and anything under it.
        if y >= bottom {
            return Some(1);
        }
        if y < top {
            return Some(-1);
        }
        // The top row of a window at the top of the frame counts as above it:
        // a terminal cannot report row -1, so a drag off the top arrives as
        // row 0. At the start of the buffer, `scroll_by` has nothing to do.
        (y == top && top == 0).then_some(-1)
    }

    /// Returns how long until a drag that has left its window scrolls again,
    /// or `None` when none is waiting to: a pointer held still sends nothing,
    /// and the selection has to keep going.
    pub fn drag_scroll_in(&self) -> Option<Duration> {
        let MouseDrag::Text { window, at: (_, y) } = self.drag()? else {
            return None;
        };
        self.drag_scroll_step(window, y)
            .map(|_| DRAG_SCROLL_INTERVAL)
    }

    // ------------------------------------------------------------------
    // Changing
    // ------------------------------------------------------------------

    /// Splits the focused window, the halves shared as DIVISION says, and
    /// returns the new window's id. Focus stays where it was, as in Emacs.
    pub fn split_focused(
        &mut self,
        orientation: Orientation,
        division: Division,
    ) -> Option<WindowId> {
        let focused = self.focused;

        // The minibuffer is not split, as in Emacs: a second prompt window
        // would answer nothing.
        if self.is_prompt(focused) {
            return None;
        }

        // The new window shows the same buffer, scrolled the same way: one
        // view becomes two.
        let existing = self.root.window(focused)?.clone();
        let new_id = self.next_id();
        let new_window = Window {
            id: new_id,
            show_mode_line: true,
            ..existing
        };
        let before = self.checkpoint();
        if self
            .root
            .split_window(focused, orientation, new_window, division)
        {
            self.remember(before);
            Some(new_id)
        } else {
            None
        }
    }

    /// Opens a window of exactly HEIGHT rows across the bottom of the whole
    /// frame, showing BUFFER, and returns its id. Focus does not move: a strip
    /// is shown while something else is typed into, as the completions under
    /// a prompt are.
    pub fn open_bottom(&mut self, buffer: &str, height: usize) -> WindowId {
        let id = self.next_id();
        let window = Window {
            // No status line: HEIGHT rows of what the caller wants shown.
            show_mode_line: false,
            ..Window::new(id, buffer)
        };
        let existing = std::mem::replace(&mut self.root, LayoutNode::Leaf(window.clone()));
        self.root = LayoutNode::Split {
            orientation: Orientation::Horizontal,
            division: Division::SecondFixed(height),
            left: Box::new(existing),
            right: Box::new(LayoutNode::Leaf(window)),
        };
        id
    }

    /// Closes every tiled window but the focused one and the minibuffer's,
    /// which stays at the bottom; false, changing nothing, when focus is not
    /// on a tiled window, or is in the minibuffer, which cannot fill the
    /// frame.
    pub fn delete_others(&mut self) -> bool {
        if self.is_prompt(self.focused) {
            return false;
        }
        let prompts: Vec<Window> = self
            .root
            .window_ids()
            .into_iter()
            .filter_map(|id| self.root.window(id).filter(|w| w.is_prompt()).cloned())
            .collect();
        let before = (self.count() > 1).then(|| self.checkpoint()).flatten();
        if !self.root.keep_only(self.focused) {
            return false;
        }
        self.remember(before);
        for prompt in prompts {
            let lines = prompt.prompt.as_ref().map_or(1, |p| p.lines);
            let existing = std::mem::replace(&mut self.root, LayoutNode::Leaf(prompt.clone()));
            self.root = LayoutNode::Split {
                orientation: Orientation::Horizontal,
                division: Division::SecondFixed(lines),
                left: Box::new(existing),
                right: Box::new(LayoutNode::Leaf(prompt)),
            };
        }
        true
    }

    /// Removes window ID, and says what focus must now do. Focus moves only
    /// when ID had it: closing a strip must not change the current buffer
    /// under whatever opened the strip.
    /// The minibuffer's window is refused, as is the last window that is not
    /// it: Emacs' "Attempt to delete minibuffer or sole ordinary window". A
    /// prompt goes with its buffer, by [`Self::remove_prompts_showing`].
    pub fn remove(&mut self, id: WindowId) -> WindowRemoved {
        if self.is_prompt(id) || self.ordinary_ids() == [id] {
            return WindowRemoved::No;
        }
        let before = self.checkpoint();
        if !self.root.remove_window(id) {
            return WindowRemoved::No;
        }
        self.remember(before);
        match (self.focused == id)
            .then(|| self.root.window_ids().first().copied())
            .flatten()
        {
            // Focus names a window that is gone, so it moves now; making the
            // survivor's buffer current is the caller's.
            Some(survivor) => {
                self.focused = survivor;
                WindowRemoved::Refocus(survivor)
            }
            None => WindowRemoved::Yes,
        }
    }

    /// Moves focus COUNT windows on, round [`Windows::all_ids`] and backwards
    /// for a negative COUNT, and returns where it landed, for the caller to
    /// make its buffer current.
    pub fn focus_other(&mut self, count: isize) -> Option<WindowId> {
        let ids = self.all_ids();
        if ids.len() < 2 {
            return None;
        }
        // Every removal moves focus, so it is always in the list: starting
        // from the beginning is only a recovery.
        let here = ids.iter().position(|id| *id == self.focused).unwrap_or(0) as isize;
        // `rem_euclid` rather than `%`, so a negative count wraps round to the
        // end instead of producing a negative index.
        let there = (here + count).rem_euclid(ids.len() as isize) as usize;
        let landed = ids[there];
        self.focused = landed;
        Some(landed)
    }

    /// Returns every window: the tiled ones in layout order, then the floats,
    /// oldest first. The floats are in it so that focus can get back to one it
    /// has left; [`Windows::count`] counts only the tiled windows, which are
    /// what divide the frame.
    pub fn all_ids(&self) -> Vec<WindowId> {
        let mut ids = self.root.window_ids();
        ids.extend(self.floating.iter().map(|float| float.window.id));
        ids
    }

    /// Points the focused window at NAME; making it current is the caller's.
    pub fn show_in_focused(&mut self, name: &str) {
        if let Some(window) = self.root.window_mut(self.focused) {
            window.show(name);
        }
    }

    /// Moves the focused window's view by AMOUNT screenfuls, two lines
    /// overlapping, and says where point must go if the view has left it: the
    /// view moves and point follows, as with `C-v` in Emacs.
    ///
    /// Counted in the lines LINES draws: a narrowed buffer scrolls within the
    /// part it is narrowed to.
    pub fn scroll_focused(
        &mut self,
        amount: isize,
        lines: &Visibility,
        point_line: usize,
    ) -> Scrolled {
        let Some(win) = self.root.window_mut(self.focused) else {
            return Scrolled::No;
        };
        let shown = Shown::new(lines, win);
        let (line_count, point_line) = (shown.count, shown.rank(point_line));
        // A window never drawn has no height yet: one row keeps the arithmetic
        // sane.
        let height = win.text_height.max(1);
        // The floor is for a window of one or two rows, which the overlap
        // would otherwise fill.
        let step = height.saturating_sub(NEXT_SCREEN_CONTEXT_LINES).max(1) as isize;
        // Far enough that the last line sits on the bottom row, and no
        // further: past that is a screen of nothing.
        let furthest = line_count.saturating_sub(height) as isize;
        let target = (shown.top as isize + amount * step).clamp(0, furthest);
        if target == shown.top as isize {
            return Scrolled::No;
        }
        win.scroll_y = shown.line_at(target as usize);
        let top = target as usize;
        let bottom = top + height - 1;
        // Point moves only if it fell outside; inside, it keeps its line.
        let last_line = line_count.saturating_sub(1);
        let drag_point_to = if point_line < top {
            Some(top)
        } else if point_line > bottom {
            Some(bottom.min(last_line))
        } else {
            None
        };
        Scrolled::Yes {
            drag_point_to: drag_point_to.map(|rank| shown.line_at(rank)),
        }
    }

    /// Scrolls the focused window so that point's line sits WHERE_TO of the
    /// way down it: 0.0 the top row, 0.5 the middle, 1.0 the bottom. Point
    /// does not move; the text does. Returns false when nothing changed.
    pub fn recenter_focused(
        &mut self,
        where_to: f64,
        lines: &Visibility,
        point_line: usize,
    ) -> bool {
        let Some(win) = self.root.window_mut(self.focused) else {
            return false;
        };
        let shown = Shown::new(lines, win);
        let (line_count, point_line) = (shown.count, shown.rank(point_line));
        let height = win.text_height.max(1);
        let above = ((height - 1) as f64 * where_to.clamp(0.0, 1.0)).round() as usize;
        // Clamped at the top only: near the end of a file, `C-l` still
        // centres.
        let target = point_line
            .saturating_sub(above)
            .min(line_count.saturating_sub(1));
        if target == shown.top {
            return false;
        }
        win.scroll_y = shown.line_at(target);
        true
    }

    /// Scrolls WINDOW by LINES, towards the end when positive, without moving
    /// focus. In the focused window point follows the view, as in
    /// [`Windows::scroll_focused`]; in another it stays, since point is the
    /// buffer's and another window may be showing the buffer.
    pub fn scroll_by(
        &mut self,
        window: WindowId,
        lines: isize,
        shown_lines: &Visibility,
        point_line: usize,
    ) -> Scrolled {
        let focused = self.focused == window;
        let Some(win) = self.root.window_mut(window) else {
            return Scrolled::No;
        };
        let shown = Shown::new(shown_lines, win);
        let (line_count, point_line) = (shown.count, shown.rank(point_line));
        let height = win.text_height.max(1);
        // The last line may reach the top row: further than `scroll_focused`
        // goes, since a wheel looks at the end of a file where a screenful key
        // reads through it.
        let furthest = line_count.saturating_sub(1) as isize;
        let target = (shown.top as isize + lines).clamp(0, furthest);
        if target == shown.top as isize {
            return Scrolled::No;
        }
        win.scroll_y = shown.line_at(target as usize);
        if !focused {
            return Scrolled::Yes {
                drag_point_to: None,
            };
        }
        let top = target as usize;
        let bottom = top + height - 1;
        let last_line = line_count.saturating_sub(1);
        let drag_point_to = if point_line < top {
            Some(top)
        } else if point_line > bottom {
            Some(bottom.min(last_line))
        } else {
            None
        };
        Scrolled::Yes {
            drag_point_to: drag_point_to.map(|rank| shown.line_at(rank)),
        }
    }

    /// Moves the boundary of the split at PATH by DELTA cells, and returns
    /// false when it could not move.
    pub fn resize_split(&mut self, path: &[Side], delta: isize) -> bool {
        let rect = self.bounds();
        self.root.resize_split(path, rect, delta)
    }

    /// Makes window ID DELTA rows taller, or DELTA columns wider when
    /// ORIENTATION is `Vertical`, smaller for a negative DELTA, and returns
    /// false when it could not change. The space comes from the other side of
    /// the nearest split that divides that way, and only as far as a drag
    /// goes: `LayoutNode::resize_split` keeps the floors. The minibuffer's
    /// split is passed over, since its height is its prompt's.
    pub fn resize_window(&mut self, id: WindowId, orientation: Orientation, delta: isize) -> bool {
        if delta == 0 || self.is_prompt(id) {
            return false;
        }
        let Some(path) = self.root.path_to_window(id) else {
            return false;
        };
        let prompts: Vec<SplitPath> = self
            .root
            .window_ids()
            .into_iter()
            .filter(|other| self.is_prompt(*other))
            .filter_map(|prompt| self.root.path_to_window(prompt))
            .collect();
        let Some(cut) = (0..path.len()).rev().find(|&cut| {
            let mut sibling = path[..cut].to_vec();
            sibling.push(match path[cut] {
                Side::First => Side::Second,
                Side::Second => Side::First,
            });
            self.root.orientation_at(&path[..cut]) == Some(orientation)
                && !prompts.contains(&sibling)
        }) else {
            return false;
        };
        // A positive delta moves the boundary towards the second child, which
        // grows the window only when it is in the first.
        let delta = match path[cut] {
            Side::First => delta,
            Side::Second => -delta,
        };
        let before = self.checkpoint();
        let changed = self.resize_split(&path[..cut], delta);
        if changed {
            self.remember(before);
        }
        changed
    }

    /// Gives every window along a split by a share as much of it as each of
    /// the others, and returns whether anything changed. A split by a size --
    /// a strip, the minibuffer, a window split to ROWS or COLUMNS -- keeps it.
    pub fn balance(&mut self) -> bool {
        let before = self.checkpoint();
        let changed = balance(&mut self.root);
        if changed {
            self.remember(before);
        }
        changed
    }

    /// Returns the window `scroll-other-window` scrolls: the next tiled one
    /// after the focused, round the end, the minibuffer's passed over. None
    /// when there is no other.
    pub fn other_for_scrolling(&self) -> Option<WindowId> {
        let ids = self.root.window_ids();
        // From a float, which is not in the tree, the first tiled window.
        let start = ids
            .iter()
            .position(|id| *id == self.focused)
            .map_or(0, |here| here + 1);
        ids.iter()
            .cycle()
            .skip(start)
            .take(ids.len())
            .copied()
            .find(|id| *id != self.focused && !self.is_prompt(*id))
    }

    /// Returns how many rows a screen of window ID is: its height less the
    /// lines kept in sight, as [`Windows::scroll_focused`] counts it.
    pub fn screenful(&self, id: WindowId) -> usize {
        self.root.window(id).map_or(1, |win| {
            win.text_height
                .max(1)
                .saturating_sub(NEXT_SCREEN_CONTEXT_LINES)
                .max(1)
        })
    }

    /// Opens the minibuffer's window: LINES rows across the bottom of the
    /// frame, showing BUFFER, with PROMPT drawn in front of the answer, and
    /// returns its id. Focus does not move here; the caller gives it the
    /// focus once its buffer exists. RETURN_TO has the focus back when it
    /// closes.
    pub fn open_prompt(
        &mut self,
        buffer: &str,
        lines: usize,
        prompt: &str,
        return_to: WindowId,
    ) -> WindowId {
        let lines = lines.max(1);
        let id = self.open_bottom(buffer, lines);
        if let Some(window) = self.root.window_mut(id) {
            window.prompt = Some(Prompt {
                text: prompt.to_string(),
                return_to,
                lines,
            });
        }
        id
    }

    /// Removes every minibuffer window showing BUFFER, and returns the window
    /// the first of them was opened from, for the caller to give the focus
    /// back to. Not through [`Self::remove`], which refuses a prompt: this is
    /// the prompt closing with its buffer.
    pub fn remove_prompts_showing(&mut self, buffer: &str) -> Option<WindowId> {
        let mut return_to = None;
        let ids: Vec<WindowId> = self
            .root
            .window_ids()
            .into_iter()
            .filter(|id| {
                self.root
                    .window(*id)
                    .is_some_and(|w| w.is_prompt() && w.buffer_name == buffer)
            })
            .collect();
        for id in ids {
            if let Some(prompt) = self.root.window(id).and_then(|w| w.prompt.clone()) {
                return_to.get_or_insert(prompt.return_to);
            }
            self.root.remove_window(id);
        }
        // Focus never names a window that is gone, even for the moment
        // before the caller moves it.
        if self.buffer_of(self.focused).is_none() {
            match return_to.filter(|id| self.buffer_of(*id).is_some()) {
                Some(id) => self.focused = id,
                None => {
                    if let Some(first) = self.root.window_ids().first() {
                        self.focused = *first;
                    }
                }
            }
        }
        return_to
    }
}
