//! Visiting a file and writing it back: `find-file`, `save-buffer`,
//! `write-file`, `revert-buffer` and `recover-file`, with the halves their
//! questions call once answered, and the files visited before.
//!
//! Design: `doc/architettura-editor.typ, <file-su-disco>`.
use super::*;
use crate::buffer::coding::{self, Coding, Eol};
use crate::buffer::io_status::{FileIssue, IoCause};
use crate::host::Host;
use crate::jobs::autosave::{auto_save_directory, auto_save_path};
use crate::primitives::args;
use risp::eval;
use std::sync::Arc;

/// Writes NAME's buffer to the file it is visiting, and answers false when it
/// has none or the write failed. Either way the echo area says what became of
/// it: a failed save that only the log heard about is work the user believes
/// is safe. What `save-buffer` and `save-some-buffers` save with.
///
/// Runs before-save-hook before taking the text snapshot, and
/// [`AFTER_SAVE_HOOK`] once the file is written, through [`after_save`].
pub(super) fn write_buffer<B: BufferTrait>(
    ctx: &EditorState<B>,
    env: &Arc<Env<EditorState<B>>>,
    name: &str,
) -> bool {
    write_buffer_expected(ctx, env, name, None)
}

fn write_buffer_expected<B: BufferTrait>(
    ctx: &EditorState<B>,
    env: &Arc<Env<EditorState<B>>>,
    name: &str,
    confirmed: Option<Option<crate::buffer::FileStamp>>,
) -> bool {
    use crate::host::WriteFailure;
    let Some(handle) = ctx.file_handle(name) else {
        return false;
    };
    let Some(path) = ctx.with_buffer(name, |buf| buf.file_path.clone()).flatten() else {
        return false;
    };
    let (host, there) = match connected_host(ctx, &path) {
        Ok((_, host, there)) => (host, there),
        Err(why) => {
            let message = format!("Cannot save {path}: {why}");
            ctx.set_echo_message(&message);
            ctx.log_diagnostic(&message);
            return false;
        }
    };
    let Some(_reservation) = ctx.reserve_file_write(handle.clone(), &path) else {
        ctx.set_echo_message("File operation already pending; no overlapping save was started");
        return false;
    };
    if !before_save(ctx, env, name) {
        return false;
    }
    let (content, coding, eol, version, stamp, stale) = ctx
        .with_buffer(name, |buf| {
            (
                buf.text.to_string(),
                buf.coding,
                buf.eol,
                buf.version,
                buf.file_stamp,
                buf.stale,
            )
        })
        .expect("reserved buffer");
    let Some(bytes) = encode_for(ctx, &path, &content, coding, eol) else {
        return false;
    };
    // Even synchronous scripts get a recovery copy before a potentially slow write.
    let recovery = ctx.prepare_recovery(
        &handle,
        &path,
        auto_save_directory(env),
        version,
        &eol.to_file(&content),
    );
    if let Err(why) = &recovery {
        ctx.log_diagnostic(&format!("[ERROR] Recovery copy unavailable: {why}"));
    }
    let written = if stale && confirmed.is_none() {
        Err(WriteFailure::Conflict(stamp))
    } else {
        host.write_checked(&there, &bytes, confirmed.unwrap_or(stamp))
    };
    match written {
        Ok(stamp) => {
            let all = mark_written(ctx, name, version, Some(stamp));
            if all && let Ok(copy) = recovery {
                ctx.queue_recovery_cleanup(
                    handle,
                    copy,
                    version,
                    crate::editor::file_io::timeout(env),
                );
            }
            say_written(ctx, env, &path, all);
            after_save(ctx, env, name);
            true
        }
        Err(why) => {
            report_write_failure(ctx, name, &path, why);
            false
        }
    }
}

fn report_write_failure<B: BufferTrait>(
    ctx: &EditorState<B>,
    name: &str,
    path: &str,
    why: crate::host::WriteFailure,
) {
    use crate::host::WriteFailure;
    let conflict = matches!(&why, WriteFailure::Conflict(_));
    let reason = match why {
        WriteFailure::Conflict(_) => {
            ctx.with_buffer_mut(name, |buf| {
                if buf.file_path.as_deref() == Some(path) {
                    buf.stale = true;
                }
            });
            FileIssue::new(
                IoCause::Other,
                "file changed or disappeared; save again to confirm",
            )
        }
        WriteFailure::Io(why) => FileIssue::from_io(&why),
        WriteFailure::Uncertain(why) => FileIssue::new(IoCause::Uncertain, why),
    };
    ctx.with_buffer_mut(name, |buf| {
        buf.is_modified = true;
        if conflict {
            buf.forget_data(crate::editor::file_io::ERROR);
        } else {
            buf.put_data(crate::editor::file_io::ERROR, reason.clone());
        }
    });
    let message = format!("Cannot save {path}: {reason}");
    ctx.set_echo_message(&message);
    ctx.log_diagnostic(&message);
}

const PREPARING_SAVE: &str = "file-io:before-save";

/// The hook run, with the buffer current, once a manual save has written the
/// buffer's file: by `save-buffer`, `write-file`, their asynchronous
/// counterparts and the saves offered when leaving, never by an auto-save.
/// A failing function is logged; the save stands.
const AFTER_SAVE_HOOK: &str = "after-save-hook";

/// Runs NAME's after-save-hook, once its file is written. While it runs a
/// save of NAME is refused as a recursive one, so that a hook that saves
/// cannot write the file again and again.
pub(crate) fn after_save<B: BufferTrait>(
    ctx: &EditorState<B>,
    env: &Arc<Env<EditorState<B>>>,
    name: &str,
) {
    let Some(handle) = ctx.file_handle(name) else {
        return;
    };
    handle
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .put_data(PREPARING_SAVE, true);
    let _saving = SaveHookGuard(handle);
    ctx.run_buffer_hook(name, AFTER_SAVE_HOOK, env);
}

struct SaveHookGuard<B: BufferTrait>(crate::editor::file_io::Handle<B>);
impl<B: BufferTrait> Drop for SaveHookGuard<B> {
    fn drop(&mut self) {
        self.0
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .forget_data(PREPARING_SAVE);
    }
}

