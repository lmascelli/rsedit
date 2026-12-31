//! `git-blame.lisp`: headings over the lines of a file that say which commit
//! they are from.
//!
//! Design: `doc/architettura-editor.typ, <mod-git-blame>`.
#[cfg(test)]
mod tests {
    use crate::tests::git_support::{Editor, Repository};

    /// An editor that visits the file NAME of REPOSITORY, with the module.
    fn on(repository: &Repository, name: &str) -> Editor {
        let editor = Editor::new();
        editor.load(&["compare", "git-diff", "git-blame"]);
        editor.run(r#"(define-key nil "C-x v g" 'git-blame)"#);
        editor.run(&format!("(find-file \"{}\")", repository.lisp(name)));
        editor
    }

    /// The headings over the lines of the current buffer, each with the
    /// number of the line it is over, without the hash and the day.
    fn headings(editor: &Editor) -> Vec<String> {
        let mut found = Vec::new();
        for line in 1..=editor.lines().len() + 1 {
            let text = editor.printed(&format!(
                "(mapcar 'car (seq-filter (lambda (text) (eq (nth 2 text) 'git-blame))
                    (virtual-text-at (line-column-to-position {line} 0))))"
            ));
            if text != "nil" {
                let text = text.trim_start_matches("(\"").trim_end_matches("\")");
                let short = match text.split_once(" 2026-01-02 ") {
                    Some((hash, rest)) if hash.len() == 7 => rest,
                    _ => text,
                };
                found.push(format!("{line} {short}"));
            }
        }
        found
    }

    /// A repository whose file a has lines of three commits, and had another
    /// name in the first two of them.
    fn written(name: &str) -> Repository {
        let repository = Repository::new(name, &[("old", "1\n2\n3\n4\n5\n6\n")]);
        repository.commit("Two", &[("old", "1\ntwo\n3\n4\n5\n6\n")]);
        repository.git(&["mv", "old", "a"]);
        repository.commit("Renamed", &[]);
        repository.commit("Five", &[("a", "1\ntwo\n3\n4\nfive\n6\n")]);
        repository
    }

    #[test]
    fn a_heading_over_each_group_of_lines_says_what_commit_they_are_from() {
        let repository = written("m-headings");
        let editor = on(&repository, "a");
        editor.press("C-x v g");
        assert_eq!(
            headings(&editor),
            [
                "1 Ada  First",
                "2 Ada  Two",
                "3 Ada  First",
                "5 Ada  Five",
                "6 Ada  First"
            ]
        );
        assert_eq!(
            editor.echo(),
            "3 commits: n p next and previous, <ret> shows it, b goes before it, q ends"
        );
        assert_eq!(
            editor.printed("(car (car (virtual-text-at (point-min))))"),
            format!("\"{} 2026-01-02 Ada  First\"", repository.hash("HEAD~3"))
        );
        // The text is as it was, and is not to be changed meanwhile.
        assert_eq!(editor.lines(), ["1", "two", "3", "4", "five", "6"]);
        editor.press("x");
        assert_eq!(editor.lines()[0], "1");
        editor.press("q");
        assert!(headings(&editor).is_empty());
        editor.press("x");
        assert_eq!(editor.lines()[0], "x1");
    }

    #[test]
    fn the_keys_go_from_group_to_group() {
        let repository = written("m-move");
        let editor = on(&repository, "a");
        editor.press("C-x v g C-n C-n C-n");
        let line = || editor.printed("(line-number-at-point)");
        for (key, there) in [
            ("p", "3"),
            ("p", "2"),
            ("n", "3"),
            ("n", "5"),
            ("P", "5"),
            ("n", "6"),
            ("P", "3"),
            ("P", "1"),
            ("N", "3"),
            ("N", "6"),
        ] {
            editor.press(key);
            assert_eq!(line(), there, "after {key}");
        }
        editor.press("n");
        assert_eq!(editor.echo(), "There is no other that way");
        editor.press("N");
        assert_eq!(editor.echo(), "This commit has no other lines that way");
    }

    #[test]
    fn a_commit_is_shown_at_the_line() {
        let repository = written("m-show");
        let editor = on(&repository, "a");
        editor.press("C-x v g n <ret>");
        assert_eq!(
            editor.ctx.get_current_buffer_name(),
            repository.buffer("git-show")
        );
        assert_eq!(editor.line(), "+two");
        editor.press("q");
        assert_eq!(editor.ctx.get_current_buffer_name(), "a");
        // Beside, without leaving.
        editor.press("n C-n o");
        assert_eq!(editor.ctx.get_current_buffer_name(), "a");
        assert!(
            editor
                .text(&repository.buffer("git-show"))
                .contains("\n    First\n")
        );
        editor.press("w");
        let hash = repository.git(&["rev-parse", "HEAD~3"]);
        assert_eq!(editor.echo(), format!("Copied {}", hash.trim()));
        // At once after it, it takes its place, and is not added to it.
        editor.press("C-u w");
        assert_eq!(
            editor.printed("(list (current-kill 0) (current-kill 1))"),
            format!(
                "(\"{} (First, 2026-01-02)\" nil)",
                repository.hash("HEAD~3")
            )
        );
    }

    #[test]
    fn the_file_before_a_commit_has_headings_of_its_own() {
        let repository = written("m-before");
        let editor = on(&repository, "a");
        editor.press("C-x v g n n n b");
        assert_eq!(
            editor.ctx.get_current_buffer_name(),
            format!("a ({})", repository.hash("HEAD~1"))
        );
        assert_eq!(editor.line(), "5");
        assert_eq!(
            headings(&editor),
            ["1 Ada  First", "2 Ada  Two", "3 Ada  First"]
        );
        // Through the name it had before.
        editor.press("p p b");
        assert_eq!(
            editor.ctx.get_current_buffer_name(),
            format!("old ({})", repository.hash("HEAD~3"))
        );
        assert_eq!(editor.line(), "2");
        editor.press("b");
        assert_eq!(
            editor.echo(),
            "This is the first commit that has the file: there is nothing before"
        );
        // And back, one after the other, with the headings that were there.
        editor.press("q");
        assert_eq!(editor.line(), "two");
        editor.press("q");
        assert_eq!(editor.ctx.get_current_buffer_name(), "a");
        assert_eq!(editor.line(), "five");
        assert_eq!(headings(&editor).len(), 5);
        assert_eq!(
            editor.printed(
                "(seq-filter (lambda (name) (string-search \"(\" name)) (all-buffer-names))"
            ),
            "nil"
        );
    }

    #[test]
    fn what_is_not_committed_says_so_saved_or_not() {
        let repository = written("m-unsaved");
        repository.write("a", "1\ntwo\nthree\n4\nfive\n6\n");
        let editor = on(&repository, "a");
        editor.press("n e w <ret>");
        editor.press("C-x v g");
        assert_eq!(
            headings(&editor),
            [
                "1 Not committed yet",
                "2 Ada  First",
                "3 Ada  Two",
                "4 Not committed yet",
                "5 Ada  First",
                "6 Ada  Five",
                "7 Ada  First"
            ]
        );
        assert!(editor.echo().starts_with("3 commits: "));
        editor.run("(goto-line 4)");
        editor.press("w");
        assert_eq!(editor.echo(), "This line is not committed yet");
        // Before it is the last commit.
        editor.press("b");
        assert_eq!(
            editor.ctx.get_current_buffer_name(),
            format!("a ({})", repository.hash("HEAD"))
        );
        assert_eq!(editor.line(), "3");
        editor.press("q");
        // Return shows what the file has different, saved first.
        editor.press("<ret>");
        assert_eq!(editor.question(), "Save a first? (y or n)");
        editor.press("y");
        assert_eq!(editor.lines()[0], "Changes since HEAD in a");
        editor.press("q");
        // Committed, it is from that commit, and only then is git asked again.
        repository.git(&["commit", "-qam", "Three"]);
        editor.run("(run-hook-with-args \"git-change-functions\" (git-root))");
        assert_eq!(headings(&editor)[0], "1 Ada  Three");
        assert_eq!(headings(&editor)[3], "4 Ada  Three");
        let asked = editor.printed("git--count");
        editor.run("(run-hook-with-args \"git-change-functions\" (git-root))");
        assert_eq!(
            editor
                .printed("git--count")
                .parse::<f64>()
                .expect("a number"),
            asked.parse::<f64>().expect("a number") + 1.0
        );
    }

    #[test]
    fn a_text_not_saved_is_given_to_git_as_the_repository_has_it() {
        let repository = Repository::new("m-coding", &[("dos", "1\r\n2\r\n3\r\n")]);
        repository.write("signed", "\u{feff}1\n2\n");
        repository.write_bytes("latin", b"caff\xe8\nte\n");
        repository.commit("Others", &[]);
        for (name, expected) in [
            ("dos", vec!["1 Ada  First", "4 Not committed yet"]),
            ("signed", vec!["1 Ada  Others", "3 Not committed yet"]),
        ] {
            let editor = on(&repository, name);
            editor.press("M-> n e w C-x v g");
            assert_eq!(headings(&editor), expected, "{name}");
            assert!(editor.printed("(buffer-modified-p)") == "t");
        }
        // Git reads and writes in one coding: this one is to be saved.
        let editor = on(&repository, "latin");
        editor.press("M-> n e w C-x v g");
        assert_eq!(editor.question(), "Save latin first? (y or n)");
        editor.press("n");
        assert_eq!(editor.echo(), "Save it first: git reads the file");
        assert_eq!(editor.printed("(buffer-read-only-p)"), "nil");
        editor.press("C-x v g y");
        assert_eq!(headings(&editor), ["1 Ada  Others", "3 Not committed yet"]);
        assert_eq!(editor.lines()[0], "caffè");
    }

    #[test]
    fn the_region_asks_about_the_lines_it_is_over() {
        let repository = written("m-region");
        let editor = on(&repository, "a");
        editor.run("(goto-line 2) (set-mark (point)) (goto-line 4)");
        editor.press("C-x v g");
        // The empty one is where they end.
        assert_eq!(headings(&editor), ["2 Ada  Two", "3 Ada  First", "4 "]);
        editor.press("<ret>");
        assert_eq!(editor.echo(), "It was not asked who wrote this line");
        editor.press("p b");
        // There it is every line again.
        assert_eq!(
            editor.echo(),
            "This is the first commit that has the file: there is nothing before"
        );
        editor.press("p b");
        assert_eq!(headings(&editor), ["1 Ada  First"]);
    }

    #[test]
    fn a_version_is_asked_about_as_it_is() {
        let repository = written("m-version");
        repository.write("a", "1\ntwo\n3\n4\nfive\nsix\n");
        repository.git(&["add", "a"]);
        repository.write("a", "0\n");
        let editor = on(&repository, "a");
        editor.run("(git-show-version)");
        editor.answer("HEAD~1");
        editor.press("C-x v g");
        assert_eq!(
            headings(&editor),
            ["1 Ada  First", "2 Ada  Two", "3 Ada  First"]
        );
        // q takes the headings away, and only then closes it.
        editor.press("q");
        assert_eq!(
            (
                headings(&editor).len(),
                editor.ctx.get_current_buffer_name()
            ),
            (0, "a (HEAD~1)".into())
        );
        // What it was called is another commit by now.
        repository.git(&["commit", "-q", "--allow-empty", "-m", "Empty", "--only"]);
        repository.git(&["commit", "-q", "--allow-empty", "-m", "Empty", "--only"]);
        editor.press("C-x v g");
        assert_eq!(headings(&editor)[1], "2 Ada  Two");
        assert_eq!(headings(&editor)[3], "5 Not committed yet");
        editor.press("q q");
        // The index is no commit.
        editor.run(&format!(
            "(git-diff--find-version \"{}\" \"\" \"a\" \"index\"
               (lambda (target) (diff--with-buffer target 'switch-to-buffer)))",
            repository.lisp("")
        ));
        editor.press("C-x v g");
        assert_eq!(headings(&editor)[4], "6 Not committed yet");
    }

    #[test]
    fn a_version_shown_from_a_diff_is_of_the_commit_on_its_side() {
        let repository = written("m-side");
        let editor = on(&repository, "a");
        editor.press("C-x v g n n n <ret>");
        assert_eq!(editor.line(), "+five");
        editor.press("<ret> C-x v g");
        assert_eq!(
            editor.ctx.get_current_buffer_name(),
            format!("a ({})", repository.hash("HEAD"))
        );
        assert_eq!(headings(&editor).len(), 5);
        assert_eq!(headings(&editor)[3], "5 Ada  Five");
        // The line that went away is of the commit before.
        editor.run(&format!(
            "(switch-to-buffer \"{}\")",
            repository.buffer("git-show")
        ));
        editor.go("-5");
        editor.press("<ret> C-x v g");
        assert_eq!(
            editor.ctx.get_current_buffer_name(),
            format!("a (before {})", repository.hash("HEAD"))
        );
        assert_eq!(
            headings(&editor),
            ["1 Ada  First", "2 Ada  Two", "3 Ada  First"]
        );
    }

    #[test]
    fn headings_end_with_what_the_buffer_was_before_them() {
        let repository = written("m-end");
        let editor = on(&repository, "a");
        // The same key, or the file to be changed.
        editor.press("C-x v g C-x v g");
        assert!(headings(&editor).is_empty());
        editor.press("C-x v g C-x C-q");
        assert!(headings(&editor).is_empty());
        assert_eq!(editor.printed("(buffer-read-only-p)"), "nil");
        // One that was read-only still is.
        editor.press("C-x C-q C-x v g g q");
        assert_eq!(editor.printed("(buffer-read-only-p)"), "t");
        editor.press("C-x C-q");
        // Read again, the file has new ones.
        editor.press("C-x v g");
        repository.write("a", "1\nzwei\n3\n4\nfive\n6\n");
        editor.run("(revert-buffer-async)");
        assert_eq!(headings(&editor)[1], "2 Not committed yet");
        editor.press("x");
        assert_eq!(editor.lines()[1], "zwei");
        // Given up before git has answered, there are none.
        editor.press("q");
        editor.press_quickly("C-x v g q");
        editor.settle();
        assert!(headings(&editor).is_empty());
        assert_eq!(editor.printed("(buffer-read-only-p)"), "nil");
    }

    #[test]
    fn a_file_git_does_not_know_has_no_headings() {
        let repository = Repository::new("m-none", &[("a", "1\n")]);
        repository.write("new", "1\n");
        let editor = on(&repository, "new");
        editor.press("C-x v g");
        assert_eq!(editor.echo(), "git blame: no such path 'new' in HEAD");
        assert_eq!(
            editor.printed("(list (buffer-read-only-p) (minor-mode-p 'git-blame-mode))"),
            "(nil nil)"
        );
        editor.run("(switch-to-buffer \"*scratch*\")");
        editor.press("C-x v g");
        assert_eq!(editor.echo(), "This buffer visits no file");
        repository.write("empty", "");
        repository.commit("Empty", &[]);
        editor.run(&format!("(find-file \"{}\")", repository.lisp("empty")));
        editor.press("C-x v g");
        assert_eq!(editor.echo(), "The file is empty: nobody wrote it");
        assert_eq!(editor.printed("(buffer-read-only-p)"), "nil");
        // Every setting git has can be given.
        repository.write("a", "  1\n");
        repository.git(&["commit", "-qam", "Indented"]);
        editor.run(&format!("(find-file \"{}\")", repository.lisp("a")));
        editor.press("C-x v g");
        assert_eq!(headings(&editor), ["1 Ada  Indented"]);
        editor.run("(setq git-blame-options '(\"-w\"))");
        editor.press("g");
        assert_eq!(headings(&editor), ["1 Ada  First"]);
    }
}
