//! Windows: splitting the frame and closing, choosing and scrolling what it
//! holds, keeping point's line in view, and the floating windows drawn over
//! the rest.
//!
//! Design: `doc/architettura-editor.typ, <primitive-finestre>`.
use super::*;
use crate::ui::Division;
use crate::ui::Orientation;
use crate::ui::WindowId;

/// Record a successful permanent change even when several calls are made
/// within a single Lisp command, before the next change hook runs.
pub(super) fn changed<B: BufferTrait>(
    ctx: &EditorState<B>,
    env: &std::sync::Arc<Env<EditorState<B>>>,
    action: impl FnOnce() -> Result<ELispExp<B>, EvalError<EditorState<B>>>,
) -> Result<ELispExp<B>, EvalError<EditorState<B>>> {
    const HOOK: &str = "window-layout-change-functions";
    let listening = ctx.modes(|m| !m.hooks_for("", &[], HOOK).is_empty());
    let before = if listening && ctx.permanent_layout() {
        ctx.capture(
            ctx.selected_tab(),
            crate::editor::configuration::Capture::Live,
        )
    } else {
        None
    };
    let result = action()?;
    if result.is_truthy()
        && let Some(before) = before
        && ctx
            .capture(
                ctx.selected_tab(),
                crate::editor::configuration::Capture::Live,
            )
            .as_ref()
            != Some(&before)
    {
        ctx.run_hook_with(HOOK, &[before], crate::editor::HookRun::All, env);
    }
    Ok(result)
}

/// Reads a window count from a `p` argument, 1 when there is none.
fn count(args: &[ELispExp<impl BufferTrait>]) -> isize {
    match args.first() {
        Some(ELispExp::Number(n)) => *n as isize,
        _ => 1,
    }
}

/// Returns the division a split gets, given an optional size argument.
///
/// With no size the two halves share the space evenly, as with `C-x 2` and
/// `C-x 3`. A positive size fixes the original window and a negative one
/// fixes the new window, as in Emacs' `split-window-right SIZE`.
fn split_division<B: BufferTrait>(
    size: Option<&ELispExp<B>>,
) -> Result<Division, EvalError<EditorState<B>>> {
    match size {
        None => Ok(Division::Ratio(0.5)),
        Some(exp) if exp.is_nil() => Ok(Division::Ratio(0.5)),
        Some(ELispExp::Number(n)) if *n >= 0.0 => Ok(Division::FirstFixed(*n as usize)),
        Some(ELispExp::Number(n)) if *n < 0.0 => Ok(Division::SecondFixed((-*n).max(1.0) as usize)),
        Some(other) => Err(EvalError::WrongArgumentType {
            expected: "Number".into(),
            got: other.clone(),
        }),
    }
}

pub const SPLIT_WINDOW_BELOW_DOC: &str = "(split-window-below &optional ROWS): Split the focused \
         window in two, one above the other, the new one showing the same buffer; the focus \
         stays. Positive ROWS fixes this window's height, negative ROWS the new one's.";

primitive!(split_window_below, args, env, ctx, {
    changed(ctx, &env, || {
        let division = split_division(args.first())?;
        Ok(
            match ctx.split_focused_window(Orientation::Horizontal, division) {
                Some(_) => ELispExp::t(),
                None => ELispExp::nil(),
            },
        )
    })
});

pub const SPLIT_WINDOW_RIGHT_DOC: &str = "(split-window-right &optional COLUMNS): Split the \
         focused window in two, side by side, the new one showing the same buffer; the focus \
         stays. Positive COLUMNS fixes this window's width, negative COLUMNS the new one's.\n\n\
         Example:\n\
         (split-window-right 40)";

primitive!(split_window_right, args, env, ctx, {
    changed(ctx, &env, || {
        let division = split_division(args.first())?;
        Ok(
            match ctx.split_focused_window(Orientation::Vertical, division) {
                Some(_) => ELispExp::t(),
                None => ELispExp::nil(),
            },
        )
    })
});

pub const DELETE_WINDOW_DOC: &str = "(delete-window &optional ID): Close the window with ID, the \
         focused one by default, giving its space back, and return t. Closing the only window is \
         an error.";

