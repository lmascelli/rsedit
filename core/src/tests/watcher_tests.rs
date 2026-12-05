//! The file watcher: that a clean buffer follows its file and a modified one
//! is never touched, only marked, even when it changes while the file is being
//! read. Most drive one turn at a call; the last drive the job through the
//! WorkManager, on a clock moved by hand. Timestamps are set, not waited for.
//! On another machine, an agent served in the test's own process: a file
//! changed there is reloaded once its watch hears it, one that does not
//! change costs no request, and its buffer closed ends its watch.
//!
//! Design: `doc/architettura-editor.typ, <lavori-editor>`.
#[cfg(test)]
mod tests {
    use crate::buffer::{BufferTrait, FileStamp, OnDisk, disk::compare, gap_buffer::GapBuffer};
    use crate::editor::{EditorState, create_global_env};
    use crate::host::remote::connection::{Body, Connection};
    use crate::jobs::watcher::DEFAULT_WATCH_INTERVAL;
    use crate::serve_agent;
    use crate::work::Stop;
    use risp::{Env, EvalError, LispExp, Parser, eval};
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::time::{Duration, Instant, SystemTime};

    type Ctx = EditorState<GapBuffer>;

    struct Sandbox(PathBuf);

    impl Sandbox {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("rsedit-watch-{name}"));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("creating the sandbox");
            Sandbox(dir)
        }

        fn file(&self, name: &str, contents: &str) -> String {
            let path = self.0.join(name);
            std::fs::write(&path, contents).expect("writing a file");
            path.display().to_string()
        }

        /// Writes CONTENTS as something else would: new bytes, and a
        /// timestamp that is not the one recorded, set rather than waited for,
        /// since a test must not depend on the granularity of a filesystem's
        /// clock.
        fn rewrite(&self, name: &str, contents: &str) {
            let path = self.0.join(name);
            std::fs::write(&path, contents).expect("rewriting");
            let later = SystemTime::now() + Duration::from_secs(60);
            let _ = std::fs::File::open(&path).map(|file| file.set_modified(later));
        }

        fn remove(&self, name: &str) {
            let _ = std::fs::remove_file(self.0.join(name));
        }
    }

    impl Drop for Sandbox {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// An editor with `auto-revert-mode` on in every buffer, from its module.
    fn editor() -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        env.set_variable("frame-width".into(), LispExp::number(80.0));
        env.set_variable("frame-height".into(), LispExp::number(24.0));
        crate::tests::shipped::load_auto_revert(&env, &ctx);
        (ctx, env)
    }

    fn try_run(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> Result<LispExp<Ctx>, EvalError<Ctx>> {
        let ast = Parser::new(&format!("(progn {src})"))
            .next()
            .expect("the test must parse");
        eval(&ast, env.clone(), ctx)
    }

    fn run(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> LispExp<Ctx> {
        try_run(src, env, ctx).unwrap_or_else(|why| panic!("evaluating {src}: {why:?}"))
    }

    fn open(path: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> String {
        match run(&format!(r#"(find-file "{path}")"#), env, ctx) {
            LispExp::String(name) => name.to_string(),
            other => panic!("find-file answered {other:?}"),
        }
    }

    /// Runs one turn of the watcher over every buffer.
    fn sweep(ctx: &Ctx) {
        ctx.watch_files_turn(0);
    }

    fn text(ctx: &Ctx, name: &str) -> String {
        ctx.with_buffer(name, |buf| buf.text.to_string())
            .unwrap_or_default()
    }

    fn is_stale(ctx: &Ctx, name: &str) -> bool {
        ctx.with_buffer(name, |buf| buf.stale).unwrap_or(false)
    }

    /// Types INSERT into NAME's buffer the way a person would, through the
    /// real editing path: a real edit also moves the version, which is what
    /// the watcher's store step compares.
    fn dirty(ctx: &Ctx, name: &str, insert: &str, env: &Arc<Env<Ctx>>) {
        assert_eq!(
            ctx.get_current_buffer_name(),
            name,
            "this helper types into the current buffer"
        );
        let before = ctx.with_buffer(name, |buf| buf.version);
        run(&format!(r#"(insert "{insert}")"#), env, ctx);
        assert_ne!(
            ctx.with_buffer(name, |buf| buf.version),
            before,
            "an edit has to bump the version, or half these tests check nothing"
        );
    }

    // ----------------------------------------------------------------
    // The comparison, on its own
    // ----------------------------------------------------------------

    #[test]
    fn nothing_recorded_is_not_the_same_as_changed() {
        // A buffer that was never stamped has not been *seen* to differ from
        // anything. Reading "I do not know" as "it changed" would reload a
        // buffer on the strength of never having looked at it.
        let stamp = FileStamp {
            modified: Some(SystemTime::UNIX_EPOCH),
            len: 3,
        };
        assert_eq!(compare(None, Some(stamp)), OnDisk::Unknown);
        assert_eq!(compare(None, None), OnDisk::Unknown);
    }

    #[test]
    fn a_timestamp_that_went_backwards_still_counts_as_changed() {
        // `git checkout` restores older timestamps, `touch -d` writes whatever
        // it is told, and a corrected clock disagrees with itself. "Newer than
        // mine" is a question about two clocks; "different" is a question the
        // filesystem can answer.
        let recorded = FileStamp {
            modified: Some(SystemTime::UNIX_EPOCH + Duration::from_secs(1000)),
            len: 10,
        };
        let older = FileStamp {
            modified: Some(SystemTime::UNIX_EPOCH + Duration::from_secs(500)),
            len: 10,
        };
        assert_eq!(compare(Some(recorded), Some(older)), OnDisk::Changed);
    }

    #[test]
    fn a_same_second_write_is_caught_by_the_length() {
        // The narrow case a timestamp alone misses: a write inside the
        // filesystem's granularity. Recording the length alongside is what
        // shrinks it to "same second *and* same byte count".
        let recorded = FileStamp {
            modified: Some(SystemTime::UNIX_EPOCH),
            len: 10,
        };
        let same_time = FileStamp {
            modified: Some(SystemTime::UNIX_EPOCH),
            len: 11,
        };
        assert_eq!(compare(Some(recorded), Some(same_time)), OnDisk::Changed);
    }

    #[test]
    fn a_file_that_is_gone_says_so_rather_than_saying_changed() {
        let recorded = FileStamp {
            modified: Some(SystemTime::UNIX_EPOCH),
            len: 10,
        };
        assert_eq!(compare(Some(recorded), None), OnDisk::Gone);
    }

    // ----------------------------------------------------------------
    // A clean buffer follows the file
    // ----------------------------------------------------------------

    #[test]
    fn a_clean_buffer_is_reloaded_when_the_file_changes() {
        // The pleasant half: switch branches and the windows are already
        // showing the new text.
        let sandbox = Sandbox::new("reload");
        let path = sandbox.file("a.txt", "before");
        let (ctx, env) = editor();
        let name = open(&path, &env, &ctx);
        assert_eq!(text(&ctx, &name), "before");

        sandbox.rewrite("a.txt", "after");
        sweep(&ctx);
        assert_eq!(text(&ctx, &name), "after");
        assert!(!is_stale(&ctx, &name), "nothing to warn about");
    }

    #[test]
    fn an_unchanged_file_is_left_entirely_alone() {
        // The common case, and the one that must cost nothing: a sweep over a
        // file nobody touched must not bump the version, or the highlighter
        // would recolour every open buffer every three seconds.
        let sandbox = Sandbox::new("quiet");
        let path = sandbox.file("a.txt", "steady");
        let (ctx, env) = editor();
        let name = open(&path, &env, &ctx);
        let before = ctx.with_buffer(&name, |buf| buf.version);

        sweep(&ctx);
        sweep(&ctx);
        assert_eq!(ctx.with_buffer(&name, |buf| buf.version), before);
        assert!(!is_stale(&ctx, &name));
    }

    #[test]
    fn the_editors_own_save_is_not_mistaken_for_somebody_elses_write() {
        // The stamp has to be taken *after* writing, or every save looks like
        // an external change and the editor reports a conflict with itself.
        let sandbox = Sandbox::new("ownsave");
        let path = sandbox.file("a.txt", "one");
        let (ctx, env) = editor();
        let name = open(&path, &env, &ctx);
        dirty(&ctx, &name, "!", &env);
        run("(save-buffer)", &env, &ctx);
        let after_save = ctx.with_buffer(&name, |buf| buf.version);

        sweep(&ctx);
        assert!(!is_stale(&ctx, &name), "its own write is not a conflict");
        // The version, not the text. Without the stamp being retaken the
        // sweep sees a changed file and *reloads* it -- which lands the same
        // characters in the buffer and looks identical from the outside,
        // while having thrown away the undo history and re-run every
        // highlighter turn for a file nobody else touched.
        assert_eq!(
            ctx.with_buffer(&name, |buf| buf.version),
            after_save,
            "the sweep did something, and there was nothing to do"
        );
        assert_eq!(text(&ctx, &name), "!one");
    }

    fn is_modified(ctx: &Ctx, name: &str) -> bool {
        ctx.with_buffer(name, |buf| buf.is_modified)
            .unwrap_or(false)
    }

    #[test]
    fn undoing_a_reload_brings_back_the_text_before_it() {
        let sandbox = Sandbox::new("undo");
        let path = sandbox.file("a.txt", "before");
        let (ctx, env) = editor();
        let name = open(&path, &env, &ctx);

        sandbox.rewrite("a.txt", "after");
        sweep(&ctx);
        assert_eq!(text(&ctx, &name), "after");
        assert_eq!(ctx.get_echo_message(), format!("Reverted {name}"));

        run("(undo)", &env, &ctx);
        assert_eq!(
            text(&ctx, &name),
            "before",
            "the reload is one change, and undo takes it back"
        );
        assert!(
            is_modified(&ctx, &name),
            "what the buffer holds is no longer the file"
        );

        run("(redo)", &env, &ctx);
        assert_eq!(text(&ctx, &name), "after");
        assert!(!is_modified(&ctx, &name), "the file's text again");
    }

    // ----------------------------------------------------------------
    // A dirty buffer is never touched
    // ----------------------------------------------------------------

    #[test]
    fn a_modified_buffer_is_flagged_and_left_exactly_as_it_is() {
        // The half this whole tier exists for. A background job must never
        // decide to throw away unsaved work.
        let sandbox = Sandbox::new("dirty");
        let path = sandbox.file("a.txt", "before");
        let (ctx, env) = editor();
        let name = open(&path, &env, &ctx);
        dirty(&ctx, &name, "MINE ", &env);

        sandbox.rewrite("a.txt", "theirs");
        sweep(&ctx);
        assert_eq!(text(&ctx, &name), "MINE before", "untouched");
        assert!(is_stale(&ctx, &name), "but marked");
    }

    #[test]
    fn a_file_that_disappeared_does_not_empty_the_buffer() {
        // The text in front of the user is now the only copy there is, which
        // makes it more precious rather than less.
        let sandbox = Sandbox::new("gone");
        let path = sandbox.file("a.txt", "only copy");
        let (ctx, env) = editor();
        let name = open(&path, &env, &ctx);

        sandbox.remove("a.txt");
        sweep(&ctx);
        assert_eq!(text(&ctx, &name), "only copy");
        assert!(is_stale(&ctx, &name));
    }

    #[test]
    fn saving_a_stale_buffer_asks_before_it_overwrites() {
        // The moment the flag is for. Noticing the change did not prompt --
        // this is where it can still be stopped.
        let sandbox = Sandbox::new("conflict");
        let path = sandbox.file("a.txt", "before");
        let (ctx, env) = editor();
        let name = open(&path, &env, &ctx);
        dirty(&ctx, &name, "MINE ", &env);
        sandbox.rewrite("a.txt", "theirs");
        sweep(&ctx);

        run("(save-buffer)", &env, &ctx);
        assert_eq!(
            std::fs::read_to_string(&path).unwrap_or_default(),
            "theirs",
            "nothing was written while the question is up"
        );
        assert!(ctx.minibuffer_is_open(), "and a question is up");
    }

    #[test]
    fn confirming_the_overwrite_writes_and_clears_the_flag() {
        let sandbox = Sandbox::new("overwrite");
        let path = sandbox.file("a.txt", "before");
        let (ctx, env) = editor();
        let name = open(&path, &env, &ctx);
        dirty(&ctx, &name, "MINE ", &env);
        sandbox.rewrite("a.txt", "theirs");
        sweep(&ctx);

        run("(save-buffer)", &env, &ctx);
        ctx.with_current_buffer_mut(|buf| {
            for c in "yes".chars() {
                buf.text.insert(c);
            }
        });
        run("(minibuffer-confirm)", &env, &ctx);
        assert_eq!(
            std::fs::read_to_string(&path).unwrap_or_default(),
            "MINE before"
        );
        assert!(!is_stale(&ctx, &name));
    }

    #[test]
    fn a_clean_buffer_saves_without_being_asked_anything() {
        let sandbox = Sandbox::new("nofuss");
        let path = sandbox.file("a.txt", "before");
        let (ctx, env) = editor();
        let name = open(&path, &env, &ctx);
        dirty(&ctx, &name, "MINE ", &env);

        run("(save-buffer)", &env, &ctx);
        assert!(!ctx.minibuffer_is_open(), "no question");
        assert_eq!(
            std::fs::read_to_string(&path).unwrap_or_default(),
            "MINE before"
        );
    }

    // ----------------------------------------------------------------
    // revert-buffer
    // ----------------------------------------------------------------

    #[test]
    fn reverting_a_clean_buffer_just_reads_the_file() {
        let sandbox = Sandbox::new("revert-clean");
        let path = sandbox.file("a.txt", "before");
        let (ctx, env) = editor();
        let name = open(&path, &env, &ctx);
        sandbox.rewrite("a.txt", "after");

        run("(revert-buffer)", &env, &ctx);
        assert!(!ctx.minibuffer_is_open(), "nothing to lose, nothing to ask");
        assert_eq!(text(&ctx, &name), "after");
    }

    /// Counts the runs of `after-revert-hook`, and remembers the buffer that
    /// was current and its text at the last one.
    const COUNT_REVERTS: &str = r#"(setq reverts 0)
        (defun note-revert ()
          (setq reverts (+ reverts 1))
          (setq reverted (list (current-buffer) (buffer-string))))
        (add-hook nil "after-revert-hook" 'note-revert)"#;

    #[test]
    fn reverting_runs_after_revert_hook_with_the_buffer_current_and_its_new_text() {
        let sandbox = Sandbox::new("revert-hook");
        let path = sandbox.file("a.txt", "before");
        let (ctx, env) = editor();
        let name = open(&path, &env, &ctx);
        run(COUNT_REVERTS, &env, &ctx);
        sandbox.rewrite("a.txt", "after");

        run("(revert-buffer)", &env, &ctx);
        assert_eq!(run("reverts", &env, &ctx), LispExp::number(1.0));
        assert_eq!(
            run("reverted", &env, &ctx),
            run(&format!("(list {name:?} \"after\")"), &env, &ctx)
        );
    }

    #[test]
    fn the_hooks_of_the_buffers_modes_run_before_those_of_every_mode() {
        let sandbox = Sandbox::new("revert-hook-order");
        let path = sandbox.file("a.txt", "before");
        let (ctx, env) = editor();
        open(&path, &env, &ctx);
        run(
            r#"(setq order nil)
               (make-minor-mode 'one-mode "One")
               (minor-mode-on 'one-mode)
               (defun in-major () (setq order (cons 'major order)))
               (defun in-minor () (setq order (cons 'minor order)))
               (defun in-every () (setq order (cons 'every order)))
               (add-hook nil "after-revert-hook" 'in-every)
               (add-hook 'one-mode "after-revert-hook" 'in-minor)
               (add-hook 'fundamental-mode "after-revert-hook" 'in-major)
               (revert-buffer)"#,
            &env,
            &ctx,
        );
        assert_eq!(
            run("(reverse order)", &env, &ctx),
            run("'(major minor every)", &env, &ctx)
        );
    }

    #[test]
    fn a_revert_that_cannot_read_the_file_runs_no_hook() {
        let sandbox = Sandbox::new("revert-hook-missing");
        let path = sandbox.file("a.txt", "before");
        let (ctx, env) = editor();
        open(&path, &env, &ctx);
        run(COUNT_REVERTS, &env, &ctx);
        sandbox.remove("a.txt");

        run("(revert-buffer)", &env, &ctx);
        assert_eq!(run("reverts", &env, &ctx), LispExp::number(0.0));
    }

    #[test]
    fn the_revert_question_names_the_file_not_its_path() {
        let sandbox = Sandbox::new("revert-question");
        let path = sandbox.file("a.txt", "before");
        let (ctx, env) = editor();
        open(&path, &env, &ctx);
        run("(insert \"mine \")", &env, &ctx);

        run("(revert-buffer)", &env, &ctx);

        let asked = ctx
            .snapshot(&env, 80, 24)
            .views
            .into_iter()
            .find(|view| view.buffer_name == "*Minibuffer*")
            .and_then(|view| view.title)
            .expect("a question");
        assert_eq!(asked, "Discard your changes and reread a.txt? (yes or no)");
    }

    #[test]
    fn a_revert_declined_runs_no_hook_and_one_accepted_runs_it() {
        let sandbox = Sandbox::new("revert-hook-asked");
        let path = sandbox.file("a.txt", "before");
        let (ctx, env) = editor();
        open(&path, &env, &ctx);
        run(COUNT_REVERTS, &env, &ctx);
        run("(insert \"mine \")", &env, &ctx);

        run("(revert-buffer)", &env, &ctx);
        assert!(ctx.minibuffer_is_open());
        assert_eq!(run("reverts", &env, &ctx), LispExp::number(0.0));
        run("(minibuffer-cancel)", &env, &ctx);
        assert_eq!(run("reverts", &env, &ctx), LispExp::number(0.0));

        run("(revert-buffer)", &env, &ctx);
        ctx.with_current_buffer_mut(|buf| {
            for c in "yes".chars() {
                buf.text.insert(c);
            }
        });
        run("(minibuffer-confirm)", &env, &ctx);
        assert_eq!(run("reverts", &env, &ctx), LispExp::number(1.0));
    }

    #[test]
    fn a_revert_in_the_background_runs_the_hook_once_the_text_is_in() {
        let sandbox = Sandbox::new("revert-hook-async");
        let path = sandbox.file("a.txt", "before");
        let (ctx, env) = editor();
        let name = open(&path, &env, &ctx);
        run(COUNT_REVERTS, &env, &ctx);
        sandbox.rewrite("a.txt", "after");

        run("(revert-buffer-async)", &env, &ctx);
        crate::tests::file_io_tests::settle(&ctx, &env);
        assert_eq!(text(&ctx, &name), "after");
        assert_eq!(run("reverts", &env, &ctx), LispExp::number(1.0));
    }

    #[test]
    fn a_file_reloaded_by_the_watcher_runs_the_hook_in_its_buffer() {
        let sandbox = Sandbox::new("revert-hook-watcher");
        let path = sandbox.file("a.txt", "before");
        let (ctx, env) = editor();
        let name = open(&path, &env, &ctx);
        run(COUNT_REVERTS, &env, &ctx);
        run(r#"(switch-to-buffer "*scratch*")"#, &env, &ctx);
        sandbox.rewrite("a.txt", "after");

        // Every buffer in turn, two a turn: *scratch* has no file to check.
        for from in 0..2 {
            ctx.watch_files_async_turn(from, None, DEFAULT_WATCH_INTERVAL);
            crate::tests::file_io_tests::settle(&ctx, &env);
        }
        assert_eq!(text(&ctx, &name), "after");
        assert_eq!(run("reverts", &env, &ctx), LispExp::number(1.0));
        assert_eq!(
            run("reverted", &env, &ctx),
            run(&format!("(list {name:?} \"after\")"), &env, &ctx)
        );
        assert_eq!(ctx.get_current_buffer_name(), "*scratch*");
    }

    #[test]
    fn a_file_the_watcher_only_marks_stale_runs_no_hook() {
        let sandbox = Sandbox::new("revert-hook-stale");
        let path = sandbox.file("a.txt", "before");
        let (ctx, env) = editor();
        open(&path, &env, &ctx);
        run(COUNT_REVERTS, &env, &ctx);
        run("(insert \"mine \")", &env, &ctx);
        sandbox.rewrite("a.txt", "after");

        for from in 0..2 {
            ctx.watch_files_async_turn(from, None, DEFAULT_WATCH_INTERVAL);
            crate::tests::file_io_tests::settle(&ctx, &env);
        }
        assert_eq!(run("reverts", &env, &ctx), LispExp::number(0.0));
    }

    #[test]
    fn reverting_a_modified_buffer_asks_first() {
        let sandbox = Sandbox::new("revert-dirty");
        let path = sandbox.file("a.txt", "before");
        let (ctx, env) = editor();
        let name = open(&path, &env, &ctx);
        dirty(&ctx, &name, "MINE ", &env);

        run("(revert-buffer)", &env, &ctx);
        assert!(ctx.minibuffer_is_open());
        assert_eq!(text(&ctx, &name), "MINE before", "not yet");

        ctx.with_current_buffer_mut(|buf| {
            for c in "yes".chars() {
                buf.text.insert(c);
            }
        });
        run("(minibuffer-confirm)", &env, &ctx);
        assert_eq!(text(&ctx, &name), "before");
    }

    #[test]
    fn declining_the_revert_keeps_the_edits() {
        let sandbox = Sandbox::new("revert-no");
        let path = sandbox.file("a.txt", "before");
        let (ctx, env) = editor();
        let name = open(&path, &env, &ctx);
        dirty(&ctx, &name, "MINE ", &env);

        run("(revert-buffer)", &env, &ctx);
        ctx.with_current_buffer_mut(|buf| {
            for c in "no".chars() {
                buf.text.insert(c);
            }
        });
        run("(minibuffer-confirm)", &env, &ctx);
        assert_eq!(text(&ctx, &name), "MINE before");
    }

    #[test]
    fn reverting_clears_the_stale_flag() {
        let sandbox = Sandbox::new("revert-clears");
        let path = sandbox.file("a.txt", "before");
        let (ctx, env) = editor();
        let name = open(&path, &env, &ctx);
        dirty(&ctx, &name, "MINE ", &env);
        sandbox.rewrite("a.txt", "theirs");
        sweep(&ctx);
        assert!(is_stale(&ctx, &name));

        run("(revert-buffer--reread)", &env, &ctx);
        assert_eq!(text(&ctx, &name), "theirs");
        assert!(!is_stale(&ctx, &name));
    }

    #[test]
    fn undoing_a_revert_brings_back_the_edits_it_discarded() {
        let sandbox = Sandbox::new("revert-undo");
        let path = sandbox.file("a.txt", "before");
        let (ctx, env) = editor();
        let name = open(&path, &env, &ctx);
        dirty(&ctx, &name, "MINE ", &env);
        sandbox.rewrite("a.txt", "theirs");

        run("(revert-buffer--reread)", &env, &ctx);
        assert_eq!(text(&ctx, &name), "theirs");
        assert!(!is_modified(&ctx, &name));

        run("(undo)", &env, &ctx);
        assert_eq!(text(&ctx, &name), "MINE before", "the edits are back");
        assert!(is_modified(&ctx, &name), "and they are not in the file");

        run("(undo)", &env, &ctx);
        assert_eq!(
            text(&ctx, &name),
            "before",
            "the history before the revert is still there"
        );
    }

    // ----------------------------------------------------------------
    // Where point ends up
    //
    // A reload replaces the text wholesale, and a fresh text starts with its
    // cursor at the top, so a reload that asked where point was after
    // swapping the text in would send every reader back to line one. These
    // pin the promise: same line and column, clamped to the new text.
    // ----------------------------------------------------------------

    fn point(ctx: &Ctx, name: &str) -> (usize, usize) {
        ctx.with_buffer(name, |buf| buf.text.cursor_pos())
            .expect("the buffer exists")
    }

    fn put_point(ctx: &Ctx, name: &str, line: usize, column: usize) {
        ctx.with_buffer_mut(name, |buf| buf.text.cursor_move(line, column));
        assert_eq!(point(ctx, name), (line, column), "the test's own setup");
    }

    #[test]
    fn a_reload_keeps_point_where_it_was() {
        let sandbox = Sandbox::new("point-kept");
        let path = sandbox.file("a.txt", "zero\none\ntwo\nthree\n");
        let (ctx, env) = editor();
        let name = open(&path, &env, &ctx);
        put_point(&ctx, &name, 2, 2);

        sandbox.rewrite("a.txt", "ZERO\nONE\nTWO\nTHREE\n");
        sweep(&ctx);
        assert_eq!(text(&ctx, &name), "ZERO\nONE\nTWO\nTHREE\n");
        assert_eq!(point(&ctx, &name), (2, 2), "not back at the top");
    }

    #[test]
    fn a_reload_keeps_the_line_when_text_above_it_changed_length() {
        // The usual shape of an edit made elsewhere: something above point
        // grew. Same line and column is where the reader was; the same offset
        // would be somewhere on the line before.
        let sandbox = Sandbox::new("point-line");
        let path = sandbox.file("a.txt", "a\nb\nc\nd\n");
        let (ctx, env) = editor();
        let name = open(&path, &env, &ctx);
        put_point(&ctx, &name, 3, 0);

        sandbox.rewrite("a.txt", "a much longer first line\nb\nc\nd\n");
        sweep(&ctx);
        assert_eq!(point(&ctx, &name), (3, 0));
    }

    #[test]
    fn a_reload_clamps_a_column_past_the_end_of_its_now_shorter_line() {
        let sandbox = Sandbox::new("point-column");
        let path = sandbox.file("a.txt", "zero\na long line here\ntwo\n");
        let (ctx, env) = editor();
        let name = open(&path, &env, &ctx);
        put_point(&ctx, &name, 1, 12);

        sandbox.rewrite("a.txt", "zero\nshort\ntwo\n");
        sweep(&ctx);
        assert_eq!(point(&ctx, &name), (1, 5), "the end of that line");
    }

    #[test]
    fn a_reload_that_shortened_the_file_past_point_lands_at_its_end() {
        let sandbox = Sandbox::new("point-end");
        let path = sandbox.file("a.txt", "0\n1\n2\n3\n4\n5\n");
        let (ctx, env) = editor();
        let name = open(&path, &env, &ctx);
        put_point(&ctx, &name, 5, 1);

        sandbox.rewrite("a.txt", "0\n1");
        sweep(&ctx);
        let end = ctx.with_buffer(&name, |buf| buf.text.len()).unwrap();
        assert_eq!(
            ctx.with_buffer(&name, |buf| buf.text.cursor_pos_1d())
                .unwrap(),
            end,
            "saturated to the end, not reset to the start"
        );
    }

    #[test]
    fn revert_buffer_keeps_point_where_it_was() {
        // The same promise by the deliberate path, which shares the
        // mechanism but not the call site.
        let sandbox = Sandbox::new("point-revert");
        let path = sandbox.file("a.txt", "zero\none\ntwo\n");
        let (ctx, env) = editor();
        let name = open(&path, &env, &ctx);
        put_point(&ctx, &name, 1, 2);
        sandbox.rewrite("a.txt", "ZERO\nONE\nTWO\n");

        run("(revert-buffer)", &env, &ctx);
        assert_eq!(text(&ctx, &name), "ZERO\nONE\nTWO\n");
        assert_eq!(point(&ctx, &name), (1, 2));
    }

    // ----------------------------------------------------------------
    // The window between reading the file and using what was read
    // ----------------------------------------------------------------

    #[test]
    fn a_buffer_typed_into_while_the_file_was_being_read_is_not_reloaded() {
        // The race the whole plan/store split exists to make testable. The
        // check decides to reload a clean buffer, the file is read with no
        // lock held -- and in that window the user types. Storing the result
        // anyway would throw away what they just wrote, from a background
        // thread, with no warning: the exact loss this tier of work is about.
        let sandbox = Sandbox::new("race");
        let path = sandbox.file("a.txt", "before");
        let (ctx, env) = editor();
        let name = open(&path, &env, &ctx);

        sandbox.rewrite("a.txt", "theirs");
        // Decided while the buffer is still clean, so the verdict is "reload".
        let check = ctx.file_check_for(&name).expect("a change to act on");
        // ... and then the user types, as they are entitled to.
        dirty(&ctx, &name, "MINE ", &env);
        ctx.store_file_check(check);

        assert_eq!(
            text(&ctx, &name),
            "MINE before",
            "what was typed in the window survived"
        );
        assert!(is_stale(&ctx, &name), "and the conflict is recorded");
    }

    #[test]
    fn a_buffer_edited_and_saved_in_the_window_is_not_reloaded_either() {
        // Same window, but the buffer comes out of it *clean* -- so
        // `is_modified` alone would not catch it. The version is what does:
        // this is no longer the buffer the check looked at.
        let sandbox = Sandbox::new("race-saved");
        let path = sandbox.file("a.txt", "before");
        let (ctx, env) = editor();
        let name = open(&path, &env, &ctx);

        sandbox.rewrite("a.txt", "theirs");
        let check = ctx.file_check_for(&name).expect("a change to act on");
        dirty(&ctx, &name, "MINE ", &env);
        run("(save-buffer)", &env, &ctx);
        // The save answered the conflict question, so the buffer is clean and
        // unflagged -- and the stale check is still holding text from before
        // any of that.
        ctx.with_current_buffer_mut(|buf| buf.stale = false);
        ctx.store_file_check(check);

        assert_eq!(text(&ctx, &name), "MINE before");
    }

    #[test]
    fn a_check_that_is_still_true_is_applied() {
        // The other side of the guard: nothing happened in the window, so the
        // reload goes ahead. Without this the two tests above would pass
        // against a store step that never did anything.
        let sandbox = Sandbox::new("race-quiet");
        let path = sandbox.file("a.txt", "before");
        let (ctx, env) = editor();
        let name = open(&path, &env, &ctx);

        sandbox.rewrite("a.txt", "theirs");
        let check = ctx.file_check_for(&name).expect("a change to act on");
        ctx.store_file_check(check);
        assert_eq!(text(&ctx, &name), "theirs");
    }

    // ----------------------------------------------------------------
    // Scope and switches
    // ----------------------------------------------------------------

    #[test]
    fn a_buffer_visiting_no_file_is_passed_over() {
        let sandbox = Sandbox::new("nofile");
        let _ = sandbox.file("unused.txt", "x");
        let (ctx, _env) = editor();
        ctx.with_current_buffer_mut(|buf| {
            buf.text.insert('x');
            buf.is_modified = true;
        });

        sweep(&ctx);
        assert!(!is_stale(&ctx, "*scratch*"));
    }

    #[test]
    fn a_turn_looks_at_a_bounded_number_of_files() {
        // The bound is what keeps one hung filesystem from putting every open
        // file between the user and their next colour update. The cursor comes
        // back so the next turn carries on where this one stopped.
        let (ctx, _env) = editor();
        let (next, looked_at) = ctx.watch_files_turn(0);
        assert!(
            next <= crate::jobs::watcher::FILES_PER_TURN,
            "a turn advanced the cursor by more than its batch: {next}"
        );
        assert!(looked_at <= crate::jobs::watcher::FILES_PER_TURN);
    }

    // ----------------------------------------------------------------
    // On its own schedule
    // ----------------------------------------------------------------

    /// Runs SPAN of the editor's work, moving the clock for it rather than
    /// waiting.
    fn wait(ctx: &Ctx, env: &Arc<Env<Ctx>>, span: Duration) {
        ctx.work().run_for(ctx, span);
        crate::tests::file_io_tests::settle(ctx, env);
    }

    fn looks(ctx: &Ctx) -> u64 {
        ctx.work()
            .jobs()
            .iter()
            .find(|job| job.name == "file-watcher")
            .map(|job| job.steps)
            .expect("the editor runs a file watcher")
    }

    #[test]
    fn the_watcher_looks_on_its_own_every_interval() {
        let sandbox = Sandbox::new("own-schedule");
        let path = sandbox.file("a.txt", "before");
        let (ctx, env) = editor();
        let name = open(&path, &env, &ctx);
        sandbox.rewrite("a.txt", "after");

        wait(&ctx, &env, Duration::from_millis(2900));
        assert_eq!(
            text(&ctx, &name),
            "before",
            "its first look is three seconds in"
        );
        wait(&ctx, &env, Duration::from_millis(200));
        assert_eq!(text(&ctx, &name), "after");
    }

    #[test]
    fn a_changed_interval_counts_from_the_next_look() {
        // Read at every step, so that setting it, in init.lisp or later,
        // counts from the next look.
        let (ctx, env) = editor();
        run("(setq watch-file-interval 10)", &env, &ctx);
        wait(&ctx, &env, Duration::from_millis(3100));
        assert_eq!(looks(&ctx), 1, "the first, at the interval it started with");
        wait(&ctx, &env, Duration::from_millis(9800));
        assert_eq!(looks(&ctx), 1, "then ten seconds, not three");
        wait(&ctx, &env, Duration::from_millis(200));
        assert_eq!(looks(&ctx), 2);
    }

    #[test]
    fn a_buffer_with_auto_revert_mode_off_is_left_alone_until_it_is_on_again() {
        let sandbox = Sandbox::new("parked");
        let path = sandbox.file("a.txt", "before");
        let (ctx, env) = editor();
        let name = open(&path, &env, &ctx);
        run("(auto-revert-mode -1)", &env, &ctx);
        sandbox.rewrite("a.txt", "after");

        wait(&ctx, &env, Duration::from_secs(7));
        assert_eq!(
            text(&ctx, &name),
            "before",
            "with the mode off, its file is not looked at"
        );
        run("(auto-revert-mode 1)", &env, &ctx);
        wait(&ctx, &env, Duration::from_secs(4));
        assert_eq!(text(&ctx, &name), "after", "and with it on again, it is");
    }

    #[test]
    fn auto_revert_mode_is_one_buffers() {
        let sandbox = Sandbox::new("one-buffer");
        let off = sandbox.file("off.txt", "before");
        let on = sandbox.file("on.txt", "before");
        let (ctx, env) = editor();
        let off = open(&off, &env, &ctx);
        run("(auto-revert-mode -1)", &env, &ctx);
        let on = open(&on, &env, &ctx);
        sandbox.rewrite("off.txt", "after");
        sandbox.rewrite("on.txt", "after");

        sweep(&ctx);
        assert_eq!(text(&ctx, &off), "before");
        assert!(!is_stale(&ctx, &off), "not even marked");
        assert_eq!(text(&ctx, &on), "after");
    }

    #[test]
    fn a_modified_buffer_with_the_mode_off_is_not_marked_and_its_save_still_stops() {
        let sandbox = Sandbox::new("off-save");
        let path = sandbox.file("a.txt", "before");
        let (ctx, env) = editor();
        let name = open(&path, &env, &ctx);
        run("(auto-revert-mode -1)", &env, &ctx);
        dirty(&ctx, &name, "MINE ", &env);
        sandbox.rewrite("a.txt", "theirs");

        sweep(&ctx);
        assert!(!is_stale(&ctx, &name));
        run("(save-buffer)", &env, &ctx);
        assert_eq!(
            std::fs::read_to_string(&path).unwrap_or_default(),
            "theirs",
            "the save itself compares the file with what was read"
        );
    }

    #[test]
    fn an_editor_without_the_module_watches_no_file() {
        let sandbox = Sandbox::new("no-module");
        let path = sandbox.file("a.txt", "before");
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        let name = open(&path, &env, &ctx);
        sandbox.rewrite("a.txt", "after");

        sweep(&ctx);
        assert_eq!(text(&ctx, &name), "before");
    }

    #[test]
    fn an_interval_too_long_for_the_clock_does_not_stop_the_watcher() {
        // A number Lisp accepts and a `Duration` cannot hold, read at a step:
        // a very long time, not a panic.
        let (ctx, env) = editor();
        run(
            "(setq watch-file-interval 100000000000000000000000000)",
            &env,
            &ctx,
        );
        assert!(
            matches!(run("watch-file-interval", &env, &ctx), LispExp::Number(n) if n > 1e25),
            "the setting really is a number that large"
        );
        wait(&ctx, &env, Duration::from_millis(3100));
        assert_eq!(
            looks(&ctx),
            1,
            "it looked, and is still there to look again"
        );
        assert!(
            !ctx.get_logs()
                .iter()
                .any(|line| line.contains("[BKG] panic")),
            "{:?}",
            ctx.get_logs()
        );
    }

    // ----------------------------------------------------------------
    // On another machine
    // ----------------------------------------------------------------

    /// How long the agent may take to say hello, and anything to come, at
    /// most: the first of the run waits for the hash of this test's
    /// executable.
    const DEADLINE: Duration = Duration::from_secs(120);

    /// How often the agent looks at a file watched.
    const EVERY: Duration = Duration::from_millis(10);

    /// Starts BODY on a thread of its own, with a stop no one raises.
    fn spawn(name: &str, body: Body) -> bool {
        std::thread::Builder::new()
            .name(name.to_string())
            .spawn(move || body(&Stop::default()))
            .is_ok()
    }

    /// Serves an agent in a thread, on two pipes, and connects CTX's
    /// `/ssh:dev:` to it, once it has said hello: a machine whose files are
    /// this one's.
    fn connect(ctx: &Ctx) -> Arc<Connection> {
        let (agent_in, output) = std::io::pipe().expect("a pipe");
        let (input, agent_out) = std::io::pipe().expect("a pipe");
        std::thread::spawn(move || serve_agent(agent_in, agent_out));
        let connection = Connection::over(
            "agent",
            input,
            output,
            std::io::empty(),
            || {},
            &spawn,
            |_| {},
        )
        .expect("a connection");
        connection.ready(DEADLINE).expect("a hello");
        let connection = Arc::new(connection);
        ctx.connected("/ssh:dev:", connection.clone());
        connection
    }

    /// Runs a turn of the watcher from each buffer, the agent looking every
    /// `EVERY`, and settles what it started.
    fn turn(ctx: &Ctx, env: &Arc<Env<Ctx>>) {
        for from in 0..ctx.buffer_names().len() {
            ctx.watch_files_async_turn(from, None, EVERY);
        }
        crate::tests::file_io_tests::settle(ctx, env);
    }

    /// Ticks the editor until DONE says so, at most `DEADLINE`.
    fn until(ctx: &Ctx, env: &Arc<Env<Ctx>>, what: &str, done: impl Fn() -> bool) {
        let deadline = Instant::now() + DEADLINE;
        while !done() {
            assert!(Instant::now() < deadline, "{what}: never");
            ctx.tick(env);
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn a_remote_file_changed_over_there_is_reloaded_when_its_watch_hears_it() {
        let sandbox = Sandbox::new("remote-reload");
        let path = sandbox.file("a.txt", "before");
        let (ctx, env) = editor();
        let connection = connect(&ctx);
        let name = open(&format!("/ssh:dev:{path}"), &env, &ctx);
        // The first turn starts the watch, and has nothing to act on.
        turn(&ctx, &env);
        assert_eq!(text(&ctx, &name), "before");

        sandbox.rewrite("a.txt", "after");
        until(&ctx, &env, "the reload", || {
            turn(&ctx, &env);
            text(&ctx, &name) == "after"
        });
        assert!(!is_stale(&ctx, &name));
        assert!(!is_modified(&ctx, &name));
        connection.close();
    }

    #[test]
    fn a_remote_file_that_does_not_change_is_asked_nothing_and_unwatched_with_its_buffer() {
        let sandbox = Sandbox::new("remote-quiet");
        let path = sandbox.file("a.txt", "still");
        let (ctx, env) = editor();
        let connection = connect(&ctx);
        let sent = || connection.bytes().1;
        let name = open(&format!("/ssh:dev:{path}"), &env, &ctx);
        let before = sent();
        turn(&ctx, &env);
        until(&ctx, &env, "the watch", || sent() > before);

        // The agent looks a score of times; each turn forgets what the
        // connection keeps, so that a `stat` would be a request.
        let watching = sent();
        let quiet = Instant::now() + EVERY * 20;
        while Instant::now() < quiet {
            connection.cache.forget_all();
            turn(&ctx, &env);
        }
        assert_eq!(sent(), watching, "a turn asks nothing");
        assert_eq!(text(&ctx, &name), "still");

        // The buffer goes, and its watch with it.
        assert!(ctx.close_buffer(&name, &env));
        until(&ctx, &env, "the unwatch", || sent() > watching);
        connection.close();
    }
}
