//! The minibuffer from Lisp: opening a prompt, which takes what to do with
//! the answer as a callback, answering it, cancelling it, completing in it,
//! and walking its history. What the prompt holds and which history it files
//! under are [`crate::feature::minibuffer`], with `minibuffer-mode`.
//!
//! Design: `doc/architettura-editor.typ, <minibuffer>`.
use super::*;
use crate::buffer::BufferRole;
use crate::editor::{
    COMPLETION_INVALIDATED_FUNCTION, COMPLETION_READ_FUNCTION, DEFAULT_MINIBUFFER_LINES,
    MINIBUFFER_LINES, MINIBUFFER_READ_FUNCTION,
};
use crate::feature::minibuffer::{
    self, MINIBUFFER_COMPLETION_START, MINIBUFFER_DEFAULT, MINIBUFFER_REQUIRE_MATCH,
    PREVIOUS_BUFFER, READER_TAKES_ROLE,
};
use crate::managers::Recalled;
use risp::call_callable;
use std::sync::Arc;

const MINIBUFFER_CLEANUP_DOC: &str = "(minibuffer-cleanup): Put the prompt's state back to no \
         prompt open, and make the buffer that was current before the prompt current again. Run \
         when the prompt's buffer closes, however it closed; not called directly.";

primitive!(minibuffer_cleanup_primitive, _args, env, ctx, {
    minibuffer::reset_prompt_state(&env, ctx);
    Ok(ELispExp::nil())
});

const MINIBUFFER_CONFIRM_DOC: &str = "(minibuffer-confirm): Close the prompt, remember what was \
         typed in its history, and call its ON-CONFIRM with the text: its DEFAULT when nothing \
         was typed. A prompt that REQUIRE-MATCHes stays open for a text that is none of its \
         candidates, saying [No match], or [Incomplete] when several begin with it; the one \
         candidate it begins is put in its place. Return in a prompt.";

/// Returns what the open prompt answers for TYPED: TYPED itself, or the
/// prompt's DEFAULT when nothing was typed. A prompt that REQUIRE-MATCHes, and
/// has an ON-CHANGE to ask, answers a candidate only: TYPED when it is one,
/// the one candidate it begins, put in the prompt, when there is just one,
/// and `None` otherwise, saying why in the echo area, for the prompt to stay
/// open.
fn confirmed_answer<B: BufferTrait>(
    env: &Arc<Env<EditorState<B>>>,
    ctx: &EditorState<B>,
    typed: String,
) -> Result<Option<String>, EvalError<EditorState<B>>> {
    if typed.is_empty()
        && let Some(ELispExp::String(default)) = env.get_variable(MINIBUFFER_DEFAULT)
    {
        return Ok(Some(default.to_string()));
    }
    let truthy = |name: &str| {
        env.get_variable(name)
            .is_some_and(|value| value.is_truthy())
    };
    if !truthy(MINIBUFFER_REQUIRE_MATCH) || !truthy("*minibuffer-on-change*") {
        return Ok(Some(typed));
    }
    let candidates = ask_candidates(env, ctx, &typed)?;
    // A candidate is what follows where the candidates replace from, as at Tab.
    let start = completion_start(env);
    let kept: String = typed.chars().take(start).collect();
    let shown: String = typed.chars().skip(start).collect();
    let values: Vec<String> = candidates
        .iter()
        .filter_map(|c| candidate_value(&c))
        .collect();
    if values.contains(&shown) {
        return Ok(Some(typed));
    }
    let begun: Vec<&String> = values.iter().filter(|v| v.starts_with(&shown)).collect();
    match begun.as_slice() {
        [only] => {
            minibuffer::replace_minibuffer_from(ctx, start, only);
            Ok(Some(format!("{kept}{only}")))
        }
        [] => {
            ctx.set_echo_message("[No match]");
            Ok(None)
        }
        _ => {
            ctx.set_echo_message("[Incomplete]");
            Ok(None)
        }
    }
}