primitive!(delete_window, args, env, ctx, {
    changed(ctx, &env, || {
        let closed = match args.first() {
            None => ctx.delete_focused_window(),
            Some(exp) if exp.is_nil() => ctx.delete_focused_window(),
            Some(ELispExp::Number(id)) => ctx.delete_window_by_id((*id as usize).into()),
            Some(other) => {
                return Err(EvalError::WrongArgumentType {
                    expected: "Number naming a window".into(),
                    got: other.clone(),
                });
            }
        };
        if closed {
            Ok(ELispExp::t())
        } else {
            Err(EvalError::RuntimeMessage(
                "Attempt to delete minibuffer or sole ordinary window".into(),
            ))
        }
    })
});

pub const DISPLAY_BUFFER_AT_BOTTOM_DOC: &str = "(display-buffer-at-bottom BUFFER HEIGHT): Show \
         BUFFER in a window HEIGHT rows high across the bottom of the frame, and return its id. \
         The height holds when the terminal is resized, and the focus does not move.\n\n\
         Example:\n\
         (setq strip (display-buffer-at-bottom \"*scratch*\" 6))\n\
         (delete-window strip)";

primitive!(display_buffer_at_bottom, args, _env, ctx, {
    exact_arity(args, 2)?;
    let name = match &args[0] {
        ELispExp::String(name) | ELispExp::Symbol(name) => name.to_string(),
        other => {
            return Err(EvalError::WrongArgumentType {
                expected: "String or Symbol naming a buffer".into(),
                got: other.clone(),
            });
        }
    };
    let ELispExp::Number(height) = &args[1] else {
        return Err(EvalError::WrongArgumentType {
            expected: "Number".into(),
            got: args[1].clone(),
        });
    };
    if !ctx.has_buffer(&name) {
        ctx.log_diagnostic(&format!("[LOG] buffer {name} does not exist."));
        return Ok(ELispExp::nil());
    }
    // At least one row: a strip of no rows is invisible, and a caller that
    // asked for one and got nothing would have no way to tell.
    let height = (height.max(1.0)) as usize;
    Ok(ctx.open_bottom_window(&name, height).into())
});

pub const DELETE_OTHER_WINDOWS_DOC: &str = "(delete-other-windows): Close every window but the \
         focused one, which then fills the frame.";

primitive!(delete_other_windows, _args, env, ctx, {
    changed(ctx, &env, || {
        Ok(match ctx.delete_other_windows() {
            true => ELispExp::t(),
            false => ELispExp::nil(),
        })
    })
});

pub const OTHER_WINDOW_DOC: &str = "(other-window &optional N): Give the focus to the window N on \
         from this one, 1 by default, the tiled windows left to right and top to bottom, then the \
         floating ones. A negative N goes the other way. Returns nil when there is one window.";

primitive!(other_window, args, _env, ctx, {
    Ok(match ctx.focus_other_window(count(args)) {
        true => ELispExp::t(),
        false => ELispExp::nil(),
    })
});

pub const COUNT_WINDOWS_DOC: &str = "(count-windows): Return how many tiled windows the frame \
         holds; floating windows are not counted.";

primitive!(count_windows, _args, _env, ctx, {
    Ok(ELispExp::number(ctx.window_count() as f64))
});

/// Recompute the split rectangles even between two frames.
fn windmove<B: BufferTrait>(
    ctx: &EditorState<B>,
    env: &Env<EditorState<B>>,
    horizontal: bool,
    positive: bool,
) -> ELispExp<B> {
    let size = |name, default| match env.get_variable(name) {
        Some(ELispExp::Number(n)) if n > 0.0 => n.min(u16::MAX as f64) as usize,
        _ => default,
    };
    let area = crate::ui::Rect {
        width: size("frame-width", 80),
        height: size("frame-height", 24),
        ..Default::default()
    };
    let next = ctx.windows(|w| w.neighbour(horizontal, positive, area));
    if next.is_some_and(|id| ctx.select_window(id)) {
        ELispExp::t()
    } else {
        ctx.set_echo_message("No window in that direction");
        ELispExp::nil()
    }
}

primitive!(windmove_left, _args, env, ctx, {
    Ok(windmove(ctx, &env, true, false))
});

primitive!(windmove_right, _args, env, ctx, {
    Ok(windmove(ctx, &env, true, true))
});

primitive!(windmove_up, _args, env, ctx, {
    Ok(windmove(ctx, &env, false, false))
});

primitive!(windmove_down, _args, env, ctx, {
    Ok(windmove(ctx, &env, false, true))
});

