//! `git-branch.lisp`: branches, stashes, what comes from and goes to another
//! repository, and what goes on after a conflict.
//!
//! Design: `doc/architettura-editor.typ, <mod-git-branch>`.
#[cfg(test)]
mod tests {
    use crate::tests::git_support::{Editor, Repository};

    /// An editor that shows the status of REPOSITORY, with the module.
    fn on(repository: &Repository) -> Editor {
        let editor = Editor::new();
        editor.load(&["compare", "git-diff", "git-branch"]);
        editor.run(&format!(
            r#"(with-directory "{}" 'git-status)"#,
            repository.lisp("")
        ));
        editor
    }

    /// A repository that shares its branch main with another through a third,
    /// and the other: its commits are to be pulled.
    fn shared(name: &str, files: &[(&str, &str)]) -> (Repository, Repository) {
        let repository = Repository::new(name, files);
        let other = Repository::new(&format!("{name}-other"), &[]);
        let bare = repository.path(".git/shared");
        let bare = bare.to_str().expect("a name");
        repository.git(&["init", "-q", "--bare", "-b", "main", bare]);
        repository.git(&["remote", "add", "origin", bare]);
        repository.git(&["push", "-q", "-u", "origin", "main"]);
        other.git(&["remote", "add", "origin", bare]);
        other.git(&["fetch", "-q"]);
        other.git(&["reset", "-q", "--hard", "origin/main"]);
        other.git(&["branch", "-q", "--set-upstream-to=origin/main"]);
        (repository, other)
    }

    impl Repository {
        /// The branch it is on; empty on none.
        fn branch(&self) -> String {
            self.git(&["branch", "--show-current"]).trim().to_string()
        }

        /// The subjects of its commits, the last one first.
        fn log(&self) -> Vec<String> {
            let said = self.git(&["log", "--topo-order", "--format=%s"]);
            said.lines().map(str::to_string).collect()
        }

        /// The names of its branches, those of other repositories too.
        fn branches(&self) -> Vec<String> {
            let said = self.git(&["for-each-ref", "--format=%(refname)", "refs"]);
            let names = said.lines().filter(|name| !name.contains("stash"));
            names
                .map(|name| name.trim_start_matches("refs/").to_string())
                .collect()
        }
    }

    // -----------------------------------------------------------------------
    // Branches
    // -----------------------------------------------------------------------

    #[test]
    fn a_branch_is_gone_to_and_an_empty_answer_goes_back() {
        let repository = Repository::new("b-switch", &[("a", "1\n")]);
        repository.git(&["branch", "topic"]);
        repository.write("new", "1\n");
        let editor = on(&repository);
        editor.press("b b");
        editor.answer("topic");
        assert_eq!(
            (editor.echo(), repository.branch()),
            ("On topic now".into(), "topic".into())
        );
        assert!(editor.lines()[0].starts_with("Head:      topic  "));
        editor.press("b b");
        assert_eq!(editor.question(), "Go to branch (default main):");
        editor.press("<ret>");
        assert_eq!(repository.branch(), "main");
    }

    #[test]
    fn what_is_typed_before_git_has_said_the_branches_is_the_answer() {
        let repository = Repository::new("b-ahead", &[("a", "1\n"), ("k", "1\n")]);
        repository.git(&["branch", "k"]);
        repository.write("k", "2\n");
        let editor = on(&repository);
        editor.press_quickly("b b k <ret>");
        editor.settle();
        assert_eq!(repository.branch(), "k");
        assert_eq!(repository.status(), [" M k"]);
    }

    #[test]
    fn a_branch_that_is_no_more_is_not_offered() {
        let repository = Repository::new("b-before", &[("a", "1\n")]);
        repository.git(&["switch", "-q", "-c", "topic/one"]);
        repository.git(&["switch", "-q", "main"]);
        let editor = on(&repository);
        editor.press("b b");
        assert_eq!(editor.question(), "Go to branch (default topic/one):");
        editor.press("C-g");
        repository.git(&["pack-refs", "--all"]);
        editor.press("b b");
        assert_eq!(editor.question(), "Go to branch (default topic/one):");
        editor.press("C-g");
        // Nor is a commit one was at on no branch, or the branch one is on.
        repository.git(&["branch", "-q", "work"]);
        repository.git(&["switch", "-q", "work"]);
        repository.git(&["switch", "-q", "main"]);
        repository.git(&["branch", "-q", "-D", "topic/one"]);
        repository.git(&["switch", "-q", "--detach", "main"]);
        repository.git(&["switch", "-q", "main"]);
        repository.git(&["switch", "-q", "main"]);
        editor.press("b b");
        assert_eq!(editor.question(), "Go to branch (default work):");
        editor.press("C-g");
        repository.git(&["branch", "-q", "-D", "work"]);
        editor.press("b b");
        assert_eq!(editor.question(), "Go to branch:");
    }

    #[test]
    fn a_branch_of_another_repository_is_made_here_to_follow_it() {
        let (repository, other) = shared("b-track", &[("a", "1\n")]);
        other.git(&["switch", "-q", "-c", "topic"]);
        other.commit("Topic", &[("a", "2\n")]);
        other.git(&["push", "-q", "-u", "origin", "topic"]);
        repository.git(&["fetch", "-q"]);
        let editor = on(&repository);
        editor.press("b b");
        assert_eq!(
            editor.printed("(mapcar 'car (minibuffer-candidates \"\"))"),
            "(\"origin/topic\")"
        );
        editor.answer("origin/topic");
        assert_eq!(editor.echo(), "On topic now, which follows origin/topic");
        assert_eq!(repository.branch(), "topic");
        assert_eq!(repository.log(), ["Topic", "First"]);
    }

