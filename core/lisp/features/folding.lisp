;;; folding --- blocks folded out of sight and back, as hideshow and outline
;;; fold them in Emacs.
;;;
;;; The commands fold the blocks the major mode's `fold-method' property
;;; finds with `fold-blocks': lists between brackets unless it says
;;; otherwise, the indentation for Python and YAML, the headings for
;;; Markdown. The folds are the buffer's, made with `make-fold', in the
;;; category `folding'. User manual: the `folding' page.
;;; Design: `doc/architettura-editor.typ, <mod-folding>`.

(require 'commands)

;; How each mode's blocks are found. A mode without the property has its
;; blocks between brackets.
(put 'python-mode 'fold-method 'indentation)
(put 'yaml-mode 'fold-method 'indentation)
(put 'matlab-mode 'fold-method 'indentation)
(put 'markdown-mode 'fold-method "#+ ")

(defun folding--method ()
  "Return how the current buffer's blocks are found: its major mode's
`fold-method' property, or `brackets'."
  (or (get (major-mode) 'fold-method) 'brackets))

(defun folding--line-end ()
  "Return where point's line ends, before its newline: in a fold that
starts on the line, as in one the line is inside."
  (save-excursion (end-of-line) (point)))

(defun folding--block ()
  "Return the innermost block that starts on point's line or holds it, as
a cons (START . END) of `fold-blocks', or nil when there is none."
  (let ((at (folding--line-end)) (best nil))
    (dolist (block (fold-blocks (folding--method)))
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
          (t (let ((block (folding--block)))
               (if block
                   (make-fold (car block) (cdr block) 'folding)
                 (message "No block to fold here")))))))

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
  (remove-folds 'folding)
  (dolist (fold (folds-in (point-min) (point-max)))
    (close-fold fold))
  (dolist (block (fold-blocks (folding--method)))
    (make-fold (car block) (cdr block) 'folding)))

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

(provide 'folding)
