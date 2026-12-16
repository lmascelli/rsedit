//! The tab bar: when the snapshot has one, what it tells of each tab, the
//! faces a front end draws it in, what a front end asks back from it, the
//! windows that keep the whole frame, and the bar on the wire.
//!
//! Design: `doc/architettura-editor.typ, <barra-tab>`.
#[cfg(test)]
mod tests {
    use crate::buffer::gap_buffer::GapBuffer;
    use crate::editor::{EditorState, create_global_env};
    use crate::managers::Hit;
    use crate::screen::{
        FromClient, FromServer, FrontEndState, Request, read_snapshot, write_snapshot,
    };
    use crate::ui::{
        Face, FrameSnapshot, Style, TabBarAction, TabBarFaces, TabId, Theme, expand_tab_label,
    };
    use crate::wire::{Reader, Writer};
    use risp::{Env, EvalError, LispExp, Parser, eval};
    use std::sync::Arc;

    type Ctx = EditorState<GapBuffer>;

    const W: usize = 80;
    const H: usize = 24;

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
        env.set_variable("frame-width".into(), LispExp::number(W as f64));
        env.set_variable("frame-height".into(), LispExp::number(H as f64));
        run("(setq mouse-mode t)", &env, &ctx);
        (ctx, env)
    }

    fn frame(ctx: &Ctx, env: &Arc<Env<Ctx>>) -> FrameSnapshot {
        ctx.snapshot(env, W, H)
    }

    /// The labels of FRAME's bar joined by a bar.
    fn labels(frame: &FrameSnapshot) -> String {
        let bar = frame.tab_bar.as_ref().expect("the frame has a tab bar");
        bar.tabs
            .iter()
            .map(|tab| tab.text.as_str())
            .collect::<Vec<_>>()
            .join("|")
    }

    fn selected(ctx: &Ctx, env: &Arc<Env<Ctx>>) -> String {
        match run("(tab-name)", env, ctx) {
            LispExp::String(name) => name.to_string(),
            other => panic!("(tab-name) gave {other:?}"),
        }
    }

    fn names(ctx: &Ctx, env: &Arc<Env<Ctx>>) -> LispExp<Ctx> {
        run("(mapcar 'tab-name (tab-list))", env, ctx)
    }

    // ------------------------------------------------------------------
    // When the bar is shown
    // ------------------------------------------------------------------

    #[test]
    fn with_one_tab_the_snapshot_has_no_bar_and_with_two_it_has() {
        let (ctx, env) = editor();
        let one = frame(&ctx, &env);
        assert_eq!(one.tab_bar, None);
        assert!(!ctx.tab_bar_shown(&env));

        run("(tab-new \"notes\")", &env, &ctx);
        let two = frame(&ctx, &env);
        assert!(ctx.tab_bar_shown(&env));
        assert_eq!(labels(&two), "1 · *scratch*|notes · *scratch*");
        let bar = two.tab_bar.as_ref().unwrap();
        assert!(bar.tabs[1].selected && !bar.tabs[0].selected);
        assert_eq!(
            two.views[0].rect, one.views[0].rect,
            "the bar takes no row of the frame: the front end gives it one"
        );

        run("(setq tab-bar-label-format \"%b\")", &env, &ctx);
        assert_eq!(labels(&frame(&ctx, &env)), "*scratch*|*scratch*");
        run("(tab-close)", &env, &ctx);
        let back = frame(&ctx, &env);
        assert_eq!(back.tab_bar, None, "one tab again, and the bar goes");
        assert!(!ctx.tab_bar_shown(&env));
    }

    #[test]
    fn tab_bar_show_t_shows_it_always_and_nil_never() {
        let (ctx, env) = editor();
        run("(setq tab-bar-show t)", &env, &ctx);
        assert_eq!(labels(&frame(&ctx, &env)), "*scratch*");
        assert!(ctx.tab_bar_shown(&env));

        run("(tab-new) (setq tab-bar-show nil)", &env, &ctx);
        assert_eq!(frame(&ctx, &env).tab_bar, None);
        assert!(!ctx.tab_bar_shown(&env));

        run("(tab-new) (setq tab-bar-show 2)", &env, &ctx);
        assert!(frame(&ctx, &env).tab_bar.is_some(), "more than two tabs");
        assert!(ctx.tab_bar_shown(&env));
    }

    #[test]
    fn the_bar_tells_each_tab_its_name_its_buffer_and_the_selected_one() {
        let (ctx, env) = editor();
        run(
            "(buffer-create \"one\") (buffer-create \"other\") (switch-to-buffer \"one\") \
             (tab-new \"b\") (switch-to-buffer \"other\") (tab-new \"c\") (tab-select \"b\")",
            &env,
            &ctx,
        );
        let shown = frame(&ctx, &env);
        assert_eq!(labels(&shown), "one|b · other|c · other");
        let bar = shown.tab_bar.as_ref().unwrap();
        let told: Vec<_> = bar
            .tabs
            .iter()
            .map(|tab| (tab.name.as_str(), tab.buffer.as_str(), tab.selected))
            .collect();
        assert_eq!(
            told,
            [("1", "one", false), ("b", "other", true), ("c", "other", false)]
        );
        let ids: Vec<_> = bar.tabs.iter().map(|tab| tab.tab).collect();
        assert_eq!(ids, [TabId(0), TabId(1), TabId(2)], "the numbers Lisp has");

        run(
            "(split-window-right) (other-window) (switch-to-buffer \"one\")",
            &env,
            &ctx,
        );
        assert_eq!(labels(&frame(&ctx, &env)), "1 · one|b · one|other");
        run("(other-window)", &env, &ctx);
        assert_eq!(labels(&frame(&ctx, &env)), "one|b · other|c · other");
        run("(other-window) (tab-select \"c\")", &env, &ctx);
        assert_eq!(labels(&frame(&ctx, &env)), "1 · one|b · one|other");
    }

    // ------------------------------------------------------------------
    // What the labels say
    // ------------------------------------------------------------------

    #[test]
    fn a_label_writes_the_name_the_place_and_the_buffer_of_the_tab() {
        assert_eq!(
            expand_tab_label("%i:%n %b %% %x", "rsedit", 2, "main.rs"),
            "2:rsedit main.rs % %x"
        );
        assert_eq!(expand_tab_label("%n\n", "a", 1, ""), "a ", "one row");

        let (ctx, env) = editor();
        run(
            "(buffer-create \"one\") (buffer-create \"other\") (switch-to-buffer \"one\") \
             (tab-new \"two\") (switch-to-buffer \"other\") \
             (setq tab-bar-label-format \"[%i %n %b]\")",
            &env,
            &ctx,
        );
        assert_eq!(labels(&frame(&ctx, &env)), "[1 1 one]|[2 two other]");
        run("(setq tab-bar-label-format 'wrong)", &env, &ctx);
        assert_eq!(labels(&frame(&ctx, &env)), "one|other", "the default");
    }

    #[test]
    fn beside_goes_along_the_bar_round_its_ends() {
        let (ctx, env) = editor();
        run("(tab-new \"b\") (tab-new \"c\")", &env, &ctx);
        let bar = frame(&ctx, &env).tab_bar.unwrap();
        assert_eq!(bar.beside(1), Some(TabId(0)), "after the last, the first");
        assert_eq!(bar.beside(-1), Some(TabId(1)));
        assert_eq!(bar.beside(-4), Some(TabId(1)));

        run("(setq tab-bar-show t) (tab-close) (tab-close)", &env, &ctx);
        let alone = frame(&ctx, &env).tab_bar.unwrap();
        assert_eq!(alone.beside(1), None, "no other tab");
    }

    // ------------------------------------------------------------------
    // Faces
    // ------------------------------------------------------------------

    #[test]
    fn a_theme_that_does_not_name_the_bars_faces_gives_the_status_lines() {
        let faces = TabBarFaces::of(&Theme::default());
        assert_eq!(faces.selected, Face::MODE_LINE);
        assert_eq!(faces.other, Face::MODE_LINE_INACTIVE);
        assert_eq!(faces.bar, Face::MODE_LINE_INACTIVE);

        let mut theme = Theme::default();
        theme.set(Face::TAB_BAR_TAB, Style::fg(crate::ui::Color::GREEN));
        let faces = TabBarFaces::of(&theme);
        assert_eq!(faces.selected, Face::TAB_BAR_TAB);
        assert_eq!(faces.other, Face::MODE_LINE_INACTIVE);

        let (ctx, env) = editor();
        run(
            "(tab-new) (set-face 'tab-bar-tab-inactive \"red\" nil nil)",
            &env,
            &ctx,
        );
        let faces = TabBarFaces::of(&frame(&ctx, &env).theme);
        assert_eq!(faces.other, Face::TAB_BAR_TAB_INACTIVE, "the frame's theme");
        assert_eq!(faces.selected, Face::MODE_LINE);
    }

    // ------------------------------------------------------------------
    // What a front end asks back
    // ------------------------------------------------------------------

    #[test]
    fn an_action_selects_closes_or_makes_a_tab_as_its_command() {
        let (ctx, env) = editor();
        run("(tab-new \"b\") (tab-new \"c\")", &env, &ctx);
        ctx.tab_bar_action(TabBarAction::Select(TabId(0)), &env);
        assert_eq!(selected(&ctx, &env), "1");

        ctx.tab_bar_action(TabBarAction::Close(TabId(1)), &env);
        assert_eq!(names(&ctx, &env), run("'(\"1\" \"c\")", &env, &ctx));

        ctx.tab_bar_action(TabBarAction::New, &env);
        assert_eq!(names(&ctx, &env), run("'(\"1\" \"2\" \"c\")", &env, &ctx));
        assert_eq!(selected(&ctx, &env), "2", "after the selected one, and selected");

        ctx.tab_bar_action(TabBarAction::Select(TabId(1)), &env);
        ctx.tab_bar_action(TabBarAction::Close(TabId(1)), &env);
        assert_eq!(
            names(&ctx, &env),
            run("'(\"1\" \"2\" \"c\")", &env, &ctx),
            "a tab no longer there: nothing changes"
        );
        assert_eq!(selected(&ctx, &env), "2");
    }

    #[test]
    fn the_first_row_is_the_windows_with_or_without_a_bar() {
        let (ctx, env) = editor();
        frame(&ctx, &env);
        assert!(matches!(ctx.hit_test(1, 0), Some(Hit::Text { line: 0, .. })));
        run("(tab-new)", &env, &ctx);
        frame(&ctx, &env);
        assert!(matches!(ctx.hit_test(1, 0), Some(Hit::Text { line: 0, .. })));
    }

    // ------------------------------------------------------------------
    // On the wire
    // ------------------------------------------------------------------

    fn written(new: &FrameSnapshot, base: Option<(u32, &FrameSnapshot)>) -> Vec<u8> {
        let mut w = Writer::new();
        write_snapshot(&mut w, new, base);
        w.into_bytes()
    }

    fn read(bytes: &[u8], base: Option<(u32, &FrameSnapshot)>) -> FrameSnapshot {
        let mut r = Reader::new(bytes);
        let frame = read_snapshot(&mut r, base).expect("the snapshot must read back");
        r.finish().expect("nothing after the snapshot");
        frame
    }

    #[test]
    fn the_bar_comes_back_from_the_wire_and_is_written_only_when_it_changed() {
        let (ctx, env) = editor();
        let without = frame(&ctx, &env);
        run("(tab-new \"città\")", &env, &ctx);
        let with = frame(&ctx, &env);
        assert_eq!(read(&written(&with, None), None), with);
        assert_eq!(read(&written(&with, Some((3, &without))), Some((3, &without))), with);
        assert_eq!(read(&written(&without, Some((4, &with))), Some((4, &with))), without);

        let mut same = with.clone();
        same.echo_message = "un messaggio".into();
        let mut moved = same.clone();
        moved.tab_bar.as_mut().unwrap().tabs[0].text = "9".into();
        let unchanged = written(&same, Some((5, &with)));
        assert!(
            unchanged.len() + 8 < written(&moved, Some((5, &with))).len(),
            "a bar as the one before is not on the wire"
        );
        assert_eq!(read(&unchanged, Some((5, &with))), same);
    }

    #[test]
    fn the_actions_and_whether_the_bar_is_shown_come_back_from_the_wire() {
        for action in [
            TabBarAction::Select(TabId(7)),
            TabBarAction::Close(TabId(300)),
            TabBarAction::New,
        ] {
            let sent = FromClient::Request(9, Request::TabBar(action));
            let mut bytes = Vec::new();
            sent.write_to(&mut bytes).expect("write");
            let back = FromClient::read_from(&mut bytes.as_slice()).expect("read");
            assert_eq!(back, Some(sent));
        }
        let state = FromServer::State(FrontEndState {
            tab_bar: true,
            ..FrontEndState::default()
        });
        let mut bytes = Vec::new();
        state.write_to(&mut bytes).expect("write");
        let back = FromServer::read_from(&mut bytes.as_slice(), None).expect("read");
        assert_eq!(back, Some(state));
    }
}
