//! The window front end: egui's keys, text and IME turned into the
//! editor's keys and text, the shortcuts the platform takes for itself, and
//! the commands the platform's shortcuts run through the core, the menus,
//! the attributes of a style as they are drawn, and the order of the fonts.
//!
//! Design: `doc/architettura-editor.typ, <gui>`.
use super::Core;
use super::app::{EditorApp, WindowFront, set_up_context};
use super::fonts::{MainFont, TextFont, Variant, font_definitions};
use super::keys::{character_shortcut, special_key};
use super::menus::beside_in_bar;
use super::paint::{
    Grid, cell_size, colors, from_a_pixel, paint_view, row, smoothing, text_format, underline,
};
use super::tabs::{CLOSE, PADDING, show_tab_bar};
use eframe::egui::{self, Color32, FontId, Pos2, Rect, Stroke, Vec2};
use rsedit_core::{
    Backend, Color, ELispExp, FrameSnapshot, FrontEnd, GapBuffer, KeyCode, KeyModifiers, Local,
    Parser, Style, TabBar, TabBarAction, TabId, Theme, UnderlineStyle, WindowFont,
    create_global_env, eval,
};

/// Runs a pass of egui in CTX with INPUT and returns what came of it, but for
/// the textures, which no test draws and egui will have cleared, not dropped.
fn pass(
    ctx: &egui::Context,
    input: egui::RawInput,
    run: impl FnMut(&egui::Context),
) -> egui::FullOutput {
    let mut output = ctx.run_pass(input, run);
    output.textures_delta.clear();
    output
}

/// Returns an editor with the shipped modules the window relies on loaded,
/// vim among them, kept for the rest of the test run as `EditorApp`
/// borrows it.
fn editor() -> Local<'static, GapBuffer> {
    rsedit_core::isolate_config_for_tests();
    let (state, env) = create_global_env::<GapBuffer>().expect("core");
    let state: &'static _ = Box::leak(Box::new(state));
    let core = Local { state, env };
    core.state.resize(core.env.clone(), 100, 32);
    // Unit tests use the checked-in modules, independently of where Cargo
    // places the test executable or whether build output has been copied.
    let data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("core/lisp");
    core.env.set_variable(
        "lisp-path".into(),
        ELispExp::proper_list(
            ["base", "features", "languages"]
                .iter()
                .map(|kind| ELispExp::string(data.join(kind).to_str().unwrap().into()))
                .collect(),
        ),
    );
    for module in ["common-keymaps", "minibuffer", "clipboard", "vim"] {
        let loaded = core
            .value("require", vec![Local::<GapBuffer>::quote(module)])
            .unwrap_or_else(|why| panic!("load {module}: {why}"));
        assert!(
            !loaded.is_nil(),
            "module {module} not found under {}: {:?}",
            data.display(),
            core.state.get_logs()
        );
    }
    assert!(core.env.get_function("vim-mode").is_some());
    core
}

/// Returns the value of SOURCE, evaluated in the editor.
fn expression(core: &Local<'static, GapBuffer>, source: &str) -> ELispExp<GapBuffer> {
    let ast = Parser::new(source).next().expect("parse");
    eval(&ast, core.env.clone(), core.state).expect("eval")
}

fn wait_for(core: &Local<'static, GapBuffer>, ready: impl Fn() -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while !ready() {
        core.state.tick(&core.env);
        assert!(
            std::time::Instant::now() < deadline,
            "file I/O did not finish"
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

/// Returns the editor's frame, at the size `editor` gives it.
fn frame(core: &Local<'static, GapBuffer>) -> FrameSnapshot {
    core.state.snapshot(&core.env, 100, 32)
}

#[test]
fn meta_symbols_use_the_actual_text_even_without_a_logical_key() {
    for fallback in [None, Some('\\'), Some(','), Some('.')] {
        for symbol in ['<', '>'] {
            for shift in [false, true] {
                let text = symbol.to_string();
                let event = character_shortcut(
                    fallback,
                    KeyModifiers {
                        alt: true,
                        shift,
                        ..Default::default()
                    },
                    Some(&text),
                )
                .unwrap();
                assert_eq!(event.code, KeyCode::Char(symbol));
                assert!(event.modifiers.alt);
                assert!(!event.modifiers.shift);
            }
        }
    }
    let event = character_shortcut(
        Some('2'),
        KeyModifiers {
            ctrl: true,
            shift: true,
            ..Default::default()
        },
        Some("\""),
    )
    .unwrap();
    assert_eq!(
        event.code,
        KeyCode::Char('"'),
        "do not substitute US Shift+2 (@) for the reported character"
    );
    assert!(event.modifiers.ctrl);
    assert!(!event.modifiers.shift);
}

#[test]
fn meta_angle_brackets_move_without_inserting_in_plain_and_vim_buffers() {
    for vim in [false, true] {
        let core = editor();
        core.text("one\ntwo\n");
        if vim {
            core.value("global-vim-mode", vec![ELispExp::t()]).unwrap();
        }
        core.value("goto-char", vec![ELispExp::number(0.)]).unwrap();
        core.text_input(
            ">",
            KeyModifiers {
                alt: true,
                shift: true,
                ..Default::default()
            },
        );
        assert_eq!(
            expression(&core, "(point)"),
            ELispExp::number(8.),
            "M->, vim={vim}"
        );
        core.text_input(
            "<",
            KeyModifiers {
                alt: true,
                ..Default::default()
            },
        );
        assert_eq!(
            expression(&core, "(point)"),
            ELispExp::number(0.),
            "M-<, vim={vim}"
        );
        assert_eq!(
            expression(&core, "(buffer-string)"),
            ELispExp::string("one\ntwo\n".into())
        );
    }
}

#[test]
fn altgr_and_non_ascii_composition_stay_literal_text() {
    let core = editor();
    core.text_input(
        "@",
        KeyModifiers {
            ctrl: true,
            alt: true,
            ..Default::default()
        },
    );
    core.text_input(
        "é",
        KeyModifiers {
            alt: true,
            ..Default::default()
        },
    );
    core.text_input(
        "ae",
        KeyModifiers {
            alt: true,
            ..Default::default()
        },
    );
    assert_eq!(
        expression(&core, "(buffer-string)"),
        ELispExp::string("@éae".into())
    );
}

#[test]
fn shortcuts_without_text_keep_the_shift_fallback() {
    let event = character_shortcut(
        Some('.'),
        KeyModifiers {
            alt: true,
            shift: true,
            ..Default::default()
        },
        None,
    )
    .unwrap();
    assert_eq!(event.code, KeyCode::Char('>'));
    assert!(event.modifiers.alt);
    assert!(!event.modifiers.shift);
    let event = character_shortcut(
        Some('-'),
        KeyModifiers {
            ctrl: true,
            shift: true,
            ..Default::default()
        },
        None,
    )
    .unwrap();
    assert_eq!(event.code, KeyCode::Char('_'));
    assert!(event.modifiers.ctrl);
    assert!(!event.modifiers.shift);
}

#[test]
fn typing_unicode_and_pasting_share_the_core_buffer() {
    let core = editor();
    core.text("caffè 🦀");
    core.state.handle_paste("\nseconda riga".into(), &core.env);
    assert_eq!(
        expression(&core, "(buffer-string)"),
        ELispExp::string("caffè 🦀\nseconda riga".into())
    );
    assert!(
        frame(&core)
            .focused_view()
            .unwrap()
            .lines
            .iter()
            .any(|line| line.contains("caffè"))
    );
}

#[test]
fn gui_commands_keep_vim_and_undo_dispatch() {
    let core = editor();
    core.value("global-vim-mode", vec![ELispExp::t()]).unwrap();
    core.text("ihello");
    core.key(KeyCode::Esc, KeyModifiers::default());
    assert_eq!(core.vim_state(), "normal");
    core.command("undo");
    assert_eq!(
        expression(&core, "(buffer-string)"),
        ELispExp::string("".into())
    );
    assert!(!core.prompt_open());
    assert!(
        !core
            .state
            .get_logs()
            .iter()
            .any(|line| line.contains("Vim: "))
    );
}

#[test]
fn a_prompt_blocks_the_commands_of_the_platforms_shortcuts() {
    let core = editor();
    core.command("find-file");
    assert!(core.prompt_open());
    let before = expression(&core, "(current-buffer)");
    core.command("undo");
    assert_eq!(expression(&core, "(current-buffer)"), before);
    core.key(KeyCode::Esc, KeyModifiers::default());
    assert!(!core.prompt_open());
}

#[test]
fn file_open_is_data_not_an_interpolated_lisp_program() {
    let core = editor();
    let name = if cfg!(target_os = "windows") {
        format!("rsedit-gui-{}-' space.txt", std::process::id())
    } else {
        format!("rsedit-gui-{}-quote\".txt", std::process::id())
    };
    let path = std::env::temp_dir().join(name);
    std::fs::write(&path, "file text").unwrap();
    core.open(&path).unwrap();
    wait_for(&core, || {
        core.value("buffer-file-name", vec![]).unwrap()
            == ELispExp::string(path.display().to_string())
    });
    assert_eq!(
        expression(&core, "(buffer-string)"),
        ELispExp::string("file text".into())
    );
    core.text("x");
    core.command("save-buffer");
    wait_for(&core, || {
        core.value("buffer-modified-p", vec![]).unwrap().is_nil()
    });
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "xfile text");
    std::fs::remove_file(path).unwrap();
}

#[test]
fn window_close_uses_core_save_confirmation() {
    let core = editor();
    let path = std::env::temp_dir().join(format!("rsedit-gui-{}-unsaved.txt", std::process::id()));
    core.open(&path).unwrap();
    wait_for(&core, || {
        core.value("buffer-file-name", vec![]).unwrap()
            == ELispExp::string(path.display().to_string())
    });
    core.text("unsaved");
    core.request_quit();
    assert!(core.state.is_running());
    assert!(core.prompt_open() || !frame(&core).prompt.is_empty());
}

#[test]
fn closing_the_window_at_a_question_of_the_quit_asks_it_again_and_types_nothing() {
    let core = editor();
    let path =
        std::env::temp_dir().join(format!("rsedit-gui-{}-question.txt", std::process::id()));
    core.open(&path).unwrap();
    wait_for(&core, || {
        core.value("buffer-file-name", vec![]).unwrap()
            == ELispExp::string(path.display().to_string())
    });
    core.text("unsaved");
    core.request_quit();
    let asked = frame(&core).prompt;
    assert!(asked.contains("Save"), "the quit asks: {asked:?}");

    // A shortcut of the platform is no answer: the q of `quit` once was.
    core.command("quit");
    assert_eq!(frame(&core).prompt, asked);

    // Closed again: the question is taken down and asked afresh, and nothing
    // of `quit' is typed into a prompt after it.
    core.request_quit();
    assert!(core.state.is_running());
    assert_eq!(frame(&core).prompt, asked);
    assert!(!core.prompt_open(), "a prompt opened: {:?}", frame(&core).prompt);
    assert_eq!(
        expression(&core, "(buffer-string)"),
        ELispExp::string("unsaved".into())
    );
    assert!(!path.exists(), "nothing was saved");
}

/// Returns a window on a fresh editor, without a native window.
fn app() -> EditorApp<Local<'static, GapBuffer>> {
    EditorApp {
        core: editor(),
        font_size: 16.,
        font: WindowFont::default(),
        font_given: false,
        fallbacks: Vec::new(),
        size: (100, 32),
        preedit: String::new(),
        anchors: Default::default(),
        dragging: false,
        wheel: 0.,
        pending: false,
        last_input_frame: None,
        bar_labels: Vec::new(),
        bar_menu: None,
        bar_rects: Vec::new(),
        popup: None,
        popups: 0,
        right_press: None,
        tab_bar: None,
        tab_wheel: 0.,
    }
}