    #[test]
    fn a_name_that_is_no_branch_is_a_commit_or_a_new_one() {
        let repository = Repository::new("b-other", &[("a", "1\n")]);
        repository.git(&["tag", "v1"]);
        repository.commit("Second", &[("a", "2\n")]);
        let editor = on(&repository);
        editor.press("b b");
        editor.answer("v1");
        assert_eq!(
            editor.question(),
            "v1 is not a branch here: go to its commit, on no branch? (y or n)"
        );
        editor.press("y");
        assert_eq!(
            (repository.branch(), repository.log()),
            (String::new(), vec!["First".into()])
        );
        // What is committed there is in no branch, and is not left unsaid.
        repository.commit("Loose", &[("a", "3\n")]);
        editor.press("b b");
        editor.answer("main");
        assert_eq!(
            editor.question(),
            "1 commit here is in no branch: leave it? (b c makes a branch) (yes or no)"
        );
        editor.answer("no");
        assert_eq!(repository.log()[0], "Loose");
        editor.press("b b");
        editor.answer("kept here");
        assert_eq!(
            editor.question(),
            "There is no branch kept-here: make it here? (y or n)"
        );
        editor.press("y");
        assert_eq!(repository.branch(), "kept-here");
        editor.press("b b");
        editor.answer("main");
        assert_eq!(repository.branch(), "main");
    }

    #[test]
    fn changes_in_the_way_stop_it_and_are_said() {
        let repository = Repository::new("b-way", &[("a", "1\n")]);
        repository.git(&["switch", "-q", "-c", "topic"]);
        repository.commit("Topic", &[("a", "2\n")]);
        repository.git(&["switch", "-q", "main"]);
        repository.write("a", "3\n");
        let editor = on(&repository);
        editor.press("b b");
        editor.answer("topic");
        assert_eq!(repository.branch(), "main");
        assert!(
            editor.echo().starts_with("git switch: Your local changes"),
            "{}",
            editor.echo()
        );
        assert!(
            editor
                .text(&repository.buffer("git-output"))
                .contains("\ta\n")
        );
    }

    #[test]
    fn a_branch_is_made_with_the_changes_there_are() {
        let repository = Repository::new("b-create", &[("a", "1\n")]);
        repository.git(&["tag", "v1"]);
        repository.commit("Second", &[("b", "1\n")]);
        repository.write("a", "2\n");
        let editor = on(&repository);
        editor.press("b c");
        editor.answer("my work");
        assert_eq!(editor.echo(), "On my-work now, a new branch");
        assert_eq!(
            (repository.branch(), repository.status()),
            ("my-work".into(), vec![" M a".into()])
        );
        // Or from any other commit.
        editor.press("C-u b c");
        assert_eq!(editor.question(), "New branch from:");
        editor.answer("v1");
        assert_eq!(editor.question(), "New branch from v1:");
        editor.answer("old");
        assert_eq!(repository.log(), ["First"]);
    }

    #[test]
    fn a_branch_takes_another_name() {
        let repository = Repository::new("b-rename", &[("a", "1\n")]);
        let editor = on(&repository);
        editor.press("b m");
        assert_eq!(editor.question(), "New name of main:");
        editor.press("C-a C-k");
        editor.answer("trunk");
        assert_eq!(editor.echo(), "main is called trunk now");
        assert_eq!(repository.branch(), "trunk");
        assert!(editor.lines()[0].starts_with("Head:      trunk  "));
    }

    #[test]
    fn deleting_a_branch_asks_only_when_something_would_be_lost() {
        let repository = Repository::new("b-delete", &[("a", "1\n")]);
        repository.git(&["branch", "merged"]);
        repository.git(&["switch", "-q", "-c", "topic"]);
        repository.commit("One", &[("a", "2\n")]);
        repository.commit("Two", &[("a", "3\n")]);
        repository.git(&["switch", "-q", "main"]);
        let editor = on(&repository);
        editor.press("b k");
        editor.answer("merged");
        assert!(
            editor.echo().starts_with("Deleted branch merged"),
            "{}",
            editor.echo()
        );
        editor.press("b k");
        editor.answer("topic");
        assert_eq!(
            editor.question(),
            "topic has 2 commits that are in no other: delete it? (yes or no)"
        );
        editor.answer("no");
        assert_eq!(repository.branches(), ["heads/main", "heads/topic"]);
        editor.press("b k");
        editor.answer("topic");
        editor.answer("yes");
        assert_eq!(repository.branches(), ["heads/main"]);
        for (name, said) in [
            ("main", "You are on main: go to another branch first"),
            ("nowhere", "There is no branch nowhere"),
        ] {
            editor.press("b k");
            editor.answer(name);
            assert_eq!(editor.echo(), said);
        }
    }

    #[test]
    fn a_branch_of_another_repository_is_deleted_there() {
        let (repository, other) = shared("b-delete-there", &[("a", "1\n")]);
        repository.git(&["push", "-q", "origin", "main:topic"]);
        let editor = on(&repository);
        editor.press("b k");
        editor.answer("origin/topic");
        assert_eq!(
            editor.question(),
            "Delete topic in origin, for all who use it? (yes or no)"
        );
        editor.answer("yes");
        assert_eq!(editor.echo(), "Deleted origin/topic");
        other.git(&["fetch", "-q"]);
        assert!(
            !other
                .branches()
                .contains(&"remotes/origin/topic".to_string())
        );
    }

    // -----------------------------------------------------------------------
    // Stashes
    // -----------------------------------------------------------------------

