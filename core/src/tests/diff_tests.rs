//! `diff.lisp`: how a diff is read, how a hunk is found in its file and put
//! in or taken out, the comparisons written here, and the list of what two
//! directories have different.
//!
//! Design: `doc/architettura-editor.typ, <mod-diff>`.
#[cfg(test)]
mod tests {
    use crate::buffer::gap_buffer::GapBuffer;
    use crate::editor::{EditorState, create_global_env};
    use crate::input::parse_key_sequence;
    use crate::tests::file_io_tests::settle;
    use crate::tests::shipped::module_source;
    use risp::{Env, EvalError, LispExp, Parser, eval};
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    type Ctx = EditorState<GapBuffer>;

    fn eval_str(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> Result<LispExp<Ctx>, EvalError<Ctx>> {
        let ast = Parser::new(&format!("(progn {src})"))
            .next()
            .expect("test source must parse");
        eval(&ast, env.clone(), ctx)
    }

    fn run(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> LispExp<Ctx> {
        let result =
            eval_str(src, env, ctx).unwrap_or_else(|why| panic!("evaluating {src}: {why:?}"));
        settle(ctx, env);
        result
    }

    fn string(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> String {
        match run(src, env, ctx) {
            LispExp::String(text) => text.to_string(),
            other => panic!("{src} answered {other:?}, not a string"),
        }
    }

    /// Returns what SRC answers, as Lisp prints it.
    fn printed(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> String {
        string(&format!("(prin1-to-string {src})"), env, ctx)
    }

    /// An editor of 100 columns with the shipped Lisp of the keys, the
    /// prompts and the diffs.
    fn editor() -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        env.set_variable("frame-width".into(), LispExp::number(100.0));
        env.set_variable("frame-height".into(), LispExp::number(40.0));
        for module in ["commands", "debug", "common-keymaps", "minibuffer", "diff"] {
            eval_str(&module_source(module), &env, &ctx).expect("loading the shipped lisp");
        }
        (ctx, env)
    }

    fn press(keys: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        for key in parse_key_sequence(keys).unwrap_or_else(|| panic!("{keys} does not parse")) {
            ctx.handle_key_event(key, env);
            settle(ctx, env);
        }
    }

    fn text(buffer: &str, ctx: &Ctx) -> String {
        ctx.with_buffer(buffer, |b| b.text.to_string())
            .unwrap_or_else(|| panic!("no buffer {buffer}"))
    }

    /// A directory of one test's own, removed when it ends.
    struct Sandbox(PathBuf);

    impl Sandbox {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("rsedit-diff-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("sandbox");
            Self(dir)
        }

        fn file(&self, name: &str, contents: &str) -> PathBuf {
            let path = self.0.join(name);
            std::fs::create_dir_all(path.parent().expect("a parent")).expect("parent");
            std::fs::write(&path, contents).expect("write");
            path
        }

        fn read(&self, name: &str) -> String {
            std::fs::read_to_string(self.0.join(name)).expect("read")
        }

        /// NAME under the sandbox, as Lisp writes a path.
        fn lisp(&self, name: &str) -> String {
            lisp_path(&self.0.join(name))
        }

        /// Opens the file NAME, with CONTENTS, in the window with the focus.
        fn open(&self, name: &str, contents: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) {
            self.file(name, contents);
            run(&format!(r#"(find-file "{}")"#, self.lisp(name)), env, ctx);
        }
    }

    impl Drop for Sandbox {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn lisp_path(path: &Path) -> String {
        path.display().to_string().replace('\\', "/")
    }

    /// Makes the buffer NAME with TEXT in it.
    fn buffer(name: &str, text: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        run(&format!(r#"(buffer-create "{name}")"#), env, ctx);
        ctx.with_buffer_mut(name, |b| {
            b.text = GapBuffer::from(text);
            b.is_modified = false;
        });
    }

    /// Goes to the start of the first line of the current buffer that is LINE.
    fn goto(line: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        let all = string("(buffer-string)", env, ctx);
        let at = all
            .lines()
            .position(|one| one == line)
            .unwrap_or_else(|| panic!("{line:?} is not a line of:\n{all}"));
        run(&format!("(goto-line {})", at + 1), env, ctx);
    }

    /// Ten lines, "one" to "ten".
    const TEN: &str = "one\ntwo\nthree\nfour\nfive\nsix\nseven\neight\nnine\nten\n";

    /// Two hunks for a file that has `TEN`.
    const PATCH: &str = "\
--- a/notes
+++ b/notes
@@ -1,4 +1,4 @@
 one
-two
+TWO
 three
 four
@@ -7,4 +7,5 @@
 seven
 eight
 nine
-ten
+TEN
+eleven
";

    /// `TEN` with both hunks of `PATCH` put in.
    const DONE: &str = "one\nTWO\nthree\nfour\nfive\nsix\nseven\neight\nnine\nTEN\neleven\n";

    /// Opens PATCH as a patch beside the file "notes" that has CONTENTS.
    fn patch(name: &str, contents: &str, patch: &str) -> (Sandbox, Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = editor();
        let sandbox = Sandbox::new(name);
        sandbox.file("notes", contents);
        sandbox.open("change.patch", patch, &env, &ctx);
        run("(set-major-mode 'diff-mode)", &env, &ctx);
        (sandbox, ctx, env)
    }

    // -----------------------------------------------------------------------
    // Reading
    // -----------------------------------------------------------------------

    /// The names and the lines of each file of the current diff.
    fn files(env: &Arc<Env<Ctx>>, ctx: &Ctx) -> String {
        printed(
            "(mapcar (lambda (file) (cons (plist-get file :line) (diff--names file)))
                     (nth 0 (diff--contents)))",
            env,
            ctx,
        )
    }

    #[test]
    fn a_mailed_patch_is_read_as_git_writes_it() {
        let mailed = r#"Subject: [PATCH] names

--- a line of the message
+++ and one more
---
 notes | 2 +-

diff --git a/notes b/notes
index 1111111..2222222 100644
--- a/notes
+++ b/notes
@@ -1,2 +1,2 @@
 one
--- two
+-- TWO
diff --git "a/caf\303\251 latte" "b/caf\303\251 latte"
new file mode 100644
--- /dev/null
+++ "b/caf\303\251 latte"
@@ -0,0 +1 @@
+latte
diff --git a/old name b/new name
similarity index 100%
rename from old name
rename to new name
diff --git a/a pic.png b/a pic.png
Binary files a/a pic.png and b/a pic.png differ
--
2.43.0
"#;
        let mailed = mailed.replace("\n--\n2.43", "\n-- \n2.43");
        let (_sandbox, ctx, env) = patch("mail", TEN, &mailed);
        assert_eq!(
            files(&env, &ctx),
            r#"((8 "a/notes" "b/notes") (16 "/dev/null" "b/café latte") (22 "old name" "new name") (26 "a/a pic.png" "b/a pic.png"))"#
        );
        // The signature is not a line taken away from the last hunk.
        assert_eq!(
            printed(
                "(mapcar (lambda (hunk) (nth 1 (diff--body hunk))) (diff--hunks))",
                &env,
                &ctx
            ),
            "(16 22)"
        );
    }

    #[test]
    fn a_line_taken_away_that_begins_with_dashes_is_no_header() {
        let text = "\
--- a/query
+++ b/query
@@ -1,3 +1,3 @@
 select
--- old remark
+++ new remark
@@ -9 +9 @@
-x
+y
";
        let (_sandbox, ctx, env) = patch("dashes", TEN, text);
        assert_eq!(files(&env, &ctx), r#"((1 "a/query" "b/query"))"#);
    }

    #[test]
    fn an_index_line_and_the_header_after_it_are_one_file() {
        let text = "\
Index: notes
===================================================================
--- notes\t(revision 10)
+++ notes\t(working copy)
@@ -1 +1 @@
-one
+1
Index: other
===================================================================
diff --git a/other b/other
--- other\t(revision 10)
+++ other\t(working copy)
@@ -1 +1 @@
-x
+y
";
        let (_sandbox, ctx, env) = patch("index", TEN, text);
        assert_eq!(
            files(&env, &ctx),
            r#"((1 "notes" "notes") (8 "other" "other"))"#
        );
    }

    #[test]
    fn the_diff_of_a_merge_is_read_and_not_applied() {
        let text = "\
diff --cc notes
--- a/notes
+++ b/notes
@@@ -1,3 -1,3 +1,3 @@@
  one
- two
 -2
++TWO
  three
";
        let (_sandbox, ctx, env) = patch("merge", TEN, text);
        assert_eq!(
            printed("(nth 0 (diff--body (car (diff--hunks))))", &env, &ctx),
            r#"((" " "one" nil) ("-" "two" nil) ("-" "2" nil) ("+" "TWO" nil) (" " "three" nil))"#
        );
        press("M-n C-c C-a", &env, &ctx);
        assert_eq!(
            ctx.get_echo_message(),
            "The diff of a merge has more than one old side: change the file itself"
        );
    }

    // -----------------------------------------------------------------------
    // Moving
    // -----------------------------------------------------------------------

    #[test]
    fn the_keys_walk_the_hunks_and_the_files() {
        let two = format!("{PATCH}--- a/other\n+++ b/other\n@@ -1 +1 @@\n-x\n+y\n");
        let (_sandbox, ctx, env) = patch("walk", TEN, &two);
        let line = || printed("(line-number-at-point)", &env, &ctx);
        press("M-n", &env, &ctx);
        assert_eq!(line(), "3");
        press("M-n M-n", &env, &ctx);
        assert_eq!(line(), "18");
        press("M-n", &env, &ctx);
        assert_eq!(ctx.get_echo_message(), "No more hunks");
        press("M-P", &env, &ctx);
        assert_eq!(line(), "16", "the header of this file");
        press("M-P", &env, &ctx);
        assert_eq!(line(), "1", "and then of the one before");
        run("(goto-line 6)", &env, &ctx);
        press("M-p", &env, &ctx);
        assert_eq!(line(), "3", "from inside a hunk, its own header");
    }

    // -----------------------------------------------------------------------
    // Putting in and taking out
    // -----------------------------------------------------------------------

    #[test]
    fn one_hunk_at_a_time_goes_into_the_file_unsaved() {
        let (sandbox, ctx, env) = patch("apply", TEN, PATCH);
        press("M-n C-c C-a", &env, &ctx);
        assert_eq!(text("notes", &ctx), TEN.replace("two", "TWO"));
        assert_eq!(ctx.get_echo_message(), "Hunk put in notes; not saved yet");
        assert_eq!(sandbox.read("notes"), TEN);
        // Point went on to the next hunk, and the focus stayed here.
        assert_eq!(printed("(line-number-at-point)", &env, &ctx), "9");
        press("C-c C-a", &env, &ctx);
        assert_eq!(text("notes", &ctx), DONE);
        // Each is one step of undo.
        run(
            r#"(with-current-buffer "notes" (lambda () (undo)))"#,
            &env,
            &ctx,
        );
        assert_eq!(text("notes", &ctx), TEN.replace("two", "TWO"));
        press("M-p M-p C-c C-u", &env, &ctx);
        assert_eq!(text("notes", &ctx), TEN);
    }

    #[test]
    fn a_hunk_is_found_where_its_lines_have_gone() {
        let moved = format!(
            "zero\nzero\n{}",
            TEN.replace("six\n", "six\nsix and a half\n")
        );
        let (_sandbox, ctx, env) = patch("moved", &moved, PATCH);
        press("M-n C-c C-a", &env, &ctx);
        assert_eq!(
            ctx.get_echo_message(),
            "Hunk put in notes (2 lines down); not saved yet"
        );
        press("C-c C-a", &env, &ctx);
        assert_eq!(
            ctx.get_echo_message(),
            "Hunk put in notes (3 lines down); not saved yet"
        );
    }

    #[test]
    fn a_hunk_goes_in_when_the_line_beside_it_has_changed() {
        let near = TEN.replace("four", "FOUR");
        let (_sandbox, ctx, env) = patch("fuzz", &near, PATCH);
        press("M-n C-c C-a", &env, &ctx);
        assert_eq!(
            ctx.get_echo_message(),
            "Hunk put in notes (fuzz 1); not saved yet"
        );
        assert_eq!(text("notes", &ctx), near.replace("two", "TWO"));
    }

    #[test]
    fn a_hunk_goes_in_among_other_blanks_and_leaves_them() {
        let indented = "{\n\tlet a;\n\tlet b;\n\tlet c;\n}\n";
        let spaced = "\
--- a/notes
+++ b/notes
@@ -1,5 +1,5 @@
 {
     let a;
-    let b;
+    let two;
     let c;
 }
";
        let (_sandbox, ctx, env) = patch("blanks", indented, spaced);
        press("M-n C-c C-a", &env, &ctx);
        assert_eq!(
            text("notes", &ctx),
            "{\n\tlet a;\n    let two;\n\tlet c;\n}\n"
        );
        assert_eq!(
            ctx.get_echo_message(),
            "Hunk put in notes (other blanks); not saved yet"
        );
    }

    #[test]
    fn what_is_there_already_can_be_taken_out_instead() {
        let (_sandbox, ctx, env) = patch("already", DONE, PATCH);
        press("M-n C-c C-a y", &env, &ctx);
        assert_eq!(text("notes", &ctx), DONE.replace("TWO", "two"));
        assert_eq!(
            ctx.get_echo_message(),
            "Hunk taken out of notes; not saved yet"
        );
    }

    #[test]
    fn every_hunk_goes_in_or_none_does() {
        let (_sandbox, ctx, env) = patch("all", TEN, PATCH);
        run("(diff-apply-buffer)", &env, &ctx);
        assert_eq!(text("notes", &ctx), DONE);
        assert_eq!(
            ctx.get_echo_message(),
            "2 hunks put in notes; not saved yet"
        );
        run("(diff-apply-buffer t)", &env, &ctx);
        assert_eq!(text("notes", &ctx), TEN);

        let (_sandbox, ctx, env) = patch("none", &TEN.replace("ten", "X"), PATCH);
        run("(diff-apply-buffer)", &env, &ctx);
        assert_eq!(text("notes", &ctx), TEN.replace("ten", "X"));
        assert_eq!(
            ctx.get_echo_message(),
            "notes does not have these lines as the diff does: nothing was changed"
        );
        assert_eq!(
            printed("(line-number-at-point)", &env, &ctx),
            "9",
            "point is on the hunk that is not there"
        );
    }

    #[test]
    fn only_the_lines_selected_change() {
        let (_sandbox, ctx, env) = patch("lines", TEN, PATCH);
        goto("+eleven", &env, &ctx);
        run("(set-mark (point)) (end-of-line)", &env, &ctx);
        press("C-c C-a", &env, &ctx);
        assert_eq!(text("notes", &ctx), format!("{TEN}eleven\n"));

        let (_sandbox, ctx, env) = patch("lines-out", DONE, PATCH);
        goto("+eleven", &env, &ctx);
        run("(set-mark (point)) (end-of-line)", &env, &ctx);
        press("C-c C-u", &env, &ctx);
        assert_eq!(text("notes", &ctx), DONE.replace("eleven\n", ""));
    }

    #[test]
    fn a_removed_line_selected_alone_goes_and_the_added_one_does_not_come() {
        let (_sandbox, ctx, env) = patch("removed", TEN, PATCH);
        goto("-two", &env, &ctx);
        run("(set-mark (point)) (forward-line 1)", &env, &ctx);
        press("C-c C-a", &env, &ctx);
        assert_eq!(text("notes", &ctx), TEN.replace("two\n", ""));
    }

    #[test]
    fn the_newline_missing_at_the_end_comes_and_goes_with_its_line() {
        let text_ = "\
--- a/notes
+++ b/notes
@@ -1,2 +1,2 @@
 one
-two
\\ No newline at end of file
+two
";
        let (_sandbox, ctx, env) = patch("bare", "one\ntwo", text_);
        press("M-n C-c C-a", &env, &ctx);
        assert_eq!(text("notes", &ctx), "one\ntwo\n");
        press("M-p C-c C-u", &env, &ctx);
        assert_eq!(text("notes", &ctx), "one\ntwo");
    }

    /// A change of the last newline alone is there or is not, and a file that
    /// has it already does not get another line.
    #[test]
    fn a_last_newline_that_is_there_already_is_not_added_again() {
        let text_ = "\
--- a/notes
+++ b/notes
@@ -1,2 +1,2 @@
 one
-two
\\ No newline at end of file
+two
";
        let (_sandbox, ctx, env) = patch("newline", "one\ntwo\n", text_);
        press("M-n C-c C-a", &env, &ctx);
        assert_eq!(text("notes", &ctx), "one\ntwo\n");
        press("n", &env, &ctx);
        press("C-c C-u", &env, &ctx);
        assert_eq!(text("notes", &ctx), "one\ntwo");
        assert_eq!(
            ctx.get_echo_message(),
            "Hunk taken out of notes; not saved yet"
        );
    }

    /// A patch that does not change the last newline leaves it as it is in
    /// the file, whichever the two have.
    #[test]
    fn a_last_newline_the_patch_does_not_change_stays_as_it_is() {
        let with = "--- a/notes\n+++ b/notes\n@@ -1,2 +1,2 @@\n one\n-two\n+TWO\n";
        let without = "\
--- a/notes
+++ b/notes
@@ -1,2 +1,2 @@
 one
-two
\\ No newline at end of file
+TWO
\\ No newline at end of file
";
        let (_sandbox, ctx, env) = patch("kept-out", "one\ntwo", with);
        press("M-n C-c C-a", &env, &ctx);
        assert_eq!(text("notes", &ctx), "one\nTWO");
        let (_sandbox, ctx, env) = patch("kept-in", "one\ntwo\n", without);
        press("M-n C-c C-a", &env, &ctx);
        assert_eq!(text("notes", &ctx), "one\nTWO\n");
    }

    /// The patch of a file whose lines end with CR LF has the CR in it.
    #[test]
    fn a_patch_with_the_returns_of_its_file_goes_into_the_buffer() {
        let text_ = "--- a/notes\n+++ b/notes\n@@ -1,3 +1,3 @@\n one\r\n-two\r\n+TWO\r\n three\r\n";
        let long: String = (0..9).map(|n| format!("remark {n}\n")).collect();
        let (_sandbox, ctx, env) = patch(
            "returns",
            "one\r\ntwo\r\nthree\r\n",
            &format!("{long}{text_}"),
        );
        press("M-n C-c C-a", &env, &ctx);
        assert_eq!(text("notes", &ctx), "one\nTWO\nthree\n");
        assert_eq!(ctx.get_echo_message(), "Hunk put in notes; not saved yet");
    }

    /// The patch of a file that begins with a signature has it in its first
    /// line, and the buffer does not.
    #[test]
    fn a_patch_of_the_first_line_goes_into_a_file_with_a_signature() {
        let text_ = "--- a/notes\n+++ b/notes\n@@ -1,2 +1,2 @@\n-\u{feff}one\n+\u{feff}ONE\n two\n";
        let (sandbox, ctx, env) = patch("signature", "\u{feff}one\ntwo\n", text_);
        press("M-n C-c C-a", &env, &ctx);
        assert_eq!(text("notes", &ctx), "ONE\ntwo\n");
        assert_eq!(ctx.get_echo_message(), "Hunk put in notes; not saved yet");
        run("(with-current-buffer \"notes\" 'save-buffer)", &env, &ctx);
        assert_eq!(sandbox.read("notes"), "\u{feff}ONE\ntwo\n");
    }

    #[test]
    fn a_file_is_made_and_one_emptied_is_deleted_after_a_question() {
        let text_ = "\
--- /dev/null
+++ b/new/file
@@ -0,0 +1,2 @@
+a
+b
--- a/notes
+++ /dev/null
@@ -1,2 +0,0 @@
-one
-two
";
        let (sandbox, ctx, env) = patch("made", "one\ntwo\n", text_);
        press("M-n C-c C-a", &env, &ctx);
        assert_eq!(text("file", &ctx), "a\nb\n");
        assert_eq!(
            string(
                r#"(with-current-buffer "file" (lambda () (buffer-file-name)))"#,
                &env,
                &ctx
            )
            .replace('\\', "/"),
            sandbox.lisp("new/file")
        );
        press("C-c C-a", &env, &ctx);
        assert_eq!(text("notes", &ctx), "");
        assert!(sandbox.0.join("notes").exists());
        press("y", &env, &ctx);
        assert!(!sandbox.0.join("notes").exists());
        assert!(ctx.with_buffer("notes", |_| ()).is_none());
    }

    #[test]
    fn a_read_only_file_is_left_as_it_is_and_said() {
        let (_sandbox, ctx, env) = patch("locked", TEN, PATCH);
        press("M-n C-c C-t", &env, &ctx);
        assert_eq!(ctx.get_echo_message(), "Can be put in notes");
        run(
            r#"(with-current-buffer "notes" (lambda () (set-buffer-read-only t)))"#,
            &env,
            &ctx,
        );
        press("C-c C-a", &env, &ctx);
        assert_eq!(text("notes", &ctx), TEN);
        assert_eq!(
            ctx.get_echo_message(),
            "notes is read-only: nothing was changed"
        );
    }

    /// Changes made together are made in every file or in none: one that
    /// cannot be changed is found before the first is.
    #[test]
    fn a_read_only_file_keeps_the_others_as_they_are() {
        let two = format!("{PATCH}{}", PATCH.replace("/notes", "/other"));
        let (sandbox, ctx, env) = patch("one-locked", TEN, &two);
        sandbox.file("other", TEN);
        run(
            &format!(
                r#"(find-file-noselect-async "{}"
                     (lambda (buffer)
                       (with-current-buffer buffer (lambda () (set-buffer-read-only t)))))"#,
                sandbox.lisp("other")
            ),
            &env,
            &ctx,
        );
        press("C-c <ret> a", &env, &ctx);
        assert_eq!(
            ctx.get_echo_message(),
            "other is read-only: nothing was changed"
        );
        assert_eq!(text("notes", &ctx), TEN);
        assert_eq!(text("other", &ctx), TEN);
    }

    #[test]
    fn a_file_that_is_not_found_is_asked_for_and_its_directory_kept() {
        let (ctx, env) = editor();
        let sandbox = Sandbox::new("asked");
        let there = sandbox.file("tree/src/notes", TEN);
        sandbox.file("tree/src/other", "x\n");
        let two = PATCH
            .replace("a/notes", "a/src/notes")
            .replace("b/notes", "b/src/notes")
            + "--- a/src/other\n+++ b/src/other\n@@ -1 +1 @@\n-x\n+y\n";
        sandbox.open("patches/change.patch", &two, &env, &ctx);
        run("(set-major-mode 'diff-mode)", &env, &ctx);
        press("M-n C-c C-a", &env, &ctx);
        run(
            &format!(r#"(diff--answer-file "{}")"#, lisp_path(&there)),
            &env,
            &ctx,
        );
        assert_eq!(text("notes", &ctx), TEN.replace("two", "TWO"));
        press("C-g", &env, &ctx);
        run(r#"(switch-to-buffer "change.patch")"#, &env, &ctx);
        goto("--- a/src/other", &env, &ctx);
        press("C-c C-a", &env, &ctx);
        assert_eq!(text("other", &ctx), "y\n", "found without being asked for");
    }

    // -----------------------------------------------------------------------
    // The place in the file
    // -----------------------------------------------------------------------

    #[test]
    fn a_line_of_the_diff_leads_to_its_place() {
        let moved = format!("zero\n{TEN}");
        let (_sandbox, ctx, env) = patch("source", &moved, PATCH);
        goto("+eleven", &env, &ctx);
        press("C-c C-c", &env, &ctx);
        // The change is not in: the place is that of the lines before it.
        assert_eq!(
            printed("(list (current-buffer) (line-number-at-point))", &env, &ctx),
            r#"("notes" 12)"#
        );
        run("(select-window (car (window-list)))", &env, &ctx);
        run(r#"(switch-to-buffer "change.patch")"#, &env, &ctx);
        goto(" three", &env, &ctx);
        run("(forward-char 3) (diff-show-source)", &env, &ctx);
        assert_eq!(
            printed(
                r#"(list (current-buffer)
                         (with-current-buffer "notes"
                           (lambda () (list (line-number-at-point) (current-column)))))"#,
                &env,
                &ctx
            ),
            r#"("change.patch" (4 2))"#
        );
    }

    // -----------------------------------------------------------------------
    // Editing the diff
    // -----------------------------------------------------------------------

    #[test]
    fn a_hunk_is_split_and_each_half_counts_its_own() {
        let (_sandbox, ctx, env) = patch("split", TEN, PATCH);
        goto("+eleven", &env, &ctx);
        press("C-c C-s", &env, &ctx);
        let now = text("change.patch", &ctx);
        assert!(
            now.ends_with(
                "@@ -7,4 +7,4 @@\n seven\n eight\n nine\n-ten\n+TEN\n@@ -10,0 +11 @@\n+eleven\n"
            ),
            "{now}"
        );
        press("M-p M-p C-c C-a", &env, &ctx);
        assert_eq!(text("notes", &ctx), TEN.replace("ten", "TEN"));
    }

    /// A half with no line of the old text names the line before it, and goes
    /// in after that one: with no lines around it nothing else says where.
    #[test]
    fn a_half_that_only_adds_goes_in_after_the_line_it_names() {
        let text_ = "--- a/notes\n+++ b/notes\n@@ -3 +3,2 @@\n-three\n+THREE\n+and a half\n";
        let (_sandbox, ctx, env) = patch("split-adds", TEN, text_);
        goto("+and a half", &env, &ctx);
        press("C-c C-s", &env, &ctx);
        assert!(
            text("change.patch", &ctx)
                .ends_with("@@ -3 +3 @@\n-three\n+THREE\n@@ -3,0 +4 @@\n+and a half\n"),
            "{}",
            text("change.patch", &ctx)
        );
        goto("+and a half", &env, &ctx);
        press("C-c C-a", &env, &ctx);
        assert_eq!(
            text("notes", &ctx),
            TEN.replace("three\n", "three\nand a half\n")
        );
    }

    #[test]
    fn a_diff_turned_round_twice_is_itself() {
        let git = format!(
            "diff --git a/notes b/notes\nindex 1111111..2222222 100644\n{PATCH}\
             diff --git a/new b/new\nnew file mode 100644\nindex 0000000..3333333\n\
             --- /dev/null\n+++ b/new\n@@ -0,0 +1 @@\n+a\n\\ No newline at end of file\n"
        );
        let (_sandbox, ctx, env) = patch("round", TEN, &git);
        press("C-c C-r", &env, &ctx);
        let turned = text("change.patch", &ctx);
        assert!(turned.contains("index 2222222..1111111 100644\n--- b/notes\n+++ a/notes\n"));
        assert!(turned.contains("@@ -7,5 +7,4 @@\n seven\n eight\n nine\n-TEN\n-eleven\n+ten\n"));
        assert!(turned.contains("deleted file mode 100644\nindex 3333333..0000000\n--- b/new\n+++ /dev/null\n@@ -1 +0,0 @@\n-a\n\\ No newline"));
        press("C-c C-r", &env, &ctx);
        assert_eq!(text("change.patch", &ctx), git);
    }

    #[test]
    fn hunks_and_files_are_taken_off_the_diff() {
        let two = format!("{PATCH}--- a/other\n+++ b/other\n@@ -1 +1 @@\n-x\n+y\n");
        let (_sandbox, ctx, env) = patch("kill", TEN, &two);
        press("M-n M-k", &env, &ctx);
        assert_eq!(
            text("change.patch", &ctx),
            two.replace("@@ -1,4 +1,4 @@\n one\n-two\n+TWO\n three\n four\n", "")
        );
        goto("+y", &env, &ctx);
        press("M-k", &env, &ctx);
        assert!(
            text("change.patch", &ctx).ends_with("+TEN\n+eleven\n"),
            "the header of a file goes with its last hunk"
        );
        press("M-P M-K", &env, &ctx);
        assert_eq!(text("change.patch", &ctx), "");
    }

    #[test]
    fn saving_a_patch_counts_its_lines_again() {
        let (sandbox, ctx, env) = patch("count", TEN, PATCH);
        goto("+TWO", &env, &ctx);
        run(r#"(insert "+2\n+2\n") (save-buffer)"#, &env, &ctx);
        let now = sandbox.read("change.patch");
        assert!(now.contains("@@ -1,4 +1,6 @@\n"), "{now}");
        assert!(now.contains("@@ -7,4 +9,5 @@\n"), "{now}");
        run("(diff-apply-buffer)", &env, &ctx);
        assert_eq!(text("notes", &ctx), DONE.replace("TWO", "2\n2\nTWO"));
    }

    #[test]
    fn the_blanks_of_a_hunk_can_be_left_out_of_it() {
        let text_ = "\
--- a/notes
+++ b/notes
@@ -11,3 +21,3 @@
-  one
-two
-three
+one
+TWO
+three 
";
        let (_sandbox, ctx, env) = patch("space", TEN, text_);
        press("M-n C-c C-w", &env, &ctx);
        assert_eq!(
            text("change.patch", &ctx),
            "--- a/notes\n+++ b/notes\n@@ -11,3 +21,3 @@\n one\n-two\n+TWO\n three \n"
        );
    }

    // -----------------------------------------------------------------------
    // Comparisons made here
    // -----------------------------------------------------------------------

    #[test]
    fn a_comparison_is_the_patch_from_one_to_the_other() {
        let (ctx, env) = editor();
        buffer("old", TEN, &env, &ctx);
        buffer("new", DONE, &env, &ctx);
        assert_eq!(
            string(r#"(diff-text "old" "new" "a/notes" "b/notes")"#, &env, &ctx),
            PATCH
                .replace("@@ -1,4 +1,4 @@", "@@ -1,5 +1,5 @@")
                .replace(" four\n@@", " four\n five\n@@")
                .replace("@@ -7,4 +7,5 @@", "@@ -7,4 +7,5 @@ six")
        );
        assert!(
            run(r#"(diff-text "old" "old" "a" "b")"#, &env, &ctx).is_nil(),
            "nothing for two texts that are the same"
        );
    }

    /// The text of OLD with the patch to NEW put in is NEW, whatever is at
    /// their ends.
    #[test]
    fn what_a_comparison_writes_makes_one_text_the_other() {
        let texts = [
            "", "\n", "a", "a\n", "a\nb", "a\nb\n", "b\na\n", "\n\na\n", TEN, DONE,
        ];
        let (sandbox, ctx, env) = patch("both", "", "");
        for old in texts {
            for new in texts {
                if old == new {
                    continue;
                }
                buffer("old", old, &env, &ctx);
                buffer("new", new, &env, &ctx);
                let made = string(r#"(diff-text "old" "new" "a/notes" "b/notes")"#, &env, &ctx);
                for (from, to, reverse) in [(old, new, "nil"), (new, old, "t")] {
                    run(
                        &format!(r#"(find-file "{}")"#, sandbox.lisp("notes")),
                        &env,
                        &ctx,
                    );
                    ctx.with_buffer_mut("notes", |b| b.text = GapBuffer::from(from));
                    run(r#"(switch-to-buffer "change.patch")"#, &env, &ctx);
                    ctx.with_buffer_mut("change.patch", |b| {
                        b.text = GapBuffer::from(made.as_str());
                        b.is_modified = true;
                    });
                    run("(buffer-put 'diff--contents nil)", &env, &ctx);
                    run(&format!("(diff-apply-buffer {reverse})"), &env, &ctx);
                    assert_eq!(
                        text("notes", &ctx),
                        to,
                        "from {from:?} with {made:?}: {}",
                        ctx.get_echo_message()
                    );
                }
            }
        }
    }

    #[test]
    fn a_change_taken_out_of_a_comparison_leaves_it() {
        let (ctx, env) = editor();
        buffer("old", TEN, &env, &ctx);
        buffer("new", DONE, &env, &ctx);
        run(r#"(diff-buffers "old" "new")"#, &env, &ctx);
        assert_eq!(printed("(current-buffer)", &env, &ctx), r#""*diff*""#);
        press("n u", &env, &ctx);
        assert_eq!(text("new", &ctx), DONE.replace("TWO", "two"));
        assert_eq!(text("old", &ctx), TEN);
        assert_eq!(printed("(length (diff--hunks))", &env, &ctx), "1");
        press("a", &env, &ctx);
        assert_eq!(text("old", &ctx), DONE.replace("TWO", "two"));
        assert_eq!(text("*diff*", &ctx), "");
        assert_eq!(ctx.get_echo_message(), "No differences left");
        press("q", &env, &ctx);
        assert_eq!(printed("(count-windows)", &env, &ctx), "1");
    }

    #[test]
    fn a_buffer_is_compared_with_its_file() {
        let (ctx, env) = editor();
        let sandbox = Sandbox::new("saved");
        sandbox.open("notes", TEN, &env, &ctx);
        run(r#"(goto-line 2) (insert "one and a half\n")"#, &env, &ctx);
        run("(diff-buffer-with-file)", &env, &ctx);
        assert_eq!(
            text("*diff*", &ctx),
            "--- a/notes\n+++ b/notes\n@@ -1,4 +1,5 @@\n one\n+one and a half\n two\n three\n four\n"
        );
        press("n a", &env, &ctx);
        assert!(
            ctx.get_echo_message()
                .starts_with("Save the buffer to put its changes in ")
        );
        press("u", &env, &ctx);
        assert_eq!(text("notes", &ctx), TEN);
    }

    #[test]
    fn blanks_and_context_are_a_matter_of_the_view() {
        let (ctx, env) = editor();
        buffer("old", TEN, &env, &ctx);
        buffer("new", &TEN.replace("five", "five  "), &env, &ctx);
        run(r#"(diff-buffers "old" "new")"#, &env, &ctx);
        assert_eq!(printed("(length (diff--hunks))", &env, &ctx), "1");
        press("- - -", &env, &ctx);
        assert!(text("*diff*", &ctx).ends_with("@@ -5 +5 @@ four\n-five\n+five  \n"));
        press("+", &env, &ctx);
        assert!(text("*diff*", &ctx).contains("@@ -4,3 +4,3 @@"));
        press("w", &env, &ctx);
        assert_eq!(text("*diff*", &ctx), "", "blanks at the end do not count");
        press("w w w", &env, &ctx);
        assert_eq!(printed("(length (diff--hunks))", &env, &ctx), "1");
        run("(setq diff-ignore-space 'all)", &env, &ctx);
        press("g", &env, &ctx);
        assert_eq!(
            printed("(length (diff--hunks))", &env, &ctx),
            "1",
            "every blank counts here, whatever the setting is"
        );
    }

    #[test]
    fn binary_files_are_only_said_to_differ() {
        let (ctx, env) = editor();
        let sandbox = Sandbox::new("binary");
        sandbox.file("a", "x\0y\n");
        sandbox.file("b", "x\0z\n");
        run(
            &format!(r#"(diff "{}" "{}")"#, sandbox.lisp("a"), sandbox.lisp("b")),
            &env,
            &ctx,
        );
        assert!(text("*diff*", &ctx).starts_with("Binary files "));
        assert!(text("*diff*", &ctx).ends_with(" differ\n"));
    }

    #[test]
    fn next_error_walks_the_changes_of_a_comparison() {
        let (ctx, env) = editor();
        let sandbox = Sandbox::new("next");
        sandbox.file("old", TEN);
        sandbox.file("new", DONE);
        run(
            &format!(
                r#"(diff "{}" "{}")"#,
                sandbox.lisp("old"),
                sandbox.lisp("new")
            ),
            &env,
            &ctx,
        );
        press("M-g n", &env, &ctx);
        assert_eq!(
            printed("(list (current-buffer) (line-number-at-point))", &env, &ctx),
            r#"("new" 2)"#
        );
        press("M-g n", &env, &ctx);
        assert_eq!(printed("(line-number-at-point)", &env, &ctx), "10");
    }

    /// The offsets marked in the buffer BUFFER, with the face of each.
    fn words(buffer: &str, ctx: &Ctx) -> Vec<(String, String)> {
        ctx.with_buffer(buffer, |b| {
            let all: Vec<char> = b.text.to_string().chars().collect();
            let mut found: Vec<(usize, String, String)> = b
                .overlays
                .iter()
                .filter(|o| &*o.category == "diff-refine")
                .map(|o| {
                    (
                        o.start,
                        all[o.start..o.end].iter().collect(),
                        o.look
                            .face
                            .map(|face| face.name().to_string())
                            .unwrap_or_default(),
                    )
                })
                .collect();
            found.sort();
            found
                .into_iter()
                .map(|(_, text, face)| (text, face))
                .collect()
        })
        .expect("the buffer")
    }

    #[test]
    fn the_words_that_changed_are_marked_and_not_whole_lines() {
        let text_ = "\
--- a/notes
+++ b/notes
@@ -1,2 +1,2 @@
-let total = sum(values);
+let total = count(values);
 same
@@ -9 +9 @@
-nothing
+in common at all
";
        let (_sandbox, ctx, _env) = patch("words", TEN, text_);
        assert_eq!(
            words("change.patch", &ctx),
            [
                ("sum".to_string(), "diff-refine-removed".to_string()),
                ("count".to_string(), "diff-refine-added".to_string()),
            ]
        );
    }

    /// The note under a last line with no newline is a line of the diff and
    /// none of the file: what comes after it is still where it is, for the
    /// words marked, the lines selected, the place in the file and a split.
    #[test]
    fn what_comes_after_the_note_of_a_missing_newline_is_on_its_own_line() {
        let text_ = "\
--- a/notes
+++ b/notes
@@ -1,2 +1,3 @@
 one
-the last line
\\ No newline at end of file
+the last word
+and more
";
        let old = "one\nthe last line";
        let (_sandbox, ctx, env) = patch("note", old, text_);
        assert_eq!(
            words("change.patch", &ctx),
            [
                ("line".to_string(), "diff-refine-removed".to_string()),
                ("word".to_string(), "diff-refine-added".to_string()),
                ("and more".to_string(), "diff-refine-added".to_string()),
            ]
        );
        assert_eq!(
            printed(
                r#"(mapcar (lambda (line) (cdr (diff--place (diff--hunk-at line) line t)))
                           '(4 5 6 7 8))"#,
                &env,
                &ctx
            ),
            "(0 1 1 1 2)"
        );

        goto("+the last word", &env, &ctx);
        run("(set-mark (point)) (end-of-line)", &env, &ctx);
        press("C-c C-a", &env, &ctx);
        assert_eq!(text("notes", &ctx), "one\nthe last line\nthe last word\n");

        let (_sandbox, ctx, env) = patch("note-split", old, text_);
        goto("\\ No newline at end of file", &env, &ctx);
        press("C-c C-s", &env, &ctx);
        assert_eq!(
            text("change.patch", &ctx),
            text_,
            "a note stays with its line"
        );
        goto("+the last word", &env, &ctx);
        press("C-c C-s", &env, &ctx);
        assert!(
            text("change.patch", &ctx).ends_with(
                "@@ -1,2 +1 @@\n one\n-the last line\n\\ No newline at end of file\n\
                 @@ -2,0 +2,2 @@\n+the last word\n+and more\n"
            ),
            "{}",
            text("change.patch", &ctx)
        );
    }

    // -----------------------------------------------------------------------
    // Directories
    // -----------------------------------------------------------------------

    /// Two trees, compared in the background: returns once the list is there.
    fn directories(name: &str) -> (Sandbox, Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = editor();
        let sandbox = Sandbox::new(name);
        for (path, contents) in [
            ("old/same", "same\n"),
            ("new/same", "same\n"),
            ("old/src/notes", TEN),
            ("new/src/notes", DONE),
            ("old/src/gone", "gone\n"),
            ("new/src/made", "made\n"),
            ("new/.git/config", "left out\n"),
        ] {
            sandbox.file(path, contents);
        }
        run(
            &format!(
                r#"(diff-directories "{}" "{}")"#,
                sandbox.lisp("old"),
                sandbox.lisp("new")
            ),
            &env,
            &ctx,
        );
        compared(&env, &ctx);
        (sandbox, ctx, env)
    }

    /// Waits for the comparison in the background to end.
    fn compared(env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while text("*diff directories*", ctx).starts_with("--- comparing")
            || !run("(running-workers)", env, ctx).is_nil()
        {
            assert!(Instant::now() < deadline, "the comparison did not end");
            ctx.work().run_until_idle(ctx);
            ctx.tick(env);
        }
    }

    fn rows(ctx: &Ctx) -> Vec<String> {
        text("*diff directories*", ctx)
            .lines()
            .skip(4)
            .map(str::to_string)
            .collect()
    }

    #[test]
    fn two_directories_are_listed_by_what_they_have_different() {
        let (_sandbox, ctx, _env) = directories("list");
        assert!(text("*diff directories*", &ctx).starts_with("--- 3 files different ---\n"));
        assert_eq!(rows(&ctx), ["- src/gone", "+ src/made", "~ src/notes"]);
    }

    #[test]
    fn a_file_of_the_list_opens_as_a_comparison_or_by_itself() {
        let (_sandbox, ctx, env) = directories("open");
        goto("~ src/notes", &env, &ctx);
        press("<ret>", &env, &ctx);
        assert!(text("*diff*", &ctx).starts_with("--- a/src/notes\n+++ b/src/notes\n@@"));
        press("q", &env, &ctx);
        assert_eq!(
            printed("(current-buffer)", &env, &ctx),
            r#""*diff directories*""#
        );
        goto("+ src/made", &env, &ctx);
        press("<ret>", &env, &ctx);
        assert_eq!(printed("(current-buffer)", &env, &ctx), r#""made""#);
    }

    #[test]
    fn a_file_is_copied_over_after_a_question_when_it_replaces_one() {
        let (sandbox, ctx, env) = directories("copy");
        goto("~ src/notes", &env, &ctx);
        press(">", &env, &ctx);
        assert_eq!(sandbox.read("new/src/notes"), DONE, "not before the answer");
        press("y", &env, &ctx);
        assert_eq!(sandbox.read("new/src/notes"), TEN);
        assert!(!sandbox.0.join("new/src/notes.replaced").exists());
        assert_eq!(rows(&ctx), ["- src/gone", "+ src/made"]);
        goto("+ src/made", &env, &ctx);
        press("<", &env, &ctx);
        assert_eq!(sandbox.read("old/src/made"), "made\n");
        goto("- src/gone", &env, &ctx);
        press("<", &env, &ctx);
        assert!(ctx.get_echo_message().ends_with(": nothing to copy"));
        press("> g", &env, &ctx);
        compared(&env, &ctx);
        assert_eq!(rows(&ctx), Vec::<String>::new());
    }

    #[test]
    fn the_patch_of_two_directories_makes_what_one_lacks_in_the_other() {
        let (sandbox, ctx, env) = directories("tree");
        press("D", &env, &ctx);
        let whole = text("*diff*", &ctx);
        assert!(whole.contains("--- a/src/gone\n+++ /dev/null\n@@ -1 +0,0 @@\n-gone\n"));
        assert!(whole.contains("--- /dev/null\n+++ b/src/made\n@@ -0,0 +1 @@\n+made\n"));
        goto("+++ b/src/made", &env, &ctx);
        press("a", &env, &ctx);
        assert_eq!(text("made", &ctx), "made\n");
        assert_eq!(
            string(
                r#"(with-current-buffer "made" (lambda () (buffer-file-name)))"#,
                &env,
                &ctx
            )
            .replace('\\', "/"),
            sandbox.lisp("old/src/made")
        );
        assert!(
            !text("*diff*", &ctx).contains("src/made"),
            "the two sides are the same now, in their buffers"
        );
        assert!(
            ctx.windows(|w| w.root().window_ids().len()) == 2,
            "the file made opened in no window of its own"
        );
    }

    // -----------------------------------------------------------------------
    // The window beside
    // -----------------------------------------------------------------------

    #[test]
    fn quitting_gives_every_window_back_what_it_had() {
        let (ctx, env) = editor();
        for name in ["list", "view", "file"] {
            buffer(name, name, &env, &ctx);
        }
        let shown = || {
            printed(
                "(list (current-buffer) (mapcar 'window-buffer (window-list)))",
                &env,
                &ctx,
            )
        };
        run(r#"(switch-to-buffer "list")"#, &env, &ctx);
        run(r#"(display-buffer-beside "view" t)"#, &env, &ctx);
        assert_eq!(shown(), r#"("view" ("list" "view"))"#);
        // From the view, the window beside is the list's.
        run(r#"(display-buffer-beside "file")"#, &env, &ctx);
        assert_eq!(shown(), r#"("view" ("file" "view"))"#);
        run("(quit-window)", &env, &ctx);
        assert_eq!(shown(), r#"("list" ("list"))"#);
        // A window that was there is not closed: it shows again what it had.
        run("(split-window-below) (other-window 1)", &env, &ctx);
        run(r#"(switch-to-buffer "file") (other-window 1)"#, &env, &ctx);
        run(r#"(display-buffer-beside "view" t)"#, &env, &ctx);
        assert_eq!(shown(), r#"("view" ("list" "view"))"#);
        run("(quit-window)", &env, &ctx);
        assert_eq!(shown(), r#"("list" ("list" "file"))"#);
    }

    /// The cost of a command must not grow with the square of the diff.
    #[test]
    fn a_long_comparison_is_within_the_fuel_of_a_command() {
        let (ctx, env) = editor();
        let old: String = (0..20_000).map(|n| format!("line number {n}\n")).collect();
        let new: String = (0..20_000)
            .map(|n| {
                if n % 20 == 3 {
                    format!("the line {n}\n")
                } else {
                    format!("line number {n}\n")
                }
            })
            .collect();
        buffer("old", &old, &env, &ctx);
        buffer("new", &new, &env, &ctx);
        let meter = ctx.fuel_meter();
        let (_, making) =
            risp::measure(&meter, || run(r#"(diff-buffers "old" "new")"#, &env, &ctx));
        assert_eq!(printed("(length (diff--hunks))", &env, &ctx), "1000");
        let (_, taking) = risp::measure(&meter, || run("(diff-apply-buffer t)", &env, &ctx));
        assert_eq!(text("new", &ctx), old);
        assert!(making < 5_000_000, "{making}");
        assert!(taking < 5_000_000, "{taking}");
    }
}
