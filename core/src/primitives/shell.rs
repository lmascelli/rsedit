//! Running a shell command: in the background, its output appended to a
//! buffer as it comes, by a thread of its own that `stop-worker` or closing
//! the buffer stops; or at once, for its output as a string.
//!
//! Design: `doc/architettura-editor.typ, <comandi-shell>`.
use super::*;
use crate::buffer::Buffer;
use crate::host::Host;
use crate::host::local::{self, Leads, Spec};
use crate::host::process::{
    BATCH, Channels, Ended, Process, abandon, cannot_run, incomplete_tail, read_some, reap,
    spawn_remote, stop_process,
};
use crate::host::remote::connection::Connection;
use crate::term::lines::{Lines, Rendered};
use crate::ui::cell_style;
use crate::work::{Stop, WorkId};
use std::borrow::Cow;
use std::io::{Read, Write};
use std::sync::{Arc, Mutex, PoisonError};

/// The buffer the first shell command writes into.
const OUTPUT_BUFFER: &str = "*Shell Output*";

/// The category of the overlays that colour what a line reader renders.
const LINES_CATEGORY: &str = "line-reader";

/// Returns how COMMAND runs through the shell of HOST, so that what is typed
/// means what it would at a prompt: pipes, redirection, globs and all. It
/// starts in DIRECTORY, there, and stays there whatever the editor does next:
/// the process's own directory is never what it is given. Here it is the
/// platform's shell, with the environment of CTX and what `setenv` changed;
/// on another machine, that machine's, whatever this one is -- `cmd /C` on
/// Windows, `/bin/sh` elsewhere -- with the login environment there. Nothing
/// types at it.
fn shell_invocation<B: BufferTrait>(
    ctx: &EditorState<B>,
    host: &Host,
    command: &str,
    directory: &str,
) -> Spec {
    #[cfg(windows)]
    let here = ("cmd", "/C");
    #[cfg(not(windows))]
    let here = ("/bin/sh", "-c");
    let ((program, flag), variables) = match host {
        Host::Local => (here, ctx.apply_environment()),
        Host::Remote(connection) => {
            let windows = connection
                .hello()
                .is_some_and(|hello| hello.os == "windows");
            let there = if windows {
                ("cmd", "/C")
            } else {
                ("/bin/sh", "-c")
            };
            (there, Vec::new())
        }
    };
    Spec {
        program: program.to_string(),
        arguments: vec![flag.to_string(), command.to_string()],
        directory: directory.to_string(),
        variables,
        input: false,
        merged: false,
        leads: Leads::Nothing,
    }
}

/// The output of a shell command, and the input [`feed`] writes.
type Started = (Process, Box<dyn Read + Send>, Option<Box<dyn Write + Send>>);

/// Starts COMMAND in DIRECTORY, on its machine, with its standard output and
/// error going into one pipe, and returns the process and the pipe's reading
/// end; with INPUT, its standard input too, for [`feed`]. Returns what to say
/// when it could not be started.
fn start<B: BufferTrait>(
    ctx: &EditorState<B>,
    command: &str,
    directory: &str,
    input: bool,
) -> Result<Started, String> {
    let (_, host, there) = super::files::connected_host(ctx, directory)
        .map_err(|why| format!("Cannot run the shell: {why}"))?;
    let mut invocation = shell_invocation(ctx, &host, command, &there);
    invocation.input = input;
    invocation.merged = true;
    // A group of its own, led by the shell: what stopping it reaches.
    invocation.leads = Leads::Group;
    if let Host::Remote(connection) = &host {
        let (process, channels) = spawn_remote(connection, &invocation)?;
        // Without INPUT its input ends now, and it has nothing to read.
        let stdin = input.then(|| Box::new(channels.input) as Box<dyn Write + Send>);
        return Ok((process, Box::new(channels.output), stdin));
    }
    let (mut child, output) =
        local::spawn_shell(invocation).map_err(|why| cannot_run("the shell", directory, &why))?;
    let stdin = child
        .stdin
        .take()
        .map(|stdin| Box::new(stdin) as Box<dyn Write + Send>);
    let output = Box::new(output.expect("merged output has a pipe"));
    Ok((Process::local(Some(child)), output, stdin))
}

