//! The editor's entry point: the command line, the editor built, its log
//! opened and its session read, the files asked for opened, and then a front
//! end, the terminal, a window, or a session's socket; or, with no editor,
//! a client attached to a session, here or through ssh, or the bridge ssh
//! runs to one.
//!
//! Design: `doc/architettura-editor.typ, <ciclo-vita>`.
mod client;
mod gui;
#[cfg(unix)]
mod server;
mod tui;
use rsedit_core::{
    AppDir, DirOptions, EditorState, Env, Local, SshHost, Utf8GapBuffer, app_dir, create_global_env,
    restore_data,
};
use std::io::{self, IsTerminal};
use std::sync::Arc;
use std::time::Duration;
use std::{ffi::OsString, path::PathBuf};

use gui::{gui_main, system_families};
use tui::tui_main;

#[cfg(test)]
mod tests;

/// The version of rsedit a session and its clients say in their hello: this
/// crate's, not the core's.
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The text of every buffer: UTF-8 with a gap, a byte for most characters
/// (`doc/architettura-editor.typ, <gap-buffer-utf8>`).
type BufferType = Utf8GapBuffer;

/// With the feature `mimalloc`, where the memory of the whole editor comes
/// from. An allocator is the executable's to choose: the core and risp work
/// with any.
#[cfg(feature = "mimalloc")]
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

/// The agents this executable carries, for the other machines: the table
/// `build.rs` writes from `target/agents`.
#[cfg(feature = "embedded-agents")]
mod agents {
    include!(concat!(env!("OUT_DIR"), "/agents.rs"));
}

/// The log's file, in the cache directory.
const LOG_FILE: &str = "rsedit.log";

/// The longest name of a session: its socket's path stays well within the
/// 108 bytes a Unix socket's may have.
const MAX_SESSION_NAME: usize = 32;

/// How long the background work gets to finish once the editor is quitting:
/// enough for a job's `exit`, and for a shell command to die once killed, and
/// short enough that quitting never feels stuck.
const SHUTDOWN_WAIT: Duration = Duration::from_millis(500);

/// Shuts the editor's background work down when it is dropped, as `main`
/// returns or a panic unwinds through it: unless a panic is unwinding, the
/// session is written and `kill-editor-hook` runs; then every job is told,
/// every dedicated thread is asked to stop, the log's last lines reach its
/// file, and the processes still running are killed, so that none outlives
/// the editor.
struct ShutDownOnExit<'a>(
    &'a EditorState<BufferType>,
    Arc<Env<EditorState<BufferType>>>,
);

impl Drop for ShutDownOnExit<'_> {
    fn drop(&mut self) {
        // A panic may have left a buffer half changed, and a second panic
        // here would abort before the log is written: the session of the
        // run before stays instead, and the hook does not run.
        if std::thread::panicking() {
            self.0.shutdown(SHUTDOWN_WAIT);
            return;
        }
        self.0.save_session(
            &self.1,
            app_dir(DirOptions {
                dir: AppDir::State,
                create: true,
            }),
        );
        self.0.exit(&self.1, SHUTDOWN_WAIT);
    }
}

/// What the command line asks for.
#[derive(Debug, Default)]
struct Options {
    /// The files to open, in order.
    files: Vec<PathBuf>,
    /// `--gui`: a window, even from a terminal.
    gui: bool,
    /// `--font FILE`: the monospace font the window draws with.
    font: Option<PathBuf>,
    /// `--fallback-font FILE`, as many as given, in order: the fonts the
    /// window draws with where `--font`'s has no glyph.
    fallback_fonts: Vec<PathBuf>,
    /// `--help` or `-h`.
    help: bool,
    /// `--restore-data`: the editor's own modules, themes and pages written
    /// out again into the data directory, and no editor started.
    restore_data: bool,
    /// `--server NAME`: the editor with no screen, as the session NAME.
    server: Option<String>,
    /// `--sessions`: the sessions alive listed, and no editor started.
    sessions: bool,
    /// `--attach [HOST:]NAME`: no editor, but the session NAME drawn.
    attach: Option<String>,
    /// `--attach HOST:NAME`: the machine of the session, `[USER@]HOST[#PORT]`,
    /// reached with ssh.
    host: Option<SshHost>,
    /// `--attach-stdio NAME`: no editor, but the bridge ssh runs to the
    /// session NAME for a client on another machine.
    attach_stdio: Option<String>,
    /// `--agents`: the agents the executable carries listed, and no editor
    /// started.
    agents: bool,
}

