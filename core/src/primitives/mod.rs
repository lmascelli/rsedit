//! The editor's primitives: the names the editor gives Lisp, in a file per
//! concept, each registering its own into a [`Registry`].
//!
//! Design: `doc/architettura-editor.typ, <primitive>`.
use crate::{
    BufferTrait, ELispExp, EditorState,
    input::{KeyEvent, Keymap, OnUnbound, TransientKeymap, parse_key, parse_key_sequence},
    modes::{CommentStyle, SyntaxClass, SyntaxRegion, SyntaxRule, SyntaxTable},
    ui::Face,
};

use risp::{Env, EvalError, LispContext, LispPrimitive, exact_arity};

/// Defines a primitive: a public function with the signature
/// `LispPrimitive` wants, its arguments, environment and editor bound to the
/// three names given.
#[macro_export]
macro_rules! primitive {
    ($func_name:ident, $args:ident, $env:ident, $ctx:ident, $body:block) => {
        pub fn $func_name<B: BufferTrait>(
            $args: &[ELispExp<B>],
            $env: std::sync::Arc<Env<EditorState<B>>>,
            $ctx: &EditorState<B>,
        ) -> Result<ELispExp<B>, EvalError<EditorState<B>>> {
            $body
        }
    };
}

pub(crate) mod args;
mod around_point;
pub(crate) mod ask;
mod buffers;
mod characters;
mod clock;
mod commands;
mod comments;
mod compare;
mod completion;
mod diagnostics;
pub(crate) mod edits;
mod environment;
mod evaluation;
pub(crate) mod file_io;
mod window_configuration;
pub(crate) mod file_names;
pub(crate) mod files;
mod findings;
mod file_attributes;
pub(crate) mod filesystem;
pub(crate) mod fill;
mod folds;
mod fonts;
mod frames;
mod fuzzy;
mod grammar;
mod help;
mod hooks;
mod indentation;
mod isearch;
mod keymaps;
mod killing;
pub(crate) mod lines;
pub(crate) mod lisp_job;
mod loading;
mod macros;
mod markers;
mod match_data;
mod menus;
mod minibuffer;
mod modes;
pub(crate) mod mouse;
pub(crate) mod movement;
pub(crate) mod narrowing;
pub(crate) mod occur;
mod overlays;
pub(crate) mod password;
pub(crate) mod processes;
pub(crate) mod quit;
mod rectangle;
mod region;
mod remote;
mod replace;
pub(crate) mod results;
mod scan;
mod session;
mod sexp;
pub(crate) mod shell;
mod subword;
mod syntax_table;
mod tabs;
pub(crate) mod terminals;
mod text_scale;
mod theme;
mod undo;
pub(crate) mod verbs;
mod virtual_text;
mod visual_lines;
mod windows;
mod workers;

/// How many characters a native scan walks for one unit of fuel. A unit of
/// evaluation costs about 110 ns and a scan about 6 ms a megabyte, so sixteen
/// characters cost about as much as one unit: a scan is priced at what it
/// costs, and ten megabytes take some 650 thousand units of the ten million
/// a command has.
pub(crate) const CHARS_PER_FUEL: usize = 16;

/// Returns the fuel for walking CHARS characters: a unit for each
/// [`CHARS_PER_FUEL`] begun.
pub(crate) fn walk_fuel(chars: usize) -> u32 {
    u32::try_from(chars.div_ceil(CHARS_PER_FUEL)).unwrap_or(u32::MAX)
}

/// What a primitives module registers into: each module's `install` is
/// handed one, and registers its own primitives with it.
pub(crate) struct Registry<'a, B: BufferTrait> {
    state: &'a EditorState<B>,
    pub(super) env: &'a std::sync::Arc<Env<EditorState<B>>>,
}

impl<B: BufferTrait> Registry<'_, B> {
    /// Binds NAME to POINTER, a primitive, with DOC as its docstring.
    ///
    /// DOC begins with the call, `(name ARGS): what it does`: a primitive has
    /// no parameter list the help commands could read, so that line is its
    /// signature. `doc_faithfulness_tests` checks it on every primitive.
    pub(crate) fn function(
        &self,
        name: &str,
        pointer: LispPrimitive<EditorState<B>>,
        doc: &'static str,
    ) {
        self.env
            .set_function(name.into(), ELispExp::primitive(pointer, Some(doc.into())));
    }

    /// Binds NAME as [`Self::function`] does, and registers it as a command
    /// that collects the arguments SPECS. They are parsed here, at boot: a
    /// spec that does not parse stops the editor with a panic.
    pub(crate) fn command(
        &self,
        name: &str,
        pointer: LispPrimitive<EditorState<B>>,
        specs: &[&str],
        doc: &'static str,
    ) {
        self.function(name, pointer, doc);
        self.state.register_command(
            name,
            specs
                .iter()
                .map(|code| {
                    crate::commands::ArgSpec::parse(code)
                        .unwrap_or_else(|why| panic!("built-in command `{name}`: {why}"))
                })
                .collect(),
        );
    }
}

/// Installs every primitive the editor provides, through each module's
/// `install`. In alphabetical order: no name is registered twice, so the
/// order changes nothing, and in this one a missing module shows.
pub fn install_primitives<B: BufferTrait>(
    state: &EditorState<B>,
    env: &std::sync::Arc<Env<EditorState<B>>>,
) {
    let into = Registry { state, env };
    around_point::install(&into);
    ask::install(&into);
    buffers::install(&into);
    characters::install(&into);
    clock::install(&into);
    commands::install(&into);
    comments::install(&into);
    compare::install(&into);
    completion::install(&into);
    diagnostics::install(&into);
    edits::install(&into);
    environment::install(&into);
    evaluation::install(&into);
    file_names::install(&into);
    file_io::install(&into);
    files::install(&into);
    findings::install(&into);
    file_attributes::install(&into);
    filesystem::install(&into);
    fill::install(&into);
    folds::install(&into);
    fuzzy::install(&into);
    grammar::install(&into);
    help::install(&into);
    indentation::install(&into);
    isearch::install(&into);
    keymaps::install(&into);
    killing::install(&into);
    lines::install(&into);
    loading::install(&into);
    macros::install(&into);
    markers::install(&into);
    match_data::install(&into);
    minibuffer::install(&into);
    modes::install(&into);
    hooks::install(&into);
    menus::install(&into);
    mouse::install(&into);
    movement::install(&into);
    narrowing::install(&into);
    occur::install(&into);
    overlays::install(&into);
    password::install(&into);
    quit::install(&into);
    rectangle::install(&into);
    region::install(&into);
    remote::install(&into);
    replace::install(&into);
    results::install(&into);
    scan::install(&into);
    session::install(&into);
    sexp::install(&into);
    processes::install(&into);
    shell::install(&into);
    syntax_table::install(&into);
    tabs::install(&into);
    terminals::install(&into);
    text_scale::install(&into);
    fonts::install(&into);
    frames::install(&into);
    theme::install(&into);
    undo::install(&into);
    verbs::install(&into);
    virtual_text::install(&into);
    visual_lines::install(&into);
    window_configuration::install(&into);
    windows::install(&into);
    workers::install(&into);
}
