;;; multiple-cursors --- edit several ranges in one buffer.
;;;
;;; While a buffer has more than one cursor, its `command-remapping' sends the
;;; commands of the keys here, and each acts at every cursor: typing, deleting
;;; and killing as one `replace-regions', the commands of
;;; `mc/cmds-to-run-for-all' one cursor after the other.
;;; User manual: the `multiple-cursors' page.
;;; Design: `doc/architettura-editor.typ, <modifiche-multiple>`.

(require 'commands)

(make-minor-mode 'multiple-cursors-mode "MC")

(defconst mc--limit 256 "Maximum number of cursors in one buffer.")

(defvar mc/cmds-to-run-for-all
  '(forward-char backward-char forward-word backward-word
    next-line move-next-line previous-line move-previous-line
    beginning-of-line move-beginning-of-line end-of-line move-end-of-line
    back-to-indentation forward-paragraph backward-paragraph
    forward-sexp backward-sexp up-list backward-up-list down-list
    upcase-word downcase-word capitalize-word transpose-chars transpose-words
    delete-horizontal-space just-one-space open-line join-line
    indent-for-tab-command comment-dwim)
  "The commands run once at each cursor while there are several, beside those
that type, delete, kill and yank. A command that moves point, one that edits
around it, and one that acts on the region can all be here; one that asks
something, or goes to another buffer, cannot. Read as a second cursor appears.

Example:
  (with-eval-after-load 'multiple-cursors
    (push 'surround-word mc/cmds-to-run-for-all))")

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
    (buffer-put 'command-remapping (buffer-get 'mc--previous-remapping)))
  (buffer-put 'mc--ranges nil)
  (buffer-put 'mc--tick nil)
  (buffer-put 'mc--extending nil)
  (buffer-put 'mc--previous-remapping nil)
  (remove-overlays 'multiple-cursors)
  (clear-virtual-text 'multiple-cursors))

(defun mc--mode-changed ()
  "Restore the buffer's former command mappings when the mode goes off."
  (unless (minor-mode-p 'multiple-cursors-mode) (mc--erase)))

(defun mc--check ()
  "End the session if another command or a reload changed its positions."
  (unless (mc--valid-p) (minor-mode-off 'multiple-cursors-mode)))

(add-hook 'multiple-cursors-mode "minor-mode-hook" 'mc--mode-changed)
(add-hook 'multiple-cursors-mode "post-command-hook" 'mc--check)
(add-hook 'multiple-cursors-mode "after-revert-hook" 'mc--check)

(defvar mc--shown 0
  "How many times the cursors have been set, anywhere: a kill that finds it as
the kill before left it goes on with that one.")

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
      (unless (minor-mode-p 'multiple-cursors-mode)
        (buffer-put 'mc--previous-remapping (buffer-get 'command-remapping))
        (minor-mode-on 'multiple-cursors-mode)
        (buffer-put 'command-remapping
                    (append (mc--remapping) (buffer-get 'mc--previous-remapping))))
      (buffer-put 'mc--ranges ranges)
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

(defun mc--seed ()
  "Return the primary selection, or the symbol at point."
  (cond ((not (and (use-region-p) (< (region-beginning) (region-end))))
         (let ((bounds (bounds-of-thing-at-point 'symbol)))
           (when bounds (mc--range (car bounds) (nth 1 bounds) t))))
        ((mc--valid-p) (mc--primary (buffer-get 'mc--ranges)))
        (t (mc--range (region-beginning) (region-end) t))))

(defun mc--report (ranges)
  "Show and count RANGES, keeping the previous set if there are too many."
  (if (> (length ranges) mc--limit)
      (message "Multiple cursors are limited to %d positions" mc--limit)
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

(defun mc--mark (direction &optional skip)
  "Mark occurrences of the seed in DIRECTION: next, previous or all. With SKIP,
the occurrence added takes the place of the last one there."
  (when (mc--ready-p)
    (let ((seed (mc--seed)))
      (if (not seed)
          (message "Select text or place point on a symbol first")
        (let* ((start (car seed))
               (end (nth 1 seed))
               (width (- end start))
               (ranges (if (and (mc--valid-p) (use-region-p))
                           (buffer-get 'mc--ranges)
                         (list seed)))
               (first (caar ranges))
               (last-end (nth 1 (car (reverse ranges))))
               (scan (scan-buffer (buffer-substring start end) nil
                                  (if (eq direction 'all) (+ mc--limit 1) 10000)))
               (before nil) (after nil))
          (if (car scan)
              (message "Too many matches for multiple cursors")
            (progn
              (dolist (entry (nth 1 scan))
                (let* ((from (nth 4 entry))
                       (to (+ from width))
                       (range (list from to nil (nth 3 seed))))
                  (cond ((<= to (if (eq direction 'all) start first))
                         (setq before (cons range before)))
                        ((>= from (if (eq direction 'all) end last-end))
                         (setq after (cons range after))))))
              (cond ((eq direction 'all)
                     (mc--report (append (reverse before) (list seed)
                                         (reverse after))))
                    ((and (eq direction 'previous) before)
                     (mc--report (mc--added (car before) ranges direction skip)))
                    ((and (eq direction 'next) after)
                     (mc--report (mc--added (car (reverse after)) ranges direction
                                            skip)))
                    (t
                     (unless (cdr ranges) (mc--show ranges))
                     (message "No %s occurrence" direction))))))))))

(defcommand mc/mark-next-like-this nil nil
  "Add a cursor at the next occurrence of the region or symbol at point."
  (mc--mark 'next))

(defcommand mc/mark-previous-like-this nil nil
  "Add a cursor at the previous occurrence of the region or symbol at point."
  (mc--mark 'previous))

(defcommand mc/mark-all-like-this nil nil
  "Add cursors at all non-overlapping occurrences of the region or symbol."
  (mc--mark 'all))

(defcommand mc/skip-to-next-like-this nil nil
  "Add a cursor at the next occurrence, as `mc/mark-next-like-this' does, and
take away the last one there: the occurrence it is on is left as it is."
  (mc--mark 'next t))

(defcommand mc/skip-to-previous-like-this nil nil
  "Add a cursor at the previous occurrence, as `mc/mark-previous-like-this'
does, and take away the first one there: the occurrence it is on is left as it
is."
  (mc--mark 'previous t))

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

(defun mc--region ()
  "Return the region as (START END), or nil, with a message, when it is empty."
  (if (and (use-region-p) (< (region-beginning) (region-end)))
      (list (region-beginning) (region-end))
    (message "Select a region first")
    nil))

(defcommand mc/mark-all-in-region (text) ("sMark all in region: ")
  "Put a cursor at each occurrence of TEXT in the region, selecting it."
  (let ((region (and (mc--ready-p) (mc--region)))
        (ranges nil))
    (when (and region (not (string-empty-p text)))
      (dolist (entry (nth 1 (scan-buffer text nil 10000)))
        (let* ((from (nth 4 entry)) (to (+ from (length text))))
          (when (and (>= from (car region)) (<= to (nth 1 region)))
            (setq ranges (cons (mc--range from to nil) ranges)))))
      (if (not ranges)
          (message "No occurrence of %s in the region" text)
        (setq ranges (reverse ranges))
        (mc--report (cons (mc--made-primary (car ranges)) (cdr ranges)))))))

(defun mc--edit-lines (column)
  "Put a cursor at COLUMN, nil for point's, of each line the region reaches."
  (let ((region (and (mc--ready-p) (mc--region))))
    (when region
      (let* ((place (position-to-line-column (point)))
             (line (car (position-to-line-column (car region))))
             (last-line (car (position-to-line-column (- (nth 1 region) 1))))
             (primary-line (min (car place) last-line))
             (ranges nil))
        (if (> (+ (- last-line line) 1) mc--limit)
            (message "Multiple cursors are limited to %d positions" mc--limit)
          (while (<= line last-line)
            (let ((at (line-column-to-position line (or column (nth 1 place)))))
              (setq ranges (cons (mc--range at at (= line primary-line)) ranges)))
            (setq line (+ line 1)))
          (mc--report (reverse ranges)))))))

(defcommand mc/edit-lines nil nil
  "Put a cursor on each line reached by the region, at point's column."
  (mc--edit-lines nil))

(defcommand mc/edit-beginnings-of-lines nil nil
  "Put a cursor at the start of each line reached by the region."
  (mc--edit-lines 0))

(defcommand mc/edit-ends-of-lines nil nil
  "Put a cursor at the end of each line reached by the region."
  ;; A column past the end of a line is its end.
  (mc--edit-lines (point-max)))

(defcommand mc/clear nil nil
  "End multiple-cursor editing in the current buffer."
  (minor-mode-off 'multiple-cursors-mode)
  (deactivate-mark))

(defun mc--quit ()
  "End the cursor session and run the usual keyboard quit."
  (mc/clear)
  (keyboard-quit))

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

(defcommand mc--yank nil nil
  "Insert the most recent kill at all cursors: at each its own, when as many
cursors as there are now killed it."
  (let ((text (current-kill)) (ranges (mc--ranges)))
    (cond ((null ranges) nil)
          ((null text) (message "Kill ring is empty"))
          ((and mc--kill (string= text (car mc--kill))
                (= (length (nth 1 mc--kill)) (length ranges)))
           (mc--replace ranges (nth 1 mc--kill)))
          (t (mc--paste text)))))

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

(defcommand mc/insert-numbers (&optional n) ("P")
  "Insert a number at each cursor, or in place of its selection: N, 0 by
default, at the first in the buffer, and one more at each after it."
  (let ((number (if n (mc--count n) 0)) (texts nil)
        (ranges (and (mc--valid-p) (buffer-get 'mc--ranges))))
    (if (not ranges)
        (message "There is one cursor")
      (dolist (range ranges)
        (setq texts (cons (format "%d" number) texts))
        (setq number (+ number 1)))
      (mc--replace ranges (reverse texts)))))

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
    (setq mc--kill (list whole texts mc--shown))))

(defcommand mc--kill-command (&optional n) ("P")
  "Kill at every cursor what the command of the key kills with N."
  (let ((command (mc--original-command)) (spans nil) (backward nil))
    (when (assq command mc--kill-reach)
      (save-excursion
        (dolist (range (mc--ranges))
          (let ((span (mc--kill-span range command n)))
            (when (nth 3 span) (setq backward t))
            (setq spans (cons span spans)))))
      (setq spans (mc--merged (reverse spans)))
      (let* ((texts (mc--texts spans))
             (before (and mc--kill
                          (= (nth 2 mc--kill) mc--shown)
                          (= (length (nth 1 mc--kill)) (length texts))
                          mc--kill)))
        (when (mc--replace spans "")
          (mc--save-kill texts before backward))))))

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

(defun mc--run-for-all (command select)
  "Run COMMAND at each cursor. With SELECT, or after a C-<space>, what it moves
over is selected."
  (let ((ranges (mc--ranges))
        (tick (buffer-modified-tick))
        (extending (buffer-get 'mc--extending))
        (places nil) (landed nil) (failure nil))
    ;; Markers, since each run may move the text of the cursors after it; from
    ;; the last cursor to the first, so that none is where another's insertion
    ;; goes.
    (dolist (range ranges)
      (setq places (cons (list (make-marker (mc--caret range))
                               (make-marker (mc--anchor range))
                               (nth 2 range) (nth 4 range))
                         places)))
    (dolist (place places)
      (let ((caret (marker-position (car place)))
            (anchor (marker-position (nth 1 place)))
            (goal nil))
        (goto-char caret)
        (if (= caret anchor) (deactivate-mark) (set-mark anchor))
        (condition-case why
            (setq goal (mc--run-at command (nth 3 place)))
          (error (unless failure (setq failure why))))
        (delete-marker (car place))
        (setq landed (cons (list (make-marker (point) t) (nth 1 place)
                                 (nth 2 place) goal)
                           landed))))
    (when ranges
      (setq select (and (or select extending) (= tick (buffer-modified-tick))))
      (setq ranges
            (mapcar (lambda (place)
                      (let ((caret (marker-position (car place)))
                            (anchor (marker-position (nth 1 place))))
                        (delete-marker (car place))
                        (delete-marker (nth 1 place))
                        (mc--range (if select anchor caret) caret
                                   (nth 2 place) (nth 3 place))))
                    landed))
      (mc--show (mc--merged ranges) (and select extending))
      (when failure (message "%s" (nth 1 failure))))))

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
;; The keys
;; ---------------------------------------------------------------------------

(defconst mc--own-remapping
  '((self-insert . mc--self-insert)
    (insert-pasted-text . mc--paste)
    (yank . mc--yank)
    (newline . mc--newline)
    (insert-newline . mc--newline)
    (delete-char . mc--delete-forward)
    (delete-backward-char . mc--delete-backward)
    (electric-pair-delete-char . mc--delete-forward)
    (electric-pair-delete-forward . mc--delete-forward)
    (electric-pair-delete-backward . mc--delete-backward)
    (kill-region . mc--kill-region)
    (kill-ring-save . mc--kill-ring-save)
    (set-mark . mc--set-mark)
    (shift-select . mc--shift-select)
    (exchange-point-and-mark . mc--exchange-point-and-mark)
    (keyboard-quit . mc--quit))
  "The commands that have one of their own for the full cursor set.")

(defun mc--remapping ()
  "Return the property command-remapping of a buffer with several cursors."
  (append mc--own-remapping
          (mapcar (lambda (entry) (cons (car entry) 'mc--kill-command))
                  mc--kill-reach)
          (mapcar (lambda (command) (cons command 'mc--run))
                  mc/cmds-to-run-for-all)))

(provide 'multiple-cursors)
