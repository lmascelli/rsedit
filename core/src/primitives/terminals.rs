//! Running a program in a terminal: a pty opened and the program started on
//! it, here or by the agent of another machine, with a buffer of the
//! terminal role; a thread of its own that reads
//! what it writes into the terminal, and one that writes its input; the
//! editor's keys made the bytes xterm would send, pastes, the clipboard it
//! asked for, stopping it; the copy of its scrollback and screen, with its
//! prompts and links, in a buffer of its own.
//!
//! Design: `doc/architettura-editor.typ, <term-editor>`.
use super::*;
use crate::buffer::BufferRole;
use crate::editor::processes::{INPUT_QUEUE, Status};
use crate::editor::terminals::{Console, TERM_MODE, TERMINAL, Term};
use crate::host::Host;
use crate::host::local::{Leads, Spec, Variables};
use crate::host::process::{
    BATCH, Ended, Process, abandon, cannot_run, read_some, reap, spawn_remote_pty, stop_process,
};
use crate::host::pty::Pty;
use crate::input::KeyCode;
use crate::term::input::{self, Key, Modifiers};
use crate::term::style::Palette;
use crate::term::terminal::Terminal;
use crate::ui::{Color, Style, Theme, cell_style};
use crate::work::Stop;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::Arc;
use std::sync::mpsc::Receiver;

/// The size a terminal opens at.
const COLUMNS: u16 = 80;
const ROWS: u16 = 24;

/// The most lines a terminal's scrollback keeps, unless
/// `term-scrollback-lines` says otherwise.
pub(crate) const SCROLLBACK_LINES: usize = 10_000;

/// The name of the Lisp variable with the most lines the scrollback of a new
/// terminal keeps.
pub(crate) const TERM_SCROLLBACK_LINES: &str = "term-scrollback-lines";

/// What the program is told the terminal is, in `TERM`, unless `term-name`
/// says otherwise.
pub(crate) const DEFAULT_TERM_NAME: &str = "xterm-256color";

/// The name of the Lisp variable with what a new terminal's program is told
/// the terminal is.
pub(crate) const TERM_NAME: &str = "term-name";

/// The name of the Lisp variable with the 16 colors of a new terminal's
/// palette.
pub(crate) const TERM_PALETTE: &str = "term-palette";

/// Returns how many lines a new terminal's scrollback keeps, as
/// `term-scrollback-lines` says: a number of 0 or more, or else
/// `SCROLLBACK_LINES`.
fn scrollback_lines<B: BufferTrait>(env: &Env<EditorState<B>>) -> usize {
    env.number_at_least(TERM_SCROLLBACK_LINES, 0.0)
        .map_or(SCROLLBACK_LINES, |lines| lines as usize)
}

/// Returns what a new terminal's program is told the terminal is, as
/// `term-name` says: a string not empty, or else `DEFAULT_TERM_NAME`.
fn term_name<B: BufferTrait>(env: &Env<EditorState<B>>) -> String {
    match env.get_variable(TERM_NAME) {
        Some(ELispExp::String(name)) if !name.is_empty() => name.to_string(),
        _ => DEFAULT_TERM_NAME.to_string(),
    }
}

/// Returns the colors a new terminal answers OSC 4, 10 and 11 with: the 16
/// of THEME, each that `term-palette`, a list of colors written as faces
/// write them, gives in its place; the foreground is color 7 and the
/// background color 0, as in xterm.
fn palette<B: BufferTrait>(env: &Env<EditorState<B>>, theme: &Theme) -> Palette {
    let mut base = *theme.palette();
    if let Some(colors) = env.get_variable(TERM_PALETTE) {
        for (slot, color) in base.iter_mut().zip(colors.iter()) {
            if let ELispExp::String(text) = &color
                && let Some(color) = Color::parse(text)
            {
                *slot = theme.rgb(color);
            }
        }
    }
    Palette {
        base,
        fg: base[7],
        bg: base[0],
    }
}

/// A program started in a terminal: its pty, none on another machine, whose
/// agent has it; the program; its output and its input.
type Opened = (
    Option<Pty>,
    Process,
    Box<dyn Read + Send>,
    Box<dyn Write + Send>,
);

