//! `git-commit.lisp`: the message of a commit written in a buffer, what is
//! shown with it, and the last commit changed.
//!
//! Design: `doc/architettura-editor.typ, <mod-git-commit>`.
#[cfg(test)]
mod tests {
    use crate::tests::git_support::{Editor, Repository};

    /// An editor that shows the status of REPOSITORY, with the module.
    fn on(repository: &Repository) -> Editor {
        let editor = Editor::new();
        editor.load(&["compare", "git-diff", "fill", "git-commit"]);
        editor.run(&format!(
            r#"(with-directory "{}" 'git-status)"#,
            repository.lisp("")
        ));
        editor
    }

    /// A repository with a commit, one file staged and another not.
    fn half_staged(name: &str) -> Repository {
        let repository = Repository::new(name, &[("a", "1\n"), ("b", "1\n")]);
        repository.write("a", "2\n");
        repository.write("b", "2\n");
        repository.git(&["add", "a"]);
        repository
    }

    /// Types TEXT where point is.
    fn write(editor: &Editor, text: &str) {
        let keys: Vec<String> = text
            .chars()
            .map(|c| match c {
                ' ' => "<space>".to_string(),
                '\n' => "<ret>".to_string(),
                c => c.to_string(),
            })
            .collect();
        editor.press(&keys.join(" "));
    }

    fn buffer(editor: &Editor) -> String {
        editor.ctx.get_current_buffer_name()
    }

    /// The buffers the windows show, in order.
    fn windows(editor: &Editor) -> String {
        editor.printed("(mapcar 'window-buffer (window-list))")
    }

    /// The messages of the last COUNT commits, without what git adds to them.
    fn messages(repository: &Repository, count: usize) -> Vec<String> {
        repository
            .git(&["log", &format!("-{count}"), "--format=%B%x00"])
            .split('\0')
            .map(|text| text.trim().to_string())
            .filter(|text| !text.is_empty())
            .collect()
    }

    /// The line over the message, which is not in the buffer.
    fn heading(editor: &Editor) -> String {
        editor.printed("(caar (virtual-text-at (point-min)))")
    }

    #[test]
    fn what_is_staged_is_committed_with_the_message_written_in_a_buffer() {
        let repository = half_staged("c-plain");
        let editor = on(&repository);
        editor.press("c c");
        let (message, staged) = (
            repository.buffer("git-commit"),
            repository.buffer("git-to-commit"),
        );
        assert_eq!(buffer(&editor), message);
        assert_eq!(windows(&editor), format!("(\"{staged}\" \"{message}\")"));
        assert!(editor.text(&staged).starts_with("Changes staged\n"));
        assert_eq!(heading(&editor), "\"A commit of what is staged on main\"");
        write(&editor, "Two\n\nBecause.");
        editor.press("C-c C-c");
        assert_eq!(messages(&repository, 1), ["Two\n\nBecause."]);
        assert_eq!(repository.git(&["show", "HEAD:a"]), "2\n");
        assert_eq!(repository.status(), [" M b"]);
        assert_eq!(
            editor.echo(),
            format!("[main {}] Two", repository.hash("HEAD"))
        );
        // Everything is as it was before, and the status is up to date.
        assert_eq!(
            windows(&editor),
            format!("(\"{}\")", repository.buffer("git"))
        );
        assert!(editor.lines()[0].ends_with(" Two"));
        assert_eq!(
            editor.printed(
                "(seq-filter (lambda (name) (string-search \"commit\" name)) (all-buffer-names))"
            ),
            "nil"
        );
    }

