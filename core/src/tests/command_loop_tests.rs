//! The command loop around what the echo area says: a failed command in a
//! reader's words, put down to the command that failed, with its hooks and
//! `last-command` still run; a message that lasts until the next command; and
//! the routine messages of the files, one row whatever the path.
//!
//! Design: `doc/architettura-editor.typ, <esecuzione>`.
#[cfg(test)]
mod tests {
    use crate::buffer::gap_buffer::GapBuffer;
    use crate::editor::{EditorState, create_global_env};
    use crate::input::{KeyCode, KeyEvent, KeyModifiers};
    use crate::tests::file_io_tests::settle;
    use crate::ui::FrameSnapshot;
    use risp::{Env, LispExp, Parser, eval};
    use std::path::PathBuf;
    use std::sync::Arc;

    type Ctx = EditorState<GapBuffer>;

    const W: usize = 80;
    const H: usize = 24;

    const SOLE_WINDOW: &str = "Attempt to delete minibuffer or sole ordinary window";

    fn run(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> LispExp<Ctx> {
        let ast = Parser::new(&format!("(progn {src})"))
            .next()
            .expect("test source must parse");
        eval(&ast, env.clone(), ctx).unwrap_or_else(|err| panic!("{src}: {err:?}"))
    }

    /// An editor with the layers that report an error and run M-x.
    fn setup() -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env must build");
        env.set_variable("frame-width".into(), LispExp::number(W as f64));
        env.set_variable("frame-height".into(), LispExp::number(H as f64));
        for source in [
            include_str!("../../lisp/base/debug.lisp"),
            include_str!("../../lisp/base/minibuffer.lisp"),
            include_str!("../../lisp/base/commands.lisp"),
        ] {
            run(source, &env, &ctx);
        }
        (ctx, env)
    }

    fn with(code: KeyCode, ctrl: bool, alt: bool) -> KeyEvent {
        KeyEvent {
            code,
            modifiers: KeyModifiers {
                ctrl,
                alt,
                ..Default::default()
            },
        }
    }

    fn press(keys: &[KeyEvent], env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        for key in keys {
            ctx.handle_key_event(key.clone(), env);
        }
    }

    fn typed(text: &str) -> Vec<KeyEvent> {
        text.chars()
            .map(|c| with(KeyCode::Char(c), false, false))
            .collect()
    }

