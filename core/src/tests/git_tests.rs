//! `git.lisp`: what the status of a repository shows, and staging, unstaging
//! and throwing away its files, hunks and lines, checked with git itself.
//!
//! Design: `doc/architettura-editor.typ, <mod-git>`.
#[cfg(test)]
mod tests {
    use crate::tests::git_support::{Editor, Repository};
    use risp::LispExp;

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

    /// Lines 2 and 20 of 30 changed: two hunks.
    fn two_hunks(name: &str) -> Repository {
        let repository = Repository::new(name, &[("notes", &numbered(30, &[]))]);
        repository.write("notes", &numbered(30, &[(2, "two\n"), (20, "twenty\n")]));
        repository
    }

    // -----------------------------------------------------------------------
    // What the status shows
    // -----------------------------------------------------------------------

    #[test]
    fn the_status_says_what_became_of_each_file() {
        let repository = Repository::new(
            "says",
            &[
                ("changed", "one\n"),
                ("moved", "some text to find it by\n"),
                ("both", "one\ntwo\n"),
                ("gone", "x\n"),
                ("script", "#!/bin/sh\n"),
            ],
        );
        repository.write("both", "ONE\ntwo\n");
        repository.git(&["mv", "moved", "docs è"]);
        repository.write("added", "x\n");
        repository.git(&["add", "added", "both"]);
        repository.write("both", "ONE\nTWO\n");
        repository.write("changed", "two\n");
        repository.remove("gone");
        repository.git(&["update-index", "--chmod=+x", "script"]);
        repository.write("new one", "x\n");
        repository.write("dir/a", "x\n");
        let editor = Editor::on(&repository);
        assert_eq!(
            editor.lines(),
            [
                format!("Head:      main  {} First", repository.hash("HEAD")).as_str(),
                "",
                "Untracked (2)",
                "untracked  dir/",
                "untracked  new one",
                "",
                "Unstaged (4)",
                "modified   both",
                "modified   changed",
                "deleted    gone",
                "modified   script (mode 100755 -> 100644)",
                "",
                "Staged (4)",
                "new file   added",
                "modified   both",
                "renamed    moved -> docs è",
                "modified   script (mode 100644 -> 100755)",
                "",
                "Recent commits",
                format!("{} First", repository.hash("HEAD")).as_str(),
            ]
        );
        assert_eq!(editor.line(), "untracked  dir/");
    }

    #[test]
    fn the_status_says_what_there_is_to_push_and_to_pull_and_the_stashes() {
        let repository = Repository::new("push", &[("a", "1\n")]);
        repository.git(&["branch", "other"]);
        repository.git(&["branch", "-q", "--set-upstream-to=other"]);
        repository.commit("Mine", &[("a", "2\n")]);
        repository.git(&["checkout", "-q", "other"]);
        repository.commit("Theirs", &[("b", "1\n")]);
        repository.git(&["checkout", "-q", "main"]);
        repository.write("a", "3\n");
        repository.git(&["stash", "-q"]);
        let editor = Editor::on(&repository);
        let [mine, theirs] = ["main", "other"].map(|branch| repository.hash(branch));
        assert_eq!(
            editor.lines(),
            [
                format!("Head:      main  {mine} Mine").as_str(),
                "Upstream:  other, 1 to push, 1 to pull",
                "",
                "Stashes (1)",
                format!("stash@{{0}} WIP on main: {mine} Mine").as_str(),
                "",
                "Unpulled (1)",
                format!("{theirs} Theirs").as_str(),
                "",
                "Unpushed (1)",
                format!("{mine} Mine").as_str(),
                "",
                "Nothing has changed since the last commit",
            ]
        );
    }

    #[test]
    fn a_repository_with_no_commit_yet_has_a_status_too() {
        let repository = Repository::new("empty", &[]);
        repository.git(&["checkout", "-q", "--orphan", "fresh"]);
        repository.write("a", "x\n");
        let editor = Editor::on(&repository);
        assert_eq!(
            editor.lines(),
            [
                "Head:      fresh, with no commit yet",
                "",
                "Untracked (1)",
                "untracked  a"
            ]
        );
        editor.press("s");
        assert_eq!(repository.status(), ["A  a"]);
        editor.press("u");
        assert_eq!(repository.status(), ["?? a"]);
    }

    #[test]
    fn a_file_opens_into_its_hunks_and_closes_from_inside_them() {
        let repository = two_hunks("opens");
        let editor = Editor::on(&repository);
        let closed = editor.lines();
        editor.press("<tab>");
        assert_eq!(
            editor.lines()[2..21],
            [
                "Unstaged (1)",
                "modified   notes",
                "@@ -1,5 +1,5 @@",
                " line 1",
                "-line 2",
                "+two",
                " line 3",
                " line 4",
                " line 5",
                "@@ -17,7 +17,7 @@ line 16",
                " line 17",
                " line 18",
                " line 19",
                "-line 20",
                "+twenty",
                " line 21",
                " line 22",
                " line 23",
                "",
            ]
        );
        editor.press("n n");
        assert_eq!(editor.line(), "@@ -17,7 +17,7 @@ line 16");
        editor.press("<tab>");
        assert_eq!(editor.lines(), closed);
        assert_eq!(editor.line(), "modified   notes");
        // The title of the section closes all of it.
        editor.press("p <tab>");
        assert_eq!(editor.line(), "Unstaged (1) ...");
        assert_eq!(editor.lines()[3], "");
        editor.press("<tab>");
        assert_eq!(editor.lines(), closed);
    }

    #[test]
    fn what_has_no_lines_to_show_says_what_it_is() {
        let repository = Repository::new(
            "nolines",
            &[("moved", "some text\n"), ("run", "x\n"), ("picture", "\0a")],
        );
        repository.git(&["mv", "moved", "there"]);
        repository.git(&["update-index", "--chmod=+x", "run"]);
        repository.write("picture", "\0b");
        repository.write("nothing", "");
        repository.git(&["add", "picture", "nothing"]);
        let editor = Editor::on(&repository);
        editor.go("Staged");
        editor.press("S-<tab>");
        assert_eq!(
            editor.lines()[6..14],
            [
                "new file   nothing",
                "@@ an empty file @@",
                "modified   picture",
                "Binary files differ",
                "modified   run (mode 100644 -> 100755)",
                "@@ only the mode @@",
                "renamed    moved -> there",
                "@@ only the name @@",
            ]
        );
    }