/// Writes INPUT into STDIN, a command's standard input, on a thread of its
/// own, and closes it: the end of the input is the end of INPUT. A thread,
/// because a command may print before it has read it all, and what it prints
/// is read only once this has returned. A command that ends without reading
/// it all takes the pipe with it, and the thread ends then.
fn feed(mut stdin: impl Write + Send + 'static, input: &str) -> std::io::Result<()> {
    let input = input.to_string();
    std::thread::Builder::new()
        .name("shell command input".into())
        .spawn(move || {
            let _ = stdin.write_all(input.as_bytes());
        })?;
    Ok(())
}

/// Returns the optional argument at INDEX: a string, or nil or absent for
/// none.
fn optional_input<B: BufferTrait>(
    args: &[ELispExp<B>],
    index: usize,
) -> Result<Option<String>, EvalError<EditorState<B>>> {
    match args.get(index) {
        None => Ok(None),
        Some(exp) if exp.is_nil() => Ok(None),
        Some(ELispExp::String(input)) => Ok(Some(input.to_string())),
        Some(other) => Err(EvalError::WrongArgumentType {
            expected: "String to give the command as its input, or nil".into(),
            got: other.clone(),
        }),
    }
}

/// One command, and the buffer it writes into.
struct ShellCommand {
    process: Process,
    output: Box<dyn Read + Send>,
    buffer: String,
}

/// Takes one off the count of running commands when it goes, however the
/// thread ends: the one writing into the buffer it names.
struct Running<'a, B: BufferTrait>(&'a EditorState<B>, String);

impl<B: BufferTrait> Drop for Running<'_, B> {
    fn drop(&mut self) {
        self.0.finish_shell_command(&self.1);
    }
}

impl ShellCommand {
    /// Reads the command's output into its buffer until it ends or is
    /// stopped, then waits for it and says how it went. ME is the thread's own
    /// number: what the buffer knows its writer by.
    fn run<B: BufferTrait>(self, state: &EditorState<B>, stop: &Stop, me: WorkId) {
        // Last of all, after the trailer: `shell-command-running-p` must not
        // say it is over before the buffer does.
        let _running = Running(state, self.buffer.clone());
        let ShellCommand {
            process,
            mut output,
            buffer,
        } = self;
        stop.on_cancel({
            let process = process.clone();
            move || stop_process(&process)
        });
        let write = |text: &str| {
            if state.append_as_writer(&buffer, me, text) {
                state.changed_in_background();
            }
        };
        // The output, read a line at a time: its colours become overlays,
        // and a CR writes over the line.
        let mut lines = Lines::default();
        let mut render = |text: &str| {
            if state.render_as_writer(&buffer, me, &lines.feed(text.as_bytes())) {
                state.changed_in_background();
            }
            lines.at_line_start()
        };
        // Whether what has been written ends a line, so that the trailer
        // never lands at the end of somebody else's.
        let mut at_line_start = true;
        let mut batch = vec![0; BATCH];
        // Read and not shown yet: the start of a character whose end has not
        // arrived.
        let mut pending = Vec::new();
        while !stop.is_cancelled() {
            match read_some(&mut output, &mut batch) {
                Ok(0) => break,
                Ok(read) => {
                    pending.extend_from_slice(&batch[..read]);
                    let cut = pending.len() - incomplete_tail(&pending);
                    let text = String::from_utf8_lossy(&pending[..cut]);
                    if !text.is_empty() {
                        at_line_start = render(&text);
                    }
                    pending.drain(..cut);
                }
                // Its connection has ended: the trailer says so.
                Err(_) if process.lost() => break,
                Err(why) => {
                    let gap = if at_line_start { "" } else { "\n" };
                    write(&format!("{gap}[the output could not be read: {why}]\n"));
                    at_line_start = true;
                    stop_process(&process);
                    break;
                }
            }
        }
        if !pending.is_empty() && !stop.is_cancelled() {
            at_line_start = render(&String::from_utf8_lossy(&pending));
        }
        // Closed before the wait: anything of it still writing finds nobody
        // reading, and goes.
        drop(output);
        let status = reap(&process);
        let (trailer, ended) = if stop.is_cancelled() {
            (
                "--- killed ---\n".to_string(),
                ELispExp::symbol("killed".into()),
            )
        } else {
            match status {
                Ok(Ended::Exited(code)) => (
                    format!("--- exited {code} ---\n"),
                    ELispExp::proper_list(vec![
                        ELispExp::symbol("exit".into()),
                        ELispExp::number(f64::from(code)),
                    ]),
                ),
                // Killed by a signal, which has no exit code to report.
                Ok(Ended::Killed(_)) => (
                    "--- killed ---\n".to_string(),
                    ELispExp::symbol("killed".into()),
                ),
                Ok(Ended::Lost) => (
                    "--- connection lost ---\n".to_string(),
                    ELispExp::symbol("lost".into()),
                ),
                Err(why) => (
                    format!("--- could not be waited for: {why} ---\n"),
                    ELispExp::proper_list(vec![
                        ELispExp::symbol("error".into()),
                        ELispExp::string(why.to_string()),
                    ]),
                ),
            }
        };
        let gap = if at_line_start { "" } else { "\n" };
        write(&format!("{gap}{trailer}"));
        // After the trailer, so that a function on the hook finds the buffer
        // as it will stay; owed whether or not the command was stopped.
        state.owe_last_call(
            &buffer,
            ELispExp::symbol("shell-command--ended".into()),
            vec![ELispExp::string(buffer.clone()), ended],
        );
    }
}

