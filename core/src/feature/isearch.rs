//! Incremental search: `isearch-mode`, the mode of the prompt `C-s` opens,
//! whose `post-command-hook` searches again after every command, and the
//! mechanics its primitives share, where point lands and how a scan is set
//! up. It searches the buffer the session names, never the current one,
//! which is the prompt.
//!
//! Design: `doc/architettura-editor.typ, <ricerca-incrementale>`.
use crate::{
    BufferTrait, ELispExp, EditorState,
    buffer::{Buffer, Mark},
    feature::minibuffer::PROMPT_BUFFER,
    input::{KeyCode, KeyEvent, KeyModifiers},
    modes::MajorMode,
    text::isearch::{Direction, Isearch},
    text::search::{Match, Pattern},
};
use risp::Env;
use std::sync::Arc;

/// The Lisp variable that decides whether searching ignores case: Emacs' own
/// name, and Emacs' own default, on.
pub(crate) const CASE_FOLD: &str = "case-fold-search";

/// The Lisp variable that turns counting the matches of a search off: Emacs'
/// own name, on here unless it is set to nil.
pub(crate) const ISEARCH_LAZY_COUNT: &str = "isearch-lazy-count";

/// The name the thread counting a search's matches is known by: one at a
/// time, since starting one under the name stops the one before.
pub(crate) const COUNT_WORK: &str = "isearch-count";

/// How many characters a buffer may have for its matches to be counted at
/// once, in the command that typed the pattern: a megabyte of text takes a
/// few milliseconds, and the count is in the report the key draws.
pub(crate) const COUNT_AT_ONCE: usize = 1_000_000;

/// Returns whether a search counts its matches, as Lisp has it now; unbound
/// counts as on.
pub(crate) fn lazy_count<B: BufferTrait>(env: &Arc<Env<EditorState<B>>>) -> bool {
    env.flag(ISEARCH_LAZY_COUNT, true)
}

/// Returns whether searches ignore case, as Lisp has it now; unbound counts as
/// on. The one reading of `case-fold-search` for incremental search, replace,
/// occur, grep and `scan-buffer`.
pub(crate) fn case_fold<B: BufferTrait>(env: &Arc<Env<EditorState<B>>>) -> bool {
    env.flag(CASE_FOLD, true)
}

/// Returns whether a search for TYPED ignores case: as `case-fold-search`
/// says, unless TYPED has a capital letter in it, which asks for that case
/// exactly, as Emacs' `search-upper-case` does.
pub(crate) fn search_folds<B: BufferTrait>(
    env: &Arc<Env<EditorState<B>>>,
    typed: &str,
    regexp: bool,
) -> bool {
    case_fold(env) && !has_capital(typed, regexp)
}

/// Returns whether TYPED has a capital letter in it. In a regexp a letter
/// after a backslash is an escape, `\W` or `\S`, and not text, and does not
/// count; a backslash after one does not escape the letter after it.
fn has_capital(typed: &str, regexp: bool) -> bool {
    let mut escaped = false;
    for c in typed.chars() {
        if regexp && c == '\\' {
            escaped = !escaped;
            continue;
        }
        if !escaped && c.is_uppercase() {
            return true;
        }
        escaped = false;
    }
    false
}

/// The Lisp variables that keep the pattern of the last search not
/// abandoned, one for text and one for regexps, as Emacs keeps a ring of
/// each: what `C-s` or `C-r` with nothing typed goes on with.
const LAST_STRING: &str = "isearch--last-string";
const LAST_REGEXP: &str = "isearch--last-regexp";

/// Returns the pattern of the last search of the kind REGEXP says, if one
/// has ended since the editor started.
pub(crate) fn last_pattern<B: BufferTrait>(
    env: &Arc<Env<EditorState<B>>>,
    regexp: bool,
) -> Option<String> {
    match env.get_variable(if regexp { LAST_REGEXP } else { LAST_STRING }) {
        Some(ELispExp::String(text)) if !text.is_empty() => Some(text.to_string()),
        _ => None,
    }
}

