//! Interactive file operations. The synchronous Lisp functions remain
//! available; interactive-function selects these counterparts for commands.
//! Design: `doc/architettura-editor.typ, <file-su-disco>`.
use super::*;
use crate::buffer::io_status::{FileIssue, IoCause};
use crate::buffer::{Buffer, FileStamp, coding};
use crate::editor::HookRun;
use crate::editor::file_io::{self, Completion, ERROR, Handle, Lane};
use crate::host::{Host, WriteFailure};
use crate::jobs::autosave::{auto_save_directory, auto_save_path};
use crate::ui::WindowId;
use std::sync::Arc;

enum Read {
    File(String, crate::buffer::coding::Coding, crate::buffer::Eol, FileStamp),
    Missing,
    Directory,
}

fn read(host: &Host, path: &str) -> std::io::Result<Read> {
    let found = match host.stat(path)? {
        Some(found) => found,
        None => return Ok(Read::Missing),
    };
    if found.is_dir {
        return Ok(Read::Directory);
    }
    host.read_stable(path)
        .map(|(text, coding, eol, stamp)| Read::File(text, coding, eol, stamp))
}

/// Where an opening was asked: the window focused then, the buffer it showed
/// and that buffer's version. What is opened is shown only while all three
/// are still so.
struct Asked<B: BufferTrait> {
    window: WindowId,
    tab: crate::ui::TabId,
    initial: Option<(String, ELispExp<B>)>,
    name: String,
    handle: Handle<B>,
    version: u64,
}

impl<B: BufferTrait> Asked<B> {
    fn now(ctx: &EditorState<B>, initial: Option<(String, ELispExp<B>)>) -> Self {
        let name = ctx.get_current_buffer_name();
        let handle = ctx.file_handle(&name).expect("current buffer");
        let version = handle
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .version;
        Asked {
            window: ctx.get_focused_window_id(),
            tab: ctx.selected_tab(),
            initial,
            name,
            handle,
            version,
        }
    }

    /// Whether the window is still focused, showing the buffer, unchanged.
    fn still(&self, state: &EditorState<B>) -> bool {
        state.get_focused_window_id() == self.window
            && state.windows(|windows| windows.buffer_of(self.window)) == Some(self.name.clone())
            && state.file_handle_name(&self.handle).is_some()
            && self
                .handle
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .version
                == self.version
    }
}

fn after<B: BufferTrait>(
    ctx: &EditorState<B>,
    env: &Arc<Env<EditorState<B>>>,
    function: &ELispExp<B>,
    values: &[ELispExp<B>],
) {
    if function.is_truthy() {
        if let Err(why) = risp::call_callable(function, values, env.clone(), ctx) {
            ctx.log_diagnostic(&format!("[ERROR] file completion callback: {why:?}"));
        }
    }
}

pub const FIND_ASYNC_DOC: &str = "(find-file-async PATH &optional AFTER INITIAL): Start opening PATH \
    without blocking the command thread. Return t when accepted, nil when refused. AFTER is \
    called with the buffer name on success, nil on failure or a directory. A new buffer holds \
    the requesting tab number under 'find-file-tab. INITIAL, a pair (KEY . VALUE), sets one \
    more buffer datum before the mode and file hooks run. A remote PATH whose \
    host is not connected yet is opened once its connection is, as `remote-connect' does, and \
    its ~ is that host's home. The ordinary find-file remains synchronous.\n\n\
    Example:\n\
    (find-file-async \"/mnt/share/notes.txt\")\n\
    (find-file-async \"/ssh:dev:~/notes.txt\")";
pub const STARTUP_OPEN_FILES_DOC: &str = "(startup--open-files FILES): Open each of FILES \
    with `find-file-async', one after the other, each once the one before has been opened or \
    has failed to, and run editor-startup-hook after the last. What the editor does with the \
    files named on its command line; not for a module.";