/// Runs the target buffer's save hooks without locks, before its snapshot.
/// Errors abort the save; a hook cannot recursively prepare the same buffer.
pub(crate) fn before_save<B: BufferTrait>(
    ctx: &EditorState<B>,
    env: &Arc<Env<EditorState<B>>>,
    name: &str,
) -> bool {
    let Some(handle) = ctx.file_handle(name) else {
        return false;
    };
    let state = {
        let mut buf = handle
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if buf.data::<bool>(PREPARING_SAVE).copied().unwrap_or(false) {
            None
        } else {
            buf.put_data(PREPARING_SAVE, true);
            Some((
                buf.current_mode.clone(),
                buf.minor_modes
                    .iter()
                    .map(|on| on.name.clone())
                    .collect::<Vec<_>>(),
                buf.file_path.clone(),
            ))
        }
    };
    let Some((mode, minors, path)) = state else {
        ctx.set_echo_message("Save already being prepared in this buffer");
        return false;
    };
    let _preparing = SaveHookGuard(handle.clone());
    let Some(previous) = ctx.set_current_buffer(name) else {
        return false;
    };
    let hooks = ctx.modes(|modes| modes.hooks_for(&mode, &minors, "before-save-hook"));
    let target_intact = || {
        ctx.file_handle(name)
            .is_some_and(|current| Arc::ptr_eq(&current, &handle))
            && handle
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .file_path
                == path
    };
    let result = (|| {
        for hook in hooks {
            ctx.set_current_buffer(name);
            let _command = ctx.begin_command();
            eval(&ELispExp::form(vec![hook]), env.clone(), ctx)
                .map_err(|why| format!("{why:?}"))?;
            if !target_intact() {
                return Err("the hook removed, renamed or repointed the buffer".to_string());
            }
        }
        Ok(())
    })();
    ctx.set_current_buffer(&previous);
    if let Err(why) = result {
        let message = format!("Before-save hook failed: {why}; save aborted");
        ctx.set_echo_message(&message);
        ctx.log_diagnostic(&message);
        return false;
    }
    true
}

/// Records that NAME's text as it was at VERSION is now in its file, stamped
/// STAMP, and returns whether that is all of it.
///
/// The text is copied, then written with no lock held, and an edit can come
/// in between, from a job or a callback: the buffer then holds more than the
/// file, and stays modified. Unmodified only when the version is still the
/// one written.
pub(crate) fn mark_written<B: BufferTrait>(
    ctx: &EditorState<B>,
    name: &str,
    version: u64,
    stamp: Option<crate::buffer::FileStamp>,
) -> bool {
    ctx.with_buffer_mut(name, |buf| {
        buf.file_stamp = stamp;
        buf.stale = false;
        buf.forget_data(crate::editor::file_io::ERROR);
        let all_of_it = buf.version == version;
        if all_of_it {
            buf.is_modified = false;
            buf.undo.mark_saved();
        } else {
            // What the file holds is somewhere behind in the history, and
            // where is not known.
            buf.undo.forget_saved();
        }
        all_of_it
    })
    .unwrap_or(false)
}

/// Says that PATH was written, and, when ALL_OF_IT is false, that the buffer
/// changed while it was and is still modified: with PATH short in the echo
/// area, and whole in the log.
fn say_written<B: BufferTrait>(
    ctx: &EditorState<B>,
    env: &Env<EditorState<B>>,
    path: &str,
    all_of_it: bool,
) {
    let said = |path: &str| {
        if all_of_it {
            format!("Wrote {path}")
        } else {
            format!("Wrote {path}; the buffer changed meanwhile, and is still modified")
        }
    };
    ctx.set_echo_message(&with_short_path(ctx, env, path, said));
    ctx.log_diagnostic(&said(path));
}

/// Returns MESSAGE said of PATH, short: PATH relative to the working
/// directory when it is under it, `~/...` when it is under the home, and its
/// name alone when the message would still not fit on one row of the frame.
/// The home of a remote PATH is the one its host's agent said, never this
/// machine's: `/ssh:dev:~/x`.
///
/// A routine message is one row: a long path wrapped it onto rows taken from
/// the windows.
pub(crate) fn with_short_path<B: BufferTrait>(
    ctx: &EditorState<B>,
    env: &Env<EditorState<B>>,
    path: &str,
    message: impl Fn(&str) -> String,
) -> String {
    let directory = ctx.working_directory();
    let short = match crate::paths::split_remote(path) {
        Some((prefix, there)) => {
            let home = ctx
                .connections(|connections| connections.get(prefix))
                .and_then(|connection| connection.hello())
                .map(|hello| hello.home.to_string_lossy().into_owned());
            remote_short_path(&directory, prefix, there, home.as_deref())
        }
        None => short_path(&directory, path),
    };
    let said = message(&short);
    let width = match env.get_variable("frame-width") {
        Some(ELispExp::Number(n)) => (n as usize).max(1),
        _ => 80,
    };
    if crate::ui::width::cells(&said) <= width {
        return said;
    }
    match std::path::Path::new(path).file_name() {
        Some(name) => message(&name.to_string_lossy()),
        None => said,
    }
}

/// Returns PATH relative to DIRECTORY when it is under it, a directory that is
/// not a root, then with the home written `~`, then as it is.
fn short_path(directory: &str, path: &str) -> String {
    let path_ref = std::path::Path::new(path);
    let directory = std::path::Path::new(directory);
    if directory.parent().is_some()
        && let Ok(rest) = path_ref.strip_prefix(directory)
        && !rest.as_os_str().is_empty()
    {
        return rest.display().to_string();
    }
    let home = std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .ok()
        .filter(|home| !home.is_empty());
    if let Some(home) = home
        && let Ok(rest) = path_ref.strip_prefix(&home)
    {
        return if rest.as_os_str().is_empty() {
            "~".to_string()
        } else {
            format!("~{}{}", std::path::MAIN_SEPARATOR, rest.display())
        };
    }
    path.to_string()
}

