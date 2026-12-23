//! Asking the user a question whose answer decides what happens next. A
//! question returns at once; the answer arrives later, as a call to the
//! callback it was given.
//!
//! Design: `doc/architettura-editor.typ, <domande>`.
use super::*;
use crate::editor::mouse_mode;
use crate::input::{Dialog, KeyCode, KeyEvent, Keymap, OnUnbound, TransientKeymap, describe_keys};
use crate::primitives::args;
use risp::{Lambda, call_callable, eval};
use std::sync::Arc;

fn nil_or<B: BufferTrait>(value: Option<&ELispExp<B>>) -> ELispExp<B> {
    value.cloned().unwrap_or_else(ELispExp::nil)
}

/// Returns the call that answers a one-key question: it takes the map down,
/// then runs CALLBACK.
fn answer_form<B: BufferTrait>(callback: &ELispExp<B>) -> ELispExp<B> {
    ELispExp::form(vec![
        ELispExp::symbol("ask--answer".into()),
        args::quoted(callback.clone()),
    ])
}

/// The name of the Lisp variable that, nil, keeps the questions in the echo
/// area and the minibuffer while the editor reads the mouse.
pub(crate) const USE_DIALOG_BOX: &str = "use-dialog-box";

/// Returns whether a question is asked in a window with a button for each
/// answer: the editor reads the mouse, so that there is something to press
/// them with, and [`USE_DIALOG_BOX`] does not say otherwise.
fn uses_dialog<B: BufferTrait>(env: &Arc<Env<EditorState<B>>>) -> bool {
    mouse_mode(env) && env.flag(USE_DIALOG_BOX, true)
}

/// One answer to a question: its button, the keys that give it, and what
/// giving it runs.
pub(super) struct Answer<B: BufferTrait> {
    label: String,
    keys: Vec<KeyEvent>,
    form: ELispExp<B>,
}

impl<B: BufferTrait> Answer<B> {
    /// Returns the answer LABEL, given by any of KEYS, which runs FORM.
    pub(super) fn new(label: &str, keys: &[&str], form: ELispExp<B>) -> Self {
        Self {
            label: label.to_string(),
            keys: keys
                .iter()
                .filter_map(|key| super::parse_key(key))
                .collect(),
            form,
        }
    }
}

/// A question that only its own answers end.
pub(super) struct Question<B: BufferTrait> {
    pub(super) prompt: String,
    /// The keys that answer, said after the prompt where there are no
    /// buttons to read.
    pub(super) keys: String,
    pub(super) answers: Vec<Answer<B>>,
    /// What C-g and Escape run.
    pub(super) cancel: ELispExp<B>,
    /// The answer whose button is selected to begin with.
    pub(super) selected: usize,
    /// Whether, with buttons, a letter is not enough and the label has to be
    /// typed out: a question about something that cannot be undone comes up
    /// at times by itself, a file saved in the background having changed on
    /// disk, while the person goes on typing.
    pub(super) in_full: bool,
}