/// Reads the optional window id at INDEX of ARGS: `None` for the focused
/// window, when it is missing or nil.
fn window_arg<B: BufferTrait>(
    args: &[ELispExp<B>],
    index: usize,
) -> Result<Option<WindowId>, EvalError<EditorState<B>>> {
    match args.get(index) {
        None => Ok(None),
        Some(exp) if exp.is_nil() => Ok(None),
        Some(ELispExp::Number(n)) if *n >= 0.0 && n.fract() == 0.0 => {
            Ok(Some((*n as usize).into()))
        }
        Some(other) => Err(EvalError::WrongArgumentType {
            expected: "a window id".into(),
            got: other.clone(),
        }),
    }
}

pub const WINDOW_BUFFER_DOC: &str = "(window-buffer &optional WINDOW): Return the name of the \
         buffer WINDOW shows, or with no WINDOW the focused tiled window, which is not the current \
         buffer while a prompt is open; nil when there is no such window.\n\n\
         Example:\n\
         (mapcar 'window-buffer (window-list))";

primitive!(window_buffer, args, _env, ctx, {
    if args.len() > 1 {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 1,
            got: args.len(),
        });
    }
    let shown = match window_arg(args, 0)? {
        None => ctx.focused_window_buffer(),
        Some(id) => ctx.window_buffer_of(id),
    };
    Ok(match shown {
        Some(name) => ELispExp::string(name),
        None => ELispExp::nil(),
    })
});

pub const WINDOW_LIST_DOC: &str = "(window-list): Return the ids of the tiled windows of the \
         frame, those of the selected tab, in layout order, as `other-window' goes through them; neither \
         the floating windows nor a prompt are among them.\n\n\
         Example:\n\
         (length (window-list))";

primitive!(window_list, args, _env, ctx, {
    if !args.is_empty() {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 0,
            got: args.len(),
        });
    }
    Ok(ELispExp::proper_list(
        ctx.tiled_window_ids().into_iter().map(Into::into).collect(),
    ))
});

pub const SET_WINDOW_SCROLL_GROUP_DOC: &str = "(set-window-scroll-group WINDOW GROUP): Make \
         WINDOW, the focused one when nil, scroll together with the other windows of GROUP, a \
         symbol, or alone when GROUP is nil, and return t, or nil when there is no such tiled \
         window. Whenever one of them scrolls, the others show the same row at the top, a wrapped \
         line counted as one, and the same column at the left. A window leaves the group while it \
         shows another buffer.\n\n\
         Example:\n\
         (dolist (window (window-list)) (set-window-scroll-group window 'my-pair))";

primitive!(set_window_scroll_group, args, _env, ctx, {
    if args.len() != 2 {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 2,
            got: args.len(),
        });
    }
    let window = window_arg(args, 0)?.unwrap_or_else(|| ctx.get_focused_window_id());
    let group = args::optional_name(args.get(1), "Symbol naming a group, or nil")?;
    Ok(ELispExp::boolean(
        ctx.set_window_scroll_group(window, group),
    ))
});

pub const WINDOW_SCROLL_GROUP_DOC: &str = "(window-scroll-group &optional WINDOW): Return the \
         group WINDOW, the focused one by default, scrolls with, as a symbol, or nil when it \
         scrolls alone. See `set-window-scroll-group'.";

primitive!(window_scroll_group, args, _env, ctx, {
    if args.len() > 1 {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 1,
            got: args.len(),
        });
    }
    let window = window_arg(args, 0)?.unwrap_or_else(|| ctx.get_focused_window_id());
    Ok(ctx
        .window_scroll_group(window)
        .map_or_else(ELispExp::nil, ELispExp::symbol))
});

pub const WINDOW_HISTORY_DOC: &str = "(window-history &optional WINDOW): Return the names of \
         the buffers WINDOW, the focused one by default, showed before the one it shows, the \
         most recent first: at most 16, none twice, never the one it shows, and none closed \
         since. nil when there is no such window. What `previous-buffer' goes back through.\n\n\
         Example:\n\
         (car (window-history))";

primitive!(window_history, args, _env, ctx, {
    if args.len() > 1 {
        return Err(EvalError::WrongNumberOfArguments {
            expected: 1,
            got: args.len(),
        });
    }
    let id = window_arg(args, 0)?.unwrap_or_else(|| ctx.get_focused_window_id());
    Ok(match ctx.window_history(id) {
        Some(names) => ELispExp::proper_list(names.into_iter().map(ELispExp::string).collect()),
        None => ELispExp::nil(),
    })
});