    #[test]
    fn a_file_too_long_to_be_read_does_not_hide_those_after_it() {
        let long = "all the same\n".repeat(60_000);
        let repository = Repository::new("long", &[("a", "1\n"), ("b", "x\n"), ("c", "1\n")]);
        for (name, text) in [("a", "2\n"), ("b", long.as_str()), ("c", "2\n")] {
            repository.write(name, text);
        }
        let editor = Editor::on(&repository);
        editor.press("S-<tab>");
        assert_eq!(
            editor.lines()[3..13],
            [
                "modified   a",
                "@@ -1 +1 @@",
                "-1",
                "+2",
                "modified   b",
                "@@ too long to be shown here @@",
                "modified   c",
                "@@ -1 +1 @@",
                "-1",
                "+2"
            ]
        );
        editor.go("@@ too long");
        editor.press("s");
        assert_eq!(repository.staged("b"), long);
    }

    #[test]
    fn thousands_of_files_are_listed_in_the_time_there_is() {
        let repository = Repository::new("many", &[("a", "x\n")]);
        for n in 0..4500 {
            repository.write(&format!("dir{}/a file that is new {n}", n % 7), "x\n");
        }
        repository.git(&["config", "status.showUntrackedFiles", "all"]);
        let editor = Editor::on(&repository);
        assert_eq!(editor.lines()[1], "Listed:    only the first 4000 files");
        assert_eq!(editor.lines()[3], "Untracked (4000)");
        let fuel = |src: &str| risp::measure(&editor.ctx.fuel_meter(), || editor.start(src)).1;
        assert!(fuel("(git--draw (git--state))") < 4_000_000);
    }

    #[test]
    fn the_status_does_not_change_with_the_settings_of_git() {
        let repository = two_hunks("settings");
        let plain = Editor::on(&repository);
        plain.press("<tab>");
        for (name, value) in [
            ("color.ui", "always"),
            ("color.diff", "always"),
            ("color.status", "always"),
            ("diff.noprefix", "true"),
            ("diff.mnemonicPrefix", "true"),
            ("diff.context", "9"),
            ("diff.external", "false"),
            ("diff.suppressBlankEmpty", "true"),
            ("status.aheadBehind", "false"),
            ("core.quotePath", "true"),
        ] {
            repository.git(&["config", name, value]);
        }
        let editor = Editor::on(&repository);
        editor.press("<tab>");
        assert_eq!(editor.lines(), plain.lines());
        editor.press("n s");
        assert_eq!(repository.staged("notes"), numbered(30, &[(2, "two\n")]));
    }

    // -----------------------------------------------------------------------
    // Staging, and taking out again
    // -----------------------------------------------------------------------

    #[test]
    fn a_hunk_is_staged_and_the_next_key_is_about_the_next_one() {
        let repository = two_hunks("hunk");
        let editor = Editor::on(&repository);
        editor.press("<tab> n s");
        assert_eq!(repository.staged("notes"), numbered(30, &[(2, "two\n")]));
        assert_eq!(editor.line(), "@@ -17,7 +17,7 @@ line 16");
        assert_eq!(repository.status(), ["MM notes"]);
        editor.press("s");
        assert_eq!(repository.status(), ["M  notes"]);
        editor.go("modified");
        editor.press("<tab> n u");
        assert_eq!(
            repository.staged("notes"),
            numbered(30, &[(20, "twenty\n")])
        );
        editor.go("Staged");
        editor.press("u");
        assert_eq!(repository.status(), [" M notes"]);
    }

    #[test]
    fn keys_typed_before_git_has_answered_are_about_what_comes_next() {
        let names = ["a", "b", "c", "d"];
        let repository = Repository::new("quick", &names.map(|name| (name, "1\n")));
        for name in names {
            repository.write(name, "2\n");
        }
        let editor = Editor::on(&repository);
        editor.press_quickly("s s s");
        assert_eq!(repository.status(), ["M  a", "M  b", "M  c", " M d"]);
        editor.press("<tab> n");
        editor.press_quickly("s M-n n u u");
        assert_eq!(repository.status(), [" M a", " M b", "M  c", "M  d"]);
    }

    #[test]
    fn the_lines_of_a_region_are_staged_alone() {
        let repository = Repository::new("lines", &[("a", "1\n2\n3\n")]);
        repository.write("a", "one\n2\nthree\nfour\n");
        let editor = Editor::on(&repository);
        editor.press("<tab>");
        // One line put in, and beside it none taken away.
        editor.go("+four");
        editor.press("C-<space> s");
        assert_eq!(repository.staged("a"), "1\n2\n3\nfour\n");
        assert_eq!(editor.lines()[4], "@@ -1,4 +1,4 @@");
        // From the first line of the hunk to the second.
        editor.go("-1");
        editor.press("C-<space> C-n C-e s");
        assert_eq!(repository.staged("a"), "one\n2\n3\nfour\n");
        editor.go("Staged");
        editor.press("n <tab>");
        editor.go("+four");
        editor.press("C-<space> u");
        assert_eq!(repository.staged("a"), "one\n2\n3\n");
    }

    #[test]
    fn a_file_goes_by_the_bytes_it_has() {
        let repository = Repository::new("bytes", &[("latin", ""), ("dos", "1\r\n2\r\n")]);
        repository.write_bytes("latin", b"caff\xe8\nt\xe8\n");
        repository.commit("Bytes", &[]);
        repository.write_bytes("latin", b"caff\xe8 e t\xe8\nt\xe8\nperch\xe9\n");
        repository.write("dos", "1\r\ntwo\r\nthree\r\n");
        let editor = Editor::on(&repository);
        editor.press("S-<tab>");
        editor.go("+perché");
        editor.press("C-<space> s");
        let staged = repository.git(&["cat-file", "blob", ":latin"]);
        assert_eq!(staged, "caff\u{fffd}\nt\u{fffd}\nperch\u{fffd}\n");
        assert_eq!(repository.git(&["cat-file", "-s", ":latin"]).trim(), "16");
        editor.go("+three");
        editor.press("C-<space> s");
        assert_eq!(repository.staged("dos"), "1\r\n2\r\nthree\r\n");
        // A signature is in the first line of a diff, and not of the buffer.
        repository.write("signed", "\u{feff}1\n2\n");
        repository.git(&["add", "signed"]);
        repository.write("signed", "\u{feff}one\nzwei\n");
        editor.press("g");
        editor.go("modified   signed");
        editor.press("<tab>");
        editor.go("+zwei");
        editor.press("C-<space> s");
        assert_eq!(repository.staged("signed"), "\u{feff}1\n2\nzwei\n");
        editor.go("+\u{feff}one");
        editor.press("k y");
        assert_eq!(repository.read("signed"), "\u{feff}1\n2\nzwei\n");
    }

