//! Optional feature modules use public editor operations. Their private
//! names and policies must not leak back into the editor.
//! Design: `doc/architettura-editor.typ, <moduli-lisp>`.
#[cfg(test)]
mod tests {
    use crate::{buffer::gap_buffer::GapBuffer, editor::create_global_env};
    use risp::{Parser, eval};
    use std::path::Path;

    #[test]
    fn core_does_not_depend_on_the_window_or_register_modules() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut dirs = vec![root.clone()];
        let mut leaks = Vec::new();
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    if path != root.join("tests") {
                        dirs.push(path);
                    }
                } else if path.extension().is_some_and(|ext| ext == "rs") {
                    let source = std::fs::read_to_string(&path).unwrap();
                    for (n, line) in source.lines().enumerate() {
                        if !line.trim_start().starts_with("//")
                            && [
                                "\"winner-",
                                "\"desktop-",
                                "\"registers-",
                                "\"save-bookmarks\"",
                                "rsedit-desktop ",
                            ]
                            .iter()
                            .any(|name| line.contains(name))
                        {
                            leaks.push(format!("{}:{} {line}", path.display(), n + 1));
                        }
                    }
                }
            }
        }
        assert!(leaks.is_empty(), "Module dependencies: {leaks:#?}");
    }

    #[test]
    fn portable_state_and_layout_notifications_work_without_feature_modules() {
        let (ctx, env) = create_global_env::<GapBuffer>().unwrap();
        for name in ["winner-undo", "desktop-read", "bookmark-set"] {
            assert!(env.get_function(name).is_none());
        }
        let run = |src: &str| {
            let expr = Parser::new(&format!("(progn {src})")).next().unwrap();
            eval(&expr, env.clone(), &ctx).unwrap()
        };
        run(r#"(setq changes nil)
              (defun remember-change (previous) (setq changes (cons previous changes)))
              (add-hook nil "window-layout-change-functions" 'remember-change)
              (setq original (current-window-configuration))
              (split-window-right) (split-window-below)"#);
        assert!(run("(and (= (length changes) 2) (equal (nth 1 changes) original))").is_truthy());
        assert!(run("(window-state-put '(broken))").is_nil());
        assert!(run("(= (length changes) 2)").is_truthy());
        run(r#"(tab-put 'cache 7) (tab-put 'project "local")
              (tab-set-transient 'cache t) (setq saved (tab-state-get))
              (set-window-configuration original)"#);
        assert_eq!(ctx.window_count(), 1);
        assert!(run("(tab-state-valid-p saved)").is_truthy());
        run("(tab-state-put saved)");
        assert_eq!(ctx.window_count(), 3);
        assert!(
            run(r#"(and (null (tab-get 'cache)) (equal (tab-get 'project) "local"))"#).is_truthy()
        );
        run("(tab-set-transient 'project t) (tab-state-put saved)");
        assert!(run("(tab-get 'project)").is_nil());
    }
}
