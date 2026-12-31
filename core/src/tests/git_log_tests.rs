//! `git-log.lisp`: the history of a repository, of a file and of some of its
//! lines, and what is done with a commit found there.
//!
//! Design: `doc/architettura-editor.typ, <mod-git-log>`.
#[cfg(test)]
mod tests {
    use crate::tests::git_support::{Editor, Repository};

    /// An editor that shows the status of REPOSITORY, with the module.
    fn on(repository: &Repository) -> Editor {
        let editor = Editor::new();
        editor.load(&["compare", "git-diff", "git-commit", "git-branch", "git-log"]);
        editor.run(&format!(
            r#"(with-directory "{}" 'git-status)"#,
            repository.lisp("")
        ));
        editor
    }

    /// A repository whose branch main has merged topic: `First', then `Main'
    /// on the one and `Topic' on the other.
    fn merged(name: &str) -> Repository {
        let repository = Repository::new(name, &[("a", "1\n2\n3\n")]);
        repository.git(&["switch", "-q", "-c", "topic"]);
        repository.commit("Topic", &[("t", "1\n")]);
        repository.git(&["switch", "-q", "main"]);
        repository.commit("Main", &[("a", "1\ntwo\n3\n")]);
        repository.git(&["merge", "-q", "--no-edit", "topic"]);
        repository
    }

    /// What the log has after the hash, the date and the author, all of them
    /// Ada here: the lines between the branches, and the subjects.
    fn rows(editor: &Editor) -> Vec<String> {
        let lines = editor.lines();
        let rows = lines.iter().skip(2);
        rows.map(|line| line.get(24..).unwrap_or(line).to_string())
            .collect()
    }

    impl Repository {
        /// The subjects of the commits of the branch it is on.
        fn subjects(&self) -> Vec<String> {
            let said = self.git(&["log", "--topo-order", "--format=%s"]);
            said.lines().map(str::to_string).collect()
        }
    }

    // -----------------------------------------------------------------------
    // What is listed
    // -----------------------------------------------------------------------

    #[test]
    fn a_log_lists_the_commits_and_how_the_branches_meet() {
        let repository = merged("l-list");
        repository.git(&["tag", "v1", "HEAD~1"]);
        let editor = on(&repository);
        editor.press("l l");
        assert_eq!(
            editor.ctx.get_current_buffer_name(),
            repository.buffer("git-log")
        );
        assert_eq!(editor.lines()[0], "Commits of main");
        assert_eq!(
            editor.line(),
            format!(
                "{} 2026-01-02 Ada  *   (HEAD -> main) Merge branch 'topic'",
                repository.hash("HEAD")
            )
        );
        assert_eq!(
            rows(&editor),
            [
                "*   (HEAD -> main) Merge branch 'topic'",
                "|\\",
                "| * (topic) Topic",
                "* | (tag: v1) Main",
                "|/",
                "* First"
            ]
        );
        // The names are in colours of their own.
        assert_eq!(
            editor.printed("(mapcar 'overlay-face (overlays-at (+ (line-beginning-position) 30)))"),
            "(git-branch)"
        );
        // A line between the branches is no stop.
        editor.press("n");
        assert!(editor.line().ends_with("| * (topic) Topic"));
        editor.press("<ret>");
        assert_eq!(
            editor.ctx.get_current_buffer_name(),
            repository.buffer("git-show")
        );
        assert!(editor.lines().contains(&"    Topic".to_string()));
    }
    #[test]
    fn every_branch_is_listed_or_any_other() {
        let repository = merged("l-all");
        repository.git(&["switch", "-q", "-c", "side", "HEAD~1"]);
        repository.commit("Side", &[("s", "1\n")]);
        repository.git(&["switch", "-q", "main"]);
        let editor = on(&repository);
        editor.press("l l");
        assert!(!editor.lines().iter().any(|line| line.contains("Side")));
        editor.press("l a");
        assert_eq!(editor.lines()[0], "Commits of every branch");
        assert!(
            editor
                .lines()
                .iter()
                .any(|line| line.contains("(side) Side"))
        );
        let first = editor.line()[..7].to_string();
        editor.press("l o");
        assert_eq!(editor.question(), format!("Commits of (default {first}):"));
        editor.answer("side..main");
        assert_eq!(editor.lines()[0], "Commits of side..main");
        assert_eq!(
            rows(&editor),
            ["* (HEAD -> main) Merge branch 'topic'", "* (topic) Topic"]
        );
        editor.run("(git-log-revision \"nowhere\")");
        assert_eq!(editor.echo(), "git log: bad revision 'nowhere'");
        assert_eq!(editor.lines()[2], "Git could not say which: $ shows why");
    }