/// Opens a pty and starts PROGRAM with ARGUMENTS on it, in DIRECTORY, with
/// `TERM` set to TERM and VARIABLES over the environment: here that of CTX;
/// on another machine, by its agent, the login environment there. Returns
/// them, or what to say when it could not be done.
fn open<B: BufferTrait>(
    ctx: &EditorState<B>,
    program: &str,
    arguments: &[String],
    directory: &str,
    term: &str,
    mut variables: Variables,
) -> Result<Opened, String> {
    let (_, host, there) = super::files::connected_host(ctx, directory)
        .map_err(|why| format!("Cannot run {program}: {why}"))?;
    let mut environment = vec![("TERM".to_string(), Some(term.to_string()))];
    environment.append(&mut variables);
    let mut spec = Spec {
        program: program.to_string(),
        arguments: arguments.to_vec(),
        directory: there,
        variables: environment,
        input: true,
        merged: true,
        leads: Leads::Session,
    };
    if let Host::Remote(connection) = &host {
        let (process, channels) = spawn_remote_pty(connection, &spec, COLUMNS, ROWS)?;
        return Ok((
            None,
            process,
            Box::new(channels.output),
            Box::new(channels.input),
        ));
    }
    let mut environment = ctx.apply_environment();
    environment.append(&mut spec.variables);
    spec.variables = environment;
    let fail = |why: std::io::Error| cannot_run(program, directory, &why);
    let mut pty = Pty::open(COLUMNS, ROWS).map_err(fail)?;
    let process = pty.spawn(&spec).map_err(fail)?;
    match (pty.output(), pty.input()) {
        (Ok(output), Ok(input)) => Ok((Some(pty), process, Box::new(output), Box::new(input))),
        (Err(why), _) | (_, Err(why)) => {
            abandon(&process);
            Err(fail(why))
        }
    }
}

/// Reads the program's output into the terminal, a piece at a time, until it
/// ends, cannot be read or the terminal is stopped.
fn read_output<B: BufferTrait>(
    state: &EditorState<B>,
    stop: &Stop,
    name: &str,
    console: &Console,
    mut output: impl Read,
) {
    let mut batch = vec![0; BATCH];
    while !stop.is_cancelled() {
        match read_some(&mut output, &mut batch) {
            Ok(0) => break,
            Ok(read) => state.terminal_output(console, &batch[..read]),
            // On another machine whose connection has ended: the exit
            // says it.
            Err(_) if console.process().lost() => break,
            Err(why) => {
                state.log_diagnostic(&format!(
                    "[ERROR] the output of terminal {name} could not be read: {why}"
                ));
                break;
            }
        }
    }
}

/// The life of a terminal, on the thread that has its name: reads the output
/// here and writes the input on a thread of its own, scoped to this one;
/// then waits for the program, lets the pty go, and records how it ended.
fn run<B: BufferTrait>(
    state: &EditorState<B>,
    stop: &Stop,
    name: &str,
    console: Arc<Console>,
    pipes: (Box<dyn Read + Send>, Box<dyn Write + Send>),
    queued: Receiver<Vec<u8>>,
) {
    stop.on_cancel({
        let console = console.clone();
        move || stop_process(console.process())
    });
    let (output, input) = pipes;
    let status = std::thread::scope(|scope| {
        let writing = std::thread::Builder::new()
            .name(format!("{name} input"))
            .spawn_scoped(scope, move || super::processes::write_input(input, queued));
        if writing.is_err() {
            state.log_diagnostic(&format!(
                "[ERROR] terminal {name}: the system gave no thread for the input"
            ));
            stop_process(console.process());
        }
        read_output(state, stop, name, &console, output);
        let status = reap(console.process());
        // The program is gone: what is still queued for it goes nowhere,
        // and the writing thread, finding the queue closed, ends.
        console.close_input();
        if let Ok(writing) = writing {
            let _ = writing.join();
        }
        status
    });
    console.close_pty();
    let status = match status {
        Ok(Ended::Exited(code)) => Status::Exited(code),
        Ok(Ended::Killed(_)) => Status::Killed,
        Ok(Ended::Lost) => Status::Lost,
        Err(why) => {
            state.log_diagnostic(&format!(
                "[ERROR] the program of terminal {name} could not be waited for: {why}"
            ));
            Status::Killed
        }
    };
    console.finish(status);
    state.changed_in_background();
}

pub const TERM_START_DOC: &str = "(term-start NAME PROGRAM ARGS FUNCTION &key :environment): \
         Start PROGRAM with ARGS, strings passed as they are, in a terminal of its own in \
         `working-directory', on its machine, and return NAME. The buffer NAME, of role terminal and in \
         term-mode, shows it. Between commands FUNCTION is called with NAME, a kind and a value \
         for each event: title, directory, bell, prompt and the others, and last exit. \
         :environment is a list of \"NAME=VALUE\", or \"NAME\" to unset one. A NAME in use is an \
         error; nil, saying why, when PROGRAM cannot be started.\n\n\
         Example:\n\
         (term-start \"*sh*\" \"/bin/sh\" nil 'ignore)";