pub const ENLARGE_WINDOW_DOC: &str = "(enlarge-window &optional N): Make the focused window N \
         rows taller, 1 by default, taking them from the window above or below it; a negative N \
         makes it shorter. No window is left with less than a row of text and its status line: it \
         goes as far as that allows, and says so when that is nowhere.\n\n\
         Example:\n\
         (enlarge-window 3)";

primitive!(enlarge_window, args, env, ctx, {
    changed(ctx, &env, || {
        Ok(resized(ctx, Orientation::Horizontal, count(args)))
    })
});

pub const ENLARGE_WINDOW_HORIZONTALLY_DOC: &str = "(enlarge-window-horizontally &optional N): \
         Make the focused window N columns wider, 1 by default, taking them from the window \
         beside it; a negative N makes it narrower. No window is left narrower than four \
         columns.";

primitive!(enlarge_window_horizontally, args, env, ctx, {
    changed(ctx, &env, || {
        Ok(resized(ctx, Orientation::Vertical, count(args)))
    })
});

pub const SHRINK_WINDOW_HORIZONTALLY_DOC: &str = "(shrink-window-horizontally &optional N): \
         Make the focused window N columns narrower, 1 by default, giving them to the window \
         beside it; a negative N makes it wider. No window is left narrower than four columns.";

primitive!(shrink_window_horizontally, args, env, ctx, {
    changed(ctx, &env, || {
        Ok(resized(ctx, Orientation::Vertical, -count(args)))
    })
});

/// Resizes the focused window by N along ORIENTATION, and says so when it
/// could not: as with a scroll, a key that does nothing and says nothing
/// looks unbound.
fn resized<B: BufferTrait>(
    ctx: &EditorState<B>,
    orientation: Orientation,
    n: isize,
) -> ELispExp<B> {
    if n == 0 {
        return ELispExp::nil();
    }
    if ctx.windows_mut(|windows| windows.resize_window(windows.focused(), orientation, n)) {
        return ELispExp::t();
    }
    ctx.set_echo_message(if n > 0 {
        "Cannot enlarge selected window"
    } else {
        "Cannot shrink selected window"
    });
    ELispExp::nil()
}

pub const BALANCE_WINDOWS_DOC: &str = "(balance-windows): Make the tiled windows the same size, \
         as many rows each one above another and as many columns each side by side, and return \
         t when anything changed. A window given a size of its own -- a strip, a split made with \
         ROWS or COLUMNS -- keeps it.";

primitive!(balance_windows, _args, env, ctx, {
    changed(ctx, &env, || {
        Ok(match ctx.windows_mut(|windows| windows.balance()) {
            true => ELispExp::t(),
            false => ELispExp::nil(),
        })
    })
});

pub const SCROLL_UP_COMMAND_DOC: &str = "(scroll-up-command &optional N): Move the focused \
         window's view a screen forward, keeping two lines of the last screen in sight; with N, \
         N lines forward, as Emacs does: C-u 3 C-v three lines, and a bare `-' a screen back. \
         Point moves only when its line would leave the window. At the end of the buffer, it says \
         so.";

primitive!(scroll_up_command, args, _env, ctx, {
    Ok(scrolled(ctx, scroll_amount(args)?))
});

pub const SCROLL_DOWN_COMMAND_DOC: &str = "(scroll-down-command &optional N): Move the focused \
         window's view a screen back, keeping two lines of the last screen in sight; with N, N \
         lines back, as Emacs does: C-u 3 M-v three lines, and a bare `-' a screen forward. Point \
         moves only when its line would leave the window. At the start of the buffer, it says so.";

primitive!(scroll_down_command, args, _env, ctx, {
    Ok(scrolled(ctx, scroll_amount(args)?.reversed()))
});

/// How far a scroll command goes, towards the end of the buffer when
/// positive.
enum ScrollAmount {
    Screens(isize),
    Lines(isize),
}

impl ScrollAmount {
    /// The same distance the other way, which is `M-v`'s.
    fn reversed(self) -> Self {
        match self {
            ScrollAmount::Screens(n) => ScrollAmount::Screens(-n),
            ScrollAmount::Lines(n) => ScrollAmount::Lines(-n),
        }
    }
}

