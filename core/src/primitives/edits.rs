//! The two doors every change to a buffer's text goes through, the third that
//! undo and redo replay the history through, and the primitives that insert
//! and delete characters.
//!
//! Design: `doc/architettura-editor.typ, <due-porte>`.
use super::*;
use crate::buffer::splice::{Edit, Splice};
use crate::buffer::{Buffer, Mark, undo};
use crate::primitives::args::movement_count;
use std::cell::Cell;

/// Why a door refused an edit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// The buffer has `read-only-mode` on.
    ReadOnly,
    /// The edit reaches outside the part of the buffer it is narrowed to.
    Restricted,
    /// A change would reach protected text between editable fields.
    Protected,
}

impl Refusal {
    /// What the echo area says of it.
    pub(crate) fn message(self) -> &'static str {
        match self {
            Refusal::ReadOnly => "Buffer is read-only",
            Refusal::Protected => "Text is outside an editable field",
            Refusal::Restricted => "Text is outside the accessible portion of the buffer",
        }
    }
}

thread_local! {
    /// Why a door has refused an edit on this thread since the last
    /// [`take_refusal`], if one has: what the end of a command reads, to say
    /// the refusal whichever command it was, rather than each command
    /// remembering to.
    static REFUSED: Cell<Option<Refusal>> = const { Cell::new(None) };
}

/// Records that a door refused an edit, and why, and returns false, what the
/// door answers.
fn refuse(why: Refusal) -> bool {
    REFUSED.with(|refused| refused.set(Some(why)));
    false
}

/// Returns why a door has refused an edit on this thread since the last
/// call, if one has, and forgets it.
///
/// `run_command_form` asks before a command, to start clean, and after it, to
/// say "Buffer is read-only" for a command that tried to change a read-only
/// buffer and said nothing: a kill, a verb, a comment. One that said it
/// itself, with [`edited`], says it twice with the same words.
pub(crate) fn take_refusal() -> Option<Refusal> {
    REFUSED.with(|refused| refused.take())
}

/// Returns why the last door to refuse on this thread did, without
/// forgetting it: read-only when none has, the reason a caller that was told
/// `false` gives otherwise.
fn last_refusal() -> Refusal {
    REFUSED
        .with(|refused| refused.get())
        .unwrap_or(Refusal::ReadOnly)
}

/// Deletes the text between FROM and TO, in either order and clamped to the
/// text, and records it so that it can be undone.
///
/// Returns false, and changes nothing, in a read-only buffer, and for a
/// range that reaches outside the part the buffer is narrowed to: the caller
/// says so, with [`edited`]. An empty range is not a refusal.
#[must_use]
pub(crate) fn delete_range<B: BufferTrait>(buf: &mut Buffer<B>, from: usize, to: usize) -> bool {
    if buf.read_only() {
        return refuse(Refusal::ReadOnly);
    }
    let start = from.min(to);
    let end = from.max(to).min(buf.text.len());
    if start >= end {
        // Nothing to remove, which is not a refusal: a command that asked to
        // delete an empty range got what it wanted.
        return true;
    }
    if !buf.accessible(start, end) {
        return refuse(Refusal::Restricted);
    }
    if !buf.editable.apply(undo::Step::Delete {
        from: start,
        to: end,
    }) {
        return refuse(Refusal::Protected);
    }
    let point = buf.text.cursor_pos_1d();
    let whole_buffer = start == 0 && end == buf.text.len();
    // Read before the deletion, the only time it can be: the whole buffer in
    // one pass, where `slice` pays a lookup per character.
    let removed: String = if whole_buffer {
        buf.text.to_string()
    } else {
        buf.text.slice(start, end)
    };
    let before = size(&buf.text);
    let markers = buf.markers.within(start, end);
    buf.undo.record_delete(start, removed, markers, point);
    buf.touched.note(&buf.text, start, end);
    buf.mark = deactivated(buf.mark);
    buf.overlays.adjust_for_delete(start, end);
    buf.virtual_text.adjust_for_delete(start, end);
    buf.folds.adjust_for_delete(start, end);
    buf.markers.adjust_for_delete(start, end);
    if whole_buffer {
        // One step rather than a deletion per character: see
        // `BufferTrait::clear`.
        buf.text.clear();
    } else {
        // From the far end backwards: one move of the gap for the range.
        undo::apply_delete(&mut buf.text, start, end);
    }
    buf.is_modified = true;
    changed(buf, before, start, before.0 - end);
    true
}