/// Keeps TYPED as the pattern of the last search of the kind REGEXP says.
pub(crate) fn remember_pattern<B: BufferTrait>(
    env: &Arc<Env<EditorState<B>>>,
    regexp: bool,
    typed: &str,
) {
    let name = if regexp { LAST_REGEXP } else { LAST_STRING };
    env.set_root_variable(name.into(), ELispExp::string(typed.to_string()));
}

/// Returns what has been typed into the prompt so far, or an empty string
/// when no prompt is open, which a search finds nothing for.
pub(crate) fn pattern_text<B: BufferTrait>(ctx: &EditorState<B>) -> String {
    ctx.with_buffer(PROMPT_BUFFER, |buf| buf.text.to_string())
        .unwrap_or_default()
}

/// Puts BUF's point at POINT, within its text, and its mark at MARK.
pub(crate) fn place<B: BufferTrait>(buf: &mut Buffer<B>, point: usize, mark: Option<usize>) {
    buf.mark = mark.map(Mark::new);
    let target = point.min(buf.text.len());
    let (line, col) = buf.text.cursor_1d_to_2d(target);
    buf.text.cursor_move(line, col);
}

/// Shows FOUND in the searched buffer as the region: point at the far end in
/// the session's direction, where the reader is looking and where a confirmed
/// search leaves it, and the mark at the near end.
pub(crate) fn show<B: BufferTrait>(ctx: &EditorState<B>, session: &Isearch, found: &Match) {
    let (point, mark) = match session.direction {
        Direction::Forward => (found.end, found.start),
        Direction::Backward => (found.start, found.end),
    };
    ctx.with_buffer_mut(&session.buffer, |buf| place(buf, point, Some(mark)));
}

/// Opens the closed folds of the searched buffer that hide the session's
/// match, and closes again those it opened for an earlier match that are
/// not around this one, as Emacs opens invisible text for as long as the
/// search is in it: a search finds what is folded, and shows it. With no
/// match, as when the search goes back to where it started, closes them all.
pub(crate) fn reveal<B: BufferTrait>(ctx: &EditorState<B>, session: &mut Isearch) {
    let found = session.found.as_ref().map(|found| (found.start, found.end));
    let opened = std::mem::take(&mut session.opened_folds);
    if found.is_none() && opened.is_empty() {
        return;
    }
    session.opened_folds = ctx
        .with_buffer_mut(&session.buffer, |buf| {
            let lines = found.map(|(start, end)| {
                let len = buf.text.len();
                (
                    buf.text.cursor_1d_to_2d(start.min(len)).0,
                    buf.text.cursor_1d_to_2d(end.min(len)).0,
                )
            });
            let mut kept = Vec::new();
            // Opened first and closed after, so that what is closed is never
            // around the match, and point, at one end of it, stays in sight.
            if let Some((first, last)) = lines {
                for line in first..=last {
                    for id in buf.folds_hiding(line) {
                        buf.folds.set_closed(id, false);
                        kept.push(id);
                    }
                }
            }
            for id in opened {
                let around = lines.is_some_and(|(first, last)| {
                    (first..=last).any(|line| buf.fold_spans_line(id, line))
                });
                if around {
                    kept.push(id);
                } else {
                    buf.folds.set_closed(id, true);
                }
            }
            kept
        })
        .unwrap_or_default();
}

/// Returns the next match of PATTERN in the searched buffer, from the
/// session's position in its direction, or `None` when there is none or the
/// buffer is gone. Only the part of a narrowed buffer is searched: a match
/// outside it is one point could not go to.
pub(crate) fn scan<B: BufferTrait>(
    ctx: &EditorState<B>,
    session: &Isearch,
    pattern: &Pattern,
) -> Option<Match> {
    ctx.with_buffer(&session.buffer, |buf| {
        let (begv, zv) = (buf.begv(), buf.zv());
        match session.direction {
            Direction::Forward => pattern.search_forward(&buf.text, session.from.max(begv), zv),
            Direction::Backward => pattern.search_backward(&buf.text, session.from.min(zv), begv),
        }
    })?
}

