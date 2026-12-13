//! Explicit, versioned desktops. Ordinary session writes never touch these files.
//! Design: `doc/architettura-editor.typ, <memoria>`.
use super::configuration::{Capture, Layout, PENDING, Pending, decode, list};
use super::*;
use crate::paths;
use crate::{buffer::BufferRole, primitives::file_io::visiting};
use risp::LispExp as E;
use std::collections::{BTreeSet, HashSet};
use std::path::Path;

const HEADER: &str = "rsedit-desktop 1\n";
const INVALID: &str = "Invalid desktop data";
const FILE: &str = "\0file:";
static NEXT_VIEW: AtomicU64 = AtomicU64::new(1);

struct Page<B: BufferTrait> {
    name: String,
    selected: bool,
    data: Vec<(String, ELispExp<B>)>,
    layout: Layout,
}

fn allowed(path: &str, remote: bool) -> bool {
    remote || paths::split_remote(path).is_none()
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_'))
}

fn valid_file(path: &str) -> bool {
    !path.contains('\0') && (Path::new(path).is_absolute() || paths::split_remote(path).is_some())
}

fn readable<B: BufferTrait>(text: &str) -> Result<ELispExp<B>, String> {
    let mut parser = Parser::for_data(text);
    let value = parser.next::<EditorState<B>>().map_err(|_| INVALID)?;
    match parser.next::<EditorState<B>>() {
        Err(risp::ParserError::VoidExp) => Ok(value),
        _ => Err(INVALID.into()),
    }
}

fn strings<B: BufferTrait>(paths: impl IntoIterator<Item = String>) -> ELispExp<B> {
    E::proper_list(paths.into_iter().map(E::string).collect())
}

