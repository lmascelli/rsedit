//! Shared representation for live configurations and writable window states.
//! Design: `doc/architettura-editor.typ, <primitive-finestre>`.
use super::*;
use crate::buffer::BufferRole;
use crate::ui::{LayoutNode, TabId};

const ID: &str = "window-configuration:identity";
static NEXT: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Capture {
    Live,
    Writable,
    Desktop { remote: bool, temporary: bool },
}

/// Pending views have not got their file's text yet.
#[derive(Clone)]
pub(super) struct Pending {
    pub path: String,
    pub point: usize,
    pub x: usize,
    pub y: usize,
}
pub(super) const PENDING: &str = "desktop:pending";

pub(super) struct Layout {
    pub root: LayoutNode,
    pub selected: WindowId,
}

pub(super) fn list<B: BufferTrait>(value: &ELispExp<B>) -> Option<Vec<ELispExp<B>>> {
    let (items, tail) = value.split_list();
    tail.is_nil().then_some(items)
}

fn number<B: BufferTrait>(value: &ELispExp<B>) -> Option<usize> {
    match value {
        ELispExp::Number(n) if *n >= 0. && n.fract() == 0. && *n < (1u64 << 53) as f64 => {
            Some(*n as usize)
        }
        _ => None,
    }
}

/// Decode into a detached tree. No markers, live ids or buffers are allocated
/// until the entire tree (and for a desktop, every tab) has been checked.
pub(super) fn decode<B: BufferTrait>(
    value: &ELispExp<B>,
    resolve: &mut impl FnMut(&str, &str) -> Option<String>,
) -> Option<Layout> {
    fn node<B: BufferTrait>(
        value: &ELispExp<B>,
        depth: usize,
        n: &mut usize,
        focus: &mut Option<WindowId>,
        resolve: &mut impl FnMut(&str, &str) -> Option<String>,
    ) -> Option<LayoutNode> {
        if depth > 64 || *n >= 4096 {
            return None;
        }
        use risp::LispExp::{Number as N, String as S};
        match list(value)?.as_slice() {
            [S(axis), S(mode), amount, left, right] => {
                let orientation = match axis.as_str() {
                    "rows" => Orientation::Horizontal,
                    "cols" => Orientation::Vertical,
                    _ => return None,
                };
                let division = match (mode.as_str(), amount) {
                    ("ratio", N(x)) if *x > 0. && *x < 1. => Division::Ratio(*x as f32),
                    ("first", _) => Division::FirstFixed(number(amount)?),
                    ("second", _) => Division::SecondFixed(number(amount)?),
                    _ => return None,
                };
                Some(LayoutNode::Split {
                    orientation,
                    division,
                    left: Box::new(node(left, depth + 1, n, focus, resolve)?),
                    right: Box::new(node(right, depth + 1, n, focus, resolve)?),
                })
            }
            [S(kind), S(key), point, x, y, selected, history] => {
                let name = resolve(kind, key)?;
                let id = WindowId(*n);
                *n += 1;
                if selected.is_truthy()
                    && (*selected != ELispExp::t() || focus.replace(id).is_some())
                {
                    return None;
                }
                let mut w = Window::new(id, &name);
                w.followed = Some(number(point)?);
                w.scroll_x = number(x)?;
                w.scroll_y = number(y)?;
                for item in list(history)? {
                    let S(key) = item else { return None };
                    if kind.as_str() != "live" || w.history.len() >= 16 {
                        return None;
                    }
                    if let Some(old) = resolve("live", &key) {
                        w.history.push(old);
                    }
                }
                Some(LayoutNode::Leaf(w))
            }
            _ => None,
        }
    }
    let mut focus = None;
    let root = node(value, 0, &mut 0, &mut focus, resolve)?;
    Some(Layout {
        root,
        selected: focus?,
    })
}

fn identity<B: BufferTrait>(buf: &mut Buffer<B>) -> String {
    if let Some(id) = buf.data::<u64>(ID) {
        return id.to_string();
    }
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    buf.put_data(ID, id);
    id.to_string()
}

impl<B: BufferTrait> EditorState<B> {
    pub(crate) fn permanent_layout(&self) -> bool {
        self.windows(|w| {
            w.floating().is_empty()
                && w.root().window_ids().iter().all(|id| {
                    w.root()
                        .window(*id)
                        .is_some_and(|win| !win.is_prompt() && win.show_mode_line)
                })
        })
    }

    pub(crate) fn capture(&self, tab: TabId, mode: Capture) -> Option<ELispExp<B>> {
        let active = tab == self.selected_tab();
        self.windows_mut_with_buffers(|windows, buffers| {
            let (root, focused) = windows.tree(tab)?;
            let focus = if active {
                windows
                    .floating()
                    .first()
                    .map_or(focused, |f| f.previous_focused_window_id)
            } else {
                focused
            };
            let ordinary = |id| {
                root.window(id)
                    .is_some_and(|w| !w.is_prompt() && w.show_mode_line)
            };
            let selected = if ordinary(focus) {
                focus
            } else {
                root.window_ids().into_iter().find(|id| ordinary(*id))?
            };
            encode(
                root,
                buffers,
                mode,
                selected,
                active && windows.floating().is_empty(),
                0,
            )
        })
    }

