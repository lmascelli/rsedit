//! `conflicts.lisp`: the two versions of a text a merge has left, read, shown
//! and gone to, and the one of them that is kept.
//!
//! Design: `doc/architettura-editor.typ, <mod-conflicts>`.
#[cfg(test)]
mod tests {
    use crate::tests::git_support::{Editor, Repository};

    /// Two conflicts, the second with what was there before.
    const TWO: &str = "one\n<<<<<<< HEAD\nmine\n=======\ntheirs\n>>>>>>> topic\ntwo\n\
                       <<<<<<< HEAD\na new line\n||||||| base\na line\n=======\na good line\n\
                       >>>>>>> topic\nthree\n";

    /// TWO with the upper version of its first conflict alone.
    const UPPER: &str = "one\nmine\ntwo\n\
                         <<<<<<< HEAD\na new line\n||||||| base\na line\n=======\na good line\n\
                         >>>>>>> topic\nthree\n";

    fn editor() -> Editor {
        let editor = Editor::new();
        editor.load(&["compare", "conflicts"]);
        editor
    }

    /// An editor in a buffer that has TEXT, with point at its beginning, after
    /// its conflicts were looked for.
    fn on(text: &str) -> Editor {
        let editor = editor();
        editor.run(&format!(
            "(buffer-create \"text\") (switch-to-buffer \"text\")
             (insert \"{text}\") (goto-char (point-min))
             (set-buffer-modified-p nil) (conflicts-detect)"
        ));
        editor
    }

    fn text(editor: &Editor) -> String {
        editor.text(&editor.ctx.get_current_buffer_name())
    }

    fn goto(editor: &Editor, line: usize) {
        editor.run(&format!("(goto-line {line})"));
    }

    fn is_on(editor: &Editor) -> bool {
        editor.run("(minor-mode-p 'conflicts-mode)").is_truthy()
    }

    /// The text of the current buffer that has FACE, a comma for each newline.
    fn with_face(editor: &Editor, face: &str) -> String {
        let text = editor.printed(&format!(
            "(mapconcat (lambda (at)
                          (if (member '{face} (mapcar 'overlay-face (overlays-at at)))
                              (buffer-substring at (+ at 1)) \"\"))
                        (number-sequence 0 (- (point-max) 1)) \"\")"
        ));
        text.trim_matches('"')
            .replace("\\n", ",")
            .replace('\n', ",")
    }

    // -----------------------------------------------------------------------
    // Reading them
    // -----------------------------------------------------------------------

    /// What is read of TEXT: of each conflict the upper version, what was
    /// there before and the lower one, a comma for each newline, - for none.
    fn read(editor: &Editor, text: &str) -> String {
        editor.run(&format!("(erase-buffer) (insert \"{text}\")"));
        let read = editor.printed(
            r#"(mapconcat
                 (lambda (one)
                   (mapconcat (lambda (version)
                                (let ((part (plist-get one version)))
                                  (if part (buffer-substring (car part) (cdr part)) "-")))
                              '(:upper :base :lower) "|"))
                 (conflicts--read) " ")"#,
        );
        read.trim_matches('"')
            .replace("\\r", "")
            .replace('\r', "")
            .replace("\\n", ",")
            .replace('\n', ",")
    }

    #[test]
    fn a_conflict_is_what_is_between_its_marks() {
        let editor = editor();
        editor.run("(switch-to-buffer \"text\")");
        for (text, conflicts) in [
            (TWO, "mine,|-|theirs, a new line,|a line,|a good line,"),
            // One side has taken the lines away, or both have.
            ("<<<<<<< a\n=======\n2\n>>>>>>> b\n", "|-|2,"),
            ("<<<<<<< a\n||||||| o\n0\n=======\n>>>>>>> b", "|0,|"),
            // No names, and lines that end as those of Windows do.
            ("<<<<<<<\r\n1\r\n=======\r\n2\r\n>>>>>>>\r\n", "1,|-|2,"),
            // More than seven, as a repository may ask for.
            ("<<<<<<<<< a\n1\n=========\n2\n>>>>>>>>> b\n", "1,|-|2,"),
            // A line of = in the upper version, before what was there before.
            (
                "<<<<<<< a\nTitle\n=======\n||||||| o\n0\n=======\n2\n>>>>>>> b\n",
                "Title,=======,|0,|2,",
            ),
            // What was there before had a conflict itself, with longer marks.
            (
                "<<<<<<< a\n1\n||||||| o\n<<<<<<<<< x\n5\n=========\n6\n>>>>>>>>> y\n\
                 =======\n2\n>>>>>>> b\n",
                "1,|<<<<<<<<< x,5,=========,6,>>>>>>>>> y,|2,",
            ),
            // Titles underlined, fewer than seven, not at the beginning, no
            // blank after.
            (
                "Title\n=======\n\n<<<<<< a\nb <<<<<<< c\n<<<<<<<d\n|||||||\n",
                "",
            ),
            ("", ""),
        ] {
            assert_eq!(read(&editor, text), conflicts, "{text}");
        }
    }

    #[test]
    fn a_mark_left_on_its_own_is_still_something_to_settle() {
        let editor = editor();
        editor.run("(switch-to-buffer \"text\")");
        for (text, conflicts) in [
            ("1\n>>>>>>> b\n", "-|-|-"),
            ("<<<<<<< a\n1\n=======\n2\n", "-|-|-"),
            ("1\n||||||| o\n0\n", "-|-|-"),
            // The conflict after it is read all the same.
            (
                "<<<<<<< a\n1\n<<<<<<< a\n1\n=======\n2\n>>>>>>> b\n>>>>>>> b\n",
                "-|-|- 1,|-|2, -|-|-",
            ),
        ] {
            assert_eq!(read(&editor, text), conflicts, "{text}");
        }
    }

    // -----------------------------------------------------------------------
    // Showing them
    // -----------------------------------------------------------------------

    #[test]
    fn each_version_has_its_colour_and_its_own_words_are_marked() {
        let editor = on(TWO);
        assert!(is_on(&editor));
        assert_eq!(editor.echo(), "2 conflicts here: M-n goes to them");
        assert_eq!(with_face(&editor, "conflict-upper"), "mine,a new line,");
        assert_eq!(with_face(&editor, "conflict-lower"), "theirs,a good line,");
        assert_eq!(with_face(&editor, "conflict-base"), "a line,");
        assert_eq!(
            with_face(&editor, "conflict-mark"),
            "<<<<<<< HEAD,=======,>>>>>>> topic,\
             <<<<<<< HEAD,||||||| base,=======,>>>>>>> topic,"
        );
        // Not in the other version, or not in what was there before.
        assert_eq!(with_face(&editor, "conflict-upper-word"), "new");
        assert_eq!(with_face(&editor, "conflict-lower-word"), "good");
        // They follow what is typed.
        goto(&editor, 3);
        editor.press("x");
        assert_eq!(with_face(&editor, "conflict-upper"), "xmine,a new line,");
        goto(&editor, 2);
        editor.press("x");
        assert_eq!(with_face(&editor, "conflict-upper"), "a new line,");
        editor.run("(conflicts-mode -1)");
        assert_eq!(with_face(&editor, "conflict-mark"), "");
    }

    #[test]
    fn a_long_text_is_read_again_at_the_first_pause() {
        let editor = on(TWO);
        // As if it had taken long.
        editor.run("(setq compare--slow -1) (goto-line 3) (insert \"a\")");
        assert_eq!(with_face(&editor, "conflict-upper"), "amine,a new line,");
        editor.run("(goto-line 2) (insert \"x\")");
        assert_eq!(with_face(&editor, "conflict-upper"), "amine,a new line,");
        editor.pause();
        assert_eq!(with_face(&editor, "conflict-upper"), "a new line,");
        // A command does not wait: it needs them as they are.
        editor.run("(goto-line 2) (delete-char 1) (goto-char (point-min))");
        editor.press("M-n");
        assert_eq!(editor.offer(), said(1, 2));
    }

    /// What is said at conflict N of COUNT with what TWO calls its versions.
    fn said(n: usize, count: usize) -> String {
        let neither = if n == count { "b neither, " } else { "" };
        format!(
            "Conflict {n} of {count}  \
             (u HEAD, l topic, a both, {neither}n next, p previous)"
        )
    }

    // -----------------------------------------------------------------------
    // Turning it on and off
    // -----------------------------------------------------------------------

    /// An editor in the file "a" of REPOSITORY that looks for conflicts in what
    /// it opens.
    fn visiting(repository: &Repository) -> Editor {
        let editor = editor();
        editor.run(&format!(
            r#"(add-hook nil "find-file-hook" 'conflicts-detect)
               (add-hook nil "after-revert-hook" 'conflicts-detect)
               (find-file "{}")"#,
            repository.lisp("a")
        ));
        editor
    }

    #[test]
    fn it_is_on_in_a_file_that_has_a_conflict_until_it_is_saved_with_none() {
        let repository = Repository::new("conflicts-file", &[("a", TWO)]);
        let editor = visiting(&repository);
        assert!(is_on(&editor));
        editor.press("M-n l C-x C-s");
        assert!(is_on(&editor), "one is left");
        editor.press("M-n u C-x C-s");
        assert!(!is_on(&editor));
        assert_eq!(editor.echo(), "No conflicts are left in a");
        assert_eq!(
            repository.read("a"),
            "one\ntheirs\ntwo\na new line\nthree\n"
        );
        assert_eq!(with_face(&editor, "conflict-mark"), "");
        // Not where there are none.
        editor.run("(conflicts-mode 1)");
        assert!(!is_on(&editor));
        assert_eq!(editor.echo(), "No conflicts here");
    }

    #[test]
    fn a_file_read_again_is_looked_at_again() {
        let repository = Repository::new("conflicts-again", &[("a", "one\n")]);
        let editor = visiting(&repository);
        assert!(!is_on(&editor));
        for (text, conflicts, upper) in [
            (TWO, true, "mine,a new line,"),
            (UPPER, true, "a new line,"),
            ("one\nmine\n", false, ""),
        ] {
            repository.write("a", text);
            editor.run("(revert-buffer-async)");
            assert_eq!(is_on(&editor), conflicts, "{text}");
            assert_eq!(with_face(&editor, "conflict-upper"), upper);
        }
    }

    #[test]
    fn a_new_major_mode_leaves_it_on() {
        let editor = on(TWO);
        editor.run("(make-mode 'my-mode) (set-major-mode 'my-mode)");
        assert!(is_on(&editor));
        assert_eq!(with_face(&editor, "conflict-upper"), "mine,a new line,");
        editor.run("(conflicts-mode -1) (set-major-mode 'fundamental-mode)");
        assert!(!is_on(&editor));
    }

    // -----------------------------------------------------------------------
    // Going to them
    // -----------------------------------------------------------------------

    #[test]
    fn the_next_comes_after_point_and_the_first_after_the_last() {
        let editor = on(TWO);
        for (keys, line, conflict) in [
            ("M-n", 2, 1),
            ("n", 8, 2),
            ("n", 2, 1),
            ("p", 8, 2),
            ("<down> <down> M-p", 8, 2),
            ("M-p", 2, 1),
            ("C-c ^ n", 8, 2),
            ("C-c ^ p", 2, 1),
            ("M-2 M-n", 2, 1),
        ] {
            editor.press(keys);
            assert_eq!(editor.offer(), said(conflict, 2), "{keys}");
            assert_eq!(
                editor.printed("(line-number-at-point)"),
                line.to_string(),
                "{keys}"
            );
        }
        // The keys are of the text again after any other.
        editor.press("<down> n");
        assert_eq!(editor.line(), "nmine");
        assert_eq!(editor.offer(), "");
    }

    #[test]
    fn only_those_of_the_part_that_is_shown_are_gone_to() {
        let editor = on(TWO);
        editor.run("(goto-line 7) (narrow-to-region (point) (point-max)) (goto-char (point-min))");
        editor.press("M-n n");
        assert_eq!(
            editor.offer(),
            "Conflict 2 of 2  (u HEAD, l topic, a both, b neither)"
        );
        assert_eq!(editor.line(), "<<<<<<< HEAD");
        editor.run("(widen) (narrow-to-region 0 4)");
        editor.press("M-n");
        assert_eq!(editor.offer(), "No conflicts in this part of the file");
        // The first of all is gone to wherever it is.
        editor.run("(conflicts-first)");
        assert_eq!(editor.offer(), said(1, 2));
    }

    #[test]
    fn a_name_too_long_is_cut_and_one_that_is_missing_is_a_place() {
        let editor = on("<<<<<<<\n1\n=======\n2\n>>>>>>> 1234567 (A subject that is long)\n");
        editor.press("M-n");
        assert_eq!(
            editor.offer(),
            "Conflict 1 of 1  (u the upper one, l 1234567 (A subjec..., a both)"
        );
    }

    // -----------------------------------------------------------------------
    // Keeping a version
    // -----------------------------------------------------------------------

    #[test]
    fn a_version_is_kept_and_an_undo_brings_the_choice_back() {
        for (key, kept, name) in [
            ("u", "a new line\n", "HEAD"),
            ("l", "a good line\n", "topic"),
            ("a", "a new line\na good line\n", "both"),
            ("b", "a line\n", "neither"),
        ] {
            let editor = on(TWO);
            goto(&editor, 8);
            editor.press("C-c ^ e C-c = q M-n p");
            editor.press(key);
            let (before, _) = TWO.split_at(TWO.find("two\n").expect("the line") + 4);
            assert_eq!(text(&editor), format!("{before}{kept}three\n"));
            assert_eq!(
                editor.offer(),
                format!("Kept {name}: 1 conflict left  (n next, u undo)")
            );
            // The same key as the upper one: what it does is said.
            editor.press("u");
            assert_eq!(text(&editor), TWO);
            assert_eq!(editor.offer(), said(2, 2));
            editor.press("u");
            assert_eq!(
                editor.offer(),
                "Kept HEAD: 1 conflict left  (n next, u undo)"
            );
        }
    }

    #[test]
    fn neither_is_kept_only_where_what_was_there_before_is_known() {
        let editor = on(TWO);
        editor.press("M-n b");
        assert_eq!(text(&editor), TWO);
        assert!(
            editor
                .offer()
                .starts_with("What was there before the two is not in this file  (u HEAD, "),
            "{}",
            editor.offer()
        );
        // Of all of them, those that have it.
        editor.press("C-u C-c ^ b");
        assert_eq!(
            text(&editor),
            TWO.replace("<<<<<<< HEAD\na new line\n||||||| base\n", "")
                .replace("=======\na good line\n>>>>>>> topic\nthree", "three")
        );
    }

    #[test]
    fn all_of_them_or_those_a_region_touches_are_settled_at_once() {
        let editor = on(&TWO.replace("three\n", UPPER));
        editor.press("M-n");
        editor.run("(set-mark (point)) (goto-line 9)");
        editor.press("C-c ^ l");
        assert_eq!(
            text(&editor),
            format!("one\ntheirs\ntwo\na good line\n{UPPER}")
        );
        assert_eq!(
            editor.offer(),
            "Kept topic in 2 conflicts: 1 conflict left  (n next, u undo)"
        );
        // One undo for all.
        editor.press("u");
        assert_eq!(text(&editor), TWO.replace("three\n", UPPER));
        editor.press("C-u C-c ^ u");
        assert_eq!(
            text(&editor),
            "one\nmine\ntwo\na new line\none\nmine\ntwo\na new line\nthree\n"
        );
        assert_eq!(
            editor.offer(),
            "Kept HEAD in 3 conflicts: no conflicts are left  (u undo)"
        );
    }

    #[test]
    fn the_version_point_is_in_is_kept() {
        for (line, kept) in [
            (8, Some("a new line\n")),
            (9, Some("a new line\n")),
            (10, Some("a line\n")),
            (11, Some("a line\n")),
            (12, None),
            (13, Some("a good line\n")),
            (14, Some("a good line\n")),
        ] {
            let editor = on(TWO);
            goto(&editor, line);
            editor.press("C-c ^ <ret>");
            let (before, _) = TWO.split_at(TWO.find("two\n").expect("the line") + 4);
            let after = kept.map_or(TWO.to_string(), |kept| format!("{before}{kept}three\n"));
            assert_eq!(text(&editor), after, "line {line}");
            if kept.is_none() {
                let said = editor.offer();
                assert!(
                    said.starts_with("Point is between the two versions  (u HEAD, "),
                    "{said}"
                );
            }
        }
        let editor = on(TWO);
        editor.press("C-c ^ <ret>");
        assert_eq!(
            editor.offer(),
            "No conflict on this line  (n next, p previous)"
        );
    }

    #[test]
    fn point_stays_where_it_was_in_the_version_that_is_kept() {
        for (keys, line) in [
            ("C-c ^ l", "a good line"),
            ("C-c ^ u", "a new line"),
            ("C-u C-c ^ l", "a good line"),
        ] {
            let editor = on(TWO);
            goto(&editor, 13);
            editor.press("<right> <right>");
            editor.press(keys);
            assert_eq!(editor.line(), line, "{keys}");
            let column = if keys == "C-c ^ u" { "0" } else { "2" };
            assert_eq!(editor.printed("(current-column)"), column, "{keys}");
        }
    }

    #[test]
    fn a_mark_left_on_its_own_is_taken_out() {
        let editor = on(TWO);
        // The first one put right by hand, but for its last line.
        editor.run("(goto-line 2) (kill-line 3)");
        assert_eq!(editor.lines()[1..3], ["theirs", ">>>>>>> topic"]);
        editor.press("M-n");
        assert_eq!(
            editor.offer(),
            "Conflict 1 of 2, only a mark of it  (a takes it out, n next, p previous)"
        );
        editor.press("u");
        assert_eq!(
            editor.offer(),
            "Only a mark of a conflict is here  (a takes it out, n next, p previous)"
        );
        editor.press("a");
        assert_eq!(editor.lines()[1..3], ["theirs", "two"]);
        assert_eq!(
            editor.offer(),
            "The mark is taken out: 1 conflict left  (n next, u undo)"
        );
        // Every version of the others is kept, and the marks go.
        editor.press("u C-u C-c ^ a");
        assert_eq!(
            text(&editor),
            "one\ntheirs\ntwo\na new line\na good line\nthree\n"
        );
    }

    #[test]
    fn a_text_that_is_only_read_is_left_as_it_is() {
        let editor = on(TWO);
        editor.run("(set-buffer-read-only t)");
        editor.press("M-n l");
        assert_eq!(text(&editor), TWO);
        assert_eq!(
            editor.offer(),
            said(1, 2).replace("Conflict 1 of 2", "text is read-only")
        );
    }

    #[test]
    fn what_comes_next_is_asked_of_who_knows_once_none_is_left() {
        let editor = on(UPPER);
        editor.run(
            r#"(setq asked 0)
               (defcommand my-go-on () nil "Go on." (setq asked (+ asked 1)))
               (define-key nil "C-c g" 'my-go-on)
               (defun my-next () '("s" my-go-on "goes on"))
               (add-hook nil "conflicts-settled-functions" 'my-next)"#,
        );
        editor.press("M-n l");
        assert_eq!(
            editor.offer(),
            "Kept topic: no conflicts are left  (s goes on, u undo)"
        );
        editor.press("n");
        assert_eq!(editor.offer(), "No conflicts here  (s goes on)");
        editor.press("s");
        assert_eq!(editor.printed("asked"), "1");
        // Saved, it names a key that types nothing.
        editor.run("(conflicts--saved)");
        assert_eq!(
            editor.echo(),
            "No conflicts are left in text: C-c g goes on"
        );
    }

    #[test]
    fn without_keys_of_their_own_they_are_said_and_nothing_is_offered() {
        let editor = on(TWO);
        editor.run("(setq conflicts-repeat-keys nil)");
        editor.press("M-n");
        assert_eq!(
            (editor.echo(), editor.offer()),
            ("Conflict 1 of 2".into(), String::new())
        );
        editor.press("u");
        assert_eq!(editor.line(), "u<<<<<<< HEAD");
        editor.press("<backspace> C-c ^ u");
        assert_eq!(text(&editor), UPPER);
        assert_eq!(editor.echo(), "Kept HEAD: 1 conflict left");
    }

    // -----------------------------------------------------------------------
    // Side by side
    // -----------------------------------------------------------------------

    #[test]
    fn the_two_versions_are_shown_side_by_side_and_one_is_kept_after() {
        let editor = on(TWO);
        goto(&editor, 13);
        editor.press("C-c ^ e");
        assert_eq!(
            editor.printed("(mapcar 'window-buffer (window-list))"),
            "(\"text (HEAD)\" \"text (topic)\")"
        );
        assert_eq!(
            editor.text("text (HEAD)"),
            "one\nmine\ntwo\na new line\nthree\n"
        );
        assert_eq!(
            editor.text("text (topic)"),
            "one\ntheirs\ntwo\na good line\nthree\n"
        );
        assert_eq!(editor.line(), "a good line");
        assert_eq!(
            editor.echo(),
            "2 differences: M-n M-p go to them, C-c = q closes"
        );
        // Back at it, with the keys that keep one.
        editor.press("C-c = q");
        assert_eq!(editor.ctx.get_current_buffer_name(), "text");
        assert_eq!(editor.offer(), said(2, 2));
        editor.press("l");
        assert_eq!(
            editor.offer(),
            "Kept topic: 1 conflict left  (n next, u undo)"
        );
    }
}