pub const SHELL_COMMAND_START_DOC: &str = "(shell-command-start COMMAND &optional MODE PRODUCER BUFFER INPUT \
         &key :query): Run \
         COMMAND, a string, with the shell in the background, and return at once the name of the \
         buffer its output goes into. It runs in `working-directory', which the buffer keeps as \
         its own, and reads the string INPUT if given. The buffer is read-only and in major \
         mode MODE, `shell-output-mode' unless given; its first line is the command, and its \
         last says how it ended, as --- exited 0 ---. It is BUFFER, *Shell Output* by default, \
         reused once its command has ended, else BUFFER<2>; PRODUCER, a symbol such as \
         compile, reuses the newest it filled when `results-reuse-buffer' is set. `stop-worker' with the \
         buffer's name stops the command, and so does closing the buffer; C-x C-c asks about \
         it unless :query is nil. Return nil, saying why, when the shell cannot start.\n\n\
         Example:\n\
         (shell-command-start \"sort\" nil nil nil \"b\\na\\n\")\n\
         (shell-command-start \"make\" 'compilation-mode 'compile \"*app-compile*\")";

primitive!(shell_command_start, args, env, ctx, {
    let (args, keywords) = args::with_keywords("shell-command-start", args, 1, 5, &[":query"])?;
    let query = keywords.get(":query").is_none_or(|query| query.is_truthy());
    let Some(ELispExp::String(command)) = args.first() else {
        return Err(EvalError::WrongArgumentType {
            expected: "String".into(),
            got: args.first().cloned().unwrap_or_else(ELispExp::nil),
        });
    };
    let mode = args::optional_name(args.get(1), "Symbol naming a mode")?
        .unwrap_or_else(|| "shell-output-mode".to_string());
    let producer = args::optional_name(args.get(2), "Symbol naming a producer")?;
    let stem = match args.get(3) {
        None => OUTPUT_BUFFER.to_string(),
        Some(exp) if exp.is_nil() => OUTPUT_BUFFER.to_string(),
        Some(ELispExp::String(name)) if !name.is_empty() => name.to_string(),
        Some(other) => {
            return Err(EvalError::WrongArgumentType {
                expected: "String naming a buffer, or nil".into(),
                got: other.clone(),
            });
        }
    };
    let input = optional_input(args, 4)?;
    // Asked before the output buffer is made, which may become current: where
    // the command runs is where it was asked for.
    let directory = ctx.default_directory();
    let (process, output, stdin) = match start(ctx, command, &directory, input.is_some()) {
        Ok(started) => started,
        Err(why) => {
            ctx.set_echo_message(&why);
            return Ok(ELispExp::nil());
        }
    };
    ctx.remember_child_process(&process);

    if let (Some(stdin), Some(input)) = (stdin, &input)
        && feed(stdin, input).is_err()
    {
        abandon(&process);
        ctx.set_echo_message(&cannot_start_thread(ctx, "the command's input"));
        return Ok(ELispExp::nil());
    }

    let name = if let Some(producer) = producer {
        ctx.prepare_results_buffer(&producer, &stem, &mode, None, &env)
    } else {
        // The output of a command that has ended is not kept for it: the
        // next one takes its buffer, emptied, as M-! in Emacs does. One still
        // running keeps its own, and the next has STEM<2>, or the first of
        // those whose command has ended in turn. The threads are listed first
        // for what listing them does: a thread that has ended gives its name
        // up only once it is reaped, which listing them does.
        ctx.work().threads();
        let ended = |name: &str| {
            !ctx.work().is_named(name)
                && ctx
                    .with_buffer(name, |buf| {
                        buf.writer.is_none()
                            && buf.file_path.is_none()
                            && buf.current_mode == mode
                            && buf.role().derives_from(crate::buffer::BufferRole::View)
                    })
                    .unwrap_or(false)
        };
        let reused = std::iter::once(stem.clone())
            .chain((2..).map(|n| format!("{stem}<{n}>")))
            .take_while(|name| ctx.has_buffer(name) || ctx.work().is_named(name))
            .find(|name| ended(name));

        match reused {
            Some(name) => ctx
                .with_buffer_mut(&name, |buf| {
                    buf.adopt_text("");
                    buf.text.cursor_move(0, 0);
                })
                .map(|()| name),
            None => {
                let name = ctx.free_name_for_work(&stem);

                // Output to read, as a listing is, whether or not it is one.
                ctx.new_buffer_as(
                    &name,
                    None,
                    Some(mode),
                    crate::buffer::BufferRole::View,
                    &env,
                )
                .filter(|name| ctx.has_buffer(name))
            }
        }
    };

    let Some(name) = name else {
        abandon(&process);
        return Ok(ELispExp::nil());
    };

    ctx.append_to_buffer(&name, &format!("$ {command}\n"));

    ctx.with_buffer_mut(&name, |buf| {
        buf.set_read_only(true);
        // Set on a reused buffer too: its last command may have run elsewhere.
        buf.directory = Some(directory);
    });

    let task = ShellCommand {
        process: process.clone(),
        output,
        buffer: name.clone(),
    };
    // Counted before the thread starts, so that the count is up the moment
    // this returns rather than once the thread gets going.
    ctx.begin_shell_command(&name, query);
    if ctx
        .spawn_writer(&name, move |state, stop, me| task.run(state, stop, me))
        .is_none()
    {
        // Refused once the editor has shut down, or when the system gives no
        // thread: the task went without running, so nothing reads the process
        // and nothing will.
        ctx.finish_shell_command(&name);
        abandon(&process);
        ctx.set_echo_message(&cannot_start_thread(ctx, "the command"));
        return Ok(ELispExp::nil());
    }
    Ok(ELispExp::string(name))
});