    #[test]
    fn an_untracked_file_is_staged_whole_or_a_line_at_a_time() {
        let repository = Repository::new("untracked", &[]);
        repository.write("a", "1\n2\n");
        repository.write("dir/b", "x\n");
        let editor = Editor::on(&repository);
        editor.press("<tab>");
        editor.go("+2");
        editor.press("C-<space> s");
        assert_eq!(repository.staged("a"), "2\n");
        editor.go("untracked  dir/");
        editor.press("s");
        assert_eq!(repository.status(), ["AM a", "A  dir/b"]);
    }

    #[test]
    fn everything_is_staged_and_unstaged_after_asking() {
        let repository = Repository::new("all", &[("a", "1\n"), ("b", "1\n"), ("c", "1\n")]);
        repository.write("a", "2\n");
        repository.remove("b");
        repository.write("new", "x\n");
        let editor = Editor::on(&repository);
        editor.press("S");
        assert_eq!(repository.status(), ["M  a", "D  b", "?? new"]);
        repository.write("c", "2\n");
        editor.press("g U");
        assert_eq!(
            editor.question(),
            "Unstage everything? What is staged now will not be told apart. (y or n)"
        );
        editor.press("n");
        assert_eq!(repository.status(), ["M  a", "D  b", " M c", "?? new"]);
        editor.press("U y");
        assert_eq!(repository.status(), [" M a", " D b", " M c", "?? new"]);
    }

    #[test]
    fn a_file_renamed_and_then_changed_goes_by_the_name_it_has() {
        let text = numbered(12, &[]);
        let repository = Repository::new("moved", &[("old", &text)]);
        repository.git(&["mv", "old", "new"]);
        repository.write("new", &format!("{text}more\n"));
        let editor = Editor::on(&repository);
        assert_eq!(repository.status(), ["RM old -> new"]);
        editor.go("modified   new");
        editor.press("k");
        assert_eq!(editor.question(), "Throw away the changes of new? (y or n)");
        editor.press("y");
        assert_eq!(repository.read("new"), text);
        assert_eq!(repository.status(), ["R  old -> new"]);
        repository.write("new", &format!("{text}again\n"));
        editor.press("g");
        editor.go("modified   new");
        editor.press("s");
        assert_eq!(repository.staged("new"), format!("{text}again\n"));
        // What is staged is about the name it had too.
        editor.go("renamed    old -> new");
        editor.press("u");
        assert_eq!(repository.status(), [" D old", "?? new"]);
        // A renaming that is not staged yet is staged and thrown away whole.
        repository.git(&["add", "-N", "new"]);
        editor.press("g");
        editor.go("renamed    old -> new");
        editor.press("k y");
        assert_eq!(repository.read("old"), text);
        assert!(!repository.path("new").exists());
        assert!(repository.status().is_empty());
    }

    #[test]
    fn a_file_with_changes_not_saved_is_saved_first_when_that_is_wanted() {
        let repository = Repository::new("unsaved", &[("a", "1\n")]);
        repository.write("a", "2\n");
        let editor = Editor::new();
        editor.run(&format!("(find-file \"{}\")", repository.lisp("a")));
        editor.press("3 C-x g");
        assert_eq!(editor.lines()[1], "Not saved: a");
        editor.press("s");
        assert_eq!(editor.question(), "Save a first? (y or n)");
        editor.press("y");
        assert_eq!(repository.staged("a"), "32\n");
        assert_eq!(editor.lines()[1], "");
    }

    #[test]
    fn a_file_that_cannot_be_saved_is_not_staged_and_the_reason_is_said() {
        let repository = Repository::new("save-fails", &[("d/a", "1\n")]);
        let editor = Editor::on(&repository);
        editor.run(&format!("(find-file \"{}\")", repository.lisp("d/a")));
        editor.press("x");
        std::fs::remove_dir_all(repository.path("d")).expect("the directory removed");
        let status = repository.buffer("git");
        editor.run(&format!("(switch-to-buffer \"{status}\")"));
        editor.press("g");
        editor.go("deleted ");
        editor.press("s y");
        // As the file has gone, saving it asks too.
        editor.answer("yes");
        let (said, path) = (editor.echo(), repository.lisp("d/a"));
        assert!(
            said.starts_with(&format!("Cannot save {path}: ")) && said.contains(": nothing was "),
            "{said}"
        );
        assert_eq!(repository.status(), [" D d/a"]);
    }

    #[test]
    fn a_file_in_conflict_is_settled_by_staging_it() {
        let repository = Repository::new("conflict", &[("a", "1\n")]);
        repository.git(&["checkout", "-q", "-b", "other"]);
        repository.commit("Theirs", &[("a", "2\n")]);
        repository.git(&["checkout", "-q", "main"]);
        repository.commit("Ours", &[("a", "3\n")]);
        assert!(!repository.try_git(&["merge", "other"]).0);
        let editor = Editor::on(&repository);
        assert_eq!(
            editor.lines()[1..5],
            [
                "Merging:   Merge branch 'other'",
                "",
                "Conflicts (1)",
                "both modified   a"
            ]
        );
        editor.press("s");
        assert_eq!(
            editor.question(),
            "a still has the marks of a conflict: stage it as it is? (y or n)"
        );
        editor.press("n");
        assert_eq!(repository.status(), ["UU a"]);
        // Whatever is left of them.
        repository.write("a", "4\n>>>>>>> other\n");
        editor.press("s n");
        assert_eq!(repository.status(), ["UU a"]);
        // As one of the two versions has it, there is nothing to see.
        repository.write("a", "3\n");
        editor.press("g <tab>");
        assert_eq!(
            editor.lines()[5],
            "@@ nothing different from both versions @@"
        );
        repository.write("a", "4\n");
        editor.press("s");
        assert_eq!(repository.status(), ["M  a"]);
    }

