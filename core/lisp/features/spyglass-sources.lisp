;;; spyglass-sources --- the pickers spyglass ships.
;;;
;;; Files of the project, buffers, recent files, commands, the lines of this
;;; buffer, its definitions, themes with a live preview, the help, the manual
;;; pages, and a picker of pickers.
;;; User manual: the `spyglass' page.
;;; Design: `doc/architettura-editor.typ, <mod-spyglass>`.

(require 'spyglass-core)
(require 'project)
(require 'recent-files)
(require 'theme)
(require 'help)
(require 'manpage)
(require 'code-inspection)

(defun spyglass--abbreviate (path)
  "PATH with the home directory written ~."
  (let ((home (getenv "HOME")))
    (if (and home (not (string= home "")) (string-prefix-p home path))
        (concat "~" (substring path (length home)))
        path)))

;; ---------------------------------------------------------------------------
;; Files
;; ---------------------------------------------------------------------------

(setq spyglass--files-root nil)

(defun spyglass--files-root ()
  "Where the files are looked for: the current project's root, or else the
directory of the current buffer."
  (let ((root (project-root)))
    (file-name-as-directory
     (if (stringp root) root (expand-file-name (or (buffer-directory) (pwd)))))))

(defun spyglass--files-poll ()
  "While the files of the root are still being listed, show those found so
far, and look again soon."
  (when (and spyglass--active (eq (spyglass--opt :items) spyglass--files-items))
    (spyglass-refresh)
    (if (eq (car (project--index spyglass--files-root)) 'walking)
        (run-with-idle-timer 0.3 nil 'spyglass--files-poll))))

(setq spyglass--files-items
      (lambda ()
        (setq spyglass--files-root (spyglass--files-root))
        (let ((index (project--index spyglass--files-root)))
          (if (eq (car index) 'walking)
              (run-with-idle-timer 0.3 nil 'spyglass--files-poll))
          (nth 1 index))))

(spyglass-define-source 'files
  :opens t
  :title "Find Files"
  :items spyglass--files-items
  :truncate 'left
  :icon 'spyglass-file-icon
  :preview (lambda (path) (list 'file (expand-file-name path spyglass--files-root)))
  :action (lambda (path how)
            (spyglass-open-file (expand-file-name path spyglass--files-root) nil how))
  :empty "No files match")

(defcommand spyglass-find-files () nil
  "Choose a file of the current project, or of this buffer's directory when
it is in none, by any part of its path, in a picker with a preview."
  (spyglass-pick 'files))

;; ---------------------------------------------------------------------------
;; Recent files
;; ---------------------------------------------------------------------------

(spyglass-define-source 'recent
  :opens t
  :title "Recent Files"
  :items (lambda ()
           (mapcar (lambda (path) (cons (spyglass--abbreviate path) path))
                   (recent-files)))
  :truncate 'left
  :icon (lambda (item) (spyglass-file-icon (cdr item)))
  :annotate (lambda (item) (if (get-file-buffer (cdr item)) "open" ""))
  :preview (lambda (item) (list 'file (cdr item)))
  :action (lambda (item how) (spyglass-open-file (cdr item) nil how))
  :empty "No recent files")

(defcommand spyglass-recent-files () nil
  "Choose a file opened before, in a picker with a preview."
  (spyglass-pick 'recent))

;; ---------------------------------------------------------------------------
;; Buffers
;; ---------------------------------------------------------------------------

(defun spyglass--buffer-icon (name)
  "The icon of the buffer NAME: its file's, or one for a special buffer."
  (let ((file (buffer-file-name name)))
    (cond (file (spyglass-file-icon file))
          ((string-prefix-p "*" name) (spyglass-icon "✱" "" 'spyglass-icon-special))
          (t (spyglass-icon "•" "" 'spyglass-icon)))))

(defun spyglass--buffer-note (name)
  "What the list says of the buffer NAME: modified, its mode."
  (let ((mode (major-mode name)))
    (concat (if (buffer-modified-p name) "● " "")
            (if mode (spyglass-mode-name mode) ""))))

(spyglass-define-source 'buffers
  :opens t
  :title "Buffers"
  :items (lambda ()
           (let ((here (current-buffer))
                 (names (listed-buffer-names)))
             ;; The buffer one came from last, as C-x b offers it first.
             (append (let ((kept nil))
                       (dolist (name names)
                         (unless (equal name here) (setq kept (cons name kept))))
                       (reverse kept))
                     (if (member here names) (list here) nil))))
  :icon 'spyglass--buffer-icon
  :annotate 'spyglass--buffer-note
  :preview (lambda (name) (list 'buffer name))
  :action (lambda (name how) (spyglass-open-buffer name nil how)))

(defcommand spyglass-buffers () nil
  "Choose a buffer in a picker, with its text in the preview."
  (spyglass-pick 'buffers))

;; ---------------------------------------------------------------------------
;; The lines of this buffer
;; ---------------------------------------------------------------------------

(spyglass-define-source 'lines
  :opens t
  :title "Lines"
  :items (lambda ()
           (let ((number 0) (found nil))
             (dolist (line (split-string (buffer-string) "\n"))
               (setq number (+ number 1))
               (let ((text (string-trim line)))
                 (unless (string= text "")
                   (setq found (cons (cons text number) found)))))
             (reverse found)))
  :annotate (lambda (item) (format "%d" (cdr item)))
  :preview (lambda (item) (list 'buffer (spyglass-origin) (cdr item)))
  :action (lambda (item how) (spyglass-open-buffer (spyglass-origin) (cdr item) how))
  :empty "No line matches")

(defcommand spyglass-lines () nil
  "Go to a line of this buffer, chosen by any part of its text."
  (spyglass-pick 'lines))

;; ---------------------------------------------------------------------------
;; The definitions of this buffer
;; ---------------------------------------------------------------------------

(spyglass-define-source 'definitions
  :opens t
  :title "Definitions"
  :items (lambda ()
           (mapcar (lambda (entry)
                     (cons (nth 1 entry)
                           (cons (nth 2 entry) (car (position-to-line-column (nth 2 entry))))))
                   (or (code-inspection--index) nil)))
  :icon (lambda (item) (spyglass-icon "ƒ" "" 'spyglass-icon-lisp))
  :annotate (lambda (item) (format "%d" (cdr (cdr item))))
  :preview (lambda (item) (list 'buffer (spyglass-origin) (cdr (cdr item))))
  :action (lambda (item how)
            (spyglass-open-buffer (spyglass-origin) nil how)
            (goto-char (car (cdr item))))
  :empty "No definitions here")

(defcommand spyglass-definitions () nil
  "Go to a definition of this buffer, with its text in the preview."
  (spyglass-pick 'definitions))

;; ---------------------------------------------------------------------------
;; Commands
;; ---------------------------------------------------------------------------

(spyglass-define-source 'commands
  :title "Commands"
  :items (lambda ()
           (mapcar (lambda (entry) (if (consp entry) entry (cons entry "")))
                   (command-shortcuts (all-commands))))
  :icon (lambda (item) (spyglass-icon "›" "" 'spyglass-icon-script))
  :annotate (lambda (item) (cdr item))
  :preview (lambda (item)
             (list 'text (string-join (help--function-lines (car item)) "\n") nil (car item)))
  :action (lambda (item how) (execute-extended-command (car item) spyglass--command-prefix)))

(setq spyglass--command-prefix nil) ; the prefix argument typed before the picker

(defcommand spyglass-commands (&optional prefix) ("P")
  "Run a command chosen in a picker, its keys beside it and its
documentation in the preview. A prefix argument typed before is the
command's, as with M-x."
  (setq spyglass--command-prefix prefix)
  (spyglass-pick 'commands))

;; ---------------------------------------------------------------------------
;; Help
;; ---------------------------------------------------------------------------

(defun spyglass--help-items (kinds)
  "The functions and the variables, as KINDS lists them, each as (NAME . KIND)."
  (append (if (memq 'function kinds)
              (mapcar (lambda (name) (cons name 'function)) (all-functions))
              nil)
          (if (memq 'variable kinds)
              (mapcar (lambda (name) (cons name 'variable)) (all-variables))
              nil)))

(defun spyglass--define-help (name title kinds)
  "Define the source NAME, called TITLE, of the help pages of KINDS."
  (spyglass-define-source name
    :title title
    :items (lambda () (spyglass--help-items kinds))
    :icon (lambda (item)
            (if (eq (cdr item) 'function)
                (spyglass-icon "ƒ" "" 'spyglass-icon-lisp)
                (spyglass-icon "ν" "" 'spyglass-icon-config)))
    :annotate (lambda (item) (if (cdr kinds) (symbol-name (cdr item)) ""))
    :preview (lambda (item)
               (list 'text
                     (string-join (if (eq (cdr item) 'function)
                                      (help--function-lines (car item))
                                      (help--variable-lines (car item)))
                                  "\n")
                     nil (car item)))
    :action (lambda (item how)
              (if (eq (cdr item) 'function)
                  (help-function (car item))
                  (help-variable (car item))))))

(spyglass--define-help 'help "Help" '(function variable))
(spyglass--define-help 'functions "Functions" '(function))
(spyglass--define-help 'variables "Variables" '(variable))

(defcommand spyglass-help () nil
  "Describe a function or a variable chosen in a picker, its page in the
preview."
  (spyglass-pick 'help))

(defcommand spyglass-describe-function () nil
  "Describe a function chosen in a picker, its page in the preview."
  (spyglass-pick 'functions))

(defcommand spyglass-describe-variable () nil
  "Describe a variable chosen in a picker, its page in the preview."
  (spyglass-pick 'variables))

;; ---------------------------------------------------------------------------
;; Manual pages
;; ---------------------------------------------------------------------------

(spyglass-define-source 'manuals
  :opens t
  :title "Manual"
  :items (lambda () (manpage--rsedit-index))
  :icon (lambda (item) (spyglass-icon "¶" "" 'spyglass-icon-text))
  :preview (lambda (item) (list 'file (cdr item)))
  :action (lambda (item how) (spyglass--place how) (manpage (car item))))

(defcommand spyglass-manuals () nil
  "Read a page of the editor's manual, chosen in a picker."
  (spyglass-pick 'manuals))

;; ---------------------------------------------------------------------------
;; Themes, tried as the selection moves
;; ---------------------------------------------------------------------------

(defconst spyglass-theme-sample
  "/// A sample, drawn in the theme selected.
fn main() {
    let names = vec![\"rust\", \"lisp\", \"zig\"];
    for (i, name) in names.iter().enumerate() {
        // Every third one is loud.
        if i % 3 == 0 {
            println!(\"{}: {}\", i, name.to_uppercase());
        }
    }
}

#[derive(Debug, Clone)]
struct Point { x: f64, y: f64 }

impl Point {
    pub fn norm(&self) -> f64 {
        (self.x * self.x + self.y * self.y).sqrt()
    }
}"
  "What the preview of a theme shows, in Rust.")

(setq spyglass--theme-saved nil)

(defun spyglass--theme-save ()
  "Keep every face as it is, for a cancelled choice to put back."
  (unless spyglass--theme-saved
    (setq spyglass--theme-saved
          (list current-theme
                (mapcar (lambda (face)
                          (let ((style (face-style face)))
                            (list face (car style) (nth 1 style) (cdr (cdr style)))))
                        (list-faces))))))

(defun spyglass--theme-try (name)
  "Draw the editor in the theme NAME until the choice is made."
  (when name
    (spyglass--theme-save)
    (let ((faces (theme--faces name)))
      (when faces
        (theme--apply faces)
        (spyglass-adapt-faces name)))))

(defun spyglass--theme-restore ()
  "Put back the faces as they were before the picker tried any."
  (when spyglass--theme-saved
    (theme--apply (nth 1 spyglass--theme-saved))
    (setq spyglass--selected-faces nil)
    (setq spyglass--theme-saved nil)))

(spyglass-define-source 'themes
  :title "Themes"
  :items (lambda ()
           (let ((names (available-themes)))
             ;; The theme in force first, so that the picker opens on it.
             (if (and current-theme (member current-theme names))
                 (cons current-theme
                       (let ((kept nil))
                         (dolist (name names)
                           (unless (string= name current-theme) (setq kept (cons name kept))))
                         (reverse kept)))
                 names)))
  :icon (lambda (name) (spyglass-icon "◐" "" 'spyglass-icon-media))
  :annotate (lambda (name) (if (and current-theme (string= name current-theme)) "in force" ""))
  :preview (lambda (name)
             (list 'text spyglass-theme-sample (auto-mode-for "sample.rs") name))
  :on-move 'spyglass--theme-try
  :on-cancel 'spyglass--theme-restore
  :action (lambda (name how)
            (setq spyglass--theme-saved nil)
            (select-theme name)))

(defcommand spyglass-themes () nil
  "Choose a theme in a picker, the editor drawn in each as it is selected;
Escape puts back the one there was."
  (spyglass-pick 'themes))

;; ---------------------------------------------------------------------------
;; The pickers themselves
;; ---------------------------------------------------------------------------

(defvar spyglass-builtin-pickers
  '(("Find files" spyglass-find-files "files of the project")
    ("Recent files" spyglass-recent-files "files opened before")
    ("Buffers" spyglass-buffers "open buffers")
    ("Lines" spyglass-lines "lines of this buffer")
    ("Definitions" spyglass-definitions "definitions of this buffer")
    ("Commands" spyglass-commands "every command")
    ("Help" spyglass-help "functions and variables")
    ("Manual" spyglass-manuals "pages of the manual")
    ("Themes" spyglass-themes "try the themes"))
  "What `spyglass' offers, as (LABEL COMMAND DESCRIPTION).")

