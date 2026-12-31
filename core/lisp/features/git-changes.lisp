;;; git-changes --- what a file has different from the last commit, as you type.
;;;
;;; In a file of a repository the margin says which lines are new, which are
;;; changed, and where some are gone. `git-changes-next' and
;;; `git-changes-previous' go to them, `git-changes-show' shows what was there
;;; before, `git-changes-revert' puts it back, and `git-changes-stage' stages
;;; one change by itself.
;;;
;;; User manual: the `git-changes' page.
;;; Design: `doc/architettura-editor.typ, <mod-git-changes>`.

(require 'commands)
(require 'debug)
(require 'diff)
(require 'compare)
(require 'git)
(require 'git-diff)

(defvar git-changes-since "HEAD"
  "What the margin compares the lines of a file with: \"HEAD\", the last commit,
or \"\", what is staged, for only what is not to have a sign.
`git-changes-set-since' has the files of one repository compared with any other
commit.")

(defvar git-changes-signs '("+" "~" "-")
  "The signs in the margin beside new lines, beside changed ones, and beside the
line after some that are gone: three strings of a character each.

Example:
  (setq git-changes-signs '(\"┃\" \"┃\" \"▔\"))")

(defvar git-changes-repeat-keys
  '(("n" . git-changes-next) ("p" . git-changes-previous) ("h" . git-changes-show))
  "The keys that are commands by themselves after one of the commands that go to
a change or do something with one, until any other key is pressed: a list of
(KEY . COMMAND), or nil for none.

Example:
  (setq git-changes-repeat-keys
        (append git-changes-repeat-keys '((\"k\" . git-changes-revert)
                                          (\"s\" . git-changes-stage))))")

;; ---------------------------------------------------------------------------
;; What a file is compared with
;; ---------------------------------------------------------------------------
;;
;; What is kept of a buffer, under git-changes, is a hash table. :root and :path
;; say which file of which repository it has. :base is the text it is compared
;; with, and :hash the one git keeps it under; :why says why there is none.
;; :stale says that git is to be asked again which it is, and :asking is the
;; number of the question it has not answered yet; :waiting, the commands given
;; meanwhile. :blocks, a vector, is what `compare-texts' last gave; :tick, what
;; `buffer-modified-tick' was then, or nil when the signs are not there; and
;; :slow, whether it took long. :shown is t when every change has what was there
;; before over it, or a list with a line of :base for each that does. :column is
;; whether the buffer had a column for signs already.

;; What the files of a repository are compared with, by its directory, where
;; `git-changes-set-since' has said.
(setq git-changes--sinces (make-hash-table :test 'equal))

;; Whether git is to be asked in a moment, and how many times it has been.
(setq git-changes--soon nil git-changes--asked 0)

(defconst git-changes--untracked "Git does not track this file"
  "What is said of a file git has no text of.")

(defun git-changes--state (&optional buffer)
  "Return what is kept of the changes of BUFFER, the current one by default, or
nil."
  (buffer-get 'git-changes (or buffer (current-buffer))))

(defun git-changes--since (root)
  "Return what the files of the repository at ROOT are compared with."
  (gethash root git-changes--sinces git-changes-since))

(defun git-changes--since-said (state)
  "Return since when a message says that the file of STATE has changed."
  (let ((since (git-changes--since (gethash :root state))))
    (if (or (equal since "") (gethash :new state)) "it was staged" since)))

(defun git-changes--file ()
  "Return (ROOT PATH) for the file of the current buffer when git may have a text
to compare it with: one of a repository on this machine that is neither a link
nor a file of git's own. Return nil for any other."
  (let* ((file (buffer-file-name))
         (root (when (and file (not (file-remote-p file)))
                 (git-root (file-name-directory file))))
         (path (when root (file-relative-name file root)))
         (there (when path (file-attributes file))))
    (unless (or (null path) (string-prefix-p ".git/" path) (string-search "\n" path)
                (and (eq (car there) 'ok) (eq (cdr (assq 'type (nth 1 there))) 'link)))
      (list root path))))

(defun git-changes--in (state function)
  "Call FUNCTION in the buffer STATE is kept of, if it is still there."
  (let ((buffer (seq-find (lambda (name) (eq (git-changes--state name) state))
                          (all-buffer-names))))
    (when buffer (with-current-buffer buffer function))))

(defun git-changes--on-screen ()
  "Return the buffers in the windows whose changes are followed."
  (seq-filter 'git-changes--state (delete-dups (mapcar 'window-buffer (window-list)))))

(defun git-changes--ask ()
  "Ask git in a moment which text the files on the screen are compared with,
where it may be another by now: once for all those of a repository."
  (unless git-changes--soon
    (setq git-changes--soon t)
    (git--later
     (lambda ()
       (setq git-changes--soon nil)
       (let ((roots (make-hash-table :test 'equal)))
         (dolist (buffer (git-changes--on-screen))
           (let* ((state (git-changes--state buffer)) (root (gethash :root state)))
             (when (gethash :stale state)
               (puthash root (cons state (gethash root roots)) roots))))
         (maphash 'git-changes--ask-about roots))))))

(defun git-changes--ask-about (root states)
  "Ask git which text the files of STATES, all of the repository at ROOT, are
compared with: that of the commit or, for one it does not have, what is staged.
Of each it is known then whether it is :new since the commit, and whether it is
:gone from the index, for the next commit to leave out."
  (let* ((since (git-changes--since root)) (named (not (member since '("" "HEAD"))))
         (question (setq git-changes--asked (+ git-changes--asked 1)))
         (names (mapcan (lambda (state)
                          (let ((path (gethash :path state)))
                            (list (concat since ":" path) (concat ":" path)
                                  ;; Those of a file in conflict.
                                  (concat ":2:" path) (concat ":3:" path))))
                        states)))
    (dolist (state states)
      (puthash :stale nil state)
      (puthash :asking question state))
    (git--start
     root '("cat-file" "--batch-check")
     (lambda (code output errors)
       ;; A line for each name, in order, with the hash of what it names or
       ;; the word missing. A directory of that name is no file.
       (let* ((hashes (mapcar (lambda (line)
                                (when (string-match "^([0-9a-f]+) (?:blob|commit) [0-9]+$" line)
                                  (match-string 1 line)))
                              (split-string output "\n")))
              (why (cond ((not (equal code 0))
                          (or (car (last errors)) "Git does not say what this file was"))
                         ((and named (null (car hashes)))
                          (format "%s names no commit here" since)))))
         (setq hashes (cdr hashes))
         (dolist (state states)
           (let ((then (nth 0 hashes)) (staged (nth 1 hashes))
                 (conflict (or (nth 2 hashes) (nth 3 hashes))))
             (puthash :new (and (null then) staged t) state)
             (puthash :gone (not (or staged conflict)) state)
             (git-changes--answered state question (unless why (or then staged))
                                    (cond (why) (conflict git-diff--in-conflict)
                                          (t git-changes--untracked))))
           (setq hashes (nthcdr 4 hashes)))))
     :input (string-join (append (cons (concat (if named since "HEAD") "^{commit}") names)
                                 '(""))
                         "\n"))))

(defun git-changes--answered (state question hash why)
  "Compare the buffer of STATE with the text git keeps under HASH, which is its
answer to QUESTION; or, when it is nil, with none, which WHY says why."
  (let ((settle (lambda (hash text why)
                  ;; It may have been asked again since.
                  (when (equal (gethash :asking state) question)
                    (git-changes--settle state hash text why)))))
    (cond ((null hash) (funcall settle nil nil why))
          ((and (gethash :base state) (equal (gethash :hash state) hash))
           (funcall settle hash (gethash :base state) nil))
          (t (git-diff--read-version (list (gethash :root state) hash (gethash :path state))
                                     (lambda (text) (funcall settle hash text nil))
                                     (lambda (why) (funcall settle nil nil why)))))))

(defun git-changes--settle (state hash text why)
  "Have the buffer of STATE compared with TEXT, which git keeps under HASH, or
with none, which WHY says why; and do what was asked for meanwhile."
  (let ((waiting (gethash :waiting state)))
    (unless (and text (equal hash (gethash :hash state))) (puthash :tick nil state))
    (puthash :hash hash state)
    (puthash :base text state)
    (puthash :why why state)
    (puthash :asking nil state)
    (puthash :waiting nil state)
    (git-changes--in
     state
     (lambda ()
       (git-changes--up-to-date state)
       (when (equal (window-buffer) (current-buffer))
         (dolist (command waiting)
           ;; Not when something else has been done since: point would jump.
           (when git-changes--going-on (git-changes--do (car command) (cdr command)))))))))

;; ---------------------------------------------------------------------------
;; The signs
;; ---------------------------------------------------------------------------

;; What waits for a pause, to compare again a buffer that takes long.
(setq git-changes--pause nil)

(defun git-changes--up-to-date (state)
  "Compare the current buffer again with the text STATE has, and mark what is
different, unless nothing has changed since."
  (unless (equal (gethash :tick state) (buffer-modified-tick))
    (let ((began (float-time)) (base (gethash :base state)))
      (puthash :blocks
               (if (null base) []
                 (save-restriction
                   (widen)
                   (apply 'vector
                          (compare-texts base (list (current-buffer) (point-min) (point-max))))))
               state)
      (git-changes--draw state)
      (puthash :tick (buffer-modified-tick) state)
      (puthash :slow (> (- (float-time) began) compare--slow) state))))

(defun git-changes--clear ()
  "Take the signs out of the margin of the current buffer, and what was there
before off its changes."
  (remove-overlays 'git-changes)
  (clear-virtual-text 'git-changes))

(defconst git-changes--most 30000
  "How many changes of a file have a sign: what draws them has only so long, as
it has for the old text of the first few thousand, and their words.")

(defun git-changes--draw (state)
  "Put the signs of STATE in the margin of the current buffer, unless it is being
compared side by side, which has signs of its own."
  (git-changes--clear)
  (unless (minor-mode-p 'compare-mode)
    (save-restriction
      (widen)
      (let ((count 0))
        (catch 'enough
          (mapc (lambda (block)
                  (git-changes--sign block)
                  (when (and (< count 4000) (git-changes--shown-p state block))
                    (git-changes--draw-old state block (< count diff--refine-limit)))
                  (setq count (+ count 1))
                  (when (= count git-changes--most) (throw 'enough nil)))
                (gethash :blocks state)))))))

(defun git-changes--sign (block)
  "Put the sign of BLOCK beside its lines or, when they are gone, beside the one
after them, or the last one when they were at the end."
  (let* ((start (nth 2 block)) (end (nth 3 block)) (last (point-max))
         (kind (cond ((= (nth 5 block) 0) 0) ((> (nth 7 block) 0) 1) (t 2)))
         (sign (list (nth kind git-changes-signs)
                     (nth kind '(diff-added diff-changed diff-removed)))))
    (cond ((< start end) (make-overlay start end nil 0 'git-changes :sign sign))
          ((< start last) (make-overlay start (+ start 1) nil 0 'git-changes :sign sign))
          ((> last 0) (make-overlay (- last 1) last nil 0 'git-changes :sign sign)))))

(defun git-changes--edited (buffer key)
  "Mark again what is different in BUFFER, watched under KEY, which has changed:
now, or at the first pause when that takes long, or once it is on the screen."
  (let ((state (git-changes--state buffer)))
    (when state
      (with-current-buffer buffer
        (lambda ()
          (track-changes-begin key 'git-changes--edited)
          (cond ((or (null (gethash :base state)) (minor-mode-p 'compare-mode)
                     (not (member buffer (git-changes--on-screen)))))
                ((not (gethash :slow state)) (git-changes--up-to-date state))
                ((null git-changes--pause)
                 (setq git-changes--pause
                       (run-with-idle-timer 0.3 nil (lambda ()
                                                      (setq git-changes--pause nil)
                                                      (git-changes--look)))))))))))

(defun git-changes--look (&rest ignored)
  "Bring up to date the signs of the files on the screen."
  (dolist (buffer (git-changes--on-screen))
    (let ((state (git-changes--state buffer)))
      (cond ((gethash :stale state) (git-changes--ask))
            ((not (minor-mode-p 'compare-mode buffer))
             (with-current-buffer buffer (lambda () (git-changes--up-to-date state))))))))

(defun git-changes--outdated (&optional root)
  "Ask git again what the files of the repository at ROOT, or of every one, are
compared with: now those on the screen, and the others as they are shown."
  (dolist (buffer (all-buffer-names))
    (let ((state (git-changes--state buffer)))
      (when (and state (or (null root) (equal (gethash :root state) root)))
        (puthash :stale t state))))
  (git-changes--look))

;; ---------------------------------------------------------------------------
;; What was there before
;; ---------------------------------------------------------------------------

(defun git-changes--shown-p (state block)
  "Whether what was there before is shown over BLOCK in STATE."
  (let ((shown (gethash :shown state)) (from (nth 4 block)) (count (nth 5 block)))
    (and (> count 0)
         (or (eq shown t)
             (seq-find (lambda (line) (and (>= line from) (< line (+ from count)))) shown)))))

(defun git-changes--old (state block first last)
  "Return the lines BLOCK has in the text STATE has, from FIRST up to LAST, which
is left out: both counted from 0, no further than it has."
  (let* ((rows (split-string (substring (gethash :base state) (nth 0 block) (nth 1 block)) "\n"))
         (last (min last (nth 5 block))))
    (if (>= first last) ""
      (concat (string-join (take (- last first) (nthcdr first rows)) "\n")
              ;; After the last newline there is one row more.
              (if (nthcdr last rows) "\n" "")))))

(defun git-changes--draw-old (state block words)
  "Show over BLOCK what was there before, on rows that are not in the buffer, as
many as leave room for what is there now; and with WORDS mark those that are
new."
  (let* ((start (nth 2 block)) (new (buffer-substring start (nth 3 block)))
         (old (git-changes--old state block 0 (nth 5 block)))
         (rows (split-string (string-remove-suffix "\n" old) "\n"))
         (most (max 5 (floor (/ frame-height 2)))) (more (- (length rows) most)))
    (make-virtual-text
     start
     (string-join (if (<= more 0) rows
                    (append (take most rows)
                            (list (format "... %d more: M-x git-compare-file shows them" more))))
                  "\n")
     'diff-removed 0 'git-changes
     ;; After a last line with no newline there is none to be above of.
     :rows (if (and (= start (point-max)) (> start 0) (not (equal (char-before start) 10)))
               'below
             'above))
    (when (and words diff-refine (not (equal new "")))
      (dolist (span (nth 1 (diff--words old new nil)))
        (make-overlay (+ start (nth 0 span)) (+ start (nth 1 span))
                      'diff-refine-added 1 'git-changes)))))

;; ---------------------------------------------------------------------------
;; Turning it on and off
;; ---------------------------------------------------------------------------

(defun git-changes--begin ()
  "Begin to follow the changes of the current buffer, or go on after a new major
mode, when git may have a text of its file."
  (let ((file (git-changes--file)) (state (or (git-changes--state) (make-hash-table))))
    (when file
      (unless (gethash :root state) (puthash :column (buffer-get 'sign-column) state))
      (unless (equal file (list (gethash :root state) (gethash :path state)))
        (puthash :root (nth 0 file) state)
        (puthash :path (nth 1 file) state)
        (puthash :hash nil state)
        (puthash :base nil state)
        (puthash :shown nil state))
      (puthash :stale t state)
      (puthash :tick nil state)
      (buffer-put 'git-changes state)
      (buffer-put 'sign-column t)
      (track-changes-begin 'git-changes 'git-changes--edited)
      (git-changes--look))))

(defun git-changes--end ()
  "Follow the changes of the current buffer no longer."
  (let ((state (git-changes--state)))
    (when state
      (buffer-put 'git-changes nil)
      (buffer-put 'sign-column (gethash :column state))
      (track-changes-end 'git-changes)
      (git-changes--clear))))

(defun git-changes--turned ()
  "Begin or end following the changes of the current buffer, as git-changes-mode
is on there or not."
  (if (minor-mode-p 'git-changes-mode) (git-changes--begin) (git-changes--end)))

(defun git-changes--turn-on ()
  "Turn git-changes-mode on in the current buffer when git may have a text of its
file."
  (when (and (git-changes--file) (executable-find git-program))
    (minor-mode-on 'git-changes-mode)))

(defun git-changes--another-file ()
  "Follow the changes of the file the current buffer has now, in place of that it
had."
  (git-changes--end)
  (cond ((minor-mode-p 'git-changes-mode) (git-changes--begin))
        (global-git-changes-mode (git-changes--turn-on))))

(defun git-changes--mode-gone ()
  "Follow no longer a buffer whose new major mode has taken git-changes-mode
away, and nothing has given it back."
  (unless (minor-mode-p 'git-changes-mode) (git-changes--end)))

(defun git-changes--compared ()
  "Leave the margin of the current buffer to a comparison side by side, or have
it back after one."
  (let ((state (git-changes--state)))
    (when state
      (puthash :tick nil state)
      (if (minor-mode-p 'compare-mode) (git-changes--clear) (git-changes--look)))))

(defun git-changes--reverted ()
  "Mark again the current buffer, which has read its file again: that takes
everything off the text, and the commit may be another too."
  (let ((state (git-changes--state)))
    (when state
      (puthash :tick nil state)
      (puthash :stale t state)
      (git-changes--look))))

(define-minor-mode git-changes-mode nil
  "Mark in the margin of this buffer, as you type, which lines of its file are
not those of the last commit: + beside new ones, ~ beside changed ones, and -
beside the line after some that are gone. On from the start in the files of a
repository, unless `global-git-changes-mode' is turned off.

Example:
  (git-changes-mode -1)"
  (when (and (minor-mode-p 'git-changes-mode) (null (git-changes--state)))
    (git-changes--refused)))

(add-hook 'git-changes-mode "minor-mode-hook" 'git-changes--turned)
(add-hook 'compare-mode "minor-mode-hook" 'git-changes--compared)
(add-hook 'git-changes-mode "after-revert-hook" 'git-changes--reverted)
(add-hook nil "after-set-visited-file-name-hook" 'git-changes--another-file)
(add-hook nil "window-buffer-change-functions" 'git-changes--look)
(add-hook nil "after-select-tab-hook" 'git-changes--look)
(git--on-outdated 'git-changes--outdated)

(define-globalized-minor-mode global-git-changes-mode git-changes-mode git-changes--turn-on
  "Turn `git-changes-mode' on in every buffer that visits a file of a repository,
or off in all of them. The buffers to come follow; with no argument, the other
way from how it is. On unless turned off." t)

;; After what turns the mode on again, which is on this hook too.
(add-hook nil "after-change-major-mode-hook" 'git-changes--mode-gone)

;; ---------------------------------------------------------------------------
;; Commands, and the keys that go on from them
;; ---------------------------------------------------------------------------

;; Whether no other command has been given since one of these: only then does
;; point move once git has answered, or are the keys offered again.
(setq git-changes--going-on nil)

(defun git-changes--command-given ()
  "Know when a command that is not one of those that go on from each other is
given."
  (unless (or (assq this-command git-changes--key-words)
              (rassq this-command git-changes-repeat-keys))
    (setq git-changes--going-on nil)
    (remove-hook nil "pre-command-hook" 'git-changes--command-given)))

(defconst git-changes--key-words
  '((git-changes-next . "next") (git-changes-previous . "previous")
    (git-changes-show . "old text") (git-changes-revert . "put it back")
    (git-changes-stage . "stage"))
  "What a message says each of the commands does.")

(defun git-changes--say (text)
  "Say TEXT, and offer the keys that go on from here, which it names."
  (let ((keys (mapconcat (lambda (binding)
                           (format "%s %s" (car binding)
                                   (or (cdr (assq (cdr binding) git-changes--key-words))
                                       (cdr binding))))
                         git-changes-repeat-keys ", ")))
    (unless (and git-changes-repeat-keys git-changes--going-on
                 (set-transient-keymap git-changes-repeat-keys (format "%s  (%s)" text keys)
                                       'release))
      (message "%s" text))))

(defun git-changes--refused ()
  "Say why the changes of the current buffer are not followed."
  (cond ((null (git-diff--here)))
        ((git-changes--file)
         (message "git-changes-mode is off here: M-x git-changes-mode turns it on"))
        (t (message "Git has no text to compare this one with"))))

(defun git-changes--go-on ()
  "Offer the keys that go on from here until another command is given."
  (setq git-changes--going-on t)
  (add-hook nil "pre-command-hook" 'git-changes--command-given))

(defun git-changes--start-command (command &optional otherwise)
  "Call COMMAND or OTHERWISE as `git-changes--do' does, for a command just given."
  (git-changes--go-on)
  (git-changes--do command otherwise))

(defun git-changes--do (command otherwise)
  "Call COMMAND with what is kept of the current buffer once it is compared as it
is now, which waits for git when it has not answered yet. When git has no text to
compare it with, call OTHERWISE, or say why when that is nil."
  (let* ((state (git-changes--state)) (why (when state (gethash :why state))))
    (cond
     ((null state) (git-changes--refused))
     ((or (gethash :stale state) (gethash :asking state))
      (puthash :waiting (append (gethash :waiting state) (list (cons command otherwise)))
               state)
      (git-changes--look)
      ;; The keys are offered at once: one pressed meanwhile would be typed.
      (git-changes--say "Git is asked what has changed"))
     ((and why otherwise) (funcall otherwise state))
     (why (message "%s" why))
     (t (git-changes--up-to-date state)
        (funcall command state)))))

(defun git-changes--at (state &optional position)
  "Return the index of the change in STATE that POSITION, point when it is not
given, is at, or nil: one whose lines are gone is at the line that has its sign."
  (let* ((blocks (gethash :blocks state)) (last (- (length blocks) 1)))
    (save-restriction
      (widen)
      (let ((line (line-number-at-pos (or position (point)))))
        (or (compare--at state :new line)
            (when (and (>= last 0) (= (nth 2 (aref blocks last)) (point-max))
                       (> (point-max) 0) (= line (line-number-at-pos (- (point-max) 1))))
              last))))))

(defun git-changes--said (state index)
  "Return what is said of the change INDEX of STATE."
  (let* ((blocks (gethash :blocks state)) (block (aref blocks index)))
    (format "Change %d of %d, +%d -%d" (+ index 1) (length blocks) (nth 7 block)
            (nth 5 block))))

(defun git-changes--none (state)
  "Say that no change of STATE is here, or that there is none."
  (if (= (length (gethash :blocks state)) 0)
      (message "Nothing has changed since %s"
               (git-changes--since-said state))
    (git-changes--say "No change here")))

(defun git-changes--step (count)
  "Go COUNT changes on, or back when it is negative, and say which one it is."
  (git-changes--start-command
   (lambda (state)
     (let* ((from (point)) (blocks (gethash :blocks state))
            (index (save-restriction (widen) (compare--go blocks :new count))))
       (cond
        ((= (length blocks) 0) (git-changes--none state))
        ((null index)
         (let ((here (git-changes--at state)))
           (git-changes--say (concat (if here (concat (git-changes--said state here) ": no")
                                       "No")
                                     (if (> count 0) " more changes" " earlier changes")))))
        ;; It is outside what the buffer is narrowed to.
        ((not (= (point) (nth 2 (aref blocks index))))
         (goto-char from)
         (git-changes--say "No more changes in this part of the file"))
        (t (git-changes--say (git-changes--said state index))))))))

(defcommand git-changes-next (&optional n) ("p")
  "Go to the next lines of this file that have changed since the last commit, or
N changes on, and say how many lines of it are new and how many are gone."
  (git-changes--step (or n 1)))

(defcommand git-changes-previous (&optional n) ("p")
  "Go to where these lines that have changed begin, or to the change before when
point is there, or N back."
  (git-changes--step (- (or n 1))))

(defcommand git-changes-show (&optional all) ("P")
  "Show over the change point is at what was there before, on rows that are not in
the text, and mark the words that are new; or show it no longer. With ALL, C-u,
do so over every change of the file."
  (git-changes--start-command
   (lambda (state)
     (let* ((blocks (gethash :blocks state)) (index (git-changes--at state))
            (block (when index (aref blocks index))) (shown (gethash :shown state))
            (left (seq-find (lambda (block) (and (> (nth 5 block) 0)
                                                 (not (git-changes--shown-p state block))))
                            blocks))
            (show (lambda (shown)
                    (puthash :shown shown state)
                    (git-changes--draw state)
                    (git-changes--say (cond (index (git-changes--said state index))
                                            (shown "The old text is over each change")
                                            (t "The old text is shown no longer"))))))
       (cond
        ((= (length blocks) 0) (git-changes--none state))
        (all (funcall show (and left t)))
        ((null block) (git-changes--none state))
        ((= (nth 5 block) 0)
         (git-changes--say (format "%s: nothing was here" (git-changes--said state index))))
        ((git-changes--shown-p state block)
         (funcall show
                  (mapcar (lambda (other) (nth 4 other))
                          (seq-filter (lambda (other) (and (not (eq other block))
                                                           (git-changes--shown-p state other)))
                                      blocks))))
        (t (funcall show (cons (nth 4 block) shown))))))))

(defun git-changes--place ()
  "Return the place a command is about: a list of point, and of the mark after it
when there is a region."
  (if (use-region-p) (list (point) (mark)) (list (point))))

(defun git-changes--chosen (state place)
  "Return (CHANGES REGION) for PLACE, as `git-changes--place' gives it: the changes
of STATE that are there, each (BLOCK FIRST LAST), the lines of it from FIRST up to
LAST; and the lines of the region, as `compare--region' has them, or nil."
  (let ((region (when (cdr place)
                  (save-restriction (widen) (compare--region (nth 1 place) (nth 0 place))))))
    (list (compare--chosen (gethash :blocks state) :new (git-changes--at state (car place)) region)
          region)))

(defun git-changes--said-chosen (chosen)
  "Return how a message begins that says what was done with CHOSEN."
  (cond ((cdr chosen) (format "%d changes" (length chosen)))
        ((= (nth 2 (car chosen)) 1000000000) "Change")
        (t "Lines")))

(defcommand git-changes-revert () nil
  "Put back what was there before the change point is at, in place of what is
there now; with a region, only in the lines of it. The buffer changes and not
the file: an undo has it as it was, and saving it is up to you."
  (git-changes--start-command
   (lambda (state)
     (let* ((chosen (car (git-changes--chosen state (git-changes--place))))
            (pieces (seq-remove
                     'null
                     (mapcar (lambda (one)
                               (let ((block (nth 0 one)))
                                 (compare--replacement
                                  (compare--part block :new) (nth 1 one) (nth 2 one)
                                  (git-changes--old state block (nth 1 one) (nth 2 one)))))
                             chosen))))
       (cond ((null chosen) (git-changes--none state))
             ((buffer-read-only-p) (message "%s is read-only" (current-buffer)))
             ((null pieces) (git-changes--say "Nothing changes on these lines"))
             (t (save-restriction (widen) (replace-regions pieces))
                (deactivate-mark)
                (git-changes--say (format "%s taken out; not saved yet"
                                          (git-changes--said-chosen chosen)))))))))

;; ---------------------------------------------------------------------------
;; Staging one
;; ---------------------------------------------------------------------------
;;
;; The index is a third text, which may have some of these changes already, or
;; others. What it has different from the file is asked of git, and of that is
;; staged what is on the lines chosen: the file is the new side of both.

(defun git-changes--wanted (block region)
  "Return a function that says which of COUNT changed lines from LINE on of the
file are to be staged, (FIRST LAST) as `compare--touched' does, or nil: those in
REGION, or, when it is nil, those of BLOCK."
  (if region
      (lambda (line count) (compare--touched line count region))
    (let* ((from (nth 6 block)) (to (+ from (nth 7 block))))
      (lambda (line count)
        (when (and (<= line to) (<= from (+ line count))) '(0 1000000000))))))

(defun git-changes--part (wanted)
  "Return a function that, given a hunk with its lines, returns those of a patch
with only the changed lines that WANTED says. The old lines go with the new ones
that are in the same place: the first with the first, and so on."
  (lambda (pair)
    (let ((line (diff--begins (car pair) :new-line :new-count)) (entries (cdr pair)) (made nil)
          (keep (lambda (entry) (cons " " (cdr entry)))))
      (while entries
        (if (equal (nth 0 (car entries)) " ")
            (progn (push (pop entries) made) (setq line (+ line 1)))
          (let ((old nil) (new nil))
            (while (and entries (not (equal (nth 0 (car entries)) " ")))
              (if (equal (nth 0 (car entries)) "-") (push (pop entries) old)
                (push (pop entries) new)))
            (let* ((old (reverse old)) (new (reverse new))
                   (rows (or (funcall wanted line (length new)) '(0 0)))
                   (first (nth 0 rows)) (count (- (nth 1 rows) first)))
              (dolist (entry (append (mapcar keep (take first old))
                                     (take count (nthcdr first old))
                                     (take count (nthcdr first new))
                                     (mapcar keep (nthcdr (+ first count) old))))
                (push entry made))
              (setq line (+ line (length new)))))))
      (reverse made))))

(defun git-changes--put (state place)
  "Stage what has changed at PLACE, as `git-changes--place' gives it, in the
buffer of STATE, which is as its file, and say when it is done."
  (let* ((chosen (git-changes--chosen state place)) (changes (nth 0 chosen)))
    (if (null changes)
        (git-changes--none state)
      (deactivate-mark)
      (git-changes--say "Git is staging it")
      (git-diff--put
       (gethash :root state) (list :path (gethash :path state))
       (git-changes--part (git-changes--wanted (nth 0 (car changes)) (nth 1 chosen))) nil
       (lambda (done)
         (git-changes--say
          (cond ((eq done t) (concat (git-changes--said-chosen changes) " staged"))
                (done)
                ;; It has been said why, under the keys.
                (t (or (current-message) "It was not staged")))))))))

(defun git-changes--saved (place then)
  "Call THEN with PLACE once the current buffer is saved, after asking when it has
changes that are not. What puts a text in order as it is saved may move the lines,
and PLACE goes with them."
  (let* ((buffer (current-buffer))
         (go-on (lambda (markers)
                  (with-current-buffer buffer
                    (lambda ()
                      (let ((place (mapcar 'marker-position markers)))
                        (mapc 'delete-marker markers)
                        (funcall then place)))))))
    (if (not (buffer-modified-p))
        (funcall then place)
      (y-or-n (format "Save %s first?" buffer)
              (lambda ()
                (git-changes--go-on)
                (git-changes--say "Git is staging it")
                (let ((markers (mapcar 'make-marker place)))
                  (git--save-this
                   (lambda (saved)
                     (if saved (funcall go-on markers)
                       (git-changes--say (git--not-saved buffer "nothing was staged")))))))
              (lambda () (message "Nothing was staged: git reads the file"))))))

(defun git-changes--put-whole (state)
  "Stage the whole file of STATE, which git does not track, after asking; say why
not when git cannot tell."
  (let ((path (gethash :path state)))
    (if (not (equal (gethash :why state) git-changes--untracked))
        (message "%s" (gethash :why state))
      (git-changes--saved
       nil
       (lambda (_)
         (y-or-n (format "%s: stage all of it?" git-changes--untracked)
                 (lambda ()
                   (git--do (gethash :root state) (list "add" "--" path)
                            (lambda (output)
                              (message "%s staged" (git--printable path)))))))))))

(defcommand git-changes-stage () nil
  "Stage the change point is at for the next commit; with a region, only the lines
of it that have changed. Git reads the file: with changes that are not saved it
asks to save it first. A file git does not track is staged whole, after asking."
  (git-changes--start-command
   (lambda (state)
     (let ((place (git-changes--place)))
       (cond
        ((null (car (git-changes--chosen state place))) (git-changes--none state))
        ((gethash :gone state)
         (git-changes--say "The next commit leaves this file out: C-x v S stages it whole"))
        (t (git-changes--saved
            place (lambda (place)
                    (git-changes--do (lambda (state) (git-changes--put state place)) nil)))))))
   'git-changes--put-whole))

(defcommand git-changes-set-since (&optional revision) nil
  "Have the files of this repository compared with REVISION, a commit, a branch or
a tag, asked for when it is not given, rather than with the last commit, until
the editor is left or it is given HEAD. With \"main...\" it is the commit this
branch left main at, and with \"\" what is staged.

Example:
  (git-changes-set-since \"v1.0\")"
  (git--with-root
   (lambda (root)
     (if revision (git-changes--set-since root revision)
       (git--read-revision root "Mark what has changed since:"
                           (lambda (typed) (git-changes--set-since root typed)) "HEAD")))))

(defun git-changes--set-since (root typed)
  "Have the files of the repository at ROOT compared with what TYPED names, as
`git-changes-set-since' has it, or say that it names nothing."
  (let* ((fork (string-suffix-p "..." typed)) (name (string-remove-suffix "..." typed))
         (set (lambda (since said)
                (if (equal since git-changes-since) (remhash root git-changes--sinces)
                  (puthash root since git-changes--sinces))
                (message "What has changed since %s has a sign now" said)
                (git-changes--outdated root))))
    (if (member name '("" "HEAD"))
        (funcall set name (if (equal name "") "it was staged" name))
      (git--start root (if fork (list "merge-base" name "HEAD")
                         (list "rev-parse" "--verify" "--quiet" (concat name "^{commit}")))
                  (lambda (code output errors)
                    (cond ((equal code 0)
                           (funcall set (if fork (string-trim output) name) typed))
                          (code (message "%s names no commit here" name))))))))

;; ---------------------------------------------------------------------------
;; Menus
;; ---------------------------------------------------------------------------

;; The `menus' page.
(dolist (entry '(("Next Change" . git-changes-next) ("Previous Change" . git-changes-previous)
                 ("What Was There" . git-changes-show) ("Put It Back" . git-changes-revert)
                 ("Stage It" . git-changes-stage)
                 ("Changes Since..." . git-changes-set-since)))
  (menu-bar-add (list "Git" (car entry)) (cdr entry) nil :mode 'git-changes-mode))

(defun git-changes--here-p ()
  "Whether point is at a change."
  (let ((state (git-changes--state))) (and state (gethash :tick state) (git-changes--at state) t)))

(dolist (entry '(("What Was There" . git-changes-show) ("Put It Back" . git-changes-revert)
                 ("Stage This Change" . git-changes-stage)))
  (context-menu-add 'git-changes-mode (car entry) (cdr entry) '(git-changes--here-p)))

(log "git-changes loaded")
(provide 'git-changes)
