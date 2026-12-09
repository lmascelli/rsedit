//! The terminal in the editor: a program in a pty, its output in the grid,
//! the keys its buffer leaves unbound sent to it encoded, its events handed
//! to its function between commands, stopping it; and the terminal role,
//! where the core keeps vim-mode out whatever the rules say. Real programs
//! on Unix only, waited for by polling, within a deadline.
//!
//! Design: `doc/architettura-editor.typ, <term-editor>`.
#[cfg(test)]
mod tests {
    use crate::buffer::gap_buffer::GapBuffer;
    use crate::editor::{EditorState, create_global_env};
    use risp::{Env, LispExp, Parser, eval};
    use std::sync::Arc;

    type Ctx = EditorState<GapBuffer>;

    fn run(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> LispExp<Ctx> {
        let ast = Parser::new(&format!("(progn {src})"))
            .next()
            .expect("test source must parse");
        let _command = ctx.begin_command();
        eval(&ast, env.clone(), ctx).unwrap_or_else(|why| panic!("evaluating {src}: {why:?}"))
    }

    #[test]
    fn vim_mode_is_refused_in_a_terminal_even_where_a_rule_allows_it() {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        ctx.make_minor_mode("vim-mode", "VIM");
        ctx.make_minor_mode("hl-line-mode", "");
        ctx.make_minor_mode("auto-fill-mode", "");
        run(
            r#"(buffer-create "t" :role 'terminal)
               (set-minor-mode-policy 'vim-mode 'allow :role 'terminal)
               (set-minor-mode-policy 'hl-line-mode 'allow :role 'terminal)"#,
            &env,
            &ctx,
        );
        assert!(
            !run(
                "(minor-mode-allowed-p 'vim-mode nil :role 'terminal)",
                &env,
                &ctx
            )
            .is_truthy()
        );
        assert!(!run(r#"(minor-mode-on 'vim-mode "t")"#, &env, &ctx).is_truthy());
        assert!(!run(r#"(minor-mode-p 'vim-mode "t")"#, &env, &ctx).is_truthy());
        assert!(
            matches!(run(r#"(minor-mode-refusal 'vim-mode "t")"#, &env, &ctx),
                LispExp::String(why) if why.contains("the keys go to the program")),
        );
        // A closed root, whose own rules still open it to others.
        assert!(
            !run(
                "(minor-mode-allowed-p 'auto-fill-mode nil :role 'terminal)",
                &env,
                &ctx
            )
            .is_truthy()
        );
        assert!(run(r#"(minor-mode-on 'hl-line-mode "t")"#, &env, &ctx).is_truthy());
    }

    #[cfg(unix)]
    mod running {
        use super::*;
        use crate::editor::terminals::Term;
        use crate::input::{KeyCode, KeyEvent, KeyModifiers};
        use std::time::{Duration, Instant};

        /// How long a program may take to say what it is waited for.
        const DEADLINE: Duration = Duration::from_secs(20);

        /// An editor with `record`, a function that keeps the events it is
        /// given, the latest first, in `events`.
        fn editor() -> (Ctx, Arc<Env<Ctx>>) {
            let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
            run(
                "(defvar events nil)
                 (defun record (name kind value)
                   (setq events (cons (list name kind value) events)))",
                &env,
                &ctx,
            );
            (ctx, env)
        }

        fn terminal(ctx: &Ctx, name: &str) -> Arc<Term<GapBuffer>> {
            ctx.terminal(name).expect("the terminal")
        }

        /// The rows of the terminal NAME's screen, without their spaces at
        /// the end.
        fn rows(ctx: &Ctx, name: &str) -> Vec<String> {
            let term = terminal(ctx, name);
            let screen = term.console.screen();
            let grid = screen.grid();
            (0..grid.rows())
                .map(|row| grid.row(row).text().trim_end().to_string())
                .collect()
        }

        /// Waits until a row of the terminal NAME is ROW, or gives up.
        fn shows(ctx: &Ctx, name: &str, row: &str) {
            let deadline = Instant::now() + DEADLINE;
            while !rows(ctx, name).iter().any(|shown| shown == row) {
                assert!(
                    Instant::now() < deadline,
                    "{row:?} did not show; the screen is {:#?}",
                    rows(ctx, name)
                );
                std::thread::sleep(Duration::from_millis(5));
            }
        }

        /// Runs the host's ticks until CONDITION, a Lisp form, is true, or
        /// gives up.
        fn tick_until(condition: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) {
            let deadline = Instant::now() + DEADLINE;
            while !run(condition, env, ctx).is_truthy() {
                assert!(
                    Instant::now() < deadline,
                    "{condition} did not come true; events: {:?}",
                    run("events", env, ctx)
                );
                if !ctx.tick(env) {
                    std::thread::sleep(Duration::from_millis(2));
                }
            }
        }

        /// Stops the terminal NAME and waits for its exit.
        fn stop(name: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) {
            run(&format!("(term-stop {name:?})"), env, ctx);
            tick_until("(assq 'exit (mapcar 'cdr events))", env, ctx);
        }

        #[test]
        fn sh_runs_echo_in_a_terminal_and_the_grid_shows_it() {
            let (ctx, env) = editor();
            assert_eq!(
                run(
                    r#"(term-start "*sh*" "/bin/sh" nil 'record :environment '("PS1=$ "))"#,
                    &env,
                    &ctx
                ),
                LispExp::string("*sh*".to_string())
            );
            assert_eq!(
                run(r#"(buffer-role "*sh*")"#, &env, &ctx),
                LispExp::symbol("terminal".to_string())
            );
            assert!(run(r#"(member "*sh*" (term-list))"#, &env, &ctx).is_truthy());
            // The prompt first: a line sent before it is echoed at once by
            // the pty, and the answer comes after the prompt, on its row.
            shows(&ctx, "*sh*", "$");
            // Quoted, so that only the output reads as the word whole; Return
            // as a key, since bash takes one in a paste as text.
            run(
                r#"(term-send-string "echo hel''lo" "*sh*") (term-send-key "<ret>" "*sh*")"#,
                &env,
                &ctx,
            );
            shows(&ctx, "*sh*", "hello");
            stop("*sh*", &env, &ctx);
        }

        #[test]
        fn a_key_with_modifiers_reaches_the_program_encoded() {
            let (ctx, env) = editor();
            run(
                r#"(term-start "*cat*" "cat" '("-v") 'record)
                   (switch-to-buffer "*cat*")"#,
                &env,
                &ctx,
            );
            let ctrl_up = KeyEvent {
                code: KeyCode::Up,
                modifiers: KeyModifiers {
                    ctrl: true,
                    ..KeyModifiers::default()
                },
            };
            ctx.handle_key_event(ctrl_up, &env);
            ctx.handle_key_event(KeyEvent::new(KeyCode::Enter), &env);
            shows(&ctx, "*cat*", "^[[1;5A");
            stop("*cat*", &env, &ctx);
        }

        #[test]
        fn the_title_reaches_the_function_between_commands_before_the_exit() {
            let (ctx, env) = editor();
            run(
                r#"(term-start "*title*" "printf" '("\\033]2;a title\\007") 'record)"#,
                &env,
                &ctx,
            );
            tick_until("(assq 'exit (mapcar 'cdr events))", &env, &ctx);
            assert_eq!(
                run("(reverse events)", &env, &ctx),
                run(
                    r#"'(("*title*" title "a title") ("*title*" exit (exit 0)))"#,
                    &env,
                    &ctx
                )
            );
        }

        #[test]
        fn term_stop_stops_the_program_and_the_exit_says_killed() {
            let (ctx, env) = editor();
            run(
                r#"(term-start "*sleep*" "sleep" '("3141") 'record)"#,
                &env,
                &ctx,
            );
            assert!(run(r#"(term-stop "*sleep*")"#, &env, &ctx).is_truthy());
            tick_until("(assq 'exit (mapcar 'cdr events))", &env, &ctx);
            assert_eq!(
                run("(car events)", &env, &ctx),
                run(r#"'("*sleep*" exit killed)"#, &env, &ctx)
            );
            assert!(!run(r#"(term-stop "*sleep*")"#, &env, &ctx).is_truthy());
            assert!(!run(r#"(term-send-string "x" "*sleep*")"#, &env, &ctx).is_truthy());
        }

        #[test]
        fn term_name_and_term_scrollback_lines_are_read_when_a_terminal_starts() {
            let (ctx, env) = editor();
            run(
                r#"(setq term-name "vt100")
                   (setq term-scrollback-lines 3)
                   (term-start "*seq*" "sh" '("-c" "echo $TERM; seq 40") 'record)"#,
                &env,
                &ctx,
            );
            tick_until("(assq 'exit (mapcar 'cdr events))", &env, &ctx);
            let term = terminal(&ctx, "*seq*");
            let screen = term.console.screen();
            let grid = screen.grid();
            let kept: Vec<String> = grid
                .scrollback()
                .iter()
                .map(|row| row.text().trim_end().to_string())
                .collect();
            assert_eq!(kept, ["15", "16", "17"]);
            assert_eq!(grid.row(grid.rows() - 2).text().trim_end(), "40");
            drop(screen);
            run(
                r#"(setq term-scrollback-lines 10000)
                   (term-start "*term*" "sh" '("-c" "echo $TERM") 'record)"#,
                &env,
                &ctx,
            );
            shows(&ctx, "*term*", "vt100");
        }

        #[test]
        fn term_palette_gives_the_colors_osc_4_answers_with() {
            let (ctx, env) = editor();
            run(
                r##"(setq term-palette '("#000000" "#ff8000"))
                   (term-start "*pal*" "sh"
                               '("-c" "stty -icanon -echo; printf '\\033]4;1;?\\033\\\\'; cat -v")
                               'record)"##,
                &env,
                &ctx,
            );
            shows(&ctx, "*pal*", "^[]4;1;rgb:ffff/8080/0000^[\\");
            stop("*pal*", &env, &ctx);
        }

        #[test]
        fn term_answer_clipboard_tells_the_program_the_text_in_base64() {
            let (ctx, env) = editor();
            run(
                r#"(term-start "*clip*" "sh" '("-c" "stty -icanon -echo; echo ready; cat -v") 'record)"#,
                &env,
                &ctx,
            );
            shows(&ctx, "*clip*", "ready");
            assert!(run(r#"(term-answer-clipboard "c" "hi" "*clip*")"#, &env, &ctx).is_truthy());
            shows(&ctx, "*clip*", "^[]52;c;aGk=^[\\");
            stop("*clip*", &env, &ctx);
        }
    }
}