pub const SHELL_COMMAND_ENDED_DOC: &str = "(shell-command--ended BUFFER STATUS): Run \
         shell-command-end-functions with BUFFER and STATUS. Not called directly -- the thread \
         of a shell command owes it to the command thread as the command ends.";

primitive!(shell_command_ended, args, env, ctx, {
    if args.len() != 2 {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 2,
            got: args.len(),
        });
    }
    ctx.run_hook_with(
        "shell-command-end-functions",
        args,
        crate::editor::HookRun::All,
        &env,
    );
    Ok(ELispExp::nil())
});

pub const SHELL_COMMAND_RUNNING_P_DOC: &str = "(shell-command-running-p): Return how many shell \
         commands are running, or nil when none is.\n\n\
         Example:\n\
         (if (shell-command-running-p) (message \"A command is still running\"))";

primitive!(shell_command_running_p, _args, _env, ctx, {
    let running = ctx.shell_commands_running();
    Ok(if running == 0 {
        ELispExp::nil()
    } else {
        ELispExp::number(running as f64)
    })
});

/// Returns ARGUMENT written so that the shell reads it as one word, as it is:
/// between single quotes for `/bin/sh`, each single quote inside it written
/// `'\''`; between double quotes for `cmd`, each double quote inside doubled.
pub(crate) fn shell_quote(argument: &str) -> String {
    if cfg!(windows) {
        format!("\"{}\"", argument.replace('"', "\"\""))
    } else {
        format!("'{}'", argument.replace('\'', "'\\''"))
    }
}