    #[test]
    fn a_message_given_up_is_there_for_the_next_commit() {
        let repository = half_staged("c-given-up");
        let editor = on(&repository);
        editor.press("c c");
        write(&editor, "Not yet");
        editor.press("C-c C-k");
        assert_eq!(
            editor.echo(),
            "No commit: M-p in the next one brings this message back"
        );
        assert_eq!(messages(&repository, 5), ["First"]);
        assert_eq!(repository.status(), ["M  a", " M b"]);
        assert_eq!(
            windows(&editor),
            format!("(\"{}\")", repository.buffer("git"))
        );
        editor.press("c c");
        write(&editor, "What I type");
        editor.press("M-p");
        assert_eq!(
            (editor.lines(), editor.echo()),
            (vec!["Not yet".into()], "Message 1 of 2".into())
        );
        editor.press("M-p");
        assert_eq!(editor.lines(), ["First"]);
        editor.press("M-p");
        assert_eq!(editor.echo(), "No earlier message");
        editor.press("M-n M-n");
        assert_eq!(
            (editor.lines(), editor.echo()),
            (vec!["What I type".into()], "What you were writing".into())
        );
        // One whose buffer is killed is kept too.
        editor.run("(kill-buffer)");
        assert_eq!(
            editor.printed("(mapcar 'cadr (git-commit--kept))"),
            "(\"What I type\" \"Not yet\")"
        );
    }

    #[test]
    fn a_message_being_written_is_gone_back_to() {
        let repository = half_staged("c-again");
        let editor = on(&repository);
        editor.press("c c");
        write(&editor, "Half a mess");
        editor.press("C-x o c c");
        assert_eq!(
            (buffer(&editor), editor.lines()),
            (repository.buffer("git-commit"), vec!["Half a mess".into()])
        );
        assert!(editor.echo().starts_with("This one first"));
        editor.press("C-e");
        write(&editor, "age");
        editor.press("C-c C-c");
        assert_eq!(messages(&repository, 1), ["Half a message"]);
    }

    #[test]
    fn with_nothing_staged_everything_changed_is_offered() {
        let repository = Repository::new("c-all", &[("a", "1\n"), ("gone", "1\n")]);
        repository.write("a", "2\n");
        repository.remove("gone");
        repository.write("new", "1\n");
        let editor = on(&repository);
        editor.press("c c");
        assert_eq!(
            editor.question(),
            "Nothing is staged: commit every change of the files git tracks? (y or n)"
        );
        editor.press("n");
        assert_eq!(buffer(&editor), repository.buffer("git"));
        editor.press("c c y");
        assert_eq!(
            heading(&editor),
            "\"A commit of everything changed on main\""
        );
        // Given up, it leaves nothing staged.
        editor.press("C-c C-k");
        assert_eq!(repository.status(), [" M a", " D gone", "?? new"]);
        editor.press("c c y");
        write(&editor, "All");
        editor.press("C-c C-c");
        assert_eq!(repository.status(), ["?? new"]);
        editor.press("c c");
        assert_eq!(
            editor.echo(),
            "Nothing has changed in the files git tracks: s in C-x g stages new ones"
        );
    }

    #[test]
    fn changes_not_saved_go_in_a_commit_of_everything() {
        let repository = Repository::new("c-unsaved", &[("a", "1\n")]);
        let editor = on(&repository);
        editor.run(&format!("(find-file \"{}\")", repository.lisp("a")));
        editor.press("x");
        editor.run("(git-commit)");
        editor.press("y");
        write(&editor, "Saved");
        editor.press("C-c C-c");
        assert_eq!(repository.git(&["show", "HEAD:a"]), "x1\n");
        assert_eq!(buffer(&editor), "a");
    }

    #[test]
    fn the_first_commit_is_made_as_any_other() {
        let repository = Repository::new("c-first", &[]);
        repository.git(&["checkout", "-q", "--orphan", "fresh"]);
        repository.write("a", "1\n");
        repository.git(&["add", "a"]);
        let editor = on(&repository);
        editor.press("c a");
        assert_eq!(editor.echo(), "There is no commit to change yet");
        editor.press("c c");
        assert!(
            editor
                .text(&repository.buffer("git-to-commit"))
                .ends_with("+1\n")
        );
        write(&editor, "The first");
        editor.press("C-c C-c");
        assert_eq!(messages(&repository, 5), ["The first"]);
        editor.press("c a");
        assert_eq!(editor.lines(), ["The first"]);
        editor.press("C-e");
        write(&editor, " of all");
        editor.press("C-c C-c");
        assert_eq!(messages(&repository, 5), ["The first of all"]);
    }

