;;; parens --- brackets and quotes: closed as you type, and shown in pairs.
;;;
;;; Two minor modes, and one command over both. `electric-pair-mode': typing
;;; an opening delimiter inserts its partner, typing the closing one steps over
;;; it, typing either with the region active puts the pair around it, and
;;; deleting from the middle of an empty pair deletes both. `show-paren-mode':
;;; the bracket next to point is drawn with the one it pairs with, by the
;;; editor, in the window with the keyboard. `parens-mode' turns the two on and
;;; off together.
;;; User manual: the `pairs' page.
;;; Design: `doc/architettura-editor.typ, <mod-parens>`.
;;;
;;; Sections:
;;;   Showing the pair
;;;   Pairing as you type
;;;   Looking around point
;;;   Around the region
;;;   The hook
;;;   Return inside an empty pair
;;;   Deleting
;;;   Turning pairing on
;;;   The two together

(require 'commands)
(require 'debug)

;; ---------------------------------------------------------------------------
;; Showing the pair
;; ---------------------------------------------------------------------------

(define-minor-mode show-paren-mode nil
  "Draw the bracket next to point with the one it pairs with, in the current
buffer: on, off, or the other way with no argument. On in every buffer unless
turned off.

Example:
  (show-paren-mode -1)")

;; The rules of the roles: see the `writing-minor-modes' page, BUFFER ROLES.
;; A prompt shows the pairs of what is typed at it, an expression for M-:
;; above all.
(minor-mode--distributed-policy 'show-paren-mode 'allow 'prompt)

(define-globalized-minor-mode global-show-paren-mode show-paren-mode nil
  "Turn `show-paren-mode' on in every buffer, or off in all of them.
The buffers to come follow; with no argument, the other way from how it is. On
unless turned off." t)

;; ---------------------------------------------------------------------------
;; Pairing as you type
;; ---------------------------------------------------------------------------

(define-minor-mode electric-pair-mode nil
  "Pair delimiters in the current buffer: typing an opening one inserts its
partner, typing the closing one steps over it, typing either with the region
active puts the pair around it, and deleting from the middle of an empty pair
deletes both. On in the buffers of the modes `electric-pair-enable' names.")

(defun electric-pair--on-p ()
  "Whether `electric-pair-mode' is on in the current buffer."
  (minor-mode-p 'electric-pair-mode))

(defvar electric-pair-open-newline-between-pairs t
  "Whether Return between the halves of an empty pair, as in {|}, opens a line
between them for point, with the closer on the line after, as in Emacs.")

(defvar electric-pair-skip-self t
  "Whether typing a closing delimiter where one already is steps over it,
rather than inserting a second.")

;; ---------------------------------------------------------------------------
;; Looking around point
;; ---------------------------------------------------------------------------

(defun electric-pair--char-after ()
  "The character after point as a one-character string, or nil at end of buffer."
  (if (< (point) (point-max))
      (buffer-substring (point) (+ (point) 1))
      nil))

(defun electric-pair--char-before ()
  "The character before point as a one-character string, or nil at start of buffer."
  (if (> (point) (point-min))
      (buffer-substring (- (point) 1) (point))
      nil))

(defun electric-pair--in-string-or-comment (position)
  "Whether POSITION is inside a string or a comment."
  ;; A position, not point: the character just typed may have opened the
  ;; string.
  (let ((state (syntax-ppss position)))
    (or (nth 2 state) (nth 3 state))))

(defun electric-pair--closed-ahead-p ()
  "Whether the text after point closes every list that is open at it."
  ;; Depth zero anywhere ahead: see `balance-point'.
  (if (balance-point) t nil))

(defun electric-pair--word-after-p ()
  "Whether the character after point belongs to a word."
  ;; Before a word, a `(' is about to wrap it: no pair.
  (let ((next (electric-pair--char-after)))
    (and next (eq (syntax-class next) 'symbol))))

;; ---------------------------------------------------------------------------
;; Around the region
;; ---------------------------------------------------------------------------

(defvar electric-pair-region-quotes '("\"")
  "The quotes that go around the region when typed with one active even where
the major mode does not take them for the delimiters of a string, as in prose:
a list of one-character strings. The mode's own do in any case.

Example:
  (setq electric-pair-region-quotes '(\"\\\"\" \"'\" \"`\"))")

(defun electric-pair-around (typed)
  "The pair the delimiter TYPED, a string, puts around a region, as (OPENER .
CLOSER), or nil when it puts none."
  (let ((class (syntax-class typed)))
    (cond ((or (eq class 'string) (member typed electric-pair-region-quotes))
           (cons typed typed))
          ((eq class 'open)
           (let ((closer (matching-delimiter typed)))
             (and closer (cons typed closer))))
          ((eq class 'close)
           (let ((opener (matching-delimiter typed)))
             (and opener (cons opener typed))))
          (t nil))))

(defvar electric-pair--region nil
  "The region active as the character being typed came, as (POINT . MARK), or
nil when there was none.")

(defun electric-pair--note-region ()
  "Keep the region a character about to be typed finds active."
  ;; Before the command: the insertion, like any edit, ends the region. Not
  ;; with overwriting on, where the character takes the place of another;
  ;; asked of the list, since the module that makes that mode may be left out.
  (setq electric-pair--region
        (if (and (eq this-command 'self-insert)
                 (use-region-p)
                 (not (= (point) (mark)))
                 (not (member 'overwrite-mode (minor-modes))))
            (cons (point) (mark))
            nil)))

(defun electric-pair--wrap (region)
  "Put the delimiter just typed at one end of REGION, a (POINT . MARK) pair,
and its partner around the text REGION covered, and return t; nil, with nothing
done, when what was typed is no delimiter."
  (let* ((here (car region))
         ;; More than one with a count, none with a count of 0.
         (count (- (point) here))
         (typed (electric-pair--char-before))
         (pair (and typed (> count 0) (electric-pair-around typed))))
    (if pair
        (let* ((start (min here (cdr region)))
               (end (max here (cdr region)))
               (quote (string= (car pair) (cdr pair)))
               (closing (and (not quote) (string= typed (cdr pair))))
               (after-opener (+ start count))
               (after-closer (+ end count count)))
          (delete-region here (point))
          (goto-char end)
          (insert (make-string count (cdr pair)))
          (goto-char start)
          (insert (make-string count (car pair)))
          ;; Point after the half typed, as in Emacs; the two quotes are the
          ;; same, and point stays at the end it was.
          (goto-char (if (or closing (and quote (= here end)))
                         after-closer
                         after-opener))
          t)
        nil)))

;; ---------------------------------------------------------------------------
;; The hook
;; ---------------------------------------------------------------------------

(defun electric-pair-post-self-insert ()
  "Pair, or step over, the delimiter just typed, which is before point, or put
it and its partner around the region that was active.

Run from `post-self-insert-hook' where `electric-pair-mode' is on."
  ;; Quotes before the in-string test, which would refuse every closing
  ;; quote: just before one, the state is inside its string.
  (cond
   ((not (electric-pair--on-p)) nil)
   ;; The region first, in a string and a comment too, and quotes even where
   ;; they are not paired: what to enclose has been said.
   ((and electric-pair--region (electric-pair--wrap electric-pair--region)) nil)
   ;; Return, which may have run after electric-indent had its turn: the
   ;; pair is found by where point is, not by the character before it.
   ((eq this-command 'newline)
    (if (and electric-pair-open-newline-between-pairs
             (electric-pair--split-pair-p))
        (electric-pair--open-newline)))
   (t
      (let* ((typed (electric-pair--char-before))
             (class (and typed (syntax-class typed)))
             (partner (and typed (matching-delimiter typed))))
        ;; Only a quote, an opener with a partner and a closer that may step
        ;; can pair: for any other character the cond below gives nil. They
        ;; alone pay for the state, a scan from the last checkpoint, which in
        ;; a large buffer just opened is its start.
        (if (or (eq class 'string)
                (and (eq class 'open) partner)
                (and (eq class 'close) electric-pair-skip-self))
            ;; The state before the typed character, which may have opened a
            ;; string or a comment.
            (let* ((state (syntax-ppss (- (point) 1)))
                   (in-string (nth 2 state))
                   (in-comment (nth 3 state))
                   (next (electric-pair--char-after)))
              (cond
               ;; A comment is prose: nothing in it pairs.
               (in-comment nil)

               ;; A quote opens or closes as what is next to it says.
               ((eq class 'string)
                (cond
                 ((electric-pair--quotes-inhibited) nil)
                 ;; On the partner: step over it.
                 ((and next (string= next typed) electric-pair-skip-self)
                  (progn (delete-backward-char) (forward-char)))
                 ;; Inside a string, not at its end: nothing to open.
                 (in-string nil)
                 ((electric-pair--word-after-p) nil)
                 (t (progn (insert typed) (backward-char)))))

               ;; Everything else leaves the contents of strings alone.
               (in-string nil)

               ;; An opener: its partner after point, unless the list it opens
               ;; is closed already, as when a deleted `{' is typed back.
               ((and (eq class 'open) partner)
                (if (or (electric-pair--word-after-p)
                        (electric-pair--closed-ahead-p))
                    nil
                    (progn (insert partner) (backward-char))))

               ;; A closer, where one is already doing the job.
               ((and (eq class 'close) electric-pair-skip-self)
                (electric-pair--closing typed next))

               ;; A closer with skipping turned off, or nothing to skip to.
               (t nil)))))))
  nil)

;; ---------------------------------------------------------------------------
;; Return inside an empty pair
;; ---------------------------------------------------------------------------

(defun electric-pair--split-pair-p ()
  "Whether Return has just split an empty pair: the list point is in opens on
the line above, with only blanks between its opener and point, and its closer
is the first thing after point, past blanks."
  (let* ((state (syntax-ppss (point)))
         (open (nth 4 state)))
    (if (and open
             (not (nth 2 state))
             (not (nth 3 state))
             ;; One newline between, and blanks around it: what Return made of
             ;; {|}, whether or not the new line is indented yet.
             (string-match-p "^[ \t]*\n[ \t]*$"
                             (buffer-substring (+ open 1) (point))))
        (let ((closer-at (electric-pair--skip-blanks-forward (point))))
          (and (< closer-at (point-max))
               (string= (buffer-substring closer-at (+ closer-at 1))
                        (matching-delimiter (buffer-substring open (+ open 1))))))
        nil)))

(defun electric-pair--open-newline ()
  "Put the closer after point on a line of its own, leaving point on the line
between the halves of the pair; with `electric-indent-mode' on, indent both."
  (let ((here (point)))
    (insert "\n")
    (goto-char here)
    (if (minor-mode-p 'electric-indent-mode)
        ;; By line number: indenting the closer's line moves this line's end.
        (let ((middle (line-number-at-point)))
          (goto-line (+ middle 1))
          (indent-line)
          (goto-line middle)
          (indent-line)))))

(defun electric-pair--quotes-inhibited ()
  "Whether this mode has an electric-pair-inhibit-quotes property."
  (get (major-mode) 'electric-pair-inhibit-quotes))

(defun electric-pair--closing (typed next)
  "Step over NEXT when it is the closer TYPED, go to the closer already ahead,
taking away the line left blank, or leave TYPED where it is."
  ;; TYPED is in the buffer already: taken out, within the one command. A `}'
  ;; above one already there goes to the end of the block, and the line it was
  ;; typed on goes too when nothing else is on it.
  (cond
   ((and next (string= next typed))
    (progn (delete-backward-char) (forward-char)))
   (t
    (progn
      (delete-backward-char)
      ;; Surplus only if the buffer balances without it and there is a list
      ;; to move out of: at the top level a `}' is a character wanted.
      (let ((here (point)))
        (if (and (electric-pair--closed-ahead-p)
                 (progn (up-list) (> (point) here)))
            (electric-pair--drop-blank-line here)
            (progn (goto-char here) (insert typed))))))))

(defun electric-pair--drop-blank-line (pos)
  "Take away the line POS is on, its newline with it, when it holds only
blanks; point, which is past that line, stays after the same text."
  (let ((start (electric-pair--skip-blanks-backward pos))
        (end (electric-pair--skip-blanks-forward pos))
        (after (point)))
    (if (and (or (= start (point-min))
                 (string= (buffer-substring (- start 1) start) "\n"))
             (< end (point-max))
             (string= (buffer-substring end (+ end 1)) "\n"))
        (progn
          (delete-region start (+ end 1))
          (goto-char (- after (- (+ end 1) start)))))))

;; ---------------------------------------------------------------------------
;; Deleting
;; ---------------------------------------------------------------------------
;;
;; Commands on the keys of `delete-backward-char' and `delete-char', which
;; they call with the count, except for the active region and for an empty
;; pair with point in the middle, which go whole.

(defconst electric-pair-blanks '(" " "\t")
  "What may sit between two delimiters that still count as an empty pair:
spaces and tabs, never a newline.")

(defun electric-pair--blank-p (ch)
  "Whether CH is blank enough to sit inside an otherwise empty pair."
  (and ch (member ch electric-pair-blanks)))

(defun electric-pair--skip-blanks-forward (pos)
  "The first position at or after POS whose character is not blank."
  (let ((p pos))
    (while (and (< p (point-max))
                (electric-pair--blank-p (buffer-substring p (+ p 1))))
      (setq p (+ p 1)))
    p))

(defun electric-pair--skip-blanks-backward (pos)
  "The first position at or before POS whose preceding character is not blank."
  (let ((p pos))
    (while (and (> p (point-min))
                (electric-pair--blank-p (buffer-substring (- p 1) p)))
      (setq p (- p 1)))
    p))

(defun electric-pair--span-around-point ()
  "(START . END) of the empty pair point is inside, or nil."
  ;; Blanks either side skipped, for `(   |   )' as for `(|)'.
  (let ((back (electric-pair--skip-blanks-backward (point)))
        (fwd (electric-pair--skip-blanks-forward (point))))
    (if (and (> back (point-min)) (< fwd (point-max)))
        (let ((opener (buffer-substring (- back 1) back)))
          (if (and (eq (syntax-class opener) 'open)
                   (string= (buffer-substring fwd (+ fwd 1))
                            (matching-delimiter opener)))
              (cons (- back 1) (+ fwd 1))
              nil))
        nil)))

(defun electric-pair--delete-span (span)
  "Remove SPAN, a (START . END) pair, and leave point where it began."
  (goto-char (car span))
  (delete-char (- (cdr span) (car span))))

(defun electric-pair--delete (n region delete)
  "Delete as a delete key with count N does: the active region when REGION is
non-nil and N is 1, else the empty pair point is in the middle of when N is 1,
else what DELETE, called with N, deletes."
  ;; An empty region is no region, as in Emacs: the key deletes a character.
  (if (and region (= n 1) (use-region-p) (< (region-beginning) (region-end)))
      (delete-region (region-beginning) (region-end))
      (let ((span (and (= n 1)
                       (electric-pair--on-p)
                       (electric-pair--span-around-point))))
        (if span
            (electric-pair--delete-span span)
            (funcall delete n)))))

(defcommand electric-pair-delete-backward (&optional n) ("p")
  "Delete the N characters before point, 1 by default, or after it with N
negative, as `delete-backward-char' does. With N 1, delete instead the active
region, or the whole of the empty pair point is in the middle of."
  (electric-pair--delete (or n 1) t 'delete-backward-char))

(defcommand electric-pair-delete-forward (&optional n) ("p")
  "Delete the N characters after point, 1 by default, or before it with N
negative, as `delete-char' does. With N 1, delete instead the active region, or
the whole of the empty pair point is in the middle of."
  (electric-pair--delete (or n 1) t 'delete-char))

(defcommand electric-pair-delete-char (&optional n) ("p")
  "Delete as `electric-pair-delete-forward' does, but never the region, as C-d
does in Emacs."
  (electric-pair--delete (or n 1) nil 'delete-char))

;; ---------------------------------------------------------------------------
;; Turning pairing on
;; ---------------------------------------------------------------------------

(add-hook 'electric-pair-mode "pre-command-hook" 'electric-pair--note-region)
(add-hook 'electric-pair-mode "post-self-insert-hook" 'electric-pair-post-self-insert)

(defun electric-pair-enable (mode)
  "Turn `electric-pair-mode' on in the buffers of MODE: those open now, and
every one that gets MODE from now on.

Example:
  (electric-pair-enable 'cpp-mode)"
  (minor-mode-enable 'electric-pair-mode mode)
  ;; `minor-mode-enable' leaves the buffers already in MODE as they are.
  (dolist (name (all-buffer-names))
    (if (eq (major-mode name) mode)
        (minor-mode-on 'electric-pair-mode name))))

(electric-pair-enable 'fundamental-mode)
(electric-pair-enable 'rust-mode)

;; Rust's lifetimes make quote pairing wrong more often than right.
(put 'rust-mode 'electric-pair-inhibit-quotes t)

;; In the global map, not the minor mode's, which comes before a major mode's
;; and would take Backspace from a prompt or a search: the commands are the
;; plain deletes wherever the mode is off. Delete takes the region and C-d does
;; not, as in Emacs.
(define-key nil "<backspace>" 'electric-pair-delete-backward)
(define-key nil "C-d" 'electric-pair-delete-char)
(define-key nil "<delete>" 'electric-pair-delete-forward)

(define-globalized-minor-mode global-electric-pair-mode electric-pair-mode nil
  "Turn `electric-pair-mode' on in every buffer, or off in all of them.
The buffers to come follow; with no argument, the other way from how it is.")

;; ---------------------------------------------------------------------------
;; The two together
;; ---------------------------------------------------------------------------
;;
;; No third minor mode, which could be on with one of the two off: whether the
;; two are on is asked of them.

(defconst parens--modes '(electric-pair-mode show-paren-mode)
  "The minor modes `parens-mode' turns on and off.")

(defcommand parens-mode (&optional arg) ("P")
  "Pair delimiters as you type, `electric-pair-mode', and draw the bracket next
to point with its partner, `show-paren-mode', in the current buffer: both on,
or both off. With no argument, off when both are on, and on otherwise; with a
positive one on, with zero or a negative one off. One the buffer's role does
not admit is left out, as pairing is at a prompt.

Example:
  (add-hook 'python-mode \"major-mode-hook\" (lambda () (parens-mode 1)))"
  (let ((modes (seq-filter (lambda (mode) (null (minor-mode-refusal mode)))
                           parens--modes)))
    (if (null modes)
        (message "%s" (minor-mode-refusal 'show-paren-mode))
        (let ((wanted (if (null arg)
                          (not (seq-every-p 'minor-mode-p modes))
                          (minor-mode-wanted-p 'show-paren-mode arg))))
          (dolist (mode modes)
            (if wanted (minor-mode-on mode) (minor-mode-off mode)))
          (message "parens-mode %s" (if wanted "on" "off"))))))

(defcommand global-parens-mode (&optional arg) ("P")
  "Turn `global-electric-pair-mode' and `global-show-paren-mode' both on, or
both off: in every buffer, those open and those to come. With no argument, off
when both are on, and on otherwise; with a positive one on, with zero or a
negative one off.

Example:
  (global-parens-mode 1)"
  (let* ((wanted (if (null arg)
                     (not (and global-electric-pair-mode global-show-paren-mode))
                     (minor-mode-wanted-p 'show-paren-mode arg)))
         (each (if wanted 1 -1)))
    (global-electric-pair-mode each)
    (global-show-paren-mode each)
    (message "global-parens-mode %s" (if wanted "on" "off"))))

(defun parens-enable (mode)
  "Turn both `electric-pair-mode' and `show-paren-mode' on in the buffers of
MODE, those open and those to come, as `electric-pair-enable' does the first:
for `show-paren-mode', which starts on everywhere, this counts where
`global-show-paren-mode' is off.

Example:
  (parens-enable 'python-mode)"
  (electric-pair-enable mode)
  (minor-mode-enable 'show-paren-mode mode)
  (dolist (name (all-buffer-names))
    (if (eq (major-mode name) mode)
        (minor-mode-on 'show-paren-mode name))))

(log "parens loaded")
;; The two modules this one was made of, for the configurations that name them.
(provide 'electric-pair)
(provide 'show-paren)
(provide 'parens)