impl Options {
    /// Returns what ARGS ask for, the program's name left out. After `--`
    /// every argument is a file; before it, an unknown option is an error.
    fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Self, String> {
        let mut options = Self::default();
        let mut args = args.into_iter();
        let mut positional = false;
        while let Some(arg) = args.next() {
            match arg.to_str() {
                Some("--") if !positional => positional = true,
                Some("--gui") if !positional => options.gui = true,
                Some("--help" | "-h") if !positional => options.help = true,
                Some("--restore-data") if !positional => options.restore_data = true,
                Some("--sessions") if !positional => options.sessions = true,
                Some("--agents") if !positional => options.agents = true,
                Some("--server") if !positional => {
                    let name = args.next().ok_or("--server requires a session's name")?;
                    options.server = Some(session_name(name)?);
                }
                Some("--attach") if !positional => {
                    let name = args.next().ok_or("--attach requires a session's name")?;
                    // The last `:`: an IPv6 address has its own, between brackets.
                    let (host, name) = match name.to_str().and_then(|name| name.rsplit_once(':')) {
                        Some((host, name)) => (Some(SshHost::parse(host)?), name.into()),
                        None => (None, name),
                    };
                    options.host = host;
                    options.attach = Some(session_name(name)?);
                }
                Some("--attach-stdio") if !positional => {
                    let name = args.next().ok_or("--attach-stdio requires a session's name")?;
                    options.attach_stdio = Some(session_name(name)?);
                }
                Some("--font") if !positional => {
                    options.font = Some(args.next().ok_or("--font requires a font file")?.into());
                }
                Some("--fallback-font") if !positional => {
                    let file = args.next().ok_or("--fallback-font requires a font file")?;
                    options.fallback_fonts.push(file.into());
                }
                Some(flag) if !positional && flag.starts_with('-') => {
                    return Err(format!("Unknown option: {flag}"));
                }
                _ => options.files.push(arg.into()),
            }
        }
        Ok(options)
    }
}

/// Returns NAME if it can name a session: letters, digits, `-`, `_` and `.`,
/// at most [`MAX_SESSION_NAME`] of them, and neither `.` nor `..`.
fn session_name(name: OsString) -> Result<String, String> {
    let refused = || {
        format!(
            "A session's name is letters, digits, - _ and ., at most {MAX_SESSION_NAME}: {}",
            name.to_string_lossy()
        )
    };
    let text = name.to_str().ok_or_else(refused)?;
    let allowed = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
    if text.is_empty()
        || text.len() > MAX_SESSION_NAME
        || matches!(text, "." | "..")
        || !text.chars().all(allowed)
    {
        return Err(refused());
    }
    Ok(text.to_string())
}

