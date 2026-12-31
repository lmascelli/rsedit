//! `git-diff.lisp`: what is different between a file and any commit, between
//! two commits and in one, what is staged from there, and files as they were.
//!
//! Design: `doc/architettura-editor.typ, <mod-git-diff>`.
#[cfg(test)]
mod tests {
    use crate::tests::git_support::{Editor, Repository};
    use risp::LispExp;

    /// An editor that shows the status of REPOSITORY, with the module and the
    /// keys the shipped configuration gives it.
    fn on(repository: &Repository) -> Editor {
        let editor = Editor::on(repository);
        editor.load(&["compare", "git-diff"]);
        for (keys, command) in [
            ("C-x v =", "git-diff-file"),
            ("C-x v e", "git-compare-file"),
            ("C-x v D", "git-diff-head"),
            ("C-x v ~", "git-show-version"),
        ] {
            editor.run(&format!("(define-key nil \"{keys}\" '{command})"));
        }
        editor.run("(define-key 'diff-view-mode \"e\" 'compare-diff-file)");
        editor
    }

    /// An editor that visits NAME, a file of REPOSITORY, on LINE.
    fn visiting(repository: &Repository, name: &str, line: usize) -> Editor {
        let editor = on(repository);
        editor.run(&format!("(find-file \"{}\")", repository.lisp(name)));
        editor.run(&format!("(goto-line {line})"));
        editor
    }

    fn numbered(count: usize, changed: &[(usize, &str)]) -> String {
        (1..=count)
            .map(|n| {
                changed
                    .iter()
                    .find(|(line, _)| *line == n)
                    .map_or(format!("line {n}\n"), |(_, text)| text.to_string())
            })
            .collect()
    }

    /// The lines of the current buffer without those that have the hashes of
    /// the texts.
    fn shown(editor: &Editor) -> Vec<String> {
        editor
            .lines()
            .into_iter()
            .filter(|line| !line.starts_with("index "))
            .collect()
    }

    fn buffer(editor: &Editor) -> String {
        editor.ctx.get_current_buffer_name()
    }

    fn there(editor: &Editor, name: &str) -> bool {
        editor
            .run(&format!("(member \"{name}\" (all-buffer-names))"))
            .is_truthy()
    }

    /// The buffers the windows of this tab show, in order.
    fn windows(editor: &Editor) -> String {
        editor.printed("(mapcar 'window-buffer (window-list))")
    }

    // -----------------------------------------------------------------------
    // What is different
    // -----------------------------------------------------------------------

    #[test]
    fn a_file_shows_what_it_has_different_from_the_last_commit_near_where_you_are() {
        let repository = Repository::new("d-file", &[("notes", &numbered(40, &[]))]);
        repository.write("notes", &numbered(40, &[(2, "two\n"), (30, "")]));
        repository.git(&["add", "notes"]);
        let editor = visiting(&repository, "notes", 27);
        editor.press("C-x v =");
        assert_eq!(buffer(&editor), repository.buffer("git-diff"));
        assert_eq!(
            shown(&editor),
            [
                "Changes since HEAD in notes",
                "",
                " notes | 3 +--",
                " 1 file changed, 1 insertion(+), 2 deletions(-)",
                "",
                "diff --git a/notes b/notes",
                "--- a/notes",
                "+++ b/notes",
                "@@ -1,5 +1,5 @@",
                " line 1",
                "-line 2",
                "+two",
                " line 3",
                " line 4",
                " line 5",
                "@@ -27,7 +27,6 @@ line 26",
                " line 27",
                " line 28",
                " line 29",
                "-line 30",
                " line 31",
                " line 32",
                " line 33",
            ]
        );
        assert_eq!(editor.line(), "@@ -27,7 +27,6 @@ line 26");
        // The file is still in its window, and Return goes to its line there.
        assert_eq!(
            windows(&editor),
            format!("(\"notes\" \"{}\")", repository.buffer("git-diff"))
        );
        editor.go(" line 32");
        editor.press("<ret>");
        assert_eq!(
            (buffer(&editor).as_str(), editor.line().as_str()),
            ("notes", "line 32")
        );
    }

    #[test]
    fn a_file_not_saved_is_saved_first_when_that_is_wanted() {
        let repository = Repository::new("d-save", &[("a", "1\n")]);
        let editor = visiting(&repository, "a", 1);
        editor.press("x C-x v =");
        assert_eq!(editor.question(), "Save a first? (y or n)");
        editor.press("n");
        assert_eq!(editor.echo(), "No differences in a");
        editor.press("C-x v = y");
        assert_eq!(repository.read("a"), "x1\n");
        assert_eq!(shown(&editor).last().unwrap(), "+x1");
    }

    #[test]
    fn nothing_different_is_said_and_no_window_is_taken_for_it() {
        let repository = Repository::new("d-none", &[("a", "1\n")]);
        repository.write("new", "1\n");
        let editor = visiting(&repository, "a", 1);
        editor.press("C-x v =");
        assert_eq!(editor.echo(), "No differences in a");
        editor.press("C-x v D");
        assert_eq!(editor.echo(), "No differences");
        editor.run(&format!("(find-file \"{}\")", repository.lisp("new")));
        editor.press("C-x v =");
        assert_eq!(
            editor.echo(),
            "new is not tracked: git has nothing to compare it with"
        );
        assert_eq!(windows(&editor), "(\"new\")");
        assert!(!there(&editor, &repository.buffer("git-diff")));
        editor.run("(switch-to-buffer (buffer-create \"mine\"))");
        editor.press("C-x v =");
        assert_eq!(editor.echo(), "This buffer visits no file");
    }

