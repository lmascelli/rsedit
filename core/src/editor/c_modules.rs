//! Modules written in C: where `module-load` looks for one, and what unloads
//! them as the editor exits. Loading and unloading are Risp's own,
//! `risp::module`.
//!
//! Design: `doc/architettura-editor.typ, <moduli-c>`.
use super::boot::top_level;
use super::work::KILL_EDITOR_HOOK;
use super::*;
use crate::paths::shipped_data_dir;
use std::env::consts::DLL_SUFFIX;

/// The folder of the modules written in C, in the data directory and in that
/// of each plugin.
pub(crate) const C_MODULES: &str = "modules";

/// The function that is on [`KILL_EDITOR_HOOK`] from the start, where it runs
/// after every other.
pub(crate) const UNLOAD_ALL: &str = "module-unload-all";

impl<B: BufferTrait> EditorState<B> {
    /// Gives Lisp `module-load` and the functions beside it, in ENV, the root,
    /// and puts [`UNLOAD_ALL`] on [`KILL_EDITOR_HOOK`].
    ///
    /// Before `init.lisp`, which may load a module, and may take the function
    /// off the hook. On the thread of the commands: the modules belong to the
    /// one that calls this.
    pub(super) fn install_c_modules(&self, env: &Arc<Env<Self>>) {
        // Weak: the function is in the environment it reads.
        let root = Arc::downgrade(env);
        let directories = move |name: &str, state: &Self| {
            root.upgrade()
                .map_or_else(Vec::new, |env| state.c_module_directories(name, &env))
        };
        // SAFETY: the folders are for the person's own programs, as those in
        // their PATH, and Risp refuses one that every user can write. The Lisp
        // that can change `module-path` can already run any program.
        unsafe { risp::module::install(env, directories) };
        self.add_global_hook(KILL_EDITOR_HOOK, ELispExp::symbol(UNLOAD_ALL.into()));
    }

    /// Returns the directories the module NAME is looked for in, in order:
    /// those of `module-path`, read from ENV; the person's own folder; that of
    /// each plugin. The log says when one of them shadows another.
    pub(crate) fn c_module_directories(&self, name: &str, env: &Arc<Env<Self>>) -> Vec<PathBuf> {
        let named = self.path_variable(MODULE_PATH, env).unwrap_or_default();
        let mut dirs: Vec<PathBuf> = named.into_iter().map(PathBuf::from).collect();
        // Absolute, even where a variable names the data directory otherwise:
        // Risp refuses a path that is not, as one in `module-path` may be.
        let fixed = |dir: PathBuf| std::path::absolute(dir.join(C_MODULES)).ok();
        dirs.extend(shipped_data_dir().and_then(fixed));
        self.loader(|loader| {
            let plugins = loader.plugins().iter();
            dirs.extend(plugins.filter_map(|plugin| fixed(plugin.directory.clone())));
        });
        // Risp takes the first as well.
        self.first_with(&format!("{name}{DLL_SUFFIX}"), &dirs);
        dirs
    }

    /// Unloads every module written in C, the last one loaded first. One that
    /// cannot be is logged, and the others still go.
    pub(crate) fn unload_c_modules(&self, env: &Arc<Env<Self>>) {
        let root = top_level(env);
        let call = |name: &str, args: &[ELispExp<B>]| {
            call_callable(&ELispExp::symbol(name.into()), args, root.clone(), self)
        };
        let unloaded = call("module-list", &[]).map(|names| {
            for name in names.iter() {
                if let Err(why) = call("module-unload", std::slice::from_ref(&name)) {
                    self.log_diagnostic(&format!("[ERROR] Unloading {name:?}: {why:?}"));
                }
            }
        });
        if let Err(why) = unloaded {
            self.log_diagnostic(&format!("[ERROR] Unloading the C modules: {why:?}"));
        }
    }
}