/// Inserts CONTENT at offset AT, clamped to the text, and records it so that
/// it can be undone.
///
/// Returns false, and changes nothing, in a read-only buffer, and at an
/// offset outside the part the buffer is narrowed to. Either end of that part
/// is inside it: what is inserted there is accessible.
#[must_use]
pub(crate) fn insert_text<B: BufferTrait>(buf: &mut Buffer<B>, at: usize, content: &str) -> bool {
    if buf.read_only() {
        return refuse(Refusal::ReadOnly);
    }
    if content.is_empty() {
        return true;
    }
    let at = at.min(buf.text.len());
    if !buf.accessible(at, at) {
        return refuse(Refusal::Restricted);
    }
    let point = buf.text.cursor_pos_1d();
    let inserted = content.chars().count();
    if !buf.editable.apply(undo::Step::Insert { at, len: inserted }) {
        return refuse(Refusal::Protected);
    }
    let before = size(&buf.text);
    buf.undo.record_insert(at, inserted, point);
    buf.touched.note(&buf.text, at, at);
    buf.mark = deactivated(buf.mark);
    // Before the text moves, each by its table's own rule (`buffer::overlay`,
    // `buffer::virtual_text`, `buffer::fold`).
    buf.overlays.adjust_for_insert(at, inserted);
    buf.virtual_text.adjust_for_insert(at, inserted);
    buf.folds.adjust_for_insert(at, inserted);
    buf.markers.adjust_for_insert(at, inserted);
    undo::apply_insert(&mut buf.text, at, content);
    buf.is_modified = true;
    changed(buf, before, at, before.0 - at);
    true
}

/// Returns how many characters TEXT has, and how many lines: what a door asks
/// before it changes the text, for [`changed`].
fn size<B: BufferTrait>(text: &B) -> (usize, usize) {
    (text.len(), text.line_count())
}

/// Tells BUF that its text, which had the [`size`] BEFORE, has changed, but for
/// its first HEAD characters and its last TAIL: bumps the version, has the
/// colouring and the scan checkpoints follow the edit, and emits the buffer's
/// `buffer-changed`.
///
/// The three doors call it.
pub(crate) fn changed<B: BufferTrait>(
    buf: &mut Buffer<B>,
    before: (usize, usize),
    head: usize,
    tail: usize,
) {
    buf.version = buf.version.wrapping_add(1);
    let after = size(&buf.text);
    let edit = Edit {
        chars: Splice {
            head,
            tail,
            before: before.0,
            after: after.0,
        },
        lines: Splice {
            head: buf.text.cursor_1d_to_2d(head).0,
            tail: after.1 - 1 - buf.text.cursor_1d_to_2d(after.0 - tail).0,
            before: before.1,
            after: after.1,
        },
    };
    // The one edit for both: two caches that disagreed about where it was
    // would each describe a different text.
    buf.syntax.edited(buf.version, &edit.lines);
    buf.scan.get_mut().edited(buf.version, &edit);
    buf.changed.emit();
}

/// Which way [`replay`] goes through the history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Replay {
    Undo,
    Redo,
}

/// What [`replay`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Replayed {
    /// The buffer is read-only, and nothing changed: the caller says so.
    Refused,
    /// There was nothing to undo, or to redo.
    Nothing,
    /// A group was replayed: where point goes, and where the text changed.
    Applied(undo::Applied),
}