    /// A repository in the middle of a merge, with "a" changed on both sides
    /// and a file that each side has deleted and the other changed.
    fn merging(name: &str) -> Repository {
        let files = [("a", "1\n"), ("no-mine", "1\n"), ("no-theirs", "1\n")];
        let repository = Repository::new(name, &files);
        repository.git(&["checkout", "-q", "-b", "other"]);
        repository.remove("no-theirs");
        repository.commit("Theirs", &[("a", "2\n"), ("no-mine", "2\n")]);
        repository.git(&["checkout", "-q", "main"]);
        repository.remove("no-mine");
        repository.commit("Ours", &[("a", "3\n"), ("no-theirs", "3\n")]);
        assert!(!repository.try_git(&["merge", "other"]).0);
        assert_eq!(repository.status(), ["UU a", "DU no-mine", "UD no-theirs"]);
        repository
    }

    #[test]
    fn a_file_in_conflict_is_visited_where_its_first_conflict_is() {
        let repository = merging("conflict-visit");
        let marked = repository.read("a");
        repository.write("a", &format!("0\n{marked}{marked}"));
        let editor = Editor::on(&repository);
        editor.load(&["compare", "conflicts"]);
        editor.go("both modified");
        editor.press("<ret>");
        assert_eq!(editor.line(), "<<<<<<< HEAD");
        assert_eq!(
            editor.offer(),
            "Conflict 1 of 2  (u HEAD, l other, a both, n next, p previous)"
        );
        // Shown beside, the keys are still of the status.
        editor.press("<down> <down>");
        editor.run(&format!(
            "(switch-to-buffer \"{}\")",
            repository.buffer("git")
        ));
        editor.press("o");
        assert_eq!(editor.offer(), "");
        assert_eq!(editor.line(), "both modified   a");
        assert_eq!(
            editor.printed("(with-current-buffer \"a\" 'line-number-at-point)"),
            "2"
        );
    }

    #[test]
    fn one_version_of_a_file_in_conflict_is_chosen_whole() {
        for (key, side, text) in [("o", "ours", "3\n"), ("t", "theirs", "2\n")] {
            let repository = merging(&format!("conflict-{side}"));
            let editor = Editor::on(&repository);
            editor.run(&format!("(find-file \"{}\")", repository.lisp("a")));
            editor.press("x");
            editor.run(&format!(
                "(switch-to-buffer \"{}\")",
                repository.buffer("git")
            ));
            editor.go("both modified");
            editor.press("k");
            assert_eq!(
                editor.question(),
                "a, both modified: which version stays, all of it? \
                 (o Ours, t Theirs, b Both, in conflict again)"
            );
            editor.press(key);
            assert_eq!(editor.echo(), format!("a is now {side}, and staged"));
            assert_eq!(repository.staged("a"), text);
            // The buffer reads it again, whatever it had.
            assert_eq!(editor.text("a"), text);
        }
    }

    #[test]
    fn a_side_that_has_deleted_the_file_in_conflict_takes_it_away() {
        let repository = merging("conflict-deleted");
        let editor = Editor::on(&repository);
        editor.go("deleted by them");
        editor.press("k");
        assert_eq!(
            editor.question(),
            "no-theirs, deleted by them: which version stays, all of it? \
             (o Ours, t Theirs, deleted)"
        );
        editor.press("t");
        assert_eq!(editor.echo(), "no-theirs is deleted, and staged");
        assert_eq!(repository.status(), ["UU a", "DU no-mine", "D  no-theirs"]);
        assert!(!repository.path("no-theirs").exists());
        // All those of the section, each as that side has it.
        editor.go("Conflicts");
        editor.press("k");
        assert_eq!(
            editor.question(),
            "2 files, in conflict: which version stays, all of it? \
             (o Ours, t Theirs, b Both, in conflict again)"
        );
        editor.press("o");
        assert_eq!(editor.echo(), "2 files are now ours, and staged");
        // What is as in the last commit is not said.
        assert_eq!(repository.status(), ["D  no-theirs"]);
        assert!(!repository.path("no-mine").exists());
        assert_eq!(repository.read("a"), "3\n");
    }

    #[test]
    fn the_version_of_a_submodule_in_conflict_is_its_commit() {
        let inside = Repository::new("conflict-inside", &[("x", "1\n")]);
        for (branch, text) in [("left", "2\n"), ("right", "3\n")] {
            inside.git(&["checkout", "-q", "-b", branch, "main"]);
            inside.commit(branch, &[("x", text)]);
        }
        inside.git(&["checkout", "-q", "main"]);
        let repository = Repository::new("conflict-module", &[("a", "1\n")]);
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
        repository.commit("Lib", &[]);
        let at = |branch: &str| {
            repository.git(&["-C", "lib", "checkout", "-q", &format!("origin/{branch}")]);
            repository.commit(branch, &[]);
        };
        repository.git(&["checkout", "-q", "-b", "other"]);
        at("right");
        repository.git(&["checkout", "-q", "main"]);
        at("left");
        assert!(!repository.try_git(&["merge", "other"]).0);
        assert_eq!(repository.status(), ["UU lib"]);
        let editor = Editor::on(&repository);
        editor.go("both modified   lib (submodule)");
        editor.press("k");
        assert_eq!(
            editor.question(),
            "lib, both modified: which version stays, all of it? (o Ours, t Theirs)"
        );
        editor.press("t");
        assert_eq!(editor.echo(), "lib is now theirs, and staged");
        let staged = repository.git(&["rev-parse", ":lib"]);
        assert_eq!(staged, inside.git(&["rev-parse", "right"]));
        // Its files are where they were: git submodule update brings them there.
        assert_eq!(repository.read("lib/x"), "2\n");
        assert_eq!(repository.status(), ["MM lib"]);
        editor.go("modified   lib (submodule: other commits)");
    }

    #[test]
    fn a_conflict_settled_badly_is_put_back() {
        let repository = merging("conflict-again");
        // What git itself writes: the names the merge gave the two sides since
        // git 2.98, and `ours` and `theirs` before.
        repository.git(&["checkout", "-q", "--merge", "--", "a"]);
        let marked = repository.read("a");
        assert!(marked.starts_with("<<<<<<< "), "{marked}");
        repository.write("a", "neither\n");
        let editor = Editor::on(&repository);
        editor.go("both modified");
        editor.press("k b");
        assert_eq!(repository.read("a"), marked);
        assert_eq!(repository.status()[0], "UU a");
    }

