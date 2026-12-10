;;; text-scale --- a buffer's text drawn larger or smaller, as Emacs' C-x C-+.
;;;
;;; The commands that change how many steps of `text-scale-mode-step' the
;;; current buffer's text is drawn larger, below zero smaller: C-x C-+ and
;;; C-x C-= larger, C-x C-- smaller, C-x C-0 back to the frame's size, and
;;; after any of them +, =, - and 0, with Ctrl or without, as many times as
;;; wanted. The scale is the buffer's, seen in every window that shows it, in
;;; a front end that draws text at any size: the GUI. Ctrl and the wheel need
;;; no module: they run `mouse-wheel-text-scale'.
;;; User manual: the `text-scale' page.
;;; Design: `doc/architettura-editor.typ, <mod-text-scale>`.

(require 'commands)
(require 'debug)

(defcommand text-scale-increase (&optional inc) ("p")
  "Make the text of the current buffer INC steps of `text-scale-mode-step'
larger, 1 by default, smaller when INC is negative, and with INC 0 back to
the frame's size; return the steps it is now. Seen in every window that shows
the buffer, in a front end that draws text at any size, the GUI; the status
line says it everywhere, as \" +2\" after the minor modes.

Example:
  (text-scale-increase 2)"
  (let ((inc (or inc 1)))
    (set-buffer-text-scale (if (= inc 0) 0 (+ (buffer-text-scale) inc)))))

(defcommand text-scale-decrease (&optional dec) ("p")
  "Make the text of the current buffer DEC steps of `text-scale-mode-step'
smaller, 1 by default, as `text-scale-increase' with -DEC does; return the
steps it is now.

Example:
  (text-scale-decrease)"
  (text-scale-increase (- (or dec 1))))

(defcommand text-scale-set (&optional level) ("p")
  "Draw the text of the current buffer LEVEL steps of `text-scale-mode-step'
larger, below zero smaller, 0 at the frame's size; return the steps it is
now.

Example:
  (text-scale-set 0)"
  (set-buffer-text-scale (or level 0)))

(defun text-scale--repeat-keys (step)
  "The keys that go on after `text-scale-adjust', STEP steps a press: + and =
larger, - smaller, 0 back to the frame's size, each with Ctrl or without, so
that the hand that pressed C-x C-+ can keep Ctrl down."
  (let ((keys nil))
    (dolist (ctrl '("" "C-"))
      (setq keys
            (append keys
                    (list (cons (concat ctrl "+") (list 'text-scale-adjust step))
                          (cons (concat ctrl "=") (list 'text-scale-adjust step))
                          (cons (concat ctrl "-") (list 'text-scale-adjust (- step)))
                          (cons (concat ctrl "0") '(text-scale-adjust 0))))))
    keys))

(defcommand text-scale-adjust (&optional inc) ("p")
  "Make the text of the current buffer INC steps of `text-scale-mode-step'
larger, 1 by default, smaller when INC is negative, back to the frame's size
when it is 0; then go on with + or = for larger, - for smaller and 0 for the
frame's size, with Ctrl or without, until another key, which does what it
does. A step at a press, or INC's if it is more. Return the steps it is now.
Emacs' C-x C-+, C-x C-- and C-x C-0.

Example:
  (text-scale-adjust -1)"
  (let* ((inc (or inc 1))
         (step (if (= inc 0) 1 (abs inc))))
    (text-scale-increase inc)
    (set-transient-keymap
     (text-scale--repeat-keys step)
     (if (frame-capability 'scaled-text)
         "Use +,-,0 for further adjustment"
       "Use +,-,0 for further adjustment (this front end draws text at one size)")
     'release)
    (buffer-text-scale)))

;; As in Emacs, all four on the one command: C-x C-- and C-x C-0 say which
;; way with its argument, since a command is not told the key that ran it.
(define-key nil "C-x C-+" 'text-scale-adjust)
(define-key nil "C-x C-=" 'text-scale-adjust)
(define-key nil "C-x C--" '(text-scale-adjust -1))
(define-key nil "C-x C-0" '(text-scale-adjust 0))

(log "text-scale loaded")
(provide 'text-scale)
