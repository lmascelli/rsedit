;;; debug --- messages, the log, and what happens when a command fails.
;;;
;;; `message', the *Messages* buffer, and `report-error', which the editor
;;; calls when a command fails. User manual: the `diagnostics' page.
;;; Design: `doc/architettura-editor.typ, <mod-debug>`.

(defun message (fmt-string &rest args)
  "Show FMT-STRING, formatted with ARGS as `format' does, in the echo area, and
add it to the log. Return the formatted string.

Example:
  (message \"Saved %s\" (current-buffer))"
  (let ((s (apply 'format fmt-string args)))
    (set-echo-message s)
    (log s)
    s))

(defun messages-buffer-refresh ()
  "Show the log, as it is now, in the *Messages* buffer."
  (buffer-create "*Messages*" :role 'view)
  (switch-to-buffer "*Messages*")
  (clear-buffer)
  (mapc (lambda (line) (insert line "\n")) (all-logs))
  ;; A snapshot of the log, not your text: nothing to save.
  (set-buffer-modified-p nil))

;; A `defun' and a `register-command' rather than `defcommand', so that this
;; file loads without commands.lisp before it.
(defun switch-to-messages ()
  "Show everything the editor has logged, in the *Messages* buffer. The buffer
is a snapshot: run this again to see what came after."
  (messages-buffer-refresh))
(register-command "switch-to-messages" nil)

(defvar debug-on-error nil
  "Whether a failed command also opens a *Backtrace* window with its call
stack, besides the message in the echo area.")

(make-mode 'backtrace-mode)
(setq *backtrace-window-open* nil)
;; The buffer to go back to when the window closes: `close-floating-window'
;; gives back the focus, not the current buffer.
(setq *backtrace-previous-buffer* nil)

(defun backtrace-dismiss ()
  "Close the *Backtrace* window and go back to the buffer that was current
before it opened."
  (close-floating-window)
  (setq *backtrace-window-open* nil)
  (if *backtrace-previous-buffer*
      (switch-to-buffer *backtrace-previous-buffer*)))

(define-key 'backtrace-mode "q" 'backtrace-dismiss)
(define-key 'backtrace-mode "<Escape>" 'backtrace-dismiss)

(defun backtrace-show (message frames)
  "Show MESSAGE and the call stack FRAMES, innermost call first, in a
*Backtrace* window, in place of the one already open."
  (if *backtrace-window-open*
      (close-floating-window)
      ;; Only for the first window: when one replaces another, the current
      ;; buffer is the *Backtrace* itself.
      (setq *backtrace-previous-buffer* (current-buffer)))
  (make-floating-window "*Backtrace*" 4 2
                         (max 20 (- frame-width 8))
                         (max 5 (- frame-height 6))
                         :title "Backtrace (q to dismiss)" :mode 'backtrace-mode
                         :role 'view)
  (setq *backtrace-window-open* t)
  (insert message "\n")
  (if frames
      (mapc (lambda (f) (insert "  at " f "\n")) frames)
      (insert "  (no frames: the call that failed was the last one in its function)"))
  ;; Written by the editor, not by you: nothing to save.
  (set-buffer-modified-p nil))

(defun report-error (message frames &optional detail)
  "Report a failed command: show MESSAGE, what went wrong, in the echo area
and, when `debug-on-error' is set, DETAIL, the error in full, and its call
stack FRAMES in a *Backtrace* window.

The editor calls this when a command fails, once it has logged DETAIL;
redefine it to report failures another way."
  (set-echo-message message)
  (if debug-on-error
      (backtrace-show (or detail message) frames)))

(log "End of the debug.lisp")
(provide 'debug)