pub const SHELL_QUOTE_ARGUMENT_DOC: &str = "(shell-quote-argument ARGUMENT): Return ARGUMENT, a \
         string, quoted so that the shell reads it as one word, exactly as written: spaces, `;', \
         `*', `$' and quotes and all. For a name put into a command line, which the shell would \
         otherwise read as more of the command.\n\n\
         Example:\n\
         (shell-command-to-string (concat \"ls -l \" (shell-quote-argument file)))";

primitive!(shell_quote_argument, args, _env, _ctx, {
    exact_arity(args, 1)?;
    let Some(ELispExp::String(argument)) = args.first() else {
        return Err(EvalError::WrongArgumentType {
            expected: "String".into(),
            got: args.first().cloned().unwrap_or_else(ELispExp::nil),
        });
    };
    Ok(ELispExp::string(shell_quote(argument)))
});

pub const SHELL_COMMAND_TO_STRING_DOC: &str = "(shell-command-to-string COMMAND &optional INPUT): Run \
         COMMAND with the shell in `working-directory', on its machine, wait for it to end, and return what it \
         printed on its standard output, newline and all; nil, saying why, when the shell cannot \
         be started. INPUT, a string, is what it reads on its standard input; without it, it has \
         nothing to read. What it printed on standard error is left out, and how it ended makes \
         no difference. The editor waits with it, so it is for a command that answers at once: \
         `shell-command-start' runs one that may not.\n\n\
         Example:\n\
         (shell-command-to-string \"git rev-parse --short HEAD\")\n\
         (shell-command-to-string \"sort\" \"b\\na\\n\") => \"a\\nb\\n\"";

primitive!(shell_command_to_string, args, _env, ctx, {
    let Some(ELispExp::String(command)) = args.first() else {
        return Err(EvalError::WrongArgumentType {
            expected: "String".into(),
            got: args.first().cloned().unwrap_or_else(ELispExp::nil),
        });
    };
    let input = optional_input(args, 1)?;
    let directory = ctx.default_directory();
    let output = super::files::connected_host(ctx, &directory)
        .map_err(|why| format!("Cannot run the shell: {why}"))
        .and_then(|(_, host, there)| {
            let mut invocation = shell_invocation(ctx, &host, command, &there);
            invocation.input = input.is_some();
            if let Host::Remote(connection) = &host {
                return output_there(connection, &invocation, input.as_deref());
            }
            let output = local::spawn_shell(invocation).and_then(|(mut child, _)| {
                if let (Some(stdin), Some(input)) = (child.stdin.take(), &input)
                    && let Err(why) = feed(stdin, input)
                {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(why);
                }
                child.wait_with_output()
            });
            output
                .map(|output| output.stdout)
                .map_err(|why| cannot_run("the shell", &directory, &why))
        });
    match output {
        Ok(stdout) => Ok(ELispExp::string(
            String::from_utf8_lossy(&stdout).to_string(),
        )),
        Err(why) => {
            ctx.set_echo_message(&why);
            Ok(ELispExp::nil())
        }
    }
});