/// Passes EVENTS, with MODIFIERS held, to the window as one frame of egui.
/// KEY pressed with MODIFIERS held, as egui tells of it.
fn press(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

fn input(
    app: &mut EditorApp<Local<'static, GapBuffer>>,
    mut events: Vec<egui::Event>,
    modifiers: egui::Modifiers,
) {
    events.insert(0, egui::Event::ModifiersChanged(modifiers));
    let ctx = egui::Context::default();
    let area = Rect::from_min_size(Pos2::ZERO, Vec2::new(800., 640.));
    let grid = Grid::new(area, Vec2::new(8., 20.));
    let _ = pass(
        &ctx,
        egui::RawInput {
            events,
            screen_rect: Some(area),
            ..Default::default()
        },
        |ctx| app.input(ctx, area, grid),
    );
}

#[test]
fn meta_angle_bracket_text_without_a_logical_key_reaches_the_core() {
    let mut app = app();
    app.core.text("one\ntwo\n");
    app.core
        .value("goto-char", vec![ELispExp::number(0.)])
        .unwrap();
    let meta = egui::Modifiers {
        alt: true,
        shift: true,
        ..Default::default()
    };
    input(&mut app, vec![egui::Event::Text(">".into())], meta);
    assert_eq!(
        app.core.value("point", vec![]).unwrap(),
        ELispExp::number(8.)
    );
    assert_eq!(
        app.core.value("buffer-string", vec![]).unwrap(),
        ELispExp::string("one\ntwo\n".into())
    );
}

#[test]
fn paired_meta_symbol_prefers_actual_text_and_dispatches_only_once() {
    let mut app = app();
    app.core.text("abc");
    app.core
        .value("goto-char", vec![ELispExp::number(0.)])
        .unwrap();
    app.core
        .value(
            "define-key",
            vec![
                ELispExp::nil(),
                ELispExp::string("M->".into()),
                Local::<GapBuffer>::quote("forward-char"),
            ],
        )
        .unwrap();
    let meta = egui::Modifiers {
        alt: true,
        shift: true,
        ..Default::default()
    };
    input(
        &mut app,
        vec![
            egui::Event::Key {
                key: egui::Key::Backslash,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: meta,
            },
            egui::Event::Text(">".into()),
        ],
        meta,
    );
    assert_eq!(
        app.core.value("point", vec![]).unwrap(),
        ELispExp::number(1.)
    );
    assert_eq!(
        app.core.value("buffer-string", vec![]).unwrap(),
        ELispExp::string("abc".into())
    );
}

#[test]

fn a_text_key_event_is_not_inserted_twice() {
    let mut app = app();
    input(
        &mut app,
        vec![
            egui::Event::Key {
                key: egui::Key::A,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::default(),
            },
            egui::Event::Text("a".into()),
            egui::Event::Text("è".into()),
        ],
        egui::Modifiers::default(),
    );
    assert_eq!(
        app.core.value("buffer-string", vec![]).unwrap(),
        ELispExp::string("aè".into())
    );
}

#[test]
#[cfg(not(target_os = "macos"))]
fn ctrl_x_opens_a_file_prompt_and_preserves_its_first_letter() {
    let mut app = app();
    let control = egui::Modifiers {
        ctrl: true,
        command: true,
        ..Default::default()
    };
    // C-x C-f and then f, in one frame, as egui-winit sends them: every press
    // as a Key, with a Text after it only when Ctrl is not held.
    input(
        &mut app,
        vec![
            press(egui::Key::X, control),
            egui::Event::Key {
                key: egui::Key::F,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: control,
            },
            egui::Event::Key {
                key: egui::Key::F,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::default(),
            },
            egui::Event::Text("f".into()),
        ],
        control,
    );
    assert!(app.core.prompt_open());
    // After the directory the prompt begins with.
    let ELispExp::String(typed) = app.core.value("buffer-string", vec![]).unwrap() else {
        panic!("the prompt holds no text");
    };
    assert!(
        typed.ends_with(&format!("{}f", std::path::MAIN_SEPARATOR)),
        "{typed:?}"
    );
}

#[test]
fn ctrl_v_selects_a_vim_block_instead_of_pasting() {
    let mut app = app();
    app.core
        .value("global-vim-mode", vec![ELispExp::t()])
        .unwrap();
    app.core.text("iabc");
    app.core.key(KeyCode::Esc, KeyModifiers::default());
    let control = egui::Modifiers {
        ctrl: true,
        command: true,
        ..Default::default()
    };
    input(&mut app, vec![press(egui::Key::V, control)], control);
    assert_eq!(app.core.vim_state(), "visual-block");
    assert_eq!(
        app.core.value("buffer-string", vec![]).unwrap(),
        ELispExp::string("abc".into())
    );
}

/// The clipboard's keys copy, cut, and ask egui for the text to paste, which
/// comes as an event; the same letters without Shift, or with Alt, do not.
#[test]
#[cfg(not(target_os = "macos"))]
fn ctrl_shift_c_x_and_v_copy_cut_and_paste() {
    use egui::{Key, Modifiers};
    let held = |shift, alt| Modifiers {
        ctrl: true,
        command: true,
        shift,
        alt,
        ..Default::default()
    };
    // What KEY asks of the window, with the region around "one".
    let asked = |app: &mut EditorApp<Local<'static, GapBuffer>>, key, modifiers| {
        // A command of another kind, so that two kills are not one.
        app.core.command("beginning-of-buffer");
        expression(&app.core, "(set-mark 3)");
        let area = Rect::from_min_size(Pos2::ZERO, Vec2::new(800., 640.));
        let grid = Grid::new(area, Vec2::new(8., 20.));
        let ctx = egui::Context::default();
        let _ = pass(&ctx, egui::RawInput::default(), |_| {});
        let given = egui::RawInput {
            events: vec![press(key, modifiers)],
            screen_rect: Some(area),
            ..Default::default()
        };
        let output = pass(&ctx, given, |ctx| app.input(ctx, area, grid));
        let commands = output.viewport_output.into_values();
        commands
            .flat_map(|viewport| viewport.commands)
            .collect::<Vec<_>>()
    };
    let text =
        |app: &EditorApp<Local<'static, GapBuffer>>| match expression(&app.core, "(buffer-string)")
        {
            ELispExp::String(text) => text.to_string(),
            other => panic!("{other:?}"),
        };
    let paste = egui::ViewportCommand::RequestPaste;
    let nothing: Vec<egui::ViewportCommand> = Vec::new();
    let mut app = app();
    expression(&app.core, "(setq clipboard-sync t)");
    app.core.text("one two");

    assert_eq!(asked(&mut app, Key::C, held(true, false)), nothing);
    assert_eq!(frame(&app.core).clipboard.as_deref(), Some("one"));
    assert_eq!(text(&app), "one two");
    assert_eq!(asked(&mut app, Key::X, held(true, false)), nothing);
    assert_eq!(frame(&app.core).clipboard.as_deref(), Some("one"));
    assert_eq!(text(&app), " two");

    for (shift, alt) in [(false, false), (false, true), (true, true)] {
        assert_eq!(asked(&mut app, Key::V, held(shift, alt)), nothing);
    }
    assert_eq!(asked(&mut app, Key::V, held(true, false)), [paste]);
    assert_eq!(text(&app), " two");
    expression(&app.core, "(goto-char 0)");
    // Whatever is held by the time it comes.
    let pasted = || vec![egui::Event::Paste("three".into())];
    input(&mut app, pasted(), held(false, false));
    assert_eq!(text(&app), "three two");
}

