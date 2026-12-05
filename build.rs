//! With the feature `embedded-agents`, puts the agents of the other systems
//! into the executable: a table, in `OUT_DIR/agents.rs`, of every
//! `SYSTEM-ARCH/rsedit-agent` in `target/agents`, or in `RSEDIT_AGENTS_DIR`,
//! by its `SYSTEM-ARCH`, its bytes taken with `include_bytes!`. With the
//! feature and no agent, the build fails. Without it, nothing.
//!
//! Design: `doc/architettura-editor.typ, <remoto-distribuzione>`.
use std::env;
use std::fmt::Write as _;
use std::fs;
use std::path::PathBuf;

/// The agent's executable in each `SYSTEM-ARCH` directory.
const AGENT: &str = "rsedit-agent";

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-env-changed=RSEDIT_AGENTS_DIR");
    if env::var_os("CARGO_FEATURE_EMBEDDED_AGENTS").is_none() {
        return;
    }
    let dir = env::var_os("RSEDIT_AGENTS_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("Cargo sets CARGO_MANIFEST_DIR"))
                .join("target")
                .join("agents")
        });
    println!("cargo::rerun-if-changed={}", dir.display());

    // (SYSTEM-ARCH, the agent's file), in one order whatever the file system
    // lists them in.
    let mut agents: Vec<(String, PathBuf)> = fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let file = entry.path().join(AGENT);
            let name = entry.file_name().into_string().ok()?;
            file.is_file().then_some((name, file))
        })
        .collect();
    agents.sort();
    if agents.is_empty() {
        println!(
            "cargo::error=the feature embedded-agents needs the agents, and {} has none: build \
             them first with scripts/build-agents.sh, or name their directory in \
             RSEDIT_AGENTS_DIR",
            dir.display()
        );
        return;
    }

    let mut table = String::from("pub static AGENTS: &[(&str, &[u8])] = &[\n");
    for (name, file) in &agents {
        let file = file.to_str().expect("the path of an agent is UTF-8");
        writeln!(table, "    ({name:?}, include_bytes!({file:?})),").unwrap();
    }
    table.push_str("];\n");
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo sets OUT_DIR")).join("agents.rs");
    fs::write(&out, table).unwrap_or_else(|why| panic!("cannot write {}: {why}", out.display()));
}