    #[test]
    fn everything_not_staged_everything_staged_and_both_are_three_views() {
        let repository = Repository::new(
            "d-three",
            &[
                ("a", "1\n"),
                ("gone", "gone\n"),
                ("old", "some text to find it by\n"),
                ("picture", ""),
            ],
        );
        repository.write_bytes("picture", b"\x00\x01");
        repository.commit("Picture", &[]);
        repository.write("a", "2\n");
        repository.git(&["mv", "old", "new è"]);
        repository.write("added", "x\n");
        repository.git(&["add", "a", "added"]);
        repository.write("a", "3\n");
        repository.write_bytes("picture", b"\x00\x02\x03");
        repository.remove("gone");
        let editor = on(&repository);
        editor.press("d u");
        assert_eq!(
            shown(&editor),
            [
                "Changes not staged",
                "",
                " a       |   2 +-",
                " gone    |   1 -",
                " picture | Bin 2 -> 3 bytes",
                " 3 files changed, 1 insertion(+), 2 deletions(-)",
                "",
                "diff --git a/a b/a",
                "--- a/a",
                "+++ b/a",
                "@@ -1 +1 @@",
                "-2",
                "+3",
                "diff --git a/gone b/gone",
                "deleted file mode 100644",
                "--- a/gone",
                "+++ /dev/null",
                "@@ -1 +0,0 @@",
                "-gone",
                "diff --git a/picture b/picture",
                "Binary files a/picture and b/picture differ",
            ]
        );
        editor.press("d s");
        assert_eq!(
            shown(&editor),
            [
                "Changes staged",
                "",
                " a            | 2 +-",
                " added        | 1 +",
                " old => new è | 0",
                " 3 files changed, 2 insertions(+), 1 deletion(-)",
                "",
                "diff --git a/a b/a",
                "--- a/a",
                "+++ b/a",
                "@@ -1 +1 @@",
                "-1",
                "+2",
                "diff --git a/added b/added",
                "new file mode 100644",
                "--- /dev/null",
                "+++ b/added",
                "@@ -0,0 +1 @@",
                "+x",
                "diff --git a/old b/new è",
                "similarity index 100%",
                "rename from old",
                "rename to new è",
            ]
        );
        editor.press("d h");
        let lines = shown(&editor);
        assert_eq!(lines[0], "Changes since HEAD");
        for line in [
            "-1",
            "+3",
            "deleted file mode 100644",
            "new file mode 100644",
        ] {
            assert!(
                lines.iter().any(|other| other == line),
                "{line}: {lines:#?}"
            );
        }
        // It is one buffer, and the list goes to each file.
        assert_eq!(buffer(&editor), repository.buffer("git-diff"));
        editor.go(" old => ");
        editor.press("<ret>");
        assert_eq!(editor.line(), "diff --git a/old b/new è");
    }

    #[test]
    fn a_link_and_a_submodule_say_what_they_are() {
        let inside = Repository::new("d-inside", &[("x", "1\n")]);
        let repository = Repository::new("d-special", &[("a", "1\n")]);
        let module = inside.lisp("");
        repository.git(&[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "-q",
            "add",
            &module,
            "lib",
        ]);
        std::os::unix::fs::symlink("a", repository.path("link")).unwrap();
        repository.commit("Special", &[]);
        repository.remove("link");
        std::os::unix::fs::symlink("lib", repository.path("link")).unwrap();
        repository.write("lib/x", "2\n");
        repository.git(&[
            "-C",
            "lib",
            "-c",
            "user.name=A",
            "-c",
            "user.email=a@b",
            "commit",
            "-qam",
            "In",
        ]);
        let editor = on(&repository);
        editor.press("d u");
        let lines = shown(&editor);
        assert_eq!(
            lines[2..5],
            [
                " lib  | 2 +-",
                " link | 2 +-",
                " 2 files changed, 2 insertions(+), 2 deletions(-)"
            ]
        );
        // A submodule has no text to show, and is staged whole.
        editor.go("-Subproject");
        editor.press("<ret>");
        assert_eq!(editor.echo(), "There is no text of lib to show");
        editor.press("s");
        assert_eq!(repository.status(), ["M  lib", " M link"]);
        editor.go("+lib");
        editor.press("s");
        assert_eq!(repository.status(), ["M  lib", "M  link"]);
        editor.press("d s");
        editor.go("-a");
        editor.press("<ret>");
        assert_eq!(
            (buffer(&editor).as_str(), editor.lines()),
            ("link (HEAD)", vec!["a".to_string()])
        );
        // From the status too.
        editor.run(&format!(
            "(switch-to-buffer \"{}\")",
            repository.buffer("git")
        ));
        editor.go("modified   lib (submodule)");
        editor.press("e");
        assert_eq!(editor.echo(), "There is no text of lib to show");
    }

