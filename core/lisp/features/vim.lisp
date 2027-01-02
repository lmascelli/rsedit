;;; vim --- modal editing, as Vim does it.
;;;
;;; The minor mode `vim-mode' gives a buffer Vim's keys, and global-vim-mode
;;; gives them to every buffer that suits. User manual: the `vim' page.
;;; Design: `doc/architettura-editor.typ, <mod-vim>`.

(require 'commands)
(require 'debug)
(require 'indent)
(require 'display-line-numbers)
;; Load optional commands on demand. The g keys and K consult LSP only
;; where it is active. :find uses project and Dired settings when present.

(defvar vim-shift-width 4 "How many columns > and < shift a line by.")
(defvar vim-search-wrap t
  "Whether a Vim search goes on from the other end of the buffer when it
reaches one. :set nowrapscan sets it to nil.")
(defvar vim-registers nil
  "Vim's registers, shared by every buffer: a list of (NAME TEXT TYPE), NAME a
string such as \"a\" and TYPE char, line, block or macro.")
(defvar vim-last-change nil "The edit . repeats, in a form of Vim's own.")
(defvar vim-search-pattern nil
  "The pattern the last Vim search looked for, which n, N and an empty / look
for again.")
(defvar vim-search-direction 1
  "1 when the last Vim search went forward, -1 when it went backward.")
(defvar vim-search-regexp t
  "Whether the last Vim search pattern is a regular expression; every search
Vim makes sets it to t.")
(defvar vim-last-find nil
  "The last f, F, t or T, as (KEY CHARACTER), which ; and , repeat.")
(defvar vim-recording-register nil
  "The register q is recording keys into, or nil.")
(defvar vim-last-macro-register nil
  "The register the last @ played, which @@ plays again.")
(defvar vim--replaying nil
  "Non-nil while . replays an edit, so that the replay is not recorded in its
place.")
(defvar global-vim-mode nil
  "Whether Vim turns itself on in every buffer that suits it. The command of
the same name sets it, and applies it.")
(defvar vim-mode-modes nil
  "The major modes Vim turns itself on in, whatever `global-vim-mode' says: a
list of symbols. Run `vim-mode-refresh' after changing it.")
(defvar vim-mode-excluded-modes
  '(minibuffer-mode completion-mode)
  "Major modes excluded from automatic Vim, even in a known view.")
(defvar vim-mode-predicate 'vim-default-buffer-p
  "The function, of no arguments, that says whether the current buffer suits
automatic Vim, or nil for every buffer. At first `vim-default-buffer-p'.")

(defvar vim-leader-key "\\"
  "Prefix for vim-leader-map. Use vim-set-leader to change it after loading Vim.")

;; Only views we know. Look up the feature when entering the buffer so the
;; order of loading does not matter and Vim never loads a listing itself.
(defconst vim--views
  '((dired-mode dired vim-list-map)
    (buffer-list-mode buffer-list vim-buffer-list-map)
    (bookmark-list-mode registers vim-list-map)
    (remote-list-mode remote vim-list-map)
    (imenu-list-mode code-inspection vim-list-map)
    (occur-mode occur vim-list-map)
    (help-mode help vim-list-map)
    (manpage-mode manpage vim-list-map)
    (backtrace-mode debug vim-list-map)
    (shell-output-mode shell vim-list-map)
    (term-copy-mode term vim-list-map)
    (wdired-preview-mode wdired vim-list-map)
    (eldoc-documentation-mode code-inspection vim-list-map)
    (lsp-documentation-mode lsp vim-list-map)
    (lsp--log-mode lsp vim-list-map)
    (git-output-mode git vim-list-map)
    (diff-directories-mode diff vim-list-map)
    (git-status-mode git vim-git-map)
    (git-log-mode git-log vim-log-map)
    (spyglass-results-mode spyglass-core vim-results-map)
    (diff-view-mode diff vim-diff-map)
    (theme-list-mode theme vim-theme-map)
    (findings-list-mode findings vim-findings-map)
    (compilation-mode compile vim-compilation-map)
    (spyglass-dashboard-mode spyglass-dashboard vim-dashboard-map))
  "Built-in views as (MAJOR-MODE FEATURE LOCAL-MAP).")

(defun vim--view-map ()
  "The navigation map of this built-in view, when its module is loaded."
  (when (buffer-role-derived-p (buffer-role) 'view)
    (let ((view (assoc (major-mode) vim--views)))
      (when (and view (featurep (cadr view))) (nth 2 view)))))

;; ---------------------------------------------------------------------------
;; Reading the text
;; ---------------------------------------------------------------------------

(defun vim--state ()
  "This buffer's Vim state: normal, insert, replace, visual, visual-line or
visual-block, or nil when Vim is off."
  (buffer-get 'vim-state))
(defun vim--visual-p ()
  "Whether this buffer is in one of the three Visual states."
  (member (vim--state) '(visual visual-line visual-block)))
(defun vim--char (at)
  "The character at AT, as a string, or \"\" outside the buffer."
  (if (and (>= at 0) (< at (point-max))) (buffer-substring at (+ at 1)) ""))
(defun vim--space-p (c)
  "Whether the character C is white space, or \"\"."
  (or (string-empty-p c) (string-match-p "^[[:space:]]$" c)))
(defun vim--class (at big)
  "The class of the character at AT for the word motions: 0 for white space,
1 for a word character, 2 for punctuation; with BIG, 1 for both."
  (let ((c (vim--char at)))
    (cond ((vim--space-p c) 0)
          (big 1)
          ((string-match-p "^[[:alnum:]_]$" c) 1)
          (t 2))))
(defun vim--bol (at)
  "Where the line holding AT begins."
  (let ((saved (point)))
    (goto-char at) (beginning-of-line)
    (let ((answer (point))) (goto-char saved) answer)))
(defun vim--eol (at)
  "Where the line holding AT ends, before its newline."
  (let ((saved (point)))
    (goto-char at) (end-of-line)
    (let ((answer (point))) (goto-char saved) answer)))
(defun vim--line-end (at)
  "Where the line holding AT ends, after its newline."
  (min (point-max) (+ (vim--eol at) 1)))
(defun vim--line-number (at)
  "The number of the line holding AT, from 1."
  (let ((saved (point)))
    (goto-char at)
    (let ((line (line-number-at-point))) (goto-char saved) line)))
(defun vim--first (at)
  "The first character of the line holding AT that is not a space or a tab."
  (let ((start (vim--bol at)) (end (vim--eol at)))
    (while (and (< start end) (member (vim--char start) '(" " "\t")))
      (setq start (+ start 1)))
    start))
(defun vim--clamp ()
  "Put point back on the last character of its line, where Normal state keeps
it, unless the line is empty."
  (let ((end (vim--eol (point))))
    (when (and (= (point) end) (> end (vim--bol (point))))
      (goto-char (- end 1)))))

;; ---------------------------------------------------------------------------
;; States, and turning Vim on
;; ---------------------------------------------------------------------------

(defun vim--reset ()
  "Forget the count, the operator, the register and the key waiting for the
rest of a command."
  (dolist (key '(vim-count vim-operator vim-op-count vim-pending vim-register vim-object))
    (buffer-put key nil)))
(defun vim--state-keymap (state)
  "The keymap of Vim state STATE: Insert's, Replace's, or Normal's, which the
Visual states share."
  (cond ((eq state 'insert) 'vim-insert-map)
        ((eq state 'replace) 'vim-replace-map)
        ((or (buffer-get 'vim-pending) (buffer-get 'vim-operator)) 'vim-continuation-map)
        ((eq state 'normal) (or (vim--view-map) 'vim-normal-map))
        (t 'vim-normal-map)))
(defun vim--set-state (state)
  "Put this buffer in Vim state STATE, with its keymap, its way of pairing
brackets and its name on the status line."
  (buffer-put 'vim-state state)
  (set-local-keymap (vim--state-keymap state))
  ;; In Normal state point is on a character, and show-paren-mode pairs the
  ;; bracket under the cursor; in the others it pairs as without Vim.
  (buffer-put 'show-paren-under-cursor (eq state 'normal))
  (buffer-put 'mode-line-state
              (cond ((eq state 'insert) "INSERT")
                    ((eq state 'replace) "REPLACE")
                    ((eq state 'visual) "VISUAL")
                    ((eq state 'visual-line) "V-LINE")
                    ((eq state 'visual-block) "V-BLOCK")
                    (t "NORMAL")))
  (set-echo-message (concat "-- " (buffer-get 'mode-line-state) " --")))

(define-minor-mode vim-mode nil
  "Give the current buffer Vim's keys, in Normal state, or take them away:
on, off, or the other way with no argument. With a prefix argument, 0, a
negative number or the - of C-u - turns them off, and anything else on; on
already, the buffer keeps its state, an Insert session or a command half
typed. A buffer turned on or off so keeps its choice whatever the automatic
rules say, until `vim-mode-auto'. A view can have it; a prompt and a list of
candidates cannot, unless a rule of `set-minor-mode-policy' permits it.

Example:
  (vim-mode 1)"
  (buffer-put 'vim-mode-override (if (minor-mode-p 'vim-mode) 'enabled 'disabled))
  ;; On already: the keymap back, if a mode replaced it.
  (when (minor-mode-p 'vim-mode) (vim--setup)))
;; The rules of the roles: see the `writing-minor-modes' page, BUFFER ROLES.
;; A view admits Vim, automatically in known modules. A prompt and a list of
;; candidates, whose keys answer a question, have no rule and so never.
(minor-mode--distributed-policy 'vim-mode 'allow 'view)

(defun vim--setup ()
  "Give this buffer Vim's keys, in Normal state; when it has them, keep its
state, and put its keymap back if a mode replaced it."
  (if (vim--state)
      (let ((map (vim--state-keymap (vim--state))))
        ;; A major-mode hook may have installed a new underlying local map.
        (when (not (eq (buffer-get 'local-keymap) map))
          (unless (vim--own-map-p (buffer-get 'local-keymap))
            (buffer-put 'vim-saved-keymap (buffer-get 'local-keymap)))
          (set-local-keymap map)))
      (progn
        (buffer-put 'vim-saved-keymap (buffer-get 'local-keymap))
        (buffer-put 'vim-saved-mode-line-state (buffer-get 'mode-line-state))
        (vim--reset) (deactivate-mark) (vim--set-state 'normal) (vim--clamp))))
(defun vim--own-map-p (map)
  "Whether MAP is one of Vim's local maps."
  (or (member map '(vim-normal-map vim-continuation-map vim-insert-map vim-replace-map))
      (member map (mapcar (lambda (entry) (nth 2 entry)) vim--views))))
(defun vim--teardown ()
  "Take Vim's keys away from this buffer, giving back the keymap and the
status line it had; an Insert session ends as Escape ends it."
  (when (vim--state)
    (when (member (vim--state) '(insert replace)) (vim--finish-insert))
    (when (vim--own-map-p (buffer-get 'local-keymap))
      (set-local-keymap (buffer-get 'vim-saved-keymap)))
    (buffer-put 'mode-line-state (buffer-get 'vim-saved-mode-line-state))
    (dolist (key '(vim-state vim-anchor vim-insert-watching vim-insert-action vim-insert-start
                   show-paren-under-cursor))
      (buffer-put key nil))
    (remove-overlays 'vim-selection)
    (vim--reset) (deactivate-mark)))
(defun vim--toggled ()
  "Set Vim up in this buffer as `vim-mode' comes on, and take it away as the
mode goes off: the mode's own minor-mode-hook."
  (if (minor-mode-p 'vim-mode) (vim--setup) (vim--teardown)))

(defun vim--enable ()
  "Turn `vim-mode' on in this buffer, keeping the state it had, where its
role admits the mode; where it does not, take away what is left of Vim."
  (cond ((minor-mode-p 'vim-mode) (vim--setup))
        ((not (minor-mode-on 'vim-mode)) (vim--teardown))))
(defun vim--disable ()
  "Turn `vim-mode' off in this buffer, or take away what is left of Vim where
a new major mode turned the mode off without its hook."
  (if (minor-mode-p 'vim-mode) (minor-mode-off 'vim-mode) (vim--teardown)))
(defcommand vim-mode-enable () nil
  "Turn Vim on in this buffer; when it is on already, keep its state, an
Insert session or a command half typed."
  (vim-mode 1))
(defcommand vim-mode-disable () nil
  "Turn Vim off in this buffer, and give it back the keymap it had before."
  (vim-mode 0))
(defun vim-default-buffer-p ()
  "Accept files, *scratch*, named editing buffers and known built-in views.
The first value of `vim-mode-predicate'."
  (or (vim--view-map) (buffer-file-name) (string= (current-buffer) "*scratch*")
      (and (not (assoc (major-mode) vim--views))
           (not (string-prefix-p "*" (current-buffer))))))
(defun vim--apply-policy ()
  "Turn Vim on or off in this buffer as the automatic rules say, unless it
was turned on or off by hand. Automatic Vim reaches editing buffers and
known built-in views, subject to the user's filters and role policies."
  (let ((preference (buffer-get 'vim-mode-override)))
    (cond ((eq preference 'enabled) (vim--enable))
          ((eq preference 'disabled) (vim--disable))
          ;; As `minor-mode-enable' would have it, while the mode lasts.
          ((equal (buffer-get 'vim-mode-asked) (major-mode)) (vim--enable))
          ((and (or (buffer-role-derived-p (buffer-role) 'editing) (vim--view-map))
                ;; A prompt made before roles, as an editing buffer.
                (not (string= (current-buffer) "*Minibuffer*"))
                (or global-vim-mode (member (major-mode) vim-mode-modes))
                (not (member (major-mode) vim-mode-excluded-modes))
                (or (not vim-mode-predicate) (funcall vim-mode-predicate)))
           (vim--enable))
          (t (vim--disable)))))
(defun vim--after-major-mode ()
  "Apply the automatic rules to this buffer, which has just got its major
mode. `vim-mode' on by now was asked for by that mode, with
`minor-mode-enable' or from a hook of its own: it stays, while the buffer
keeps the mode, unless the buffer was turned off by hand."
  ;; A new major mode turns the minor modes off, so on here is on anew.
  (buffer-put 'vim-mode-asked
              (when (and (minor-mode-p 'vim-mode)
                         (not (eq (buffer-get 'vim-mode-override) 'disabled)))
                (major-mode)))
  (vim--apply-policy))
(defcommand vim-mode-refresh () nil
  "Apply the automatic rules again to every buffer, after `global-vim-mode',
`vim-mode-modes', `vim-mode-excluded-modes' or `vim-mode-predicate' has
changed. A buffer turned on or off by hand stays so."
  (vim-set-leader vim-leader-key)
  (dolist (name (all-buffer-names))
    (when (major-mode name)
      (with-current-buffer name (lambda () (vim--apply-policy))))))
(defcommand vim-mode-auto () nil
  "Give this buffer back to the automatic rules, after `vim-mode',
`vim-mode-enable' or `vim-mode-disable' turned it on or off, and apply them."
  (buffer-put 'vim-mode-override nil)
  (vim--apply-policy))
(defcommand global-vim-mode (&optional enabled) ("P")
  "Turn Vim on in every buffer that suits it, those there are and those to
come, or off when it is on. With ENABLED, or a prefix argument, 0, a negative
number or the - of C-u - turns it off, and anything else on. A buffer turned
on by hand, and one whose major mode is in `vim-mode-modes', keeps Vim either
way."
  ;; ENABLED as `minor-mode-wanted-p' reads it, for a mode that is not one
  ;; buffer's.
  (setq global-vim-mode (cond ((null enabled) (not global-vim-mode))
                              ((eq enabled '-) nil)
                              ((numberp enabled) (> enabled 0))
                              (t t)))
  (vim-mode-refresh)
  global-vim-mode)
(defcommand vim-normal-state () nil
  "Go back to Normal state: leave Insert, Replace or Visual state, or cancel
a command half typed."
  (when (member (vim--state) '(insert replace)) (vim--finish-insert))
  (remove-overlays 'vim-selection)
  (vim--reset) (buffer-put 'vim-anchor nil)
  (deactivate-mark) (vim--set-state 'normal) (vim--clamp))
(defun vim--number ()
  "The count typed before the command, or 1."
  (or (buffer-get 'vim-count) 1))
(defun vim--digit (key)
  "Add the digit KEY to the count being typed."
  (buffer-put 'vim-count (+ (* (or (buffer-get 'vim-count) 0) 10) (string-to-number key)))
  (set-echo-message (number-to-string (buffer-get 'vim-count)))
  (when (buffer-get 'vim-operator) (vim--hint-operator (buffer-get 'vim-operator))))
(defun vim--remember (action)
  "Remember ACTION as the edit . repeats, unless . is repeating one."
  (when (not vim--replaying) (setq vim-last-change (list action nil))))

;; ---------------------------------------------------------------------------
;; Motions
;; ---------------------------------------------------------------------------
;;
;; A motion returns (POSITION INCLUSIVE LINEWISE), or nil when it fails.

(defun vim--word-forward (at count big)
  "Where the word COUNT words after AT begins; with BIG, the WORD."
  (dotimes (i count)
    (let ((class (vim--class at big)))
      (when (> class 0)
        (while (and (< at (point-max)) (= (vim--class at big) class))
          (setq at (+ at 1))))
      (while (and (< at (point-max)) (= (vim--class at big) 0))
        (setq at (+ at 1)))))
  at)
(defun vim--word-backward (at count big)
  "Where the word COUNT words before AT begins; with BIG, the WORD."
  (dotimes (i count)
    (setq at (max 0 (- at 1)))
    (while (and (> at 0) (= (vim--class at big) 0)) (setq at (- at 1)))
    (let ((class (vim--class at big)))
      (while (and (> at 0) (= (vim--class (- at 1) big) class))
        (setq at (- at 1)))))
  at)
(defun vim--word-end (at count big)
  "Where the word COUNT words from AT ends; with BIG, the WORD."
  (dotimes (i count)
    (setq at (min (point-max) (+ at 1)))
    (while (and (< at (point-max)) (= (vim--class at big) 0)) (setq at (+ at 1)))
    (let ((class (vim--class at big)))
      (while (and (< (+ at 1) (point-max)) (= (vim--class (+ at 1) big) class))
        (setq at (+ at 1)))))
  (min at (max 0 (- (point-max) 1))))
(defkernel vim--find-in ((text string) (needle number) (step number) (count number)) number
  "Index of the COUNTth NEEDLE in TEXT along STEP, or minus the count left."
  (let* ((chars (string-to-vector text))
         (size (length chars))
         (i (if (> step 0) 0 (- size 1))))
    (while (and (> count 0) (>= i 0) (< i size))
      (when (= (aref chars i) needle) (setq count (- count 1)))
      (setq i (+ i step)))
    (if (= count 0) (- i step) (- 0 count))))

(defun vim--find (key c count)
  "The motion of f, F, t or T, KEY, to the COUNTth C on this line, or nil."
  (when (string= c "<space>") (setq c " "))
  (when (= (length c) 1)
    ;; Bound the copying even for a nearby match on a very long line.
    (let* ((forward (member key '("f" "t"))) (step (if forward 1 -1))
           (lo (if forward (+ (point) 1) (vim--bol (point))))
           (hi (if forward (vim--eol (point)) (point)))
           ;; Start small for a nearby match, especially in the interpreter.
           (span 16)
           (at (when (and (= count 1) (< lo hi) (string= (vim--char (+ (point) step)) c))
                 (+ (point) step)))
           (needle (unless at (aref (string-to-vector c) 0))))
      (while (and (< lo hi) (not at))
        (let* ((start (if forward lo (max lo (- hi span))))
               (end (if forward (min hi (+ lo span)) hi))
               (hit (vim--find-in (buffer-substring start end) needle step count)))
          (if (>= hit 0) (setq at (+ start hit))
              (setq count (- 0 hit) span 512)
              (if forward (setq lo end) (setq hi start)))))
      (when at
        (when (member key '("t" "T")) (setq at (- at step)))
        (list at t nil)))))
(defun vim--match-pair ()
  "The motion of %, to the bracket matching the first one from point on its
line, or nil."
  (let ((at (point)) (end (vim--eol (point))) (open nil))
    (while (and (< at end) (not open))
      (when (member (vim--char at) '("(" ")" "[" "]" "{" "}")) (setq open at))
      (when (not open) (setq at (+ at 1))))
    (when open
      (let* ((c (vim--char open)) (partner (matching-delimiter c))
             (step (if (member c '("(" "[" "{")) 1 -1)) (depth 1))
        (setq at (+ open step))
        (while (and (>= at 0) (< at (point-max)) (> depth 0))
          (cond ((string= (vim--char at) c) (setq depth (+ depth 1)))
                ((string= (vim--char at) partner) (setq depth (- depth 1))))
          (when (> depth 0) (setq at (+ at step))))
        (when (= depth 0) (list at t nil))))))
(defun vim--motion (key count &optional argument)
  "Where the motion KEY goes COUNT times, as (POSITION INCLUSIVE LINEWISE),
or nil; ARGUMENT is the character of f, F, t and T."
  (let ((at (point)) (answer nil))
    (setq answer
      (cond
        ((member key '("h" "<left>" "<backspace>"))
         (list (max (vim--bol at) (- at count)) nil nil))
        ((member key '("l" "<right>" "<space>"))
         (list (min (vim--eol at) (+ at count)) nil nil))
        ((member key '("j" "k" "<down>" "<up>" "+" "-" "<ret>"))
         (let ((column (or (buffer-get 'vim-goal-column) (- at (vim--bol at)))))
           (buffer-put 'vim-goal-column column)
           (goto-char (vim--bol at))
           (next-line (* count (if (member key '("k" "<up>" "-")) -1 1)))
           (setq answer (point))
           (setq answer (if (member key '("+" "-" "<ret>"))
                            (vim--first answer)
                            (+ answer (min column (- (vim--eol answer) answer)))))
           (list answer nil t)))
        ((string= key "0") (list (vim--bol at) nil nil))
        ((member key '("^" "_")) (list (vim--first at) nil nil))
        ((string= key "$")
         (goto-char (vim--bol at)) (next-line (- count 1))
         (list (max (vim--bol (point)) (- (vim--eol (point)) 1))
               (> (vim--eol (point)) (vim--bol (point))) nil))
        ((string= key "|") (list (+ (vim--bol at) (min (- count 1) (- (vim--eol at) (vim--bol at)))) nil nil))
        ((member key '("w" "W")) (list (vim--word-forward at count (string= key "W")) nil nil))
        ((member key '("b" "B")) (list (vim--word-backward at count (string= key "B")) nil nil))
        ((member key '("e" "E")) (list (vim--word-end at count (string= key "E")) t nil))
        ((string= key "ge")
         ;; Back past the rest of the word point is in, which is nothing on its
         ;; first character, then over the white space before it.
         (let ((target at))
           (dotimes (i count)
             (let ((class (vim--class target nil)))
               (setq target (max 0 (- target 1)))
               (when (> class 0)
                 (while (and (> target 0) (= (vim--class target nil) class))
                   (setq target (- target 1))))
               (while (and (> target 0) (= (vim--class target nil) 0))
                 (setq target (- target 1)))))
           (list target t nil)))
        ((member key '("gg" "G"))
         (goto-line (if (string= key "gg") count
                       (if (or (buffer-get 'vim-count) (> count 1)) count (vim--line-number (max 0 (- (point-max) 1))))))
         (list (vim--first (point)) nil t))
        ((member key '("n" "N"))
         (when (vim--search-next (* vim-search-direction (if (string= key "n") 1 -1)) count)
           (list (point) nil nil)))
        ((member key '("*" "#"))
         (when (vim--search-word key count) (list (point) nil nil)))
        ((member key '("{" "}"))
         (dotimes (i count)
           (if (string= key "}") (forward-paragraph) (backward-paragraph)))
         (list (point) nil nil))
        ((string= key "%") (vim--match-pair))
        ((member key '("f" "F" "t" "T")) (vim--find key argument count))
        ((member key '(";" ","))
         (when vim-last-find
           (let ((find-key (car vim-last-find)))
             (when (string= key ",")
               (setq find-key (cond ((string= find-key "f") "F") ((string= find-key "F") "f")
                                    ((string= find-key "t") "T") (t "t"))))
             ;; Repeated till must step past its already reached boundary.
             (when (member find-key '("t" "T"))
               (goto-char (+ at (if (string= find-key "t") 1 -1))))
             (vim--find find-key (nth 1 vim-last-find) count))))
        (t nil)))
    (goto-char at)
    (when (not (member key '("j" "k" "<down>" "<up>"))) (buffer-put 'vim-goal-column nil))
    answer))

;; ---------------------------------------------------------------------------
;; Registers and Visual state
;; ---------------------------------------------------------------------------
;;
;; A register keeps the shape of its text: characters, lines or a block.

(defun vim--register-value (name)
  "The value of register NAME, (TEXT TYPE), or nil."
  (cdr (assoc name vim-registers)))
(defun vim--put-register (name value)
  "Set register NAME to VALUE, (TEXT TYPE)."
  (setq vim-registers (cons (cons name value)
                          (seq-remove (lambda (entry) (string= (car entry) name))
                                      vim-registers))))
(defun vim--save-text (text type operation)
  "Save TEXT, of shape TYPE, deleted or yanked by OPERATION, in the registers
Vim saves it in: the one named, the unnamed one, and 0, 1 to 9 or -."
  (let ((name (or (buffer-get 'vim-register) "\"")))
    (when (not (string= name "_"))
      (when (string-match-p "^[A-Z]$" name)
        (setq name (downcase name))
        (let ((old (vim--register-value name)))
          (when old (setq text (concat (car old) text)))))
      (let ((value (list text type)))
        (vim--put-register name value)
        (vim--put-register "\"" value)
        (if (string= operation "y")
            (vim--put-register "0" value)
            (if (or (eq type 'line) (string-match-p "\n" text))
                (progn
                  (let ((index 9))
                    (while (> index 1)
                      (let ((old (vim--register-value (number-to-string (- index 1)))))
                        (when old (vim--put-register (number-to-string index) old)))
                      (setq index (- index 1))))
                  (vim--put-register "1" value))
                (vim--put-register "-" value))))
      (kill-new text))))
(defun vim--line-range (from to)
  "The whole lines from FROM to TO, as (START END line)."
  (list (vim--bol (min from to)) (vim--line-end (max from to)) 'line))
(defun vim--range (from motion)
  "What an operator acts on from FROM to where MOTION goes, as (START END
TYPE)."
  (let ((to (car motion)))
    (if (nth 2 motion) (vim--line-range from to)
        (list (min from to)
              (min (point-max) (+ (max from to) (if (nth 1 motion) 1 0))) 'char))))
(defun vim--visual-range ()
  "The Visual selection, as (START END TYPE)."
  (let ((anchor (buffer-get 'vim-anchor)))
    (if (eq (vim--state) 'visual-line) (vim--line-range anchor (point))
        (list (min anchor (point)) (min (point-max) (+ (max anchor (point)) 1)) 'char))))
(defun vim--show-visual ()
  "Draw the Visual selection: the region, a rectangle, or an overlay on its
lines."
  (remove-overlays 'vim-selection)
  (when (vim--visual-p)
    (set-mark (buffer-get 'vim-anchor) t)
    (cond ((eq (vim--state) 'visual-block) (rectangle-mark-mode))
          ((eq (vim--state) 'visual-line)
           (let ((range (vim--visual-range)))
             (make-overlay (car range) (nth 1 range) 'region 100 'vim-selection))))))
(defun vim--visual (state)
  "Enter Visual state STATE, or go back to Normal state when already in it."
  (if (eq (vim--state) state) (vim-normal-state)
      (progn
        (when (not (vim--visual-p)) (buffer-put 'vim-anchor (point)))
        (vim--set-state state) (vim--show-visual))))

;; ---------------------------------------------------------------------------
;; Text objects
;; ---------------------------------------------------------------------------
;;
;; Words and WORDS, balanced delimiters, quotes and paragraphs.

(defun vim--white-line-p (at)
  "Whether the line holding AT is empty, or white space only."
  (string-match-p "^[[:space:]]*$" (buffer-substring (vim--bol at) (vim--eol at))))
(defun vim--paragraphs (at count around)
  "The lines of ip, or of ap with AROUND, COUNT times from AT, as (START END),
or nil when the buffer ends first."
  ;; Vim's rules. For ip a run of blank lines counts as one, as a paragraph
  ;; does; ap takes a paragraph with the blank lines after it, and on blank
  ;; lines the blank lines with the paragraph after them. When ap ends on a
  ;; paragraph, at the end of the buffer, it takes the blank lines before
  ;; the first one instead.
  (let* ((white (vim--white-line-p at)) (start (vim--bol at)) (end nil)
         (times (if (and white (not around)) (- count 1) count)) (failed nil))
    (while (and (> start 0) (eq (not (vim--white-line-p (- start 1))) (not white)))
      (setq start (vim--bol (- start 1))))
    (setq end start)
    (while (and (< end (point-max)) (vim--white-line-p end))
      (setq end (vim--line-end end)))
    (dotimes (i times)
      (when (not failed)
        (if (>= end (point-max))
            (setq failed t)
            (let ((blank (and (not around) (vim--white-line-p end))))
              (when (not blank)
                (setq end (vim--line-end end))
                (while (and (< end (point-max)) (not (vim--white-line-p end)))
                  (setq end (vim--line-end end))))
              (when (and (or around blank) (not (and around white (= i (- times 1)))))
                (while (and (< end (point-max)) (vim--white-line-p end))
                  (setq end (vim--line-end end))))))))
    (when (and around (not white) (not failed) (not (vim--white-line-p (- end 1))))
      (while (and (> start 0) (vim--white-line-p (- start 1)))
        (setq start (vim--bol (- start 1)))))
    (when (not failed) (list start end))))
(defun vim--object (key around count)
  "The text object KEY around point, COUNT of them, as (START END TYPE), or
nil; AROUND for a, not i."
  (let ((at (point)) (start nil) (end nil) (type 'char))
    (cond
      ((member key '("w" "W"))
       (let ((big (string= key "W")) (class (vim--class at (string= key "W"))))
         (setq start at end at)
         (while (and (> start 0) (= (vim--class (- start 1) big) class)) (setq start (- start 1)))
         (while (and (< end (point-max)) (= (vim--class end big) class)) (setq end (+ end 1)))
         (when (> count 1) (setq end (+ (vim--word-end (max start (- end 1)) (- count 1) big) 1)))
         (when around
           (let ((old-end end))
             (while (and (< end (point-max)) (member (vim--char end) '(" " "\t"))) (setq end (+ end 1)))
             (when (= old-end end)
               (while (and (> start 0) (member (vim--char (- start 1)) '(" " "\t"))) (setq start (- start 1))))))))
      ((member key '("(" ")" "b" "[" "]" "{" "}" "B" "<" ">"))
       (let* ((open (cond ((member key '("(" ")" "b")) "(")
                          ((member key '("[" "]")) "[")
                          ((member key '("{" "}" "B")) "{") (t "<")))
              (close (cond ((string= open "(") ")") ((string= open "[") "]")
                           ((string= open "{") "}") (t ">")))
              (scan at) (depth 0))
         (while (and (>= scan 0) (not start))
           (cond ((string= (vim--char scan) open)
                  (if (= depth 0) (setq start scan) (setq depth (- depth 1))))
                 ((and (< scan at) (string= (vim--char scan) close)) (setq depth (+ depth 1))))
           (setq scan (- scan 1)))
         (when start
           (setq scan (+ start 1) depth 1)
           (while (and (< scan (point-max)) (> depth 0))
             (cond ((string= (vim--char scan) open) (setq depth (+ depth 1)))
                   ((string= (vim--char scan) close) (setq depth (- depth 1))))
             (when (> depth 0) (setq scan (+ scan 1))))
           (if (= depth 0)
               (setq end (if around (+ scan 1) scan) start (if around start (+ start 1)))
               (setq start nil)))))
      ((member key '("\"" "'" "`"))
       (let ((scan (vim--bol at)) (limit (vim--eol at)) (candidate nil))
         (while (< scan limit)
           (when (and (string= (vim--char scan) key)
                      (not (string= (vim--char (- scan 1)) "\\")))
             (if candidate
                 (progn
                   (when (and (<= candidate at) (>= scan at) (not start))
                     (setq start (if around candidate (+ candidate 1))
                           end (if around (+ scan 1) scan)))
                   (setq candidate nil))
                 (setq candidate scan)))
           (setq scan (+ scan 1)))))
      ((string= key "p")
       (let ((lines (vim--paragraphs at count around)))
         (when lines (setq start (car lines) end (nth 1 lines) type 'line)))))
    (goto-char at)
    (when start (list start end type))))

;; ---------------------------------------------------------------------------
;; Insert state, operators and putting text
;; ---------------------------------------------------------------------------

(defun vim--begin-insert (action)
  "Enter Insert state for ACTION, watching the edits, so that leaving can
tell what was typed."
  ;; The doors keep the stretch the session edits, not a copy of the buffer.
  (track-changes-begin)
  (buffer-put 'vim-insert-watching t)
  (buffer-put 'vim-insert-start (point))
  (buffer-put 'vim-insert-action action)
  (buffer-put 'vim-insert-join nil)
  (vim--set-state 'insert))
(defun vim--pre-command ()
  "Before each command of an Insert session, join its edits into one undo
step."
  (when (and (member (vim--state) '(insert replace)) (buffer-get 'vim-insert-join)) (undo-join)))
(defun vim--post-command ()
  "After each command, mark an Insert session as under way, and draw the
Visual selection again."
  (when (member (vim--state) '(insert replace)) (buffer-put 'vim-insert-join t))
  (when (not (eq (vim--state) 'visual-line)) (remove-overlays 'vim-selection))
  (when (vim--visual-p) (vim--show-visual)))
(defun vim--finish-insert ()
  "Leave an Insert or Replace session: type a counted insertion again, and
record what changed for ."
  (let ((watching (buffer-get 'vim-insert-watching)) (action (buffer-get 'vim-insert-action))
        (touched (track-changes-end)))
    (when watching
      (let* ((start (buffer-get 'vim-insert-start))
             (change (or touched (list start 0 "")))
             (offset (- (car change) start))
             (removed (nth 1 change)) (inserted (nth 2 change))
             (count (if (member (car action) '(insert open)) (nth 2 action) 1)))
        (when (and (> count 1) (> (length inserted) 0) (= removed 0))
          (undo-join)
          (dotimes (i (- count 1))
            (when (eq (car action) 'open) (insert "\n" (make-string (current-indentation) " ")))
            (insert inserted)))
        (when (buffer-get 'vim-block-insert)
          (undo-join) (vim--replicate-block-insert inserted))
        (when (and (not vim--replaying)
                   (or (> removed 0) (> (length inserted) 0) (member (car action) '(operator object open shortcut block))))
          (setq vim-last-change (list action (list offset removed inserted))))))
    (buffer-put 'vim-insert-watching nil)
    (buffer-put 'vim-insert-join nil)
    (when (> (point) (vim--bol (point))) (goto-char (- (point) 1)))))
(defun vim--insert-command (key count)
  "Run i, a, I, A, o or O, KEY, COUNT times: move, open a line, and enter
Insert state."
  (when (not (buffer-read-only-p))
    (cond ((string= key "a") (goto-char (min (vim--eol (point)) (+ (point) 1))))
          ((string= key "I") (goto-char (vim--first (point))))
          ((string= key "A") (goto-char (vim--eol (point))))
          ((member key '("o" "O"))
           (let ((indent (current-indentation)))
             (if (string= key "o")
                 (progn (goto-char (vim--eol (point))) (insert "\n"))
                 (progn (goto-char (vim--bol (point))) (insert "\n") (goto-char (- (point) 1))))
             (insert (make-string indent " ")))))
    (vim--begin-insert (list (if (member key '("o" "O")) 'open 'insert) key count))
    (when (member key '("o" "O")) (buffer-put 'vim-insert-join t))))
(defun vim--apply-range (operation range action)
  "Apply the operator OPERATION to RANGE, (START END TYPE), recording ACTION
for ."
  (let ((start (car range)) (end (nth 1 range)) (type (nth 2 range)))
    (when (and range (or (string= operation "y") (not (buffer-read-only-p))))
      (cond
        ((member operation '("d" "c" "y"))
         (when (< start end) (vim--save-text (buffer-substring start end) type operation))
         (when (not (string= operation "y"))
           (let ((delete-start start) (delete-end end))
             ;; Removing the last physical line consumes its preceding newline.
             (when (and (eq type 'line) (= end (point-max)) (> start 0)
                        (not (string= operation "c")) (not (string= (vim--char (- end 1)) "\n")))
               (setq delete-start (- start 1)))
             (delete-region delete-start delete-end)
             (goto-char delete-start)
             (when (and (eq type 'line) (string= operation "c") (< start (point-max)))
               (insert "\n") (goto-char start)))
           (when (< start end) (vim--remember action))))
        ((member operation '(">" "<" "="))
         (let ((last (vim--bol (max start (- end 1)))) (at (vim--bol start)))
           (goto-char last)
           (while (>= (point) at)
             (let ((line-start (point)))
               (cond ((string= operation "=")
                      (when (functionp 'indent-line) (indent-line)))
                     (t (indent-line-to
                          (max 0 (+ (current-indentation)
                                         (* vim-shift-width (if (string= operation ">") 1 -1)))))))
               (if (= line-start at) (goto-char 0)
                   (goto-char (vim--bol (- line-start 1))))
               (when (= line-start at) (setq at 1) (goto-char 0))))
           (goto-char start))
         (vim--remember action))
        ((member operation '("gU" "gu" "g~" "~"))
         (let ((text (buffer-substring start end)))
           (delete-region start end) (goto-char start)
           (insert (cond ((string= operation "gU") (upcase text))
                         ((string= operation "gu") (downcase text))
                         (t (vim--toggle-case text))))
           (goto-char start))
         (vim--remember action)))
      (when (vim--visual-p)
        (goto-char start) (vim--set-state 'normal) (deactivate-mark) (remove-overlays 'vim-selection))
      (if (string= operation "c")
          (progn (vim--begin-insert action) (buffer-put 'vim-insert-join t))
          (vim--clamp)))))
(defun vim--toggle-case (text)
  "TEXT with the case of every letter swapped."
  (let ((result ""))
    (dotimes (i (length text))
      (let ((c (substring text i (+ i 1))))
        (setq result (concat result (if (string= c (upcase c)) (downcase c) (upcase c))))))
    result))
(defun vim--operator-motion (key count &optional argument)
  "Apply the pending operator to where the motion KEY goes COUNT times; the
operator's own key again means whole lines."
  (let* ((operation (buffer-get 'vim-operator)) (from (point))
         (motion-key (if (and (string= operation "c") (member key '("w" "W"))
                             (> (vim--class from (string= key "W")) 0))
                         (if (string= key "w") "e" "E") key))
         (motion (if (and (string= operation "c") (member key '("w" "W"))
                          (> (vim--class from (string= key "W")) 0))
                     (list (vim--word-end (- from 1) count (string= key "W")) t nil)
                     (if (or (string= key operation)
                             (and (member operation '("gU" "gu" "g~")) (string= key (substring operation 1))))
                     (progn (goto-char (vim--bol from)) (next-line (- count 1))
                            (let ((to (point))) (goto-char from) (list to nil t)))
                     (vim--motion motion-key count argument)))))
    (when motion
      (let ((range (vim--range from motion)))
        ;; dw at the end of a line does not eat the next line's indentation.
        (when (and (member key '("w" "W")) (= count 1) (> (nth 1 range) (vim--eol from))
                   (> (vim--eol from) from))
          (setq range (list from (vim--eol from) 'char)))
        (vim--apply-range operation range (list 'operator operation key count argument))))
    (vim--reset)))
(defun vim--start-operator (key)
  "Start the operator KEY, or apply it to the Visual selection at once."
  (if (vim--visual-p)
      (if (eq (vim--state) 'visual-block)
          (vim--block-operation key)
          (let ((range (vim--visual-range)))
            (vim--apply-range key range (list 'range key (- (nth 1 range) (car range)) (nth 2 range)))
            (vim--reset)))
      (progn (buffer-put 'vim-operator key)
             (buffer-put 'vim-op-count (vim--number)) (buffer-put 'vim-count nil)
             (vim--hint-operator key)
             (set-echo-message key))))

(defun vim--block-spans ()
  "The span on each line of the block selection, as (START END), top first."
  (let* ((at (point)) (anchor (buffer-get 'vim-anchor))
         (left (min (- at (vim--bol at)) (- anchor (vim--bol anchor))))
         (right (+ 1 (max (- at (vim--bol at)) (- anchor (vim--bol anchor)))))
         (start (vim--bol (min at anchor))) (end (vim--bol (max at anchor))) (spans nil))
    (while (<= start end)
      (setq spans (cons (list (min (+ start left) (vim--eol start))
                             (min (+ start right) (vim--eol start))) spans))
      (setq start (+ (vim--eol start) 1)))
    (reverse spans)))
(defun vim--block-sized-spans (width height)
  "Spans WIDTH wide on HEIGHT lines from point down: where . repeats a block
operation."
  (let* ((saved (point)) (column (- saved (vim--bol saved)))
         (start (vim--bol saved)) (spans nil))
    (dotimes (i height)
      (when (<= start (point-max))
        (setq spans (cons (list (min (+ start column) (vim--eol start))
                               (min (+ start column width) (vim--eol start))) spans))
        (setq start (+ (vim--eol start) 1))))
    (reverse spans)))
(defun vim--replicate-block-insert (inserted)
  "Type INSERTED on the other rows of the block a change began with."
  (let ((block (buffer-get 'vim-block-insert)) (saved (point)))
    (when (and block (not (string-match-p "\n" inserted)))
      (dotimes (i (- (car block) 1))
        (goto-line (+ (nth 2 block) i 1)) (end-of-line)
        (let ((width (- (point) (vim--bol (point)))))
          (when (< width (nth 1 block)) (insert (make-string (- (nth 1 block) width) " "))))
        (goto-char (+ (vim--bol (point)) (nth 1 block)))
        (insert inserted)))
    (goto-char saved) (buffer-put 'vim-block-insert nil)))
(defun vim--block-operation (key &optional given-spans)
  "Apply d, c or y, KEY, to the block selection, or to GIVEN-SPANS."
  (when (and (member key '("d" "c" "y"))
             (or (string= key "y") (not (buffer-read-only-p))))
    (let ((spans (or given-spans (vim--block-spans))) (text "") (first t))
      (dolist (span spans)
        (setq text (concat text (if first "" "\n") (buffer-substring (car span) (nth 1 span))))
        (setq first nil))
      (vim--save-text text 'block key)
      (when (member key '("d" "c"))
        (dolist (span (reverse spans)) (delete-region (car span) (nth 1 span))))
      (goto-char (caar spans))
      (vim--set-state 'normal) (deactivate-mark) (remove-overlays 'vim-selection) (vim--reset)
      (let ((action (list 'block key (- (nth 1 (car spans)) (caar spans)) (length spans))))
        (when (not (string= key "y")) (vim--remember action))
        (if (string= key "c")
            (progn
              (vim--begin-insert action)
              (buffer-put 'vim-insert-join t)
              (buffer-put 'vim-block-insert (list (length spans) (- (point) (vim--bol (point))) (line-number-at-point))))
            (vim--clamp))))))
(defun vim--paste (key count)
  "Put the register's text COUNT times, after point for p and before it for
P, KEY, in its shape."
  (let* ((name (or (buffer-get 'vim-register) "\""))
         (value (vim--register-value name)) (at (point)))
    (when (and value (not (buffer-read-only-p)))
      (let ((text (car value)) (type (nth 1 value)) (start nil))
        (when (vim--visual-p)
          (let ((range (vim--visual-range)))
            (delete-region (car range) (nth 1 range)) (goto-char (car range))
            (vim--set-state 'normal) (deactivate-mark) (remove-overlays 'vim-selection) (setq key "P")))
        (cond
          ((eq type 'block)
           (let ((column (+ (- (point) (vim--bol (point))) (if (string= key "p") 1 0)))
                 (rows (split-string text "\n")) (line (line-number-at-point)))
             (setq start (+ (vim--bol (point)) column))
             (dolist (row rows)
               (goto-line line) (end-of-line)
               (let ((width (- (point) (vim--bol (point)))))
                 (when (< width column) (insert (make-string (- column width) " "))))
               (goto-char (+ (vim--bol (point)) column))
               (dotimes (i count) (insert row))
               (when (cdr (member row rows))
                 (end-of-line) (when (= (point) (point-max)) (insert "\n")))
               (setq line (+ line 1)))
             (goto-char start)))
          ((eq type 'line)
           (if (string= key "P") (goto-char (vim--bol (point)))
               (goto-char (vim--line-end (point))))
           (when (and (= (point) (point-max)) (> (point) 0) (not (string= (vim--char (- (point) 1)) "\n")))
             (insert "\n"))
           (setq start (point))
           (dotimes (i count)
             (insert text)
             (when (and (> (length text) 0) (not (string= (substring text -1) "\n"))) (insert "\n")))
           (goto-char (vim--first start)))
          (t
           (when (string= key "p") (goto-char (min (vim--eol (point)) (+ (point) 1))))
           (setq start (point))
           (dotimes (i count) (insert text))
           (goto-char (max start (- (point) 1)))))
        (vim--remember (list 'paste key count name))
        (vim--clamp)))))

;; ---------------------------------------------------------------------------
;; Searching
;; ---------------------------------------------------------------------------
;;
;; With the editor's regexp scanner, in character offsets.

(defun vim--search-next (direction count)
  "Go to the COUNTth match of the last search, forward when DIRECTION is
positive; nil when there is none."
  (when (and vim-search-pattern (not (string-empty-p vim-search-pattern)))
    (let* ((scan (scan-buffer vim-search-pattern vim-search-regexp 1000000))
           (matches (nth 1 scan)) (original (point)) (found nil))
      (dotimes (i count)
        (setq found nil)
        (dolist (entry (if (> direction 0) matches (reverse matches)))
          (when (and (not found) (if (> direction 0) (> (nth 4 entry) (point)) (< (nth 4 entry) (point))))
            (setq found (nth 4 entry))))
        (when (and (not found) vim-search-wrap matches)
          (setq found (nth 4 (if (> direction 0) (car matches) (car (reverse matches))))))
        (when found (goto-char found)))
      (when (not found) (goto-char original) (set-echo-message "Pattern not found"))
      found)))
(defun vim--search-confirm (input)
  "Search for INPUT, or for the last pattern when it is empty: what / and ?
do with their answer."
  (when (not (string-empty-p input)) (setq vim-search-pattern input vim-search-regexp t))
  (let ((from (point)) (operation (buffer-get 'vim-operator))
        (count (* (vim--number) (or (buffer-get 'vim-op-count) 1))))
    (condition-case error
        (when (vim--search-next vim-search-direction count)
          (when operation
            (let ((motion (list (point) nil nil)))
              (goto-char from)
              (vim--apply-range operation (vim--range from motion)
                                (list 'search operation vim-search-direction count)))))
      (error (set-echo-message "Invalid search pattern")))
    (vim--reset) (vim--clamp) (vim--show-visual)))
(defun vim--search-cancel ()
  "Forget the command a search prompt was part of, as the prompt closes."
  (vim--reset))
(defun vim--search-prompt (key)
  "Ask for a pattern, to search forward for / and backward for ?, KEY."
  (setq vim-search-direction (if (string= key "/") 1 -1))
  (minibuffer-read key 'vim--search-confirm nil 'vim--search-cancel))
(defun vim--search-word (key count)
  "Search for the word at point, forward for * and backward for #, KEY."
  (let ((range (vim--object "w" nil 1)))
    (when range
      (setq vim-search-pattern (buffer-substring (car range) (nth 1 range))
            vim-search-regexp t vim-search-direction (if (string= key "*") 1 -1))
      (setq vim-search-pattern
            (if (= (vim--class (car range) nil) 1)
                (concat "\\b" (vim--regexp-quote vim-search-pattern) "\\b")
                (vim--regexp-quote vim-search-pattern)))
      (vim--search-next vim-search-direction count))))

;; ---------------------------------------------------------------------------
;; Small edits, repeating, marks and macros
;; ---------------------------------------------------------------------------

(defun vim--join (count)
  "Join COUNT lines, two at least, dropping the indentation of each joined
one."
  (when (not (buffer-read-only-p))
    (dotimes (i (max 1 (- count 1)))
      (let ((end (vim--eol (point))))
        (when (< end (point-max))
          (let ((next (vim--first (+ end 1))))
            (delete-region end next) (goto-char end)
            (when (and (> end (vim--bol end)) (not (member (vim--char (- end 1)) '(" " "\t"))))
              (insert " ") (goto-char end))))))
    (vim--remember (list 'join count))))
(defun vim--replace (c count)
  "Replace COUNT characters at point with C, for r."
  (let ((at (point)))
    (when (and (not (buffer-read-only-p)) (<= (+ at count) (vim--eol at)))
      (delete-region at (+ at count)) (goto-char at)
      (dotimes (i count) (insert (if (string= c "<ret>") "\n" c)))
      (goto-char (max at (- (point) 1)))
      (vim--remember (list 'replace c count)))))
(defun vim--repeat (count explicit)
  "Repeat the last edit, for .; EXPLICIT when COUNT was typed."
  (when vim-last-change
    (let* ((saved vim-last-change) (action (car saved)) (diff (nth 1 saved))
           (kind (car action)) (was-replaying vim--replaying))
      (setq vim--replaying t)
      (unwind-protect
        (progn
      (cond
        ((member kind '(insert open)) (vim--insert-command (nth 1 action) (if explicit count (nth 2 action))))
        ((eq kind 'operator)
         (buffer-put 'vim-operator (nth 1 action))
         (vim--operator-motion (nth 2 action) (if explicit count (nth 3 action)) (nth 4 action)))
        ((eq kind 'range)
         (vim--apply-range (nth 1 action)
                           (if (eq (nth 3 action) 'line)
                               (vim--line-range (point) (point))
                               (list (point) (min (point-max) (+ (point) (nth 2 action))) 'char)) action))
        ((eq kind 'block)
         (vim--block-operation (nth 1 action) (vim--block-sized-spans (nth 2 action) (nth 3 action))))
        ((eq kind 'replace-mode) (vim--replace-mode (nth 1 action)))
        ((eq kind 'object)
         (vim--apply-range (nth 1 action) (vim--object (nth 2 action) (nth 3 action) (if explicit count (nth 4 action))) action))
        ((eq kind 'shortcut)
         (buffer-put 'vim-count (if explicit count (nth 2 action)))
         (vim--dispatch (nth 1 action)))
        ((eq kind 'paste)
         (buffer-put 'vim-register (nth 3 action)) (vim--paste (nth 1 action) (if explicit count (nth 2 action))))
        ((eq kind 'replace) (vim--replace (nth 1 action) (if explicit count (nth 2 action))))
        ((eq kind 'join) (vim--join (if explicit count (nth 1 action))))
        ((eq kind 'search)
         (let ((from (point)))
           (when (vim--search-next (nth 2 action) (if explicit count (nth 3 action)))
             (let ((to (point))) (goto-char from)
               (vim--apply-range (nth 1 action) (vim--range from (list to nil nil)) action))))))
      (when (and diff (member (vim--state) '(insert replace)))
        (let ((at (max 0 (+ (point) (car diff)))))
          (delete-region at (min (point-max) (+ at (nth 1 diff))))
          (goto-char at) (insert (nth 2 diff))
          (when (member kind '(insert open))
            (dotimes (i (- (if explicit count (nth 2 action)) 1))
              (when (eq kind 'open) (insert "\n" (make-string (current-indentation) " ")))
              (insert (nth 2 diff)))))
        (when (buffer-get 'vim-block-insert) (vim--replicate-block-insert (nth 2 diff)))
        ;; This replay already applied the counted insertion.
        (buffer-put 'vim-insert-watching nil)
        (vim-normal-state))
      (vim--reset) (vim--clamp))
        (setq vim--replaying was-replaying vim-last-change saved)))))

(defun vim--mark-set (key)
  "Set the mark KEY at point: a lowercase letter for this buffer, an
uppercase one with the buffer."
  (when (string-match-p "^[a-zA-Z]$" key)
    (if (string-match-p "^[A-Z]$" key)
        (put 'vim-marks (intern key) (list (current-buffer) (point)))
        (buffer-put (concat "vim-mark-" key) (point)))))
(defun vim--mark-jump (key exact)
  "Go to the mark KEY: to its character with EXACT, else to the first
nonblank of its line; nil when it is not set."
  (let ((target (buffer-get (concat "vim-mark-" key))))
    (when (string-match-p "^[A-Z]$" key)
      (let ((saved (get 'vim-marks (intern key))))
        (when saved (switch-to-buffer (car saved)) (setq target (nth 1 saved)))))
    (when target (goto-char target) (when (not exact) (goto-char (vim--first (point)))) t)))
(defun vim--macro-start (register)
  "Start recording keys into REGISTER, a letter."
  (when (and (string-match-p "^[a-zA-Z]$" register) (not (kmacro-recording-p)))
    (setq vim-recording-register register)
    (kmacro-start-macro)))
(defun vim--macro-stop ()
  "Stop recording, and store the keys in the register they were for."
  (kmacro-end-macro)
  (let ((keys (kbd-macro-keys)) (name vim-recording-register))
    ;; q goes through vim--key, so that the recorder sees the key that ends it.
    (when keys
      (setq keys (if (string= keys "q") "" (substring keys 0 (- (length keys) 2))))
      (when (string-match-p "^[A-Z]$" name)
        (setq name (downcase name))
        (let ((old (vim--register-value name)))
          (when old (setq keys (concat (car old) " " keys)))))
      (vim--put-register name (list keys 'macro))))
  (setq vim-recording-register nil))
(defun vim--macro-call (key count)
  "Play the macro in register KEY, or the one played last for @, COUNT times."
  (let* ((name (if (string= key "@") vim-last-macro-register key))
         (value (when name (vim--register-value name))))
    (when (and value (eq (nth 1 value) 'macro))
      (setq vim-last-macro-register name)
      (kmacro-call-keys (car value) count))))

;; ---------------------------------------------------------------------------
;; Ex commands
;; ---------------------------------------------------------------------------
;;
;; Through the editor's own commands, with their questions before a save or
;; a quit. A table, not a cond: running a line and completing it look its
;; name up in the same list, and a command of your own goes in it too.

(defvar vim-ex-commands nil
  "The Ex commands, in the order a name typed is looked up in, each as (NAME
SHORTEST RUN ARGUMENT). NAME, or a start of it SHORTEST characters long or
longer, then a ! or not, then its argument, runs RUN with the argument,
\"\" when there is none, and t after a ! or nil. ARGUMENT is nil for a
command that takes none, t for one that takes any, or the function that
completes it: called with the argument as typed, it answers as a prompt's
ON-CHANGE does. `vim-define-ex' adds one.")

(defun vim-define-ex (name shortest run &optional argument)
  "Make NAME an Ex command, as `vim-ex-commands' describes: typed as NAME, or
as a start of it SHORTEST characters long or longer, it runs RUN, and its
argument is taken and completed as ARGUMENT says. A command named NAME
already is replaced where it is; a new one goes last, so that those before it
keep the starts they share with it. Return NAME.

Example:
  (vim-define-ex \"Hello\" 2 (lambda (who bang) (message \"Hello %s\" who)) t)"
  (let ((entry (list name shortest run argument))
        (found nil)
        (kept nil))
    (dolist (old vim-ex-commands)
      (if (string= (car old) name)
          (progn (setq found t) (setq kept (cons entry kept)))
          (setq kept (cons old kept))))
    (setq vim-ex-commands
          (if found (reverse kept) (append vim-ex-commands (list entry))))
    name))

(defun vim--ex-lookup (typed)
  "The entry of `vim-ex-commands' TYPED names: the one called TYPED, or else
the first that TYPED is a long enough start of; nil for none."
  (let ((exact nil)
        (first nil))
    (dolist (entry vim-ex-commands)
      (cond ((string= (car entry) typed) (unless exact (setq exact entry)))
            ((and (null first)
                  (>= (length typed) (nth 1 entry))
                  (string-prefix-p typed (car entry)))
             (setq first entry))))
    (or exact first)))

(defun vim--ex-names (typed)
  "The names of the Ex commands that begin with TYPED, in the table's order."
  (seq-filter (lambda (name) (string-prefix-p typed name)) (mapcar 'car vim-ex-commands)))

(defun vim--ex-parse (line)
  "LINE taken apart as (NAME BANG ARGUMENT START): the name it begins with,
t when a ! follows the name, what comes after the spaces after them, and
where in LINE that begins; nil for a LINE that begins with no name."
  (let* ((trimmed (string-trim-left line))
         (skipped (- (length line) (length trimmed))))
    (when (string-match "^([A-Za-z]+)(!?)" trimmed)
      (let* ((name (match-string 1 trimmed))
             (bang (equal (match-string 2 trimmed) "!"))
             (after (+ (length name) (if bang 1 0)))
             (rest (substring trimmed after))
             (argument (string-trim-left rest)))
        (list name bang argument
              (+ skipped after (- (length rest) (length argument))))))))

(defun vim--ex-substitution-p (command)
  "Whether COMMAND is a substitution, with a range or without."
  (or (string-match-p "^s[^[:alnum:] ]" command) (string-prefix-p "%s" command)
      (string-prefix-p "'<,'>s" command) (string-match-p "^[0-9]+(,[0-9]+)?s" command)))

(defun vim--ex-run (line)
  "Run the Ex command LINE as `vim-ex-commands' says, or say that it is none."
  (let* ((parsed (vim--ex-parse line))
         (entry (and parsed (vim--ex-lookup (car parsed)))))
    (cond
      ((null entry) (set-echo-message (concat "Unsupported Ex command: " line)))
      ((and (null (nth 3 entry)) (not (string-empty-p (nth 2 parsed))))
       (set-echo-message (concat "Trailing characters: " (nth 2 parsed))))
      (t (funcall (nth 2 entry) (string-trim (nth 2 parsed)) (nth 1 parsed))))))

(defun vim--ex-confirm (input)
  "Run the Ex command INPUT: what : does with its answer."
  (let ((command input))
    (cond
      ((vim--ex-substitution-p command)
       (condition-case error (vim--substitute command) (error (message "Vim: %s" error))))
      ((string-match-p "^[0-9]+$" command) (goto-line (string-to-number command)) (vim--clamp))
      ;; An empty line does nothing, as in Vim.
      ((string-empty-p (string-trim command)) nil)
      (t (vim--ex-run command)))))

(defun vim--ex-offset (start answer)
  "ANSWER, candidates or (START CANDIDATES) for an argument, for the whole
line, where the argument begins at START."
  (if (numberp (car answer))
      (list (+ start (car answer)) (nth 1 answer))
      (list start answer)))

(defun vim--ex-complete (input)
  "The candidates for the Ex line INPUT, what Tab offers at : -- the names of
the commands while one is being typed, and after it what its argument can
be -- as (START CANDIDATES), START where they go in INPUT."
  (let ((parsed (vim--ex-parse input)))
    (cond
      ((vim--ex-substitution-p (string-trim-left input)) nil)
      ;; Nothing typed yet: every command.
      ((string-empty-p (string-trim-left input)) (list (length input) (vim--ex-names "")))
      ((null parsed) nil)
      ;; The name, and nothing after it yet.
      ((= (nth 3 parsed) (length input))
       (if (and (not (nth 1 parsed)) (string-empty-p (nth 2 parsed))
                (string-suffix-p (car parsed) input))
           (list (- (length input) (length (car parsed))) (vim--ex-names (car parsed)))
           (vim--ex-complete-argument parsed)))
      (t (vim--ex-complete-argument parsed)))))

(defun vim--ex-complete-argument (parsed)
  "The candidates for the argument of the Ex line PARSED, as
`vim--ex-parse' gives it, from where the argument begins; nil for a command
that does not complete its argument."
  (let* ((entry (vim--ex-lookup (car parsed)))
         (complete (and entry (nth 3 entry))))
    (when (and complete (not (eq complete t)))
      (vim--ex-offset (nth 3 parsed) (funcall complete (nth 2 parsed))))))

(defun vim--ex ()
  "Ask for an Ex command, leaving Visual state."
  (when (vim--visual-p)
    (vim--set-state 'normal) (deactivate-mark) (remove-overlays 'vim-selection))
  (minibuffer-read ":" 'vim--ex-confirm 'vim--ex-complete nil))

;; ---------------------------------------------------------------------------
;; What an argument completes to
;; ---------------------------------------------------------------------------
;;
;; Each is called with the argument as typed while : is open, and answers as
;; a prompt's ON-CHANGE does; a name is read in the buffer : was typed for,
;; not in the prompt's.

(defun vim--origin-call (function)
  "Call FUNCTION with no arguments in the buffer : is typed for: the one
before the prompt while the prompt is open, else the current one. Return
what FUNCTION returns."
  (let ((origin (and (boundp '*minibuffer-previous-buffer*) *minibuffer-previous-buffer*)))
    (if (and (stringp origin) (member origin (all-buffer-names)))
        (with-current-buffer origin function)
        (funcall function))))

(defun vim-complete-file (argument &optional directories)
  "The files ARGUMENT can be completed to, read in the working directory of
the buffer : is typed for, as (START NAMES): the names in ARGUMENT's
directory that continue it, from where they begin in ARGUMENT, so that the
strip shows the names alone. Only the directories when DIRECTORIES is not
nil. What :e, :w and :split complete with."
  (let* ((here (vim--origin-call (lambda () (working-directory))))
         (prefix (or (file-name-directory argument) ""))
         (paths (file-name-completions argument here)))
    (when directories
      (setq paths (seq-filter (lambda (path) (string-suffix-p "/" path)) paths)))
    (list (length prefix)
          (mapcar (lambda (path) (substring path (length prefix))) paths))))

(defun vim-complete-directory (argument)
  "The directories ARGUMENT can be completed to, as `vim-complete-file'
gives them: what :cd completes with."
  (vim-complete-file argument t))

(defun vim--buffer-names ()
  "The names of the buffers : can go to: all of them but the prompt's and
the strip's."
  (seq-remove (lambda (name) (member name '("*Minibuffer*" "*Completions*")))
              (all-buffer-names)))

(defun vim-complete-buffer (argument)
  "The buffers whose names ARGUMENT matches, best first: what :b and :bd
complete with."
  (fuzzy-filter argument (vim--buffer-names)))

(defun vim-complete-help (argument)
  "The manual pages ARGUMENT matches, best first, when the manpage module is
loaded: what :help completes with."
  (require 'manpage)
  (cond ((functionp 'manpage--rsedit-candidates) (manpage--rsedit-candidates argument))
        ((functionp 'manpage-candidates) (manpage-candidates argument))))

(defun vim-complete-find (argument)
  "The files :find can open whose path ARGUMENT matches by any part of it,
best first, as paths from the directory :find looks under."
  (fuzzy-filter argument
                (nth 1 (vim--ex-find-index (vim--origin-call (lambda () (vim--ex-find-root)))))))

(defun vim-complete-setting (argument)
  "The settings of `vim-ex-settings' that the last word of ARGUMENT begins,
from where that word begins: what :set completes with."
  (let* ((at (or (string-match "[^ ]*$" argument) (length argument)))
         (word (substring argument at)))
    (list at (seq-filter (lambda (name) (string-prefix-p word name))
                         (mapcar 'car vim-ex-settings)))))

;; ---------------------------------------------------------------------------
;; The commands
;; ---------------------------------------------------------------------------

(defun vim--save-and-quit ()
  "Save in the background, then quit only after success and with no newer edits."
  (let ((name (current-buffer)))
    (save-buffer-async (lambda (ok)
      (when (and ok (not (buffer-modified-p name))) (quit-async))))))

(defun vim--ex-write (argument bang)
  "Save, or with an ARGUMENT write to that file and visit it: :w. BANG
changes nothing."
  (if (string-empty-p argument) (save-buffer-async) (write-file-async argument)))

(defun vim--ex-quit (argument bang)
  "Quit, asking about unsaved work, or without saving after a !, BANG: :q."
  (if bang (quit-without-saving) (quit-async)))

(defun vim--ex-edit (argument bang)
  "Open the file ARGUMENT, or ask for one when it is empty: :e."
  (if (string-empty-p argument) (call-interactively 'find-file) (find-file-async argument)))

(defun vim--call (feature command &rest args)
  "Call COMMAND with ARGS, loading its optional FEATURE on first use."
  (unless (functionp command) (require feature))
  (if (functionp command)
      (apply command args)
      (set-echo-message (format "%s is unavailable (module %s)" command feature))))

(defun vim--ex-explore (argument bang)
  "Open Dired in ARGUMENT or the current buffer's directory."
  (vim--call 'dired 'dired (if (string-empty-p argument) (working-directory) argument)))

(defun vim--ex-ls (argument bang)
  "Show the editor's list of buffers for this tab."
  (vim--call 'buffer-list 'buffer-list))

(defun vim--ex-buffer (argument bang)
  "Go to the buffer ARGUMENT names, or ask for one when it is empty: :b."
  (cond ((string-empty-p argument) (vim--call 'buffer-list 'switch-to-buffer-prompt))
        ((null (switch-to-buffer argument))
         (set-echo-message (concat "No such buffer: " argument)))))

(defun vim--ex-bdelete (argument bang)
  "Kill the buffer ARGUMENT names, or ask for one when it is empty: :bd."
  (if (string-empty-p argument) (call-interactively 'kill-buffer) (kill-buffer argument)))

(defun vim--ex-split (split argument)
  "Split the window with SPLIT, and open the file ARGUMENT in the new one when
it is not empty."
  (funcall split)
  (unless (string-empty-p argument) (find-file-async argument)))

(defun vim--manual-page (name)
  "Resolve NAME as a page first, then as a name in a page's SYNOPSIS."
  (cond ((and (functionp 'manpage--rsedit-index)
              (assoc name (manpage--rsedit-index))) name)
        ((functionp 'manpage-home) (manpage-home name))))

(defun vim--ex-help (argument bang)
  "Show the editor's page for ARGUMENT, or the Vim page with no argument."
  (require 'manpage)
  (let* ((name (if (string-empty-p argument) "vim" argument))
         (page (vim--manual-page name)))
    (cond (page (manpage-rsedit page))
          ((functionp (intern name)) (vim--call 'help 'help-function name))
          ((boundp (intern name)) (vim--call 'help 'help-variable name))
          ((functionp 'manpage-rsedit) (manpage-rsedit name))
          ((functionp 'manpage) (manpage name))
          (t (set-echo-message "No manual reader: the manpage module is not loaded")))))

(defun vim--documentation ()
  "Ask the active language server, or look up the symbol at point."
  (if (and (memq 'lsp-mode (minor-modes)) (functionp 'lsp-hover))
      (lsp-hover)
      (let* ((bounds (bounds-of-thing-at-point 'symbol))
             (page (and bounds (require 'manpage)
                        (vim--manual-page (buffer-substring (car bounds) (cadr bounds))))))
        (if page (manpage-rsedit page) (vim--call 'manpage 'manpage-at-point)))))

(defun vim--ex-find-root ()
  "The directory :find looks under: the root of the buffer's project, when
the project module finds one, or else the working directory."
  (let ((root (if (functionp 'project-root) (project-root) nil)))
    (if (stringp root) root (working-directory))))

(defun vim--ex-find-index (root)
  "The files under ROOT that :find offers, as `file-index' answers: (STATE
PATHS), without what C-x p f leaves out when dired is loaded, or else
without .git and what .gitignore says."
  (file-index root
              (if (boundp 'find-file-recursive-ignore)
                  (mapcar (lambda (name) (concat name "/")) find-file-recursive-ignore)
                  '(".git/"))
              (if (boundp 'find-file-recursive-ignore-files)
                  find-file-recursive-ignore-files
                  '(".gitignore"))
              (if (boundp 'find-file-recursive-limit) find-file-recursive-limit 100000)))

(defun vim--ex-find (argument bang)
  "Open the file ARGUMENT names under the directory :find looks under: that
path, or else the one ARGUMENT matches best by any part of its path."
  (if (string-empty-p argument)
      (set-echo-message "Argument required")
      (let* ((root (vim--ex-find-root))
             (exact (expand-file-name argument root)))
        (if (file-exists-p exact)
            (find-file-async exact)
            (let ((best (car (fuzzy-filter argument (nth 1 (vim--ex-find-index root))))))
              (if best
                  (find-file-async (expand-file-name best root))
                  (set-echo-message (format "Can't find file \"%s\" under %s"
                                            argument root))))))))

(defun vim--ex-cd (argument bang)
  "Make ARGUMENT, or the home directory when it is empty, the working
directory of the editor and of this buffer: :cd."
  (cd (if (string-empty-p argument) "~" argument) t))

(defun vim--ex-lcd (argument bang)
  "Make ARGUMENT, or the home directory when it is empty, this buffer's
working directory alone: :lcd."
  (cd (if (string-empty-p argument) "~" argument)))

(defvar vim-ex-settings
  (list (cons "number" (lambda ()
                         (setq display-line-numbers-type t)
                         (minor-mode-on 'display-line-numbers-mode)))
        (cons "relativenumber" (lambda ()
                                 (setq display-line-numbers-type 'relative)
                                 (minor-mode-on 'display-line-numbers-mode)))
        (cons "nonumber" (lambda () (minor-mode-off 'display-line-numbers-mode)))
        (cons "norelativenumber" (lambda () (setq display-line-numbers-type t)))
        (cons "ignorecase" (lambda () (setq case-fold-search t)))
        (cons "noignorecase" (lambda () (setq case-fold-search nil)))
        (cons "wrapscan" (lambda () (setq vim-search-wrap t)))
        (cons "nowrapscan" (lambda () (setq vim-search-wrap nil))))
  "The settings :set knows, as (NAME . FUNCTION): :set NAME calls FUNCTION
with no arguments, and Tab after :set completes over the names.")

(defun vim--ex-setting (name)
  "The entry of `vim-ex-settings' called NAME, or nil."
  (let ((found nil))
    (dolist (setting vim-ex-settings)
      (when (and (null found) (string= (car setting) name)) (setq found setting)))
    found))

(defun vim--ex-set (argument bang)
  "Apply the settings ARGUMENT names, one or more apart with spaces: :set."
  (if (string-empty-p argument)
      (set-echo-message "Argument required")
      (dolist (name (split-string argument))
        (let ((setting (vim--ex-setting name)))
          (if setting
              (funcall (cdr setting))
              (set-echo-message (concat "Unknown option: " name)))))))

;; In Vim's order, which decides what a start shared by two names means: w is
;; write, and wq has to be typed whole.
(vim-define-ex "write" 1 'vim--ex-write 'vim-complete-file)
(vim-define-ex "wq" 2 (lambda (argument bang) (vim--save-and-quit)))
(vim-define-ex "quit" 1 'vim--ex-quit)
(vim-define-ex "xit" 1 (lambda (argument bang) (vim--save-and-quit)))
(vim-define-ex "edit" 1 'vim--ex-edit 'vim-complete-file)
(vim-define-ex "Explore" 1 'vim--ex-explore 'vim-complete-directory)
(vim-define-ex "buffer" 1 'vim--ex-buffer 'vim-complete-buffer)
(vim-define-ex "ls" 2 'vim--ex-ls)
(vim-define-ex "buffers" 7 'vim--ex-ls)
(vim-define-ex "files" 5 'vim--ex-ls)
(vim-define-ex "bnext" 2 (lambda (argument bang) (vim--call 'buffer-list 'next-buffer)))
(vim-define-ex "bprevious" 2 (lambda (argument bang) (vim--call 'buffer-list 'previous-buffer)))
(vim-define-ex "bdelete" 2 'vim--ex-bdelete 'vim-complete-buffer)
(vim-define-ex "split" 2 (lambda (argument bang) (vim--ex-split 'split-window-below argument))
               'vim-complete-file)
(vim-define-ex "vsplit" 2 (lambda (argument bang) (vim--ex-split 'split-window-right argument))
               'vim-complete-file)
(vim-define-ex "only" 2 (lambda (argument bang) (delete-other-windows)))
(vim-define-ex "close" 3 (lambda (argument bang) (delete-window)))
(vim-define-ex "find" 3 'vim--ex-find 'vim-complete-find)
(vim-define-ex "help" 1 'vim--ex-help 'vim-complete-help)
(vim-define-ex "Man" 3 (lambda (argument bang)
                         (if (string-empty-p argument)
                             (vim--call 'manpage 'manpage-system-prompt)
                             (vim--call 'manpage 'manpage-system argument))) t)
(vim-define-ex "undo" 1 (lambda (argument bang) (undo)))
(vim-define-ex "redo" 3 (lambda (argument bang) (redo)))
(vim-define-ex "set" 2 'vim--ex-set 'vim-complete-setting)
(vim-define-ex "nohlsearch" 3 (lambda (argument bang) (deactivate-mark)))
(vim-define-ex "cd" 2 'vim--ex-cd 'vim-complete-directory)
(vim-define-ex "lcd" 2 'vim--ex-lcd 'vim-complete-directory)
(vim-define-ex "pwd" 2 (lambda (argument bang) (pwd)))
(vim-define-ex "tabnew" 6 'vim--ex-tabnew 'vim-complete-file)
(vim-define-ex "tabclose" 4 (lambda (argument bang) (tab-close)))
(vim-define-ex "tabnext" 4 (lambda (argument bang) (vim--ex-tab argument 1)) t)
(vim-define-ex "tabprevious" 4 (lambda (argument bang) (vim--ex-tab argument -1)) t)

;; ---------------------------------------------------------------------------
;; Tabs
;; ---------------------------------------------------------------------------
;;
;; With the tabs of the core, so that gt and :tabnext work whether or not the
;; tabs module, with its own commands, is loaded.

(defun vim--tab-place ()
  "The place of the selected tab on the bar, from 0."
  (or (seq-position (tab-list) (selected-tab)) 0))

(defun vim--tab-step (count)
  "Select the tab COUNT places after the selected one, round the ends of the
bar, or before it when COUNT is negative; the tab, or nil."
  (let ((tabs (tab-list)))
    (tab-select (nth (mod (+ (vim--tab-place) count) (length tabs)) tabs))))

(defun vim--tab-number (number)
  "Select the tab at place NUMBER on the bar, from 1, as {count}gt does;
nil, saying so, when there is none."
  (let ((tab (and (> number 0) (nth (- number 1) (tab-list)))))
    (if tab
        (tab-select tab)
        (set-echo-message (concat "No tab " (number-to-string number))))))

(defun vim--ex-tab (argument direction)
  "Go DIRECTION, 1 or -1, along the tabs: one tab, or as many as ARGUMENT
says; :tabnext with a number goes to the tab of that number, as in Vim."
  (let ((number (if (string-empty-p argument) nil (string-to-number argument))))
    (cond ((null number) (vim--tab-step direction))
          ((= direction 1) (vim--tab-number number))
          (t (vim--tab-step (- 0 number))))))

(defun vim--ex-tabnew (argument bang)
  "Make a tab, and open the file ARGUMENT in it when there is one: :tabnew."
  (when (and (tab-new) (not (string-empty-p argument)))
    (find-file-async argument)))

;; ---------------------------------------------------------------------------
;; Keys
;; ---------------------------------------------------------------------------

(defconst vim--lsp-bindings
  '(("d" . lsp-find-definition) ("D" . lsp-find-declaration)
    ("r" . lsp-find-references))
  "Additional g commands in buffers with an active language server.")

(defun vim--lsp-keys ()
  "The LSP commands available after g in Normal state."
  (when (and (eq (vim--state) 'normal) (not (buffer-get 'vim-operator))
             (memq 'lsp-mode (minor-modes)))
    (seq-filter (lambda (entry) (functionp (cdr entry))) vim--lsp-bindings)))

(defconst vim--prefix-hints
  '(("g" ("g" . "first line") ("e" . "previous word end")
         ("t" . "next tab") ("T" . "previous tab") ("v" . "reselect")
         ("u" . "lower case") ("U" . "upper case") ("~" . "swap case"))
    ("z" ("a" . fold-toggle) ("c" . fold-close) ("o" . fold-open)
         ("M" . fold-all) ("R" . unfold-all) ("z" . recenter))
    ("Z" ("Z" . "save and quit") ("Q" . quit-without-saving))
    ("C-w" ("s" . split-window-below) ("v" . split-window-right)
           ("w" . other-window) ("o" . delete-other-windows) ("c" . delete-window)
           ("h" . other-window) ("j" . other-window) ("k" . other-window) ("l" . other-window)
           ("C-s" . split-window-below) ("C-v" . split-window-right) ("C-w" . other-window)))
  "Continuations for commands whose second key Vim reads itself.")

(defconst vim--object-hints
  '(("w" . "word") ("W" . "WORD") ("p" . "paragraph")
    ("(" . "parentheses") (")" . "parentheses") ("b" . "parentheses")
    ("[" . "brackets") ("]" . "brackets") ("{" . "braces") ("}" . "braces") ("B" . "braces")
    ("<" . "angles") (">" . "angles") ("\"" . "double quotes") ("'" . "quotes") ("`" . "backticks"))
  "Text objects after i or a.")

(defun vim--operator-keys (operator)
  "The key sequence of OPERATOR, spelled as for define-key."
  (if (= (length operator) 2) (concat "g " (substring operator 1)) operator))

(defun vim--hint-operator (operator)
  "Announce the motions after OPERATOR, including its whole-line form."
  (set-local-keymap 'vim-continuation-map)
  (set-prefix-hint (vim--operator-keys operator)
    (cons (cons (substring operator (- (length operator) 1)) "whole line")
          '(("w" . "word") ("b" . "back word") ("e" . "word end")
            ("i" . "+inner") ("a" . "+around") ("g" . "+go")
            ("$" . "line end") ("0" . "line start") ("^" . "first nonblank")
            ("j" . "down") ("k" . "up") ("h" . "left") ("l" . "right")
            ("G" . "last line") ("%" . "matching bracket")
            ("W" . "WORD") ("B" . "back WORD") ("E" . "WORD end")
            ("f" . "find") ("F" . "find backward") ("t" . "till") ("T" . "till backward")
            ("{" . "previous paragraph") ("}" . "next paragraph")))))

(defun vim--wait-for (key)
  "Read one more key. A literal argument (as in f or r) has no list."
  (buffer-put 'vim-pending key)
  (set-local-keymap 'vim-continuation-map)
  (let ((operator (buffer-get 'vim-operator))
        (entries (if (member key '("i" "a")) vim--object-hints
                     (cdr (assoc key vim--prefix-hints)))))
    (when (string= key "g") (setq entries (append entries (vim--lsp-keys))))
    (when entries
      (set-prefix-hint (if operator (concat (vim--operator-keys operator) " " key) key)
                       entries))))

(defun vim--pending-key (pending key)
  "Finish with KEY the command PENDING, which waits for one more key."
  (buffer-put 'vim-pending nil)
  (let ((count (* (vim--number) (or (buffer-get 'vim-op-count) 1))))
    (cond
      ((string= pending "\"") (buffer-put 'vim-register key))
      ((string= pending "m") (vim--mark-set key) (vim--reset))
      ((member pending '("'" "`"))
       (let ((from (point)) (operation (buffer-get 'vim-operator)))
         (when (vim--mark-jump key (string= pending "`"))
           (when operation
             (let ((to (point))) (goto-char from)
               (vim--apply-range operation (vim--range from (list to nil (string= pending "'")))
                                 (list 'range operation (abs (- to from)) (if (string= pending "'") 'line 'char)))))))
       (vim--reset))
      ((string= pending "q") (vim--macro-start key) (vim--reset))
      ;; The macro plays at once, so the count is cleared first: else its
      ;; first command would take it as well.
      ((string= pending "@") (vim--reset) (vim--macro-call key count))
      ((string= pending "r") (vim--replace key count) (vim--reset))
      ((member pending '("f" "F" "t" "T"))
       (setq vim-last-find (list pending key))
       (if (buffer-get 'vim-operator) (vim--operator-motion pending count key)
           (let ((motion (vim--motion pending count key)))
             (when motion (goto-char (car motion)) (vim--clamp)))
           )
       (vim--reset))
      ((member pending '("i" "a"))
       (let ((range (vim--object key (string= pending "a") count))
             (operation (buffer-get 'vim-operator)))
         (when range
           (if operation
               (vim--apply-range operation range (list 'object operation key (string= pending "a") count))
               (progn
                 (buffer-put 'vim-anchor (car range))
                 (goto-char (max (car range) (- (nth 1 range) 1)))
                 (vim--show-visual)))))
       (vim--reset))
      ((string= pending "g")
       (cond
         ((member key '("g" "e"))
          (if (buffer-get 'vim-operator) (vim--operator-motion (concat "g" key) count)
              (let ((motion (vim--motion (concat "g" key) count)))
                (when motion (goto-char (car motion)) (vim--clamp))
                (vim--reset))))
         ((member key '("U" "u" "~")) (vim--start-operator (concat "g" key)))
         ;; gt the next tab, or the one a count numbers; gT back as many.
         ((string= key "t")
          (let ((typed (buffer-get 'vim-count)))
            (vim--reset)
            (if typed (vim--tab-number typed) (vim--tab-step 1))))
         ((string= key "T") (vim--reset) (vim--tab-step (- 0 count)))
         ((string= key "v")
          (let ((selection (buffer-get 'vim-last-visual)))
            (when selection (buffer-put 'vim-anchor (car selection)) (goto-char (nth 1 selection))
                  (vim--set-state (nth 2 selection)) (vim--show-visual))))
         (t
          (let ((command (cdr (assoc key (vim--lsp-keys)))))
            (vim--reset)
            (when command (funcall command))))))
      ;; The folds' keys, from the `folding' module; any other z recenters.
      ((string= pending "z")
       (let ((fold (cdr (assoc key '(("a" . fold-toggle) ("c" . fold-close) ("o" . fold-open)
                                     ("M" . fold-all) ("R" . unfold-all))))))
         (if fold
             (progn (require 'folding) (funcall fold))
           (recenter)))
       (vim--reset))
      ((string= pending "Z")
       (cond ((string= key "Z") (vim--save-and-quit))
             ((string= key "Q") (quit-without-saving))) (vim--reset))
      ((string= pending "C-w")
       (cond ((member key '("s" "C-s")) (split-window-below))
             ((member key '("v" "C-v")) (split-window-right))
             ((member key '("w" "C-w" "h" "j" "k" "l")) (other-window))
             ((string= key "o") (delete-other-windows))
             ((string= key "c") (delete-window))) (vim--reset)))))

(defun vim--key (key)
  "Run the Normal or Visual state key KEY, reporting an error in the echo
area."
  ;; A leader can itself be the character sought by f or a motion
  ;; after an operator. Restore the ordinary map before a command can
  ;; switch buffers, enter Insert or start another prefix.
  (when (eq (buffer-get 'local-keymap) 'vim-continuation-map)
    (set-local-keymap 'vim-normal-map))
  (condition-case error
      (vim--dispatch key)
    (error (vim--reset) (message "Vim: %s" error))))
(defun vim--dispatch (key)
  "Run the Normal or Visual state key KEY."
  (when (string= key " ") (setq key "<space>"))
  (when (vim--visual-p)
    (buffer-put 'vim-last-visual (list (buffer-get 'vim-anchor) (point) (vim--state))))
  (cond
    ((member key '("<esc>" "C-[" "C-g" "C-c")) (vim-normal-state))
    ((buffer-get 'vim-pending) (vim--pending-key (buffer-get 'vim-pending) key))
    ((and (string-match-p "^[0-9]$" key) (or (not (string= key "0")) (buffer-get 'vim-count))) (vim--digit key))
    ((and (or (buffer-get 'vim-operator) (vim--visual-p)) (member key '("i" "a")))
     (vim--wait-for key))
    ((member key '("g" "z" "Z" "f" "F" "t" "T" "m" "'" "`" "\"" "@" "r" "C-w"))
     (vim--wait-for key))
    ((member key '("/" "?")) (vim--search-prompt key))
    ((buffer-get 'vim-operator)
     (vim--operator-motion key (* (vim--number) (or (buffer-get 'vim-op-count) 1))))
    (t
      (let ((count (vim--number)) (explicit (buffer-get 'vim-count)) (motion nil))
        (cond
          ((member key '("d" "c" "y" ">" "<" "=")) (vim--start-operator key))
          ((string= key "v") (vim--visual 'visual) (vim--reset))
          ((string= key "V") (vim--visual 'visual-line) (vim--reset))
          ((string= key "C-v") (vim--visual 'visual-block) (vim--reset))
          ((and (vim--visual-p) (string= key "o"))
           (let ((anchor (buffer-get 'vim-anchor))) (buffer-put 'vim-anchor (point)) (goto-char anchor)))
          ((string= key "R") (vim--replace-mode count) (vim--reset))
          ((member key '("i" "a" "I" "A" "o" "O")) (vim--insert-command key count) (vim--reset))
          ((member key '("x" "s" "X" "D" "C" "S" "Y"))
           (let* ((at (point)) (operation (cond ((member key '("s" "C" "S")) "c") ((string= key "Y") "y") (t "d")))
                  (range (cond ((vim--visual-p) (vim--visual-range))
                               ((member key '("S" "Y"))
                                (goto-char (vim--bol at)) (next-line (- count 1))
                                (let ((to (point))) (goto-char at) (vim--line-range at to)))
                               ((member key '("D" "C")) (list at (vim--eol at) 'char))
                               ((string= key "X") (list (max (vim--bol at) (- at count)) at 'char))
                               (t (list at (min (vim--eol at) (+ at count)) 'char)))))
             (vim--apply-range operation range (if (vim--visual-p)
                                   (list 'range operation (- (nth 1 range) (car range)) (nth 2 range))
                                   (list 'shortcut key count))))
           (vim--reset))
          ((member key '("p" "P")) (vim--paste key count) (vim--reset))
          ((and (vim--visual-p) (member key '("u" "U")))
           (vim--start-operator (if (string= key "u") "gu" "gU")))
          ((string= key "u") (dotimes (i count) (undo)) (vim--clamp) (vim--reset))
          ((string= key "C-r") (dotimes (i count) (redo)) (vim--clamp) (vim--reset))
          ((string= key ".") (vim--repeat count explicit))
          ((string= key "J") (vim--join count) (vim--reset))
          ((string= key "~")
           (let ((range (if (vim--visual-p) (vim--visual-range)
                           (list (point) (min (vim--eol (point)) (+ (point) count)) 'char))))
             (vim--apply-range "~" range (list 'range "~" (- (nth 1 range) (car range)) 'char)))
           (vim--reset))
          ((member key '("n" "N"))
           (vim--search-next (* vim-search-direction (if (string= key "n") 1 -1)) count)
           (vim--clamp) (vim--reset))
          ((member key '("*" "#")) (vim--search-word key count) (vim--clamp) (vim--reset))
          ((string= key ":") (vim--reset) (vim--ex))
          ((string= key "q")
           (if vim-recording-register (vim--macro-stop) (vim--wait-for "q")))
          ((member key '("C-d" "C-u" "C-f" "C-b"))
           (next-line (* count (if (member key '("C-u" "C-b")) -1 1)
                         (if (member key '("C-f" "C-b")) (max 1 (- frame-height 2))
                             (max 1 (floor (/ frame-height 2))))))
           (vim--clamp) (vim--reset))
          ((string= key "C-e") (scroll-up-command count) (vim--reset))
          ((string= key "C-y") (scroll-down-command count) (vim--reset))
          ((string= key "K") (vim--reset) (vim--documentation))
          (t (setq motion (vim--motion key count))
             (when motion (goto-char (car motion)) (vim--clamp) (vim--show-visual))
             (vim--reset)))))))

;; ---------------------------------------------------------------------------
;; Replace state, and :s
;; ---------------------------------------------------------------------------
;;
;; Replace state records its change as Insert state does.

(defun vim--replace-mode (count)
  "Enter Replace state, for R."
  (when (not (buffer-read-only-p))
    (vim--begin-insert (list 'replace-mode count))
    (buffer-put 'vim-replace-stack nil)
    (vim--set-state 'replace)))
(defun vim--replace-key (key)
  "Type KEY in Replace state: overwrite a character, give one back for
Backspace, or leave."
  (cond
    ((member key '("<esc>" "C-[" "C-c")) (vim-normal-state))
    ((member key '("<backspace>" "C-h"))
     (let ((stack (buffer-get 'vim-replace-stack)))
       (when stack
         (let* ((item (car stack)) (at (car item)))
           (delete-region at (+ at (nth 2 item))) (goto-char at) (insert (nth 1 item))
           (goto-char at) (buffer-put 'vim-replace-stack (cdr stack))))))
    ((member key '("<left>" "<right>" "<up>" "<down>"))
     (buffer-put 'vim-replace-stack nil)
     (cond ((string= key "<left>") (backward-char)) ((string= key "<right>") (forward-char))
           ((string= key "<up>") (previous-line)) (t (next-line))))
    (t
     (let* ((at (point)) (text (if (string= key "<ret>") "\n" key))
            (old (if (and (< at (vim--eol at)) (not (string= text "\n"))) (vim--char at) "")))
       (when (not (string-empty-p old)) (delete-region at (+ at 1)))
       (goto-char at) (insert text)
       (buffer-put 'vim-replace-stack (cons (list at old (length text)) (buffer-get 'vim-replace-stack)))))))

(defun vim--regexp-quote (text)
  "TEXT with every character a regular expression gives a meaning to escaped."
  (let ((answer ""))
    (dotimes (i (length text))
      (let ((c (substring text i (+ i 1))))
        (setq answer (concat answer (if (member c '("\\" "." "+" "*" "?" "(" ")" "[" "]" "{" "}" "^" "$" "|")) "\\" "") c))))
    answer))
(defun vim--ex-field (text start delimiter &optional replacement)
  "The field of TEXT from START to the next DELIMITER, as (FIELD NEXT), or
nil when no DELIMITER ends it; with REPLACEMENT, the rest of TEXT then."
  (let ((at start) (field "") (finished nil))
    (while (and (< at (length text)) (not finished))
      (let ((c (substring text at (+ at 1))))
        (cond ((string= c delimiter) (setq finished t))
              ((and (string= c "\\") (< (+ at 1) (length text)))
               (setq at (+ at 1))
               (let ((next (substring text at (+ at 1))))
                 (setq field (concat field (if (string= next delimiter) "" "\\") next))))
              (t (setq field (concat field c)))))
      (setq at (+ at 1)))
    (if (or finished replacement) (list field at) nil)))
(defun vim--expand-replacement (replacement subject)
  "REPLACEMENT with &, \\1 to \\9, \\t, \\n and \\r expanded from the last
match in SUBJECT."
  (let ((at 0) (answer ""))
    (while (< at (length replacement))
      (let ((c (substring replacement at (+ at 1))))
        (cond ((string= c "&") (setq answer (concat answer (or (match-string 0 subject) ""))))
              ((and (string= c "\\") (< (+ at 1) (length replacement)))
               (setq at (+ at 1))
               (let ((next (substring replacement at (+ at 1))))
                 (setq answer (concat answer
                   (cond ((string-match-p "^[0-9]$" next) (or (match-string (string-to-number next) subject) ""))
                         ((member next '("n" "r")) "\n") ((string= next "t") "\t") (t next))))))
              (t (setq answer (concat answer c)))))
      (setq at (+ at 1)))
    answer))
(defun vim--substitute (input)
  "Run the substitution INPUT -- :s, :%s, :N,Ms or :'<,'>s -- on the lines it
names."
  (let ((at 0) (start (vim--bol (point))) (end (vim--line-end (point))) (range nil))
    (cond
      ((string-prefix-p "%s" input) (setq at 1 start 0 end (point-max)))
      ((string-prefix-p "'<,'>s" input)
       (setq at 5 range (buffer-get 'vim-last-visual))
       (when range (setq start (vim--bol (car range)) end (vim--line-end (nth 1 range)))))
      ((string-match "^([0-9]+)(,([0-9]+))?s" input)
       (let* ((first (string-to-number (match-string 1 input)))
              (last (if (match-string 3 input) (string-to-number (match-string 3 input)) first))
              (saved (point)) (next (- (match-end 0) 1)))
         (goto-line first) (setq start (vim--bol (point)))
         (goto-line last) (setq end (vim--line-end (point)))
         (goto-char saved) (setq at next))))
    (when (and (< (+ at 1) (length input)) (string= (substring input at (+ at 1)) "s"))
      (let* ((delimiter (substring input (+ at 1) (+ at 2)))
             (pattern-field (vim--ex-field input (+ at 2) delimiter)))
        (when (not pattern-field) (error "Missing search delimiter"))
        (let* ((replacement-field (vim--ex-field input (nth 1 pattern-field) delimiter t))
               (pattern (if (string-empty-p (car pattern-field)) vim-search-pattern (car pattern-field)))
               (replacement (car replacement-field))
               (flags (substring input (nth 1 replacement-field)))
               (saved-case case-fold-search) (changes nil) (last-line nil))
          (when (not pattern) (error "No previous search pattern"))
          (when (not (string-match-p "^[giI]*$" flags)) (error "Supported substitution flags: g, i, I"))
          (when (buffer-read-only-p) (error "Buffer is read-only"))
          (setq vim-search-pattern pattern vim-search-regexp t)
          (unwind-protect
              (progn
                (when (string-match-p "i" flags) (setq case-fold-search t))
                (when (string-match-p "I" flags) (setq case-fold-search nil))
                (let ((scan (scan-buffer pattern t 1000000)))
                  (when (car scan) (error "Too many matches"))
                  (dolist (entry (nth 1 scan))
                    (let ((from (nth 4 entry)) (to (+ (nth 4 entry) (- (nth 7 entry) (nth 6 entry)))))
                      (when (and (>= from start) (< from end) (<= to end)
                                 (or (string-match-p "g" flags) (not (equal last-line (nth 2 entry)))))
                        ;; The match data is this match's until expanded.
                        (string-match (if case-fold-search (concat "(?i)" pattern) pattern)
                                      (nth 5 entry) (nth 6 entry))
                        (setq changes (cons (list from to (vim--expand-replacement replacement (nth 5 entry))) changes))
                        (setq last-line (nth 2 entry)))))))
            (setq case-fold-search saved-case))
          (dolist (change changes)
            (delete-region (car change) (nth 1 change)) (goto-char (car change)) (insert (nth 2 change)))
          (vim--clamp)
          (message "%s substitutions" (length changes))
          t)))))

;; ---------------------------------------------------------------------------
;; Keymaps and hooks
;; ---------------------------------------------------------------------------

(make-mode 'vim-normal-map)
(make-mode 'vim-continuation-map)
(define-key 'vim-continuation-map "<char>" 'vim--key)
(make-mode 'vim-insert-map)
(make-mode 'vim-replace-map)
(define-key 'vim-normal-map "<char>" 'vim--key)
(define-key 'vim-insert-map "<char>" 'self-insert)
(define-key 'vim-replace-map "<char>" 'vim--replace-key)
;; The Normal character handler leaves printable prefixes free. Replace
;; takes every printable key literally.
(let ((keys " !\"#$%&'()*+,-./0123456789:;<=>?@ABCDEFGHIJKLMNOPQRSTUVWXYZ[\\]^_`abcdefghijklmnopqrstuvwxyz{|}~"))
  (dotimes (i (length keys))
    (let* ((key (substring keys i (+ i 1))) (spelling (if (string= key " ") "<space>" key)))
      (define-key 'vim-replace-map spelling (list 'vim--replace-key key)))))
(dolist (key '("<esc>" "<ret>" "<backspace>" "<left>" "<right>" "<up>" "<down>"
               "C-[" "C-g" "C-c" "C-r" "C-v" "C-w" "C-d" "C-u" "C-f" "C-b" "C-e" "C-y"))
  (define-key 'vim-normal-map key (list 'vim--key key))
  (define-key 'vim-continuation-map key (list 'vim--key key)))
(dolist (key '("<esc>" "C-[" "C-c" "<backspace>" "C-h" "<ret>" "<left>" "<right>" "<up>" "<down>"))
  (define-key 'vim-replace-map key (list 'vim--replace-key key)))
;; Vim's other key for C-v; the global C-q would type text in Normal state.
(define-key 'vim-normal-map "C-q" '(vim--key "C-v"))
(define-key 'vim-continuation-map "C-q" '(vim--key "C-v"))
;; The keys made for moving and deleting, as the Vim keys that do the same.
(dolist (pair '(("<home>" "0") ("<end>" "$") ("<delete>" "x") ("<prior>" "C-b") ("<next>" "C-f")))
  (define-key 'vim-normal-map (car pair) (list 'vim--key (cadr pair)))
  (define-key 'vim-continuation-map (car pair) (list 'vim--key (cadr pair))))
(dolist (key '("<esc>" "C-[" "C-c")) (define-key 'vim-insert-map key 'vim-normal-state))
(define-key 'vim-insert-map "C-w" 'backward-kill-word)
(define-key 'vim-insert-map "C-h" 'delete-backward-char)
(define-key 'vim-insert-map "C-u" '(delete-region (vim--bol (point)) (point)))
(make-keymap 'vim-leader-map)
(defvar vim--installed-leader nil
  "The path to detach when vim-leader-key changes.")
(defun vim-set-leader (key)
  "Put vim-leader-map under KEY in Normal and Visual state. nil detaches it.
Use define-map-key to add commands, and define-prefix for submaps."
  (unless (equal key vim--installed-leader)
    (when key (define-mode-prefix 'vim-normal-map key 'vim-leader-map))
    (when vim--installed-leader (define-mode-prefix 'vim-normal-map vim--installed-leader nil))
    (setq vim--installed-leader key))
  (setq vim-leader-key key))
(vim-set-leader vim-leader-key)

;; A sparse map lets the major mode keep Return, q, its prefixes and all
;; its other actions. The forms delay looking up optional commands.
(dolist (row '((vim-list-map next-line previous-line)
               (vim-buffer-list-map next-line previous-line)
               (vim-git-map git-next git-previous)
               (vim-log-map git-next git-previous)
               (vim-results-map spyglass-next spyglass-previous)
               (vim-diff-map diff-hunk-next diff-hunk-prev)
               (vim-theme-map (progn (next-line) (theme-list-preview))
                              (progn (previous-line) (theme-list-preview)))
               (vim-findings-map findings-list-next findings-list-previous)
               (vim-compilation-map compilation-next compilation-previous)
               (vim-dashboard-map spyglass-dashboard-next spyglass-dashboard-previous)))
  (let ((map (car row)) (down (nth 1 row)) (up (nth 2 row)))
    (make-mode map)
    (define-key map ":" '(vim--key ":"))
    (define-key map "K" '(vim--key "K"))
    (define-key map "j" (if (symbolp down) (list down) down))
    (define-key map "k" (if (symbolp up) (list up) up))))
(define-key 'vim-buffer-list-map "J" '(buffer-list-jump))
(define-key 'vim-git-map "C-k" '(git-discard))
(define-key 'vim-diff-map "C-k" '(diff-hunk-kill))

;; Vim's own, which run only in the buffers where it is on.
(add-hook 'vim-mode "minor-mode-hook" 'vim--toggled)
(add-hook 'vim-mode "pre-command-hook" 'vim--pre-command)
(add-hook 'vim-mode "post-command-hook" 'vim--post-command)
;; Every buffer's, for the automatic rules.
(add-hook nil "after-change-major-mode-hook" 'vim--after-major-mode)
(add-hook nil "after-set-visited-file-name-hook" 'vim--apply-policy)
(log "End of vim.lisp")
(provide 'vim)