    #[test]
    fn changes_are_put_aside_and_brought_back_staged_as_they_were() {
        let repository = Repository::new("b-stash", &[("a", "1\n"), ("b", "1\n")]);
        repository.write("a", "2\n");
        repository.git(&["add", "a"]);
        repository.write("b", "2\n");
        repository.write("new", "1\n");
        let editor = on(&repository);
        editor.press("z z");
        editor.answer("half done");
        assert_eq!(editor.echo(), "Put aside: z p brings it back");
        assert_eq!(repository.status(), ["?? new"]);
        editor.go("stash@{0} On main: half done");
        editor.press("z z <ret>");
        assert_eq!(
            editor.echo(),
            "Only files git does not track have changed: C-u puts them aside too"
        );
        editor.press("C-u z z <ret>");
        assert_eq!(repository.status(), Vec::<String>::new());
        editor.press("z z <ret>");
        assert_eq!(editor.echo(), "Nothing has changed since the last commit");
        // The one on the line, or the last.
        editor.go("stash@{1} On main: half done");
        editor.press("z a");
        assert_eq!(repository.status(), ["M  a", " M b"]);
        assert_eq!(
            editor.echo(),
            "Back, and still on the list: On main: half done"
        );
        repository.git(&["reset", "-q", "--hard"]);
        editor.press("g");
        editor.go("Head:");
        editor.press("z p");
        assert_eq!(repository.status(), ["?? new"]);
        assert_eq!(repository.git(&["stash", "list"]).lines().count(), 1);
    }

    #[test]
    fn a_stash_in_conflict_stays_on_the_list() {
        let repository = Repository::new("b-stash-conflict", &[("a", "1\n")]);
        repository.write("a", "2\n");
        let editor = on(&repository);
        editor.press("z z <ret>");
        repository.commit("Second", &[("a", "3\n")]);
        editor.press("g z p");
        assert_eq!(editor.echo(), "a is in conflict: settle it, stage with s");
        assert_eq!(repository.status(), ["UU a"]);
        assert_eq!(repository.git(&["stash", "list"]).lines().count(), 1);
        // Point is where there is something to do.
        assert_eq!(
            editor.printed("(plist-get (git--item) :section)"),
            "conflicts"
        );
    }

    #[test]
    fn a_stash_is_thrown_away_by_the_key_that_throws_away() {
        let repository = Repository::new("b-stash-drop", &[("a", "1\n")]);
        repository.write("a", "2\n");
        repository.git(&["stash", "push", "-q", "-m", "one"]);
        repository.write("a", "3\n");
        repository.git(&["stash", "push", "-q", "-m", "two"]);
        let editor = on(&repository);
        editor.go("stash@{1}");
        editor.press("k");
        assert_eq!(
            editor.question(),
            "Throw away stash@{1}, On main: one? (y or n)"
        );
        // Another arrives meanwhile: the names change, the stash does not.
        editor.press("y");
        assert_eq!(
            repository.git(&["stash", "list", "--format=%gs"]),
            "On main: two\n"
        );
        assert!(
            editor.echo().starts_with("Dropped stash@{1} ("),
            "{}",
            editor.echo()
        );
    }

    // -----------------------------------------------------------------------
    // Other repositories
    // -----------------------------------------------------------------------

    #[test]
    fn what_is_new_there_is_read_and_then_pulled() {
        let (repository, other) = shared("b-pull", &[("a", "1\n")]);
        let editor = on(&repository);
        editor.press("F F");
        assert_eq!(
            editor.echo(),
            "Nothing to pull: there is nothing new in origin/main"
        );
        other.commit("Theirs", &[("a", "2\n")]);
        other.git(&["push", "-q"]);
        editor.press("f f");
        assert_eq!(editor.echo(), "Fetched: 1 commit to pull from origin/main");
        assert_eq!(repository.log(), ["First"]);
        assert!(editor.lines()[1].ends_with("origin/main, 1 to pull"));
        editor.run(&format!("(find-file \"{}\")", repository.lisp("a")));
        editor.run("(git-pull)");
        assert_eq!(editor.echo(), "Pulled 1 commit of origin/main");
        assert_eq!(repository.log(), ["Theirs", "First"]);
        // A file on the screen is read again.
        assert_eq!(editor.text("a"), "2\n");
    }

    #[test]
    fn two_branches_that_have_gone_on_are_put_together_as_one_says() {
        for (name, keys, log) in [
            ("b-rebase", "F F r", vec!["Mine", "Theirs", "First"]),
            (
                "b-merge",
                "F F m",
                vec![
                    "Merge remote-tracking branch 'origin/main'",
                    "Theirs",
                    "Mine",
                    "First",
                ],
            ),
            ("b-left", "F F l", vec!["Mine", "First"]),
            ("b-rebase-key", "F r", vec!["Mine", "Theirs", "First"]),
            (
                "b-merge-key",
                "F m",
                vec![
                    "Merge remote-tracking branch 'origin/main'",
                    "Theirs",
                    "Mine",
                    "First",
                ],
            ),
        ] {
            let (repository, other) = shared(name, &[("a", "1\n"), ("b", "1\n"), ("c", "1\n")]);
            other.commit("Theirs", &[("a", "2\n")]);
            other.git(&["push", "-q"]);
            repository.commit("Mine", &[("b", "2\n")]);
            // What is not committed is not in the way.
            repository.write("c", "2\n");
            let editor = on(&repository);
            let mut keys = keys.splitn(3, ' ');
            let (pull, how) = (
                format!("{} {}", keys.next().unwrap(), keys.next().unwrap()),
                keys.next(),
            );
            editor.press(&pull);
            if let Some(how) = how {
                assert_eq!(
                    editor.question(),
                    "main and origin/main have both gone on, by 1 commit and by 1: how to put them \
                     together? (r Rebase mine on top, m Merge, l Leave them)"
                );
                editor.press(how);
            }
            let mut found = repository.log();
            found.sort();
            let mut log: Vec<String> = log.iter().map(|s| s.to_string()).collect();
            log.sort();
            assert_eq!(found, log, "{name}");
            assert_eq!(repository.status(), [" M c"], "{name}");
        }
    }

