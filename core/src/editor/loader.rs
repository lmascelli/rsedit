//! The loader's half of the facade: finding a module in `lisp-path`,
//! evaluating a file, `require` and `provide`, calling what waited for a
//! feature, and finding the plugins.
//!
//! Design: `doc/architettura-editor.typ, <moduli-lisp>`.

use super::boot::top_level;
use super::*;
use crate::managers::Plugin;
use risp::{ParserError, SourceMap};
use std::path::{Component, Path};

/// The directories the editor's modules are kept in, by kind, in the order
/// `lisp-path` lists them: `lisp/base` and the others in the data
/// directory, `core/lisp/base` and the others in the source.
pub(crate) const MODULE_KINDS: [&str; 3] = ["base", "features", "languages"];

/// The file in a plugin's directory that says what the plugin is.
pub(crate) const PLUGIN_DESCRIPTOR: &str = "plugin.lisp";

/// Returns whether NAME names a module rather than a file: no `/`, `\` or `.`
/// in it, so that it is looked for in `lisp-path` as NAME.lisp.
fn is_bare(name: &str) -> bool {
    !name.contains(['/', '\\', '.'])
}

/// A top-level declaration, before the editor's defining macros expand.
/// Do not descend into quoted data, conditional branches or macro templates.
enum Declaration<'a, B: BufferTrait> {
    Function(&'a str),
    Macro(&'a str),
    Command(&'a str, Option<ELispExp<B>>),
}

impl<'a, B: BufferTrait> Declaration<'a, B> {
    fn read(items: &'a [ELispExp<B>], root: &Env<EditorState<B>>) -> Option<Self> {
        let [ELispExp::Symbol(head), ELispExp::Symbol(name), ..] = items else {
            return None;
        };
        match head.as_str() {
            "defun" | "defkernel" => Some(Self::Function(name)),
            "defmacro" => Some(Self::Macro(name)),
            "defcommand" | "define-minor-mode" | "define-globalized-minor-mode" => {
                Some(Self::Command(name, root.get_function(name)))
            }
            _ => None,
        }
    }

    /// The new binding, provided the declaration actually installed one.
    fn binding(self, root: &Env<EditorState<B>>) -> Option<ELispExp<B>> {
        match self {
            Self::Function(name) => root.get_function(name),
            Self::Macro(name) => root.get_macro(name),
            Self::Command(name, old) => {
                // A redefined command macro might leave an existing function alone.
                let new = root.get_function(name)?;
                if old.as_ref() == Some(&new) {
                    None
                } else {
                    Some(new)
                }
            }
        }
    }
}

impl<B: BufferTrait> EditorState<B> {
    /// Returns the directories of the variable NAME, such as `lisp-path`, read
    /// from ENV: none when it is unbound, and `None` when it is not a list. An
    /// element that is not a string is logged and skipped.
    pub(super) fn path_variable(&self, name: &str, env: &Arc<Env<Self>>) -> Option<Vec<String>> {
        let mut dirs = vec![];
        if let Some(list) = env.get_variable(name) {
            if !list.is_nil() && !matches!(list, ELispExp::Cons(_)) {
                self.log_diagnostic(&format!("Variable {name} is not a list of paths"));
                return None;
            }
            for item in list.iter() {
                if let ELispExp::String(path) = &item {
                    dirs.push(path.to_string());
                } else {
                    self.log_diagnostic(&format!("Element in {name} is not a path {item:?}"));
                }
            }
        }
        Some(dirs)
    }

    /// Returns FILE in the first of DIRS that has it, or `None`.
    ///
    /// One in a later directory as well is shadowed, and the log says so:
    /// a file of the person's own in place of one the editor ships is what
    /// they meant, but a stale copy is not, and only the log can tell them.
    pub(super) fn first_with(&self, file: &str, dirs: &[impl AsRef<Path>]) -> Option<PathBuf> {
        let mut found = dirs
            .iter()
            .map(|dir| dir.as_ref().join(file))
            .filter(|path| path.is_file());
        let first = found.next()?;
        if let Some(shadowed) = found.next() {
            self.log_diagnostic(&format!(
                "[INFO] {} shadows {}",
                first.display(),
                shadowed.display()
            ));
        }
        Some(first)
    }

    /// Evaluates the Lisp file FILE, and returns a list holding the value of
    /// its last form, or the first error its evaluation raised.
    ///
    /// FILE is a path, absolute or relative; when there is no such file and
    /// FILE is a bare name, with no `/`, `\` or `.`, it is `FILE.lisp` in the
    /// first directory of `lisp-path`, read from ENV, that has one. A file not
    /// found, or not read, is logged, and the answer is nil. The file is
    /// evaluated at the root of ENV's chain, as `top_level` finds it, wherever
    /// the call comes from: a module loaded inside a function, or with `M-:`,
    /// defines what `init.lisp` would. It is evaluated whether or not it has
    /// been before: `require` is what loads once.
    pub fn eval_file(
        &self,
        file: &str,
        env: Arc<Env<Self>>,
    ) -> Result<ELispExp<B>, EvalError<EditorState<B>>> {
        // First, FILE as a path, read in the working directory as any name
        // the user writes.
        let as_path = self.expand_path(file);
        let (path, content) = match std::fs::read_to_string(&as_path) {
            Ok(content) => (PathBuf::from(as_path), content),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                // A name with a separator or a dot was meant as a path; a bare
                // one is looked for in `lisp-path`.
                if !is_bare(file) {
                    self.log_diagnostic(&format!(
                        "[ERROR] eval_file {file} is not a valid script name"
                    ));
                    return Ok(ELispExp::nil());
                }
                let Some(dirs) = self.path_variable(LISP_PATH, &env) else {
                    return Ok(ELispExp::nil());
                };
                match self
                    .first_with(&format!("{file}.lisp"), &dirs)
                    .and_then(|path| Some((path.clone(), std::fs::read_to_string(path).ok()?)))
                {
                    Some(found) => found,
                    None => {
                        self.log_diagnostic(&format!(
                            "[ERROR] eval_file {file}.lisp was not found in lisp_path"
                        ));
                        return Ok(ELispExp::nil());
                    }
                }
            }
            Err(err) => {
                self.log_diagnostic(&format!("[ERROR] Failed eval file {file} {:?}", err));
                return Ok(ELispExp::nil());
            }
        };
        self.eval_source(&path, &content, &env)
    }

    /// Evaluates CONTENT, the text of the file PATH, at the root of ENV's
    /// chain, and returns a list holding the value of its last form.
    ///
    /// PATH is what a `provide` in it is recorded as coming from. The line
    /// ends of Windows are read as `\n`, as they are when the file is
    /// visited: a string over several lines, such as a script handed to a
    /// shell, is the same whatever system the file was written on.
    ///
    /// # Errors
    ///
    /// The first error a form raises, the forms before it evaluated; or, when
    /// a form does not parse, an error naming the file and the line after
    /// which it begins, the forms before it evaluated too.
    fn eval_source(
        &self,
        path: &Path,
        content: &str,
        env: &Arc<Env<Self>>,
    ) -> Result<ELispExp<B>, EvalError<EditorState<B>>> {
        let content = &content.replace("\r\n", "\n");
        let _command = self.begin_command();
        self.loader_mut(|loader| loader.enter_file(path.to_path_buf()));
        let value = self.eval_forms(path, content, env);
        self.loader_mut(|loader| loader.leave_file());
        Ok(ELispExp::proper_list(vec![value?]))
    }

    /// Reads the forms of CONTENT one at a time and evaluates each before
    /// reading the next, as Emacs' `load` does, and returns the value of the
    /// last, nil when there is none.
    ///
    /// One at a time, not wrapped whole in a `progn`: there a closing
    /// parenthesis too many ended the file early, one too few, or a comment
    /// with no newline at its end, made it unreadable, and in either case
    /// nothing said so. Here a form that does not parse is an error that says
    /// where, and the forms before it have been evaluated.
    fn eval_forms(
        &self,
        path: &Path,
        content: &str,
        env: &Arc<Env<Self>>,
    ) -> Result<ELispExp<B>, EvalError<EditorState<B>>> {
        let map = Arc::new(SourceMap::default());
        // A relative lisp-path entry was read relative to the process, whereas
        // find-file would resolve it relative to the help buffer.
        let absolute = std::path::absolute(path).ok();
        let file = absolute.as_deref().unwrap_or(path).to_string_lossy();
        let mut parser = Parser::with_source_map(content, map.clone(), &file, 1);
        let root = top_level(env);
        let mut last = ELispExp::nil();
        // The line the last form read ends on: where the next one begins,
        // near enough to find a missing or a stray parenthesis.
        let mut read_to = 0;
        loop {
            match parser.next() {
                Ok(form) => {
                    let mut definition = None;
                    if let ELispExp::Form(items) = &form
                        && let Some(at) = map.locate(items)
                    {
                        read_to = at.end_line;
                        definition = Declaration::read(items, &root).map(|decl| (decl, at));
                    }
                    last = eval(&form, root.clone(), self)?;
                    if let Some((decl, at)) = definition
                        && let Some(ELispExp::Lambda(lambda)) = decl.binding(&root)
                    {
                        self.loader_mut(|loader| loader.record_definition(&lambda, at));
                    }
                }
                // The end of the text, not an error.
                Err(ParserError::VoidExp) => return Ok(last),
                Err(why) => {
                    return Err(EvalError::RuntimeMessage(syntax_error(path, read_to, &why)));
                }
            }
        }
    }

    /// Loads the feature NAME unless it is loaded already, and returns NAME as
    /// a symbol; or nil, logged, when there is no file to load it from.
    ///
    /// The file is FILE when given, a path or a bare name, and NAME otherwise;
    /// a bare name is NAME.lisp in the first directory of `lisp-path` that
    /// has one, as for [`Self::eval_file`]. It is evaluated as `eval_file`
    /// evaluates, and must `provide` NAME.
    ///
    /// # Errors
    ///
    /// When NAME is being required already, further out: a cycle. When the
    /// file cannot be read or does not parse, raises an error, which is
    /// returned, or did not provide NAME. A failure is recorded against NAME, and the features first
    /// provided since the `require` began are in force no longer.
    pub(crate) fn require(
        &self,
        name: &str,
        file: Option<&str>,
        env: &Arc<Env<Self>>,
    ) -> Result<ELispExp<B>, EvalError<EditorState<B>>> {
        if self.loader(|loader| loader.is_loaded(name)) {
            return Ok(ELispExp::symbol(name.into()));
        }
        let wanted = file.unwrap_or(name);
        let path = if is_bare(wanted) {
            self.path_variable(LISP_PATH, env)
                .and_then(|dirs| self.first_with(&format!("{wanted}.lisp"), &dirs))
        } else {
            Some(PathBuf::from(wanted)).filter(|path| path.is_file())
        };
        let Some(path) = path else {
            self.log_diagnostic(&format!(
                "[ERROR] require {name}: no {wanted}{} in lisp-path",
                if is_bare(wanted) { ".lisp" } else { "" }
            ));
            return Ok(ELispExp::nil());
        };
        let mark = self
            .loader_mut(|loader| loader.begin_require(name, path.clone()))
            .map_err(|chain| {
                EvalError::RuntimeMessage(format!("Recursive require: {}", chain.join(" -> ")))
            })?;
        let outcome = std::fs::read_to_string(&path)
            .map_err(|why| {
                EvalError::RuntimeMessage(format!("Cannot read {}: {why}", path.display()))
            })
            .and_then(|content| self.eval_source(&path, &content, env).map(|_| ()))
            .and_then(|()| {
                if self.loader(|loader| loader.is_loaded(name)) {
                    Ok(())
                } else {
                    Err(EvalError::RuntimeMessage(format!(
                        "Loading {} did not provide {name}",
                        path.display()
                    )))
                }
            });
        let failure = outcome.as_ref().err().map(|why| format!("{why:?}"));
        if let Some(why) = &failure {
            self.log_diagnostic(&format!("[ERROR] require {name}: {why}"));
        }
        self.loader_mut(|loader| loader.end_require(name, mark, failure));
        outcome.map(|()| ELispExp::symbol(name.into()))
    }

    /// Records the feature NAME as provided, from the file being evaluated,
    /// and calls what was waiting for it, in the order it was added, with no
    /// arguments. One that fails is logged, and the others are still called.
    pub(crate) fn provide(&self, name: &str, env: &Arc<Env<Self>>) {
        let waiting = self.loader_mut(|loader| loader.provide(name));
        for function in waiting {
            if let Err(why) = call_callable(&function, &[], top_level(env), self) {
                self.log_diagnostic(&format!("[ERROR] After loading {name}: {why:?}"));
            }
        }
    }

    /// Calls FUNCTION, with no arguments, once the feature NAME is provided,
    /// and returns nil; or, when it is already, calls it now and returns its
    /// value.
    pub(crate) fn eval_after_load(
        &self,
        name: &str,
        function: ELispExp<B>,
        env: &Arc<Env<Self>>,
    ) -> Result<ELispExp<B>, EvalError<EditorState<B>>> {
        match self.loader_mut(|loader| loader.after_load(name, function)) {
            Some(function) => call_callable(&function, &[], top_level(env), self),
            None => Ok(ELispExp::nil()),
        }
    }
}

impl<B: BufferTrait> EditorState<B> {
    /// Returns the plugins in ROOT, sorted by name: each a directory of it
    /// with a [`PLUGIN_DESCRIPTOR`] that reads as one. A directory passed
    /// over is logged, with why.
    ///
    /// The descriptor is read as data, never evaluated: what it says is known
    /// without running anything of the plugin's.
    pub(crate) fn find_plugins(&self, root: &Path) -> Vec<Plugin> {
        let Ok(entries) = std::fs::read_dir(root) else {
            return Vec::new();
        };
        let mut plugins = Vec::new();
        for entry in entries.flatten() {
            let directory = entry.path();
            if !directory.is_dir() {
                continue;
            }
            let descriptor = directory.join(PLUGIN_DESCRIPTOR);
            let read = std::fs::read_to_string(&descriptor)
                .map_err(|why| why.to_string())
                .and_then(|text| read_descriptor::<B>(&text, &directory));
            match read {
                Ok(plugin) => plugins.push(plugin),
                Err(why) => self.log_diagnostic(&format!(
                    "[ERROR] Plugin {} passed over: {why}",
                    directory.display()
                )),
            }
        }
        plugins.sort_by(|a, b| a.name.cmp(&b.name));
        plugins
    }
}

/// Returns the plugin TEXT describes, a descriptor found in DIRECTORY:
/// `(define-plugin NAME :version "0.1" :requires (dired) :manuals ("man/foo.txt"))`,
/// NAME the directory's own name, and each keyword optional.
fn read_descriptor<B: BufferTrait>(text: &str, directory: &Path) -> Result<Plugin, String> {
    let form: ELispExp<B> = Parser::new(text)
        .next()
        .map_err(|why| format!("{PLUGIN_DESCRIPTOR} does not parse: {why:?}"))?;
    // A list as read is a `Form`, not a chain of conses: `args::list` reads
    // both.
    let items = crate::primitives::args::list(&form);
    let symbol = |exp: &ELispExp<B>| match exp {
        ELispExp::Symbol(name) => Some(name.to_string()),
        _ => None,
    };
    let string = |exp: &ELispExp<B>| match exp {
        ELispExp::String(text) => Some(text.to_string()),
        _ => None,
    };
    if items.first().and_then(symbol).as_deref() != Some("define-plugin") {
        return Err(format!(
            "{PLUGIN_DESCRIPTOR} is not a (define-plugin NAME ...)"
        ));
    }
    let name = items
        .get(1)
        .and_then(symbol)
        .ok_or_else(|| "define-plugin has no NAME".to_string())?;
    let own = directory
        .file_name()
        .map(|own| own.to_string_lossy().into_owned());
    if own.as_deref() != Some(name.as_str()) {
        return Err(format!(
            "it calls itself {name}, in a directory named otherwise"
        ));
    }
    let mut plugin = Plugin {
        name,
        version: None,
        requires: Vec::new(),
        description: None,
        manuals: Vec::new(),
        directory: directory.to_path_buf(),
    };
    let mut rest = items[2..].iter();
    while let Some(key) = rest.next() {
        let value = rest.next().ok_or_else(|| format!("{key:?} has no value"))?;
        match symbol(key).as_deref() {
            Some(":version") => plugin.version = string(value),
            Some(":description") => plugin.description = string(value),
            Some(":requires") => {
                plugin.requires = crate::primitives::args::list(value)
                    .iter()
                    .filter_map(symbol)
                    .collect()
            }
            Some(":manuals") => {
                if !value.is_nil() && !matches!(value, ELispExp::Form(_)) {
                    return Err(":manuals must be a list of relative file names".into());
                }
                for item in crate::primitives::args::list(value) {
                    let file = string(&item)
                        .ok_or_else(|| ":manuals entries must be strings".to_string())?;
                    let path = Path::new(&file);
                    if path.file_name().is_none()
                        || !path
                            .components()
                            .all(|part| matches!(part, Component::Normal(_) | Component::CurDir))
                    {
                        return Err(format!(
                            ":manuals entry {file:?} must name a file inside the plugin"
                        ));
                    }
                    plugin.manuals.push(file);
                }
            }
            // Unknown keys are left for what a later editor may read.
            _ => {}
        }
    }
    Ok(plugin)
}

/// Returns what to say of a form of the file PATH that does not parse: the
/// reader's complaint, WHY, in words where it is a common one, and where the
/// form begins -- after line READ_TO, where the last form read ends, or at
/// the start of the file.
fn syntax_error(path: &Path, read_to: u32, why: &ParserError) -> String {
    let what = match why {
        ParserError::UnbalancedRParen => "a ) that closes nothing".to_string(),
        ParserError::UnbalancedRSquared => "a ] that closes nothing".to_string(),
        ParserError::UnbalancedRBracket => "a } that closes nothing".to_string(),
        ParserError::UnclosedList => "a ( that is never closed".to_string(),
        ParserError::UnclosedString => "a string that is never closed".to_string(),
        ParserError::UnclosedVector => "a [ that is never closed".to_string(),
        ParserError::UnclosedMap => "a { that is never closed".to_string(),
        other => format!("{other:?}"),
    };
    let at = if read_to == 0 {
        "in its first form".to_string()
    } else {
        format!("in the form after line {read_to}")
    };
    format!("{} does not parse: {what}, {at}", path.display())
}
