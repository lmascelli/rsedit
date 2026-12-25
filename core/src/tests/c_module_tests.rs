//! The modules written in C: where `module-load` finds one, in what order,
//! and what of them is left as the editor exits. The modules are compiled
//! here, with the compiler of the system, where it has one.
//!
//! Design: `doc/architettura-editor.typ, <moduli-c>`.
#[cfg(test)]
mod tests {
    use crate::buffer::gap_buffer::GapBuffer;
    use crate::editor::{EditorState, create_global_env};
    use risp::{Env, EvalError, LispExp, Parser, eval};
    use std::env::consts::DLL_SUFFIX;
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::sync::Arc;
    use std::time::Duration;

    type Ctx = EditorState<GapBuffer>;

    const ROOMY: Duration = Duration::from_secs(60);

    /// A module with one function, NAME, which returns ANSWER. As it closes it
    /// calls `probe-closing`, of the test, with its name.
    const SOURCE: &str = r#"
#include "risp_module.h"

static risp_value answer(risp_env *env, size_t count,
                         const risp_value *arguments, void *data)
{
    return risp_make_integer(env, ANSWER);
}

RISP_MODULE(env)
{
    risp_define(env, NAME, 0, 0, answer, "(" NAME "): Return a number.");
}

RISP_MODULE_CLOSE(env)
{
    risp_value name = risp_text(env, NAME);
    risp_call(env, "probe-closing", 1, &name);
}
"#;

    /// A directory of the test's own, gone when it is.
    struct Sandbox(PathBuf);

    impl Sandbox {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("rsedit-c-module-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("creating the sandbox");
            Sandbox(dir)
        }

        /// Compiles the module NAME, which returns ANSWER, into the directory
        /// INTO, made if it is missing. `None` where the system cannot load
        /// one, or has no C compiler, `$CC` or the usual one.
        fn compile(&self, name: &str, answer: i32, into: &Path) -> Option<PathBuf> {
            // The C library of such an executable loads no other.
            if cfg!(all(target_env = "musl", target_feature = "crt-static")) {
                return None;
            }
            let usual = if cfg!(windows) { "clang" } else { "cc" };
            let compiler = std::env::var("CC").unwrap_or(usual.into());
            std::fs::create_dir_all(into).expect("making the folder");
            let source = self.0.join(format!("{name}.c"));
            std::fs::write(&source, SOURCE).expect("a source");
            std::fs::write(self.0.join("risp_module.h"), risp::module::HEADER).expect("a header");
            let library = into.join(format!("{name}{DLL_SUFFIX}"));
            let mut command = Command::new(&compiler);
            command
                .arg("-shared")
                .args(cfg!(unix).then_some("-fPIC"))
                .arg(format!("-DNAME=\"{name}\""))
                .arg(format!("-DANSWER={answer}"))
                .arg(&source)
                .arg("-o")
                .arg(&library);
            match command.output() {
                Ok(output) => {
                    let said = String::from_utf8_lossy(&output.stderr);
                    assert!(output.status.success(), "{command:?}\n{said}");
                    Some(library)
                }
                Err(why) => {
                    eprintln!("skipped: no C compiler `{compiler}`: {why}");
                    None
                }
            }
        }

        /// A plugin NAME, in a folder of the sandbox.
        fn plugin(&self, name: &str) -> PathBuf {
            let dir = self.0.join("plugins").join(name);
            std::fs::create_dir_all(&dir).expect("a plugin");
            std::fs::write(dir.join("plugin.lisp"), format!("(define-plugin {name})"))
                .expect("a descriptor");
            dir
        }

        /// Has CTX find the plugins of the sandbox, as when it starts.
        fn find_plugins(&self, ctx: &Ctx) {
            let plugins = ctx.find_plugins(&self.0.join("plugins"));
            ctx.loader_mut(|loader| loader.set_plugins(plugins));
        }
    }

    impl Drop for Sandbox {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn editor() -> (Ctx, Arc<Env<Ctx>>) {
        create_global_env::<GapBuffer>().expect("global env")
    }