    #[test]
    fn everything_changed_can_be_the_first_commit_too() {
        let repository = Repository::new("c-first-all", &[]);
        repository.git(&["checkout", "-q", "--orphan", "fresh"]);
        repository.write("a", "1\n");
        repository.git(&["add", "-N", "a"]);
        let editor = on(&repository);
        editor.press("c c y");
        // There is nothing to show it compared with, which is no failure.
        assert!(editor.echo().starts_with("C-c C-c makes the commit"));
        write(&editor, "The first");
        editor.press("C-c C-c");
        assert_eq!(messages(&repository, 5), ["The first"]);
        assert_eq!(repository.status(), [""; 0]);
    }

    #[test]
    fn a_message_is_wanted_and_what_git_would_leave_out_is_none() {
        let repository = half_staged("c-blank");
        let editor = on(&repository);
        editor.press("c c");
        write(&editor, "\n# only a comment\n");
        editor.press("C-c C-c");
        assert_eq!(editor.echo(), "A commit wants a message");
        editor.press("C-c C-k");
        assert_eq!(messages(&repository, 5), ["First"]);
    }

    // -----------------------------------------------------------------------
    // What a message is like
    // -----------------------------------------------------------------------

    #[test]
    fn the_body_is_broken_as_it_is_typed_and_the_subject_is_marked() {
        let repository = half_staged("c-fill");
        let editor = on(&repository);
        editor.press("c c");
        let long = "word ".repeat(16);
        write(&editor, &long);
        assert_eq!(editor.lines(), [long.as_str()]);
        let marked = || -> Vec<String> {
            let name = repository.buffer("git-commit");
            editor
                .ctx
                .with_buffer(&name, |b| {
                    let all: Vec<char> = b.text.to_string().chars().collect();
                    let marks = b.overlays.iter();
                    let marks = marks.filter(|o| &*o.category == "git-commit");
                    marks
                        .map(|o| all[o.start..o.end].iter().collect())
                        .collect()
                })
                .expect("the message")
        };
        assert_eq!(marked(), ["rd word "]);
        write(&editor, "\n\n");
        write(&editor, long.trim_end());
        write(&editor, " ");
        let lines = editor.lines();
        assert_eq!(lines.len(), 4, "{lines:#?}");
        assert!(
            lines[2].len() <= 72 && lines[3].trim_end() == "word word",
            "{lines:#?}"
        );
        // Without a line between them, git takes the two for one subject.
        editor.press("M-< C-k");
        write(&editor, "Short");
        assert!(marked().is_empty(), "{:?}", marked());
        editor.press("C-n C-d");
        assert_eq!(marked(), [lines[2].as_str()]);
        // The heading stays over the first line.
        assert_eq!(heading(&editor), "\"A commit of what is staged on main\"");
    }

    #[test]
    fn a_template_begins_the_message_and_its_comments_are_left_out() {
        let repository = half_staged("c-template");
        repository.write("template", "Subject\n\n# Say why.\n");
        repository.git(&["config", "commit.template", "template"]);
        let editor = on(&repository);
        editor.press("c c");
        assert_eq!(editor.lines(), ["Subject", "", "# Say why."]);
        editor.press("C-c C-c");
        assert_eq!(messages(&repository, 1), ["Subject"]);
    }