primitive!(startup_open_files, args, env, ctx, {
    let files: Vec<ELispExp<B>> = match args.first() {
        Some(list) if args.len() == 1 => list.iter().collect(),
        _ => {
            return Err(EvalError::WrongNumberOfArguments {
                expected: 1,
                got: args.len(),
            });
        }
    };
    let Some((first, rest)) = files.split_first() else {
        ctx.run_hook_with("editor-startup-hook", &[], HookRun::All, &env);
        return Ok(ELispExp::nil());
    };
    let next = ELispExp::form(vec![
        ELispExp::symbol("startup--open-files".into()),
        ELispExp::form(vec![
            ELispExp::symbol("quote".into()),
            ELispExp::proper_list(rest.to_vec()),
        ]),
    ]);
    let open = ELispExp::form(vec![
        ELispExp::symbol("find-file-async".into()),
        first.clone(),
        ELispExp::form(vec![
            ELispExp::symbol("lambda".into()),
            ELispExp::form(vec![ELispExp::symbol("opened".into())]),
            next.clone(),
        ]),
    ]);
    // Refused, it calls nothing back: the next file is opened at once.
    if risp::eval(&open, env.clone(), ctx)?.is_nil() {
        risp::eval(&next, env.clone(), ctx)?;
    }
    Ok(ELispExp::nil())
});

primitive!(find_file_async, args, env, ctx, {
    begin_open(args, env, ctx, false)
});

// A background visit uses the same SSH handshake, decoding, recovery notices
// and file hooks but never selects the caller's window or creates a file.
primitive!(find_file_noselect_async, args, env, ctx, {
    exact_arity(args, 2)?;
    begin_open(args, env, ctx, true)
});

fn begin_open<B: BufferTrait>(
    args: &[ELispExp<B>],
    env: Arc<Env<EditorState<B>>>,
    ctx: &EditorState<B>,
    background: bool,
) -> Result<ELispExp<B>, EvalError<EditorState<B>>> {
    let Some(ELispExp::String(path)) = args.first() else {
        return Err(EvalError::RuntimeMessage(
            "find-file-async needs a path".into(),
        ));
    };
    let path = ctx.expand_path(path);
    let callback = args.get(1).cloned().unwrap_or_else(ELispExp::nil);
    let initial = match args.get(2) {
        None => None,
        Some(value) if value.is_nil() => None,
        Some(ELispExp::Cons(pair)) => {
            let key = args::name(Some(&pair.car))?;
            Some((super::buffers::lisp_key(&key), pair.cdr.clone()))
        }
        Some(value) => {
            return Err(EvalError::WrongArgumentType {
                expected: "a (key . value) pair".into(),
                got: value.clone(),
            });
        }
    };
    if let Some(name) = file_io::visiting(ctx, &path) {
        if !background {
            ctx.switch_to_buffer(&name);
        }
        after(ctx, &env, &callback, &[ELispExp::string(name)]);
        return Ok(ELispExp::t());
    }
    let asked = Asked::now(ctx, initial);
    // A host still connecting is waited for off the command thread, and the
    // file opened in the callback: its `~` is known only then.
    if let (Host::Remote(connection), _) = ctx.host_of(&path)
        && connection.hello().is_none()
    {
        let waiting = path.clone();
        let accepted = ctx.after_connection(connection, move |state, env, hello| {
            let opened = match hello {
                Ok(_) => open(state, env, path.clone(), callback.clone(), asked, background),
                Err(why) => {
                    let message = format!("Cannot open {path}: {why}");
                    state.set_echo_message(&message);
                    state.log_diagnostic(&message);
                    false
                }
            };
            if !opened {
                after(state, env, &callback, &[ELispExp::nil()]);
            }
        });
        if accepted {
            let host = crate::paths::split_remote(&waiting).map_or("", |(prefix, _)| prefix);
            ctx.set_echo_message(&format!("Connecting to {host}..."));
        }
        return Ok(ELispExp::boolean(accepted));
    }
    Ok(ELispExp::boolean(open(ctx, &env, path, callback, asked, background)))
}