/// Puts QUESTION on screen: in a window with a button for each answer when
/// [`uses_dialog`] says so, else in the echo area.
///
/// `OnUnbound::Refuse` is what makes it a question rather than an offer: a key
/// that is not an answer does nothing at all, and says nothing, so the
/// question stays up and the message under it is not overwritten by a
/// complaint about the key.
///
/// C-g and Escape are always bound, to the question's cancel: a question must
/// have a way out, and the two that close everything else close it too. With
/// buttons, the keys that walk them and press the selected one come before
/// the answers' own.
///
/// A window is refused to a background job, as a prompt is, and over another
/// question's: the first would be gone with its answer never given.
pub(super) fn ask<B: BufferTrait>(
    ctx: &EditorState<B>,
    env: &Arc<Env<EditorState<B>>>,
    question: Question<B>,
) -> Result<(), EvalError<EditorState<B>>> {
    let with_buttons = uses_dialog(env);
    if with_buttons && crate::editor::in_worker() {
        return Err(EvalError::RuntimeMessage(
            "A background worker cannot open a question".into(),
        ));
    }
    if with_buttons && ctx.dialog_is_open() {
        return Err(EvalError::RuntimeMessage(
            "Command attempted to ask a question while another waits for its answer".into(),
        ));
    }
    let in_full = with_buttons && question.in_full;
    let call = |name: &str, arguments: Vec<ELispExp<B>>| {
        let mut form = vec![ELispExp::symbol(name.into())];
        form.extend(arguments);
        ELispExp::form(form)
    };
    let mut keymap = Keymap::new();
    if in_full {
        keymap.set_character_handler(ELispExp::symbol("ask--type".into()));
    } else {
        for answer in &question.answers {
            for key in &answer.keys {
                keymap.insert_key(key.clone(), answer.form.clone());
            }
        }
    }
    let mut bind = |keys: &[&str], form: ELispExp<B>| {
        for event in keys.iter().filter_map(|key| super::parse_key(key)) {
            keymap.insert_key(event, form.clone());
        }
    };
    if with_buttons {
        let step = |count| call("ask--move", vec![ELispExp::number(count)]);
        bind(&["<tab>", "<right>"], step(1.0));
        bind(&["S-<tab>", "<left>"], step(-1.0));
        bind(&["<ret>"], call("ask--press", vec![]));
    }
    if in_full {
        bind(&["<backspace>"], call("ask--type", vec![ELispExp::nil()]));
    } else if with_buttons {
        bind(&["<space>"], call("ask--press", vec![]));
    }
    bind(&["C-g", "<esc>"], question.cancel);

    ctx.set_transient_keymap(TransientKeymap {
        keymap,
        on_unbound: OnUnbound::Refuse,
        message: format!("{} ({})", question.prompt, question.keys),
        owner: None,
        dialog: with_buttons.then(|| {
            let buttons = question
                .answers
                .into_iter()
                .map(|answer| (answer.label, answer.form))
                .collect();
            Dialog::new(question.prompt, buttons, question.selected)
        }),
    });
    Ok(())
}

/// Asks PROMPT, to be answered yes or no: no is what cancelling answers, and
/// the button selected, so that a Return typed before the question was read
/// does nothing that cannot be undone.
fn ask_yes_or_no<B: BufferTrait>(
    ctx: &EditorState<B>,
    env: &Arc<Env<EditorState<B>>>,
    prompt: String,
    on_yes: &ELispExp<B>,
    on_no: &ELispExp<B>,
    in_full: bool,
) -> Result<ELispExp<B>, EvalError<EditorState<B>>> {
    let no = answer_form(on_no);
    ask(
        ctx,
        env,
        Question {
            prompt,
            keys: if in_full { "yes or no" } else { "y or n" }.into(),
            answers: vec![
                Answer::new("Yes", &["y"], answer_form(on_yes)),
                Answer::new("No", &["n"], no.clone()),
            ],
            cancel: no,
            selected: 1,
            in_full,
        },
    )?;
    Ok(ELispExp::t())
}

pub const Y_OR_N_DOC: &str = "(y-or-n PROMPT ON-YES &optional ON-NO): Ask PROMPT, to be answered \
         with y or n, and return at once; ON-YES or ON-NO is called, with no arguments, when the \
         key comes. C-g or Escape is a no, and no other key answers. While the editor reads the \
         mouse the question has a window of its own, with the buttons Yes and No: see \
         `use-dialog-box'.\n\n\
         Example:\n\
         (y-or-n \"Delete this line?\" 'kill-whole-line)";

primitive!(y_or_n, args, env, ctx, {
    let prompt = args::text(args.first())?;
    let on_yes = nil_or(args.get(1));
    let on_no = nil_or(args.get(2));
    ask_yes_or_no(ctx, &env, prompt, &on_yes, &on_no, false)
});

pub const YES_OR_NO_DOC: &str = "(yes-or-no PROMPT ON-YES &optional ON-NO): Ask PROMPT, to be \
         answered by typing yes or no and Return, and return at once; ON-YES or ON-NO is called, \
         with no arguments, when the answer comes. Anything else asks again, and closing the \
         question counts as no. With `use-short-answers' set, y or n answers it instead, as \
         `y-or-n' is answered, and C-g or Escape is a no. While the editor reads the mouse the \
         question has a window of its own, with the buttons Yes and No (see `use-dialog-box'): a \
         click answers it, and so do yes or no typed in full and Return.\n\n\
         Example:\n\
         (yes-or-no \"Discard your changes?\" 'revert-buffer)";