#[test]
fn ime_preedit_is_temporary_and_commit_is_inserted_once() {
    let mut app = app();
    input(
        &mut app,
        vec![egui::Event::Ime(egui::ImeEvent::Preedit {
            text: "è".into(),
            active_range_chars: None,
        })],
        egui::Modifiers::default(),
    );
    assert_eq!(
        app.core.value("buffer-string", vec![]).unwrap(),
        ELispExp::string("".into())
    );
    input(
        &mut app,
        vec![egui::Event::Ime(egui::ImeEvent::Commit("è".into()))],
        egui::Modifiers::default(),
    );
    assert_eq!(
        app.core.value("buffer-string", vec![]).unwrap(),
        ELispExp::string("è".into())
    );
    assert!(app.preedit.is_empty());
}

/// Delete, Insert, Home, End, the page keys and the function keys reach the
/// core by their names, as from the terminal, and what they do is the
/// keymaps': the window translates none of them into other keys.
#[test]
fn the_editing_and_function_keys_reach_the_core_by_name() {
    for (from, to) in [
        (egui::Key::Delete, KeyCode::Delete),
        (egui::Key::Insert, KeyCode::Insert),
        (egui::Key::Home, KeyCode::Home),
        (egui::Key::End, KeyCode::End),
        (egui::Key::PageUp, KeyCode::PageUp),
        (egui::Key::PageDown, KeyCode::PageDown),
        (egui::Key::F1, KeyCode::F(1)),
        (egui::Key::F12, KeyCode::F(12)),
    ] {
        assert_eq!(special_key(from), Some(to), "{from:?}");
    }
}

#[test]
fn a_right_click_in_the_grid_asks_the_editor_for_its_context_menu() {
    let mut app = app();
    expression(
        &app.core,
        r#"(progn (setq mouse-mode t) (context-menu-add nil "Here" 'undo))"#,
    );
    let _ = frame(&app.core);
    let button = |pressed| egui::Event::PointerButton {
        pos: Pos2::new(20., 30.),
        button: egui::PointerButton::Secondary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    input(&mut app, vec![button(true)], egui::Modifiers::NONE);
    assert!(frame(&app.core).menu.is_none(), "nothing yet, on the press");
    input(&mut app, vec![button(false)], egui::Modifiers::NONE);
    let request = frame(&app.core).menu.expect("a menu to open");
    assert_eq!(request.kind, rsedit_core::MenuKind::Context);
    assert_eq!(request.at, Some((2, 1)), "the cell under the pointer");
}

#[test]
fn a_click_on_a_button_of_a_question_answers_it() {
    let mut app = app();
    expression(
        &app.core,
        r#"(progn (setq mouse-mode t)
                  (setq answered nil)
                  (y-or-n "Well?" (lambda () (setq answered 'yes))))"#,
    );
    let shown = frame(&app.core);
    let view = shown.views.last().expect("the question's window");
    let row = view.lines.len() - 1;
    let column = view.lines[row].find("Yes").expect("the button Yes");
    let (x, y) = (view.rect.x as usize + column, view.rect.y as usize + row);
    // A file dropped on the window, or a menu, waits for the answer.
    assert!(app.core.prompt_open());
    assert!(app.core.open(std::path::Path::new("/tmp/dropped")).is_err());
    // The middle of a cell of the grid the tests' events are read on.
    let button = |pressed| egui::Event::PointerButton {
        pos: Pos2::new(x as f32 * 8. + 4., y as f32 * 20. + 10.),
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    input(
        &mut app,
        vec![button(true), button(false)],
        egui::Modifiers::NONE,
    );
    assert_eq!(
        expression(&app.core, "answered"),
        ELispExp::symbol("yes".into())
    );
    assert!(!app.core.prompt_open());
}

#[test]
fn a_menu_of_the_bar_the_keys_open_shows_under_its_label() {
    let mut app = app();
    expression(
        &app.core,
        r#"(progn (menu-bar-add '("File" "Open") 'find-file)
                  (menu-bar-add '("Help" "Entry") 'describe-key))"#,
    );
    // File, the rule before Help, which ends the bar, and Help.
    let label = Rect::from_min_size(Pos2::new(40., 0.), Vec2::new(30., 18.));
    app.bar_rects = vec![Rect::NOTHING, Rect::NOTHING, label];
    let request = rsedit_core::MenuRequest {
        kind: rsedit_core::MenuKind::Bar { open: 2 },
        menu: app.core.state.menu_bar(&app.core.env),
        at: None,
    };
    let area = Rect::from_min_size(Pos2::new(0., 20.), Vec2::new(800., 640.));
    app.open_requested(request, Grid::new(area, Vec2::new(8., 20.)), area, None);
    let popup = app.popup.as_ref().expect("a popup");
    assert_eq!(popup.beside, label);
    assert_eq!(popup.menu.labels(), ["Entry"], "Help's own entries");
}

#[test]
fn while_a_menu_is_open_nothing_typed_or_clicked_reaches_the_buffer() {
    let mut app = app();
    expression(&app.core, r#"(context-menu-add nil "Here" 'undo)"#);
    let area = Rect::from_min_size(Pos2::ZERO, Vec2::new(800., 640.));
    let request = rsedit_core::MenuRequest {
        kind: rsedit_core::MenuKind::Context,
        menu: app.core.state.context_menu(&app.core.env),
        at: Some((3, 3)),
    };
    app.open_requested(request, Grid::new(area, Vec2::new(8., 20.)), area, None);
    let before = expression(&app.core, "(buffer-string)");
    input(
        &mut app,
        vec![
            egui::Event::Text("x".into()),
            egui::Event::PointerButton {
                pos: Pos2::new(200., 200.),
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ],
        egui::Modifiers::NONE,
    );
    assert_eq!(expression(&app.core, "(buffer-string)"), before);
    assert_eq!(expression(&app.core, "(point)"), ELispExp::number(0.));
}

#[test]
fn a_popup_shows_its_entries_and_chooses_nothing_unclicked() {
    let mut app = app();
    expression(
        &app.core,
        r#"(context-menu-add nil '("More" "Inside") 'undo)"#,
    );
    let area = Rect::from_min_size(Pos2::ZERO, Vec2::new(800., 640.));
    let request = rsedit_core::MenuRequest {
        kind: rsedit_core::MenuKind::Context,
        menu: app.core.state.context_menu(&app.core.env),
        at: Some((3, 3)),
    };
    app.open_requested(request, Grid::new(area, Vec2::new(8., 20.)), area, None);
    let ctx = egui::Context::default();
    let mut chosen = None;
    let _ = pass(
        &ctx,
        egui::RawInput {
            screen_rect: Some(area),
            ..Default::default()
        },
        |ctx| chosen = app.popup.as_mut().expect("open").show(ctx),
    );
    assert_eq!(chosen, None);
    assert!(app.popup.as_ref().is_some_and(|popup| popup.open));
}

/// Runs one frame of egui with EVENTS, the menu bar of APP drawn at the top.
fn bar_frame(
    app: &mut EditorApp<Local<'static, GapBuffer>>,
    ctx: &egui::Context,
    events: Vec<egui::Event>,
) -> Option<rsedit_core::MenuItemId> {
    let mut chosen = None;
    let _ = pass(
        &ctx,
        egui::RawInput {
            events,
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800., 640.))),
            ..Default::default()
        },
        |ctx| {
            ctx.root_ui(|ui| {
                egui::Panel::top("bar").show(ui, |ui| chosen = app.menu_bar(ui, true).0);
            });
        },
    );
    chosen
}

#[test]
fn a_click_on_a_label_of_the_bar_opens_its_menu_resolved_then() {
    let mut app = app();
    expression(
        &app.core,
        r#"(progn (menu-bar-add '("File" "Open") 'find-file)
                  (menu-bar-add '("Help" "Keys") 'describe-key))"#,
    );
    app.bar_labels = vec!["File".into(), "--".into(), "Help".into()];
    let ctx = egui::Context::default();
    bar_frame(&mut app, &ctx, Vec::new());
    assert_eq!(app.bar_rects.len(), 3, "each label drawn, the rule's too");
    let [file, rule, help] = [0, 1, 2].map(|at| app.bar_rects[at]);
    assert!(
        file.max.x <= rule.center().x && rule.center().x <= help.min.x,
        "the rule between File and Help: {file:?} {rule:?} {help:?}"
    );
    assert!(app.bar_menu.is_none(), "nothing resolved while closed");

    let at = app.bar_rects[0].center();
    let press = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    bar_frame(
        &mut app,
        &ctx,
        vec![egui::Event::PointerMoved(at), press(true)],
    );
    bar_frame(&mut app, &ctx, vec![press(false)]);
    bar_frame(&mut app, &ctx, Vec::new());
    let bar = app.bar_menu.as_ref().expect("resolved as the menu opened");
    assert_eq!(bar.labels(), ["File", "Help"]);
}

/// A press of KEY, with no modifier.
fn key(key: egui::Key) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }
}

