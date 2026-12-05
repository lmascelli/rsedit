//! Another machine, reached through the agent that runs there: the
//! connection to it, on the pipes of the program that reaches it, in
//! `connection.rs`; the channels of its processes in `channel.rs`; how ssh
//! opens one, and brings the agent up, in `bootstrap.rs`; the questions ssh
//! asks on the way, through the editor as its askpass, in `askpass.rs`; what
//! a connection keeps of its answers for a while, in `cache.rs`; the files
//! its agent watches for the editor, in `watch.rs`.
//! Nothing here knows the editor: whoever opens a connection hands it how to
//! start a dedicated thread, and where the program's errors go.
//!
//! Design: `doc/architettura-editor.typ, <remoto-connessione>`.
pub mod askpass;
pub mod bootstrap;
pub mod cache;
pub mod channel;
pub mod connection;
pub mod watch;
