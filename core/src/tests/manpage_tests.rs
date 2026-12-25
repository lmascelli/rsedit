//! Reading manual pages, and the primitives underneath. The tests that need
//! `man` skip when it is missing.
//!
//! Design: `doc/architettura-editor.typ, <mod-manpage>`.
#[cfg(test)]
mod tests {
    use crate::buffer::gap_buffer::GapBuffer;
    use crate::editor::{EditorState, create_global_env};
    use crate::modes::{SyntaxState, highlight_line};
    use crate::tests::shipped::man_pages;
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
        for source in [
            include_str!("../../lisp/base/commands.lisp"),
            include_str!("../../lisp/base/debug.lisp"),
            include_str!("../../lisp/features/completion.lisp"),
            include_str!("../../lisp/features/visual-line.lisp"),
            include_str!("../../lisp/features/manpage.lisp"),
        ] {
            eval_str(source, &env, &ctx).expect("loading the shipped lisp");
        }
        (ctx, env)
    }

    fn text_of(answer: &LispExp<Ctx>) -> String {
        match answer {
            LispExp::String(s) => s.to_string(),
            other => panic!("expected a string, got {other:?}"),
        }
    }

    /// Whether `man` is installed, so the tests that need it can stand aside.
    fn has_man() -> bool {
        std::process::Command::new("/bin/sh")
            .arg("-c")
            .arg("command -v man")
            .output()
            .map(|out| out.status.success())
            .unwrap_or(false)
    }

    // ----------------------------------------------------------------
    // The environment
    // ----------------------------------------------------------------

    #[test]
    fn an_environment_variable_can_be_set_and_read_back() {
        let (ctx, env) = editor();
        run(r#"(setenv "RSEDIT_TEST_ONE" "value")"#, &env, &ctx);
        assert_eq!(
            run(r#"(getenv "RSEDIT_TEST_ONE")"#, &env, &ctx),
            LispExp::string("value".to_string())
        );
    }

    #[test]
    fn an_unset_variable_reads_as_nil() {
        let (ctx, env) = editor();
        assert!(run(r#"(getenv "RSEDIT_NO_SUCH_VARIABLE_AT_ALL")"#, &env, &ctx).is_nil());
    }

    #[test]
    fn setenv_with_no_value_removes_it() {
        let (ctx, env) = editor();
        run(r#"(setenv "RSEDIT_TEST_TWO" "value")"#, &env, &ctx);
        run(r#"(setenv "RSEDIT_TEST_TWO")"#, &env, &ctx);
        assert!(run(r#"(getenv "RSEDIT_TEST_TWO")"#, &env, &ctx).is_nil());
    }

    #[test]
    fn the_names_of_the_variables_follow_what_setenv_did() {
        let (ctx, env) = editor();
        let has = |name: &str| {
            run(&format!(r#"(member "{name}" (getenv-names))"#), &env, &ctx).is_truthy()
        };
        assert!(has("PATH"));
        run(r#"(setenv "RSEDIT_TEST_THREE" "value")"#, &env, &ctx);
        assert!(has("RSEDIT_TEST_THREE"));
        run(r#"(setenv "PATH")"#, &env, &ctx);
        assert!(!has("PATH"));
    }

    #[test]
    fn a_nonsense_variable_name_is_refused_rather_than_fatal() {
        // `set_var` panics on these, and a typo in a configuration file must
        // not take the editor down.
        let (ctx, env) = editor();
        assert!(eval_str(r#"(setenv "" "x")"#, &env, &ctx).is_err());
        assert!(eval_str(r#"(setenv "has=equals" "x")"#, &env, &ctx).is_err());
    }

    #[test]
    fn the_path_separator_is_asked_for_rather_than_assumed() {
        let (ctx, env) = editor();
        let separator = text_of(&run("(path-separator)", &env, &ctx));
        assert_eq!(separator, if cfg!(windows) { ";" } else { ":" });
    }

    #[test]
    fn a_child_process_sees_what_setenv_set() {
        // The whole point: MANPATH has to reach `man`, which is a process.
        let (ctx, env) = editor();
        run(r#"(setenv "RSEDIT_TEST_THREE" "visible")"#, &env, &ctx);
        let seen = text_of(&run(
            r#"(shell-command-to-string "printf %s \"$RSEDIT_TEST_THREE\"")"#,
            &env,
            &ctx,
        ));
        assert_eq!(seen, "visible");
    }

    /// `setenv` changed the process's environment, which code on another
    /// thread can read without the standard library's lock: the editor keeps
    /// its own table instead, and the process is left as it was.
    #[test]
    fn setenv_leaves_the_editors_process_alone() {
        let (ctx, env) = editor();
        run(r#"(setenv "RSEDIT_TEST_FOUR" "mine")"#, &env, &ctx);
        assert_eq!(
            run(r#"(getenv "RSEDIT_TEST_FOUR")"#, &env, &ctx),
            LispExp::string("mine".to_string())
        );
        assert!(
            std::env::var("RSEDIT_TEST_FOUR").is_err(),
            "the process never saw it"
        );
        let (other, other_env) = editor();
        assert!(
            run(r#"(getenv "RSEDIT_TEST_FOUR")"#, &other_env, &other).is_nil(),
            "nor another editor"
        );
    }

    /// A variable taken away is taken away from the programs started, though
    /// the process still has it.
    #[cfg(unix)]
    #[test]
    fn a_variable_taken_away_is_not_given_to_a_program() {
        let (ctx, env) = editor();
        run(r#"(setenv "HOME")"#, &env, &ctx);
        assert!(run(r#"(getenv "HOME")"#, &env, &ctx).is_nil());
        let seen = text_of(&run(
            r#"(shell-command-to-string "printf %s \"${HOME-gone}\"")"#,
            &env,
            &ctx,
        ));
        assert_eq!(seen, "gone");
    }

    // ----------------------------------------------------------------
    // Overstrike
    // ----------------------------------------------------------------

    /// The plain half of `(parse-overstrike TEXT)`.
    fn plain_of(answer: &LispExp<Ctx>) -> String {
        text_of(&answer.iter().next().expect("the plain text"))
    }

    /// The spans half, as (start, end, kind).
    fn spans_of(answer: &LispExp<Ctx>) -> Vec<(usize, usize, String)> {
        answer
            .iter()
            .nth(1)
            .expect("the spans")
            .iter()
            .map(|span| {
                let parts: Vec<LispExp<Ctx>> = span.iter().collect();
                let number = |exp: &LispExp<Ctx>| match exp {
                    LispExp::Number(n) => *n as usize,
                    other => panic!("expected a number, got {other:?}"),
                };
                let kind = match &parts[2] {
                    LispExp::Symbol(name) => name.to_string(),
                    other => panic!("expected a symbol, got {other:?}"),
                };
                (number(&parts[0]), number(&parts[1]), kind)
            })
            .collect()
    }

    #[test]
    fn overstruck_bold_gives_the_plain_word_and_a_bold_span() {
        let (ctx, env) = editor();
        // N\bNA\bAM\bME\bE -- how `man` writes a bold "NAME".
        let answer = run(
            "(parse-overstrike \"N\u{8}NA\u{8}AM\u{8}ME\u{8}E\")",
            &env,
            &ctx,
        );
        assert_eq!(plain_of(&answer), "NAME");
        // One span, not four: a word emphasised letter by letter is one
        // emphasised word, and an overlay per character would be thousands
        // for a page.
        assert_eq!(spans_of(&answer), vec![(0, 4, "bold".to_string())]);
    }

    #[test]
    fn overstruck_underline_gives_the_plain_word_and_an_underline_span() {
        let (ctx, env) = editor();
        // _\bf_\bi_\bl_\be -- how `man` writes an underlined "file".
        let answer = run(
            "(parse-overstrike \"_\u{8}f_\u{8}i_\u{8}l_\u{8}e\")",
            &env,
            &ctx,
        );
        assert_eq!(plain_of(&answer), "file");
        assert_eq!(spans_of(&answer), vec![(0, 4, "underline".to_string())]);
    }

    #[test]
    fn plain_text_has_no_spans() {
        let (ctx, env) = editor();
        let answer = run(r#"(parse-overstrike "plain text")"#, &env, &ctx);
        assert_eq!(plain_of(&answer), "plain text");
        assert!(spans_of(&answer).is_empty());
    }

    #[test]
    fn emphasis_in_the_middle_of_a_line_is_found_where_it_is() {
        // The case that needed overlays at all: a bold word inside a sentence,
        // which no syntax rule could match on.
        let (ctx, env) = editor();
        let answer = run(
            "(parse-overstrike \"see t\u{8}th\u{8}he\u{8}e file\")",
            &env,
            &ctx,
        );
        assert_eq!(plain_of(&answer), "see the file");
        assert_eq!(spans_of(&answer), vec![(4, 7, "bold".to_string())]);
    }

    #[test]
    fn two_runs_of_emphasis_are_two_spans() {
        let (ctx, env) = editor();
        let answer = run("(parse-overstrike \"a\u{8}a b c\u{8}c\")", &env, &ctx);
        assert_eq!(plain_of(&answer), "a b c");
        assert_eq!(
            spans_of(&answer),
            vec![(0, 1, "bold".to_string()), (4, 5, "bold".to_string())]
        );
    }

    #[test]
    fn bold_and_underline_next_to_each_other_do_not_merge() {
        let (ctx, env) = editor();
        let answer = run("(parse-overstrike \"a\u{8}a_\u{8}b\")", &env, &ctx);
        assert_eq!(plain_of(&answer), "ab");
        assert_eq!(
            spans_of(&answer),
            vec![(0, 1, "bold".to_string()), (1, 2, "underline".to_string())]
        );
    }

    #[test]
    fn a_backspace_at_the_start_removes_nothing_and_does_not_panic() {
        let (ctx, env) = editor();
        let answer = run("(parse-overstrike \"\u{8}abc\")", &env, &ctx);
        assert_eq!(plain_of(&answer), "abc");
    }

    #[test]
    fn a_trailing_backspace_does_not_panic() {
        let (ctx, env) = editor();
        let answer = run("(parse-overstrike \"abc\u{8}\")", &env, &ctx);
        assert_eq!(plain_of(&answer), "ab");
    }

    #[test]
    fn spans_are_offsets_into_the_plain_text_not_the_original() {
        // They are handed straight to `make-overlay`, so they have to index
        // the text that was actually inserted.
        let (ctx, env) = editor();
        let answer = run(
            "(parse-overstrike \"xx t\u{8}th\u{8}he\u{8}e\")",
            &env,
            &ctx,
        );
        let plain = plain_of(&answer);
        let (start, end, _) = spans_of(&answer)[0].clone();
        assert_eq!(&plain[start..end], "the");
    }

    // ----------------------------------------------------------------
    // Where rsedit's own pages live
    // ----------------------------------------------------------------

    #[test]
    fn the_pages_are_in_the_data_directory() {
        let (ctx, env) = editor();
        let man = text_of(&run(r#"(data-directory "man")"#, &env, &ctx));
        let data = crate::paths::shipped_data_dir().expect("the suite's data directory");
        assert_eq!(std::path::PathBuf::from(&man), data.join("man"));
        let page = data.join("man").join("workspace").join("buffers.txt");
        assert!(page.is_file(), "{man}");
    }

    #[test]
    fn a_page_of_any_category_is_listed_by_its_name_alone() {
        let (ctx, env) = editor();
        let listed: Vec<String> = run("(mapcar 'car (manpage--read-shipped-files))", &env, &ctx)
            .iter()
            .map(|name| text_of(&name))
            .collect();
        let mut expected: Vec<String> = man_pages().into_iter().map(|(name, _)| name).collect();
        // The interpreter's page, which the build puts among the others.
        expected.push("risp-base-index".to_string());
        expected.sort();
        assert_eq!(listed, expected);
    }

    #[test]
    fn data_directory_without_a_kind_is_the_root_of_it() {
        let (ctx, env) = editor();
        let root = text_of(&run("(data-directory)", &env, &ctx));
        let data = crate::paths::shipped_data_dir().expect("the suite's data directory");
        assert_eq!(std::path::PathBuf::from(&root), data);
    }

    #[test]
    fn a_section_and_compression_suffix_is_not_part_of_the_name() {
        let (ctx, env) = editor();
        for (file, expected) in [
            ("ls.1.gz", "ls"),
            ("printf.3", "printf"),
            ("git-rebase.1.bz2", "git-rebase"),
            ("noextension", "noextension"),
        ] {
            assert_eq!(
                text_of(&run(
                    &format!(r#"(manpage--strip-extensions "{file}")"#),
                    &env,
                    &ctx
                )),
                expected,
                "for {file}"
            );
        }
    }

    #[test]
    fn manpath_is_built_from_the_variable_with_the_platforms_separator() {
        let (ctx, env) = editor();
        let separator = if cfg!(windows) { ";" } else { ":" };
        // An empty directory in front stands for the system's own places, as
        // in MANPATH=:/one, and has to reach `man` like the others.
        for (path, expected) in [
            (r#"'("/one" "/two")"#, format!("/one{separator}/two")),
            (r#"'("" "/one")"#, format!("{separator}/one")),
        ] {
            run(&format!("(setq manpage-path {path})"), &env, &ctx);
            run(
                r#"(manpage--system-page "rsedit-no-such-page")"#,
                &env,
                &ctx,
            );
            let given = text_of(&run(r#"(getenv "MANPATH")"#, &env, &ctx));
            assert_eq!(given, expected, "for {path}");
        }
    }

    // ----------------------------------------------------------------
    // Lookup order
    // ----------------------------------------------------------------

    #[test]
    fn rsedits_own_page_is_found() {
        // Shipped in a directory of man/, carried in the executable and
        // written out into the data directory's `man` when the editor starts.
        let (ctx, env) = editor();
        let page = run(r#"(manpage--rsedit-page "buffers")"#, &env, &ctx);
        assert!(!page.is_nil(), "the shipped `buffers` page should be found");
        assert!(text_of(&page).contains("where text lives"));
    }

    #[test]
    fn a_name_with_no_rsedit_page_falls_through() {
        let (ctx, env) = editor();
        assert!(run(r#"(manpage--rsedit-page "no-such-topic")"#, &env, &ctx).is_nil());
    }

    #[test]
    fn opening_an_rsedit_page_shows_it_in_the_manual_buffer() {
        let (ctx, env) = editor();
        run(r#"(manpage "windows")"#, &env, &ctx);
        assert_eq!(ctx.get_current_buffer_name(), "*Manual*");
        assert!(text_of(&run("(buffer-string)", &env, &ctx)).contains("what shows a buffer"));
    }

    #[test]
    fn the_manual_buffer_is_read_only() {
        let (ctx, env) = editor();
        run(r#"(manpage "windows")"#, &env, &ctx);
        let before = text_of(&run("(buffer-string)", &env, &ctx));
        run(r#"(goto-char 0) (insert "typed")"#, &env, &ctx);
        assert_eq!(text_of(&run("(buffer-string)", &env, &ctx)), before);
    }

    #[test]
    fn a_name_that_is_nowhere_says_so() {
        let (ctx, env) = editor();
        let before = ctx.get_current_buffer_name();
        run(
            r#"(manpage "definitely-not-a-manual-page-xyzzy")"#,
            &env,
            &ctx,
        );
        assert_eq!(
            ctx.get_current_buffer_name(),
            before,
            "nothing should have been opened"
        );
    }

    // ----------------------------------------------------------------
    // From a page to another
    // ----------------------------------------------------------------

    /// The page the manual buffer shows, by the name in its NAME section.
    fn page_shown(env: &Arc<Env<Ctx>>, ctx: &Ctx) -> String {
        assert_eq!(ctx.get_current_buffer_name(), "*Manual*");
        let text = text_of(&run("(buffer-string)", env, ctx));
        let line = text.lines().nth(1).expect("the line of the NAME");
        line.split_whitespace()
            .next()
            .expect("the page's name")
            .to_string()
    }

    #[test]
    fn a_line_of_the_index_leads_to_its_page_and_back_to_the_line() {
        let (ctx, env) = editor();
        run(r#"(manpage "index")"#, &env, &ctx);
        // An entry, the name and what the page is about, and a task, with
        // its page in the last column: from the start of the line, and from
        // a word of it that is no page.
        for (found, word, page) in [
            ("\n        killing  ", "cutting", "killing"),
            ("  C-x C-s  ", "save", "files"),
        ] {
            run(
                &format!(r#"(goto-char 0) (re-search-forward "{found}") (beginning-of-line)"#),
                &env,
                &ctx,
            );
            for to in ["(point)", &format!(r#"(search-forward "{word}")"#)] {
                let from = run(&format!("(goto-char {to}) (point)"), &env, &ctx);
                run("(manpage-at-point)", &env, &ctx);
                assert_eq!(page_shown(&env, &ctx), page);
                assert_eq!(run("(point)", &env, &ctx), LispExp::number(0.0));
                run("(manpage-back)", &env, &ctx);
                assert_eq!(page_shown(&env, &ctx), "index");
                assert_eq!(run("(point)", &env, &ctx), from);
            }
        }
    }

    #[test]
    fn the_word_under_the_cursor_comes_before_the_entry_of_its_line() {
        let (ctx, env) = editor();
        run(r#"(manpage "index")"#, &env, &ctx);
        // The last line, names between commas, is no entry: the word decides.
        run(
            r#"(goto-char 0) (search-forward "SEE ALSO") (search-forward "rsedit")"#,
            &env,
            &ctx,
        );
        run("(manpage-at-point)", &env, &ctx);
        assert_eq!(page_shown(&env, &ctx), "rsedit");
        run("(manpage-back) (beginning-of-line)", &env, &ctx);
        run("(manpage-at-point)", &env, &ctx);
        assert_eq!(page_shown(&env, &ctx), "index");
        assert_eq!(ctx.get_echo_message(), "No word here");
    }

    #[test]
    fn going_back_goes_through_the_pages_and_stops_at_the_first() {
        let (ctx, env) = editor();
        run("(manpage-back)", &env, &ctx);
        assert_eq!(ctx.get_echo_message(), "No earlier page");
        for page in ["index", "buffers", "windows"] {
            run(&format!(r#"(manpage "{page}")"#), &env, &ctx);
        }
        // A page closed is still one to go back to.
        run("(close-buffer manpage-buffer-name)", &env, &ctx);
        run(r#"(manpage "files")"#, &env, &ctx);
        for page in ["windows", "buffers", "index", "index"] {
            run("(manpage-back)", &env, &ctx);
            assert_eq!(page_shown(&env, &ctx), page);
        }
        assert_eq!(ctx.get_echo_message(), "No earlier page");
    }

    #[test]
    fn the_prompt_with_nothing_typed_opens_the_index() {
        let (ctx, env) = editor();
        run("(manpage-prompt)", &env, &ctx);
        run("(minibuffer-confirm)", &env, &ctx);
        assert_eq!(page_shown(&env, &ctx), "index");
    }

    #[test]
    fn rsedits_pages_are_offered_for_completion() {
        let (ctx, env) = editor();
        let found = run(r#"(manpage-candidates "buf")"#, &env, &ctx);
        let names: Vec<String> = found.iter().map(|item| text_of(&item)).collect();
        assert!(names.contains(&"buffers".to_string()), "got {names:?}");
    }

    // ----------------------------------------------------------------
    // The system's pages, where there are any
    // ----------------------------------------------------------------

    #[test]
    fn a_system_page_is_rendered_without_overstrike() {
        if !has_man() {
            return;
        }
        let (ctx, env) = editor();
        run(r#"(manpage "man")"#, &env, &ctx);
        let shown = text_of(&run("(buffer-string)", &env, &ctx));
        if shown.is_empty() {
            // `man` is installed but has no pages -- a minimal container.
            return;
        }
        assert!(
            !shown.contains('\u{8}'),
            "no backspace should survive into the buffer"
        );
    }

    // ----------------------------------------------------------------
    // The headings
    // ----------------------------------------------------------------

    /// A comma or a hyphen made plain text of a heading, and so did a letter
    /// with an accent, in the pages of the system.
    #[test]
    fn a_heading_is_coloured_whatever_is_between_its_words() {
        let (ctx, _env) = editor();
        let grammar = ctx.modes(|modes| modes.get("manpage-mode").expect("it").grammar.clone());
        let heading = |line: &str| {
            let (spans, _) = highlight_line(&grammar, line, &SyntaxState::default());
            let whole = line.chars().count();
            spans
                .iter()
                .any(|span| &*span.face.name() == "keyword" && (span.start, span.end) == (0, whole))
        };
        // Every page of the editor's manual, of Risp's too.
        let mut pages = man_pages();
        pages.push(("risp-base-index".into(), risp::BASE_FUNCTION_INDEX.into()));
        for (page, text) in &pages {
            for line in text.lines().filter(|line| !line.is_empty()) {
                assert_eq!(heading(line), !line.starts_with(' '), "{page}: {line:?}");
            }
        }
        for line in [
            "SEE ALSO",
            "EXIT-STATUS",
            "COPYRIGHT & LICENSE",
            "VARIABILI D'AMBIENTE",
            "CONFORMITÀ",
            "ÜBERSICHT",
        ] {
            assert!(heading(line), "{line:?}");
        }
        for line in [
            "LVMSADC(8)                                        LVMSADC(8)",
            "GNU coreutils 9.4          April 2024                  LS(1)",
            "Prose at the left margin.",
            "    AN INDENTED LINE",
            "-V",
        ] {
            assert!(!heading(line), "{line:?}");
        }
    }

    // ----------------------------------------------------------------
    // A name is not a command
    // ----------------------------------------------------------------

    /// The name went to the shell as it was: `printf;touch FILE` made FILE,
    /// and `printf(3)` was a syntax error that read like a missing page.
    #[cfg(unix)]
    #[test]
    fn a_name_reaches_man_and_not_the_shell() {
        let (ctx, env) = editor();
        let made = std::env::temp_dir().join(format!("rsedit-man-{}", std::process::id()));
        let _ = std::fs::remove_file(&made);
        run(
            &format!(
                r#"(manpage--system-page "printf;touch {}")"#,
                made.display()
            ),
            &env,
            &ctx,
        );
        assert!(!made.exists(), "the shell ran what followed the ;");
        assert_eq!(
            text_of(&run(r#"(manpage--man-arguments "printf(3)")"#, &env, &ctx)),
            "'3' 'printf'",
            "a section in brackets, as Emacs reads it"
        );
        assert_eq!(
            text_of(&run(r#"(manpage--man-arguments "a b*")"#, &env, &ctx)),
            "'a b*'"
        );
    }

    /// The editor's own page was a path made by joining the name: `../`
    /// left the directory of the pages.
    #[test]
    fn an_editor_page_name_cannot_leave_its_directory() {
        let (ctx, env) = editor();
        for (name, allowed) in [
            ("shell", true),
            ("risp-base-index", true),
            ("risp-modules", true),
            ("../secret", false),
            ("a/b", false),
            ("..", false),
            ("x..y", false),
        ] {
            let answer = run(
                &format!(r#"(manpage--rsedit-page-name-p {name:?})"#),
                &env,
                &ctx,
            );
            assert_eq!(answer.is_truthy(), allowed, "{name}");
        }
    }
}