/// Reads `C-v`'s `P` argument as Emacs does: none is a screen, a bare `-` a
/// screen the other way, and any other a number of lines.
fn scroll_amount<B: BufferTrait>(
    args: &[ELispExp<B>],
) -> Result<ScrollAmount, EvalError<EditorState<B>>> {
    Ok(match super::args::raw_prefix_argument(args)? {
        None => ScrollAmount::Screens(1),
        Some(crate::commands::PrefixArg::Negative) => ScrollAmount::Screens(-1),
        Some(arg) => ScrollAmount::Lines(arg.count() as isize),
    })
}

/// Scrolls by AMOUNT, and says so when there was nowhere to go.
///
/// The report is the point of this being shared. A scroll key that does nothing
/// and says nothing is indistinguishable from one that is not bound, and the
/// user's next move is to press it harder.
fn scrolled<B: BufferTrait>(ctx: &EditorState<B>, amount: ScrollAmount) -> ELispExp<B> {
    let (moved, forward) = match amount {
        // Zero lines is nowhere to go, and nothing to report.
        ScrollAmount::Lines(0) => return ELispExp::nil(),
        ScrollAmount::Screens(n) => (ctx.scroll_focused_window(n), n > 0),
        ScrollAmount::Lines(n) => (ctx.scroll_window_by(ctx.get_focused_window_id(), n), n > 0),
    };
    if moved {
        ELispExp::t()
    } else {
        ctx.set_echo_message(if forward {
            "End of buffer"
        } else {
            "Beginning of buffer"
        });
        ELispExp::nil()
    }
}

pub const SCROLL_OTHER_WINDOW_DOC: &str = "(scroll-other-window &optional N): Move the view of \
         the next window a screen forward, as `scroll-up-command' moves this one's, and leave the \
         focus here; with N, N lines, and a bare `-' a screen back. The next window is the tiled \
         one after this, round the end, the minibuffer's passed over: the help or the \
         compilation beside what you are editing. With one window, an error.";

primitive!(scroll_other_window, args, _env, ctx, {
    scrolled_other(ctx, scroll_amount(args)?)
});

pub const SCROLL_OTHER_WINDOW_DOWN_DOC: &str = "(scroll-other-window-down &optional N): Move \
         the view of the next window a screen back, as `scroll-down-command' moves this one's, \
         and leave the focus here; with N, N lines, and a bare `-' a screen forward. The window \
         is the one `scroll-other-window' scrolls.";

primitive!(scroll_other_window_down, args, _env, ctx, {
    scrolled_other(ctx, scroll_amount(args)?.reversed())
});

/// Scrolls the window `scroll-other-window` names by AMOUNT, a screen being
/// that window's and not this one's, and says so when there was nowhere to
/// go, as [`scrolled`] does.
fn scrolled_other<B: BufferTrait>(
    ctx: &EditorState<B>,
    amount: ScrollAmount,
) -> Result<ELispExp<B>, EvalError<EditorState<B>>> {
    let Some((other, screen)) = ctx.windows(|windows| {
        let other = windows.other_for_scrolling()?;
        Some((other, windows.screenful(other) as isize))
    }) else {
        return Err(EvalError::RuntimeMessage("There is no other window".into()));
    };
    let lines = match amount {
        ScrollAmount::Screens(n) => n * screen,
        ScrollAmount::Lines(n) => n,
    };
    if lines == 0 {
        return Ok(ELispExp::nil());
    }
    if ctx.scroll_window_by(other, lines) {
        return Ok(ELispExp::t());
    }
    ctx.set_echo_message(if lines > 0 {
        "End of buffer"
    } else {
        "Beginning of buffer"
    });
    Ok(ELispExp::nil())
}

pub const RECENTER_DOC: &str = "(recenter &optional WHERE): Scroll the window so that point's \
         line is WHERE of the way down it: 0 the top, 0.5 the middle, 1 the bottom. Point does \
         not move. With no WHERE the middle, and, run again straight after itself, the top, then \
         the bottom, then the middle again.\n\n\
         Example:\n\
         (recenter 0)";

primitive!(recenter, args, _env, ctx, {
    let where_to = match args.first() {
        Some(ELispExp::Number(n)) if n.is_finite() => *n,
        _ => {
            let begins = !ctx.last_command_is("recenter");
            ctx.runtime_mut(|runtime| runtime.next_recenter(begins))
        }
    };
    ctx.recenter_focused_window(where_to);
    Ok(ELispExp::nil())
});

