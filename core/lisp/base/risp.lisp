;;; risp --- evaluate Lisp in the running editor, in any buffer.
;;;
;;; User manual: the `minibuffer' page.
;;; Design: `doc/architettura-editor.typ, <mod-risp>`.

(require 'commands)
(require 'debug)

;; M-:, an expression evaluated at a prompt: the `minibuffer' manual page.
(defun eval-expression-confirm (input)
  "Evaluate INPUT, a string, and show it in the echo area with its value, or
with the error when it fails."
  ;; At the top level, so that what INPUT defines outlives this function; and
  ;; with the failure caught, so that a bad expression is reported rather than
  ;; ending the confirm.
  (let ((outcome (eval-string-top-level input)))
    (if (car outcome)
        (message "%s => %s" input (nth 1 outcome))
        (message "%s !! %s" input (nth 1 outcome)))))

(defcommand eval-expression-prompt () nil
  "Ask for a Lisp expression, and evaluate it in the running editor. M-:."
  (minibuffer-read "Eval:" 'eval-expression-confirm nil nil))

(defcommand eval-expression () nil
  "Ask for a Lisp expression as M-: does and show its value in the echo area."
  (eval-expression-prompt))

(defcommand eval-last-sexp (&optional insert-value) ("P")
  "Evaluate the Lisp expression before point and show its value. C-x C-e.
With a prefix argument INSERT-VALUE, insert the value at point instead."
  (let ((source (preceding-sexp))
        (buffer (current-buffer)))
    (if (null source)
        (message "No expression before point")
        (let ((outcome (eval-string-top-level source)))
          (if (not (car outcome))
              (message "!! %s" (nth 1 outcome))
              (let* ((value (nth 1 outcome))
                     (text (or (readablep value) (format "%s" value))))
                (if (and insert-value (string= buffer (current-buffer)))
                    (insert text)
                    (message "%s" text))
                value))))))

(defcommand eval-region () nil
  "Evaluate the active region as Lisp and show the last value in the echo area.
Stop at the first error. Definitions made before it remain in effect."
  (if (not (use-region-p))
      (message "No active region")
      (let* ((source (buffer-substring (region-beginning) (region-end)))
             (outcome (eval-string-top-level source t)))
        (if (car outcome)
            (message "=> %s" (nth 1 outcome))
            (message "!! %s" (nth 1 outcome))))))

(provide 'risp)