primitive!(minibuffer_confirm, args, env, ctx, {
    // What a password prompt's buffer holds is not its answer, and its answer
    // is remembered in no history.
    if crate::feature::password::is_password_prompt(ctx) {
        return super::password::read_passwd_confirm(args, env, ctx);
    }
    let typed = ctx.with_current_buffer(|buf| buf.text.to_string());
    // What is remembered is the answer, the default included, as in Emacs.
    let Some(input) = confirmed_answer(&env, ctx, typed)? else {
        return Ok(ELispExp::nil());
    };
    let on_confirm = env.get_variable("*minibuffer-on-confirm*");

    // Remembered before the prompt closes, because closing it runs
    // `minibuffer-cleanup`, which is where the key is forgotten.
    let key = minibuffer::history_key(&env);
    let limit = minibuffer::history_length(&env);
    if !key.is_empty() {
        ctx.history_mut(|history| history.remember(&key, &input, limit));
    }

    ctx.close_buffer_unasked(minibuffer::PROMPT_BUFFER, &env);

    if let Some(on_confirm) = on_confirm {
        if on_confirm.is_truthy() {
            call_callable(&on_confirm, &[ELispExp::string(input)], env.clone(), ctx)?;
        }
    }
    Ok(ELispExp::nil())
});

const MINIBUFFER_CANCEL_DOC: &str = "(minibuffer-cancel): Close the prompt and call its \
         ON-CANCEL, when it has one, with no arguments. Escape in a prompt.";

primitive!(minibuffer_cancel, _args, env, ctx, {
    let on_cancel = env.get_variable("*minibuffer-on-cancel*");

    ctx.close_buffer_unasked(minibuffer::PROMPT_BUFFER, &env);

    if let Some(on_cancel) = on_cancel {
        if on_cancel.is_truthy() {
            call_callable(&on_cancel, &[], env.clone(), ctx)?;
        }
    }
    Ok(ELispExp::nil())
});

const MINIBUFFER_COMPLETE_DOC: &str = "(minibuffer-complete): Complete what is typed in the \
         prompt. Its ON-CHANGE is asked for the candidates, once for each different text, as \
         `minibuffer-candidates' asks. When `*completion-read-function*' names a function, that \
         function is given them all; otherwise the first is put in the prompt, and each Tab after \
         it the next. Tab in a prompt.";

const MINIBUFFER_CHOOSE_COMPLETION_DOC: &str = "(minibuffer-choose-completion VALUE): Put VALUE \
         in the prompt in place of what the candidates offered last replace, from \
         `*minibuffer-completion-start*' to the end, the whole answer unless ON-CHANGE said \
         otherwise, and return VALUE; nil, putting it nowhere, when no prompt is open. The \
         function `*completion-read-function*' is given to call with the candidate chosen at a \
         prompt.";

primitive!(minibuffer_choose_completion, args, env, ctx, {
    let Some(ELispExp::String(value)) = args.first() else {
        return Err(EvalError::WrongArgumentType {
            expected: "String".into(),
            got: args.first().cloned().unwrap_or_else(ELispExp::nil),
        });
    };
    Ok(
        if minibuffer::replace_minibuffer_from(ctx, completion_start(&env), value) {
            args[0].clone()
        } else {
            ELispExp::nil()
        },
    )
});

const MINIBUFFER_CANDIDATES_DOC: &str = "(minibuffer-candidates &optional TEXT): Ask the open \
         prompt's ON-CHANGE for the candidates for TEXT, what is typed in the prompt by default, \
         and return them, a list of strings or of (VALUE . DESCRIPTION) pairs; nil with no \
         ON-CHANGE. ON-CHANGE answers the list, whose candidates replace the whole answer, or \
         (START CANDIDATES), whose candidates replace the answer from character START on: \
         (2 (\"main.rs\")) for \"e ma\" completes it to \"e main.rs\". Where the candidates go is \
         kept in `*minibuffer-completion-start*', 0 for the whole answer, for \
         `minibuffer-choose-completion'. What `minibuffer-complete' asks at Tab, and a presenter \
         as what is typed changes.";

primitive!(minibuffer_candidates, args, env, ctx, {
    let text = match args.first() {
        None => minibuffer::minibuffer_text(ctx).unwrap_or_default(),
        Some(exp) if exp.is_nil() => minibuffer::minibuffer_text(ctx).unwrap_or_default(),
        Some(ELispExp::String(text)) => text.to_string(),
        Some(other) => {
            return Err(EvalError::WrongArgumentType {
                expected: "String or nil".into(),
                got: other.clone(),
            });
        }
    };
    ask_candidates(&env, ctx, &text)
});

/// The input the candidate list in `*minibuffer-completions*` was computed
/// for. See [`minibuffer::MINIBUFFER_COMPLETIONS_FOR`].
const ASKED_ABOUT: &str = minibuffer::MINIBUFFER_COMPLETIONS_FOR;