/// Opens PATH, on this machine or on a host that has said hello, as
/// `find-file-async` was asked to from ASKED, and returns whether the read
/// was started or the file is visited already. A remote `~` is read from
/// the host's home first, so that the buffer's name and the check for a
/// buffer visiting the file see the absolute name.
fn open<B: BufferTrait>(
    ctx: &EditorState<B>,
    env: &Arc<Env<EditorState<B>>>,
    path: String,
    callback: ELispExp<B>,
    asked: Asked<B>,
    background: bool,
) -> bool {
    let (path, host, target) = match super::files::connected_host(ctx, &path) {
        Ok(found) => found,
        Err(why) => {
            let message = format!("Cannot open {path}: {why}");
            ctx.set_echo_message(&message);
            ctx.log_diagnostic(&message);
            return false;
        }
    };
    if let Some(name) = file_io::visiting(ctx, &path) {
        if !background && asked.still(ctx) {
            ctx.select_window(asked.window);
            ctx.switch_to_buffer(&name);
        }
        after(ctx, env, &callback, &[ELispExp::string(name)]);
        return true;
    }
    let recovery = auto_save_directory(env)
        .ok()
        .map(|directory| auto_save_path(&path, directory.as_deref()));
    let marker = asked.handle.clone();
    let accepted = ctx
        .start_file_io(
            Lane::Read,
            format!("file:{path}"),
            "Opening",
            Some(marker),
            file_io::timeout(env),
            move || read(&host, &target).map(|read| (read, recovery.is_some_and(|copy| copy.exists()))),
            move |state, env, result| {
                let may_show = !background && asked.still(state);
                let window = asked.window;
                let origin = asked.handle;
                let (result, recovery_exists) = match result {
                    Ok(result) => result,
                    Err(why) => {
                        let message = format!("Cannot open {path}: {why}");
                        state.set_echo_message(&message);
                        state.log_diagnostic(&message);
                        if !background && state.file_handle_name(&origin).is_some() {
                            let mut issue = FileIssue::from_io(&why);
                            issue.message = format!("opening {path}: {why}");
                            origin
                                .write()
                                .unwrap_or_else(std::sync::PoisonError::into_inner)
                                .put_data(ERROR, issue);
                        }
                        after(state, env, &callback, &[ELispExp::nil()]);
                        return;
                    }
                };
                if background && !matches!(result, Read::File(..)) {
                    state.log_diagnostic(&format!("File unavailable: {path}"));
                    after(state, env, &callback, &[ELispExp::nil()]);
                    return;
                }
                if matches!(result, Read::Directory) {
                    if may_show {
                        state.select_window(window);
                        if let Some(function) =
                            env.get_variable(crate::editor::OPEN_DIRECTORY_CALLBACK)
                            && function.is_truthy()
                        {
                            after(state, env, &function, &[ELispExp::string(path)]);
                        }
                    } else {
                        state.set_echo_message(&format!(
                            "Directory ready: {path}; open it again to show it"
                        ));
                    }
                    after(state, env, &callback, &[ELispExp::nil()]);
                    return;
                }
                let candidate = super::files::buffer_name_for(state, &path);
                let created = candidate.is_ok();
                let name = match candidate {
                    Ok(name) => {
                        let mut buf = match result {
                            Read::File(text, coding, eol, stamp) => {
                                let mut buf = Buffer::from_text(&name, &text);
                                buf.coding = coding;
                                buf.eol = eol;
                                buf.file_stamp = Some(stamp);
                                buf
                            }
                            _ => {
                                let mut buf = Buffer::new(&name);
                                buf.put_data(
                                    ERROR,
                                    FileIssue::from_io(&std::io::Error::from(
                                        std::io::ErrorKind::NotFound,
                                    )),
                                );
                                buf
                            }
                        };
                        buf.file_path = Some(path.clone());
                        let tab: ELispExp<B> = asked.tab.into();
                        buf.put_data(&super::buffers::lisp_key("find-file-tab"), tab);
                        if let Some((key, value)) = asked.initial {
                            buf.put_data(&key, value);
                        }
                        if let Some(place) = state.place_for(&path, env) {
                            super::movement::goto_offset(&mut buf.text, place);
                        }
                        state.buffers_mut(|buffers| buffers.insert(&name, buf));
                        name
                    }
                    Err(name) => name,
                };
                if may_show {
                    state.select_window(window);
                    state.switch_to_buffer(&name);
                }
                let name = if created {
                    let Some(name) = state.initialize_file_buffer(&name, &path, None, env) else {
                        after(state, env, &callback, &[ELispExp::nil()]);
                        return;
                    };
                    name
                } else {
                    name
                };
                if !background {
                    state.record_visit(&path, env);
                }
                let (coding, at) = state
                    .with_buffer(&name, |buf| {
                        // Where, only of a text just read: one edited since
                        // says nothing of the file.
                        let at = if created && buf.coding == coding::Coding::Windows1252 {
                            super::files::not_utf8_at(&buf.text.to_string())
                        } else {
                            String::new()
                        };
                        (buf.coding, at)
                    })
                    .unwrap_or_default();
                let message = super::files::with_short_path(state, env, &path, |path| {
                    let mut message = format!("Opened {path}");
                    if coding == coding::Coding::Windows1252 {
                        message.push_str(&format!("; not UTF-8{at}: read as windows-1252"));
                    }
                    if recovery_exists {
                        message.push_str("; an auto-save copy exists -- M-x recover-file");
                    }
                    message
                });
                state.set_echo_message(&message);
                after(state, env, &callback, &[ELispExp::string(name)]);
            },
        )
        .is_some();
    if accepted {
        ctx.set_echo_message("Opening file...");
    } else {
        ctx.set_echo_message("File I/O busy: an operation is pending or the read limit is reached");
    }
    accepted
}