    #[test]
    fn a_line_of_the_status_shows_its_own_differences() {
        let repository = Repository::new("d-this", &[("a", "1\n"), ("b", "1\n")]);
        repository.write("a", "2\n");
        repository.write("b", "2\n");
        repository.git(&["add", "b"]);
        repository.write("c", "1\n");
        let editor = on(&repository);
        editor.go("modified   a");
        editor.press("d d");
        assert_eq!(shown(&editor)[0], "Changes not staged in a");
        editor.press("q");
        editor.go("modified   b");
        editor.press("d d");
        assert_eq!(shown(&editor)[0], "Changes staged in b");
        editor.press("q");
        editor.go("Staged");
        editor.press("d d");
        assert_eq!(shown(&editor)[0], "Changes staged");
        editor.press("q");
        editor.go("untracked  c");
        editor.press("d d");
        assert_eq!(
            editor.echo(),
            "Not tracked: git has nothing to compare it with"
        );
        editor.go(&repository.hash("HEAD"));
        editor.press("d d");
        assert_eq!(buffer(&editor), repository.buffer("git-show"));
    }

    // -----------------------------------------------------------------------
    // Any commit
    // -----------------------------------------------------------------------

    /// `main` and `topic`, each with a commit of its own after a common one.
    fn two_branches(name: &str) -> Repository {
        let repository = Repository::new(name, &[("a", "1\n"), ("b", "1\n")]);
        repository.git(&["checkout", "-q", "-b", "topic"]);
        repository.commit("Topic", &[("a", "topic\n")]);
        repository.git(&["checkout", "-q", "main"]);
        repository.commit("Main", &[("b", "main\n")]);
        repository
    }

