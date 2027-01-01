//! `screen/`: a snapshot comes back as it went, whole or as its difference
//! from the one before; a theme that did not change is not written again;
//! every input comes back as it went.
//!
//! Design: `doc/architettura-editor.typ, <remoto-protocollo>`.
#[cfg(test)]
mod tests {
    use crate::{
        buffer::gap_buffer::GapBuffer,
        editor::{EditorState, create_global_env},
        input::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseKind},
        screen::{Input, Message, SCREEN_PROTOCOL, ScreenHello, read_snapshot, write_snapshot},
        ui::{
            Color, CursorShape, Face, FrameSnapshot, GutterCell, Highlight, Menu, MenuItem,
            MenuItemId, MenuKind, MenuRequest, Rect, Style, Theme, UnderlineStyle,
        },
        wire::{Frame, FrameKind, Reader, WireError, Writer, read_frame, write_frame},
    };
    use risp::{Env, LispExp, Parser, eval};
    use std::sync::Arc;

    const W: usize = 100;
    const H: usize = 30;

    fn editor() -> (EditorState<GapBuffer>, Arc<Env<EditorState<GapBuffer>>>) {
        let (state, env) = create_global_env::<GapBuffer>().expect("global env must build");
        env.set_variable("frame-width".into(), LispExp::number(W as f64));
        env.set_variable("frame-height".into(), LispExp::number(H as f64));
        (state, env)
    }

    fn run(state: &EditorState<GapBuffer>, env: &Arc<Env<EditorState<GapBuffer>>>, source: &str) {
        let ast = Parser::new(source).next().expect("test source must parse");
        eval(&ast, env.clone(), state).expect("test source must run");
    }

    /// Returns the snapshot of a test editor: two windows side by side, text
    /// with a region, so that views, highlights and a separator are there.
    fn editor_snapshot() -> (
        FrameSnapshot,
        EditorState<GapBuffer>,
        Arc<Env<EditorState<GapBuffer>>>,
    ) {
        let (state, env) = editor();
        let comments: String = (0..20)
            .map(|row| format!(";; riga {row}, lunga quanto una riga vera di codice\\n"))
            .collect();
        run(
            &state,
            &env,
            &format!(
                "(progn (insert \"(defun f (x)\\n  (* 2 x))\\n\\\"città\\\"\\n{comments}\") \
                 (split-window-right) (set-mark 3) (goto-char 20))"
            ),
        );
        (state.snapshot(&env, W, H), state, env)
    }

    /// Returns FRAME with what a test editor does not show by itself: a
    /// gutter with a sign, a title, a menu, the clipboard, highlights on rows
    /// out of order.
    fn dressed(mut frame: FrameSnapshot) -> FrameSnapshot {
        let view = &mut frame.views[0];
        view.title = Some("Titolo".into());
        view.gutter_width = 3;
        view.gutter = (0..view.lines.len())
            .map(|row| GutterCell {
                text: format!("{:>3}", row + 1),
                face: Face::LINE_NUMBER,
                signs: [
                    (row == 1).then_some(Face::FINDING_ERROR_SIGN),
                    (row == 2).then_some(Face::STRING),
                ],
            })
            .collect();
        view.highlights.push(Highlight {
            row: 3,
            start_col: 1,
            end_col: 4,
            face: Face::STRING,
            style: None,
        });
        view.highlights.push(Highlight {
            row: 0,
            start_col: 0,
            end_col: 2,
            face: Face::LAZY_HIGHLIGHT,
            style: None,
        });
        frame.clipboard = Some("copiato".into());
        frame.toggle_maximized = true;
        frame.toggle_fullscreen = true;
        frame.pending_input = "C-x".into();
        frame.menu_bar = vec!["File".into(), "--".into(), "Help".into()];
        frame.menu = Some(MenuRequest {
            kind: MenuKind::Bar { open: 2 },
            menu: Menu {
                items: vec![
                    MenuItem::Action {
                        label: "Salva".into(),
                        enabled: true,
                        keys: "C-x C-s".into(),
                        id: MenuItemId {
                            generation: 7,
                            index: 0,
                        },
                    },
                    MenuItem::Separator,
                    MenuItem::Submenu {
                        label: "Altro".into(),
                        menu: Menu {
                            items: vec![MenuItem::Action {
                                label: "Niente".into(),
                                enabled: false,
                                keys: String::new(),
                                id: MenuItemId {
                                    generation: 7,
                                    index: 1,
                                },
                            }],
                        },
                    },
                ],
            },
            at: Some((4, 1)),
        });
        frame
    }

    fn whole(frame: &FrameSnapshot) -> Vec<u8> {
        let mut w = Writer::new();
        write_snapshot(&mut w, frame, None);
        w.into_bytes()
    }

    fn difference(new: &FrameSnapshot, old: &FrameSnapshot) -> Vec<u8> {
        let mut w = Writer::new();
        write_snapshot(&mut w, new, Some((5, old)));
        w.into_bytes()
    }

    fn read(bytes: &[u8], base: Option<(u32, &FrameSnapshot)>) -> FrameSnapshot {
        let mut r = Reader::new(bytes);
        let frame = read_snapshot(&mut r, base).expect("the snapshot must read back");
        r.finish().expect("nothing after the snapshot");
        frame
    }

    #[test]
    fn the_reader_rejects_spans_outside_the_mode_line() {
        let (mut frame, _, _) = editor_snapshot();
        let view = &mut frame.views[0];
        view.mode_line_spans[0].end = view.rect.width + view.gutter_width + 1;
        view.mode_line_spans.truncate(1);
        let bytes = whole(&frame);
        assert!(read_snapshot(&mut Reader::new(&bytes), None).is_err());
    }

    #[test]
    fn a_test_editors_snapshot_comes_back_whole_as_it_went() {
        let (frame, _state, _env) = editor_snapshot();
        assert_eq!(frame.views.len(), 2, "two windows side by side");
        assert!(frame.views.iter().all(|v| !v.mode_line_spans.is_empty()));
        assert!(!frame.separators.is_empty(), "a rule between them");
        assert!(
            frame.views.iter().any(|view| !view.highlights.is_empty()),
            "the region and the colours are highlights"
        );
        for frame in [frame.clone(), dressed(frame)] {
            assert_eq!(read(&whole(&frame), None), frame);
        }
    }

    #[test]
    fn a_snapshot_with_written_in_styles_indexes_and_a_cursor_shape_comes_back_as_it_went() {
        let (old, _state, _env) = editor_snapshot();
        let mut new = old.clone();
        let view = &mut new.views[0];
        view.anchor = Some(crate::WindowId(23));
        view.cursor_shape = Some(CursorShape::Bar);
        let underlines = [
            UnderlineStyle::Single,
            UnderlineStyle::Double,
            UnderlineStyle::Curly,
            UnderlineStyle::Dotted,
            UnderlineStyle::Dashed,
        ];
        for (column, underline_style) in underlines.into_iter().enumerate() {
            view.highlights.push(Highlight {
                row: 1,
                start_col: column,
                end_col: column + 1,
                face: Face::DEFAULT,
                style: Some(Style {
                    fg: Some(Color::Indexed(196)),
                    bg: Some(Color::rgb(1, 2, 3)),
                    underline: true,
                    underline_style,
                    underline_color: Some(Color::Indexed(column as u8)),
                    dim: column % 2 == 0,
                    strike: true,
                    blink: column % 2 == 1,
                    hidden: column == 4,
                    ..Style::plain()
                }),
            });
        }
        let mut theme = Theme::clone(&old.theme);
        theme.set(
            Face::KEYWORD,
            Style {
                fg: Some(Color::Indexed(4)),
                bold: true,
                strike: true,
                ..Style::plain()
            },
        );
        theme.set_palette(4, (0x10, 0x20, 0x30));
        new.theme = Arc::new(theme);
        assert_eq!(read(&whole(&new), None), new);
        assert_eq!(read(&difference(&new, &old), Some((5, &old))), new);
        assert_eq!(read(&difference(&old, &new), Some((5, &new))), old);
    }

    #[test]
    fn the_difference_applied_to_the_old_snapshot_gives_the_new() {
        let (old, state, env) = editor_snapshot();
        let old = dressed(old);
        run(&state, &env, "(insert \"nuovo\")");
        let typed = dressed(state.snapshot(&env, W, H));
        assert_ne!(typed, old, "typing changes the snapshot");

        let mut styled = old.clone();
        styled.views[0].mode_line_spans[0].face = Face::COMMENT;

        let mut shorter = old.clone();
        shorter.views[0].lines.truncate(2);
        shorter.views[0].gutter.push(GutterCell::default());
        shorter.views[1].lines.push("una riga in più".into());

        let mut reordered = old.clone();
        reordered.views[0].highlights.reverse();
        reordered.views[0].highlights.push(Highlight {
            row: 9,
            start_col: 0,
            end_col: 1,
            face: Face::from_id(4000),
            style: None,
        });

        let mut one_more_view = old.clone();
        let mut floating = old.views[1].clone();
        floating.rect = Rect {
            x: -2,
            y: 3,
            width: 20,
            height: 4,
        };
        floating.mode_line = None;
        floating.mode_line_spans.clear();
        one_more_view.views.push(floating);

        let mut one_view_less = old.clone();
        one_view_less.views.pop();

        let mut other_theme = old.clone();
        let mut theme = Theme::clone(&old.theme);
        theme.set(Face::KEYWORD, Style::fg(crate::ui::Color::BRIGHT_MAGENTA));
        other_theme.theme = Arc::new(theme);

        for new in [
            typed.clone(),
            styled,
            shorter,
            reordered,
            one_more_view,
            one_view_less,
            other_theme,
            old.clone(),
        ] {
            assert_eq!(read(&difference(&new, &old), Some((5, &old))), new);
        }

        assert!(
            difference(&typed, &old).len() < whole(&typed).len() / 4,
            "typing a word sends the rows it changed, not the screen"
        );
    }

    #[test]
    fn a_theme_that_did_not_change_is_not_written_again() {
        let (old, _state, _env) = editor_snapshot();
        let mut same = old.clone();
        same.theme = Arc::new(Theme::clone(&old.theme));
        same.echo_message = "un messaggio".into();
        let mut changed = same.clone();
        let mut theme = Theme::clone(&old.theme);
        theme.set(Face::COMMENT, Style::fg(crate::ui::Color::GREEN));
        changed.theme = Arc::new(theme);

        let unchanged_bytes = difference(&same, &old);
        let changed_bytes = difference(&changed, &old);
        assert!(
            unchanged_bytes.len() + old.theme.styles().len() <= changed_bytes.len(),
            "an equal theme, in another Arc, is not on the wire"
        );
        let back = read(&unchanged_bytes, Some((5, &old)));
        assert!(
            Arc::ptr_eq(&back.theme, &old.theme),
            "the reader keeps the theme it has"
        );
        assert_eq!(back, same);
        assert_eq!(read(&changed_bytes, Some((5, &old))).theme, changed.theme);
    }

    #[test]
    fn a_difference_from_a_snapshot_not_held_is_refused() {
        let (old, _state, _env) = editor_snapshot();
        let bytes = difference(&old, &old);
        for base in [None, Some((6, &old))] {
            assert!(matches!(
                read_snapshot(&mut Reader::new(&bytes), base),
                Err(WireError::Invalid(_))
            ));
        }
    }

    #[test]
    fn every_input_comes_back_as_it_went() {
        let mut inputs = Vec::new();
        for phase in [crate::AnchorPhase::Start, crate::AnchorPhase::Move, crate::AnchorPhase::End] {
            inputs.push(Input::Anchor(crate::AnchorDrag {
                phase, window: crate::WindowId(8), column: -40, row: 25,
            }));
        }
        let codes = [
            KeyCode::None,
            KeyCode::Char('a'),
            KeyCode::Char('é'),
            KeyCode::Char('✓'),
            KeyCode::Backspace,
            KeyCode::Enter,
            KeyCode::Esc,
            KeyCode::Tab,
            KeyCode::Left,
            KeyCode::Right,
            KeyCode::Up,
            KeyCode::Down,
            KeyCode::Delete,
            KeyCode::Insert,
            KeyCode::Home,
            KeyCode::End,
            KeyCode::PageUp,
            KeyCode::PageDown,
            KeyCode::F(1),
            KeyCode::F(35),
        ];
        for (index, code) in codes.into_iter().enumerate() {
            inputs.push(Input::Key(KeyEvent {
                code,
                modifiers: KeyModifiers {
                    ctrl: index & 1 != 0,
                    alt: index & 2 != 0,
                    shift: index & 4 != 0,
                },
            }));
        }
        inputs.push(Input::Paste("righe\nincollate ✓".into()));
        let buttons = [MouseButton::Left, MouseButton::Middle, MouseButton::Right];
        let mut kinds = vec![MouseKind::ScrollUp, MouseKind::ScrollDown];
        for button in buttons {
            kinds.extend([
                MouseKind::Down(button),
                MouseKind::Up(button),
                MouseKind::Drag(button),
            ]);
        }
        for (index, kind) in kinds.into_iter().enumerate() {
            inputs.push(Input::Mouse(MouseEvent {
                kind,
                column: index as u16 * 7,
                row: u16::MAX - index as u16,
                modifiers: KeyModifiers {
                    ctrl: true,
                    ..KeyModifiers::default()
                },
            }));
        }
        inputs.push(Input::Resize {
            width: 213,
            height: 57,
        });
        inputs.push(Input::Focus(true));
        inputs.push(Input::Focus(false));

        for input in inputs {
            let mut w = Writer::new();
            input.write(&mut w);
            let bytes = w.into_bytes();
            let mut r = Reader::new(&bytes);
            assert_eq!(Input::read(&mut r).unwrap(), input);
            r.finish().unwrap();
        }
    }

    #[test]
    fn the_hello_and_every_message_cross_in_frames() {
        assert_eq!(Message::Hello.code(), 1, "the hello's code never changes");
        let hello = ScreenHello {
            protocol: SCREEN_PROTOCOL,
            version: "0.9.0".into(),
        };
        let mut w = Writer::new();
        hello.write(&mut w);
        let hello_bytes = w.into_bytes();
        let mut stream = Vec::new();
        for (number, kind) in Message::ALL.into_iter().enumerate() {
            let body = match kind {
                Message::Hello => hello_bytes.clone(),
                _ => vec![kind.code(); number],
            };
            write_frame(
                &mut stream,
                &Frame {
                    kind,
                    number: number as u32,
                    body,
                },
            )
            .unwrap();
        }
        let mut input = stream.as_slice();
        for (number, kind) in Message::ALL.into_iter().enumerate() {
            let frame = read_frame::<Message>(&mut input).unwrap().unwrap();
            assert_eq!((frame.kind, frame.number), (kind, number as u32));
            if kind == Message::Hello {
                let mut r = Reader::new(&frame.body);
                assert_eq!(ScreenHello::read(&mut r).unwrap(), hello);
                r.finish().unwrap();
            }
        }
        assert!(matches!(
            read_frame::<Message>(&mut &[0, 0, 0, 0, 10, 0, 0, 0, 0][..]),
            Err(WireError::UnknownKind(10))
        ));
    }
}
