//! Bringing an editor into being: its first state, the Lisp environment wired
//! to it, the settings with their first values, and the configuration loaded.
//!
//! Design: `doc/architettura-editor.typ, <avvio>`.

use super::c_modules::C_MODULES;
use super::*;
use crate::paths::{AppDir, CACHE_DIR, CONFIG_DIR, DATA_DIR, DirOptions, STATE_DIR, app_dir};

/// What the echo area says when the editor starts, until something has more
/// to say.
pub(crate) const WELCOME: &str = "Welcome to rsedit";

/// The `init.lisp` the editor writes for somebody who has none.
///
/// `require` lines and settings, and nothing that needs a macro: the modules
/// it loads are what define the macros, and without one -- none in a test's
/// editor, a module taken out -- a form using it is an ordinary
/// call, which fails and takes the editor down with it. A command belongs in a
/// module, or in Rust.
///
/// A raw string, where a backslash is a backslash: Lisp written here with the
/// escapes of an ordinary string literal reaches the parser with them still
/// in, and fails only when the command it is in runs. A named constant, so
/// that a test can evaluate it, in a bare environment, as it is written to be.
pub(crate) const DEFAULT_INIT_LISP: &str = r#";; rsedit init.lisp
;; Add your configuration here.
;;
;; The line below loads the editor as it comes: every module it ships, and the
;; settings it starts with. What it loads, and why, is in
;; default-configuration.lisp; see the `configuration' manual page.
;;
;; To leave modules out, name them first. A module that one still loaded needs
;; is loaded anyway.
;; (setq default-configuration-skip '(vim cmake-mode))
(require 'default-configuration)

;; Your settings go below, after the line above, so that its own do not
;; replace them.
"#;

/// Evaluates the user's init.lisp at PATH, and answers whether all of it was.
///
/// An error stops what is left of the file, a module it requires included, as
/// in Emacs, and not the editor: one that does not start leaves nothing to
/// correct the file with. It is said in the echo area, where it is seen at
/// once, and in the log, which keeps it for the file `main` opens next. What
/// the echo area advises is a command written in Rust: no module may have
/// been loaded yet.
///
/// A PATH that is not UTF-8, which `eval_file` cannot be given, is said the
/// same way, and none of the file is evaluated.
pub(crate) fn load_init<B: BufferTrait>(
    editor_state: &EditorState<B>,
    env: &Arc<Env<EditorState<B>>>,
    path: &std::path::Path,
) -> bool {
    let Some(file) = path.to_str() else {
        editor_state.log_diagnostic(&format!(
            "[ERROR] {} not loaded: its path is not valid UTF-8",
            path.display()
        ));
        editor_state.set_echo_message(
            "init.lisp not loaded: its path is not valid UTF-8 -- the log has more",
        );
        return false;
    };
    let Err(why) = editor_state.eval_file(file, env.clone()) else {
        return true;
    };
    let backtrace = editor_state.take_backtrace_suffix();
    editor_state.log_diagnostic(&format!(
        "[ERROR] {} stopped at an error: {why:?}{backtrace}",
        path.display()
    ));
    editor_state.set_echo_message(&format!(
        "init.lisp stopped at an error: {why:?} -- M-x find-file to correct it"
    ));
    false
}

/// Returns the editor's WorkManager, which reports to LOG, and whose watchdog
/// writes LOG's file: in manual mode in this crate's tests, with an executor
/// thread everywhere else.
fn work_manager<B: BufferTrait>(log: &Arc<RwLock<Log>>) -> WorkManager<EditorState<B>> {
    let report = {
        let log = log.clone();
        move |line: &str| Log::append(&log, line)
    };
    let work = if cfg!(test) {
        WorkManager::manual(report)
    } else {
        WorkManager::threaded(report)
    };
    // What logs does not write the file: the watchdog does, every turn. See
    // `managers::log`.
    let log = log.clone();
    work.after_watch(move || Log::flush(&log));
    work
}

impl<B: BufferTrait> EditorState<B> {
    /// Returns an editor with the bindings written in Rust, one window showing
    /// `*scratch*`, and the jobs that colour and prescan started, waiting for a
    /// buffer or a grammar to change.
    fn new() -> Self {
        let mut keymaps = Keymap::new();
        fill_default_keymaps(&mut keymaps);

        // Made before the editor, so that the WorkManager's reports can go to
        // it.
        let log = Arc::new(RwLock::new(Log::default()));
        // And the WorkManager before the compartments, so that the topics they
        // emit are its own.
        let work = work_manager(&log);
        let buffers = Buffers::new(work.topic(BUFFER_CHANGED));
        let syntax_changed = work.topic(SYNTAX_CHANGED);
        // Every step may have changed the screen, so every step says so.
        let background_change = Arc::new(work::BackgroundChange::default());
        work.after_step({
            let change = background_change.clone();
            move || change.raise()
        });

        let editor_state = Self {
            file_io: Arc::new(file_io::FileIo::default()),
            locate: Arc::new(locate::Locate::default()),
            file_index: Arc::new(file_index::FileIndex::default()),
            running: Arc::new(AtomicBool::new(true)),
            work,
            background_change,
            buffers: Arc::new(RwLock::new(buffers)),
            echo_message: Arc::new(RwLock::new(EchoMessage::new(WELCOME))),
            modes: Arc::new(RwLock::new(Modes::new(keymaps))),
            grammar_epoch: Arc::new(AtomicU64::new(0)),
            syntax_changed,
            windows: Arc::new(RwLock::new(Windows::default())),
            tabs: Arc::new(RwLock::new(Tabs::default())),
            commands: Arc::new(RwLock::new(Commands::default())),
            shell_commands: Arc::new(AtomicUsize::new(0)),
            shell_commands_asked: Arc::new(std::sync::Mutex::new(Default::default())),
            window_snapshot: Arc::new(std::sync::Mutex::new(None)),
            buffers_closing: Arc::new(std::sync::Mutex::new(Default::default())),
            session_directory: Arc::new(std::sync::Mutex::new(None)),
            change_signals: Arc::new(std::sync::Mutex::new(Vec::new())),
            last_look: Arc::default(),
            session_failing: Arc::default(),
            focused: Arc::new(std::sync::Mutex::new(None)),
            capabilities: Arc::new(std::sync::Mutex::new(Default::default())),
            toggle_maximized: Arc::default(),
            toggle_fullscreen: Arc::default(),
            child_processes: Arc::new(std::sync::Mutex::new(Vec::new())),
            processes: Arc::new(processes::Processes::default()),
            terminals: Arc::new(terminals::Terminals::default()),
            restarts: Arc::new(std::sync::Mutex::new(std::collections::HashMap::new())),
            environment: Arc::new(RwLock::new(std::collections::HashMap::new())),
            current_results: Arc::new(RwLock::new(None)),
            macros: Arc::new(RwLock::new(Macros::default())),
            command_errors: Arc::new(AtomicUsize::new(0)),
            owed: Arc::new(RwLock::new(Vec::new())),
            idle_timers: Arc::default(),
            clock_timers: Arc::default(),
            released: Arc::default(),
            kill_yank: Arc::new(RwLock::new(KillYank::default())),
            pending_keys: Arc::default(),
            fuel: Arc::new(FuelMeter::new(DEFAULT_FUEL)),
            command_fuel: Arc::new(AtomicU32::new(DEFAULT_FUEL)),
            interrupt: Arc::default(),
            id: super::call_stack::new_editor(),
            runtime: Arc::new(RwLock::new(Runtime::new())),
            log,
            history: Arc::new(RwLock::new(History::default())),
            passwords: Arc::default(),
            visits: Arc::new(RwLock::new(Visits::default())),
            connections: Arc::new(RwLock::new(Connections::default())),
            kept_values: Arc::new(RwLock::new(KeptValues::default())),
            menus: Arc::new(RwLock::new(Menus::default())),
            findings: Arc::new(RwLock::new(Findings::default())),
            session_base: Arc::default(),
            loader: Arc::new(RwLock::new(Loader::default())),
            working_directory: Arc::new(RwLock::new(
                crate::paths::starting_directory()
                    .to_string_lossy()
                    .to_string(),
            )),
            kernel_failures: Arc::default(),
        };
        // The executor's copy of the editor, which could not exist before the
        // editor did: a cycle, since the editor holds the WorkManager, which
        // `shutdown` breaks.
        editor_state.work.start(editor_state.clone());
        // Colouring runs from here on, a bounded piece at a time, whenever a
        // buffer or a grammar changes: started with the editor, since a job
        // that waits costs nothing, and one never started costs a file with no
        // colour and nothing saying why.
        // Submitted once, here; one that panics starts itself again, a few
        // times, from its `exit` (`restart_after_panic`).
        editor_state
            .work
            .submit(Highlighter::spec(), Box::new(Highlighter));
        // And the other lexer over the same text: the scan of balanced
        // expressions that `forward-sexp`, the indenter and `syntax-ppss` read,
        // on the same topics. What it has worked out makes a motion cheap, and
        // where it has not got to yet a motion scans from the top.
        editor_state
            .work
            .submit(Prescanner::spec(), Box::new(Prescanner));

        editor_state
    }
}

/// Returns the environment at the root of ENV's chain, where `init.lisp` is
/// evaluated.
///
/// A `defun`, a `defvar` or the `setq` of a new name binds in the environment
/// it is evaluated in, so one evaluated inside a function is that function's,
/// and goes when it returns. What must outlive the call -- a file being
/// loaded, an expression typed at `M-:` -- is evaluated here instead.
pub(crate) fn top_level<B: BufferTrait>(
    env: &Arc<Env<EditorState<B>>>,
) -> Arc<Env<EditorState<B>>> {
    let mut env = env.clone();
    while let Some(parent) = env.parent().cloned() {
        env = parent;
    }
    env
}

/// Whether [`isolate_config_for_tests`] was called: the editors of this
/// process are a test's, and start with none of the editor's own modules in
/// `lisp-path`.
static ISOLATED_FOR_TESTS: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Points this process's configuration, data, cache and state at directories
/// of its own, in the system's temporary directory, once: building an editor
/// in a test then neither writes into the configuration of whoever runs the
/// tests, nor loads their plugins, nor depends on where `HOME` points at that
/// instant, which several tests move.
///
/// And leaves the editor's own modules out of `lisp-path`, so that every test
/// starts with no module loaded, whatever its `init.lisp` requires: a test
/// that wants one loads it, or puts the data directory's folders in
/// `lisp-path` itself. The themes and the pages are written out as for a
/// person, into the data directory of the suite's own.
///
/// Through [`CONFIG_DIR`], [`DATA_DIR`], [`CACHE_DIR`] and [`STATE_DIR`], the
/// doors a person would use, so that the tests go through what `crate::paths`
/// decides.
/// Public for the binary crate's tests, which `cfg(test)` does not reach in a
/// library built as a dependency; hidden from the documentation, since it is
/// scaffolding.
#[doc(hidden)]
pub fn isolate_config_for_tests() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let dir = |what: &str| {
            std::env::temp_dir().join(format!("rsedit-test-{what}-{}", std::process::id()))
        };
        // SAFETY: the environment is one table for the whole process, and a
        // write to it races with any read. So this happens once, and as early
        // as it can -- before the first editor exists, and so before anything
        // has read `RSEDIT_CONFIG_DIR` -- and the values are never changed or
        // removed: one write in the life of the process, and every reader
        // after it sees the same answer. What is left is the race
        // `tests::home_guard` carries too: a thread reading another variable
        // at this instant races with this write, since the table is one.
        unsafe {
            std::env::set_var(CONFIG_DIR, dir("config"));
            std::env::set_var(CACHE_DIR, dir("cache"));
            std::env::set_var(DATA_DIR, dir("data"));
            std::env::set_var(STATE_DIR, dir("state"));
        }
        ISOLATED_FOR_TESTS.store(true, std::sync::atomic::Ordering::Relaxed);
    });
}

/// Sets `lisp-path` and `theme-path` in ENV, each in the order it is
/// searched: the person's own folder under CONFIG, then each plugin's, then
/// the editor's own. The plugins are those under `plugins` in the data
/// directory; they are recorded, and nothing of theirs is loaded. That folder
/// and the one of the modules written in C are made here when they are
/// missing, so that there is a place to install one.
///
/// The editor's own modules, themes and pages are written out into the data
/// directory first, when what is there is not this executable's
/// ([`crate::shipped_data`]). When they cannot be, the log says so, and what
/// is there is used all the same. A test's editor has no module of the
/// editor's in `lisp-path`: see [`isolate_config_for_tests`].
fn set_search_paths<B: BufferTrait>(
    editor_state: &EditorState<B>,
    env: &Arc<Env<EditorState<B>>>,
    config: Option<&std::path::Path>,
) {
    let data = match app_dir(DirOptions {
        dir: AppDir::Data,
        create: true,
    }) {
        Ok(data) => Some(data),
        Err(why) => {
            editor_state.log_diagnostic(&format!(
                "[ERROR] No data directory, for the plugins nor for the editor's own modules: {why}"
            ));
            None
        }
    };
    let plugins = match &data {
        Some(data) => {
            let root = data.join("plugins");
            // The editor starts without them all the same: with none.
            for folder in [&root, &data.join(C_MODULES)] {
                if let Err(why) = std::fs::create_dir_all(folder) {
                    editor_state.log_diagnostic(&format!(
                        "[ERROR] Failed to create the directory {}: {why}",
                        folder.display()
                    ));
                }
            }
            editor_state.find_plugins(&root)
        }
        None => Vec::new(),
    };
    if let Some(data) = &data {
        match crate::shipped_data::ensure_in(data) {
            Ok(true) => editor_state.log_diagnostic(&format!(
                "[INFO] The editor's modules, themes and pages written out into {}",
                data.display()
            )),
            Ok(false) => {}
            Err(why) => editor_state.log_diagnostic(&format!(
                "[ERROR] The editor's modules, themes and pages could not be written out into {}: \
                 {why}. What is there is used; `rsedit --restore-data` writes them again",
                data.display()
            )),
        }
    }
    let plugin_dirs: Vec<PathBuf> = plugins
        .iter()
        .map(|plugin| plugin.directory.clone())
        .collect();
    let (lisp_path, theme_path) = search_paths(
        config,
        &plugin_dirs,
        data.as_deref(),
        !ISOLATED_FOR_TESTS.load(std::sync::atomic::Ordering::Relaxed),
    );
    editor_state.loader_mut(|loader| loader.set_plugins(plugins));
    let list = |paths: Vec<PathBuf>| {
        ELispExp::proper_list(
            paths
                .into_iter()
                .map(|path| ELispExp::string(path.display().to_string()))
                .collect(),
        )
    };
    env.set_variable(LISP_PATH.into(), list(lisp_path));
    env.set_variable(THEME_PATH.into(), list(theme_path));
    env.set_variable(MODULE_PATH.into(), ELispExp::nil());
}

/// Returns `lisp-path` and `theme-path`, each in the order it is searched:
/// the folder of its own under CONFIG, then each of PLUGINS, then the
/// editor's own under DATA -- its modules only with SHIPPED_MODULES.
pub(crate) fn search_paths(
    config: Option<&std::path::Path>,
    plugins: &[PathBuf],
    data: Option<&std::path::Path>,
    shipped_modules: bool,
) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let mut lisp_path: Vec<PathBuf> = config.map(|dir| dir.join("lisp")).into_iter().collect();
    let mut theme_path: Vec<PathBuf> = config.map(|dir| dir.join("themes")).into_iter().collect();
    for plugin in plugins {
        lisp_path.push(plugin.clone());
        theme_path.push(plugin.join("themes"));
    }
    if let Some(data) = data {
        if shipped_modules {
            let shipped = data.join("lisp");
            lisp_path.extend(MODULE_KINDS.iter().map(|kind| shipped.join(kind)));
        }
        theme_path.push(data.join("themes"));
    }
    (lisp_path, theme_path)
}

impl<B: BufferTrait> EditorState<B> {
    /// What the editor does once `init.lisp` and the session are read:
    /// runs `after-init-hook`, then opens FILES, those named on the command
    /// line, one after another, and runs `editor-startup-hook` once the last
    /// has been opened or has failed to (`startup--open-files`). An error is
    /// said in the echo area.
    ///
    /// The names are read in the directory the editor was started in, all of
    /// them, before the hook and the first file: `init.lisp` and each file
    /// opened change the one a name is read in.
    pub fn finish_startup(&self, env: &Arc<Env<Self>>, files: &[String]) {
        let files = files
            .iter()
            .map(|file| ELispExp::string(crate::paths::expand_path_from_start(file)))
            .collect();
        let files = ELispExp::proper_list(files);
        env.set_variable("startup-files".into(), files.clone());
        self.run_hook_with("after-init-hook", &[], HookRun::All, env);
        let open = ELispExp::form(vec![
            ELispExp::symbol("startup--open-files".into()),
            ELispExp::form(vec![ELispExp::symbol("quote".into()), files]),
        ]);
        if let Err(e) = eval(&open, env.clone(), self) {
            self.set_echo_message(&format!(
                "Boot Error: {e:?}{}",
                self.take_backtrace_suffix()
            ));
        }
    }
}

/// Builds an editor and the Lisp environment wired to it, and loads the
/// configuration: the interpreter with every primitive and command, the
/// settings with their first values, `init.lisp` -- written first when there
/// is none -- and the jobs that watch the files and save copies of them.
///
/// The environment must not outlive the editor. An error that evaluating
/// `init.lisp` raised is returned.
pub fn create_global_env<B: BufferTrait>()
-> Result<(EditorState<B>, Arc<Env<EditorState<B>>>), EvalError<EditorState<B>>> {
    // Before anything reads the configuration: see `isolate_config_for_tests`.
    // The binary crate's tests, which `cfg(test)` does not reach here, call it
    // themselves.
    #[cfg(test)]
    isolate_config_for_tests();

    let editor_state = EditorState::new();
    let env = bootstrap_vm(&editor_state)?;

    // Off here, and on in `default-configuration`: see `mouse_mode`.
    env.set_variable(MOUSE_MODE.into(), ELispExp::nil());
    // The same for the menu bar, which takes a row of the terminal.
    env.set_variable(MENU_BAR_MODE.into(), ELispExp::nil());
    // Help at the end of the bar, after the menus of the modes, as in Emacs.
    env.set_variable(
        MENU_BAR_FINAL_ITEMS.into(),
        ELispExp::proper_list(
            DEFAULT_MENU_BAR_FINAL_ITEMS
                .iter()
                .map(|label| ELispExp::string(label.to_string()))
                .collect(),
        ),
    );

    // The blank lines at the end of a buffer cleaned with the blanks at the
    // ends of its lines.
    env.set_variable(
        crate::primitives::verbs::DELETE_TRAILING_LINES.into(),
        ELispExp::t(),
    );

    // Lines sorted by their characters' codes, case and all, as in Emacs.
    env.set_variable(
        crate::primitives::lines::SORT_FOLD_CASE.into(),
        ELispExp::nil(),
    );

    // The comments above a definition left out of narrow-to-defun's part.
    env.set_variable(
        crate::primitives::narrowing::NARROW_TO_DEFUN_INCLUDE_COMMENTS.into(),
        ELispExp::nil(),
    );

    // The line a page ends at: one that starts with a Control-L.
    env.set_variable(
        crate::primitives::narrowing::PAGE_DELIMITER.into(),
        ELispExp::string(crate::primitives::narrowing::DEFAULT_PAGE_DELIMITER.to_string()),
    );

    // The column paragraphs are filled to.
    env.set_variable(
        crate::primitives::fill::FILL_COLUMN.into(),
        ELispExp::number(crate::primitives::fill::DEFAULT_FILL_COLUMN as f64),
    );
    env.set_variable(
        crate::primitives::fill::FILL_SEPARATE_LIST_ITEMS.into(),
        ELispExp::t(),
    );
    env.set_variable(
        crate::primitives::fill::FILL_SEPARATE_COMMENTS.into(),
        ELispExp::nil(),
    );
    env.set_variable(crate::primitives::fill::FILL_COMMENTS.into(), ELispExp::t());

    // What a new terminal keeps, says it is and answers for its colors.
    env.set_variable(
        crate::primitives::terminals::TERM_SCROLLBACK_LINES.into(),
        ELispExp::number(crate::primitives::terminals::SCROLLBACK_LINES as f64),
    );
    env.set_variable(
        crate::primitives::terminals::TERM_NAME.into(),
        ELispExp::string(crate::primitives::terminals::DEFAULT_TERM_NAME.to_string()),
    );
    env.set_variable(
        crate::primitives::terminals::TERM_PALETTE.into(),
        ELispExp::nil(),
    );
    env.set_variable(crate::ui::fill_column::SHOW_GUIDE.into(), ELispExp::t());
    env.set_variable(
        crate::ui::fill_column::GUIDE_CHARACTER.into(),
        ELispExp::string(crate::ui::fill_column::DEFAULT_CHARACTER.to_string()),
    );

    // Every match of a search drawn.
    env.set_variable(super::frame::HIGHLIGHT_ALL_MATCHES.into(), ELispExp::t());

    // Auto-saving and watching files, on, at the pace they keep when nothing
    // says otherwise; and no file manager until a module installs one.
    env.set_variable(crate::jobs::autosave::AUTO_SAVE.into(), ELispExp::t());
    env.set_variable(
        crate::jobs::autosave::AUTO_SAVE_INTERVAL.into(),
        ELispExp::number(crate::jobs::autosave::DEFAULT_AUTO_SAVE_INTERVAL.as_secs_f64()),
    );
    env.set_variable(
        crate::jobs::autosave::AUTO_SAVE_DIRECTORY.into(),
        match crate::paths::app_dir_path(AppDir::Cache) {
            Ok(cache) => ELispExp::string(cache.join("autosave").to_string_lossy().to_string()),
            Err(why) => {
                editor_state.log_diagnostic(&format!("[ERROR] Auto-save cache unavailable: {why}"));
                ELispExp::symbol("unavailable".into())
            }
        },
    );
    env.set_variable(file_io::TIMEOUT.into(), ELispExp::number(10.0));
    env.set_variable(
        locate::TIMEOUT.into(),
        ELispExp::number(locate::DEFAULT_TIMEOUT.as_secs_f64()),
    );
    env.set_variable(
        file_index::MAX_AGE.into(),
        ELispExp::number(file_index::DEFAULT_MAX_AGE.as_secs_f64()),
    );
    env.set_variable(
        crate::jobs::watcher::WATCH_FILE_INTERVAL.into(),
        ELispExp::number(crate::jobs::watcher::DEFAULT_WATCH_INTERVAL.as_secs_f64()),
    );
    env.set_variable(OPEN_DIRECTORY_CALLBACK.into(), ELispExp::nil());

    // A replacement takes the case of what it replaces, and the replace asks
    // its own question until something installs another.
    env.set_variable(CASE_REPLACE.into(), ELispExp::t());
    env.set_variable(REPLACE_READ_FUNCTION.into(), ELispExp::nil());

    // How long a message stays in the echo area. A number of seconds arms the
    // timeout; nil leaves messages up until something replaces them.
    env.set_variable(
        ECHO_MESSAGE_TIMEOUT.into(),
        ELispExp::number(DEFAULT_ECHO_MESSAGE_TIMEOUT),
    );
    // How far the echo area grows for a message of several lines.
    env.set_variable(
        MAX_ECHO_AREA_HEIGHT.into(),
        ELispExp::number(DEFAULT_MAX_ECHO_AREA_HEIGHT),
    );

    env.set_variable(
        MINIBUFFER_LINES.into(),
        ELispExp::number(DEFAULT_MINIBUFFER_LINES),
    );

    env.set_variable(
        uniquify::BUFFER_NAME_STYLE.into(),
        ELispExp::symbol("default".into()),
    );

    // A sequence typed part-way is asked about by nobody until a module, as
    // which-key, names a function.
    env.set_variable(PREFIX_HINT_FUNCTION.into(), ELispExp::nil());
    env.set_variable(
        PREFIX_HINT_DELAY.into(),
        ELispExp::number(DEFAULT_PREFIX_HINT_DELAY),
    );

    env.set_variable(
        crate::feature::minibuffer::HISTORY_LENGTH.into(),
        ELispExp::number(crate::managers::DEFAULT_HISTORY_LENGTH as f64),
    );

    // What is kept from one run to the next: the answers, the recent files
    // and the places, all of them unless the configuration says otherwise.
    env.set_variable(super::session::SAVE_HISTORY.into(), ELispExp::t());
    env.set_variable(
        super::session::SESSION_SAVE_INTERVAL.into(),
        ELispExp::number(super::session::DEFAULT_SESSION_SAVE_INTERVAL),
    );
    env.set_variable(
        super::visits::RECENT_FILES_LENGTH.into(),
        ELispExp::number(crate::managers::DEFAULT_RECENT_FILES_LENGTH as f64),
    );
    env.set_variable(super::visits::SAVE_PLACE.into(), ELispExp::t());
    env.set_variable(super::session::SAVE_RECENT.into(), ELispExp::t());
    env.set_variable("editor-exiting".into(), ELispExp::nil());
    env.set_variable("startup-files".into(), ELispExp::nil());

    // How candidates are shown and matched, and where the next keys go: the
    // editor's own way until a module sets one of these.
    for hook in [
        COMPLETION_READ_FUNCTION,
        COMPLETION_FILTER_FUNCTION,
        COMPLETION_INVALIDATED_FUNCTION,
        COMMAND_COMPLETION_FUNCTION,
        COMMAND_ARG_COMPLETION_FUNCTION,
        KEY_CAPTURE_FUNCTION,
    ] {
        env.set_variable(hook.into(), ELispExp::nil());
    }

    // When the tab bar is shown, and what each label says.
    env.set_variable(TAB_BAR_SHOW.into(), ELispExp::number(1.0));
    env.set_variable(TAB_BAR_LABEL_FORMAT.into(), ELispExp::nil());

    // What each window's status line shows.
    env.set_variable(MODE_LINE_FORMAT.into(), default_mode_line_format::<B>());
    env.set_variable(
        MODE_LINE_DIRECTORY_STYLE.into(),
        ELispExp::symbol("abbreviated".into()),
    );

    // How many columns a Tab is worth, indenting and drawn.
    env.set_variable(
        TAB_WIDTH.into(),
        ELispExp::number(crate::ui::layout::DEFAULT_TAB_WIDTH as f64),
    );

    // The character the separators between windows are drawn with.
    env.set_variable(
        WINDOW_SEPARATOR.into(),
        ELispExp::string(DEFAULT_WINDOW_SEPARATOR.to_string()),
    );

    // How long completion at point waits for its sources before it leaves
    // the rest to a job.
    env.set_variable(
        COMPLETION_AT_POINT_WAIT.into(),
        ELispExp::number(DEFAULT_COMPLETION_AT_POINT_WAIT),
    );

    // The kernels are compiled, and their code is kept in the cache directory.
    env.set_variable(KERNEL_COMPILATION.into(), ELispExp::symbol("aot".into()));
    env.set_variable(KERNEL_CACHE_DIRECTORY.into(), ELispExp::nil());

    // How much one command may evaluate.
    env.set_variable(COMMAND_FUEL.into(), ELispExp::number(DEFAULT_FUEL as f64));

    // How much one step of background work may evaluate.
    env.set_variable(
        WORKER_FUEL.into(),
        ELispExp::number(crate::primitives::lisp_job::DEFAULT_WORKER_FUEL as f64),
    );

    // Questions that matter are answered in full unless this says otherwise.
    env.set_variable(
        crate::primitives::ask::USE_SHORT_ANSWERS.into(),
        ELispExp::nil(),
    );

    // A question is a window with buttons while the mouse is the editor's.
    env.set_variable(crate::primitives::ask::USE_DIALOG_BOX.into(), ELispExp::t());

    // Leaving asks about the processes still running, as in Emacs.
    env.set_variable(
        crate::primitives::quit::CONFIRM_KILL_PROCESSES.into(),
        ELispExp::t(),
    );

    // No command has run yet.
    env.set_variable(THIS_COMMAND.into(), ELispExp::nil());
    env.set_variable(THIS_ORIGINAL_COMMAND.into(), ELispExp::nil());

    // No buffer has been closed yet.
    env.set_variable(CLOSED_BUFFER_NAME.into(), ELispExp::nil());
    env.set_variable(CLOSED_BUFFER_FILE.into(), ELispExp::nil());
    // No tab has been left or closed yet.
    env.set_variable(PREVIOUS_TAB.into(), ELispExp::nil());
    env.set_variable(CLOSING_TAB.into(), ELispExp::nil());
    // No buffer has been renamed yet.
    env.set_variable(RENAMED_BUFFER_OLD_NAME.into(), ELispExp::nil());

    // How far point may leave a window before its line is centred.
    env.set_variable(
        SCROLL_CONSERVATIVELY.into(),
        ELispExp::number(DEFAULT_SCROLL_CONSERVATIVELY),
    );

    // How much larger each step of a buffer's text scale makes its text.
    env.set_variable(
        TEXT_SCALE_MODE_STEP.into(),
        ELispExp::number(f64::from(crate::ui::DEFAULT_TEXT_SCALE_STEP)),
    );

    // The font of the window, for a front end that opens one.
    env.set_variable(GUI_FONT_FAMILY.into(), ELispExp::nil());
    env.set_variable(
        GUI_FONT_SIZE.into(),
        ELispExp::number(f64::from(crate::ui::DEFAULT_FONT_SIZE)),
    );
    env.set_variable(
        GUI_LINE_SPACING.into(),
        ELispExp::number(f64::from(crate::ui::DEFAULT_LINE_SPACING)),
    );

    // The line numbers, each line's own, at the width they have when nothing
    // is said.
    env.set_variable(DISPLAY_LINE_NUMBERS_TYPE.into(), ELispExp::t());
    env.set_variable(
        DISPLAY_LINE_NUMBERS_WIDTH.into(),
        ELispExp::number(DEFAULT_LINE_NUMBER_DIGITS as f64),
    );

    // Where a listing is shown, and where a visit to one of its entries goes.
    env.set_variable(RESULTS_VISIT_SAME_WINDOW.into(), ELispExp::nil());

    env.set_variable(RESULTS_REUSE_BUFFER.into(), ELispExp::nil());

    env.set_variable(
        RESULTS_DISPLAY_LOCATION.into(),
        ELispExp::symbol("bottom".into()),
    );

    // How a listing names its files: from where it was made.
    env.set_variable(
        RESULTS_PATH_STYLE.into(),
        ELispExp::symbol("relative".into()),
    );

    // How the connections to other machines are opened: the system's ssh,
    // with no options of the user's, the agents in the data directory, a
    // close after ten minutes unused, two seconds for a question and for an
    // answer kept, and ssh's questions asked. Read anew for each connection,
    // wherever it is opened.
    env.set_variable(REMOTE_SSH_PROGRAM.into(), ELispExp::string("ssh".into()));
    env.set_variable(REMOTE_SSH_OPTIONS.into(), ELispExp::nil());
    env.set_variable(REMOTE_BATCH.into(), ELispExp::nil());
    env.set_variable(
        REMOTE_IDLE_TIMEOUT.into(),
        ELispExp::number(crate::host::remote::bootstrap::IDLE.as_secs_f64()),
    );
    env.set_variable(
        REMOTE_TIMEOUT.into(),
        ELispExp::number(crate::host::remote::connection::TIMEOUT.as_secs_f64()),
    );
    env.set_variable(
        REMOTE_CACHE_TTL.into(),
        ELispExp::number(crate::host::remote::cache::TTL.as_secs_f64()),
    );
    env.set_variable(
        REMOTE_AGENT_DIRECTORY.into(),
        match crate::paths::app_dir_path(AppDir::Data) {
            Ok(data) => ELispExp::string(data.join("agents").to_string_lossy().to_string()),
            Err(_) => ELispExp::nil(),
        },
    );
    env.set_variable(REMOTE_HOST_SYSTEMS.into(), ELispExp::nil());
    env.set_variable(REMOTE_HOST_AGENT_DIRECTORIES.into(), ELispExp::nil());
    let settings = env.clone();
    let kept = Arc::clone(&editor_state.kept_values);
    editor_state.connections_mut(|connections| {
        connections.read_settings_with(Arc::new(move || remote_settings(&settings, &kept)))
    });

    document_settings(&env);
    super::hooks::declare_editor_hooks(&editor_state);

    // The mode of a buffer that no other mode claims.
    editor_state.set_mode(
        "fundamental-mode",
        MajorMode::new("fundamental-mode".into()),
    );

    // The mode of a terminal's buffer: the keys its keymap leaves unbound go
    // to the program.
    let mut term_mode = MajorMode::new(super::terminals::TERM_MODE.into());
    term_mode
        .keymaps
        .set_key_handler(ELispExp::symbol("term-send-key".into()));
    editor_state.set_mode(super::terminals::TERM_MODE, term_mode);

    // The minor mode of a buffer that refuses changes: the core's own, since
    // the core turns it on in the buffers it protects.
    editor_state.make_minor_mode(
        crate::buffer::READ_ONLY_MODE,
        crate::buffer::READ_ONLY_LIGHTER,
    );

    // The primitives and the commands, and the two features written in Rust.
    install_primitives(&editor_state, &env);
    install_minibuffer(&editor_state, env.clone());
    install_password(&editor_state, env.clone());
    install_isearch(&editor_state, env.clone());

    // The configuration, and before it `rsedit-path`, the executable's path:
    // empty when the system does not give it, which is said and does not stop
    // the editor, since nothing else at the start needs it.
    let current_exe_path = match std::env::current_exe() {
        Ok(path) => path.display().to_string(),
        Err(why) => {
            editor_state.log_diagnostic(&format!(
                "[ERROR] rsedit-path is empty: the executable's path is not available: {why}"
            ));
            editor_state.set_echo_message(
                "rsedit-path is empty: the executable's path is not available -- the log has more, M-x switch-to-messages",
            );
            String::new()
        }
    };
    env.set_variable("rsedit-path".into(), ELispExp::string(current_exe_path));

    // The configuration's directory, made if it is not there yet, and its
    // `init.lisp`, written from the default first when it is missing. Where
    // the directory is, on each system, is `crate::paths`'s to say; when there
    // is none to be had the path is empty, which `eval_file` reads as nothing
    // to evaluate.
    let config_dir = match app_dir(DirOptions {
        dir: AppDir::Config,
        create: true,
    }) {
        Ok(dir) => Some(dir),
        Err(why) => {
            editor_state.log_diagnostic(&format!("[ERROR] No configuration: {why}"));
            None
        }
    };
    let user_config_path = config_dir
        .as_ref()
        .map_or_else(PathBuf::new, |dir| dir.join("init.lisp"));

    // Where the modules and the themes are, the plugins among them, before
    // the configuration that requires them.
    set_search_paths(&editor_state, &env, config_dir.as_deref());
    editor_state.install_c_modules(&env);

    // Written only when missing: from then on the file is the user's. What
    // the editor ships is in `default-configuration`, which the file requires
    // and which comes with each version, so a module added later reaches it.
    if !user_config_path.as_os_str().is_empty()
        && !user_config_path.exists()
        && let Err(err) = std::fs::write(&user_config_path, DEFAULT_INIT_LISP)
    {
        editor_state.log_diagnostic(&format!(
            "[ERROR] Failed to write default user configuration {}",
            err
        ));
    }

    // The windows as they are before init.lisp: what it changes in them is
    // told at the first look of the window hooks.
    editor_state.note_windows();
    load_init(&editor_state, &env, &user_config_path);

    // The third job, submitted here and not with the other two: it looks
    // outward, at whether the buffers' files are still what they were, and how
    // often it looks and the switch that turns it off are settings. So it
    // takes the environment, and comes after `init.lisp`, whose settings then
    // count from the first look; it reads both again at every step.
    let watcher = FileWatcher::new(env.clone());
    editor_state.work.submit(watcher.spec(), Box::new(watcher));
    // And the fourth: a copy on disk of what has not been saved, for the one
    // loss nothing else covers, the editor stopping without being asked. Its
    // settings likewise. See `crate::jobs::autosave`.
    let saver = AutoSaver::new(env.clone());
    editor_state.work.submit(saver.spec(), Box::new(saver));

    Ok((editor_state, env))
}