#[derive(Clone)]
struct Save {
    path: String,
    source: Option<String>,
    text: Vec<u8>,
    recovery_text: String,
    version: u64,
    expected: Option<FileStamp>,
    stale: bool,
    confirmed: bool,
    recovery: Result<Option<String>, String>,
}

fn start_save<B: BufferTrait>(
    ctx: &EditorState<B>,
    env: &Arc<Env<EditorState<B>>>,
    handle: Handle<B>,
    save: Save,
    callback: ELispExp<B>,
) -> bool {
    let target = save.path.clone();
    let (host, there) = ctx.host_of(&target);
    let saying =
        super::files::with_short_path(ctx, env, &target, |path| format!("Saving {path}..."));
    let said = saying.clone();
    let work = save.clone();
    let origin = handle.clone();
    let recovery_handle = handle.clone();
    let recovery_worker = ctx.clone();
    let accepted = ctx.start_file_io(
        Lane::Write, format!("file:{target}"), "Saving", Some(origin), file_io::timeout(env),
        move || {
            // A buffer without a file names its copy after the destination:
            // none is made before an existing destination may be replaced.
            let fileless = work.source.is_none();
            if fileless && !work.confirmed {
                match host.try_stamp(&there) {
                    Ok(None) => {}
                    found => {
                        let result = found.map_err(WriteFailure::Io).and_then(|found| Err(WriteFailure::Conflict(found)));
                        return (result, Ok(None), None);
                    }
                }
            }
            // A local recovery copy precedes the remote write. A cache error
            // is reported, never redirected to the remote file's directory.
            let recovery = recovery_worker.prepare_recovery(&recovery_handle,
                work.source.as_deref().unwrap_or(&work.path), work.recovery.clone(), work.version, &work.recovery_text).map(Some);
            let result = if work.stale && !work.confirmed {
                host.try_stamp(&there).map_err(WriteFailure::Io).and_then(|found| Err(WriteFailure::Conflict(found)))
            } else {
                host.write_checked(&there, &work.text, work.expected)
            };
            // A refused or failed write leaves no copy under that name; one
            // whose outcome is uncertain keeps it.
            let mut kept = None;
            let failed = matches!(result, Err(WriteFailure::Conflict(_) | WriteFailure::Io(_)));
            if fileless && failed && let Ok(Some(copy)) = &recovery
                && let Err(why) = recovery_worker.discard_recovery(&recovery_handle, copy) {
                kept = Some(format!("{}: {}", copy.display(), FileIssue::from_io(&why)));
            }
            (result, recovery, kept)
        },
        move |state, env, (result, recovery, kept)| {
            if let Some(why) = &kept {
                state.log_diagnostic(&format!("[ERROR] Auto-save copy not removed: {why}"));
            }
            let Some(name) = state.file_handle_name(&handle) else {
                state.log_diagnostic(&format!("[WARNING] File operation finished after buffer removal: {}", save.path));
                return;
            };
            let current = handle.read().unwrap_or_else(std::sync::PoisonError::into_inner).file_path.clone();
            if current != save.source {
                state.set_echo_message(&super::files::with_short_path(state, env, &save.path, |path| format!("File operation finished for {path}; buffer now visits another file")));
                return;
            }
            if let Err(why) = &recovery {
                state.log_diagnostic(&format!("[ERROR] Recovery copy unavailable: {why}"));
            }
            match result {
                Ok(stamp) => {
                    let candidate = super::files::buffer_name_for(state, &save.path);
                    let new_name = match candidate {
                        Ok(name) => name,
                        Err(other) if other == name => name.clone(),
                        Err(_) => {
                            handle.write().unwrap_or_else(std::sync::PoisonError::into_inner).is_modified = true;
                            state.set_echo_message("The saved destination was opened in another buffer; buffer kept unsaved");
                            return;
                        }
                    };
                    let changed_path = save.source.as_deref() != Some(save.path.as_str());
                    state.with_buffer_mut(&name, |buf| {
                        buf.file_path = Some(save.path.clone());
                        buf.forget_data(ERROR);
                        // Another file: its buffer follows that file's folder.
                        if changed_path { buf.directory = None; }
                    });
                    let all = super::files::mark_written(state, &name, save.version, Some(stamp));
                    if all && let Ok(Some(copy)) = recovery { state.queue_recovery_cleanup(handle.clone(), copy, save.version, file_io::timeout(env)); }
                    if new_name != name { state.rename_buffer_running_hook(&name, &new_name, env); }
                    if changed_path {
                        state.name_file_buffers(&handle, &save.path, save.source.as_deref(), env);
                        if let Some(selection) = state.auto_mode_for(&save.path)
                            && let Some((name, mode)) =
                                state.prepare_file_mode(&handle, &save.path, selection, env)
                        {
                            state.change_major_mode(&name, &mode, env);
                        }
                        state.record_visit(&save.path, env);
                        if let Some(name) = state.file_handle_visiting(&handle, &save.path) {
                            state.run_buffer_hook(&name, "after-set-visited-file-name-hook", env);
                        }
                    }
                    let rest = if all { "" } else { "; newer edits remain unsaved" };
                    state.set_echo_message(&super::files::with_short_path(state, env, &save.path, |path| format!("Wrote {path}{rest}")));
                    state.log_diagnostic(&format!("Wrote {}{rest}", save.path));
                    if let Some(name) = state.file_handle_name(&handle) {
                        super::files::after_save(state, env, &name);
                    }
                    after(state, env, &callback, &[ELispExp::t()]);
                }
                Err(WriteFailure::Conflict(found)) => {
                    let visited = save.source.as_deref() == Some(save.path.as_str());
                    if visited {
                        let mut buf = handle.write().unwrap_or_else(std::sync::PoisonError::into_inner);
                        buf.stale = true; buf.forget_data(ERROR);
                    }
                    let key = save.path.clone();
                    let path = save.path.clone();
                    let version = save.version;
                    let mut retry = save;
                    retry.expected = found;
                    retry.confirmed = true;
                    let action: Completion<B> = Box::new(move |state, env| {
                        let valid = state.file_handle_name(&handle).is_some()
                            && {
                                let buf = handle.read().unwrap_or_else(std::sync::PoisonError::into_inner);
                                buf.version == version && buf.file_path == retry.source
                            };
                        if valid { start_save(state, env, handle, retry, callback); }
                        else { state.set_echo_message("Buffer changed while confirmation was pending; save again"); }
                    });
                    let prompt = super::files::with_short_path(state, env, &path, |path| if visited {
                        format!("{path} changed or disappeared. Overwrite/recreate it?")
                    } else {
                        format!("File {path} exists; overwrite?")
                    });
                    // The question takes the place of `Saving ...`, which would
                    // otherwise come back once it is answered.
                    if state.get_echo_message() == saying { state.set_echo_message(""); }
                    if let Err(why) = ask_confirmation(state, env, key, prompt, action, Some("Not saved")) {
                        state.log_diagnostic(&format!("[ERROR] save confirmation: {why:?}"));
                    }
                }
                Err(why) => {
                    let reason = match why {
                        WriteFailure::Io(why) => FileIssue::from_io(&why),
                        WriteFailure::Uncertain(why) => FileIssue::new(IoCause::Uncertain, why),
                        _ => unreachable!(),
                    };
                    {
                        let mut buf = handle.write().unwrap_or_else(std::sync::PoisonError::into_inner);
                        buf.put_data(ERROR, reason.clone());
                        buf.is_modified = true;
                    }
                    let message = format!("Cannot save {}: {reason}", save.path);
                    state.set_echo_message(&message);
                    state.log_diagnostic(&message);
                    after(state, env, &callback, &[ELispExp::nil()]);
                }
            }
        },
    ).is_some();
    if accepted {
        ctx.set_echo_message(&said);
    } else {
        ctx.set_echo_message("File I/O busy: no overlapping save was started");
    }
    accepted
}