    #[test]
    fn a_log_is_read_again_when_a_branch_has_moved_and_not_otherwise() {
        let repository = merged("l-again");
        let editor = on(&repository);
        editor.press("l l n");
        let count = || {
            editor
                .printed("git--count")
                .parse::<f64>()
                .expect("a number")
        };
        let before = count();
        editor.run("(git--outdated)");
        // Only whether they have, in the one window there is.
        assert_eq!(count(), before + 1.0);
        repository.commit("More", &[("a", "1\n")]);
        editor.run("(git--outdated)");
        assert_eq!(rows(&editor)[0], "* (HEAD -> main) More");
        // Point is on the same commit.
        assert!(editor.line().ends_with("| * (topic) Topic"));
        // Another branch on the same commit has moved nothing but its name.
        repository.git(&["switch", "-q", "-c", "other"]);
        editor.run("(git--outdated)");
        assert_eq!(editor.lines()[0], "Commits of other");
        assert_eq!(rows(&editor)[0], "* (HEAD -> other, main) More");
    }

    #[test]
    fn only_some_of_the_commits_are_left() {
        let repository = Repository::new("l-only", &[("a", "1\n")]);
        repository.commit("Fix (one)", &[("dir/b", "here\n")]);
        repository.git(&[
            "-c",
            "user.name=Grace Hopper",
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "Nothing",
        ]);
        let editor = on(&repository);
        editor.press("l l /");
        assert_eq!(editor.question(), "Only the commits with:");
        // A text is no regular expression, and its capitals do not count.
        editor.answer("fix (");
        assert_eq!(editor.lines()[0], "Commits of main, only about \"fix (\"");
        assert_eq!(rows(&editor), ["Fix (one)"]);
        // What was asked is there to be changed, and nothing shows all.
        editor.press("/ C-a C-k <ret>");
        assert_eq!(editor.lines()[0], "Commits of main");
        assert_eq!(editor.lines().len(), 5);
        editor.press("/");
        assert_eq!(
            editor.printed("(car (minibuffer-candidates \"--no-merges --auth\"))"),
            "(\"--no-merges --author=\" . \"of who has this in the name or in the address\")"
        );
        assert_eq!(
            editor.printed("(mapcar 'car (minibuffer-candidates \"--author=gr\"))"),
            "(\"--author=\\\"Grace Hopper\\\"\")"
        );
        editor.answer("--author=\"Grace Hopper\"");
        assert!(
            editor
                .line()
                .ends_with("Grace Hopper  (HEAD -> main) Nothing")
        );
        editor.press("/ C-a C-k");
        editor.answer("-S here");
        assert_eq!(rows(&editor), ["Fix (one)"]);
        editor.press("/ C-a C-k");
        editor.answer("-- dir");
        assert_eq!(rows(&editor), ["Fix (one)"]);
        editor.press("/ C-a C-k");
        editor.answer("no such thing");
        assert_eq!(editor.lines()[2..], ["There are none"]);
        editor.press("/ C-a C-k");
        editor.answer("--nonsense");
        assert_eq!(editor.echo(), "git log: unrecognized argument: --nonsense");
        editor.press("/");
        assert_eq!(editor.text("*Minibuffer*"), "--nonsense");
    }

    #[test]
    fn as_many_commits_are_shown_as_are_asked_for() {
        let repository = Repository::new("l-more", &[("a", "1\n")]);
        for subject in ["2", "3", "4", "5"] {
            repository.commit(subject, &[]);
        }
        let editor = on(&repository);
        editor.run("(setq git-log-commits 2)");
        editor.press("l l");
        assert_eq!(
            rows(&editor),
            ["* (HEAD -> main) 5", "* 4", "+ shows more of them"]
        );
        editor.press("n +");
        assert_eq!(
            rows(&editor),
            [
                "* (HEAD -> main) 5",
                "* 4",
                "* 3",
                "* 2",
                "+ shows more of them"
            ]
        );
        assert!(editor.line().ends_with("* 4"));
        editor.press("n n n");
        assert_eq!(editor.line(), "+ shows more of them");
        editor.press("<ret>");
        assert_eq!(rows(&editor).len(), 5);
        assert_eq!(rows(&editor)[4], "* First");
        editor.press("+");
        assert_eq!(editor.echo(), "There are no more");
        editor.press("q +");
        assert_eq!(editor.echo(), "4 unchanged lines around each change");
        editor.run("(git-log-more)");
        assert_eq!(editor.echo(), "This is not a log");
    }