    #[test]
    fn a_pull_does_what_the_settings_of_git_say() {
        for (name, setting, value, linear) in [
            ("b-set-rebase", "pull.rebase", "true", true),
            ("b-set-merge", "pull.rebase", "false", false),
            ("b-set-branch", "branch.main.rebase", "true", true),
            ("b-set-ff", "pull.ff", "false", false),
        ] {
            let (repository, other) = shared(name, &[("a", "1\n"), ("b", "1\n")]);
            other.commit("Theirs", &[("a", "2\n")]);
            other.git(&["push", "-q"]);
            repository.commit("Mine", &[("b", "2\n")]);
            repository.git(&["config", setting, value]);
            let editor = on(&repository);
            editor.press("F F");
            assert_eq!(editor.echo(), "Pulled 1 commit of origin/main", "{name}");
            let merges = repository.git(&["rev-list", "--count", "--merges", "HEAD"]);
            assert_eq!(merges.trim() == "0", linear, "{name}");
        }
        // The one nearest to the repository counts, git's last.
        let (repository, other) = shared("b-set-last", &[("a", "1\n"), ("b", "1\n")]);
        other.commit("Theirs", &[("a", "2\n")]);
        other.git(&["push", "-q"]);
        repository.commit("Mine", &[("b", "2\n")]);
        repository.git(&["config", "--add", "pull.rebase", "false"]);
        repository.git(&["config", "--add", "pull.rebase", "true"]);
        let editor = on(&repository);
        editor.press("F F");
        assert_eq!(repository.log(), ["Mine", "Theirs", "First"]);
        let (repository, other) = shared("b-set-only", &[("a", "1\n"), ("b", "1\n")]);
        other.commit("Theirs", &[("a", "2\n")]);
        other.git(&["push", "-q"]);
        repository.commit("Mine", &[("b", "2\n")]);
        repository.git(&["config", "pull.ff", "only"]);
        let editor = on(&repository);
        editor.press("F F");
        assert_eq!(
            editor.echo(),
            "Both main and origin/main have gone on: F r or F m"
        );
    }

    #[test]
    fn a_branch_that_follows_none_is_asked_for_one() {
        let (repository, _other) = shared("b-follow", &[("a", "1\n")]);
        repository.git(&["branch", "-q", "--unset-upstream"]);
        let editor = on(&repository);
        editor.press("F F");
        assert_eq!(editor.question(), "main follows no branch. Pull from:");
        editor.answer("origin/main");
        assert_eq!(
            editor.echo(),
            "Nothing to pull: there is nothing new in origin/main"
        );
        editor.press("b u");
        editor.answer("no-such");
        assert_eq!(editor.echo(), "There is no branch no-such");
    }

    #[test]
    fn commits_are_pushed_and_a_new_branch_is_followed() {
        let (repository, _other) = shared("b-push", &[("a", "1\n")]);
        repository.commit("Mine", &[("a", "2\n")]);
        let editor = on(&repository);
        editor.press("P P");
        assert_eq!(editor.echo(), "Pushed main to origin/main");
        assert_eq!(repository.hash("origin/main"), repository.hash("main"));
        editor.press("P P");
        assert_eq!(editor.echo(), "Nothing to push: origin/main has all of it");
        editor.press("b c");
        editor.answer("topic");
        editor.press("P P");
        assert_eq!(editor.echo(), "Pushed topic to origin/topic");
        assert_eq!(editor.lines()[1], "Upstream:  origin/topic");
    }

    #[test]
    fn a_push_that_others_have_come_before_says_what_to_do() {
        let (repository, other) = shared("b-refused", &[("a", "1\n"), ("b", "1\n")]);
        other.commit("Theirs", &[("a", "2\n")]);
        other.git(&["push", "-q"]);
        repository.commit("Mine", &[("b", "2\n")]);
        let editor = on(&repository);
        editor.press("P P");
        let said = "origin/main has commits that are not here: F F brings them, P f puts these in their place";
        assert_eq!(editor.echo(), said);
        editor.press("f f P P");
        assert_eq!(editor.echo(), said);
        editor.press("F r P P");
        assert_eq!(editor.echo(), "Pushed main to origin/main");
    }

    #[test]
    fn a_branch_of_another_name_is_asked_about() {
        let (repository, _other) = shared("b-names", &[("a", "1\n")]);
        repository.git(&["switch", "-q", "-c", "fix", "--track", "origin/main"]);
        repository.commit("Fix", &[("a", "2\n")]);
        let editor = on(&repository);
        editor.press("P P");
        assert_eq!(
            editor.question(),
            "fix follows origin/main, which has another name. Push it where? \
             (t To origin/main, a As origin/fix, n Nowhere)"
        );
        editor.press("a");
        assert_eq!(editor.echo(), "Pushed fix to origin/fix");
        repository.git(&["branch", "-q", "--set-upstream-to=origin/main"]);
        editor.press("P P t");
        assert_eq!(editor.echo(), "Pushed fix to origin/main");
        assert_eq!(repository.hash("origin/main"), repository.hash("fix"));
    }