/// Runs INVOCATION on CONNECTION's machine, INPUT what it reads, and returns
/// what it printed on its standard output once that has ended, or what to
/// say when it could not be run. Its errors are let go as they come.
fn output_there(
    connection: &Arc<Connection>,
    invocation: &Spec,
    input: Option<&str>,
) -> Result<Vec<u8>, String> {
    let cannot = |why: std::io::Error| format!("Cannot run {}: {why}", invocation.program);
    let (process, channels) = spawn_remote(connection, invocation)?;
    let Channels {
        input: stdin,
        mut output,
        errors,
    } = channels;
    drop(errors);
    match input {
        Some(input) => feed(stdin, input).map_err(|why| {
            abandon(&process);
            cannot(why)
        })?,
        // Its input ends now, and it has nothing to read.
        None => drop(stdin),
    }
    let mut stdout = Vec::new();
    let read = output.read_to_end(&mut stdout);
    let _ = reap(&process);
    read.map_err(cannot)?;
    Ok(stdout)
}

pub const PARSE_OVERSTRIKE_DOC: &str = "(parse-overstrike TEXT): Return TEXT without the \
         overstrike man prints for a terminal, and where it was, as (PLAIN SPANS). A character, a \
         backspace and the same character again is bold; an underscore, a backspace and a \
         character is underlined. Each of SPANS is (START END bold) or (START END underline), a \
         run of characters counted in PLAIN from 0.\n\n\
         Example:\n\
         (parse-overstrike (shell-command-to-string \"printf 'N\\\\bNA\\\\bAM\\\\bME\\\\bE'\"))\n\
         => (\"NAME\" ((0 4 bold)))";

primitive!(parse_overstrike, args, _env, _ctx, {
    let Some(ELispExp::String(text)) = args.first() else {
        return Err(EvalError::WrongArgumentType {
            expected: "String".into(),
            got: args.first().cloned().unwrap_or_else(ELispExp::nil),
        });
    };

    #[derive(PartialEq, Clone, Copy)]
    enum Kind {
        Bold,
        Underline,
    }

    let mut plain = String::with_capacity(text.len());
    // What each character of `plain` is emphasised as, by character index.
    let mut marks: Vec<Option<Kind>> = Vec::new();
    // The character just written, so a backspace knows what it is undoing.
    let mut previous: Option<char> = None;

    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\u{8}' {
            plain.push(c);
            marks.push(None);
            previous = Some(c);
            continue;
        }
        // A backspace says the last character did not count. What replaces it
        // says which kind of emphasis this was: the same character again is
        // bold, an underscore before it was underline.
        let Some(struck) = previous else {
            // A backspace with nothing before it. Nothing to undo, and nothing
            // to mark.
            continue;
        };
        plain.pop();
        marks.pop();
        let Some(&next) = chars.peek() else {
            // Trailing backspace: the character it removed is simply gone.
            previous = None;
            continue;
        };
        chars.next();
        let kind = if struck == '_' && next != '_' {
            Kind::Underline
        } else if next == '_' && struck != '_' {
            // `x\b_`, which some formatters emit for the same thing.
            Kind::Underline
        } else {
            Kind::Bold
        };
        // The character that survives is the one that is not the underscore,
        // so that an underlined `e` reads as `e` rather than as `_`.
        let shown = if kind == Kind::Underline && next == '_' {
            struck
        } else {
            next
        };
        plain.push(shown);
        marks.push(Some(kind));
        previous = Some(shown);
    }

    // Runs of the same kind become one span, because a word emphasised letter
    // by letter is one emphasised word -- and an overlay per character would
    // be a thousand overlays for a manual page.
    let mut spans = Vec::new();
    let mut run: Option<(usize, Kind)> = None;
    for (index, mark) in marks.iter().enumerate() {
        match (run, mark) {
            (Some((_, kind)), Some(here)) if kind == *here => {}
            (Some((start, kind)), _) => {
                spans.push((start, index, kind));
                run = mark.map(|kind| (index, kind));
            }
            (None, Some(kind)) => run = Some((index, *kind)),
            (None, None) => {}
        }
    }
    if let Some((start, kind)) = run {
        spans.push((start, marks.len(), kind));
    }

    let spans = spans
        .into_iter()
        .map(|(start, end, kind)| {
            ELispExp::proper_list(vec![
                ELispExp::number(start as f64),
                ELispExp::number(end as f64),
                ELispExp::symbol(
                    match kind {
                        Kind::Bold => "bold",
                        Kind::Underline => "underline",
                    }
                    .to_string(),
                ),
            ])
        })
        .collect();

    Ok(ELispExp::proper_list(vec![
        ELispExp::string(plain),
        ELispExp::proper_list(spans),
    ]))
});