/// Where the candidates offered last replace from in the prompt's text, as
/// `*minibuffer-completion-start*` says: 0, the whole answer, unless it holds
/// a number above it.
fn completion_start<B: BufferTrait>(env: &Arc<Env<EditorState<B>>>) -> usize {
    match env.get_variable(MINIBUFFER_COMPLETION_START) {
        Some(ELispExp::Number(n)) if n.is_finite() && n > 0.0 => n as usize,
        _ => 0,
    }
}

/// Splits what ON-CHANGE answered for TEXT into where its candidates replace
/// from and the candidates: `(START CANDIDATES)`, with START a number, or the
/// list alone, which replaces the whole of TEXT. A candidate is a string or a
/// pair, never a number, so the first item tells the two apart. START is cut
/// to TEXT, in characters, as the prompt counts them.
fn split_answer<B: BufferTrait>(answer: ELispExp<B>, text: &str) -> (usize, ELispExp<B>) {
    let mut items = answer.iter();
    if let Some(ELispExp::Number(n)) = items.next() {
        let start = if n.is_finite() && n > 0.0 {
            (n as usize).min(text.chars().count())
        } else {
            0
        };
        return (start, items.next().unwrap_or_else(ELispExp::nil));
    }
    (0, answer)
}

/// Asks the open prompt's ON-CHANGE for the candidates for TEXT, and keeps the
/// answer: the list in `*minibuffer-completions*`, TEXT as what it was asked
/// for, and where it replaces from. The three are set together, here only, so
/// that a list kept for a second Tab is never read with another one's start.
pub(crate) fn ask_candidates<B: BufferTrait>(
    env: &Arc<Env<EditorState<B>>>,
    ctx: &EditorState<B>,
    text: &str,
) -> Result<ELispExp<B>, EvalError<EditorState<B>>> {
    let answer = match env.get_variable("*minibuffer-on-change*") {
        Some(on_change) if on_change.is_truthy() => call_callable(
            &on_change,
            &[ELispExp::string(text.to_string())],
            env.clone(),
            ctx,
        )?,
        _ => ELispExp::nil(),
    };
    let (start, candidates) = split_answer(answer, text);
    minibuffer::setq(env, "*minibuffer-completions*", candidates.clone());
    minibuffer::setq(env, ASKED_ABOUT, ELispExp::string(text.to_string()));
    minibuffer::setq(
        env,
        MINIBUFFER_COMPLETION_START,
        ELispExp::number(start as f64),
    );
    Ok(candidates)
}

/// The text a candidate puts in the prompt: a string itself, or the VALUE of
/// a `(VALUE . DESCRIPTION)` pair; `None` for anything else.
fn candidate_value<B: BufferTrait>(item: &ELispExp<B>) -> Option<String> {
    match item {
        ELispExp::String(value) => Some(value.to_string()),
        other => match other.iter().next() {
            Some(ELispExp::String(value)) => Some(value.to_string()),
            _ => None,
        },
    }
}