pub(super) fn save_named<B: BufferTrait>(
    ctx: &EditorState<B>,
    env: &Arc<Env<EditorState<B>>>,
    name: &str,
    path: Option<String>,
    callback: ELispExp<B>,
) -> Result<ELispExp<B>, EvalError<EditorState<B>>> {
    let Some(handle) = ctx.file_handle(name) else {
        return Ok(ELispExp::nil());
    };
    let source = handle
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .file_path
        .clone();
    let asked = path.clone();
    let Some(path) = path.or_else(|| source.clone()) else {
        ctx.set_echo_message("No file associated with this buffer");
        return Ok(ELispExp::nil());
    };
    // A host still connecting is waited for off the command thread, and the
    // save asked again in the callback: a remote `~` is known only then.
    if let (Host::Remote(connection), _) = ctx.host_of(&path)
        && connection.hello().is_none()
    {
        let host = crate::paths::split_remote(&path)
            .map_or("", |(prefix, _)| prefix)
            .to_string();
        let accepted = ctx.after_connection(connection, move |state, env, hello| {
            let saved = match (hello, state.file_handle_name(&handle)) {
                (Ok(_), Some(name)) => {
                    match save_named(state, env, &name, asked, callback.clone()) {
                        Ok(accepted) => accepted.is_truthy(),
                        Err(why) => {
                            state.log_diagnostic(&format!("Cannot save {path}: {why:?}"));
                            false
                        }
                    }
                }
                (Ok(_), None) => false,
                (Err(why), _) => {
                    let message = format!("Cannot save {path}: {why}");
                    state.set_echo_message(&message);
                    state.log_diagnostic(&message);
                    false
                }
            };
            if !saved {
                after(state, env, &callback, &[ELispExp::nil()]);
            }
        });
        if accepted {
            ctx.set_echo_message(&format!("Connecting to {host}..."));
        }
        return Ok(ELispExp::boolean(accepted));
    }
    let path = match super::files::connected_host(ctx, &path) {
        Ok((path, _, _)) => path,
        Err(why) => {
            ctx.set_echo_message(&format!("Cannot save {path}: {why}"));
            return Ok(ELispExp::nil());
        }
    };
    if file_io::visiting(ctx, &path).is_some_and(|other| other != name) {
        ctx.set_echo_message("Another buffer is already visiting this destination");
        return Ok(ELispExp::nil());
    }
    if ctx.file_io_busy(&format!("file:{path}")) {
        ctx.set_echo_message("File operation already pending; no overlapping save was started");
        return Ok(ELispExp::nil());
    }
    if !super::files::before_save(ctx, env, name) {
        return Ok(ELispExp::nil());
    }
    let request = {
        let buf = handle
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let bytes = coding::encode(&buf.text.to_string(), buf.coding, buf.eol).map_err(|why| {
            EvalError::RuntimeMessage(format!("Cannot encode file character: {why:?}"))
        })?;
        let same_target = source.as_deref() == Some(path.as_str());
        Save {
            expected: if source.as_deref() == Some(path.as_str()) {
                buf.file_stamp
            } else {
                None
            },
            path,
            source,
            text: bytes,
            recovery_text: buf.eol.to_file(&buf.text.to_string()).into_owned(),
            version: buf.version,
            stale: same_target && buf.stale,
            confirmed: false,
            recovery: auto_save_directory(env),
        }
    };
    Ok(ELispExp::boolean(start_save(
        ctx, env, handle, request, callback,
    )))
}