/// The ids of the actions of MENU, in order.
fn action_ids(menu: &rsedit_core::Menu) -> Vec<rsedit_core::MenuItemId> {
    menu.items
        .iter()
        .filter_map(|item| match item {
            rsedit_core::MenuItem::Action { id, .. } => Some(*id),
            _ => None,
        })
        .collect()
}

#[test]
fn the_arrows_move_between_the_entries_of_a_popup_and_enter_chooses() {
    let mut app = app();
    expression(
        &app.core,
        r#"(progn (context-menu-add nil "One" 'undo)
                  (context-menu-add nil "Two" 'undo))"#,
    );
    let area = Rect::from_min_size(Pos2::ZERO, Vec2::new(800., 640.));
    let request = rsedit_core::MenuRequest {
        kind: rsedit_core::MenuKind::Context,
        menu: app.core.state.context_menu(&app.core.env),
        at: Some((3, 3)),
    };
    app.open_requested(request, Grid::new(area, Vec2::new(8., 20.)), area, None);
    let ids = action_ids(&app.popup.as_ref().expect("open").menu);
    assert_eq!(ids.len(), 2);
    let ctx = egui::Context::default();
    let mut frame = |events| {
        let mut chosen = None;
        let _ = pass(
        &ctx,
            egui::RawInput {
                events,
                screen_rect: Some(area),
                ..Default::default()
            },
            |ctx| chosen = app.popup.as_mut().expect("open").show(ctx),
        );
        chosen
    };
    assert_eq!(frame(Vec::new()), None);
    let down = || vec![key(egui::Key::ArrowDown)];
    assert_eq!(frame(down()), None, "on the first");
    assert_eq!(frame(down()), None, "on the second");
    assert_eq!(frame(vec![key(egui::Key::Enter)]), Some(ids[1]));
}

#[test]
fn the_arrows_move_between_the_entries_of_a_menu_of_the_bar() {
    let mut app = app();
    expression(
        &app.core,
        r#"(progn (menu-bar-add '("File" "Open") 'find-file)
                  (menu-bar-add '("File" "Save") 'save-buffer))"#,
    );
    app.bar_labels = vec!["File".into()];
    let ctx = egui::Context::default();
    bar_frame(&mut app, &ctx, Vec::new());
    let at = app.bar_rects[0].center();
    let press = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    bar_frame(
        &mut app,
        &ctx,
        vec![egui::Event::PointerMoved(at), press(true)],
    );
    bar_frame(&mut app, &ctx, vec![press(false)]);
    bar_frame(&mut app, &ctx, Vec::new());
    let ids = match &app.bar_menu.as_ref().expect("open").items[0] {
        rsedit_core::MenuItem::Submenu { menu, .. } => action_ids(menu),
        _ => panic!("File holds a menu"),
    };
    assert_eq!(ids.len(), 2);
    let down = || vec![key(egui::Key::ArrowDown)];
    assert_eq!(bar_frame(&mut app, &ctx, down()), None, "on Open");
    assert_eq!(bar_frame(&mut app, &ctx, down()), None, "on Save");
    assert_eq!(
        bar_frame(&mut app, &ctx, vec![key(egui::Key::Enter)]),
        Some(ids[1])
    );
}

#[test]
fn while_a_menu_of_the_bar_is_open_its_keys_do_not_reach_the_buffer() {
    let mut app = app();
    expression(&app.core, r#"(insert "abc")"#);
    let (text, point) = (
        expression(&app.core, "(buffer-string)"),
        expression(&app.core, "(point)"),
    );
    app.bar_menu = Some(app.core.state.menu_bar(&app.core.env));
    input(
        &mut app,
        vec![
            key(egui::Key::ArrowLeft),
            key(egui::Key::Enter),
            egui::Event::Text("x".into()),
        ],
        egui::Modifiers::NONE,
    );
    assert_eq!(expression(&app.core, "(buffer-string)"), text);
    assert_eq!(expression(&app.core, "(point)"), point);
}

#[test]
fn the_menu_beside_one_of_the_bar_passes_over_rules_and_goes_round_at_the_ends() {
    // File, a rule, Edit, a rule, Help.
    let rule = |at| at == 1 || at == 3;
    assert_eq!(beside_in_bar(5, 0, 1, rule), 2);
    assert_eq!(beside_in_bar(5, 2, 1, rule), 4);
    assert_eq!(beside_in_bar(5, 4, 1, rule), 0, "past the last, the first");
    assert_eq!(
        beside_in_bar(5, 0, -1, rule),
        4,
        "before the first, the last"
    );
    assert_eq!(beside_in_bar(1, 0, 1, |_| false), 0, "a menu alone stays");
}

#[test]
fn the_side_arrows_close_the_menu_of_the_bar_open_and_open_the_one_beside() {
    let mut app = app();
    expression(
        &app.core,
        r#"(progn (menu-bar-add '("File" "Open") 'find-file)
                  (menu-bar-add '("Help" "Keys") 'save-buffer))"#,
    );
    app.bar_labels = vec!["File".into(), "--".into(), "Help".into()];
    let ctx = egui::Context::default();
    bar_frame(&mut app, &ctx, Vec::new());
    let first_of = |app: &EditorApp<Local<'static, GapBuffer>>, at: usize| match &app
        .bar_menu
        .as_ref()
        .expect("open")
        .items[at]
    {
        rsedit_core::MenuItem::Submenu { menu, .. } => action_ids(menu)[0],
        _ => panic!("a menu"),
    };
    for (label, arrow, beside, why) in [
        (0, egui::Key::ArrowRight, 2, "Help, past the rule"),
        (2, egui::Key::ArrowRight, 0, "past the last, the first"),
        (0, egui::Key::ArrowLeft, 2, "before the first, the last"),
    ] {
        let at = app.bar_rects[label].center();
        let press = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        bar_frame(
            &mut app,
            &ctx,
            vec![egui::Event::PointerMoved(at), press(true)],
        );
        bar_frame(&mut app, &ctx, vec![press(false)]);
        bar_frame(&mut app, &ctx, Vec::new());
        bar_frame(&mut app, &ctx, vec![key(arrow)]);
        // The pointer, still on the label, is moved a little.
        let near = egui::Event::PointerMoved(at + Vec2::new(1., 0.));
        bar_frame(&mut app, &ctx, vec![near]);
        bar_frame(&mut app, &ctx, Vec::new());
        bar_frame(&mut app, &ctx, vec![key(egui::Key::ArrowDown)]);
        let expected = first_of(&app, beside);
        assert_eq!(
            bar_frame(&mut app, &ctx, vec![key(egui::Key::Enter)]),
            Some(expected),
            "{why}"
        );
        bar_frame(&mut app, &ctx, Vec::new());
    }
}

