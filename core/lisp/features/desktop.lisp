;;; desktop --- named, explicit saved workspaces.
;;; User manual: the `session' page.
;;; Design: `doc/architettura-editor.typ, <memoria>`.

(require 'commands)
(require 'debug)

(defvar desktop-include-remote t
  "Include remote files when saving and reconnect to them when restoring.")
(defvar desktop-include-temporary nil
  "Remember names of non-file buffers and reuse them if still present.
Never save their text or launch a process.")
(defvar desktop--name nil "Name of the desktop most recently applied.")
(defvar desktop--queue nil "Files being opened, starting with the current request.")
(defvar desktop--later nil "Paths to open once the visible views are ready.")
(defvar desktop--failed nil "Files which could not be restored.")
(defvar desktop--generation 0 "Serial number used to ignore obsolete callbacks.")
(defvar desktop--protected nil "Desktop names protected from exit hooks after an unsuccessful read.")
(defvar desktop--exiting nil "Whether exit hooks are running.")

(defun desktop--prompt (action)
  "Complete desktop names for ACTION, allowing a new one when saving."
  (minibuffer-read (if (eq action 'desktop-read) "Read desktop: " "Save desktop: ")
    action (lambda (input) (fuzzy-filter input (desktop--names))) nil
    :require-match (eq action 'desktop-read)))

(defun desktop--protect (name)
  "Prevent an automatic save of NAME until the user applies or saves it."
  (unless (member name desktop--protected)
    (setq desktop--protected (cons name desktop--protected))))

(defun desktop--unprotect (name)
  "Permit saving NAME at exit."
  (let ((kept nil))
    (dolist (item desktop--protected)
      (unless (equal item name) (setq kept (cons item kept))))
    (setq desktop--protected kept)))

(defcommand desktop-save (&optional name) ("P")
  "Write the current desktop to NAME, defaulting to default.
With a prefix ask for a name. May be used on kill-editor-hook."
  (cond ((null name) (desktop-save "default"))
        ((not (stringp name)) (desktop--prompt 'desktop-save))
        ((and desktop--exiting (member name desktop--protected)) nil)
        (t (desktop--store name)
           (desktop--unprotect name)
           (message "Saved desktop %s" name)
           t)))

(defcommand desktop-status () nil
  "Show which desktop was restored and how many files are pending or unavailable."
  (message "Desktop %s: %d pending, %d unavailable%s"
           (or desktop--name "none")
           (+ (length desktop--queue) (length desktop--later))
           (length desktop--failed)
           (if desktop--failed (concat "  " (string-join desktop--failed ", ")) "")))

(defun desktop--finish (generation path buffer)
  "Fill remaining views for PATH and continue if GENERATION is still current."
  (when (= generation desktop--generation)
    (if buffer
        (desktop--resolve path buffer)
        (setq desktop--failed (cons path desktop--failed)))
    (setq desktop--queue (cdr desktop--queue))
    (desktop--next generation)))

(defun desktop--next (generation)
  "Open one file at a time in GENERATION, deferring hidden files until idle."
  (when (= generation desktop--generation)
    (cond (desktop--queue
           (let ((path (car desktop--queue)))
             (unless (desktop--open path (lambda (buffer)
                                           (desktop--finish generation path buffer)))
               (run-with-idle-timer 0 nil 'desktop--finish generation path nil))))
          (desktop--later
           (setq desktop--queue desktop--later)
           (setq desktop--later nil)
           (run-with-idle-timer 0.1 nil 'desktop--next generation))
          (t (desktop-status)))))

(defcommand desktop-retry () nil
  "Retry the unavailable files of the restored desktop."
  (cond (desktop--queue (message "Restore still in progress"))
        (desktop--failed
         (setq desktop--queue (reverse desktop--failed))
         (setq desktop--failed nil)
         (desktop--next desktop--generation))
        (t (message "No unavailable files"))))

(defun desktop--restore (name data)
  "Install NAME's validated DATA and begin filling its windows."
  (let ((paths (desktop--apply data)))
    (setq desktop--generation (+ 1 desktop--generation))
    (setq desktop--name (or name "M3"))
    (setq desktop--failed nil)
    (setq desktop--queue (car paths))
    (setq desktop--later (nth 1 paths))
    (desktop--unprotect name)
    (desktop--next desktop--generation)
    t))

(defun desktop--read (name)
  "Check NAME before asking to change the current layout."
  (desktop--protect name)
  (let ((data (desktop--load name)))
    (cond ((null data)
           (desktop--unprotect name)
           (message "No saved desktop %s" name)
           nil)
          ((desktop--busy-p)
           (y-or-n (format "Replace current windows and tabs with %s?" (or name "M3 tabs"))
                   (lambda () (desktop--restore name data))))
          (t (desktop--restore name data)))))

(defcommand desktop-read (&optional name) ("P")
  "Read desktop NAME, defaulting to default. With a prefix ask for its name.
Ask before replacing an existing workspace. Keep modified buffers open."
  (cond ((null name) (desktop--read "default"))
        ((stringp name) (desktop--read name))
        (t (desktop--prompt 'desktop-read))))

(defcommand desktop-import-tabs () nil
  "Restore the names and data of tabs saved by the previous session format."
  (desktop--read nil))

(provide 'desktop)
