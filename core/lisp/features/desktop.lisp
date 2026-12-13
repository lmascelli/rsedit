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
(defvar desktop--header "rsedit-desktop 1" "Format of the desktop files this module reads.")

(defun desktop--allowed (path)
  "Whether to include PATH in a saved or restored desktop."
  (or desktop-include-remote (not (file-remote-p path))))

(defun desktop--tree (tree)
  "Replace excluded leaves of the checked TREE without changing its splits."
  (let ((kind (car tree)))
    (cond ((or (equal kind "rows") (equal kind "cols"))
           (list kind (nth 1 tree) (nth 2 tree)
                 (desktop--tree (nth 3 tree)) (desktop--tree (nth 4 tree))))
          ((if (equal kind "file")
               (desktop--allowed (nth 1 tree))
               desktop-include-temporary)
           tree)
          (t (list "buffer" "*scratch*" (nth 2 tree) (nth 3 tree)
                   (nth 4 tree) (nth 5 tree) nil)))))

(defun desktop--tabs (tabs)
  "Apply the current exclusions to TABS, preserving their metadata."
  (mapcar (lambda (row)
            (list (car row) (nth 1 row) (nth 2 row) (desktop--tree (nth 3 row))))
          tabs))

(defun desktop--files ()
  "Return a map of all files currently visited, including hidden buffers."
  (let ((files (make-map)))
    (dolist (name (all-buffer-names))
      (let ((path (buffer-file-name name)))
        (when path (setq files (map-insert files path t)))))
    files))

(defun desktop--check (data)
  "Check the entire desktop DATA before asking for confirmation or saving."
  (unless (and (consp data) (consp (cdr data)) (null (cdr (cdr data)))
               (tab-state-valid-p (car data)))
    (signal 'error (list "Invalid desktop data")))
  (let ((files (nth 1 data)))
    (while (consp files)
      (unless (and (stringp (car files)) (file-name-absolute-p (car files)))
        (signal 'error (list "Invalid desktop file name")))
      (setq files (cdr files)))
    (when files (signal 'error (list "Invalid desktop file list"))))
  data)

(defun desktop--store (name)
  "Write NAME including requests still pending when the user saves."
  (let ((files (desktop--files)) (paths nil))
    (dolist (queue (list desktop--queue desktop--later desktop--failed))
      (dolist (path queue) (setq files (map-insert files path t))))
    (dolist (path (map-keys files))
      (when (desktop--allowed path) (setq paths (cons path paths))))
    (state-file-write "desktops" name desktop--header
      (desktop--check (list (desktop--tabs (tab-state-get)) (reverse paths))))))

(defun desktop--legacy ()
  "Convert old session rows to tabs with a single scratch window."
  (let ((tabs (session-value 'tabs)))
    (unless tabs (signal 'error (list "No saved M3 tabs")))
    (list (mapcar (lambda (row)
                    (unless (= (length row) 3)
                      (signal 'error (list "Invalid M3 tab")))
                    (append row (list (list "buffer" "*scratch*" 0 0 0 t nil))))
                  tabs)
          nil)))

(defun desktop--load (name)
  "Read NAME, or legacy session data for nil, without evaluating it."
  (if name
      (let ((file (state-file-read "desktops" name)))
        (when file
          (unless (equal (car file) desktop--header)
            (signal 'error (list "Unsupported desktop version")))
          (desktop--check (nth 1 file))))
      (desktop--check (desktop--legacy))))

(defun desktop--busy-p ()
  "Whether replacing the current layout needs confirmation."
  (or (not (equal (current-buffer) "*scratch*"))
      (buffer-modified-p) (buffer-file-name) (> (point-max) 0)
      (not (= (length (window-list)) 1))
      (not (= (length (tab-list)) 1))
      (not (equal (tab-name) "1"))
      (nth 2 (car (tab-state-get)))))

(defun desktop--apply (data)
  "Install DATA and order pending requests by focus, visibility and idle time."
  (let ((seen (desktop--files)) (first nil) (visible nil) (hidden nil)
        (now nil) (later nil))
    (dolist (view (tab-state-put (desktop--tabs (car data)) "Desktop"))
      (cond ((nth 1 view) (setq first (list (car view))))
            ((nth 2 view) (setq visible (cons (car view) visible)))
            (t (setq hidden (cons (car view) hidden)))))
    (dolist (path (append first (reverse visible)))
      (unless (map-elt seen path)
        (setq seen (map-insert seen path t))
        (setq now (cons path now))))
    (dolist (path (append (reverse hidden) (nth 1 data)))
      (when (and (not (map-elt seen path)) (desktop--allowed path))
        (setq seen (map-insert seen path t))
        (setq later (cons path later))))
    (list (reverse now) (reverse later))))

(defun desktop--prompt (action)
  "Complete desktop names for ACTION, allowing a new one when saving."
  (minibuffer-read (if (eq action 'desktop-read) "Read desktop: " "Save desktop: ")
    action (lambda (input) (fuzzy-filter input (state-file-list "desktops"))) nil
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
        ((and editor-exiting (member name desktop--protected)) nil)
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
        (resolve-file-views path buffer)
        (setq desktop--failed (cons path desktop--failed)))
    (setq desktop--queue (cdr desktop--queue))
    (desktop--next generation)))

(defun desktop--next (generation)
  "Open one file at a time in GENERATION, deferring hidden files until idle."
  (when (= generation desktop--generation)
    (cond (desktop--queue
           (let ((path (car desktop--queue)))
             (unless (find-file-noselect-async path (lambda (buffer)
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
