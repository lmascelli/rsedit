//! The tab bar: when the snapshot has one, what its labels say and where they
//! stand, the faces it is drawn in, the windows below it, the mouse on it,
//! and the bar on the wire.
//!
//! Design: `doc/architettura-editor.typ, <barra-tab>`.
#[cfg(test)]
mod tests {
    use crate::buffer::gap_buffer::GapBuffer;
    use crate::editor::{EditorState, create_global_env};
    use crate::input::{KeyModifiers, MouseButton, MouseEvent, MouseKind};
    use crate::managers::Hit;
    use crate::screen::{read_snapshot, write_snapshot};
    use crate::ui::{
        Face, FrameSnapshot, MORE_AFTER, Style, TabBar, TabBarFaces, TabId, Theme,
        expand_tab_label,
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

    /// The labels of FRAME's bar, as drawn, joined by a bar.
    fn labels(frame: &FrameSnapshot) -> String {
        let bar = frame.tab_bar.as_ref().expect("the frame has a tab bar");
        bar.labels
            .iter()
            .map(|label| label.text.as_str())
            .collect::<Vec<_>>()
            .join("|")
    }

    fn selected(ctx: &Ctx, env: &Arc<Env<Ctx>>) -> String {
        match run("(tab-name)", env, ctx) {
            LispExp::String(name) => name.to_string(),
            other => panic!("(tab-name) gave {other:?}"),
        }
    }

    fn mouse(ctx: &Ctx, env: &Arc<Env<Ctx>>, kind: MouseKind, column: u16, row: u16) -> bool {
        ctx.handle_mouse_event(
            MouseEvent {
                kind,
                column,
                row,
                modifiers: KeyModifiers::default(),
            },
            env,
        )
    }

    fn plain_faces() -> TabBarFaces {
        TabBarFaces::of(&Theme::default())
    }

    // ------------------------------------------------------------------
    // When the bar is shown
    // ------------------------------------------------------------------

    #[test]
    fn with_one_tab_the_snapshot_has_no_bar_and_with_two_it_has() {
        let (ctx, env) = editor();
        let one = frame(&ctx, &env);
        assert_eq!(one.tab_bar, None);
        assert_eq!(one.views[0].rect.y, 0, "the windows start on the first row");

        run("(tab-new \"notes\")", &env, &ctx);
        let two = frame(&ctx, &env);
        assert_eq!(labels(&two), " 1 | notes ");
        let bar = two.tab_bar.as_ref().unwrap();
        assert!(bar.labels[1].selected && !bar.labels[0].selected);
        assert_eq!(
            two.views[0].rect.y, 1,
            "the windows give the first row up to the bar"
        );
        assert_eq!(
            two.views[0].rect.height + 1,
            one.views[0].rect.height,
            "and one row of their height"
        );

        run("(tab-close)", &env, &ctx);
        let back = frame(&ctx, &env);
        assert_eq!(back.tab_bar, None, "one tab again, and the bar goes");
        assert_eq!(back.views[0].rect, one.views[0].rect);
    }

    #[test]
    fn tab_bar_show_t_shows_it_always_and_nil_never() {
        let (ctx, env) = editor();
        run("(setq tab-bar-show t)", &env, &ctx);
        assert_eq!(labels(&frame(&ctx, &env)), " 1 ");

        run("(tab-new) (setq tab-bar-show nil)", &env, &ctx);
        let hidden = frame(&ctx, &env);
        assert_eq!(hidden.tab_bar, None);
        assert_eq!(hidden.views[0].rect.y, 0);

        run("(tab-new) (setq tab-bar-show 2)", &env, &ctx);
        assert!(frame(&ctx, &env).tab_bar.is_some(), "more than two tabs");
    }

    #[test]
    fn the_bar_selects_the_tab_whose_windows_are_drawn() {
        let (ctx, env) = editor();
        run("(tab-new \"b\") (tab-new \"c\") (tab-select \"b\")", &env, &ctx);
        let shown = frame(&ctx, &env);
        let bar = shown.tab_bar.as_ref().unwrap();
        let chosen: Vec<_> = bar.labels.iter().filter(|label| label.selected).collect();
        assert_eq!(chosen.len(), 1);
        assert_eq!(chosen[0].text, " b ");
    }

    // ------------------------------------------------------------------
    // What the labels say, and where they stand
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
        assert_eq!(labels(&frame(&ctx, &env)), " 1 | two ", "the default");
    }

