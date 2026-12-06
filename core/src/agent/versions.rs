//! The versions of the agent kept on the machine it runs on: each version of
//! the editor installs its own, in a directory named after the version,
//! `rsedit/agent/VERSION/`, and the agent, as it starts, takes away those of
//! the versions that are no longer among the newest.
//!
//! Design: `doc/architettura-editor.typ, <remoto-agente>`.
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// How many versions stay: the newest two, by when they were installed, and
/// the running one whatever its age.
pub(crate) const KEPT: usize = 2;

/// What [`tidy`] did: the version directories taken away, and those left
/// where they are with why.
#[derive(Debug, Default)]
pub(crate) struct Tidied {
    pub(crate) removed: Vec<PathBuf>,
    pub(crate) failed: Vec<(PathBuf, String)>,
}

/// Takes away, beside the running agent, the versions older than the newest
/// two, and on Windows the `.old` an earlier `Install` left beside it; writes
/// on its errors, which the editor logs, what could not be taken away. Run
/// on a thread of its own as the agent starts: nothing in it holds the
/// hello back.
pub(super) fn tidy_on_start() {
    let Ok(executable) = std::env::current_exe() else {
        return;
    };
    #[cfg(windows)]
    {
        let old = executable.with_extension("old");
        if let Err(why) = std::fs::remove_file(&old)
            && why.kind() != io::ErrorKind::NotFound
        {
            eprintln!("rsedit-agent: {} stays: {why}", old.display());
        }
    }
    let tidied = tidy(&executable, KEPT);
    for (directory, why) in tidied.failed {
        eprintln!(
            "rsedit-agent: the older agent in {} stays: {why}",
            directory.display()
        );
    }
}

/// Returns whether NAME is the name of a version, as the editor names the
/// directories: letters, digits, `-`, `_` and `.`, and not a dot alone.
fn is_version(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// Returns whether NAME is one of the files an agent's directory holds: the
/// agent, `rsedit-agent` or `rsedit-agent.exe`, the `.old` an `Install` left
/// on Windows, or a copy cut short, `rsedit-agent.PID`.
fn is_agent_file(name: &str) -> bool {
    name == "rsedit-agent" || name.starts_with("rsedit-agent.")
}

/// Returns the directory of the versions, `.../rsedit/agent`, when
/// EXECUTABLE is an agent in one of them, `.../rsedit/agent/VERSION/`
/// `rsedit-agent`; `None` anywhere else, as a build's directory, where
/// nothing is taken away.
fn versions_of(executable: &Path) -> Option<&Path> {
    let name = executable.file_name()?.to_str()?;
    if name != "rsedit-agent" && name != "rsedit-agent.exe" {
        return None;
    }
    let own = executable.parent()?;
    let versions = own.parent()?;
    let named = |path: &Path, wanted: &str| path.file_name().is_some_and(|name| name == wanted);
    (own.file_name()?.to_str().is_some_and(is_version)
        && named(versions, "agent")
        && versions
            .parent()
            .is_some_and(|rsedit| named(rsedit, "rsedit")))
    .then_some(versions)
}

/// Takes away the version directories beside EXECUTABLE's, an agent in
/// `.../rsedit/agent/VERSION/`, but the KEPT installed last, by the time
/// their directory was last changed, and EXECUTABLE's own. A directory goes
/// only when it holds nothing but the files of an agent: one that holds
/// anything else, or cannot be read, stays, and is among the failures.
/// Nothing is taken away when EXECUTABLE is not in such a directory.
pub(crate) fn tidy(executable: &Path, kept: usize) -> Tidied {
    let mut tidied = Tidied::default();
    let Some(versions) = versions_of(executable) else {
        return tidied;
    };
    let own = executable.parent().map(Path::to_path_buf);
    let entries = match std::fs::read_dir(versions) {
        Ok(entries) => entries,
        Err(why) => {
            tidied
                .failed
                .push((versions.to_path_buf(), why.to_string()));
            return tidied;
        }
    };
    let mut found: Vec<(SystemTime, PathBuf)> = entries
        .filter_map(Result::ok)
        .filter(|entry| {
            entry.file_type().is_ok_and(|kind| kind.is_dir())
                && entry.file_name().to_str().is_some_and(is_version)
        })
        .map(|entry| {
            let changed = entry
                .metadata()
                .and_then(|metadata| metadata.modified())
                .unwrap_or(SystemTime::UNIX_EPOCH);
            (changed, entry.path())
        })
        .collect();
    // The newest first, and among those installed at once the higher name.
    found.sort_by(|a, b| b.cmp(a));
    for (_, directory) in found.into_iter().skip(kept) {
        if Some(&directory) == own.as_ref() {
            continue;
        }
        match remove_version(&directory) {
            Ok(()) => tidied.removed.push(directory),
            Err(why) => tidied.failed.push((directory, why.to_string())),
        }
    }
    tidied
}

/// Takes away DIRECTORY, a version's, file by file and then itself, when it
/// holds nothing but the files of an agent; refuses, touching nothing, when
/// it holds anything else.
fn remove_version(directory: &Path) -> io::Result<()> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(directory)? {
        let entry = entry?;
        let is_file = entry.file_type()?.is_file();
        match entry.file_name().to_str() {
            Some(name) if is_file && is_agent_file(name) => files.push(entry.path()),
            _ => {
                return Err(io::Error::other(format!(
                    "it holds {}, which is not an agent",
                    entry.file_name().to_string_lossy()
                )));
            }
        }
    }
    for file in files {
        std::fs::remove_file(file)?;
    }
    std::fs::remove_dir(directory)
}
