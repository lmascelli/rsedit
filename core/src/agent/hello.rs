//! Who the agent is: the content of its hello, the first frame it writes --
//! its versions, the FNV-1a hash of its executable, the machine and the user.
//!
//! Design: `doc/architettura-editor.typ, <remoto-agente>`.
use crate::host::{disk, local};
use crate::wire::{Hello, Names, PROTOCOL, Writer};
use std::ffi::OsString;
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Where FNV-1a starts, the hash of nothing, and what it multiplies by: the
/// 64-bit ones.
const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

/// Returns the content of the hello frame.
pub(super) fn hello() -> Vec<u8> {
    let (user, home, shell) = if cfg!(windows) {
        (&["USERNAME"][..], "USERPROFILE", ("COMSPEC", "cmd.exe"))
    } else {
        (&["USER", "LOGNAME"][..], "HOME", ("SHELL", "/bin/sh"))
    };
    let hello = Hello {
        protocol: PROTOCOL,
        version: env!("CARGO_PKG_VERSION").to_string(),
        hash: executable_hash(),
        os: std::env::consts::OS.to_string(),
        arch: std::env::consts::ARCH.to_string(),
        host: local::machine_name(),
        user: user
            .iter()
            .find_map(|name| variable(name))
            .map(|user| user.to_string_lossy().into_owned())
            .unwrap_or_default(),
        home: variable(home).map(PathBuf::from).unwrap_or_default(),
        shell: PathBuf::from(variable(shell.0).unwrap_or_else(|| shell.1.into())),
        path: variable("PATH").map(bytes_of).unwrap_or_default(),
        names: if cfg!(windows) {
            Names::Windows
        } else {
            Names::Posix
        },
    };
    let mut w = Writer::new();
    hello.write(&mut w);
    w.into_bytes()
}

/// Returns the variable NAME of the environment, if it is set and not empty.
fn variable(name: &str) -> Option<OsString> {
    std::env::var_os(name).filter(|value| !value.is_empty())
}

/// Returns VALUE as bytes: as it is on Unix, as its text elsewhere.
pub(super) fn bytes_of(value: OsString) -> Vec<u8> {
    #[cfg(unix)]
    {
        std::os::unix::ffi::OsStringExt::into_vec(value)
    }
    #[cfg(not(unix))]
    {
        value.to_string_lossy().into_owned().into_bytes()
    }
}

/// Returns the FNV-1a hash of the running executable in sixteen hex digits,
/// read once: empty when it cannot be read.
fn executable_hash() -> String {
    static HASH: OnceLock<String> = OnceLock::new();
    HASH.get_or_init(|| {
        std::env::current_exe()
            .and_then(|executable| hash_file(&executable))
            .map(|hash| format!("{hash:016x}"))
            .unwrap_or_default()
    })
    .clone()
}

/// Returns the FNV-1a hash of BYTES in sixteen hex digits, as the hello
/// writes that of the executable.
pub(super) fn hash_of(bytes: &[u8]) -> String {
    format!("{:016x}", fnv1a(FNV_OFFSET, bytes))
}

/// Returns the FNV-1a hash of the file at PATH, read in pieces.
fn hash_file(path: &Path) -> std::io::Result<u64> {
    let (mut file, _) = disk::open(path)?;
    let mut hash = FNV_OFFSET;
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        match file.read(&mut buffer) {
            Ok(0) => return Ok(hash),
            Ok(n) => hash = fnv1a(hash, &buffer[..n]),
            Err(why) if why.kind() == ErrorKind::Interrupted => {}
            Err(why) => return Err(why),
        }
    }
}

/// Returns HASH, the 64-bit FNV-1a hash of what came before, carried over
/// BYTES.
fn fnv1a(hash: u64, bytes: &[u8]) -> u64 {
    bytes.iter().fold(hash, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(FNV_PRIME)
    })
}
