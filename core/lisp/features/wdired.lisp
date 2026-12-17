;;; wdired --- edit Dired names and file attributes in place.
;;; The snapshot and editable fields belong to the listing buffer. Changes
;;; are collected by field index, even after text has grown or disappeared.
;;; User manual: the `wdired' page.
;;; Design: `doc/architettura-editor.typ, <mod-dired>`.

(require 'dired)
(require 'dired-details)
(make-mode 'wdired-mode)
(make-mode 'wdired-preview-mode)

(defvar wdired-allow-to-change-permissions t
  "Allow editing permission characters in short and long local listings.")

(defun wdired--begin ()
  "Install disjoint fields. A nil range list would allow every edit."
  (let ((entries (dired--entries)) (fields (buffer-get 'dired--fields))
        (rows nil) (ranges nil) (start nil) (line 3))
    (dolist (entry entries)
      (let* ((a (cdr entry)) (pair (car fields)) (name (nth 1 pair))
             (mode (and wdired-allow-to-change-permissions
                        (member (cdr (assoc 'type a)) '(file directory)) (car pair))))
        ;; Escaped names cannot safely be read back as literal names.
        (when (and (assoc 'version a) (assoc 'id a)
                   (or (not (assoc 'windows-read-only a)) (wdired--windows-name-p (car entry)))
                   (equal (car entry) (dired--one-line (car entry))))
          (when mode (setq ranges (cons mode ranges)))
          (setq ranges (cons name ranges) rows (cons (cons entry mode) rows))
          (when (= line (line-number-at-point)) (setq start (car name))))
        (setq fields (cdr fields) line (+ line 1))))
    (cond
     ((null ranges) (message "Wdired needs local entries with version information"))
     ((buffer-narrowed-p) (message "Widen the listing before starting Wdired"))
     (t
      (setq ranges (reverse ranges))
      (set-buffer-editable-ranges ranges)
      (buffer-put 'wdired--session (list (reverse rows) (car (dired--entry-at-point))
                                         (line-number-at-point) (length ranges)))
      (set-major-mode 'wdired-mode)
      (set-buffer-read-only nil)
      (goto-char (or start (car (car ranges))))
      (message "Wdired: C-c C-p preview   C-c C-c apply   C-c C-k discard")))))

(defun wdired--move (backward)
  "Visit the next field, or the preceding one when BACKWARD is true."
  (when (buffer-get 'wdired--session)
    (let ((ranges (buffer-editable-ranges)) (here (point)) (next nil))
      (when backward (setq ranges (reverse ranges)))
      (dolist (r ranges)
        (when (and (not next) (if backward (< (car r) here) (> (car r) here)))
          (setq next (car r))))
      (when ranges (goto-char (or next (car (car ranges))))))))

(defcommand wdired-next-field () nil "Go to the next editable field." (wdired--move nil))
(defcommand wdired-previous-field () nil "Go to the previous editable field." (wdired--move t))

(defun wdired--leave (session anchor)
  "Close the session, even if the directory has since disappeared."
  (set-buffer-read-only t)
  (wdired--clear-review)
  (set-buffer-editable-ranges nil)
  (buffer-put 'wdired--session nil)
  (set-major-mode 'dired-mode)
  (let* ((dir (dired--directory)) (result (directory-files-and-attributes dir)))
    (if (eq (car result) 'ok)
        (dired--render dir (dired--sort-entries (nth 1 result)) anchor (nth 2 session))
        (progn
          (dired--render dir (buffer-get 'dired--entries) anchor (nth 2 session))
          (buffer-put 'dired--tick nil)
          (message "Listing unavailable, press g to retry: %s" (nth 2 result))))))

(defcommand wdired-abort-changes () nil
  "Discard all pending edits without writing to disk."
  (let ((session (buffer-get 'wdired--session)))
    (when session (wdired--leave session (nth 1 session)))))

(defun wdired--reject (reason &optional field)
  "Stop before writing anything. Leave the fields open for correction."
  (when field (goto-char (car field)))
  (message "Wdired: %s" reason)
  (throw 'wdired-invalid nil))

(defun wdired--text (range)
  "Read the current text between the two offsets in RANGE."
  (buffer-substring (car range) (nth 1 range)))

(defun wdired--windows-name-p (name)
  "Require a single Win32 component, without device names or streams."
  (not (or (string-match-p "[<>:\"/\\\\|?*\\x00-\\x1f]|[ .]$" name)
           (string-match-p "^(con|prn|aux|nul|conin\\$|conout\\$|(com|lpt)[0-9¹²³]) *(\\.|$)"
                           (downcase name)))))

(defun wdired--parse-mode (attrs text)
  "Windows exposes one attribute. 0444 and 0666 match file-attributes."
  (if (assoc 'windows-read-only attrs)
      (cond ((equal text "R") 292) ((equal text "-") 438))
      (dired--parse-permissions text)))

(defun wdired--collect-changes (session)
  "Return (OLD NEW ATTRIBUTES NEW-MODE NAME-RANGE MODE-RANGE) for each changed row.
OLD and NEW are full paths without directory suffixes. A nil mode means keep."
  (let ((ranges (buffer-editable-ranges)) (dir (dired--directory)) (changes nil))
    (unless (and (= (length ranges) (nth 3 session)) (not (buffer-narrowed-p)))
      (wdired--reject "Field bounds changed or buffer narrowed"))
    (dolist (row (car session))
      (let* ((entry (car row)) (attrs (cdr entry)) (old (car entry))
             (permission-field (and (cdr row) (car ranges)))
             (mode (and (cdr row) (wdired--parse-mode attrs (wdired--text (car ranges))))))
        (when (cdr row)
          (unless mode (wdired--reject (format "Invalid permissions for %s" old) permission-field))
          (when (= mode (cdr (assoc 'mode attrs))) (setq mode nil))
          (setq ranges (cdr ranges)))
        (let ((name (wdired--text (car ranges))))
          (when (or (member name '("" "." "..")) (string-match-p "[/\n\r\t\\x00]" name)
                    (and (assoc 'windows-read-only attrs) (not (wdired--windows-name-p name))))
            (wdired--reject (format "Invalid name for %s" old) (car ranges)))
          (when (or mode (not (equal old name)))
            (setq changes (cons (list (concat dir old) (concat dir name) attrs mode
                                      (car ranges) permission-field) changes))))
        (setq ranges (cdr ranges))))
    (reverse changes)))

(defun wdired--attribute (attrs key)
  "Look up KEY in the saved attributes ATTRS."
  (cdr (assoc key attrs)))

(defun wdired--available (path &optional alias-id)
  "Require a missing PATH or a verified case alias of ALIAS-ID on Windows."
  (let ((result (file-attributes path)))
    (if (eq (car result) 'ok)
        (and alias-id (equal alias-id (wdired--attribute (nth 1 result) 'id)))
        (eq (nth 1 result) 'not-found))))

(defun wdired--validate (changes)
  "Check every source, name and dependency before the first write."
  (let ((seen nil) (ids nil))
    (dolist (change changes)
      (let* ((old (car change)) (new (nth 1 change)) (attrs (nth 2 change))
             (id (wdired--attribute attrs 'id)) (fresh (file-attributes old))
             (windows (assoc 'windows-read-only attrs))
             (key (if windows (downcase new) new)))
        (unless (and (eq (car fresh) 'ok)
                     (equal (wdired--attribute attrs 'version)
                            (wdired--attribute (nth 1 fresh) 'version)))
          (wdired--reject (format "Missing or changed since listing: %s" old) (nth 4 change)))
        (when (member id ids)
          (wdired--reject (format "Multiple edits of hard links to the same file: %s" old) (nth 4 change)))
        (when (member key seen) (wdired--reject (format "Duplicate destination: %s" new) (nth 4 change)))
        ;; A case-only rename may resolve to the source itself on Windows.
        ;; Still require its exact identity and a no-replace kernel move.
        (unless (or (assoc new changes)
                    (wdired--available new (and windows (equal (downcase old) key) id)))
          (wdired--reject (format "Destination occupied or inaccessible: %s" new) (nth 4 change)))
        (setq seen (cons key seen) ids (cons id ids))))))

(defun wdired--temporary (reserved)
  "Choose a spare name. Exclusive rename checks it again at use time."
  (let ((i 0) (temp nil))
    (while (and (not temp) (< i 1000))
      (let ((path (format "%s.wdired-%d" (dired--directory) i)))
        (unless (or (member path reserved) (not (wdired--available path))) (setq temp path)))
      (setq i (+ 1 i)))
    (or temp (wdired--reject "No spare name for a rename cycle"))))

(defun wdired--plan-renames (changes)
  "Follow each chain once and schedule it from the free end backwards.
Unique destinations mean a cycle can only close on its starting name."
  (let ((moves nil) (reserved nil) (seen nil) (steps nil))
    (dolist (c changes)
      (unless (equal (car c) (nth 1 c))
        (setq moves (cons c moves) reserved (cons (nth 1 c) reserved))))
    (dolist (first moves)
      (unless (member (car first) seen)
        (let ((next first) (chain nil))
          (while (and next (not (member (car next) seen)))
            (setq seen (cons (car next) seen)
                  chain (cons next chain)
                  next (assoc (nth 1 next) moves)))
          ;; Some Windows volumes treat a case-only move as a no-op.
          ;; Route it through a spare name like a one-entry cycle.
          (if (or (and next (equal (car next) (car first)))
                  (and (assoc 'windows-read-only (nth 2 first))
                       (equal (downcase (car first)) (downcase (nth 1 first)))))
              (let ((temp (wdired--temporary reserved)) (attrs (nth 2 first)))
                (setq reserved (cons temp reserved)
                      steps (cons (list (car first) temp attrs) steps))
                (while (cdr chain)
                  (setq steps (cons (car chain) steps) chain (cdr chain)))
                (setq steps (cons (list temp (nth 1 first) attrs) steps)))
              (dolist (step chain) (setq steps (cons step steps)))))))
    (reverse steps)))

(defun wdired--version (attrs versions)
  "Use the latest verified token for an entry moved earlier in this batch."
  (let ((known (assoc (wdired--attribute attrs 'id) versions)))
    (if known (cdr known) (wdired--attribute attrs 'version))))

(defun wdired--execute-plan (steps)
  "On failure undo completed moves in reverse order, without overwriting.
Return (VERSIONS ERROR). A moved file must still have its original identity
before its new token can authorize another step, including recovery."
  (let ((undo nil) (versions nil) (failure nil))
    (while steps
      (let* ((step (car steps)) (from (car step)) (to (nth 1 step)) (attrs (nth 2 step))
             (id (wdired--attribute attrs 'id)) (version (wdired--version attrs versions))
             (result (if version (rename-file-checked from to version)
                         '(error stale "Cannot verify identity")))
             (problem nil))
        (setq steps (cdr steps))
        (if (eq (car result) 'ok)
            (let* ((fresh (file-attributes to))
                   (token (and (eq (car fresh) 'ok)
                               (equal id (wdired--attribute (nth 1 fresh) 'id))
                               (wdired--attribute (nth 1 fresh) 'version))))
              (setq versions (cons (cons id token) versions))
              (when (and token (not failure))
                (setq undo (cons (list to from attrs) undo)))
              (unless token (setq problem (format "Verify moved entry manually: %s" to))))
            (setq problem (format "%s -> %s: %s" from to (nth 2 result))))
        (when problem
          (if failure (setq failure (concat failure "\nRecovery failed: " problem))
              (setq failure problem steps undo)))))
    (list versions failure)))

(defun wdired--apply-modes (changes versions)
  "Check identity and version again before changing local attributes.
There is no atomic compare-and-chmod. Report partial failures individually."
  (let ((errors nil))
    (dolist (change changes)
      (let ((path (nth 1 change)) (mode (nth 3 change)))
        (when mode
          (let* ((version (wdired--version (nth 2 change) versions))
                 (fresh (file-attributes path))
                 (result (if (and version (eq (car fresh) 'ok)
                                  (equal version (wdired--attribute (nth 1 fresh) 'version)))
                             (set-file-modes path mode)
                             '(error stale "File changed before attribute update"))))
            (unless (eq (car result) 'ok)
              (setq errors (cons (format "%s: %s" path (nth 2 result)) errors)))))))
    (reverse errors)))

(defun wdired--new-path (path changes)
  "Follow one original name, even during a swap. Keep directory suffixes."
  (let* ((bare (directory-file-name path)) (change (assoc bare changes)))
    (cond ((null change) path)
          ((equal bare path) (nth 1 change))
          (t (file-name-as-directory (nth 1 change))))))

(defun wdired--clear-review ()
  "Remove the marks of the last preview."
  (remove-overlays 'wdired-review)
  (buffer-put 'wdired--review-tick nil))

(defun wdired--check-review ()
  "A further edit invalidates the marks, including an undo."
  (let ((tick (buffer-get 'wdired--review-tick)))
    (when (and tick (not (= tick (buffer-modified-tick))))
      (wdired--clear-review))))

(add-hook 'wdired-mode "post-command-hook" 'wdired--check-review)
(define-face 'wdired-changed nil nil '("bold" "underline"))

(defun wdired--mark (range)
  "Mark a changed field in the source listing."
  (make-overlay (car range) (nth 1 range) 'wdired-changed 1 'wdired-review))

(defun wdired--mode-label (attrs mode)
  "The permission field as it appears in the listing."
  (if (assoc 'windows-read-only attrs)
      (if (= mode 292) "R" "-")
      (substring (dired--format-permissions (wdired--attribute attrs 'type) mode) 1)))

(defun wdired--preview (changes)
  "Show final destinations, omitting temporary names used to resolve cycles."
  (let ((source (current-buffer)) (dir (dired--directory))
        (name "*Wdired Preview*") (serial 1) (renames 0) (modes 0) (lines nil))
    (while (member name (all-buffer-names))
      (setq serial (+ serial 1) name (format "*Wdired Preview*<%d>" serial)))
    (dolist (change changes)
      (let* ((old (car change)) (new (nth 1 change))
             (attrs (nth 2 change)) (mode (nth 3 change))
             (line (prin1-to-string (file-name-nondirectory old))))
        (unless (equal old new)
          (wdired--mark (nth 4 change))
          (setq renames (+ renames 1)
                line (concat line " → " (prin1-to-string (file-name-nondirectory new)))))
        (when mode
          (wdired--mark (nth 5 change))
          (setq modes (+ modes 1)
                line (concat line "   [" (wdired--mode-label attrs (wdired--attribute attrs 'mode))
                             " → " (wdired--mode-label attrs mode) "]")))
        (setq lines (cons line lines))))
    (buffer-put 'wdired--review-tick (buffer-modified-tick))
    (buffer-create name :mode 'wdired-preview-mode :role 'view)
    (switch-to-buffer name)
    (buffer-put 'wdired--source source)
    (set-buffer-read-only nil)
    (insert (format "Snapshot   %d entries   Renames %d   Permissions %d\n"
                    (length changes) renames modes)
            dir "\n" (string-join (reverse lines) "\n") "\n")
    (set-buffer-modified-p nil)
    (set-buffer-read-only t)
    (goto-char 0)
    (message "No changes written. q returns to Wdired; C-c C-c there applies the current edits.")))

(defcommand wdired-preview () nil
  "Validate and review edits without writing files. Apply rechecks the listing."
  (let ((session (buffer-get 'wdired--session)))
    (when (and session (eq (major-mode) 'wdired-mode))
      (wdired--clear-review)
      (catch 'wdired-invalid
        (let ((changes (wdired--collect-changes session)))
          (wdired--validate changes)
          (if changes (wdired--preview changes) (message "Wdired: no changes")))))))

(defcommand wdired-preview-quit () nil
  "Close this snapshot and return to the source if still open."
  (when (eq (major-mode) 'wdired-preview-mode)
    (let ((name (current-buffer)) (source (buffer-get 'wdired--source)))
      (when (member source (all-buffer-names)) (switch-to-buffer source))
      (close-buffer name))))

(define-key 'wdired-preview-mode "q" 'wdired-preview-quit)
(define-key 'wdired-preview-mode "<esc>" 'wdired-preview-quit)
(define-key 'wdired-mode "C-c C-p" 'wdired-preview)
(menu-bar-add '("Wdired" "Preview") 'wdired-preview nil :mode 'wdired-mode)
(add-syntax-rule 'wdired-preview-mode "^Snapshot.*" 'keyword)
(add-syntax-rule 'wdired-preview-mode " → (.*)$" 'string 1)

(defcommand wdired-finish-edit () nil
  "Validate the entire edit, apply checked renames, then change permissions."
  (let ((session (buffer-get 'wdired--session)))
    (when (and session (eq (major-mode) 'wdired-mode))
      (catch 'wdired-invalid
        (let ((changes (wdired--collect-changes session)) (anchor (nth 1 session)))
          (wdired--validate changes)
          (let* ((plan (wdired--plan-renames changes))
                 (result (wdired--execute-plan plan))
                 (failure (nth 1 result)) (errors nil))
            (if failure
                ;; Never keep deletion flags on names of uncertain identity.
                (setq dired--marks nil)
                (progn
                  (setq errors (wdired--apply-modes changes (car result))
                        dired--marks (mapcar (lambda (pair)
                                              (cons (wdired--new-path (car pair) changes) (cdr pair)))
                                            dired--marks))
                  (when anchor
                    (setq anchor (file-name-nondirectory
                                  (wdired--new-path (concat (dired--directory) anchor) changes))))))
            (wdired--leave session anchor)
            (cond (failure (message "Wdired stopped: %s" failure))
                  (errors (message "Renames applied. Attribute failures: %s" (string-join errors ", ")))
                  (t (message "Wdired: %d entries changed" (length changes))))))))))

(define-key 'wdired-mode "C-c C-c" 'wdired-finish-edit)
(define-key 'wdired-mode "C-c C-k" 'wdired-abort-changes)
(define-key 'wdired-mode "C-x C-q" 'wdired-finish-edit)
(define-key 'wdired-mode "<tab>" 'wdired-next-field)
(define-key 'wdired-mode "S-<tab>" 'wdired-previous-field)
(menu-bar-add '("Wdired" "Apply") 'wdired-finish-edit nil :mode 'wdired-mode)
(menu-bar-add '("Wdired" "Discard") 'wdired-abort-changes nil :mode 'wdired-mode)
(provide 'wdired)