/// The keywords `term-start` takes.
const TERM_START_KEYWORDS: &[&str] = &[":environment"];

primitive!(term_start, args, env, ctx, {
    let (args, keywords) = args::with_keywords("term-start", args, 4, 4, TERM_START_KEYWORDS)?;
    let name = args::name(args.first())?;
    let Some(ELispExp::String(program)) = args.get(1) else {
        return Err(EvalError::WrongArgumentType {
            expected: "String".into(),
            got: args[1].clone(),
        });
    };
    let arguments = super::processes::arguments(args.get(2))?;
    let function = args[3].clone();
    if !super::workers::is_callable(&function) {
        return Err(EvalError::WrongArgumentType {
            expected: "a function to call".into(),
            got: function,
        });
    }
    let variables = super::processes::environment(keywords.get(":environment"))?;
    if !ctx.terminal_name_free(&name) || ctx.with_buffer(&name, |_| ()).is_some() {
        return Err(EvalError::RuntimeMessage(format!(
            "term-start: {name} is in use"
        )));
    }
    let directory = ctx.default_directory();
    let term = term_name(&env);
    let opened = open(ctx, program, &arguments, &directory, &term, variables);
    let (pty, process, output, input) = match opened {
        Ok(opened) => opened,
        Err(why) => {
            ctx.set_echo_message(&why);
            return Ok(ELispExp::nil());
        }
    };
    ctx.remember_child_process(&process);
    let (sender, queued) = std::sync::mpsc::sync_channel(INPUT_QUEUE);
    let mut terminal = Terminal::new(COLUMNS.into(), ROWS.into(), scrollback_lines(&env));
    terminal.set_palette(palette(&env, &ctx.theme()));
    let console = Arc::new(Console::new(terminal, process.clone(), pty, sender));
    let term = ctx.add_terminal(&name, console.clone(), function);
    let thread_name = name.clone();
    let worker = ctx.spawn_work(&name, move |state, stop, _| {
        run(state, stop, &thread_name, console, (output, input), queued)
    });
    let Some(id) = worker else {
        ctx.forget_terminal(&name);
        abandon(&process);
        ctx.set_echo_message(&super::shell::cannot_start_thread(ctx, "the terminal"));
        return Ok(ELispExp::nil());
    };
    let _ = term.worker.set(id);
    ctx.new_buffer_as(
        &name,
        None,
        Some(TERM_MODE.to_string()),
        BufferRole::Terminal,
        &env,
    );
    ctx.with_buffer_mut(&name, |buf| buf.put_data(TERMINAL, name.clone()));
    Ok(ELispExp::string(name))
});

/// Returns the terminal NAME names, or the current buffer's when it is
/// absent or nil.
fn terminal_named<B: BufferTrait>(
    ctx: &EditorState<B>,
    name: Option<&ELispExp<B>>,
) -> Result<Option<Arc<Term<B>>>, EvalError<EditorState<B>>> {
    let name = match name {
        Some(name) if !name.is_nil() => Some(args::name(Some(name))?),
        _ => ctx.current_terminal(),
    };
    Ok(name.and_then(|name| ctx.terminal(&name)))
}

/// Checks that ARGS are between LEAST and MOST.
fn arity<B: BufferTrait>(
    args: &[ELispExp<B>],
    least: usize,
    most: usize,
) -> Result<(), EvalError<EditorState<B>>> {
    if (least..=most).contains(&args.len()) {
        Ok(())
    } else {
        Err(EvalError::WrongNumberOfArguments {
            expected: most,
            got: args.len(),
        })
    }
}

/// Returns EVENT as a terminal tells keys apart: `None` for no key.
fn term_key(event: &KeyEvent) -> Option<(Key, Modifiers)> {
    let key = match event.code {
        KeyCode::None | KeyCode::Mouse(_) => return None,
        KeyCode::Char(c) => Key::Char(c),
        KeyCode::Backspace => Key::Backspace,
        KeyCode::Enter => Key::Enter,
        KeyCode::Esc => Key::Escape,
        KeyCode::Tab => Key::Tab,
        KeyCode::Left => Key::Left,
        KeyCode::Right => Key::Right,
        KeyCode::Up => Key::Up,
        KeyCode::Down => Key::Down,
        KeyCode::Delete => Key::Delete,
        KeyCode::Insert => Key::Insert,
        KeyCode::Home => Key::Home,
        KeyCode::End => Key::End,
        KeyCode::PageUp => Key::PageUp,
        KeyCode::PageDown => Key::PageDown,
        KeyCode::F(n) => Key::F(n),
    };
    let modifiers = Modifiers {
        shift: event.modifiers.shift,
        alt: event.modifiers.alt,
        ctrl: event.modifiers.ctrl,
    };
    Some((key, modifiers))
}

