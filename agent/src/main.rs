//! `rsedit-agent`, the executable the editor runs on another machine: it
//! serves the agent's protocol on its stdin and stdout, or, with
//! `--print-env`, writes its environment for the login shell that ran it.
//!
//! Design: `doc/architettura-editor.typ, <remoto-agente>`.
use std::io;
use std::process::ExitCode;

fn main() -> ExitCode {
    let done = if std::env::args_os().nth(1).is_some_and(|arg| arg == "--print-env") {
        rsedit_core::print_env(io::stdout().lock())
    } else {
        rsedit_core::serve_agent(io::stdin(), io::stdout())
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("rsedit-agent: {error}");
            ExitCode::FAILURE
        }
    }
}
