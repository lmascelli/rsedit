//! The tab bar in the terminal: its row above the frame, under the menu
//! bar's, how the labels, the buttons and the arrows are laid out on it,
//! and what the mouse on it asks of the editor.
//!
//! Design: `doc/architettura-editor.typ, <barra-tab>`.
use crate::tui::colour::ColorDepth::TrueColor;
use crate::tui::render::{Bars, render_screen};
use crate::tui::tab_bar::{Part, action_at, layout, part_at};
use crossterm::event::{MouseButton, MouseEventKind};
use rsedit_core::{
    EditorState, Env, GapBuffer, Parser, TabBar, TabBarAction, TabBarFaces, TabId, TabLabel,
    Theme, create_global_env, eval, isolate_config_for_tests,
};
use std::sync::Arc;

type Ctx = EditorState<GapBuffer>;

fn editor() -> (Ctx, Arc<Env<Ctx>>) {
    isolate_config_for_tests();
    create_global_env::<GapBuffer>().expect("global env")
}

fn run(src: &str, env: &Arc<Env<Ctx>>, ctx: &Ctx) {
    let ast = Parser::new(&format!("(progn {src})"))
        .next()
        .expect("test source must parse");
    eval(&ast, env.clone(), ctx).unwrap_or_else(|why| panic!("evaluating {src}: {why:?}"));
}

/// A bar of the tabs LABELS, the one at SELECTED selected, each numbered by
/// its place.
fn bar(labels: &[&str], selected: usize) -> TabBar {
    TabBar {
        tabs: labels
            .iter()
            .enumerate()
            .map(|(at, text)| TabLabel {
                tab: TabId(at),
                name: text.to_string(),
                text: text.to_string(),
                buffer: "*scratch*".into(),
                selected: at == selected,
            })
            .collect(),
    }
}

fn faces() -> TabBarFaces {
    TabBarFaces::of(&Theme::default())
}

/// The row as [`layout`] lays BAR out on WIDTH cells, its pieces joined.
fn row(bar: &TabBar, width: usize) -> String {
    layout(bar, width, faces())
        .into_iter()
        .map(|piece| piece.text)
        .collect()
}

/// Returns every `MoveTo` with the text printed straight after it.
fn printed(rendered: &str) -> Vec<(u16, u16, String)> {
    let mut out = Vec::new();
    for chunk in rendered.split('\u{1b}').skip(1) {
        let Some(body) = chunk.strip_prefix('[') else {
            continue;
        };
        let Some(end) = body.find('H') else { continue };
        let Some((row, col)) = body[..end].split_once(';') else {
            continue;
        };
        let (Ok(row), Ok(col)) = (row.parse::<u16>(), col.parse::<u16>()) else {
            continue;
        };
        out.push((col - 1, row - 1, body[end + 1..].to_string()));
    }
    out
}

// ------------------------------------------------------------------
// The layout
// ------------------------------------------------------------------

#[test]
fn each_label_has_room_the_selected_one_its_close_button_and_a_plus_follows() {
    assert_eq!(row(&bar(&["1", "b", "c"], 1), 80), " 1 │ b × │ c │ + ");
    assert_eq!(
        row(&bar(&["  spaced  ", "x"], 0), 80),
        " spaced × │ x │ + ",
        "the spaces a format writes at the ends go: the room is the bar's"
    );
    let selected: Vec<_> = layout(&bar(&["1", "b"], 1), 80, faces())
        .into_iter()
        .filter(|piece| piece.face == faces().selected)
        .map(|piece| piece.part)
        .collect();
    assert_eq!(selected, [Part::Label(TabId(1)), Part::Close(TabId(1))]);
}

#[test]
fn labels_that_do_not_fit_scroll_to_show_the_selected_one() {
    let six = ["[0..]", "[1..]", "[2..]", "[3..]", "[4..]", "[5..]"];
    // Labels of seven cells, the selected one nine, on a row of thirty, four
    // of which are the + button's.
    assert_eq!(
        row(&bar(&six, 0), 30),
        " [0..] × │ [1..] │ [2..] >│ + ",
        "from the first, an arrow where tabs are left out"
    );
    assert_eq!(
        row(&bar(&six, 5), 30),
        "< [3..] │ [4..] │ [5..] × │ + ",
        "as far left as lets the row end with the selected one"
    );
    let middle = row(&bar(&six, 3), 30);
    assert!(middle.starts_with('<') && middle.contains(" [3..] × "), "{middle}");
    assert!(middle.ends_with(">│ + "), "{middle}");
    for width in [30, 25, 12, 3] {
        for selected in 0..6 {
            let shown = row(&bar(&six, selected), width);
            assert!(
                rsedit_core::width::cells(&shown) <= width,
                "{shown:?} on {width} cells"
            );
        }
    }
}

#[test]
fn on_a_narrow_row_the_label_is_cut_and_the_buttons_stay() {
    let three = ["[0..]", "[1..]", "[2..]"];
    assert_eq!(
        row(&bar(&three, 1), 8),
        "< [1.× >",
        "no + under sixteen cells; the close button before the label"
    );
}