/// The third door: undoes or redoes the latest group of BUF's history, doing
/// for each change what the two doors do for an edit, except recording it --
/// the history writes its own inverse. Refuses a read-only buffer, and a
/// group that would change text outside the part the buffer is narrowed to,
/// as Emacs does; moves the overlays, the virtual text, the folds and the
/// markers with the text, the markers of a text that comes back to where they
/// were in it, tells what is watching the edits, ends a selection, and tells
/// the buffer with [`changed`].
pub(crate) fn replay<B: BufferTrait>(buf: &mut Buffer<B>, way: Replay) -> Replayed {
    if buf.read_only() {
        refuse(Refusal::ReadOnly);
        return Replayed::Refused;
    }
    if buf.narrowed() && !replay_accessible(buf, way) {
        refuse(Refusal::Restricted);
        return Replayed::Refused;
    }
    if !buf.editable.0.is_empty() {
        // Simulate the entire group before replay. A rejected step must
        // leave both the text and the real field coordinates untouched.
        let mut fields = buf.editable.clone();
        if !buf
            .undo
            .next_steps(way == Replay::Undo)
            .into_iter()
            .all(|step| fields.apply(step))
        {
            refuse(Refusal::Protected);
            return Replayed::Refused;
        }
        buf.editable = fields;
    }
    // Split borrow: the history writes the text, and each change it is about
    // to make moves what is anchored to it, all fields of the one buffer.
    let Buffer {
        text,
        undo,
        overlays,
        virtual_text,
        folds,
        markers,
        touched,
        ..
    } = buf;
    let before = size(text);
    // The length of the text as each step finds it, which the history does
    // not say: what is watching the edits measures from the end too.
    let mut length = before.0;
    // How much of the text no step has touched, at either end.
    let (mut head, mut tail) = (length, length);
    let mut follow = |step: undo::Step| match step {
        undo::Step::Insert { at, len } => {
            overlays.adjust_for_insert(at, len);
            virtual_text.adjust_for_insert(at, len);
            folds.adjust_for_insert(at, len);
            touched.note_unread(at, at, length);
            (head, tail) = (head.min(at), tail.min(length.saturating_sub(at)));
            length += len;
        }
        undo::Step::Delete { from, to } => {
            overlays.adjust_for_delete(from, to);
            virtual_text.adjust_for_delete(from, to);
            folds.adjust_for_delete(from, to);
            touched.note_unread(from, to, length);
            (head, tail) = (head.min(from), tail.min(length.saturating_sub(to)));
            length -= to.saturating_sub(from).min(length);
        }
    };
    let applied = match way {
        Replay::Undo => undo.undo(text, markers, &mut follow),
        Replay::Redo => undo.redo(text, markers, &mut follow),
    };
    let Some(applied) = applied else {
        return Replayed::Nothing;
    };
    buf.mark = deactivated(buf.mark);
    // Back at the text last read or written, the buffer is the file's again.
    buf.is_modified = !buf.undo.at_saved();
    changed(buf, before, head, tail);
    Replayed::Applied(applied)
}

/// Returns MARK, if there is one, no longer active.
///
/// Every edit passes here, so an edit ends a selection, as in Emacs. The
/// position stays, for `exchange-point-and-mark`.
fn deactivated(mark: Option<Mark>) -> Option<Mark> {
    mark.map(|mark| Mark {
        active: false,
        ..mark
    })
}

/// Returns whether replaying the next group of BUF's history the way WAY
/// changes only text inside the part BUF is narrowed to: each step is
/// checked against the restriction as the steps before it have moved it, as
/// the markers that bound it will be moved.
fn replay_accessible<B: BufferTrait>(buf: &Buffer<B>, way: Replay) -> bool {
    // Nothing is inserted or deleted before the start of an accessible
    // group, so only the end moves.
    let begv = buf.begv();
    let mut zv = buf.zv();
    buf.undo
        .next_steps(way == Replay::Undo)
        .into_iter()
        .all(|step| match step {
            undo::Step::Insert { at, len } => {
                let inside = (begv..=zv).contains(&at);
                zv += len;
                inside
            }
            undo::Step::Delete { from, to } => {
                let inside = begv <= from && to <= zv;
                zv = zv.saturating_sub(to.saturating_sub(from));
                inside
            }
        })
}