/// The name of the Lisp variable that makes every `yes-or-no` a one-key
/// question.
pub(crate) const USE_SHORT_ANSWERS: &str = "use-short-answers";

primitive!(yes_or_no, args, env, ctx, {
    let prompt = args::text(args.first())?;
    let on_yes = nil_or(args.get(1));
    let on_no = nil_or(args.get(2));

    // Emacs' `use-short-answers': the same question, a key to answer it. The
    // ways out of a typed question are a no here too, as cancelling one is.
    let short = env
        .get_variable(USE_SHORT_ANSWERS)
        .is_some_and(|value| value.is_truthy());
    if short || uses_dialog(&env) {
        return ask_yes_or_no(ctx, &env, prompt, &on_yes, &on_no, !short);
    }

    // A one-argument lambda rather than a form, because the minibuffer calls
    // its confirm callback *with* what was typed -- so this has to be
    // something callable, and a form is not.
    let confirm = ELispExp::lambda(Lambda::new(
        vec!["answer".to_string()],
        vec![ELispExp::form(vec![
            ELispExp::symbol("ask--typed".into()),
            ELispExp::symbol("answer".into()),
            args::quoted(ELispExp::string(prompt.clone())),
            args::quoted(on_yes.clone()),
            args::quoted(on_no.clone()),
        ])],
        env.clone(),
    ));

    let read = ELispExp::form(vec![
        ELispExp::symbol("minibuffer-read".into()),
        ELispExp::string(format!("{prompt} (yes or no)")),
        args::quoted(confirm.clone()),
        ELispExp::nil(),
        // Cancelling is not an answer, and treating it as one would be the
        // wrong one: `no' is the safe reading of "I did not mean to be here".
        args::quoted(on_no.clone()),
    ]);
    eval(&read, env.clone(), ctx)
});

pub const ASK_CONFIRM_DOC: &str = "(ask-confirm PROMPT ON-OK &optional ON-CANCEL): Ask PROMPT, \
         to be confirmed with Return or y, and return at once; ON-OK is called, with no \
         arguments, when it is, and ON-CANCEL when n, C-g or Escape calls it off. While the \
         editor reads the mouse the question has a window of its own, with the buttons OK, which \
         is selected, and Cancel: see `use-dialog-box'. For a question whose yes cannot be taken \
         back use `yes-or-no', which a Return typed too soon does not answer.\n\n\
         Example:\n\
         (ask-confirm \"Take the theme away?\" 'reset-theme)";

primitive!(ask_confirm, args, env, ctx, {
    let prompt = args::text(args.first())?;
    let on_ok = nil_or(args.get(1));
    let cancel = answer_form(&nil_or(args.get(2)));
    ask(
        ctx,
        &env,
        Question {
            prompt,
            keys: "Return to confirm, C-g to cancel".into(),
            answers: vec![
                Answer::new("OK", &["<ret>", "y"], answer_form(&on_ok)),
                Answer::new("Cancel", &["n"], cancel.clone()),
            ],
            cancel,
            selected: 0,
            in_full: false,
        },
    )?;
    Ok(ELispExp::t())
});

pub const ASK_BUTTONS_DOC: &str = "(ask-buttons PROMPT BUTTONS &optional ON-CANCEL): Ask PROMPT, \
         to be answered with one of BUTTONS, and return at once. Each is a list (LABEL FUNCTION \
         [KEY]): FUNCTION is called, with no arguments, when the button is pressed; nil only \
         closes the question. A quoted list names its functions; one with a lambda is made with \
         `list'. ON-CANCEL is called when C-g or Escape closes it.\n\n\
         While the editor reads the mouse the question has a window of its own, with the buttons \
         in it and the first selected: a click presses one, Tab and the left and right arrows \
         select another, Return presses the one selected. With no mouse, or with \
         `use-dialog-box' nil, the echo area asks, with the key of each answer. KEY, any but \
         those keys, answers either way; a button given none has the first letter of its LABEL \
         no other button has.\n\n\
         Example:\n\
         (ask-buttons \"The file changed on disk.\"\n\
         \x20            '((\"Reload\" revert-buffer) (\"Keep mine\" nil \"k\")))";