    #[test]
    fn a_push_goes_where_the_settings_of_git_say() {
        let (repository, _other) = shared("b-goes", &[("a", "1\n")]);
        let fork = repository.path(".git/fork");
        let fork = fork.to_str().expect("a name");
        repository.git(&["init", "-q", "--bare", "-b", "main", fork]);
        repository.git(&["remote", "add", "fork", fork]);
        repository.git(&["switch", "-q", "-c", "Fix", "--track", "origin/main"]);
        repository.git(&["config", "remote.pushDefault", "fork"]);
        repository.commit("Fix", &[("a", "2\n")]);
        let editor = on(&repository);
        let before = repository.hash("origin/main");
        editor.press("P P");
        assert_eq!(editor.echo(), "Pushed Fix to fork/Fix");
        assert_eq!(repository.hash("fork/Fix"), repository.hash("Fix"));
        // It follows what it did, and what is there is replaced by itself.
        assert_eq!(editor.lines()[1], "Upstream:  origin/main, 1 to push");
        repository.git(&["commit", "-q", "--amend", "-m", "Fixed"]);
        editor.press("g P P");
        assert_eq!(
            editor.echo(),
            "fork/Fix has commits that are not here: P f puts these in their place"
        );
        editor.press("P f");
        assert_eq!(
            editor.question(),
            "fork/Fix has 1 commit made again here: put these in their place? (y or n)"
        );
        editor.press("y");
        assert_eq!(editor.echo(), "Pushed Fix to fork/Fix");
        assert_eq!(repository.hash("fork/Fix"), repository.hash("Fix"));
        assert_eq!(repository.hash("origin/main"), before);
        // That of the branch comes before the one of them all.
        repository.git(&["config", "branch.Fix.pushRemote", "origin"]);
        repository.git(&["config", "push.default", "upstream"]);
        editor.press("P P");
        assert_eq!(editor.echo(), "Pushed Fix to origin/main");
        repository.git(&["config", "push.default", "current"]);
        editor.press("P P");
        assert_eq!(editor.echo(), "Pushed Fix to origin/Fix");
        repository.git(&["config", "remote.origin.push", "refs/heads/*:refs/for/*"]);
        editor.press("P P");
        assert_eq!(editor.echo(), "Pushed Fix to origin");
        let there = repository.git(&["ls-remote", "origin"]);
        assert!(there.contains("refs/for/Fix"), "{there}");
    }

    #[test]
    fn with_several_repositories_it_asks_which() {
        let (repository, _other) = shared("b-which", &[("a", "1\n")]);
        let bare = repository.path(".git/shared");
        repository.git(&["remote", "add", "copy", bare.to_str().expect("a name")]);
        repository.git(&["switch", "-q", "-c", "topic"]);
        let editor = on(&repository);
        editor.press("P P");
        assert_eq!(editor.question(), "Push topic to (default origin):");
        editor.answer("copy");
        assert_eq!(editor.echo(), "Pushed topic to copy/topic");
        assert_eq!(editor.lines()[1], "Upstream:  copy/topic");
        editor.press("C-u f f");
        assert_eq!(editor.question(), "Fetch from (default copy):");
        editor.answer("origin");
        assert_eq!(editor.echo(), "Fetched: nothing new in copy/topic");
        assert!(
            repository
                .branches()
                .contains(&"remotes/origin/topic".to_string())
        );
    }

    #[test]
    fn with_no_other_repository_its_address_is_asked_for() {
        let repository = Repository::new("b-address", &[("a", "1\n")]);
        let bare = repository.path(".git/shared");
        let bare = bare.to_str().expect("a name");
        repository.git(&["init", "-q", "--bare", "-b", "main", bare]);
        let editor = on(&repository);
        editor.press("P P");
        assert_eq!(
            editor.question(),
            "No other repository is known here. The address of one, to call origin:"
        );
        editor.answer(bare);
        assert_eq!(editor.echo(), "Pushed main to origin/main");
        assert_eq!(editor.lines()[1], "Upstream:  origin/main");
    }

    #[test]
    fn pushing_over_what_is_there_says_what_would_be_lost() {
        let (repository, other) = shared("b-force", &[("a", "1\n")]);
        repository.commit("Mine", &[("a", "2\n")]);
        let editor = on(&repository);
        // With nothing there to lose it is a push like any other.
        editor.press("P f");
        assert_eq!(editor.echo(), "Pushed main to origin/main");
        repository.git(&["commit", "-q", "--amend", "-m", "Mine again"]);
        editor.press("g P f");
        assert_eq!(
            editor.question(),
            "origin/main has 1 commit made again here: put these in their place? (y or n)"
        );
        // Somebody pushes while the question is there.
        other.git(&["pull", "-q"]);
        other.commit("Theirs", &[("b", "1\n")]);
        other.git(&["push", "-q"]);
        editor.press("y");
        assert_eq!(
            editor.echo(),
            "origin/main is not as it was last read: f f reads it again"
        );
        editor.press("f f P f");
        assert_eq!(
            editor.question(),
            "origin/main has a commit that is not here, \"Theirs\" by Ada: lose it there? (yes or no)"
        );
        editor.answer("yes");
        assert_eq!(editor.echo(), "Pushed main to origin/main");
        assert_eq!(repository.hash("origin/main"), repository.hash("main"));
    }

    #[test]
    fn what_gets_no_answer_is_stopped() {
        let repository = Repository::new("b-stop", &[("a", "1\n")]);
        repository.git(&["config", "protocol.ext.allow", "always"]);
        repository.git(&["remote", "add", "origin", "ext::sleep 60"]);
        let editor = on(&repository);
        editor.press("C-c C-k");
        assert_eq!(editor.echo(), "Git is talking to no other repository");
        editor.start("(git-fetch)");
        while !editor.start("git-branch--talking").is_truthy() {
            editor.step();
        }
        // Nothing waits for it: what is asked for meanwhile is done.
        repository.write("a", "2\n");
        editor.press_quickly("C-c C-k");
        editor.settle();
        assert_eq!(editor.echo(), "git fetch was stopped");
    }