    // -----------------------------------------------------------------------
    // The patch of the lines chosen
    // -----------------------------------------------------------------------

    /// Applies PATCH to TEXT as the format says and nothing else: each hunk at
    /// the very line it names, with the lines it says are there.
    fn apply(text: &str, patch: &str) -> String {
        let lines = |text: &str| -> Vec<String> {
            text.split_inclusive('\n').map(str::to_string).collect()
        };
        let there = lines(text);
        let (mut made, mut at) = (Vec::new(), 0);
        let mut rows = patch
            .lines()
            .skip_while(|row| !row.starts_with("@@"))
            .peekable();
        while let Some(header) = rows.next() {
            let numbers: Vec<usize> = header
                .split(|c: char| !c.is_ascii_digit())
                .filter(|part| !part.is_empty())
                .map(|part| part.parse().expect("a number"))
                .collect();
            let ranges = header.split("@@").nth(1).expect("the ranges");
            let pair = |sign: char| {
                let range = ranges.split(sign).nth(1).expect("a range");
                let mut parts = range.split_whitespace().next().expect("a range").split(',');
                let line: usize = parts.next().expect("a line").parse().expect("a line");
                let count = parts.next().map_or(1, |n| n.parse().expect("a count"));
                (line, count)
            };
            assert!(numbers.len() >= 2, "{header}");
            let ((old, old_count), (new, new_count)) = (pair('-'), pair('+'));
            let start = if old_count == 0 { old } else { old - 1 };
            made.extend_from_slice(&there[at..start]);
            assert_eq!(
                made.len(),
                if new_count == 0 { new } else { new - 1 },
                "{patch}"
            );
            at = start;
            let (from, before) = (at, made.len());
            while at - from < old_count || made.len() - before < new_count {
                let row = rows.next().expect("a line of the hunk");
                let bare = rows.next_if(|next| next.starts_with('\\')).is_some();
                let line = format!("{}{}", &row[1..], if bare { "" } else { "\n" });
                if !row.starts_with('+') {
                    assert_eq!(there[at], line, "{patch}");
                    at += 1;
                }
                if !row.starts_with('-') {
                    made.push(line);
                }
            }
        }
        made.extend_from_slice(&there[at..]);
        // A line with no newline is the last.
        assert!(
            made.iter().rev().skip(1).all(|line| line.ends_with('\n')),
            "{patch}"
        );
        made.concat()
    }

    /// Returns what is left of a text where the rows FROM to TO of DIFF, the
    /// lines of its only hunk, are what is wanted of the side SIGN names, and
    /// the others of the other.
    fn chosen(diff: &[&str], from: usize, to: usize, sign: char) -> String {
        let mut lines: Vec<(String, bool)> = Vec::new();
        for (at, row) in diff.iter().enumerate() {
            // The note under a line that has no newline goes with it.
            let bare = diff.get(at + 1).is_some_and(|next| next.starts_with('\\'));
            let wanted = match row.chars().next() {
                Some(' ') => true,
                Some('\\') => false,
                Some(c) => (c == sign) == (from <= at + usize::from(bare) && at <= to),
                None => panic!("an empty row"),
            };
            if wanted {
                lines.push((row[1..].to_string(), bare));
            }
        }
        let last = lines.len();
        lines
            .into_iter()
            .enumerate()
            .map(|(at, (line, bare))| line + if bare && at + 1 == last { "" } else { "\n" })
            .collect()
    }