pub const TERM_SEND_KEY_DOC: &str = "(term-send-key KEY &optional NAME): Send KEY, written as \
         `define-key' takes it, to the program of the terminal NAME, or of the current buffer's \
         terminal, as xterm would by the modes the program asked for, and return t. nil when \
         there is no such terminal running, or the program is not reading. term-mode calls it \
         with every key its keymap leaves unbound.\n\n\
         Example:\n\
         (term-send-key \"C-<up>\" \"*sh*\")";

primitive!(term_send_key, args, _env, ctx, {
    arity(args, 1, 2)?;
    let Some(ELispExp::String(key)) = args.first() else {
        return Err(EvalError::WrongArgumentType {
            expected: "String".into(),
            got: args[0].clone(),
        });
    };
    let Some(keys) = parse_key_sequence(key) else {
        return Err(EvalError::RuntimeMessage(format!(
            "term-send-key: {key} is not a key"
        )));
    };
    let Some(term) = terminal_named(ctx, args.get(1))? else {
        return Ok(ELispExp::nil());
    };
    let bytes: Vec<u8> = {
        let screen = term.console.screen();
        keys.iter()
            .filter_map(term_key)
            .flat_map(|(key, modifiers)| input::key(key, modifiers, screen.modes()))
            .collect()
    };
    Ok(ELispExp::boolean(term.console.send(bytes)))
});

pub const TERM_SEND_STRING_DOC: &str = "(term-send-string STRING &optional NAME): Send STRING to \
         the program of the terminal NAME, or of the current buffer's terminal, as a paste: \
         marked as one when the program asked, its ends of line as Return. Return t; nil when \
         there is no such terminal running, or the program is not reading. A program that asked, \
         as bash does, takes a Return in a paste as text: to run a line, follow it with \
         `term-send-key' of <ret>.\n\n\
         Example:\n\
         (term-send-string \"ls\" \"*sh*\") (term-send-key \"<ret>\" \"*sh*\")";

primitive!(term_send_string, args, _env, ctx, {
    arity(args, 1, 2)?;
    let Some(ELispExp::String(text)) = args.first() else {
        return Err(EvalError::WrongArgumentType {
            expected: "String".into(),
            got: args[0].clone(),
        });
    };
    let Some(term) = terminal_named(ctx, args.get(1))? else {
        return Ok(ELispExp::nil());
    };
    let bytes = input::paste(text, term.console.screen().modes());
    Ok(ELispExp::boolean(term.console.send(bytes)))
});

pub const TERM_STOP_DOC: &str = "(term-stop &optional NAME): Stop the program of the terminal \
         NAME, or of the current buffer's terminal, and return t; nil when there is no such \
         terminal running. Its function is still called with exit, and killed; the buffer \
         stays.\n\n\
         Example:\n\
         (term-stop \"*sh*\")";

primitive!(term_stop, args, _env, ctx, {
    arity(args, 0, 1)?;
    let stopped = terminal_named(ctx, args.first())?.is_some_and(|term| {
        term.console.status() == Status::Running
            && term.worker.get().is_some_and(|&id| ctx.work().cancel(id))
    });
    Ok(ELispExp::boolean(stopped))
});

/// What the overlays of a copy are filed under.
const COPY_CATEGORY: &str = "term-copy";

/// Where a copy keeps, for `buffer-get`, the positions its prompts start at,
/// and its links.
const COPY_PROMPTS: &str = "term-copy-prompts";
const COPY_LINKS: &str = "term-copy-links";

/// What `term-copy` puts in a copy, by characters.
struct Copied {
    /// A line for each line of the terminal.
    text: String,
    /// The runs of characters in a style other than the default, with it.
    runs: Vec<(usize, usize, Style)>,
    /// Where the cursor was.
    point: usize,
    /// Where the prompts OSC 133 marked start.
    prompts: Vec<usize>,
    /// The links of OSC 8: where each starts and ends, and its URI.
    links: Vec<(usize, usize, String)>,
}

