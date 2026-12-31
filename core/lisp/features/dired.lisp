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
  (setq dired--marks (seq-remove (lambda (pair) (equal (car pair) path)) dired--marks)))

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
  (let ((found (seq-filter (lambda (pair) (equal (cdr pair) mark)) dired--marks)))
    (and found (dired--in-listing-order (mapcar 'car found)))))

(defun dired--in-listing-order (paths)
  "PATHS, those still listed, in the order the listing shows them."
  (let ((directory (dired--directory)) (marked (listed--map paths)))
    (seq-filter (lambda (path) (map-elt marked path))
                (mapcar (lambda (entry) (concat directory (dired--entry-name entry)))
                        (dired--entries)))))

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

(defvar dired--rows-at-once 1000
  "How many entries are drawn before the keys typed meanwhile are looked at.")

;; What draws the rest of a listing with more entries than that.
(setq dired--timer nil)

(defun dired--rows (directory entries pos widths)
  "The rows of ENTRIES, the first of which begins at POS, as (TEXT FIELDS ICONS).
FIELDS has for each entry the ranges of its permissions, or nil, and of its
name, in characters; ICONS has pairs of a position and what is shown there.
WIDTHS is the answer of `dired--owner-widths' for the whole listing."
  (let ((detailed (not (eq dired-listing-style 'compact))) (lines nil) (fields nil) (icons nil))
    (when detailed (require 'dired-details))
    (when dired-show-icons (require 'dired-icons))
    (dolist (entry entries)
      (let* ((name (car entry)) (display (dired--one-line name))
             (path (concat directory (dired--entry-name entry)))
             (prefix (concat (or (dired--mark-of path) " ") " "
                             (if detailed (dired--details entry widths) "")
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
        (setq fields (cons (list mode (list start (+ start (length display)))) fields)
              lines (cons text lines) pos (+ pos (length text)))))
    (list (string-join (reverse lines) "") (reverse fields) (reverse icons))))

(defun dired--append (rows)
  "Add ROWS, an answer of `dired--rows', at the end of the listing."
  (goto-char (point-max))
  (insert (car rows))
  (dolist (icon (nth 2 rows))
    (make-virtual-text (car icon) (cdr icon) 'default 0 'dired-icon))
  (buffer-put 'dired--fields (append (buffer-get 'dired--fields) (nth 1 rows))))

(defun dired--render (directory entries anchor fallback)
  "Replace the view with ENTRIES, those of DIRECTORY. Point goes to the entry
called ANCHOR or, without it, to the line FALLBACK.

Of many entries only the first are drawn here, and `dired--draw-more' adds the
others: drawing a row spends fuel, and a command has only so much."
  (let* ((header (concat (dired--one-line directory) ":\n  ..\n"))
         (found (and anchor (seq-position (mapcar 'car entries) anchor)))
         (line (if found (+ found 3) (min fallback (+ (length entries) 2))))
         (widths (when (eq dired-listing-style 'long)
                   (require 'dired-details)
                   (dired--owner-widths entries)))
         (first (seq-take entries dired--rows-at-once))
         ;; Before the view is touched, so that an error leaves it as it was.
         (rows (dired--rows directory first (length header) widths))
         (rest (nthcdr (length first) entries))
         (drawn (+ (length first) 2)))
    (when dired--timer (cancel-timer dired--timer) (setq dired--timer nil))
    (set-buffer-read-only nil)
    (unwind-protect
        (progn
          (clear-virtual-text 'dired-icon)
          (clear-buffer)
          (insert header)
          (set-buffer-directory directory)
          (buffer-put 'dired--directory directory)
          (buffer-put 'dired--entries entries)
          (buffer-put 'dired--fields nil)
          (dired--append rows)
          (buffer-put 'dired--tick (buffer-modified-tick))
          (set-buffer-modified-p nil))
      (set-buffer-read-only t))
    ;; On the header, where no key acts on a file, until the line is drawn.
    (goto-line (if (> line drawn) 1 line))
    (buffer-put 'dired--undrawn
                (and rest (list rest drawn widths dired-listing-style
                                (and (> line drawn) line))))
    (when rest (setq dired--timer (run-with-timer 0 nil 'dired--draw-more)))))

(defun dired--draw-more ()
  "Draw the next rows of the listing, then come back for the others."
  (setq dired--timer nil)
  (when (member dired-buffer-name (all-buffer-names))
    (with-current-buffer dired-buffer-name
      (lambda ()
        (let ((undrawn (buffer-get 'dired--undrawn)) (tick (buffer-get 'dired--tick)))
          ;; Not after a text somebody else has changed.
          (when (and undrawn (or (null tick) (equal tick (buffer-modified-tick))))
            (apply 'dired--draw-rows undrawn)
            (when tick (buffer-put 'dired--tick (buffer-modified-tick)))))))))

(defun dired--draw-rows (entries drawn widths style line)
  "Add the first of ENTRIES below the DRAWN lines of the listing, in STYLE and
WIDTHS, and go to LINE if it is one of them and point still waits for it."
  (let* ((outer dired-listing-style) (here (point))
         (next (seq-take entries dired--rows-at-once))
         (rest (nthcdr (length next) entries))
         (now (+ drawn (length next)))
         (reached (and line (<= line now))))
    (unwind-protect
        (progn
          ;; Closing the sidebar changes it, and the listing keeps its own.
          (setq dired-listing-style style)
          (set-buffer-read-only nil)
          (dired--append (dired--rows (dired--directory) next (point-max) widths))
          (set-buffer-modified-p nil))
      (set-buffer-read-only t)
      (setq dired-listing-style outer))
    (goto-char here)
    (when (and reached (= (line-number-at-point) 1)) (goto-line line))
    (buffer-put 'dired--undrawn (and rest (list rest now widths style (if reached nil line))))
    (when rest (setq dired--timer (run-with-timer 0 nil 'dired--draw-more)))))

(defun dired--read-directory (directory anchor fallback)
  "Keep the last good listing on errors, including errors from remote hosts."
  (let ((result (directory-files-and-attributes directory)))
    (if (eq (car result) 'ok)
        (progn
          (unless (equal (current-buffer) dired-buffer-name)
            (buffer-create dired-buffer-name :mode 'dired-mode :role 'view)
            (unless (dired--sidebar-select) (switch-to-buffer dired-buffer-name)))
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
   (t (dired--find-file path))))

(defun dired--find-file (path)
  "Open the file PATH in this window, or beside the sidebar when this is it."
  (when (dired--in-sidebar-p) (select-window (dired--main-window)))
  (find-file-async path))

(defcommand dired-find-file () nil
  "Open what the cursor is on, in this window, or beside the sidebar."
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
     ;; The sidebar has its files beside it already.
     ((dired--in-sidebar-p) (dired--find-file path))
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
;; The sidebar
;; ---------------------------------------------------------------------------
;;
;; The listing kept in a window of its own, the height of the frame, at the
;; left or the right of every tab until it is closed. No window is dedicated
;; to a buffer here: once a command has changed the windows, a hook puts the
;; sidebar back where it was closed, and gives a buffer that took its place
;; to the window beside it.

(defvar dired-sidebar-side 'left
  "The side `dired-sidebar' opens the listing at: left or right.")

(defvar dired-sidebar-width 30
  "How many columns the sidebar is opened with.")

(defvar dired-sidebar-listing-style 'compact
  "The `dired-listing-style' the sidebar is opened with.")

;; The side the sidebar is at, nil while it is closed.
(setq dired--sidebar nil)
;; The `dired-listing-style' to go back to when it closes.
(setq dired--sidebar-outer-style nil)

;; Of each tab: the sidebar's window, as (WINDOW SIDE), and the window last
;; selected beside it. Window ids mean nothing in a saved tab.
(tab-set-transient 'dired--sidebar-window t)
(tab-set-transient 'dired--main-window t)

(defun dired--listing-windows ()
  "The windows of this tab that show the listing, in layout order."
  (seq-filter (lambda (window) (equal (window-buffer window) dired-buffer-name))
              (window-list)))

(defun dired--sidebar-window ()
  "The sidebar's window in this tab, whatever it shows now, or nil."
  (let ((mine (tab-get 'dired--sidebar-window)))
    (if (and mine (member (car mine) (window-list)))
        (car mine)
        (dired--sidebar-restored))))

(defun dired--sidebar-restored ()
  "The sidebar's window in a layout put back with new ids, as `winner-undo'
does: the listing alone at its side of the frame. Nil when there is none."
  (let* ((state (window-state-get))
         (left (eq dired--sidebar 'left))
         (edge (and dired--sidebar (equal (car state) "cols")
                    (nth (if left 3 4) state)))
         (windows (dired--listing-windows)))
    (when (and edge windows (equal (car edge) "buffer")
               (equal (nth 1 edge) dired-buffer-name))
      (let ((window (car (if left windows (last windows)))))
        (tab-put 'dired--sidebar-window (list window dired--sidebar))
        window))))

(defun dired--in-sidebar-p ()
  "Whether the window with the focus is the sidebar."
  (and dired--sidebar (equal (selected-window) (dired--sidebar-window))))

(defun dired--main-window ()
  "The window files open in from the sidebar: the last selected beside it."
  (let* ((side (dired--sidebar-window))
         (beside (seq-filter (lambda (window) (not (equal window side))) (window-list)))
         (last-one (tab-get 'dired--main-window)))
    (if (member last-one beside) last-one (car beside))))

(defun dired--sidebar-note-selected (selected previous)
  "Remember SELECTED as the window to open files in, unless it is the sidebar
or shows something only to be read, as a list at the bottom does."
  (when (and dired--sidebar
             (not (equal selected (dired--sidebar-window)))
             (not (buffer-role-derived-p (buffer-role (window-buffer selected)) 'view)))
    (tab-put 'dired--main-window selected)))

(defun dired--unrecorded (action)
  "Call ACTION, keeping what it does to the windows out of `winner-undo',
which would otherwise undo the sidebar, see it put back, and go no further."
  (let ((recording (and (boundp 'winner-mode) winner-mode)))
    (when recording (setq winner-mode nil))
    (unwind-protect (funcall action)
      (when recording (setq winner-mode recording)))))

(defun dired--selected-leaf (tree)
  "The window with the focus in TREE, a window configuration."
  (if (member (car tree) '("rows" "cols"))
      (or (dired--selected-leaf (nth 3 tree)) (dired--selected-leaf (nth 4 tree)))
      (and (nth 5 tree) tree)))

(defun dired--leave-listing-windows ()
  "Close the windows of this tab showing the listing, or have the only one
show another buffer: the listing goes to the sidebar."
  (dolist (window (dired--listing-windows))
    (if (> (count-windows) 1)
        (delete-window window)
        (progn
          (select-window window)
          (switch-to-buffer (or (other-buffer dired-buffer-name)
                                (buffer-create "*scratch*")))))))

(defun dired--sidebar-install ()
  "Put the listing at its side of this tab, the height of the frame, leaving
the focus where it was. The windows get new ids."
  (dired--unrecorded
   (lambda ()
     (dired--leave-listing-windows)
     (let ((rest (current-window-configuration)) (leaf nil))
       ;; A configuration names a buffer by a token only another one gives:
       ;; shown here for a moment, the listing gets its own.
       (switch-to-buffer dired-buffer-name)
       (setq leaf (dired--selected-leaf (current-window-configuration))
             leaf (list (car leaf) (nth 1 leaf) (nth 2 leaf) 0 0 nil nil))
       (if (set-window-configuration
            (if (eq dired--sidebar 'left)
                (list "cols" "first" dired-sidebar-width leaf rest)
                (list "cols" "second" dired-sidebar-width rest leaf)))
           (let ((windows (dired--listing-windows)))
             (tab-put 'dired--sidebar-window (list (car windows) dired--sidebar))
             (tab-put 'dired--main-window (selected-window)))
           (set-window-configuration rest))))))

(defun dired--sidebar-remove (window)
  "Close WINDOW, the sidebar of this tab, unless it is the only one."
  (tab-put 'dired--sidebar-window nil)
  (when (and (member window (window-list)) (> (count-windows) 1))
    (dired--unrecorded
     (lambda ()
       (when (equal (selected-window) window)
         (select-window (car (seq-filter (lambda (other) (not (equal other window)))
                                         (window-list)))))
       (delete-window window)))))

(defun dired--sidebar-give-back (window)
  "Show the listing again in WINDOW, the sidebar, and what took its place in
the window beside it, with the focus if it had it."
  (let ((name (window-buffer window)) (here (selected-window)) (at nil))
    (select-window window)
    (setq at (point))
    (switch-to-buffer dired-buffer-name)
    (select-window (dired--main-window))
    (switch-to-buffer name)
    ;; A window that showed NAME already has a point of its own.
    (goto-char at)
    (unless (equal here window) (select-window here))))

(defun dired--sidebar-keep (&rest ignored)
  "Make this tab agree with the sidebar, once its windows have changed."
  (let ((mine (tab-get 'dired--sidebar-window)))
    ;; Closed, or moved to the other side, while another tab was in view.
    (when (and mine (not (eq (nth 1 mine) dired--sidebar)))
      (dired--sidebar-remove (car mine))))
  (when dired--sidebar
    (let ((window (dired--sidebar-window)))
      (cond
       ;; The listing was closed, and the sidebar with it.
       ((not (member dired-buffer-name (all-buffer-names))) (dired--sidebar-close))
       ((or (null window) (= (count-windows) 1))
        ;; Not under a prompt or a list at the bottom: closing those changes
        ;; the windows, and brings here again.
        (when (window-configuration-ready-p) (dired--sidebar-install)))
       ;; A prompt keeps the focus, and Wdired shows its preview here.
       ((and (not (equal (window-buffer window) dired-buffer-name))
             (member (selected-window) (window-list))
             (not (buffer-get 'wdired--session dired-buffer-name)))
        (dired--sidebar-give-back window))))))

(defun dired--sidebar-select ()
  "Give the focus to the sidebar and return t, or nil when there is none."
  (when dired--sidebar
    (dired--sidebar-keep)
    (let ((window (dired--sidebar-window)))
      (and window (equal (window-buffer window) dired-buffer-name)
           (select-window window)))))

(defun dired--sidebar-open (side)
  "Open the sidebar at SIDE, or move it there, and give it the focus. It shows
the directory last listed, or else the working directory."
  (cond
   ((not (member side '(left right))) (message "The sidebar goes left or right, not %s" side))
   ((not (window-configuration-ready-p))
    (message "Close the prompt or the list at the bottom first"))
   (t
    (unless dired--sidebar
      (setq dired--sidebar-outer-style dired-listing-style
            dired-listing-style dired-sidebar-listing-style))
    (setq dired--sidebar side)
    (if (member dired-buffer-name (all-buffer-names))
        (progn (dired--sidebar-select) (dired-refresh))
        (dired ".")))))

(defun dired--sidebar-close ()
  "Close the sidebar here, and in each other tab once it is selected."
  (when dired--sidebar
    (setq dired--sidebar nil
          dired-listing-style dired--sidebar-outer-style)
    (dired--sidebar-keep)))

(defcommand dired-sidebar () nil
  "Open the listing as a sidebar at `dired-sidebar-side', kept in every tab
until this closes it."
  (if dired--sidebar (dired--sidebar-close) (dired--sidebar-open dired-sidebar-side)))

(defcommand dired-sidebar-left () nil
  "Open the sidebar at the left of the frame, or move it there."
  (dired--sidebar-open 'left))

(defcommand dired-sidebar-right () nil
  "Open the sidebar at the right of the frame, or move it there."
  (dired--sidebar-open 'right))

(add-hook nil "window-configuration-change-hook" 'dired--sidebar-keep)
(add-hook nil "window-buffer-change-functions" 'dired--sidebar-keep)
(add-hook nil "window-selection-change-functions" 'dired--sidebar-note-selected)

(define-key nil "C-x C-d" 'dired-sidebar)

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
  (seq-filter (lambda (path)
                (and (file-directory-p path)
                     (let ((count (directory-entry-count path)))
                       (and count (> count 0)))))
              paths))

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
          ((string-empty-p answer) (message "Nothing done"))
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
        (failed (seq-count 'null outcomes)) (done (seq-count 'identity outcomes)))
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
  (let ((paths (dired--targets)))
    (cond
     ((dired--parent-entry-p) (message "Refusing to rename .."))
     ((null paths) (message "No file on this line"))
     (t (dired--rename paths)))))

(defun dired--rename (paths)
  "Ask for the new name of PATHS, or the directory they go into, and move them."
  ;; The directory is read now: in the callback the current buffer may be
  ;; another.
  (dired--transfer "Rename" paths (dired--directory)
                   (lambda (path to)
                     (let ((outcome (rename-file path to)))
                       (if outcome (dired--forget-mark path))
                       outcome))))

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

(defun dired--ask-new (what action)
  "Ask for the name of a new WHAT, a word for the question, in the directory
being listed, then call ACTION with its path if nothing is there yet."
  (let ((directory (dired--directory)))
    (if (null directory)
        (message "No directory is listed here")
        (minibuffer-read
         (format "New %s in %s:" what (abbreviate-file-name directory))
         (lambda (answer)
           (let ((path (dired--destination directory answer)))
             (cond
              ((string-empty-p answer) (message "Nothing done"))
              ((file-exists-p path) (message "%s is there already" path))
              (t (funcall action path)))))
         nil nil))))

(defun dired--reveal (path)
  "Read the listing again, with the cursor on PATH when it is listed there."
  (when (and (eq (major-mode) 'dired-mode) (dired--directory))
    (dired--read-directory (dired--directory)
                           (if (equal (dired--parent path) (dired--directory))
                               (file-name-nondirectory (directory-file-name path))
                               (car (dired--entry-at-point)))
                           (line-number-at-point))))

(defun dired--make-empty-file (path)
  "Make an empty file at PATH, with the directories it needs, and return t;
nil, saying why, when it could not be made."
  (condition-case why
      (let ((parent (file-name-directory path)))
        (unless (file-directory-p parent) (make-directory parent t))
        ;; The last argument refuses a file made since the question.
        (write-region "" nil path nil 'quiet nil t)
        t)
    (error (message "Cannot create %s: %s" path (nth 1 why)) nil)))

(defcommand dired-create-empty-file () nil
  "Ask for a name and make an empty file of that name in the directory being
listed, with the directories the name goes through. From the sidebar, open it."
  (dired--ask-new
   "file"
   (lambda (path)
     (cond
      ((string-empty-p (file-name-nondirectory path)) (message "A file needs a name"))
      ;; `write-region' writes local files only.
      ((file-remote-p path)
       (dired--find-file path)
       (message "%s will be there once it is saved" path))
      ((dired--make-empty-file path)
       (dired--reveal path)
       (message "Created %s" path)
       (when (dired--in-sidebar-p) (dired--find-file path)))))))

(defcommand dired-create-directory () nil
  "Ask for a name and make a directory of that name in the one being listed,
with the directories the name goes through."
  (dired--ask-new
   "folder"
   (lambda (path)
     (if (make-directory path t)
         (progn (dired--reveal path) (message "Created %s" path))
         (message "Could not create %s -- see M-x switch-to-messages" path)))))

(defun dired--shell-line (command paths)
  "COMMAND with PATHS, quoted for the shell, put where a * standing alone in
it is, or else after it."
  (let ((quoted ""))
    (mapc (lambda (path)
            (setq quoted (concat quoted (if (string-empty-p quoted) "" " ")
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
           (if (string-empty-p command)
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
  (if (buffer-get 'dired--undrawn)
      (message "Still listing %s: try again in a moment" (dired--directory))
      (wdired--begin)))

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
(define-key 'dired-mode "N" 'dired-create-empty-file)
(define-key 'dired-mode "+" 'dired-create-directory)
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
(menu-bar-add '("Dired" "New File...") 'dired-create-empty-file nil :mode 'dired-mode)
(menu-bar-add '("Dired" "New Folder...") 'dired-create-directory nil :mode 'dired-mode)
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
(menu-bar-add '("Dired" "--sidebar") nil nil :mode 'dired-mode)
(menu-bar-add '("Dired" "Sidebar on the Left") 'dired-sidebar-left nil :mode 'dired-mode)
(menu-bar-add '("Dired" "Sidebar on the Right") 'dired-sidebar-right nil :mode 'dired-mode)
(menu-bar-add '("Dired" "Close Sidebar") 'dired-sidebar 'dired--sidebar :mode 'dired-mode)
(menu-bar-add '("Dired" "Close") '(close-buffer dired-buffer-name) nil
              :mode 'dired-mode)

;; The context menu of a listing. A right click puts the cursor on the entry
;; under it first.

(defun dired--clicked ()
  "What the context menu acts on: the entry under the cursor, with the other
marked ones when it is marked itself, so that a click on one file never
deletes others marked before; nil off an entry."
  (let ((path (dired--path-here)))
    (cond ((or (null path) (dired--parent-entry-p)) nil)
          ((equal (dired--mark-of path) dired-marker-char) (dired--targets))
          (t (list path)))))

(context-menu-add 'dired-mode "Open" 'dired-find-file 'dired--path-here)
(context-menu-add 'dired-mode "--new" nil)
(context-menu-add 'dired-mode "New File..." 'dired-create-empty-file 'dired--directory)
(context-menu-add 'dired-mode "New Folder..." 'dired-create-directory 'dired--directory)
(context-menu-add 'dired-mode "--change" nil)
(context-menu-add 'dired-mode "Rename..." '(dired--rename (dired--clicked)) 'dired--clicked)
(context-menu-add 'dired-mode "Delete..." '(dired--delete (dired--clicked)) 'dired--clicked)
(context-menu-add 'dired-mode "--refresh" nil)
(context-menu-add 'dired-mode "Refresh" 'dired-refresh)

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
                             (if (string-empty-p path)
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