/// One of the buttons `ask-buttons` was given, read.
struct Button<B: BufferTrait> {
    label: String,
    callback: ELispExp<B>,
    key: Option<KeyEvent>,
}

/// Returns EXP read as one button, `(LABEL FUNCTION [KEY])`.
fn button<B: BufferTrait>(exp: &ELispExp<B>) -> Result<Button<B>, EvalError<EditorState<B>>> {
    let wrong = |expected: &str, got: &ELispExp<B>| EvalError::WrongArgumentType {
        expected: expected.into(),
        got: got.clone(),
    };
    let parts = args::list(exp);
    if parts.is_empty() || parts.len() > 3 {
        return Err(wrong("Button, a list (LABEL FUNCTION [KEY])", exp));
    }
    let key = match parts.get(2) {
        None => None,
        Some(key) if key.is_nil() => None,
        Some(key) => Some(
            super::parse_key(&args::text(Some(key))?)
                .ok_or_else(|| wrong("String naming one key", key))?,
        ),
    };
    Ok(Button {
        label: args::text(parts.first())?,
        callback: nil_or(parts.get(1)),
        key,
    })
}

/// Returns the key of a button LABEL that was given none: the first letter
/// or digit of LABEL that TAKEN does not have, else the first digit or letter
/// it does not have.
fn letter_for(label: &str, taken: &[KeyEvent]) -> Option<KeyEvent> {
    label
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .chain('1'..='9')
        .chain('a'..='z')
        .map(|c| KeyEvent::new(KeyCode::Char(c)))
        .find(|key| !taken.contains(key))
}

primitive!(ask_buttons, args, env, ctx, {
    let prompt = args::text(args.first())?;
    let given = nil_or(args.get(1));
    let buttons = args::list(&given)
        .iter()
        .map(button)
        .collect::<Result<Vec<_>, _>>()?;
    if buttons.is_empty() {
        return Err(EvalError::WrongArgumentType {
            expected: "List of buttons, each (LABEL FUNCTION [KEY])".into(),
            got: given,
        });
    }
    let cancel = answer_form(&nil_or(args.get(2)));

    // The keys asked for first, so that a letter is given to no other button
    // wherever in the list the one that asked for it is.
    let mut taken: Vec<KeyEvent> = buttons.iter().filter_map(|b| b.key.clone()).collect();
    let mut answers = Vec::new();
    let mut said = Vec::new();
    for Button {
        label,
        callback,
        key,
    } in buttons
    {
        let key = key.or_else(|| {
            let letter = letter_for(&label, &taken)?;
            taken.push(letter.clone());
            Some(letter)
        });
        if let Some(key) = &key {
            said.push(format!(
                "{} {label}",
                describe_keys(std::slice::from_ref(key))
            ));
        }
        answers.push(Answer {
            label,
            keys: key.into_iter().collect(),
            form: answer_form(&callback),
        });
    }
    ask(
        ctx,
        &env,
        Question {
            prompt,
            keys: said.join(", "),
            answers,
            cancel,
            selected: 0,
            in_full: false,
        },
    )?;
    Ok(ELispExp::t())
});

const ASK_MOVE_DOC: &str = "(ask--move COUNT): Select the button COUNT after the one selected, \
         round the ends. Not called directly -- it is what Tab and the left and right arrows run \
         while a question has its buttons up.";

primitive!(ask_move, args, _env, ctx, {
    let count = args::movement_count(args)?;
    ctx.modes_mut(|modes| {
        if let Some(dialog) = modes.dialog_mut() {
            dialog.select_next(count);
        }
    });
    Ok(ELispExp::nil())
});

const ASK_TYPE_DOC: &str = "(ask--type LETTER): Take LETTER, a string, as the next of the answer \
         typed out to the question up, or with nil take the last one back. Not called directly \
         -- it is what the letters and Backspace run at a `yes-or-no' with buttons.";