primitive!(minibuffer_complete, _args, env, ctx, {
    let current = ctx.with_current_buffer(|buf| buf.text.to_string());

    // A presenter takes the whole job: it is handed the candidates and the way
    // to report a choice, and nothing below runs. Asked for *before* the
    // cycling state is consulted, because a presenter has no use for an index
    // into a list it is about to show all of.
    if let Some(present) = env.get_variable(COMPLETION_READ_FUNCTION)
        && present.is_truthy()
    {
        // Asked again only when the input has changed: a second Tab cannot
        // change the answer, and a candidate function may be costly, as the
        // manual's is, which lists every page installed.
        let asked_about = match env.get_variable(ASKED_ABOUT) {
            Some(ELispExp::String(text)) => Some(text.to_string()),
            _ => None,
        };
        let known = env
            .get_variable("*minibuffer-completions*")
            .filter(|_| asked_about.as_deref() == Some(current.as_str()));
        let candidates = match known {
            Some(known) => known,
            None => ask_candidates(&env, ctx, &current)?,
        };
        call_callable(
            &present,
            &[
                candidates,
                ELispExp::symbol("minibuffer-choose-completion".into()),
            ],
            env.clone(),
            ctx,
        )?;
        return Ok(ELispExp::nil());
    }

    // While the prompt shows one of the candidates offered last, Tab puts in
    // the next, round the end; at the first Tab, or after typing, ON-CHANGE
    // is asked for new ones. What a candidate shows is what follows where the
    // candidates replace from, the whole answer unless ON-CHANGE said not.
    let items: Vec<ELispExp<B>> = env
        .get_variable("*minibuffer-completions*")
        .map(|list| list.iter().collect())
        .unwrap_or_default();
    let index = match env.get_variable("*minibuffer-completion-index*") {
        Some(ELispExp::Number(n)) => n as usize,
        _ => 0,
    };
    let start = completion_start(&env);
    let shown: String = current.chars().skip(start).collect();
    let still_cycling = !items.is_empty()
        && items.get(index).and_then(candidate_value).as_deref() == Some(shown.as_str());

    if still_cycling {
        let next_index = (index + 1) % items.len();
        minibuffer::setq(
            &env,
            "*minibuffer-completion-index*",
            ELispExp::number(next_index as f64),
        );
        if let Some(value) = items.get(next_index).and_then(candidate_value) {
            minibuffer::replace_minibuffer_from(ctx, start, &value);
        }
    } else if let Some(on_change) = env.get_variable("*minibuffer-on-change*")
        && on_change.is_truthy()
    {
        let candidates = ask_candidates(&env, ctx, &current)?;
        minibuffer::setq(&env, "*minibuffer-completion-index*", ELispExp::number(0.0));
        if let Some(first) = candidates.iter().next().as_ref().and_then(candidate_value) {
            minibuffer::replace_minibuffer_from(ctx, completion_start(&env), &first);
        }
    }

    Ok(ELispExp::nil())
});

const HISTORY_PREVIOUS_DOC: &str = "(history-previous): Put in the prompt the answer given at it \
         before the one it shows, keeping what was half typed for `history-next' to bring back. \
         Return t, or nil at the oldest. C-p, M-p and the up arrow in a prompt; while a \
         completion strip is showing, C-p and the up arrow move in the strip instead.";

const HISTORY_NEXT_DOC: &str = "(history-next): Put in the prompt the answer given at it after \
         the one it shows, and past the newest what was being typed. Return t, or nil when the \
         history is not being walked. C-n, M-n and the down arrow in a prompt.";

/// Takes one step through the prompt's history, back or on, and puts what it
/// finds in the prompt: t, or nil when there is no step to take.
fn step_history<B: BufferTrait>(
    ctx: &EditorState<B>,
    env: &Arc<Env<EditorState<B>>>,
    backwards: bool,
) -> ELispExp<B> {
    let key = minibuffer::history_key(env);
    if key.is_empty() {
        return ELispExp::nil();
    }
    // Read before the walk is asked, because the walk needs it: the first step
    // back stashes what is in the prompt now, and by the time the answer comes
    // back it will have been overwritten.
    let current = ctx.with_current_buffer(|buf| buf.text.to_string());
    let recalled: Recalled = ctx.history_mut(|history| {
        if backwards {
            history.previous(&key, &current)
        } else {
            history.next(&key)
        }
    });
    match recalled {
        Some(text) => {
            minibuffer::set_minibuffer_content(ctx, &text);
            ELispExp::t()
        }
        // Left exactly as it is. Rewriting the prompt with a copy of itself
        // would look the same as a step, and "you are at the end" is the one
        // thing the key has to be able to say.
        None => ELispExp::nil(),
    }
}

primitive!(history_previous, _args, env, ctx, {
    Ok(step_history(ctx, &env, true))
});

primitive!(history_next, _args, env, ctx, {
    Ok(step_history(ctx, &env, false))
});

const MINIBUFFER_HISTORY_DOC: &str = "(minibuffer-history KEY): Return what has been typed at the \
         prompt whose history is KEY, newest first, as a list of strings. A prompt's history is \
         its PROMPT, unless `minibuffer-read' was given another KEY.\n\n\
         Example:\n\
         (minibuffer-history \"M-x\")";

primitive!(minibuffer_history, args, _env, ctx, {
    let Some(ELispExp::String(key) | ELispExp::Symbol(key)) = args.first() else {
        return Err(EvalError::WrongArgumentType {
            expected: "String or Symbol".into(),
            got: args.first().cloned().unwrap_or_else(ELispExp::nil),
        });
    };
    Ok(ELispExp::proper_list(
        ctx.history(|history| history.entries(key))
            .into_iter()
            .map(ELispExp::string)
            .collect(),
    ))
});

const CLEAR_MINIBUFFER_HISTORY_DOC: &str = "(clear-minibuffer-history KEY): Forget what has been \
         typed at the prompt whose history is KEY. Return t when there was something to forget.";

