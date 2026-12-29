;;; common-keymaps --- the default bindings, on Emacs' keys.
;;;
;;; The global keymap, a section for each keymap a key goes through: the keys
;;; typed alone, then those after a prefix, C-x and the prefixes under it,
;;; C-x r, C-x n and C-x C-k, and M-g; then the keys that repeat a command
;;; just run. Within a section the keys come in groups, each with the manual
;;; page that tells them. A mode's own keys, and a module's, are in its
;;; module: C-x b in buffer-list, M-s o in occur, Return in indent.
;;; User manual: the `keymaps' page.
;;; Design: `doc/architettura-editor.typ, <mod-common-keymaps>`.
;;;
;;; Sections:
;;;   The commands of this file
;;;   Keys typed alone
;;;   C-x: files, buffers, windows and the rest
;;;   C-x r: rectangles
;;;   C-x n: narrowing
;;;   C-x C-k: keyboard macros
;;;   M-g: going to a place
;;;   Repeat keys
;;;   Without a key here

(require 'debug)
(require 'indent)

;; ---------------------------------------------------------------------------
;; The commands of this file
;; ---------------------------------------------------------------------------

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

(defun eval-expression-prompt ()
  "Ask for a Lisp expression, and evaluate it in the running editor. M-:."
  (minibuffer-read "Eval:" 'eval-expression-confirm nil nil))
(register-command "eval-expression-prompt" nil)

;; Background workers, by name with M-x: the `background' manual page.
(defun list-workers ()
  "Say in the echo area which workers and jobs started from Lisp are running."
  (let ((names (running-workers)))
    (if (null names)
        (message "No workers running")
        (message "Workers: %s" names))))
(register-command "list-workers" nil)