    #[test]
    fn the_files_are_compared_with_any_commit_and_two_commits_with_each_other() {
        let repository = two_branches("d-any");
        repository.write("a", "now\n");
        let editor = on(&repository);
        let compare = |revision: &str| {
            editor.press("d r");
            assert_eq!(editor.question(), "Compare with (default HEAD):");
            editor.answer(revision);
            shown(&editor)
                .into_iter()
                .filter(|line| {
                    line.starts_with("Changes")
                        || line.starts_with(['-', '+'])
                            && !line.starts_with("---")
                            && !line.starts_with("+++")
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(compare(""), ["Changes since HEAD", "-1", "+now"]);
        assert_eq!(
            compare("topic"),
            ["Changes since topic", "-topic", "+now", "-1", "+main"]
        );
        assert_eq!(
            compare("main..topic"),
            ["Changes from main to topic", "-1", "+topic", "-main", "+1"]
        );
        assert_eq!(
            compare("main...topic"),
            ["Changes since main in topic", "-1", "+topic"]
        );
        assert_eq!(
            compare("topic..."),
            ["Changes since topic in HEAD", "-1", "+main"]
        );
        // What names none changes nothing, nor does what git would read as an
        // option of its own.
        assert_eq!(compare("nowhere")[0], "Changes since topic in HEAD");
        assert!(editor.echo().contains("nowhere"), "{}", editor.echo());
        assert_eq!(compare("--output=x")[0], "Changes since topic in HEAD");
        assert_eq!(editor.echo(), "--output=x names no commit");
        assert_eq!(repository.status(), [" M a"]);
    }

    #[test]
    fn a_name_is_completed_after_the_dots_too() {
        let repository = two_branches("d-names");
        let editor = on(&repository);
        editor.press("d r t o p <tab> . . m a <tab> <ret>");
        assert_eq!(shown(&editor)[0], "Changes from topic to main");
    }

    #[test]
    fn a_commit_is_shown_with_who_made_it_and_why() {
        let repository = Repository::new("d-show", &[("a", &numbered(9, &[]))]);
        repository.commit(
            "Second\n\nBecause.",
            &[("a", &numbered(9, &[(5, "five\n")]))],
        );
        let editor = on(&repository);
        editor.go(&format!("{} Second", repository.hash("HEAD")));
        editor.press("<ret>");
        assert_eq!(buffer(&editor), repository.buffer("git-show"));
        let lines = shown(&editor);
        assert!(lines[0].starts_with("commit ") && lines[0].ends_with(" (HEAD -> main)"));
        assert_eq!(lines[1], "Author:     Ada <ada@example.com>");
        assert_eq!(
            lines[5..],
            [
                "",
                "    Second",
                "    ",
                "    Because.",
                "",
                " a | 2 +-",
                " 1 file changed, 1 insertion(+), 1 deletion(-)",
                "",
                "diff --git a/a b/a",
                "--- a/a",
                "+++ b/a",
                "@@ -2,7 +2,7 @@ line 1",
                " line 2",
                " line 3",
                " line 4",
                "-line 5",
                "+five",
                " line 6",
                " line 7",
                " line 8",
            ]
        );
    }

    #[test]
    fn a_merge_shows_what_it_brought_and_a_name_in_it_goes_to_its_commit() {
        let repository = two_branches("d-merge");
        repository.git(&["merge", "-q", "--no-edit", "topic"]);
        let editor = on(&repository);
        editor.run("(git-show \"HEAD\")");
        let lines = shown(&editor);
        assert!(lines.contains(&" a | 2 +-".to_string()), "{lines:#?}");
        assert!(!lines.contains(&"diff --git a/b b/b".to_string()));
        editor.go("Merge: ");
        editor.press("C-e <ret>");
        assert!(shown(&editor).contains(&"    Topic".to_string()));
        // A name that is none says so and shows nothing.
        editor.run("(git-show \"nowhere\")");
        assert_eq!(editor.echo(), "nowhere names no commit");
    }

    #[test]
    fn a_stash_is_shown_with_the_files_it_keeps_that_were_not_tracked() {
        let repository = Repository::new("d-stash", &[("a", "1\n")]);
        repository.write("new", "x\n");
        repository.git(&["stash", "-q", "-u"]);
        repository.write("a", "2\n");
        repository.write("other", "y\n");
        repository.git(&["stash", "-q", "-u"]);
        let editor = on(&repository);
        editor.go("stash@{1}");
        editor.press("<ret>");
        let lines = shown(&editor);
        let list = lines
            .iter()
            .position(|line| line.starts_with("Untracked"))
            .unwrap();
        assert_eq!(
            lines[list - 2..],
            [
                &format!("    WIP on main: {} First", repository.hash("HEAD")),
                "",
                "Untracked files kept with it:",
                " new | 1 +",
                " 1 file changed, 1 insertion(+)",
                "",
                "diff --git a/new b/new",
                "new file mode 100644",
                "--- /dev/null",
                "+++ b/new",
                "@@ -0,0 +1 @@",
                "+x",
            ]
        );
        // One of them comes back by itself.
        editor.go("diff --git");
        editor.press("a");
        assert_eq!(editor.text("new"), "x\n");
        editor.run("(git-show \"stash@{0}\")");
        let lines = shown(&editor);
        assert!(lines.contains(&"+2".to_string()) && lines.contains(&"+y".to_string()));
    }

    #[test]
    fn what_a_commit_changed_is_taken_out_of_the_files_and_put_back() {
        let repository = Repository::new("d-take", &[("a", &numbered(9, &[]))]);
        repository.commit("Second", &[("a", &numbered(9, &[(5, "five\n")]))]);
        // The file has gone on since.
        repository.write("a", &format!("top\n{}", numbered(9, &[(5, "five\n")])));
        let editor = on(&repository);
        editor.run("(git-show)");
        assert_eq!(editor.question(), "Show the commit (default HEAD):");
        editor.press("<ret>");
        editor.go("@@");
        editor.press("v");
        assert_eq!(editor.text("a"), format!("top\n{}", numbered(9, &[])));
        assert_eq!(repository.status(), [" M a"]);
        editor.press("a");
        assert_eq!(
            editor.text("a"),
            format!("top\n{}", numbered(9, &[(5, "five\n")]))
        );
        // What is in a commit is neither staged nor thrown away.
        for (key, said) in [
            ("s", "This is in a commit: a puts it into the files"),
            ("k", "This is in a commit: v takes it out of the files"),
            ("u", "Nothing staged here"),
        ] {
            editor.press(key);
            assert_eq!(editor.echo(), said);
        }
    }

    // -----------------------------------------------------------------------
    // Staging from the differences
    // -----------------------------------------------------------------------

    #[test]
    fn a_view_of_what_is_not_staged_empties_as_it_is_staged() {
        let repository = Repository::new("d-stage", &[("a", &numbered(30, &[]))]);
        repository.write("a", &numbered(30, &[(2, "two\n"), (20, "twenty\n")]));
        let editor = on(&repository);
        editor.press("d u n s");
        assert_eq!(repository.staged("a"), numbered(30, &[(2, "two\n")]));
        assert_eq!(editor.line(), "@@ -17,7 +17,7 @@ line 16");
        editor.press("s");
        assert_eq!(repository.status(), ["M  a"]);
        assert_eq!(shown(&editor), ["Changes not staged", "", "No differences"]);
        // The status, which no window shows, is read again when one does.
        editor.press("q");
        assert!(editor.lines().contains(&"Staged (1)".to_string()));
    }

    #[test]
    fn what_is_different_from_the_last_commit_is_staged_in_its_own_place() {
        // Every line is the same: only its number says which one is meant. The
        // index has some that neither the commit nor the file has where git
        // would look for it.
        let x = |count: usize| "x\n".repeat(count);
        let repository = Repository::new("d-place", &[("a", &x(40))]);
        repository.write("a", &format!("{}{}", "top\n".repeat(6), x(40)));
        repository.git(&["add", "a"]);
        let now = format!("{}{}new\n{}last\n", "top\n".repeat(6), x(20), x(20));
        repository.write("a", &now);
        let editor = visiting(&repository, "a", 27);
        editor.press("C-x v =");
        let (first, second) = ("@@ -18,6 +24,7 @@ x", "@@ -38,3 +45,4 @@ x");
        assert_eq!(editor.line(), first);
        editor.press("s");
        let staged = format!("{}{}new\n{}", "top\n".repeat(6), x(20), x(20));
        assert_eq!(repository.staged("a"), staged);
        // The hunk is still there, and point is on the next one all the same.
        assert_eq!(editor.line(), second);
        editor.go(first);
        editor.press("s");
        assert_eq!(editor.echo(), "This is staged already");
        assert_eq!(repository.staged("a"), staged);
        editor.go(first);
        editor.press("u");
        assert_eq!(
            repository.staged("a"),
            format!("{}{}", "top\n".repeat(6), x(40))
        );
        editor.press("u");
        assert_eq!(editor.echo(), "This is not staged");
        // Thrown away, it is in neither.
        editor.go(first);
        editor.press("s");
        editor.go(first);
        editor.press("k");
        assert_eq!(
            repository.staged("a"),
            format!("{}{}", "top\n".repeat(6), x(40))
        );
        editor.run("(with-current-buffer \"a\" 'save-buffer)");
        assert_eq!(
            repository.read("a"),
            format!("{}{}last\n", "top\n".repeat(6), x(40))
        );
    }

    #[test]
    fn what_a_file_became_is_staged_and_thrown_away_as_one_thing() {
        let text = numbered(12, &[]);
        let files = [("a", "1\n"), ("old", text.as_str())];
        let repository = Repository::new("d-became", &files);
        repository.git(&["mv", "old", "new"]);
        repository.write("new", &format!("{text}more\n"));
        // A file that is now a link is taken out and made again in a diff.
        repository.remove("a");
        std::os::unix::fs::symlink("new", repository.path("a")).unwrap();
        repository.write("empty", "");
        repository.git(&["add", "-N", "empty"]);
        let editor = on(&repository);
        editor.press("d h");
        editor.go("diff --git a/old b/new");
        editor.press("s");
        assert_eq!(repository.staged("new"), format!("{text}more\n"));
        editor.go("-1");
        editor.press("s");
        assert_eq!(
            repository.status(),
            ["T  a", " A empty", "R  old -> new"],
            "{:#?}",
            shown(&editor)
        );
        editor.go("+new");
        editor.press("k");
        assert_eq!(editor.question(), "Throw away the changes of a? (y or n)");
        editor.press("y");
        assert_eq!(repository.read("a"), "1\n");
        // A file with nothing in it has no lines to say that it is a new one.
        editor.go("diff --git a/empty b/empty");
        editor.press("k");
        assert_eq!(
            editor.question(),
            "Delete empty, which HEAD does not have? (yes or no)"
        );
        editor.answer("yes");
        assert!(!repository.path("empty").exists());
        editor.go("diff --git a/old b/new");
        editor.press("k y");
        assert_eq!(repository.read("old"), text);
        assert!(repository.status().is_empty(), "{:?}", repository.status());
    }

    #[test]
    fn a_line_different_from_the_last_commit_is_staged_alone() {
        let repository = Repository::new("d-line", &[("a", "1\n2\n3\n")]);
        repository.write("a", "1\n2\nstaged\n3\n");
        repository.git(&["add", "a"]);
        repository.write("a", "one\n2\n3\nfour\n");
        let editor = on(&repository);
        editor.press("d h");
        editor.go("+four");
        editor.press("C-<space> s");
        assert_eq!(repository.staged("a"), "1\n2\nstaged\n3\nfour\n");
        editor.go("-1");
        editor.press("C-<space> C-n C-e s");
        assert_eq!(repository.staged("a"), "one\n2\nstaged\n3\nfour\n");
        editor.go("+one");
        editor.press("C-<space> u");
        assert_eq!(repository.staged("a"), "2\nstaged\n3\nfour\n");
        // The file whole goes whole, with what only the index had.
        editor.go("diff --git");
        editor.press("s");
        assert_eq!(repository.staged("a"), "one\n2\n3\nfour\n");
        editor.press("k");
        assert_eq!(editor.question(), "Throw away the changes of a? (y or n)");
        editor.press("y");
        assert_eq!(repository.status(), Vec::<String>::new());
        assert_eq!(editor.lines(), ["Changes since HEAD", "", "No differences"]);
    }

    #[test]
    fn what_is_different_from_an_older_commit_is_thrown_away_but_not_staged() {
        let repository = Repository::new("d-older", &[("a", &numbered(30, &[]))]);
        repository.commit(
            "Second",
            &[
                ("a", &numbered(30, &[(2, "two\n"), (20, "twenty\n")])),
                ("b", "1\n"),
            ],
        );
        let editor = on(&repository);
        editor.press("d r");
        editor.answer("HEAD~1");
        editor.press("n s");
        assert_eq!(
            editor.echo(),
            "Staged is what differs from the last commit: d h shows that"
        );
        editor.press("k");
        editor.run("(with-current-buffer \"a\" 'save-buffer)");
        assert_eq!(repository.read("a"), numbered(30, &[(20, "twenty\n")]));
        editor.go("diff --git a/b");
        editor.press("k");
        assert_eq!(
            editor.question(),
            "Delete b, which HEAD~1 does not have? (yes or no)"
        );
        editor.answer("yes");
        assert_eq!(repository.status(), [" M a", " D b"]);
    }

    #[test]
    fn a_view_whose_blanks_do_not_count_stages_nothing() {
        let repository = Repository::new("d-blank", &[("a", "1 2\n\n\n\n\n\n\n\nx\n")]);
        repository.write("a", "1  2\n\n\n\n\n\n\n\ny\n");
        let editor = on(&repository);
        editor.press("d u");
        assert_eq!(
            shown(&editor)
                .iter()
                .filter(|line| line.starts_with("@@"))
                .count(),
            2
        );
        editor.press("w w w");
        assert_eq!(
            shown(&editor)
                .iter()
                .filter(|line| line.starts_with("@@"))
                .count(),
            1
        );
        editor.go("@@");
        editor.press("s");
        assert_eq!(
            editor.echo(),
            "Not with blanks that do not count: w until every one does"
        );
        assert_eq!(repository.status(), [" M a"]);
        editor.press("w");
        editor.go("@@");
        editor.press("s");
        assert_eq!(repository.staged("a"), "1  2\n\n\n\n\n\n\n\nx\n");
    }

    /// A repository in the middle of a merge, with "a" changed on both sides.
    fn merging(name: &str) -> Repository {
        let repository = Repository::new(name, &[("a", "1\n2\n3\n")]);
        repository.git(&["checkout", "-q", "-b", "topic"]);
        repository.commit("Topic", &[("a", "1\ntheirs\n3\n")]);
        repository.git(&["checkout", "-q", "main"]);
        repository.commit("Main", &[("a", "1\nours\n3\n")]);
        assert!(!repository.try_git(&["merge", "-q", "topic"]).0);
        repository
    }

    #[test]
    fn a_file_in_conflict_is_one_against_the_last_commit_too() {
        let repository = merging("d-conflict-head");
        let editor = on(&repository);
        editor.press("d h");
        // Its diff is like any other, with the marks of the conflict in it.
        editor.go("+<<<<<<< HEAD");
        editor.press("s");
        assert_eq!(
            editor.question(),
            "a still has the marks of a conflict: stage it as it is? (y or n)"
        );
        editor.press("n u");
        assert_eq!(editor.echo(), "Nothing staged here");
        editor.press("k");
        assert_eq!(
            editor.question(),
            "a, both modified: which version stays, all of it? \
             (o Ours, t Theirs, b Both, in conflict again)"
        );
        editor.press("C-g");
        assert_eq!(repository.status(), ["UU a"]);
    }

    #[test]
    fn a_file_in_conflict_is_settled_whole_from_its_differences() {
        let repository = merging("d-conflict");
        let editor = on(&repository);
        editor.press("d u");
        assert_eq!(
            shown(&editor),
            [
                "Changes not staged",
                "",
                " a | Unmerged",
                " a | 4 ++++",
                " 1 file changed, 4 insertions(+)",
                "",
                "diff --cc a",
                "--- a/a",
                "+++ b/a",
                "@@@ -1,3 -1,3 +1,7 @@@",
                "  1",
                "++<<<<<<< HEAD",
                " +ours",
                "++=======",
                "+ theirs",
                "++>>>>>>> topic",
                "  3",
            ]
        );
        editor.go("@@@");
        editor.press("k");
        assert_eq!(
            editor.question(),
            "a, both modified: which version stays, all of it? \
             (o Ours, t Theirs, b Both, in conflict again)"
        );
        editor.press("C-g s");
        assert_eq!(
            editor.question(),
            "a still has the marks of a conflict: stage it as it is? (y or n)"
        );
        editor.press("n");
        assert_eq!(repository.status(), ["UU a"]);
        // Side by side, it is yours and the file.
        editor.press("e");
        assert_eq!(windows(&editor), "(\"a (ours)\" \"a\")");
        assert_eq!(editor.text("a (ours)"), "1\nours\n3\n");
        editor.press("C-c = q");
        repository.write("a", "1\nboth\n3\n");
        editor.press("g");
        editor.go("@@@");
        editor.press("s");
        assert_eq!(repository.status(), ["M  a"]);
    }

    #[test]
    fn a_view_is_read_again_when_what_it_shows_changes() {
        let repository = Repository::new("d-again", &[("a", "1\n")]);
        repository.write("a", "2\n");
        let editor = visiting(&repository, "a", 1);
        editor.press("C-x v = C-x o");
        editor.press("x C-x C-s");
        let view = repository.buffer("git-diff");
        assert!(
            editor.text(&view).ends_with("-1\n+x2\n"),
            "{}",
            editor.text(&view)
        );
        // More lines around are asked of git, and come from the same place.
        repository.write("a", &numbered(20, &[]));
        repository.commit("Long", &[]);
        repository.write("a", &numbered(20, &[(10, "ten\n")]));
        editor.press("C-x o g +");
        assert!(shown(&editor).contains(&"@@ -6,9 +6,9 @@ line 5".to_string()));
    }

    #[test]
    fn a_diff_of_git_is_not_edited() {
        let repository = Repository::new("d-fixed", &[("a", "1\n")]);
        repository.write("a", "2\n");
        let editor = on(&repository);
        editor.press("d u n K");
        assert_eq!(
            editor.echo(),
            "This diff is not to be edited: C-x C-w writes it to a file that is"
        );
    }

    #[test]
    fn a_diff_longer_than_there_is_time_for_says_where_it_ends() {
        let short = |mark: &str| {
            (0..30_000)
                .map(|n| {
                    if n % 10 == 0 {
                        format!("{mark}{n}\n")
                    } else {
                        format!("{n}\n")
                    }
                })
                .collect::<String>()
        };
        let repository = Repository::new("d-long", &[("a", &short("a")), ("b", "1\n")]);
        repository.write("a", &short("b"));
        repository.write("b", "2\n");
        let editor = on(&repository);
        editor.start("(git-diff-unstaged)");
        let mut most = 0;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while !there(&editor, &repository.buffer("git-diff"))
            && std::time::Instant::now() < deadline
        {
            most = most.max(risp::measure(&editor.ctx.fuel_meter(), || editor.settle()).1);
        }
        let lines = shown(&editor);
        assert!(
            lines.len() > 10_000 && lines.len() < 25_000,
            "{}",
            lines.len()
        );
        assert!(
            lines.contains(&"@@ the rest of this file is too long to be shown @@".to_string())
                || lines.last().unwrap() == "What comes next is too long to be shown",
            "{:?}",
            lines.last()
        );
        // The hunks there are whole, and are staged one at a time.
        editor.press("n s");
        assert_eq!(repository.staged("a").lines().next(), Some("b0"));
    }

    // -----------------------------------------------------------------------
    // Files as they were
    // -----------------------------------------------------------------------

    #[test]
    fn return_goes_to_the_line_in_the_version_it_is_of() {
        let repository = Repository::new("d-visit", &[("a.toy", "1\n2\n3\n")]);
        repository.commit("Second", &[("a.toy", "1\ntwo\n3\n")]);
        repository.write("a.toy", "0\n1\ntwo\n3\n");
        let hash = repository.hash("HEAD");
        let editor = on(&repository);
        editor.run(r#"(make-mode 'toy-mode) (add-auto-mode "[.]toy$" 'toy-mode)"#);
        editor.run("(git-show \"HEAD\")");
        editor.go("-2");
        editor.press("C-e <ret>");
        assert_eq!(buffer(&editor), format!("a.toy (before {hash})"));
        assert_eq!(
            editor.printed("(list (buffer-string) (point))"),
            "(\"1\\n2\\n3\\n\" 3)"
        );
        assert_eq!(
            editor.printed("(list (major-mode) (buffer-read-only-p))"),
            "(toy-mode t)"
        );
        editor.press("q");
        assert!(!there(&editor, &format!("a.toy (before {hash})")));
        editor.go("+two");
        editor.press("<ret>");
        assert_eq!(
            (buffer(&editor), editor.line()),
            (format!("a.toy ({hash})"), "two".to_string())
        );
        // f goes to the file as it is now, where those lines are.
        editor.press("q");
        editor.go(" 3");
        editor.press("f");
        assert_eq!(
            (buffer(&editor), editor.line()),
            ("a.toy".to_string(), "3".to_string())
        );
    }

    #[test]
    fn the_status_shows_what_a_file_that_is_gone_had() {
        let repository = Repository::new("d-gone", &[("a", "1\n"), ("b", "2\n")]);
        repository.remove("a");
        repository.git(&["rm", "-q", "b"]);
        let editor = on(&repository);
        editor.go("deleted    a");
        editor.press("<ret>");
        assert_eq!(
            (buffer(&editor), editor.lines()),
            ("a (index)".to_string(), vec!["1".to_string()])
        );
        editor.press("q");
        editor.go("deleted    b");
        editor.press("<ret>");
        assert_eq!(
            (buffer(&editor), editor.lines()),
            ("b (HEAD)".to_string(), vec!["2".to_string()])
        );
    }

    #[test]
    fn a_file_is_shown_as_it_was_at_the_line_you_are_on() {
        let repository = Repository::new("d-version", &[("a", &numbered(60, &[]))]);
        repository.git(&["tag", "v1"]);
        repository.commit("Second", &[("a", &format!("0\n0\n{}", numbered(60, &[])))]);
        let editor = visiting(&repository, "a", 42);
        editor.press("C-x v ~");
        assert_eq!(
            editor.question(),
            "Show this file as it was in (default HEAD):"
        );
        editor.answer("v1");
        assert_eq!(
            (buffer(&editor), editor.line()),
            ("a (v1)".to_string(), "line 40".to_string())
        );
        // The same text under another name is the same buffer.
        editor.press("C-x v ~");
        editor.answer("HEAD~1");
        assert_eq!(buffer(&editor), "a (v1)");
        editor.press("C-x v ~");
        editor.answer("nowhere");
        assert_eq!(editor.echo(), "nowhere has no a");
        editor.press("q");
        assert_eq!(windows(&editor), "(\"a\")");
        // HEAD goes on: what it was gets the name of its text.
        editor.press("C-x v ~ <ret>");
        assert_eq!(buffer(&editor), "a (HEAD)");
        repository.commit("Third", &[("a", "3\n")]);
        editor.press("C-x v ~ <ret>");
        assert_eq!(
            (buffer(&editor), editor.lines()),
            ("a (HEAD)".to_string(), vec!["3".to_string()])
        );
        let old = &repository.git(&["rev-parse", "HEAD~1:a"])[..7];
        assert!(there(&editor, &format!("a ({old})")));
    }

    #[test]
    fn a_version_is_the_file_git_would_write() {
        let repository = Repository::new(
            "d-filters",
            &[
                (".gitattributes", "dos text eol=crlf\n"),
                ("dos", "1\r\n2\r\n"),
            ],
        );
        repository.write_bytes("latin", b"caff\xe8\n");
        repository.write_bytes("bytes", b"\x00\x01\n");
        repository.write("signed", "\u{feff}1\n2\n");
        repository.commit("Bytes", &[]);
        let editor = visiting(&repository, "dos", 1);
        editor.press("C-x v ~ <ret>");
        assert_eq!(editor.printed("(buffer-string)"), "\"1\\n2\\n\"");
        editor.run(&format!("(find-file \"{}\")", repository.lisp("latin")));
        editor.press("C-x v ~ <ret>");
        assert_eq!(editor.lines(), ["caffè"]);
        // The buffer of a file has no signature: neither has its version.
        editor.run(&format!("(find-file \"{}\")", repository.lisp("signed")));
        editor.press("C-x v ~ <ret>");
        assert_eq!(editor.printed("(char-after (point-min))"), "49");
        editor.run(&format!("(find-file \"{}\")", repository.lisp("bytes")));
        editor.press("C-x v ~ <ret>");
        assert_eq!(editor.echo(), "bytes is not a text");
    }

    #[test]
    fn a_file_is_put_beside_what_it_was_and_goes_on_being_edited() {
        let repository = Repository::new("d-beside", &[("a", &numbered(30, &[]))]);
        repository.write("a", &numbered(30, &[(20, "twenty\n")]));
        let editor = visiting(&repository, "a", 20);
        editor.press("C-x v e");
        assert_eq!(windows(&editor), "(\"a (HEAD)\" \"a\")");
        assert_eq!(
            (buffer(&editor), editor.line()),
            ("a".to_string(), "twenty".to_string())
        );
        editor.press("C-c >");
        assert_eq!(editor.text("a"), numbered(30, &[]));
        editor.press("C-c = q");
        assert_eq!(windows(&editor), "(\"a\")");
        assert!(!there(&editor, "a (HEAD)"));
    }

    #[test]
    fn the_status_puts_side_by_side_the_two_versions_a_line_is_about() {
        let repository = Repository::new("d-sides", &[("a", "1\n"), ("old", "one\ntwo\nthree\n")]);
        repository.write("a", "2\n");
        repository.git(&["add", "a"]);
        repository.write("a", "3\n");
        repository.git(&["mv", "old", "new"]);
        repository.write("new", "one\ntwo\n3\n");
        repository.git(&["add", "new"]);
        let editor = on(&repository);
        editor.go("modified   a");
        editor.press("e");
        assert_eq!(windows(&editor), "(\"a (index)\" \"a\")");
        assert_eq!(editor.text("a (index)"), "2\n");
        editor.press("C-c = q");
        editor.go("Staged");
        editor.press("n e");
        assert_eq!(windows(&editor), "(\"a (HEAD)\" \"a (index)\")");
        editor.press("q");
        assert_eq!(
            windows(&editor),
            format!("(\"{}\")", repository.buffer("git"))
        );
        editor.go("renamed");
        editor.press("e");
        assert_eq!(windows(&editor), "(\"old (HEAD)\" \"new (index)\")");
        assert_eq!(editor.text("old (HEAD)"), "one\ntwo\nthree\n");
    }

    #[test]
    fn a_file_of_a_diff_is_seen_side_by_side_as_its_two_versions() {
        let repository = Repository::new("d-e", &[("a", "1\n2\n")]);
        repository.commit("Second", &[("a", "1\ntwo\n")]);
        let hash = repository.hash("HEAD");
        let editor = on(&repository);
        editor.run("(git-show \"HEAD\")");
        editor.go("+two");
        editor.press("e");
        assert_eq!(
            windows(&editor),
            format!("(\"a (before {hash})\" \"a ({hash})\")")
        );
        editor.press("C-c = q");
        assert!(!there(&editor, &format!("a (before {hash})")));
        // Against the files as they are, one of the two is the file.
        repository.write("a", "1\nthree\n");
        editor.press("d h");
        editor.go("+three");
        editor.press("e");
        assert_eq!(windows(&editor), "(\"a (HEAD)\" \"a\")");
    }

    #[test]
    fn the_answer_of_a_question_is_about_what_was_chosen() {
        let repository = Repository::new("d-asked", &[("a", "1\n"), ("b", "1\n")]);
        repository.write("a", "2\n");
        repository.write("b", "2\n");
        let editor = on(&repository);
        editor.press("d u");
        editor.go("diff --git a/b");
        editor.press("k");
        assert_eq!(editor.question(), "Throw away the changes of b? (y or n)");
        // Before it is answered another command draws the view again.
        repository.write("a", &numbered(30, &[]));
        editor.run(&format!(
            "(with-current-buffer \"{}\" 'git-refresh)",
            repository.buffer("git-diff")
        ));
        editor.press("y");
        assert_eq!(repository.status(), [" M a"]);
        assert_eq!(repository.read("b"), "1\n");
    }

    #[test]
    fn what_there_is_nothing_to_compare_with_is_said() {
        let repository = Repository::new("d-nothing", &[("d/x", "1\n")]);
        std::fs::remove_dir_all(repository.path("d")).expect("the directory goes");
        repository.write("d", "1\n");
        let editor = visiting(&repository, "d", 1);
        editor.press("C-x v e");
        assert_eq!(editor.echo(), "There is no text of d to show");
        // Before the first commit.
        repository.git(&["checkout", "-q", "--orphan", "fresh"]);
        for keys in ["C-x v =", "C-x v D"] {
            editor.press(keys);
            assert_eq!(editor.echo(), "git diff: there is no commit yet");
        }
    }

    #[test]
    fn nothing_waits_when_git_is_not_there() {
        let repository = Repository::new("d-lost", &[("a", "1\n")]);
        repository.write("a", "2\n");
        let editor = visiting(&repository, "a", 1);
        editor.run("(setq git-program \"no-such-program\")");
        editor.press("C-x v =");
        assert!(
            editor.echo().contains("no-such-program"),
            "{}",
            editor.echo()
        );
        assert!(matches!(
            editor.run("git--running"),
            LispExp::Number(n) if n == 0.0
        ));
    }
}