    #[test]
    fn labels_that_do_not_fit_scroll_to_show_the_selected_one() {
        let tabs: Vec<(TabId, String)> = (0..6).map(|n| (TabId(n), format!("[{n}..]"))).collect();
        // Six labels of five cells on a row of sixteen.
        let first = TabBar::compose(tabs.clone(), TabId(0), 16, plain_faces());
        assert!(!first.more_before && first.more_after);
        assert_eq!(first.labels.len(), 3);
        assert_eq!(first.labels[2].column, 10);

        let last = TabBar::compose(tabs.clone(), TabId(5), 16, plain_faces());
        assert!(last.more_before && !last.more_after);
        assert_eq!(last.labels.first().unwrap().column, 1, "after the arrow");
        assert_eq!(last.labels.last().unwrap().tab, TabId(5));

        let middle = TabBar::compose(tabs.clone(), TabId(3), 16, plain_faces());
        assert!(middle.more_before && middle.more_after);
        assert!(middle.labels.iter().any(|label| label.tab == TabId(3)));
        let end = middle.labels.last().unwrap();
        assert!(end.column + end.width < 16, "the last cell is the arrow's");

        let narrow = TabBar::compose(tabs, TabId(2), 4, plain_faces());
        assert_eq!(narrow.labels.len(), 1);
        assert_eq!(narrow.labels[0].text, "[2", "cut between the arrows");
        assert_eq!(MORE_AFTER, '>');
    }

    // ------------------------------------------------------------------
    // Faces
    // ------------------------------------------------------------------

    #[test]
    fn a_theme_that_does_not_name_the_bars_faces_gives_the_status_lines() {
        let faces = plain_faces();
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
        let bar = frame(&ctx, &env).tab_bar.unwrap();
        assert_eq!(bar.labels[0].face, Face::TAB_BAR_TAB_INACTIVE);
        assert_eq!(bar.labels[1].face, Face::MODE_LINE);
    }

    // ------------------------------------------------------------------
    // The mouse
    // ------------------------------------------------------------------

    #[test]
    fn a_click_on_a_label_selects_its_tab_and_the_middle_button_closes_it() {
        let (ctx, env) = editor();
        run("(tab-new \"b\") (tab-new \"c\")", &env, &ctx);
        frame(&ctx, &env);
        // " 1 " is cells 0 to 2, " b " 3 to 5, " c " 6 to 8.
        assert_eq!(ctx.hit_test(4, 0), Some(Hit::TabBar { tab: Some(TabId(1)) }));
        assert_eq!(ctx.hit_test(40, 0), Some(Hit::TabBar { tab: None }));
        assert!(mouse(&ctx, &env, MouseKind::Down(MouseButton::Left), 1, 0));
        assert_eq!(selected(&ctx, &env), "1");

        frame(&ctx, &env);
        assert!(mouse(&ctx, &env, MouseKind::Down(MouseButton::Middle), 4, 0));
        assert_eq!(
            run("(mapcar 'tab-name (tab-list))", &env, &ctx),
            run("'(\"1\" \"c\")", &env, &ctx)
        );
        assert!(
            !mouse(&ctx, &env, MouseKind::Down(MouseButton::Left), 40, 0),
            "past the labels nothing happens"
        );
    }

    #[test]
    fn the_wheel_on_the_bar_goes_along_the_tabs_round_the_ends() {
        let (ctx, env) = editor();
        run("(tab-new \"b\") (tab-new \"c\")", &env, &ctx);
        frame(&ctx, &env);
        assert!(mouse(&ctx, &env, MouseKind::ScrollDown, 30, 0));
        assert_eq!(selected(&ctx, &env), "1", "after the last, the first");
        assert!(mouse(&ctx, &env, MouseKind::ScrollUp, 30, 0));
        assert_eq!(selected(&ctx, &env), "c");
    }

    #[test]
    fn without_a_bar_the_first_row_is_the_windows() {
        let (ctx, env) = editor();
        frame(&ctx, &env);
        assert!(matches!(ctx.hit_test(1, 0), Some(Hit::Text { .. })));
        run("(tab-new)", &env, &ctx);
        frame(&ctx, &env);
        assert!(matches!(ctx.hit_test(1, 1), Some(Hit::Text { line: 0, .. })));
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
        moved.tab_bar.as_mut().unwrap().labels[0].text = " 9 ".into();
        let unchanged = written(&same, Some((5, &with)));
        assert!(
            unchanged.len() + 8 < written(&moved, Some((5, &with))).len(),
            "a bar as the one before is not on the wire"
        );
        assert_eq!(read(&unchanged, Some((5, &with))), same);
    }
}
