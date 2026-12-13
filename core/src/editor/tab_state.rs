//! Portable state for all tabs. Unvisited files are represented by deferred
//! views. The caller decides which files to open and in what order.
//! Design: `doc/architettura-editor.typ, <le-tab>`.
use super::configuration::{Capture, Layout, PENDING, Pending, decode, list};
use super::file_io::visiting;
use super::*;
use crate::buffer::BufferRole;
use crate::paths;
use risp::LispExp as E;
use std::collections::HashSet;

const INVALID: &str = "Invalid tab state";
const FILE: &str = "\0file:";
static NEXT_VIEW: AtomicU64 = AtomicU64::new(1);

struct Page<B: BufferTrait> {
    name: String,
    selected: bool,
    data: Vec<(String, ELispExp<B>)>,
    layout: Layout,
}

/// Validate all tab names, data, paths, trees and focus before applying
/// any changes. Paths are tagged only inside the detached tree.
fn parse<B: BufferTrait>(data: &ELispExp<B>) -> Option<Vec<Page<B>>> {
    let mut names = HashSet::new();
    let mut selected = 0;
    let mut pages = Vec::new();
    for row in list(data)? {
        let fields = list(&row)?;
        let [E::String(name), active, metadata, tree] = fields.as_slice() else {
            return None;
        };
        if name.is_empty()
            || !names.insert(name.clone())
            || (active.is_truthy() && *active != E::t())
        {
            return None;
        }
        selected += usize::from(active.is_truthy());
        let mut data = Vec::new();
        for entry in list(metadata)? {
            let E::Cons(pair) = entry else { return None };
            let E::String(key) = &pair.car else {
                return None;
            };
            data.push((key.to_string(), pair.cdr.clone()));
        }
        let layout = decode(tree, &mut |kind, key| match kind {
            "file" if paths::absolute_file_name(key) => Some(format!("{FILE}{key}")),
            "buffer" if !key.is_empty() && !key.contains('\0') => Some(key.to_string()),
            _ => None,
        })?;
        pages.push(Page {
            name: name.to_string(),
            selected: active.is_truthy(),
            data,
            layout,
        });
    }
    (selected == 1).then_some(pages)
}

impl<B: BufferTrait> EditorState<B> {
    pub(crate) fn valid_tab_state(&self, state: &ELispExp<B>) -> bool {
        parse(state).is_some()
    }

    pub(crate) fn tab_state(&self) -> Result<ELispExp<B>, String> {
        let mut pages = Vec::new();
        for id in self.tab_ids(false) {
            let (label, data) = self.tabs(|tabs| (tabs.name(id), tabs.data(id)));
            let entries = data
                .into_iter()
                .filter(|(_, v)| risp::write_readable(v).is_ok())
                .map(|(key, value)| E::cons(E::string(key), value))
                .collect();
            let tree = self.capture(id, Capture::Writable).ok_or(INVALID)?;
            pages.push(E::proper_list(vec![
                E::string(label.ok_or(INVALID)?),
                E::boolean(id == self.selected_tab()),
                E::proper_list(entries),
                tree,
            ]));
        }
        Ok(E::proper_list(pages))
    }

    fn pending_view(&self, pending: Pending, label: &str) -> String {
        let name = loop {
            let n = NEXT_VIEW.fetch_add(1, Ordering::Relaxed);
            let name = format!("*{label} {n}*");
            if !self.has_buffer(&name) {
                break name;
            }
        };
        let text = format!("{}\n\nWaiting for this file.\n", pending.path);
        let mut b = Buffer::from_text(&name, &text).with_role(BufferRole::View);
        b.set_read_only(true);
        b.put_data(PENDING, pending);
        self.buffers_mut(|buffers| buffers.insert(&name, b));
        name
    }

