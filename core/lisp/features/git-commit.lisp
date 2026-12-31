;;; git-commit --- commits, and their messages written in a buffer.
;;;
;;; `git-commit' opens a buffer for the message of a commit of what is staged,
;;; with what it is to change shown over it; `git-commit-finish' makes it.
;;; `git-commit-amend' and `git-commit-reword' do the same with the last
;;; commit, `git-commit-extend' adds to it what is staged, and
;;; `git-commit-fixup' makes one that is to become part of an older one.
;;;
;;; User manual: the `git-commit' page.
;;; Design: `doc/architettura-editor.typ, <mod-git-commit>`.

(require 'commands)
(require 'debug)
(require 'fill)
(require 'git)
(require 'git-diff)

(make-mode 'git-commit-mode)

(defvar git-commit-show-diff t
  "Whether what is to be committed is shown while its message is written.")

(defvar git-commit-columns 72
  "How wide a message is: the lines of its body are broken there as they are
typed, and what its first line has past it is marked. nil is for any width.")

(defvar git-commit-arguments nil
  "What else every commit made here is given: a list of strings, such as
\"--signoff\" or \"--gpg-sign\".")

;; ---------------------------------------------------------------------------
;; Earlier messages
;; ---------------------------------------------------------------------------
;;
;; A message that was written is not lost, whatever became of its commit: it is
;; kept for the next one, in this run and the ones after it, with the
;; repository it was written in: under git-commit-messages, a list of
;; (ROOT TEXT), the last one first.

(defconst git-commit--most-kept 50
  "How many messages are kept from one run to the next.")

(defun git-commit--keep (root text)
  "Keep TEXT, a message written for the repository at ROOT, unless it has none."
  (let ((entry (list root (string-trim-right text))) (kept (git-commit--kept)))
    (unless (string-blank-p text)
      (set-session-value 'git-commit-messages
                         (take git-commit--most-kept (cons entry (remove entry kept)))))))

(defun git-commit--kept ()
  "Return the messages kept, each (ROOT TEXT), the last one first."
  (let ((kept (session-value 'git-commit-messages nil))) (when (listp kept) kept)))

(defun git-commit--earlier (root log)
  "Return the messages to choose from in the repository at ROOT, without
repeating any: those written here, and those of LOG, its last commits."
  (let ((all nil))
    (dolist (text (append (mapcar 'cadr (seq-filter (lambda (entry) (equal (car entry) root))
                                                    (git-commit--kept)))
                          (mapcar 'string-trim-right (split-string (or log "") git--nul))))
      (let ((text (replace-regexp-in-string "^\n+" "" text)))
        (unless (or (equal text "") (member text all)) (push text all))))
    (reverse all)))

(defun git-commit--show-earlier (step)
  "Put in the buffer the message STEP further back, or on when it is negative:
at the end of them is what was being written."
  (let* ((state (buffer-get 'git-commit)) (messages (plist-get state :earlier))
         (at (or (plist-get state :at) -1)) (to (+ at step)))
    (cond
     ((null state) (message "No commit is made from this buffer"))
     ((>= to (length messages)) (message "No earlier message"))
     ((< to -1) (message "No later message"))
     (t
      (when (= at -1) (setq state (plist-put state :typed (buffer-string))))
      (buffer-put 'git-commit (plist-put state :at to))
      (git-commit--write (if (= to -1) (plist-get state :typed) (nth to messages)))
      (message (if (= to -1) "What you were writing" "Message %d of %d")
               (+ to 1) (length messages))))))

(defcommand git-commit-previous (&optional n) ("p")
  "Put in place of this message the one before it, or the Nth: those written
here, committed or not, and then those of the last commits."
  (git-commit--show-earlier (or n 1)))

(defcommand git-commit-next (&optional n) ("p")
  "Put in place of this message the one after it, or the Nth, up to the one that
was being written."
  (git-commit--show-earlier (- (or n 1))))

(defun git-commit--write (text)
  "Make TEXT the message in the current buffer, with point at its start."
  (delete-region (point-min) (point-max))
  (insert text)
  (goto-char (point-min))
  (git-commit--mark))

;; ---------------------------------------------------------------------------
;; What a message looks like
;; ---------------------------------------------------------------------------

(defun git-commit--mark ()
  "Mark what the first line of the current buffer, the subject of its commit,
has past `git-commit-columns', and a second line that is not empty, which git
would take as more of the subject; and say over it what the commit is of."
  (unless (equal (buffer-get 'git-commit-marked) (buffer-modified-tick))
    (buffer-put 'git-commit-marked (buffer-modified-tick))
    (remove-overlays 'git-commit)
    (clear-virtual-text 'git-commit)
    ;; A column past the end of a line is its end.
    (let* ((end (line-column-to-position 1 100000)) (second (line-column-to-position 2 0))
           (after (line-column-to-position 2 100000))
           (start (if git-commit-columns (line-column-to-position 1 git-commit-columns) end))
           (said (plist-get (buffer-get 'git-commit) :said)))
      (when (< start end) (make-overlay start end 'git-commit-long 0 'git-commit))
      (unless (or (= (line-number-at-pos (point-max)) 1)
                  (string-blank-p (buffer-substring second after))
                  (string-prefix-p "#" (buffer-substring second after)))
        (make-overlay second after 'git-commit-long 0 'git-commit))
      (when said
        (make-virtual-text (point-min) said 'git-section 0 'git-commit :rows 'above)))))

(defun git-commit--fill ()
  "Break the line just typed, as `auto-fill-mode' does, unless it is the first:
the subject of a commit is one line."
  (let ((line (- (line-number-at-point) (if (eq this-command 'newline) 1 0))))
    (when (and git-commit-columns (> line 1)) (auto-fill-post-self-insert))))

(defun git-commit--set-up ()
  "Make the current buffer ready for a message."
  (when git-commit-columns (set-fill-column git-commit-columns)))

(add-hook 'git-commit-mode "after-change-major-mode-hook" 'git-commit--set-up)
(add-hook 'git-commit-mode "post-self-insert-hook" 'git-commit--fill)
(add-hook 'git-commit-mode "post-command-hook" 'git-commit--mark)

;; ---------------------------------------------------------------------------
;; The buffer of a message
;; ---------------------------------------------------------------------------
;;
;; It has under git-commit a plist: :what, the commit it is for, new, amend or
;; reword; :said, the line over the message that says so; :all, whether every
;; change of the files git tracks goes in it; :earlier, the messages to choose
;; from, :at, which of them is shown, and :typed, what was there before; :busy,
;; while git is making the commit; and :asking, while it is being asked how the
;; repository is: the one of a new commit opens before that, for what is typed
;; meanwhile to go in it and not where one was.

(defun git-commit--buffer (root)
  "Return the buffer of the message being written for the repository at ROOT,
or nil."
  (let ((name (git--buffer-name root "git-commit")))
    (when (member name (all-buffer-names)) name)))

(defun git-commit--view (root)
  "Return the name of the buffer that shows what is to be committed at ROOT."
  (git--buffer-name root "git-to-commit"))

(defun git-commit--open (root state)
  "Open the buffer of a message, as STATE says, for the repository at ROOT, and
return its name."
  (let ((name (git--buffer-name root "git-commit")) (from (selected-window)))
    (buffer-create name :mode 'git-commit-mode)
    (with-current-buffer name
      (lambda ()
        (set-buffer-directory root)
        (buffer-put 'git-root root)
        (buffer-put 'git-commit-from from)
        (git-commit--now-is state)))
    (git-commit--go name)
    name))

(defun git-commit--now-is (state)
  "Have the current buffer, that of a message, be as STATE says."
  (buffer-put 'git-commit state)
  (buffer-put 'git-commit-marked nil)
  (git-commit--mark))

(defun git-commit--fill-in (name state text diff)
  "Give NAME, the buffer of a message, its STATE and, when nothing is written
there yet, TEXT to begin from; and show what is to be committed, DIFF, a kind
of differences, in the window it was opened from, unless it is nil."
  (with-current-buffer name
    (lambda ()
      (when (string-blank-p (buffer-string)) (git-commit--write text))
      (git-commit--now-is state)))
  (message "C-c C-c makes the commit, C-c C-k gives it up, M-p brings an earlier message")
  (when (and git-commit-show-diff diff)
    (let ((from (buffer-get 'git-commit-from name)) (here (selected-window)))
      (git-diff--open (buffer-get 'git-root name) "git-to-commit" diff nil
                      (lambda (view)
                        (when (member from (window-list)) (select-window from))
                        (switch-to-buffer view))
                      (lambda () (when (member here (window-list)) (select-window here)))
                      'ignore))))

(defun git-commit--go (name)
  "Show NAME, the buffer of a message, in a strip along the bottom and go
there."
  (let ((window (seq-find (lambda (window) (equal (window-buffer window) name))
                          (window-list))))
    (select-window (or window
                       (display-buffer-in-strip
                        name (max 8 (min 14 (floor (/ frame-height 3)))))))))

(defun git-commit--close (name)
  "Close NAME, the buffer of a message, with the window it is in and what is
shown for it."
  (let* ((view (git-commit--view (buffer-get 'git-root name)))
         (here (selected-window))
         (window (seq-find (lambda (window) (equal (window-buffer window) name))
                           (window-list))))
    (buffer-put 'git-commit nil name)
    (when window
      (select-window window)
      (quit-window)
      (when (and (not (equal here window)) (member here (window-list))) (select-window here)))
    (when (member name (all-buffer-names)) (kill-buffer name))
    (when (member view (all-buffer-names)) (kill-buffer view))))

(defun git-commit--left ()
  "Keep the message of the current buffer, which is going away without having
been committed."
  (when (buffer-get 'git-commit) (git-commit--keep (buffer-get 'git-root) (buffer-string))))

(defun git-commit--keep-all ()
  "Keep the messages that are being written: the editor may be about to end."
  (dolist (buffer (all-buffer-names))
    (when (buffer-get 'git-commit buffer)
      (with-current-buffer buffer 'git-commit--left))))

(add-hook 'git-commit-mode "before-close-hook" 'git-commit--left)
(add-hook nil "before-session-save-hook" 'git-commit--keep-all)

;; ---------------------------------------------------------------------------
;; Beginning one
;; ---------------------------------------------------------------------------

(defun git-commit--ask (root then)
  "Ask git how the repository at ROOT is, and call THEN with a plist: :files,
those changed; :hash, :short, :parent and :text, of the last commit, when there
is one; :pushed, a branch of another repository that has it, or nil; :log, the
messages of the last ones; and :template, the text a message begins with; or
with nil when git cannot say."
  (git--when-ready
   (lambda ()
     (git--all
      (list (git--insisting root "status" "--porcelain=v2" "-z" "--untracked-files=no")
            (git--asking root "log" "-1" "--format=%H%x00%h%x00%P%x00%B")
            (git--asking root "for-each-ref" "--contains" "HEAD" "--count=1"
                         "--format=%(refname:short)" "refs/remotes")
            (git--asking root "log" "-30" "--format=%B%x00")
            (git--asking root "config" "--path" "--get" "commit.template"))
      (lambda (answers)
        (if (null (nth 0 answers))
            (funcall then nil)
          (let ((last (when (nth 1 answers) (split-string (nth 1 answers) git--nul)))
                (said (lambda (text)
                        (let ((text (string-trim (or text "")))) (unless (equal text "") text)))))
            (funcall then
                     (list :files (cdr (git--read-status (nth 0 answers)))
                           :hash (nth 0 last) :short (nth 1 last)
                           :parent (funcall said (nth 2 last)) :text (nth 3 last)
                           :pushed (funcall said (nth 2 answers)) :log (nth 3 answers)
                           :template (git-commit--template
                                      root (funcall said (nth 4 answers))))))))))))

(defun git-commit--template (root path)
  "Return the text a message begins with in the repository at ROOT: the one git
has made for what is going on there, a merge as a rule, or else what is in the
file PATH, the template of who uses git, if any."
  (let ((git (git--directory root)))
    (or (git--file-text (file-name-concat git "MERGE_MSG"))
        (git--file-text (file-name-concat git "SQUASH_MSG"))
        (when path
          (git--file-text (if (file-name-absolute-p path)
                              (concat (or (file-remote-p root) "") path)
                            (expand-file-name path root))))
        "")))

(defun git-commit--elsewhere (then)
  "Call THEN with the repository here, unless a message is being written there
already: then go to it."
  (git--with-root
   (lambda (root)
     (let ((there (git-commit--buffer root)))
       (if (null there)
           (funcall then root)
         (git-commit--go there)
         (message "This one first: C-c C-c makes the commit, C-c C-k gives it up"))))))

(defun git-commit--begin (last then)
  "Call THEN with the repository here and how it is, as `git-commit--ask' says
it, when a commit can be made there; with LAST, when the last one can be made
again, which one that has been pushed is only when that is agreed to."
  (git-commit--elsewhere
   (lambda (root)
     (git-commit--ask
      root
      (lambda (now)
        (let ((conflicts (git--in-section (plist-get now :files) 'conflicts)))
          (cond
           ((null now))
           (conflicts (git--say-conflicts conflicts))
           ((and last (null (plist-get now :hash))) (message "There is no commit to change yet"))
           ((and last (plist-get now :pushed))
            (y-or-n (format "%s has the last commit already: change it all the same?"
                            (plist-get now :pushed))
                    (lambda () (funcall then root now)) nil))
           (t (funcall then root now)))))))))

(defun git-commit--with-changes (root files then &optional otherwise)
  "Call THEN with nil when something is staged among FILES, those changed in the
repository at ROOT, and with t when nothing is and every change of the files
git tracks is wanted instead, saved first. When there is nothing, or no, call
OTHERWISE, if given."
  (let ((unsaved (git--unsaved root)) (otherwise (or otherwise 'ignore)))
    (cond
     ((or (git--in-section files 'staged) (eq (plist-get (git--doing root) :what) 'merge))
      (funcall then nil))
     ((or unsaved (git--in-section files 'unstaged))
      (y-or-n "Nothing is staged: commit every change of the files git tracks?"
              (lambda () (git--save unsaved (lambda () (funcall then t))))
              otherwise))
     (t
      (funcall otherwise)
      (message "Nothing has changed in the files git tracks: s in C-x g stages new ones")))))

(defun git-commit--branch (root)
  "Return the words that say which branch the repository at ROOT is on."
  (let ((head (git--read-first (file-name-concat (git--directory root) "HEAD"))))
    (if (and head (string-prefix-p "ref: refs/heads/" head))
        (concat " on " (substring head 16))
      " on no branch")))

(defcommand git-commit () nil
  "Commit what is staged: open a buffer for the message, along the bottom, and
show over it what is to be committed. C-c C-c there makes the commit, C-c C-k
gives it up. When nothing is staged ask whether to commit every change of the
files git tracks."
  (git-commit--elsewhere
   (lambda (root)
     (let ((state (git--state))
           (open (lambda ()
                   (git-commit--open root (list :what 'new :asking t
                                                :said (concat "A commit"
                                                              (git-commit--branch root))))))
           (first t))
       ;; Where it is known that there is something to ask, or to say, that
       ;; comes first.
       (when (and state (gethash :head state))
         (setq first (and (git--in-section (gethash :files state) 'staged)
                          (not (git--in-section (gethash :files state) 'conflicts)))))
       (git-commit--ask
        root
        (lambda (now)
          ;; Opened first, it may have been given up meanwhile.
          (when (or (not first) (git-commit--buffer root))
            (let ((files (plist-get now :files))
                  (give-up (lambda () (git-commit--give-up root))))
              (cond
               ((null now) (funcall give-up))
               ((git--in-section files 'conflicts)
                (funcall give-up)
                (git--say-conflicts (git--in-section files 'conflicts)))
               (t (git-commit--with-changes
                   root files
                   (lambda (all)
                     (unless first (funcall open))
                     (git-commit--new root all now))
                   give-up)))))))
       (when first (funcall open))))))

(defun git-commit--new (root all now)
  "Fill in the message of a new commit at ROOT, which is as NOW says: of every
change with ALL."
  (let ((name (git-commit--buffer root)) (doing (plist-get (git--doing root) :what)))
    (when name
      (git-commit--fill-in
       name (list :what 'new :all all
                  :said (concat (cond (doing (format "The commit of this %s" doing))
                                      (all "A commit of everything changed")
                                      (t "A commit of what is staged"))
                                (git-commit--branch root))
                  :earlier (git-commit--earlier root (plist-get now :log)))
       (plist-get now :template)
       ;; Before the first commit the files are compared with nothing.
       (if all (when (plist-get now :hash) (git-diff--since "HEAD")) git-diff--staged)))))

(defun git-commit--give-up (root)
  "Close the message of a commit of the repository at ROOT that cannot be made."
  (let ((name (git-commit--buffer root)))
    (when name
      (with-current-buffer name 'git-commit--left)
      (git-commit--close name))))

(defun git-commit--change-last (what)
  "Open a buffer for the message of the last commit, for WHAT, amend or reword."
  (git-commit--begin
   t
   (lambda (root now)
     (let* ((amend (eq what 'amend)) (short (plist-get now :short))
            (parent (car (split-string (or (plist-get now :parent) "") " "))))
       (git-commit--fill-in
        (git-commit--open root nil)
        (list :what what
              :said (concat (if amend "The last commit, " "The message of the last commit, ")
                            short (git-commit--branch root)
                            (if (and amend (git--in-section (plist-get now :files) 'staged))
                                ", with what is staged"
                              ""))
              :earlier (git-commit--earlier root (plist-get now :log)))
        (string-trim-right (plist-get now :text))
        (if (and amend (not (equal parent "")))
            (list :section 'commit :args (list "--cached" parent)
                  :old (concat "before " short) :new "index"
                  :title "Changes the last commit will have")
          (git-diff--commit (plist-get now :hash) short nil)))))))

(defcommand git-commit-amend () nil
  "Make the last commit again, with what is staged now too and its message
opened to be changed, as `git-commit' does. Asks first when it has been pushed
already."
  (git-commit--change-last 'amend))

(defcommand git-commit-reword () nil
  "Change the message of the last commit, and nothing else of it: what is staged
stays staged."
  (git-commit--change-last 'reword))

(defcommand git-commit-extend () nil
  "Add what is staged to the last commit, whose message stays as it is."
  (git-commit--begin
   t
   (lambda (root now)
     (git-commit--with-changes
      root (plist-get now :files)
      (lambda (all)
        (git-commit--make root (append '("--amend" "--no-edit") (when all '("--all")))
                          nil nil))))))

(defcommand git-commit-fixup (&optional commit) nil
  "Commit what is staged as a correction of COMMIT, the one on this line unless
given: a commit of its own for now, called fixup! and the subject of COMMIT,
which a rebase with --autosquash makes part of it."
  (let ((name (or commit (when (eq (plist-get (git--item) :kind) 'commit)
                           (plist-get (git--item) :name)))))
    (if (null name)
        (message "No commit on this line to correct")
      (git-commit--begin
       nil
       (lambda (root now)
         (git-commit--with-changes
          root (plist-get now :files)
          (lambda (all)
            (git-commit--make root (append (list "--fixup" name) (when all '("--all")))
                              nil nil))))))))

;; ---------------------------------------------------------------------------
;; Making it
;; ---------------------------------------------------------------------------

(defun git-commit--make (root args text then)
  "Have git make a commit at ROOT with ARGS, and with the message TEXT if
given; then call THEN, if given, with whether it did."
  (git--queue
   root
   (lambda (done)
     (git--start
      root (append '("commit") git-commit-arguments args)
      (lambda (code output errors)
        (unwind-protect
            (progn
              (git--ended root (append '("commit") git-commit-arguments args) code output errors
                          (lambda (output)
                            ;; A hook may have written the files again.
                            (git--reread root)
                            (message "%s" (or (car (git--lines output)) "Committed"))))
              (when then (funcall then (equal code 0))))
          (funcall done)))
      :input text :askpass t :changes t))))

(defcommand git-commit-finish (&optional bare) ("P")
  "Make the commit this buffer is the message of. With BARE, C-u, do not run the
hooks of the repository that could refuse it. When git refuses it, the message
is still here."
  (let ((state (buffer-get 'git-commit)) (name (current-buffer)) (text (buffer-string)))
    (cond
     ((and (null state) (buffer-file-name))
      (save-buffer)
      (message "Saved: git goes on once this editor is left, with C-x C-c"))
     ((null state) (message "No commit is made from this buffer"))
     ((plist-get state :busy) (message "Git is making this commit already"))
     ((plist-get state :asking) (message "Git has not said yet what is staged"))
     ((string-blank-p (replace-regexp-in-string "(?m)^#.*$" "" text))
      (message "A commit wants a message"))
     (t
      (git-commit--keep (buffer-get 'git-root) text)
      (buffer-put 'git-commit (plist-put state :busy t))
      (set-buffer-read-only t)
      (message "Making the commit...")
      (git-commit--make
       (buffer-get 'git-root)
       (append '("--cleanup=strip" "--file=-") (when bare '("--no-verify"))
               (when (plist-get state :all) '("--all"))
               (cdr (assq (plist-get state :what)
                          '((amend . ("--amend")) (reword . ("--amend" "--only"))))))
       text
       (lambda (made)
         (when (member name (all-buffer-names))
           (if made
               (git-commit--close name)
             (with-current-buffer name
               (lambda ()
                 (set-buffer-read-only nil)
                 (buffer-put 'git-commit (plist-put state :busy nil))))))))))))

(defcommand git-commit-cancel () nil
  "Give up this commit: nothing changes, and the message is kept, for
`git-commit-previous' to bring back in the next one."
  (let ((state (buffer-get 'git-commit)))
    (cond
     ((and (null state) (buffer-file-name))
      (message "Empty this file and save it, and git gives its commit up"))
     ((null state) (message "No commit is made from this buffer"))
     ((plist-get state :busy) (message "Git is making this commit already"))
     (t
      (let ((blank (string-blank-p (buffer-string))) (new (eq (plist-get state :what) 'new)))
        (git-commit--left)
        (git-commit--close (current-buffer))
        (message (cond ((not new) "The last commit is as it was")
                       (blank "No commit")
                       (t "No commit: M-p in the next one brings this message back"))))))))

;; ---------------------------------------------------------------------------
;; Keys, menus and colours
;; ---------------------------------------------------------------------------

(dolist (binding '(("C-c C-c" . git-commit-finish) ("C-c C-k" . git-commit-cancel)
                   ("M-p" . git-commit-previous) ("M-n" . git-commit-next)))
  (define-key 'git-commit-mode (car binding) (cdr binding)))

(defconst git-commit--keys
  '(("c c" . git-commit) ("c a" . git-commit-amend)
    ("c w" . git-commit-reword) ("c e" . git-commit-extend))
  "The keys that commit in every view of a repository.")

(dolist (mode '(git-status-mode git-diff-mode))
  (dolist (binding git-commit--keys)
    (define-key mode (car binding) (cdr binding))))
(define-key 'git-status-mode "c f" 'git-commit-fixup)

;; The `menus' page.
(dolist (mode '(git-status-mode git-diff-mode))
  (dolist (entry '(("--commit" . nil) ("Commit..." . git-commit)
                   ("Amend the Last Commit..." . git-commit-amend)
                   ("Change Its Message..." . git-commit-reword)
                   ("Add to It" . git-commit-extend)))
    (menu-bar-add (list "Git" (car entry)) (cdr entry) nil :mode mode)))
(dolist (entry '(("Make the Commit" . git-commit-finish) ("Give It Up" . git-commit-cancel)
                 ("--messages" . nil) ("Earlier Message" . git-commit-previous)
                 ("Later Message" . git-commit-next)))
  (menu-bar-add (list "Git" (car entry)) (cdr entry) nil :mode 'git-commit-mode))
(context-menu-add 'git-status-mode "Correct This Commit" 'git-commit-fixup
                  '(eq (plist-get (git--item) :kind) 'commit))

(add-syntax-rule 'git-commit-mode "^#.*$" 'comment)
(add-syntax-rule 'diff-view-mode "^Changes the last commit will have$" 'git-section)
(define-face 'git-commit-long "yellow" nil '("underline"))

(log "git-commit loaded")
(provide 'git-commit)
