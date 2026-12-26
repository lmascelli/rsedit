//! That the disk and the processes are reached through `Host`: outside `host/`
//! and the tests, no file of `core/src` names `std::fs`, asks a path what it
//! is, lists a directory or builds a `Command`, but for those that reach only
//! the editor's own files, listed with why. The files are found on the disk,
//! so a new one is checked without being listed.
//!
//! Design: `doc/architettura-editor.typ, <smistamento>`.
#[cfg(test)]
mod tests {
    use std::path::Path;

    /// What reaches the disk or starts a process without asking `Host`.
    const FORBIDDEN: &[&str] = &[
        "std::fs",
        "fs::",
        ".exists()",
        ".is_dir()",
        ".is_file()",
        "metadata(",
        "read_dir(",
        "canonicalize(",
        "Command::new",
    ];

    /// The files that may, and why: what they reach is the editor's own, which
    /// is on this machine whatever machine the user's files are on.
    const ALLOWED: &[(&str, &str)] = &[
        ("paths.rs", "makes the editor's directories: configuration, data, cache, state"),
        ("shipped_data.rs", "writes the shipped data into the data directory"),
        ("editor/boot.rs", "makes the plugin directory and writes the first init.lisp"),
        ("editor/loader.rs", "reads the configuration, the Lisp modules and the plugins"),
        ("editor/session.rs", "reads and writes the session and private state files"),
        ("editor/kernels.rs", "reads and writes the compiled kernels, in the cache directory"),
        ("editor/log.rs", "opens the log"),
        ("managers/log.rs", "writes the log"),
        ("editor/file_io.rs", "writes the recovery copy of a buffer"),
        ("jobs/autosave.rs", "makes the directory of the recovery copies"),
        ("primitives/files.rs", "asks whether a file has a recovery copy"),
        ("primitives/file_io.rs", "asks whether a file being opened has a recovery copy"),
        (
            "primitives/help.rs",
            "asks whether the file a Lisp definition was read from is still there: the loader \
             reads its files from this machine (editor/loader.rs)",
        ),
        ("agent/mod.rs", "on Windows, renames the agent's own executable and runs the new one"),
        ("agent/versions.rs", "takes away the older versions of the agent, beside its own"),
    ];

    /// Returns the source files under `core/src` but those of `host/` and of
    /// the tests, each as its name from there, with `/`, and its text.
    fn checked_files() -> Vec<(String, String)> {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut directories = vec![src.clone()];
        let mut files = Vec::new();
        while let Some(directory) = directories.pop() {
            for entry in std::fs::read_dir(&directory).expect("core/src is readable") {
                let path = entry.expect("core/src is readable").path();
                let name = path
                    .strip_prefix(&src)
                    .expect("under core/src")
                    .components()
                    .map(|part| part.as_os_str().to_string_lossy())
                    .collect::<Vec<_>>()
                    .join("/");
                if path.is_dir() {
                    if name != "host" && name != "tests" {
                        directories.push(path);
                    }
                } else if name.ends_with(".rs") {
                    let text = std::fs::read_to_string(&path).expect("a source file is readable");
                    files.push((name, text));
                }
            }
        }
        files.sort();
        files
    }

    /// Returns SOURCE's lines of code, numbered from 1 and trimmed: comments
    /// are dropped, so that a file may say what it does not do.
    fn code_lines(source: &str) -> impl Iterator<Item = (usize, &str)> {
        source
            .lines()
            .enumerate()
            .map(|(n, line)| (n + 1, line.trim()))
            .filter(|(_, line)| !line.starts_with("//"))
    }

    /// Returns the forbidden names LINE uses. One that starts with a letter
    /// counts where no letter or digit comes just before it:
    /// `PendingCommand::new` is not `Command::new`, `symlink_metadata(` is
    /// `metadata(`.
    fn reaches(line: &str) -> Vec<&'static str> {
        FORBIDDEN
            .iter()
            .copied()
            .filter(|forbidden| {
                line.match_indices(forbidden).any(|(at, _)| {
                    !forbidden.starts_with(char::is_alphabetic)
                        || !line[..at].ends_with(char::is_alphanumeric)
                })
            })
            .collect()
    }

    #[test]
    fn a_forbidden_name_counts_at_the_start_of_a_word_or_after_an_underscore() {
        assert!(reaches("names.push(PendingCommand::new(name));").is_empty());
        assert!(reaches("if host.exists(&there) {").is_empty());
        assert_eq!(reaches("let child = Command::new(program);"), ["Command::new"]);
        assert_eq!(reaches("fs::symlink_metadata(path)"), ["fs::", "metadata("]);
        assert_eq!(reaches("use std::os::unix::fs::OpenOptionsExt;"), ["fs::"]);
        assert_eq!(reaches("if !root.is_dir() {"), [".is_dir()"]);
    }

    #[test]
    fn only_host_and_the_editors_own_files_reach_the_disk_or_start_a_process() {
        let mut outside = Vec::new();
        for (name, source) in checked_files() {
            if ALLOWED.iter().any(|(allowed, _)| *allowed == name) {
                continue;
            }
            for (number, line) in code_lines(&source) {
                let names = reaches(line);
                if !names.is_empty() {
                    outside.push(format!("{name}:{number} names {names:?}:\n        {line}"));
                }
            }
        }
        assert!(
            outside.is_empty(),
            "reached without `Host`:\n    {}\n\nA user's file can be on another machine: ask \
             `host_of` and the `Host` it answers. A file that reaches only the editor's own \
             goes in ALLOWED, with why.",
            outside.join("\n    ")
        );
    }

    /// A listed file that no longer reaches the disk comes off the list, or
    /// the list would let it start again unseen.
    #[test]
    fn every_allowed_file_is_there_and_still_reaches_the_disk() {
        let files = checked_files();
        for (allowed, why) in ALLOWED {
            let (_, source) = files
                .iter()
                .find(|(name, _)| name == allowed)
                .unwrap_or_else(|| panic!("ALLOWED lists {allowed}, which is not in core/src"));
            assert!(
                code_lines(source).any(|(_, line)| !reaches(line).is_empty()),
                "{allowed} ({why}) no longer reaches the disk: take it off ALLOWED"
            );
        }
    }
}