/// Returns PATH, THERE on the host PREFIX names, relative to DIRECTORY when it
/// is under it, then with HOME, that host's, written `~`, then as it is: by
/// POSIX rules, whatever this machine's are.
fn remote_short_path(directory: &str, prefix: &str, there: &str, home: Option<&str>) -> String {
    let under = |base: &str, path: &str| {
        let base = base.trim_end_matches('/');
        path.strip_prefix(base)
            .filter(|rest| rest.is_empty() || rest.starts_with('/'))
            .map(|rest| rest.trim_start_matches('/').to_string())
    };
    if let Some((_, base)) =
        crate::paths::split_remote(directory).filter(|(host, _)| *host == prefix)
        && !base.trim_end_matches('/').is_empty()
        && let Some(rest) = under(base, there).filter(|rest| !rest.is_empty())
    {
        return rest;
    }
    match home.and_then(|home| under(home, there)) {
        Some(rest) if rest.is_empty() => format!("{prefix}~"),
        Some(rest) => format!("{prefix}~/{rest}"),
        None => format!("{prefix}{there}"),
    }
}

/// Returns NAME, a remote one, with `~`, or a path that is not absolute, read
/// from HOME, the home its host's agent said: `/ssh:dev:~/x` and `/ssh:dev:x`
/// are `/ssh:dev:/home/leo/x`, and `/ssh:dev:` is the home itself. Any other
/// comes back as it is.
pub(crate) fn at_home(name: &str, home: &std::path::Path) -> String {
    match crate::paths::split_remote(name) {
        Some((prefix, there)) if !there.starts_with('/') && !crate::paths::is_windows(there) => {
            let rest = there
                .strip_prefix('~')
                .filter(|rest| rest.is_empty() || rest.starts_with('/'))
                .unwrap_or(there);
            let joined = format!("{prefix}{}/{rest}", home.to_string_lossy());
            crate::paths::expand_path_in(&joined, std::path::Path::new("/"))
        }
        _ => name.to_string(),
    }
}

/// Returns NAME, a remote one with its `~` read from its host's home
/// ([`at_home`]), the host it is on and its path there: what a synchronous
/// primitive reads. A host whose connection has not said hello yet is not
/// waited for: it is being opened, and the error says so.
pub(crate) fn connected_host<B: BufferTrait>(
    ctx: &EditorState<B>,
    name: &str,
) -> Result<(String, Host, String), String> {
    let (host, there) = ctx.host_of(name);
    let Host::Remote(connection) = &host else {
        return Ok((name.to_string(), host, there));
    };
    let Some(hello) = connection.hello() else {
        let prefix = crate::paths::split_remote(name).map_or(name, |(prefix, _)| prefix);
        return Err(format!("{prefix} is connecting; try again once it is open"));
    };
    let name = at_home(name, &hello.home);
    let there = crate::paths::split_remote(&name).map_or(there, |(_, there)| there.to_string());
    Ok((name, host, there))
}

/// Whether the names ONE and OTHER are of the same file: the same name, or
/// two remote ones with the same path whose prefixes reach the same machine,
/// as `ssh -G` named it to their connections. Two aliases of a host visit one
/// buffer. On a host whose hello says its names are Windows ones, case does
/// not count: `C:/Users/x.txt` and `c:/users/X.TXT` are one file.
pub(crate) fn same_file<B: BufferTrait>(ctx: &EditorState<B>, one: &str, other: &str) -> bool {
    if one == other {
        return true;
    }
    let (Some((a, path)), Some((b, other_path))) = (
        crate::paths::split_remote(one),
        crate::paths::split_remote(other),
    ) else {
        return false;
    };
    let machine = |prefix: &str| {
        ctx.connections(|connections| connections.get(prefix))
            .and_then(|connection| connection.machine())
    };
    let windows = ctx
        .connections(|connections| connections.get(a))
        .and_then(|connection| connection.hello())
        .is_some_and(|hello| hello.names == crate::wire::Names::Windows);
    let same = path == other_path || (windows && path.to_lowercase() == other_path.to_lowercase());
    same && machine(a).is_some_and(|machine_a| machine(b) == Some(machine_a))
}

/// Returns CONTENT as CODING writes it to PATH, its lines ending in EOL, or
/// `None`, saying why, when CODING has no bytes for one of its characters: the
/// file is left as it was, since a character written as something else would
/// not come back.
fn encode_for<B: BufferTrait>(
    ctx: &EditorState<B>,
    path: &str,
    content: &str,
    coding: Coding,
    eol: Eol,
) -> Option<Vec<u8>> {
    match coding::encode(content, coding, eol) {
        Ok(bytes) => Some(bytes),
        Err(missing) => {
            let why = format!(
                "Cannot save {path} in {}: it has no {missing:?}; M-x set-buffer-file-coding to \
                 write it in another",
                coding.name()
            );
            ctx.set_echo_message(&why);
            ctx.log_diagnostic(&why);
            None
        }
    }
}

pub const FIND_FILE_DOC: &str = "(find-file PATH): Open the file at PATH in a buffer, make it \
         current, and return the buffer's name. A file open already is gone back to; a name \
         another file's buffer has gets a suffix, as in name<2>. A PATH that does not exist gives \
         an empty buffer, which saving creates. A directory is handed to \
         `*open-directory-callback*', and its answer returned. A file that is not UTF-8 is read \
         as windows-1252, and saved in it; one that cannot be read, or whose host is still \
         connecting, gives nil. Point goes where the file was last left, unless `save-place' is \
         nil.\n\n\
         Example:\n\
         (find-file \"~/notes.txt\")";

/// Returns the buffer name for PATH: its file name, made unique.
///
/// The plain file name, with `<2>`, `<3>`... appended while that name is taken
/// by another buffer, so that two `mod.rs` from different directories can
/// both be open. A buffer already visiting this exact file comes back as
/// `Err`: there is nothing to open, only a buffer to go to.
pub(super) fn buffer_name_for<B: BufferTrait>(
    ctx: &EditorState<B>,
    path: &str,
) -> Result<String, String> {
    let file_name = std::path::Path::new(path)
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_string();
    let base = if file_name.is_empty() {
        path.to_string()
    } else {
        file_name
    };
    // A qualified or manually renamed buffer can be anywhere in the
    // table. Search by file before allocating even a free base name.
    if let Some(name) = super::file_io::visiting(ctx, path) {
        return Err(name);
    }
    if !ctx.has_buffer(&base) {
        return Ok(base);
    }
    for n in 2.. {
        let candidate = format!("{base}<{n}>");
        if !ctx.has_buffer(&candidate) {
            return Ok(candidate);
        }
    }
    unreachable!("the loop above returns")
}