/// Returns what to say when the thread that would read WHAT could not be
/// started: the editor's work has shut down, or the system gave no thread.
/// Two causes, said apart: the message once said a shutdown for both.
pub(crate) fn cannot_start_thread<B: BufferTrait>(ctx: &EditorState<B>, what: &str) -> String {
    if ctx.work().is_shut_down() {
        "The editor's background work has shut down".to_string()
    } else {
        format!("Cannot start {what}: the system gave no thread for it")
    }
}

/// Puts point back in BUF, where it was at POINT before a program's output,
/// which ended at AT, was written from FROM to END: on what it was on. From AT
/// on it goes with the text, and in what was written over, to where that
/// starts.
///
/// An insertion leaves point after it, which the person reading an output
/// higher up would be taken from at every piece.
fn keep_point<B: BufferTrait>(
    buf: &mut Buffer<B>,
    point: usize,
    at: usize,
    from: usize,
    end: usize,
) {
    let point = if point >= at {
        point - at + end
    } else {
        point.min(from)
    };
    if buf.text.cursor_pos_1d() != point {
        super::movement::goto_offset(&mut buf.text, point);
    }
}

/// Puts TEXT, a program's output, into BUF as it is, where the output ends,
/// at AT; point stays on what it was on. Returns where the output ends then,
/// or `None` when the buffer refused.
pub(crate) fn insert_output<B: BufferTrait>(
    buf: &mut Buffer<B>,
    at: usize,
    text: &str,
) -> Option<usize> {
    let at = at.min(buf.text.len());
    let point = buf.text.cursor_pos_1d();
    if !super::edits::insert_text(buf, at, text) {
        return None;
    }
    let end = at + text.chars().count();
    keep_point(buf, point, at, at, end);
    Some(end)
}

/// Writes output where the person types into BUF, at AT, with WRITE, which
/// returns where the output ends then, or `None` when the buffer refused;
/// returns the same. The point of a window without focus goes there from AT,
/// or what is typed once it has the focus again would go into the output.
fn write_before_input<B: BufferTrait>(
    buf: &mut Buffer<B>,
    at: usize,
    write: impl FnOnce(&mut Buffer<B>) -> Option<usize>,
) -> Option<usize> {
    let windows = buf.markers.windows_at(at);
    let end = write(buf)?;
    for window in windows {
        buf.markers.set(window, end);
    }
    Some(end)
}

/// Puts RENDERED, what a line reader made of a read, into BUF where the
/// output ends, at AT: what it wrote over goes, its text comes in its place,
/// and its styles are overlays; point stays on what it was on. Returns where
/// the output ends then, or `None` when the buffer refused.
pub(crate) fn render_lines<B: BufferTrait>(
    buf: &mut Buffer<B>,
    at: usize,
    rendered: &Rendered,
) -> Option<usize> {
    let at = at.min(buf.text.len());
    let from = at.saturating_sub(rendered.delete);
    let point = buf.text.cursor_pos_1d();
    if !super::edits::delete_range(buf, from, at)
        || !super::edits::insert_text(buf, from, &rendered.text)
    {
        return None;
    }
    let category: Arc<str> = Arc::from(LINES_CATEGORY);
    for (start, end, style) in &rendered.spans {
        buf.overlays
            .add_styled(from + start, from + end, cell_style(style), 0, category.clone());
    }
    let end = from + rendered.text.chars().count();
    keep_point(buf, point, at, from, end);
    Some(end)
}

pub const INSERT_OUTPUT_DOC: &str = "(insert-output TEXT POSITION): Insert TEXT in the current \
         buffer as it is, where a program's output ends, at POSITION, and return where it ends \
         now, or nil when the buffer refuses it. Point, and the point of every window showing the \
         buffer, goes with the text from POSITION on, so that what is being typed there stays \
         after the output, and stays where it is before it. `make-line-reader' does the same with \
         the colours.\n\n\
         Example:\n\
         (insert-output \"done\\n\" (point-max))";

