;;; folding --- blocks folded out of sight and back, as hideshow and outline
;;; fold them in Emacs.
;;;
;;; The commands fold the blocks a function on folding-blocks-functions
;;; gives, as the language server's do, or else those the major mode's
;;; `fold-method' property finds with `fold-blocks': lists between brackets
;;; unless it says otherwise, the indentation for Python and YAML, the
;;; headings for Markdown. The folds are the buffer's, made with
;;; `make-fold', in the category `folding'. User manual: the `folding' page.
;;; Design: `doc/architettura-editor.typ, <mod-folding>`.

(require 'commands)

;; How each mode's blocks are found. A mode without the property has its
;; blocks between brackets.
(put 'python-mode 'fold-method 'indentation)
(put 'yaml-mode 'fold-method 'indentation)
(put 'matlab-mode 'fold-method 'indentation)
(put 'markdown-mode 'fold-method "#+ ")

(define-hook "folding-blocks-functions"
  "Asked in a buffer for its blocks, found in a way of its own, with the
function to give them to: one that takes them on returns non-nil and calls
the function, now or later, in the buffer, with a list of (START . END) as
`fold-blocks' gives them; nil leaves them to the next, and then to the
major mode's `fold-method'."
  :arguments '(callback)
  :scope 'buffer)

(defun folding--method ()
  "Return how the current buffer's blocks are found: its major mode's
`fold-method' property, or `brackets'."
  (or (get (major-mode) 'fold-method) 'brackets))

(defun folding--line-end ()
  "Return where point's line ends, before its newline: in a fold that
starts on the line, as in one the line is inside."
  (save-excursion (end-of-line) (point)))

(defun folding--with-blocks (callback)
  "Call CALLBACK with the blocks of the current buffer: from the first
function on folding-blocks-functions that takes them on, when it gives
them, or as the major mode's `fold-method' finds them, at once."
  (unless (run-hook-with-args-until-success "folding-blocks-functions" callback)
    (funcall callback (fold-blocks (folding--method)))))

(defun folding--innermost (blocks)
  "Return the innermost of BLOCKS that starts on point's line or holds it,
a cons (START . END), or nil when there is none."
  (let ((at (folding--line-end)) (best nil))
    (dolist (block blocks)
      (when (and (<= (car block) at) (<= at (cdr block))
                 (or (null best)
                     (< (- (cdr block) (car block)) (- (cdr best) (car best)))))
        (setq best block)))
    best))

(defun folding--closed-here ()
  "Return the closed folds that start on point's line: those around it, as
point is never in a fold that is closed."
  (let ((closed nil))
    (dolist (fold (folds-at (folding--line-end)))
      (when (fold-closed-p fold) (setq closed (cons fold closed))))
    closed))

(defcommand fold-close () nil
  "Fold the block point is in out of sight, its first line left showing
\"...\": the innermost fold around point that is open, or a fold made of
the innermost block when there is none. Point goes to the end of the first
line.

Example:
  (define-key nil \"C-c @ C-h\" 'fold-close)"
  (let ((open nil))
    ;; Outermost first, so that the last open one is the innermost.
    (dolist (fold (folds-at (folding--line-end)))
      (unless (fold-closed-p fold) (setq open fold)))
    (cond (open (close-fold open))
          ((folding--closed-here) (message "Already folded"))
          (t (folding--with-blocks
              (lambda (blocks)
                (let ((block (folding--innermost blocks)))
                  (if block
                      (make-fold (car block) (cdr block) 'folding)
                    (message "No block to fold here")))))))))

(defcommand fold-open () nil
  "Show the lines folded away under point's line, keeping the fold, to be
closed again. The folds inside it stay as they were.

Example:
  (define-key nil \"C-c @ C-s\" 'fold-open)"
  (let ((closed (folding--closed-here)))
    (if closed
        (mapc 'open-fold closed)
      (message "No fold here"))))

(defcommand fold-toggle () nil
  "Open the fold under point's line when it is closed, as `fold-open', and
fold the block point is in otherwise, as `fold-close'.

Example:
  (define-key nil \"C-c @ C-c\" 'fold-toggle)"
  (if (folding--closed-here) (fold-open) (fold-close)))

(defcommand fold-all () nil
  "Fold every block of the buffer that spans more than one line, inner
blocks inside outer ones, and close the folds there were already: what is
left showing is the first line of each outermost block.

Example:
  (define-key nil \"C-c @ C-M-h\" 'fold-all)"
  (folding--with-blocks
   (lambda (blocks)
     (remove-folds 'folding)
     (dolist (fold (folds-in (point-min) (point-max)))
       (close-fold fold))
     (dolist (block blocks)
       (make-fold (car block) (cdr block) 'folding)))))

(defcommand unfold-all () nil
  "Open every fold of the buffer, keeping them, to be closed again.

Example:
  (define-key nil \"C-c @ C-M-s\" 'unfold-all)"
  (mapc 'open-fold (folds-in (point-min) (point-max))))

(defcommand fold-region (start end) ("r")
  "Fold the lines of the region after its first out of sight, whatever the
mode's blocks are: the first stays showing \"...\". Interactively, the
region.

Example:
  (fold-region (point) (save-excursion (next-line 5) (point)))"
  (let ((from (save-excursion (goto-char (min start end)) (end-of-line) (point)))
        (to (save-excursion (goto-char (max start end)) (end-of-line) (point))))
    (unless (make-fold from to 'folding)
      (message "The region is one line: nothing to fold"))))

;; ---------------------------------------------------------------------------
;; Kept from one run to the next
;; ---------------------------------------------------------------------------
;;
;; The folds the commands made in a file are kept in the session under
;; folding-files, newest first: (FILE SIZE FOLD...), each FOLD (START END
;; CLOSED HEADER). A file opened again gets them back if it is as long as
;; it was and each fold's first line reads as it did: a file changed since
;; by another program gets back the folds still in their place, and none
;; when its length changed.

(defvar save-folds t
  "Whether the folds the folding commands made in each file are kept in the
session, and made again when the file is opened, in this run or a later
one. See the `folding' page.")

(defconst folding--files-limit 400
  "How many files the session keeps the folds of.")

(defun folding--header (start)
  "Return the text of the line START is on, from where it begins up to
START."
  (save-excursion
    (goto-char start)
    (buffer-substring (progn (beginning-of-line) (point)) start)))

(defun folding--without (file entries)
  "Return ENTRIES, those of the session's folding-files, but FILE's."
  (let ((kept nil))
    (when (listp entries)
      (dolist (entry entries)
        (unless (and (consp entry) (equal (car entry) file))
          (setq kept (cons entry kept)))))
    (reverse kept)))

(defun folding--first (count items)
  "Return the first COUNT of ITEMS."
  (let ((kept nil))
    (while (and items (> count 0))
      (setq kept (cons (car items) kept))
      (setq items (cdr items))
      (setq count (- count 1)))
    (reverse kept)))

(defun folding--entry ()
  "Return the folds the commands made in the current buffer, as the session
keeps them for its file: (FILE SIZE FOLD...); nil when it visits no file or
has none."
  (let ((file (buffer-file-name)))
    (when file
      (save-restriction
        (widen)
        (let ((folds (mapcar (lambda (fold)
                               (list (fold-start fold) (fold-end fold)
                                     (if (fold-closed-p fold) t nil)
                                     (folding--header (fold-start fold))))
                             (folds-in (point-min) (point-max) 'folding))))
          (when folds (cons file (cons (point-max) folds))))))))

(defun folding--keep ()
  "Keep the folds of the current buffer's file in the session, or forget
those kept for it when it has none now. On before-close-hook."
  (let ((file (buffer-file-name)))
    (when (and file save-folds)
      (let ((entry (folding--entry))
            (others (folding--without file (session-value 'folding-files))))
        (set-session-value 'folding-files
                           (folding--first folding--files-limit
                                           (if entry (cons entry others) others)))))))

(defun folding--keep-all ()
  "Keep the folds of every buffer visiting a file in the session. On
before-session-save-hook."
  (when save-folds
    (dolist (buffer (all-buffer-names))
      (with-current-buffer buffer 'folding--keep))))

(defun folding--restore ()
  "Make again the folds the session keeps for the current buffer's file,
those whose first line still reads as it did, when the file is as long as
it was. On find-file-hook."
  (let* ((file (buffer-file-name))
         (kept (session-value 'folding-files))
         (entry (and file save-folds (listp kept) (assoc file kept))))
    (save-restriction
      (widen)
      (when (and entry (equal (nth 1 entry) (point-max)))
        (dolist (fold (nthcdr 2 entry))
          (let ((start (nth 0 fold))
                (end (nth 1 fold)))
            (when (and (numberp start) (numberp end) (<= start end) (<= end (point-max))
                       (equal (folding--header start) (nth 3 fold)))
              (let ((made (make-fold start end 'folding)))
                (when (and made (not (nth 2 fold)))
                  (open-fold made))))))))))

(add-hook nil "before-close-hook" 'folding--keep)
(add-hook nil "before-session-save-hook" 'folding--keep-all)
(add-hook nil "find-file-hook" 'folding--restore)

(provide 'folding)