primitive!(clear_minibuffer_history, args, _env, ctx, {
    let Some(ELispExp::String(key) | ELispExp::Symbol(key)) = args.first() else {
        return Err(EvalError::WrongArgumentType {
            expected: "String or Symbol".into(),
            got: args.first().cloned().unwrap_or_else(ELispExp::nil),
        });
    };
    Ok(ELispExp::boolean(
        ctx.history_mut(|history| history.forget(key)),
    ))
});

const DEFAULT_MINIBUFFER_PROMPT_DOC: &str = "(default-minibuffer-prompt PROMPT ON-CONFIRM \
         ON-CHANGE ON-CANCEL &optional MODE KEY ROLE): The prompt `minibuffer-read' opens unless \
         `*minibuffer-read-function*' names another: as in Emacs, a window across the bottom \
         of the frame, above the echo area, `minibuffer-lines' rows high, with PROMPT in front \
         of the answer; the windows above give it the rows, and have them back when it closes. \
         The arguments are those of `minibuffer-read', in their places; ROLE, the role of the \
         prompt's buffer, is prompt when nil, and must be prompt or derive from it. DEFAULT, \
         REQUIRE-MATCH and INITIAL are not among them: `minibuffer-read' gives them to the \
         prompt a reader has opened, whichever reader it is. Not called directly.";

primitive!(default_minibuffer_prompt, args, env, ctx, {
    if !(4..=7).contains(&args.len()) {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 4,
            got: args.len(),
        });
    }
    // The mode the prompt's buffer opens in. Defaults to `minibuffer-mode`,
    // which is what gives it Return, Escape and Tab; a caller that wants the
    // prompt to behave differently -- incremental search, whose keys mean
    // something else entirely -- names its own mode instead of reimplementing
    // the prompt. Nil is no mode, as for every optional name: the way to give
    // KEY and not MODE, and not the mode `nil`, which has none of those keys.
    let mode = args::optional_name(args.get(4), "Symbol or String naming a mode, or nil")?
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "minibuffer-mode".to_string());
    // Read before anything is set, so that a wrong one changes nothing.
    let key = args::optional_name(args.get(5), "Symbol or String naming a history, or nil")?
        .filter(|key| !key.is_empty());
    let role = prompt_role("default-minibuffer-prompt", args.get(6), ctx)?;

    // One prompt at a time, as in Emacs without recursive minibuffers: a
    // second would share the first's buffer and its callbacks, and take the
    // first's answer with it. Refused before anything below is set, since
    // all of it belongs to the prompt that is open.
    if ctx.minibuffer_is_open() {
        return Err(EvalError::RuntimeMessage(
            "Command attempted to use minibuffer while in minibuffer".into(),
        ));
    }

    let title = if let ELispExp::String(s) = &args[0] {
        Some(s.to_string())
    } else {
        None
    };

    minibuffer::setq(
        &env,
        PREVIOUS_BUFFER,
        ELispExp::string(ctx.get_current_buffer_name()),
    );
    minibuffer::setq(&env, "*minibuffer-on-confirm*", args[1].clone());
    minibuffer::setq(&env, "*minibuffer-on-change*", args[2].clone());
    minibuffer::setq(&env, "*minibuffer-on-cancel*", args[3].clone());
    minibuffer::setq(&env, "*minibuffer-completions*", ELispExp::nil());
    minibuffer::setq(&env, ASKED_ABOUT, ELispExp::nil());
    minibuffer::setq(&env, MINIBUFFER_COMPLETION_START, ELispExp::number(0.0));
    minibuffer::setq(&env, "*minibuffer-completion-index*", ELispExp::number(0.0));
    // None until `minibuffer-read` gives the prompt its own.
    minibuffer::setq(&env, MINIBUFFER_DEFAULT, ELispExp::nil());
    minibuffer::setq(&env, MINIBUFFER_REQUIRE_MATCH, ELispExp::nil());
    // Which ring M-p and M-n will walk. The prompt's own text unless the
    // caller named one, so every prompt in the editor has a history without a
    // single caller having to ask for it.
    minibuffer::setq(
        &env,
        minibuffer::MINIBUFFER_HISTORY_KEY,
        ELispExp::string(key.unwrap_or_else(|| title.clone().unwrap_or_default())),
    );
    // A prompt opening is not a continuation of the last one's walk.
    ctx.history_mut(|history| history.end_walk());

    // A split, not a float: the text being searched or edited stays in
    // sight above it, as in Emacs, rather than under a window in the middle
    // of the frame. The floating prompt is `floating-minibuffer-prompt`, in
    // minibuffer.lisp.
    ctx.open_prompt_window(
        minibuffer::PROMPT_BUFFER,
        sized(&env, MINIBUFFER_LINES, DEFAULT_MINIBUFFER_LINES),
        title.as_deref().unwrap_or_default(),
        Some(mode),
        role,
        &env,
    );

    Ok(ELispExp::t())
});

