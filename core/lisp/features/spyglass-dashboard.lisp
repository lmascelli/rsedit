;;; spyglass-dashboard --- a start page: the name, the pickers, recent files.
;;;
;;; `spyglass-dashboard' shows a page in the middle of the frame with the
;;; editor's name drawn large, in a gradient of the theme's colours, a menu of
;;; the pickers, each a letter away, and the files opened last, each a digit
;;; away. `spyglass-dashboard-at-startup' shows it when the editor starts with
;;; no file to open.
;;; User manual: the `spyglass' page.
;;; Design: `doc/architettura-editor.typ, <mod-spyglass>`.

(require 'spyglass-sources)

(defconst spyglass-dashboard-buffer "*Start*"
  "The buffer the start page is drawn in.")

(defvar spyglass-dashboard-logo
  '("██████╗ ███████╗███████╗██████╗ ██╗████████╗"
    "██╔══██╗██╔════╝██╔════╝██╔══██╗██║╚══██╔══╝"
    "██████╔╝███████╗█████╗  ██║  ██║██║   ██║   "
    "██╔══██╗╚════██║██╔══╝  ██║  ██║██║   ██║   "
    "██║  ██║███████║███████╗██████╔╝██║   ██║   "
    "╚═╝  ╚═╝╚══════╝╚══════╝╚═════╝ ╚═╝   ╚═╝   ")
  "The lines of the name the start page draws large, each in the next face of
the gradient; nil for none.")

(defvar spyglass-dashboard-tagline "a text editor, programmed in its own Lisp"
  "The line under the name.")

(defvar spyglass-dashboard-items
  '(("f" "Find file" spyglass-find-files "▸" "")
    ("r" "Recent files" spyglass-recent-files "◷" "")
    ("b" "Buffers" spyglass-buffers "▤" "")
    ("x" "Commands" spyglass-commands "›" "")
    ("t" "Themes" spyglass-themes "◐" "")
    ("m" "Manual" spyglass-manuals "¶" "")
    ("c" "Configuration" spyglass-dashboard-open-init "⚙" "")
    ("q" "Quit" quit "×" ""))
  "The menu of the start page, as rows of (KEY LABEL COMMAND UNICODE NERD):
KEY runs COMMAND there, and so does Return on its row.")

(defvar spyglass-dashboard-recent 5
  "How many recent files the start page lists, each opened by its digit.")

(define-face 'spyglass-logo-1 "#b4befe" nil '("bold"))
(define-face 'spyglass-logo-2 "#89b4fa" nil '("bold"))
(define-face 'spyglass-logo-3 "#74c7ec" nil '("bold"))
(define-face 'spyglass-logo-4 "#89dceb" nil '("bold"))
(define-face 'spyglass-logo-5 "#94e2d5" nil '("bold"))
(define-face 'spyglass-logo-6 "#a6e3a1" nil '("bold"))
(define-face 'spyglass-dashboard-key "#1e1e2e" "#f38ba8" '("bold"))
(define-face 'spyglass-dashboard-heading "#cba6f7" nil '("bold"))

(defun spyglass--dashboard-adapt (&optional theme)
  "Draw the start page in the colours of the theme in force."
  (when (and spyglass-adapt-to-theme (not (spyglass--theme-names-faces-p theme)))
    (let* ((page (spyglass--colour 'default 1))
           (colours (let ((found nil))
                      (dolist (face '(function keyword type string builtin preprocessor))
                        (let ((colour (spyglass--colour face 0)))
                          (if (and colour (not (member colour found)))
                              (setq found (append found (list colour))))))
                      found)))
      (when (and page colours)
        (let ((index 0))
          (dolist (face '(spyglass-logo-1 spyglass-logo-2 spyglass-logo-3
                          spyglass-logo-4 spyglass-logo-5 spyglass-logo-6))
            (set-face face (nth (mod index (length colours)) colours) nil '("bold"))
            (setq index (+ index 1))))
        (set-face 'spyglass-dashboard-key page
                  (or (spyglass--colour 'builtin 0) (car colours)) '("bold"))
        (set-face 'spyglass-dashboard-heading
                  (or (spyglass--colour 'keyword 0) (car colours)) nil '("bold")))))
  (if (member spyglass-dashboard-buffer (all-buffer-names))
      (spyglass--dashboard-draw)))

(add-hook nil "enable-theme-functions" 'spyglass--dashboard-adapt)

(make-mode 'spyglass-dashboard-mode)

(defun spyglass--config-directory ()
  "The directory init.lisp is in: the parent of the folder of `lisp-path'
next to which an init.lisp is, the configuration's own lisp folder."
  (let ((found nil))
    (dolist (dir lisp-path)
      (let ((parent (file-name-directory (directory-file-name (expand-file-name dir)))))
        (if (and (not found) (file-exists-p (expand-file-name "init.lisp" parent)))
            (setq found parent))))
    (or found (file-name-directory (directory-file-name (car lisp-path))))))

