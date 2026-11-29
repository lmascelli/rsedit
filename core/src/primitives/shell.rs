//! Running a shell command: in the background, its output appended to a
//! buffer as it comes, by a thread of its own that `stop-worker` or closing
//! the buffer stops; or at once, for its output as a string.
//!
//! Design: `doc/architettura-editor.typ, <comandi-shell>`.
use super::child_process::{
    BATCH, Process, abandon, in_own_group, incomplete_tail, read_some, reap, stop_process,
};
use super::*;
use crate::work::{Stop, WorkId};
use std::io::{PipeReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};

/// The buffer the first shell command writes into.
const OUTPUT_BUFFER: &str = "*Shell Output*";

/// Builds the command that runs COMMAND through the platform's shell, so
/// that what is typed means what it would at a prompt: pipes, redirection,
/// globs and all. It starts in DIRECTORY, and stays there whatever the editor
/// does next: the process's own directory is never what it is given. It has
/// the environment of CTX, with what `setenv` changed.
fn shell_invocation<B: BufferTrait>(
    ctx: &EditorState<B>,
    command: &str,
    directory: &str,
) -> Command {
    #[cfg(windows)]
    let mut child = {
        let mut c = Command::new("cmd");
        c.arg("/C").arg(command);
        c
    };
    #[cfg(not(windows))]
    let mut child = {
        let mut c = Command::new("/bin/sh");
        c.arg("-c").arg(command);
        c
    };
    child.current_dir(directory);
    ctx.apply_environment(&mut child);
    // Nothing types at it. Without this a command that reads standard input
    // inherits the terminal and fights the editor for keystrokes.
    child.stdin(Stdio::null());
    child
}

/// Starts COMMAND in DIRECTORY with its standard output and error going into
/// one pipe, and returns the process and the pipe's reading end. With INPUT,
/// its standard input is a pipe, left in the process for [`feed`].
fn start<B: BufferTrait>(
    ctx: &EditorState<B>,
    command: &str,
    directory: &str,
    input: bool,
) -> std::io::Result<(Child, PipeReader)> {
    let (output, writer) = std::io::pipe()?;
    let mut invocation = shell_invocation(ctx, command, directory);
    invocation.stdout(writer.try_clone()?).stderr(writer);
    if input {
        invocation.stdin(Stdio::piped());
    }
    // A group of its own, led by the shell: what stopping it reaches.
    in_own_group(&mut invocation);
    let child = invocation.spawn()?;
    // The writing ends the command still holds go with it. Until they have,
    // the pipe never ends, however long ago the process did.
    drop(invocation);
    Ok((child, output))
}

/// Writes INPUT into STDIN, a command's standard input, on a thread of its
/// own, and closes it: the end of the input is the end of INPUT. A thread,
/// because a command may print before it has read it all, and what it prints
/// is read only once this has returned. A command that ends without reading
/// it all takes the pipe with it, and the thread ends then.
fn feed(mut stdin: ChildStdin, input: &str) -> std::io::Result<()> {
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
    output: PipeReader,
    buffer: String,
}

/// Takes one off the count of running commands when it goes, however the
/// thread ends.
struct Running<'a, B: BufferTrait>(&'a EditorState<B>);

impl<B: BufferTrait> Drop for Running<'_, B> {
    fn drop(&mut self) {
        self.0.finish_shell_command();
    }
}

impl ShellCommand {
    /// Reads the command's output into its buffer until it ends or is
    /// stopped, then waits for it and says how it went. ME is the thread's own
    /// number: what the buffer knows its writer by.
    fn run<B: BufferTrait>(self, state: &EditorState<B>, stop: &Stop, me: WorkId) {
        // Last of all, after the trailer: `shell-command-running-p` must not
        // say it is over before the buffer does.
        let _running = Running(state);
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
                        at_line_start = text.ends_with('\n');
                        write(&text);
                    }
                    pending.drain(..cut);
                }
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
            let text = String::from_utf8_lossy(&pending);
            at_line_start = text.ends_with('\n');
            write(&text);
        }
        // Closed before the wait: anything of it still writing finds nobody
        // reading, and goes.
        drop(output);
        let status = reap(&process);
        let trailer = if stop.is_cancelled() {
            "--- killed ---\n".to_string()
        } else {
            match status {
                Ok(status) => match status.code() {
                    Some(code) => format!("--- exited {code} ---\n"),
                    // Killed by a signal, which has no exit code to report.
                    None => "--- killed ---\n".to_string(),
                },
                Err(why) => format!("--- could not be waited for: {why} ---\n"),
            }
        };
        let gap = if at_line_start { "" } else { "\n" };
        write(&format!("{gap}{trailer}"));
    }
}

pub const SHELL_COMMAND_START_DOC: &str = "(shell-command-start COMMAND &optional MODE PRODUCER BUFFER INPUT): Run \
         COMMAND, a string, with the shell in the background, and return at once the name of the \
         buffer its output goes into. It runs in `working-directory', which the buffer keeps as \
         its own, and reads the string INPUT if given. The buffer is read-only and in major \
         mode MODE, `shell-output-mode' unless given; its first line is the command, and its \
         last says how it ended, as --- exited 0 ---. It is BUFFER, *Shell Output* by default, \
         reused once its command has ended, else BUFFER<2>; with PRODUCER, a symbol such as \
         compile, the newest of that name PRODUCER filled in MODE is used again when \
         `results-reuse-buffer' is set: the `shell' page has the rules. `stop-worker' with the \
         buffer's name stops the command, and so does closing the buffer. Return nil, saying \
         why, when the shell cannot be started.\n\n\
         Example:\n\
         (shell-command-start \"sort\" nil nil nil \"b\\na\\n\")\n\
         (shell-command-start \"make\" 'compilation-mode 'compile \"*app-compile*\")";

primitive!(shell_command_start, args, env, ctx, {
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
    let (mut child, output) = match start(ctx, command, &directory, input.is_some()) {
        Ok(started) => started,
        Err(why) => {
            ctx.set_echo_message(&super::child_process::cannot_run(
                "the shell",
                &directory,
                &why,
            ));
            return Ok(ELispExp::nil());
        }
    };

    let stdin = child.stdin.take();
    let process: Process = Arc::new(Mutex::new(Some(child)));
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
    ctx.begin_shell_command();
    if ctx
        .spawn_writer(&name, move |state, stop, me| task.run(state, stop, me))
        .is_none()
    {
        // Refused once the editor has shut down, or when the system gives no
        // thread: the task went without running, so nothing reads the process
        // and nothing will.
        ctx.finish_shell_command();
        abandon(&process);
        ctx.set_echo_message(&cannot_start_thread(ctx, "the command"));
        return Ok(ELispExp::nil());
    }
    Ok(ELispExp::string(name))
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
         COMMAND with the shell in `working-directory', wait for it to end, and return what it \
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
    let mut invocation = shell_invocation(ctx, command, &directory);
    let output = match &input {
        None => invocation.output(),
        Some(input) => invocation
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .and_then(|mut child| {
                if let Some(stdin) = child.stdin.take()
                    && let Err(why) = feed(stdin, input)
                {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(why);
                }
                child.wait_with_output()
            }),
    };
    match output {
        Ok(output) => Ok(ELispExp::string(
            String::from_utf8_lossy(&output.stdout).to_string(),
        )),
        Err(why) => {
            ctx.set_echo_message(&super::child_process::cannot_run(
                "the shell",
                &directory,
                &why,
            ));
            Ok(ELispExp::nil())
        }
    }
});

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
}
