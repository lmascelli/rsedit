//! The font of a window: `gui-font-family`, `gui-font-size` and
//! `gui-line-spacing` as a window reads them, over a session's wire too, and
//! `font-family-list`, with the fonts a front end lists.
//!
//! Design: `doc/architettura-editor.typ, <gui-font>`.
#[cfg(test)]
mod tests {
    use crate::buffer::gap_buffer::GapBuffer;
    use crate::editor::{EditorState, create_global_env};
    use crate::screen::{FromServer, FrontEndState};
    use crate::{FontFamily, WindowFont, provide_fonts, window_font};
    use risp::{Env, LispExp, Parser, eval};
    use std::sync::Arc;

    type Ctx = EditorState<GapBuffer>;

    fn run(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) -> LispExp<Ctx> {
        let ast = Parser::new(src).next().expect("test source must parse");
        eval(&ast, env.clone(), ctx).unwrap_or_else(|why| panic!("evaluating {src}: {why:?}"))
    }

    #[test]
    fn the_settings_say_what_font_the_window_draws_in() {
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        assert_eq!(window_font(&env), WindowFont::default());
        for (source, families) in [
            (r#"(setq gui-font-family "Hack")"#, vec!["Hack"]),
            (
                r#"(setq gui-font-family '("Hack" 3 "" "Menlo"))"#,
                vec!["Hack", "Menlo"],
            ),
            ("(setq gui-font-family nil)", vec![]),
            ("(setq gui-font-family 12)", vec![]),
        ] {
            run(source, &env, &ctx);
            assert_eq!(window_font(&env).families, families, "{source}");
        }
        // Kept within what can be read, the default for what is no number.
        for (value, size, spacing) in [
            ("20", 20.0, 20.0),
            ("0", 8.0, 0.0),
            ("-3", 8.0, 0.0),
            ("900", 40.0, 40.0),
            ("\"large\"", 16.0, 2.0),
            ("nil", 16.0, 2.0),
        ] {
            run(
                &format!("(progn (setq gui-font-size {value}) (setq gui-line-spacing {value}))"),
                &env,
                &ctx,
            );
            let font = window_font(&env);
            assert_eq!((font.size, font.line_spacing), (size, spacing), "{value}");
        }
    }

    #[test]
    fn font_family_list_gives_the_names_a_front_end_lists() {
        // The one test that gives the fonts: they are given once.
        provide_fonts(|| {
            [("Menlo", true), ("Times", false)]
                .map(|(name, monospaced)| FontFamily {
                    name: name.to_string(),
                    monospaced,
                })
                .to_vec()
        });
        let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
        for (source, names) in [
            ("(string-join (font-family-list) \"|\")", "Menlo|Times"),
            ("(string-join (font-family-list t) \"|\")", "Menlo"),
        ] {
            assert_eq!(
                run(source, &env, &ctx),
                LispExp::string(names.to_string()),
                "{source}"
            );
        }
    }

    fn sent(font: WindowFont) -> Option<FromServer> {
        let state = FromServer::State(FrontEndState {
            menu_bar_mode: true,
            tab_bar: false,
            mouse_mode: true,
            prompt_open: false,
            vim_state: "nil".to_string(),
            font,
        });
        let mut bytes = Vec::new();
        state.write_to(&mut bytes).expect("written");
        FromServer::read_from(&mut bytes.as_slice(), None).ok()?
    }

    #[test]
    fn a_session_tells_its_windows_the_font() {
        let font = WindowFont {
            families: vec!["Hack".to_string(), "Fira Code".to_string()],
            size: 13.5,
            line_spacing: 0.0,
        };
        let Some(FromServer::State(back)) = sent(font.clone()) else {
            panic!("a state");
        };
        assert_eq!(back.font, font);
        // A size the window would divide by is no font.
        for size in [0.0, f32::NAN, f32::INFINITY] {
            assert!(
                sent(WindowFont {
                    size,
                    ..font.clone()
                })
                .is_none(),
                "{size}"
            );
        }
    }
}