    #[test]
    fn a_message_of_git_itself_is_saved_as_a_file() {
        let repository = half_staged("c-file");
        repository.write("COMMIT_EDITMSG", "Subject\n");
        let editor = on(&repository);
        editor.run(r#"(add-auto-mode "COMMIT_EDITMSG$" 'git-commit-mode)"#);
        editor.run(&format!(
            "(find-file \"{}\")",
            repository.lisp("COMMIT_EDITMSG")
        ));
        write(&editor, "The ");
        editor.press("C-c C-c");
        assert_eq!(repository.read("COMMIT_EDITMSG"), "The Subject\n");
        assert_eq!(
            editor.echo(),
            "Saved: git goes on once this editor is left, with C-x C-c"
        );
        editor.press("C-c C-k");
        assert_eq!(
            editor.echo(),
            "Empty this file and save it, and git gives its commit up"
        );
        editor.run("(buffer-create \"plain\" 'git-commit-mode)");
        editor.run("(switch-to-buffer \"plain\")");
        for keys in ["C-c C-k", "C-c C-c", "M-p"] {
            editor.press(keys);
            assert_eq!(editor.echo(), "No commit is made from this buffer");
        }
    }

    // -----------------------------------------------------------------------
    // The last commit
    // -----------------------------------------------------------------------

    #[test]
    fn the_last_commit_is_made_again_with_what_is_staged() {
        let repository = half_staged("c-amend");
        repository.commit("Second", &[("c", "1\n")]);
        repository.git(&["reset", "-q", "HEAD~1", "--", "."]);
        repository.git(&["reset", "-q"]);
        repository.write("c", "2\n");
        repository.git(&["add", "c"]);
        let before = repository.hash("HEAD");
        let editor = on(&repository);
        editor.press("c a");
        assert_eq!(
            heading(&editor),
            format!("\"The last commit, {before} on main, with what is staged\"")
        );
        // What it is to change is all of it, not only what is staged.
        let shown = editor.text(&repository.buffer("git-to-commit"));
        assert!(
            shown.starts_with("Changes the last commit will have\n"),
            "{shown}"
        );
        assert!(
            shown.contains("+++ b/a\n") && shown.ends_with("+2\n"),
            "{shown}"
        );
        assert_eq!(editor.lines(), ["Second"]);
        editor.press("C-e");
        write(&editor, " try");
        editor.press("C-c C-c");
        assert_eq!(messages(&repository, 5), ["Second try", "First"]);
        assert_eq!(repository.git(&["show", "HEAD:c"]), "2\n");
        editor.press("c a C-c C-k");
        assert_eq!(editor.echo(), "The last commit is as it was");
    }

    #[test]
    fn a_message_is_changed_and_nothing_else() {
        let repository = half_staged("c-reword");
        let editor = on(&repository);
        editor.press("c w M-d");
        write(&editor, "Beginning");
        editor.press("C-c C-c");
        assert_eq!(messages(&repository, 5), ["Beginning"]);
        assert_eq!(repository.status(), ["M  a", " M b"]);
        assert_eq!(repository.git(&["show", "HEAD:a"]), "1\n");
    }

    #[test]
    fn what_is_staged_is_added_to_the_last_commit_at_once() {
        let repository = half_staged("c-extend");
        let editor = on(&repository);
        editor.press("c e");
        assert_eq!(messages(&repository, 5), ["First"]);
        assert_eq!(repository.git(&["show", "HEAD:a"]), "2\n");
        assert_eq!(repository.status(), [" M b"]);
        editor.press("c e y");
        assert_eq!(repository.status(), Vec::<String>::new());
    }

    #[test]
    fn a_commit_that_was_pushed_is_changed_only_after_asking() {
        let repository = half_staged("c-pushed");
        repository.git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
        let editor = on(&repository);
        for keys in ["c a", "c w", "c e"] {
            editor.press(keys);
            assert_eq!(
                editor.question(),
                "origin/main has the last commit already: change it all the same? (y or n)"
            );
            editor.press("n");
            assert_eq!(buffer(&editor), repository.buffer("git"));
        }
        editor.press("c e y");
        assert_eq!(repository.git(&["show", "HEAD:a"]), "2\n");
        // A new one asks nothing.
        repository.git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
        repository.git(&["add", "b"]);
        editor.press("c c");
        assert_eq!(buffer(&editor), repository.buffer("git-commit"));
    }

    #[test]
    fn a_correction_names_the_commit_it_is_of() {
        let repository = half_staged("c-fixup");
        repository.git(&["commit", "-qm", "Second"]);
        let editor = on(&repository);
        editor.press("c f");
        assert_eq!(editor.echo(), "No commit on this line to correct");
        editor.go(&format!("{} First", repository.hash("HEAD~1")));
        editor.press("c f y");
        assert_eq!(
            messages(&repository, 5),
            ["fixup! First", "Second", "First"]
        );
        assert_eq!(repository.status(), Vec::<String>::new());
    }

    // -----------------------------------------------------------------------
    // What goes wrong, and what git is in the middle of
    // -----------------------------------------------------------------------

    /// Has git run SCRIPT before each commit of REPOSITORY.
    fn hook(repository: &Repository, script: &str) {
        use std::os::unix::fs::PermissionsExt;
        let hooks = repository.lisp(".git/hooks");
        repository.git(&["config", "core.hooksPath", &hooks]);
        repository.write(".git/hooks/pre-commit", &format!("#!/bin/sh\n{script}\n"));
        std::fs::set_permissions(
            repository.path(".git/hooks/pre-commit"),
            std::fs::Permissions::from_mode(0o755),
        )
        .unwrap();
    }

    #[test]
    fn a_hook_reads_its_own_patterns_as_anywhere_else() {
        let repository = Repository::new("c-hook-paths", &[("a.txt", "1\n")]);
        hook(
            &repository,
            "test -z \"$(git diff --cached --name-only -- '*.txt')\"",
        );
        repository.write("a.txt", "2\n");
        repository.git(&["add", "a.txt"]);
        let editor = on(&repository);
        editor.press("c c");
        write(&editor, "Two");
        editor.press("C-c C-c");
        assert_eq!(messages(&repository, 5), ["First"]);
    }

    #[test]
    fn a_hook_that_refuses_leaves_the_message_there() {
        let repository = half_staged("c-hook");
        hook(
            &repository,
            "echo 'one is wrong'\necho 'and two' >&2\nexit 1",
        );
        let editor = on(&repository);
        editor.press("c c");
        write(&editor, "Two");
        editor.press("C-c C-c");
        assert_eq!(editor.echo(), "git commit: and two");
        assert!(windows(&editor).contains(&repository.buffer("git-output")));
        assert_eq!(buffer(&editor), repository.buffer("git-commit"));
        assert_eq!(messages(&repository, 5), ["First"]);
        // It can be written on, and made without asking the hook.
        write(&editor, " of them");
        editor.press("C-u C-c C-c");
        assert_eq!(messages(&repository, 1), ["Two of them"]);
        assert_eq!(
            windows(&editor),
            format!("(\"{}\")", repository.buffer("git"))
        );
    }

    #[test]
    fn a_merge_is_committed_once_its_conflicts_are_settled() {
        let repository = Repository::new("c-merge", &[("a", "1\n")]);
        repository.git(&["checkout", "-q", "-b", "topic"]);
        repository.commit("Topic", &[("a", "topic\n")]);
        repository.git(&["checkout", "-q", "main"]);
        repository.commit("Main", &[("a", "main\n")]);
        repository.try_git(&["merge", "-q", "topic"]);
        let editor = on(&repository);
        editor.press("c c");
        assert_eq!(
            editor.echo(),
            "In conflict still: a. Settle it, and stage it with s"
        );
        // Settled as it was here, it leaves nothing staged: a merge all the same.
        repository.write("a", "main\n");
        editor.press("g");
        editor.go("both modified");
        editor.press("s c c");
        assert_eq!(heading(&editor), "\"The commit of this merge on main\"");
        assert_eq!(editor.lines()[0], "Merge branch 'topic'");
        editor.press("C-c C-c");
        assert_eq!(messages(&repository, 1), ["Merge branch 'topic'"]);
        assert_eq!(
            repository
                .git(&["rev-list", "--count", "--merges", "HEAD"])
                .trim(),
            "1"
        );
    }

    #[test]
    fn what_every_commit_is_given_is_a_choice() {
        let repository = half_staged("c-arguments");
        let editor = on(&repository);
        editor.run("(setq git-commit-arguments '(\"--signoff\") git-commit-show-diff nil)");
        editor.press("c c");
        assert_eq!(
            windows(&editor),
            format!(
                "(\"{}\" \"{}\")",
                repository.buffer("git"),
                repository.buffer("git-commit")
            )
        );
        write(&editor, "Signed");
        editor.press("C-c C-c");
        assert_eq!(
            messages(&repository, 1),
            ["Signed\n\nSigned-off-by: Ada <ada@example.com>"]
        );
    }

    #[test]
    fn a_message_is_kept_from_one_run_to_the_next() {
        let repository = half_staged("c-run");
        let editor = on(&repository);
        editor.press("c c");
        write(&editor, "Half");
        // The session is about to be written: the editor may be ending.
        editor.run("(run-hooks \"before-session-save-hook\")");
        assert_eq!(
            editor.printed("(mapcar 'cadr (session-value 'git-commit-messages))"),
            "(\"Half\")"
        );
    }
}