pub const SELECTED_WINDOW_DOC: &str = "(selected-window): Return the id of the window that has \
         the focus.\n\n\
         Example:\n\
         (setq my-window (selected-window))";

primitive!(selected_window, _args, _env, ctx, {
    Ok(ctx.get_focused_window_id().into())
});

pub const SELECT_WINDOW_DOC: &str = "(select-window ID): Give the focus to the window with ID, \
         and return t, or nil when no window has that id any longer.\n\n\
         Example:\n\
         (select-window my-window)";

primitive!(select_window, args, _env, ctx, {
    let id = match args.first() {
        Some(ELispExp::Number(n)) if *n >= 0.0 => *n as usize,
        other => {
            return Err(EvalError::WrongArgumentType {
                expected: "a non-negative Number".into(),
                got: other.cloned().unwrap_or_else(ELispExp::nil),
            });
        }
    };
    Ok(if ctx.select_window(id.into()) {
        ELispExp::t()
    } else {
        ELispExp::nil()
    })
});

pub const MAKE_FLOATING_WINDOW_DOC: &str = "(make-floating-window BUFFER-NAME X Y WIDTH HEIGHT \
         &optional TITLE MODE &key :title :mode :role :border :movable): Make a buffer called BUFFER-NAME \
         in MODE, fundamental-mode by default, open it in a bordered window floating at column X \
         and row Y, WIDTH by HEIGHT, with TITLE on its border, give it the focus, and return its \
         id. TITLE and MODE go either in their place or after their keyword, not both. :role is \
         what the buffer is for, editing by default, as for `buffer-create'; a role no buffer \
         has is an error, and opens nothing. :border nil draws no border and no title. :movable t enables mouse dragging. Where \
         the front end draws scaled text, a text scale on the buffer draws the window larger or \
         smaller about its middle, within the frame, holding WIDTH by HEIGHT of its own cells.\n\n\
         Example:\n\
         (make-floating-window \"*note*\" 2 1 40 6 \"Note\")\n\
         (make-floating-window \"*peek*\" 2 1 40 6 :title \"Peek\" :role 'view)";

/// The keywords `make-floating-window` takes.
const MAKE_FLOATING_WINDOW_KEYWORDS: &[&str] = &[":title", ":mode", ":role", ":border", ":movable"];

primitive!(make_floating_window, args, env, ctx, {
    const NAME: &str = "make-floating-window";
    // All of it read before the window opens, so that a call wrong anywhere
    // makes neither the buffer nor the window.
    let (positional, keywords) =
        args::with_keywords(NAME, args, 5, 7, MAKE_FLOATING_WINDOW_KEYWORDS)?;
    let (
        ELispExp::String(buf_name),
        ELispExp::Number(x),
        ELispExp::Number(y),
        ELispExp::Number(w),
        ELispExp::Number(h),
    ) = (
        &positional[0],
        &positional[1],
        &positional[2],
        &positional[3],
        &positional[4],
    )
    else {
        return Err(EvalError::WrongArgumentType {
            expected: "String, Number, Number, Number, Number".into(),
            got: ELispExp::string(format!("{:?}", positional)),
        });
    };
    // As loose as they always were: what is not a string is no title, and
    // what is not a name no mode.
    let title =
        args::positional_or_keyword(NAME, positional, 5, &keywords, ":title")?.and_then(|exp| {
            match exp {
                ELispExp::String(t) => Some(t.to_string()),
                _ => None,
            }
        });
    let mode =
        args::positional_or_keyword(NAME, positional, 6, &keywords, ":mode")?.and_then(|exp| {
            match exp {
                ELispExp::Symbol(m) | ELispExp::String(m) if !exp.is_nil() => Some(m.to_string()),
                _ => None,
            }
        });
    let role = args::optional_role(NAME, keywords.get(":role"), ctx)?.unwrap_or_default();
    // Bordered unless told otherwise: only nil takes the border away.
    let border = keywords.get(":border").is_none_or(|exp| !exp.is_nil());

    let id = ctx.open_floating_window(
        buf_name,
        *x as isize,
        *y as isize,
        *w as usize,
        *h as usize,
        title,
        mode,
        role,
        border,
        &env,
    );

    if keywords.get(":movable").is_some_and(|v| !v.is_nil()) {
        ctx.windows_mut(|w| {
            if let Some(float) = w.floating_mut().iter_mut().find(|f| f.window.id == id) {
                float.movable = true;
            }
        });
    }
    // The id, which is true as well: nothing in this Lisp is false
    // but nil, so `(if (make-floating-window ...) ...)` works too.
    Ok(id.into())
});

