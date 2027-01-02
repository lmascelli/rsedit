//! `git-changes.lisp`: signs in the margin of a file beside the lines that are
//! not those of the last commit, and what is done with them.
//!
//! Design: `doc/architettura-editor.typ, <mod-git-changes>`.
#[cfg(test)]
mod tests {
    use crate::tests::git_support::{Editor, Repository};
    use crate::ui::Face;

    const TEN: &str = "1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n";

    /// TEN with a line changed, two in place of one, and the last one gone.
    const EDITED: &str = "1\ntwo\n3\n4\nfive\n5+\n6\n7\n8\n9\n";

    /// An editor with the module, and the keys the shipped configuration has.
    fn editor() -> Editor {
        let editor = Editor::new();
        editor.load(&["compare", "git-diff", "git-changes"]);
        // Keep signs synchronous even if the test thread is descheduled.
        // a_long_file_waits_for_a_pause overrides this to exercise the timer.
        editor.run("(setq compare--slow 3600)");
        editor.run(
            r#"(dolist (binding '(("n" . git-changes-next) ("p" . git-changes-previous)
                                  ("h" . git-changes-show) ("k" . git-changes-revert)
                                  ("s" . git-changes-stage)))
                 (define-key nil (concat "C-x v " (car binding)) (cdr binding)))"#,
        );
        editor
    }

    fn visit(editor: &Editor, repository: &Repository, name: &str) {
        editor.run(&format!("(find-file \"{}\")", repository.lisp(name)));
    }

    /// An editor that visits the file NAME of REPOSITORY.
    fn on(repository: &Repository, name: &str) -> Editor {
        let editor = editor();
        visit(&editor, repository, name);
        editor
    }

    /// The rows of the window that have a sign.
    fn signs(editor: &Editor) -> Vec<String> {
        let mut rows = editor.shown();
        rows.retain(|row| !row.starts_with("  ") && !row.is_empty());
        rows
    }

    /// The face of the sign beside each row of the window that has one.
    fn colours(editor: &Editor) -> Vec<Face> {
        let frame = editor.ctx.snapshot(&editor.env, 80, 40);
        let signs = frame.views[0].gutter.iter().map(|cell| cell.signs);
        signs.filter_map(|signs| signs[0]).collect()
    }

    /// What is said beside the keys that go on from a command, without them.
    fn said(editor: &Editor) -> String {
        let offer = editor.offer();
        let keys = "  (n next, p previous, h old text)";
        offer
            .strip_suffix(keys)
            .unwrap_or_else(|| panic!("no keys are offered: {offer:?}, {:?}", editor.echo()))
            .to_string()
    }

    // -----------------------------------------------------------------------
    // The signs
    // -----------------------------------------------------------------------

    #[test]
    fn the_margin_says_what_is_new_changed_and_gone_as_you_type() {
        let repository = Repository::new("c-type", &[("a", "1\n2\n3\n4\n5\n6\n")]);
        let editor = on(&repository, "a");
        // The column is there from the start: the text does not move later.
        assert_eq!(editor.shown(), ["  1", "  2", "  3", "  4", "  5", "  6"]);
        editor.press("x");
        assert_eq!(signs(&editor), ["~ x1"]);
        editor.press("C-n C-n C-a n e w <ret>");
        assert_eq!(signs(&editor), ["~ x1", "+ new"]);
        editor.press("C-n C-k C-k");
        assert_eq!(
            editor.shown(),
            ["~ x1", "  2", "+ new", "  3", "- 5", "  6"]
        );
        let faces = ["diff-changed", "diff-added", "diff-removed"].map(Face::intern);
        assert_eq!(colours(&editor), faces);
        // Saving it changes nothing: the last commit is what it was.
        editor.press("C-x C-s");
        assert_eq!(signs(&editor).len(), 3);
        // At the end there is no line after those that are gone.
        editor.press("C-n C-k C-k");
        assert_eq!(signs(&editor), ["~ x1", "+ new", "- 5"]);
        editor.run("(while (equal (undo) t))");
        while editor.text("a") != "1\n2\n3\n4\n5\n6\n" {
            let before = editor.text("a");
            editor.press("C-/");
            assert_ne!(editor.text("a"), before, "nothing is left to undo");
        }
        assert_eq!(signs(&editor), [""; 0]);
    }

    #[test]
    fn a_line_split_and_an_empty_file_have_signs_too() {
        let repository = Repository::new("c-edges", &[("a", "one two\n"), ("b", "")]);
        let editor = on(&repository, "a");
        editor.press("C-f C-f C-f <ret>");
        assert_eq!(editor.shown(), ["~ one", "~  two"]);
        editor.press("C-x h C-w");
        assert_eq!(editor.shown(), [""; 0]);
        editor.press("C-x v h");
        assert_eq!(editor.shown(), ["  one two"]);
        editor.press("C-x v k");
        assert_eq!(editor.text("a"), "one two\n");
        visit(&editor, &repository, "b");
        editor.press("x");
        assert_eq!(signs(&editor), ["+ x"]);
    }

    #[test]
    fn the_signs_can_be_others() {
        let repository = Repository::new("c-signs", &[("a", TEN)]);
        repository.write("a", EDITED);
        let editor = editor();
        editor.run(r#"(setq git-changes-signs '("a" "c" "d"))"#);
        visit(&editor, &repository, "a");
        assert_eq!(signs(&editor), ["c two", "c five", "c 5+", "d 9"]);
    }

    #[test]
    fn a_file_is_compared_by_the_text_it_has() {
        let repository = Repository::new("c-bytes", &[]);
        let files: [(&str, &[u8]); 3] = [
            ("windows", b"one\r\ntwo\r\nthree\r\n"),
            ("signed", b"\xef\xbb\xbfone\ntwo\nthree\n"),
            ("latin", b"one\ncitt\xe0\nthree\n"),
        ];
        for (name, bytes) in files {
            repository.write_bytes(name, bytes);
        }
        repository.commit("Three files", &[]);
        for (name, _) in files {
            let editor = on(&repository, name);
            assert_eq!(signs(&editor), [""; 0], "{name}");
            editor.press("x M-> C-p C-k C-x v h");
            assert_eq!(
                editor.shown()[..],
                ["~ xone", editor.shown()[1].as_str(), "  three", "~"],
                "{name}"
            );
        }
    }

    #[test]
    fn a_long_file_waits_for_a_pause() {
        let repository = Repository::new("c-slow", &[("a", TEN)]);
        let editor = on(&repository, "a");
        // What takes longer than nothing is slow.
        editor.run("(setq compare--slow -1)");
        editor.press("x");
        assert_eq!(signs(&editor), ["~ x1"]);
        editor.press("y");
        editor.run("(goto-line 5)");
        editor.press("z");
        assert_eq!(signs(&editor), ["~ xy1"], "not yet");
        // A command has them right at once.
        editor.press("C-x v p");
        assert_eq!(signs(&editor), ["~ xy1", "~ z5"]);
        editor.press("M-> w");
        assert_eq!(signs(&editor), ["~ xy1", "~ z5"]);
        editor.pause();
        assert_eq!(signs(&editor), ["~ xy1", "~ z5", "+ w"]);
    }

    // -----------------------------------------------------------------------
    // Going to them
    // -----------------------------------------------------------------------

    #[test]
    fn n_and_p_go_on_from_a_change_until_another_key() {
        let repository = Repository::new("c-go", &[("a", TEN)]);
        repository.write("a", EDITED);
        let editor = on(&repository, "a");
        editor.press("C-x v n");
        assert_eq!(editor.line(), "two");
        assert_eq!(said(&editor), "Change 1 of 3, +1 -1");
        editor.press("n");
        assert_eq!(editor.line(), "five");
        assert_eq!(said(&editor), "Change 2 of 3, +2 -1");
        editor.press("n");
        assert_eq!(editor.printed("(= (point) (point-max))"), "t");
        assert_eq!(said(&editor), "Change 3 of 3, +0 -1");
        editor.press("n");
        assert_eq!(said(&editor), "Change 3 of 3, +0 -1: no more changes");
        editor.press("p C-n");
        assert_eq!(editor.line(), "5+");
        assert_eq!(editor.offer(), "");
        // First to where the lines point is on begin.
        editor.press("C-x v p");
        assert_eq!(editor.line(), "five");
        editor.press("p p");
        assert_eq!(said(&editor), "Change 1 of 3, +1 -1: no earlier changes");
        editor.press("C-u 2 C-x v n");
        assert_eq!(said(&editor), "Change 3 of 3, +0 -1");
        // Any other key does what it does.
        editor.press("p x");
        assert_eq!(editor.line(), "xfive");
        assert_eq!(editor.offer(), "");
        editor.press("n");
        assert_eq!(editor.line(), "xnfive");
    }

    #[test]
    fn the_keys_that_go_on_can_be_others() {
        let repository = Repository::new("c-keys", &[("a", TEN)]);
        repository.write("a", EDITED);
        let editor = on(&repository, "a");
        editor.run("(setq git-changes-repeat-keys '((\"j\" . git-changes-next) (\"k\" . git-changes-revert)))");
        editor.press("C-x v n j k");
        assert_eq!(editor.text("a"), EDITED.replace("five\n5+", "5"));
        assert_eq!(
            editor.offer(),
            "Change taken out; not saved yet  (j next, k put it back)"
        );
        editor.run("(setq git-changes-repeat-keys nil)");
        editor.press("M-< C-x v n");
        assert_eq!(editor.offer(), "");
        assert_eq!(editor.echo(), "Change 1 of 2, +1 -1");
    }

    #[test]
    fn a_command_waits_for_git_unless_another_is_given() {
        let repository = Repository::new("c-wait", &[("a", TEN)]);
        repository.write("a", EDITED);
        let editor = editor();
        editor.start(&format!("(find-file \"{}\")", repository.lisp("a")));
        editor.press_quickly("C-x v n n");
        assert_eq!(editor.line(), "five");
        assert_eq!(said(&editor), "Change 2 of 3, +2 -1");
        editor.press("M-<");
        editor.start("(git-changes--outdated)");
        editor.press_quickly("C-x v n C-f");
        assert_eq!(editor.printed("(point)"), "1");
        assert_eq!(editor.offer(), "");
    }

    #[test]
    fn a_change_out_of_a_narrowed_buffer_is_not_gone_to() {
        let repository = Repository::new("c-narrow", &[("a", TEN)]);
        repository.write("a", EDITED);
        let editor = on(&repository, "a");
        editor.run(
            "(narrow-to-region (line-column-to-position 3 0) (line-column-to-position 8 0))
             (goto-char (point-min))",
        );
        editor.press("C-x v n");
        assert_eq!(editor.line(), "five");
        editor.press("n");
        assert_eq!(said(&editor), "No more changes in this part of the file");
        assert_eq!(editor.line(), "five");
        editor.press("C-x v k");
        editor.run("(widen)");
        assert_eq!(editor.text("a"), EDITED.replace("five\n5+", "5"));
    }

    // -----------------------------------------------------------------------
    // What was there before
    // -----------------------------------------------------------------------

    #[test]
    fn what_was_there_is_shown_over_the_change_and_stays_with_it() {
        let repository = Repository::new("c-old", &[("a", TEN)]);
        repository.write("a", EDITED);
        let editor = on(&repository, "a");
        editor.press("C-x v n n h");
        assert_eq!(said(&editor), "Change 2 of 3, +2 -1");
        assert_eq!(
            editor.shown()[..7],
            ["  1", "~ two", "  3", "  4", "  5", "~ five", "~ 5+"]
        );
        // The rows are not text, and point does not go on them.
        assert_eq!(editor.text("a"), EDITED);
        editor.press("M-< x C-e <ret>");
        assert_eq!(
            editor.shown()[..8],
            ["~ x1", "~", "~ two", "  3", "  4", "  5", "~ five", "~ 5+"]
        );
        editor.go("five");
        editor.press("C-x v h");
        assert!(!editor.shown().contains(&"  5".to_string()));
        // Every one, and then none.
        editor.press("C-u C-x v h");
        assert_eq!(editor.shown()[..3], ["  1", "  2", "~ x1"]);
        assert_eq!(editor.shown().last().unwrap(), "  10");
        editor.press("C-u C-x v h");
        assert_eq!(editor.shown().len(), 11);
        editor.press("C-x v h C-u C-x v h");
        assert_eq!(editor.shown().len(), 11 + 4, "all when one was not");
    }

    #[test]
    fn where_nothing_was_there_is_nothing_to_show() {
        let repository = Repository::new("c-none", &[("a", TEN)]);
        let editor = on(&repository, "a");
        for key in ["n", "p", "h", "k", "s"] {
            editor.press(&format!("C-x v {key}"));
            assert_eq!(editor.echo(), "Nothing has changed since HEAD", "{key}");
        }
        editor.press("n e w <ret> C-x v p h");
        assert_eq!(said(&editor), "Change 1 of 1, +1 -0: nothing was here");
        editor.press("C-n C-x v h");
        assert_eq!(said(&editor), "No change here");
        editor.press("C-x v k");
        assert_eq!(said(&editor), "No change here");
    }

    #[test]
    fn a_long_text_that_is_gone_leaves_room_for_what_is_there() {
        let long: String = (1..=100).map(|line| format!("{line}\n")).collect();
        let repository = Repository::new("c-long", &[("a", &long)]);
        repository.write("a", "1\n100\n");
        let editor = on(&repository, "a");
        editor.press("C-x v n h");
        let shown = editor.shown();
        assert_eq!(shown.len(), 23);
        assert_eq!(shown[1..3], ["  2", "  3"]);
        assert_eq!(shown[21], "  ... 78 more: M-x git-compare-file shows them");
        assert_eq!(shown[22], "- 100");
        editor.press("C-x v k");
        assert_eq!(editor.text("a"), long);
    }

    // -----------------------------------------------------------------------
    // Putting it back
    // -----------------------------------------------------------------------

    #[test]
    fn a_change_is_put_back_in_the_buffer_alone() {
        let repository = Repository::new("c-back", &[("a", TEN)]);
        repository.write("a", EDITED);
        let editor = on(&repository, "a");
        editor.press("C-x v n n C-x v k");
        assert_eq!(editor.text("a"), EDITED.replace("five\n5+", "5"));
        assert_eq!(said(&editor), "Change taken out; not saved yet");
        assert_eq!(repository.read("a"), EDITED);
        assert_eq!(signs(&editor), ["~ two", "- 9"]);
        editor.press("n C-x v k p C-x v k");
        assert_eq!(editor.text("a"), TEN);
        editor.press("C-/");
        assert_eq!(signs(&editor), ["~ two"]);
        editor.run("(read-only-mode 1)");
        editor.press("C-x v k");
        assert_eq!(editor.echo(), "a is read-only");
    }

    #[test]
    fn with_a_region_only_its_lines_are_put_back() {
        let repository = Repository::new("c-lines", &[("a", TEN)]);
        repository.write("a", "1\ntwo\nthree\nfour\n5\n6\nseven\n8\n9\n10\n");
        let editor = on(&repository, "a");
        editor.go("three");
        editor.press("C-<space> C-e C-x v k");
        assert_eq!(said(&editor), "Lines taken out; not saved yet");
        assert_eq!(signs(&editor), ["~ two", "~ four", "~ seven"]);
        editor.go("four");
        editor.run("(set-mark (point)) (goto-line 8)");
        editor.press("C-x v k");
        assert_eq!(said(&editor), "2 changes taken out; not saved yet");
        assert_eq!(signs(&editor), ["~ two"]);
    }

    // -----------------------------------------------------------------------
    // Staging it
    // -----------------------------------------------------------------------

    #[test]
    fn a_change_is_staged_by_itself() {
        let repository = Repository::new("c-stage", &[("a", TEN)]);
        repository.write("a", EDITED);
        let editor = on(&repository, "a");
        editor.press("C-x v n n C-x v s");
        assert_eq!(said(&editor), "Change staged");
        assert_eq!(repository.staged("a"), TEN.replace("5", "five\n5+"));
        // It is not committed yet: the sign stays.
        assert_eq!(signs(&editor), ["~ two", "~ five", "~ 5+", "- 9"]);
        editor.press("C-x v s");
        assert_eq!(said(&editor), "This is staged already");
        editor.press("n C-x v s");
        assert_eq!(
            repository.staged("a"),
            TEN.replace("5", "five\n5+").replace("10\n", "")
        );
        assert_eq!(repository.status(), ["MM a"]);
    }

    #[test]
    fn with_a_region_only_its_lines_are_staged() {
        let repository = Repository::new("c-part", &[("a", TEN)]);
        repository.write("a", "1\ntwo\nthree\nfour\n5\n6\nseven\n8\n9\n10\n");
        let editor = on(&repository, "a");
        editor.go("three");
        editor.press("C-<space> C-e C-x v s");
        assert_eq!(said(&editor), "Lines staged");
        assert_eq!(repository.staged("a"), TEN.replace("3", "three"));
        editor.go("four");
        editor.run("(set-mark (point)) (goto-line 8)");
        editor.press("C-x v s");
        assert_eq!(said(&editor), "2 changes staged");
        assert_eq!(
            repository.staged("a"),
            repository.read("a").replace("two", "2")
        );
    }

    #[test]
    fn a_file_is_saved_first_and_the_lines_are_those_chosen_after_it() {
        let repository = Repository::new("c-save", &[("a", TEN)]);
        let editor = on(&repository, "a");
        editor.run(
            r#"(defun my-tidy ()
                 (save-excursion (goto-char (point-min)) (insert "tidy\n")))
               (add-hook nil "before-save-hook" 'my-tidy)
               (goto-line 3)"#,
        );
        editor.press("x C-n C-a y C-x v s");
        assert_eq!(editor.question(), "Save a first? (y or n)");
        editor.press("n");
        assert_eq!(repository.read("a"), TEN);
        assert_eq!(repository.staged("a"), TEN);
        assert_eq!(editor.echo(), "Nothing was staged: git reads the file");
        editor.press("C-a C-<space> C-e C-x v s y");
        assert_eq!(
            repository.read("a"),
            format!("tidy\n{}", TEN.replace("3\n4", "x3\ny4"))
        );
        assert_eq!(said(&editor), "Lines staged");
        assert_eq!(repository.staged("a"), TEN.replace("4", "y4"));
    }

    #[test]
    fn a_file_git_does_not_track_is_staged_whole() {
        let repository = Repository::new("c-new", &[("a", TEN)]);
        repository.write("new", "1\n");
        let editor = on(&repository, "new");
        assert_eq!(editor.shown(), ["  1"]);
        editor.press("C-x v n");
        assert_eq!(editor.echo(), "Git does not track this file");
        editor.press("C-x v s");
        assert_eq!(
            editor.question(),
            "Git does not track this file: stage all of it? (y or n)"
        );
        editor.press("y");
        assert_eq!(editor.echo(), "new staged");
        assert_eq!(repository.status(), ["A  new"]);
        // The last commit does not have it: it is compared with what is staged.
        editor.press("x");
        assert_eq!(signs(&editor), ["~ x1"]);
    }

    #[test]
    fn a_file_in_conflict_has_signs_and_is_not_staged_in_part() {
        let repository = Repository::new("c-conflict", &[("a", TEN)]);
        repository.git(&["checkout", "-q", "-b", "other"]);
        repository.commit("Theirs", &[("a", &TEN.replace("5", "five"))]);
        repository.git(&["checkout", "-q", "main"]);
        repository.commit("Ours", &[("a", &TEN.replace("5", "cinque"))]);
        repository.try_git(&["merge", "other"]);
        let editor = on(&repository, "a");
        assert_eq!(
            signs(&editor),
            ["+ <<<<<<< HEAD", "+ =======", "+ five", "+ >>>>>>> other"]
        );
        editor.press("C-x v n C-x v s");
        assert_eq!(
            said(&editor),
            "This file is in conflict: C-x v S stages it whole"
        );
        assert_eq!(repository.status(), ["UU a"]);
    }

    #[test]
    fn a_file_with_no_change_to_stage_by_itself_says_why() {
        let repository = Repository::new("c-whole", &[("a", TEN), ("d/x", "1\n")]);
        std::os::unix::fs::symlink("a", repository.path("link")).expect("a link");
        repository.commit("A link", &[]);
        // A link that is a file now: git gives two differences for it.
        std::fs::remove_file(repository.path("link")).expect("the link goes");
        repository.write("link", "text\n");
        let editor = on(&repository, "link");
        editor.press("C-x v s");
        assert_eq!(
            said(&editor),
            "It was a link, or is one now: C-x v S stages it whole"
        );
        assert_eq!(repository.status(), [" T link"]);
        // One taken out of the index, and still here.
        repository.git(&["rm", "-q", "--cached", "a"]);
        repository.write("a", EDITED);
        visit(&editor, &repository, "a");
        editor.press("C-x v n C-x v s");
        assert_eq!(
            said(&editor),
            "The next commit leaves this file out: C-x v S stages it whole"
        );
        assert_eq!(repository.status(), ["D  a", " T link", "?? a"]);
        // A file where a directory was.
        std::fs::remove_dir_all(repository.path("d")).expect("the directory goes");
        repository.write("d", "1\n");
        visit(&editor, &repository, "d");
        editor.press("C-x v n");
        assert_eq!(editor.echo(), "Git does not track this file");
    }

    #[test]
    fn a_file_the_last_commit_has_not_says_what_it_is() {
        let repository = Repository::new("c-other", &[("a", TEN)]);
        repository.write("new", "1\n");
        repository.git(&["add", "new"]);
        let editor = on(&repository, "new");
        editor.press("C-x v n");
        assert_eq!(editor.echo(), "Nothing has changed since it was staged");
        // Deleted here, changed by them: git leaves theirs, in conflict.
        repository.commit("New", &[]);
        repository.git(&["checkout", "-q", "-b", "other"]);
        repository.commit("Theirs", &[("a", &TEN.replace("5", "five"))]);
        repository.git(&["checkout", "-q", "main"]);
        repository.git(&["rm", "-q", "a"]);
        repository.commit("Ours", &[]);
        repository.try_git(&["merge", "other"]);
        visit(&editor, &repository, "a");
        editor.press("C-x v s");
        assert_eq!(
            editor.echo(),
            "This file is in conflict: C-x v S stages it whole"
        );
        assert_eq!(repository.status(), ["DU a"]);
    }

    // -----------------------------------------------------------------------
    // What it is compared with
    // -----------------------------------------------------------------------

    #[test]
    fn a_commit_takes_the_signs_away_wherever_it_is_made() {
        let repository = Repository::new("c-commit", &[("a", TEN), ("b", TEN)]);
        repository.write("a", EDITED);
        repository.write("b", EDITED);
        let editor = on(&repository, "a");
        visit(&editor, &repository, "b");
        editor.run(r#"(git--do (git-root) '("commit" "-q" "-m" "One" "--" "a" "b"))"#);
        assert_eq!(signs(&editor), [""; 0]);
        // One no window shows is asked about as it is shown.
        editor.run("(switch-to-buffer \"a\")");
        assert_eq!(signs(&editor), [""; 0]);
        editor.press("x");
        repository.git(&["reset", "-q", "HEAD~1"]);
        assert_eq!(signs(&editor), ["~ x1"]);
        editor.run("(run-hook-with-args \"after-focus-change-functions\" t)");
        assert_eq!(signs(&editor), ["~ x1", "~ two", "~ five", "~ 5+", "- 9"]);
        // A text left as it is keeps what is shown of it.
        editor.press("C-x v h");
        assert_eq!(editor.shown()[0], "  1");
        editor.run("(run-hook-with-args \"after-focus-change-functions\" t)");
        assert_eq!(editor.shown()[0], "  1");
    }

    #[test]
    fn the_files_of_a_repository_can_be_compared_with_another_commit() {
        let repository = Repository::new("c-since", &[("a", TEN)]);
        repository.git(&["checkout", "-q", "-b", "topic"]);
        repository.commit("Two", &[("a", &TEN.replace("2", "two"))]);
        repository.commit(
            "Five",
            &[("a", &TEN.replace("2", "two").replace("5", "five"))],
        );
        repository.git(&["checkout", "-q", "main"]);
        repository.commit("Elsewhere", &[("a", &TEN.replace("9", "nine"))]);
        repository.git(&["checkout", "-q", "topic"]);
        let editor = on(&repository, "a");
        assert_eq!(signs(&editor), [""; 0]);
        editor.run("(git-changes-set-since \"HEAD~1\")");
        assert_eq!(
            editor.echo(),
            "What has changed since HEAD~1 has a sign now"
        );
        assert_eq!(signs(&editor), ["~ five"]);
        // Where the branch left main, and not what main has now.
        editor.run("(git-changes-set-since \"main...\")");
        assert_eq!(signs(&editor), ["~ two", "~ five"]);
        editor.run("(git-changes-set-since \"nowhere\")");
        assert_eq!(editor.echo(), "nowhere names no commit here");
        assert_eq!(signs(&editor), ["~ two", "~ five"]);
        editor.run("(git-changes-set-since)");
        assert_eq!(
            editor.question(),
            "Mark what has changed since (default HEAD):"
        );
        editor.press("<ret>");
        assert_eq!(signs(&editor), [""; 0]);
    }

    #[test]
    fn the_files_can_be_compared_with_what_is_staged() {
        let repository = Repository::new("c-index", &[("a", TEN)]);
        repository.write("a", EDITED);
        let editor = editor();
        editor.run("(setq git-changes-since \"\")");
        visit(&editor, &repository, "a");
        editor.press("C-x v n C-x v s");
        assert_eq!(signs(&editor), ["~ five", "~ 5+", "- 9"]);
        repository.git(&["add", "a"]);
        editor.run("(git-changes--outdated)");
        editor.press("C-x v n");
        assert_eq!(editor.echo(), "Nothing has changed since it was staged");
        // For one repository, whatever the others have.
        editor.run("(git-changes-set-since \"HEAD\")");
        assert_eq!(signs(&editor), ["~ two", "~ five", "~ 5+", "- 9"]);
        editor.run("(git-changes-set-since \"\")");
        assert_eq!(
            editor.echo(),
            "What has changed since it was staged has a sign now"
        );
        assert_eq!(signs(&editor), [""; 0]);
    }

    // -----------------------------------------------------------------------
    // Which buffers, and other modes in them
    // -----------------------------------------------------------------------

    #[test]
    fn a_buffer_git_has_no_text_for_says_why() {
        let repository = Repository::new("c-which", &[("a", TEN)]);
        std::os::unix::fs::symlink("a", repository.path("link")).expect("a link");
        repository.write_bytes("binary", b"a\0b");
        repository.commit("Others", &[]);
        let editor = editor();
        let on_in = |name: &str| {
            visit(&editor, &repository, name);
            editor.press("C-x v n");
            let on = editor.printed("(minor-mode-p 'git-changes-mode)") == "t";
            (on, editor.echo())
        };
        let none = "Git has no text to compare this one with".to_string();
        assert_eq!(on_in("link"), (false, none.clone()));
        assert_eq!(on_in(".git/config"), (false, none));
        assert_eq!(on_in("binary"), (true, "binary is not a text".to_string()));
        assert_eq!(
            on_in("later"),
            (true, "Git does not track this file".to_string())
        );
        editor.run("(switch-to-buffer \"*scratch*\")");
        editor.press("C-x v n");
        assert_eq!(editor.echo(), "This buffer visits no file");
    }

    #[test]
    fn a_file_written_under_another_name_is_another_file() {
        let repository = Repository::new("c-name", &[("a", TEN), ("b", "1\n")]);
        let editor = on(&repository, "a");
        editor.run(&format!("(write-file \"{}\")", repository.lisp("c")));
        editor.press("C-x v n");
        assert_eq!(editor.echo(), "Git does not track this file");
        let away = std::env::temp_dir().join(format!("rsedit-c-away-{}", std::process::id()));
        editor.run(&format!("(write-file \"{}\")", away.display()));
        assert_eq!(editor.shown()[0], "1", "the column has gone");
        let _ = std::fs::remove_file(&away);
        editor.run(&format!("(write-file \"{}\")", repository.lisp("d")));
        assert_eq!(editor.shown()[0], "  1");
        repository.git(&["add", "d"]);
        editor.run("(git-changes--outdated)");
        editor.press("x");
        assert_eq!(signs(&editor), ["~ x1"]);
    }

    #[test]
    fn the_mode_goes_and_comes_back_with_its_column() {
        let repository = Repository::new("c-mode", &[("a", TEN), ("b", TEN)]);
        repository.write("a", EDITED);
        repository.write("b", EDITED);
        let editor = on(&repository, "a");
        editor.press("C-x v n h");
        editor.run("(git-changes-mode -1)");
        assert_eq!(editor.shown()[..2], ["1", "two"]);
        editor.press("C-x v n");
        assert_eq!(
            editor.echo(),
            "git-changes-mode is off here: M-x git-changes-mode turns it on"
        );
        editor.run("(git-changes-mode 1)");
        assert_eq!(editor.shown()[..3], ["  1", "~ two", "  3"]);
        // A major mode takes minor modes away: this one comes back.
        editor.run("(make-mode 'my-mode) (set-major-mode 'my-mode)");
        assert_eq!(signs(&editor).len(), 4);
        editor.run("(global-git-changes-mode -1)");
        assert_eq!(editor.shown()[..2], ["1", "two"]);
        visit(&editor, &repository, "b");
        assert_eq!(editor.shown()[..2], ["1", "two"]);
        // By hand it is on in one buffer, until its major mode is another.
        editor.run("(git-changes-mode 1)");
        assert_eq!(signs(&editor).len(), 4);
        editor.run("(set-major-mode 'my-mode)");
        assert_eq!(editor.shown()[..2], ["1", "two"]);
        editor.run("(global-git-changes-mode 1)");
        assert_eq!(signs(&editor).len(), 4);
    }

    #[test]
    fn a_file_read_again_has_its_signs() {
        let repository = Repository::new("c-revert", &[("a", TEN)]);
        repository.write("a", EDITED);
        let editor = on(&repository, "a");
        editor.press("C-x v n h");
        repository.write("a", &EDITED.replace("8", "eight"));
        editor.run("(revert-buffer)");
        assert_eq!(
            signs(&editor),
            ["~ two", "~ five", "~ 5+", "~ eight", "- 9"]
        );
        assert_eq!(editor.shown()[1], "  2");
    }

    #[test]
    fn a_comparison_side_by_side_has_the_margin_meanwhile() {
        let repository = Repository::new("c-beside", &[("a", TEN)]);
        repository.write("a", EDITED);
        let editor = on(&repository, "a");
        editor.press("C-x v n h");
        editor.run("(git-compare-file)");
        assert_eq!(editor.printed("(minor-mode-p 'compare-mode)"), "t");
        assert_eq!(
            editor.printed("(seq-count (lambda (text) t) (virtual-text-at 2))"),
            "0"
        );
        editor.go("8");
        editor.press("x");
        // Its commands go on.
        editor.press("C-n C-x v p");
        assert_eq!(said(&editor), "Change 3 of 4, +1 -1");
        editor.press("C-c = q");
        assert_eq!(signs(&editor), ["~ two", "~ five", "~ 5+", "~ x8", "- 9"]);
        assert_eq!(editor.shown()[1], "  2");
    }

    #[test]
    fn a_module_loaded_later_has_the_files_already_open() {
        let repository = Repository::new("c-late", &[("a", TEN)]);
        repository.write("a", EDITED);
        let editor = Editor::new();
        visit(&editor, &repository, "a");
        editor.load(&["compare", "git-diff", "git-changes"]);
        assert_eq!(signs(&editor), ["~ two", "~ five", "~ 5+", "- 9"]);
        let off = Editor::new();
        visit(&off, &repository, "a");
        off.run("(setq global-git-changes-mode nil)");
        off.load(&["compare", "git-diff", "git-changes"]);
        assert_eq!(off.shown()[..2], ["1", "two"]);
    }
}