/// Runs the editor with what the command line asks for, until it quits.
pub fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Before anything else: run by ssh as its askpass, the executable only
    // carries a question to the editor that started ssh, and its answer back.
    if let Some(status) = rsedit_core::askpass_helper() {
        std::process::exit(status);
    }
    #[cfg(feature = "embedded-agents")]
    rsedit_core::embed_agents(agents::AGENTS);
    let options = Options::parse(std::env::args_os().skip(1))?;
    if options.help {
        println!(
            "rsedit [--gui] [--font MONOSPACE.ttf] [--fallback-font FONT.ttf]... [--] [FILES...]\n\
            rsedit --restore-data\n\
            rsedit --server NAME [--] [FILES...]\n\
            rsedit --sessions\n\
            rsedit --attach [HOST:]NAME [--gui] [--font MONOSPACE.ttf] [--fallback-font FONT.ttf]...\n\
            rsedit --agents\n\
            In the terminal; in a window with --gui, or when stdin is not a terminal.\n\
            --restore-data writes the editor's own modules, themes and pages out again\n\
            into its data directory, replacing what is there, and exits.\n\
            --server runs the editor with no screen, as the session NAME, for clients to\n\
            attach to; --sessions lists the sessions running; --attach draws the session\n\
            NAME, and closing the terminal or the window leaves it running. Unix only;\n\
            but --attach HOST:NAME, from any system, reaches the session on HOST,\n\
            [USER@]HOST[#PORT], with ssh, which runs rsedit --attach-stdio NAME there.\n\
            --agents lists the agents for other machines the executable carries, with\n\
            their hashes, and exits.\n\
            M-x: commands; C-x C-f: open; C-x C-s: save; C-x C-c: quit.\n\
            In the window, on Linux and Windows: Ctrl+Shift+V pastes; Ctrl+V keeps its binding.\n\
            On macOS: Cmd+O/S/Q, Cmd+C/X/V and Cmd+Z are native shortcuts.\n\
            The manual, from inside the editor: C-h m tutorial to learn it, C-h m index\n\
            for the pages there are."
        );
        return Ok(());
    }
    // No editor: what the executable carries is all there is to say.
    if options.agents {
        let agents = rsedit_core::embedded_agents();
        if agents.is_empty() {
            println!("rsedit carries no agents: it was built without the feature embedded-agents");
        }
        for (name, hash) in agents {
            println!("{name} {hash}");
        }
        return Ok(());
    }
    // Before any editor, which would load what is there: what is there may
    // be what keeps one from starting.
    if options.restore_data {
        let dir =
            restore_data().map_err(|why| format!("rsedit could not restore its data: {why}"))?;
        println!("rsedit: data restored in {}", dir.display());
        return Ok(());
    }
    #[cfg(not(unix))]
    if options.server.is_some() || options.sessions || options.attach_stdio.is_some() {
        return Err(
            "rsedit has no sessions on this system: --server, --sessions and --attach-stdio are \
             Unix only"
                .into(),
        );
    }
    // No editor either: the list asks the sessions.
    #[cfg(unix)]
    if options.sessions {
        return server::sessions_main();
    }
    // No editor either: the bytes of ssh passed to the session.
    #[cfg(unix)]
    if let Some(name) = &options.attach_stdio {
        return server::attach_stdio_main(name);
    }
    // No editor here: the session's is drawn.
    if let Some(name) = &options.attach {
        let gui = !io::stdin().is_terminal() || options.gui;
        return client::attach_main(
            options.host.as_ref(),
            name,
            gui,
            options.font,
            options.fallback_fonts,
        );
    }
    // Before any editor: a name in use costs none.
    #[cfg(unix)]
    let session = options.server.as_deref().map(server::listen).transpose()?;

    // Before the editor too: init.lisp may ask which fonts there are.
    let is_gui = options.server.is_none() && (!io::stdin().is_terminal() || options.gui);
    if is_gui {
        rsedit_core::provide_fonts(system_families);
    }

    // An error in init.lisp lets the editor start, and says so in it: what
    // fails here leaves no editor, and the exit status says that it failed.
    let (state, env) = match create_global_env::<BufferType>() {
        Ok((state, env)) => (state, env),
        Err(err) => return Err(format!("rsedit could not start: {err:?}").into()),
    };
    let _shut_down = ShutDownOnExit(&state, env.clone());
    // The log, in the cache directory, made if it is not there yet; or, when
    // there can be none, the reason said in the log and the echo area.
    state.start_log_file(
        app_dir(DirOptions {
            dir: AppDir::Cache,
            create: true,
        }),
        LOG_FILE,
    );
    // Before the files are opened, so that each opens where it was left.
    state.load_session(
        &env,
        app_dir(DirOptions {
            dir: AppDir::State,
            create: false,
        }),
    );
    // And written again while the editor runs, from then on.
    state.start_session_saver(
        &env,
        app_dir(DirOptions {
            dir: AppDir::State,
            create: true,
        }),
    );

    // after-init-hook, the files of the command line, editor-startup-hook.
    let files: Vec<String> = options
        .files
        .iter()
        .map(|file| file.display().to_string())
        .collect();
    state.finish_startup(&env, &files);

    // Before the standard input is looked at: a server has none of its own,
    // and one that is not a terminal would choose the window.
    #[cfg(unix)]
    if let Some(session) = session {
        return session.run(&state, env.clone());
    }

    if !is_gui {
        tui_main(&Local::new(&state, env.clone()))
    } else {
        gui_main(
            Local::new(&state, env.clone()),
            options.font,
            options.fallback_fonts,
        )
    }
}