;; C-q, the next key as the character it is: the `editing' manual page.
(defconst quoted-insert--codes
  '(("<space>" . 32) ("<tab>" . 9) ("<ret>" . 13) ("<esc>" . 27)
    ("<backspace>" . 127) ("C-<space>" . 0) ("C-?" . 127))
  "The code of the character that each key with a name of its own stands for.")

(defun quoted-insert--character (key)
  "The character KEY, written as a binding is, stands for, as a string: a
letter with Control is its control character. nil when it stands for none."
  (let ((code (cdr (assoc key quoted-insert--codes))))
    (cond
     (code (char-to-string code))
     ((= (length key) 1) key)
     ;; C-@ to C-_, the letters in either case.
     ((string-match-p "^C-[@-_a-z]$" key)
      (char-to-string (logand (string-to-char (substring key 2 3)) 31)))
     (t nil))))

(defun read-quoted-char (action)
  "Read a key, whatever it is bound to, and call ACTION with the character it
stands for, as a string: a tab for Tab, ^M for Return, ^A for C-a. A key that
is no character is refused with a message, and ACTION is not called."
  ;; Under a keymap that refuses what it does not bind, no key begins a
  ;; sequence: C-x comes alone.
  (set-transient-keymap '(("C-g" . clear-transient-keymap)) "C-q-")
  (read-key-sequence
   (lambda (key target source)
     (clear-transient-keymap)
     (let ((character (quoted-insert--character key)))
       (if character
           (funcall action character)
         (message "%s is not a character" key))))))

(defun quoted-insert (&optional n)
  "Read a key, and insert the character it stands for N times, 1 by default,
whatever the key is bound to and without the hooks of a typed character: a tab
for Tab, a bracket without its partner. Return is a carriage return, ^M, and
C-j a newline, as in Emacs."
  (let ((times (or n 1)))
    (read-quoted-char
     (lambda (character)
       (when (> times 0) (insert (make-string times character)))))))
(register-command "quoted-insert" '("p"))

;; ---------------------------------------------------------------------------
;; Keys typed alone
;; ---------------------------------------------------------------------------

;; Moving: the `moving' manual page. The keys for lines run the `move-'
;; commands, by visual rows where the buffer wraps (the `wrapping' page) and
;; by lines elsewhere; the Lisp commands `next-line', `beginning-of-line' and
;; the others always move by lines. The arrows, bound in the core, run the
;; same two vertical ones.
(define-key nil "C-a" 'move-beginning-of-line)
(define-key nil "C-e" 'move-end-of-line)
(define-key nil "C-f" 'forward-char)
(define-key nil "C-b" 'backward-char)
(define-key nil "C-n" 'move-next-line)
(define-key nil "C-p" 'move-previous-line)
(define-key nil "M-f" 'forward-word)
(define-key nil "M-b" 'backward-word)
(define-key nil "M-}" 'forward-paragraph)
(define-key nil "M-{" 'backward-paragraph)
(define-key nil "M-<" 'beginning-of-buffer)
(define-key nil "M->" 'end-of-buffer)
;; The same, on the keys made for them.
(define-key nil "<home>" 'move-beginning-of-line)
(define-key nil "<end>" 'move-end-of-line)
(define-key nil "C-<home>" 'beginning-of-buffer)
(define-key nil "C-<end>" 'end-of-buffer)

;; Motion over balanced expressions: the `moving' manual page. `up-list' is
;; left unbound, as in Emacs.
(define-key nil "C-M-f" 'forward-sexp)
(define-key nil "C-M-b" 'backward-sexp)
(define-key nil "C-M-k" 'kill-sexp)
(define-key nil "C-M-<backspace>" 'backward-kill-sexp)
(define-key nil "C-M-u" 'backward-up-list)
(define-key nil "C-M-d" 'down-list)

;; Scrolling, and C-l: the `windows' manual page. The other window on
;; Meta and the page keys too, as in Emacs: a terminal sends C-M-S-v as
;; C-M-v.
(define-key nil "C-v" 'scroll-up-command)
(define-key nil "M-v" 'scroll-down-command)
(define-key nil "<next>" 'scroll-up-command)
(define-key nil "<prior>" 'scroll-down-command)
(define-key nil "C-M-v" 'scroll-other-window)
(define-key nil "C-M-S-v" 'scroll-other-window-down)
(define-key nil "M-<next>" 'scroll-other-window)
(define-key nil "M-<prior>" 'scroll-other-window-down)
(define-key nil "C-l" 'recenter)

;; Deleting and killing: the `editing' and `killing' manual pages.
;; parens.lisp takes Backspace, C-d and Delete over when it is loaded.
(define-key nil "<backspace>" 'delete-backward-char)
(define-key nil "C-d" 'delete-char)
(define-key nil "<delete>" 'delete-char)
(define-key nil "C-k" 'kill-line)
(define-key nil "M-d" 'kill-word)
(define-key nil "M-<backspace>" 'backward-kill-word)

;; The next key as the character it is: the `editing' manual page. In a search
;; too, where a key not bound would end it; at a password prompt every
;; character goes in as it is already.
(define-key nil "C-q" 'quoted-insert)
(define-key 'isearch-mode "C-q" 'quoted-insert)
(define-key 'read-passwd-mode "C-q" 'ignore)

;; As in Emacs: the line splits at point, and point stays. `open-line-above'
;; and `open-line-below' are there by name: the `lines' manual page.
(define-key nil "C-o" 'open-line)

;; Undo and redo: the `editing' manual page. C-z and C-M-z arrive from a
;; terminal as from the window; Emacs' own, C-/, C-_ and C-?, from the window
;; alone.
(define-key nil "C-z" 'undo)
(define-key nil "C-M-z" 'redo)
(define-key nil "C-/" 'undo)
(define-key nil "C-_" 'undo)
(define-key nil "C-?" 'redo)

;; The mark, the region and the kill ring: the `killing' manual page. The
;; region is drawn in the face region, reverse video unless a theme says
;; otherwise: the `themes' manual page says how to change a face.
(define-key nil "C-<space>" 'set-mark)
(define-key nil "C-w" 'kill-region)
(define-key nil "M-w" 'kill-ring-save)
(define-key nil "C-y" 'yank)
(define-key nil "M-y" 'yank-pop)

;; Selecting with Shift held, as Emacs does with shift-select-mode on: the
;; `killing' manual page. Each key runs the motion of the same key without
;; Shift, and the region it begins ends at the first move without Shift.
(define-key nil "S-<left>" '(shift-select 'backward-char))
(define-key nil "S-<right>" '(shift-select 'forward-char))
(define-key nil "S-<up>" '(shift-select 'move-previous-line))
(define-key nil "S-<down>" '(shift-select 'move-next-line))
(define-key nil "S-<home>" '(shift-select 'move-beginning-of-line))
(define-key nil "S-<end>" '(shift-select 'move-end-of-line))
(define-key nil "C-S-<left>" '(shift-select 'backward-word))
(define-key nil "C-S-<right>" '(shift-select 'forward-word))
(define-key nil "C-S-<up>" '(shift-select 'backward-paragraph))
(define-key nil "C-S-<down>" '(shift-select 'forward-paragraph))

;; The small verbs: the `editing' and `lines' manual pages. `duplicate-line'
;; is left unbound, wanted too seldom to spend a key on.
(define-key nil "M-u" 'upcase-word)
(define-key nil "M-l" 'downcase-word)
(define-key nil "M-c" 'capitalize-word)
(define-key nil "M-\\" 'delete-horizontal-space)
(define-key nil "M-<space>" 'just-one-space)
(define-key nil "M-m" 'back-to-indentation)
(define-key nil "M-^" 'join-line)
(define-key nil "C-t" 'transpose-chars)
(define-key nil "M-t" 'transpose-words)
(define-key nil "M-z" 'zap-to-char)

;; Moving lines, or the region's, past the ones next to them: the `lines'
;; manual page. `sort-lines' and `align-regexp' are left unbound, as in
;; Emacs: they work on a region, and are asked for by name.
(define-key nil "M-<up>" 'move-line-up)
(define-key nil "M-<down>" 'move-line-down)

;; Comments: the `editing' manual page. `comment-indent' is left unbound:
;; the key most fingers reach for is the toggle.
(define-key nil "M-;" 'comment-dwim)

;; Searching and replacing, and `case-fold-search': the `searching' manual
;; page.
(define-key nil "C-s" 'isearch-forward)
(define-key nil "C-r" 'isearch-backward)
(define-key nil "C-M-s" 'isearch-forward-regexp)
(define-key nil "C-M-r" 'isearch-backward-regexp)
(define-key nil "M-%" 'query-replace)
(define-key nil "C-M-%" 'query-replace-regexp)

;; Completion at point: the `completion' manual page. C-M-i is the same
;; keystroke as M-<tab> on most terminals, so both are bound.
(define-key nil "C-M-i" 'completion-at-point)
(define-key nil "M-tab" 'completion-at-point)

;; Tab and Shift-Tab: the `indentation' manual page. Return is bound in
;; indent.lisp, beside the command it runs.
(define-key nil "tab" 'indent-for-tab-command)
(define-key nil "S-<tab>" 'indent-rigidly-left)

;; C-g: the `editing' manual page.
(define-key nil "C-g" 'keyboard-quit)

;; M-:, with its command above: the `minibuffer' manual page.
(define-key nil "M-:" 'eval-expression-prompt)

;; The window the editor is drawn in: the `gui' manual page.
(define-key nil "M-<f10>" 'toggle-frame-maximized)
(define-key nil "<f11>" 'toggle-frame-fullscreen)

;; ---------------------------------------------------------------------------
;; C-x: files, buffers, windows and the rest
;; ---------------------------------------------------------------------------

;; Files and buffers: the `files' and `buffers' manual pages.
(define-key nil "C-x C-f" 'find-file)
(define-key nil "C-x C-s" 'save-buffer)
(define-key nil "C-x C-w" 'write-file)
(define-key nil "C-x C-c" 'quit)
(define-key nil "C-x k" 'kill-buffer)
(define-key nil "C-x C-q" 'read-only-mode)

;; Windows: the `windows' manual page.
(define-key nil "C-x 2" 'split-window-below)
(define-key nil "C-x 3" 'split-window-right)
(define-key nil "C-x 0" 'delete-window)
(define-key nil "C-x 1" 'delete-other-windows)
;; Keep Shift-arrows for selection and C-x arrows for buffer history.
(define-key nil "C-x w <left>" 'windmove-left)
(define-key nil "C-x w <right>" 'windmove-right)
(define-key nil "C-x w <up>" 'windmove-up)
(define-key nil "C-x w <down>" 'windmove-down)
(define-key nil "C-x o" 'other-window)
(define-key nil "C-x ^" 'enlarge-window)
(define-key nil "C-x }" 'enlarge-window-horizontally)
(define-key nil "C-x {" 'shrink-window-horizontally)
(define-key nil "C-x +" 'balance-windows)

;; The mark: the `keymaps' manual page.
(define-key nil "C-x C-x" 'exchange-point-and-mark)
(define-key nil "C-x h" 'mark-whole-buffer)

;; Undo, and repeating any command: the `editing' and `keymaps' manual
;; pages.
(define-key nil "C-x u" 'undo)
(define-key nil "C-x U" 'redo)
(define-key nil "C-x z" 'repeat)

;; The small verbs and comments on C-x: the `lines' and `editing' manual
;; pages.
(define-key nil "C-x C-o" 'delete-blank-lines)
(define-key nil "C-x C-t" 'transpose-lines)
(define-key nil "C-x C-;" 'comment-line)
;; What a terminal sends for it.
(define-key nil "C-x ;" 'comment-line)

;; Recording and playing a keyboard macro: the `macros' manual page.
(define-key nil "C-x (" 'kmacro-start-macro)
(define-key nil "C-x )" 'kmacro-end-macro)
(define-key nil "C-x e" 'kmacro-end-and-call-macro)

;; The rectangle the region makes: the `rectangles' manual page.
(define-key nil "C-x <space>" 'rectangle-mark-mode)

;; Pages, the text between two lines that start with a Control-L: the
;; `narrowing' manual page, where C-x n p is.
(define-key nil "C-x ]" 'forward-page)
(define-key nil "C-x [" 'backward-page)
(define-key nil "C-x C-p" 'mark-page)
(define-key nil "C-x l" 'count-lines-page)

;; ---------------------------------------------------------------------------
;; C-x r: rectangles
;; ---------------------------------------------------------------------------

;; The `rectangles' manual page. `C-x r' is where Emacs keeps them, and its
;; registers too. The registers module binds the other letters.
(define-key nil "C-x r k" 'kill-rectangle)
(define-key nil "C-x r d" 'delete-rectangle)
(define-key nil "C-x r M-w" 'copy-rectangle-as-kill)
(define-key nil "C-x r y" 'yank-rectangle)
(define-key nil "C-x r o" 'open-rectangle)
(define-key nil "C-x r c" 'clear-rectangle)
(define-key nil "C-x r t" 'string-rectangle)

;; ---------------------------------------------------------------------------
;; C-x n: narrowing
;; ---------------------------------------------------------------------------

;; The `narrowing' manual page. `C-x n' is where Emacs keeps it.
(define-key nil "C-x n n" 'narrow-to-region)
(define-key nil "C-x n d" 'narrow-to-defun)
(define-key nil "C-x n p" 'narrow-to-page)
(define-key nil "C-x n w" 'widen)

;; ---------------------------------------------------------------------------
;; C-x C-k: keyboard macros
;; ---------------------------------------------------------------------------

;; The macro's counter: the `macros' manual page.
(define-key nil "C-x C-k C-i" 'kmacro-insert-counter)
;; What a terminal sends for it.
(define-key nil "C-x C-k <tab>" 'kmacro-insert-counter)
(define-key nil "C-x C-k C-c" 'kmacro-set-counter)

;; ---------------------------------------------------------------------------
;; M-s: searching
;; ---------------------------------------------------------------------------

;; Replacing a regular expression: the `searching' manual page. A terminal
;; sends C-M-% as M-%.
(define-key nil "M-s %" 'query-replace-regexp)

;; ---------------------------------------------------------------------------
;; M-g: going to a place
;; ---------------------------------------------------------------------------

;; Going to a line: the `moving' manual page. M-g is a prefix in Emacs, and
;; both of the keys after it reach the same command, so both are bound.
(define-key nil "M-g g" 'goto-line)
(define-key nil "M-g M-g" 'goto-line)

;; Walking a list of places, the errors of a compilation or the lines `occur'
;; found: the `searching' manual page.
(define-key nil "M-g n" 'next-error)
(define-key nil "M-g p" 'previous-error)

;; ---------------------------------------------------------------------------
;; Repeat keys
;; ---------------------------------------------------------------------------

;; A key that runs a command again when it comes right after it, typed
;; alone: the `keymaps' manual page. After C-x o, a bare o goes on to the
;; next window; after C-x z, z repeats again; undo and redo, often wanted
;; several times running, go on with u and r; after C-x e, e plays the macro
;; again; after C-x ] and C-x [, ] and [ go on through the pages.
(define-repeat-key 'other-window "o")
(define-repeat-key 'repeat "z")
(define-repeat-key 'undo "u")
(define-repeat-key 'redo "U")
(define-repeat-key 'kmacro-end-and-call-macro "e")
(define-repeat-key 'forward-page "]")
(define-repeat-key 'backward-page "[")

;; ---------------------------------------------------------------------------
;; Without a key here
;; ---------------------------------------------------------------------------

;; The mode line: `mode-line-format', documented where `C-h v' finds it, and
;; the `status-line' manual page.

;; Auto-saving: `auto-save', documented where `C-h v' finds it, and the
;; `recovery' manual page.

(log "End of the common-keymaps.lisp")
(provide 'common-keymaps)