#[test]
fn a_menu_the_pointer_moves_to_takes_the_place_of_the_one_open() {
    let mut app = app();
    expression(
        &app.core,
        r#"(progn (menu-bar-add '("File" "Open") 'find-file)
                  (menu-bar-add '("Help" "Keys") 'save-buffer))"#,
    );
    app.bar_labels = vec!["File".into(), "--".into(), "Help".into()];
    let ctx = egui::Context::default();
    bar_frame(&mut app, &ctx, Vec::new());
    let (file, help) = (app.bar_rects[0].center(), app.bar_rects[2].center());
    let moved = |at| vec![egui::Event::PointerMoved(at)];
    // With none open, no more than a label pointed at.
    bar_frame(&mut app, &ctx, moved(help));
    bar_frame(&mut app, &ctx, moved(file));
    assert!(app.bar_menu.is_none());
    for pressed in [true, false] {
        let button = egui::Event::PointerButton {
            pos: file,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        bar_frame(&mut app, &ctx, vec![button]);
    }
    bar_frame(&mut app, &ctx, Vec::new());
    bar_frame(&mut app, &ctx, moved(help));
    bar_frame(&mut app, &ctx, Vec::new());
    bar_frame(&mut app, &ctx, vec![key(egui::Key::ArrowDown)]);
    let menu = match &app.bar_menu.as_ref().expect("open").items[2] {
        rsedit_core::MenuItem::Submenu { menu, .. } => action_ids(menu)[0],
        _ => panic!("a menu"),
    };
    assert_eq!(
        bar_frame(&mut app, &ctx, vec![key(egui::Key::Enter)]),
        Some(menu)
    );
}

#[test]
fn the_side_arrows_turn_a_menu_of_the_bar_the_keys_open_into_the_one_beside() {
    let mut app = app();
    expression(
        &app.core,
        r#"(progn (menu-bar-add '("File" "Open") 'find-file)
                  (menu-bar-add '("Help" "Entry") 'describe-key))"#,
    );
    // File, the rule before Help, and Help.
    let file = Rect::from_min_size(Pos2::new(0., 0.), Vec2::new(30., 18.));
    let help = Rect::from_min_size(Pos2::new(40., 0.), Vec2::new(30., 18.));
    app.bar_rects = vec![file, Rect::NOTHING, help];
    let request = rsedit_core::MenuRequest {
        kind: rsedit_core::MenuKind::Bar { open: 0 },
        menu: app.core.state.menu_bar(&app.core.env),
        at: None,
    };
    let area = Rect::from_min_size(Pos2::new(0., 20.), Vec2::new(800., 640.));
    app.open_requested(request, Grid::new(area, Vec2::new(8., 20.)), area, None);
    let ctx = egui::Context::default();
    menu_frame(&mut app, &ctx, Vec::new());
    for (arrow, labels, beside, why) in [
        (
            egui::Key::ArrowRight,
            ["Entry"],
            help,
            "Help, past the rule",
        ),
        (
            egui::Key::ArrowRight,
            ["Open"],
            file,
            "past the last, the first",
        ),
        (
            egui::Key::ArrowLeft,
            ["Entry"],
            help,
            "before the first, the last",
        ),
    ] {
        menu_frame(&mut app, &ctx, vec![key(arrow)]);
        let popup = app.popup.as_ref().expect("still open");
        assert_eq!(popup.menu.labels(), labels, "{why}");
        assert_eq!(popup.beside, beside, "{why}");
    }
}

/// Runs one frame of APP in CTX with EVENTS, as `update` does for the menus:
/// the input, the frame's menus taken, the popup shown.
fn menu_frame(
    app: &mut EditorApp<Local<'static, GapBuffer>>,
    ctx: &egui::Context,
    events: Vec<egui::Event>,
) {
    let area = Rect::from_min_size(Pos2::ZERO, Vec2::new(800., 640.));
    let grid = Grid::new(area, Vec2::new(8., 20.));
    let _ = pass(
        &ctx,
        egui::RawInput {
            events,
            screen_rect: Some(area),
            ..Default::default()
        },
        |ctx| {
            app.input(ctx, area, grid);
            let snapshot = app
                .core
                .state
                .snapshot(&app.core.env, grid.columns, grid.rows);
            app.take_menus(&snapshot, grid, area);
            app.show_popup(ctx);
        },
    );
}

#[test]
fn a_context_menu_stays_open_once_the_right_button_is_released() {
    let mut app = app();
    expression(
        &app.core,
        r#"(progn (setq mouse-mode t) (context-menu-add nil "Here" 'undo))"#,
    );
    let ctx = egui::Context::default();
    let at = Pos2::new(20., 30.);
    let button = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Secondary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    menu_frame(
        &mut app,
        &ctx,
        vec![egui::Event::PointerMoved(at), button(true)],
    );
    menu_frame(&mut app, &ctx, vec![button(false)]);
    menu_frame(&mut app, &ctx, Vec::new());
    assert!(
        app.popup.as_ref().is_some_and(|popup| popup.open),
        "the release of the click that opened it must not close it"
    );
    // A click elsewhere closes it, and reaches nothing under it.
    let elsewhere = Pos2::new(600., 500.);
    let primary = |pressed| egui::Event::PointerButton {
        pos: elsewhere,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    menu_frame(
        &mut app,
        &ctx,
        vec![egui::Event::PointerMoved(elsewhere), primary(true)],
    );
    menu_frame(&mut app, &ctx, vec![primary(false)]);
    assert!(app.popup.is_none(), "closed by the click elsewhere");
    assert_eq!(expression(&app.core, "(point)"), ELispExp::number(0.));
}

#[test]
fn ctrl_and_the_wheel_scale_the_text_of_the_buffer_under_the_pointer() {
    let mut app = app();
    expression(&app.core, "(setq mouse-mode t)");
    // Composed once, so that the editor knows which window is where.
    let _ = frame(&app.core);
    let before = app.font_size;
    let wheel = |y, ctrl| egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line,
        delta: Vec2::new(0., y),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
        modifiers: egui::Modifiers {
            ctrl,
            ..egui::Modifiers::NONE
        },
    };
    let ctx = egui::Context::default();
    let area = Rect::from_min_size(Pos2::ZERO, Vec2::new(800., 640.));
    let grid = Grid::new(area, Vec2::new(8., 20.));
    let _ = pass(
        &ctx,
        egui::RawInput {
            events: vec![
                egui::Event::PointerMoved(Pos2::new(50., 50.)),
                wheel(2., true),
            ],
            screen_rect: Some(area),
            ..Default::default()
        },
        |ctx| app.input(ctx, area, grid),
    );
    assert_eq!(app.font_size, before, "the window's font is the buttons'");
    assert_eq!(
        expression(&app.core, "(buffer-text-scale)"),
        ELispExp::number(2.),
        "two notches up, two steps larger"
    );
    app.zoom(-100.);
    assert_eq!(app.font_size, 8., "never too small to read");
}