    pub(crate) fn apply_configuration(&self, value: &ELispExp<B>, live: bool) -> bool {
        if !self.permanent_layout() {
            return false;
        }
        let names = self.buffer_names();
        let mut layout = match decode(value, &mut |kind, key| match (live, kind) {
            (true, "live") => {
                let id = key.parse::<u64>().ok()?;
                names
                    .iter()
                    .find(|name| {
                        self.with_buffer(name, |b| b.data::<u64>(ID) == Some(&id)) == Some(true)
                    })
                    .cloned()
            }
            (false, "file") => crate::primitives::file_io::visiting(self, key),
            (false, "buffer") if self.has_buffer(key) => Some(key.to_owned()),
            _ => None,
        }) {
            Some(layout) => layout,
            None => return false,
        };
        let tab = self.selected_tab();
        let points = self.windows_mut_with_buffers(|windows, buffers| {
            let points = windows.take_points(false);
            layout.install(windows, buffers, tab, true);
            points
        });
        self.forget_window_points(points);
        self.follow_focus(self.get_focused_window_id());
        true
    }
}

fn encode<B: BufferTrait>(
    node: &LayoutNode,
    buffers: &Buffers<B>,
    mode: Capture,
    selected: WindowId,
    active: bool,
    depth: usize,
) -> Option<ELispExp<B>> {
    use ELispExp as E;
    if depth > 64 {
        return None;
    }
    match node {
        LayoutNode::Split {
            orientation,
            division,
            left,
            right,
        } => {
            let a = encode(left, buffers, mode, selected, active, depth + 1);
            let b = encode(right, buffers, mode, selected, active, depth + 1);
            let (a, b) = match (a, b) {
                (Some(a), Some(b)) => (a, b),
                (one, other) => return one.or(other),
            };
            let axis = match orientation {
                Orientation::Horizontal => "rows",
                Orientation::Vertical => "cols",
            };
            let (kind, n) = match division {
                Division::Ratio(x) => ("ratio", *x as f64),
                Division::FirstFixed(x) => ("first", *x as f64),
                Division::SecondFixed(x) => ("second", *x as f64),
            };
            Some(E::proper_list(vec![
                E::string(axis.into()),
                E::string(kind.into()),
                E::number(n),
                a,
                b,
            ]))
        }
        LayoutNode::Leaf(w) => {
            if w.is_prompt() || !w.show_mode_line {
                return None;
            }
            let handle = buffers.handle(&w.buffer_name)?;
            let mut buf = handle
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let chosen = w.id == selected;
            let mut point = if active && chosen {
                buf.text.cursor_pos_1d()
            } else {
                w.point
                    .and_then(|m| buf.markers.get(m))
                    .or(w.followed)
                    .unwrap_or_else(|| buf.text.cursor_pos_1d())
            };
            let (mut x, mut y) = (w.scroll_x, w.scroll_y);
            let (kind, key) = match mode {
                Capture::Live => ("live", identity(&mut buf)),
                Capture::Writable => match &buf.file_path {
                    Some(file) => ("file", file.clone()),
                    None => ("buffer", w.buffer_name.clone()),
                },
                Capture::Desktop { remote, temporary } => {
                    let file = if let Some(view) = buf.data::<Pending>(PENDING) {
                        (point, x, y) = (view.point, view.x, view.y);
                        Some(&view.path)
                    } else {
                        buf.file_path.as_ref()
                    };
                    match file {
                        Some(path) if remote || crate::paths::split_remote(path).is_none() => {
                            ("file", path.clone())
                        }
                        None if temporary
                            && !buf.role().derives_from(BufferRole::Prompt)
                            && !buf.role().derives_from(BufferRole::Completion) =>
                        {
                            ("buffer", w.buffer_name.clone())
                        }
                        _ => ("buffer", "*scratch*".to_string()),
                    }
                }
            };
            drop(buf);
            let mut history = Vec::new();
            if mode == Capture::Live {
                for name in &w.history {
                    if let Some(handle) = buffers.handle(name) {
                        let mut buf = handle
                            .write()
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        history.push(E::string(identity(&mut buf)));
                    }
                }
            }
            Some(E::proper_list(vec![
                E::string(kind.into()),
                E::string(key),
                E::number(point as f64),
                E::number(x as f64),
                E::number(y as f64),
                E::boolean(chosen),
                E::proper_list(history),
            ]))
        }
    }
}

impl Layout {
    pub(super) fn install<B: BufferTrait>(
        &mut self,
        windows: &mut Windows,
        buffers: &Buffers<B>,
        tab: TabId,
        active: bool,
    ) {
        let mut focused = None;
        self.root.each_window_mut(&mut |w| {
            let new = windows.next_id();
            if w.id == self.selected {
                focused = Some(new);
            }
            w.id = new;
            if let Some(handle) = buffers.handle(&w.buffer_name) {
                let mut buf = handle
                    .write()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let at = w.followed.unwrap_or(0).min(buf.text.len());
                w.point = Some(buf.markers.add_kind(at, false));
                w.followed = Some(at);
            }
        });
        windows.install_tree(
            tab,
            self.root.clone(),
            focused.expect("validated focus"),
            active,
        );
    }
}
