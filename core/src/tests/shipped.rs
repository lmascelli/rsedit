//! What the editor ships, read from where it is defined: the modules the
//! default init.lisp loads, the manual pages in `man/`, and the names the
//! editor adds to its Lisp.
//!
//! Tests take these from here rather than keeping lists of their own.
//!
//! Design: `doc/architettura-editor.typ, <test-documentazione>`.
use crate::buffer::gap_buffer::GapBuffer;
use crate::editor::boot::DEFAULT_INIT_LISP;
use crate::editor::{EditorState, MODULE_KINDS};
use risp::{Env, LispExp, Parser, eval};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

type Ctx = EditorState<GapBuffer>;

/// The module the default init.lisp loads everything else through.
const DEFAULT_CONFIGURATION: &str = "default-configuration";

/// Returns the modules the default init.lisp loads, in its order: what it
/// requires, and, in place of `default-configuration`, the modules that one
/// loads, then itself, for the settings it makes.
pub(crate) fn default_modules() -> Vec<String> {
    let mut modules = Vec::new();
    for name in DEFAULT_INIT_LISP
        .lines()
        .filter_map(|line| line.trim_start().strip_prefix("(require '"))
        .filter_map(|rest| rest.split(')').next())
    {
        if name == DEFAULT_CONFIGURATION {
            modules.extend(configuration_modules());
        }
        modules.push(name.to_string());
    }
    modules
}

/// Returns the bootstrap features followed by the declared packages.
fn configuration_modules() -> Vec<String> {
    let source = module_source(DEFAULT_CONFIGURATION);
    let mut parser = Parser::new(&source);
    let declarations = loop {
        let form: LispExp<Ctx> = parser
            .next()
            .expect("default-configuration declares its modules");
        if let LispExp::Form(items) = form
            && matches!(items.first(), Some(LispExp::Symbol(name)) if name.as_str() == "default-configuration--load")
        {
            break items;
        }
    };
    let [_, LispExp::Form(bootstrap), packages @ ..] = &declarations[..] else {
        panic!("expected a bootstrap feature list in default-configuration");
    };
    let mut names: Vec<_> = bootstrap
        .iter()
        .map(|feature| match feature {
            LispExp::Symbol(name) => name.to_string(),
            _ => panic!("expected a bootstrap feature, got {feature:?}"),
        })
        .collect();
    for form in packages {
        let LispExp::Form(items) = form else {
            panic!("expected a use-package declaration, got {form:?}");
        };
        let [LispExp::Symbol(keyword), LispExp::Symbol(name), ..] = &items[..] else {
            panic!("expected a use-package declaration, got {form:?}");
        };
        assert_eq!(keyword.as_str(), "use-package", "unexpected form {form:?}");
        names.push(name.to_string());
    }
    names
}

/// Returns every module the editor ships, as (kind, name), sorted: the
/// `.lisp` files of the directories of `core/lisp`.
pub(crate) fn shipped_modules() -> Vec<(String, String)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("lisp");
    let mut modules = Vec::new();
    for kind in MODULE_KINDS {
        let dir = root.join(kind);
        for entry in
            std::fs::read_dir(&dir).unwrap_or_else(|why| panic!("{}: {why}", dir.display()))
        {
            let path = entry.expect("a directory entry").path();
            if path
                .extension()
                .is_some_and(|extension| extension == "lisp")
            {
                let name = path.file_stem().expect("a module has a name");
                modules.push((kind.to_string(), name.to_string_lossy().into_owned()));
            }
        }
    }
    modules.sort();
    modules
}

/// Returns the source of the shipped module NAME.
///
/// # Panics
///
/// When no directory of `core/lisp` has a `NAME.lisp`.
pub(crate) fn module_source(name: &str) -> String {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("lisp");
    MODULE_KINDS
        .iter()
        .find_map(|kind| std::fs::read_to_string(root.join(kind).join(format!("{name}.lisp"))).ok())
        .unwrap_or_else(|| panic!("{name}.lisp is in none of core/lisp/{MODULE_KINDS:?}"))
}

