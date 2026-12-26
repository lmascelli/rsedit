//! Fresh entry metadata. Do not follow the final link or round-trip a
//! lossy display name into an operation on a different file.
#[cfg(unix)]
use super::owners::{Names, Owner};
use super::{Host, local, read_list, status};
use crate::buffer::io_status::is_missing;
use crate::wire::{FileKind, Status};
use std::io;
use std::path::Path;

pub(crate) struct Attributes {
    pub status: Status,
    pub target: Option<String>,
    #[cfg(windows)]
    pub windows_read_only: Option<bool>,
    #[cfg(unix)]
    pub owner: Option<Owner>,
    pub id: Option<String>,
    pub version: Option<String>,
}

impl Attributes {
    fn basic(status: Status) -> Self {
        Self {
            status,
            target: None,
            #[cfg(windows)]
            windows_read_only: None,
            #[cfg(unix)]
            owner: None,
            id: None,
            version: None,
        }
    }

    /// Returns those of the entry PATH of this machine, whose owner is named
    /// from NAMES.
    fn local(path: &Path, #[cfg(unix)] names: &mut Names) -> io::Result<Self> {
        let meta = path.symlink_metadata()?;
        let mut attrs = Self::basic(local::status_of(&meta));
        if attrs.status.kind == FileKind::Link {
            attrs.target = path.read_link()?.into_os_string().into_string().ok();
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            attrs.owner = Some(names.owner(&meta));
            // Device and inode can exceed Lisp's exact integer range.
            let id = format!("{}:{}", meta.dev(), meta.ino());
            attrs.version = Some(format!(
                "{id}:{}:{}:{}:{}:{}",
                meta.ctime(),
                meta.ctime_nsec(),
                meta.mtime(),
                meta.mtime_nsec(),
                meta.len()
            ));
            attrs.id = Some(id);
        }
        #[cfg(windows)]
        {
            attrs.windows_read_only = Some(meta.permissions().readonly());
            // A restricted entry or a volume without file IDs can still
            // be listed. Wdired protects rows without a verified identity.
            if let Ok((id, version)) = super::windows_files::identity(path) {
                attrs.id = Some(id);
                attrs.version = Some(version);
            }
        }
        Ok(attrs)
    }
}

impl Host {
    pub(crate) fn attributes(&self, path: &str) -> io::Result<Attributes> {
        match self {
            Host::Local => Attributes::local(
                Path::new(path),
                #[cfg(unix)]
                &mut Names::default(),
            ),
            Host::Remote(connection) => {
                // Stat follows links. For a named entry ask for its parent's
                // list, which also includes dangling links. Roots have no parent.
                let windows = crate::paths::is_windows(path);
                if let Some(i) = path.rfind(|c| c == '/' || (windows && c == '\\'))
                    && i + 1 < path.len()
                {
                    let name = &path[i + 1..];
                    return read_list(connection, &path[..=i], true)?
                        .into_iter()
                        .find(|(entry, _)| entry == name)
                        .map(|(_, s)| Attributes::basic(s))
                        .ok_or(io::ErrorKind::NotFound.into());
                }
                status(connection, path)?
                    .map(Attributes::basic)
                    .ok_or(io::ErrorKind::NotFound.into())
            }
        }
    }

    /// Returns the entries of DIRECTORY, sorted by name. One gone before it
    /// could be asked about is left out, as in `local::list`.
    pub(crate) fn entries_with_attributes(
        &self,
        directory: &str,
    ) -> io::Result<Vec<(String, Attributes)>> {
        match self {
            Host::Remote(connection) => Ok(read_list(connection, directory, true)?
                .into_iter()
                .map(|(name, s)| (name, Attributes::basic(s)))
                .collect()),
            Host::Local => {
                let mut entries = Vec::new();
                #[cfg(unix)]
                let mut names = Names::default();
                for entry in std::fs::read_dir(directory)? {
                    let entry = entry?;
                    let name = entry.file_name().into_string().map_err(|_| {
                        io::Error::new(
                            io::ErrorKind::InvalidData,
                            "directory contains a non-UTF-8 name",
                        )
                    })?;
                    match Attributes::local(
                        &entry.path(),
                        #[cfg(unix)]
                        &mut names,
                    ) {
                        Ok(attributes) => entries.push((name, attributes)),
                        Err(why) if is_missing(&why) => {}
                        Err(why) => return Err(why),
                    }
                }
                entries.sort_unstable_by(|a, b| a.0.cmp(&b.0));
                Ok(entries)
            }
        }
    }
}