/// Takes back the spaces at the end of TEXT, after START, a byte offset, and
/// before KEEP, as many as there are, and the runs they leave empty; returns
/// how many characters are left.
fn trim_line(
    text: &mut String,
    chars: usize,
    start: usize,
    keep: usize,
    runs: &mut Vec<(usize, usize, u16)>,
) -> usize {
    let trimmed = text.trim_end_matches(' ').len().max(start).max(keep);
    // Spaces are a byte each.
    let chars = chars - (text.len() - trimmed);
    text.truncate(trimmed);
    while let Some(run) = runs.last_mut() {
        if run.0 >= chars {
            runs.pop();
        } else {
            run.1 = run.1.min(chars);
            break;
        }
    }
    chars
}

/// Returns the text of TERMINAL's scrollback and screen, a line for each of
/// their lines, those the margin cut joined again, without the spaces at
/// their ends nor the empty lines after the cursor; the runs of characters
/// in a style other than the default, with it; the cursor's offset; and
/// where the prompts and the links are, as the cells' styles say.
fn copy_text(terminal: &Terminal) -> Copied {
    let grid = terminal.grid();
    let scrollback = grid.scrollback();
    let cursor = grid.cursor();
    let cursor_row = scrollback.len() + cursor.row;
    let mut text = String::new();
    let mut chars = 0;
    // The runs by the index of their style, in characters.
    let mut runs: Vec<(usize, usize, u16)> = Vec::new();
    // The cursor, in characters and in bytes.
    let mut point: Option<(usize, usize)> = None;
    let mut line_start = (0, 0);
    let rows = scrollback
        .iter()
        .chain((0..grid.rows()).map(|n| grid.row(n)));
    for (n, row) in rows.enumerate() {
        for (col, cell) in row.cells().iter().enumerate() {
            if n == cursor_row && col >= cursor.col && point.is_none() && !cell.is_tail() {
                point = Some((chars, text.len()));
            }
            if cell.is_tail() || cell.is_spacer() {
                continue;
            }
            let start = chars;
            text.push(cell.char());
            chars += 1;
            if let Some(marks) = row.marks(col) {
                text.push_str(marks);
                chars += marks.chars().count();
            }
            match runs.last_mut() {
                Some((_, end, style)) if *end == start && *style == cell.style() => *end = chars,
                _ => runs.push((start, chars, cell.style())),
            }
        }
        if n == cursor_row && point.is_none() {
            point = Some((chars, text.len()));
        }
        if row.wrapped() {
            continue;
        }
        // The spaces before the cursor stay: it is where it was.
        let keep = point
            .filter(|&(at, _)| at >= line_start.0)
            .map_or(0, |(_, bytes)| bytes);
        chars = trim_line(&mut text, chars, line_start.1, keep, &mut runs);
        text.push('\n');
        chars += 1;
        line_start = (chars, text.len());
    }
    let (point, point_bytes) = point.unwrap_or((chars, text.len()));
    let kept = text.trim_end().len().max(point_bytes);
    text.truncate(kept);
    let chars = text.chars().count();
    let mut prompts = Vec::new();
    let mut links: Vec<(usize, usize, String)> = Vec::new();
    for &(start, end, index) in runs.iter().filter(|run| run.0 < chars) {
        let style = grid.style(index);
        let end = end.min(chars);
        if style.prompt {
            prompts.push(start);
        }
        // A link in several styles is one link still.
        if let Some(uri) = terminal.link(style.link) {
            match links.last_mut() {
                Some(last) if last.1 == start && last.2 == uri => last.1 = end,
                _ => links.push((start, end, uri.to_string())),
            }
        }
    }
    let mut styles: HashMap<u16, Style> = HashMap::new();
    let runs = runs
        .into_iter()
        .filter(|&(start, _, style)| style != 0 && start < chars)
        .map(|(start, end, index)| {
            let style = *styles
                .entry(index)
                .or_insert_with(|| cell_style(grid.style(index)));
            (start, end.min(chars), style)
        })
        .collect();
    Copied {
        text,
        runs,
        point,
        prompts,
        links,
    }
}

