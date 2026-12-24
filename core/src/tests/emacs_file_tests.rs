//! The functions on file names and local files of Emacs Lisp:
//! file-name-extension, file-name-sans-extension, file-name-base,
//! file-relative-name, abbreviate-file-name, file-name-concat,
//! file-readable-p, directory-files, insert-file-contents and write-region.
//! The answers are Emacs 29's, positions counted from 0 as they are here,
//! but where the manual says they differ.
//!
//! Design: `doc/architettura-editor.typ, <disco>`.
#[cfg(test)]
mod tests {
    use crate::buffer::gap_buffer::GapBuffer;
    use crate::editor::{EditorState, create_global_env};
    use risp::{Env, LispExp, Parser, eval, write_readable};
    use std::path::PathBuf;
    use std::sync::Arc;

    type Ctx = EditorState<GapBuffer>;

    /// Returns an editor whose current buffer holds TEXT, point at 0.
    fn editor(text: &str) -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        ctx.with_current_buffer_mut(|b| b.text = GapBuffer::from(text));
        (ctx, env)
    }

    /// Runs SRC and returns its answer as Lisp prints it; an error answers as
    /// `condition-case` sees it, the condition and its data.
    fn answer(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> String {
        let caught = format!("(condition-case e (progn {src}) (error e))");
        let ast = Parser::new(&caught).next().expect("test source must parse");
        let value: LispExp<Ctx> =
            eval(&ast, env.clone(), ctx).unwrap_or_else(|why| panic!("evaluating {src}: {why:?}"));
        write_readable(&value).expect("a value that prints")
    }

    /// Runs each source in a buffer holding TEXT, one after another, and
    /// compares what it answers.
    fn check(text: &str, cases: &[(&str, &str)]) {
        let (ctx, env) = editor(text);
        for (src, expected) in cases {
            assert_eq!(answer(src, &env, &ctx), *expected, "{src}");
        }
    }

    /// Returns SRC as a Lisp string.
    fn quoted(src: &str) -> String {
        format!("{src:?}")
    }

    /// A directory of its own for a test, made empty, with the files Emacs's
    /// answers were taken from; taken away when dropped.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Scratch {
            let dir = std::env::temp_dir()
                .join(format!("rsedit-emacs-files-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(dir.join("sub")).expect("scratch directory");
            for (file, bytes) in [
                ("a.txt", &b"hello\nworld\n"[..]),
                ("b.org", b"x"),
                ("crlf.txt", b"caf\xc3\xa9\r\nline2\r\n"),
                ("latin.txt", b"caf\xe9"),
            ] {
                std::fs::write(dir.join(file), bytes).expect("scratch file");
            }
            Scratch(dir)
        }

        /// The name of FILE in the directory, as a Lisp string.
        fn file(&self, file: &str) -> String {
            quoted(&self.0.join(file).to_string_lossy())
        }

        /// The directory's name with a separator at its end.
        fn dir(&self) -> String {
            format!("{}/", self.0.to_string_lossy())
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_name_is_taken_apart_at_its_last_period() {
        let (ctx, env) = editor("");
        // NAME, its extension, with PERIOD, without it, its base.
        for (name, extension, with_period, sans, base) in [
            ("foo.c", "\"c\"", "\".c\"", "foo", "foo"),
            ("foo", "nil", "\"\"", "foo", "foo"),
            (".emacs", "nil", "\"\"", ".emacs", ".emacs"),
            (".emacs.el", "\"el\"", "\".el\"", ".emacs", ".emacs"),
            ("foo.", "\"\"", "\".\"", "foo", "foo"),
            ("foo.tar.gz", "\"gz\"", "\".gz\"", "foo.tar", "foo.tar"),
            ("/a.b/c", "nil", "\"\"", "/a.b/c", "c"),
            ("/a.b/c.d", "\"d\"", "\".d\"", "/a.b/c", "c"),
            ("foo.c~", "\"c\"", "\".c\"", "foo", "foo"),
            ("foo.c.~1~", "\"c\"", "\".c\"", "foo", "foo"),
            ("foo.js.~HEAD~1~", "\"js\"", "\".js\"", "foo", "foo"),
            ("dir/foo.c", "\"c\"", "\".c\"", "dir/foo", "foo"),
            ("a.b/", "nil", "\"\"", "a.b/", ""),
            ("", "nil", "\"\"", "", ""),
            (".", "nil", "\"\"", ".", "."),
            ("..", "\"\"", "\".\"", ".", "."),
            ("..x", "\"x\"", "\".x\"", ".", "."),
            ("foo.~", "\"\"", "\".\"", "foo", "foo"),
        ] {
            let name = quoted(name);
            for (src, expected) in [
                (
                    format!("(file-name-extension {name})"),
                    extension.to_string(),
                ),
                (
                    format!("(file-name-extension {name} t)"),
                    with_period.to_string(),
                ),
                (format!("(file-name-sans-extension {name})"), quoted(sans)),
                (format!("(file-name-base {name})"), quoted(base)),
            ] {
                assert_eq!(answer(&src, &env, &ctx), expected, "{src}");
            }
        }
        for (src, expected) in [
            (
                "(file-name-extension 'x)",
                "(wrong-type-argument \"String\" x)",
            ),
            ("(file-name-extension)", "(wrong-number-of-arguments 1 0)"),
            ("(file-name-base)", "(wrong-type-argument \"String\" nil)"),
        ] {
            assert_eq!(answer(src, &env, &ctx), expected, "{src}");
        }
    }

    #[test]
    fn file_relative_name_climbs_to_the_directory_both_share() {
        check(
            "",
            &[
                (r#"(file-relative-name "/a/b/c" "/a/b/")"#, r#""c""#),
                (r#"(file-relative-name "/a/b/c" "/a/b")"#, r#""c""#),
                (
                    r#"(file-relative-name "/a/b/c" "/a/x/y")"#,
                    r#""../../b/c""#,
                ),
                (
                    r#"(file-relative-name "/etc/hosts" "/home/me")"#,
                    r#""../../etc/hosts""#,
                ),
                (r#"(file-relative-name "/a/b" "/a/b")"#, "\".\""),
                // The name expanded loses its separator, as expand-file-name
                // takes it away here, where Emacs keeps it and answers "./".
                (r#"(file-relative-name "/a/b/" "/a/b")"#, "\".\""),
                (r#"(file-relative-name "/" "/")"#, r#""./""#),
                (r#"(file-relative-name "/a" "/a/b/c")"#, r#""../..""#),
                (r#"(file-relative-name "/a/b/../c" "/a")"#, r#""c""#),
                (r#"(file-relative-name "/" "/a")"#, r#""../""#),
                (r#"(file-relative-name "/a/bc" "/a/b")"#, r#""../bc""#),
                (
                    r#"(equal (file-relative-name "c" "/a/") (concat ".." (expand-file-name "c")))"#,
                    "t",
                ),
                (
                    r#"(file-relative-name "/ssh:dev:/a/b" "/a")"#,
                    r#""/ssh:dev:/a/b""#,
                ),
                (
                    r#"(file-relative-name "/ssh:dev:/a/b" "/ssh:dev:/a/x")"#,
                    r#""../b""#,
                ),
                (
                    r#"(file-relative-name (expand-file-name "x/y"))"#,
                    r#""x/y""#,
                ),
            ],
        );
    }

    #[test]
    fn file_name_concat_puts_one_separator_between_components() {
        check(
            "",
            &[
                (r#"(file-name-concat "foo" "bar")"#, r#""foo/bar""#),
                (r#"(file-name-concat "foo/" "bar")"#, r#""foo/bar""#),
                (
                    r#"(file-name-concat "foo" "bar/" "zot")"#,
                    r#""foo/bar/zot""#,
                ),
                (r#"(file-name-concat "foo" nil "" "bar")"#, r#""foo/bar""#),
                (r#"(file-name-concat "foo")"#, r#""foo""#),
                (r#"(file-name-concat "foo/")"#, r#""foo/""#),
                (r#"(file-name-concat "" "bar")"#, r#""bar""#),
                (r#"(file-name-concat "foo//" "bar")"#, r#""foo//bar""#),
                (r#"(file-name-concat "foo" "/bar")"#, r#""foo//bar""#),
                (r#"(file-name-concat "foo" "bar/")"#, r#""foo/bar/""#),
                (r#"(file-name-concat nil "bar")"#, r#""bar""#),
                (
                    r#"(file-name-concat "foo" 'x)"#,
                    r#"(wrong-type-argument "String" x)"#,
                ),
                ("(file-name-concat)", "(wrong-number-of-arguments 1 0)"),
            ],
        );
    }

    #[test]
    fn abbreviate_file_name_writes_the_home_as_a_tilde() {
        let (ctx, env) = editor("");
        let home = answer(r#"(expand-file-name "~")"#, &env, &ctx);
        for (src, expected) in [
            (r#"(abbreviate-file-name "/etc/hosts")"#, r#""/etc/hosts""#),
            (
                r#"(abbreviate-file-name "/ssh:dev:/home/me")"#,
                r#""/ssh:dev:/home/me""#,
            ),
            (r#"(abbreviate-file-name "rel/x")"#, r#""rel/x""#),
        ] {
            assert_eq!(answer(src, &env, &ctx), expected, "{src}");
        }
        if home == r#""/""# {
            return;
        }
        for (src, expected) in [
            (
                r#"(abbreviate-file-name (expand-file-name "~/x/y"))"#,
                r#""~/x/y""#,
            ),
            (r#"(abbreviate-file-name (expand-file-name "~"))"#, r#""~""#),
            (
                r#"(abbreviate-file-name (concat (expand-file-name "~") "/"))"#,
                r#""~/""#,
            ),
            (
                r#"(equal (abbreviate-file-name (concat (expand-file-name "~") "xx"))
                          (concat (expand-file-name "~") "xx"))"#,
                "t",
            ),
        ] {
            assert_eq!(answer(src, &env, &ctx), expected, "{src}");
        }
    }

    #[test]
    fn directory_files_lists_dot_and_dot_dot_too() {
        let scratch = Scratch::new("listing");
        let dir = quoted(&scratch.dir());
        let full: Vec<String> = [".", "..", "a.txt", "b.org", "crlf.txt", "latin.txt", "sub"]
            .iter()
            .map(|name| quoted(&format!("{}{name}", scratch.dir())))
            .collect();
        check(
            "",
            &[
                (
                    &format!("(directory-files {dir})"),
                    r#"("." ".." "a.txt" "b.org" "crlf.txt" "latin.txt" "sub")"#,
                ),
                (
                    &format!("(directory-files {})", scratch.file("")),
                    r#"("." ".." "a.txt" "b.org" "crlf.txt" "latin.txt" "sub")"#,
                ),
                (
                    &format!("(directory-files {dir} t)"),
                    &format!("({})", full.join(" ")),
                ),
                (
                    &format!(r#"(directory-files {dir} nil "\\.txt$")"#),
                    r#"("a.txt" "crlf.txt" "latin.txt")"#,
                ),
                (
                    &format!("(sort (directory-files {dir} nil nil t) #'string<)"),
                    r#"("." ".." "a.txt" "b.org" "crlf.txt" "latin.txt" "sub")"#,
                ),
                (
                    &format!("(length (directory-files {dir} nil nil nil 2))"),
                    "2",
                ),
                (
                    &format!(r#"(directory-files {dir} nil "\\.org$" nil 5)"#),
                    r#"("b.org")"#,
                ),
                (
                    &format!("(directory-files {})", scratch.file("nope")),
                    &format!(
                        r#"(file-missing "Opening directory" "No such file or directory" {})"#,
                        scratch.file("nope")
                    ),
                ),
                (
                    &format!("(directory-files {})", scratch.file("a.txt")),
                    &format!(
                        r#"(file-error "Opening directory" "Not a directory" {})"#,
                        scratch.file("a.txt")
                    ),
                ),
                (
                    &format!(
                        r#"(condition-case e (directory-files {dir} nil "[") (error (car e)))"#
                    ),
                    "invalid-regexp",
                ),
                (
                    r#"(directory-files "/ssh:dev:/tmp")"#,
                    r#"(file-error "Opening directory" "Not a local file" "/ssh:dev:/tmp")"#,
                ),
                (&format!("(file-readable-p {})", scratch.file("a.txt")), "t"),
                (
                    &format!("(file-readable-p {})", scratch.file("nope")),
                    "nil",
                ),
                (&format!("(file-readable-p {dir})"), "t"),
            ],
        );
    }

    #[test]
    fn insert_file_contents_inserts_after_point() {
        let scratch = Scratch::new("insert");
        let a = scratch.file("a.txt");
        check(
            "XY",
            &[
                (
                    &format!("(goto-char 1) (insert-file-contents {a})"),
                    &format!("({a} 12)"),
                ),
                (
                    "(list (point) (buffer-string))",
                    "(1 \"Xhello\\nworld\\nY\")",
                ),
            ],
        );
        check(
            "",
            &[
                (
                    &format!("(insert-file-contents {a} nil 2 7)"),
                    &format!("({a} 5)"),
                ),
                ("(buffer-string)", "\"llo\\nw\""),
            ],
        );
        check(
            "",
            &[
                (
                    &format!("(insert-file-contents {a} nil 9 99)"),
                    &format!("({a} 3)"),
                ),
                ("(buffer-string)", "\"ld\\n\""),
            ],
        );
        check(
            "old",
            &[
                (
                    &format!(
                        "(goto-char 3) (insert-file-contents {} nil nil nil t)",
                        scratch.file("b.org")
                    ),
                    &format!("({} 1)", scratch.file("b.org")),
                ),
                ("(list (point) (buffer-string))", "(1 \"x\")"),
            ],
        );
        check(
            "",
            &[
                (
                    &format!("(cadr (insert-file-contents {}))", scratch.file("crlf.txt")),
                    "11",
                ),
                ("(buffer-string)", "\"café\\nline2\\n\""),
                ("(erase-buffer)", "nil"),
                (
                    &format!(
                        "(cadr (insert-file-contents {}))",
                        scratch.file("latin.txt")
                    ),
                    "4",
                ),
                ("(buffer-string)", "\"café\""),
            ],
        );
        check(
            "",
            &[
                (
                    &format!("(insert-file-contents {})", scratch.file("nope")),
                    &format!(
                        r#"(file-missing "Opening input file" "No such file or directory" {})"#,
                        scratch.file("nope")
                    ),
                ),
                (
                    &format!(
                        "(condition-case e (insert-file-contents {}) (error (car e)))",
                        quoted(&scratch.dir())
                    ),
                    "file-error",
                ),
                (
                    r#"(insert-file-contents "/ssh:dev:/x")"#,
                    r#"(file-error "Opening input file" "Not a local file" "/ssh:dev:/x")"#,
                ),
                (
                    &format!("(condition-case e (insert-file-contents {a} t) (error (car e)))"),
                    "error",
                ),
                (
                    &format!("(insert-file-contents {a} nil -1)"),
                    "(wrong-type-argument \"Natural number\" -1)",
                ),
                (
                    &format!(
                        "(set-buffer-read-only t) (list (insert-file-contents {a}) (buffer-size))"
                    ),
                    "(nil 0)",
                ),
            ],
        );
    }

    #[test]
    fn write_region_writes_a_region_a_string_or_the_whole_buffer() {
        let scratch = Scratch::new("write");
        let (w1, w2, w3) = (
            scratch.file("w1.txt"),
            scratch.file("w2.txt"),
            scratch.file("w3.txt"),
        );
        let read =
            |file: &str| std::fs::read_to_string(scratch.0.join(file)).expect("the file written");
        let (ctx, env) = editor("abc\ndef");
        assert_eq!(
            answer(&format!("(write-region 1 4 {w1})"), &env, &ctx),
            "nil"
        );
        assert_eq!(read("w1.txt"), "bc\n");
        let wrote = format!("Wrote {}", scratch.0.join("w1.txt").to_string_lossy());
        assert_eq!(ctx.get_echo_message(), wrote);
        ctx.set_echo_message("");
        assert_eq!(
            answer(&format!("(write-region 4 1 {w1})"), &env, &ctx),
            "nil"
        );
        assert_eq!(read("w1.txt"), "bc\n");
        assert_eq!(
            answer(&format!(r#"(write-region "x" nil {w1})"#), &env, &ctx),
            "nil"
        );
        assert_eq!(read("w1.txt"), "x", "a file written again is replaced");
        assert_eq!(
            answer(&format!("(write-region nil nil {w2})"), &env, &ctx),
            "nil"
        );
        assert_eq!(
            answer(&format!(r#"(write-region "more" nil {w2} t)"#), &env, &ctx),
            "nil"
        );
        assert_eq!(read("w2.txt"), "abc\ndefmore");
        assert_eq!(
            answer(
                &format!("(write-region nil nil {w2} nil nil nil 'excl)"),
                &env,
                &ctx
            ),
            format!(r#"(file-already-exists "File exists" {w2})"#)
        );
        assert_eq!(
            answer(&format!(r#"(write-region "ZZ" nil {w2} 1)"#), &env, &ctx),
            "nil"
        );
        assert_eq!(read("w2.txt"), "aZZ\ndefmore");
        ctx.set_echo_message("");
        assert_eq!(
            answer(
                &format!("(narrow-to-region 1 2) (write-region nil nil {w3} nil 'quiet)"),
                &env,
                &ctx
            ),
            "nil"
        );
        assert_eq!(read("w3.txt"), "abc\ndef");
        assert_eq!(
            ctx.get_echo_message(),
            "",
            "VISIT other than t says nothing"
        );
        assert_eq!(
            answer(&format!("(write-region 0 99 {w3})"), &env, &ctx),
            "(args-out-of-range 0 99)"
        );
        for (src, expected) in [
            (
                format!(r#"(write-region "x" nil {})"#, scratch.file("nodir/w.txt")),
                format!(
                    r#"(file-missing "Opening output file" "No such file or directory" {})"#,
                    scratch.file("nodir/w.txt")
                ),
            ),
            (
                r#"(write-region "x" nil "/ssh:dev:/x")"#.to_string(),
                r#"(file-error "Opening output file" "Not a local file" "/ssh:dev:/x")"#
                    .to_string(),
            ),
            (
                format!(r#"(condition-case e (write-region "x" nil {w3} nil t) (error (car e)))"#),
                "error".to_string(),
            ),
            (
                format!(
                    r#"(condition-case e (write-region "x" nil {w3} nil "other") (error (car e)))"#
                ),
                "error".to_string(),
            ),
            (
                "(write-region nil nil)".to_string(),
                "(wrong-number-of-arguments 3 2)".to_string(),
            ),
        ] {
            assert_eq!(answer(&src, &env, &ctx), expected, "{src}");
        }
        assert_eq!(read("w3.txt"), "abc\ndef");
    }
}
