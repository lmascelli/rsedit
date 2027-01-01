//! An editor, as a library: a Lisp interpreter, a text buffer, the state
//! between them, and a description of a screen for somebody else to draw.
//!
//! # How to find your way around
//!
//! The modules below are listed in **dependency order**, and the list is the
//! map. Each one may use what is above it, and the interpreter, which is the
//! `risp` crate; of what is below, only what its entry names:
//!
//! ```text
//!   wire/        frames and the fields written in them by hand: what two
//!                processes say to each other, the editor and its agent, a
//!                server and its screen. Knows nothing of editors.
//!   work/        where asynchronous work runs: the WorkManager, its
//!                scheduler and its dedicated threads. Knows nothing of
//!                editors: the state a job works on is a type parameter.
//!   paths.rs     where the editor keeps what it keeps on disk -- its
//!                configuration, its cache -- by each system's conventions.
//!   shipped_data.rs  the modules, themes and pages the executable carries,
//!                written out into the data directory of paths.rs.
//!   buffer/      text storage, and BufferTrait -- the only thing anything
//!                else is allowed to assume about it. A buffer emits a topic
//!                of work/ when its text changes, not knowing who listens.
//!                Of what is below, it uses only the types it stores: the
//!                faces and styles of ui/, the colouring and scan states of
//!                modes/.
//!   text/        what can be worked out about text with nothing but
//!                BufferTrait: searching and the sessions of incremental
//!                search and replace, rectangles, the kill ring, lists of
//!                places, what differs between two texts.
//!   term/        the terminal emulator's mechanism: what the bytes a program
//!                writes to a terminal mean. parser.rs reads them into text,
//!                controls and sequences; grid.rs keeps the cells they are
//!                written into, the screens and the scrollback, with the
//!                styles of style.rs; terminal.rs does to the grid what they
//!                say, as xterm, answers the program and keeps the events
//!                for the editor; input.rs makes keys, pastes, the mouse
//!                and the focus bytes for the program; lines.rs reads them
//!                for a buffer of lines. Knows nothing of editors.
//!   host/        the machine a file is on, Host, and what is done to the
//!                user's files there: local.rs, and disk.rs for the files
//!                visited, are where this machine's disk is asked about
//!                them, and where its processes start; process.rs is what is
//!                done to one started; pty.rs opens a pty and starts a
//!                program on it; ignore.rs reads the patterns of ignore
//!                files; remote/ is the connection to an agent on another
//!                machine, which Host::Remote sends each operation to, and
//!                how ssh opens it and brings the agent up there. Knows
//!                nothing of editors: EditorState::host_of says which host a
//!                name is on.
//!   agent/       the agent: answers on its stdin and stdout what the editor
//!                asks of another machine, with host/ and wire/ as they are.
//!                Knows nothing of editors.
//!   input.rs    keys, mouse events and keymaps: the vocabulary the editor
//!                takes input in. Of what is below, it uses only what a key
//!                is bound to: ELispExp, whose type names EditorState.
//!   commands.rs  the registry of what a name can mean as a command.
//!   keymap.rs    how keys are configured. A sequence may run a command
//!                or lead to a named keymap, so a whole family of bindings
//!                can move together when its prefix changes.
//!   ui/          a description of what to draw: windows and their layout,
//!                faces and themes, the snapshot of a frame, what a front
//!                end can draw. Draws nothing: there is no terminal, no
//!                window system and no crossterm in here. Of what is below,
//!                it uses only the buffer table it composes against,
//!                Buffers, and ELispExp.
//!   screen/      a snapshot and a front end's input written with wire/: a
//!                snapshot whole or by the rows it changed, for a front end in
//!                another process.
//!   managers/   the editor's state, in compartments, each under one lock.
//!                Of what is below, it uses only what it stores: the modes
//!                and syntax tables of modes/, and ELispExp for what Lisp
//!                registers.
//!   editor/      EditorState: the facade over those compartments, and the
//!                only thing that may hold two of their locks at once.
//!   primitives/  everything Lisp can call. Without exception -- if it is a
//!                primitive, it is in here.
//!   modes/       what a major mode is, and how its text is read: the
//!                grammar that colours it, the syntax table, and the scanner
//!                of expressions that reads the table.
//!   jobs/        the editor's own background jobs: colouring, prescanning,
//!                the file watcher and auto-save.
//!   feature/     the two features whose mechanics could not be left to a
//!                .lisp file: the minibuffer and incremental search.
//!   front_end/   the two traits between a front end and the editor it draws:
//!                Backend, what its loop asks of the editor, done by Local
//!                for the one in this process; and FrontEnd, what the editor
//!                asks of it. Nothing above names it.
//! ```
//!
//! From `editor/` to `feature/` is one layer, not an order: they use one
//! another -- `editor/` installs the primitives and starts the jobs, which act
//! on the editor -- and the map lists them by what they are. `layering_tests`
//! holds each module from `wire/` to `managers/` to what its entry names.
//!
//! Two boundaries are the load-bearing ones. The interpreter is a crate of its
//! own, so it cannot name an editor type: that is what lets it be tested, and
//! used, on its own. And `ui/` comes before `editor/` in the map, and names
//! nothing of it: that is what lets a renderer be written against a snapshot
//! instead of against this crate's internals.
//!
//! `managers/` and `editor/` pair by name. `managers/X` is compartment X: its
//! fields under one lock, and what can be done to them with nothing else.
//! `editor/X` is its half of the facade: what needs X together with another
//! compartment, a buffer's text or the interpreter, and the methods that give
//! X's operations an editor's name. The doors that take the compartments'
//! locks are all in `editor/mod.rs`; the other files of `editor/` are named
//! after what they coordinate -- `keys.rs`, `mouse.rs`, `frame.rs` -- and
//! hold no method that only forwards to a compartment.
//!
//! # Why everything is `pub(crate)`
//!
//! The public surface is the `pub use` list at the bottom of this file and
//! nothing else, so that a host -- `rsedit`'s own terminal front end, or
//! another -- is given a named set of types rather than the whole tree. The
//! cost is that an item meant for a host but left out of that list is
//! unreachable *and* reported as dead code, which is worth knowing when the
//! compiler claims something documented as host-facing is never used.