primitive!(insert_output_at, args, _env, ctx, {
    exact_arity(args, 2)?;
    let (Some(ELispExp::String(text)), Some(ELispExp::Number(at))) = (args.first(), args.get(1))
    else {
        return Err(EvalError::WrongArgumentType {
            expected: "String and the Number of a position".into(),
            got: ELispExp::proper_list(args.to_vec()),
        });
    };
    let end = ctx.with_current_buffer_mut(|buf| {
        let at = (at.max(0.0) as usize).min(buf.text.len());
        write_before_input(buf, at, |buf| insert_output(buf, at, text))
    });
    Ok(match end {
        Some(end) => ELispExp::number(end as f64),
        None => super::edits::edited(ctx, false),
    })
});

pub const MAKE_LINE_READER_DOC: &str = "(make-line-reader): Return a function that shows a \
         program's output in the current buffer. Called with TEXT, what the program wrote, and \
         POSITION, where its output ends, it puts TEXT there with its colours as overlays, writes \
         over the line after a \\r or a \\b, erases it at ESC [ K, takes every other sequence \
         out, and returns (END DIRECTORY...): where the output ends now, and what each OSC 7 named. \
         Point, and the point of every window, stay on what they were on, as with \
         `insert-output'.\n\n\
         Example:\n\
         (funcall (make-line-reader) \"\\e[31mred\\e[0m\\n\" (point-max))";

primitive!(make_line_reader, args, _env, _ctx, {
    exact_arity(args, 0)?;
    let lines = Arc::new(Mutex::new(Lines::default()));
    Ok(ELispExp::native(
        move |args: &[ELispExp<B>], _env, ctx: &EditorState<B>| {
            let (Some(ELispExp::String(text)), Some(ELispExp::Number(at))) =
                (args.first(), args.get(1))
            else {
                return Err(EvalError::WrongArgumentType {
                    expected: "String and the Number of a position".into(),
                    got: ELispExp::proper_list(args.to_vec()),
                });
            };
            let at = at.max(0.0) as usize;
            let done = ctx.with_current_buffer_mut(|buf| {
                let at = at.min(buf.text.len());
                let mut lines = lines.lock().unwrap_or_else(PoisonError::into_inner);
                lines.follow(buf.text.cursor_1d_to_2d(at).1);
                let rendered = lines.feed(text.as_bytes());
                let end = write_before_input(buf, at, |buf| render_lines(buf, at, &rendered))?;
                Some((end, rendered.directories))
            });
            Ok(match done {
                Some((end, directories)) => ELispExp::proper_list(
                    std::iter::once(ELispExp::number(end as f64))
                        .chain(directories.into_iter().map(ELispExp::string))
                        .collect(),
                ),
                None => ELispExp::nil(),
            })
        },
        Some(Cow::Borrowed("(READER TEXT POSITION): see `make-line-reader'.")),
    ))
});

/// Registers the primitives that run a shell command.
///
/// Called by [`super::install_primitives`].
pub(super) fn install<B: BufferTrait>(into: &Registry<B>) {
    // A function and not a command: run from M-x it would start the command
    // and show nothing. `shell-command` is the command that shows it.
    into.function(
        "shell-command-start",
        shell_command_start,
        SHELL_COMMAND_START_DOC,
    );
    into.function(
        "shell-command-to-string",
        shell_command_to_string,
        SHELL_COMMAND_TO_STRING_DOC,
    );
    into.function("parse-overstrike", parse_overstrike, PARSE_OVERSTRIKE_DOC);
    into.function("make-line-reader", make_line_reader, MAKE_LINE_READER_DOC);
    into.function("insert-output", insert_output_at, INSERT_OUTPUT_DOC);
    into.function(
        "shell-quote-argument",
        shell_quote_argument,
        SHELL_QUOTE_ARGUMENT_DOC,
    );
    into.function(
        "shell-command-running-p",
        shell_command_running_p,
        SHELL_COMMAND_RUNNING_P_DOC,
    );
    into.function(
        "shell-command--ended",
        shell_command_ended,
        SHELL_COMMAND_ENDED_DOC,
    );
}