    #[test]
    fn a_branch_with_no_commit_has_none_to_list() {
        let repository = merged("l-none");
        repository.git(&["switch", "-q", "--orphan", "empty"]);
        let editor = on(&repository);
        for (keys, title) in [("l l", "Commits of empty"), ("l r", "Where HEAD has been")] {
            editor.press(keys);
            assert_eq!(editor.lines(), [title, "", "There are none"]);
        }
        editor.press("l a");
        assert_eq!(rows(&editor)[0], "*   (main) Merge branch 'topic'");
        repository.git(&["switch", "-q", "--detach", "main"]);
        editor.press("l l");
        assert_eq!(editor.lines()[0], "Commits of HEAD, on no branch");
        assert_eq!(rows(&editor)[0], "*   (HEAD, main) Merge branch 'topic'");
    }

    #[test]
    fn what_is_typed_right_after_goes_to_the_log() {
        let repository = Repository::new("l-ahead", &[("a", "1\n")]);
        repository.write("a", "2\n");
        let editor = on(&repository);
        editor.go("modified   a");
        editor.press_quickly("l l k");
        assert_eq!(repository.read("a"), "2\n");
        assert_eq!(editor.lines()[0], "Commits of main");
        assert_eq!(rows(&editor), ["* (HEAD -> main) First"]);
    }

    // -----------------------------------------------------------------------
    // A file
    // -----------------------------------------------------------------------

    #[test]
    fn the_history_of_a_file_is_that_of_the_names_it_had() {
        let repository = Repository::new("l-file", &[("a", "1\n2\n3\n4\n5\n"), ("z", "1\n")]);
        repository.commit("Second", &[("a", "1\n2\n3\n4\nfive\n")]);
        repository.commit("Another", &[("z", "2\n")]);
        repository.git(&["mv", "a", "perché b"]);
        repository.commit("Renamed", &[]);
        repository.commit("Longer", &[("perché b", "0\n1\n2\n3\n4\nfive\n")]);
        let editor = on(&repository);
        editor.run(&format!("(find-file \"{}\")", repository.lisp("perché b")));
        editor.run("(goto-line 6) (git-log-file)");
        assert_eq!(editor.lines()[0], "Commits that changed perché b");
        assert_eq!(
            rows(&editor),
            ["(HEAD -> main) Longer", "Renamed", "Second", "First"]
        );
        // As it was in one, at the line one is at in the file.
        editor.press("n n v");
        let second = repository.hash("HEAD~3");
        assert_eq!(
            editor.ctx.get_current_buffer_name(),
            format!("a ({second})")
        );
        assert_eq!(editor.line(), "five");
        editor.press("q");
        assert_eq!(
            editor.ctx.get_current_buffer_name(),
            repository.buffer("git-log")
        );
        // Return shows the commit, at what it says of the file.
        editor.press("p <ret>");
        assert_eq!(
            editor.line(),
            "diff --git a/a b/perché b",
            "{:#?}",
            editor.lines()
        );
        editor.press("q n");
        // Beside what it is now.
        editor.press("n e");
        assert_eq!(editor.ctx.get_current_buffer_name(), "perché b");
        assert!(editor.echo().starts_with("2 differences: "));
        editor.run("(compare-quit)");
        // Or only what is different, in it alone.
        repository.write("z", "3\n");
        editor.run(&format!(
            "(switch-to-buffer \"{}\")",
            repository.buffer("git-log")
        ));
        editor.press("d d");
        assert_eq!(
            editor.lines()[0],
            format!("Changes since {} in perché b, a", repository.hash("HEAD~4"))
        );
        assert!(
            !editor
                .lines()
                .iter()
                .any(|line| line.starts_with("diff --git a/z"))
        );
    }