/// Returns the ends of the part of the searched buffer a search may go
/// round: the whole of it unless it is narrowed.
pub(crate) fn searched_bounds<B: BufferTrait>(
    ctx: &EditorState<B>,
    session: &Isearch,
) -> (usize, usize) {
    ctx.with_buffer(&session.buffer, |buf| (buf.begv(), buf.zv()))
        .unwrap_or_default()
}

// ---------------------------------------------------------------------------
// The mode
// ---------------------------------------------------------------------------

/// Installs `isearch-mode`, the keymap and hooks a search prompt runs under,
/// and makes `case-fold-search` and `isearch-lazy-count` t when they have no
/// value. The primitives its
/// keys name are in `primitives/isearch.rs`.
pub fn install_isearch<B: BufferTrait>(
    editor_state: &EditorState<B>,
    env: Arc<Env<EditorState<B>>>,
) {
    let ctrl = |c: char| KeyEvent {
        code: KeyCode::Char(c),
        modifiers: KeyModifiers {
            ctrl: true,
            ..Default::default()
        },
    };

    let mut isearch_mode = MajorMode::new("isearch-mode");
    // Return and Escape are the minibuffer's own commands: they close the
    // prompt, and then call the callbacks the search gave it.
    isearch_mode.keymaps.insert_key(
        KeyEvent::new(KeyCode::Enter),
        ELispExp::symbol("minibuffer-confirm".into()),
    );
    isearch_mode.keymaps.insert_key(
        KeyEvent::new(KeyCode::Esc),
        ELispExp::symbol("minibuffer-cancel".into()),
    );
    // `C-g` is `keyboard-quit` in the global map, which knows nothing of
    // prompts; in a search it means what Escape means.
    isearch_mode
        .keymaps
        .insert_key(ctrl('g'), ELispExp::symbol("minibuffer-cancel".into()));
    // Shortening the pattern is part of typing one, as in `minibuffer-mode`;
    // deleting is a command, so the hook searches again after it.
    isearch_mode.keymaps.insert_key(
        KeyEvent::new(KeyCode::Backspace),
        ELispExp::symbol("delete-backward-char".into()),
    );
    isearch_mode
        .keymaps
        .insert_key(ctrl('s'), ELispExp::symbol("isearch-repeat-forward".into()));
    isearch_mode.keymaps.insert_key(
        ctrl('r'),
        ELispExp::symbol("isearch-repeat-backward".into()),
    );
    // Yanking puts the last kill into the pattern, as in Emacs. Bound here
    // because a key the search does not bind ends it, and then runs in the
    // buffer searched: see `ends_isearch`.
    isearch_mode
        .keymaps
        .insert_key(ctrl('y'), ELispExp::symbol("yank".into()));
    isearch_mode.keymaps.insert_key(
        KeyEvent {
            code: KeyCode::Char('y'),
            modifiers: KeyModifiers {
                alt: true,
                ..Default::default()
            },
        },
        ELispExp::symbol("yank-pop".into()),
    );
    // Every character typed into the prompt runs `self-insert`, and this runs
    // after it.
    isearch_mode.hooks.insert(
        "post-command-hook".into(),
        vec![ELispExp::symbol("isearch-update".into())],
    );
    // The cleanup of every prompt, as in `minibuffer-mode`: the buffer before
    // it current again, and the callbacks cleared.
    isearch_mode.hooks.insert(
        "after-close-hook".into(),
        vec![ELispExp::symbol("minibuffer-cleanup".into())],
    );
    // And minibuffer-exit-hook before, as any prompt `minibuffer-read' opened.
    isearch_mode.hooks.insert(
        "before-close-hook".into(),
        vec![ELispExp::symbol("minibuffer--exit".into())],
    );

    editor_state.set_mode("isearch-mode", isearch_mode);
    // Set here rather than in a `.lisp` file, so that the default holds with
    // no configuration loaded and `C-h v` finds the variable bound.
    for flag in [CASE_FOLD, ISEARCH_LAZY_COUNT] {
        if env.get_variable(flag).is_none() {
            env.set_variable(flag.into(), ELispExp::t());
        }
    }
}