/// Validate all tab names, data, paths, trees and focus before asking for
/// confirmation. Paths are tagged only inside the detached tree.
fn parse<B: BufferTrait>(data: &ELispExp<B>) -> Option<(Vec<Page<B>>, Vec<String>)> {
    let parts = list(data)?;
    let [tabs, hidden] = parts.as_slice() else {
        return None;
    };
    let mut names = HashSet::new();
    let mut selected = 0;
    let mut pages = Vec::new();
    for row in list(tabs)? {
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
            if !key.starts_with("winner--") {
                data.push((key.to_string(), pair.cdr.clone()));
            }
        }
        let layout = decode(tree, &mut |kind, key| match kind {
            "file" if valid_file(key) => Some(format!("{FILE}{key}")),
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
    let mut files = Vec::new();
    for item in list(hidden)? {
        let E::String(file) = item else { return None };
        if !valid_file(&file) {
            return None;
        }
        files.push(file.to_string());
    }
    (selected == 1).then_some((pages, files))
}

impl<B: BufferTrait> EditorState<B> {
    fn desktop_dir(&self, create: bool) -> Result<PathBuf, String> {
        let state = self
            .session_directory
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
            .ok_or("No session directory")?;
        let path = state.join("desktops");
        #[cfg(unix)]
        let result = paths::ensure_private_dir(path, create);
        #[cfg(not(unix))]
        let result = paths::ensure_dir(path, create);
        result.map_err(|e| e.to_string())
    }

    pub(crate) fn desktop_names(&self) -> ELispExp<B> {
        let mut names = BTreeSet::new();
        if let Ok(dir) = self.desktop_dir(false)
            && let Ok(files) = std::fs::read_dir(dir)
        {
            for item in files.flatten() {
                if let Ok(name) = item.file_name().into_string()
                    && valid_name(&name)
                    && item.file_type().is_ok_and(|t| t.is_file())
                {
                    names.insert(name);
                }
            }
        }
        strings(names)
    }

    pub(crate) fn desktop_save(&self, name: &str, env: &Env<Self>) -> Result<(), String> {
        if !valid_name(name) {
            return Err("Use letters, numbers, - or _ in desktop names".into());
        }
        let remote = env.flag("desktop-include-remote", true);
        let temporary = env.flag("desktop-include-temporary", false);
        let mut pages = Vec::new();
        for id in self.tab_ids(false) {
            let (label, data) = self.tabs(|tabs| (tabs.name(id), tabs.data(id)));
            let entries = data
                .into_iter()
                .filter(|(k, v)| !k.starts_with("winner--") && risp::write_readable(v).is_ok())
                .map(|(key, value)| E::cons(E::string(key), value))
                .collect();
            let tree = self
                .capture(id, Capture::Desktop { remote, temporary })
                .ok_or(INVALID)?;
            pages.push(E::proper_list(vec![
                E::string(label.ok_or(INVALID)?),
                E::boolean(id == self.selected_tab()),
                E::proper_list(entries),
                tree,
            ]));
        }
        let mut files = BTreeSet::new();
        for buffer in self.buffer_names() {
            if let Some(Some(file)) = self.with_buffer(&buffer, |b| b.file_path.clone())
                && allowed(&file, remote)
            {
                files.insert(file);
            }
        }
        // A save during deferred loading must not lose the rest of the queue.
        for key in ["desktop--queue", "desktop--later", "desktop--failed"] {
            if let Some(queue) = env.get_variable(key) {
                for item in queue.iter() {
                    if let E::String(path) = item
                        && allowed(&path, remote)
                    {
                        files.insert(path.to_string());
                    }
                }
            }
        }
        let data = E::proper_list(vec![E::proper_list(pages), strings(files)]);
        let body = risp::write_readable(&data).map_err(|_| INVALID)?;
        parse(&readable::<B>(&body)?).ok_or(INVALID)?;
        let path = self.desktop_dir(true)?.join(name);
        if path.is_symlink() {
            return Err("Refusing a desktop symlink".into());
        }
        session::write_session_file(&path, &format!("{HEADER}{body}\n")).map_err(|e| e.to_string())
    }

    /// Convert only the fields M3 actually saved. Import never overwrites a desktop.
    fn legacy_desktop(&self) -> Result<ELispExp<B>, String> {
        let text = self
            .kept_values(|k| k.get(super::tabs::TABS_VALUE))
            .ok_or("No saved M3 tabs")?;
        let mut rows = Vec::new();
        for old in list(&readable::<B>(&text)?).ok_or(INVALID)? {
            let mut fields = list(&old).ok_or(INVALID)?;
            if fields.len() != 3 {
                return Err(INVALID.into());
            }
            fields.push(E::proper_list(vec![
                E::string("buffer".into()),
                E::string("*scratch*".into()),
                E::number(0.),
                E::number(0.),
                E::number(0.),
                E::t(),
                E::nil(),
            ]));
            rows.push(E::proper_list(fields));
        }
        Ok(E::proper_list(vec![E::proper_list(rows), E::nil()]))
    }

    pub(crate) fn desktop_read(&self, name: Option<&str>) -> Result<ELispExp<B>, String> {
        let data = if let Some(name) = name {
            if !valid_name(name) {
                return Err("Invalid desktop name".into());
            }
            let path = self.desktop_dir(true)?.join(name);
            if path.is_symlink() {
                return Err("Refusing a desktop symlink".into());
            }
            let text = match std::fs::read_to_string(path) {
                Ok(text) => text,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(E::nil()),
                Err(e) => return Err(e.to_string()),
            };
            readable(
                text.strip_prefix(HEADER)
                    .ok_or("Unsupported desktop version")?,
            )?
        } else {
            self.legacy_desktop()?
        };
        parse(&data).ok_or(INVALID)?;
        Ok(data)
    }

    pub(crate) fn desktop_busy(&self) -> bool {
        self.tabs(|tabs| {
            tabs.count() != 1
                || tabs.name(tabs.selected()).as_deref() != Some("1")
                || !tabs.data(tabs.selected()).is_empty()
        }) || self.window_count() != 1
            || self.get_current_buffer_name() != "*scratch*"
            || self.with_current_buffer(|b| {
                b.is_modified || b.text.len() != 0 || b.file_path.is_some()
            })
    }

    fn desktop_placeholder(&self, pending: Pending) -> String {
        let name = loop {
            let n = NEXT_VIEW.fetch_add(1, Ordering::Relaxed);
            let name = format!("*Desktop {n}*");
            if !self.has_buffer(&name) {
                break name;
            }
        };
        let text = format!(
            "{}\n\nWaiting for this file. If unavailable, use M-x desktop-retry.\n",
            pending.path
        );
        let mut b = Buffer::from_text(&name, &text).with_role(BufferRole::View);
        b.set_read_only(true);
        b.put_data(PENDING, pending);
        self.buffers_mut(|buffers| buffers.insert(&name, b));
        name
    }

    pub(crate) fn desktop_apply(
        &self,
        data: &ELispExp<B>,
        env: &Arc<Env<Self>>,
    ) -> Result<ELispExp<B>, String> {
        if !self.permanent_layout() {
            return Err("Dismiss temporary windows first".into());
        }
        let (mut pages, files) = parse(data).ok_or(INVALID)?;
        let remote = env.flag("desktop-include-remote", true);
        let temporary = env.flag("desktop-include-temporary", false);
        let mut seen = HashSet::new();
        let (mut now, mut later) = (Vec::new(), Vec::new());
        let mut active_path = None;
        let old = self.desktop_placeholders();
        if !self.has_buffer("*scratch*") {
            self.buffers_mut(|buffers| buffers.insert("*scratch*", Buffer::new("*scratch*")));
        }
        for active in [true, false] {
            for page in pages.iter_mut().filter(|page| page.selected == active) {
                let focus = page.layout.selected;
                page.layout.root.each_window_mut(&mut |w| {
                    let target = std::mem::take(&mut w.buffer_name);
                    w.buffer_name = "*scratch*".into();
                    if let Some(path) = target.strip_prefix(FILE) {
                        if !allowed(path, remote) {
                            return;
                        }
                        if let Some(buffer) = visiting(self, path) {
                            w.buffer_name = buffer;
                            return;
                        }
                        if active && w.id == focus {
                            active_path = Some(path.to_string());
                        }
                        if seen.insert(path.to_string()) {
                            if active {
                                now.push(path.to_string());
                            } else {
                                later.push(path.to_string());
                            }
                        }
                        w.buffer_name = self.desktop_placeholder(Pending {
                            path: path.to_string(),
                            point: w.followed.unwrap_or(0),
                            x: w.scroll_x,
                            y: w.scroll_y,
                        });
                        w.scroll_x = 0;
                        w.scroll_y = 0;
                        w.followed = None;
                    } else if temporary
                        && self.with_buffer(&target, |b| {
                            b.file_path.is_none()
                                && !b.role().derives_from(BufferRole::Prompt)
                                && !b.role().derives_from(BufferRole::Completion)
                        }) == Some(true)
                    {
                        w.buffer_name = target;
                    }
                });
            }
        }
        if let Some(path) = active_path
            && let Some(index) = now.iter().position(|p| p == &path)
        {
            now.swap(0, index);
        }
        for file in files {
            if allowed(&file, remote)
                && seen.insert(file.clone())
                && visiting(self, &file).is_none()
            {
                later.push(file);
            }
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
                    tabs.put(id, key, Some(value.clone()));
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
        Ok(E::proper_list(vec![strings(now), strings(later)]))
    }

    fn desktop_placeholders(&self) -> Vec<(String, Pending)> {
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
    pub(crate) fn desktop_resolve(&self, path: &str, name: &str, env: &Arc<Env<Self>>) {
        if visiting(self, path).as_deref() != Some(name) {
            return;
        }
        for (placeholder, view) in self.desktop_placeholders() {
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