// -- the text, and what can be worked out about it ---------------------------
pub(crate) mod buffer;
pub(crate) mod text;

// -- the terminal emulator, which knows nothing of the editor ----------------
// Design: `doc/architettura-editor.typ, <terminale>`. Without the allow, the
// compiler would call dead code what only the tests use until the editor runs
// a terminal.
#[allow(dead_code)]
pub(crate) mod term;

// -- the machine a file is on, and its disk -----------------------------------
pub(crate) mod host;

// -- the agent, which serves another machine's disk to the editor -------------
pub(crate) mod agent;

// -- where the editor's own directories are, and the data it carries --------
pub(crate) mod paths;
pub(crate) mod shipped_data;

// -- what the editor takes in, and what a name can mean ----------------------
pub(crate) mod commands;
pub(crate) mod input;
pub(crate) mod keymap;

// -- the editor's own state, and the jobs that keep it up to date ------------
pub(crate) mod editor;
pub(crate) mod jobs;
pub(crate) mod managers;

// -- what Lisp can reach, and what is built on it ----------------------------
pub(crate) mod feature;
pub(crate) mod modes;
pub(crate) mod primitives;

// -- where work runs, and what the screen is asked to show -------------------
pub(crate) mod ui;
// The screen and the wire, for a front end or an agent in another process.
// Design: `doc/architettura-editor.typ, <remoto-protocollo>`.
pub(crate) mod screen;
pub(crate) mod wire;
// What a front end and the editor ask of each other.
// Design: `doc/architettura-editor.typ, <front-end>`.
pub(crate) mod front_end;
// Where all asynchronous work runs. Design:
// `doc/architettura-editor.typ, <sfondo>`. Without the allow, the compiler
// would call dead code what only the tests use: the manual mode's drives, the
// core's own entry points, some of the re-exports.
#[allow(dead_code, unused_imports)]
pub(crate) mod work;

#[cfg(test)]
pub mod tests;

/// The interpreter's expression type, with this editor as its context.
///
/// Spelled out once here because every primitive in the crate takes a slice of
/// these, and `LispExp<EditorState<B>>` written out in full at each of them
/// would say nothing the name does not.
pub type ELispExp<B> = risp::LispExp<editor::EditorState<B>>;

pub use crate::{
    agent::{print_env, serve_agent},
    buffer::{BufferTrait, gap_buffer::GapBuffer, utf8_gap_buffer::Utf8GapBuffer},
    editor::{
        EditorState, MENU_BAR_MODE, MOUSE_MODE, QuitHandle, create_global_env,
        isolate_config_for_tests, menu_bar_mode, mouse_mode, window_font,
    },
    front_end::{Backend, FrontEnd, Local},
    host::process::in_own_session,
    host::remote::askpass::{ASKPASS, askpass_helper},
    host::remote::bootstrap::{embed_agents, embedded_agents},
    input::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseKey, MouseKind},
    managers::{Buffers, Windows},
    paths::{
        AppDir, CACHE_DIR, CONFIG_DIR, DATA_DIR, DirError, DirOptions, RUNTIME_DIR, STATE_DIR,
        XDG_CACHE_HOME, XDG_CONFIG_HOME, XDG_DATA_HOME, XDG_RUNTIME_DIR, XDG_STATE_HOME, app_dir,
    },
    screen::{
        FromClient, FromServer, FrontEndState, Input, Request, SCREEN_PROTOCOL, ScreenHello,
        SessionStatus, write_snapshot_to,
    },
    shipped_data::restore_data,
    ui::{
        AnchorDrag, AnchorPhase, Capabilities, Color, CursorShape, Face, FontFamily, FrameSnapshot, GutterCell, Highlight,
        MAX_FONT_SIZE, MENU_SEPARATOR, MIN_FONT_SIZE, Menu, MenuItem, MenuItemId, MenuKind,
        MenuRequest, ModeLineSpan, NAMED_COLORS, Rect, RenderableWindowView, Separator, Style,
        TabBar, TabBarAction, TabBarFaces, TabId, TabLabel, WindowId, Theme, UnderlineStyle, WindowFont,
        XTERM_COLORS, is_menu_separator, provide_fonts, width,
    },
    wire::{
        Greeting, MAX_PREAMBLE, SshHost, Unheard, WireError, attach_script, read_greeting,
        send_program, sh_c, ssh_arguments,
    },
};
pub use risp::{Env, LispContext, Parser, eval};