    #[test]
    fn a_file_taken_away_has_a_history_and_no_text_there() {
        let repository = Repository::new("l-gone", &[("a", "1\n"), ("b", "1\n")]);
        repository.git(&["rm", "-q", "a"]);
        let editor = on(&repository);
        editor.go("deleted    a");
        editor.press("l f");
        assert_eq!(rows(&editor), ["(HEAD -> main) First"]);
        repository.commit("Away", &[]);
        editor.run("(git--outdated)");
        assert_eq!(rows(&editor), ["(HEAD -> main) Away", "First"]);
        editor.go(&repository.hash("HEAD"));
        editor.press("v");
        assert_eq!(editor.echo(), "a was taken away by this commit");
        editor.press("n e");
        assert!(editor.echo().ends_with("/a is not there any more"));
        editor.press("v");
        assert_eq!(editor.lines(), ["1"]);
        editor.press("q l l v");
        assert_eq!(
            editor.echo(),
            "This is not the history of a file: C-x v l there makes it"
        );
    }

    #[test]
    fn the_history_of_some_lines_is_that_of_those_the_region_is_over() {
        let repository = Repository::new("l-lines", &[("a", "1\n2\n3\n4\n5\n")]);
        repository.commit("Two", &[("a", "1\ntwo\n3\n4\n5\n")]);
        repository.commit("Five", &[("a", "1\ntwo\n3\n4\nfive\n")]);
        let editor = on(&repository);
        editor.run(&format!("(find-file \"{}\")", repository.lisp("a")));
        // Not saved, and all the lines are further down.
        editor.press("n e w <ret> n e w <ret>");
        editor.run("(goto-line 4) (set-mark (point)) (goto-line 6)");
        editor.run("(git-log-file)");
        assert_eq!(editor.lines()[0], "Commits that changed lines 2 to 3 of a");
        assert_eq!(rows(&editor), ["Two", "First"]);
        editor.press("q");
        editor.run("(goto-line 7) (set-mark (point)) (goto-line 8) (git-log-file)");
        assert_eq!(editor.lines()[0], "Commits that changed line 5 of a");
        assert_eq!(rows(&editor), ["(HEAD -> main) Five", "First"]);
    }

    #[test]
    fn the_history_of_some_lines_goes_on_under_the_names_the_file_had() {
        let text = "1\n2\n3\n4\n5\n6\n7\n8\n";
        let repository = Repository::new("l-names", &[("perché a", text), ("z", "1\n")]);
        repository.commit("Two", &[("perché a", &text.replace('2', "two"))]);
        repository.git(&["mv", "perché a", "b"]);
        repository.commit("Renamed", &[]);
        repository.commit(
            "Three",
            &[("b", &text.replace('2', "two").replace('3', "three"))],
        );
        let editor = on(&repository);
        editor.run(&format!("(find-file \"{}\")", repository.lisp("b")));
        editor.run("(goto-line 2) (set-mark (point)) (goto-line 3) (git-log-file)");
        assert_eq!(rows(&editor), ["Two", "First"]);
        editor.press("v");
        assert_eq!(
            editor.ctx.get_current_buffer_name(),
            format!("perché a ({})", repository.hash("HEAD~2"))
        );
        assert_eq!(editor.lines()[1], "two");
    }

    // -----------------------------------------------------------------------
    // What is done with a commit
    // -----------------------------------------------------------------------

    #[test]
    fn a_commit_of_another_branch_is_made_again_here() {
        let repository = Repository::new("l-pick", &[("a", "1\n")]);
        repository.git(&["switch", "-q", "-c", "topic"]);
        repository.commit("One", &[("b", "1\n")]);
        repository.commit("Two", &[("b", "2\n")]);
        repository.commit("Three", &[("c", "1\n")]);
        repository.git(&["switch", "-q", "main"]);
        let editor = on(&repository);
        editor.run("(git-log-revision \"topic\")");
        editor.press("A");
        assert_eq!(
            editor.question(),
            format!(
                "Bring {} \"Three\" to main? (y or n)",
                repository.hash("topic")
            )
        );
        editor.press("y");
        assert_eq!(editor.echo(), "Brought to main: Three");
        assert_eq!(repository.subjects(), ["Three", "First"]);
        // More than one goes in the order they were made.
        editor.run("(goto-line 4) (set-mark (point)) (goto-line 6)");
        editor.press("A");
        assert_eq!(editor.question(), "Bring these 2 commits to main? (y or n)");
        editor.press("y");
        assert_eq!(editor.echo(), "2 commits brought to main");
        assert_eq!(repository.subjects(), ["Two", "One", "Three", "First"]);
        // What is here already in another form changes nothing.
        editor.run("(goto-line 3)");
        editor.press("A y");
        assert_eq!(
            editor.echo(),
            "main has what this commit changed already: r s leaves it out, r a gives up"
        );
        editor.press("r s y");
        assert_eq!(editor.echo(), "The cherry-pick is done");
        editor.run("(git-cherry-pick \"HEAD\")");
        assert_eq!(
            editor.echo(),
            format!("main has {} \"Two\" already", repository.hash("HEAD"))
        );
        editor.run("(git-cherry-pick \"nowhere\")");
        assert_eq!(editor.echo(), "git log: bad revision 'nowhere'");
    }