/// Loads the module that makes `auto-revert-mode`, and those it needs, into
/// ENV: what a test of the file watcher starts from, since the watcher looks
/// only at the buffers with the mode on.
///
/// # Panics
///
/// When one of them does not parse or fails to load, naming it.
pub(crate) fn load_auto_revert(env: &Arc<Env<Ctx>>, ctx: &Ctx) {
    for name in ["commands", "debug", "auto-revert"] {
        let source = module_source(name);
        let ast = Parser::new(&format!("(progn {source})"))
            .next()
            .unwrap_or_else(|why| panic!("{name}.lisp must parse: {why:?}"));
        eval(&ast, env.clone(), ctx).unwrap_or_else(|why| panic!("loading {name}.lisp: {why:?}"));
    }
}

/// Loads every module the default init.lisp loads into ENV, in its order.
///
/// # Panics
///
/// When a module does not parse or fails to load, naming it. `eval-file`
/// would log the failure and go on, which is what makes it worth a test.
pub(crate) fn load_default_modules(env: &Arc<Env<Ctx>>, ctx: &Ctx) {
    for name in default_modules() {
        let source = module_source(&name);
        let ast = Parser::new(&format!("(progn {source})"))
            .next()
            .unwrap_or_else(|why| panic!("{name}.lisp must parse: {why:?}"));
        eval(&ast, env.clone(), ctx).unwrap_or_else(|why| panic!("loading {name}.lisp: {why:?}"));
    }
}

/// Returns the directory of the manual pages, `man/` at the project root.
pub(crate) fn man_directory() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("man")
}

/// A manual page, and its category: the directory of `man/` it is installed in.
pub(crate) struct ManPage {
    pub(crate) category: String,
    pub(crate) name: String,
    pub(crate) text: String,
}

