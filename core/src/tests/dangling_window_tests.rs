//! Killing a buffer that more than one window is showing: afterwards no
//! window names a buffer that is not there, and focusing any of them makes a
//! real buffer current.
//!
//! Design: `doc/architettura-editor.typ, <compartimenti>`.
#[cfg(test)]
mod tests {
    use crate::buffer::gap_buffer::GapBuffer;
    use crate::editor::{EditorState, create_global_env};
    use risp::{Env, EvalError, LispExp, Parser, eval};
    use std::sync::Arc;

    type Ctx = EditorState<GapBuffer>;

    fn eval_str(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> Result<LispExp<Ctx>, EvalError<Ctx>> {
        let ast = Parser::new(&format!("(progn {src})"))
            .next()
            .expect("test source must parse");
        eval(&ast, env.clone(), ctx)
    }

    fn run(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> LispExp<Ctx> {
        eval_str(src, env, ctx).unwrap_or_else(|why| panic!("evaluating {src}: {why:?}"))
    }

    fn editor() -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        env.set_variable("frame-width".into(), LispExp::number(80.0));
        env.set_variable("frame-height".into(), LispExp::number(24.0));
        (ctx, env)
    }

    /// The buffer each tiled window is showing.
    fn shown(ctx: &Ctx, env: &Arc<Env<Ctx>>) -> Vec<String> {
        ctx.snapshot(env, 80, 24)
            .views
            .iter()
            .map(|view| view.buffer_name.clone())
            .collect()
    }

    /// The invariant: no window names a buffer that does not exist.
    fn assert_no_dangling(ctx: &Ctx, env: &Arc<Env<Ctx>>) {
        for name in shown(ctx, env) {
            assert!(
                ctx.has_buffer(&name),
                "window is showing {name:?}, which is not a live buffer"
            );
        }
    }

    #[test]
    fn killing_a_buffer_shown_twice_leaves_no_window_dangling() {
        let (ctx, env) = editor();
        run(
            r#"(buffer-create "doomed" 'fundamental-mode)
               (switch-to-buffer "doomed")
               (split-window-right)"#,
            &env,
            &ctx,
        );
        assert_eq!(shown(&ctx, &env), vec!["doomed", "doomed"]);

        run(r#"(close-buffer "doomed")"#, &env, &ctx);

        assert_no_dangling(&ctx, &env);
    }

    #[test]
    fn focusing_the_other_window_afterwards_does_not_crash() {
        // A window left naming the killed buffer would make it current here,
        // and the next lookup would panic.
        let (ctx, env) = editor();
        run(
            r#"(buffer-create "doomed" 'fundamental-mode)
               (switch-to-buffer "doomed")
               (split-window-right)
               (close-buffer "doomed")
               (other-window 1)"#,
            &env,
            &ctx,
        );
        // Reaching here at all is most of the test.
        assert!(ctx.has_buffer(&ctx.get_current_buffer_name()));
        assert_no_dangling(&ctx, &env);
    }

    #[test]
    fn an_unfocused_window_is_repointed_as_well_as_the_focused_one() {
        let (ctx, env) = editor();
        run(
            r#"(buffer-create "doomed" 'fundamental-mode)
               (switch-to-buffer "doomed")
               (split-window-right)
               (close-buffer "doomed")"#,
            &env,
            &ctx,
        );
        for name in shown(&ctx, &env) {
            assert_ne!(name, "doomed", "no window may still name the killed buffer");
        }
    }

    #[test]
    fn three_windows_on_one_buffer_are_all_repointed() {
        let (ctx, env) = editor();
        run(
            r#"(buffer-create "doomed" 'fundamental-mode)
               (switch-to-buffer "doomed")
               (split-window-right)
               (split-window-below)
               (close-buffer "doomed")"#,
            &env,
            &ctx,
        );
        assert_eq!(shown(&ctx, &env).len(), 3, "the frame is unchanged");
        assert_no_dangling(&ctx, &env);
    }

    #[test]
    fn a_window_showing_something_else_is_left_alone() {
        let (ctx, env) = editor();
        run(
            r#"(buffer-create "keep" 'fundamental-mode)
               (buffer-create "doomed" 'fundamental-mode)
               (switch-to-buffer "keep")
               (split-window-right)
               (other-window 1)
               (switch-to-buffer "doomed")
               (close-buffer "doomed")"#,
            &env,
            &ctx,
        );
        assert!(
            shown(&ctx, &env).contains(&"keep".to_string()),
            "killing one buffer must not disturb a window showing another"
        );
        assert_no_dangling(&ctx, &env);
    }

    // ----------------------------------------------------------------
    // What replaces it
    // ----------------------------------------------------------------

    #[test]
    fn the_replacement_is_the_buffer_the_window_showed_before() {
        // `*scratch*` is a poor answer when the person had files open, and so
        // is the buffer used last in another window: the window goes back to
        // what it showed.
        let (ctx, env) = editor();
        run(
            r#"(buffer-create "older" 'fundamental-mode)
               (buffer-create "newer" 'fundamental-mode)
               (buffer-create "doomed" 'fundamental-mode)
               (switch-to-buffer "older")
               (switch-to-buffer "doomed")
               (split-window-right)
               (other-window 1)
               (switch-to-buffer "newer")
               (other-window 1)"#,
            &env,
            &ctx,
        );
        // "newer" is the buffer most recently current before "doomed".
        run(r#"(close-buffer "doomed")"#, &env, &ctx);
        assert_eq!(
            ctx.get_current_buffer_name(),
            "older",
            "the buffer the focused window showed before the one that was killed"
        );
        assert_eq!(shown(&ctx, &env), vec!["older", "newer"]);
    }

    #[test]
    fn a_window_with_nothing_to_go_back_to_shows_the_most_recently_used_buffer() {
        // The first window has shown nothing else: the editor's own order
        // decides, as it did for every window before windows had a history.
        let (ctx, env) = editor();
        run(
            r#"(buffer-create "used" 'fundamental-mode)
               (split-window-right)
               (other-window 1)
               (switch-to-buffer "used")
               (other-window 1)
               (close-buffer "*scratch*")"#,
            &env,
            &ctx,
        );
        assert_eq!(shown(&ctx, &env), vec!["used", "used"]);
        assert_eq!(ctx.get_current_buffer_name(), "used");
    }

    #[test]
    fn what_is_current_and_what_is_on_screen_agree_afterwards() {
        // Their disagreeing is the state a window naming a killed buffer
        // leads to.
        let (ctx, env) = editor();
        run(
            r#"(buffer-create "other" 'fundamental-mode)
               (switch-to-buffer "other")
               (buffer-create "doomed" 'fundamental-mode)
               (switch-to-buffer "doomed")
               (split-window-right)
               (close-buffer "doomed")"#,
            &env,
            &ctx,
        );
        let current = ctx.get_current_buffer_name();
        assert!(
            shown(&ctx, &env).contains(&current),
            "the current buffer {current:?} should be one of the windows' {:?}",
            shown(&ctx, &env)
        );
    }

    #[test]
    fn with_nothing_else_to_show_it_falls_back_to_scratch() {
        let (ctx, env) = editor();
        run(
            r#"(buffer-create "only" 'fundamental-mode)
               (switch-to-buffer "only")
               (split-window-right)
               (close-buffer "only")"#,
            &env,
            &ctx,
        );
        assert_no_dangling(&ctx, &env);
        assert!(
            shown(&ctx, &env).iter().all(|n| n == "*scratch*"),
            "got {:?}",
            shown(&ctx, &env)
        );
    }

    #[test]
    fn a_killed_buffer_is_never_offered_as_the_replacement() {
        // Names are left in the recency list rather than pruned on every kill,
        // so readers have to skip the ones that are gone.
        let (ctx, env) = editor();
        run(
            r#"(buffer-create "first" 'fundamental-mode)
               (switch-to-buffer "first")
               (buffer-create "second" 'fundamental-mode)
               (switch-to-buffer "second")
               (close-buffer "first")
               (buffer-create "third" 'fundamental-mode)
               (switch-to-buffer "third")
               (close-buffer "third")"#,
            &env,
            &ctx,
        );
        assert_ne!(ctx.get_current_buffer_name(), "first");
        assert!(ctx.has_buffer(&ctx.get_current_buffer_name()));
    }

    // ----------------------------------------------------------------
    // With a prompt open
    // ----------------------------------------------------------------

    /// The buffer each tiled window but the prompt's is showing.
    fn shown_above_the_prompt(ctx: &Ctx) -> Vec<String> {
        ctx.windows(|windows| {
            windows
                .root()
                .window_ids()
                .into_iter()
                .filter(|id| !windows.is_prompt(*id))
                .filter_map(|id| windows.buffer_of(id))
                .collect()
        })
    }

    #[test]
    fn the_minibuffer_is_never_the_replacement() {
        // Focus in the prompt makes `*Minibuffer*` the most recent buffer.
        let (ctx, env) = editor();
        run(
            r#"(buffer-create "other" 'fundamental-mode)
               (switch-to-buffer "other")
               (buffer-create "doomed" 'fundamental-mode)
               (switch-to-buffer "doomed")
               (minibuffer-read "Test:" nil nil nil)
               (close-buffer "doomed")"#,
            &env,
            &ctx,
        );
        assert_eq!(shown_above_the_prompt(&ctx), vec!["other".to_string()]);
        assert_no_dangling(&ctx, &env);
    }

    #[test]
    fn with_only_the_minibuffer_left_a_fresh_scratch_is_shown() {
        let (ctx, env) = editor();
        run(
            r#"(buffer-create "only" 'fundamental-mode)
               (switch-to-buffer "only")
               (close-buffer "*scratch*")
               (minibuffer-read "Test:" nil nil nil)
               (close-buffer "only")"#,
            &env,
            &ctx,
        );
        assert_eq!(shown_above_the_prompt(&ctx), vec!["*scratch*".to_string()]);
        assert!(ctx.has_buffer("*scratch*"));
        assert_no_dangling(&ctx, &env);
        // The prompt still answers, and leaves `*scratch*` current.
        run("(minibuffer-confirm)", &env, &ctx);
        assert_eq!(ctx.get_current_buffer_name(), "*scratch*");
        assert_eq!(shown(&ctx, &env), vec!["*scratch*".to_string()]);
    }

    #[test]
    fn closing_scratch_under_the_prompt_makes_a_fresh_one() {
        // From the window above the prompt, with `*scratch*` the last buffer
        // but the minibuffer's.
        let (ctx, env) = editor();
        run(
            r#"(minibuffer-read "Test:" nil nil nil)
               (other-window 1)
               (close-buffer "*scratch*")"#,
            &env,
            &ctx,
        );
        assert!(ctx.has_buffer("*scratch*"));
        assert_eq!(shown_above_the_prompt(&ctx), vec!["*scratch*".to_string()]);
        assert_eq!(ctx.get_current_buffer_name(), "*scratch*");
    }
}
