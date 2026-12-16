;;; dired --- a directory in a buffer.
;;;
;;; A file manager written as a module: a mode, a keymap and a handful of
;;; commands, over primitives that know nothing of file managers -- `directory-files-and-attributes',
;;; `delete-file', `rename-file', `copy-file'. Files are marked, as in Emacs,
;;; and the commands act on the marked ones, or on the one under the cursor.
;;; User manual: the `dired' page.
;;; Design: `doc/architettura-editor.typ, <mod-dired>`.

(require 'commands)
(require 'debug)

(make-mode 'dired-mode)

(defconst dired-buffer-name "*dired*"
  "The buffer every listing is shown in.")

(defvar dired-sort 'name "Sort by name, type, size, time or extension.")
(defvar dired-sort-reverse nil "Reverse the chosen sort order.")
(defvar dired-listing-style 'long "Show compact, short or long listings.")
(defvar dired-show-icons t "Show icons before file names.")

;; ---------------------------------------------------------------------------
;; Paths
;; ---------------------------------------------------------------------------

(defun dired--parent (directory)
  "The directory above DIRECTORY, or the root at the root."
  ;; Asked of the platform, not split on "/"; expanded first, since "./" has
  ;; no component to drop.
  (file-name-directory (directory-file-name (expand-file-name directory))))

;; ---------------------------------------------------------------------------
;; Reading the buffer back
;; ---------------------------------------------------------------------------

;; One immutable (NAME . ATTRIBUTES) per real entry. Never decode a path
;; from displayed text: even a newline is a legal character in a file name.
(defun dired--directory ()
  "Return the exact directory stored with the listing."
  (buffer-get 'dired--directory))

(defun dired--live-p ()
  "Check that the current text still corresponds to the stored rows."
  (and (eq (major-mode) 'dired-mode) (dired--directory)
       (equal (buffer-get 'dired--tick) (buffer-modified-tick))))

(defun dired--entries ()
  "Return the entries in display order for a valid listing."
  (and (dired--live-p) (buffer-get 'dired--entries)))

(defun dired--entry-at-point ()
  "Return the entry at point, excluding the header and parent."
  (let ((line (line-number-at-point)))
    (and (> line 2) (nth (- line 3) (dired--entries)))))

(defun dired--entry-name (entry)
  "Give ENTRY its trailing separator when it represents a directory."
  (if (eq (cdr (assoc 'type (cdr entry))) 'directory)
      (file-name-as-directory (car entry)) (car entry)))

(defun dired--name-here ()
  "Return the original name at point, including its directory suffix."
  (if (dired--parent-entry-p) ".."
      (let ((entry (dired--entry-at-point)))
        (and entry (dired--entry-name entry)))))

(defun dired--parent-entry-p ()
  "Whether point is on the synthetic parent of a live listing."
  (and (dired--live-p) (= (line-number-at-point) 2)))

(defun dired--path-here ()
  "Return the full path at point, or nil off an entry."
  (let ((name (dired--name-here)))
    (and name (concat (dired--directory) name))))

(defun dired--extension (name)
  "Return the lowercase extension of NAME, ignoring an initial dot."
  (let ((parts (split-string name ".")))
    (if (and (cdr parts) (or (not (equal (car parts) "")) (nth 2 parts)))
        (downcase (car (last parts))) "")))

(defun dired--sort-key (entry)
  "Compute the selected sort key once for ENTRY."
  (let ((a (cdr entry)))
    (cond ((eq dired-sort 'type) (if (eq (cdr (assoc 'type a)) 'directory) 0 1))
          ((eq dired-sort 'size) (- 0 (cdr (assoc 'size a))))
          ((eq dired-sort 'time) (- 0 (or (cdr (assoc 'modified a)) 0)))
          ((eq dired-sort 'extension) (dired--extension (car entry)))
          (t (car entry)))))

(defun dired--sort-entries (entries)
  "The host supplies name order. Stable sort keeps it for ties."
  (unless (eq dired-sort 'name)
    (setq entries
          (mapcar 'cdr
                  (sort (mapcar (lambda (e) (cons (dired--sort-key e) e)) entries)
                        (lambda (a b) (if (numberp (car a)) (< (car a) (car b))
                                          (string< (car a) (car b))))))))
  (if dired-sort-reverse (reverse entries) entries))

(defun dired--one-line (name)
  "Quote NAME when it contains a line break or a tab."
  (if (string-match-p "[\n\r\t]" name) (prin1-to-string name) name))

;; ---------------------------------------------------------------------------
;; Marks
;; ---------------------------------------------------------------------------
;;
;; A mark is the first column of an entry's line, as in Emacs: * for marked,
;; D for flagged for deletion. They are kept by path as well, so that a
;; listing read again from the disk shows them where they were, and lost
;; with the directory when another is listed.

(defconst dired-marker-char "*"
  "The mark `m' puts on a file, for the commands that act on marked files.")

(defconst dired-del-marker "D"
  "The mark `d' puts on a file, for `x' to delete.")

;; The marks of the directory listed, as (PATH . MARK).
(setq dired--marks nil)

(defun dired--mark-of (path)
  "The mark on PATH, or nil."
  (let ((found (assoc path dired--marks)))
    (if found (cdr found) nil)))

(defun dired--forget-mark (path)
  "Take PATH's mark away, if it has one."
  (let ((kept nil))
    (mapc (lambda (pair) (unless (equal (car pair) path) (setq kept (cons pair kept))))
          dired--marks)
    (setq dired--marks (reverse kept))))

(defun dired--set-mark (mark)
  "Put MARK, a one-character string or nil for none, on point's entry: in the
first column of its line and in `dired--marks'. Point stays on the line."
  (let ((path (dired--path-here)))
    (dired--forget-mark path)
    (if mark (setq dired--marks (append dired--marks (list (cons path mark)))))
    (set-buffer-read-only nil)
    (beginning-of-line)
    (delete-char 1)
    (insert (if mark mark " "))
    (beginning-of-line)
    (buffer-put 'dired--tick (buffer-modified-tick))
    (set-buffer-modified-p nil)
    (set-buffer-read-only t)))

(defun dired--marked (mark)
  "The paths marked with MARK, in the order the listing shows them."
  (let ((found nil))
    (mapc (lambda (pair) (if (equal (cdr pair) mark) (setq found (cons (car pair) found))))
          dired--marks)
    (and found (dired--in-listing-order found))))

(defun dired--in-listing-order (paths)
  "PATHS, those still listed, in the order the listing shows them."
  (let ((directory (dired--directory)) (marked (listed--map paths)) (out nil))
    (dolist (entry (dired--entries))
      (let ((path (concat directory (dired--entry-name entry))))
        (when (map-elt marked path) (setq out (cons path out)))))
    (reverse out)))

(defun dired--targets ()
  "What a command acts on: the files marked with *, or else the one under the
cursor, as a list of paths; nil when there is neither."
  (let ((marked (dired--marked dired-marker-char)))
    (cond
     (marked marked)
     ((or (null (dired--path-here)) (dired--parent-entry-p)) nil)
     (t (list (dired--path-here))))))

(defun dired--mark-and-go-on (mark)
  "Put MARK on point's entry and go to the next line, as m, d and u do."
  (cond
   ((null (dired--path-here)) (message "No file on this line"))
   ((dired--parent-entry-p) (message "Cannot mark .."))
   (t (dired--set-mark mark)))
  (next-line))

(defcommand dired-mark () nil
  "Mark the file under the cursor for the commands that act on marked files,
and go to the next line."
  (dired--mark-and-go-on dired-marker-char))

(defcommand dired-flag-file-deletion () nil
  "Flag the file under the cursor for deletion by `x', and go to the next line."
  (dired--mark-and-go-on dired-del-marker))

(defcommand dired-unmark () nil
  "Take the mark off the file under the cursor, and go to the next line."
  (dired--mark-and-go-on nil))

(defcommand dired-unmark-backward () nil
  "Go to the line above and take the mark off its file."
  (previous-line)
  (if (and (dired--path-here) (not (dired--parent-entry-p)))
      (dired--set-mark nil)))

(defcommand dired-unmark-all-marks () nil
  "Take every mark and every deletion flag off the listing."
  (let ((count (length dired--marks)))
    (setq dired--marks nil)
    (dired-refresh)
    (message "%s mark%s removed" count (if (= count 1) "" "s"))))

(defcommand dired-toggle-marks () nil
  "Mark the files that are not marked and unmark those that are; files flagged
for deletion stay flagged."
  (let ((directory (dired--directory))
        (kept nil))
    (mapc (lambda (entry)
            (let* ((path (concat directory entry))
                   (mark (dired--mark-of path)))
              (cond
               ((equal mark dired-del-marker) (setq kept (cons (cons path mark) kept)))
               ((equal mark dired-marker-char) nil)
               (t (setq kept (cons (cons path dired-marker-char) kept))))))
          (mapcar 'dired--entry-name (dired--entries)))
    (setq dired--marks (reverse kept))
    (dired-refresh)))

(defun dired--render (directory entries anchor fallback)
  "Build the text and all field offsets together before replacing the view.
Each pair of ranges describes permissions (optional) and name, in characters."
  (let* ((detailed (not (eq dired-listing-style 'compact)))
         (header (concat (dired--one-line directory) ":\n  ..\n"))
         (pos (length header)) (line 3) (found nil) (lines nil) (fields nil) (icons nil))
    (when detailed (require 'dired-details))
    (when dired-show-icons (require 'dired-icons))
    (dolist (entry entries)
      (let* ((name (car entry)) (display (dired--one-line name))
             (path (concat directory (dired--entry-name entry)))
             (prefix (concat (or (dired--mark-of path) " ") " "
                             (if detailed (dired--details entry) "")
                             (if dired-show-icons " " "")))
             (start (+ pos (length prefix)))
             (mode (and detailed
                        (if (assoc 'windows-read-only (cdr entry))
                            (and (eq (cdr (assoc 'type (cdr entry))) 'file)
                                 (list (+ pos 3) (+ pos 4)))
                            (list (+ pos 3) (+ pos 12)))))
             (target (and detailed dired-show-link-target (cdr (assoc 'target (cdr entry)))))
             (text (concat prefix display
                           (if (eq (cdr (assoc 'type (cdr entry))) 'directory) "/" "")
                           (if target (concat " -> " (dired--one-line target)) "") "\n")))
        ;; Vertical motion counts characters. Anchor the icon to a protected
        ;; space so that one- and two-cell glyphs leave names at the same
        ;; buffer column, even when inserting at the very start of a name.
        (when dired-show-icons
          (setq icons (cons (cons (- start 1) (dired--icon entry)) icons)))
        (when (equal anchor name) (setq found line))
        (setq fields (cons (list mode (list start (+ start (length display)))) fields)
              lines (cons text lines) pos (+ pos (length text)) line (+ line 1))))
    (let ((text (concat header (string-join (reverse lines) ""))))
      (set-buffer-read-only nil)
      (unwind-protect
          (progn
            (clear-virtual-text 'dired-icon)
            (clear-buffer)
            (insert text)
            (dolist (icon (reverse icons))
              (make-virtual-text (car icon) (cdr icon) 'default 0 'dired-icon))
            (set-buffer-directory directory)
            (buffer-put 'dired--directory directory)
            (buffer-put 'dired--entries entries)
            (buffer-put 'dired--fields (reverse fields))
            (buffer-put 'dired--tick (buffer-modified-tick))
            (set-buffer-modified-p nil))
        (set-buffer-read-only t)))
    (goto-line (or found (min fallback (- line 1))))))

(defun dired--read-directory (directory anchor fallback)
  "Keep the last good listing on errors, including errors from remote hosts."
  (let ((result (directory-files-and-attributes directory)))
    (if (eq (car result) 'ok)
        (progn
          (unless (equal (current-buffer) dired-buffer-name)
            (buffer-create dired-buffer-name :mode 'dired-mode :role 'view)
            (switch-to-buffer dired-buffer-name))
          (unless (equal directory (dired--directory)) (setq dired--marks nil))
          (dired--render directory (dired--sort-entries (nth 1 result)) anchor fallback))
        (message "Cannot list %s: %s" directory (nth 2 result)))))

(defun dired--show (directory)
  "Visit DIRECTORY unless the shared listing has pending Wdired edits."
  (if (and (member dired-buffer-name (all-buffer-names))
           (buffer-get 'wdired--session dired-buffer-name))
      (message "Finish or abort Wdired first")
      (dired--read-directory directory nil 2)))

(defcommand dired (directory) ("fDired: ")
  "List DIRECTORY in a buffer where keys open, delete and rename its files; on
another machine, once its connection is open."
  ;; The command thread waits for no connection: `remote-connect' calls back
  ;; once it is open, and at once when it already is, or the name is local.
  (let ((directory (expand-file-name directory))
        (called nil))
    (remote-connect directory
                    (lambda (open failure)
                      (setq called t)
                      (cond ((not open) (message "Cannot list %s: %s" directory failure))
                            ((file-directory-p directory) (dired--show (file-name-as-directory directory)))
                            (t (message "%s is not a directory" directory))))
                    t)
    (unless called
      (message "Connecting to %s..." directory))))

(defcommand dired-refresh () nil
  "Read the directory again, following the current file across changes in order."
  (when (and (eq (major-mode) 'dired-mode) (dired--directory)
             (not (buffer-get 'wdired--session)))
    (dired--read-directory (dired--directory) (car (dired--entry-at-point))
                           (line-number-at-point))))

(defcommand dired-up-directory () nil
  "List the directory above the one being listed."
  (when (dired--live-p) (dired--show (dired--parent (dired--directory)))))

;; ---------------------------------------------------------------------------
;; Opening
;; ---------------------------------------------------------------------------

(defun dired--visit (path)
  "Open PATH: a directory as the listing, a file in this window."
  ;; Directory entries already carry a trailing slash in the listing;
  ;; opening a regular file needs no synchronous stat on its mount.
  (cond
   ((dired--parent-entry-p) (dired-up-directory))
   ((not (string= path (directory-file-name path))) (dired--show path))
   (t (find-file-async path))))

(defcommand dired-find-file () nil
  "Open what the cursor is on, in this window."
  (let ((path (dired--path-here)))
    (if path
        (dired--visit path)
        (message "No file on this line"))))

;; Columns, not a share of the frame: a listing is as wide as its names.
(defvar dired-window-width 40
  "How many columns the listing keeps when `o' opens a file beside it.")

;; The window `o' last opened a file into, which it opens the next into; nil
;; before the first `o', or once that window is closed.
(setq dired--file-window nil)

(defcommand dired-find-file-other-window () nil
  "Open what the cursor is on in a window beside the listing, the one the last
`o' opened when it is still there."
  (let ((path (dired--path-here)))
    (cond
     ((null path) (message "No file on this line"))
     ;; A directory opens here: there is one listing buffer.
     ((or (dired--parent-entry-p) (not (string= path (directory-file-name path))))
      (dired--visit path))
     (t (dired--visit-other-window path)))))

(defun dired--visit-other-window (path)
  "Open PATH beside the listing, in the window `o' last used if it is there."
  ;; `select-window' answers nil for a window closed since.
  (if (and dired--file-window (select-window dired--file-window))
      (find-file-async path)
      (progn
        (split-window-right dired-window-width)
        (other-window 1)
        (setq dired--file-window (selected-window))
        (find-file-async path))))

;; ---------------------------------------------------------------------------
;; Changing the filesystem
;; ---------------------------------------------------------------------------
;;
;; Every command here acts on the files marked with *, or on the one under
;; the cursor when none is, and `x' on those flagged with D. Deleting asks
;; with `yes-or-no', since a file cannot be given back: typed in full, or one
;; key with `use-short-answers'. The callbacks close over the paths, kept in
;; no variable.

(defun dired--file-count (paths)
  "How PATHS are spoken of in a question: its name for one, a count for more."
  (if (= (length paths) 1)
      (car paths)
      (format "%s files" (length paths))))

(defun dired--full-directories (paths)
  "The directories among PATHS that have something in them."
  (let ((found nil))
    (mapc (lambda (path)
            (if (and (file-directory-p path)
                     (let ((count (directory-entry-count path)))
                       (and count (> count 0))))
                (setq found (cons path found))))
          paths)
    (reverse found)))

(defun dired--delete-question (paths)
  "The question deleting PATHS asks, which says what would go with them: one
by its name, which the listing shows the directory of, more by their count."
  ;; Settled with the wording: the answer is to the question shown.
  (let ((full (dired--full-directories paths))
        (spoken (if (= (length paths) 1)
                    (file-name-nondirectory (directory-file-name (car paths)))
                    (dired--file-count paths))))
    (cond
     ((and (= (length paths) 1) full)
      (format "Recursively delete %s (%s entries)?"
              spoken (directory-entry-count (car paths))))
     (full
      (format "Delete %s, %s of them directories with everything in them?"
              spoken (length full)))
     (t (format "Delete %s?" spoken)))))

(defun dired--delete (paths)
  "Ask, then delete PATHS, directories with everything in them."
  (yes-or-no (dired--delete-question paths)
             (lambda () (dired--deleted paths))
             (lambda () (message "Not deleted"))))

(defun dired--deleted (paths)
  "Delete PATHS, report how it went, and read the listing again."
  (let ((failed nil))
    (mapc (lambda (path)
            (if (delete-file path t)
                (dired--forget-mark path)
                (setq failed (cons path failed))))
          paths)
    (cond
     (failed
      (message "Could not delete %s -- see M-x switch-to-messages"
               (dired--file-count (reverse failed))))
     ((= (length paths) 1) (message "Deleted %s" (car paths)))
     (t (message "Deleted %s files" (length paths)))))
  (dired-refresh))

(defcommand dired-do-delete () nil
  "Delete the marked files, or the one under the cursor, after asking once; a
directory goes with everything in it, and the question says so."
  (let ((paths (dired--targets)))
    (cond
     ((dired--parent-entry-p) (message "Refusing to delete .."))
     ((null paths) (message "No file on this line"))
     (t (dired--delete paths)))))

(defcommand dired-do-flagged-delete () nil
  "Delete the files flagged with D, after asking once."
  (let ((paths (dired--marked dired-del-marker)))
    (if paths
        (dired--delete paths)
        (message "No files flagged for deletion"))))

;; The command `D' ran before marks: kept, as what it always meant.
(defun dired-delete-file ()
  "Delete what the cursor is on, or the marked files, after asking."
  (dired-do-delete))

(defun dired--destination (directory new-name)
  "Where a rename or a copy to NEW-NAME lands, for a file listed in
DIRECTORY."
  ;; Against the listing on screen, not the working directory, which is not
  ;; shown.
  (expand-file-name new-name directory))

(defun dired--into (path directory)
  "Where PATH goes when it is moved or copied into DIRECTORY: its own name
there."
  (concat (file-name-as-directory directory)
          (file-name-nondirectory (directory-file-name path))))

(defun dired--transfer (verb paths directory action)
  "Ask where PATHS go, then do ACTION, a function of the path and where it
goes that answers t or nil, for each. VERB names it in the question. One
path may go to a new name, or into a directory; more go into a directory."
  (let ((one (= (length paths) 1)))
    (minibuffer-read
     (if one
         (format "%s %s to:" verb (file-name-nondirectory (directory-file-name (car paths))))
         (format "%s %s files into directory:" verb (length paths)))
     (lambda (answer)
       (let ((target (dired--destination directory answer)))
         (cond
          ((string= answer "") (message "Nothing done"))
          ((and (not one) (not (file-directory-p target)))
           (message "%s is not a directory" target))
          (t (dired--transferred
              verb paths
              (mapcar (lambda (path)
                        (funcall action path
                                 (if (file-directory-p target)
                                     (dired--into path target)
                                     target)))
                      paths))))))
     nil nil)))

(defun dired--transferred (verb paths outcomes)
  "Report OUTCOMES for each of PATHS after VERB and read the listing again."
  (let ((done-verb (cond ((equal verb "Copy") "Copied")
                         ((equal verb "Link") "Linked") (t "Renamed")))
        (failed 0) (done 0))
    (mapc (lambda (outcome)
            (if outcome (setq done (+ done 1)) (setq failed (+ failed 1))))
          outcomes)
    (cond
     ((and (= (length paths) 1) (= failed 1))
      (message "Could not %s %s -- see M-x switch-to-messages" (downcase verb) (car paths)))
     ((= (length paths) 1) (message "%s %s" done-verb (car paths)))
     ((> failed 0)
      (message "%s %s files, %s failed -- see M-x switch-to-messages" done-verb done failed))
     (t (message "%s %s files" done-verb done))))
  (dired-refresh))

(defcommand dired-do-rename () nil
  "Rename the file under the cursor, asking for the new name, or move the
marked files into a directory; a relative name is taken from the directory
being listed."
  (let ((paths (dired--targets))
        ;; Read now: in the callback the current buffer may be another.
        (directory (dired--directory)))
    (cond
     ((dired--parent-entry-p) (message "Refusing to rename .."))
     ((null paths) (message "No file on this line"))
     (t (dired--transfer "Rename" paths directory
                         (lambda (path to)
                           (let ((outcome (rename-file path to)))
                             (if outcome (dired--forget-mark path))
                             outcome)))))))

;; The command `R' ran before marks: kept, as what it always meant.
(defun dired-rename-file ()
  "Rename what the cursor is on, or move the marked files, asking where."
  (dired-do-rename))

(defcommand dired-do-copy () nil
  "Copy the file under the cursor to a name asked for, or the marked files
into a directory; directories are copied with everything in them. An
existing file is never replaced."
  (let ((paths (dired--targets))
        (directory (dired--directory)))
    (cond
     ((dired--parent-entry-p) (message "Refusing to copy .."))
     ((null paths) (message "No file on this line"))
     (t (dired--transfer "Copy" paths directory
                         (lambda (path to) (copy-file path to t)))))))

(defun dired--shell-line (command paths)
  "COMMAND with PATHS, quoted for the shell, put where a * standing alone in
it is, or else after it."
  (let ((quoted ""))
    (mapc (lambda (path)
            (setq quoted (concat quoted (if (string= quoted "") "" " ")
                                 (shell-quote-argument path))))
          paths)
    (if (string-match "(^|[ \t])\\*([ \t]|$)" command)
        ;; The blanks either side of the star are kept around the files.
        (concat (substring command 0 (match-beginning 0))
                (match-string 1 command) quoted (match-string 2 command)
                (substring command (match-end 0)))
        (concat command " " quoted))))

(defcommand dired-do-shell-command () nil
  "Run a shell command on the marked files, or the one under the cursor, in
the directory being listed: a * standing alone in the command is where the
files go, and without one they go after it. What it prints is shown as by
`shell-command'."
  (let ((paths (dired--targets))
        (directory (dired--directory)))
    (cond
     ((dired--parent-entry-p) (message "Refusing to run a command on .."))
     ((null paths) (message "No file on this line"))
     (t (minibuffer-read
         (format "! on %s:" (dired--file-count
                             (mapcar (lambda (path)
                                       (file-name-nondirectory (directory-file-name path)))
                                     paths)))
         (lambda (command)
           (if (string= command "")
               (message "No command")
               ;; From the listing, whose own directory it starts in; the
               ;; callback may run with another buffer current.
               (with-current-buffer dired-buffer-name
                 (lambda () (shell-command (dired--shell-line command paths))))))
         nil nil)))))

;; ---------------------------------------------------------------------------
;; Listing options and local operations

(defcommand dired-hide-details-mode () nil
  "Cycle compact, short and long listings."
  (setq dired-listing-style (cond ((eq dired-listing-style 'compact) 'short)
                                  ((eq dired-listing-style 'short) 'long) (t 'compact)))
  (dired-refresh))

(defcommand dired-toggle-icons () nil
  "Toggle file icons."
  (setq dired-show-icons (not dired-show-icons))
  (dired-refresh))

(defcommand dired-sort-toggle () nil
  "Cycle the sort key, keeping the cursor on the same entry."
  (setq dired-sort (or (nth 1 (member dired-sort '(name type size time extension))) 'name))
  (dired-refresh)
  (message "Sort by %s" dired-sort))

(defcommand dired-sort-reverse-toggle () nil
  "Reverse the current order."
  (setq dired-sort-reverse (not dired-sort-reverse))
  (dired-refresh))

(defcommand dired-show-attributes () nil
  "Report all known attributes of the current entry."
  (let ((entry (dired--entry-at-point)))
    (if entry (message "%s %S" (car entry) (cdr entry)) (message "No file on this line"))))

(defcommand dired-do-chmod () nil
  "Set modes on local entries. Windows regular files accept 0444 or 0666."
  (let ((paths (dired--targets)))
    (cond ((null paths) (message "No files selected"))
          ((file-remote-p (car paths)) (message "Chmod needs local files"))
          (t (require 'dired-details)
             (minibuffer-read
              (format (if (eq (host-system-type) 'windows-nt)
                          "Chmod %s to (0444 read-only, 0666 clear):" "Chmod %s to:")
                      (dired--file-count paths))
              (lambda (text)
                (let ((mode (dired--octal-mode text)) (done 0) (failed nil))
                  (if (not mode) (message "Invalid mode: %s" text)
                      (progn
                        (dolist (path paths)
                          (let ((result (set-file-modes path mode)))
                            (if (eq (car result) 'ok) (setq done (+ done 1))
                                (setq failed (cons (format "%s: %s" path (nth 2 result)) failed)))))
                        (dired-refresh)
                        (message "Chmod: %d changed. %s" done (string-join failed ", "))))))
              nil nil)))))

(defun dired--relative-link (source destination)
  "Relative path from DESTINATION's directory to local Unix SOURCE."
  (let ((from (split-string (directory-file-name (file-name-directory destination)) "/"))
        (to (split-string source "/")) (up ""))
    (while (and from to (equal (car from) (car to)))
      (setq from (cdr from) to (cdr to)))
    (dolist (part from) (unless (equal part "") (setq up (concat up "../"))))
    (if (and (null to) (equal up "")) "." (concat up (string-join to "/")))))

(defun dired--link (kind)
  "Use the same destination prompt and marked-file rules as Copy."
  (let ((paths (dired--targets)))
    (cond ((null paths) (message "No files selected"))
          ((file-remote-p (car paths)) (message "Links need local Unix paths"))
          (t (dired--transfer
              "Link" paths (dired--directory)
              (lambda (path to)
                (let* ((source (directory-file-name path))
                       (result (cond ((eq kind 'hard) (add-name-to-file source to))
                                     ((eq kind 'relative)
                                      (make-symbolic-link (dired--relative-link source to) to))
                                     (t (make-symbolic-link source to)))))
                  (unless (eq (car result) 'ok) (message "%s: %s" to (nth 2 result)))
                  (eq (car result) 'ok))))))))

(defcommand dired-do-symlink () nil "Create absolute symbolic links." (dired--link 'absolute))
(defcommand dired-do-relsymlink () nil "Create relative symbolic links." (dired--link 'relative))
(defcommand dired-do-hardlink () nil "Create hard links." (dired--link 'hard))

(defcommand wdired-change-to-wdired-mode () nil
  "Edit names in place. Finish with C-c C-c or discard with C-c C-k."
  (require 'wdired)
  (wdired--begin))

(define-key 'dired-mode "(" 'dired-hide-details-mode)
(define-key 'dired-mode "s" 'dired-sort-toggle)
(define-key 'dired-mode "r" 'dired-sort-reverse-toggle)
(define-key 'dired-mode "I" 'dired-toggle-icons)
(define-key 'dired-mode "=" 'dired-show-attributes)
(define-key 'dired-mode "M" 'dired-do-chmod)
(define-key 'dired-mode "S" 'dired-do-symlink)
(define-key 'dired-mode "Y" 'dired-do-relsymlink)
(define-key 'dired-mode "H" 'dired-do-hardlink)
(define-key 'dired-mode "C-x C-q" 'wdired-change-to-wdired-mode)

;; ---------------------------------------------------------------------------
;; Keys
;; ---------------------------------------------------------------------------
;;
;; What the mode does not bind falls through to the global keymap; the
;; buffer is read-only, so nothing needs unbinding.

(define-key 'dired-mode "<ret>" 'dired-find-file)
;; A double click on a line chooses it, as Return does: the `mouse' page.
(put 'dired-mode 'double-click-command 'dired-find-file)
(define-key 'dired-mode "o" 'dired-find-file-other-window)
(define-key 'dired-mode "^" 'dired-up-directory)
(define-key 'dired-mode "g" 'dired-refresh)
(define-key 'dired-mode "D" 'dired-do-delete)
(define-key 'dired-mode "R" 'dired-do-rename)
(define-key 'dired-mode "C" 'dired-do-copy)
(define-key 'dired-mode "!" 'dired-do-shell-command)
(define-key 'dired-mode "m" 'dired-mark)
(define-key 'dired-mode "d" 'dired-flag-file-deletion)
(define-key 'dired-mode "u" 'dired-unmark)
(define-key 'dired-mode "<backspace>" 'dired-unmark-backward)
(define-key 'dired-mode "U" 'dired-unmark-all-marks)
(define-key 'dired-mode "t" 'dired-toggle-marks)
(define-key 'dired-mode "x" 'dired-do-flagged-delete)

(define-key 'dired-mode "n" 'next-line)
(define-key 'dired-mode "p" 'previous-line)
(define-key 'dired-mode "q" '(close-buffer dired-buffer-name))

;; The Dired menu, on the bar of a listing: the `menus' page.
(menu-bar-add '("Dired" "Open") 'dired-find-file nil :mode 'dired-mode)
(menu-bar-add '("Dired" "Open in Other Window") 'dired-find-file-other-window nil
              :mode 'dired-mode)
(menu-bar-add '("Dired" "Up Directory") 'dired-up-directory nil :mode 'dired-mode)
(menu-bar-add '("Dired" "Refresh") 'dired-refresh nil :mode 'dired-mode)
(menu-bar-add '("Dired" "--mark") nil nil :mode 'dired-mode)
(menu-bar-add '("Dired" "Mark") 'dired-mark nil :mode 'dired-mode)
(menu-bar-add '("Dired" "Flag for Deletion") 'dired-flag-file-deletion nil
              :mode 'dired-mode)
(menu-bar-add '("Dired" "Unmark") 'dired-unmark nil :mode 'dired-mode)
(menu-bar-add '("Dired" "Unmark All") 'dired-unmark-all-marks nil :mode 'dired-mode)
(menu-bar-add '("Dired" "Toggle Marks") 'dired-toggle-marks nil :mode 'dired-mode)
(menu-bar-add '("Dired" "--do") nil nil :mode 'dired-mode)
(menu-bar-add '("Dired" "Copy...") 'dired-do-copy nil :mode 'dired-mode)
(menu-bar-add '("Dired" "Rename...") 'dired-do-rename nil :mode 'dired-mode)
(menu-bar-add '("Dired" "Delete...") 'dired-do-delete nil :mode 'dired-mode)
(menu-bar-add '("Dired" "Delete Flagged...") 'dired-do-flagged-delete nil
              :mode 'dired-mode)
(menu-bar-add '("Dired" "Shell Command...") 'dired-do-shell-command nil
              :mode 'dired-mode)
(menu-bar-add '("Dired" "Listing Style") 'dired-hide-details-mode nil :mode 'dired-mode)
(menu-bar-add '("Dired" "Icons") 'dired-toggle-icons nil :mode 'dired-mode)
(menu-bar-add '("Dired" "Sort") 'dired-sort-toggle nil :mode 'dired-mode)
(menu-bar-add '("Dired" "Reverse Order") 'dired-sort-reverse-toggle nil :mode 'dired-mode)
(menu-bar-add '("Dired" "Attributes") 'dired-show-attributes nil :mode 'dired-mode)
(menu-bar-add '("Dired" "Edit File Names") 'wdired-change-to-wdired-mode nil :mode 'dired-mode)
(menu-bar-add '("Dired" "Change Permissions...") 'dired-do-chmod nil :mode 'dired-mode)
(menu-bar-add '("Dired" "Symbolic Link...") 'dired-do-symlink nil :mode 'dired-mode)
(menu-bar-add '("Dired" "Relative Symbolic Link...") 'dired-do-relsymlink nil :mode 'dired-mode)
(menu-bar-add '("Dired" "Hard Link...") 'dired-do-hardlink nil :mode 'dired-mode)
(menu-bar-add '("Dired" "--find") nil nil :mode 'dired-mode)
(menu-bar-add '("Dired" "Find File Below...") 'dired-find-recursive nil
              :mode 'dired-mode)
(menu-bar-add '("Dired" "Close") '(close-buffer dired-buffer-name) nil
              :mode 'dired-mode)


;; ---------------------------------------------------------------------------
;; Finding a file anywhere below here
;; ---------------------------------------------------------------------------
;;
;; The files come from `file-index', which walks the tree in the background
;; and keeps what it found: the prompt opens at once, and each Tab asks the
;; index again, so a walk still out adds to the candidates as it goes.

(defvar find-file-recursive-ignore
  '(".git" ".hg" ".svn" ".jj"
    "target" "build" "dist" "out"
    "node_modules" "vendor" ".venv" "venv" "__pycache__"
    ".cache" ".mypy_cache" ".pytest_cache" ".tox")
  "Directory names `dired-find-recursive' never goes into, at any depth.")

(defvar find-file-recursive-ignore-files '(".gitignore")
  "The files whose lines, in the syntax of a .gitignore, say what
`dired-find-recursive' leaves out in their directory and under it.")

(defvar find-file-recursive-limit 100000
  "How many files `dired-find-recursive' offers before it stops, saying so.")

(defun find-file-recursive--index (directory)
  "The index of the files under DIRECTORY worth offering, as (STATE PATHS)."
  (file-index directory
              (mapcar (lambda (name) (concat name "/")) find-file-recursive-ignore)
              find-file-recursive-ignore-files
              find-file-recursive-limit))

(defun dired-find-recursive--candidates (input)
  "The files under the prompt's directory that match INPUT, best first."
  (fuzzy-filter input
                (nth 1 (find-file-recursive--index dired--recursive-directory))))

(defcommand dired-find-recursive () nil
  "Open a file from anywhere under the working directory, choosing it by any
part of its path."
  (let* ((directory (expand-file-name "."))
         (index (find-file-recursive--index directory))
         (state (car index))
         (found (length (nth 1 index))))
    (cond
     ((and (eq state 'complete) (= found 0))
      (message "No files under %s" directory))
     (t (progn
          (setq dired--recursive-directory directory)
          (cond
           ((eq state 'truncated)
            (message "%s files (truncated at %s -- narrow the directory or raise find-file-recursive-limit)"
                     found find-file-recursive-limit))
           ((eq state 'walking)
            (message "Still listing the files under %s: %s so far" directory found)))
          (minibuffer-read "Find file recursively:"
                           (lambda (path)
                             (if (string= path "")
                                 nil
                                 (find-file-async (expand-file-name path directory))))
                           'dired-find-recursive--candidates
                           nil))))))

;; The directory the open prompt finds files under.
(setq dired--recursive-directory nil)

(define-key nil "C-x d" 'dired)
(define-key nil "C-x C-r" 'dired-find-recursive)

;; What `find-file' hands a directory to.
(setq *open-directory-callback* 'dired)

;; The header and the directories, coloured, and the marked and flagged
;; entries: the header is the one line that does not start with a mark, or a
;; blank, and then a blank.
(add-syntax-rule 'dired-mode "^(?:[^ *D]|[*D][^ ]).*:$" 'keyword)
(add-syntax-rule 'dired-mode "^. (.*/)$" 'function 1)
(define-face 'dired-marked "yellow" nil '("bold"))
(define-face 'dired-flagged "red" nil '("bold"))
(add-syntax-rule 'dired-mode "^\\* .*$" 'dired-marked)
(add-syntax-rule 'dired-mode "^D .*$" 'dired-flagged)

(log "End of the dired.lisp")
(provide 'dired)