primitive!(find_file, args, env, ctx, {
    let Some(ELispExp::String(path_str)) = args.first() else {
        return Err(EvalError::WrongArgumentType {
            expected: "String".into(),
            got: args.first().cloned().unwrap_or_else(ELispExp::nil),
        });
    };
    // Expanded before anything else looks at it, so that the `~/...` a
    // completion candidate offers is a path that can actually be opened.
    let path_str = ctx.expand_path(path_str);
    let (path_str, host, there) = match connected_host(ctx, &path_str) {
        Ok(found) => found,
        Err(why) => {
            ctx.set_echo_message(&format!("Cannot read {path_str}: {why}"));
            return Ok(ELispExp::nil());
        }
    };
    let buf_name = match buffer_name_for(ctx, &path_str) {
        // Already open. Going back to it is what was meant, and reading the
        // file again would throw away whatever had been typed into it.
        Err(existing) => {
            ctx.switch_to_buffer(&existing);
            ctx.record_visit(&path_str, &env);
            return Ok(ELispExp::string(existing));
        }
        Ok(name) => name,
    };

    // A directory is somebody else's job. The editor knows only that there is
    // a variable to ask; what answers it -- `dired', or something else
    // entirely -- it never learns.
    let found = match host.stat(&there) {
        Ok(found) => found,
        Err(why) => {
            ctx.with_current_buffer_mut(|buf| {
                buf.put_data(crate::editor::file_io::ERROR, FileIssue::from_io(&why))
            });
            ctx.set_echo_message(&format!("Cannot read {path_str}: {why}"));
            ctx.log_diagnostic(&format!("Cannot read {path_str}: {why}"));
            return Ok(ELispExp::nil());
        }
    };
    if found.is_some_and(|found| found.is_dir) {
        return match env.get_variable(crate::editor::OPEN_DIRECTORY_CALLBACK) {
            Some(callback) if callback.is_truthy() => risp::call_callable(
                &callback,
                &[ELispExp::string(path_str.clone())],
                env.clone(),
                ctx,
            ),
            _ => {
                ctx.set_echo_message(&format!("{path_str} is a directory"));
                Ok(ELispExp::nil())
            }
        };
    }

    if found.is_none() {
        let Some(name) = ctx.new_file_buffer(&buf_name, &path_str, None, &env) else {
            return Ok(ELispExp::nil());
        };
        ctx.record_visit(&path_str, &env);
        // Said out loud, because an empty buffer for a file that does not
        // exist looks exactly like an empty buffer for one that does -- and
        // the difference matters when the reason is a typo in the path.
        ctx.set_echo_message("(New file)");
        return Ok(ELispExp::string(name));
    }

    match ctx.new_buffer(&buf_name, Some(&path_str), None, &env) {
        Some(buf_name) => {
            ctx.record_visit(&path_str, &env);
            let mut said = Vec::new();
            // A file that is not UTF-8 opens all the same, and says so: its
            // characters are this coding's guess, and saving writes it back
            // in the same coding.
            let (coding, at) = ctx
                .with_buffer(&buf_name, |buf| {
                    let at = if buf.coding == Coding::Windows1252 {
                        not_utf8_at(&buf.text.to_string())
                    } else {
                        String::new()
                    };
                    (buf.coding, at)
                })
                .unwrap_or_default();
            if coding == Coding::Windows1252 {
                said.push(format!("Not UTF-8{at}: read as {}", coding.name()));
            }
            // Said on the way in, because nothing else would say it. A
            // recovery copy nobody is told about is a recovery copy nobody
            // uses, and the moment it matters is exactly the moment somebody
            // reopens the file after a crash.
            if auto_save_directory(&env)
                .ok()
                .is_some_and(|directory| auto_save_path(&path_str, directory.as_deref()).exists())
            {
                said.push(
                    "An auto-save file exists for this -- M-x recover-file to see it".to_string(),
                );
            }
            if !said.is_empty() {
                ctx.set_echo_message(&said.join("; "));
            }
            Ok(ELispExp::string(buf_name))
        }
        None => Ok(ELispExp::nil()),
    }
});

pub const SAVE_BUFFER_DOC: &str = "(save-buffer): Write the current buffer to its file, asking \
         first when the file has changed on disk since it was read. The echo area says whether it \
         was written; a buffer with no file writes nothing, and says so.";

primitive!(save_buffer, _args, env, ctx, {
    let name = ctx.get_current_buffer_name();
    let Some(handle) = ctx.file_handle(&name) else {
        return Ok(ELispExp::nil());
    };
    let Some((path, stamp, stale, version)) = ctx
        .with_buffer(&name, |buf| {
            buf.file_path
                .clone()
                .map(|path| (path, buf.file_stamp, buf.stale, buf.version))
        })
        .flatten()
    else {
        ctx.set_echo_message("No file associated with this buffer");
        return Ok(ELispExp::nil());
    };
    if ctx.file_io_busy(&format!("file:{path}")) {
        ctx.set_echo_message("File operation already pending; no overlapping save was started");
        return Ok(ELispExp::nil());
    }
    let (host, there) = match connected_host(ctx, &path) {
        Ok((_, host, there)) => (host, there),
        Err(why) => {
            ctx.set_echo_message(&format!("Cannot save {path}: {why}"));
            return Ok(ELispExp::nil());
        }
    };
    let found = match host.try_stamp(&there) {
        Ok(found) => found,
        Err(why) => {
            ctx.with_buffer_mut(&name, |buf| {
                buf.put_data(crate::editor::file_io::ERROR, FileIssue::from_io(&why))
            });
            ctx.set_echo_message(&format!("Cannot check {path}: {why}"));
            return Ok(ELispExp::nil());
        }
    };
    if stale || found != stamp {
        let prompt = with_short_path(ctx, &env, &path, |path| {
            format!("{path} changed or disappeared. Overwrite/recreate it?")
        });
        return super::file_io::ask_confirmation(
            ctx,
            &env,
            path.clone(),
            prompt,
            Box::new(move |state, env| {
                if state.file_handle_name(&handle).is_some()
                    && state.with_buffer(&name, |buf| {
                        buf.version == version && buf.file_path.as_deref() == Some(path.as_str())
                    }) == Some(true)
                {
                    write_buffer_expected(state, env, &name, Some(found));
                } else {
                    state.set_echo_message(
                        "Buffer changed while confirmation was pending; save again",
                    );
                }
            }),
            None,
        );
    }
    write_buffer(ctx, &env, &name);
    Ok(ELispExp::nil())
});