    /// Install a complete state without running callbacks half way through.
    /// Report (path selected visible) per deferred view to the caller.
    pub(crate) fn put_tab_state(
        &self,
        data: &ELispExp<B>,
        label: &str,
        env: &Arc<Env<Self>>,
    ) -> Result<ELispExp<B>, String> {
        if !self.permanent_layout() {
            return Err("Dismiss temporary windows first".into());
        }
        let mut pages = parse(data).ok_or(INVALID)?;
        let mut pending = Vec::new();
        let old = self.pending_views();
        if !self.has_buffer("*scratch*") {
            self.buffers_mut(|buffers| buffers.insert("*scratch*", Buffer::new("*scratch*")));
        }
        for page in &mut pages {
            let focus = page.layout.selected;
            page.layout.root.each_window_mut(&mut |w| {
                let target = std::mem::take(&mut w.buffer_name);
                if let Some(path) = target.strip_prefix(FILE) {
                    if let Some(buffer) = visiting(self, path) {
                        w.buffer_name = buffer;
                        return;
                    }
                    pending.push(E::proper_list(vec![
                        E::string(path.to_string()),
                        E::boolean(page.selected && w.id == focus),
                        E::boolean(page.selected),
                    ]));
                    w.buffer_name = self.pending_view(
                        Pending {
                            path: path.to_string(),
                            point: w.followed.unwrap_or(0),
                            x: w.scroll_x,
                            y: w.scroll_y,
                        },
                        label,
                    );
                    w.scroll_x = 0;
                    w.scroll_y = 0;
                    w.followed = None;
                } else if self.with_buffer(&target, |b| {
                    b.file_path.is_none()
                        && !b.role().derives_from(BufferRole::Prompt)
                        && !b.role().derives_from(BufferRole::Completion)
                }) == Some(true)
                {
                    w.buffer_name = target;
                } else {
                    w.buffer_name = "*scratch*".into();
                }
            });
        }
        let ids = self.tabs_mut(|tabs| {
            tabs.restart(pages[0].name.clone());
            let mut selected = tabs.selected();
            for (index, page) in pages.iter().enumerate() {
                let id = if index == 0 {
                    tabs.selected()
                } else {
                    tabs.add(Some(&page.name)).expect("validated tab")
                };
                tabs.move_to(id, index);
                if page.selected {
                    selected = id;
                }
                for (key, value) in &page.data {
                    if !tabs.transient.contains(key) {
                        tabs.put(id, key, Some(value.clone()));
                    }
                }
            }
            tabs.select(selected);
            tabs.ids()
        });
        let points = self.windows_mut_with_buffers(|windows, buffers| {
            let points = windows.take_points(true);
            for (page, id) in pages.iter_mut().zip(ids) {
                page.layout.install(windows, buffers, id, page.selected);
            }
            points
        });
        self.forget_window_points(points);
        self.follow_focus(self.get_focused_window_id());
        for (name, _) in old {
            self.close_buffer_unasked(&name, env);
        }
        Ok(E::proper_list(pending))
    }

    fn pending_views(&self) -> Vec<(String, Pending)> {
        self.buffer_names()
            .into_iter()
            .filter_map(|name| {
                let pending = self.with_buffer(&name, |b| {
                    if b.is_modified || !b.read_only() || b.file_path.is_some() {
                        None
                    } else {
                        b.data::<Pending>(PENDING).cloned()
                    }
                })??;
                Some((name, pending))
            })
            .collect()
    }

    /// Only replace views still displaying the exact pending buffer. Never
    /// select a window to fill it, even in a hidden tab.
    pub(crate) fn resolve_file_views(&self, path: &str, name: &str, env: &Arc<Env<Self>>) {
        if visiting(self, path).as_deref() != Some(name) {
            return;
        }
        for (placeholder, view) in self.pending_views() {
            if view.path != path {
                continue;
            }
            let mut current = false;
            let old = self.windows_mut_with_buffers(|windows, buffers| {
                let mut old = Vec::new();
                let focus = windows.focused();
                windows.each_tiled_window_mut(&mut |w| {
                    if w.buffer_name != placeholder {
                        return;
                    }
                    if let Some(handle) = buffers.handle(name) {
                        let mut buf = handle
                            .write()
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        if let Some(marker) = w.point.take() {
                            old.push((placeholder.clone(), marker));
                        }
                        let at = view.point.min(buf.text.len());
                        w.show(name);
                        w.forget_buffer(&placeholder);
                        w.point = Some(buf.markers.add_kind(at, false));
                        w.followed = Some(at);
                        w.scroll_x = view.x;
                        w.scroll_y = view.y;
                        current |= focus == w.id;
                    }
                });
                old
            });
            self.forget_window_points(old);
            if current {
                self.follow_focus(self.get_focused_window_id());
            }
            self.close_buffer_unasked(&placeholder, env);
        }
    }
}
