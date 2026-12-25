//! Puts the editor's own data -- its Lisp modules, its themes, its manual
//! pages and the header of the modules written in C -- into the executable: a
//! table, in `OUT_DIR/shipped_data.rs`, of every file by the path it is written
//! out at, its bytes taken with `include_bytes!`, and the stamp that says which
//! data this is.
//!
//! Nothing is copied beside the executable: the editor writes the table out
//! into its data directory itself, when what is there is not this data. See
//! `src/shipped_data.rs`.
use std::env;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

fn main() {
    let crate_dir = PathBuf::from(
        env::var_os("CARGO_MANIFEST_DIR").expect("Cargo must set CARGO_MANIFEST_DIR"),
    );
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo must set OUT_DIR"));

    // (the path it is written out at, `/` between its parts; the file it is
    // read from).
    let mut files: Vec<(String, PathBuf)> = Vec::new();

    // The modules, each kind in a directory of its own: `base`, `features`
    // and `languages`, as they are in `core/lisp`.
    collect_directories(&crate_dir.join("lisp"), "lisp", "lisp", &mut files);

    let themes = crate_dir.join("../themes");
    if themes.is_dir() {
        collect_files(&themes, "themes", "lisp", &mut files);
    }

    // The manual pages, each category in a directory of its own, as they are
    // in `man`.
    let man = crate_dir.join("../man");
    if man.is_dir() {
        collect_directories(&man, "man", "txt", &mut files);
    }

    // What the interpreter says of itself, of the very version the editor is
    // built with: the index of its functions and how to write a module in C,
    // pages like the others once they are files, each in its category, and the
    // header of a module.
    for (folder, name, text) in [
        (
            "man/reference",
            "risp-base-index.txt",
            risp::BASE_FUNCTION_INDEX,
        ),
        ("man/lisp", "risp-modules.txt", risp::module::MANUAL),
        ("include", "risp_module.h", risp::module::HEADER),
    ] {
        let file = out_dir.join(name);
        fs::write(&file, text)
            .unwrap_or_else(|why| panic!("cannot write {}: {why}", file.display()));
        files.push((format!("{folder}/{name}"), file));
    }

    // In one order whatever the file system lists them in, so that the stamp
    // is the same for the same data.
    files.sort();

    let mut table = String::from(
        "/// Every file of the editor's own data, by the path it is written out at\n\
         /// under the data directory, `/` between its parts, sorted.\n\
         pub(crate) static FILES: &[(&str, &[u8])] = &[\n",
    );
    let mut hash = Fnv64::default();
    for (name, path) in &files {
        let bytes =
            fs::read(path).unwrap_or_else(|why| panic!("cannot read {}: {why}", path.display()));
        hash.write(name.as_bytes());
        hash.write(&[0]);
        hash.write(&(bytes.len() as u64).to_le_bytes());
        hash.write(&bytes);
        let source = path
            .to_str()
            .unwrap_or_else(|| panic!("{} is not named in UTF-8", path.display()));
        // `{:?}` writes each string as a Rust literal, escapes and all: a
        // backslash in a Windows path stays a backslash.
        writeln!(table, "    ({name:?}, include_bytes!({source:?})),").expect("a String");
    }
    table.push_str("];\n\n");
    let stamp = format!(
        "rsedit_core {} {:016x}\n",
        env::var("CARGO_PKG_VERSION").expect("Cargo must set CARGO_PKG_VERSION"),
        hash.finish()
    );
    writeln!(
        table,
        "/// What the stamp file says when the data directory holds this data:\n\
         /// the version, and a hash of every file's path and bytes.\n\
         pub(crate) const STAMP: &str = {stamp:?};"
    )
    .expect("a String");

    let generated = out_dir.join("shipped_data.rs");
    fs::write(&generated, table)
        .unwrap_or_else(|why| panic!("cannot write {}: {why}", generated.display()));
}

/// Adds to FILES the files named `*.EXTENSION` of each directory of SOURCE,
/// at DESTINATION followed by the directory's name and their own.
fn collect_directories(
    source: &Path,
    destination: &str,
    extension: &str,
    files: &mut Vec<(String, PathBuf)>,
) {
    println!("cargo::rerun-if-changed={}", source.display());
    let entries = fs::read_dir(source)
        .unwrap_or_else(|why| panic!("cannot read {}: {why}", source.display()));
    for entry in entries {
        let directory = entry
            .unwrap_or_else(|why| panic!("cannot read {}: {why}", source.display()))
            .path();
        if directory.is_dir() {
            let name = directory
                .file_name()
                .expect("a directory has a name")
                .to_str()
                .unwrap_or_else(|| panic!("{} is not named in UTF-8", directory.display()));
            collect_files(
                &directory,
                &format!("{destination}/{name}"),
                extension,
                files,
            );
        }
    }
}

/// Adds to FILES the files of SOURCE named `*.EXTENSION`, each at DESTINATION
/// followed by its name.
fn collect_files(
    source: &Path,
    destination: &str,
    extension: &str,
    files: &mut Vec<(String, PathBuf)>,
) {
    println!("cargo::rerun-if-changed={}", source.display());
    let entries = fs::read_dir(source)
        .unwrap_or_else(|why| panic!("cannot read {}: {why}", source.display()));
    for entry in entries {
        let path = entry
            .unwrap_or_else(|why| panic!("cannot read {}: {why}", source.display()))
            .path();
        if path.is_file() && path.extension().is_some_and(|found| found == extension) {
            let name = path
                .file_name()
                .expect("a file has a name")
                .to_str()
                .unwrap_or_else(|| panic!("{} is not named in UTF-8", path.display()));
            files.push((format!("{destination}/{name}"), path));
        }
    }
}

/// FNV-1a, 64 bits: enough to tell one build's data from another's, and
/// needing no crate.
struct Fnv64(u64);

impl Default for Fnv64 {
    fn default() -> Self {
        Fnv64(0xcbf2_9ce4_8422_2325)
    }
}

impl Fnv64 {
    fn write(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.0 ^= u64::from(*byte);
            self.0 = self.0.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }

    fn finish(&self) -> u64 {
        self.0
    }
}