/// Returns what an editing primitive answers, nil, having said in the echo
/// area why a door refused when HAPPENED is false: "Buffer is read-only", or
/// that the edit reached outside the part the buffer is narrowed to.
///
/// Called once the buffer's closure has returned: the echo area is a
/// compartment of its own, never taken under a buffer's lock.
pub(crate) fn edited<B: BufferTrait>(ctx: &EditorState<B>, happened: bool) -> ELispExp<B> {
    if !happened {
        ctx.set_echo_message(last_refusal().message());
    }
    ELispExp::nil()
}

/// Returns TEXT with every CRLF and every lone CR made a LF, the only line
/// break the buffer counts; borrowed when TEXT has no CR in it.
///
/// On every system: the clipboard of Windows hands over CRLF, and a buffer
/// counts its lines on `\n` there too.
pub(crate) fn normalize_line_endings(text: &str) -> std::borrow::Cow<'_, str> {
    if text.contains('\r') {
        std::borrow::Cow::Owned(text.replace("\r\n", "\n").replace('\r', "\n"))
    } else {
        std::borrow::Cow::Borrowed(text)
    }
}

/// Inserts CONTENT at point, through [`insert_text`].
#[must_use]
pub(crate) fn insert_at_point<B: BufferTrait>(buf: &mut Buffer<B>, content: &str) -> bool {
    let at = buf.text.cursor_pos_1d();
    insert_text(buf, at, content)
}

/// Inserts CONTENT at offset AT as a paste does, and returns whether the
/// buffer accepted it: the mark is left at the start of the inserted text,
/// inactive, as in Emacs, so that `exchange-point-and-mark` goes back to
/// where the paste began and selects what it put in. A refused insertion
/// leaves the mark alone. The yanks and `insert-pasted-text` come through
/// here.
#[must_use]
pub(crate) fn insert_pasted<B: BufferTrait>(buf: &mut Buffer<B>, at: usize, content: &str) -> bool {
    let at = at.min(buf.text.len());
    if !insert_text(buf, at, content) {
        return false;
    }
    buf.mark = Some(Mark {
        active: false,
        ..Mark::new(at)
    });
    true
}

/// The name of the minor mode in which a character typed takes the place of
/// the one after point.
pub(crate) const OVERWRITE_MODE: &str = "overwrite-mode";

/// Puts CONTENT, which holds no newline, at point in place of as many
/// characters after it, up to the end of point's line, and returns whether
/// the buffer accepted it: what a key types where [`OVERWRITE_MODE`] is on.
/// What does not fit before the end of the line is inserted.
#[must_use]
fn overwrite_at_point<B: BufferTrait>(buf: &mut Buffer<B>, content: &str) -> bool {
    let at = buf.text.cursor_pos_1d();
    let (line, _) = buf.text.cursor_pos();
    let (_, line_end) = crate::primitives::movement::line_bounds(&buf.text, line);
    let over = content.chars().count().min(line_end.saturating_sub(at));
    delete_range(buf, at, at + over) && insert_text(buf, at, content)
}

pub const SELF_INSERT_DOC: &str = "(self-insert STRING &optional N): Insert the first character \
         of STRING at point, N times, 1 by default. It is what each printable key runs, with its \
         own character and the prefix argument as N: C-u 3 x inserts xxx. Where \
         `overwrite-mode' is on, each takes the place of a character after point, up to the end \
         of the line. N less than 0 is an error, as in Emacs.\n\n\
         Example:\n\
         (self-insert \"a\")\n\
         (self-insert \"-\" 40)";

