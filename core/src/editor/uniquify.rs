//! Directory-qualified names for buffers that visit like-named files.
//!
//! Design: `doc/architettura-editor.typ, <nomi-omonimi>`.
use super::{EditorState, Env, file_io::Handle};
use crate::{ELispExp, buffer::BufferTrait};
use std::path::Path;
use std::sync::Arc;

/// The Lisp setting that selects the naming style for visiting buffers.
pub(super) const BUFFER_NAME_STYLE: &str = "uniquify-buffer-name-style";

/// Only rename a buffer still bearing its last automatically assigned name.
const AUTO_NAME: &str = "uniquify:auto-name";

#[derive(Clone, Copy)]
enum Style {
    Forward,
    Angle,
}

fn style<B: BufferTrait>(env: &Env<EditorState<B>>) -> Option<Style> {
    match env.get_variable(BUFFER_NAME_STYLE)? {
        ELispExp::Symbol(name) if name.as_str() == "forward" => Some(Style::Forward),
        ELispExp::Symbol(name) if name.as_str() == "post-forward-angle-brackets" => {
            Some(Style::Angle)
        }
        _ => None,
    }
}

/// Parent first. Keep remote host components, without consulting the disk.
fn parents(path: &str) -> Vec<String> {
    Path::new(path)
        .parent()
        .into_iter()
        .flat_map(Path::components)
        .rev()
        .map(|component| component.as_os_str().to_string_lossy().into_owned())
        .collect()
}

impl<B: BufferTrait> EditorState<B> {
    /// Called only once the read or write succeeded, also for background I/O.
    pub(crate) fn name_file_buffers(
        &self,
        handle: &Handle<B>,
        path: &str,
        previous: Option<&str>,
        env: &Arc<Env<Self>>,
    ) {
        let Some(format) = style(env) else { return };
        let Some(name) = self.file_handle_visiting(handle, path) else {
            return;
        };
        self.with_buffer_mut(&name, |buf| buf.put_data(AUTO_NAME, name.clone()));
        self.qualify_names(path, format, env);
        if let Some(old) = previous
            && Path::new(old).file_name() != Path::new(path).file_name()
        {
            self.qualify_names(old, format, env);
        }
    }

    /// An explicit rename takes this buffer out of the automatic group.
    pub(crate) fn named_by_user(&self, name: &str, env: &Arc<Env<Self>>) {
        if let Some(Some(path)) = self.with_buffer_mut(name, |buf| {
            buf.forget_data(AUTO_NAME);
            buf.file_path.clone()
        }) {
            self.shorten_file_names(&path, env);
        }
    }

    pub(crate) fn shorten_file_names(&self, path: &str, env: &Arc<Env<Self>>) {
        if let Some(format) = style(env) {
            self.qualify_names(path, format, env);
        }
    }

    fn qualify_names(&self, path: &str, style: Style, env: &Arc<Env<Self>>) {
        let Some(base) = Path::new(path).file_name() else {
            return;
        };
        let group: Vec<_> = self
            .buffer_names()
            .into_iter()
            .filter_map(|name| {
                let path = self.with_buffer(&name, |buf| {
                    let file = buf.file_path.as_ref()?;
                    (buf.data::<String>(AUTO_NAME) == Some(&name)
                        && Path::new(file).file_name() == Some(base))
                    .then(|| file.clone())
                })??;
                Some((name, parents(&path), path))
            })
            .collect();
        let base = base.to_string_lossy();
        for (old, parts, file) in &group {
            // The common prefix of reversed components is the shared suffix.
            let shared = group
                .iter()
                .filter(|(other, _, _)| other != old)
                .map(|(_, other, _)| parts.iter().zip(other).take_while(|(a, b)| a == b).count())
                .max();
            let wanted = match shared {
                None => base.to_string(),
                Some(n) => {
                    let dir = parts
                        .iter()
                        .take(n + 1)
                        .rev()
                        .map(|s| s.trim_end_matches(std::path::is_separator))
                        .collect::<Vec<_>>()
                        .join("/");
                    match style {
                        Style::Forward => format!("{dir}/{base}"),
                        Style::Angle => {
                            format!("{base}<{}>", if dir.is_empty() { "/" } else { &dir })
                        }
                    }
                }
            };
            // A manual name may already own the spelling. Do not steal it.
            let mut name = wanted.clone();
            for index in 2.. {
                if &name == old || !self.has_buffer(&name) {
                    break;
                }
                name = format!("{wanted}<{index}>");
            }
            if &name == old {
                continue;
            }
            // A rename hook can close or rename another member of the group.
            let live = self.with_buffer(old, |buf| {
                buf.file_path.as_ref() == Some(file) && buf.data::<String>(AUTO_NAME) == Some(old)
            });
            if live == Some(true) && self.rename_buffer_running_hook(old, &name, env) {
                self.with_buffer_mut(&name, |buf| buf.put_data(AUTO_NAME, name.clone()));
            }
        }
    }
}