/// Returns the size the variable NAME asks for, or DEFAULT when it says
/// nothing usable, as nil, a string or a negative does: the prompt must open.
fn sized<B: BufferTrait>(env: &Arc<Env<EditorState<B>>>, name: &str, default: f64) -> usize {
    match env.get_variable(name) {
        Some(ELispExp::Number(n)) if n.is_finite() && n >= 1.0 => n as usize,
        _ => default as usize,
    }
}

const COMPLETION_INVALIDATE_DOC: &str = "(completion-invalidate): Say that the completion \
         candidates may have changed, for a list still being built in the background. The next \
         Tab asks for them again, and the function `*completion-invalidated-function*' names, \
         when there is one, is called with no arguments so that a list on screen can be shown \
         again. Harmless with no prompt open.";

primitive!(completion_invalidate, _args, env, ctx, {
    // Forgotten rather than recomputed: recomputing here would call the
    // candidate function whether or not anybody was going to look, and the
    // whole reason this exists is that the candidate function is expensive.
    minibuffer::setq(&env, ASKED_ABOUT, ELispExp::nil());
    if let Some(presenter) = env.get_variable(COMPLETION_INVALIDATED_FUNCTION)
        && presenter.is_truthy()
    {
        call_callable(&presenter, &[], env.clone(), ctx)?;
    }
    Ok(ELispExp::nil())
});

/// Returns the role ARG names for a prompt's buffer: [`BufferRole::Prompt`]
/// when it is absent or nil, and an error naming FUNCTION when it names no
/// role, or one that is not a prompt.
pub(crate) fn prompt_role<B: BufferTrait>(
    function: &str,
    arg: Option<&ELispExp<B>>,
    ctx: &EditorState<B>,
) -> Result<BufferRole, EvalError<EditorState<B>>> {
    let role = args::optional_role(function, arg, ctx)?.unwrap_or(BufferRole::Prompt);
    if !role.derives_from(BufferRole::Prompt) {
        return Err(EvalError::RuntimeMessage(format!(
            "{function}: a prompt's buffer is of role prompt or one derived from it, not {}",
            role.name()
        )));
    }
    Ok(role)
}

const MINIBUFFER_READ_DOC: &str = "(minibuffer-read PROMPT ON-CONFIRM &optional ON-CHANGE \
         ON-CANCEL MODE KEY &key :on-change :on-cancel :mode :key :role :default :require-match \
         :initial :category): Open PROMPT and return at once. Return calls ON-CONFIRM with the \
         text, Escape calls ON-CANCEL with no arguments, and Tab calls ON-CHANGE for candidates \
         as in `minibuffer-candidates'. MODE defaults to `minibuffer-mode' and the history KEY \
         to PROMPT. Give each optional argument in place or by keyword. :role is the prompt's \
         buffer role, :default the answer to an empty Return, :require-match requires a candidate, \
         and :initial supplies initial text. :category is an optional symbol naming the kind of \
         candidate. Read it with (buffer-get 'completion-category) in the prompt buffer. \
         See the `minibuffer' manual page. Refused in a background job.\n\n\
         Example:\n\
         (minibuffer-read \"Name:\" (lambda (name) (message \"Hello %s\" name)) :key 'names)";

/// The optional arguments of `minibuffer-read` a reader gets in their
/// places, each with the keyword that may give it instead, in order.
const MINIBUFFER_READ_PLACES: [&str; 4] = [":on-change", ":on-cancel", ":mode", ":key"];

/// The keywords `minibuffer-read` takes.
const MINIBUFFER_READ_KEYWORDS: &[&str] = &[
    ":on-change",
    ":on-cancel",
    ":mode",
    ":key",
    ":role",
    ":default",
    ":require-match",
    ":initial",
    ":category",
];

