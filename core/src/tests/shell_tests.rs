//! Running a shell command, and reading its output back. These spawn real
//! processes, since a mock of the spawning would check only that the mock
//! was called; `settle` polls rather than sleeping a fixed time, so they are
//! as fast as the machine allows and do not fail on a slow one.
//!
//! Design: `doc/architettura-editor.typ, <comandi-shell>`.
#[cfg(test)]
mod tests {
    use crate::buffer::gap_buffer::GapBuffer;
    use crate::editor::{EditorState, create_global_env};
    use crate::ui::Color;
    use crate::{KeyCode, KeyEvent, KeyModifiers};
    use risp::{Env, EvalError, LispExp, Parser, eval};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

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
        for source in [
            include_str!("../../lisp/base/commands.lisp"),
            include_str!("../../lisp/base/debug.lisp"),
            include_str!("../../lisp/features/shell.lisp"),
        ] {
            eval_str(source, &env, &ctx).expect("loading the shipped lisp");
        }
        (ctx, env)
    }

    /// Wait until every running command has finished, or give up.
    ///
    /// Polling the editor's own count rather than sleeping a guessed interval:
    /// the count is the thing the renderer consults too, so a test that waits
    /// on it waits for exactly what the editor considers "still working".
    fn settle(ctx: &Ctx) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while ctx.shell_commands_running() > 0 {
            assert!(
                Instant::now() < deadline,
                "a shell command did not finish within ten seconds"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn text_of(ctx: &Ctx, name: &str) -> String {
        ctx.with_buffer(name, |b| b.text.to_string())
            .unwrap_or_else(|| panic!("no buffer called {name}"))
    }

    fn started(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> String {
        match run(src, env, ctx) {
            LispExp::String(name) => name.to_string(),
            other => panic!("expected a buffer name, got {other:?}"),
        }
    }

    // ----------------------------------------------------------------
    // shell-command-end-functions
    // ----------------------------------------------------------------

    /// An editor whose shell-command-end-functions records each call in
    /// `ended`, newest last, with the last line of the output as it was then.
    fn listening() -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = editor();
        run(
            r#"(setq ended nil)
               (defun probe-ended (buffer status)
                 (let ((text (with-current-buffer buffer (lambda () (buffer-string)))))
                   (setq ended (append ended (list (list buffer status text))))))
               (add-hook nil "shell-command-end-functions" 'probe-ended)"#,
            &env,
            &ctx,
        );
        (ctx, env)
    }

    /// Runs the calls owed until `ended` holds COUNT calls, or fails.
    fn ended_after(count: usize, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> LispExp<Ctx> {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            ctx.run_owed_callbacks(env);
            let ended = run("ended", env, ctx);
            if ended.iter().count() >= count {
                return ended;
            }
            assert!(Instant::now() < deadline, "the hook did not run: {ended:?}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[cfg(unix)]
    #[test]
    fn the_end_of_a_command_runs_the_hook_with_its_output_and_status() {
        let (ctx, env) = listening();
        let name = started(r#"(shell-command-start "echo hi; exit 3")"#, &env, &ctx);
        settle(&ctx);
        let ended = ended_after(1, &env, &ctx);
        assert_eq!(
            run("(list (car (car ended)) (nth 1 (car ended)))", &env, &ctx),
            run(&format!(r#"(list "{name}" '(exit 3))"#), &env, &ctx)
        );
        // Run once the trailer is in: the buffer is as it stays.
        let seen = run("(nth 2 (car ended))", &env, &ctx);
        assert!(
            matches!(&seen, LispExp::String(text) if text.ends_with("--- exited 3 ---\n")),
            "{seen:?} in {ended:?}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_command_stopped_runs_the_hook_with_killed() {
        let (ctx, env) = listening();
        let name = started(r#"(shell-command-start "sleep 30")"#, &env, &ctx);
        run(&format!(r#"(stop-worker "{name}")"#), &env, &ctx);
        settle(&ctx);
        ended_after(1, &env, &ctx);
        assert_eq!(
            run("(nth 1 (car ended))", &env, &ctx),
            LispExp::symbol("killed".into())
        );
    }

    #[test]
    fn a_commands_output_reaches_its_buffer() {
        let (ctx, env) = editor();
        let name = started(r#"(shell-command-start "echo hello")"#, &env, &ctx);
        settle(&ctx);
        assert!(
            text_of(&ctx, &name).contains("hello"),
            "got {:?}",
            text_of(&ctx, &name)
        );
    }

    #[test]
    fn the_command_is_echoed_at_the_top() {
        let (ctx, env) = editor();
        let name = started(r#"(shell-command-start "echo hi")"#, &env, &ctx);
        settle(&ctx);
        assert!(text_of(&ctx, &name).starts_with("$ echo hi\n"));
    }

    #[test]
    fn a_successful_command_says_it_exited_zero() {
        let (ctx, env) = editor();
        let name = started(r#"(shell-command-start "true")"#, &env, &ctx);
        settle(&ctx);
        assert!(
            text_of(&ctx, &name).contains("--- exited 0 ---"),
            "got {:?}",
            text_of(&ctx, &name)
        );
    }

    #[test]
    fn a_failing_command_reports_its_status() {
        // Without this you cannot tell a command that produced no output from
        // one that failed before producing any.
        let (ctx, env) = editor();
        let name = started(r#"(shell-command-start "exit 3")"#, &env, &ctx);
        settle(&ctx);
        assert!(
            text_of(&ctx, &name).contains("--- exited 3 ---"),
            "got {:?}",
            text_of(&ctx, &name)
        );
    }

    #[test]
    fn standard_error_is_kept_and_shown() {
        let (ctx, env) = editor();
        let name = started(r#"(shell-command-start "echo problem >&2")"#, &env, &ctx);
        settle(&ctx);
        assert!(
            text_of(&ctx, &name).contains("problem"),
            "a failure message must not be dropped, got {:?}",
            text_of(&ctx, &name)
        );
    }

    #[test]
    fn the_command_goes_to_a_shell_so_pipes_work() {
        // The whole value of `M-!` is that what you type is what you would
        // have typed at a prompt. Splitting on spaces here would make this
        // three arguments to `echo`.
        let (ctx, env) = editor();
        let name = started(
            r#"(shell-command-start "echo one two three | tr ' ' '-'")"#,
            &env,
            &ctx,
        );
        settle(&ctx);
        assert!(
            text_of(&ctx, &name).contains("one-two-three"),
            "got {:?}",
            text_of(&ctx, &name)
        );
    }

    #[test]
    fn quoting_survives_the_way_it_would_at_a_prompt() {
        let (ctx, env) = editor();
        let name = started(r#"(shell-command-start "echo 'two words'")"#, &env, &ctx);
        settle(&ctx);
        assert!(text_of(&ctx, &name).contains("two words"));
    }

    #[test]
    fn the_output_buffer_is_read_only() {
        let (ctx, env) = editor();
        let name = started(r#"(shell-command-start "echo x")"#, &env, &ctx);
        settle(&ctx);
        let before = text_of(&ctx, &name);
        run(
            &format!(r#"(switch-to-buffer "{name}") (goto-char 0) (insert "typed")"#),
            &env,
            &ctx,
        );
        assert_eq!(
            text_of(&ctx, &name),
            before,
            "nobody types into a transcript"
        );
    }

    #[test]
    fn a_second_command_gets_a_buffer_of_its_own() {
        // One buffer between two commands would interleave their lines into
        // something neither of them said. The first is still running when
        // the second starts: one that has ended gives its buffer up.
        let (ctx, env) = editor();
        let first = started(
            r#"(shell-command-start "echo first; sleep 0.5")"#,
            &env,
            &ctx,
        );
        let second = started(r#"(shell-command-start "echo second")"#, &env, &ctx);
        assert_ne!(first, second);
        settle(&ctx);
        assert!(text_of(&ctx, &first).contains("first"));
        assert!(text_of(&ctx, &second).contains("second"));
        assert!(!text_of(&ctx, &first).contains("second"));
    }

    #[test]
    fn the_editor_knows_while_a_command_is_running() {
        // What keeps the renderer waking up. Without it the output would sit
        // in the buffer unseen until some key was pressed.
        let (ctx, env) = editor();
        assert!(run("(shell-command-running-p)", &env, &ctx).is_nil());
        // A command that lasts. `echo` could be over before the question
        // below was asked, and on a loaded machine about once in a hundred
        // runs it was: the count had gone up and come down again.
        started(r#"(shell-command-start "sleep 0.5")"#, &env, &ctx);
        // Counted before the thread starts, so this is true the instant the
        // primitive returns rather than once the thread gets going.
        assert!(!run("(shell-command-running-p)", &env, &ctx).is_nil());
        settle(&ctx);
        assert!(run("(shell-command-running-p)", &env, &ctx).is_nil());
    }

    /// Wait until the buffer called NAME contains NEEDLE, or give up.
    fn shows(ctx: &Ctx, name: &str, needle: &str) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !text_of(ctx, name).contains(needle) {
            assert!(
                Instant::now() < deadline,
                "{needle:?} never arrived: {:?}",
                text_of(ctx, name)
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn output_wakes_the_renderer_and_silence_does_not() {
        // Each piece of output tells the renderer to look, and a command that
        // is quiet costs a frame nothing.
        let (ctx, env) = editor();
        let told = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        ctx.on_background_change({
            let told = told.clone();
            move || {
                told.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }
        });
        // It speaks when the test says so, not after a time a loaded machine
        // may take to compose the frame. Still running once it has spoken, so
        // that only the line itself can have told the host -- the end of the
        // thread tells it too.
        let go = std::env::temp_dir().join(format!("rsedit-shell-go-{}", std::process::id()));
        let _ = std::fs::remove_file(&go);
        let name = started(
            &format!(
                r#"(shell-command-start "until [ -e '{}' ]; do sleep 0.02; done; echo late; sleep 30")"#,
                go.display()
            ),
            &env,
            &ctx,
        );
        // The output buffer is coloured, as its mode says, before the frame:
        // colour still to come is a reason of its own to come back.
        ctx.work().run_until_idle(&ctx);
        let frame = ctx.snapshot(&env, 80, 24);
        let before = told.load(std::sync::atomic::Ordering::SeqCst);
        let soon = crate::editor::TURN_INTERVAL;
        assert!(
            ctx.next_redraw_in(&env, &frame)
                .is_none_or(|wait| wait > soon),
            "nothing has been said yet, so nothing is due"
        );
        std::fs::write(&go, "").unwrap();
        // The whole line: the command at the top says `late' too.
        shows(&ctx, &name, "\nlate\n");
        // The line is in the buffer a moment before the host is told of it.
        let deadline = Instant::now() + Duration::from_secs(10);
        while told.load(std::sync::atomic::Ordering::SeqCst) == before {
            assert!(Instant::now() < deadline, "the host was not told");
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(
            ctx.next_redraw_in(&env, &frame)
                .is_some_and(|wait| wait <= soon),
            "and the line is drawn within a turn"
        );
        run(&format!(r#"(stop-worker "{name}")"#), &env, &ctx);
        settle(&ctx);
        let _ = std::fs::remove_file(&go);
    }

    // ----------------------------------------------------------------
    // What the output may be
    // ----------------------------------------------------------------

    #[test]
    fn a_command_that_fills_standard_error_is_not_stuck() {
        // More than a pipe holds written to standard error -- a build full of
        // warnings -- before standard output closes. Read one stream after the
        // other, the command would wait on a reader that waited on it.
        let (ctx, env) = editor();
        let name = started(
            r#"(shell-command-start "yes warning | head -c 200000 >&2; echo done")"#,
            &env,
            &ctx,
        );
        settle(&ctx);
        let text = text_of(&ctx, &name);
        assert!(text.contains("\ndone\n"), "the output after it arrived");
        assert!(text.contains("--- exited 0 ---"), "and the command ended");
        assert!(
            text.matches("warning").count() > 20_000,
            "and none of standard error was lost"
        );
    }

    #[test]
    fn the_two_streams_arrive_in_the_order_they_were_written() {
        // One pipe for both, as at a prompt: a failure message lands next to
        // the output it is about, not after all of it.
        let (ctx, env) = editor();
        let name = started(
            r#"(shell-command-start "echo one; echo two >&2; echo three")"#,
            &env,
            &ctx,
        );
        settle(&ctx);
        let text = text_of(&ctx, &name);
        let at = |word: &str| text.find(&format!("\n{word}\n")).unwrap_or(usize::MAX);
        assert!(at("one") < at("two") && at("two") < at("three"), "{text:?}");
    }

    #[test]
    fn output_that_is_not_utf8_is_shown_and_the_command_goes_on() {
        // A line that is not UTF-8 must not end the reading: the pipe would
        // close under the command, which would die of SIGPIPE at its next
        // write, a build half-way through for one Latin-1 file name.
        let (ctx, env) = editor();
        let name = started(
            r#"(shell-command-start "printf 'one\n\377\ntwo\n'; sleep 0.2; echo after")"#,
            &env,
            &ctx,
        );
        settle(&ctx);
        let text = text_of(&ctx, &name);
        assert!(text.contains("\none\n\u{fffd}\ntwo\n"), "{text:?}");
        assert!(text.contains("\nafter\n"), "it went on: {text:?}");
        assert!(
            text.contains("--- exited 0 ---"),
            "and was not killed: {text:?}"
        );
    }

    #[test]
    fn a_last_line_with_no_newline_still_ends_before_the_trailer() {
        let (ctx, env) = editor();
        let name = started(r#"(shell-command-start "printf unfinished")"#, &env, &ctx);
        settle(&ctx);
        assert!(
            text_of(&ctx, &name).ends_with("\nunfinished\n--- exited 0 ---\n"),
            "{:?}",
            text_of(&ctx, &name)
        );
    }

    #[test]
    fn colours_become_overlays_and_a_carriage_return_writes_over_the_line() {
        // A progress bar drawn again after \r stays one line, the \r in a
        // read of its own; the colour of x is an overlay, its escapes gone.
        let (ctx, env) = editor();
        let name = started(
            r#"(shell-command-start "printf '10%%'; sleep 0.2; printf '\\r100%%\\n\\033[31mx\\033[0m\\n'")"#,
            &env,
            &ctx,
        );
        settle(&ctx);
        let text = text_of(&ctx, &name);
        assert!(
            text.ends_with("\n100%\nx\n--- exited 0 ---\n"),
            "{text:?}"
        );
        let x = text.rfind("\nx\n").expect("the x") + 1;
        let red = ctx.with_buffer(&name, |b| {
            b.overlays.iter().any(|o| {
                (o.start, o.end) == (x, x + 1)
                    && o.look.style.is_some_and(|style| style.fg == Some(Color::Indexed(1)))
            })
        });
        assert_eq!(red, Some(true), "{text:?}");
    }

    #[test]
    fn a_line_longer_than_a_batch_arrives_whole() {
        // Read in pieces, appended one after the other: nothing lost at a
        // cut, and nothing added.
        let (ctx, env) = editor();
        let name = started(
            r#"(shell-command-start "printf a; yes é | head -n 40000 | tr -d '\n'; echo")"#,
            &env,
            &ctx,
        );
        settle(&ctx);
        let text = text_of(&ctx, &name);
        let line = format!("\na{}\n", "é".repeat(40_000));
        assert!(text.contains(&line), "{} bytes", text.len());
    }

    #[test]
    fn a_character_cut_in_two_by_the_reading_is_shown_whole() {
        // Its first byte is read on its own, and kept for the next read
        // rather than shown as a broken character, and then another.
        let (ctx, env) = editor();
        let name = started(
            r#"(shell-command-start "printf 'caf\303'; sleep 0.2; printf '\251\n'")"#,
            &env,
            &ctx,
        );
        settle(&ctx);
        let text = text_of(&ctx, &name);
        assert!(text.contains("\ncafé\n"), "{text:?}");
        assert!(!text.contains('\u{fffd}'), "{text:?}");
    }

    #[test]
    fn what_does_not_end_a_line_is_shown_before_the_line_ends() {
        // A progress bar, or a question: read a line at a time, it would wait
        // for a newline that may never come. Composed by the shell, so that
        // the command at the top does not say it already.
        let (ctx, env) = editor();
        let name = started(
            r#"(shell-command-start "printf 'wait%s' ing; sleep 30")"#,
            &env,
            &ctx,
        );
        shows(&ctx, &name, "\nwaiting");
        run(&format!(r#"(stop-worker "{name}")"#), &env, &ctx);
        settle(&ctx);
        let text = text_of(&ctx, &name);
        assert!(text.ends_with("\nwaiting\n--- killed ---\n"), "{text:?}");
    }

    // ----------------------------------------------------------------
    // Stopping one
    // ----------------------------------------------------------------

    #[test]
    fn a_command_can_be_stopped_by_the_name_of_its_buffer() {
        // From outside the thread reading it, by the name `stop-worker`
        // takes.
        let (ctx, env) = editor();
        let name = started(
            r#"(shell-command-start "echo started; sleep 30; echo never")"#,
            &env,
            &ctx,
        );
        shows(&ctx, &name, "\nstarted\n");
        let stopped = Instant::now();
        assert_eq!(
            run(&format!(r#"(stop-worker "{name}")"#), &env, &ctx),
            LispExp::t()
        );
        settle(&ctx);
        assert!(
            stopped.elapsed() < Duration::from_secs(5),
            "it stopped when asked, not when it was done"
        );
        let text = text_of(&ctx, &name);
        assert!(text.ends_with("--- killed ---\n"), "{text:?}");
        assert!(!text.contains("\nnever\n"), "{text:?}");
    }

    /// How many processes are running COMMAND, word for word.
    fn processes_running(command: &str) -> usize {
        let listing = std::process::Command::new("ps")
            .args(["-eo", "args="])
            .output()
            .expect("ps runs");
        String::from_utf8_lossy(&listing.stdout)
            .lines()
            .filter(|line| line.trim() == command)
            .count()
    }

    /// Wait until no process is running COMMAND, or give up.
    fn gone(command: &str) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while processes_running(command) > 0 {
            assert!(
                Instant::now() < deadline,
                "{command} is still running: the stop missed it"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn stopping_a_command_stops_what_it_started_too() {
        // Killing the shell alone leaves its children running, holding the
        // pipe open: the reading would go on until they were done, and they
        // would outlive the editor. A duration nothing else here sleeps for,
        // so the processes can be found by it.
        let (ctx, env) = editor();
        let name = started(
            r#"(shell-command-start "echo started; sleep 31.25 | cat; echo never")"#,
            &env,
            &ctx,
        );
        shows(&ctx, &name, "\nstarted\n");
        assert_eq!(processes_running("sleep 31.25"), 1);
        let stopped = Instant::now();
        run(&format!(r#"(stop-worker "{name}")"#), &env, &ctx);
        settle(&ctx);
        assert!(stopped.elapsed() < Duration::from_secs(5));
        assert!(text_of(&ctx, &name).ends_with("--- killed ---\n"));
        gone("sleep 31.25");
    }

    #[test]
    fn a_command_stopped_before_it_has_said_anything_leaves_nothing_behind() {
        // Stopped at once: the request arrives before the thread is reading,
        // and must still reach the whole group rather than the shell alone.
        let (ctx, env) = editor();
        let name = started(
            r#"(shell-command-start "sleep 32.5; echo never")"#,
            &env,
            &ctx,
        );
        run(&format!(r#"(stop-worker "{name}")"#), &env, &ctx);
        settle(&ctx);
        gone("sleep 32.5");
        assert!(text_of(&ctx, &name).ends_with("--- killed ---\n"));
    }

    #[test]
    fn a_command_that_ignores_term_is_killed_after_its_grace() {
        let (ctx, env) = editor();
        let name = started(
            r#"(shell-command-start "trap '' TERM; echo started; sleep 33.75")"#,
            &env,
            &ctx,
        );
        shows(&ctx, &name, "\nstarted\n");
        let stopped = Instant::now();
        run(&format!(r#"(stop-worker "{name}")"#), &env, &ctx);
        settle(&ctx);
        let took = stopped.elapsed();
        assert!(
            took >= Duration::from_secs(1) && took < Duration::from_secs(8),
            "TERM did nothing, KILL came after the grace: {took:?}"
        );
        assert!(text_of(&ctx, &name).ends_with("--- killed ---\n"));
        gone("sleep 33.75");
    }

    #[test]
    fn a_command_the_system_has_stopped_is_stopped_at_once() {
        // As one that read the terminal is: in a group of its own, it is
        // stopped there. Stopped, it does not hear TERM until it is
        // continued, and without the CONT it would go only with the KILL.
        let (ctx, env) = editor();
        let name = started(
            r#"(shell-command-start "echo started; kill -s STOP $$; echo never")"#,
            &env,
            &ctx,
        );
        shows(&ctx, &name, "\nstarted\n");
        // Long enough for the shell to have stopped itself.
        std::thread::sleep(Duration::from_millis(200));
        let stopped = Instant::now();
        run(&format!(r#"(stop-worker "{name}")"#), &env, &ctx);
        settle(&ctx);
        let took = stopped.elapsed();
        assert!(
            took < Duration::from_secs(1),
            "not after the grace: {took:?}"
        );
        let text = text_of(&ctx, &name);
        assert!(text.ends_with("--- killed ---\n"), "{text:?}");
        assert!(!text.contains("\nnever\n"), "{text:?}");
    }

    #[test]
    fn a_stopped_command_says_killed_however_it_exits() {
        // One that tidies up on TERM and leaves with a status of its own was
        // still stopped: the trailer says so, rather than report the status
        // as though the command had finished.
        let (ctx, env) = editor();
        let name = started(
            r#"(shell-command-start "trap 'exit 3' TERM; echo started; sleep 30 & wait")"#,
            &env,
            &ctx,
        );
        shows(&ctx, &name, "\nstarted\n");
        run(&format!(r#"(stop-worker "{name}")"#), &env, &ctx);
        settle(&ctx);
        let text = text_of(&ctx, &name);
        assert!(text.ends_with("\nstarted\n--- killed ---\n"), "{text:?}");
    }

    #[test]
    fn a_command_does_not_outlive_the_editor() {
        // Shut down, the editor stops its commands as it stops all its work,
        // and one that goes on TERM is gone before the editor is.
        let (ctx, env) = editor();
        let name = started(
            r#"(shell-command-start "echo started; sleep 41.25")"#,
            &env,
            &ctx,
        );
        shows(&ctx, &name, "\nstarted\n");
        ctx.shutdown(Duration::from_secs(5));
        gone("sleep 41.25");
    }

    #[test]
    fn closing_the_output_stops_the_command() {
        let (ctx, env) = editor();
        let name = started(
            r#"(shell-command-start "echo started; sleep 34.5")"#,
            &env,
            &ctx,
        );
        shows(&ctx, &name, "\nstarted\n");
        let closed = Instant::now();
        run(&format!(r#"(close-buffer "{name}")"#), &env, &ctx);
        settle(&ctx);
        assert!(closed.elapsed() < Duration::from_secs(5));
        gone("sleep 34.5");
    }

    #[test]
    fn a_running_command_is_listed_by_the_name_of_its_buffer() {
        let (ctx, env) = editor();
        let name = started(r#"(shell-command-start "sleep 30")"#, &env, &ctx);
        let listed = run(
            &format!(
                r#"(let ((found nil))
                     (mapc (lambda (entry)
                             (if (equal (nth 1 (memq 'name entry)) "{name}")
                                 (setq found (nth 1 (memq 'kind entry)))))
                           (work-list))
                     found)"#
            ),
            &env,
            &ctx,
        );
        assert_eq!(listed, LispExp::symbol("thread".into()));
        run(&format!(r#"(stop-worker "{name}")"#), &env, &ctx);
        settle(&ctx);
    }

    #[test]
    fn the_stop_command_stops_the_command_of_the_buffer_it_is_given_in() {
        let (ctx, env) = editor();
        let name = started(
            r#"(shell-command-start "echo started; sleep 30")"#,
            &env,
            &ctx,
        );
        shows(&ctx, &name, "\nstarted\n");
        run(
            &format!(r#"(with-current-buffer "{name}" (lambda () (shell-command-kill)))"#),
            &env,
            &ctx,
        );
        settle(&ctx);
        assert!(text_of(&ctx, &name).ends_with("--- killed ---\n"));
        run(
            &format!(r#"(with-current-buffer "{name}" (lambda () (shell-command-kill)))"#),
            &env,
            &ctx,
        );
        assert_eq!(ctx.get_echo_message(), "Nothing is running in this buffer");
    }

    #[test]
    fn a_slow_command_does_not_hold_back_another_commands_output() {
        // Each command has a reader of its own. Read one pipe at a time, a
        // `git status' started during a build would run and show nothing for
        // as long as the build lasted, and a command writing more than a pipe
        // holds would block part-way, waiting for a reader busy with another.
        let (ctx, env) = editor();
        let slow = started(r#"(shell-command-start "sleep 1; echo slow")"#, &env, &ctx);
        let quick = started(r#"(shell-command-start "echo quick")"#, &env, &ctx);
        // The exit trailer in each buffer, rather than the output. The first
        // line of a buffer is the command itself -- `$ echo quick' -- so
        // looking for what a command will print finds what it was asked to
        // print, and reports it as finished before it has started. The
        // trailer is written by the reader, and only when the pipe is closed,
        // so it means what this needs it to mean.
        let deadline = Instant::now() + Duration::from_millis(500);
        while !text_of(&ctx, &quick).contains("--- exited") {
            assert!(
                Instant::now() < deadline,
                "the quick command was not read until the slow one had been: {:?}",
                text_of(&ctx, &quick)
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(
            !text_of(&ctx, &slow).contains("--- exited"),
            "and it got there while the slow one was still going: {:?}",
            text_of(&ctx, &slow)
        );
        settle(&ctx);
    }

    #[test]
    fn a_command_does_not_hold_up_the_editors_other_background_work() {
        // A command is read on a thread of its own, not on the executor: a
        // `cargo build' must not stop syntax colouring, the file watcher, the
        // auto-saver and every Lisp worker until it finishes.
        //
        // A background job stands in for all of them, because it is the one
        // that can be *watched* -- it reports when it is done, and the report
        // arriving while the command is still running is the whole assertion.
        // The job's steps are taken by this test, which is how the editor's
        // work runs in tests; the command runs on a thread of its own.
        let (ctx, env) = editor();
        run(
            "(setq job-finished nil)
             (defun quick-job () t)
             (defun quick-done (name ok) (setq job-finished t))",
            &env,
            &ctx,
        );
        started(r#"(shell-command-start "sleep 1")"#, &env, &ctx);
        run(
            "(background-call 'quick 'quick-job nil 'quick-done)",
            &env,
            &ctx,
        );
        let deadline = Instant::now() + Duration::from_millis(700);
        while run("job-finished", &env, &ctx).is_nil() {
            assert!(
                Instant::now() < deadline,
                "the job waited for the shell command, which is the bug"
            );
            ctx.work().run_until_idle(&ctx);
            ctx.run_owed_callbacks(&env);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(
            !run("(shell-command-running-p)", &env, &ctx).is_nil(),
            "and it got there while the command was still going"
        );
        settle(&ctx);
    }

    #[test]
    fn killing_the_output_buffer_mid_command_is_allowed() {
        // A perfectly reasonable thing to have done, and the command's thread
        // must not panic when it finds the buffer gone.
        let (ctx, env) = editor();
        let name = started(
            r#"(shell-command-start "sleep 0.1; echo late")"#,
            &env,
            &ctx,
        );
        run(&format!(r#"(close-buffer "{name}")"#), &env, &ctx);
        settle(&ctx);
        assert!(!ctx.has_buffer(&name));
    }

    #[test]
    fn a_command_that_writes_a_lot_arrives_whole() {
        let (ctx, env) = editor();
        let name = started(r#"(shell-command-start "seq 1 500")"#, &env, &ctx);
        settle(&ctx);
        let text = text_of(&ctx, &name);
        assert!(text.contains("\n1\n"), "the first line");
        assert!(text.contains("\n500\n"), "and the last");
    }

    #[test]
    fn the_lisp_command_shows_the_buffer_in_a_window() {
        let (ctx, env) = editor();
        let before = ctx.window_count();
        run(r#"(shell-command "echo shown")"#, &env, &ctx);
        assert!(
            ctx.window_count() > before,
            "the output should be on screen without being switched to"
        );
        settle(&ctx);
    }

    #[test]
    fn the_next_command_is_shown_in_the_strip_of_the_one_before() {
        // A strip each, one under the other, would leave the window being
        // worked in a single row.
        let (ctx, env) = editor();
        run(r#"(shell-command "echo one; sleep 0.5")"#, &env, &ctx);
        let strips = ctx.window_count();
        run(r#"(shell-command "echo two")"#, &env, &ctx);
        assert_eq!(ctx.window_count(), strips);
        assert_eq!(ctx.get_current_buffer_name(), "*scratch*");
        run("(other-window 1)", &env, &ctx);
        assert_eq!(ctx.get_current_buffer_name(), "*Shell Output*<2>");
        settle(&ctx);
    }

    /// Wait until the command writing into the buffer called NAME has let it
    /// go, or give up: a moment after it has said how it ended, and after
    /// `settle`, which counts the commands.
    fn let_go(ctx: &Ctx, name: &str) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while ctx
            .work()
            .threads()
            .iter()
            .any(|thread| thread.name == name)
            || ctx.with_buffer(name, |buf| buf.writer.is_some()) == Some(true)
        {
            assert!(Instant::now() < deadline, "the command never let {name} go");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// The names of the buffers that hold a shell command's output.
    fn output_buffers(ctx: &Ctx) -> Vec<String> {
        ctx.buffer_names()
            .into_iter()
            .filter(|name| name.starts_with("*Shell Output*"))
            .collect()
    }

    #[test]
    fn commands_one_after_another_share_one_buffer() {
        // M-! three times, each after the one before has ended: one buffer,
        // with the newest command's output in it and nothing of the others.
        let (ctx, env) = editor();
        for word in ["one", "two", "three"] {
            run(&format!(r#"(shell-command "echo {word}")"#), &env, &ctx);
            settle(&ctx);
            let_go(&ctx, "*Shell Output*");
        }
        assert_eq!(output_buffers(&ctx), vec!["*Shell Output*".to_string()]);
        assert_eq!(
            text_of(&ctx, "*Shell Output*"),
            "$ echo three\nthree\n--- exited 0 ---\n"
        );
        run("(other-window 1)", &env, &ctx);
        assert_eq!(ctx.get_current_buffer_name(), "*Shell Output*");
    }

    #[test]
    fn a_buffer_whose_command_runs_is_not_taken_but_one_that_has_ended_is() {
        let (ctx, env) = editor();
        let running = started(r#"(shell-command-start "sleep 30")"#, &env, &ctx);
        let second = started(r#"(shell-command-start "echo two")"#, &env, &ctx);
        assert_eq!(second, "*Shell Output*<2>");
        shows(&ctx, &second, "--- exited 0 ---");
        let_go(&ctx, &second);
        let third = started(r#"(shell-command-start "echo three")"#, &env, &ctx);
        assert_eq!(third, second, "the first whose command has ended");
        run(&format!(r#"(stop-worker "{running}")"#), &env, &ctx);
        settle(&ctx);
        assert!(!text_of(&ctx, &third).contains("two"));
        assert!(text_of(&ctx, &third).contains("three"));
        assert!(text_of(&ctx, &running).contains("--- killed ---"));
    }

    #[test]
    fn a_command_reads_the_input_it_is_given() {
        let (ctx, env) = editor();
        let name = started(
            r#"(shell-command-start "sort" nil nil nil "b\na\n")"#,
            &env,
            &ctx,
        );
        settle(&ctx);
        assert_eq!(text_of(&ctx, &name), "$ sort\na\nb\n--- exited 0 ---\n");
    }

    #[test]
    fn an_input_longer_than_a_pipe_holds_reaches_the_command_whole() {
        // More than a pipe holds, to a command that prints as it reads: were
        // the input written before the output is read, both would wait.
        let (ctx, env) = editor();
        let input = "x".repeat(300_000);
        let name = started(
            &format!(r#"(shell-command-start "cat; echo" nil nil nil "{input}")"#),
            &env,
            &ctx,
        );
        settle(&ctx);
        assert!(text_of(&ctx, &name).contains(&format!("\n{input}\n--- exited 0 ---")));
        let sorted = run(
            &format!(r#"(length (shell-command-to-string "cat" "{input}"))"#),
            &env,
            &ctx,
        );
        assert_eq!(sorted, LispExp::number(300_000.0));
    }

    #[test]
    fn a_command_that_does_not_read_its_input_still_ends() {
        let (ctx, env) = editor();
        let input = "x".repeat(300_000);
        let name = started(
            &format!(r#"(shell-command-start "echo done" nil nil nil "{input}")"#),
            &env,
            &ctx,
        );
        settle(&ctx);
        assert!(text_of(&ctx, &name).contains("done\n--- exited 0 ---"));
        assert_eq!(
            run(
                &format!(r#"(shell-command-to-string "echo done" "{input}")"#),
                &env,
                &ctx
            ),
            LispExp::string("done\n".into())
        );
    }

    #[test]
    fn a_command_waited_for_reads_the_input_it_is_given() {
        let (ctx, env) = editor();
        assert_eq!(
            run(r#"(shell-command-to-string "sort" "b\na\n")"#, &env, &ctx),
            LispExp::string("a\nb\n".into())
        );
        // Without one it has nothing to read, as before.
        assert_eq!(
            run(r#"(shell-command-to-string "cat")"#, &env, &ctx),
            LispExp::string("".into())
        );
        assert!(eval_str(r#"(shell-command-to-string "cat" 3)"#, &env, &ctx).is_err());
    }

    fn key(code: KeyCode, ctrl: bool, alt: bool) -> KeyEvent {
        KeyEvent {
            code,
            modifiers: KeyModifiers {
                ctrl,
                alt,
                ..Default::default()
            },
        }
    }

    fn type_text(text: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        for c in text.chars() {
            ctx.handle_key_event(key(KeyCode::Char(c), false, false), env);
        }
    }

    /// The whole of *scratch* as the region, holding TEXT.
    fn region_of(text: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        run(
            &format!(
                r#"(insert "{text}") (goto-char (point-min)) (set-mark) (goto-char (point-max))"#
            ),
            env,
            ctx,
        );
    }

    #[test]
    fn m_bar_gives_the_region_to_the_command_and_shows_what_it_prints() {
        let (ctx, env) = editor();
        region_of("b\\na\\n", &env, &ctx);
        ctx.handle_key_event(key(KeyCode::Char('|'), false, true), &env);
        type_text("sort", &env, &ctx);
        ctx.handle_key_event(key(KeyCode::Enter, false, false), &env);
        settle(&ctx);
        assert_eq!(
            text_of(&ctx, "*Shell Output*"),
            "$ sort\na\nb\n--- exited 0 ---\n"
        );
        assert_eq!(text_of(&ctx, "*scratch*"), "b\na\n", "the region stays");
        assert_eq!(ctx.get_current_buffer_name(), "*scratch*");
    }

    #[test]
    fn c_c_bang_is_m_bar_too() {
        let (ctx, env) = editor();
        let bound = |keys: &str| {
            run(
                &format!(r#"(car (nth 1 (key-binding "{keys}")))"#),
                &env,
                &ctx,
            )
        };
        assert_eq!(
            bound("M-|"),
            LispExp::symbol("shell-command-on-region".into())
        );
        assert_eq!(
            bound("C-c !"),
            LispExp::symbol("shell-command-on-region".into())
        );
    }

    #[test]
    fn with_c_u_the_output_takes_the_place_of_the_region() {
        let (ctx, env) = editor();
        region_of("b\\na\\n", &env, &ctx);
        ctx.handle_key_event(key(KeyCode::Char('u'), true, false), &env);
        ctx.handle_key_event(key(KeyCode::Char('|'), false, true), &env);
        type_text("sort", &env, &ctx);
        ctx.handle_key_event(key(KeyCode::Enter, false, false), &env);
        assert_eq!(text_of(&ctx, "*scratch*"), "a\nb\n");
        assert!(output_buffers(&ctx).is_empty(), "no output buffer");
        assert!(run("(use-region-p)", &env, &ctx).is_nil());
    }

    #[test]
    fn replacing_leaves_the_text_around_the_region_as_it_was() {
        let (ctx, env) = editor();
        run(r#"(insert "head\nb\na\ntail")"#, &env, &ctx);
        run("(shell-command-on-region 5 9 \"sort\" '(4))", &env, &ctx);
        assert_eq!(text_of(&ctx, "*scratch*"), "head\na\nb\ntail");
    }

    #[test]
    fn running_the_region_as_a_command_asks_first() {
        let (ctx, env) = editor();
        region_of("echo from-the-region", &env, &ctx);
        run("(shell-execute-region)", &env, &ctx);
        assert!(
            output_buffers(&ctx).is_empty(),
            "nothing runs before the answer"
        );
        ctx.handle_key_event(key(KeyCode::Char('y'), false, false), &env);
        settle(&ctx);
        assert!(text_of(&ctx, "*Shell Output*").contains("\nfrom-the-region\n"));
        assert!(run("(use-region-p)", &env, &ctx).is_nil());

        // A no runs nothing, and leaves the region.
        let (ctx, env) = editor();
        region_of("echo never", &env, &ctx);
        run("(shell-execute-region)", &env, &ctx);
        ctx.handle_key_event(key(KeyCode::Char('n'), false, false), &env);
        assert!(output_buffers(&ctx).is_empty());
        assert!(run("(use-region-p)", &env, &ctx).is_truthy());
    }

    #[test]
    fn a_strip_closed_or_given_away_is_not_taken_back() {
        let (ctx, env) = editor();
        run(r#"(shell-command "echo one")"#, &env, &ctx);
        run("(other-window 1) (delete-window)", &env, &ctx);
        let alone = ctx.window_count();
        run(r#"(shell-command "echo two")"#, &env, &ctx);
        assert_eq!(ctx.window_count(), alone + 1, "a strip again");

        // The strip given to a buffer of the user's: the next output gets a
        // strip of its own, and the buffer keeps its window.
        run(
            r#"(other-window 1) (switch-to-buffer "*scratch*") (other-window 1)"#,
            &env,
            &ctx,
        );
        run(r#"(shell-command "echo three")"#, &env, &ctx);
        settle(&ctx);
        assert_eq!(ctx.window_count(), alone + 2);
    }

    #[test]
    fn starting_a_command_without_showing_it_is_no_command() {
        // Run from M-x it would start the command and show nothing;
        // `shell-command` is the command, and shows it.
        let (ctx, env) = editor();
        assert!(run("(commandp 'shell-command-start)", &env, &ctx).is_nil());
        assert!(run("(commandp 'shell-command)", &env, &ctx).is_truthy());
    }

    // ----------------------------------------------------------------
    // Where a command runs
    // ----------------------------------------------------------------

    /// A directory of this test's own, removed when it goes.
    struct Sandbox(std::path::PathBuf);

    impl Sandbox {
        fn new(name: &str) -> Self {
            let root =
                std::env::temp_dir().join(format!("rsedit-shell-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(&root).expect("sandbox");
            Sandbox(root)
        }

        fn root(&self) -> String {
            self.0.display().to_string()
        }

        /// The directory as `pwd -P` prints it, with every link resolved:
        /// the temporary directory is a link on some systems.
        fn physical(&self) -> String {
            self.0
                .canonicalize()
                .expect("the sandbox exists")
                .display()
                .to_string()
        }
    }

    impl Drop for Sandbox {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn cd(directory: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        run(&format!(r#"(cd "{directory}")"#), env, ctx);
    }

    #[cfg(unix)]
    #[test]
    fn a_command_starts_in_the_working_directory() {
        let sandbox = Sandbox::new("starts");
        let (ctx, env) = editor();
        cd(&sandbox.root(), &env, &ctx);

        let name = started(r#"(shell-command-start "pwd -P")"#, &env, &ctx);
        settle(&ctx);
        assert!(
            text_of(&ctx, &name).contains(&format!("\n{}\n", sandbox.physical())),
            "the command should have run in {}: {:?}",
            sandbox.physical(),
            text_of(&ctx, &name)
        );
    }

    #[test]
    fn the_output_keeps_the_directory_the_command_ran_in() {
        let here = Sandbox::new("keeps-here");
        let elsewhere = Sandbox::new("keeps-elsewhere");
        let (ctx, env) = editor();
        cd(&here.root(), &env, &ctx);

        let name = started(r#"(shell-command-start "echo done")"#, &env, &ctx);
        settle(&ctx);
        cd(&elsewhere.root(), &env, &ctx);

        assert_eq!(ctx.directory_of(&name), here.root());
        assert_eq!(ctx.directory_of("*scratch*"), elsewhere.root());
    }

    #[cfg(unix)]
    #[test]
    fn a_command_started_inside_with_directory_runs_there_and_its_output_keeps_it() {
        let inside = Sandbox::new("within-inside");
        let editor_wide = Sandbox::new("within-editor-wide");
        let (ctx, env) = editor();
        cd(&editor_wide.root(), &env, &ctx);

        let name = started(
            &format!(
                r#"(with-directory "{}" (lambda () (shell-command-start "pwd -P")))"#,
                inside.root()
            ),
            &env,
            &ctx,
        );
        settle(&ctx);

        assert!(
            text_of(&ctx, &name).contains(&format!("\n{}\n", inside.physical())),
            "the command should have run in {}: {:?}",
            inside.physical(),
            text_of(&ctx, &name)
        );
        assert_eq!(ctx.directory_of(&name), inside.root());
        assert_eq!(ctx.directory_of("*scratch*"), editor_wide.root());
    }

    #[cfg(unix)]
    #[test]
    fn a_running_command_stays_where_it_started() {
        let here = Sandbox::new("stays-here");
        let elsewhere = Sandbox::new("stays-elsewhere");
        let (ctx, env) = editor();
        cd(&here.root(), &env, &ctx);

        let name = started(r#"(shell-command-start "sleep 0.2; pwd -P")"#, &env, &ctx);
        cd(&elsewhere.root(), &env, &ctx);
        settle(&ctx);

        assert!(
            text_of(&ctx, &name).contains(&format!("\n{}\n", here.physical())),
            "the command should still have been in {}: {:?}",
            here.physical(),
            text_of(&ctx, &name)
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_command_waited_for_runs_in_the_working_directory() {
        let sandbox = Sandbox::new("to-string");
        let (ctx, env) = editor();
        cd(&sandbox.root(), &env, &ctx);

        assert_eq!(
            run(r#"(shell-command-to-string "pwd -P")"#, &env, &ctx),
            LispExp::string(format!("{}\n", sandbox.physical()))
        );
    }

    #[test]
    fn a_working_directory_that_has_gone_is_said() {
        let sandbox = Sandbox::new("gone");
        let (ctx, env) = editor();
        cd(&sandbox.root(), &env, &ctx);
        std::fs::remove_dir_all(&sandbox.0).expect("removing the sandbox");

        assert_eq!(
            run(r#"(shell-command-start "echo never")"#, &env, &ctx),
            LispExp::nil()
        );
        assert_eq!(
            ctx.get_echo_message(),
            format!(
                "Cannot run the shell in {}: it is not a directory",
                sandbox.root()
            )
        );
        assert_eq!(ctx.shell_commands_running(), 0);
    }

    /// At the editor's exit a command was asked to stop, and the `KILL` after
    /// the grace came from a thread that went with the editor: one that
    /// ignored `TERM` lived on, in a group no terminal was watching.
    #[cfg(unix)]
    #[test]
    fn a_command_that_ignores_term_does_not_outlive_the_editor() {
        let (ctx, env) = editor();
        let name = started(
            r#"(shell-command-start "trap '' TERM; echo started; sleep 34.25")"#,
            &env,
            &ctx,
        );
        shows(&ctx, &name, "\nstarted\n");
        let exiting = Instant::now();
        // As the binary does, with its half a second.
        ctx.shutdown(Duration::from_millis(500));
        gone("sleep 34.25");
        assert!(
            exiting.elapsed() < Duration::from_millis(1_900),
            "killed at the end of the wait, not after the grace: {:?}",
            exiting.elapsed()
        );
    }

    /// What `shell-quote-argument` returns is one word to the shell, read
    /// back exactly as it was written.
    #[cfg(unix)]
    #[test]
    fn a_quoted_argument_reaches_the_command_whole() {
        let (ctx, env) = editor();
        let word = "a b; it's $HOME * `x`";
        let printed = run(
            &format!(
                r#"(shell-command-to-string (concat "printf '%s|' " (shell-quote-argument {word:?})))"#
            ),
            &env,
            &ctx,
        );
        assert_eq!(printed, LispExp::string(format!("{word}|")));
    }
}