primitive!(self_insert, args, _env, ctx, {
    let times = match args.get(1) {
        None => 1,
        Some(ELispExp::Number(n)) if *n < 0.0 => {
            return Err(EvalError::RuntimeMessage(format!(
                "Negative repetition argument {n}"
            )));
        }
        Some(ELispExp::Number(n)) => args::width(*n)?,
        Some(other) => {
            return Err(EvalError::WrongArgumentType {
                expected: "Number".into(),
                got: other.clone(),
            });
        }
    };
    if let Some(ELispExp::String(s)) = args.first() {
        if let Some(c) = s.chars().next() {
            // One insertion of N characters: one edit, one undo step.
            let text: String = std::iter::repeat_n(c, times).collect();
            let happened = ctx.with_current_buffer_mut(|buf| {
                if c != '\n' && buf.minor_mode_enabled(OVERWRITE_MODE) {
                    overwrite_at_point(buf, &text)
                } else {
                    insert_at_point(buf, &text)
                }
            });
            return Ok(edited(ctx, happened));
        }
        Ok(ELispExp::symbol("nil".into()))
    } else {
        Err(EvalError::WrongArgumentType {
            expected: "String".into(),
            got: args.first().cloned().unwrap_or_else(ELispExp::nil),
        })
    }
});

pub const INSERT_DOC: &str = "(insert &rest STRINGS): Insert STRINGS at point, one after another, \
         and return nil. Anything that is not a string goes in as `format' writes it with %s. The \
         whole insertion is one edit and one undo step; a read-only buffer refuses it and says \
         so.\n\n\
         Example:\n\
         (insert \"total: \" 42 \"\\n\")";

primitive!(insert, args, _env, ctx, {
    // Joined first, so that `(insert a b c)` is one edit: one undo step, and
    // one change for the highlighter to colour.
    let mut text = String::new();
    for arg in args {
        match arg {
            ELispExp::String(s) => text.push_str(s),
            other => text.push_str(&risp::lisp_display(other)),
        }
    }
    let happened = ctx.with_current_buffer_mut(|buf| insert_at_point(buf, &text));
    Ok(edited(ctx, happened))
});

pub const DELETE_REGION_DOC: &str = "(delete-region FROM TO): Delete the text between FROM and TO \
         without putting it on the kill ring, and return t if the buffer changed.\n\n\
         Example:\n\
         (delete-region (point-min) (point-max))  ; empty the buffer";

primitive!(delete_region, args, _env, ctx, {
    let (from, to) = match (args.first(), args.get(1)) {
        (Some(ELispExp::Number(from)), Some(ELispExp::Number(to))) => {
            (*from as usize, *to as usize)
        }
        _ => {
            return Err(EvalError::WrongArgumentType {
                expected: "two positions".into(),
                got: args.first().cloned().unwrap_or_else(ELispExp::nil),
            });
        }
    };
    let changed = ctx.with_current_buffer_mut(|buf| {
        let end = from.max(to).min(buf.text.len());
        let start = from.min(to).min(end);
        start < end && delete_range(buf, start, end)
    });
    Ok(ELispExp::boolean(changed))
});

pub const INSERT_PASTED_TEXT_DOC: &str = "(insert-pasted-text STRING): Insert STRING at point as \
         one paste, which is what the terminal's paste runs: one command and one undo step, \
         without `post-self-insert-hook', so nothing in it is paired. Point ends after it and the \
         mark, inactive, at its start, so that `exchange-point-and-mark' selects it. A read-only \
         buffer refuses it.\n\n\
         Example:\n\
         (insert-pasted-text \"fn main() {}\")";

primitive!(insert_pasted_text, args, _env, ctx, {
    let Some(ELispExp::String(text)) = args.first() else {
        return Err(EvalError::WrongArgumentType {
            expected: "String".into(),
            got: args.first().cloned().unwrap_or_else(ELispExp::nil),
        });
    };
    // One call, like any insertion: what makes it a paste is the caller. The
    // line endings are made plain at this door, which every paste comes
    // through; `insert` keeps a CR written on purpose.
    let text = normalize_line_endings(text);
    let happened = ctx.with_current_buffer_mut(|buf| {
        let at = buf.text.cursor_pos_1d();
        insert_pasted(buf, at, &text)
    });
    Ok(edited(ctx, happened))
});