// ------------------------------------------------------------------
// The mouse
// ------------------------------------------------------------------

#[test]
fn a_click_selects_closes_or_makes_and_the_middle_button_closes() {
    let bar = bar(&["1", "b", "c"], 1);
    let theme = Theme::default();
    let click = MouseEventKind::Down(MouseButton::Left);
    let middle = MouseEventKind::Down(MouseButton::Middle);
    // " 1 │ b × │ c │ + ": " 1 " 0-2, "│" 3, " b " 4-6, "× " 7-8, "│" 9,
    // " c " 10-12, "│" 13, " + " 14-16.
    assert_eq!(part_at(&bar, 80, faces(), 4), Some(Part::Label(TabId(1))));
    assert_eq!(part_at(&bar, 80, faces(), 3), Some(Part::Separator));
    let at = |kind, x| action_at(&bar, 80, &theme, kind, x);
    assert_eq!(at(click, 1), Some(TabBarAction::Select(TabId(0))));
    assert_eq!(at(click, 7), Some(TabBarAction::Close(TabId(1))));
    assert_eq!(at(click, 15), Some(TabBarAction::New));
    assert_eq!(at(click, 3), None, "a separator asks nothing");
    assert_eq!(at(click, 40), None, "nor the row past the pieces");
    assert_eq!(at(middle, 11), Some(TabBarAction::Close(TabId(2))));
    assert_eq!(at(middle, 15), None);
    assert_eq!(
        at(MouseEventKind::ScrollDown, 40),
        Some(TabBarAction::Select(TabId(2)))
    );
    assert_eq!(
        at(MouseEventKind::ScrollUp, 0),
        Some(TabBarAction::Select(TabId(0)))
    );
}

#[test]
fn a_click_on_an_arrow_goes_to_the_tab_beside() {
    let six = ["[0..]", "[1..]", "[2..]", "[3..]", "[4..]", "[5..]"];
    let bar = bar(&six, 5);
    let theme = Theme::default();
    let click = MouseEventKind::Down(MouseButton::Left);
    assert_eq!(
        action_at(&bar, 30, &theme, click, 0),
        Some(TabBarAction::Select(TabId(4)))
    );
}

// ------------------------------------------------------------------
// On the terminal
// ------------------------------------------------------------------

#[test]
fn the_tab_bar_has_its_row_above_the_frame_under_the_menu_bar() {
    let (state, env) = editor();
    run(
        r#"(buffer-create "a") (switch-to-buffer "a")
           (buffer-create "notes") (tab-new "second")
           (switch-to-buffer "notes") (insert "alpha")"#,
        &env,
        &state,
    );
    let snapshot = state.snapshot(&env, 80, 22);
    let tabs = Bars {
        menu: false,
        tabs: true,
    };
    let mut out: Vec<u8> = Vec::new();
    render_screen(&mut out, &snapshot, TrueColor, tabs, None, None).expect("render");
    let runs = printed(&String::from_utf8(out).expect("valid UTF-8"));
    for run in [(0, 0, " a "), (4, 0, " notes "), (0, 1, "alpha")] {
        assert!(
            runs.iter()
                .any(|(x, y, text)| (*x, *y) == (run.0, run.1) && text.starts_with(run.2)),
            "{run:?} in {runs:?}"
        );
    }

    let both = Bars {
        menu: true,
        tabs: true,
    };
    assert_eq!((both.rows(), both.tab_row()), (2, Some(1)));
    let mut out: Vec<u8> = Vec::new();
    render_screen(&mut out, &snapshot, TrueColor, both, None, None).expect("render");
    let runs = printed(&String::from_utf8(out).expect("valid UTF-8"));
    for run in [(4, 1, " notes "), (0, 2, "alpha")] {
        assert!(
            runs.iter()
                .any(|(x, y, text)| (*x, *y) == (run.0, run.1) && text.starts_with(run.2)),
            "below the menu bar: {run:?} in {runs:?}"
        );
    }
}

#[test]
fn a_row_given_to_a_bar_the_frame_does_not_have_yet_stays_empty() {
    let (state, env) = editor();
    run(r#"(insert "alpha")"#, &env, &state);
    let snapshot = state.snapshot(&env, 80, 23);
    assert_eq!(snapshot.tab_bar, None);
    let tabs = Bars {
        menu: false,
        tabs: true,
    };
    let mut out: Vec<u8> = Vec::new();
    render_screen(&mut out, &snapshot, TrueColor, tabs, None, None).expect("render");
    let runs = printed(&String::from_utf8(out).expect("valid UTF-8"));
    assert!(
        runs.iter().filter(|(_, y, _)| *y == 0).all(|(_, _, text)| text.trim().is_empty()),
        "{runs:?}"
    );
    assert!(runs.iter().any(|(x, y, text)| (*x, *y) == (0, 1) && text.starts_with("alpha")));
}