/// Returns PROMPT with DEFAULT shown before its colon, as Emacs'
/// `format-prompt` shows it: "Switch to buffer:" with "notes.txt" is
/// "Switch to buffer (default notes.txt):".
fn title_with_default(prompt: &str, default: &str) -> String {
    let body = prompt.trim_end();
    let space = &prompt[body.len()..];
    match body.strip_suffix(':') {
        Some(body) => format!("{body} (default {default}):{space}"),
        None => format!("{body} (default {default}){space}"),
    }
}

/// Returns the string KEYWORD was given to FUNCTION, `None` for nil or for
/// nothing, and an error for anything else.
fn optional_text<B: BufferTrait>(
    function: &str,
    keyword: &str,
    value: Option<&ELispExp<B>>,
) -> Result<Option<String>, EvalError<EditorState<B>>> {
    match value {
        None => Ok(None),
        Some(value) if value.is_nil() => Ok(None),
        Some(ELispExp::String(text)) => Ok(Some(text.to_string())),
        Some(other) => Err(EvalError::RuntimeMessage(format!(
            "{function}: {keyword} is a string or nil, not {other:?}"
        ))),
    }
}

primitive!(minibuffer_read, args, env, ctx, {
    const NAME: &str = "minibuffer-read";
    // Read whole before anything else, so that a call wrong anywhere opens
    // nothing and leaves no state behind.
    let (positional, keywords) = args::with_keywords(NAME, args, 2, 6, MINIBUFFER_READ_KEYWORDS)?;
    let mut places: Vec<ELispExp<B>> = positional[..2].to_vec();
    for (at, keyword) in MINIBUFFER_READ_PLACES.iter().enumerate() {
        places.push(
            args::positional_or_keyword(NAME, positional, at + 2, &keywords, keyword)?
                .cloned()
                .unwrap_or_else(ELispExp::nil),
        );
    }
    // As many as were given in place or by keyword, and never fewer than the
    // four every reader has always been called with: a reader of four is
    // not handed a fifth it would refuse.
    let given = (2..places.len())
        .rev()
        .find(|&at| positional.len() > at || !places[at].is_nil())
        .map_or(0, |at| at + 1);
    places.truncate(given.max(4));
    let role = match keywords.get(":role") {
        Some(given) if !given.is_nil() => Some(prompt_role(NAME, Some(given), ctx)?),
        _ => None,
    };
    let default = optional_text(NAME, ":default", keywords.get(":default"))?
        .filter(|default| !default.is_empty());
    let require_match = keywords
        .get(":require-match")
        .is_some_and(|given| given.is_truthy());
    let initial = optional_text(NAME, ":initial", keywords.get(":initial"))?;
    let category = keywords.get(":category").filter(|value| !value.is_nil());
    if let Some(value) = category
        && !matches!(value, ELispExp::Symbol(_))
    {
        return Err(EvalError::RuntimeMessage(format!(
            "{NAME}: :category must be a symbol or nil, got {value:?}"
        )));
    }
    // The title shows the default, and the history stays the prompt's own:
    // one key for every default, as the reader would file it without one.
    let mut history_key = None;
    if let (Some(default), ELispExp::String(prompt)) = (&default, &places[0]) {
        if places.get(5).is_none_or(|key| key.is_nil()) {
            history_key = Some(prompt.to_string());
        }
        places[0] = ELispExp::string(title_with_default(prompt, default));
    }
    // Refused in a background job, where it can still be an error: its prompt
    // would be a window over a command nobody started, answered by a key
    // meant for whatever the user was doing.
    if crate::editor::in_worker() {
        return Err(EvalError::RuntimeMessage(
            "minibuffer-read: a background worker cannot open a prompt".into(),
        ));
    }
    let read_fn = env
        .get_variable(MINIBUFFER_READ_FUNCTION)
        .ok_or_else(|| EvalError::UnboundVariable(MINIBUFFER_READ_FUNCTION.into()))?;
    if let Some(role) = role {
        // A reader that has not said it takes a role would not be told of
        // it, and would open a buffer of whatever role it opens: refused
        // here, before it has opened anything.
        let takes_role = match &read_fn {
            ELispExp::Symbol(reader) => env
                .get_property(reader, READER_TAKES_ROLE)
                .is_some_and(|said| said.is_truthy()),
            _ => false,
        };
        if !takes_role {
            return Err(EvalError::RuntimeMessage(format!(
                "minibuffer-read: the reader {read_fn:?} cannot give its prompt the role {}: \
                 it does not have the minibuffer-reader-role property",
                role.name()
            )));
        }
        places.resize(6, ELispExp::nil());
        places.push(ELispExp::symbol(role.name().into()));
    }
    // Given to the prompt the reader opened, not to the reader, so that every
    // reader has them, one written before they were there too. Nothing is
    // given when it opened none, or when one was open already.
    let was_open = ctx.minibuffer_is_open();
    let opened = call_callable(&read_fn, &places, env.clone(), ctx)?;
    if !was_open && ctx.minibuffer_is_open() {
        let key = super::buffers::lisp_key("completion-category");
        ctx.with_buffer_mut(minibuffer::PROMPT_BUFFER, |buf| match category {
            Some(value) => buf.put_data(&key, value.clone()),
            None => {
                buf.forget_data(&key);
            }
        });
        if let Some(key) = history_key {
            minibuffer::setq(
                &env,
                minibuffer::MINIBUFFER_HISTORY_KEY,
                ELispExp::string(key),
            );
        }
        let default = default.map_or_else(ELispExp::nil, ELispExp::string);
        minibuffer::setq(&env, MINIBUFFER_DEFAULT, default);
        minibuffer::setq(
            &env,
            MINIBUFFER_REQUIRE_MATCH,
            ELispExp::boolean(require_match),
        );
        if let Some(initial) = initial.filter(|initial| !initial.is_empty()) {
            minibuffer::set_minibuffer_content(ctx, &initial);
        }
        // Last, with the prompt as it will be answered.
        ctx.run_buffer_hook(minibuffer::PROMPT_BUFFER, "minibuffer-setup-hook", &env);
    }
    Ok(opened)
});