primitive!(window_rect, args, _env, ctx, {
    if args.len() > 1 {
        return Err(EvalError::WrongNumberOfArguments { expected: 1, got: args.len() });
    }
    let id = window_arg(args, 0)?.unwrap_or_else(|| ctx.get_focused_window_id());
    let rect = ctx.windows(|w| w.root().window(id)
        .or_else(|| w.floating().iter().find(|f| f.window.id == id).map(|f| &f.window))
        .map(|win| win.rect));
    Ok(match rect {
        Some(r) if r.width > 0 && r.height > 0 => ELispExp::proper_list(
            [r.x as f64, r.y as f64, r.width as f64, r.height as f64]
                .into_iter().map(ELispExp::Number).collect()),
        _ => ELispExp::nil(),
    })
});

fn place_float<B: BufferTrait>(
    args: &[ELispExp<B>], ctx: &EditorState<B>, resize: bool,
) -> Result<ELispExp<B>, EvalError<EditorState<B>>> {
    if args.len() != 3 {
        return Err(EvalError::WrongNumberOfArguments { expected: 3, got: args.len() });
    }
    let Some(id) = window_arg(args, 0)? else { return Ok(ELispExp::nil()) };
    let number = |v: &ELispExp<B>| match v {
        ELispExp::Number(n) if n.is_finite() => Ok(*n as isize),
        _ => Err(EvalError::WrongArgumentType { expected: "Number".into(), got: v.clone() }),
    };
    let (a, b) = (number(&args[1])?, number(&args[2])?);
    Ok(ELispExp::boolean(ctx.windows_mut(|w| {
        let bounds = w.bounds();
        let Some(f) = w.floating_mut().iter_mut().find(|f| f.window.id == id) else {
            return false;
        };
        let scale = f.window.scale;
        let mut r = f.placement.filter(|(_, s)| *s == scale)
            .map_or_else(|| f.drawn_rect(), |(r, _)| r);
        let before = r;
        if resize {
            r.width = a.max(1) as usize;
            r.height = b.max(1) as usize;
        } else {
            r.x = a;
            r.y = b;
        }
        if r != before {
            if bounds.width > 0 && bounds.height > 0 {
                if resize {
                    r.width = r.width.min(bounds.width);
                    r.height = r.height.min(bounds.height);
                }
                r = f.constrain(r, bounds);
            }
            f.placement = Some((r, scale));
        }
        true
    })))
}

primitive!(move_floating_window, args, _env, ctx, {
    place_float(args, ctx, false)
});

primitive!(resize_floating_window, args, _env, ctx, {
    place_float(args, ctx, true)
});

pub const CLOSE_FLOATING_WINDOW_DOC: &str = "(close-floating-window): Close the newest floating \
         window and give the focus back to the window that had it before; do nothing when there \
         is none.";

primitive!(close_floating_window, _args, _env, ctx, {
    // TODO(improve): only the newest floating window can be closed, not one
    // named by its id.
    let closed = ctx.windows_mut(|windows| {
        let edited = windows.edited();
        let float = windows.floating_mut().pop()?;
        if matches!(windows.drag(), Some(crate::managers::MouseDrag::Anchor { window, .. }) if window == float.window.id) {
            windows.take_drag();
        }
        Some((edited, float.previous_focused_window_id))
    });
    // With none open, nothing happens: there is no focus to give back.
    if let Some((edited, restore_id)) = closed {
        ctx.keep_point_of(edited);
        ctx.set_focused_window_id(restore_id);
    }
    Ok(ELispExp::nil())
});

