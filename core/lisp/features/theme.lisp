;;; theme --- choosing how faces are drawn.
;;;
;;; C-c t lists the themes installed, and Return applies one; `select-theme'
;;; does the same from init.lisp. User manual: the `themes' page.
;;; Design: `doc/architettura-editor.typ, <mod-theme>`.

(require 'commands)
(require 'debug)

(make-mode 'theme-list-mode)

(defconst theme-list-buffer-name "*Themes*"
  "The buffer the list of themes is shown in.")

(defconst theme-suffix "-theme"
  "What follows a theme's name in the symbol its file puts the faces on:
monochrome.lisp puts them on monochrome-theme.")

(defvar current-theme nil
  "The theme in force, by name, or nil when there is none. `select-theme' and
`reset-theme' set it.")

;; ---------------------------------------------------------------------------
;; What is installed
;; ---------------------------------------------------------------------------

(defun theme--directories ()
  "The directories of `theme-path' that are there, in its order."
  (let ((found nil))
    (mapc (lambda (directory)
            (if (and (stringp directory) (file-directory-p directory))
                (setq found (cons directory found))))
          (if (boundp 'theme-path) theme-path nil))
    (reverse found)))

(defun theme--file (name)
  "The file of the theme called NAME: the first in `theme-path', or nil."
  (let ((found nil))
    (mapc (lambda (directory)
            (let ((file (concat (file-name-as-directory directory) name ".lisp")))
              (if (and (null found) (file-exists-p file))
                  (setq found file))))
          (theme--directories))
    found))

(defun theme--name-of (file)
  "The theme name a file is called, or nil if it is not a theme file."
  (let ((name (file-name-nondirectory file)))
    (if (string-match "^(.+)\\.lisp$" name)
        (match-string 1 name)
        nil)))

;; Read from the directories: listing the themes loads none of them.
(defun available-themes ()
  "The names of the themes in `theme-path', sorted, each once."
  (let ((names nil) (unique nil))
    (dolist (directory (theme--directories))
      (dolist (file (list-dir directory))
        (let ((name (theme--name-of file)))
          (when name (setq names (cons name names))))))
    (dolist (name (sort names 'string<))
      (unless (equal name (car unique)) (setq unique (cons name unique))))
    (reverse unique)))

(defun theme--symbol (name)
  "The symbol a theme called NAME defines."
  (intern (concat name theme-suffix)))

;; nil both for a theme that is not there and for one whose file defines
;; nothing: once applied, the two cannot be told apart.
(defun theme--faces (name)
  "The face list of the theme called NAME, loading its file if need be, or nil."
  (let ((faces (get (theme--symbol name) 'faces)))
    (if faces
        faces
        (let ((file (theme--file name)))
          (if (null file)
              nil
              (progn
                ;; Read directly: `eval-file' looks in `lisp-path'.
                (let ((text (read-file-to-string file)))
                  (if text (eval-string text)))
                (get (theme--symbol name) 'faces)))))))

;; ---------------------------------------------------------------------------
;; Applying one
;; ---------------------------------------------------------------------------

(define-hook "enable-theme-functions"
  "Run once a theme has been applied by `select-theme', with its name: the
moment to adjust what a module draws in colours of its own."
  :arguments '(theme)
  :scope 'global)

(defvar theme--saved-faces nil
  "Face styles before preview, including customisations outside a theme.")

(defun theme--apply (faces)
  "Draw FACES without committing a selection or running its hooks."
  (reset-faces)
  (dolist (entry faces)
    (set-face (nth 0 entry) (nth 1 entry) (nth 2 entry) (nth 3 entry))))

(defun theme--restore ()
  "Leave preview, restoring even faces changed by a user's init file."
  (when theme--saved-faces
    (theme--apply theme--saved-faces)
    (setq theme--saved-faces nil)))

(defun theme--check-buffer ()
  "A preview only lasts while the list has focus."
  (when (and theme--saved-faces (not (equal (current-buffer) theme-list-buffer-name)))
    (theme--restore)))

(add-hook nil "post-command-hook" 'theme--check-buffer)
(add-hook 'theme-list-mode "before-close-hook" 'theme--restore)

(defun select-theme (name)
  "Make the editor look like the theme called NAME, a symbol or a string, and
return t; nil, with a message, when there is no such theme. Every face is put
back with `reset-faces' first, so that nothing of the theme before is left."
  (let* ((name (if (stringp name) name (symbol-name name)))
         (faces (theme--faces name)))
    (if (null faces)
        (progn (message "No theme called %s" name) nil)
        (progn
          (theme--apply faces)
          (setq theme--saved-faces nil)
          (setq current-theme name)
          (message "Theme %s" name)
          (run-hook-with-args "enable-theme-functions" name)
          t))))

(defcommand reset-theme () nil
  "Take the theme away: put the faces back with `reset-faces'."
  (reset-faces)
  (setq theme--saved-faces nil)
  (setq current-theme nil)
  (message "Default appearance"))

;; ---------------------------------------------------------------------------
;; Choosing one
;; ---------------------------------------------------------------------------

(defconst theme-list-name-column 2
  "The column a theme's name begins at in the list of themes, after the mark
and a space.")

(defun theme-list--draw ()
  "Fill the listing with one theme per line, marking the one in force."
  (set-buffer-read-only nil)
  (clear-buffer)
  (let ((themes (available-themes)))
    (if (null themes)
        (insert "No themes installed")
        (mapc (lambda (name)
                (insert (if (and current-theme (string= name current-theme)) "* " "  ")
                        name "\n"))
              themes)))
  ;; Written by the listing, not by you: nothing to save.
  (set-buffer-modified-p nil)
  (set-buffer-read-only t))

;; Read off the screen, as in dired and the buffer list.
(defun theme-list--name-here ()
  "The theme named on the cursor's line, or nil."
  (let ((line (current-line)))
    (if (<= (length line) theme-list-name-column)
        nil
        (let ((name (substring line theme-list-name-column)))
          (if (member name (available-themes)) name nil)))))

(defcommand theme-list-preview () nil
  "Try the theme at point until Return commits it or the list is left."
  (let ((name (theme-list--name-here)))
    (if (null name)
        (theme--restore)
        (condition-case err
            (progn
              (unless theme--saved-faces
                (setq theme--saved-faces
                      (mapcar (lambda (face)
                                (let ((style (face-style face)))
                                  (list face (car style) (nth 1 style) (cdr (cdr style)))))
                              (list-faces))))
              (let ((faces (theme--faces name)))
                (if faces
                    (progn (theme--apply faces)
                           (message "Preview %s   RET apply   ESC cancel" name))
                    (progn (theme--restore) (message "No theme called %s" name)))))
          (error (theme--restore) (message "Cannot preview %s: %s" name err))))))

(defcommand theme-list-quit () nil
  "Close the list and discard any unconfirmed preview."
  (theme--restore)
  (close-buffer theme-list-buffer-name))

(defcommand theme-list () nil
  "Show the themes installed, the one in force marked with a *, for Return to
apply one."
  (theme--restore)
  (buffer-create theme-list-buffer-name :mode 'theme-list-mode :role 'view)
  (switch-to-buffer theme-list-buffer-name)
  (theme-list--draw)
  (goto-line 1)
  (message "n/p preview   RET apply   ESC cancel"))

(defcommand theme-list-select () nil
  "Apply the theme on the cursor's line."
  (let ((name (theme-list--name-here)))
    (if (null name)
        (message "No theme on this line")
        (if (select-theme name)
            ;; Redrawn, so that the mark moves to the line chosen.
            (let ((here (line-number-at-point)))
              (theme-list--draw)
              (goto-line here))))))

(defcommand theme-list-refresh () nil
  "Read the themes installed again, keeping the cursor where it is."
  (theme--restore)
  (let ((here (line-number-at-point)))
    (theme-list--draw)
    (goto-line here)))

(define-key nil "C-c t" 'theme-list)
(define-key 'theme-list-mode "<ret>" 'theme-list-select)
;; A double click on a line chooses it, as Return does: the `mouse' page.
(put 'theme-list-mode 'double-click-command 'theme-list-select)
(define-key 'theme-list-mode "g" 'theme-list-refresh)
(dolist (key '("n" "<down>" "C-n"))
  (define-key 'theme-list-mode key '(progn (next-line) (theme-list-preview))))
(dolist (key '("p" "<up>" "C-p"))
  (define-key 'theme-list-mode key '(progn (previous-line) (theme-list-preview))))
(define-key 'theme-list-mode "<space>" 'theme-list-preview)
(dolist (key '("q" "<esc>" "C-g"))
  (define-key 'theme-list-mode key 'theme-list-quit))

;; The Themes menu, on the bar of the list: the `menus' page.
(menu-bar-add '("Themes" "Apply") 'theme-list-select nil :mode 'theme-list-mode)
(menu-bar-add '("Themes" "Refresh") 'theme-list-refresh nil :mode 'theme-list-mode)
(menu-bar-add '("Themes" "No Theme") 'reset-theme nil :mode 'theme-list-mode)
(menu-bar-add '("Themes" "--close") nil nil :mode 'theme-list-mode)
(menu-bar-add '("Themes" "Close") 'theme-list-quit nil
              :mode 'theme-list-mode)

;; The mark on the theme in force.
(add-syntax-rule 'theme-list-mode "^\\* (.*)$" 'keyword 1)

(log "theme loaded")
(provide 'theme)
