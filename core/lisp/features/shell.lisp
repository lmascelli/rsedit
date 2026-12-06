;;; shell --- running a command, and reading what it printed.
;;;
;;; M-! runs a command and shows what it prints in a strip along the bottom,
;;; and M-| runs one with the region as its input. User manual: the `shell'
;;; page.
;;; Design: `doc/architettura-editor.typ, <mod-shell>`.

(require 'commands)
(require 'debug)

(make-mode 'shell-output-mode)

;; A strip, not half the frame: the output is glanced at while working.
(defvar shell-output-window-height 12
  "How tall the window showing a command's output is, in rows.")

(defvar shell-command-run-function nil
  "A function that `shell-command', called without BUFFER as M-! calls it,
calls first with the command: when it answers the name of an output it has
run the command itself, and `shell-command' answers that name; nil, or an
answer of nil, runs it in *Shell Output* as usual. A module sets it, as one
that gives each tab an output of its own would. A call with BUFFER does not
ask it.

Example:
  (setq shell-command-run-function
        (lambda (command) (shell-command command \"*my-shell*\")))")

;; The window the newest command's output is shown in: a window id, which may
;; have been closed since, or given to something else.
(setq shell--window nil)

(defun shell--show (name)
  "Show the output buffer NAME in the strip along the bottom."
  ;; One strip for every command, while it still shows one's output; the focus
  ;; stays where M-! was pressed.
  (let ((from (selected-window)))
    (if (and shell--window
             (select-window shell--window)
             (eq (major-mode) 'shell-output-mode))
        (progn (switch-to-buffer name)
               (select-window from))
        (progn (select-window from)
               (setq shell--window
                     (display-buffer-at-bottom name shell-output-window-height))))))

(defcommand shell-command (command &optional buffer) ("sShell command: ")
  "Run COMMAND with the shell, and show what it prints in a strip along the
bottom as it comes; the cursor stays where it is. COMMAND goes to the shell as
written, pipes and redirection included. Its output goes to BUFFER, *Shell
Output* unless given, emptied once the command before has ended, and ends
with a line saying how the command ended. Without BUFFER,
`shell-command-run-function' is asked first. Return the name of the output,
or nil when the command could not start.

Example:
  (shell-command \"ls -l\" \"*listing*\")"
  (or (and (null buffer) shell-command-run-function
           (funcall shell-command-run-function command))
      (let ((name (shell-command-start command nil nil buffer)))
        (if name
            (progn (shell--show name)
                   name)
            ;; `shell-command-start' has said why in the echo area.
            nil))))

(defcommand shell-command-on-region (start end command &optional replace)
    ("r" "sShell command on region: " "P")
  "Run COMMAND with the shell, the text of the region from START to END on
its standard input, and show what it prints as `shell-command' does. With a
prefix argument, wait for it to end and put what it printed on its standard
output in place of the region; what it says on standard error is left out."
  (let ((input (buffer-substring start end)))
    (deactivate-mark)
    (if replace
        (let ((output (shell-command-to-string command input)))
          (when output
            (delete-region start end)
            (goto-char start)
            (insert output)
            (when (string= output "")
              (message "The command printed nothing: undo brings the region back"))))
        (let ((name (shell-command-start command nil nil nil input)))
          (if name
              (shell--show name)
              nil)))))

(defcommand shell-execute-region () nil
  "Ask, then run the text of the region as a shell command, as
`shell-command' does: for a command already written down."
  (if (use-region-p)
      (let ((command (buffer-substring (region-beginning) (region-end))))
        (y-or-n "Run the region as a shell command?"
                (lambda ()
                  (deactivate-mark)
                  (shell-command command))))
      (message "No region")))

(defcommand shell-command-kill () nil
  "Stop the command whose output is in this buffer, and everything it started:
asked to stop, and made to two seconds later if it has not. The buffer stays,
and ends with --- killed ---."
  (if (stop-worker (current-buffer))
      (message "Stopping %s" (current-buffer))
      (message "Nothing is running in this buffer")))

(define-key nil "M-!" 'shell-command)
(define-key nil "M-|" 'shell-command-on-region)
(define-key nil "C-c !" 'shell-command-on-region)

(define-key 'shell-output-mode "n" 'next-line)
(define-key 'shell-output-mode "p" 'previous-line)
(define-key 'shell-output-mode "g" 'beginning-of-buffer)
(define-key 'shell-output-mode "G" 'end-of-buffer)
(define-key 'shell-output-mode "q" 'delete-window)
(define-key 'shell-output-mode "C-c C-k" 'shell-command-kill)

;; The Shell menu, on the bar of an output: the `menus' page.
(menu-bar-add '("Shell" "Stop") 'shell-command-kill nil :mode 'shell-output-mode)
(menu-bar-add '("Shell" "New Command...") 'shell-command nil :mode 'shell-output-mode)
(menu-bar-add '("Shell" "--close") nil nil :mode 'shell-output-mode)
(menu-bar-add '("Shell" "Close") 'delete-window nil :mode 'shell-output-mode)

;; The exit line, coloured by its number: a failure seen at a glance.
(add-syntax-rule 'shell-output-mode "^--- exited 0 ---$" 'comment)
(add-syntax-rule 'shell-output-mode "^--- exited [1-9][0-9]* ---$" 'error)
(add-syntax-rule 'shell-output-mode "^--- (killed|could not be waited for).*$" 'error)
;; The command being echoed back at the top.
(add-syntax-rule 'shell-output-mode "^\\$ .*$" 'keyword)

(define-face 'error "bright-red" nil '("bold"))

(log "shell loaded")
(provide 'shell)