#[test]
fn the_window_follows_the_font_the_settings_ask_for() {
    let mut app = app();
    let ctx = egui::Context::default();
    expression(&app.core, "(setq gui-font-size 20)");
    expression(&app.core, "(setq gui-line-spacing 7)");
    app.follow_font(&ctx);
    assert_eq!((app.font_size, app.font.line_spacing), (20., 7.));

    // The buttons change the size from there, and it stays changed until the
    // setting changes again.
    app.zoom(1.);
    let zoomed = app.font_size;
    assert!(zoomed > 20.);
    expression(&app.core, "(setq gui-line-spacing 3)");
    app.follow_font(&ctx);
    assert_eq!(app.font_size, zoomed);

    // A family there is not is said, once, and the font stays.
    expression(&app.core, "(setq gui-font-family \"No Such Font\")");
    app.follow_font(&ctx);
    assert!(
        frame(&app.core).echo_area.join("").contains("No Such Font"),
        "{:?}",
        frame(&app.core).echo_area
    );
    expression(&app.core, "(message \"\")");
    app.follow_font(&ctx);
    assert!(!frame(&app.core).echo_area.join("").contains("No Such Font"));
}

#[test]
fn ctrl_and_plus_scale_the_buffer_and_do_not_zoom_the_window() {
    let mut app = app();
    app.core
        .value("require", vec![Local::<GapBuffer>::quote("text-scale")])
        .unwrap();
    let control = egui::Modifiers {
        ctrl: true,
        command: true,
        ..Default::default()
    };
    // C-x C-+ in one frame, as egui-winit sends it.
    let events = vec![
        egui::Event::ModifiersChanged(control),
        press(egui::Key::X, control),
        egui::Event::Key {
            key: egui::Key::Plus,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: control,
        },
    ];
    let area = Rect::from_min_size(Pos2::ZERO, Vec2::new(800., 640.));
    let grid = Grid::new(area, Vec2::new(8., 20.));
    let frame = |app: &mut EditorApp<Local<'static, GapBuffer>>, ctx: &egui::Context| {
        let _ = pass(
        &ctx,
            egui::RawInput {
                events: events.clone(),
                screen_rect: Some(area),
                ..Default::default()
            },
            |ctx| app.input(ctx, area, grid),
        );
        // A zoom egui takes is seen from the next frame on.
        let _ = pass(&ctx, egui::RawInput::default(), |_| {});
    };
    // Left to itself, egui takes Ctrl-+ to zoom everything.
    let ctx = egui::Context::default();
    frame(&mut app, &ctx);
    assert!(ctx.zoom_factor() > 1.0);
    app.core
        .value("set-buffer-text-scale", vec![ELispExp::number(0.)])
        .unwrap();
    app.core.command("keyboard-quit");

    let ctx = egui::Context::default();
    set_up_context(&ctx);
    frame(&mut app, &ctx);
    assert_eq!(ctx.zoom_factor(), 1.0, "the window is the size it was");
    assert_eq!(
        app.core.value("buffer-text-scale", vec![]).unwrap(),
        ELispExp::number(1.)
    );
}

#[test]
fn the_window_says_it_draws_scaled_text() {
    let front = WindowFront {
        ctx: egui::Context::default(),
    };
    assert!(front.capabilities().scaled_text);
}

#[test]
fn a_frame_that_asks_changes_the_window_or_gives_it_back_its_size() {
    // What the window is told by COMMAND, when it is as ON says already.
    let told = |command: &str, on: bool| {
        let app = app();
        let ctx = egui::Context::default();
        set_up_context(&ctx);
        app.core.declare(WindowFront { ctx: ctx.clone() }.capabilities());
        app.core.run_named_command(command);
        // The frame before, in which egui tells a new window its own colours.
        let _ = pass(&ctx, egui::RawInput::default(), |_| {});
        let mut input = egui::RawInput::default();
        let window = input.viewports.entry(egui::ViewportId::ROOT).or_default();
        window.maximized = Some(on);
        window.fullscreen = Some(on);
        let output = pass(&ctx, input, |ctx| {
            let snapshot = frame(&app.core);
            WindowFront { ctx: ctx.clone() }.carry_out(&snapshot);
        });
        output.viewport_output[&egui::ViewportId::ROOT]
            .commands
            .clone()
    };
    for on in [false, true] {
        assert_eq!(
            told("toggle-frame-maximized", on),
            [egui::ViewportCommand::Maximized(!on)]
        );
        assert_eq!(
            told("toggle-frame-fullscreen", on),
            [egui::ViewportCommand::Fullscreen(!on)]
        );
    }
}

#[test]
fn a_scaled_window_draws_its_cursor_in_a_cell_of_its_own_size() {
    let view = rsedit_core::RenderableWindowView {
        rect: rsedit_core::Rect {
            x: 2,
            y: 1,
            width: 20,
            height: 10,
        },
        buffer_name: "*scratch*".into(),
        is_focused: true,
        cursor_rel_pos: Some((3, 2)),
        lines: vec!["text".into(); 5],
        scale: 2.,
        ..Default::default()
    };
    assert_eq!(view.text_size(), (10, 5));
    let ctx = egui::Context::default();
    let area = Rect::from_min_size(Pos2::ZERO, Vec2::new(800., 640.));
    let grid = Grid::new(area, Vec2::new(8., 20.));
    let mut caret = None;
    let _ = pass(
        &ctx,
        egui::RawInput {
            screen_rect: Some(area),
            ..Default::default()
        },
        |ctx| {
            let painter = ctx.layer_painter(egui::LayerId::background());
            let frame = FrameSnapshot::default();
            caret = paint_view(
                &painter,
                grid,
                &view,
                &frame,
                &TextFont::of(ctx, 16.),
                true,
                "",
            );
        },
    );
    // From the corner of the text, (16, 20), three cells and two rows of
    // 16 by 40.
    assert_eq!(
        caret,
        Some(Rect::from_min_size(
            Pos2::new(64., 100.),
            Vec2::new(16., 40.)
        ))
    );
}

/// Shows BAR in a frame of CTX with EVENTS, under the menu bar's place as
/// the window shows it, and returns what it asked and where its tabs were
/// drawn, the + last.
fn tab_frame(
    ctx: &egui::Context,
    bar: &TabBar,
    wheel: &mut f32,
    events: Vec<egui::Event>,
) -> (Option<TabBarAction>, Vec<Rect>) {
    let mut shown = (None, Vec::new());
    let _ = pass(
        &ctx,
        egui::RawInput {
            events,
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800., 640.))),
            ..Default::default()
        },
        |ctx| {
            ctx.root_ui(|ui| {
                shown = show_tab_bar(ui, bar, &Theme::default(), wheel);
                egui::CentralPanel::default().show(ui, |_| {});
            });
        },
    );
    shown
}