const MINIBUFFER_EXIT_DOC: &str = "(minibuffer--exit): Run minibuffer-exit-hook, the prompt \
         current. Not called directly -- a prompt's mode runs it on before-close-hook, as the \
         prompt closes, however it closes.";

primitive!(minibuffer_exit, _args, env, ctx, {
    ctx.run_hook_with(
        "minibuffer-exit-hook",
        &[],
        crate::editor::HookRun::All,
        &env,
    );
    Ok(ELispExp::nil())
});

/// Registers the primitives of the minibuffer.
///
/// Called by [`super::install_primitives`]. Only the two history commands are
/// commands: the rest answer a prompt that is open, and `M-x` would offer
/// them where there is none.
pub(super) fn install<B: BufferTrait>(into: &Registry<B>) {
    into.function(
        "minibuffer-cleanup",
        minibuffer_cleanup_primitive,
        MINIBUFFER_CLEANUP_DOC,
    );
    into.function("minibuffer--exit", minibuffer_exit, MINIBUFFER_EXIT_DOC);
    into.function(
        "minibuffer-confirm",
        minibuffer_confirm,
        MINIBUFFER_CONFIRM_DOC,
    );
    into.function(
        "minibuffer-cancel",
        minibuffer_cancel,
        MINIBUFFER_CANCEL_DOC,
    );
    into.function(
        "minibuffer-complete",
        minibuffer_complete,
        MINIBUFFER_COMPLETE_DOC,
    );
    into.function(
        "minibuffer-choose-completion",
        minibuffer_choose_completion,
        MINIBUFFER_CHOOSE_COMPLETION_DOC,
    );
    into.function(
        "minibuffer-candidates",
        minibuffer_candidates,
        MINIBUFFER_CANDIDATES_DOC,
    );
    into.function(
        "default-minibuffer-prompt",
        default_minibuffer_prompt,
        DEFAULT_MINIBUFFER_PROMPT_DOC,
    );
    into.function("minibuffer-read", minibuffer_read, MINIBUFFER_READ_DOC);
    into.function(
        "completion-invalidate",
        completion_invalidate,
        COMPLETION_INVALIDATE_DOC,
    );
    into.function(
        "minibuffer-history",
        minibuffer_history,
        MINIBUFFER_HISTORY_DOC,
    );
    into.function(
        "clear-minibuffer-history",
        clear_minibuffer_history,
        CLEAR_MINIBUFFER_HISTORY_DOC,
    );

    // Commands as well as functions, so that `M-x' reaches them and so that
    // Lisp can rebind them by name. They take no arguments, so there is
    // nothing to collect.
    into.command(
        "history-previous",
        history_previous,
        &[],
        HISTORY_PREVIOUS_DOC,
    );
    into.command("history-next", history_next, &[], HISTORY_NEXT_DOC);
}