pub const SAVE_BUFFER_OVERWRITE_DOC: &str = "(save-buffer--overwrite): Write the current buffer \
         over its file, asking nothing. Not called directly -- it is what `save-buffer' does once \
         a conflict has been confirmed.";

primitive!(save_buffer_overwrite, _args, env, ctx, {
    let name = ctx.get_current_buffer_name();
    if let Some(path) = ctx
        .with_buffer(&name, |buf| buf.file_path.clone())
        .flatten()
    {
        let found = connected_host(ctx, &path)
            .and_then(|(_, host, there)| host.try_stamp(&there).map_err(|why| why.to_string()));
        match found {
            Ok(found) => {
                write_buffer_expected(ctx, &env, &name, Some(found));
            }
            Err(why) => ctx.set_echo_message(&format!("Cannot check {path}: {why}")),
        }
    }
    Ok(ELispExp::nil())
});

/// Returns how a question names the file at PATH: by its name, which the
/// buffer asked about is called after, so that the path does not take the
/// answer's room; PATH itself when it has none.
fn file_name_of(path: &str) -> String {
    std::path::Path::new(path).file_name().map_or_else(
        || path.to_string(),
        |name| name.to_string_lossy().to_string(),
    )
}

pub const RECOVER_FILE_DOC: &str = "(recover-file): Put the auto-saved copy of the current \
         buffer's file into the buffer, after asking, and leave it unsaved: saving keeps it, and \
         `revert-buffer' goes back to the file.";

primitive!(recover_file, _args, env, ctx, {
    let Some(path) = ctx.with_current_buffer(|buf| buf.file_path.clone()) else {
        ctx.set_echo_message("No file associated with this buffer");
        return Ok(ELispExp::nil());
    };
    let directory = auto_save_directory(&env).map_err(EvalError::RuntimeMessage)?;
    let copy = auto_save_path(&path, directory.as_deref());
    if !copy.exists() {
        ctx.set_echo_message(&format!("No auto-save file for {path}"));
        return Ok(ELispExp::nil());
    }
    eval(
        &ELispExp::form(vec![
            ELispExp::symbol("yes-or-no".into()),
            ELispExp::string(format!(
                "Replace this buffer with the auto-saved copy of {}?",
                file_name_of(&path)
            )),
            args::quoted(ELispExp::symbol("recover-file--adopt".into())),
        ]),
        env,
        ctx,
    )
});

pub const RECOVER_FILE_ADOPT_DOC: &str = "(recover-file--adopt): Read the auto-save file into the \
         current buffer with no questions. Not called directly -- it is what `recover-file' does \
         once its question has been answered.";

primitive!(recover_file_adopt, _args, env, ctx, {
    let Some(path) = ctx.with_current_buffer(|buf| buf.file_path.clone()) else {
        return Ok(ELispExp::nil());
    };
    let directory = auto_save_directory(&env).map_err(EvalError::RuntimeMessage)?;
    let copy = auto_save_path(&path, directory.as_deref());
    let read = crate::host::disk::read(&copy).and_then(|bytes| {
        String::from_utf8(bytes)
            .map_err(|why| std::io::Error::new(std::io::ErrorKind::InvalidData, why))
    });
    let text = match read {
        Ok(text) => text,
        Err(why) => {
            ctx.set_echo_message(&format!("Cannot read {}: {why}", copy.display()));
            return Ok(ELispExp::nil());
        }
    };
    // The copy was written with the file's line ends, as a save writes them;
    // one with no line end keeps the buffer's.
    let eol = Eol::detect(&text);
    let text = eol.unwrap_or_default().to_buffer(text);
    ctx.with_current_buffer_mut(|buf| {
        buf.adopt_text(&text);
        if let Some(eol) = eol {
            buf.eol = eol;
        }
        // Modified on purpose. What is in the buffer now is *not* what is in
        // the file, and saying otherwise would let it be quit away silently --
        // which is the exact loss the auto-save file exists to undo.
        buf.is_modified = true;
        // Nor may an undo back to the copy say it.
        buf.undo.forget_saved();
        // The stamp still describes the real file, which has not been touched,
        // so the watcher goes on comparing against the right thing.
    });
    ctx.set_echo_message(&format!(
        "Recovered from {} -- save to keep it, revert-buffer to discard it",
        copy.display()
    ));
    Ok(ELispExp::t())
});

/// The hook run, with the buffer current, once a buffer has taken its file's
/// text again: by `revert-buffer`, by its asynchronous counterpart, or by the
/// file watcher on its own.
pub(crate) const AFTER_REVERT_HOOK: &str = "after-revert-hook";

pub const REVERT_BUFFER_DOC: &str = "(revert-buffer): Read the current buffer's file again, \
         asking first when there are unsaved changes to lose. The mark and the overlays go with \
         the old text, which undo brings back. Run \"after-revert-hook\" once the text is the file's.";

primitive!(revert_buffer, _args, env, ctx, {
    let Some((path, modified)) =
        ctx.with_current_buffer(|buf| buf.file_path.clone().map(|path| (path, buf.is_modified)))
    else {
        ctx.set_echo_message("No file associated with this buffer");
        return Ok(ELispExp::nil());
    };
    if !modified {
        return Ok(ELispExp::boolean(reread(ctx, &env, &path, None)));
    }
    // There is something to lose, so the answer has to be spelled out. The
    // read happens in the callback, not here -- a question does not return an
    // answer, it says what to do with each one.
    eval(
        &ELispExp::form(vec![
            ELispExp::symbol("yes-or-no".into()),
            ELispExp::string(format!(
                "Discard your changes and reread {}?",
                file_name_of(&path)
            )),
            args::quoted(ELispExp::symbol("revert-buffer--reread".into())),
        ]),
        env,
        ctx,
    )
});