    // -----------------------------------------------------------------------
    // Putting branches together
    // -----------------------------------------------------------------------

    #[test]
    fn a_branch_is_merged_with_or_without_a_commit() {
        let repository = Repository::new("b-merge-plain", &[("a", "1\n")]);
        repository.git(&["switch", "-q", "-c", "topic"]);
        repository.commit("Topic", &[("a", "2\n")]);
        repository.git(&["switch", "-q", "main"]);
        repository.git(&["branch", "again"]);
        let editor = on(&repository);
        editor.press("m m");
        assert_eq!(editor.question(), "Merge into main:");
        editor.answer("topic");
        assert_eq!(editor.echo(), "Merged topic");
        assert_eq!(repository.log(), ["Topic", "First"]);
        editor.press("m m");
        editor.answer("topic");
        assert_eq!(
            editor.echo(),
            "Nothing to do: every commit of topic is here"
        );
        repository.git(&["switch", "-q", "again"]);
        editor.press("g C-u m m");
        editor.answer("topic");
        assert_eq!(repository.log()[0], "Merge branch 'topic' into again");
    }

    #[test]
    fn a_branch_is_staged_as_one_commit() {
        let repository = Repository::new("b-squash", &[("a", "1\n")]);
        repository.git(&["switch", "-q", "-c", "topic"]);
        repository.commit("One", &[("a", "2\n")]);
        repository.commit("Two", &[("b", "2\n")]);
        repository.git(&["switch", "-q", "main"]);
        let editor = on(&repository);
        editor.press("m s");
        editor.answer("topic");
        assert_eq!(
            editor.echo(),
            "What topic has changed is staged: c c commits it"
        );
        assert_eq!(repository.status(), ["M  a", "A  b"]);
        assert_eq!(repository.log(), ["First"]);
    }

    /// A repository whose branches topic, the one it is on, and main have
    /// changed the same line; topic has another commit after that.
    fn at_odds(name: &str) -> Repository {
        let repository = Repository::new(name, &[("a", "1\n")]);
        repository.git(&["switch", "-q", "-c", "topic"]);
        repository.commit("Topic", &[("a", "topic\n")]);
        repository.commit("After", &[("b", "1\n")]);
        repository.git(&["switch", "-q", "main"]);
        repository.commit("Main", &[("a", "main\n")]);
        repository.git(&["switch", "-q", "topic"]);
        repository
    }

    #[test]
    fn a_merge_in_conflict_goes_on_once_it_is_settled() {
        let repository = at_odds("b-merge-odds");
        let editor = on(&repository);
        editor.press("m m");
        editor.answer("main");
        assert_eq!(
            editor.echo(),
            "a is in conflict: settle it, stage with s, and m c goes on with the merge"
        );
        assert!(
            editor.lines()[1].ends_with("  (m c goes on, m a gives it up)"),
            "{:?}",
            editor.lines()
        );
        editor.press("m c");
        assert_eq!(
            editor.echo(),
            "In conflict still: a. Settle it, and stage it with s"
        );
        repository.write("a", "both\n");
        editor.press("s m c");
        assert_eq!(editor.echo(), "The merge is done");
        assert_eq!(repository.log()[0], "Merge branch 'main' into topic");
        assert_eq!(repository.read("a"), "both\n");
        editor.press("m c");
        assert_eq!(editor.echo(), "No merge nor rebase is half done here");
    }

    #[test]
    fn a_conflict_is_shown_along_the_bottom_when_the_status_is_not_there() {
        let repository = at_odds("b-merge-strip");
        let editor = Editor::new();
        editor.load(&["compare", "git-diff", "git-branch"]);
        editor.run(&format!("(find-file \"{}\")", repository.lisp("a")));
        editor.run("(git-merge)");
        editor.answer("main");
        let status = repository.buffer("git");
        assert_eq!(
            editor.printed("(mapcar 'window-buffer (window-list))"),
            format!("(\"a\" \"{status}\")")
        );
        // Point is not taken away from where one is.
        assert_eq!(editor.ctx.get_current_buffer_name(), "a");
        editor.run("(other-window)");
        assert_eq!(editor.line(), "both modified   a");
        assert_eq!(
            editor.text("a"),
            "<<<<<<< HEAD\ntopic\n=======\nmain\n>>>>>>> main\n"
        );
    }

    #[test]
    fn a_merge_in_conflict_is_given_up() {
        let repository = at_odds("b-merge-abort");
        repository.write("mine", "1\n");
        let editor = on(&repository);
        editor.press("m m");
        editor.answer("main");
        editor.press("m a");
        assert_eq!(
            editor.question(),
            "Give up the merge, and have everything as it was before it? (y or n)"
        );
        editor.press("y");
        assert_eq!(editor.echo(), "The merge was given up");
        assert_eq!(repository.status(), ["?? mine"]);
        assert_eq!(repository.read("a"), "topic\n");
    }

    #[test]
    fn a_rebase_stops_at_a_conflict_and_goes_on() {
        let repository = at_odds("b-rebase-odds");
        repository.write("mine", "1\n");
        let editor = on(&repository);
        editor.press("r r");
        assert_eq!(editor.question(), "Rebase topic on top of:");
        editor.answer("main");
        assert_eq!(
            editor.echo(),
            "a is in conflict: settle it, stage with s, and r c goes on with the rebase"
        );
        assert_eq!(editor.lines()[0].split("  ").next(), Some("Head:"));
        repository.write("a", "both\n");
        // Return on the line that says so asks what to do.
        editor.press("s");
        editor.go("Rebasing:");
        editor.press("<ret>");
        assert_eq!(
            editor.question(),
            "This was stopped half way. (g Go on, o Leave this commit out, u Give it up, l Leave it so)"
        );
        editor.press("g");
        assert_eq!(repository.log(), ["After", "Topic", "Main", "First"]);
        assert_eq!(repository.branch(), "topic");
        assert_eq!(editor.echo(), "The rebase is done");
    }