    #[test]
    fn a_patch_has_the_lines_chosen_and_nothing_else() {
        let editor = Editor::new();
        for (old, new) in [
            ("1\n2\n3\n4\n5\n", "1\ntwo\nand half\n3\n5\nsix\n"),
            ("1\n2\n3", "1\n2\nthree\n"),
            ("1\n2\n3\n", "one\n2\n3"),
            ("1\n2", "1\n2\n3"),
            ("1\n2\n3", "3"),
            ("1", "2"),
            ("1\n2\n", "3\n4\n5\n6"),
            ("-- a\n++ b\n\n", "\n++ b\n-- c\n@@ d\n"),
        ] {
            for (name, text) in [("old", old), ("new", new)] {
                editor.run(&format!("(diff--fill \"{name}\" {text:?})"));
            }
            editor.run(
                r#"(setq my-file
                         (car (git--parse-diff
                               (concat "diff --git a/f b/f\n" (diff-text "old" "new" "a/f" "b/f")))))
                   (setq my-hunks (mapcar (lambda (hunk) (git--hunk-down hunk 1))
                                          (plist-get my-file :hunks)))
                   (setq my-pairs
                         (with-current-buffer (diff--fill "body" (plist-get my-file :body))
                           (lambda () (diff--entries my-hunks))))"#,
            );
            let LispExp::String(body) = editor.run("(plist-get my-file :body)") else {
                panic!("no body");
            };
            let diff: Vec<&str> = body.lines().skip(1).collect();
            for from in 0..diff.len() {
                for to in from..diff.len() {
                    for (sign, text, reverse) in [('+', old, "nil"), ('-', new, "t")] {
                        let patch = editor.run(&format!(
                            "(git--patch my-file my-pairs {} {} {reverse})",
                            from + 2,
                            to + 2
                        ));
                        let wanted = chosen(&diff, from, to, sign);
                        let made = match &patch {
                            LispExp::String(patch) if reverse == "nil" => apply(text, patch),
                            LispExp::String(patch) => apply(text, &reversed(patch)),
                            _ => text.to_string(),
                        };
                        assert_eq!(made, wanted, "rows {from} to {to} of {body}, {reverse}");
                    }
                }
            }
        }
    }

    /// Returns PATCH the other way round, as git apply --reverse reads it.
    fn reversed(patch: &str) -> String {
        let mut rows: Vec<String> = Vec::new();
        for row in patch.lines().skip_while(|row| !row.starts_with("@@")) {
            rows.push(match row.chars().next() {
                Some('@') => {
                    let parts: Vec<&str> = row.split(' ').collect();
                    format!("@@ -{} +{} @@", &parts[2][1..], &parts[1][1..])
                }
                Some('+') => format!("-{}", &row[1..]),
                Some('-') => format!("+{}", &row[1..]),
                _ => row.to_string(),
            });
        }
        rows.join("\n") + "\n"
    }

    // -----------------------------------------------------------------------
    // Throwing away
    // -----------------------------------------------------------------------

    #[test]
    fn a_hunk_thrown_away_comes_back_with_an_undo_in_its_file() {
        let repository = two_hunks("throw");
        let changed = repository.read("notes");
        let editor = Editor::on(&repository);
        editor.press("<tab> n k");
        assert_eq!(repository.read("notes"), numbered(30, &[(20, "twenty\n")]));
        assert_eq!(
            editor.echo(),
            "Taken out of notes: an undo there brings it back"
        );
        assert_eq!(editor.line(), "@@ -17,7 +17,7 @@ line 16");
        editor.press("k");
        assert!(repository.status().is_empty());
        editor.run(r#"(switch-to-buffer "notes")"#);
        editor.press("C-/ C-/ C-x C-s");
        assert_eq!(repository.read("notes"), changed);
    }

    #[test]
    fn hunks_thrown_away_one_key_after_the_other_go_one_by_one() {
        let names = ["a", "b", "c"];
        let repository = Repository::new("throwquick", &names.map(|name| (name, "1\n")));
        for name in names {
            repository.write(name, "2\n");
        }
        let editor = Editor::on(&repository);
        editor.press("S-<tab> n");
        // What comes after a hunk is its file, and then the next one's hunk.
        editor.press_quickly("k n n k");
        assert_eq!(repository.status(), [" M c"]);
        assert_eq!(editor.line(), "modified   c");
    }

    #[test]
    fn what_is_thrown_away_leaves_the_rest_of_a_buffer_not_saved_alone() {
        let repository = two_hunks("throwown");
        let editor = Editor::new();
        editor.run(&format!("(find-file \"{}\")", repository.lisp("notes")));
        editor.press("M-> e n d C-x g");
        editor.go("modified");
        editor.press("<tab> n k");
        assert_eq!(
            editor.echo(),
            "Taken out of notes, which has other changes to save"
        );
        assert_eq!(
            editor.text("notes"),
            format!("{}end", numbered(30, &[(20, "twenty\n")]))
        );
        assert_eq!(
            repository.read("notes"),
            numbered(30, &[(2, "two\n"), (20, "twenty\n")])
        );
    }

    #[test]
    fn a_file_is_thrown_away_after_asking() {
        let repository = Repository::new("throwfile", &[("a", "1\n"), ("b", "1\n")]);
        repository.write("a", "2\n");
        repository.remove("b");
        repository.write("dir/new", "x\n");
        let editor = Editor::new();
        editor.run(&format!("(find-file \"{}\")", repository.lisp("a")));
        editor.press("C-x g");
        assert_eq!(editor.line(), "modified   a");
        editor.press("k");
        assert_eq!(editor.question(), "Throw away the changes of a? (y or n)");
        editor.press("n");
        assert_eq!(repository.read("a"), "2\n");
        editor.press("k y");
        assert_eq!(
            (repository.read("a"), editor.text("a")),
            ("1\n".into(), "1\n".into())
        );
        assert_eq!(editor.line(), "deleted    b");
        editor.press("k y");
        assert_eq!(repository.read("b"), "1\n");
        // Git has no copy of a file it does not track: it takes a whole yes.
        editor.go("untracked");
        editor.press("k");
        assert_eq!(
            editor.question(),
            "Delete dir/, which git has no copy of? (yes or no)"
        );
        editor.answer("yes");
        assert!(repository.status().is_empty());
    }

    #[test]
    fn a_file_git_has_only_the_name_of_takes_a_whole_yes() {
        let repository = Repository::new("throwname", &[("a", "1\n")]);
        repository.write("a", "2\n");
        repository.write("new", "x\n");
        repository.git(&["add", "-N", "new"]);
        let editor = Editor::on(&repository);
        editor.go("new file   new");
        editor.press("k");
        assert_eq!(
            editor.question(),
            "Delete new, which git has no copy of? (yes or no)"
        );
        editor.answer("no");
        assert_eq!(repository.read("new"), "x\n");
        editor.go("Unstaged");
        editor.press("k");
        assert_eq!(
            editor.question(),
            "Throw away the changes of 2 files, and delete those git has no copy of? (yes or no)"
        );
        editor.answer("yes");
        assert_eq!(repository.read("a"), "1\n");
        assert!(!repository.path("new").exists());
        assert!(repository.status().is_empty());
    }

    #[test]
    fn a_file_does_not_come_back_over_what_is_in_its_place() {
        let repository = Repository::new("throwover", &[("a", "1\n"), ("dir/b", "1\n")]);
        repository.remove("a");
        repository.write("a/mine", "x\n");
        std::fs::remove_dir_all(repository.path("dir")).unwrap();
        repository.write("dir", "y\n");
        let editor = Editor::on(&repository);
        for (file, there) in [("a", "a/"), ("dir/b", "dir")] {
            editor.go(&format!("deleted    {file}"));
            editor.press("k");
            assert_eq!(
                editor.echo(),
                format!("{there} is in the way, and would be lost: move it first")
            );
        }
        assert_eq!(repository.read("a/mine"), "x\n");
        assert_eq!(repository.read("dir"), "y\n");
        // Only that it is gone is staged, not what is there now.
        editor.go("deleted    a");
        editor.press("s");
        assert_eq!(repository.status(), ["D  a", " D dir/b", "?? a/", "?? dir"]);
    }

    #[test]
    fn what_is_left_of_a_directory_is_said() {
        let repository = Repository::new("throwleft", &[(".gitignore", "*.o\n")]);
        repository.write("dir/a", "x\n");
        repository.write("dir/a.o", "x\n");
        let editor = Editor::on(&repository);
        editor.go("untracked  dir/");
        editor.press("k");
        editor.answer("yes");
        assert_eq!(
            editor.echo(),
            "Still there: dir/, with a repository inside, or files git leaves out"
        );
        assert!(!repository.path("dir/a").exists());
        assert_eq!(repository.read("dir/a.o"), "x\n");
    }

    #[test]
    fn what_is_staged_is_not_thrown_away() {
        let repository = Repository::new("throwstaged", &[("a", "1\n")]);
        repository.write("a", "2\n");
        repository.git(&["add", "a"]);
        let editor = Editor::on(&repository);
        editor.go("modified");
        editor.press("k");
        assert_eq!(
            editor.echo(),
            "Unstage it first: only what is not staged is thrown away"
        );
        assert_eq!(repository.status(), ["M  a"]);
    }

    // -----------------------------------------------------------------------
    // Staying up to date
    // -----------------------------------------------------------------------

    #[test]
    fn a_file_saved_is_in_the_status_at_once_and_point_stays_on_its_line() {
        let repository = two_hunks("saved");
        let editor = Editor::on(&repository);
        editor.press("<tab>");
        editor.go("+twenty");
        editor.press("o");
        assert_eq!(
            editor.printed("(mapcar 'window-buffer (window-list))"),
            format!("(\"{}\" \"notes\")", repository.buffer("git"))
        );
        editor.press("C-x o");
        assert_eq!(editor.line(), "twenty");
        editor.press("M-< z <ret> C-x C-s C-x o");
        assert_eq!(editor.line(), "+twenty");
        assert_eq!(editor.lines()[4..6], ["@@ -1,5 +1,6 @@", "+z"]);
    }

    #[test]
    fn a_status_no_window_shows_is_read_when_one_does() {
        let repository = Repository::new("stale", &[("a", "1\n"), ("b", "1\n")]);
        let editor = Editor::on(&repository);
        let status = repository.buffer("git");
        editor.run(&format!("(find-file \"{}\")", repository.lisp("a")));
        editor.press("2 C-x C-s");
        let last = "Nothing has changed since the last commit";
        assert!(editor.text(&status).contains(last));
        editor.run(&format!("(switch-to-buffer \"{status}\")"));
        assert!(!editor.text(&status).contains(last));
        assert!(editor.text(&status).contains("modified   a"));
    }

    #[test]
    fn the_status_is_read_again_when_the_editor_comes_back() {
        let repository = Repository::new("back", &[("a", "1\n")]);
        let editor = Editor::on(&repository);
        repository.write("a", "2\n");
        editor.run("(run-hook-with-args \"after-focus-change-functions\" nil)");
        assert!(!editor.lines().contains(&"modified   a".to_string()));
        editor.run("(run-hook-with-args \"after-focus-change-functions\" t)");
        assert!(editor.lines().contains(&"modified   a".to_string()));
    }

    #[test]
    fn the_status_is_read_again_after_a_shell_is_left() {
        let repository = Repository::new("shell", &[("a", "1\n")]);
        let editor = Editor::on(&repository);
        let status = repository.buffer("git");
        let last = |text: &str| editor.text(&status).contains(text);
        for mode in ["eshell-mode", "term-mode"] {
            editor.run(&format!("(buffer-create \"{mode}\" :mode '{mode})"));
        }
        // To another window, and to another buffer in the same one.
        editor.run("(display-buffer-beside \"eshell-mode\" t)");
        repository.write("a", "2\n");
        assert!(!last("modified   a"));
        editor.press("C-x o");
        assert!(last("modified   a"));
        editor.run("(switch-to-buffer \"term-mode\")");
        repository.git(&["commit", "-qam", "Two"]);
        assert!(!last("Two"));
        editor.run(&format!("(switch-to-buffer \"{status}\")"));
        assert!(last("Two"));
    }

    #[cfg(unix)]
    #[test]
    fn what_git_has_changed_on_another_machine_is_asked_there_again() {
        let repository = Repository::new("far", &[("a", "1\n")]);
        repository.git(&["switch", "-q", "-c", "other"]);
        repository.commit("Two", &[("a", "2\n")]);
        repository.git(&["switch", "-q", "main"]);
        repository.commit("Three", &[("a", "3\n")]);
        repository.try_git(&["merge", "-q", "other"]);
        let editor = Editor::new();
        // For longer than the test lasts, what the machine has said is kept.
        editor.run("(setq remote-cache-ttl 60)");
        let _dev = editor.connect();
        editor.run(&format!(
            "(with-directory \"/ssh:dev:{}\" 'git-status)",
            repository.lisp("")
        ));
        let merging = || {
            editor
                .lines()
                .iter()
                .any(|line| line.starts_with("Merging:"))
        };
        assert!(merging(), "{:#?}", editor.lines());
        editor.press("!");
        editor.answer("merge --abort");
        assert!(!merging(), "{:#?}", editor.lines());
        // By what is not of the editor, and g reads it.
        repository.try_git(&["merge", "-q", "other"]);
        editor.press("g");
        assert!(merging(), "{:#?}", editor.lines());
    }

    // -----------------------------------------------------------------------
    // Going to the files, and any other command
    // -----------------------------------------------------------------------

    #[test]
    fn return_goes_to_the_line_of_the_file() {
        let repository = two_hunks("visit");
        let editor = Editor::on(&repository);
        editor.press("<tab>");
        editor.go("+twenty");
        editor.press("<ret>");
        assert_eq!(
            editor.printed("(list (current-buffer) (line-number-at-point))"),
            "(\"notes\" 20)"
        );
        // C-x g goes back to what is said of the file, and q to the file.
        editor.press("C-x g");
        assert_eq!(editor.line(), "modified   notes");
        editor.press("q");
        assert_eq!(editor.printed("(current-buffer)"), "\"notes\"");
    }

    #[test]
    fn a_file_is_left_out_by_the_pattern_one_says() {
        let repository = Repository::new("ignore", &[("logs/kept", "1\n"), (".gitignore", "*.o")]);
        for name in ["logs/a.log", "logs/b.log", "odd [1].txt", "c.tmp"] {
            repository.write(name, "1\n");
        }
        let editor = Editor::on(&repository);
        editor.go("untracked  logs/a.log");
        editor.press("i");
        assert_eq!(editor.question(), "Leave out (default /logs/a.log):");
        assert_eq!(
            editor.printed("(mapcar 'car (minibuffer-candidates \"\"))"),
            "(\"/logs/a.log\" \"a.log\" \"*.log\" \"/logs/\")"
        );
        editor.answer("*.log");
        assert_eq!(editor.echo(), "Left out: *.log, by .gitignore");
        // The last line had no newline.
        assert_eq!(repository.read(".gitignore"), "*.o\n*.log\n");
        assert_eq!(
            repository.status(),
            [" M .gitignore", "?? c.tmp", "?? \"odd [1].txt\""]
        );
        // The buffer it was written in is gone, as it was not there before.
        assert_eq!(editor.printed("(get-file-buffer \".gitignore\")"), "nil");
        // Where only this copy has it; and what stands for others for itself.
        editor.go("untracked  odd [1].txt");
        editor.press("C-u i <ret>");
        assert_eq!(repository.status(), [" M .gitignore", "?? c.tmp"]);
        assert!(
            repository
                .read(".git/info/exclude")
                .ends_with("\n/odd \\[1].txt\n")
        );
        editor.go("modified   .gitignore");
        editor.press("i");
        assert_eq!(
            editor.echo(),
            "Only a file git does not track can be left out"
        );
    }

    #[test]
    fn more_than_one_file_is_left_out_each_by_its_name() {
        let repository = Repository::new("ignore-all", &[("a", "1\n")]);
        for name in ["b", "c", "dir/d"] {
            repository.write(name, "1\n");
        }
        let editor = Editor::on(&repository);
        editor.go("Untracked (3)");
        editor.press("i");
        assert_eq!(
            editor.question(),
            "Have git leave out 3 files, each by its name? (y or n)"
        );
        editor.press("y");
        assert_eq!(repository.read(".gitignore"), "/b\n/c\n/dir/\n");
        assert_eq!(repository.status(), ["?? .gitignore"]);
        // It is there already, and has changes of one's own: those stay there.
        repository.write("e", "1\n");
        editor.run(&format!(
            "(find-file \"{}\")",
            repository.lisp(".gitignore")
        ));
        editor.press("#");
        editor.run("(git-status)");
        editor.go("untracked  e");
        editor.press("i <ret>");
        assert_eq!(
            editor.echo(),
            "Written in .gitignore, which has changes to save"
        );
        assert_eq!(editor.text(".gitignore"), "/b\n/c\n/dir/\n#\n/e\n");
        assert_eq!(repository.read(".gitignore"), "/b\n/c\n/dir/\n");
    }

    #[test]
    fn a_command_typed_is_run_at_the_top_and_what_it_says_shown() {
        let repository = Repository::new("typed", &[("a file", "1\n"), ("dir/b", "1\n")]);
        let editor = Editor::on(&repository);
        editor.press("!");
        editor.answer("log --format='%s  %an' -1");
        let output = repository.buffer("git-output");
        assert_eq!(
            editor.text(&output),
            "\n$ git log '--format=%s  %an' -1\nFirst  Ada\n\n".trim_start()
        );
        assert_eq!(editor.printed("(length (window-list))"), "2");
        // The files a window shows are read again.
        repository.write("a file", "2\n");
        editor.run(&format!("(find-file \"{}\")", repository.lisp("a file")));
        editor.run("(git-command)");
        editor.answer("checkout -- \"a file\"");
        assert_eq!(editor.text("a file"), "1\n");
        assert_eq!(editor.printed("(length (window-list))"), "1");
        // The quotes and the backslashes of a shell.
        editor.run("(git-command)");
        editor.answer("commit --allow-empty -m \"Say \\\"no\\\" to it\"");
        assert_eq!(
            repository.git(&["log", "-1", "--format=%s"]),
            "Say \"no\" to it\n"
        );
    }

    #[test]
    fn what_went_wrong_is_said_in_a_line_and_the_rest_shown() {
        let repository = Repository::new("wrong", &[("a", "1\n")]);
        let editor = Editor::on(&repository);
        editor.press("!");
        editor.answer("checkout nowhere");
        assert!(
            editor.echo().starts_with("git checkout: "),
            "{}",
            editor.echo()
        );
        assert!(editor.echo().contains("'nowhere'"), "{}", editor.echo());
        editor.press("!");
        editor.answer("commit -m x");
        assert_eq!(
            editor.printed("(length (window-list))"),
            "2",
            "{}",
            editor.echo()
        );
        assert!(
            editor
                .text(&repository.buffer("git-output"))
                .contains("-- ended with code 1")
        );
    }

    #[test]
    fn where_there_is_no_repository_one_is_offered() {
        let repository = Repository::new("init", &[]);
        std::fs::remove_dir_all(repository.path(".git")).expect("no repository");
        repository.write("a", "x\n");
        let editor = Editor::new();
        editor.run(&format!("(find-file \"{}\")", repository.lisp("a")));
        editor.press("C-x g");
        assert!(
            editor
                .question()
                .starts_with("There is no repository here: make one in "),
            "{}",
            editor.question()
        );
        editor.press("y");
        assert_eq!(editor.line(), "untracked  a");
        assert!(repository.path(".git/HEAD").exists());
    }

    #[test]
    fn the_status_of_a_project_is_shown_and_offered_when_going_to_another() {
        let [here, there] = ["here", "there"].map(|name| {
            let repository = Repository::new(&format!("project-{name}"), &[("a", "1\n")]);
            repository.write("a", "2\n");
            repository
        });
        let editor = Editor::new();
        editor.load(&["shell", "compile", "occur", "eshell", "project"]);
        editor.run(&format!("(find-file \"{}\")", here.lisp("a")));
        editor.press("C-x p v");
        assert_eq!(
            editor.printed("(current-buffer)"),
            format!("{:?}", here.buffer("git"))
        );
        editor.run(&format!("(find-file \"{}\")", there.lisp("a")));
        editor.press("C-x p p");
        editor.answer(&here.lisp(""));
        editor.press("v");
        assert_eq!(
            editor.printed("(current-buffer)"),
            format!("{:?}", here.buffer("git"))
        );
        assert_eq!(editor.line(), "modified   a");
    }

    #[test]
    fn a_program_that_is_not_there_is_said_and_nothing_waits_for_it() {
        let repository = Repository::new("noprogram", &[("a", "1\n")]);
        repository.write("a", "2\n");
        let editor = Editor::on(&repository);
        editor.run(r#"(setq git-program "rsedit-no-such-git")"#);
        editor.press("s");
        assert!(
            editor.echo().contains("rsedit-no-such-git"),
            "{}",
            editor.echo()
        );
        editor.run(r#"(setq git-program "git")"#);
        editor.press("s");
        assert_eq!(repository.status(), ["M  a"]);
    }
}