pub const REVERT_BUFFER_REREAD_DOC: &str = "(revert-buffer--reread): Read the current buffer's \
         file again with no questions. Not called directly -- it is what `revert-buffer' does \
         once its question has been answered.";

primitive!(revert_buffer_reread, _args, env, ctx, {
    let Some(path) = ctx.with_current_buffer(|buf| buf.file_path.clone()) else {
        return Ok(ELispExp::nil());
    };
    Ok(ELispExp::boolean(reread(ctx, &env, &path, None)))
});

/// Replaces the current buffer's text with what is in PATH, read in FORCED
/// when it is given and in the coding the file has otherwise, and runs
/// [`AFTER_REVERT_HOOK`], with no lock held; answers false, saying why and
/// running nothing, when the file cannot be read, or not in FORCED.
fn reread<B: BufferTrait>(
    ctx: &EditorState<B>,
    env: &Arc<Env<EditorState<B>>>,
    path: &str,
    forced: Option<Coding>,
) -> bool {
    let name = ctx.get_current_buffer_name();
    // Read with no lock held, for the reason every other file operation here
    // does it: a slow disk must not stop the threads walking the buffer.
    let read = connected_host(ctx, path).and_then(|(_, host, there)| {
        host.read_stable_bytes(&there).map_err(|why| {
            ctx.with_current_buffer_mut(|buf| {
                buf.put_data(crate::editor::file_io::ERROR, FileIssue::from_io(&why))
            });
            why.to_string()
        })
    });
    let (bytes, stamp) = match read {
        Ok(read) => read,
        Err(why) => {
            ctx.set_echo_message(&format!("Cannot read {path}: {why}"));
            return false;
        }
    };
    let (text, coding, eol) = match forced {
        None => coding::decode(&bytes),
        Some(forced) => match coding::decode_as(&bytes, forced) {
            Some((text, eol)) => (text, forced, eol),
            // Not a failure of the file, which reads: of the coding asked for.
            None => {
                let at = not_utf8_at(&coding::decode(&bytes).0);
                ctx.set_echo_message(&format!(
                    "Cannot read {path} in {}: not UTF-8{at}",
                    forced.name()
                ));
                return false;
            }
        },
    };
    let at = if forced.is_none() && coding == Coding::Windows1252 {
        Some(not_utf8_at(&text))
    } else {
        None
    };
    ctx.with_current_buffer_mut(|buf| {
        buf.reread_text(&text);
        buf.coding = coding;
        buf.eol = eol;
        buf.file_stamp = Some(stamp);
        buf.forget_data(crate::editor::file_io::ERROR);
    });
    if let Some(at) = at {
        ctx.set_echo_message(&format!(
            "Reverted to {path}; not UTF-8{at}: read as {}",
            coding.name()
        ));
    } else if forced.is_some() {
        ctx.set_echo_message(&format!("Reverted to {path} in {}", coding.name()));
    } else {
        ctx.set_echo_message(&format!("Reverted to {path}"));
    }
    ctx.run_buffer_hook(&name, AFTER_REVERT_HOOK, env);
    true
}

/// Returns where TEXT, read in windows-1252, stops being UTF-8, as the
/// messages say it: " at line L, column C", or nothing.
pub(super) fn not_utf8_at(text: &str) -> String {
    coding::first_invalid_byte(text)
        .map(|(line, column)| format!(" at line {line}, column {column}"))
        .unwrap_or_default()
}

/// Returns the coding ARG names, a string or a symbol, or `None`, saying
/// which there are, when it names none.
fn coding_arg<B: BufferTrait>(
    ctx: &EditorState<B>,
    arg: Option<&ELispExp<B>>,
) -> Result<Option<Coding>, EvalError<EditorState<B>>> {
    let name = match arg {
        Some(ELispExp::String(name)) | Some(ELispExp::Symbol(name)) => name.to_string(),
        other => {
            return Err(EvalError::WrongArgumentType {
                expected: "String or Symbol".into(),
                got: other.cloned().unwrap_or_else(ELispExp::nil),
            });
        }
    };
    let coding = Coding::named(name.trim());
    if coding.is_none() {
        let known: Vec<&str> = Coding::ALL.iter().map(|coding| coding.name()).collect();
        ctx.set_echo_message(&format!("No coding called {name}: {}", known.join(", ")));
    }
    Ok(coding)
}

pub const REVERT_BUFFER_WITH_CODING_DOC: &str = "(revert-buffer-with-coding CODING): Read the \
         current buffer's file again in CODING, utf-8, utf-8-with-signature or windows-1252, and \
         write it in CODING from then on, asking first when there are unsaved changes to lose. \
         A file that is not UTF-8 is not read in a UTF-8 coding: the echo area says where its \
         first byte that is not UTF-8 is, and the buffer is left as it was. Run \
         \"after-revert-hook\" once the text is the file's.\n\n\
         Example:\n\
         (revert-buffer-with-coding \"windows-1252\")";

primitive!(revert_buffer_with_coding, args, env, ctx, {
    let Some(coding) = coding_arg(ctx, args.first())? else {
        return Ok(ELispExp::nil());
    };
    let Some((path, modified)) =
        ctx.with_current_buffer(|buf| buf.file_path.clone().map(|path| (path, buf.is_modified)))
    else {
        ctx.set_echo_message("No file associated with this buffer");
        return Ok(ELispExp::nil());
    };
    if !modified {
        return Ok(ELispExp::boolean(reread(ctx, &env, &path, Some(coding))));
    }
    // As `revert-buffer' asks, with the coding carried to the answer.
    let on_yes = ELispExp::form(vec![
        ELispExp::symbol("lambda".into()),
        ELispExp::nil(),
        ELispExp::form(vec![
            ELispExp::symbol("revert-buffer-with-coding--reread".into()),
            ELispExp::string(coding.name().to_string()),
        ]),
    ]);
    eval(
        &ELispExp::form(vec![
            ELispExp::symbol("yes-or-no".into()),
            ELispExp::string(format!(
                "Discard your changes and reread {} in {}?",
                file_name_of(&path),
                coding.name()
            )),
            on_yes,
        ]),
        env,
        ctx,
    )
});