(defun spyglass-dashboard-open-init ()
  "Open init.lisp, the configuration."
  (find-file-async (expand-file-name "init.lisp" (spyglass--config-directory))))

(defun spyglass--dashboard-recent-files ()
  "The recent files the start page lists."
  (let ((found nil) (files (recent-files)))
    (while (and files (< (length found) spyglass-dashboard-recent))
      (setq found (append found (list (car files))))
      (setq files (cdr files)))
    found))

(defun spyglass--frame-size ()
  "The frame's size, as (COLUMNS ROWS); 80 by 24 before it is known."
  (list (if (boundp 'frame-width) frame-width 80)
        (if (boundp 'frame-height) frame-height 24)))

(defun spyglass--centre (width)
  "The column a block WIDTH cells wide starts at, in the middle of the frame."
  (max 0 (floor (/ (- (car (spyglass--frame-size)) width) 2))))

(defun spyglass--dashboard-draw ()
  "Draw the start page, with the cursor on its first entry."
  (with-current-buffer spyglass-dashboard-buffer
    (lambda ()
      (set-buffer-read-only nil)
      (remove-overlays 'spyglass)
      (clear-buffer)
      (let* ((menu-width 46)
             (recent (spyglass--dashboard-recent-files))
             (height (+ (if spyglass-dashboard-logo (+ (length spyglass-dashboard-logo) 1) 0)
                        3 (length spyglass-dashboard-items) 1
                        (if recent (+ 2 (length recent)) 0) 2))
             (top (max 0 (floor (/ (- (nth 1 (spyglass--frame-size)) 3 height) 2))))
             (lines nil)
             (logo-width (apply 'max 1 (mapcar 'string-width spyglass-dashboard-logo)))
             (faces '(spyglass-logo-1 spyglass-logo-2 spyglass-logo-3
                      spyglass-logo-4 spyglass-logo-5 spyglass-logo-6))
             (left (spyglass--centre menu-width))
             (first-entry nil)
             (row 0)
             (targets nil))
        (dotimes (i top) (insert "\n") (setq row (+ row 1)))
        (let ((index 0))
          (dolist (line spyglass-dashboard-logo)
            (insert (spyglass--spaces (spyglass--centre logo-width)))
            (spyglass--emit line (nth (mod index (length faces)) faces))
            (insert "\n")
            (setq index (+ index 1))
            (setq row (+ row 1))))
        (insert "\n")
        (insert (spyglass--spaces (spyglass--centre (string-width spyglass-dashboard-tagline))))
        (spyglass--emit spyglass-dashboard-tagline 'spyglass-annotation)
        (insert "\n\n\n")
        (setq row (+ row 4))
        (dolist (item spyglass-dashboard-items)
          (let* ((key (nth 0 item))
                 (label (nth 1 item))
                 (command (nth 2 item))
                 (icon (if (eq spyglass-icons 'nerd) (nth 4 item) (nth 3 item)))
                 (binding (let ((keys (where-is command)))
                            (if keys (car keys) "")))
                 (binding (if (stringp binding) binding (format "%s" binding))))
            (insert (spyglass--spaces left))
            (unless first-entry (setq first-entry (point)))
            (setq targets (cons (cons (+ row 1) command) targets))
            (if spyglass-icons (progn (spyglass--emit icon 'spyglass-icon) (insert "  ")))
            (spyglass--emit (concat " " key " ") 'spyglass-dashboard-key)
            (insert "  ")
            (spyglass--emit label 'default)
            (insert (spyglass--spaces (- menu-width (if spyglass-icons 3 0) 5
                                         (string-width label) (string-width binding))))
            (spyglass--emit binding 'spyglass-hint)
            (insert "\n")
            (setq row (+ row 1))))
        (when recent
          (insert "\n")
          (insert (spyglass--spaces left))
          (spyglass--emit "Recent files" 'spyglass-dashboard-heading)
          (insert "\n")
          (setq row (+ row 2))
          (let ((digit 1))
            (dolist (path recent)
              (let* ((icon (spyglass-file-icon path))
                     (shown (spyglass--abbreviate path))
                     (room (- menu-width (if spyglass-icons 3 0) 5)))
                (insert (spyglass--spaces left))
                (if spyglass-icons
                    (progn (spyglass--emit (car icon) (cdr icon)) (insert "  ")))
                (spyglass--emit (format " %d " digit) 'spyglass-dashboard-key)
                (insert "  ")
                (insert (if (> (string-width shown) room)
                            (concat "…" (spyglass--take-end shown (- room 1)))
                            shown))
                (insert "\n")
                (setq targets (cons (cons (+ row 1) path) targets))
                (setq row (+ row 1))
                (setq digit (+ digit 1))))))
        (insert "\n")
        (let ((footer (format "%d modules · %d plugin%s · %s"
                              (length (features)) (length (plugins))
                              (if (= (length (plugins)) 1) "" "s")
                              (if current-theme (concat "theme " current-theme) "no theme"))))
          (insert (spyglass--spaces (spyglass--centre (string-width footer))))
          (spyglass--emit footer 'spyglass-counter))
        (buffer-put 'spyglass--targets targets)
        (set-buffer-modified-p nil)
        (set-buffer-read-only t)
        (if first-entry (goto-char first-entry))))))

(defun spyglass--dashboard-run (target)
  "Do what TARGET, a command or a file's path, on the start page stands for."
  (cond ((null target) (message "Nothing on this line"))
        ((stringp target) (find-file-async target))
        (t (funcall target))))

(defcommand spyglass-dashboard-choose () nil
  "Run what the line of the start page the cursor is on stands for."
  (spyglass--dashboard-run
   (cdr (assoc (line-number-at-point) (buffer-get 'spyglass--targets)))))

(defcommand spyglass-dashboard-next () nil
  "Go to the next entry of the start page."
  (let ((here (line-number-at-point))
        (best nil))
    (dolist (target (buffer-get 'spyglass--targets))
      (if (and (> (car target) here) (or (null best) (< (car target) best)))
          (setq best (car target))))
    (when best (goto-line best) (spyglass--dashboard-to-entry))))

(defcommand spyglass-dashboard-previous () nil
  "Go to the entry of the start page before this one."
  (let ((here (line-number-at-point))
        (best nil))
    (dolist (target (buffer-get 'spyglass--targets))
      (if (and (< (car target) here) (or (null best) (> (car target) best)))
          (setq best (car target))))
    (when best (goto-line best) (spyglass--dashboard-to-entry))))

(defun spyglass--dashboard-to-entry ()
  "Put the cursor where the entries of the start page begin on its line."
  (goto-line (line-number-at-point))
  (let ((left (spyglass--centre 46)))
    (forward-char left)))

(defcommand spyglass-dashboard () nil
  "Show the start page: the menu of the pickers and the files opened last."
  (unless (member spyglass-dashboard-buffer (all-buffer-names))
    (buffer-create spyglass-dashboard-buffer :mode 'spyglass-dashboard-mode :role 'view))
  (switch-to-buffer spyglass-dashboard-buffer)
  (spyglass--dashboard-draw))

(defun spyglass--dashboard-key (key target)
  "Bind KEY on the start page to TARGET."
  (define-key 'spyglass-dashboard-mode key
              (list 'spyglass--dashboard-run (list 'quote target))))

(defun spyglass--dashboard-keys ()
  "Give the start page the keys of its menu."
  (dolist (item spyglass-dashboard-items)
    (spyglass--dashboard-key (nth 0 item) (nth 2 item)))
  (dotimes (i 9)
    (let ((digit (+ i 1)))
      (define-key 'spyglass-dashboard-mode (number-to-string digit)
                  (list 'spyglass--dashboard-run
                        (list 'nth i (list 'spyglass--dashboard-recent-files)))))))

(spyglass--dashboard-keys)
(dolist (binding '(("<ret>" spyglass-dashboard-choose)
                   ("n" spyglass-dashboard-next) ("<down>" spyglass-dashboard-next)
                   ("C-n" spyglass-dashboard-next) ("j" spyglass-dashboard-next)
                   ("p" spyglass-dashboard-previous) ("<up>" spyglass-dashboard-previous)
                   ("C-p" spyglass-dashboard-previous) ("k" spyglass-dashboard-previous)
                   ("g" spyglass-dashboard)))
  (define-key 'spyglass-dashboard-mode (car binding) (nth 1 binding)))

(defun spyglass--dashboard-resized (width height)
  "Draw the start page again in the middle of the frame's new size."
  (if (member spyglass-dashboard-buffer (all-buffer-names))
      (spyglass--dashboard-draw)))

(add-hook nil "window-size-change-functions" 'spyglass--dashboard-resized)

(defun spyglass--dashboard-startup ()
  "Show the start page when the editor started with no file to open, on the
*scratch* it would have shown."
  (when (and (null startup-files) (equal (current-buffer) "*scratch*"))
    (spyglass-dashboard)
    ;; Drawn again once the frame is there, in its middle.
    (run-with-idle-timer 0.05 nil 'spyglass--dashboard-redraw)))

(defun spyglass--dashboard-redraw ()
  "Draw the start page again, when it is there."
  (if (member spyglass-dashboard-buffer (all-buffer-names))
      (spyglass--dashboard-draw)))

(defun spyglass-dashboard-at-startup ()
  "Show the start page whenever the editor starts with no file to open."
  (add-hook nil "editor-startup-hook" 'spyglass--dashboard-startup))

(spyglass--dashboard-adapt)

(provide 'spyglass-dashboard)