    /// `C-x 0`, bound as the editor binds it, pressed in the only window.
    fn delete_the_sole_window(env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        run(r#"(define-key nil "C-x 0" 'delete-window)"#, env, ctx);
        press(
            &[
                with(KeyCode::Char('x'), true, false),
                with(KeyCode::Char('0'), false, false),
            ],
            env,
            ctx,
        );
    }

    /// The last line the log has about a failed command.
    fn logged_failure(ctx: &Ctx) -> String {
        ctx.get_logs()
            .into_iter()
            .rev()
            .find(|line| line.contains("Eval Error"))
            .expect("the failure must be logged")
    }

    /// The row under the lowest tiled window, its status line counted.
    fn windows_end(frame: &FrameSnapshot) -> usize {
        frame
            .views
            .iter()
            .filter(|view| !view.has_border)
            .map(|view| {
                view.rect.y as usize + view.rect.height + usize::from(view.mode_line.is_some())
            })
            .max()
            .expect("a tiled window")
    }

    /// A directory nested so deep that its path is wider than the frame, in
    /// a directory of its own, removed with it.
    struct Deep {
        root: PathBuf,
        dir: PathBuf,
    }

    impl Deep {
        fn new(tag: &str) -> Self {
            let root = std::env::temp_dir()
                .join(format!("rsedit-command-loop-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            let dir = (1..=6).fold(root.clone(), |dir, level| {
                dir.join(format!("a-directory-of-level-{level}"))
            });
            std::fs::create_dir_all(&dir).expect("the deep directory");
            Deep { root, dir }
        }

        fn file(&self, name: &str, text: &str) -> String {
            let path = self.dir.join(name);
            std::fs::write(&path, text).expect("the file");
            path.display().to_string()
        }
    }

    impl Drop for Deep {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    // ----------------------------------------------------------------
    // What a failed command says
    // ----------------------------------------------------------------

    #[test]
    fn c_x_0_in_the_sole_window_says_why_on_one_row() {
        let (ctx, env) = setup();
        delete_the_sole_window(&env, &ctx);
        assert_eq!(ctx.get_echo_message(), SOLE_WINDOW);
        let frame = ctx.snapshot(&env, W, H);
        assert_eq!(frame.echo_area, vec![SOLE_WINDOW]);
        assert_eq!(windows_end(&frame), H - 1);
    }

    #[test]
    fn the_log_puts_the_failure_down_to_the_command_with_its_detail() {
        let (ctx, env) = setup();
        delete_the_sole_window(&env, &ctx);
        let line = logged_failure(&ctx);
        // The stack after it may have `call-interactively` in it; the name
        // in front of the error is the command's.
        let (said, _stack) = line.split_once(" | backtrace:").unwrap_or((&line, ""));
        assert!(
            said.ends_with(&format!("delete-window: RuntimeMessage(\"{SOLE_WINDOW}\")")),
            "{line}"
        );
        assert!(!said.contains("call-interactively"), "{line}");
    }

    #[test]
    fn a_wrong_type_is_said_in_words() {
        let (ctx, env) = setup();
        run(r#"(define-key nil "C-t" '(delete-window "x"))"#, &env, &ctx);
        press(&[with(KeyCode::Char('t'), true, false)], &env, &ctx);
        assert_eq!(
            ctx.get_echo_message(),
            r#"Wrong type argument: Number naming a window, "x""#
        );
        assert!(logged_failure(&ctx).contains("WrongArgumentType"));
    }

    #[test]
    fn an_error_signalled_from_lisp_says_its_message() {
        let (ctx, env) = setup();
        run(
            r#"(define-key nil "C-t" '(signal 'error '("Nothing to do here")))"#,
            &env,
            &ctx,
        );
        press(&[with(KeyCode::Char('t'), true, false)], &env, &ctx);
        assert_eq!(ctx.get_echo_message(), "Nothing to do here");
    }

    #[test]
    fn a_command_run_by_m_x_is_the_one_its_failure_is_put_down_to() {
        let (ctx, env) = setup();
        run(
            r#"(defun sole-window-probe () (delete-window) t)
               (register-command "sole-window-probe" nil)"#,
            &env,
            &ctx,
        );
        press(&[with(KeyCode::Char('x'), false, true)], &env, &ctx);
        press(&typed("sole-window-probe"), &env, &ctx);
        press(&[with(KeyCode::Enter, false, false)], &env, &ctx);

        assert_eq!(ctx.get_echo_message(), SOLE_WINDOW);
        let line = logged_failure(&ctx);
        let (said, _stack) = line.split_once(" | backtrace:").unwrap_or((&line, ""));
        assert!(said.contains("sole-window-probe: RuntimeMessage"), "{line}");
        assert!(!said.contains("minibuffer-confirm"), "{line}");
        assert!(!said.contains("execute-extended-command"), "{line}");
    }

    #[test]
    fn the_backtrace_window_has_the_detail_and_the_echo_area_the_words() {
        let (ctx, env) = setup();
        run("(setq debug-on-error t)", &env, &ctx);
        delete_the_sole_window(&env, &ctx);
        assert_eq!(ctx.get_echo_message(), SOLE_WINDOW);
        assert_eq!(ctx.get_current_buffer_name(), "*Backtrace*");
        let shown = run("(buffer-string)", &env, &ctx);
        assert!(
            matches!(&shown, LispExp::String(text) if text.contains("delete-window: RuntimeMessage")),
            "{shown:?}"
        );
    }

    #[test]
    fn a_report_error_of_two_parameters_is_still_called() {
        let (ctx, env) = setup();
        run(
            "(setq reported nil) (defun report-error (message frames) (setq reported message))",
            &env,
            &ctx,
        );
        delete_the_sole_window(&env, &ctx);
        assert_eq!(
            env.get_variable("reported"),
            Some(LispExp::string(SOLE_WINDOW.into()))
        );
    }

    // ----------------------------------------------------------------
    // What runs after a failure
    // ----------------------------------------------------------------

    #[test]
    fn post_command_hook_runs_after_a_failed_command() {
        let (ctx, env) = setup();
        run(
            r#"(setq hook-runs 0)
               (defun count-hook-runs () (setq hook-runs (+ hook-runs 1)))
               (add-hook nil "post-command-hook" 'count-hook-runs)"#,
            &env,
            &ctx,
        );
        delete_the_sole_window(&env, &ctx);
        assert_eq!(env.get_variable("hook-runs"), Some(LispExp::number(1.0)));
    }

    #[test]
    fn a_failed_command_becomes_the_last_command() {
        let (ctx, env) = setup();
        delete_the_sole_window(&env, &ctx);
        assert!(ctx.last_command_is("delete-window"));
        assert!(
            ctx.last_command_form().is_some(),
            "what `repeat` runs again"
        );
    }

    // ----------------------------------------------------------------
    // How long a message lasts
    // ----------------------------------------------------------------

    #[test]
    fn a_message_goes_when_the_next_command_starts() {
        let (ctx, env) = setup();
        run(
            r#"(define-key nil "C-t" '(set-echo-message "hello"))"#,
            &env,
            &ctx,
        );
        press(&[with(KeyCode::Char('t'), true, false)], &env, &ctx);
        assert_eq!(ctx.get_echo_message(), "hello", "the command's own message");
        press(&typed("a"), &env, &ctx);
        assert_eq!(ctx.get_echo_message(), "");
    }

    #[test]
    fn a_failure_is_said_until_the_next_command() {
        let (ctx, env) = setup();
        delete_the_sole_window(&env, &ctx);
        press(&typed("a"), &env, &ctx);
        assert_eq!(ctx.get_echo_message(), "");
    }

    #[test]
    fn zap_to_char_s_question_goes_with_the_character() {
        let (ctx, env) = setup();
        run(
            r#"(define-key nil "M-z" 'zap-to-char)
               (insert "abc;def")
               (beginning-of-buffer)"#,
            &env,
            &ctx,
        );
        press(&[with(KeyCode::Char('z'), false, true)], &env, &ctx);
        assert_eq!(ctx.get_echo_message(), "Zap to char:");
        press(&typed(";"), &env, &ctx);
        assert_eq!(ctx.get_echo_message(), "");
        assert_eq!(ctx.with_current_buffer(|buf| buf.text.to_string()), "def");
    }

    // ----------------------------------------------------------------
    // The routine messages, with a short path
    // ----------------------------------------------------------------

    #[test]
    fn opening_a_file_deep_down_keeps_the_windows_their_rows() {
        let deep = Deep::new("open");
        let path = deep.file("file.txt", "text\n");
        assert!(path.len() > W, "the path alone is wider than the frame");
        let (ctx, env) = setup();
        run(&format!(r#"(find-file-async "{path}")"#), &env, &ctx);
        settle(&ctx, &env);
        assert_eq!(ctx.get_echo_message(), "Opened file.txt");
        let frame = ctx.snapshot(&env, W, H);
        assert_eq!(frame.echo_area, vec!["Opened file.txt"]);
        assert_eq!(windows_end(&frame), H - 1);
    }

    #[test]
    fn a_file_under_the_working_directory_is_said_relative_to_it() {
        let deep = Deep::new("relative");
        let sub = deep.root.join("sub");
        std::fs::create_dir_all(&sub).expect("the directory");
        let path = sub.join("file.txt");
        std::fs::write(&path, "text\n").expect("the file");
        let (ctx, env) = setup();
        let root = deep.root.display().to_string();
        run(&format!(r#"(cd "{root}" t)"#), &env, &ctx);
        run(
            &format!(r#"(find-file-async "{}")"#, path.display()),
            &env,
            &ctx,
        );
        settle(&ctx, &env);
        let relative = std::path::Path::new("sub").join("file.txt");
        assert_eq!(
            ctx.get_echo_message(),
            format!("Opened {}", relative.display())
        );
    }

    #[test]
    fn a_short_path_is_said_whole() {
        let (ctx, env) = setup();
        let dir = std::env::temp_dir().join(format!("rsedit-cl-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("the directory");
        let path = dir.join("f.txt");
        std::fs::write(&path, "text\n").expect("the file");
        let path = path.display().to_string();
        run(&format!(r#"(find-file-async "{path}")"#), &env, &ctx);
        settle(&ctx, &env);
        let said = ctx.get_echo_message();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(said, format!("Opened {path}"));
    }

    #[test]
    fn saving_a_file_deep_down_says_saving_and_wrote_on_one_row() {
        let deep = Deep::new("save");
        let path = deep.file("file.txt", "text\n");
        let (ctx, env) = setup();
        run(
            &format!(r#"(find-file "{path}") (insert "mine")"#),
            &env,
            &ctx,
        );
        run("(save-buffer-async)", &env, &ctx);
        assert_eq!(ctx.get_echo_message(), "Saving file.txt...");
        settle(&ctx, &env);
        assert_eq!(ctx.get_echo_message(), "Wrote file.txt");
        assert!(
            ctx.get_logs()
                .iter()
                .any(|line| line.contains(&format!("Wrote {path}"))),
            "the log keeps the whole path"
        );
    }

    #[test]
    fn saving_in_a_script_says_wrote_with_the_short_path_too() {
        let deep = Deep::new("save-sync");
        let path = deep.file("file.txt", "text\n");
        let (ctx, env) = setup();
        run(
            &format!(r#"(find-file "{path}") (insert "mine") (save-buffer)"#),
            &env,
            &ctx,
        );
        assert_eq!(ctx.get_echo_message(), "Wrote file.txt");
    }

    #[test]
    fn the_overwrite_question_takes_the_place_of_saving() {
        let deep = Deep::new("overwrite");
        let path = deep.file("file.txt", "text\n");
        let other = deep.file("other.txt", "theirs");
        let (ctx, env) = setup();
        run(&format!(r#"(find-file "{path}")"#), &env, &ctx);
        run(&format!(r#"(write-file-async "{other}")"#), &env, &ctx);
        assert_eq!(ctx.get_echo_message(), "Saving other.txt...");
        settle(&ctx, &env);
        // Asked in the minibuffer, `(yes or no)`, or in the echo area.
        let frame = ctx.snapshot(&env, W, H);
        let asked = std::iter::once(frame.prompt.clone())
            .chain(frame.views.iter().filter_map(|view| view.title.clone()))
            .chain(
                frame
                    .views
                    .iter()
                    .flat_map(|view| view.gutter.iter().map(|row| row.text.clone())),
            )
            .find(|text| text.contains("exists; overwrite?"))
            .unwrap_or_default();
        assert!(
            asked.contains("File other.txt exists; overwrite?"),
            "{asked:?}"
        );
        assert_eq!(ctx.get_echo_message(), "", "`Saving ...` is gone");
        run(r#"(insert "no") (minibuffer-confirm)"#, &env, &ctx);
        assert_eq!(ctx.get_echo_message(), "Not saved");
    }
}