pub const SAVE_ASYNC_DOC: &str = "(save-buffer-async &optional AFTER): Start saving this buffer \
    in the background. Return t when accepted. AFTER receives t on success or nil on an I/O \
    failure. A timeout warns but does not cancel the write. Newer edits stay unsaved.\n\n\
    Example:\n\
    (save-buffer-async)";
primitive!(save_buffer_async, args, env, ctx, {
    save_named(
        ctx,
        &env,
        &ctx.get_current_buffer_name(),
        None,
        args.first().cloned().unwrap_or_else(ELispExp::nil),
    )
});

pub const WRITE_ASYNC_DOC: &str = "(write-file-async PATH &optional AFTER): Save to PATH in the \
    background and visit it only after success. Return t when accepted. AFTER receives t or nil, \
    as for save-buffer-async. Existing destinations require confirmation.\n\n\
    Example:\n\
    (write-file-async \"~/local-copy.txt\")";
primitive!(write_file_async, args, env, ctx, {
    let Some(ELispExp::String(path)) = args.first() else {
        return Err(EvalError::RuntimeMessage(
            "write-file-async needs a path".into(),
        ));
    };
    save_named(
        ctx,
        &env,
        &ctx.get_current_buffer_name(),
        Some(ctx.expand_path(path)),
        args.get(1).cloned().unwrap_or_else(ELispExp::nil),
    )
});

