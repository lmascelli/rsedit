;;; term --- a shell in a terminal of its own, and the keys of term-mode.
;;;
;;; M-x term runs the default shell, or with C-u the one chosen, in a terminal
;;; (`term-start'): every key goes to it but C-c, the prefix of the commands
;;; here, C-x and M-x; C-q sends the next key whatever it is. The title the
;;; program sets names the buffer, the directory it says it is in becomes the
;;; buffer's, and a shell function may call the Lisp functions allowed it.
;;; C-V, C-S-v, pastes the latest kill into the program.
;;; In the copy C-c C-p and C-c C-n go from prompt to prompt, and Return opens
;;; the link point is on.
;;; User manual: the `term' page.
;;; Design: `doc/architettura-editor.typ, <mod-term>`.

(require 'commands)
(require 'debug)

(make-mode 'term-copy-mode)

;; ---------------------------------------------------------------------------
;; Settings
;; ---------------------------------------------------------------------------

(defvar term-shells
  '((windows-nt
     (pwsh :program "pwsh")
     (powershell :program "powershell.exe")
     (cmd :program "cmd.exe")
     (wsl :program "wsl.exe")
     (git-bash :program "C:/Program Files/Git/bin/bash.exe" :args ("--login" "-i")))
    (darwin
     (zsh :program "zsh" :args ("-l"))
     (bash :program "bash" :args ("-l"))
     (fish :program "fish" :args ("-l"))
     (sh :program "sh" :args ("-l")))
    (t
     (bash :program "bash")
     (zsh :program "zsh")
     (fish :program "fish")
     (sh :program "sh")))
  "The shells `term' runs, by system: for each, as `host-system-type' names
it, or t for any other, a list of the shells, each its name and a property
list, :program and :args, how it is started. On Windows the first installed
is the default; elsewhere $SHELL is, with the :args of the shell of the same
name, so that macOS starts it as a login shell.")

(defvar term-keymap-exceptions '("C-c" "C-x" "M-x")
  "The keys that in term-mode go to the editor rather than to the program:
C-c is the prefix of the terminal's commands, C-x and M-x the editor's. C-q
before one sends it to the program all the same. A change is seen at the
next M-x term.")

(defvar term-eval-functions '(find-file message)
  "The functions a shell function in a terminal may call, with OSC 51 as in
vterm: any other is refused, and so is every call from a terminal on another
machine.")

(defvar term-clipboard 'write
  "What a program in a terminal may do with the clipboard, with OSC 52: write,
the default, to put text in it but not read it; ask, to be asked each time it
puts text in it or reads it, which gives it the latest kill; nil, nothing.")

;; ---------------------------------------------------------------------------
;; Shells
;; ---------------------------------------------------------------------------

(defun term--shells ()
  "The entries of `term-shells' for the machine of the working directory."
  (cdr (or (assq (host-system-type) term-shells) (assq t term-shells))))

(defun term--installed-p (program programs)
  "Non-nil when PROGRAM is installed: a file, when it is a path, or else a
name in PROGRAMS, as they are or with .exe."
  (if (string-match "[/\\\\]" program)
      (file-exists-p program)
      (or (member program programs) (member (concat program ".exe") programs))))

(defun term-installed-shells (shells)
  "(term-installed-shells SHELLS): Return the entries of SHELLS, each a name
and a property list with :program, as in `term-shells' and `eshell-shells',
whose program is installed on the machine of the working directory: on its
PATH, or there when it is a path. All of SHELLS when the machine does not say
which programs it has. M-x term and M-x eshell offer these with C-u.

Example:
  (mapcar 'car (term-installed-shells eshell-shells))"
  (let ((programs (host-executables)))
    (if (null programs)
        shells
        (seq-filter (lambda (shell)
                      (term--installed-p (plist-get (cdr shell) :program) programs))
                    shells))))

(defun term--default-shell ()
  "The shell M-x term runs without C-u, as `term-shells' says."
  (let ((shells (term--shells))
        (login (and (not (eq (host-system-type) 'windows-nt)) (host-getenv "SHELL"))))
    (if (and login (> (length login) 0))
        (let ((name (intern (file-name-nondirectory login))))
          (list name :program login
                :args (plist-get (cdr (assq name shells)) :args)))
        (or (car (term-installed-shells shells)) (car shells)))))

(defun term--shell-candidates (input)
  "The names of the installed shells of `term-shells' that INPUT matches."
  (fuzzy-filter input (mapcar (lambda (shell) (symbol-name (car shell)))
                              (term-installed-shells (term--shells)))))

;; ---------------------------------------------------------------------------
;; Terminals
;; ---------------------------------------------------------------------------

(defun term--free-name ()
  "A name no terminal and no buffer has: *term*, *term<2>* and on."
  (let ((name "*term*")
        (count 1))
    (while (or (member name (term-list)) (member name (all-buffer-names)))
      (setq count (+ count 1))
      (setq name (concat "*term<" (number-to-string count) ">*")))
    name))

(defun term--buffer (name)
  "The buffer of the terminal NAME that `term' opened, whatever its name now,
or nil."
  (let ((found nil))
    (dolist (buffer (all-buffer-names))
      (when (and (null found) (equal (buffer-get 'term--name buffer) name))
        (setq found buffer)))
    found))

(defun term--name ()
  "The name of the current buffer's terminal: the buffer's own name for one
`term' did not open."
  (or (buffer-get 'term--name) (current-buffer)))

(defun term--open (shell)
  "Start SHELL, an entry of `term-shells', in a new terminal, and show it."
  (term--pass-exceptions)
  (let ((name (term--free-name))
        (remote (file-remote-p (working-directory))))
    (when (term-start name (plist-get (cdr shell) :program)
                      (plist-get (cdr shell) :args) 'term--event)
      (with-current-buffer
       name
       (lambda ()
         (buffer-put 'term--name name)
         (buffer-put 'term--remote remote)))
      (switch-to-buffer name)
      name)))

(defcommand term (&optional arg) ("P")
  "(term &optional ARG): Start the default shell in a terminal, in the
buffer *term*, or *term<2>* and on, and show it; with a prefix argument, ask
which of the installed shells of `term-shells' to start. Return the
terminal's name, or nil when the shell cannot start."
  (if arg
      (minibuffer-read "Shell:"
                       (lambda (name)
                         (let ((shell (assq (intern name) (term--shells))))
                           (if shell
                               (term--open shell)
                               (message "No shell is called %s in term-shells" name))))
                       'term--shell-candidates)
      (term--open (term--default-shell))))

;; ---------------------------------------------------------------------------
;; Events
;; ---------------------------------------------------------------------------

(defun term--retitle (buffer name title)
  "Name BUFFER, of the terminal NAME, after TITLE, or NAME when it is empty."
  (let ((wanted (if (equal (string-trim title) "") name (string-trim title))))
    (unless (or (equal buffer wanted) (string-prefix-p (concat wanted "<") buffer))
      (with-current-buffer buffer (lambda () (rename-buffer wanted t))))))

(defun term--directory (buffer path)
  "Give BUFFER the directory PATH the program says it is in, on the machine
the terminal runs on."
  (with-current-buffer
   buffer
   (lambda ()
     (condition-case nil
         (set-buffer-directory (concat (or (buffer-get 'term--remote) "") path))
       (error nil)))))

(defun term--clipboard (name targets text)
  "Put TEXT, from the terminal NAME, in the clipboard as `term-clipboard'
allows; with TEXT nil, the question of what the selections TARGETS hold, tell
it the latest kill when `term-clipboard' is ask and the answer yes."
  (cond ((null term-clipboard) nil)
        ((null text)
         (when (eq term-clipboard 'ask)
           (y-or-n (format "%s asks what the clipboard holds. Tell it?" name)
                   (lambda () (term-answer-clipboard targets (or (current-kill) "") name)))))
        ((eq term-clipboard 'write) (kill-new text))
        ((eq term-clipboard 'ask)
         (y-or-n (format "%s wants to put %d characters in the clipboard. Allow?"
                         name (length text))
                 (lambda () (kill-new text))))))

(defun term--eval (name buffer call)
  "Make CALL, a function and its arguments as OSC 51 writes them, the
function's name quoted or not as vterm's shell functions write it, for the
terminal NAME in BUFFER, if `term-eval-functions' allows it and the terminal
runs on this machine; say why when not. The arguments are not evaluated."
  (let ((form (condition-case nil (read (concat "(" call ")")) (error nil))))
    (let ((function (and (consp form)
                         (if (stringp (car form)) (intern (car form)) (car form)))))
      (cond ((and buffer (buffer-get 'term--remote buffer))
             (message "%s: a terminal on another machine may not call %s" name call))
            ((not (and function (memq function term-eval-functions)))
             (message "%s: %s is not in term-eval-functions" name call))
            (t (apply function (cdr form)))))))

(defun term--event (name kind value)
  "What the terminal NAME tells the editor: VALUE, of KIND."
  (let ((buffer (term--buffer name)))
    (cond ((eq kind 'title) (when buffer (term--retitle buffer name value)))
          ((eq kind 'directory) (when buffer (term--directory buffer value)))
          ((eq kind 'bell) (message "Bell in %s" (or buffer name)))
          ((eq kind 'clipboard) (term--clipboard name (nth 0 value) (nth 1 value)))
          ((eq kind 'eval) (term--eval name buffer value))
          ((eq kind 'exit)
           (message "%s %s" (or buffer name)
                    (cond ((consp value) (format "exited %s" (nth 1 value)))
                          ((eq value 'lost) "lost its connection")
                          (t "was killed")))))))

;; ---------------------------------------------------------------------------
;; Keys
;; ---------------------------------------------------------------------------

;; A key term-mode neither binds nor begins a binding with goes to the
;; program. An exception is made the start of a binding of a key no keyboard
;; sends: the sequences it begins are then looked up in the keymaps below,
;; the global one's as they are now.
(defconst term--unsent-key "<f35>"
  "The key after each exception, in the binding that makes it a prefix.")

(defvar term--passed nil
  "The keys `term--pass-exceptions' made reach the editor last.")

(defun term--pass-exceptions ()
  "Make the keys of `term-keymap-exceptions' reach the editor in term-mode,
and send to the program again those that were taken out of it."
  (dolist (key term--passed)
    (unless (member key term-keymap-exceptions)
      (define-key 'term-mode (concat key " " term--unsent-key) nil)))
  (dolist (key term-keymap-exceptions)
    (define-key 'term-mode (concat key " " term--unsent-key) 'ignore))
  (setq term--passed term-keymap-exceptions))

(defcommand term-interrupt () nil
  "(term-interrupt): Send C-c, ^C, to the program of the current buffer's
terminal: C-c C-c in term-mode."
  (term-send-key "C-c"))

(defcommand term-send-next-key () nil
  "(term-send-next-key): Send the next key to the program of the current
buffer's terminal as it is, even one of `term-keymap-exceptions': C-q in
term-mode."
  (let ((name (term--name)))
    ;; Under a keymap that refuses what it does not bind, no key begins a
    ;; sequence: C-x comes alone.
    (set-transient-keymap '(("C-g" . clear-transient-keymap)) "C-q-")
    (read-key-sequence
     (lambda (keys target source)
       (clear-transient-keymap)
       (term-send-key keys name)))))

(defcommand term-paste () nil
  "(term-paste): Give the program of the current buffer's terminal the latest
kill, as a paste: C-V, which is C-S-v, in term-mode. What another program put
in the system clipboard comes with the paste of the window, or of the terminal
the editor runs in, on the same key, and goes to the program too."
  (let ((text (current-kill)))
    (cond ((null text) (message "Kill ring is empty"))
          ((not (term-send-string text (term--name)))
           (message "No program is reading here")))))

(defcommand term-enter-copy-mode () nil
  "(term-enter-copy-mode): Show the scrollback and the screen of the current
buffer's terminal, as they are now, in its copy, to search, select and copy:
C-c C-t in term-mode, and q there to go back."
  (let ((name (term--name)))
    (let ((copy (term-copy)))
      (if (null copy)
          (message "This is not a terminal's buffer")
          (progn
            (with-current-buffer
             copy
             (lambda ()
               (set-major-mode 'term-copy-mode)
               (buffer-put 'term--terminal name)))
            (switch-to-buffer copy))))))

(defun term--prompt (forward)
  "The start of the next prompt of the copy after point, FORWARD, or else of
the one before it, or nil."
  (let ((here (point))
        (found nil))
    (dolist (start (buffer-get 'term-copy-prompts))
      (when (if forward
                (and (> start here) (or (null found) (< start found)))
                (and (< start here) (or (null found) (> start found))))
        (setq found start)))
    found))

(defcommand term-previous-prompt () nil
  "(term-previous-prompt): Go to the start of the prompt before point, in a
terminal's copy, as the shell marked it with OSC 133: C-c C-p in
term-copy-mode."
  (let ((start (term--prompt nil)))
    (if start (goto-char start) (message "No prompt before this"))))

(defcommand term-next-prompt () nil
  "(term-next-prompt): Go to the start of the prompt after point, in a
terminal's copy, as the shell marked it with OSC 133: C-c C-n in
term-copy-mode."
  (let ((start (term--prompt t)))
    (if start (goto-char start) (message "No prompt after this"))))

(defun term--link-at (position)
  "The URI of the link of the copy at POSITION, or nil."
  (let ((found nil))
    (dolist (link (buffer-get 'term-copy-links))
      (when (and (null found) (>= position (nth 0 link)) (< position (nth 1 link)))
        (setq found (nth 2 link))))
    found))

(defun term--opener ()
  "The program that opens a link in the system's way."
  (let ((system (host-system-type)))
    (cond ((eq system 'windows-nt) "explorer.exe")
          ((eq system 'darwin) "open")
          (t "xdg-open"))))

(defun term--file (uri)
  "The file a file://HOST/PATH URI names, whatever HOST: file:///C:/x, as
Windows writes it, is C:/x."
  (let ((rest (substring uri 7)))
    (let ((path (if (string-match "/" rest) (substring rest (match-beginning 0)) rest)))
      (if (string-match-p "^/[A-Za-z]:" path) (substring path 1) path))))

(defcommand term-open-link () nil
  "(term-open-link): Open the link of OSC 8 point is on, in a terminal's copy:
a file:// one with `find-file', any other as the system opens it. Return in
term-copy-mode."
  (let ((uri (term--link-at (point))))
    (cond ((null uri) (message "No link here"))
          ((string-prefix-p "file://" uri) (find-file (term--file uri)))
          ((null (condition-case nil
                     (process-start (format "term-open-link %s" uri) (term--opener)
                                    (list uri) 'ignore nil :query nil)
                   (error nil)))
           (message "%s could not be opened" uri)))))

(defcommand term-copy-quit () nil
  "(term-copy-quit): Go back from a terminal's copy to the terminal: q in
term-copy-mode."
  (let ((name (buffer-get 'term--terminal)))
    (let ((buffer (and name (or (term--buffer name) name))))
      (if (and buffer (member buffer (all-buffer-names)))
          (switch-to-buffer buffer)
          (message "The terminal of this copy is gone")))))

(define-key 'term-mode "C-c C-c" 'term-interrupt)
(define-key 'term-mode "C-c C-t" 'term-enter-copy-mode)
(define-key 'term-mode "C-q" 'term-send-next-key)
;; C-S-v, as terminals have it: C-v is a key of the shell and of vim.
(define-key 'term-mode "C-V" 'term-paste)
(define-key 'term-copy-mode "q" 'term-copy-quit)
(define-key 'term-copy-mode "C-c C-p" 'term-previous-prompt)
(define-key 'term-copy-mode "C-c C-n" 'term-next-prompt)
(define-key 'term-copy-mode "<ret>" 'term-open-link)
(term--pass-exceptions)

(provide 'term)
