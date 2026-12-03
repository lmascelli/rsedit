//! The executable itself, started as the editor starts it: what it writes on
//! its stdout before and after its input ends.
use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

const AGENT: &str = env!("CARGO_BIN_EXE_rsedit-agent");

/// Runs the agent with ARGS and an input that ends at once, and returns all
/// it wrote on its stdout. Panics if it has not ended within ten seconds or
/// did not end well.
fn output_of(args: &[&str], envs: &[(&str, &str)]) -> Vec<u8> {
    let mut child = Command::new(AGENT)
        .args(args)
        .envs(envs.iter().copied())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .expect("the agent starts");
    let mut stdout = child.stdout.take().unwrap();
    let (sent, received) = mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = sent.send(stdout.read_to_end(&mut bytes).map(|_| bytes));
    });
    let Ok(bytes) = received.recv_timeout(Duration::from_secs(10)) else {
        let _ = child.kill();
        panic!("the agent has not ended within ten seconds of its input");
    };
    assert!(child.wait().unwrap().success());
    bytes.unwrap()
}

/// Reads from BYTES at AT a field behind its length, a little-endian `u32`.
fn field<'a>(bytes: &'a [u8], at: &mut usize) -> &'a [u8] {
    let len = u32::from_le_bytes(bytes[*at..*at + 4].try_into().unwrap()) as usize;
    *at += 4 + len;
    &bytes[*at - len..*at]
}

#[test]
fn the_agent_greets_with_the_hash_of_its_own_executable() {
    let out = output_of(&[], &[]);
    let len = u32::from_le_bytes(out[0..4].try_into().unwrap()) as usize;
    assert_eq!(out[4], 1, "the first frame is a Hello");
    assert_eq!(&out[5..9], &0u32.to_le_bytes(), "numbered 0");
    let body = &out[9..9 + len];
    let mut at = 4;
    let _version = field(body, &mut at);
    let hash = field(body, &mut at);
    let executable = std::fs::read(AGENT).unwrap();
    let fnv = executable.iter().fold(0xcbf2_9ce4_8422_2325_u64, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
    });
    assert_eq!(hash, format!("{fnv:016x}").as_bytes());
    assert_eq!(field(body, &mut at), std::env::consts::OS.as_bytes());
    assert_eq!(field(body, &mut at), std::env::consts::ARCH.as_bytes());
}

#[test]
fn with_print_env_the_agent_writes_its_environment_and_ends() {
    let out = output_of(&["--print-env"], &[("RSEDIT_AGENT_TEST", "one\ntwo")]);
    assert!(out.starts_with(b"RSEDIT-ENV\0"));
    assert!(
        out.split(|&byte| byte == 0)
            .any(|variable| variable == b"RSEDIT_AGENT_TEST=one\ntwo")
    );
}