pub const NEWLINE_DOC: &str = "(newline &optional N): Insert N newlines at point, 1 by \
         default, and nothing else: what Return runs. Run from a key, it is followed by \
         `post-self-insert-hook', as a typed character is, so that a minor mode such as \
         `electric-indent-mode' can indent the line it opens; called from Lisp, it runs no hook. \
         N less than 0 is an error.\n\n\
         Example:\n\
         (newline 2)";

primitive!(newline, args, _env, ctx, {
    let times = match args.first() {
        None => 1,
        Some(exp) if exp.is_nil() => 1,
        Some(ELispExp::Number(n)) if *n < 0.0 => {
            return Err(EvalError::RuntimeMessage(format!(
                "Negative repetition argument {n}"
            )));
        }
        Some(ELispExp::Number(n)) => args::width(*n)?,
        Some(other) => {
            return Err(EvalError::WrongArgumentType {
                expected: "Number".into(),
                got: other.clone(),
            });
        }
    };
    let text = "\n".repeat(times);
    let happened = ctx.with_current_buffer_mut(|buf| insert_at_point(buf, &text));
    Ok(edited(ctx, happened))
});

pub const INSERT_NEWLINE_DOC: &str = "(insert-newline): Insert a newline at point, without \
         indenting the new line: unlike `newline', it is never followed by \
         `post-self-insert-hook', whatever minor modes are on.\n\n\
         Example:\n\
         (define-key nil \"<ret>\" 'insert-newline)";

primitive!(insert_newline, _args, _env, ctx, {
    let happened = ctx.with_current_buffer_mut(|buf| insert_at_point(buf, "\n"));
    Ok(edited(ctx, happened))
});

pub const DELETE_BACKWARD_CHAR_DOC: &str = "(delete-backward-char &optional N): Delete the N \
         characters before point, 1 by default, across line ends, without putting them on the \
         kill ring; with N negative, the characters after point.";

primitive!(delete_backward_char, args, _env, ctx, {
    let count = movement_count(args)?;
    let happened = ctx.with_current_buffer_mut(|buf| delete_chars(buf, count.saturating_neg()));
    Ok(edited(ctx, happened))
});

pub const DELETE_CHAR_DOC: &str = "(delete-char &optional N): Delete the N characters after \
         point, 1 by default, across line ends, without putting them on the kill ring; with N \
         negative, the characters before point.";

primitive!(delete_char, args, _env, ctx, {
    let count = movement_count(args)?;
    let happened = ctx.with_current_buffer_mut(|buf| delete_chars(buf, count));
    Ok(edited(ctx, happened))
});

/// Deletes the COUNT characters after point in BUF, or before it when COUNT
/// is negative, through [`delete_range`].
fn delete_chars<B: BufferTrait>(buf: &mut Buffer<B>, count: isize) -> bool {
    let point = buf.text.cursor_pos_1d();
    // Saturating: a count past either end of the buffer means to that end,
    // and an arithmetic that wrapped would delete the wrong way.
    let reach = count.unsigned_abs();
    if count < 0 {
        delete_range(buf, point.saturating_sub(reach), point)
    } else {
        delete_range(buf, point, point.saturating_add(reach))
    }
}

pub const TRACK_CHANGES_BEGIN_DOC: &str = "(track-changes-begin &optional KEY SIGNAL): Start \
         watching what the edits to the current buffer reach, from now, under KEY, a symbol, \
         forgetting what KEY watched before. Each KEY watches on its own; nil is the watcher \
         that gives none. Watching keeps the text of the stretch edited, not a copy of the \
         buffer: see `track-changes-end'. SIGNAL, a function, is called with the buffer and \
         KEY once the buffer has changed, between two commands or after the one that changed \
         it, edited by a command, a file read again or a process: once, until \
         `track-changes-begin' is called again.\n\n\
         Example:\n\
         (track-changes-begin 'my-log)\n\
         (track-changes-begin 'my-log (lambda (buffer key) (message \"%s changed\" buffer)))";

