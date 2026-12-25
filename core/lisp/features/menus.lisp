;;; menus --- the menu bar and the context menu the editor comes with.
;;;
;;; File, Edit, Options, Buffers, Window and Help on the menu bar, the menus
;;; of the modes of the buffer between Window and Help, Undo, Cut, Copy and
;;; Paste in the context menu of every buffer, F10 for the bar and S-F10 for
;;; the context menu from the keyboard, and the faces a terminal draws them
;;; in. Each mode puts its own menus on the bar in its own module, with
;;; `menu-bar-add' and :mode.
;;; User manual: the `menus' page.
;;; Design: `doc/architettura-editor.typ, <mod-menus>`.

;; ---------------------------------------------------------------------------
;; File
;; ---------------------------------------------------------------------------

(menu-bar-add '("File" "Open File...") 'find-file)
(menu-bar-add '("File" "Open Directory...") 'dired)
(menu-bar-add '("File" "Open Recent...") 'find-recent-file)
(menu-bar-add '("File" "Project" "Switch...") 'project-switch)
(menu-bar-add '("File" "Project" "Find File...") 'project-find-file)
(menu-bar-add '("File" "Project" "Show Root") 'project-show-root)
(menu-bar-add '("File" "Project" "Recompute Root") 'project-recompute-root 'buffer-file-name)
(menu-bar-add '("File" "--save") nil)
(menu-bar-add '("File" "Save") 'save-buffer)
(menu-bar-add '("File" "Save As...") 'write-file)
(menu-bar-add '("File" "Save All") 'save-some-buffers)
(menu-bar-add '("File" "Revert") 'revert-buffer 'buffer-file-name)
(menu-bar-add '("File" "--close") nil)
(menu-bar-add '("File" "Close Buffer") 'kill-buffer)
(menu-bar-add '("File" "--quit") nil)
(menu-bar-add '("File" "Quit") 'quit)

;; ---------------------------------------------------------------------------
;; Edit
;; ---------------------------------------------------------------------------

(menu-bar-add '("Edit" "Undo") 'undo)
(menu-bar-add '("Edit" "Redo") 'redo)
(menu-bar-add '("Edit" "--kill") nil)
(menu-bar-add '("Edit" "Cut") 'kill-region 'use-region-p)
(menu-bar-add '("Edit" "Copy") 'kill-ring-save 'use-region-p)
(menu-bar-add '("Edit" "Paste") 'yank)
(menu-bar-add '("Edit" "Select All") 'mark-whole-buffer)
(menu-bar-add '("Edit" "--search") nil)
(menu-bar-add '("Edit" "Find...") 'isearch-forward)
(menu-bar-add '("Edit" "Find Backward...") 'isearch-backward)
(menu-bar-add '("Edit" "Find Regexp...") 'isearch-forward-regexp)
(menu-bar-add '("Edit" "Replace...") 'query-replace)
(menu-bar-add '("Edit" "Replace Regexp...") 'query-replace-regexp)
(menu-bar-add '("Edit" "Go to Line...") 'goto-line)
(menu-bar-add '("Edit" "--change") nil)
(menu-bar-add '("Edit" "Indent Right") 'indent-rigidly-right)
(menu-bar-add '("Edit" "Indent Left") 'indent-rigidly-left)
(menu-bar-add '("Edit" "Fill Paragraph") 'fill-paragraph)
(menu-bar-add '("Edit" "Duplicate Line") 'duplicate-line)
(menu-bar-add '("Edit" "Move Line Up") 'move-line-up)
(menu-bar-add '("Edit" "Move Line Down") 'move-line-down)
(menu-bar-add '("Edit" "Sort Lines") 'sort-lines 'use-region-p)
(menu-bar-add '("Edit" "Align Regexp...") 'align-regexp 'use-region-p)
(menu-bar-add '("Edit" "Delete Trailing Whitespace") 'delete-trailing-whitespace)
(menu-bar-add '("Edit" "--macro") nil)
(menu-bar-add '("Edit" "Keyboard Macro" "Start Recording") 'kmacro-start-macro)
(menu-bar-add '("Edit" "Keyboard Macro" "Stop Recording") 'kmacro-end-macro)
(menu-bar-add '("Edit" "Keyboard Macro" "Play") 'kmacro-call-macro)
(menu-bar-add '("Edit" "--state") nil)
(menu-bar-add '("Edit" "Toggle Read Only") 'read-only-mode)

;; ---------------------------------------------------------------------------
;; Options
;; ---------------------------------------------------------------------------

(defun menus--theme-entries ()
  "The entries of the Theme menu: one for each theme installed, the one in
force marked."
  (let ((entries nil))
    (dolist (name (available-themes))
      (setq entries
            (cons (list (if (and current-theme (string= name current-theme))
                            (concat name "  ✓")
                            name)
                        (list 'select-theme name))
                  entries)))
    (reverse entries)))

(menu-bar-add-dynamic '("Options" "Theme") 'menus--theme-entries)
(menu-bar-add '("Options" "Theme" "--reset") nil)
(menu-bar-add '("Options" "Theme" "No Theme") 'reset-theme)
(menu-bar-add '("Options" "Theme" "List Themes...") 'theme-list)
(menu-bar-add '("Options" "--modes") nil)
(defun menus--mode-entries ()
  "Mark the minor modes enabled in the buffer the menu is for."
  (mapcar (lambda (item)
            (let ((label (car item)) (mode (nth 1 item)))
              (list (if (minor-mode-p mode) (concat label "  ✓") label) mode)))
          '(("Line Numbers" display-line-numbers-mode)
            ("Highlight Current Line" hl-line-mode)
            ("Word Wrap" visual-line-mode)
            ("Show Whitespace" whitespace-mode)
            ("Auto Fill" auto-fill-mode))))

(menu-bar-add-dynamic "Options" 'menus--mode-entries)

;; ---------------------------------------------------------------------------
;; Buffers
;; ---------------------------------------------------------------------------

(defun menus--buffer-entries ()
  "The entries of the Buffers menu: one for each buffer `listed-buffer-names'
gives but the prompt's, the current one marked."
  (let ((here (current-buffer))
        (entries nil))
    (dolist (name (listed-buffer-names))
      (unless (string= name "*Minibuffer*")
        (setq entries
              (cons (list (if (string= name here) (concat name "  ✓") name)
                          (list 'switch-to-buffer name))
                    entries))))
    (reverse entries)))

(menu-bar-add-dynamic "Buffers" 'menus--buffer-entries)
(menu-bar-add '("Buffers" "--list") nil)
(menu-bar-add '("Buffers" "List All Buffers") 'buffer-list)

;; ---------------------------------------------------------------------------
;; Window
;; ---------------------------------------------------------------------------

(defun menus--several-windows-p ()
  "Whether the frame holds more than one window, for one to be closed."
  (> (count-windows) 1))

(menu-bar-add '("Window" "Split Below") 'split-window-below)
(menu-bar-add '("Window" "Split Right") 'split-window-right)
(menu-bar-add '("Window" "--focus") nil)
(menu-bar-add '("Window" "Next Window") 'other-window)
(menu-bar-add '("Window" "Previous Window") '(other-window -1))
(menu-bar-add '("Window" "--close") nil)
(menu-bar-add '("Window" "Close Window") 'delete-window 'menus--several-windows-p)
(menu-bar-add '("Window" "Close Other Windows") 'delete-other-windows
              'menus--several-windows-p)

;; ---------------------------------------------------------------------------
;; Help
;; ---------------------------------------------------------------------------
;;
;; At the end of the bar, after the menus of the modes, for it is in
;; `menu-bar-final-items'.

(menu-bar-add '("Help" "Tutorial") '(manpage "tutorial"))
(menu-bar-add '("Help" "Manual Index") '(manpage "index"))
(menu-bar-add '("Help" "rsedit Manual...") 'manpage-prompt)
(menu-bar-add '("Help" "System Manual...") 'manpage-system-prompt)
(menu-bar-add '("Help" "Menus and the Mouse") '(manpage "menus"))
(menu-bar-add '("Help" "--describe") nil)
(menu-bar-add '("Help" "Describe" "Function...") 'describe-function)
(menu-bar-add '("Help" "Describe" "Variable...") 'describe-variable)
(menu-bar-add '("Help" "Describe" "Key...") 'describe-key)
(menu-bar-add '("Help" "Describe" "Bindings") 'describe-bindings)
(menu-bar-add '("Help" "Describe" "Mode") 'describe-mode)
(menu-bar-add '("Help" "--log") nil)
(menu-bar-add '("Help" "Messages") 'switch-to-messages)

;; ---------------------------------------------------------------------------
;; The context menu of every buffer
;; ---------------------------------------------------------------------------

(context-menu-add nil "Undo" 'undo)
(context-menu-add nil "Redo" 'redo)
(context-menu-add nil "--kill" nil)
(context-menu-add nil "Cut" 'kill-region 'use-region-p)
(context-menu-add nil "Copy" 'kill-ring-save 'use-region-p)
(context-menu-add nil "Paste" 'yank)
(context-menu-add nil "--select" nil)
(context-menu-add nil "Select All" 'mark-whole-buffer)

;; ---------------------------------------------------------------------------
;; Keys and faces
;; ---------------------------------------------------------------------------

(define-key nil "<f10>" 'menu-bar-open)
(define-key nil "S-<f10>" 'context-menu-open)

;; How a terminal draws the bar and the menus; a window draws its own.
(define-face 'menu nil nil '("reverse"))
(define-face 'menu-selected nil nil '("bold"))
(define-face 'menu-disabled "bright-black" nil '("reverse"))

(log "menus loaded")
(provide 'menus)
