//! The terminal emulator's mechanism: what the bytes a program writes to a
//! terminal mean. `parser.rs` reads them into text, controls and sequences.
//! Knows nothing of editors.
//!
//! Design: `doc/architettura-editor.typ, <terminale>`.
pub mod parser;