pub const REVERT_BUFFER_WITH_CODING_REREAD_DOC: &str = "(revert-buffer-with-coding--reread \
         CODING): Read the current buffer's file again in CODING with no questions. Not called \
         directly -- it is what `revert-buffer-with-coding' does once its question has been \
         answered.";

primitive!(revert_buffer_with_coding_reread, args, env, ctx, {
    let Some(coding) = coding_arg(ctx, args.first())? else {
        return Ok(ELispExp::nil());
    };
    let Some(path) = ctx.with_current_buffer(|buf| buf.file_path.clone()) else {
        return Ok(ELispExp::nil());
    };
    Ok(ELispExp::boolean(reread(ctx, &env, &path, Some(coding))))
});

pub const WRITE_FILE_DOC: &str = "(write-file PATH): Write the current buffer to PATH and visit \
         that file from then on; return PATH, or nil when nothing was written. The buffer takes \
         the new file's name and its mode is chosen again, and the old file is left as it was. A \
         PATH another buffer is visiting is refused.\n\n\
         Example:\n\
         (write-file \"~/notes-v2.txt\")";

primitive!(write_file, args, env, ctx, {
    let Some(ELispExp::String(path_str)) = args.first() else {
        return Err(EvalError::WrongArgumentType {
            expected: "String".into(),
            got: args.first().cloned().unwrap_or_else(ELispExp::nil),
        });
    };
    let (path, host, there) = match connected_host(ctx, &ctx.expand_path(path_str)) {
        Ok(found) => found,
        Err(why) => {
            ctx.set_echo_message(&format!("Cannot write {path_str}: {why}"));
            return Ok(ELispExp::nil());
        }
    };
    let current = ctx.get_current_buffer_name();

    // What the buffer should be called once it lives at this path -- and, on
    // the way, whether anybody is already there.
    let new_name = match buffer_name_for(ctx, &path) {
        // A buffer is already visiting this exact file. If it is this one,
        // `write-file` to the path it already has is just a save, and there is
        // nothing to rename.
        Err(existing) if existing == current => current.clone(),
        Err(existing) => {
            ctx.set_echo_message(&format!("{existing} is already visiting {path}"));
            return Ok(ELispExp::nil());
        }
        Ok(name) => name,
    };

    let handle = ctx.file_handle(&current).expect("current buffer");
    let Some(_reservation) = ctx.reserve_file_write(handle.clone(), &path) else {
        ctx.set_echo_message("File operation already pending; no overlapping save was started");
        return Ok(ELispExp::nil());
    };
    let expected = if ctx.with_current_buffer(|buf| buf.file_path.as_deref() == Some(path.as_str()))
    {
        ctx.with_current_buffer(|buf| buf.file_stamp)
    } else {
        match host.try_stamp(&there) {
            Ok(stamp) => stamp,
            Err(why) => {
                ctx.set_echo_message(&format!("Cannot check {path}: {why}"));
                return Ok(ELispExp::nil());
            }
        }
    };
    if !before_save(ctx, &env, &current) {
        return Ok(ELispExp::nil());
    }
    // Taken under the lock, written with the lock given back: a slow disk must
    // not stop every other thread reading the buffer.
    let (content, coding, eol, version) = ctx
        .with_current_buffer(|buf| (buf.text.to_string(), buf.coding, buf.eol, buf.version));
    let Some(bytes) = encode_for(ctx, &path, &content, coding, eol) else {
        return Ok(ELispExp::nil());
    };
    let source = ctx
        .with_current_buffer(|buf| buf.file_path.clone())
        .unwrap_or_else(|| path.clone());
    let recovery = ctx.prepare_recovery(
        &handle,
        &source,
        auto_save_directory(&env),
        version,
        &eol.to_file(&content),
    );
    if let Err(why) = &recovery {
        ctx.log_diagnostic(&format!("[ERROR] Recovery copy unavailable: {why}"));
    }
    let stamp = match host.write_checked(&there, &bytes, expected) {
        Ok(stamp) => Some(stamp),
        Err(why) => {
            report_write_failure(ctx, &current, &path, why);
            return Ok(ELispExp::nil());
        }
    };

    // Only now, with the bytes safely down.
    let selection = ctx.auto_mode_for(&path);
    let previous_path = ctx.with_current_buffer(|buf| buf.file_path.clone());
    let visited_file_changed = previous_path.as_deref() != Some(path.as_str());
    // Whether the buffer is still what was written: an edit that came in
    // during the write keeps it modified, and its recovery copy with it.
    ctx.with_current_buffer_mut(|buf| {
        buf.file_path = Some(path.clone());
        // A buffer that visits another file follows that file's folder.
        if visited_file_changed {
            buf.directory = None;
        }
    });
    let all_of_it = mark_written(ctx, &current, version, stamp);
    if all_of_it && let Ok(copy) = recovery {
        ctx.queue_recovery_cleanup(
            handle.clone(),
            copy,
            version,
            crate::editor::file_io::timeout(&env),
        );
    }
    if new_name != current {
        ctx.rename_buffer_running_hook(&current, &new_name, &env);
    }
    if visited_file_changed {
        ctx.name_file_buffers(&handle, &path, previous_path.as_deref(), &env);
    }
    if let Some(selection) = selection
        && let Some((name, mode)) = ctx.prepare_file_mode(&handle, &path, selection, &env)
    {
        ctx.change_major_mode(&name, &mode, &env);
    }
    if visited_file_changed {
        ctx.record_visit(&path, &env);
        if let Some(name) = ctx.file_handle_visiting(&handle, &path) {
            ctx.run_buffer_hook(&name, "after-set-visited-file-name-hook", &env);
        }
    }
    say_written(ctx, &env, &path, all_of_it);
    if let Some(name) = ctx.file_handle_name(&handle) {
        after_save(ctx, &env, &name);
    }
    Ok(ELispExp::string(path))
});

pub const BUFFER_FILE_CODING_DOC: &str = "(buffer-file-coding): Say in the echo area which \
         coding the current buffer's file is read and written in, and return its name: utf-8, \
         utf-8-with-signature, or windows-1252, which a file that is not UTF-8 is read in.";