fn start_revert<B: BufferTrait>(
    ctx: &EditorState<B>,
    env: &Arc<Env<EditorState<B>>>,
    handle: Handle<B>,
    path: String,
    version: u64,
) -> bool {
    let (host, target) = ctx.host_of(&path);
    // A host still connecting is waited for, and the file read in the
    // callback, as `find-file-async` does.
    if let Host::Remote(connection) = &host
        && connection.hello().is_none()
    {
        return ctx.after_connection(connection.clone(), move |state, env, hello| match hello {
            Ok(_) => {
                if !start_revert(state, env, handle, path, version) {
                    state.set_echo_message("File operation already pending; revert refused");
                }
            }
            Err(why) => {
                state.set_echo_message(&format!("Cannot revert {path}: {why}; buffer preserved"))
            }
        });
    }
    ctx.start_file_io(
        Lane::Read,
        format!("file:{path}"),
        "Reverting",
        Some(handle.clone()),
        file_io::timeout(env),
        move || read(&host, &target),
        move |state, env, result| {
            let Some(name) = state.file_handle_name(&handle) else {
                return;
            };
            let valid = {
                let buf = handle
                    .read()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                buf.version == version && buf.file_path.as_deref() == Some(path.as_str())
            };
            if !valid {
                state.set_echo_message("Buffer changed during the read; revert discarded");
                return;
            }
            match result {
                Ok(Read::File(text, coding, eol, stamp)) => {
                    state.with_buffer_mut(&name, |buf| {
                        buf.reread_text(&text);
                        buf.coding = coding;
                        buf.eol = eol;
                        buf.file_stamp = Some(stamp);
                        buf.forget_data(ERROR);
                    });
                    state.set_echo_message(&format!("Reverted to {path}"));
                    state.run_buffer_hook(&name, super::files::AFTER_REVERT_HOOK, env);
                }
                other => {
                    let why = match other {
                        Err(why) => FileIssue::from_io(&why),
                        Ok(Read::Missing) => {
                            FileIssue::from_io(&std::io::Error::from(std::io::ErrorKind::NotFound))
                        }
                        _ => FileIssue::from_io(&std::io::Error::from(
                            std::io::ErrorKind::IsADirectory,
                        )),
                    };
                    handle
                        .write()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .put_data(ERROR, why.clone());
                    state.set_echo_message(&format!(
                        "Cannot revert {path}: {why}; buffer preserved"
                    ));
                }
            }
        },
    )
    .is_some()
}

pub const REVERT_ASYNC_DOC: &str = "(revert-buffer-async): Reread the visited file in the background, \
    asking before discarding unsaved changes. Edits made while the read is pending are preserved. \
    Run \"after-revert-hook\" once the text is the file's. Return t when a read or confirmation \
    was accepted, nil otherwise.";
primitive!(revert_buffer_async, _args, env, ctx, {
    let name = ctx.get_current_buffer_name();
    let Some(handle) = ctx.file_handle(&name) else {
        return Ok(ELispExp::nil());
    };
    let (path, version, modified) = {
        let buf = handle
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        (buf.file_path.clone(), buf.version, buf.is_modified)
    };
    let Some(path) = path else {
        ctx.set_echo_message("No file associated with this buffer");
        return Ok(ELispExp::nil());
    };
    if ctx.file_io_busy(&format!("file:{path}")) {
        ctx.set_echo_message("File operation already pending; revert refused");
        return Ok(ELispExp::nil());
    }
    if modified {
        return ask_confirmation(
            ctx,
            &env,
            format!("revert:{path}"),
            format!("Discard your changes and reread {path}?"),
            Box::new(move |state, env| {
                if state.file_handle_name(&handle).is_some()
                    && handle
                        .read()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .version
                        == version
                {
                    start_revert(state, env, handle, path, version);
                } else {
                    state.set_echo_message(
                        "Buffer changed while confirmation was pending; revert again",
                    );
                }
            }),
            None,
        );
    }
    Ok(ELispExp::boolean(start_revert(
        ctx, &env, handle, path, version,
    )))
});

pub const CONFIRM_DOC: &str = "(file-save--confirm ID): Continue a save after its conflict \
    question was answered. Private callback; a stale confirmation writes nothing.";