primitive!(track_changes_begin, args, _env, ctx, {
    if args.len() > 2 {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 2,
            got: args.len(),
        });
    }
    let key = watch_key(&args[..args.len().min(1)])?;
    let signal = args.get(1).filter(|signal| signal.is_truthy()).cloned();
    if let Some(signal) = &signal
        && !super::workers::is_callable(signal)
    {
        return Err(EvalError::WrongArgumentType {
            expected: "a function to call".into(),
            got: signal.clone(),
        });
    }
    let (name, version) = ctx.with_current_buffer_mut(|buf| {
        buf.touched.begin(key.clone(), buf.text.len());
        (buf.name.clone(), buf.version)
    });
    ctx.watch_for_change(&name, key, signal, version);
    Ok(ELispExp::nil())
});

pub const TRACK_CHANGES_END_DOC: &str = "(track-changes-end &optional KEY): Stop watching the \
         current buffer under KEY, and return what the edits since `track-changes-begin' with \
         KEY changed, as (START REMOVED INSERTED REMOVED-TEXT): from START, the REMOVED \
         characters REMOVED-TEXT became the string INSERTED. REMOVED-TEXT is nil when it is no \
         longer known. Return nil when nothing was edited, or nothing was watched under KEY. \
         Undo and redo count as edits.\n\n\
         Example:\n\
         (track-changes-begin)\n\
         (insert \"abc\")\n\
         (track-changes-end)   ; (0 0 \"abc\" \"\") in an empty buffer";

primitive!(track_changes_end, args, _env, ctx, {
    let key = watch_key(args)?;
    let name = ctx.get_current_buffer_name();
    ctx.watch_for_change(&name, key.clone(), None, 0);
    let change =
        ctx.with_current_buffer_mut(|buf| buf.touched.end(key.as_deref())?.change(&buf.text));
    Ok(match change {
        None => ELispExp::nil(),
        Some(change) => ELispExp::proper_list(vec![
            ELispExp::Number(change.start as f64),
            ELispExp::Number(change.removed as f64),
            ELispExp::string(change.inserted),
            change
                .removed_text
                .map_or_else(ELispExp::nil, ELispExp::string),
        ]),
    })
});

/// Returns the KEY a watcher of the edits gives, `None` for nil or none.
fn watch_key<B: BufferTrait>(
    args: &[ELispExp<B>],
) -> Result<Option<String>, EvalError<EditorState<B>>> {
    if args.len() > 1 {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 1,
            got: args.len(),
        });
    }
    args::optional_name(args.first(), "Symbol naming a watcher")
}

/// Registers the primitives that insert and delete characters.
///
/// Called by [`super::install_primitives`].
pub(super) fn install<B: BufferTrait>(into: &Registry<B>) {
    into.function("delete-region", delete_region, DELETE_REGION_DOC);
    // Functions, not commands: no argument spec collects arbitrary text, and
    // a printable key is bound to a form that carries its own character,
    // `(self-insert "x")`.
    into.function("self-insert", self_insert, SELF_INSERT_DOC);
    into.function("insert", insert, INSERT_DOC);
    into.command(
        "insert-pasted-text",
        insert_pasted_text,
        &[],
        INSERT_PASTED_TEXT_DOC,
    );
    into.command("newline", newline, &["p"], NEWLINE_DOC);
    into.command("insert-newline", insert_newline, &[], INSERT_NEWLINE_DOC);
    into.command(
        "delete-backward-char",
        delete_backward_char,
        &["p"],
        DELETE_BACKWARD_CHAR_DOC,
    );
    into.command("delete-char", delete_char, &["p"], DELETE_CHAR_DOC);
    into.function(
        "track-changes-begin",
        track_changes_begin,
        TRACK_CHANGES_BEGIN_DOC,
    );
    into.function(
        "track-changes-end",
        track_changes_end,
        TRACK_CHANGES_END_DOC,
    );
}