(spyglass-define-source 'pickers
  :title "Spyglass"
  :items (lambda () (mapcar (lambda (row) (cons (car row) (cdr row))) spyglass-builtin-pickers))
  :icon (lambda (item) (spyglass-icon "◎" "" 'spyglass-icon))
  :annotate (lambda (item) (nth 2 item))
  :preview (lambda (item)
             (list 'text (string-join (help--function-lines (symbol-name (nth 1 item))) "\n")
                   nil (symbol-name (nth 1 item))))
  :action (lambda (item how)
            ;; After this picker has closed, from the buffer it came from.
            (run-with-idle-timer 0 nil (nth 1 item))))

(defcommand spyglass () nil
  "Choose one of the pickers spyglass ships, in a picker."
  (spyglass-pick 'pickers))

;; ---------------------------------------------------------------------------
;; Keys
;; ---------------------------------------------------------------------------

(make-keymap 'spyglass-map)
(dolist (binding '(("f" spyglass-find-files) ("r" spyglass-recent-files)
                   ("b" spyglass-buffers) ("l" spyglass-lines)
                   ("d" spyglass-definitions) ("x" spyglass-commands)
                   ("h" spyglass-help) ("m" spyglass-manuals)
                   ("t" spyglass-themes) ("s" spyglass)))
  (define-map-key 'spyglass-map (car binding) (nth 1 binding)))

(defvar spyglass-prefix "C-c f"
  "The key the pickers are under: C-c f f finds a file, C-c f b a buffer, and
so on; C-c f s offers them all. `spyglass-setup-keys' binds it.")

(defun spyglass-setup-keys (&optional prefix)
  "Put the pickers under PREFIX, `spyglass-prefix' by default."
  (define-prefix nil (or prefix spyglass-prefix) 'spyglass-map))

(log "spyglass-sources loaded")
(provide 'spyglass-sources)