    fn try_run(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> Result<LispExp<Ctx>, EvalError<Ctx>> {
        let ast = Parser::new(&format!("(progn {src})"))
            .next()
            .expect("the test must parse");
        eval(&ast, env.clone(), ctx)
    }

    fn run(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> LispExp<Ctx> {
        try_run(src, env, ctx).unwrap_or_else(|why| panic!("evaluating {src}: {why:?}"))
    }

    /// Asserts that SRC evaluates to what WANTED does.
    fn check(src: &str, wanted: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        assert_eq!(run(src, env, ctx), run(wanted, env, ctx), "{src}");
    }

    fn logged(ctx: &Ctx, part: &str) -> bool {
        ctx.get_logs().iter().any(|line| line.contains(part))
    }

    fn set_module_path(dirs: &[&Path], env: &Arc<Env<Ctx>>) {
        let dirs = dirs
            .iter()
            .map(|dir| LispExp::string(dir.display().to_string()));
        env.set_variable("module-path".into(), LispExp::proper_list(dirs.collect()));
    }

    /// The folder of the person's own modules, which the start makes.
    fn own_modules() -> PathBuf {
        let data = crate::paths::shipped_data_dir().expect("the suite's data directory");
        data.join("modules")
    }

    // -- where one is found ----------------------------------------------------

    #[test]
    fn a_module_is_looked_for_in_module_path_then_in_the_folders_of_the_editor() {
        let (ctx, env) = editor();
        let sandbox = Sandbox::new("order");
        let plugins = [sandbox.plugin("alpha"), sandbox.plugin("beta")];
        sandbox.find_plugins(&ctx);
        assert!(own_modules().is_dir(), "the start makes it");
        let fixed = [
            own_modules(),
            plugins[0].join("modules"),
            plugins[1].join("modules"),
        ];
        assert!(run("module-path", &env, &ctx).is_nil());
        assert_eq!(ctx.c_module_directories("probe", &env), fixed);

        let mine = sandbox.0.join("mine");
        set_module_path(&[&mine], &env);
        let mut wanted = vec![mine];
        wanted.extend(fixed.clone());
        assert_eq!(ctx.c_module_directories("probe", &env), wanted);

        // What is no list is logged, and takes nothing else away.
        run("(setq module-path \"/tmp\")", &env, &ctx);
        assert_eq!(ctx.c_module_directories("probe", &env), fixed);
        assert!(logged(&ctx, "module-path is not a list"));
    }

    #[test]
    fn a_module_is_loaded_from_each_of_them_and_the_log_says_what_is_shadowed() {
        let (ctx, env) = editor();
        let sandbox = Sandbox::new("places");
        let plugin = sandbox.plugin("alpha").join("modules");
        sandbox.find_plugins(&ctx);
        let mine = sandbox.0.join("mine");
        for (name, answer, into) in [
            ("probe-place-path", 1, &mine),
            ("probe-place-path", 2, &plugin),
            ("probe-place-plugin", 3, &plugin),
        ] {
            if sandbox.compile(name, answer, into).is_none() {
                return;
            }
        }
        // The person's folder is that of every test: this one leaves nothing.
        let library = sandbox
            .compile("probe-place-own", 4, &own_modules())
            .expect("it compiled the others");
        set_module_path(&[&mine], &env);
        let loaded = try_run(
            r#"(module-load "probe-place-path")
               (module-load "probe-place-plugin")
               (module-load "probe-place-own")
               (list (probe-place-path) (probe-place-plugin) (probe-place-own))"#,
            &env,
            &ctx,
        );
        let _ = std::fs::remove_file(library);
        assert_eq!(
            loaded.expect("all three are found"),
            run("'(1 3 4)", &env, &ctx)
        );
        let shadows = format!("probe-place-path{DLL_SUFFIX} shadows ");
        assert!(logged(&ctx, &shadows), "{:?}", ctx.get_logs());
        // As Lisp's own are: C-h f reads it.
        check(
            "(function-doc 'probe-place-path)",
            r#""(probe-place-path): Return a number.""#,
            &env,
            &ctx,
        );
    }

    #[test]
    fn what_is_not_there_or_is_not_an_absolute_path_is_an_error_that_says_so() {
        let (ctx, env) = editor();
        let error = |src: &str| {
            let why = try_run(src, &env, &ctx).expect_err(src);
            format!("{why:?}")
        };
        let missing = error(r#"(module-load "probe-missing")"#);
        let own = own_modules().display().to_string();
        assert!(missing.contains(&own), "{missing}");
        error(r#"(module-load "../probe")"#);
        // Read where the editor happens to be, it could be anybody's.
        let relative = error(r#"(setq module-path '("probes")) (module-load "probe")"#);
        assert!(relative.contains("not an absolute path"), "{relative}");
        check("(module-list)", "nil", &env, &ctx);
    }

    // -- as the editor exits ---------------------------------------------------

    /// An editor with the modules NAMES loaded from SANDBOX, which writes in
    /// `trace` what closes. `None` without a compiler.
    fn editor_with(sandbox: &Sandbox, names: &[&str]) -> Option<(Ctx, Arc<Env<Ctx>>)> {
        let (ctx, env) = editor();
        set_module_path(&[&sandbox.0], &env);
        run(
            "(setq trace nil)
             (defun probe-closing (name) (setq trace (cons name trace)))",
            &env,
            &ctx,
        );
        for name in names {
            sandbox.compile(name, 7, &sandbox.0)?;
            run(&format!("(module-load {name:?})"), &env, &ctx);
        }
        Some((ctx, env))
    }

    #[test]
    fn the_exit_unloads_them_after_every_other_function_of_the_hook() {
        let sandbox = Sandbox::new("exit");
        let Some((ctx, env)) = editor_with(&sandbox, &["probe-exit-a", "probe-exit-b"]) else {
            return;
        };
        // Added after the one that unloads, which is there from the start.
        run(
            r#"(defun probe-last () (setq trace (cons (probe-exit-a) trace)))
               (add-hook nil "kill-editor-hook" 'probe-last)"#,
            &env,
            &ctx,
        );
        ctx.run_exit_hook(&env, ROOMY);
        check(
            "(reverse trace)",
            r#"'(7 "probe-exit-b" "probe-exit-a")"#,
            &env,
            &ctx,
        );
        check("(module-list)", "nil", &env, &ctx);
        check("(fboundp 'probe-exit-a)", "nil", &env, &ctx);
    }

    #[test]
    fn taken_off_the_hook_it_leaves_them_loaded() {
        let sandbox = Sandbox::new("kept");
        let Some((ctx, env)) = editor_with(&sandbox, &["probe-kept"]) else {
            return;
        };
        run(
            r#"(remove-hook nil "kill-editor-hook" 'module-unload-all)"#,
            &env,
            &ctx,
        );
        ctx.run_exit_hook(&env, ROOMY);
        check("trace", "nil", &env, &ctx);
        check("(probe-kept)", "7", &env, &ctx);
        run("(module-unload-all)", &env, &ctx);
        check("trace", r#"'("probe-kept")"#, &env, &ctx);
    }

    #[test]
    fn one_that_fails_as_it_closes_is_logged_and_the_others_go() {
        let sandbox = Sandbox::new("failing");
        let names = ["probe-fail-a", "probe-fail-b", "probe-fail-c"];
        let Some((ctx, env)) = editor_with(&sandbox, &names) else {
            return;
        };
        run(
            r#"(defun probe-closing (name)
                 (setq trace (cons name trace))
                 (when (string= name "probe-fail-b") (signal 'probe-refusal nil)))"#,
            &env,
            &ctx,
        );
        ctx.run_exit_hook(&env, ROOMY);
        check(
            "trace",
            r#"'("probe-fail-a" "probe-fail-b" "probe-fail-c")"#,
            &env,
            &ctx,
        );
        check("(module-list)", "nil", &env, &ctx);
        assert!(logged(&ctx, "[ERROR] Unloading \"probe-fail-b\""));
        assert!(logged(&ctx, "probe-refusal"), "{:?}", ctx.get_logs());
    }
}
