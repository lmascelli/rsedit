//! The terminal emulator's mechanism: what the bytes a program writes to a
//! terminal mean. `parser.rs` reads them into text, controls and sequences;
//! `grid.rs` keeps the cells they are written into, the screens and the
//! scrollback, with the styles of `style.rs`; `terminal.rs` does to the grid
//! what they say, as xterm. Knows nothing of editors.
//!
//! Design: `doc/architettura-editor.typ, <terminale>`.
pub mod grid;
pub mod parser;
pub mod style;
pub mod terminal;
