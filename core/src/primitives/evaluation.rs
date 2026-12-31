//! Evaluating Lisp at the top level of the environment: a file, with
//! `eval-file`, and a string, with `eval-string-top-level`.
//!
//! Design: `doc/architettura-editor.typ, <valutazione>`.
use super::*;

pub const EVAL_FILE_DOC: &str = "(eval-file FILE): Evaluate the Lisp in FILE, and return a \
         one-element list holding the value of its last form, or nil when there is nothing to \
         evaluate.\n\n\
         FILE is a path, relative to the working directory. When no such file \
         exists and FILE has no directory, extension or dot in it, FILE.lisp is looked for in \
         each directory of `lisp-path' in turn. A file that is not found is logged. The forms \
         are read and evaluated one at a time, and the first that raises an error, or does not \
         parse, stops the file there; a syntax error names the line after which the form \
         begins. The file is evaluated as init.lisp is, outside any function, \
         so what it defines lasts wherever `eval-file' is called from.\n\n\
         Example:\n\
         (eval-file \"dired\")                          ; dired.lisp, from lisp-path\n\
         (eval-file (expand-file-name \"~/lisp/mine.lisp\"))";

primitive!(eval_file, args, env, ctx, {
    if args.len() != 1 {
        Err(EvalError::WrongNumberOfArguments {
            expected: 1,
            got: args.len(),
        })
    } else if let Some(ELispExp::String(file)) = args.first() {
        Ok(ctx.eval_file(file, env.clone())?)
    } else {
        Err(EvalError::WrongArgumentType {
            expected: "String".into(),
            got: args.first().cloned().unwrap_or_else(ELispExp::nil),
        })
    }
});

pub const EVAL_STRING_TOP_LEVEL_DOC: &str = "(eval-string-top-level STRING &optional ALL): Evaluate the \
         expression in STRING as init.lisp would, outside any function, and return (t VALUE), or \
         (nil WHY) when it does not parse or fails. A defun, a defvar or the setq of a new name \
         lasts, where `eval-string-safe' called inside a function leaves it to that function. \
         M-: evaluates what is typed with it. With ALL non-nil, read and evaluate each \
         expression in turn, stopping at the first error and returning the last value on \
         success. Empty input then gives nil as the value.\n\n\
         Example:\n\
         (eval-string-top-level \"(defun twice (n) (* 2 n))\") => (t twice)";

primitive!(eval_string_top_level, args, env, ctx, {
    risp::arity_between(args, 1, 2)?;
    let all = args.get(1).is_some_and(ELispExp::is_truthy);
    let ELispExp::String(source) = &args[0] else {
        return Err(EvalError::WrongArgumentType {
            expected: "String".into(),
            got: args[0].clone(),
        });
    };
    // The frames a failed evaluation leaves pushed go with the failure, which
    // is caught here rather than raised: as `eval-string-safe` does.
    let depth = ctx.call_frame_depth();
    let mut parser = risp::Parser::new(source);
    let root = crate::editor::boot::top_level(&env);
    let mut last = ELispExp::nil();
    let result = loop {
        let form = match parser.next() {
            Ok(form) => form,
            Err(risp::ParserError::VoidExp) if all => break Ok(last),
            Err(why) => break Err(EvalError::RuntimeMessage(format!("Parser Error {why:?}"))),
        };
        match risp::eval(&form, root.clone(), ctx) {
            Ok(value) if all => last = value,
            result => break result,
        }
    };
    ctx.truncate_call_frames(depth);
    Ok(match result {
        Ok(value) => ELispExp::proper_list(vec![ELispExp::t(), value]),
        Err(why) => {
            ELispExp::proper_list(vec![ELispExp::nil(), ELispExp::string(format!("{why:?}"))])
        }
    })
});

pub const PRECEDING_SEXP_DOC: &str = "(preceding-sexp): Return the text of the last complete \
         Lisp expression before point, including its quote, or nil if there is none. Read \
         Lisp syntax in any buffer, without moving point.";

primitive!(preceding_sexp, args, _env, ctx, {
    exact_arity(args, 0)?;
    Ok(ctx.with_current_buffer(|buf| {
        let point = buf.text.cursor_pos_1d();
        crate::modes::sexp::preceding_lisp(&buf.text, point)
            .filter(|form| form.start >= buf.begv())
            .map(|form| ELispExp::string(buf.text.slice(form.start, form.end)))
            .unwrap_or_else(ELispExp::nil)
    }))
});

/// Registers the primitives of evaluation.
///
/// Called by [`super::install_primitives`].
pub(super) fn install<B: BufferTrait>(into: &Registry<B>) {
    into.function("eval-file", eval_file, EVAL_FILE_DOC);
    into.function("preceding-sexp", preceding_sexp, PRECEDING_SEXP_DOC);
    into.function(
        "eval-string-top-level",
        eval_string_top_level,
        EVAL_STRING_TOP_LEVEL_DOC,
    );
}
