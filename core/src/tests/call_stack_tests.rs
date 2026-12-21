//! The Lisp call stack, one per thread and per editor: what a backtrace is
//! read from.
//!
//! Design: `doc/architettura-editor.typ, <compartimenti>`.
#[cfg(test)]
mod tests {
    use crate::buffer::gap_buffer::GapBuffer;
    use crate::editor::{EditorState, create_global_env};
    use risp::{Env, EvalError, LispExp, Parser, eval};
    use std::sync::{Arc, Barrier};

    type Ctx = EditorState<GapBuffer>;

    fn editor() -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        ctx.work().run_until_idle(&ctx);
        (ctx, env)
    }

    fn try_run(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> Result<LispExp<Ctx>, EvalError<Ctx>> {
        let ast = Parser::new(&format!("(progn {src})"))
            .next()
            .expect("the test must parse");
        eval(&ast, env.clone(), ctx)
    }

    /// Runs SRC, which must fail, and returns the backtrace it left.
    fn failing(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> Vec<String> {
        assert!(try_run(src, env, ctx).is_err(), "{src} must fail");
        ctx.backtrace()
    }

    #[test]
    fn a_failing_job_step_leaves_the_command_s_backtrace_as_it_was() {
        let (ctx, env) = editor();
        let before = failing(r#"(eval-string "(1 2 3)")"#, &env, &ctx);
        assert_eq!(before, vec!["eval-string".to_string()]);

        // Stepped here, on the thread the command failed on.
        try_run(
            "(defun job-fails () (car 1))
             (define-worker 'fails (fiber (job-fails) (yield)))",
            &env,
            &ctx,
        )
        .expect("the worker starts");
        ctx.work().run_until_idle(&ctx);

        assert!(
            ctx.get_logs().iter().any(|line| line.contains("fails")),
            "the step must have failed: {:?}",
            ctx.get_logs()
        );
        assert_eq!(ctx.backtrace(), before);
    }

    #[test]
    fn a_thread_s_frames_are_not_in_another_thread_s_backtrace() {
        let (ctx, env) = editor();
        try_run("(defun other-fails () (car 1) nil)", &env, &ctx).unwrap();
        let both_failed = Barrier::new(2);
        let (here, there) = std::thread::scope(|threads| {
            let there = threads.spawn(|| {
                let _command = ctx.begin_command();
                let frames = failing("(other-fails)", &env, &ctx);
                both_failed.wait();
                (frames, ctx.backtrace())
            });
            let _command = ctx.begin_command();
            let frames = failing(r#"(eval-string "(1 2 3)")"#, &env, &ctx);
            both_failed.wait();
            ((frames, ctx.backtrace()), there.join().unwrap())
        });

        assert_eq!(here.0, vec!["eval-string".to_string()]);
        assert_eq!(
            here.1, here.0,
            "read again once the other thread failed too"
        );
        assert!(
            there.0.iter().any(|frame| frame == "other-fails"),
            "{there:?}"
        );
        assert!(
            !there.0.iter().any(|frame| frame == "eval-string"),
            "{there:?}"
        );
        assert_eq!(there.1, there.0);
    }

    #[test]
    fn an_editor_does_not_see_another_editor_s_backtrace() {
        let (first, first_env) = editor();
        let (second, _) = editor();
        assert!(!failing(r#"(eval-string "(1 2 3)")"#, &first_env, &first).is_empty());
        assert!(second.backtrace().is_empty());
    }

    #[test]
    fn a_stack_written_over_reads_as_a_fresh_one() {
        // Neither call is the last of its function, which would take its
        // frame away before it ran.
        let source = "(defun deep (n) (if (= n 0) (car 1) (deep (- n 1))) n)
                      (defun f () (car 1) nil)";
        let (used, used_env) = editor();
        try_run(source, &used_env, &used).unwrap();
        // Longer names than the ones written over them, and more of them.
        let deep = failing("(deep 20)", &used_env, &used);
        assert_eq!((deep.len(), deep[0].as_str()), (22, "car"), "{deep:?}");
        used.clear_backtrace();
        let written_over = failing("(f)", &used_env, &used);

        let (fresh, fresh_env) = editor();
        try_run(source, &fresh_env, &fresh).unwrap();
        let from_fresh = failing("(f)", &fresh_env, &fresh);

        assert!(!from_fresh.is_empty());
        assert_eq!(written_over, from_fresh);
    }

    #[test]
    fn a_handled_error_takes_its_frames_away() {
        let (ctx, env) = editor();
        try_run(
            "(defun f () (car 1))
             (condition-case nil (f) (error nil))",
            &env,
            &ctx,
        )
        .unwrap();
        assert!(ctx.backtrace().is_empty(), "{:?}", ctx.backtrace());
    }
}