    #[test]
    fn a_rebase_leaves_a_commit_out() {
        let repository = at_odds("b-rebase-skip");
        let editor = on(&repository);
        editor.press("r r");
        editor.answer("main");
        editor.press("r s");
        assert_eq!(
            editor.question(),
            "Leave this commit out, and go on with the next? (y or n)"
        );
        editor.press("y");
        assert_eq!(repository.log(), ["After", "Main", "First"]);
    }

    // -----------------------------------------------------------------------
    // Settling conflicts from the files that have them
    // -----------------------------------------------------------------------

    /// An editor in the file NAME of REPOSITORY, with what the shipped
    /// configuration makes of a file with conflicts.
    fn visiting(repository: &Repository, name: &str) -> Editor {
        let editor = Editor::new();
        editor.load(&["compare", "git-diff", "git-branch", "conflicts"]);
        editor.run(&format!(
            r#"(define-key nil "C-x v S" 'git-stage-file)
               (define-key nil "C-x v ^" 'git-next-conflict)
               (add-hook nil "find-file-hook" 'conflicts-detect)
               (add-hook nil "after-revert-hook" 'conflicts-detect)
               (defun my-next () '("s" git-stage-file "stages it"))
               (add-hook nil "conflicts-settled-functions" 'my-next)
               (find-file "{}")"#,
            repository.lisp(name)
        ));
        editor
    }

    /// Where point is: the buffer, and the line in it.
    fn place(editor: &Editor) -> (String, String) {
        (editor.ctx.get_current_buffer_name(), editor.line())
    }

    /// A repository in the middle of a merge of topic, with "a" and "c" in
    /// conflict, and "b", which topic has deleted.
    fn merging(name: &str) -> Repository {
        let files = [("a", "1\n"), ("b", "1\n"), ("c", "1\n")];
        let repository = Repository::new(name, &files);
        repository.git(&["switch", "-q", "-c", "topic"]);
        repository.remove("b");
        repository.commit("Topic", &[("a", "topic\n"), ("c", "topic\n")]);
        repository.git(&["switch", "-q", "main"]);
        repository.commit("Main", &[("a", "main\n"), ("b", "main\n"), ("c", "main\n")]);
        assert!(!repository.try_git(&["merge", "topic"]).0);
        assert_eq!(repository.status(), ["UU a", "UD b", "UU c"]);
        repository
    }

    #[test]
    fn a_merge_is_settled_going_from_one_conflict_to_the_next() {
        let repository = merging("b-settle");
        let editor = visiting(&repository, "a");
        editor.press("M-n u s");
        assert_eq!(
            editor.offer(),
            "a is staged: 2 files are in conflict still  (n goes to the next)"
        );
        assert_eq!(repository.staged("a"), "main\n");
        // The next has no conflict in its text: it is settled in the status.
        editor.press("n");
        let status = repository.buffer("git");
        assert_eq!(
            place(&editor),
            (status.clone(), "deleted by them b".to_string())
        );
        assert_eq!(
            editor.echo(),
            "b has no conflict in its text: s stages it as it is, k asks for a version"
        );
        editor.press("s C-x v ^");
        assert_eq!(place(&editor), ("c".into(), "<<<<<<< HEAD".into()));
        assert_eq!(editor.offer(), "Conflict 1 of 1  (u HEAD, l topic, a both)");
        editor.press("l s");
        assert_eq!(
            editor.offer(),
            "c is staged: nothing is in conflict any more  (c goes on with the merge)"
        );
        editor.press("c");
        assert_eq!(editor.echo(), "The merge is done");
        assert_eq!(repository.log()[0], "Merge branch 'topic'");
        assert_eq!(repository.git(&["show", "HEAD:c"]), "topic\n");
        assert!(repository.status().is_empty());
    }

    #[test]
    fn the_next_file_in_conflict_comes_after_the_one_here() {
        let repository = merging("b-next");
        let editor = visiting(&repository, "b");
        editor.press("C-x v ^");
        assert_eq!(place(&editor).0, "c");
        editor.press("C-x v ^");
        assert_eq!(place(&editor).0, "a");
        editor.press("C-x v ^");
        assert_eq!(place(&editor).1, "deleted by them b");
        repository.git(&["rm", "-q", "b"]);
        repository.git(&["checkout", "-q", "--ours", "a", "c"]);
        repository.git(&["add", "a", "c"]);
        editor.press("C-x v ^");
        assert_eq!(
            editor.offer(),
            "No file of this repository is in conflict  (c goes on with the merge)"
        );
        repository.git(&["merge", "--abort"]);
        editor.press("<down> C-x v ^");
        assert_eq!(editor.echo(), "No file of this repository is in conflict");
        assert_eq!(editor.offer(), "");
    }

    #[test]
    fn a_rebase_that_stops_again_goes_to_what_stops_it() {
        let repository = Repository::new("b-stops", &[("a", "1\n"), ("b", "1\n")]);
        repository.git(&["switch", "-q", "-c", "topic"]);
        repository.commit("One", &[("a", "topic\n")]);
        repository.commit("Two", &[("b", "topic\n")]);
        repository.git(&["switch", "-q", "main"]);
        repository.commit("Main", &[("a", "main\n"), ("b", "main\n")]);
        repository.git(&["switch", "-q", "topic"]);
        assert!(!repository.try_git(&["rebase", "main"]).0);
        let editor = visiting(&repository, "a");
        // The upper version is that of what the commits are made again on.
        editor.press("M-n l s c");
        assert_eq!(
            editor.offer(),
            "The rebase has stopped again: b is in conflict  (n goes to it)"
        );
        editor.press("n l s c");
        assert_eq!(editor.echo(), "The rebase is done");
        assert_eq!(repository.log(), ["Two", "One", "Main", "First"]);
        assert_eq!(repository.git(&["show", "HEAD:b"]), "topic\n");
    }

    #[test]
    fn what_was_offered_is_not_once_something_else_was_typed() {
        let repository = merging("b-typed");
        let editor = visiting(&repository, "a");
        editor.press("M-n u");
        editor.press_quickly("s n");
        assert_eq!(editor.text("a"), "nmain\n");
        assert_eq!(repository.staged("a"), "main\n");
        assert_eq!(editor.offer(), "");
        assert_eq!(editor.echo(), "a is staged: 2 files are in conflict still");
    }

    #[test]
    fn a_file_is_saved_and_staged_whole_from_where_it_is() {
        let repository = Repository::new("b-stage", &[("a", "1\n")]);
        let editor = visiting(&repository, "a");
        editor.press("x C-x v S");
        assert_eq!(editor.echo(), "a is staged");
        assert_eq!(repository.staged("a"), "x1\n");
        editor.run(&format!("(find-file \"{}\")", repository.lisp("d/new")));
        editor.press("y C-x v S");
        let said = editor.echo();
        assert!(
            said.starts_with("Cannot save ") && said.ends_with(": nothing was staged"),
            "{said}"
        );
        std::fs::create_dir(repository.path("d")).expect("the directory");
        editor.press("C-x v S");
        assert_eq!(editor.echo(), "d/new is staged");
        assert_eq!(repository.status(), ["M  a", "A  d/new"]);
        editor.run("(switch-to-buffer \"*scratch*\")");
        editor.press("C-x v S");
        assert_eq!(editor.echo(), "This buffer visits no file");
    }

    #[test]
    fn what_should_not_be_staged_is_asked_about() {
        let repository = merging("b-stage-asks");
        repository.write(".gitignore", "*.o\n");
        let editor = visiting(&repository, "a");
        editor.press("C-x v S");
        assert_eq!(
            editor.question(),
            "a still has the marks of a conflict: stage it as it is? (y or n)"
        );
        editor.press("n");
        assert_eq!(repository.status()[0], "UU a");
        editor.run(&format!("(find-file \"{}\")", repository.lisp("a.o")));
        for (answer, status) in [("n", None), ("y", Some("A  a.o"))] {
            editor.press("x C-x v S");
            assert_eq!(
                editor.question(),
                "a.o is ignored by git: stage it all the same? (y or n)"
            );
            editor.press(answer);
            let there = repository.status();
            let staged = there.iter().find(|line| line.ends_with("a.o"));
            assert_eq!(staged.map(String::as_str), status);
        }
        assert_eq!(editor.echo(), "a.o is staged");
    }

    // -----------------------------------------------------------------------
    // Rebases
    // -----------------------------------------------------------------------

    #[test]
    fn commits_that_were_pushed_are_made_again_only_after_asking() {
        let repository = at_odds("b-rebase-pushed");
        repository.git(&["update-ref", "refs/remotes/origin/topic", "topic~1"]);
        let editor = on(&repository);
        editor.press("r r");
        editor.answer("main");
        assert_eq!(
            editor.question(),
            "2 commits to make again, 1 of which in another repository already: go on? (y or n)"
        );
        editor.press("n");
        assert_eq!(repository.log(), ["After", "Topic", "First"]);
    }

    #[test]
    fn corrections_go_into_the_commits_they_are_of() {
        let repository = Repository::new("b-corrections", &[("a", "1\n"), ("b", "1\n")]);
        let editor = on(&repository);
        editor.press("r f");
        assert_eq!(
            editor.echo(),
            "No correction to put in its place: c f on a commit makes one"
        );
        repository.commit("Second", &[("a", "2\n")]);
        repository.commit("Third", &[("b", "2\n")]);
        repository.commit("fixup! Second", &[("a", "3\n")]);
        repository.commit("fixup! fixup! Second", &[("a", "4\n")]);
        editor.press("g r f");
        assert_eq!(editor.echo(), "2 corrections are in their places");
        assert_eq!(repository.log(), ["Third", "Second", "First"]);
        assert_eq!(repository.git(&["show", "HEAD~1:a"]), "4\n");
        // Of the first commit of all too.
        repository.commit("fixup! First", &[("c", "1\n")]);
        editor.press("g r f");
        assert_eq!(editor.echo(), "The correction is in its place");
        assert_eq!(repository.log(), ["Third", "Second", "First"]);
        assert_eq!(repository.git(&["show", "HEAD~2:c"]), "1\n");
    }

    #[test]
    fn files_not_saved_are_offered_to_be_saved_first() {
        let repository = Repository::new("b-unsaved", &[("a", "1\n")]);
        let editor = on(&repository);
        editor.run(&format!("(find-file \"{}\")", repository.lisp("a")));
        editor.press("x");
        editor.run("(git-stash)");
        editor.answer("mine");
        assert_eq!(editor.question(), "Save a first? (y or n)");
        editor.press("y");
        assert_eq!(editor.echo(), "Put aside: z p brings it back");
        assert_eq!(
            (editor.text("a"), repository.read("a")),
            ("1\n".into(), "1\n".into())
        );
        editor.run("(git-stash-pop)");
        assert_eq!(editor.text("a"), "x1\n");
    }
}