primitive!(buffer_file_coding, _args, _env, ctx, {
    let coding = ctx.with_current_buffer(|buf| buf.coding);
    ctx.set_echo_message(&format!("Coding: {}", coding.name()));
    Ok(ELispExp::string(coding.name().to_string()))
});

pub const SET_BUFFER_FILE_CODING_DOC: &str = "(set-buffer-file-coding CODING): Write the current \
         buffer's file in CODING from the next save on, and mark the buffer modified so that \
         there is a save to make: utf-8, utf-8-with-signature or windows-1252. Return the \
         coding's name, or nil, and a message, for a name that is none of them.\n\n\
         Example:\n\
         (set-buffer-file-coding \"utf-8\")";

primitive!(set_buffer_file_coding, args, _env, ctx, {
    let name = match args.first() {
        Some(ELispExp::String(name)) | Some(ELispExp::Symbol(name)) => name.to_string(),
        other => {
            return Err(EvalError::WrongArgumentType {
                expected: "String or Symbol".into(),
                got: other.cloned().unwrap_or_else(ELispExp::nil),
            });
        }
    };
    let Some(coding) = Coding::named(name.trim()) else {
        let known: Vec<&str> = Coding::ALL.iter().map(|coding| coding.name()).collect();
        ctx.set_echo_message(&format!("No coding called {name}: {}", known.join(", ")));
        return Ok(ELispExp::nil());
    };
    ctx.with_current_buffer_mut(|buf| {
        buf.coding = coding;
        buf.is_modified = true;
    });
    ctx.set_echo_message(&format!("Will be written in {}", coding.name()));
    Ok(ELispExp::string(coding.name().to_string()))
});

pub const SET_BUFFER_FILE_EOL_DOC: &str = "(set-buffer-file-eol EOL): End the lines of the \
         current buffer's file with EOL from the next save on, and mark the buffer modified so \
         that there is a save to make: unix (LF), dos (CRLF) or mac (CR). Return its name, or \
         nil, and a message, for a name that is none of them.\n\n\
         Example:\n\
         (set-buffer-file-eol \"dos\")";

primitive!(set_buffer_file_eol, args, _env, ctx, {
    let name = match args.first() {
        Some(ELispExp::String(name)) | Some(ELispExp::Symbol(name)) => name.to_string(),
        other => {
            return Err(EvalError::WrongArgumentType {
                expected: "String or Symbol".into(),
                got: other.cloned().unwrap_or_else(ELispExp::nil),
            });
        }
    };
    let Some(eol) = Eol::named(name.trim()) else {
        let known: Vec<&str> = Eol::ALL.iter().map(|eol| eol.name()).collect();
        ctx.set_echo_message(&format!("No line end called {name}: {}", known.join(", ")));
        return Ok(ELispExp::nil());
    };
    ctx.with_current_buffer_mut(|buf| {
        buf.eol = eol;
        buf.is_modified = true;
    });
    ctx.set_echo_message(&format!("Lines will be written with {} line ends", eol.name()));
    Ok(ELispExp::string(eol.name().to_string()))
});

pub const RECENT_FILES_DOC: &str = "(recent-files): Return the files opened with `find-file' \
         or written with `write-file', newest first, as a list of absolute paths: at most \
         `recent-files-length' of them, kept from one run to the next.\n\n\
         Example:\n\
         (car (recent-files))";

primitive!(recent_files, _args, _env, ctx, {
    let paths = ctx.visits(|visits| visits.recent());
    Ok(ELispExp::proper_list(
        paths.into_iter().map(ELispExp::string).collect(),
    ))
});

pub const CLEAR_RECENT_FILES_DOC: &str = "(clear-recent-files): Forget every file `recent-files' \
         lists, and return t when there was one. Where point was in each file is kept.";

primitive!(clear_recent_files, _args, _env, ctx, {
    if ctx.visits_mut(|visits| visits.forget_recent()) {
        ctx.set_echo_message("Recent files forgotten");
        Ok(ELispExp::t())
    } else {
        Ok(ELispExp::nil())
    }
});

/// Registers the primitives that visit a file and write it back.
///
/// Called by [`super::install_primitives`].
pub(super) fn install<B: BufferTrait>(into: &Registry<B>) {
    into.command("find-file", find_file, &["fFind file: "], FIND_FILE_DOC);
    into.command("save-buffer", save_buffer, &[], SAVE_BUFFER_DOC);
    into.function(
        "save-buffer--overwrite",
        save_buffer_overwrite,
        SAVE_BUFFER_OVERWRITE_DOC,
    );
    into.command("recover-file", recover_file, &[], RECOVER_FILE_DOC);
    into.command(
        "buffer-file-coding",
        buffer_file_coding,
        &[],
        BUFFER_FILE_CODING_DOC,
    );
    into.command(
        "set-buffer-file-coding",
        set_buffer_file_coding,
        &["sCoding (utf-8, utf-8-with-signature, windows-1252): "],
        SET_BUFFER_FILE_CODING_DOC,
    );
    into.command(
        "set-buffer-file-eol",
        set_buffer_file_eol,
        &["sLine ends (unix, dos, mac): "],
        SET_BUFFER_FILE_EOL_DOC,
    );
    into.function(
        "recover-file--adopt",
        recover_file_adopt,
        RECOVER_FILE_ADOPT_DOC,
    );
    into.command("revert-buffer", revert_buffer, &[], REVERT_BUFFER_DOC);
    into.function(
        "revert-buffer--reread",
        revert_buffer_reread,
        REVERT_BUFFER_REREAD_DOC,
    );
    into.command(
        "revert-buffer-with-coding",
        revert_buffer_with_coding,
        &["sCoding (utf-8, utf-8-with-signature, windows-1252): "],
        REVERT_BUFFER_WITH_CODING_DOC,
    );
    into.function(
        "revert-buffer-with-coding--reread",
        revert_buffer_with_coding_reread,
        REVERT_BUFFER_WITH_CODING_REREAD_DOC,
    );
    into.command("write-file", write_file, &["fWrite file: "], WRITE_FILE_DOC);
    into.function("recent-files", recent_files, RECENT_FILES_DOC);
    into.command(
        "clear-recent-files",
        clear_recent_files,
        &[],
        CLEAR_RECENT_FILES_DOC,
    );
}