pub const TERM_COPY_DOC: &str = "(term-copy &optional NAME): Copy the scrollback and the screen \
         of the terminal NAME, or of the current buffer's terminal, into the buffer \"NAME copy\", \
         of role view, and return its name. The colours of the cells become overlays, point goes \
         where the cursor is, and the lines the margin cut are joined again; `buffer-get' reads \
         where prompts start under term-copy-prompts, and the links, (START END URI), under \
         term-copy-links. The program goes on; the copy stays as it was. nil when there is no \
         such terminal.\n\n\
         Example:\n\
         (switch-to-buffer (term-copy \"*sh*\"))";

primitive!(term_copy, args, env, ctx, {
    arity(args, 0, 1)?;
    let name = match args.first() {
        Some(name) if !name.is_nil() => Some(args::name(Some(name))?),
        _ => ctx.current_terminal(),
    };
    let Some((name, term)) = name.and_then(|name| ctx.terminal(&name).map(|term| (name, term)))
    else {
        return Ok(ELispExp::nil());
    };
    let Copied {
        text,
        runs,
        point,
        prompts,
        links,
    } = copy_text(&term.console.screen());
    let copy = format!("{name} copy");
    if ctx.with_buffer(&copy, |_| ()).is_none() {
        ctx.new_buffer_as(&copy, None, None, BufferRole::View, &env);
    }
    let category: Arc<str> = Arc::from(COPY_CATEGORY);
    let filled = ctx.with_buffer_mut(&copy, |buf| {
        if buf.role() != BufferRole::View {
            return false;
        }
        buf.adopt_text(&text);
        for (start, end, style) in runs {
            buf.overlays
                .add_styled(start, end, style, 0, category.clone());
        }
        super::movement::goto_offset(&mut buf.text, point);
        let number = |n: usize| ELispExp::<B>::number(n as f64);
        buf.put_data(
            &super::buffers::lisp_key(COPY_PROMPTS),
            ELispExp::proper_list(prompts.into_iter().map(number).collect()),
        );
        buf.put_data(
            &super::buffers::lisp_key(COPY_LINKS),
            ELispExp::proper_list(
                links
                    .into_iter()
                    .map(|(start, end, uri)| {
                        ELispExp::proper_list(vec![
                            number(start),
                            number(end),
                            ELispExp::string(uri),
                        ])
                    })
                    .collect(),
            ),
        );
        true
    });
    if filled != Some(true) {
        return Err(EvalError::RuntimeMessage(format!(
            "term-copy: {copy} is in use"
        )));
    }
    Ok(ELispExp::string(copy))
});

pub const TERM_ANSWER_CLIPBOARD_DOC: &str = "(term-answer-clipboard TARGETS TEXT &optional NAME): \
         Answer the program of the terminal NAME, or of the current buffer's terminal, which asked \
         with OSC 52 what the selections TARGETS hold, as its clipboard event named them: they \
         hold TEXT. Return t; nil when there is no such terminal running, or the program is not \
         reading.\n\n\
         Example:\n\
         (term-answer-clipboard \"c\" (or (current-kill) \"\") \"*sh*\")";

primitive!(term_answer_clipboard, args, _env, ctx, {
    arity(args, 2, 3)?;
    let targets = args::text(args.first())?;
    let text = args::text(args.get(1))?;
    let Some(term) = terminal_named(ctx, args.get(2))? else {
        return Ok(ELispExp::nil());
    };
    Ok(ELispExp::boolean(
        term.console.send(input::clipboard(&targets, &text)),
    ))
});

pub const TERM_LIST_DOC: &str = "(term-list): Return the names of the terminals, in order: \
         those whose program runs, and those whose program has ended, until their name is used \
         again.\n\n\
         Example:\n\
         (member \"*sh*\" (term-list))";

primitive!(term_list, args, _env, ctx, {
    exact_arity(args, 0)?;
    Ok(ELispExp::proper_list(
        ctx.terminal_names()
            .into_iter()
            .map(ELispExp::string)
            .collect(),
    ))
});

/// Registers the primitives of the terminal.
///
/// Called by [`super::install_primitives`].
pub(super) fn install<B: BufferTrait>(into: &Registry<B>) {
    into.function("term-start", term_start, TERM_START_DOC);
    into.function("term-send-key", term_send_key, TERM_SEND_KEY_DOC);
    into.function("term-send-string", term_send_string, TERM_SEND_STRING_DOC);
    into.function("term-stop", term_stop, TERM_STOP_DOC);
    into.function("term-copy", term_copy, TERM_COPY_DOC);
    into.function(
        "term-answer-clipboard",
        term_answer_clipboard,
        TERM_ANSWER_CLIPBOARD_DOC,
    );
    into.function("term-list", term_list, TERM_LIST_DOC);
}