/// Returns the names of the directories of `man/`, sorted: the categories the
/// pages are kept in.
pub(crate) fn man_categories() -> Vec<String> {
    let dir = man_directory();
    let mut categories: Vec<String> = std::fs::read_dir(&dir)
        .unwrap_or_else(|why| panic!("{}: {why}", dir.display()))
        .map(|entry| entry.expect("a directory entry").path())
        .filter(|path| path.is_dir())
        .map(|path| {
            path.file_name()
                .expect("a category has a name")
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    categories.sort();
    categories
}

/// Returns every manual page with its category, sorted by name: the `.txt`
/// files of the directories of `man/`, which are what the build installs, and
/// the page of the modules written in C, which is Risp's own and the home of
/// the functions the editor loads them with.
pub(crate) fn categorized_man_pages() -> Vec<ManPage> {
    let mut pages = vec![ManPage {
        category: "lisp".into(),
        name: "risp-modules".into(),
        text: risp::module::MANUAL.into(),
    }];
    for category in man_categories() {
        let dir = man_directory().join(&category);
        for entry in
            std::fs::read_dir(&dir).unwrap_or_else(|why| panic!("{}: {why}", dir.display()))
        {
            let path = entry.expect("a directory entry").path();
            if path.extension().is_some_and(|extension| extension == "txt") {
                let name = path.file_stem().expect("a page has a name");
                pages.push(ManPage {
                    category: category.clone(),
                    name: name.to_string_lossy().into_owned(),
                    text: std::fs::read_to_string(&path)
                        .unwrap_or_else(|why| panic!("{}: {why}", path.display())),
                });
            }
        }
    }
    pages.sort_by(|a, b| a.name.cmp(&b.name));
    pages
}

/// The page the build makes from the interpreter's own index of its
/// functions, which is not in `man/`, and the category it is installed in.
pub(crate) const BUILT_PAGE: &str = "risp-base-index";
pub(crate) const BUILT_PAGE_CATEGORY: &str = "reference";

/// Returns the text of the manual page NAME.
///
/// # Panics
///
/// When no directory of `man/` has a `NAME.txt`.
pub(crate) fn man_page(name: &str) -> String {
    categorized_man_pages()
        .into_iter()
        .find(|page| page.name == name)
        .unwrap_or_else(|| panic!("{name}.txt is in no directory of man/"))
        .text
}

/// Returns every manual page as (name, text), sorted by name.
pub(crate) fn man_pages() -> Vec<(String, String)> {
    categorized_man_pages()
        .into_iter()
        .map(|page| (page.name, page.text))
        .collect()
}

/// Returns the functions and macros ENV has that the bare Lisp does not:
/// the editor's primitives and what its modules define.
pub(crate) fn editor_functions(env: &Arc<Env<Ctx>>) -> Vec<String> {
    let base = Env::<Ctx>::new_root();
    risp::setup_base_env(base.clone());
    let lisp: std::collections::BTreeSet<String> = base
        .function_names()
        .into_iter()
        .chain(base.macro_names())
        .collect();
    let mut names: Vec<String> = env
        .function_names()
        .into_iter()
        .chain(env.macro_names())
        .filter(|name| !lisp.contains(name))
        .collect();
    names.sort();
    names.dedup();
    names
}

/// Returns the variables the default modules define with `defvar` or
/// `defconst`, as (module, name).
pub(crate) fn module_variables() -> Vec<(String, String)> {
    let mut defined = Vec::new();
    for module in default_modules() {
        for line in module_source(&module).lines() {
            let line = line.trim_start();
            for opener in ["(defvar ", "(defconst "] {
                if let Some(rest) = line.strip_prefix(opener) {
                    let name: String = rest
                        .chars()
                        .take_while(|c| !c.is_whitespace() && *c != ')')
                        .collect();
                    if !name.is_empty() {
                        defined.push((module.clone(), name));
                    }
                }
            }
        }
    }
    defined
}

/// Whether NAME is private by convention: a `--` in it.
pub(crate) fn is_private(name: &str) -> bool {
    name.contains("--")
}

/// Returns the names in a list in `doc_exceptions/`: one per line, with
/// blank lines and `#` comments skipped.
pub(crate) fn exceptions(list: &str) -> Vec<String> {
    list.lines()
        .map(|line| line.split('#').next().unwrap_or("").trim())
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect()
}

/// Returns the names TEXT quotes the way Emacs does, `name': a Lisp symbol
/// of two characters or more, starting with a lower-case letter or `*`.
///
/// Keys (`C-g', `q') and forms (`(yield)') are not names and are skipped.
pub(crate) fn quoted_names(text: &str) -> Vec<String> {
    let mut names = Vec::new();
    for (index, _) in text.match_indices('`') {
        let after = &text[index + 1..];
        let Some(end) = after.find(|c: char| c == '\'' || c == '`' || c.is_whitespace()) else {
            continue;
        };
        let name = &after[..end];
        let symbol = name.chars().count() >= 2
            && name.starts_with(|c: char| c.is_ascii_lowercase() || c == '*')
            && name
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "*+!?<>=/-".contains(c));
        if after[end..].starts_with('\'') && symbol {
            names.push(name.to_string());
        }
    }
    names
}

/// Returns every name the editor in ENV can be asked about: its functions,
/// macros and variables, and the manual pages, modules, faces, themes,
/// hooks and scheduler options by name.
pub(crate) fn known_names(env: &Arc<Env<Ctx>>, ctx: &Ctx) -> BTreeSet<String> {
    let mut known: BTreeSet<String> = env
        .function_names()
        .into_iter()
        .chain(env.macro_names())
        .chain(env.variable_names())
        .collect();
    known.extend(man_pages().into_iter().map(|(name, _)| name));
    known.insert(BUILT_PAGE.to_string());
    known.extend(default_modules());
    let listed = |src: &str| -> Vec<String> {
        let ast = Parser::new(src).next().expect("the form must parse");
        let answer = eval(&ast, env.clone(), ctx).unwrap_or_else(|why| panic!("{src}: {why:?}"));
        answer
            .iter()
            .map(|item| match item {
                LispExp::String(text) => text.to_string(),
                LispExp::Symbol(name) => name.to_string(),
                other => format!("{other:?}"),
            })
            .collect()
    };
    known.extend(listed("(list-faces)"));
    known.extend(listed("(available-themes)"));
    known.extend(listed("(all-hooks)"));
    // A property list: the names are every other item.
    known.extend(listed("(work-options)").into_iter().step_by(2));
    known
}
