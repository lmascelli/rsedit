//! Themes: what one is, a style and not only a colour, applying one in place
//! of the last, and choosing it.
//!
//! Design: `doc/architettura-editor.typ, <mod-theme>`.
#[cfg(test)]
mod tests {
    use crate::buffer::gap_buffer::GapBuffer;
    use crate::editor::{EditorState, create_global_env};
    use crate::tests::shipped::load_default_modules;
    use crate::ui::{Color, Face, XTERM_COLORS};
    use risp::{Env, EvalError, LispExp, Parser, eval};
    use std::sync::Arc;

    type Ctx = EditorState<GapBuffer>;

    fn eval_str(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> Result<LispExp<Ctx>, EvalError<Ctx>> {
        let ast = Parser::new(&format!("(progn {src})"))
            .next()
            .expect("test source must parse");
        eval(&ast, env.clone(), ctx)
    }

    fn run(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> LispExp<Ctx> {
        eval_str(src, env, ctx).unwrap_or_else(|why| panic!("evaluating {src}: {why:?}"))
    }

    fn editor() -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        env.set_variable("frame-width".into(), LispExp::number(80.0));
        env.set_variable("frame-height".into(), LispExp::number(24.0));
        for source in [
            include_str!("../../lisp/base/commands.lisp"),
            include_str!("../../lisp/base/debug.lisp"),
            include_str!("../../lisp/features/theme.lisp"),
        ] {
            eval_str(source, &env, &ctx).expect("loading the shipped lisp");
        }
        (ctx, env)
    }

    /// `(face-style FACE)` as (fg, bg, attributes).
    fn style(
        face: &str,
        env: &Arc<Env<Ctx>>,
        ctx: &Ctx,
    ) -> (Option<String>, Option<String>, Vec<String>) {
        let answer = run(&format!("(face-style '{face})"), env, ctx);
        let parts: Vec<LispExp<Ctx>> = answer.iter().collect();
        let text = |exp: &LispExp<Ctx>| match exp {
            LispExp::String(s) => Some(s.to_string()),
            other if other.is_nil() => None,
            other => panic!("expected a string or nil, got {other:?}"),
        };
        (
            text(&parts[0]),
            text(&parts[1]),
            parts[2..].iter().filter_map(text).collect(),
        )
    }

    /// The editor as init.lisp leaves it, every module loaded.
    fn editor_with_modules() -> (Ctx, Arc<Env<Ctx>>) {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        env.set_variable("frame-width".into(), LispExp::number(80.0));
        env.set_variable("frame-height".into(), LispExp::number(24.0));
        load_default_modules(&env, &ctx);
        (ctx, env)
    }

    /// The names of the faces the editor knows now.
    fn faces(env: &Arc<Env<Ctx>>, ctx: &Ctx) -> Vec<String> {
        run("(list-faces)", env, ctx)
            .iter()
            .map(|name| match name {
                LispExp::String(name) => name.to_string(),
                other => panic!("a face's name, not {other:?}"),
            })
            .collect()
    }

    /// Define a theme in the running editor, as a theme file would.
    fn define(name: &str, faces: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) {
        run(&format!("(put '{name}-theme 'faces '({faces}))"), env, ctx);
    }

    // ----------------------------------------------------------------
    // Applying
    // ----------------------------------------------------------------

    #[test]
    fn a_theme_sets_the_faces_it_names() {
        let (ctx, env) = editor();
        define("toy", r#"(keyword "red" nil nil)"#, &env, &ctx);
        assert!(!run("(select-theme 'toy)", &env, &ctx).is_nil());
        let (fg, _, _) = style("keyword", &env, &ctx);
        assert!(fg.is_some(), "the keyword face should have a colour now");
    }

    #[test]
    fn a_theme_applied_runs_enable_theme_functions_with_its_name() {
        let (ctx, env) = editor();
        define("toy", r#"(keyword "red" nil nil)"#, &env, &ctx);
        run(
            r#"(setq told nil)
               (defun probe-theme (theme) (setq told (cons theme told)))
               (add-hook nil "enable-theme-functions" 'probe-theme)
               (select-theme 'toy)
               (select-theme 'no-such)"#,
            &env,
            &ctx,
        );
        assert_eq!(run("told", &env, &ctx), run(r#"'("toy")"#, &env, &ctx));
    }

    #[test]
    fn a_theme_can_say_bold_where_it_cannot_say_blue() {
        // The whole reason an entry is a style rather than a colour: without
        // this a monochrome theme cannot exist.
        let (ctx, env) = editor();
        define("mono", r#"(keyword nil nil ("bold"))"#, &env, &ctx);
        run("(select-theme 'mono)", &env, &ctx);
        let (fg, bg, attributes) = style("keyword", &env, &ctx);
        assert_eq!(fg, None, "no foreground");
        assert_eq!(bg, None, "no background");
        assert!(
            attributes.contains(&"bold".to_string()),
            "got {attributes:?}"
        );
    }

    #[test]
    fn applying_a_theme_undoes_the_one_before_it() {
        // A sparse theme after a colourful one must not keep the colourful
        // one's leftovers -- the failure that makes themes feel broken.
        let (ctx, env) = editor();
        // Compared against how the face *ships*, not against nothing: several
        // faces have a colour out of the box, and "reset" means back to that.
        let shipped = style("string", &env, &ctx);
        define(
            "colourful",
            r#"(keyword "red" nil nil) (string "blue" nil nil)"#,
            &env,
            &ctx,
        );
        define("sparse", r#"(keyword nil nil ("bold"))"#, &env, &ctx);

        run("(select-theme 'colourful)", &env, &ctx);
        assert_ne!(
            style("string", &env, &ctx),
            shipped,
            "the theme took effect"
        );

        run("(select-theme 'sparse)", &env, &ctx);
        assert_eq!(
            style("string", &env, &ctx),
            shipped,
            "a face the new theme does not name goes back to shipped, \
             not to whatever the last theme left"
        );
    }

    #[test]
    fn a_theme_name_may_be_a_symbol_or_a_string() {
        // So a configuration file and the selector are the same call.
        let (ctx, env) = editor();
        define("toy", r#"(keyword "red" nil nil)"#, &env, &ctx);
        assert!(!run("(select-theme 'toy)", &env, &ctx).is_nil());
        assert!(!run(r#"(select-theme "toy")"#, &env, &ctx).is_nil());
    }

    #[test]
    fn an_unknown_theme_is_reported_and_changes_nothing() {
        let (ctx, env) = editor();
        define("toy", r#"(keyword "red" nil nil)"#, &env, &ctx);
        run("(select-theme 'toy)", &env, &ctx);
        let before = style("keyword", &env, &ctx);

        assert!(run("(select-theme 'nonexistent)", &env, &ctx).is_nil());
        assert_eq!(style("keyword", &env, &ctx), before, "nothing was reset");
    }

    #[test]
    fn resetting_goes_back_to_the_shipped_appearance() {
        let (ctx, env) = editor();
        let shipped = style("keyword", &env, &ctx);
        define("toy", r#"(keyword "red" nil nil)"#, &env, &ctx);
        run("(select-theme 'toy)", &env, &ctx);
        assert_ne!(style("keyword", &env, &ctx), shipped);

        run("(reset-theme)", &env, &ctx);
        assert_eq!(style("keyword", &env, &ctx), shipped);
        assert!(run("current-theme", &env, &ctx).is_nil());
    }

    /// A face a module styles -- the manual's bold, the marks M-g n leaves --
    /// is part of how the editor ships, and a theme that does not name it,
    /// or taking the theme away, leaves it as it shipped rather than plain.
    #[test]
    fn the_faces_modules_style_survive_a_theme_that_does_not_name_them() {
        let (ctx, env) = editor_with_modules();
        let shipped: Vec<_> = ["manpage-bold", "results-here", "preview", "doc-comment"]
            .iter()
            .map(|face| style(face, &env, &ctx))
            .collect();
        assert_eq!(shipped[0], (None, None, vec!["bold".to_string()]));

        define("toy", r#"(keyword "red" nil nil)"#, &env, &ctx);
        run("(select-theme 'toy)", &env, &ctx);
        for (face, before) in ["manpage-bold", "results-here", "preview", "doc-comment"]
            .iter()
            .zip(&shipped)
        {
            assert_eq!(
                &style(face, &env, &ctx),
                before,
                "{face} under the toy theme"
            );
        }

        run("(reset-theme)", &env, &ctx);
        for (face, before) in ["manpage-bold", "results-here", "preview", "doc-comment"]
            .iter()
            .zip(&shipped)
        {
            assert_eq!(&style(face, &env, &ctx), before, "{face} after reset-theme");
        }
    }

    /// A language's module is loaded when its first file opens, after the
    /// theme: the faces it defines that the theme names stay the theme's,
    /// and the others take the module's style. Taking the theme away gives
    /// back the module's.
    #[test]
    fn a_module_loaded_after_a_theme_leaves_the_faces_the_theme_names() {
        let (ctx, env) = editor();
        define(
            "toy",
            r##"(doc-comment "#6a9955" nil nil) (keyword "red" nil nil)"##,
            &env,
            &ctx,
        );
        run("(select-theme 'toy)", &env, &ctx);
        run(
            r#"(define-face 'doc-comment "bright-cyan" nil '("italic"))
               (define-face 'late-mark "bright-blue" nil '("bold"))"#,
            &env,
            &ctx,
        );
        assert_eq!(
            style("doc-comment", &env, &ctx),
            (Some("#6a9955".to_string()), None, vec![]),
            "the theme's word holds"
        );
        assert_eq!(
            style("late-mark", &env, &ctx).2,
            vec!["bold".to_string()],
            "a face the theme does not name looks as the module says"
        );

        run("(reset-theme)", &env, &ctx);
        assert_eq!(
            style("doc-comment", &env, &ctx).2,
            vec!["italic".to_string()],
            "without the theme, the face as the module ships it"
        );
        run(
            r#"(define-face 'doc-comment "bright-green" nil '("italic"))"#,
            &env,
            &ctx,
        );
        assert_eq!(
            style("doc-comment", &env, &ctx).0,
            Some("#55ff55".to_string()),
            "and a face no one chose follows the module again"
        );
    }

    /// And every other face a module styles: one styled with `set-face`
    /// rather than `define-face` loses its style when a theme is taken away.
    #[test]
    fn reset_theme_keeps_every_style_the_shipped_modules_give() {
        let (ctx, env) = editor_with_modules();
        let faces = faces(&env, &ctx);
        let shipped: Vec<_> = faces.iter().map(|face| style(face, &env, &ctx)).collect();
        run("(reset-theme)", &env, &ctx);
        for (face, before) in faces.iter().zip(&shipped) {
            assert_eq!(&style(face, &env, &ctx), before, "{face} after reset-theme");
        }
    }

    #[test]
    fn the_theme_in_force_is_remembered() {
        let (ctx, env) = editor();
        define("toy", r#"(keyword "red" nil nil)"#, &env, &ctx);
        run("(select-theme 'toy)", &env, &ctx);
        assert_eq!(
            run("current-theme", &env, &ctx),
            LispExp::string("toy".to_string())
        );
    }

    // ----------------------------------------------------------------
    // The shipped theme
    // ----------------------------------------------------------------

    #[test]
    fn the_monochrome_theme_loads_and_sets_no_colours_at_all() {
        // Read from the installed file, the way the selector reads it.
        let (ctx, env) = editor();
        let faces = run(
            &format!(
                "(progn (eval-string \"{}\") (get 'monochrome-theme 'faces))",
                include_str!("../../../themes/monochrome.lisp")
                    .replace('\\', "\\\\")
                    .replace('"', "\\\"")
                    .replace('\n', "\\n")
            ),
            &env,
            &ctx,
        );
        assert!(!faces.is_nil(), "the theme should define its faces");

        run("(select-theme 'monochrome)", &env, &ctx);
        for face in ["keyword", "comment", "string", "type"] {
            let (fg, bg, attributes) = style(face, &env, &ctx);
            assert_eq!(fg, None, "{face} should have no foreground");
            assert_eq!(bg, None, "{face} should have no background");
            assert!(
                !attributes.is_empty(),
                "{face} should be distinguished somehow"
            );
        }
    }

    /// Every face a shipped theme names is one something draws: a new name
    /// makes a new face, which nothing draws, in silence.
    #[test]
    fn every_face_a_shipped_theme_names_is_one_the_editor_draws() {
        let (ctx, env) = editor_with_modules();
        let drawn = faces(&env, &ctx);
        let themes: Vec<String> = run("(available-themes)", &env, &ctx)
            .iter()
            .map(|name| match name {
                LispExp::String(name) => name.to_string(),
                other => panic!("a theme's name, not {other:?}"),
            })
            .collect();
        assert!(
            themes.len() > 1,
            "the shipped themes should be installed: {themes:?}"
        );
        let mut unknown = Vec::new();
        for theme in &themes {
            for entry in run(&format!("(theme--faces {theme:?})"), &env, &ctx).iter() {
                let face = match entry.iter().next() {
                    Some(LispExp::Symbol(name)) => name.to_string(),
                    other => panic!("{theme}: an entry begins with a face, not {other:?}"),
                };
                if !drawn.contains(&face) {
                    unknown.push(format!("{theme}: {face}"));
                }
            }
        }
        assert!(
            unknown.is_empty(),
            "faces nothing draws:\n{}",
            unknown.join("\n")
        );
    }

    /// The findings' faces are faces of every shipped theme: left out, a
    /// finding would be drawn as the editor ships it, in colours that belong
    /// to no theme's page.
    #[test]
    fn every_shipped_theme_names_the_faces_of_the_findings() {
        let (ctx, env) = editor_with_modules();
        let themes: Vec<String> = run("(available-themes)", &env, &ctx)
            .iter()
            .map(|name| match name {
                LispExp::String(name) => name.to_string(),
                other => panic!("a theme's name, not {other:?}"),
            })
            .collect();
        assert!(themes.len() > 1, "{themes:?}");
        for theme in &themes {
            for severity in ["error", "warning", "info", "hint"] {
                for face in [
                    format!("finding-{severity}"),
                    format!("finding-{severity}-sign"),
                ] {
                    let named = run(
                        &format!("(assq '{face} (theme--faces {theme:?}))"),
                        &env,
                        &ctx,
                    );
                    assert!(!named.is_nil(), "{theme} does not name {face}");
                }
            }
        }
    }

    /// Fails unless every shipped theme names each of FACES: one left out
    /// keeps the colours the editor ships, which belong to no theme's page.
    fn assert_every_shipped_theme_names(faces: &[&str]) {
        let (ctx, env) = editor_with_modules();
        let themes: Vec<String> = run("(available-themes)", &env, &ctx)
            .iter()
            .map(|name| match name {
                LispExp::String(name) => name.to_string(),
                other => panic!("a theme's name, not {other:?}"),
            })
            .collect();
        assert!(themes.len() > 1, "{themes:?}");
        for theme in &themes {
            for face in faces {
                let named = run(&format!("(assq '{face} (theme--faces {theme:?}))"), &env, &ctx);
                assert!(!named.is_nil(), "{theme} does not name {face}");
            }
        }
    }

    #[test]
    fn every_shipped_theme_names_the_faces_of_the_diffs() {
        assert_every_shipped_theme_names(&[
            "diff-added",
            "diff-removed",
            "diff-changed",
            "diff-refine-added",
            "diff-refine-removed",
            "diff-header",
            "diff-file-header",
            "diff-hunk-header",
            "diff-function",
        ]);
    }

    #[test]
    fn every_shipped_theme_names_the_faces_of_two_texts_side_by_side() {
        assert_every_shipped_theme_names(&[
            "compare-removed",
            "compare-added",
            "compare-removed-word",
            "compare-added-word",
            "compare-filler",
        ]);
    }

    #[test]
    fn every_shipped_theme_names_the_faces_of_a_repository() {
        assert_every_shipped_theme_names(&[
            "git-section",
            "git-branch",
            "git-remote",
            "git-hash",
            "git-commit-long",
            "git-tag",
            "git-date",
            "git-author",
            "git-blame",
        ]);
    }

    /// A candidate's description in the strip of completions is a face of
    /// every shipped theme: left out, it would keep the grey the editor ships,
    /// which belongs to no theme's page.
    #[test]
    fn every_shipped_theme_names_the_face_of_the_completions_descriptions() {
        let (ctx, env) = editor_with_modules();
        let themes: Vec<String> = run("(available-themes)", &env, &ctx)
            .iter()
            .map(|name| match name {
                LispExp::String(name) => name.to_string(),
                other => panic!("a theme's name, not {other:?}"),
            })
            .collect();
        assert!(themes.len() > 1, "{themes:?}");
        for theme in &themes {
            let named = run(
                &format!("(assq 'completion-annotation (theme--faces {theme:?}))"),
                &env,
                &ctx,
            );
            assert!(
                !named.is_nil(),
                "{theme} does not name completion-annotation"
            );
        }
    }

    /// The current line is a face of every shipped theme: left out, it would
    /// keep the colour the editor ships, which belongs to no theme's page.
    /// And not the region's look, or a selection on point's line would not
    /// show.
    #[test]
    fn every_shipped_theme_gives_the_current_line_a_look_that_is_not_the_regions() {
        let (ctx, env) = editor_with_modules();
        let themes: Vec<String> = run("(available-themes)", &env, &ctx)
            .iter()
            .map(|name| match name {
                LispExp::String(name) => name.to_string(),
                other => panic!("a theme's name, not {other:?}"),
            })
            .collect();
        assert!(themes.len() > 1, "{themes:?}");
        for theme in &themes {
            run(&format!("(select-theme {theme:?})"), &env, &ctx);
            let named = run(
                &format!("(assq 'hl-line (theme--faces {theme:?}))"),
                &env,
                &ctx,
            );
            assert!(!named.is_nil(), "{theme} does not name hl-line");
            let line = style("hl-line", &env, &ctx);
            assert!(
                line.1.is_some() || !line.2.is_empty(),
                "{theme}: the current line should be distinguished somehow"
            );
            assert_ne!(line, style("region", &env, &ctx), "{theme}");
            if line.1.is_some() {
                assert_ne!(
                    line.1,
                    style("default", &env, &ctx).1,
                    "{theme}: the line would not show on the page"
                );
            }
        }
    }

    /// Relative luminance of an sRGB colour, as defined by WCAG 2.
    fn luminance(color: Color) -> f64 {
        let linear = |channel: u8| {
            let c = f64::from(channel) / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        let (r, g, b) = color.to_rgb(&XTERM_COLORS);
        0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
    }

    /// The contrast of two colours, from 1 to 21, as defined by WCAG 2.
    fn contrast(one: Color, other: Color) -> f64 {
        let (one, other) = (luminance(one), luminance(other));
        (one.max(other) + 0.05) / (one.min(other) + 0.05)
    }

    #[test]
    fn shipped_themes_keep_text_legible_and_marks_distinct() {
        let (ctx, env) = editor_with_modules();
        let names = run("(available-themes)", &env, &ctx);
        for name in ["modus-operandi", "modus-vivendi"] {
            assert!(
                names
                    .iter()
                    .any(|item| item == LispExp::string(name.into()))
            );
        }
        let marks = [
            Face::HL_LINE,
            Face::REGION,
            Face::LAZY_HIGHLIGHT,
            Face::REPLACE_MATCH,
        ];
        for name in names.iter() {
            let LispExp::String(name) = name else {
                panic!("expected a theme name")
            };
            assert!(run(&format!("(select-theme {name:?})"), &env, &ctx).is_truthy());
            let theme = ctx.theme();
            let page = theme.style(Face::DEFAULT);
            let mono = name.as_str() == "monochrome";
            for (i, face) in marks.iter().enumerate() {
                let mark = theme.style(*face);
                for other in &marks[..i] {
                    let prior = theme.style(*other);
                    if mono {
                        assert_ne!(mark, prior, "{name}: {face:?} and {other:?}");
                    } else {
                        assert_ne!(mark.bg, prior.bg, "{name}: {face:?} and {other:?}");
                    }
                }
                if !mono {
                    assert!(mark.bg.is_some() && mark.bg != page.bg, "{name}: {face:?}");
                }
            }
            for face in marks.into_iter().chain((!mono).then_some(Face::LINE_NUMBER)).chain([
                Face::DEFAULT,
                Face::MODE_LINE,
                Face::MODE_LINE_INACTIVE,
                Face::COMMENT,
                Face::intern("doc-comment"),
                Face::intern("completion-annotation"),
            ]) {
                let style = theme.style(face);
                if mono {
                    assert_eq!((style.fg, style.bg), (None, None), "{name}: {face:?}");
                    assert!(
                        face == Face::DEFAULT || !style.is_plain(),
                        "{name}: {face:?}"
                    );
                    continue;
                }
                let contrast = contrast(
                    style.fg.or(page.fg).expect("foreground"),
                    style.bg.or(page.bg).expect("background"),
                );
                assert!(
                    contrast >= 4.5,
                    "{name}: {} has contrast {contrast:.3}",
                    face.name()
                );
            }
        }
    }

    /// A part of the status line is drawn on the line of its window, the
    /// selected one's or another's: a colour that reads on one of them may not
    /// on the other. Three is what WCAG asks of the parts of an interface.
    #[test]
    fn every_shipped_theme_keeps_the_parts_of_both_mode_lines_legible() {
        let (ctx, env) = editor_with_modules();
        for name in run("(available-themes)", &env, &ctx).iter() {
            let LispExp::String(name) = name else {
                panic!("expected a theme name")
            };
            if name.as_str() == "monochrome" {
                continue;
            }
            run(&format!("(select-theme {name:?})"), &env, &ctx);
            let theme = ctx.theme();
            for line in [Face::MODE_LINE, Face::MODE_LINE_INACTIVE] {
                for part in [
                    Face::MODE_LINE_BUFFER,
                    Face::MODE_LINE_MODE,
                    Face::MODE_LINE_POSITION,
                    Face::MODE_LINE_PROJECT,
                    Face::MODE_LINE_FINDINGS,
                ] {
                    let mut style = theme.style(line);
                    style.merge(theme.style(part));
                    let contrast =
                        contrast(style.fg.expect("foreground"), style.bg.expect("background"));
                    assert!(
                        contrast >= 3.0,
                        "{name}: {} on {} has contrast {contrast:.3}",
                        part.name(),
                        line.name()
                    );
                }
            }
        }
    }

    /// The menus' faces are faces of every shipped theme, and the entry the
    /// keys are on, and one greyed out, look like neither the other entries
    /// nor each other: in a box of one colour, the selection would not show.
    #[test]
    fn every_shipped_theme_draws_the_selected_and_the_greyed_out_menu_entries_apart() {
        let (ctx, env) = editor_with_modules();
        let themes: Vec<String> = run("(available-themes)", &env, &ctx)
            .iter()
            .map(|name| match name {
                LispExp::String(name) => name.to_string(),
                other => panic!("a theme's name, not {other:?}"),
            })
            .collect();
        assert!(themes.len() > 1, "{themes:?}");
        for theme in &themes {
            for face in ["menu", "menu-selected", "menu-disabled"] {
                let named = run(
                    &format!("(assq '{face} (theme--faces {theme:?}))"),
                    &env,
                    &ctx,
                );
                assert!(!named.is_nil(), "{theme} does not name {face}");
            }
            run(&format!("(select-theme {theme:?})"), &env, &ctx);
            let menu = style("menu", &env, &ctx);
            let selected = style("menu-selected", &env, &ctx);
            let disabled = style("menu-disabled", &env, &ctx);
            assert_ne!(selected, menu, "{theme}: the selection would not show");
            assert_ne!(disabled, menu, "{theme}: a greyed-out entry would not");
            assert_ne!(selected, disabled, "{theme}");
            // A theme's colours replace the reverse video the module ships:
            // kept, it would swap them.
            if menu.1.is_some() {
                assert!(!menu.2.iter().any(|a| a == "reverse"), "{theme}: {menu:?}");
            }
        }
    }

    // ----------------------------------------------------------------
    // The selector
    // ----------------------------------------------------------------

    fn listing(env: &Arc<Env<Ctx>>, ctx: &Ctx) -> String {
        match run(
            r#"(with-current-buffer "*Themes*" (lambda () (buffer-string)))"#,
            env,
            ctx,
        ) {
            LispExp::String(s) => s.to_string(),
            other => panic!("expected the listing, got {other:?}"),
        }
    }

    #[test]
    fn the_listing_shows_what_is_installed() {
        let (ctx, env) = editor();
        run("(theme-list)", &env, &ctx);
        assert!(
            listing(&env, &ctx).contains("monochrome"),
            "got {:?}",
            listing(&env, &ctx)
        );
    }

    #[test]
    fn the_theme_in_force_is_marked() {
        let (ctx, env) = editor();
        run("(select-theme 'monochrome) (theme-list)", &env, &ctx);
        assert!(
            listing(&env, &ctx).contains("* monochrome"),
            "got {:?}",
            listing(&env, &ctx)
        );
    }

    #[test]
    fn preview_preserves_custom_faces_until_a_theme_is_confirmed() {
        let (ctx, env) = editor();
        run(r##"(select-theme 'monochrome)
                (set-face 'comment "#123456" nil '("bold" "italic"))
                (theme-list)"##, &env, &ctx);
        let before = style("comment", &env, &ctx);
        let line = listing(&env, &ctx).lines().position(|l| l.contains("nord")).unwrap() + 1;
        let preview = format!("(goto-line {line}) (theme-list-preview)");
        run(&preview, &env, &ctx);
        let shown = style("comment", &env, &ctx);
        assert_ne!(before, shown);
        assert_eq!(run("current-theme", &env, &ctx), LispExp::string("monochrome".into()));
        run("(theme-list-quit)", &env, &ctx);
        assert_eq!(style("comment", &env, &ctx), before);
        run("(theme-list)", &env, &ctx);
        run(&preview, &env, &ctx);
        run("(theme-list-select) (theme-list-quit)", &env, &ctx);
        assert_eq!(style("comment", &env, &ctx), shown);
        assert_eq!(run("current-theme", &env, &ctx), LispExp::string("nord".into()));
    }

    #[test]
    fn return_applies_the_theme_on_the_line() {
        let (ctx, env) = editor();
        run("(theme-list)", &env, &ctx);
        let shown = listing(&env, &ctx);
        let line = shown
            .lines()
            .position(|l| l.contains("monochrome"))
            .expect("monochrome should be listed")
            + 1;
        run(
            &format!("(goto-line {line}) (theme-list-select)"),
            &env,
            &ctx,
        );
        assert_eq!(
            run("current-theme", &env, &ctx),
            LispExp::string("monochrome".to_string())
        );
    }

    #[test]
    fn choosing_moves_the_mark_to_the_chosen_line() {
        // The listing is the only thing that knows it has changed.
        let (ctx, env) = editor();
        run("(theme-list)", &env, &ctx);
        assert!(!listing(&env, &ctx).contains('*'));
        let shown = listing(&env, &ctx);
        let line = shown
            .lines()
            .position(|l| l.contains("monochrome"))
            .expect("listed")
            + 1;
        run(
            &format!("(goto-line {line}) (theme-list-select)"),
            &env,
            &ctx,
        );
        assert!(listing(&env, &ctx).contains("* monochrome"));
    }

    #[test]
    fn the_listing_is_read_only() {
        let (ctx, env) = editor();
        run("(theme-list)", &env, &ctx);
        let before = listing(&env, &ctx);
        run(r#"(goto-char 0) (insert "typed")"#, &env, &ctx);
        assert_eq!(listing(&env, &ctx), before);
    }

    #[test]
    fn a_line_naming_no_theme_is_refused() {
        let (ctx, env) = editor();
        run("(theme-list)", &env, &ctx);
        run(
            r#"(set-buffer-read-only nil) (end-of-buffer) (insert "  not-a-theme\n")
               (set-buffer-read-only t)"#,
            &env,
            &ctx,
        );
        let line = listing(&env, &ctx)
            .lines()
            .position(|l| l.contains("not-a-theme"))
            .expect("the line was added")
            + 1;
        run(
            &format!("(goto-line {line}) (theme-list-select)"),
            &env,
            &ctx,
        );
        assert!(run("current-theme", &env, &ctx).is_nil());
    }
}