primitive!(file_save_confirm, args, env, ctx, {
    if let Some(ELispExp::Number(id)) = args.first() {
        ctx.confirm_file_io(*id as u64, &env);
    }
    Ok(ELispExp::nil())
});

pub const CANCEL_DOC: &str =
    "(file-save--cancel ID &optional MESSAGE): Forget a cancelled file confirmation and show \
    MESSAGE, if given. Private callback.";
primitive!(file_save_cancel, args, _env, ctx, {
    if let Some(ELispExp::Number(id)) = args.first() {
        ctx.cancel_file_confirmation(*id as u64);
    }
    if let Some(ELispExp::String(message)) = args.get(1) {
        ctx.set_echo_message(message);
    }
    Ok(ELispExp::nil())
});

pub(super) fn ask_confirmation<B: BufferTrait>(
    ctx: &EditorState<B>,
    env: &Arc<Env<EditorState<B>>>,
    key: String,
    prompt: String,
    action: Completion<B>,
    refused: Option<&str>,
) -> Result<ELispExp<B>, EvalError<EditorState<B>>> {
    let id = ctx.remember_file_confirmation(key, action);
    let answer = |function: &str, message: Option<&str>| {
        let mut call = vec![ELispExp::symbol(function.into()), ELispExp::number(id as f64)];
        call.extend(message.map(|message| ELispExp::string(message.to_string())));
        ELispExp::lambda(risp::Lambda {
            params: Vec::new(),
            optionals: Vec::new(),
            rest: None,
            env: env.clone(),
            doc: None,
            body: vec![ELispExp::form(call)],
        })
    };
    super::ask::yes_or_no(
        &[
            ELispExp::string(prompt),
            answer("file-save--confirm", None),
            answer("file-save--cancel", refused),
        ],
        env.clone(),
        ctx,
    )
}

pub const FILE_STATUS_DOC: &str = "(file-io-status): Show and return this buffer's recorded file \
    error, its OS details and the last recovery attempt. This performs no filesystem I/O.";
primitive!(file_io_status, _args, _env, ctx, {
    let text = ctx.with_current_buffer(|buf| buf.file_io_detail());
    ctx.set_echo_message(&text);
    ctx.log_diagnostic(&text);
    Ok(ELispExp::string(text))
});

pub const AUTO_STATUS_DOC: &str = "(auto-save-status): Show and return the last recovery attempt \
    for this buffer: UTC date, outcome, destination, version and last success, or never attempted. \
    Manual saves' recovery copies count too. This performs no filesystem I/O.";
primitive!(auto_save_status, _args, _env, ctx, {
    let text = ctx.with_current_buffer(|buf| buf.auto_save_status());
    ctx.set_echo_message(&text);
    ctx.log_diagnostic(&text);
    Ok(ELispExp::string(text))
});

pub fn install<B: BufferTrait>(into: &Registry<B>) {
    into.function(
        "find-file-noselect-async",
        find_file_noselect_async,
        "(find-file-noselect-async PATH AFTER): Visit an existing file without selecting it. Call AFTER with the buffer or nil. Return nil if the request could not be started.",
    );
    into.command("file-io-status", file_io_status, &[], FILE_STATUS_DOC);
    into.command("auto-save-status", auto_save_status, &[], AUTO_STATUS_DOC);
    into.command(
        "revert-buffer-async",
        revert_buffer_async,
        &[],
        REVERT_ASYNC_DOC,
    );
    into.command(
        "find-file-async",
        find_file_async,
        &["fFind file: "],
        FIND_ASYNC_DOC,
    );
    into.command("save-buffer-async", save_buffer_async, &[], SAVE_ASYNC_DOC);
    into.function(
        "startup--open-files",
        startup_open_files,
        STARTUP_OPEN_FILES_DOC,
    );
    into.command(
        "write-file-async",
        write_file_async,
        &["fWrite file: "],
        WRITE_ASYNC_DOC,
    );
    into.function("file-save--cancel", file_save_cancel, CANCEL_DOC);
    into.function("file-save--confirm", file_save_confirm, CONFIRM_DOC);
    for (sync, asynchronous) in [
        ("revert-buffer", "revert-buffer-async"),
        ("find-file", "find-file-async"),
        ("save-buffer", "save-buffer-async"),
        ("write-file", "write-file-async"),
    ] {
        into.env.put_property(
            sync,
            "interactive-function",
            ELispExp::symbol(asynchronous.into()),
        );
    }
}
