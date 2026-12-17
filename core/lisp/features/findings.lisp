;;; findings --- what producers have said about files, drawn and listed.
;;;
;;; `findings-mode', on in every buffer unless turned off, draws the findings
;;; about the buffer's file: the spans, a sign in the gutter, a count in the
;;; status line and the message at point. M-g f lists them for M-g n to walk.
;;; User manual: the `findings' page.
;;; Design: `doc/architettura-editor.typ, <mod-findings>`.

(require 'commands)
(require 'debug)

(make-mode 'findings-list-mode)

(defvar findings-window-height 12
  "How many rows the window showing a list of findings takes.")

(defconst findings-list-buffer-name "*Findings*"
  "The buffer a list of findings is shown in.")

(define-minor-mode findings-mode nil
  "Draw the findings about the current buffer's file -- each span in the face
of its severity, a sign in the gutter, the count in the status line, the
message at point: on, off, or the other way with no argument. On in every
buffer unless turned off.

Example:
  (findings-mode -1)")

(define-globalized-minor-mode global-findings-mode findings-mode nil
  "Turn `findings-mode' on in every buffer, or off in all of them.
The buffers to come follow; with no argument, the other way from how it is. On
unless turned off." t)

;; ---------------------------------------------------------------------------
;; A finding as a line of the list
;; ---------------------------------------------------------------------------

(defun findings--get (finding key)
  "The property KEY of FINDING."
  (nth 1 (memq key finding)))

(defun findings--name (file base)
  "FILE as the list names it: from BASE, the directory the list was made in,
or in full, as `results-path-style' says."
  (results-file-name file base))

(defun findings--line (finding base &optional grouped)
  "FINDING as a line of the list, its file named from BASE as `findings--name'
names it."
  (let ((start (findings--get finding :start))
        (code (findings--get finding :code)))
    (concat (if grouped "  " (concat (findings--name (findings--get finding :file) base) ":"))
            (number-to-string (car start))
            ;; From 1, as a compiler writes it and `compile' reads it.
            ":" (number-to-string (+ (cdr start) 1))
            ": " (symbol-name (findings--get finding :severity))
            ": " (or (car (split-string (findings--get finding :message) "\n")) "")
            (if code (concat " [" code "]") "")
            " (" (symbol-name (findings--get finding :producer)) ")"
            (if (findings--get finding :stale) " (stale)" ""))))

;; ---------------------------------------------------------------------------
;; The list
;; ---------------------------------------------------------------------------

(defun findings--key (finding)
  "Identify a finding across redraws independently of its stale flag."
  (mapcar (lambda (key) (findings--get finding key))
          '(:file :producer :start :end :severity :code :message)))

(defun findings--visible (found severity producer fresh)
  "Keep matching findings in store order."
  (let ((out nil))
    (dolist (item found)
      (when (and (or (not severity) (eq severity (findings--get item :severity)))
                 (or (not producer) (eq producer (findings--get item :producer)))
                 (not (and fresh (findings--get item :stale))))
        (setq out (cons item out))))
    (reverse out)))

(defun findings--draw (buffer)
  "Rebuild BUFFER. Track the cursor and the last visited entry separately."
  (with-current-buffer
   buffer
   (lambda ()
     (let* ((what (buffer-get 'findings-what))
            (file-p (eq (car what) 'file))
            (path (cdr what))
            (all (if file-p (findings-for-file path) (findings-under path)))
            (severity (buffer-get 'findings--severity))
            (producer (buffer-get 'findings--producer))
            (fresh (buffer-get 'findings--fresh))
            (grouped (buffer-get 'findings--grouped))
            (found (findings--visible all severity producer fresh))
            (base (buffer-get 'findings-directory))
            (old (buffer-get 'findings--rows))
            (here (assoc (line-number-at-point) old))
            (current (nth 5 (results-state buffer)))
            (visited (and current (nth current old)))
            (target nil) (resume nil) (last nil)
            (at 1) (index 0) (rows nil) (entries nil))
       (set-buffer-read-only nil)
       (remove-overlays 'results-here)
       (clear-buffer)
       (insert "--- " (number-to-string (length found))
               (if (or severity producer fresh) (format "/%d" (length all)) "")
               (if (= (length found) 1) " finding" " findings")
               (if severity (concat "  " (symbol-name severity)) "")
               (if producer (concat "  @" (symbol-name producer)) "")
               (if fresh "  fresh" "") (if grouped "  grouped" "")
               (if file-p " about " " under ") path " ---\n")
       (dolist (finding found)
         (let ((start (findings--get finding :start))
               (file (findings--get finding :file))
               (key (findings--key finding)))
           (when (and grouped (not (equal file last)))
             (insert "▾ " (findings--name file base) "\n")
             (setq last file at (+ at 1)))
           (setq at (+ at 1))
           (insert (findings--line finding base grouped) "\n")
           (when (and here (not target) (equal (nth 2 here) key)) (setq target at))
           (when (and visited (not resume) (equal (nth 2 visited) key)) (setq resume index))
           (setq rows (cons (list at index key) rows)
                 entries (cons (list "file" file (car start) (cdr start) 0 "" 0 0 at) entries)
                 index (+ index 1))))
       (setq rows (reverse rows))
       (buffer-put 'findings--rows rows)
       (set-buffer-modified-p nil)
       (set-buffer-read-only t)
       (results-put "findings" path (reverse entries) buffer resume)
       (goto-line (or target (and here (car (car rows))) 1))))))

(defun findings--reset ()
  "Clear all filters on this listing."
  (buffer-put 'findings--producer nil)
  (buffer-put 'findings--severity nil)
  (buffer-put 'findings--fresh nil))

(defun findings--show (what)
  "List the findings WHAT names, (file . FILE) or (under . DIRECTORY), and
show the list."
  (buffer-create findings-list-buffer-name :mode 'findings-list-mode :role 'view)
  (with-current-buffer findings-list-buffer-name
    (lambda ()
      (findings--reset)
      (buffer-put 'findings--rows nil)
      (buffer-put 'findings--grouped nil)
      (buffer-put 'findings-what what)))
  ;; The directory its files are named from, as grep's are.
  (buffer-put 'findings-directory (working-directory) findings-list-buffer-name)
  ;; Asked of the store again before each step of M-g n: the list follows
  ;; what the producers say now.
  (buffer-put 'results-refresh 'findings--draw findings-list-buffer-name)
  (findings--draw findings-list-buffer-name)
  (results-display findings-list-buffer-name findings-window-height t)
  (goto-line 1))

(defcommand findings-list () nil
  "List the findings about the current buffer's file, for M-g n to walk."
  (let ((file (buffer-file-name)))
    (if (null file)
        (message "This buffer visits no file")
        (findings--show (cons 'file file)))))

(defcommand findings-list-under (directory) ("fList the findings under: ")
  "List the findings about the files in DIRECTORY and below it, for M-g n to
walk."
  (findings--show (cons 'under (expand-file-name directory))))

(defcommand findings-list-refresh () nil
  "Ask the store again for the findings this list shows."
  (when (eq (major-mode) 'findings-list-mode) (findings--draw (current-buffer))))

(defun findings--index-here ()
  "Look up a listing row without parsing a path or a group heading."
  (nth 1 (assoc (line-number-at-point) (buffer-get 'findings--rows))))

(defun findings--move (back)
  "Move to the next result row, or the previous one when BACK is true."
  (let ((line (line-number-at-point)) (previous nil))
    (catch 'done
      (dolist (row (buffer-get 'findings--rows))
        (cond ((< (car row) line) (setq previous (car row)))
              ((and (not back) (> (car row) line)) (throw 'done (goto-line (car row))))))
      (if (and back previous) (goto-line previous)
          (message (if back "No earlier results" "No more results"))))))

(defcommand findings-list-next () nil
  "Move to the next finding, skipping file headings."
  (findings--move nil))

(defcommand findings-list-previous () nil
  "Move to the previous finding, skipping file headings."
  (findings--move t))

(defcommand findings-list-group () nil
  "Toggle file headings in this list."
  (when (eq (major-mode) 'findings-list-mode)
    (buffer-put 'findings--grouped (not (buffer-get 'findings--grouped)))
    (findings-list-refresh)))

(defcommand findings-list-severity () nil
  "Cycle through errors, warnings, information, hints and all severities."
  (when (eq (major-mode) 'findings-list-mode)
    (buffer-put 'findings--severity
                (nth 1 (memq (buffer-get 'findings--severity) '(nil error warning info hint))))
    (findings-list-refresh)))

(defcommand findings-list-producer () nil
  "Limit the list to the producer at point, or remove that limit."
  (when (eq (major-mode) 'findings-list-mode)
    (let* ((row (assoc (line-number-at-point) (buffer-get 'findings--rows)))
           (active (buffer-get 'findings--producer)))
      (if (or active row)
          (progn
            (buffer-put 'findings--producer (and (not active) (nth 1 (nth 2 row))))
            (findings-list-refresh))
          (message "Select a finding first")))))

(defcommand findings-list-fresh () nil
  "Hide or show stale findings."
  (when (eq (major-mode) 'findings-list-mode)
    (buffer-put 'findings--fresh (not (buffer-get 'findings--fresh)))
    (findings-list-refresh)))

(defcommand findings-list-reset () nil
  "Clear the severity, producer and freshness filters."
  (when (eq (major-mode) 'findings-list-mode)
    (findings--reset)
    (findings-list-refresh)))

(defcommand findings-list-goto () nil
  "Go to the finding on the cursor's line, in the window the list was made
from."
  (let ((index (findings--index-here)))
    (if (null index)
        (message "No finding on this line")
        (results-visit index (current-buffer)))))

(defcommand findings-list-show () nil
  "Show the finding on the cursor's line in another window, keeping focus
here."
  (let ((index (findings--index-here)))
    (if (null index)
        (message "No finding on this line")
        (results-visit index (current-buffer) t))))

;; ---------------------------------------------------------------------------
;; Keys and faces
;; ---------------------------------------------------------------------------

(define-key nil "M-g f" 'findings-list)

(define-key 'findings-list-mode "<ret>" 'findings-list-goto)
;; A double click on a line chooses it, as Return does: the `mouse' page.
(put 'findings-list-mode 'double-click-command 'findings-list-goto)
(define-key 'findings-list-mode "o" 'findings-list-show)
(define-key 'findings-list-mode "g" 'findings-list-refresh)
(define-key 'findings-list-mode "n" 'findings-list-next)
(define-key 'findings-list-mode "p" 'findings-list-previous)
(define-key 'findings-list-mode "<space>" 'findings-list-show)
(define-key 'findings-list-mode "G" 'findings-list-group)
(define-key 'findings-list-mode "s" 'findings-list-severity)
(define-key 'findings-list-mode "f" 'findings-list-producer)
(define-key 'findings-list-mode "h" 'findings-list-fresh)
(define-key 'findings-list-mode "a" 'findings-list-reset)
(define-key 'findings-list-mode "q" 'results-quit)

;; The Findings menu, on the bar of the list: the `menus' page.
(menu-bar-add '("Findings" "Group by File") 'findings-list-group nil :mode 'findings-list-mode)
(menu-bar-add '("Findings" "Cycle Severity") 'findings-list-severity nil :mode 'findings-list-mode)
(menu-bar-add '("Findings" "Filter by Producer") 'findings-list-producer nil :mode 'findings-list-mode)
(menu-bar-add '("Findings" "Hide or Show Stale") 'findings-list-fresh nil :mode 'findings-list-mode)
(menu-bar-add '("Findings" "Clear Filters") 'findings-list-reset nil :mode 'findings-list-mode)
(menu-bar-add '("Findings" "Go to Finding") 'findings-list-goto nil
              :mode 'findings-list-mode)
(menu-bar-add '("Findings" "Show Finding") 'findings-list-show nil
              :mode 'findings-list-mode)
(menu-bar-add '("Findings" "Refresh") 'findings-list-refresh nil
              :mode 'findings-list-mode)
(menu-bar-add '("Findings" "--quit") nil nil :mode 'findings-list-mode)
(menu-bar-add '("Findings" "Close") 'results-quit nil :mode 'findings-list-mode)

(add-syntax-rule 'findings-list-mode "^▾ .*" 'type)
(add-syntax-rule 'findings-list-mode "^--- .* ---$" 'comment)
(add-syntax-rule 'findings-list-mode ": (error):" 'finding-error-sign 1)
(add-syntax-rule 'findings-list-mode ": (warning):" 'finding-warning-sign 1)
(add-syntax-rule 'findings-list-mode ": (info):" 'finding-info-sign 1)
(add-syntax-rule 'findings-list-mode ": (hint):" 'finding-hint-sign 1)

;; The two marks of the walk, as occur and compile name them: naming the faces
;; turns the marks on.
(define-face 'results-here nil "bright-black")
(define-face 'results-target nil "bright-black")

(log "findings loaded")
(provide 'findings)