    #[test]
    fn a_merge_is_made_again_as_what_it_brought_unless_that_is_too() {
        let repository = merged("l-merge");
        repository.git(&["switch", "-q", "-c", "old", "main~1"]);
        let editor = on(&repository);
        editor.run("(git-log-revision \"main\")");
        editor.press("A y");
        assert_eq!(editor.echo(), "Brought to old: Merge branch 'topic'");
        assert_eq!(
            repository.subjects(),
            ["Merge branch 'topic'", "Main", "First"]
        );
        assert_eq!(repository.read("t"), "1\n");
        // Undone, its commit is made again, and the merge has nothing more.
        editor.run("(git-revert \"HEAD\")");
        editor.press("y");
        assert!(!repository.path("t").exists());
        editor.run("(goto-line 3) (set-mark (point)) (goto-line 6)");
        editor.press("A y");
        assert_eq!(editor.echo(), "Brought to old: Topic");
        assert_eq!(repository.read("t"), "1\n");
    }

    #[test]
    fn a_commit_that_does_not_fit_here_is_left_in_conflict() {
        let repository = Repository::new("l-conflict", &[("a", "1\n")]);
        repository.git(&["switch", "-q", "-c", "topic"]);
        repository.commit("Theirs", &[("a", "theirs\n")]);
        repository.git(&["switch", "-q", "main"]);
        repository.commit("Ours", &[("a", "ours\n")]);
        let editor = on(&repository);
        editor.run("(git-log-revision \"topic\")");
        editor.press("A y");
        assert_eq!(
            editor.echo(),
            "a is in conflict: settle it, stage with s, and r c goes on with the cherry-pick"
        );
        // Nothing else begins meanwhile.
        editor.press("V");
        assert_eq!(
            editor.echo(),
            "Settle the cherry-pick first: r a gives it up"
        );
        repository.write("a", "both\n");
        repository.git(&["add", "a"]);
        editor.press("r c");
        assert_eq!(editor.echo(), "The cherry-pick is done");
        assert_eq!(repository.subjects(), ["Theirs", "Ours", "First"]);
    }

    #[test]
    fn a_commit_is_undone_by_another() {
        let repository = Repository::new("l-revert", &[("a", "1\n"), ("b", "1\n")]);
        repository.commit("A", &[("a", "2\n")]);
        repository.commit("B", &[("b", "2\n")]);
        repository.git(&["branch", "topic", "HEAD~1"]);
        let editor = on(&repository);
        editor.press("l l n V");
        assert_eq!(
            editor.question(),
            format!(
                "Undo {} \"A\" on main, with another commit? (y or n)",
                repository.hash("HEAD~1")
            )
        );
        editor.press("y");
        assert_eq!(editor.echo(), "Undone: A");
        assert_eq!(repository.subjects()[0], "Revert \"A\"");
        assert_eq!(
            (repository.read("a"), repository.read("b")),
            ("1\n".into(), "2\n".into())
        );
        editor.press("V y");
        assert_eq!(
            editor.echo(),
            "git revert: nothing to commit, working tree clean"
        );
        editor.run("(goto-line 3) (set-mark (point)) (goto-line 5)");
        editor.press("V");
        assert_eq!(
            editor.question(),
            "Undo these 2 commits on main, with 2 others? (y or n)"
        );
        editor.press("y");
        assert_eq!(editor.echo(), "2 commits undone");
        assert_eq!(
            (repository.read("a"), repository.read("b")),
            ("2\n".into(), "1\n".into())
        );
        repository.git(&["switch", "-q", "topic"]);
        editor.run("(git-revert \"main\")");
        assert_eq!(
            editor.echo(),
            format!(
                "topic has not {} \"Revert \"B\"\": there is nothing to undo",
                repository.hash("main")
            )
        );
    }

