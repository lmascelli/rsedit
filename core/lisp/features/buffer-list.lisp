;;; buffer-list --- the buffers you have, in a buffer.
;;;
;;; C-x b switches to a buffer chosen by completion, and C-x C-b lists them,
;;; one per line, with keys to switch to them, and to mark them, as Emacs'
;;; Buffer Menu does, to be saved and killed together. Both offer the buffers
;;; `listed-buffer-names' gives. User manual: the
;;; `buffers' page.
;;; Design: `doc/architettura-editor.typ, <mod-buffer-list>`.

(require 'commands)
(require 'debug)

(make-mode 'buffer-list-mode)

(defconst buffer-list-buffer-name "*Buffer List*"
  "The buffer the listing is shown in, which lists itself too.")

(defconst buffer-list-name-column 4
  "The column the names start at, after the mark, the save flag, the modified
flag and a space.")

(defconst buffer-list-name-width 24
  "How many columns the names take. A longer name pushes the rest of its line
along rather than being cut.")

(defconst buffer-list-mode-width 20
  "How many columns the mode names take, by the same rule.")

;; ---------------------------------------------------------------------------
;; Drawing
;; ---------------------------------------------------------------------------

(defun buffer-list--pad (text width)
  "TEXT followed by enough spaces to reach WIDTH, or TEXT if it is longer."
  (if (>= (length text) width)
      (concat text " ")
      (concat text (make-string (- width (length text)) " "))))

;; ---------------------------------------------------------------------------
;; Marks
;; ---------------------------------------------------------------------------
;;
;; As in Emacs' Buffer Menu: the first column is > for a buffer marked for D
;; and S, or D for one flagged to be killed by x; the second is S for one
;; flagged to be saved by x; the third is * for one with unsaved changes. Kept
;; by name, so that the listing drawn again shows them where they were.

;; The marks, as (NAME . MARK), MARK > or D.
(setq buffer-list--marks nil)

;; The buffers flagged to be saved by x.
(setq buffer-list--saves nil)

(defun buffer-list--mark-of (name)
  "The mark in NAME's first column, > or D, or nil."
  (let ((found (assoc name buffer-list--marks)))
    (if found (cdr found) nil)))

(defun buffer-list--without (name pairs)
  "PAIRS, an association list, without NAME's entry."
  (let ((kept nil))
    (mapc (lambda (pair) (unless (equal (car pair) name) (setq kept (cons pair kept))))
          pairs)
    (reverse kept)))

(defun buffer-list--forget (name)
  "Take NAME's marks away, both columns."
  (setq buffer-list--marks (buffer-list--without name buffer-list--marks))
  (let ((kept nil))
    (mapc (lambda (other) (unless (equal other name) (setq kept (cons other kept))))
          buffer-list--saves)
    (setq buffer-list--saves (reverse kept))))

(defun buffer-list--line (name)
  "The listing line for the buffer called NAME."
  (concat (let ((mark (buffer-list--mark-of name))) (if mark mark " "))
          (if (member name buffer-list--saves) "S" " ")
          (if (buffer-modified-p name) "* " "  ")
          (buffer-list--pad name buffer-list-name-width)
          (buffer-list--pad (symbol-name (major-mode name))
                            buffer-list-mode-width)
          (let ((file (buffer-file-name name))) (if file file ""))))

(defun buffer-list--redraw-line (name)
  "Write point's line again, for the buffer NAME, keeping point on it."
  (set-buffer-read-only nil)
  (beginning-of-line)
  (let ((start (point)))
    ;; The line worked out before the edit, which would make the listing
    ;; look modified to itself.
    (let ((line (buffer-list--line name)))
      (delete-region start (+ start (length (current-line))))
      (insert line))
    (goto-char start))
  (set-buffer-modified-p nil)
  (set-buffer-read-only t))

(defun buffer-list--draw ()
  "Fill the listing buffer with one line per buffer `listed-buffer-names'
gives."
  ;; Marks on buffers that have gone are forgotten with them.
  (let ((live (all-buffer-names)))
    (mapc (lambda (pair) (unless (member (car pair) live) (buffer-list--forget (car pair))))
          buffer-list--marks)
    (mapc (lambda (name) (unless (member name live) (buffer-list--forget name)))
          buffer-list--saves))
  ;; The lines worked out before the listing is written: written, it would
  ;; look modified to itself.
  (let ((lines (mapcar 'buffer-list--line (listed-buffer-names))))
    (set-buffer-read-only nil)
    (clear-buffer)
    (mapc (lambda (line) (insert line "\n")) lines))
  ;; Written by the listing, not by you: nothing to save.
  (set-buffer-modified-p nil)
  (set-buffer-read-only t))

(defun buffer-list--name-here ()
  "The live buffer named on the cursor's line, or nil."
  ;; Matched against the live names, not split on spaces, since a name may
  ;; contain them, nor cut at the column's width, which a long name runs
  ;; past: the longest live name the text starts with, ending there or at a
  ;; blank. A name no longer live means a stale listing: said, not acted on.
  (let ((line (current-line)))
    (if (<= (length line) buffer-list-name-column)
        nil
        (let ((rest (substring line buffer-list-name-column))
              (found nil))
          (mapc (lambda (name)
                  (if (and (string-prefix-p name rest)
                           (or (= (length name) (length rest))
                               (string= (substring rest (length name) (+ (length name) 1)) " "))
                           (or (null found) (> (length name) (length found))))
                      (setq found name)))
                (all-buffer-names))
          found))))

;; ---------------------------------------------------------------------------
;; The commands
;; ---------------------------------------------------------------------------

(defcommand buffer-list () nil
  "Show the buffers `listed-buffer-names' gives, every one unless a module
says otherwise, in a listing where keys switch to them and kill them."
  (buffer-create buffer-list-buffer-name :mode 'buffer-list-mode :role 'view)
  (switch-to-buffer buffer-list-buffer-name)
  (buffer-list--draw)
  (goto-line 1))

(defcommand buffer-list-refresh () nil
  "List the buffers again, keeping the cursor on the same line."
  (let ((here (line-number-at-point)))
    (buffer-list--draw)
    (goto-line here)))

(defcommand buffer-list-select () nil
  "Switch to the buffer on the cursor's line."
  (let ((name (buffer-list--name-here)))
    (if name
        (switch-to-buffer name)
        (message "No buffer on this line"))))

(defun buffer-list--change-mark (change)
  "Call CHANGE with the name on point's line to change its marks, draw the
line again, and go to the next one; say so when the line names no buffer."
  (let ((name (buffer-list--name-here)))
    (if name
        (progn (funcall change name) (buffer-list--redraw-line name))
        (message "No buffer on this line"))
    (next-line)))

(defcommand buffer-list-mark () nil
  "Mark the buffer on the cursor's line with >, for D and S, and go to the
next line."
  (buffer-list--change-mark
   (lambda (name)
     (setq buffer-list--marks
           (append (buffer-list--without name buffer-list--marks)
                   (list (cons name ">")))))))

(defcommand buffer-list-flag-kill () nil
  "Flag the buffer on the cursor's line with D, to be killed by x, and go to
the next line."
  (buffer-list--change-mark
   (lambda (name)
     (setq buffer-list--marks
           (append (buffer-list--without name buffer-list--marks)
                   (list (cons name "D")))))))

(defcommand buffer-list-flag-save () nil
  "Flag the buffer on the cursor's line with S, to be saved by x, and go to
the next line. A buffer that visits no file cannot be saved, and is not
flagged."
  (buffer-list--change-mark
   (lambda (name)
     (if (buffer-file-name name)
         (unless (member name buffer-list--saves)
           (setq buffer-list--saves (append buffer-list--saves (list name))))
         (message "%s visits no file" name)))))

(defcommand buffer-list-unmark () nil
  "Take the marks off the buffer on the cursor's line, and go to the next one."
  (buffer-list--change-mark 'buffer-list--forget))

(defcommand buffer-list-unmark-backward () nil
  "Go to the line above and take the marks off its buffer."
  (previous-line)
  (let ((name (buffer-list--name-here)))
    (if name
        (progn (buffer-list--forget name) (buffer-list--redraw-line name)))))

(defcommand buffer-list-unmark-all () nil
  "Take every mark off the listing."
  (setq buffer-list--marks nil)
  (setq buffer-list--saves nil)
  (buffer-list-refresh)
  (message "All marks removed"))

(defun buffer-list--marked (mark)
  "The buffers marked with MARK, in the order they are listed."
  (let ((out nil))
    (mapc (lambda (name) (if (equal (buffer-list--mark-of name) mark) (setq out (cons name out))))
          (all-buffer-names))
    (reverse out)))

(defun buffer-list--targets ()
  "What D and S act on: the buffers marked with >, or else the one on the
cursor's line, as a list of names; nil when there is neither."
  (let ((marked (buffer-list--marked ">")))
    (cond
     (marked marked)
     ((buffer-list--name-here) (list (buffer-list--name-here)))
     (t nil))))

;; ---------------------------------------------------------------------------
;; Saving and killing
;; ---------------------------------------------------------------------------

(defun buffer-list--save (names &optional after)
  "Save NAMES asynchronously in order, calling AFTER on completion; stop on failure."
  (if (null names)
      (when after (funcall after))
      (let ((name (car names)) (rest (cdr names)))
        (if (buffer-file-name name)
            (with-current-buffer name (lambda ()
              (save-buffer-async (lambda (ok)
                (when (member buffer-list-buffer-name (all-buffer-names))
                  (with-current-buffer buffer-list-buffer-name
                    (lambda () (buffer-list-refresh))))
                (when ok (buffer-list--save rest after))))))
            (progn (message "%s visits no file" name)
                   (buffer-list--save rest after))))))

(defun buffer-list--kill (names)
  "Kill NAMES, asking once first when some of them have unsaved changes: a
no keeps those, and kills the others."
  (let ((wanted nil) (modified nil))
    (mapc (lambda (name)
            (cond
             ;; Killed from inside, the listing would leave the cursor nowhere.
             ((string= name buffer-list-buffer-name) nil)
             ((buffer-modified-p name)
              (setq modified (cons name modified))
              (setq wanted (cons name wanted)))
             (t (setq wanted (cons name wanted)))))
          names)
    (setq wanted (reverse wanted))
    (setq modified (reverse modified))
    (cond
     ((and (member buffer-list-buffer-name names) (null wanted))
      (message "Use q to put the listing away"))
     ((null wanted) (message "No buffer on this line"))
     ((null modified) (buffer-list--killed wanted nil))
     (t (yes-or-no
         (if (= (length modified) 1)
             (format "%s has unsaved changes. Kill anyway?" (car modified))
             (format "%s buffers have unsaved changes. Kill them anyway?"
                     (length modified)))
         (lambda () (buffer-list--killed wanted nil modified))
         (lambda () (buffer-list--killed wanted modified)))))))

(defun buffer-list--close (name given-up)
  "Close the buffer NAME, and return t when it has gone. When GIVEN-UP, its
unsaved changes were asked about already, and are given up without a second
question. nil when it is still there: a module kept it open, perhaps asking a
question of its own, or could not ask one, another being up."
  (condition-case nil
      (if given-up (kill-buffer-without-saving name) (close-buffer name))
    (error nil)))

(defun buffer-list--killed (names kept &optional given-up)
  "Kill NAMES but those in KEPT, redraw, and say what happened. Those in
GIVEN-UP had unsaved changes, and the answer to the question about them was
yes: they are not asked about again. A buffer a module keeps open stays, with
its marks, and its question, when it asks one, is left up to be answered."
  (let ((killed nil) (open 0))
    (mapc (lambda (name)
            (unless (member name kept)
              (cond
               ((not (member name (all-buffer-names))) (buffer-list--forget name))
               ((buffer-list--close name (member name given-up))
                (buffer-list--forget name)
                (setq killed (cons name killed)))
               (t (setq open (+ open 1))))))
          names)
    ;; Back to the listing first: `close-buffer' may have shown another buffer
    ;; in the window. But not over a question a module asked on closing one:
    ;; its prompt is current then, and keeps the focus to be answered. The
    ;; redraw goes to the listing's own buffer either way, never to the
    ;; current one, which would be the prompt's.
    (unless (buffer-role-derived-p (buffer-role) 'prompt)
      (switch-to-buffer buffer-list-buffer-name))
    (with-current-buffer buffer-list-buffer-name (lambda () (buffer-list-refresh)))
    (let ((count (length killed)))
      (cond
       (kept (message "Killed %s, kept %s with unsaved changes" count (length kept)))
       ((> open 0) (message "Killed %s, %s still open" count open))
       ((= count 1) (message "Killed %s" (car killed)))
       (t (message "Killed %s buffers" count))))))

(defcommand buffer-list-kill () nil
  "Kill the buffers marked with >, or the one on the cursor's line, asking
once first when some have unsaved changes."
  (buffer-list--kill (buffer-list--targets)))

(defcommand buffer-list-save () nil
  "Save the buffers marked with >, or the one on the cursor's line."
  (let ((names (buffer-list--targets)))
    (if names
        (buffer-list--save names)
        (message "No buffer on this line"))))

(defcommand buffer-list-execute () nil
  "Save the buffers flagged with S, then kill those flagged with D, asking
once first when some of those have unsaved changes."
  (let ((saves buffer-list--saves)
        (kills (buffer-list--marked "D")))
    (cond
     ((and (null saves) (null kills)) (message "No buffers flagged with S or D"))
     (t (let ((done (lambda ()
                      (setq buffer-list--saves nil)
                      (if kills (buffer-list--kill kills) (buffer-list-refresh)))))
          (if saves (buffer-list--save saves done) (funcall done)))))))

;; ---------------------------------------------------------------------------
;; C-x b
;; ---------------------------------------------------------------------------

(defun switch-to-buffer-candidates (input &optional names)
  "The names among NAMES, or those `listed-buffer-names' gives, that match
INPUT, best first."
  (fuzzy-filter input (or names (listed-buffer-names))))

(defcommand switch-to-buffer-prompt (&optional arg) ("P")
  "Ask for a buffer by name, completing over those `listed-buffer-names'
gives, or with a prefix argument over every buffer, and switch to it: the one
used before this among them, with nothing typed, and a new one, made, for a
name no buffer has."
  ;; The names asked for once, as the prompt opens, and each key filters
  ;; them: a module's function may cost more than a key should.
  (let ((names (if arg (all-buffer-names) (listed-buffer-names))))
    (minibuffer-read "Switch to buffer:"
                     (lambda (name)
                       (cond ((string= name "") nil)
                             ((member name (all-buffer-names)) (switch-to-buffer name))
                             (t (buffer-create name)
                                (switch-to-buffer name))))
                     (lambda (input) (switch-to-buffer-candidates input names))
                     nil
                     :category 'buffer
                     :default (if arg (other-buffer) (listed-other-buffer names)))))

;; ---------------------------------------------------------------------------
;; C-x <left> and C-x <right>
;; ---------------------------------------------------------------------------
;;
;; A window remembers the buffers it showed, the most recent first, and
;; showing one puts the one it leaves at the front. Going back through that
;; list would then go back and forth between the last two: a walk keeps the
;; order it started from instead, and goes on while the window is as the
;; walk left it -- the same buffer, the same history -- as Emacs' previous
;; and next buffers of a window do. Anything else shown there since, or a
;; buffer of its history closed, starts a walk anew.

;; The walk going on: (WINDOW ORDER AT HISTORY), ORDER being the buffer the
;; window showed when the walk began followed by its history, AT where in
;; ORDER it is now, HISTORY the window's history as the last step left it.
;; nil when there is none.
(setq buffer-list--walk nil)

(defun buffer-list--walk-step (count)
  "Show in the focused window the buffer COUNT places further back in its
history, forward for a negative COUNT, going round; the names of buffers gone
since are passed over. Return the name shown, or nil after saying there is
no other."
  (let* ((window (selected-window))
         (walk buffer-list--walk)
         (going (and walk
                     (equal (car walk) window)
                     (equal (window-buffer) (nth (nth 2 walk) (nth 1 walk)))
                     (equal (window-history) (nth 3 walk))))
         (order (if going
                    (nth 1 walk)
                    (cons (window-buffer) (window-history))))
         (at (if going (nth 2 walk) 0))
         (live (all-buffer-names))
         (size (length order))
         (step (if (< count 0) -1 1))
         (left (abs count))
         (tried 0))
    (while (and (> left 0) (< tried size))
      (setq at (mod (+ at step size) size))
      (setq tried (+ tried 1))
      (when (and (member (nth at order) live)
                 (not (equal (nth at order) (window-buffer))))
        (setq left (- left 1))
        (setq tried 0)))
    (if (> left 0)
        (progn (setq buffer-list--walk nil)
               (message "No other buffer in this window's history")
               nil)
        (progn (switch-to-buffer (nth at order))
               (setq buffer-list--walk (list window order at (window-history)))
               (nth at order)))))

(defcommand previous-buffer (&optional count) ("p")
  "Show in this window the buffer it showed before, or COUNT buffers back;
again and again, further back, round to the first. The window's history is
what `window-history' gives: at most 16 buffers, the most recent first. In
Emacs, C-x <left>.

Example:
  (previous-buffer 2)"
  (buffer-list--walk-step (or count 1)))

(defcommand next-buffer (&optional count) ("p")
  "Undo `previous-buffer': show in this window the buffer the walk back came
from, or COUNT of them; with no walk going on, the oldest buffer of its
history, and round. In Emacs, C-x <right>.

Example:
  (next-buffer)"
  (buffer-list--walk-step (- (or count 1))))

(define-key nil "C-x b" 'switch-to-buffer-prompt)
(define-key nil "C-x C-b" 'buffer-list)
(define-key nil "C-x <left>" 'previous-buffer)
(define-key nil "C-x <right>" 'next-buffer)
(define-key nil "C-x C-<left>" 'previous-buffer)
(define-key nil "C-x C-<right>" 'next-buffer)

(define-key 'buffer-list-mode "<ret>" 'buffer-list-select)
;; A double click on a line chooses it, as Return does: the `mouse' page.
(put 'buffer-list-mode 'double-click-command 'buffer-list-select)
(define-key 'buffer-list-mode "m" 'buffer-list-mark)
(define-key 'buffer-list-mode "d" 'buffer-list-flag-kill)
(define-key 'buffer-list-mode "k" 'buffer-list-flag-kill)
(define-key 'buffer-list-mode "s" 'buffer-list-flag-save)
(define-key 'buffer-list-mode "u" 'buffer-list-unmark)
(define-key 'buffer-list-mode "<backspace>" 'buffer-list-unmark-backward)
(define-key 'buffer-list-mode "U" 'buffer-list-unmark-all)
(define-key 'buffer-list-mode "x" 'buffer-list-execute)
(define-key 'buffer-list-mode "D" 'buffer-list-kill)
(define-key 'buffer-list-mode "S" 'buffer-list-save)
(define-key 'buffer-list-mode "g" 'buffer-list-refresh)
(define-key 'buffer-list-mode "n" 'next-line)
(define-key 'buffer-list-mode "p" 'previous-line)
(define-key 'buffer-list-mode "q" '(close-buffer buffer-list-buffer-name))

;; The Buffer List menu, on the bar of the list: the `menus' page.
(menu-bar-add '("Buffer List" "Switch to Buffer") 'buffer-list-select nil
              :mode 'buffer-list-mode)
(menu-bar-add '("Buffer List" "Refresh") 'buffer-list-refresh nil
              :mode 'buffer-list-mode)
(menu-bar-add '("Buffer List" "--mark") nil nil :mode 'buffer-list-mode)
(menu-bar-add '("Buffer List" "Mark") 'buffer-list-mark nil :mode 'buffer-list-mode)
(menu-bar-add '("Buffer List" "Flag to Kill") 'buffer-list-flag-kill nil
              :mode 'buffer-list-mode)
(menu-bar-add '("Buffer List" "Flag to Save") 'buffer-list-flag-save nil
              :mode 'buffer-list-mode)
(menu-bar-add '("Buffer List" "Unmark") 'buffer-list-unmark nil
              :mode 'buffer-list-mode)
(menu-bar-add '("Buffer List" "Unmark All") 'buffer-list-unmark-all nil
              :mode 'buffer-list-mode)
(menu-bar-add '("Buffer List" "--do") nil nil :mode 'buffer-list-mode)
(menu-bar-add '("Buffer List" "Save and Kill Flagged") 'buffer-list-execute nil
              :mode 'buffer-list-mode)
(menu-bar-add '("Buffer List" "Save Marked") 'buffer-list-save nil
              :mode 'buffer-list-mode)
(menu-bar-add '("Buffer List" "Kill Marked") 'buffer-list-kill nil
              :mode 'buffer-list-mode)
(menu-bar-add '("Buffer List" "Close") '(close-buffer buffer-list-buffer-name) nil
              :mode 'buffer-list-mode)

;; The marks, coloured as dired's are.
(define-face 'dired-marked "yellow" nil '("bold"))
(define-face 'dired-flagged "red" nil '("bold"))
(add-syntax-rule 'buffer-list-mode "^>.*$" 'dired-marked)
(add-syntax-rule 'buffer-list-mode "^D.*$" 'dired-flagged)

(log "buffer-list loaded")
(provide 'buffer-list)