/// Clicks BAR at AT with BUTTON, pressed in one frame of CTX and released in
/// the next, and returns what it asked.
fn tab_click(
    ctx: &egui::Context,
    bar: &TabBar,
    at: Pos2,
    button: egui::PointerButton,
) -> Option<TabBarAction> {
    let mut wheel = 0.;
    let press = |pressed| egui::Event::PointerButton {
        pos: at,
        button,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let pressed = tab_frame(ctx, bar, &mut wheel, vec![egui::Event::PointerMoved(at), press(true)]);
    let released = tab_frame(ctx, bar, &mut wheel, vec![press(false)]);
    pressed.0.or(released.0)
}

#[test]
fn a_long_unicode_label_keeps_the_tab_close_button_in_reach() {
    let app = app();
    expression(&app.core, r#"(tab-new "b")"#);
    let mut bar = frame(&app.core).tab_bar.unwrap();
    bar.tabs[1].text = "界abc".repeat(150);
    let ctx = egui::Context::default();
    let (_, drawn) = tab_frame(&ctx, &bar, &mut 0., Vec::new());
    let rect = drawn[1];
    assert!(rect.width() < 300.);
    let at = Pos2::new(rect.right() - PADDING.x - CLOSE / 2., rect.center().y);
    assert_eq!(
        tab_click(&ctx, &bar, at, egui::PointerButton::Primary),
        Some(TabBarAction::Close(TabId(1)))
    );
}

#[test]
fn a_click_on_a_tab_selects_it_its_cross_or_the_middle_button_close_it_and_plus_makes_one() {
    let app = app();
    expression(&app.core, r#"(progn (tab-new "b") (tab-new "c"))"#);
    let bar = frame(&app.core).tab_bar.expect("three tabs, and a bar");
    let ctx = egui::Context::default();
    let (asked, drawn) = tab_frame(&ctx, &bar, &mut 0., Vec::new());
    assert_eq!(asked, None);
    assert_eq!(drawn.len(), 4, "three tabs and the +: {drawn:?}");
    assert!(
        drawn.windows(2).all(|pair| pair[0].max.x <= pair[1].min.x),
        "left to right: {drawn:?}"
    );
    let on_label = |rect: Rect| Pos2::new(rect.left() + PADDING.x + 1., rect.center().y);
    let on_cross = |rect: Rect| Pos2::new(rect.right() - PADDING.x - CLOSE / 2., rect.center().y);
    let primary = egui::PointerButton::Primary;
    assert_eq!(
        tab_click(&ctx, &bar, on_label(drawn[0]), primary),
        Some(TabBarAction::Select(TabId(0)))
    );
    assert_eq!(
        tab_click(&ctx, &bar, on_cross(drawn[2]), primary),
        Some(TabBarAction::Close(TabId(2)))
    );
    assert_eq!(
        tab_click(&ctx, &bar, on_label(drawn[1]), egui::PointerButton::Middle),
        Some(TabBarAction::Close(TabId(1)))
    );
    assert_eq!(
        tab_click(&ctx, &bar, drawn[3].center(), primary),
        Some(TabBarAction::New)
    );

    // What it asked, the editor does.
    app.core.tab_bar_action(TabBarAction::Select(TabId(0)));
    assert_eq!(expression(&app.core, "(tab-name)"), ELispExp::string("1".into()));
}

#[test]
fn the_wheel_on_the_tab_bar_goes_along_the_tabs() {
    let app = app();
    expression(&app.core, r#"(progn (tab-new "b") (tab-new "c"))"#);
    let bar = frame(&app.core).tab_bar.expect("three tabs, and a bar");
    let ctx = egui::Context::default();
    let mut wheel = 0.;
    let (_, drawn) = tab_frame(&ctx, &bar, &mut wheel, Vec::new());
    let over = drawn[0].center();
    let turn = |y| egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line,
        delta: Vec2::new(0., y),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Wheel,
        modifiers: egui::Modifiers::NONE,
    };
    let moved = egui::Event::PointerMoved(over);
    let (down, _) = tab_frame(&ctx, &bar, &mut wheel, vec![moved.clone(), turn(-1.)]);
    assert_eq!(down, Some(TabBarAction::Select(TabId(0))), "after the last, the first");
    let (up, _) = tab_frame(&ctx, &bar, &mut wheel, vec![moved.clone(), turn(1.)]);
    assert_eq!(up, Some(TabBarAction::Select(TabId(1))));
    let (half, _) = tab_frame(&ctx, &bar, &mut wheel, vec![moved, turn(0.5)]);
    assert_eq!(half, None, "half a line is kept for the next");
}

#[test]
fn gui_dim_and_hidden_text_take_their_colour_from_the_background_and_an_index_from_the_theme() {
    let mut theme = Theme::default();
    theme.set_palette(1, (200, 100, 0));
    let page = Style {
        fg: Some(Color::rgb(200, 200, 200)),
        bg: Some(Color::rgb(0, 0, 0)),
        ..Style::plain()
    };
    let indexed = Style {
        fg: Some(Color::Indexed(1)),
        ..Style::plain()
    };
    assert_eq!(
        colors(indexed, page, &theme),
        (Color32::from_rgb(200, 100, 0), Color32::BLACK)
    );
    let dim = Style { dim: true, ..page };
    assert_eq!(
        colors(dim, page, &theme).0,
        Color32::from_rgb(100, 100, 100)
    );
    let hidden = Style {
        hidden: true,
        ..page
    };
    assert_eq!(colors(hidden, page, &theme).0, Color32::BLACK);
    let hidden_reversed = Style {
        reverse: true,
        ..hidden
    };
    assert_eq!(
        colors(hidden_reversed, page, &theme),
        (
            Color32::from_rgb(200, 200, 200),
            Color32::from_rgb(200, 200, 200)
        )
    );
}

#[test]
fn gui_strike_and_italic_are_in_the_text_and_each_underline_has_its_shape() {
    let theme = Theme::default();
    let ctx = egui::Context::default();
    let _ = pass(&ctx, egui::RawInput::default(), |_| {});
    let font = TextFont::of(&ctx, 16.);
    let struck = Style {
        strike: true,
        italic: true,
        ..Style::plain()
    };
    let format = text_format(&font, struck, Style::plain(), &theme);
    assert!(format.italics);
    assert_eq!(format.strikethrough, Stroke::new(1_f32, format.color));
    let format = text_format(&font, Style::plain(), Style::plain(), &theme);
    assert!(!format.italics);
    assert_eq!(format.strikethrough, Stroke::NONE);

    let from = Pos2::new(10., 20.);
    let shapes = |style| underline(style, from, 40., Color32::RED);
    assert!(matches!(
        shapes(UnderlineStyle::Single).as_slice(),
        [egui::Shape::LineSegment { .. }]
    ));
    assert!(matches!(
        shapes(UnderlineStyle::Double).as_slice(),
        [
            egui::Shape::LineSegment { .. },
            egui::Shape::LineSegment { .. }
        ]
    ));
    assert!(matches!(
        shapes(UnderlineStyle::Curly).as_slice(),
        [egui::Shape::Path(wave)] if wave.points.len() > 2
    ));
    let dotted = shapes(UnderlineStyle::Dotted);
    assert!(
        dotted.len() > 2
            && dotted
                .iter()
                .all(|dot| matches!(dot, egui::Shape::Circle(_))),
        "{dotted:?}"
    );
    let dashed = shapes(UnderlineStyle::Dashed);
    assert!(
        dashed.len() > 2
            && dashed
                .iter()
                .all(|dash| matches!(dash, egui::Shape::LineSegment { .. })),
        "{dashed:?}"
    );
}

#[test]
fn gui_fallback_fonts_follow_the_main_one_in_their_order_before_eguis() {
    let egui_own = egui::FontDefinitions::default().families[&egui::FontFamily::Monospace].clone();
    let font = |byte: u8| egui::FontData::from_owned(vec![byte]);
    let main = MainFont {
        regular: font(0),
        variants: [Some(font(3)), None, None],
    };
    let fonts = font_definitions(Some(main), &[font(1).into(), font(2).into()]);
    let mut wanted = vec![
        "user-mono".to_string(),
        "fallback-0".into(),
        "fallback-1".into(),
    ];
    wanted.extend(egui_own.iter().cloned());
    wanted.push("symbols".into());
    assert_eq!(fonts.families[&egui::FontFamily::Monospace], wanted);
    // The bold face, then all that the regular one is followed by; and no
    // family for a face there is not.
    let bold = &fonts.families[&Variant::Bold.family()];
    assert_eq!(fonts.font_data[&bold[0]].bytes(), [3]);
    assert_eq!(bold[1..], wanted);
    assert!(!fonts.families.contains_key(&Variant::Italic.family()));
    assert!(
        fonts.families[&egui::FontFamily::Proportional]
            .ends_with(&["fallback-0", "fallback-1", "symbols"].map(String::from))
    );

    let fonts = font_definitions(None, &[font(1).into()]);
    let mut wanted = vec![egui_own[0].clone(), "fallback-0".into()];
    wanted.extend(egui_own[1..].iter().cloned());
    wanted.push("symbols".into());
    assert_eq!(fonts.families[&egui::FontFamily::Monospace], wanted);
}

/// With no font of the system, the text and the menus have a glyph for the
/// symbols the editor itself writes, a mark beside what is on and control
/// characters among them, and the cells are as large as without.
#[test]
fn gui_draws_symbols_with_no_font_of_the_system() {
    let context = |fonts| {
        let ctx = egui::Context::default();
        ctx.set_fonts(fonts);
        let _ = pass(&ctx, egui::RawInput::default(), |_| {});
        ctx
    };
    let ctx = context(font_definitions(None, &[]));
    for font in [FontId::monospace(16.), FontId::proportional(16.)] {
        for symbol in "✓␉␍␛␡☷⮐🗹".chars() {
            assert!(
                ctx.fonts_mut(|fonts| fonts.has_glyph(&font, symbol)),
                "{symbol} in {font:?}"
            );
        }
    }
    let cell = |ctx: &egui::Context| {
        let font = FontId::monospace(16.);
        ctx.fonts_mut(|fonts| (fonts.glyph_width(&font, 'M'), fonts.row_height(&font)))
    };
    let without = context(egui::FontDefinitions::default());
    assert_eq!(cell(&ctx), cell(&without));
}

#[test]
fn floating_anchor_keeps_the_mouse_above_the_grid() {
    let mut app = app();
    expression(&app.core, r#"(progn (setq mouse-mode t)
        (make-floating-window "panel" 4 5 10 3 :movable t))"#);
    app.anchors.update(&frame(&app.core).views);
    let at = |x: f32, y: f32| Pos2::new(8. * x + 4., 20. * y + 10.);
    let button = |pressed, pos| egui::Event::PointerButton {
        pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE,
    };
    input(&mut app, vec![
        button(true, at(7., 4.)),
        egui::Event::PointerMoved(at(12., -2.)),
        button(false, at(12., -2.)),
        egui::Event::PointerMoved(at(1., 1.)),
    ], egui::Modifiers::NONE);
    let rect = frame(&app.core).views.last().unwrap().rect;
    assert_eq!((rect.x, rect.y), (9, 1));
}

/// Bold text is drawn once in the font's own bold, and twice, a whole pixel
/// apart, when it has none; italic text is slanted only without an italic.
#[test]
fn gui_draws_bold_and_italic_in_the_faces_the_font_has() {
    let own = egui::FontDefinitions::default();
    let name = &own.families[&egui::FontFamily::Monospace][0];
    let data = || egui::FontData::from_owned(own.font_data[name].bytes().to_vec());
    // The letters drawn for "a" in STYLE: where each is, and in what font.
    let drawn = |variants, pixels: f32, style: Style| {
        let ctx = egui::Context::default();
        ctx.set_pixels_per_point(pixels);
        let main = MainFont {
            regular: data(),
            variants,
        };
        ctx.set_fonts(font_definitions(Some(main), &[]));
        let _ = pass(&ctx, egui::RawInput::default(), |_| {});
        let output = pass(&ctx, egui::RawInput::default(), |ctx| {
            let area = Rect::from_min_size(Pos2::ZERO, Vec2::new(80., 40.));
            let grid = Grid::new(area, Vec2::new(8., 20.));
            let painter = ctx.layer_painter(egui::LayerId::background());
            let (font, theme) = (TextFont::of(ctx, 16.), Theme::default());
            let plain = Style::plain();
            row(&painter, grid, 0, 0, 1, "a", &[style], &font, plain, &theme);
        });
        output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) => {
                    let format = &text.galley.job.sections[0].format;
                    let family = format.font_id.family.clone();
                    Some((text.pos.x * pixels, family, format.italics))
                }
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let bold = Style {
        bold: true,
        ..Style::plain()
    };
    let both = Style {
        italic: true,
        ..bold
    };
    let mono = egui::FontFamily::Monospace;
    let none = || [None, None, None];
    for pixels in [1., 1.25, 2.] {
        assert_eq!(
            drawn(none(), pixels, bold),
            [(0., mono.clone(), false), (1., mono.clone(), false)],
            "at {pixels}"
        );
    }
    assert_eq!(
        drawn([Some(data()), None, None], 1., bold),
        [(0., Variant::Bold.family(), false)]
    );
    assert_eq!(
        drawn([Some(data()), None, None], 1., both),
        [(0., Variant::Bold.family(), true)]
    );
    assert_eq!(
        drawn([Some(data()), Some(data()), Some(data())], 1., both),
        [(0., Variant::BoldItalic.family(), false)]
    );
    assert_eq!(
        drawn([None, Some(data()), None], 1., both),
        [
            (0., Variant::Italic.family(), false),
            (1., Variant::Italic.family(), false)
        ]
    );
}

/// Every cell is a whole number of the screen's pixels, whatever its scale,
/// and the first begins on one: no letter is farther from the next.
#[test]
fn gui_cells_are_whole_pixels_at_any_scale() {
    assert_eq!(cell_size(9.63, 18.63, 2., 1.), Vec2::new(10., 21.));
    for pixels in [1., 1.1, 1.25, 1.5, 1.75, 2., 3.] {
        let cell = cell_size(9.63, 18.63, 2., pixels);
        for points in [cell.x, cell.y] {
            let size = points * pixels;
            assert!((size - size.round()).abs() < 0.001, "{size} at {pixels}");
        }
        assert!(cell.x >= 9.63 - 0.01 && cell.x * pixels < 9.63 * pixels + 1.);
        // One already whole is as it was.
        let again = cell_size(cell.x, cell.y, 0., pixels);
        assert!((again - cell).length() < 0.001, "{again} at {pixels}");

        let area = Rect::from_min_max(Pos2::new(0., 25.3), Pos2::new(800., 640.));
        let whole = from_a_pixel(area, pixels);
        let top = whole.min.y * pixels;
        assert!((top - top.round()).abs() < 0.001, "{top} at {pixels}");
        assert!(whole.min.y >= 25.29 && whole.min.y < 25.3 + 1. / pixels);
        assert_eq!(whole.max, area.max);
    }
}

#[test]
fn gui_letters_are_thickened_on_a_dark_background_alone() {
    use eframe::epaint::FontColorTransferFunction;
    for dark in [Color32::BLACK, Color32::from_rgb(23, 26, 33), Color32::BLUE] {
        assert_eq!(
            smoothing(dark),
            FontColorTransferFunction::DARK_MODE_DEFAULT
        );
    }
    for light in [Color32::WHITE, Color32::from_rgb(253, 246, 227)] {
        assert_eq!(
            smoothing(light),
            FontColorTransferFunction::LIGHT_MODE_DEFAULT
        );
    }
}

/// egui tells of a modifier as of a key: pressed by itself, or between another
/// and its text, it is nothing to the editor.
#[test]
fn a_modifier_pressed_by_itself_is_no_key_of_the_editors() {
    let mut app = app();
    let press = |key, modifiers| egui::Event::Key {
        key,
        physical_key: Some(key),
        pressed: true,
        repeat: false,
        modifiers,
    };
    let alt = egui::Modifiers::ALT;
    input(
        &mut app,
        vec![
            press(egui::Key::AltLeft, alt),
            egui::Event::Text("a".into()),
            press(egui::Key::B, egui::Modifiers::NONE),
            press(egui::Key::ShiftLeft, egui::Modifiers::SHIFT),
            egui::Event::Text("b".into()),
        ],
        egui::Modifiers::NONE,
    );
    assert_eq!(
        app.core.value("buffer-string", vec![]).unwrap(),
        ELispExp::string("ab".into())
    );
}

/// A window that is not seen is not drawn, but the editor goes on: its timers
/// run, when they are due, and a window closed then still asks about what is
/// not saved.
#[test]
fn a_minimized_window_keeps_the_editor_going() {
    use eframe::App;
    let mut app = app();
    let ctx = egui::Context::default();
    let _ = pass(&ctx, egui::RawInput::default(), |_| {});
    let mut window = eframe::Frame::_new_kittest();
    let wakes = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let told = wakes.clone();
    ctx.set_request_repaint_callback(move |asked| told.lock().unwrap().push(asked.delay));
    let mut update = |app: &mut EditorApp<_>, events| {
        let mut input = egui::RawInput::default();
        let info = input.viewports.entry(egui::ViewportId::ROOT).or_default();
        info.minimized = Some(true);
        info.occluded = Some(false);
        info.events = events;
        let output = ctx.run_logic(&input, |ctx| app.logic(ctx, &mut window));
        output
            .viewport_commands
            .into_values()
            .flatten()
            .collect::<Vec<_>>()
    };
    expression(
        &app.core,
        r#"(progn (setq rang 0) (run-at-time 0.01 nil (lambda () (setq rang (+ rang 1))))
                  (run-at-time 600 nil (lambda () (setq rang 9))))"#,
    );
    std::thread::sleep(std::time::Duration::from_millis(20));
    assert_eq!(update(&mut app, Vec::new()), []);
    assert_eq!(expression(&app.core, "rang"), ELispExp::number(1.));
    // Then it waits for the next, and does not go round and round.
    wakes.lock().unwrap().clear();
    assert_eq!(update(&mut app, Vec::new()), []);
    assert!(
        wakes.lock().unwrap().iter().all(|wake| !wake.is_zero()),
        "{wakes:?}"
    );

    let path = std::env::temp_dir().join(format!("rsedit-gui-{}-unseen.txt", std::process::id()));
    app.core.open(&path).unwrap();
    wait_for(&app.core, || {
        app.core.value("buffer-file-name", vec![]).unwrap()
            == ELispExp::string(path.display().to_string())
    });
    app.core.text("unsaved");
    assert_eq!(
        update(&mut app, vec![egui::ViewportEvent::Close]),
        [egui::ViewportCommand::CancelClose]
    );
    assert!(app.core.is_running());
}