    #[test]
    fn a_branch_is_made_to_end_at_another_commit() {
        let repository = Repository::new("l-reset", &[("a", "1\n"), ("b", "1\n")]);
        repository.commit("Two", &[("a", "2\n")]);
        repository.commit("Three", &[("a", "3\n")]);
        let three = repository.hash("HEAD");
        repository.write("b", "mine\n");
        let editor = on(&repository);
        editor.press("l l X");
        assert_eq!(editor.echo(), "main ends there already");
        editor.press("n X");
        assert_eq!(
            editor.question(),
            format!(
                "End main at {} \"Two\"? 1 commit is left out of it. What it changed: \
                 (s Stays, staged, u Stays, not staged, g Goes away, c Cancel)",
                repository.hash("HEAD~1")
            )
        );
        editor.press("c");
        assert_eq!(repository.hash("HEAD"), three);
        editor.press("X s");
        assert_eq!(
            editor.echo(),
            format!(
                "main ends at {} now, and before at {three}: l r lists it",
                repository.hash("HEAD")
            )
        );
        assert_eq!(repository.status(), ["M  a", " M b"]);
        editor.press("n X u");
        assert_eq!(repository.subjects(), ["First"]);
        assert_eq!(repository.status(), [" M a", " M b"]);
        assert_eq!(repository.read("a"), "3\n");
        // What was left out is still in the list of where one was, to go back
        // to: what is not committed is in the way, and git says so.
        editor.press("l r");
        editor.go(&three);
        editor.press("X");
        assert_eq!(
            editor.question(),
            format!("Have main go on to {three} \"Three\", 2 commits after? (y or n)")
        );
        editor.press("y");
        assert!(
            editor.echo().starts_with("git reset: "),
            "{}",
            editor.echo()
        );
        repository.git(&["restore", "a"]);
        editor.press("X y");
        assert_eq!(repository.hash("HEAD"), three);
        assert_eq!(repository.status(), [" M b"]);
        editor.run("(git-reset \"HEAD~2\")");
        editor.press("g");
        assert_eq!(
            (repository.read("a"), repository.read("b")),
            ("1\n".into(), "mine\n".into())
        );
    }

    #[test]
    fn a_log_begins_a_branch_corrects_a_commit_and_is_what_a_question_proposes() {
        let repository = merged("l-from");
        let editor = on(&repository);
        editor.press("l l n");
        let topic = repository.hash("topic");
        for (keys, question) in [
            ("d r", format!("Compare with (default {topic}):")),
            ("m m", format!("Merge into main (default {topic}):")),
            ("r r", format!("Rebase main on top of (default {topic}):")),
        ] {
            editor.press(keys);
            assert_eq!(editor.question(), question);
            editor.press("C-g");
        }
        repository.write("a", "1\n2\n4\n");
        editor.press("n c f y");
        assert_eq!(repository.subjects()[0], "fixup! Main");
        editor.go(&topic);
        editor.press("b c");
        assert_eq!(editor.question(), format!("New branch from {topic}:"));
        editor.answer("new");
        assert_eq!(repository.subjects(), ["Topic", "First"]);
        assert_eq!(editor.lines()[0], "Commits of new");
        // Between two of them, with the region.
        editor.run("(goto-line 3) (set-mark (point)) (goto-line 5)");
        editor.press("d d");
        assert_eq!(
            editor.lines()[0],
            format!("Changes from {} to {topic}", repository.hash("HEAD~1"))
        );
    }

    #[test]
    fn a_hash_is_copied_whole_or_as_a_message_has_it() {
        let repository = Repository::new("l-copy", &[("a", "1\n")]);
        let editor = on(&repository);
        editor.go(&repository.hash("HEAD"));
        editor.press("w");
        let hash = repository.git(&["rev-parse", "HEAD"]);
        assert_eq!(editor.echo(), format!("Copied {}", hash.trim()));
        assert_eq!(
            editor.printed("(current-kill 0)"),
            format!("\"{}\"", hash.trim())
        );
        // At once after it, it takes its place, and is not added to it.
        editor.press("C-u w");
        assert_eq!(
            editor.printed("(list (current-kill 0) (current-kill 1))"),
            format!("(\"{} (First, 2026-01-02)\" nil)", repository.hash("HEAD"))
        );
        editor.press("C-n w");
        assert_eq!(editor.echo(), "No commit on this line");
    }
}
