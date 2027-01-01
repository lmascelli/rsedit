;;; multiple-cursors --- edit several ranges in one buffer.
;;;
;;; The commands, the keys and the settings are those of Emacs'
;;; multiple-cursors.el. While a buffer has more than one cursor, its
;;; `command-remapping' sends the commands of the keys here, and each acts at
;;; every cursor: typing, deleting and killing as one `replace-regions', the
;;; commands of `mc/cmds-to-run-for-all' one cursor after the other. Any other
;;; command runs once, and then at the other cursors too if you say so.
;;; User manual: the `multiple-cursors' page.
;;; Design: `doc/architettura-editor.typ, <modifiche-multiple>`.

(require 'commands)

;; ---------------------------------------------------------------------------
;; The settings
;; ---------------------------------------------------------------------------

(make-minor-mode 'multiple-cursors-mode "mc")
(make-minor-mode 'rectangular-region-mode "rr")

(defvar mc/max-cursors 256
  "The most cursors one buffer can have, or nil for no limit. A command that
would make more says so and leaves those there are.")

(defconst mc--motions
  '(forward-char backward-char forward-word backward-word
    next-line move-next-line previous-line move-previous-line
    beginning-of-line move-beginning-of-line end-of-line move-end-of-line
    back-to-indentation forward-paragraph backward-paragraph
    forward-sexp backward-sexp up-list backward-up-list down-list)
  "The commands that move point, of those run at every cursor.")

(defconst mc--edits
  '(upcase-word downcase-word capitalize-word transpose-chars transpose-words
    transpose-lines delete-horizontal-space just-one-space delete-blank-lines
    open-line join-line indent-for-tab-command comment-dwim)
  "The commands that change the text, of those run at every cursor.")

(defvar mc/cmds-to-run-for-all (append mc--motions mc--edits)
  "The commands run once at each cursor while there are several, beside those
that type, delete, kill and yank. A command that moves point, one that edits
around it, and one that acts on the region can all be here; one that asks
something, or goes to another buffer, cannot. A y to the question asked after
a command of neither list puts it here.

Example:
  (with-eval-after-load 'multiple-cursors
    (push 'surround-word mc/cmds-to-run-for-all))")

(defvar mc/cmds-to-run-once
  '(undo redo save-buffer write-file scroll-up-command scroll-down-command
    recenter other-window mouse-set-point mouse-select-word mouse-drag-to
    mouse-extend-region command-execute-prompt keyboard-quit)
  "The commands that act at the primary cursor alone while there are several,
and leave the others where they are. An n to the question asked after a
command of neither list puts it here.")

(defvar mc/always-run-for-all nil
  "Whether a command in neither `mc/cmds-to-run-for-all' nor
`mc/cmds-to-run-once' runs at every cursor without asking.")

(defvar mc/always-repeat-command nil
  "Whether `mc/repeat-command' repeats the command without asking.")

(defvar mc/edit-lines-empty-lines nil
  "What `mc/edit-lines' does with a line too short for the column: nil puts
the cursor at its end, pad adds spaces up to the column, ignore gives it no
cursor, and error makes no cursors at all.")

(defvar mc/insert-numbers-default 0
  "The number `mc/insert-numbers' starts from with no argument.")

(defvar mc/cycle-looping-behaviour 'continue
  "What `mc/cycle-forward' does past the last cursor and `mc/cycle-backward'
before the first: continue goes round, warn goes round and says so, stop stays
there, and error signals an error.")

(defvar mc/enclose-search-term nil
  "What an occurrence must be for the commands that mark more of them: nil for
any text like the selected one, words for whole words, symbols for whole
symbols. `mc/mark-all-words-like-this' and the like give it for themselves.")

(defvar hum/lines-to-expand 2
  "How many lines `mc-hide-unmatched-lines-mode' leaves in view above and
below each cursor.")

(defvar hum/placeholder "..."
  "What `mc-hide-unmatched-lines-mode' shows in the place of hidden lines.")

;; ---------------------------------------------------------------------------
;; The ranges
;; ---------------------------------------------------------------------------
;;
;; Ranges are (START END PRIMARY BACK GOAL), in buffer order: BACK says that
;; the caret is at START rather than END, GOAL is the column a run of vertical
;; motions steers by. The primary range is also the real selection. Positions
;; are valid for one buffer revision.

(defun mc--range (anchor caret primary &optional goal)
  "Return the range between ANCHOR and CARET."
  (list (min anchor caret) (max anchor caret) primary (< caret anchor) goal))

(defun mc--caret (range)
  "Return where the caret of RANGE is."
  (if (nth 3 range) (car range) (nth 1 range)))

(defun mc--anchor (range)
  "Return the end of RANGE its caret is not at."
  (if (nth 3 range) (nth 1 range) (car range)))

(defun mc--selected-p (range)
  "Return t when RANGE has text in it."
  (< (car range) (nth 1 range)))

(defun mc--primary (ranges)
  "Return the primary range in RANGES."
  (let ((primary nil))
    (dolist (range ranges)
      (when (nth 2 range) (setq primary range)))
    primary))

(defun mc--valid-p ()
  "Return t when the saved ranges still agree with the buffer and point."
  (let ((primary (mc--primary (buffer-get 'mc--ranges))))
    (and primary
         (= (buffer-get 'mc--tick) (buffer-modified-tick))
         (= (point) (mc--caret primary))
         (if (mc--selected-p primary)
             (and (use-region-p)
                  (= (region-beginning) (car primary))
                  (= (region-end) (nth 1 primary)))
             (or (not (use-region-p))
                 (= (region-beginning) (region-end)))))))

(defun mc--ranges ()
  "Return the ranges of the current buffer, or nil, ending the session, when
something else changed them."
  (if (mc--valid-p)
      (buffer-get 'mc--ranges)
    (mc--check)
    (message "Multiple cursor positions changed")
    nil))

(defun mc--erase ()
  "Remove secondary cursor decorations and state from the buffer."
  (when (buffer-get 'mc--ranges)
    (buffer-put 'command-remapping (buffer-get 'mc--previous-remapping))
    (mc--keep-rectangle))
  (mc--let-go)
  (minor-mode-off 'mc-hide-unmatched-lines-mode)
  (dolist (key '(mc--ranges mc--tick mc--extending mc--previous-remapping
                 mc--count mc--asked))
    (buffer-put key nil))
  (remove-overlays 'multiple-cursors)
  (clear-virtual-text 'multiple-cursors))

(defvar mc--counting nil
  "Whether the mode goes off and on only for the status line to count again.")

(defun mc--mode-changed ()
  "Restore the buffer's former command mappings when the mode goes off."
  (unless (or mc--counting (minor-mode-p 'multiple-cursors-mode)) (mc--erase)))

(defun mc--check ()
  "End the session if another command or a reload changed its positions."
  (unless (mc--valid-p) (minor-mode-off 'multiple-cursors-mode)))

(add-hook 'multiple-cursors-mode "minor-mode-hook" 'mc--mode-changed)
(add-hook 'multiple-cursors-mode "pre-command-hook" 'mc--before-command)
(add-hook 'multiple-cursors-mode "post-command-hook" 'mc--after-command)
(add-hook 'multiple-cursors-mode "after-revert-hook" 'mc/clear)

(defvar mc--shown 0
  "How many times the cursors have been set, anywhere: a kill that finds it as
the kill before left it goes on with that one.")

(defun mc--install-remapping ()
  "Send the commands of the keys of this buffer to the full cursor set."
  (when (buffer-get 'mc--ranges)
    (buffer-put 'command-remapping
                (append (mc--remapping) (buffer-get 'mc--previous-remapping)))))

(defun mc--count-in-status-line (count)
  "Turn the mode on, or on again, with COUNT cursors in the status line."
  (unless (equal count (buffer-get 'mc--count))
    ;; A buffer keeps the text its mode had when it went on.
    (make-minor-mode 'multiple-cursors-mode (format "mc:%d" count))
    (setq mc--counting t)
    (unwind-protect
        (progn (minor-mode-off 'multiple-cursors-mode)
               (minor-mode-on 'multiple-cursors-mode))
      (setq mc--counting nil))
    (buffer-put 'mc--count count)))

(defun mc--show (ranges &optional extending)
  "Install RANGES and draw the secondary selections and cursors. With
EXTENDING, motions from now on go on with the selections."
  (let* ((primary (mc--primary ranges))
         (anchor (mc--anchor primary)))
    (setq mc--shown (+ mc--shown 1))
    (goto-char (mc--caret primary))
    (if (mc--selected-p primary) (set-mark anchor) (deactivate-mark))
    (if (not (cdr ranges))
        (minor-mode-off 'multiple-cursors-mode)
      (let ((new (null (buffer-get 'mc--ranges))))
        (when new
          (mc--load-choices)
          (buffer-put 'mc--previous-remapping (buffer-get 'command-remapping)))
        (mc--count-in-status-line (length ranges))
        (buffer-put 'mc--ranges ranges)
        (when new (mc--install-remapping)))
      (buffer-put 'mc--extending extending)
      (buffer-put 'mc--tick (buffer-modified-tick))
      (remove-overlays 'multiple-cursors)
      (clear-virtual-text 'multiple-cursors)
      (dolist (range ranges)
        (unless (nth 2 range)
          (let ((start (car range)) (end (nth 1 range)))
            (if (< start end)
                (make-overlay start end 'region 100 'multiple-cursors)
              (if (or (= end (point-max))
                      (string= (buffer-substring end (+ end 1)) "\n"))
                  (make-virtual-text end " " 'region 100 'multiple-cursors)
                (make-overlay end (+ end 1) 'region 100 'multiple-cursors)))))))))

(defun mc--ready-p ()
  "Return t when cursors can be set in this buffer."
  (let ((why (minor-mode-refusal 'multiple-cursors-mode)))
    (cond (why (message "%s" why) nil)
          ((buffer-read-only-p) (message "Buffer is read-only") nil)
          (t t))))

(defun mc--current-ranges ()
  "Return the ranges of the current buffer, or, with one cursor, a list of the
range that is the selection, or point."
  (if (mc--valid-p)
      (buffer-get 'mc--ranges)
    (list (if (use-region-p)
              (mc--range (mc--other-end) (point) t)
            (mc--range (point) (point) t)))))

(defun mc--other-end ()
  "Return the end of the region point is not at."
  (if (= (point) (region-beginning)) (region-end) (region-beginning)))

(defun mc--too-many-p (count)
  "Return t, and say so, when COUNT cursors are more than one buffer can have."
  (when (and mc/max-cursors (> count mc/max-cursors))
    (message "Multiple cursors are limited to %d positions" mc/max-cursors)
    t))

(defun mc--report (ranges)
  "Show and count RANGES, keeping the previous set if there are too many."
  (unless (mc--too-many-p (length ranges))
    (mc--show ranges)
    (message "%d cursor(s)" (length ranges))))

(defun mc--without (ranges direction primary)
  "Return RANGES without the one at the end DIRECTION, next or previous, says.
With PRIMARY, the one now at that end is primary if the one taken was."
  (let* ((last (eq direction 'next))
         (order (if last (reverse ranges) ranges))
         (rest (cdr order)))
    (when (and primary rest (nth 2 (car order)))
      (setq rest (cons (mc--made-primary (car rest)) (cdr rest))))
    (if last (reverse rest) rest)))

(defun mc--made-primary (range)
  "Return RANGE as the primary one."
  (list (car range) (nth 1 range) t (nth 3 range) (nth 4 range)))

(defun mc--added (range ranges direction skip)
  "Return RANGES with RANGE at the end DIRECTION, next or previous, says; with
SKIP, in the place of the one there."
  (let ((next (eq direction 'next)))
    (when skip
      (when (nth 2 (if next (car (reverse ranges)) (car ranges)))
        (setq range (mc--made-primary range)))
      (setq ranges (mc--without ranges direction nil)))
    (if next (append ranges (list range)) (cons range ranges))))

(defun mc--char-p (position class)
  "Return t when the character at POSITION is of CLASS, a regexp."
  (and (>= position 0) (< position (point-max))
       (string-match-p class (buffer-substring position (+ position 1)))
       t))

(defun mc--enclosed-p (start end enclose)
  "Return t when the text from START to END is what ENCLOSE, a value of
`mc/enclose-search-term', asks for."
  (let ((class (cdr (assq enclose
                          '((words . "\\w") (symbols . "[-*\\w]"))))))
    (or (null class)
        (save-restriction
          (widen)
          (and (mc--char-p start class) (not (mc--char-p (- start 1) class))
               (mc--char-p (- end 1) class) (not (mc--char-p end class)))))))

(defun mc--strings (ranges)
  "Return the texts selected by RANGES, each once, the longest first."
  (sort (delete-dups (mc--texts (seq-filter 'mc--selected-p ranges)))
        (lambda (a b) (> (length a) (length b)))))

(defun mc--matches (strings from to back enclose &optional limit)
  "Return a range for each of STRINGS between FROM and TO, last first, or t
when there are too many: LIMIT, or 10000. BACK is where their carets are, and
ENCLOSE as for `mc--enclosed-p'."
  (let ((scan (save-excursion
                (save-restriction
                  (narrow-to-region from to)
                  ;; As it is written, as in Emacs: a name must not change
                  ;; where it is another.
                  (let ((case-fold-search nil))
                    (scan-buffer (regexp-opt strings) t limit)))))
        (found nil))
    (if (and (car scan) (null limit))
        t
      (dolist (entry (nth 1 scan))
        (let* ((start (nth 4 entry))
               (text (seq-find (lambda (text)
                                 (let ((end (+ start (length text))))
                                   (and (<= end to)
                                        (string= text (buffer-substring start end)))))
                               strings))
               (end (+ start (length text))))
          (when (mc--enclosed-p start end enclose)
            (setq found (cons (list start end nil back) found)))))
      found)))

(defun mc--mark-more (direction skip enclose)
  "Add the occurrence of what is selected in DIRECTION, next or previous. With
SKIP, it takes the place of the last one there. ENCLOSE is as for
`mc--enclosed-p'."
  (let* ((ranges (mc--current-ranges))
         (strings (mc--strings ranges))
         (back (nth 3 (mc--primary ranges)))
         (found (if (eq direction 'next)
                    ;; The first is enough, unless it may be passed over.
                    (mc--matches strings (nth 1 (car (reverse ranges))) (point-max)
                                 back enclose (if enclose nil 1))
                  (mc--matches strings (point-min) (caar ranges) back enclose))))
    (cond ((eq found t) (message "Too many matches for multiple cursors"))
          (found
           (mc--report (mc--added (car (if (eq direction 'next) (reverse found) found))
                                  ranges direction skip)))
          (t
           (mc--show ranges)
           (message "No %s occurrence" direction)))))

(defun mc--word-at-point ()
  "Return the bounds of the word point is in or at the end of, or nil."
  (let ((start (point)) (end (point)))
    (while (mc--char-p (- start 1) "\\w") (setq start (- start 1)))
    (while (mc--char-p end "\\w") (setq end (+ end 1)))
    (if (< start end) (list start end) nil)))

(defun mc--select-thing (thing)
  "Return t with something selected: what is already, or the THING, word or
symbol, at point. Say so when there is none."
  (or (mc--selected-p (mc--primary (mc--current-ranges)))
      (let ((bounds (if (eq thing 'word)
                        (mc--word-at-point)
                      (bounds-of-thing-at-point 'symbol))))
        (if (not bounds)
            (progn (message "Select text or place point on a %s first" thing) nil)
          (mc/clear)
          (set-mark (car bounds))
          (goto-char (nth 1 bounds))
          t))))

(defun mc--mark-lines (count direction skip)
  "Add cursors on the next COUNT lines in DIRECTION, next or previous, at the
column of the last one there. With SKIP, the first takes its place."
  (let* ((ranges (mc--current-ranges)) (next (eq direction 'next))
         (last-line (line-number-at-pos (point-max) t))
         (end (if next (car (reverse ranges)) (car ranges)))
         (place (position-to-line-column (mc--caret end)))
         (line (car place))
         (column (or (nth 4 end) (nth 1 place)))
         (short nil))
    ;; The only cursor stays, as in Emacs.
    (when (and skip (cdr ranges)) (setq ranges (mc--without ranges direction t)))
    (dotimes (i (max count 1))
      (setq line (if next (+ line 1) (- line 1)))
      (if (or (< line 1) (> line last-line))
          (setq short t)
        (let ((at (line-column-to-position line column)))
          (setq ranges (mc--added (list at at nil nil column) ranges direction nil)))))
    (unless (mc--too-many-p (length ranges))
      (mc--show (mc--merged ranges))
      (message (if short "No %s line" "%d cursor(s)")
               (if short direction (length ranges))))))

(defun mc--mark (n direction thing &optional enclose)
  "Add a cursor in DIRECTION, next or previous, for a count N as typed: with a
negative one take away the last there, with zero put the new one in its place.
With nothing selected, THING, word or symbol, is selected first, and with nil
the cursors go on N lines. ENCLOSE is instead of `mc/enclose-search-term'."
  (setq enclose (or enclose mc/enclose-search-term))
  (cond ((not (mc--ready-p)) nil)
        ((< n 0) (mc--unmark direction))
        (thing (when (mc--select-thing thing) (mc--mark-more direction (= n 0) enclose)))
        ((mc--selected-p (mc--primary (mc--current-ranges)))
         (mc--mark-more direction (= n 0) enclose))
        (t (mc--mark-lines n direction (= n 0)))))

(defcommand mc/mark-next-like-this (&optional n) ("p")
  "Add a cursor at the next occurrence of the region or, with nothing selected,
on the next line, or the next N. With N negative take away the last cursor, as
`mc/unmark-next-like-this', with 0 skip it, as `mc/skip-to-next-like-this'."
  (mc--mark (or n 1) 'next nil))

(defcommand mc/mark-previous-like-this (&optional n) ("p")
  "Add a cursor at the previous occurrence of the region or, with nothing
selected, on the line before, or the N before. With N negative take away the
first cursor, with 0 skip it, as `mc/mark-next-like-this' does the last."
  (mc--mark (or n 1) 'previous nil))

(defcommand mc/mark-next-like-this-word (&optional n) ("p")
  "Add a cursor at the next occurrence of the region, or of the word at point.
N is as for `mc/mark-next-like-this'."
  (mc--mark (or n 1) 'next 'word))

(defcommand mc/mark-previous-like-this-word (&optional n) ("p")
  "Add a cursor at the previous occurrence of the region, or of the word at
point. N is as for `mc/mark-previous-like-this'."
  (mc--mark (or n 1) 'previous 'word))

(defcommand mc/mark-next-like-this-symbol (&optional n) ("p")
  "Add a cursor at the next occurrence of the region, or of the symbol at
point. N is as for `mc/mark-next-like-this'."
  (mc--mark (or n 1) 'next 'symbol))

(defcommand mc/mark-previous-like-this-symbol (&optional n) ("p")
  "Add a cursor at the previous occurrence of the region, or of the symbol at
point. N is as for `mc/mark-previous-like-this'."
  (mc--mark (or n 1) 'previous 'symbol))

(defcommand mc/mark-next-word-like-this (&optional n) ("p")
  "Do as `mc/mark-next-like-this', with N, for occurrences that are whole
words."
  (mc--mark (or n 1) 'next nil 'words))

(defcommand mc/mark-previous-word-like-this (&optional n) ("p")
  "Do as `mc/mark-previous-like-this', with N, for occurrences that are whole
words."
  (mc--mark (or n 1) 'previous nil 'words))

(defcommand mc/mark-next-symbol-like-this (&optional n) ("p")
  "Do as `mc/mark-next-like-this', with N, for occurrences that are whole
symbols."
  (mc--mark (or n 1) 'next nil 'symbols))

(defcommand mc/mark-previous-symbol-like-this (&optional n) ("p")
  "Do as `mc/mark-previous-like-this', with N, for occurrences that are whole
symbols."
  (mc--mark (or n 1) 'previous nil 'symbols))

(defcommand mc/mark-next-lines (&optional n) ("p")
  "Add a cursor on each of the next N lines, 1 by default, at the column of the
last one there."
  (when (mc--ready-p) (mc--mark-lines (or n 1) 'next nil)))

(defcommand mc/mark-previous-lines (&optional n) ("p")
  "Add a cursor on each of the N lines before, 1 by default, at the column of
the first one there."
  (when (mc--ready-p) (mc--mark-lines (or n 1) 'previous nil)))

(defcommand mc/skip-to-next-like-this nil nil
  "Add a cursor at the next occurrence, as `mc/mark-next-like-this' does, and
take away the last one there: the occurrence it is on is left as it is."
  (mc--mark 0 'next (if (cdr (mc--current-ranges)) nil 'symbol)))

(defcommand mc/skip-to-previous-like-this nil nil
  "Add a cursor at the previous occurrence, as `mc/mark-previous-like-this'
does, and take away the first one there: the occurrence it is on is left as it
is."
  (mc--mark 0 'previous (if (cdr (mc--current-ranges)) nil 'symbol)))

(defun mc--mark-all (thing &optional enclose)
  "Add cursors at every occurrence of what is selected, or of the THING, word or
symbol, at point, in the part of the buffer it is narrowed to. ENCLOSE is
instead of `mc/enclose-search-term'."
  (when (and (mc--ready-p) (mc--select-thing thing))
    (let* ((ranges (mc--current-ranges))
           (primary (mc--primary ranges))
           (strings (mc--strings ranges))
           (back (nth 3 primary))
           (enclose (or enclose mc/enclose-search-term))
           (before (mc--matches strings (point-min) (car primary) back enclose))
           (after (mc--matches strings (nth 1 primary) (point-max) back enclose)))
      (if (or (eq before t) (eq after t))
          (message "Too many matches for multiple cursors")
        (mc--report (append (reverse before) (list primary) (reverse after)))))))

(defun mc--mark-all-in-defun (thing &optional enclose)
  "Do as `mc--mark-all' with THING and ENCLOSE in the definition point is in, or in the
whole buffer when it is in none."
  (when (mc--select-thing thing)
    (save-restriction
      (condition-case nil (narrow-to-defun) (error nil))
      (mc--mark-all thing enclose))))

(defcommand mc/mark-all-like-this nil nil
  "Add cursors at all non-overlapping occurrences of the region or symbol."
  (mc--mark-all 'symbol))

(defcommand mc/mark-all-words-like-this nil nil
  "Add cursors at all the whole words like the region or the word at point."
  (mc--mark-all 'word 'words))

(defcommand mc/mark-all-symbols-like-this nil nil
  "Add cursors at all the whole symbols like the region or the symbol at point."
  (mc--mark-all 'symbol 'symbols))

(defcommand mc/mark-all-like-this-in-defun nil nil
  "Do as `mc/mark-all-like-this' in the definition point is in."
  (mc--mark-all-in-defun 'symbol))

(defcommand mc/mark-all-words-like-this-in-defun nil nil
  "Do as `mc/mark-all-words-like-this' in the definition point is in."
  (mc--mark-all-in-defun 'word 'words))

(defcommand mc/mark-all-symbols-like-this-in-defun nil nil
  "Do as `mc/mark-all-symbols-like-this' in the definition point is in."
  (mc--mark-all-in-defun 'symbol 'symbols))

(defvar mc--dwim nil
  "How `mc/mark-all-like-this-dwim' left the cursors, as (SHOWN SYMBOLS):
`mc--shown' then, and whether it marks whole symbols.")

(defcommand mc/mark-all-like-this-dwim (&optional arg) ("P")
  "Add cursors at the occurrences of the region, or at the whole symbols like
the one at point, in the definition point is in; pressed again, or when there
are no more there, in the whole buffer, and then at those inside other names
too. On the name of a tag, in HTML or XML, do as `mc/mark-sgml-tag-pair'. With
ARG do as `mc/mark-all-like-this'."
  (cond
   (arg (mc/mark-all-like-this))
   ((and (not (mc--selected-p (mc--primary (mc--current-ranges))))
         (mc--on-tag-name-p))
    (mc/mark-sgml-tag-pair))
   (t
    (let* ((again (and mc--dwim (= (car mc--dwim) mc--shown)))
           (ranges (mc--current-ranges))
           (count (length ranges))
           (symbols (if (mc--selected-p (mc--primary ranges))
                        (and again (nth 1 mc--dwim))
                      t)))
      (dolist (mark (if symbols
                        '(mc/mark-all-symbols-like-this-in-defun
                          mc/mark-all-symbols-like-this mc/mark-all-like-this)
                      '(mc/mark-all-like-this-in-defun mc/mark-all-like-this)))
        (when (<= (length (mc--current-ranges)) count) (funcall mark)))
      (setq mc--dwim (list mc--shown symbols))))))

(defcommand mc/mark-all-dwim (&optional arg) ("P")
  "With several lines selected ask for a text and mark it in them, as
`mc/mark-all-in-region', or with ARG put a cursor on each, as `mc/edit-lines'.
Otherwise do as `mc/mark-all-like-this-dwim' with ARG."
  (cond ((or (cdr (mc--current-ranges))
             (not (use-region-p))
             (= (line-number-at-pos (region-beginning) t)
                (line-number-at-pos (region-end) t)))
         (mc/mark-all-like-this-dwim arg))
        (arg (mc/edit-lines))
        (t (call-interactively 'mc/mark-all-in-region))))

(defvar mc--extended-direction 'next
  "Which way `mc/mark-more-like-this-extended' is going, next or previous.")

(defun mc--extended (key)
  "Do what the arrow KEY, up, down, left or right, asks while
`mc/mark-more-like-this-extended' reads them."
  (let ((next (eq mc--extended-direction 'next)))
    (cond ((eq key 'down) (setq mc--extended-direction 'next)
                          (mc/mark-next-like-this))
          ((eq key 'up) (setq mc--extended-direction 'previous)
                        (mc/mark-previous-like-this))
          ((eq key (if next 'right 'left))
           (mc--mark 0 mc--extended-direction nil))
          (t (mc--unmark mc--extended-direction)))
    (message (if (eq mc--extended-direction 'next)
                 "<down> to mark next, <right> to skip, <left> to remove, <up> to mark previous"
               "<up> to mark previous, <left> to skip, <right> to remove, <down> to mark next"))))

(defcommand mc/mark-more-like-this-extended nil nil
  "Add a cursor as `mc/mark-next-like-this', and let the arrows go on until
another key is pressed: down marks the next and up the previous; the one that
points away from the primary cursor, right going down and left going up, skips
the last one marked, and the other takes it away."
  (mc--extended 'down)
  (set-transient-keymap
   (list (cons "<down>" '(mc--extended 'down)) (cons "<up>" '(mc--extended 'up))
         (cons "<left>" '(mc--extended 'left)) (cons "<right>" '(mc--extended 'right)))
   nil 'release))

(defun mc--unmark (direction)
  "Take away the cursor at the end DIRECTION, next or previous, says."
  (let ((ranges (and (mc--valid-p) (buffer-get 'mc--ranges))))
    (if ranges
        (mc--report (mc--without ranges direction t))
      (message "There is one cursor"))))

(defcommand mc/unmark-next-like-this nil nil
  "Take away the last cursor of the buffer, as when `mc/mark-next-like-this'
went one too far."
  (mc--unmark 'next))

(defcommand mc/unmark-previous-like-this nil nil
  "Take away the first cursor of the buffer, as when
`mc/mark-previous-like-this' went one too far."
  (mc--unmark 'previous))

;; ---------------------------------------------------------------------------
;; The marks there have been
;; ---------------------------------------------------------------------------
;;
;; The editor has one mark for each buffer. The ones before it are kept here,
;; as Emacs' mark ring: `mc--marks' of a buffer is a list of markers, first
;; that of the mark there is now, and `mc--mark' the position it was seen at.
;; That does not follow the text once the region is over; its marker does.

(defconst mc--marks-kept 17
  "How many marks of a buffer are remembered, with the one there is now.")

(defun mc--mark-new-p (mark)
  "Return t when MARK, where the mark is, is not where it was last seen, nor
where the text has carried it since."
  (let ((seen (buffer-get 'mc--mark)) (marks (buffer-get 'mc--marks)))
    (not (or (null mark)
             (equal mark seen)
             (and marks (equal mark (marker-position (car marks))))
             ;; Text went from the end of the buffer, and the mark with it.
             (and seen (> seen mark) (= mark (point-max)))))))

(defun mc--note-mark (&optional again)
  "Remember the mark before the others if it is a new one, or with AGAIN
wherever it is."
  (let ((mark (mark)) (marks (buffer-get 'mc--marks)))
    (cond ((and mark (or again (mc--mark-new-p mark)))
           (let ((marks (cons (make-marker mark) marks)))
             (mapc 'delete-marker (nthcdr mc--marks-kept marks))
             (buffer-put 'mc--marks (seq-take marks mc--marks-kept))
             (buffer-put 'mc--mark mark)))
          ((and marks (equal mark (marker-position (car marks))))
           (buffer-put 'mc--mark mark)))))

(defun mc--move-mark ()
  "Take the mark, if it is a new one, as the last one remembered, moved."
  (let ((mark (mark)) (marks (buffer-get 'mc--marks)))
    (if (null marks)
        (mc--note-mark)
      (when (mc--mark-new-p mark)
        (set-marker (car marks) mark)
        (buffer-put 'mc--mark mark)))))

(defun mc--mark-shows-p ()
  "Return t while the mark is only the other end of the primary selection."
  (or (minor-mode-p 'multiple-cursors-mode)
      (minor-mode-p 'rectangular-region-mode)))

(defun mc--mark-before-command ()
  "Remember a mark set since the last command, as a search does when it ends."
  (if (mc--mark-shows-p) (mc--move-mark) (mc--note-mark)))

(defun mc--mark-after-command ()
  "Remember the mark the command has set."
  (cond ((member this-command '(set-mark set-rectangular-region-anchor))
         (mc--note-mark t))
        ((or (mc--mark-shows-p)
             (mc--own-p this-command)
             (eq this-command 'exchange-point-and-mark))
         (mc--move-mark))
        (t (mc--note-mark))))

(add-hook nil "pre-command-hook" 'mc--mark-before-command)
(add-hook nil "post-command-hook" 'mc--mark-after-command)

(defun mc--next-mark (marks ranges)
  "Return MARKS from the first that none of RANGES is at, or nil."
  (member (seq-find
           (lambda (marker)
             (let ((at (marker-position marker)))
               (and at (<= (point-min) at (point-max))
                    (not (seq-some (lambda (range) (<= (car range) at (nth 1 range)))
                                   ranges)))))
           marks)
          marks))

(defcommand mc/mark-pop nil nil
  "Leave a cursor at point, and go to the mark, which the one set before it
takes the place of. Again, a cursor goes to that one too, and so on back. A
mark where a cursor is already is passed over."
  (when (mc--ready-p)
    (mc--note-mark)
    (let* ((ranges (mapcar (lambda (range)
                             (if (nth 2 range)
                                 (mc--range (mc--caret range) (mc--caret range) nil)
                               range))
                           (mc--current-ranges)))
           (marks (buffer-get 'mc--marks))
           (rest (mc--next-mark marks ranges)))
      (cond ((null rest) (message "No other mark in this buffer"))
            ((mc--too-many-p (+ (length ranges) 1)) nil)
            (t
             ;; Point goes to the end, after the marks passed over, in the
             ;; place of the mark it leaves for.
             (let* ((at (marker-position (car rest)))
                    (passed (seq-take marks (- (length marks) (length rest))))
                    (marks (append (cdr rest) passed (list (car rest)))))
               (set-marker (car rest) (point))
               (buffer-put 'mc--marks marks)
               (set-mark (or (marker-position (car marks)) (point)))
               (mc--report (mc--merged (cons (mc--range at at t) ranges)))
               (buffer-put 'mc--mark (mark))))))))

;; ---------------------------------------------------------------------------
;; The two tags of an element
;; ---------------------------------------------------------------------------

(defconst mc--tag
  "<!--[\\s\\S]*?-->|<(/?)([A-Za-z_][-\\w:.]*)(?:\"[^\"]*\"|'[^']*'|[^\"'<>])*>"
  "A tag of HTML or XML, its slash and its name as groups, or a comment, which
has neither.")

(defun mc--tag-pair ()
  "Return the tags around point as (OPEN CLOSE), each as (NAME START END), the
place of the name. If point is in a tag it is one of the two; if that has no
other, or there are none around, return nil."
  (let ((at (if (and (not (looking-at-p "</?[A-Za-z_]")) (looking-back ">" (- (point) 1)))
                (- (point) 1)
              (point)))
        (case-fold-search nil) (stack nil) (here nil) (pair nil))
    (save-excursion
      (goto-char (point-min))
      (while (and (not pair) (re-search-forward mc--tag nil t))
        (when (match-beginning 2)
          (let* ((start (match-beginning 0)) (end (match-end 0))
                 (name (downcase (match-string 2)))
                 (tag (list name (match-beginning 2) (match-end 2) start)))
            (when (and (<= start at) (< at end)) (setq here tag))
            (cond ((< (match-beginning 1) (match-end 1))
                   ;; What was opened after its own was never closed, as <br>
                   ;; is not; one that closes nothing is passed over.
                   (let ((rest stack))
                     (while (and rest (not (string= (caar rest) name)))
                       (setq rest (cdr rest)))
                     (when rest
                       (when (and (<= (nth 3 (car rest)) at) (< at end))
                         (setq pair (list (car rest) tag)))
                       (setq stack (cdr rest)))))
                  ((not (string= (buffer-substring (- end 2) (- end 1)) "/"))
                   (setq stack (cons tag stack))))))))
    (if (or (null here) (member here pair)) pair nil)))

(defcommand mc/mark-sgml-tag-pair nil nil
  "Select the names of the tag point is in and of the one that goes with it, to
change them together; with point in no tag, those of the element it is in."
  (when (mc--ready-p)
    (let ((pair (mc--tag-pair)))
      (if (not pair)
          (message "Place point inside tag to rename")
        (let ((names (mapcar (lambda (tag) (mc--range (nth 2 tag) (nth 1 tag) nil))
                             pair)))
          (mc--report
           (mc--merged
            (append (list (mc--made-primary (car names)) (nth 1 names))
                    (seq-filter (lambda (range) (not (nth 2 range)))
                                (mc--current-ranges))))))))))

(defun mc--on-tag-name-p ()
  "Return t when point is on the name of a tag, in a file of HTML or XML."
  (and (string-match-p "(?i)\\.(x?html?|xml|svg)$" (or (buffer-file-name) ""))
       (or (looking-at-p "</?[A-Za-z_]")
           (looking-back "</?[-\\w:.]*" (line-beginning-position)))
       t))

(defun mc--region ()
  "Return the region as (START END), or nil, with a message, when it is empty."
  (if (and (use-region-p) (< (region-beginning) (region-end)))
      (list (region-beginning) (region-end))
    (message "Select a region first")
    nil))

(defun mc--mark-all-in-region (text regexp)
  "Put a cursor at each match of TEXT in the region, a REGEXP or a string as it
is, selecting it."
  (let ((region (and (mc--ready-p) (mc--region)))
        (ranges nil))
    (cond ((null region) nil)
          ((string-empty-p text) (message "Mark aborted"))
          (t
           (dolist (entry (nth 1 (let ((case-fold-search nil))
                                   (scan-buffer text regexp))))
             (let* ((from (nth 4 entry))
                    (to (+ from (if regexp
                                    (- (nth 7 entry) (nth 6 entry))
                                  (length text)))))
               (when (and (>= from (car region)) (<= to (nth 1 region)))
                 (setq ranges (cons (mc--range from to nil) ranges)))))
           (if (not ranges)
               (message "No occurrence of %s in the region" text)
             (setq ranges (reverse ranges))
             (mc--report (cons (mc--made-primary (car ranges)) (cdr ranges))))))))

(defcommand mc/mark-all-in-region (text) ("sMark all in region: ")
  "Put a cursor at each occurrence of TEXT in the region, selecting it."
  (mc--mark-all-in-region text nil))

(defcommand mc/mark-all-in-region-regexp (regexp) ("sMark regexp in region: ")
  "Put a cursor at each match of REGEXP in the region, selecting it."
  (mc--mark-all-in-region regexp t))

(defun mc--pad-lines (from to column)
  "Add spaces at the end of the lines FROM to TO that stop short of COLUMN."
  (let ((edits nil))
    (while (<= from to)
      (let* ((end (line-column-to-position from (point-max)))
             (short (- column (nth 1 (position-to-line-column end)))))
        (when (> short 0)
          (setq edits (cons (list end end (make-string short " ")) edits))))
      (setq from (+ from 1)))
    (when edits (replace-regions (reverse edits)))))

(defun mc--edit-lines (column style)
  "Put a cursor at COLUMN, nil for point's, of each line from the mark's to
point's. A line too short is treated as STYLE, a value of
`mc/edit-lines-empty-lines', says."
  (let ((region (and (mc--ready-p) (mc--region))))
    (when region
      (let* ((place (position-to-line-column (point)))
             (above (= (point) (car region)))
             (end (position-to-line-column (nth 1 region)))
             (line (car (position-to-line-column (car region))))
             ;; Point's line has a cursor always. The mark's has none when only
             ;; its start is in the region.
             (last-line (if (and above (= (nth 1 end) 0)) (- (car end) 1) (car end)))
             (column (or column (nth 1 place)))
             (ranges nil) (short nil))
        (unless (mc--too-many-p (+ (- last-line line) 1))
          (when (eq style 'pad) (mc--pad-lines line last-line column))
          (while (<= line last-line)
            (let* ((at (line-column-to-position line column))
                   (reached (= (nth 1 (position-to-line-column at)) column)))
              (unless reached (setq short t))
              (when (or reached (not (eq style 'ignore)))
                (setq ranges (cons (mc--range at at (= line (car place))) ranges))))
            (setq line (+ line 1)))
          (if (and short (eq style 'error))
              (message "Short line encountered in mc/edit-lines")
            (mc--report (reverse ranges))))))))

(defcommand mc/edit-lines (&optional arg) ("P")
  "Put a cursor on each line from the mark's to point's, at point's column. A
line too short is treated as `mc/edit-lines-empty-lines' says; with ARG
negative it has no cursor, and with any other it is filled out with spaces."
  (mc--edit-lines nil
                  (cond ((null arg) mc/edit-lines-empty-lines)
                        ((eq arg '-) 'ignore)
                        ((symbolp arg) arg)
                        ((< (mc--count arg) 0) 'ignore)
                        (t 'pad))))

(defcommand mc/edit-beginnings-of-lines nil nil
  "Put a cursor at the start of each line from the mark's to point's."
  (mc--edit-lines 0 nil))

(defcommand mc/edit-ends-of-lines nil nil
  "Put a cursor at the end of each line from the mark's to point's."
  ;; A column past the end of a line is its end.
  (mc--edit-lines (point-max) nil))

(defcommand mc/add-cursor-on-click (window line column) ("e")
  "Add a cursor where the mouse is clicked, or take away the one there, the
primary one excepted. Selections end, each leaving its cursor. In a window
without the focus it is a plain click."
  (cond ((not (= window (selected-window))) (mouse-set-point window line column))
        ((mc--ready-p)
         (let* ((at (line-column-to-position (+ line 1) column))
                (ranges (mc--merged (mapcar 'mc--collapsed (mc--current-ranges))))
                (there (car (seq-filter (lambda (range) (= (car range) at)) ranges))))
           (cond ((null there)
                  (mc--report (mc--merged (append ranges (list (mc--range at at nil))))))
                 ((null (nth 2 there))
                  (mc--report (seq-remove (lambda (range) (= (car range) at))
                                          ranges))))))))

(defcommand mc/clear nil nil
  "End multiple-cursor editing in the current buffer."
  (minor-mode-off 'multiple-cursors-mode)
  (deactivate-mark))

(defcommand mc/keyboard-quit nil nil
  "End the selections, keeping the cursors, or, with nothing selected, end
multiple-cursor editing and run the usual keyboard quit."
  (let ((ranges (mc--current-ranges)))
    (if (and (cdr ranges) (seq-filter 'mc--selected-p ranges))
        (mc--show (mc--merged (mapcar 'mc--collapsed ranges)))
      (mc/clear)
      (keyboard-quit))))

(defun mc--cycle (forward)
  "Make primary the cursor after the one that is, or before it unless FORWARD,
and bring it to the middle of the window."
  (let* ((ranges (mc--current-ranges))
         (order (if forward ranges (reverse ranges)))
         (rest order))
    (while (not (nth 2 (car rest))) (setq rest (cdr rest)))
    (let ((next (nth 1 rest))
          (why (if forward "We're already at the last cursor"
                 "We're already at the first cursor")))
      (unless next
        (cond ((eq mc/cycle-looping-behaviour 'error) (signal 'error (list why)))
              ((eq mc/cycle-looping-behaviour 'warn) (message "%s" why)))
        (unless (eq mc/cycle-looping-behaviour 'stop) (setq next (car order))))
      (when next
        (mc--show (mapcar (lambda (range)
                            (if (equal range next)
                                (mc--made-primary range)
                              (list (car range) (nth 1 range) nil (nth 3 range)
                                    (nth 4 range))))
                          ranges)
                  (buffer-get 'mc--extending)))
      (recenter))))

(defcommand mc/cycle-forward nil nil
  "Go to the next cursor, and after the last to the first, as
`mc/cycle-looping-behaviour' says: it becomes the primary one."
  (mc--cycle t))

(defcommand mc/cycle-backward nil nil
  "Go to the cursor before, and before the first to the last, as
`mc/cycle-looping-behaviour' says: it becomes the primary one."
  (mc--cycle nil))

;; ---------------------------------------------------------------------------
;; Typing, deleting and yanking
;; ---------------------------------------------------------------------------

(defun mc--coalesce (range reversed)
  "Push RANGE onto REVERSED, merging overlaps and coincident cursors."
  (let ((start (car range)) (previous (car reversed)))
    (if (and previous (or (= start (car previous)) (< start (nth 1 previous))))
        (cons (list (car previous)
                    (max (nth 1 range) (nth 1 previous))
                    (or (nth 2 range) (nth 2 previous))
                    (nth 3 previous)
                    (nth 4 previous))
              (cdr reversed))
      (cons range reversed))))

(defun mc--replace (spans texts &optional offsets)
  "Replace each of SPANS, ranges in buffer order, with TEXTS: one string for
all of them, or a list with one for each. The caret lands past the text, or as
many characters into it as the number of OFFSETS for that span says. Return t
if there was anything to change."
  (let ((edits nil) (landings nil) (delta 0))
    (dolist (span spans)
      (let* ((start (car span)) (end (nth 1 span))
             (text (if (stringp texts) texts (car texts)))
             (width (length text))
             (at (+ start delta (or (car offsets) width))))
        (when (or (< start end) (> width 0))
          (setq edits (cons (list start end text) edits)))
        (setq landings (mc--coalesce (mc--range at at (nth 2 span)) landings))
        (setq delta (+ delta width (- start end)))
        (unless (stringp texts) (setq texts (cdr texts)))
        (setq offsets (cdr offsets))))
    (when edits
      (replace-regions (reverse edits))
      (mc--show (reverse landings))
      t)))

(defun mc--edit (text reach)
  "Replace each selection with TEXT, or delete REACH at empty cursors."
  (let ((spans nil) (limit (point-max)))
    (dolist (range (mc--ranges))
      (let ((start (car range)) (end (nth 1 range)))
        (when (= start end)
          (setq start (max 0 (+ start (min reach 0))))
          (setq end (min limit (+ end (max reach 0)))))
        (setq spans (mc--coalesce (list start end (nth 2 range)) spans))))
    (mc--replace (reverse spans) text)))

(defun mc--pair (typed)
  "Return the pair (OPENER . CLOSER) that TYPED puts around each selection, or
nil when it replaces them: with `electric-pair-mode' off, or nothing selected."
  (and (minor-mode-p 'electric-pair-mode)
       (fboundp 'electric-pair-around)
       (seq-filter 'mc--selected-p (buffer-get 'mc--ranges))
       (electric-pair-around typed)))

(defun mc--wrap (pair typed count)
  "Put PAIR, COUNT times, around each selection, and TYPED, the half of it that
was typed, at each cursor with none."
  (let ((texts nil) (offsets nil)
        (openers (make-string count (car pair)))
        (closers (make-string count (cdr pair))))
    (dolist (range (mc--ranges))
      (if (not (mc--selected-p range))
          (setq texts (cons (make-string count typed) texts)
                offsets (cons nil offsets))
        (setq texts (cons (concat openers
                                  (buffer-substring (car range) (nth 1 range))
                                  closers)
                          texts))
        ;; As with one cursor: after the half typed, or after a quote at the
        ;; end the caret was at.
        (setq offsets (cons (if (if (string= (car pair) (cdr pair))
                                    (nth 3 range)
                                  (string= typed (car pair)))
                                count
                              nil)
                            offsets))))
    (mc--replace (buffer-get 'mc--ranges) (reverse texts) (reverse offsets))))

(defun mc--self-insert (text &optional n)
  "Type TEXT N times at all cursors, or put the pair it is half of around the
selections."
  (when (> (or n 1) 0)
    (let ((pair (mc--pair text)))
      (if pair
          (mc--wrap pair text (or n 1))
        (mc--edit (make-string (or n 1) text) 0)))))

(defun mc--paste (text)
  "Paste TEXT at all cursors."
  (unless (string-empty-p text) (mc--edit text 0)))

(defvar mc--kill nil
  "What the cursors killed last, as (JOINED TEXTS SHOWN): the text on the kill
ring, a list with that of each cursor, and `mc--shown' as the kill left it.")

(defvar mc--kills nil
  "The kills made at several cursors, last first, as (JOINED TEXTS): what
`mc--yank-kill' finds the pieces of a kill of the ring in.")

(defvar mc--yanked nil
  "The last yank, as (SHOWN INDEX SPANS): `mc--shown' as it left it, how far
back in the kill ring its text is, and the ranges it takes up.")

(defun mc--yank-kill (ranges index)
  "Put the kill INDEX back in the ring in the place of each of RANGES: to each
its own piece, when as many cursors as there are killed it."
  (let* ((text (current-kill index))
         (texts (nth 1 (assoc text mc--kills)))
         (texts (if (= (length texts) (length ranges)) texts nil))
         (spans nil))
    (when (mc--replace ranges (or texts text))
      (dolist (range (mc--current-ranges))
        (let ((width (length (if texts (car texts) text))))
          (setq spans (cons (list (- (car range) width) (car range) (nth 2 range))
                            spans)
                texts (cdr texts))))
      (setq mc--yanked (and (= (length spans) (length ranges))
                            (list mc--shown index (reverse spans)))))))

(defcommand mc--yank nil nil
  "Insert the most recent kill at all cursors: at each its own, when as many
cursors as there are now killed it."
  (let ((text (current-kill)) (ranges (mc--ranges)))
    (cond ((null ranges) nil)
          ((null text) (message "Kill ring is empty"))
          ((string-empty-p text) nil)
          (t (mc--yank-kill ranges 0)))))

(defcommand mc--yank-pop nil nil
  "Put in the place of what was just yanked the kill before it in the ring, at
each cursor its own."
  (cond ((not (and (mc--ranges) mc--yanked (= (car mc--yanked) mc--shown)))
         (message "Previous command was not a yank"))
        (t (let ((index (+ (nth 1 mc--yanked) 1)))
             (mc--yank-kill (nth 2 mc--yanked)
                            (if (current-kill index) index 0))))))

(defcommand mc--quoted-insert (&optional n) ("p")
  "Read a key, and insert the character it stands for N times at all cursors."
  (read-quoted-char
   (lambda (character) (mc--edit (make-string (max (or n 1) 0) character) 0))))

(defcommand mc--newline (&optional n) ("p")
  "Insert N newlines at all cursors."
  (when (> (or n 1) 0)
    (mc--edit (make-string (or n 1) "\n") 0)))

(defcommand mc--delete-forward (&optional n) ("p")
  "Delete N characters forward or delete each selection."
  (unless (= (or n 1) 0) (mc--edit "" (or n 1))))

(defcommand mc--delete-backward (&optional n) ("p")
  "Delete N characters backward or delete each selection."
  (unless (= (or n 1) 0) (mc--edit "" (- 0 (or n 1)))))

(defun mc--insert-each (n default piece)
  "Insert at each cursor what PIECE makes of a number: the raw argument N, or
DEFAULT with none, at the first in the buffer, and one more at each after it."
  (let ((number (if n (mc--count n) default)) (texts nil)
        (ranges (and (mc--valid-p) (buffer-get 'mc--ranges))))
    (if (not ranges)
        (message "There is one cursor")
      (dolist (range ranges)
        (setq texts (cons (funcall piece number) texts))
        (setq number (+ number 1)))
      (mc--replace (mapcar 'mc--collapsed ranges) (reverse texts)))))

(defcommand mc/insert-numbers (&optional n) ("P")
  "Insert a number at each cursor: N, or `mc/insert-numbers-default', at the
first in the buffer, and one more at each after it."
  (mc--insert-each n mc/insert-numbers-default
                   (lambda (number) (format "%d" number))))

(defun mc--letters (number)
  "Return the letters that stand for NUMBER: a for 0, z for 25, aa for 26."
  (let ((letters "") (rest (max number 0)))
    (while (>= rest 0)
      (setq letters (concat (char-to-string (+ 97 (mod rest 26))) letters))
      (setq rest (- (floor (/ rest 26)) 1)))
    letters))

(defcommand mc/insert-letters (&optional n) ("P")
  "Insert a letter at each cursor: a at the first in the buffer, or the one N
after it, and the next at each after it; aa comes after z."
  (mc--insert-each n 0 'mc--letters))

(defun mc--rearrange (order)
  "Put in the place of the selections, or, when there are none, of the
expression after each cursor, the same texts as ORDER arranges them."
  (let ((ranges (mc--current-ranges)))
    (unless (mc--selected-p (mc--primary ranges))
      (save-excursion
        (setq ranges
              (mapcar (lambda (range)
                        (goto-char (mc--caret range))
                        (condition-case nil (forward-sexp) (error nil))
                        (mc--range (mc--caret range) (point) (nth 2 range)))
                      ranges))))
    (mc--replace ranges (funcall order (mc--texts ranges))
                 (mapcar (lambda (range) 0) ranges))))

(defcommand mc/reverse-regions nil nil
  "Put the selections in the opposite order, the first in the place of the
last; with nothing selected, the expressions after the cursors. With one
cursor swap the expression after it with the one on the line below."
  (when (mc--ready-p)
    (let ((alone (null (cdr (mc--current-ranges)))))
      (when alone
        (deactivate-mark)
        (mc--mark-lines 1 'next nil))
      (mc--rearrange 'reverse)
      (when alone (mc/clear)))))

(defcommand mc/sort-regions nil nil
  "Put the selections in alphabetical order; with nothing selected, the
expressions after the cursors."
  (when (mc--ready-p)
    (mc--rearrange (lambda (texts) (sort texts 'string<)))))

(defun mc--align (character)
  "Insert CHARACTER before each cursor until all are at the column of the one
furthest to the right."
  (let* ((ranges (mapcar 'mc--collapsed (mc--current-ranges)))
         (columns (mapcar (lambda (range)
                            (nth 1 (position-to-line-column (car range))))
                          ranges))
         (right (apply 'max columns)))
    (mc--replace ranges (mapcar (lambda (column)
                                  (make-string (- right column) character))
                                columns))))

(defcommand mc/vertical-align nil nil
  "Read a character, and insert it before the cursors until all are at the
column of the one furthest to the right. It is for one cursor on each line."
  (when (mc--ready-p)
    (message "Align with character:")
    (read-quoted-char 'mc--align)))

(defcommand mc/vertical-align-with-space nil nil
  "Insert spaces before the cursors until all are at the column of the one
furthest to the right."
  (when (mc--ready-p) (mc--align " ")))

;; ---------------------------------------------------------------------------
;; Killing
;; ---------------------------------------------------------------------------
;;
;; What each cursor kills is found first, with the motion its command kills
;; over, and goes in one edit. On the ring it is one kill, a line for each
;; cursor, which `mc--yank' gives back piece by piece.

(defun mc--count (n)
  "Return the number the raw prefix argument N stands for."
  (cond ((null n) 1)
        ((numberp n) n)
        ((eq n '-) -1)
        (t (car n))))

(defun mc--kill-line-reach (n)
  "Move over what `kill-line' with the raw prefix argument N kills."
  (let ((line (line-number-at-point)) (from (point)))
    (cond (n
           (let ((to (+ line (mc--count n))))
             (goto-char (line-column-to-position (max to 1) 0))))
          (t
           (end-of-line)
           (when (and (= (point) from) (< from (point-max)))
             (goto-char (+ from 1)))))))

(defun mc--kill-whole-line-reach (n)
  "Move to the start of the next line; N is not used."
  (goto-char (line-column-to-position (+ (line-number-at-point) 1) 0)))

(defconst mc--kill-reach
  '((kill-line . mc--kill-line-reach)
    (kill-whole-line . mc--kill-whole-line-reach)
    (kill-word . forward-word)
    (backward-kill-word . backward-word)
    (kill-sexp . forward-sexp)
    (backward-kill-sexp . backward-sexp)
    (kill-paragraph . forward-paragraph)
    (backward-kill-paragraph . backward-paragraph))
  "What moves over the text each kill command takes: a motion called with the
count, or one of the functions above with the argument as typed.")

(defun mc--kill-span (range command n)
  "Return the span COMMAND with the raw prefix argument N kills at RANGE, whose
BACK says that it is before the caret."
  (goto-char (mc--caret range))
  (when (eq command 'kill-whole-line) (beginning-of-line))
  (let ((from (point)) (reach (cdr (assq command mc--kill-reach))))
    ;; At the end of what there is to kill, some motions signal.
    (condition-case nil
        (funcall reach (if (member command '(kill-line kill-whole-line))
                           n
                         (mc--count n)))
      (error (goto-char from)))
    (mc--range from (point) (nth 2 range))))

(defun mc--texts (spans)
  "Return a list of the text of each of SPANS."
  (mapcar (lambda (span) (buffer-substring (car span) (nth 1 span))) spans))

(defun mc--save-kill (texts before backward)
  "Put TEXTS, one for each cursor, on the kill ring. With BEFORE, the kill they
go on with, or nil, each joins that cursor's there: in front with BACKWARD."
  (when before
    (let ((olds (nth 1 before)) (joined nil))
      (dolist (text texts)
        (let ((old (car olds)))
          (setq joined (cons (if backward (concat text old) (concat old text))
                             joined)
                olds (cdr olds))))
      (setq texts (reverse joined))))
  (let ((whole (mapconcat 'identity texts "\n")))
    (kill-new whole before)
    (setq mc--kill (list whole texts mc--shown))
    ;; As many as the kill ring keeps, unless told otherwise.
    (setq mc--kills (seq-take (cons (list whole texts)
                                    (if before (cdr mc--kills) mc--kills))
                              60))
    (buffer-put 'mc--rectangle texts)))

(defun mc--keep-rectangle ()
  "Keep what the cursors of this session killed last for `yank-rectangle', a
line for each, unless it is the same at all, or has lines of its own."
  (let ((texts (buffer-get 'mc--rectangle)))
    (buffer-put 'mc--rectangle nil)
    (when (and (cdr (delete-dups texts))
               (not (seq-some (lambda (text) (string-match-p "\n" text)) texts)))
      (set-killed-rectangle texts))))

(defun mc--kill-spans (spans backward)
  "Kill the text of SPANS, one for each cursor, going on with the kill before
when nothing came between, BACKWARD in front of it."
  (let* ((spans (mc--merged spans))
         (texts (mc--texts spans))
         (before (and mc--kill
                      (= (nth 2 mc--kill) mc--shown)
                      (= (length (nth 1 mc--kill)) (length texts))
                      mc--kill)))
    (when (mc--replace spans "")
      (mc--save-kill texts before backward))))

(defcommand mc--kill-command (&optional n) ("P")
  "Kill at every cursor what the command of the key kills with N."
  (let ((command (mc--original-command)) (spans nil) (backward nil))
    (when (assq command mc--kill-reach)
      (save-excursion
        (dolist (range (mc--ranges))
          (let ((span (mc--kill-span range command n)))
            (when (nth 3 span) (setq backward t))
            (setq spans (cons span spans)))))
      (mc--kill-spans (reverse spans) backward))))

(defcommand mc--zap-to-char nil nil
  "Read a character, and kill at every cursor up to and including the next one
of it; a cursor with none after it kills nothing."
  (message "Zap to char:")
  (read-quoted-char
   (lambda (character)
     (let ((case-fold-search nil) (spans nil))
       (save-excursion
         (dolist (range (mc--ranges))
           (goto-char (mc--caret range))
           (search-forward character nil t)
           (setq spans (cons (mc--range (mc--caret range) (point) (nth 2 range))
                             spans))))
       (when spans (mc--kill-spans (reverse spans) nil))))))

(defcommand mc--kill-region nil nil
  "Kill every selection."
  (let* ((ranges (mc--ranges)) (texts (mc--texts ranges)))
    (cond ((null ranges) nil)
          ((mc--replace ranges "") (mc--save-kill texts nil nil))
          (t (message "Nothing is selected")))))

(defcommand mc--kill-ring-save nil nil
  "Put every selection on the kill ring, and end the selections."
  (let ((ranges (mc--ranges)))
    (cond ((null ranges) nil)
          ((null (seq-filter 'mc--selected-p ranges))
           (message "Nothing is selected"))
          (t
           (let ((texts (mc--texts ranges)))
             (mc--show (mc--merged (mapcar 'mc--collapsed ranges)))
             (mc--save-kill texts nil nil))))))

;; ---------------------------------------------------------------------------
;; Moving, selecting, and the commands run at each cursor
;; ---------------------------------------------------------------------------

(defun mc--collapsed (range)
  "Return RANGE with nothing selected, at its caret."
  (mc--range (mc--caret range) (mc--caret range) (nth 2 range)))

(defun mc--merged (ranges)
  "Return RANGES in buffer order, those that overlap or coincide as one."
  (let ((ordered t) (last nil) (merged nil))
    (dolist (range ranges)
      (when (and last (< (car range) last)) (setq ordered nil))
      (setq last (car range)))
    ;; Vertical motion can reorder carets on the first or last line. Ordinary
    ;; moves stay linear.
    (dolist (range (if ordered ranges
                     (sort ranges (lambda (a b) (< (car a) (car b))))))
      (setq merged (mc--coalesce range merged)))
    (reverse merged)))

(defvar mc--command nil "The command run last at each cursor, for `repeat'.")

(defun mc--original-command ()
  "Return the command the key is bound to, or the one `repeat' repeats."
  (if (eq this-original-command 'repeat)
      mc--command
    (setq mc--command this-original-command)))

(defconst mc--vertical
  '(next-line move-next-line previous-line move-previous-line)
  "The motions that keep to a column over lines too short for it.")

(defun mc--run-at (command goal)
  "Run COMMAND at point, and return the column a vertical motion steers by:
GOAL, when the one before was vertical too, or the one point was at."
  ;; Where lines wrap a vertical motion is over the rows, and has no such
  ;; column.
  (if (or (not (member command mc--vertical))
          (minor-mode-p 'visual-line-mode))
      (progn (call-interactively command) nil)
    (let ((column (or goal (nth 1 (position-to-line-column (point))))))
      (call-interactively command)
      (goto-char (line-column-to-position (line-number-at-point) column))
      column)))

(defun mc--places (ranges)
  "Return RANGES as (CARET ANCHOR PRIMARY GOAL), the first two as markers, for
`mc--ranges-at' to read back once the text has changed."
  (mapcar (lambda (range)
            (list (make-marker (mc--caret range) t) (make-marker (mc--anchor range))
                  (nth 2 range) (nth 4 range)))
          ranges))

(defun mc--ranges-at (places select)
  "Return the ranges PLACES stand for, taking their markers away. Without SELECT
nothing in them is selected."
  (mapcar (lambda (place)
            (let ((caret (marker-position (car place)))
                  (anchor (marker-position (nth 1 place))))
              (delete-marker (car place))
              (delete-marker (nth 1 place))
              (mc--range (if select anchor caret) caret (nth 2 place) (nth 3 place))))
          places))

(defun mc--run-places (command places others)
  "Run COMMAND at each of PLACES, or, with OTHERS, at all but the primary, and
move their markers to where point and the mark are then. Return PLACES, with
their new goals. Say what went wrong at the first where it fails."
  (let ((landed nil) (failure nil))
    ;; Markers, since each run may move the text of the cursors after it; from
    ;; the last cursor to the first, so that none is where another's insertion
    ;; goes.
    (dolist (place (reverse places))
      (if (and others (nth 2 place))
          (setq landed (cons place landed))
        (let ((caret (marker-position (car place)))
              (anchor (marker-position (nth 1 place)))
              (goal nil))
          (goto-char caret)
          (if (= caret anchor) (deactivate-mark) (set-mark anchor))
          (condition-case why
              (setq goal (mc--run-at command (nth 3 place)))
            (error (unless failure (setq failure why))))
          (set-marker (car place) (point))
          ;; A command that sets the region, or ends it, says where it is; of a
          ;; motion run from its key the caller does.
          (unless (and (not others) (member command mc--motions))
            (set-marker (nth 1 place) (if (use-region-p) (mc--other-end) (point))))
          (setq landed (cons (list (car place) (nth 1 place) (nth 2 place) goal)
                             landed)))))
    (when failure (message "%s" (nth 1 failure)))
    landed))

(defun mc--run-for-all (command select)
  "Run COMMAND at each cursor. With SELECT, or after a C-<space>, what it moves
over is selected."
  (let ((ranges (mc--ranges))
        (tick (buffer-modified-tick))
        (extending (buffer-get 'mc--extending)))
    (when ranges
      (let* ((landed (mc--run-places command (mc--places ranges) nil))
             (same (= tick (buffer-modified-tick)))
             (select (and same (or select extending
                                   (not (member command mc--motions))))))
        (mc--show (mc--merged (mc--ranges-at landed select))
                  (and select extending))))))

(defun mc--run-for-others (command ranges)
  "Run COMMAND, which has run at the primary one of RANGES, at the others."
  (let* ((tick (buffer-modified-tick))
         (landed (mc--run-places command (mc--places ranges) t)))
    (mc--show (mc--merged (mc--ranges-at landed (= tick (buffer-modified-tick)))))))

(defcommand mc--run nil nil
  "Run at every cursor the command of the key, one of
`mc/cmds-to-run-for-all'."
  (let ((command (mc--original-command)))
    (when (member command mc/cmds-to-run-for-all)
      (mc--run-for-all command nil))))

(defun mc--shift-select (command)
  "Run the motion COMMAND at every cursor, selecting what it moves over."
  (mc--run-for-all command t))

(defcommand mc--set-mark nil nil
  "Start a selection at every cursor, which motions extend; a second time, with
nothing selected yet, end that."
  (let* ((ranges (mc--ranges))
         (empty (null (seq-filter 'mc--selected-p ranges))))
    (when ranges
      (if (and empty (buffer-get 'mc--extending))
          (progn (mc--show ranges) (message "Mark deactivated"))
        (mc--show (mapcar 'mc--collapsed ranges) t)
        (message "Mark set")))))

(defcommand mc--exchange-point-and-mark nil nil
  "Put the caret of every selection at its other end."
  (let ((ranges (mc--ranges)))
    (when ranges
      (mc--show (mapcar (lambda (range)
                          (mc--range (mc--caret range) (mc--anchor range)
                                     (nth 2 range)))
                        ranges)
                (buffer-get 'mc--extending)))))

;; ---------------------------------------------------------------------------
;; The other commands
;; ---------------------------------------------------------------------------
;;
;; A command that is not the module's runs as with one cursor, while markers
;; hold the places of the others. When it has moved point, or changed the
;; text or the region, `mc--after-command' puts the set together again, and the
;; lists, or a question, say whether it runs at the others too.

(defconst mc--history '(undo redo)
  "The commands that leave point where the last change of many was: the
primary cursor stays with its text, as the others do.")

(defconst mc--by-name '(command-execute-prompt spyglass-commands)
  "The commands that ask for the name of another, and run it.")

(defun mc--own-p (command)
  "Return t when COMMAND is one of the module's, which sets the cursors."
  (and command (string-match-p "^mc[-/]" (symbol-name command)) t))

(defun mc--let-go ()
  "Take away the markers that hold the cursors in place."
  (let ((held (buffer-get 'mc--held)))
    (buffer-put 'mc--held nil)
    (when held (mc--ranges-at (nth 1 held) nil))))

(defun mc--before-command ()
  "Hold the cursors in place while a command that is not the module's runs."
  (mc--let-go)
  (unless (or (mc--own-p this-command)
              (minor-mode-p 'rectangular-region-mode)
              (not (mc--valid-p)))
    (buffer-put 'mc--held
                (list this-command (mc--places (buffer-get 'mc--ranges))
                      (buffer-modified-tick)))))

(defun mc--after-command ()
  "Put the cursors together again after a command that moved the primary one or
changed the text, and run it at the others too if it is one that does."
  (let* ((held (buffer-get 'mc--held))
         (command this-command)
         (all (member command mc/cmds-to-run-for-all)))
    (cond ((minor-mode-p 'rectangular-region-mode) nil)
          ((or (null held)
               ;; Held before something else, and left behind: M-x alone runs
               ;; another command than its own.
               (not (member (car held) (cons command mc--by-name)))
               (and (not all) (mc--valid-p)))
           (mc--let-go)
           (mc--check))
          (t
           (buffer-put 'mc--held nil)
           (when (eq command 'repeat) (setq command mc--command))
           (mc--resume command (nth 1 held)
                       (= (nth 2 held) (buffer-modified-tick)))))))

(defun mc--asks-p (command)
  "Return t when COMMAND asks for an argument, which it would at each cursor."
  (and (seq-filter (lambda (arg)
                     (not (member (format "%s" (car arg)) '("count" "raw-count" "region"))))
                   (command-args command))
       t))

(defun mc--resume (command places same)
  "Go on with the cursors at PLACES after COMMAND has run at the primary one,
running it at the others if it is to. SAME says that the text did not change."
  (let ((ranges (mapcar
                 (lambda (range)
                   (if (and (nth 2 range) (not (member command mc--history)))
                       (mc--range (if (use-region-p) (mc--other-end) (point))
                                  (point) t)
                     range))
                 (mc--ranges-at places same))))
    (cond ((not (and command (commandp command)))
           (minor-mode-off 'multiple-cursors-mode))
          ((or (member command mc/cmds-to-run-for-all)
               (and mc/always-run-for-all
                    (not (member command mc/cmds-to-run-once))
                    (not (mc--asks-p command))))
           (setq mc--command command)
           (mc--run-for-others command ranges))
          (t
           (setq mc--command command)
           (setq mc--once command)
           (mc--show (mc--merged ranges))
           (unless (or (member command mc/cmds-to-run-once) (mc--asks-p command))
             (buffer-put 'mc--asked (list command ranges (buffer-modified-tick)))
             (y-or-n (format "Do %s for all cursors?" command)
                     'mc--answer-all 'mc--answer-once))))))

(defun mc--answer (all)
  "Remember for the command asked about whether it runs at ALL cursors, and
run it there."
  (let ((asked (buffer-get 'mc--asked)))
    (buffer-put 'mc--asked nil)
    (when asked
      (mc--remember (car asked) all)
      (when (and all (= (nth 2 asked) (buffer-modified-tick)))
        (mc--run-for-others (car asked) (nth 1 asked))))))

(defun mc--answer-all ()
  "Run the command asked about at every cursor, now and from now on."
  (mc--answer t))

(defun mc--answer-once ()
  "Run the command asked about at the primary cursor alone from now on."
  (mc--answer nil))

(defvar mc--choices-loaded nil "Whether the answers of the runs before are in the lists.")

(defun mc--choose (command all)
  "Put COMMAND in the list of those run at ALL cursors, or in that of those run
once."
  (if all
      (setq mc/cmds-to-run-for-all (seq-uniq (cons command mc/cmds-to-run-for-all)))
    (setq mc/cmds-to-run-once (seq-uniq (cons command mc/cmds-to-run-once)))))

(defun mc--load-choices ()
  "Put in the lists the answers given in the runs before."
  (unless mc--choices-loaded
    (setq mc--choices-loaded t)
    (dolist (choice (session-value 'mc-commands))
      (let ((command (intern (car choice))))
        (unless (or (member command mc/cmds-to-run-for-all)
                    (member command mc/cmds-to-run-once))
          (mc--choose command (nth 1 choice)))))))

(defun mc--remember (command all)
  "Keep, for this run and the next ones, that COMMAND runs at ALL cursors, or
once."
  (mc--choose command all)
  (let ((name (symbol-name command)))
    (set-session-value 'mc-commands
                       (cons (list name all)
                             (seq-remove (lambda (choice) (equal name (car choice)))
                                         (session-value 'mc-commands)))))
  (mc--install-remapping))

(defvar mc--once nil "The last command run at the primary cursor alone.")

(defun mc--repeat-once ()
  "Run at the other cursors the last command run at the primary one alone."
  (when (mc--ranges) (mc--run-for-others mc--once (buffer-get 'mc--ranges))))

(defcommand mc/repeat-command nil nil
  "Run at the other cursors the last command that ran at the primary one alone,
asking first unless `mc/always-repeat-command' is set."
  (cond ((null mc--once) (message "No command to repeat"))
        ((not (buffer-get 'mc--ranges)) (message "There is one cursor"))
        (mc/always-repeat-command (mc--repeat-once))
        (t (y-or-n (format "Repeat %s at the other cursors?" mc--once)
                   'mc--repeat-once))))

(defcommand mc--unsupported nil nil
  "Say that the command of the key does not work with several cursors."
  (message "%s is not supported with multiple cursors" this-original-command))

;; ---------------------------------------------------------------------------
;; Hiding the lines without a cursor
;; ---------------------------------------------------------------------------

(define-minor-mode mc-hide-unmatched-lines-mode "hu"
  "Hide the lines without a cursor, but for `hum/lines-to-expand' above and
below each. The first line of the buffer is always in view.")

(defun hum--mode-changed ()
  "Fold away the lines without a cursor as the mode goes on, and show them as it
goes off."
  (remove-folds 'mc-hidden)
  (when (minor-mode-p 'mc-hide-unmatched-lines-mode)
    ;; Lines are hidden after the end of the last one in view.
    (let ((shown 1) (last-line (line-number-at-pos (point-max) t)))
      (dolist (range (append (mc--current-ranges) (list nil)))
        (let* ((line (if range
                         (line-number-at-pos (mc--caret range) t)
                       (+ last-line 1 hum/lines-to-expand)))
               (hidden (- line hum/lines-to-expand 1)))
          (when (> hidden shown)
            (make-fold (line-column-to-position shown (point-max))
                       (line-column-to-position hidden (point-max))
                       'mc-hidden hum/placeholder))
          (setq shown (max shown (min last-line (+ line hum/lines-to-expand)))))))))

(add-hook 'mc-hide-unmatched-lines-mode "minor-mode-hook" 'hum--mode-changed)

(defcommand hum/keyboard-quit nil nil
  "Show again the lines `mc-hide-unmatched-lines-mode' hid, keeping the
cursors."
  (minor-mode-off 'mc-hide-unmatched-lines-mode))

;; ---------------------------------------------------------------------------
;; A rectangle of selections
;; ---------------------------------------------------------------------------
;;
;; Point moves alone, and after each command the selections are set again, one
;; a line, between its column and the anchor's. The first command that acts on
;; them leaves an ordinary set of cursors.

(defcommand set-rectangular-region-anchor nil nil
  "Start a rectangle at point: as it moves, each line from here to there has a
cursor and a selection, between the two columns. Type to replace them, Return
to go on with the cursors as they are, C-g to stop."
  (when (mc--ready-p)
    (mc/clear)
    (rrm--end)
    (set-mark (point))
    (buffer-put 'rrm--anchor (make-marker (point)))
    (buffer-put 'rrm--tick (buffer-modified-tick))
    (minor-mode-on 'rectangular-region-mode)))

(defun rrm--end ()
  "Stop following point with the rectangle, leaving its cursors."
  (when (buffer-get 'rrm--anchor)
    (delete-marker (buffer-get 'rrm--anchor))
    (buffer-put 'rrm--anchor nil)
    (minor-mode-off 'rectangular-region-mode)
    (mc--install-remapping)
    (when (minor-mode-p 'multiple-cursors-mode) (mc--check))))

(defun rrm--ranges ()
  "Return the ranges of the lines between the anchor and point that are long
enough to reach both columns, point's own whatever its length."
  (let* ((anchor (position-to-line-column (marker-position (buffer-get 'rrm--anchor))))
         (place (position-to-line-column (point)))
         (line (min (car anchor) (car place)))
         (last-line (max (car anchor) (car place)))
         (wide (max (nth 1 anchor) (nth 1 place)))
         (ranges nil))
    (while (<= line last-line)
      (let ((primary (= line (car place)))
            (end (position-to-line-column (line-column-to-position line (point-max)))))
        (when (or primary (>= (nth 1 end) wide))
          (setq ranges
                (cons (mc--range (line-column-to-position line (nth 1 anchor))
                                 (line-column-to-position line (nth 1 place))
                                 primary)
                      ranges))))
      (setq line (+ line 1)))
    (reverse ranges)))

(defun rrm--after-command ()
  "Set the selections of the rectangle again, or end it after a command that
acted on them."
  (cond ((null (buffer-get 'rrm--anchor)) nil)
        ((or (mc--own-p this-command)
             (member this-command '(kill-ring-save keyboard-quit))
             (not (= (buffer-get 'rrm--tick) (buffer-modified-tick))))
         (rrm--end))
        (t (let ((ranges (rrm--ranges)))
             (if (mc--too-many-p (length ranges)) (rrm--end) (mc--show ranges))))))

(add-hook 'rectangular-region-mode "post-command-hook" 'rrm--after-command)

(defcommand rrm/switch-to-multiple-cursors nil nil
  "End the rectangle, and go on with its cursors and selections."
  (rrm--end))

(defcommand rrm/keyboard-quit nil nil
  "End the rectangle, its cursors and its selections."
  (rrm--end)
  (mc/clear))

;; ---------------------------------------------------------------------------
;; The keys
;; ---------------------------------------------------------------------------

(define-key 'multiple-cursors-mode "<ret>" 'mc/clear)
(define-key 'multiple-cursors-mode "C-j" 'mc--newline)
(define-key 'multiple-cursors-mode "C-v" 'mc/cycle-forward)
(define-key 'multiple-cursors-mode "M-v" 'mc/cycle-backward)
(define-key 'multiple-cursors-mode "C-'" 'mc-hide-unmatched-lines-mode)
(define-key 'multiple-cursors-mode "C-:" 'mc/repeat-command)
(define-key 'mc-hide-unmatched-lines-mode "<ret>" 'hum/keyboard-quit)
(define-key 'mc-hide-unmatched-lines-mode "C-g" 'hum/keyboard-quit)
(define-key 'rectangular-region-mode "<ret>" 'rrm/switch-to-multiple-cursors)
(define-key 'rectangular-region-mode "C-g" 'rrm/keyboard-quit)

(defconst mc--own-remapping
  '((self-insert . mc--self-insert)
    (insert-pasted-text . mc--paste)
    (yank . mc--yank)
    (yank-pop . mc--yank-pop)
    (quoted-insert . mc--quoted-insert)
    (zap-to-char . mc--zap-to-char)
    (newline . mc--newline)
    (insert-newline . mc--newline)
    (delete-char . mc--delete-forward)
    (delete-backward-char . mc--delete-backward)
    (electric-pair-delete-char . mc--delete-forward)
    (electric-pair-delete-forward . mc--delete-forward)
    (electric-pair-delete-backward . mc--delete-backward)
    (kill-region . mc--kill-region)
    (kill-ring-save . mc--kill-ring-save)
    (isearch-forward . mc--unsupported)
    (isearch-backward . mc--unsupported)
    (isearch-forward-regexp . mc--unsupported)
    (isearch-backward-regexp . mc--unsupported))
  "The commands that have one of their own for the full cursor set.")

(defconst mc--region-remapping
  '((set-mark . mc--set-mark)
    (shift-select . mc--shift-select)
    (exchange-point-and-mark . mc--exchange-point-and-mark)
    (keyboard-quit . mc/keyboard-quit))
  "Those that set the selections, which in a rectangle point alone does.")

(defun mc--remapping ()
  "Return the property command-remapping of a buffer with several cursors."
  (let ((rectangle (minor-mode-p 'rectangular-region-mode)))
    (append mc--own-remapping
            (if rectangle nil mc--region-remapping)
            (mapcar (lambda (entry) (cons (car entry) 'mc--kill-command))
                    mc--kill-reach)
            (mapcar (lambda (command) (cons command 'mc--run))
                    (if rectangle
                        (seq-remove (lambda (command) (member command mc--motions))
                                    mc/cmds-to-run-for-all)
                      mc/cmds-to-run-for-all)))))

(provide 'multiple-cursors)
