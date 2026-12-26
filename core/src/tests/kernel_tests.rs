//! The machine code of the kernels: that the next editor finds what one has
//! kept, that a place others can write in is refused, and that whatever goes
//! wrong with the files is no matter to who calls a kernel. What a kernel can
//! hold, and whether its code answers as the interpreter does, is tested in
//! Risp.
//!
//! Design: `doc/architettura-editor.typ, <kernel-compilati>`.
#[cfg(test)]
mod tests {
    use crate::buffer::gap_buffer::GapBuffer;
    use crate::editor::kernels::{FILES_LEFT, MOST_FILES};
    use crate::editor::{EditorState, create_global_env};
    use crate::tests::shipped::man_page;
    use risp::{Env, LispContext, LispExp, Parser, eval, lisp_display};
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::time::{Duration, SystemTime};

    type Ctx = EditorState<GapBuffer>;

    /// A key as Risp makes them.
    const KEY: &str = "0123456789abcdef";

    /// A directory of the test's own, gone when it is.
    struct Sandbox(PathBuf);

    impl Sandbox {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("rsedit-kernels-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("creating the sandbox");
            Sandbox(dir)
        }

        /// The directory the editors of the test keep the code in, which is
        /// not there yet.
        fn kernels(&self) -> PathBuf {
            self.0.join("kernels")
        }
    }

    impl Drop for Sandbox {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// An editor just started, that keeps the code in DIRECTORY.
    fn editor(directory: &Path) -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        let directory = LispExp::string(directory.display().to_string());
        env.set_variable("kernel-cache-directory".into(), directory);
        (ctx, env)
    }

