//! The sidebar of `dired.lisp`, and the context menu of a listing: the
//! layout after each command that changes the windows, run as a key runs
//! it, since a hook of the command loop is what keeps the sidebar.
//!
//! Design: `doc/architettura-editor.typ, <mod-dired>`.
#[cfg(test)]
mod tests {
    use crate::buffer::gap_buffer::GapBuffer;
    use crate::editor::{EditorState, create_global_env};
    use crate::input::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseKind};
    use crate::tests::file_io_tests::settle;
    use crate::tests::shipped::module_source;
    use crate::ui::{Menu, MenuItem, MenuItemId};
    use risp::{Env, LispExp, Parser, eval};
    use std::path::PathBuf;
    use std::sync::Arc;

    type Ctx = EditorState<GapBuffer>;

    struct Editor {
        ctx: Ctx,
        env: Arc<Env<Ctx>>,
        root: PathBuf,
    }

    impl Drop for Editor {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    impl Editor {
        /// An editor in a directory of its own, holding `a.txt`, `b.txt` and
        /// `sub/`, with `a.txt` open in its only window.
        fn new(name: &str) -> Self {
            let root =
                std::env::temp_dir().join(format!("rsedit-sidebar-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
            std::fs::create_dir_all(root.join("sub")).expect("sandbox");
            std::fs::write(root.join("a.txt"), "one\ntwo\nthree\n").expect("a.txt");
            std::fs::write(root.join("b.txt"), "b\n").expect("b.txt");
            let (ctx, env) = create_global_env::<GapBuffer>().expect("global env");
            let editor = Self { ctx, env, root };
            editor.env.set_variable("frame-width".into(), LispExp::number(100.0));
            editor.env.set_variable("frame-height".into(), LispExp::number(30.0));
            for module in ["commands", "debug", "minibuffer", "winner", "menus", "dired"] {
                editor.eval(&module_source(module));
            }
            editor.eval("(setq mouse-mode t dired-show-icons nil)");
            editor.command(&format!("(find-file-async {:?})", editor.path("a.txt")));
            editor
        }

        fn path(&self, name: &str) -> String {
            self.root.join(name).display().to_string()
        }

        fn eval(&self, src: &str) -> LispExp<Ctx> {
            let ast = Parser::new(&format!("(progn {src})")).next().expect("parses");
            eval(&ast, self.env.clone(), &self.ctx)
                .unwrap_or_else(|why| panic!("evaluating {src}: {why:?}"))
        }

        /// Runs SRC as a key runs its command, hooks and all, and waits for
        /// the files it opens.
        fn command(&self, src: &str) {
            self.eval(&format!("(defcommand test--command () nil \"Test.\" {src})"));
            self.ctx.run_named_command("test--command", &self.env);
            settle(&self.ctx, &self.env);
            // The windows are looked at again between commands.
            self.ctx.tick(&self.env);
        }

        fn is(&self, src: &str, expected: &str) {
            let same = self.eval(&format!("(equal {src} {expected})"));
            assert!(same.is_truthy(), "{src} is {:?}, not {expected}", self.eval(src));
        }

        /// The buffers shown, in layout order, are SHOWN, a Lisp list.
        fn shows(&self, shown: &str) {
            self.is("(mapcar 'window-buffer (window-list))", shown);
        }

        fn point_on(&self, entry: &str) {
            self.eval(&format!(
                "(goto-line 1) (while (not (equal (dired--name-here) {entry:?})) (forward-line 1))"
            ));
        }

        fn answer(&self, text: &str) {
            for c in text.chars() {
                self.command(&format!("(self-insert \"{c}\")"));
            }
            self.command("(minibuffer-confirm)");
        }

        fn context_item(&self, wanted: &str) -> (bool, MenuItemId) {
            fn find(menu: &Menu, wanted: &str) -> Option<(bool, MenuItemId)> {
                menu.items.iter().find_map(|item| match item {
                    MenuItem::Action {
                        label, enabled, id, ..
                    } if label == wanted => Some((*enabled, *id)),
                    _ => None,
                })
            }
            find(&self.ctx.context_menu(&self.env), wanted).expect("in the context menu")
        }

        fn choose(&self, label: &str) {
            let (enabled, id) = self.context_item(label);
            assert!(enabled, "{label} is greyed out");
            assert!(self.ctx.run_menu_item(id, &self.env));
            settle(&self.ctx, &self.env);
        }
    }

    #[test]
    fn it_opens_at_either_side_the_height_of_the_frame_and_moves() {
        let e = Editor::new("sides");
        e.command("(split-window-right)");
        e.command("(split-window-below)");
        e.command("(dired-sidebar)");
        e.shows(r#"'("*dired*" "a.txt" "a.txt" "a.txt")"#);
        e.is("(selected-window)", "(car (window-list))");
        e.is("(list (car (window-state-get)) (nth 1 (window-state-get)) (nth 2 (window-state-get)))",
             r#"'("cols" "first" 30)"#);
        e.is("dired-listing-style", "'compact");

        e.command("(dired-sidebar-right)");
        e.shows(r#"'("a.txt" "a.txt" "a.txt" "*dired*")"#);
        e.is("(list (car (window-state-get)) (nth 1 (window-state-get)) (nth 2 (window-state-get)))",
             r#"'("cols" "second" 30)"#);
        e.is("(selected-window)", "(car (last (window-list)))");

        e.command("(dired-sidebar)");
        e.shows(r#"'("a.txt" "a.txt" "a.txt")"#);
        e.is("dired-listing-style", "'long");
    }

    #[test]
    fn it_comes_back_whatever_closes_it() {
        let e = Editor::new("kept");
        for side in ["dired-sidebar-left", "dired-sidebar-right"] {
            let shown = if side.ends_with("left") {
                r#"'("*dired*" "a.txt")"#
            } else {
                r#"'("a.txt" "*dired*")"#
            };
            e.command(&format!("({side})"));
            e.shows(shown);
            // From the sidebar: it alone would be left.
            e.command("(delete-other-windows)");
            e.shows(shown);
            e.is("(window-buffer)", "\"a.txt\"");
            // From the file, and by itself.
            e.command("(delete-other-windows)");
            e.shows(shown);
            e.command("(select-window (dired--sidebar-window))");
            e.command("(delete-window)");
            e.shows(shown);
            // And the only window beside it.
            e.command("(select-window (dired--main-window))");
            e.command("(delete-window)");
            e.shows(shown);
        }
    }

    #[test]
    fn a_file_opens_beside_it_and_a_directory_in_it() {
        let e = Editor::new("open");
        e.command("(dired-sidebar)");
        for command in ["(dired-find-file)", "(dired-find-file-other-window)"] {
            e.command("(select-window (dired--sidebar-window))");
            e.point_on("b.txt");
            e.command(command);
            e.shows(r#"'("*dired*" "b.txt")"#);
            e.is("(window-buffer)", "\"b.txt\"");
            e.command("(switch-to-buffer \"a.txt\")");
        }
        e.command("(select-window (dired--sidebar-window))");
        e.point_on(&format!("sub{}", std::path::MAIN_SEPARATOR));
        e.command("(dired-find-file)");
        e.shows(r#"'("*dired*" "a.txt")"#);
        e.command("(dired-up-directory)");
        // C-x d from the file lists in the sidebar, not over the file.
        e.command("(select-window (dired--main-window))");
        e.command(&format!("(dired {:?})", e.path("sub")));
        e.shows(r#"'("*dired*" "a.txt")"#);
        e.is("(dired--in-sidebar-p)", "t");
    }

    #[test]
    fn files_open_in_the_window_last_selected_beside_it() {
        let e = Editor::new("last");
        e.command("(split-window-right)");
        e.command("(dired-sidebar)");
        e.command("(select-window (nth 2 (window-list)))");
        e.command("(select-window (dired--sidebar-window))");
        e.point_on("b.txt");
        e.command("(dired-find-file)");
        e.shows(r#"'("*dired*" "a.txt" "b.txt")"#);
    }

    #[test]
    fn a_buffer_shown_over_it_goes_beside_it_at_its_point() {
        let e = Editor::new("dedicated");
        e.command("(dired-sidebar)");
        e.command("(switch-to-buffer \"*scratch*\")");
        e.shows(r#"'("*dired*" "*scratch*")"#);
        e.is("(window-buffer)", "\"*scratch*\"");
        e.command("(switch-to-buffer \"a.txt\")");
        e.command("(select-window (dired--sidebar-window))");
        e.command("(progn (switch-to-buffer \"a.txt\") (goto-line 3))");
        e.shows(r#"'("*dired*" "a.txt")"#);
        e.is("(list (window-buffer) (line-number-at-point))", r#"'("a.txt" 3)"#);
    }

    #[test]
    fn closing_the_listing_closes_it() {
        let e = Editor::new("close");
        e.command("(dired-sidebar)");
        e.command("(close-buffer dired-buffer-name)");
        e.shows(r#"'("a.txt")"#);
        e.is("(list dired--sidebar dired-listing-style)", "'(nil long)");
        e.command("(dired-sidebar)");
        e.shows(r#"'("*dired*" "a.txt")"#);
    }

    #[test]
    fn every_tab_has_it_until_it_is_closed() {
        let e = Editor::new("tabs");
        e.command("(dired-sidebar)");
        e.command("(tab-new)");
        e.is("(list (length (window-list)) (window-buffer (car (window-list))))",
             r#"'(2 "*dired*")"#);
        e.command("(dired-sidebar)");
        e.is("(length (window-list))", "1");
        e.command("(tab-select (car (tab-list)))");
        e.shows(r#"'("a.txt")"#);
    }

    #[test]
    fn winner_goes_back_through_layouts_past_it() {
        let e = Editor::new("winner");
        e.command("(split-window-right)");
        e.command("(split-window-below)");
        e.command("(dired-sidebar)");
        e.command("(select-window (dired--main-window))");
        e.command("(delete-other-windows)");
        e.shows(r#"'("*dired*" "a.txt")"#);
        e.command("(winner-undo)");
        e.shows(r#"'("*dired*" "a.txt" "a.txt" "a.txt")"#);
        e.command("(winner-undo)");
        e.shows(r#"'("*dired*" "a.txt" "a.txt")"#);
        e.command("(winner-undo)");
        e.shows(r#"'("*dired*" "a.txt")"#);
        e.command("(winner-redo)");
        e.shows(r#"'("*dired*" "a.txt" "a.txt")"#);
        e.is("winner-mode", "t");
    }

    #[test]
    fn a_list_at_the_bottom_puts_it_off_and_a_prompt_keeps_the_focus() {
        let e = Editor::new("strip");
        e.command("(dired-sidebar)");
        e.command("(select-window (dired--main-window))");
        e.command("(minibuffer-read \"Say:\" 'identity nil nil)");
        e.is("(current-buffer)", "\"*Minibuffer*\"");
        e.command("(minibuffer-cancel)");
        e.shows(r#"'("*dired*" "a.txt")"#);
        e.command("(dired-sidebar)");
        e.command("(setq strip (display-buffer-at-bottom \"*scratch*\" 4))");
        e.command("(dired-sidebar)");
        e.shows(r#"'("a.txt" "*scratch*")"#);
        e.is("dired--sidebar", "nil");
    }

    #[test]
    fn the_context_menu_makes_files_and_folders_renames_and_deletes() {
        let e = Editor::new("menu");
        e.eval("(setq use-short-answers t)");
        e.command("(dired-sidebar)");
        e.choose("New Folder...");
        e.answer("made");
        assert!(e.root.join("made").is_dir());
        e.is("(dired--name-here)", &format!("{:?}", format!("made{}", std::path::MAIN_SEPARATOR)));

        e.choose("New File...");
        e.answer("deep/new.txt");
        settle(&e.ctx, &e.env);
        assert_eq!(std::fs::read(e.root.join("deep/new.txt")).expect("made"), b"");
        e.shows(r#"'("*dired*" "new.txt")"#);

        e.command("(select-window (dired--sidebar-window))");
        e.choose("New File...");
        e.answer("a.txt");
        assert_eq!(std::fs::read(e.root.join("a.txt")).expect("kept"), b"one\ntwo\nthree\n");

        e.point_on("b.txt");
        e.choose("Rename...");
        e.answer("c.txt");
        assert!(e.root.join("c.txt").exists() && !e.root.join("b.txt").exists());

        // Only the entry clicked, when another is marked.
        e.point_on("a.txt");
        e.command("(dired-mark)");
        e.point_on("c.txt");
        e.choose("Delete...");
        let yes = KeyEvent {
            code: KeyCode::Char('y'),
            modifiers: KeyModifiers::default(),
        };
        e.ctx.handle_key_event(yes, &e.env);
        assert!(e.root.join("a.txt").exists(), "marked, and not clicked");
        assert!(!e.root.join("c.txt").exists());

        e.point_on("..");
        assert!(!e.context_item("Rename...").0 && !e.context_item("Delete...").0);
        assert!(e.context_item("New File...").0);
    }

    #[test]
    fn a_right_click_opens_the_menu_of_the_entry_under_it() {
        let e = Editor::new("click");
        e.command("(dired-sidebar)");
        e.command("(select-window (dired--main-window))");
        let _ = e.ctx.snapshot(&e.env, 100, 30);
        // The header, .., a.txt, b.txt, sub/.
        let click = MouseEvent {
            kind: MouseKind::Down(MouseButton::Right),
            column: 4,
            row: 3,
            modifiers: KeyModifiers::default(),
        };
        e.ctx.handle_mouse_event(click, &e.env);
        e.is("(dired--name-here)", "\"b.txt\"");
        let menu = e.ctx.take_menu_request().expect("a menu").menu;
        let labels: Vec<_> = menu
            .items
            .iter()
            .filter_map(|item| match item {
                MenuItem::Action { label, .. } => Some(label.as_str()),
                _ => None,
            })
            .take(6)
            .collect();
        assert_eq!(
            labels,
            ["Open", "New File...", "New Folder...", "Rename...", "Delete...", "Refresh"]
        );
    }
}