primitive!(ask_type, args, _env, ctx, {
    let letter = match args.first() {
        Some(ELispExp::String(text)) => text.chars().next(),
        _ => None,
    };
    ctx.modes_mut(|modes| {
        if let Some(dialog) = modes.dialog_mut() {
            dialog.type_letter(letter);
        }
    });
    Ok(ELispExp::nil())
});

const ASK_PRESS_DOC: &str = "(ask--press): Press the selected button of the question up. Not \
         called directly -- it is what Return and Space run while a question has its buttons up.";

/// What is said of a `yes-or-no` answered with anything else.
const YES_OR_NO_ONLY: &str = "Please answer `yes' or `no'.";

primitive!(ask_press, _args, env, ctx, {
    if !ctx.dialog_is_open() {
        return Ok(ELispExp::nil());
    }
    // Copied out: what the button runs takes the question down.
    match ctx.modes_mut(|modes| modes.dialog_mut().and_then(|dialog| dialog.press())) {
        Some(form) => eval(&form, env.clone(), ctx),
        None => {
            ctx.set_echo_message(YES_OR_NO_ONLY);
            Ok(ELispExp::nil())
        }
    }
});

const ASK_ANSWER_DOC: &str = "(ask--answer CALLBACK): Take the question's keymap down and run \
         CALLBACK. Not called directly -- it is what the keys \
         and the buttons of a question run.";

primitive!(ask_answer, args, env, ctx, {
    // First, so that the keymap is gone before the callback runs: a callback
    // that asks the next question installs a map of its own, and taking one
    // down afterwards would take that one down with it.
    ctx.clear_transient_keymap();
    let callback = nil_or(args.first());
    if callback.is_truthy() {
        call_callable(&callback, &[], env.clone(), ctx)?;
    }
    Ok(ELispExp::nil())
});

const ASK_TYPED_DOC: &str = "(ask--typed ANSWER PROMPT ON-YES ON-NO): Dispatch a typed yes-or-no \
         answer, asking again if it was neither. Not called directly -- it is what `yes-or-no' \
         hands the minibuffer.";

primitive!(ask_typed, args, env, ctx, {
    let answer = match args.first() {
        Some(ELispExp::String(text)) => text.trim().to_lowercase(),
        _ => String::new(),
    };
    let prompt = nil_or(args.get(1));
    let on_yes = nil_or(args.get(2));
    let on_no = nil_or(args.get(3));

    let chosen = match answer.as_str() {
        "yes" => &on_yes,
        "no" => &on_no,
        _ => {
            // Asked again rather than defaulted. A question worth spelling the
            // answer to is one where guessing which was meant is the whole
            // thing being avoided.
            ctx.set_echo_message(YES_OR_NO_ONLY);
            return eval(
                &ELispExp::form(vec![
                    ELispExp::symbol("yes-or-no".into()),
                    args::quoted(prompt.clone()),
                    args::quoted(on_yes.clone()),
                    args::quoted(on_no.clone()),
                ]),
                env.clone(),
                ctx,
            );
        }
    };
    if chosen.is_truthy() {
        call_callable(chosen, &[], env.clone(), ctx)?;
    }
    Ok(ELispExp::nil())
});

/// Registers the primitives that ask a question.
///
/// Called by [`super::install_primitives`].
///
/// None of these is a command: a question is asked *by* something, and there
/// is nothing for `M-x yes-or-no` to ask about.
pub(super) fn install<B: BufferTrait>(into: &Registry<B>) {
    into.function("y-or-n", y_or_n, Y_OR_N_DOC);
    into.function("yes-or-no", yes_or_no, YES_OR_NO_DOC);
    into.function("ask-confirm", ask_confirm, ASK_CONFIRM_DOC);
    into.function("ask-buttons", ask_buttons, ASK_BUTTONS_DOC);
    into.function("ask--move", ask_move, ASK_MOVE_DOC);
    into.function("ask--type", ask_type, ASK_TYPE_DOC);
    into.function("ask--press", ask_press, ASK_PRESS_DOC);
    into.function("ask--answer", ask_answer, ASK_ANSWER_DOC);
    into.function("ask--typed", ask_typed, ASK_TYPED_DOC);
}