    fn run(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> String {
        let ast = Parser::new(&format!("(progn {src})"))
            .next()
            .expect("the test must parse");
        let value = eval(&ast, env.clone(), ctx).unwrap_or_else(|why| panic!("{src}: {why:?}"));
        lisp_display(&value)
    }

    /// What the log says of the kernels.
    fn said(ctx: &Ctx) -> Vec<String> {
        let mut lines = ctx.get_logs();
        lines.retain(|line| line.contains("Keeping compiled kernels"));
        lines
    }

    /// Returns the names of the files in DIRECTORY, sorted.
    fn names(directory: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(directory)
            .expect("the directory is there")
            .map(|entry| {
                entry
                    .expect("an entry")
                    .file_name()
                    .to_string_lossy()
                    .into()
            })
            .collect();
        names.sort();
        names
    }

    // -- the files ---------------------------------------------------------------

    #[test]
    fn what_one_editor_keeps_the_next_one_reads() {
        let sandbox = Sandbox::new("next");
        let kept = sandbox.kernels();
        let (ctx, env) = editor(&kept);
        assert_eq!(ctx.load_kernel(&env, KEY), None);
        assert!(!kept.exists(), "nothing is made to read");
        ctx.save_kernel(&env, KEY, b"code");
        assert_eq!(names(&kept), [format!("{KEY}.kernel")]);
        assert!(said(&ctx).is_empty(), "{:?}", said(&ctx));

        let (ctx, env) = editor(&kept);
        assert_eq!(ctx.load_kernel(&env, KEY).as_deref(), Some(&b"code"[..]));
        assert_eq!(ctx.load_kernel(&env, "fedcba9876543210"), None);
        // Longer, then shorter: nothing is left of what was there.
        for code in [&b"another code"[..], b"last"] {
            ctx.save_kernel(&env, KEY, code);
            assert_eq!(ctx.load_kernel(&env, KEY).as_deref(), Some(code));
        }
        assert_eq!(names(&kept), [format!("{KEY}.kernel")]);
        assert!(said(&ctx).is_empty(), "{:?}", said(&ctx));
    }

    #[test]
    fn they_are_in_the_cache_directory_until_a_variable_names_another() {
        let sandbox = Sandbox::new("place");
        let (ctx, env) = editor(&sandbox.kernels());
        let cache = crate::paths::app_dir_path(crate::paths::AppDir::Cache).expect("the suite's");
        // No other test uses this key in the directory they all share.
        let key = "00000000cache000";
        let file = cache.join("kernels").join(format!("{key}.kernel"));
        for no_directory in ["nil", "\"\"", "7"] {
            run(
                &format!("(setq kernel-cache-directory {no_directory})"),
                &env,
                &ctx,
            );
            ctx.save_kernel(&env, key, b"code");
            assert!(file.is_file(), "with {no_directory}");
            std::fs::remove_file(&file).expect("it was just made");
        }
        assert!(!sandbox.kernels().exists());
    }

    #[test]
    fn when_they_are_too_many_the_oldest_go_and_nothing_else_does() {
        let sandbox = Sandbox::new("many");
        let kept = sandbox.kernels();
        let (ctx, env) = editor(&kept);
        ctx.save_kernel(&env, KEY, b"code");
        let key = |number: usize| format!("{number:016x}");
        let start = SystemTime::now() - Duration::from_secs(100_000);
        let age = |name: &str, seconds: usize| {
            let file = std::fs::File::create(kept.join(name)).expect("a file");
            file.set_modified(start + Duration::from_secs(seconds as u64))
                .expect("a time");
        };
        // Older than all of them, but not the editor's: the directory may be
        // one where the user keeps other things.
        let others = [
            "boot.kernel",
            "notes.txt",
            "0123456789abcde.kernel",
            ".kernel",
        ];
        for name in others {
            age(name, 0);
        }
        // The greater the number the older the file: it is not the name that
        // says which go.
        for number in 1..MOST_FILES {
            age(&format!("{}.kernel", key(number)), 2 * MOST_FILES - number);
        }
        ctx.save_kernel(&env, KEY, b"code");
        assert_eq!(
            names(&kept).len(),
            MOST_FILES + others.len(),
            "not too many yet"
        );

        ctx.save_kernel(&env, "fedcba9876543210", b"code");
        let left = names(&kept);
        assert_eq!(left.len(), FILES_LEFT + others.len());
        let is_left = |name: &str| left.iter().any(|it| it == name);
        for name in others {
            assert!(is_left(name), "{name}");
        }
        // The two just written, and the last of the others.
        assert!(is_left(&format!("{KEY}.kernel")));
        assert!(is_left("fedcba9876543210.kernel"));
        for number in 1..MOST_FILES {
            let name = format!("{}.kernel", key(number));
            assert_eq!(is_left(&name), number <= FILES_LEFT - 2, "{name}");
        }
        assert!(said(&ctx).is_empty(), "{:?}", said(&ctx));
    }

    #[test]
    fn what_goes_wrong_is_said_once() {
        let sandbox = Sandbox::new("once");
        let file = sandbox.0.join("file");
        std::fs::write(&file, "").expect("a file");
        // Not a directory, and one that cannot be made.
        for directory in [file.clone(), file.join("kernels")] {
            let (ctx, env) = editor(&directory);
            for key in [KEY, "fedcba9876543210"] {
                assert_eq!(ctx.load_kernel(&env, key), None);
                ctx.save_kernel(&env, key, b"code");
                ctx.save_kernel(&env, key, b"code");
            }
            let said = said(&ctx);
            assert_eq!(said.len(), 1, "{said:?}");
            assert!(
                said[0].contains(&directory.display().to_string()),
                "{said:?}"
            );
        }
    }

    #[test]
    fn a_file_that_is_too_long_or_is_no_file_is_not_read() {
        let sandbox = Sandbox::new("long");
        let kept = sandbox.kernels();
        let (ctx, env) = editor(&kept);
        ctx.save_kernel(&env, KEY, b"code");
        let path = kept.join(format!("{KEY}.kernel"));
        let longest = 16 << 20;
        for (length, read) in [(longest, true), (longest + 1, false)] {
            let file = std::fs::File::options().write(true).open(&path);
            file.and_then(|file| file.set_len(length))
                .expect("a length");
            assert_eq!(ctx.load_kernel(&env, KEY).is_some(), read, "{length} bytes");
        }
        assert!(said(&ctx)[0].contains("too long"), "{:?}", said(&ctx));

        std::fs::remove_file(&path).expect("the file");
        std::fs::create_dir(&path).expect("a directory in its place");
        assert_eq!(ctx.load_kernel(&env, KEY), None);
        assert!(
            said(&ctx)[1].contains("not a regular file"),
            "{:?}",
            said(&ctx)
        );
    }

    // -- who can write them --------------------------------------------------------

    #[cfg(unix)]
    mod permissions {
        use super::*;
        use std::os::unix::fs::{MetadataExt, PermissionsExt, chown, symlink};

        fn set_mode(path: &Path, mode: u32) {
            let permissions = std::fs::Permissions::from_mode(mode);
            std::fs::set_permissions(path, permissions).expect("chmod");
        }

        fn mode(path: &Path) -> u32 {
            let metadata = std::fs::metadata(path).expect("it is there");
            metadata.permissions().mode() & 0o777
        }

        #[test]
        fn what_is_made_is_the_users_alone() {
            let sandbox = Sandbox::new("alone");
            // The cache directory may be missing too.
            let kept = sandbox.0.join("cache").join("kernels");
            let (ctx, env) = editor(&kept);
            ctx.save_kernel(&env, KEY, b"code");
            assert_eq!(mode(&kept), 0o700);
            let file = kept.join(format!("{KEY}.kernel"));
            assert_eq!(mode(&file), 0o600);
            // One that was there does not lend its permissions to the new one.
            set_mode(&file, 0o644);
            ctx.save_kernel(&env, KEY, b"code");
            assert_eq!(mode(&file), 0o600);
        }

        /// Asserts that the editor neither reads nor writes in DIRECTORY,
        /// where there is code already, and that the log has WHY, once.
        fn assert_refused(directory: &Path, why: &str) {
            let (ctx, env) = editor(directory);
            let before = names(directory);
            assert_eq!(ctx.load_kernel(&env, KEY), None, "{why}");
            ctx.save_kernel(&env, "fedcba9876543210", b"code");
            assert_eq!(names(directory), before, "{why}");
            let said = said(&ctx);
            assert_eq!(said.len(), 1, "{said:?}");
            assert!(said[0].contains(why), "{said:?}");
        }

        #[test]
        fn a_directory_that_others_can_write_is_refused() {
            let sandbox = Sandbox::new("shared");
            let kept = sandbox.kernels();
            let (ctx, env) = editor(&kept);
            ctx.save_kernel(&env, KEY, b"code");
            for shared in [0o777, 0o770, 0o720, 0o702, 0o1777] {
                set_mode(&kept, shared);
                assert_refused(&kept, "the group or the others can write it");
            }
            // Reading gives nothing away.
            for private in [0o755, 0o750, 0o700] {
                set_mode(&kept, private);
                let (ctx, env) = editor(&kept);
                assert!(ctx.load_kernel(&env, KEY).is_some(), "{private:o}");
            }
        }

        #[test]
        fn a_link_to_a_directory_is_refused() {
            let sandbox = Sandbox::new("link");
            let kept = sandbox.kernels();
            let (ctx, env) = editor(&kept);
            ctx.save_kernel(&env, KEY, b"code");
            let link = sandbox.0.join("link");
            symlink(&kept, &link).expect("a link");
            assert_refused(&link, "it is a symbolic link");
        }

        #[test]
        fn the_directory_of_another_user_is_refused() {
            let sandbox = Sandbox::new("other");
            let kept = sandbox.kernels();
            let (ctx, env) = editor(&kept);
            ctx.save_kernel(&env, KEY, b"code");
            let user = std::fs::metadata(&kept).expect("it is there").uid();
            if chown(&kept, Some(user + 1), None).is_ok() {
                assert_refused(&kept, "it belongs to another user");
            } else {
                // Only root gives a directory away. Its own is another's.
                assert_refused(Path::new("/"), "it belongs to another user");
            }
        }

        #[test]
        fn a_file_that_others_can_write_is_not_read_and_the_next_one_is() {
            let sandbox = Sandbox::new("file");
            let kept = sandbox.kernels();
            let file = kept.join(format!("{KEY}.kernel"));
            let (ctx, env) = editor(&kept);
            for shared in [0o666, 0o620, 0o602] {
                ctx.save_kernel(&env, KEY, b"code");
                assert!(ctx.load_kernel(&env, KEY).is_some());
                set_mode(&file, shared);
                assert_eq!(ctx.load_kernel(&env, KEY), None, "{shared:o}");
            }
            let why = "the group or the others can write it";
            assert_eq!(said(&ctx).len(), 1, "{:?}", said(&ctx));
            assert!(said(&ctx)[0].contains(why), "{:?}", said(&ctx));

            // A link is not followed, and what it names is left as it is.
            let elsewhere = sandbox.0.join("elsewhere");
            std::fs::write(&elsewhere, "text").expect("a file");
            std::fs::remove_file(&file).expect("the file");
            symlink(&elsewhere, &file).expect("a link");
            assert_eq!(ctx.load_kernel(&env, KEY), None);
            ctx.save_kernel(&env, KEY, b"code");
            assert_eq!(ctx.load_kernel(&env, KEY).as_deref(), Some(&b"code"[..]));
            let text = std::fs::read_to_string(&elsewhere).expect("it is there");
            assert_eq!(text, "text");
        }
    }

    // -- the kernels -----------------------------------------------------------------

    /// Two units: what `twice` reaches is only itself, and `area` uses `half`.
    const KERNELS: &str = "
        (defkernel twice ((n number)) number \"Return twice N.\" (* 2 n))
        (defkernel half ((n number)) number (/ n 2))
        (defkernel area ((base number) (height number)) number (half (* base height)))";

    #[test]
    fn a_kernel_is_a_function_of_the_editor_whatever_the_build() {
        let sandbox = Sandbox::new("function");
        let (ctx, env) = editor(&sandbox.kernels());
        assert_eq!(run("kernel-compilation", &env, &ctx), "aot");
        run(KERNELS, &env, &ctx);
        for mode in ["'aot", "'jit", "nil"] {
            let calls = format!(
                "(setq kernel-compilation {mode})
                 (list (twice 21) (area 3 4) (mapcar 'half '(1 2)))"
            );
            assert_eq!(run(&calls, &env, &ctx), "(42 6 (0.5 1))", "{mode}");
        }
        assert_eq!(run("(function-doc 'twice)", &env, &ctx), "Return twice N.");
        // Without the feature nothing is compiled, and nothing kept.
        let compiled = cfg!(feature = "native-kernels");
        let state = run(
            "(setq kernel-compilation 'aot) (kernel-status 'twice)",
            &env,
            &ctx,
        );
        let wanted = if compiled {
            "(compiled)"
        } else {
            "(unavailable)"
        };
        assert_eq!(state, wanted);
        assert_eq!(sandbox.kernels().exists(), compiled);
    }

    /// They are what a reader of the page starts from.
    #[test]
    fn the_kernels_of_the_manual_are_right_and_can_be_compiled() {
        let sandbox = Sandbox::new("manual");
        let (ctx, env) = editor(&sandbox.kernels());
        let page = man_page("kernels");
        for definition in ["(defkernel my-", "(defun my-"] {
            for (at, _) in page.match_indices(definition) {
                let form = Parser::new(&page[at..]).next().expect("the page parses");
                eval(&form, env.clone(), &ctx).expect("a definition");
            }
        }
        assert_eq!(run("(my-mean [1 2 3 4])", &env, &ctx), "2.5");
        let words = r#"(my-nearest "recieve" '("receipt" "receive" "relative"))"#;
        assert_eq!(run(words, &env, &ctx), "receive");
        if cfg!(feature = "native-kernels") {
            let state = "(mapcar 'kernel-status '(my-mean my-distance))";
            assert_eq!(run(state, &env, &ctx), "((compiled) (compiled))");
        }
    }

    #[cfg(feature = "native-kernels")]
    mod compiled {
        use super::*;

        /// Calls the kernels in a new editor, with the code in DIRECTORY, and
        /// returns the editor and what became of them.
        fn next_editor(directory: &Path, setting: &str) -> (Ctx, String) {
            let (ctx, env) = editor(directory);
            run(setting, &env, &ctx);
            run(KERNELS, &env, &ctx);
            assert_eq!(run("(list (twice 21) (area 3 4))", &env, &ctx), "(42 6)");
            let state = "(list (kernel-status 'twice) (kernel-status 'area))";
            let state = run(state, &env, &ctx);
            (ctx, state)
        }

        #[test]
        fn a_kernel_is_compiled_by_one_editor_and_loaded_by_the_next() {
            let sandbox = Sandbox::new("restart");
            let kept = sandbox.kernels();
            let (_, state) = next_editor(&kept, "");
            assert_eq!(state, "((compiled) (compiled))");
            let files = names(&kept);
            assert_eq!(files.len(), 2, "{files:?}");
            for _ in 0..2 {
                let (ctx, state) = next_editor(&kept, "");
                assert_eq!(state, "((loaded) (loaded))");
                assert_eq!(names(&kept), files);
                assert!(said(&ctx).is_empty(), "{:?}", said(&ctx));
            }
            // Only this mode has to do with the files.
            for (mode, state) in [
                ("'jit", "((compiled) (compiled))"),
                ("nil", "((interpreted) (interpreted))"),
            ] {
                let set = format!("(setq kernel-compilation {mode})");
                let elsewhere = sandbox.0.join("elsewhere");
                assert_eq!(next_editor(&elsewhere, &set).1, state);
                assert!(!elsewhere.exists(), "{mode}");
                assert_eq!(next_editor(&kept, &set).1, state);
            }
        }

        #[test]
        fn a_damaged_file_is_made_again() {
            let sandbox = Sandbox::new("damaged");
            let kept = sandbox.kernels();
            next_editor(&kept, "");
            for name in names(&kept) {
                let path = kept.join(name);
                let mut bytes = std::fs::read(&path).expect("the code");
                let middle = bytes.len() / 2;
                bytes[middle] ^= 1;
                std::fs::write(&path, bytes).expect("the code, with a bit changed");
            }
            assert_eq!(next_editor(&kept, "").1, "((compiled) (compiled))");
            assert_eq!(next_editor(&kept, "").1, "((loaded) (loaded))");
        }

        #[test]
        fn where_nothing_can_be_kept_the_kernels_are_compiled_all_the_same() {
            let sandbox = Sandbox::new("nowhere");
            let file = sandbox.0.join("file");
            std::fs::write(&file, "").expect("a file");
            for _ in 0..2 {
                let (ctx, state) = next_editor(&file.join("kernels"), "");
                assert_eq!(state, "((compiled) (compiled))");
                assert_eq!(said(&ctx).len(), 1, "{:?}", said(&ctx));
            }
        }
    }
}