/// Registers the primitives of the windows: splitting, focusing, scrolling
/// and closing them, and the floating ones.
///
/// Called by [`super::install_primitives`].
pub(super) fn install<B: BufferTrait>(into: &Registry<B>) {
    into.command(
        "split-window-below",
        split_window_below,
        &[],
        SPLIT_WINDOW_BELOW_DOC,
    );
    into.command(
        "split-window-right",
        split_window_right,
        &[],
        SPLIT_WINDOW_RIGHT_DOC,
    );
    into.command("delete-window", delete_window, &[], DELETE_WINDOW_DOC);
    into.command(
        "delete-other-windows",
        delete_other_windows,
        &[],
        DELETE_OTHER_WINDOWS_DOC,
    );
    into.command("windmove-left", windmove_left, &[], "(windmove-left): Select the adjacent tiled window in the left direction. Skip prompts and completion strips. Return nil at the edge.");
    into.command("windmove-right", windmove_right, &[], "(windmove-right): Select the adjacent tiled window in the right direction. Skip prompts and completion strips. Return nil at the edge.");
    into.command("windmove-up", windmove_up, &[], "(windmove-up): Select the adjacent tiled window in the up direction. Skip prompts and completion strips. Return nil at the edge.");
    into.command("windmove-down", windmove_down, &[], "(windmove-down): Select the adjacent tiled window in the down direction. Skip prompts and completion strips. Return nil at the edge.");
    into.command("other-window", other_window, &["p"], OTHER_WINDOW_DOC);
    into.function("selected-window", selected_window, SELECTED_WINDOW_DOC);
    into.function("select-window", select_window, SELECT_WINDOW_DOC);
    into.function("count-windows", count_windows, COUNT_WINDOWS_DOC);
    // Moving the view rather than point. Commands, because `C-v` and `M-v` are
    // keys; `P`, because no argument means a screen and the argument 1 a line.
    into.command(
        "scroll-up-command",
        scroll_up_command,
        &["P"],
        SCROLL_UP_COMMAND_DOC,
    );
    into.command(
        "scroll-down-command",
        scroll_down_command,
        &["P"],
        SCROLL_DOWN_COMMAND_DOC,
    );
    into.command("recenter", recenter, &[], RECENTER_DOC);
    // The view of the window beside this one, the help or the compilation
    // read while typing here: `P`, as for `C-v`.
    into.command(
        "scroll-other-window",
        scroll_other_window,
        &["P"],
        SCROLL_OTHER_WINDOW_DOC,
    );
    into.command(
        "scroll-other-window-down",
        scroll_other_window_down,
        &["P"],
        SCROLL_OTHER_WINDOW_DOWN_DOC,
    );
    // Resizing: `p`, so that C-u 3 C-x ^ is three rows.
    into.command("enlarge-window", enlarge_window, &["p"], ENLARGE_WINDOW_DOC);
    into.command(
        "enlarge-window-horizontally",
        enlarge_window_horizontally,
        &["p"],
        ENLARGE_WINDOW_HORIZONTALLY_DOC,
    );
    into.command(
        "shrink-window-horizontally",
        shrink_window_horizontally,
        &["p"],
        SHRINK_WINDOW_HORIZONTALLY_DOC,
    );
    into.command("balance-windows", balance_windows, &[], BALANCE_WINDOWS_DOC);
    into.function(
        "display-buffer-at-bottom",
        display_buffer_at_bottom,
        DISPLAY_BUFFER_AT_BOTTOM_DOC,
    );
    into.function("window-buffer", window_buffer, WINDOW_BUFFER_DOC);
    into.function("window-list", window_list, WINDOW_LIST_DOC);
    into.function("window-history", window_history, WINDOW_HISTORY_DOC);
    into.function(
        "set-window-scroll-group",
        set_window_scroll_group,
        SET_WINDOW_SCROLL_GROUP_DOC,
    );
    into.function(
        "window-scroll-group",
        window_scroll_group,
        WINDOW_SCROLL_GROUP_DOC,
    );
    into.function("window-rect", window_rect,
        "(window-rect &optional WINDOW): Return (X Y WIDTH HEIGHT) in frame cells, excluding the border, or nil until drawn. WINDOW defaults to the focused window.");
    into.function("move-floating-window", move_floating_window,
        "(move-floating-window WINDOW X Y): Move the content to frame cell X Y. Return t for a float, nil otherwise.");
    into.function("resize-floating-window", resize_floating_window,
        "(resize-floating-window WINDOW WIDTH HEIGHT): Set the size in frame cells. Return t for a float, nil otherwise.");
    into.function(
        "make-floating-window",
        make_floating_window,
        MAKE_FLOATING_WINDOW_DOC,
    );
    into.function(
        "close-floating-window",
        close_floating_window,
        CLOSE_FLOATING_WINDOW_DOC,
    );
}
