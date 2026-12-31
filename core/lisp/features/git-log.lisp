;;; git-log --- the history of a repository, of a file, or of some of its lines.
;;;
;;; `git-log' lists the commits of the branch you are on, `git-log-all' those
;;; of every branch, `git-log-revision' those of any other commit and
;;; `git-log-file' those that changed a file, or some of its lines;
;;; `git-log-only' leaves some of them, and `git-reflog' is where the
;;; repository has been. There `git-cherry-pick', `git-revert' and `git-reset'
;;; do something of a commit.
;;;
;;; User manual: the `git-log' page.
;;; Design: `doc/architettura-editor.typ, <mod-git-log>`.

(require 'commands)
(require 'debug)
(require 'diff)
(require 'compare)
(require 'git)
(require 'git-diff)
(require 'git-commit)
(require 'git-branch)

(make-mode 'git-log-mode)

(defvar git-log-commits 200
  "How many commits a log shows at first: + there shows twice as many.")

(defvar git-log-graph t
  "Whether a log shows where branches part and where they meet again. Git reads
the whole history to know it, which takes a while when it is a very long one.")

;; ---------------------------------------------------------------------------
;; Asking git
;; ---------------------------------------------------------------------------
;;
;; A log is a view of the git module. Its state also has :what, a plist that
;; says which commits it lists: :of, what they are of, or nil for the branch
;; one is on; :args, what git is given for it; :path, the file whose history
;; it is, and :lines, (FROM . TO) of it, as the last commit has it; and
;; :reflog. Then :only, what was asked of them, as typed; :count, how many are
;; shown; :rows-read, the lines git printed, each (GRAPH . COMMIT), and :more,
;; whether there are others; :refs, what git said of the branches when they
;; were read; and :marks, where the names of the branches are, with their
;; faces.

(defconst git-log--mark (char-to-string 1)
  "What comes before a commit in a line git writes, and after the lines it
draws between the branches.")

(defconst git-log--format '("--format=%x01%H%x00%h%x00%P%x00%as%x00%an%x00%D%x00%s")
  "What git is given to write what a log has of each commit.")

(defconst git-log--reflog-format
  '("--walk-reflogs" "--format=%x01%H%x00%h%x00%P%x00%gd%x00%x00%D%x00%gs"
    "--date=format:%Y-%m-%d %H:%M")
  "What git is given to write the commits the repository has been at: with when,
as HEAD@{2026-12-01 10:30}, and what has brought it there.")

(defconst git-log--most 3200
  "How many commits a log shows at most: what reads them has only so long.")

(defconst git-log--most-lines 8000
  "How many lines a log has at most, with those between the branches.")

(defconst git-log--most-text 1000000
  "How many characters are read of what git writes for a log.")

(defun git-log--only-args (only)
  "Return what git is given for ONLY, what was typed to have some commits: git's
own options, when it begins with one, or a text of their messages."
  (cond ((null only) nil)
        ((string-prefix-p "-" only) (git--words only))
        (t (list (concat "--grep=" only) "--regexp-ignore-case" "--fixed-strings"))))

(defun git-log--args (state revisions)
  "Return what git is given to write the commits of STATE, those REVISIONS lead
to, and one more."
  (let* ((what (gethash :what state)) (path (plist-get what :path))
         (lines (plist-get what :lines)) (reflog (plist-get what :reflog))
         (only (git-log--only-args (gethash :only state)))
         ;; What was typed may have paths of its own, after --.
         (paths (cdr (member "--" only)))
         (options (seq-take only (- (length only) (length (member "--" only))))))
    (append
     (list "log" (format "--max-count=%d" (+ (gethash :count state) 1)))
     options
     (if reflog git-log--reflog-format git-log--format)
     '("--decorate=full" "--no-color" "--no-show-signature")
     (cond (lines (list (format "-L%d,%d:%s" (car lines) (cdr lines) path) "--no-patch"))
           (path '("--follow" "--name-status"))
           (reflog '("--no-patch"))
           ;; Between some of the commits the lines would lead nowhere.
           ((and git-log-graph (null only)) '("--graph" "--no-patch"))
           (t '("--no-patch")))
     revisions
     '("--")
     (when (and path (null lines)) (list path))
     paths)))

(defun git-log--parse (text path count)
  "Return (ROWS . MORE), what TEXT, printed by git log, has of the first COUNT
commits and whether it has another: its lines, each (GRAPH . COMMIT), what is
drawn at its start and a plist, or nil for a line that has no commit. PATH is
the name the file whose history it is has now, or nil: each commit has in :path
the one it had there."
  (let ((lines (split-string text "\n")) (left count) (room git-log--most-lines) (more nil)
        (rows nil) (name path) (commit nil) (graph nil))
    (while lines
      (let* ((line (pop lines)) (at (string-search git-log--mark line)))
        (setq room (- room 1))
        (cond
         ((and at (or (= left 0) (< room 0))) (setq lines nil more t))
         (at
          (when commit (push (cons graph commit) rows))
          (let ((parts (split-string (substring line (+ at 1)) git--nul)))
            (setq left (- left 1) graph (substring line 0 at)
                  commit (list :hash (nth 0 parts) :name (nth 1 parts)
                               :date (string-remove-suffix
                                      "}" (string-remove-prefix "HEAD@{" (nth 3 parts)))
                               :author (git--printable (nth 4 parts))
                               :refs (nth 5 parts) :subject (git--printable (nth 6 parts))
                               :path name))))
         ((equal line ""))
         ;; What became of the file in that commit: its letter and its name,
         ;; after the one it had before when that is another.
         ((and path (string-match "^([A-Z])[0-9]*\t([^\t]+)(?:\t([^\t]+))?$" line))
          (let* ((letter (match-string 1 line)) (first (diff--unquote (match-string 2 line)))
                 (last (match-string 3 line)))
            (setq name first
                  commit (plist-put commit :path (if last (diff--unquote last) first)))
            (when (equal letter "D") (setq commit (plist-put commit :gone t)))))
         (t
          (when commit (push (cons graph commit) rows))
          (push (cons (string-trim-right line) nil) rows)
          (setq commit nil)))))
    (when commit (push (cons graph commit) rows))
    (cons (reverse rows) more)))

(defun git-log--read (state then)
  "Ask git for the commits of STATE, and call THEN with whether there is
something to write: not when no branch has moved since they were read, as a
commit never changes."
  (let ((root (gethash :root state)))
    (git--start
     root '("show-ref" "--head")
     (lambda (code output errors)
       ;; It fails where there is nothing yet, and says more than is read where
       ;; there are very many branches: whether they have moved is not known.
       (let* ((refs (when (memq code '(0 1)) (list (git-branch--current root) output)))
              (revisions (or (plist-get (gethash :what state) :args) '("HEAD")))
              ;; A branch may have no commit yet.
              (revisions (if (or (null refs) (string-match-p "^[0-9a-f]+ HEAD\n" output))
                             revisions
                           (remove "HEAD" revisions)))
              (args (git-log--args state revisions)))
         (cond
          ((and refs (equal refs (gethash :refs state))) (funcall then nil))
          ((null revisions)
           (git-log--take state "" refs)
           (funcall then t))
          (t
           (git--start
            root args
            (lambda (code output errors)
              (cond
               ((equal code 0) (git-log--take state output (or refs t)))
               ((eq code 'long)
                ;; The last line may be cut short: what matters is that it is.
                (git-log--take state (replace-regexp-in-string "[^\n]*$" git-log--mark output)
                               (or refs t)))
               (t
                (git--failed root args code output errors)
                (puthash :rows-read nil state)
                (puthash :said "Git could not say which: $ shows why" state)))
              ;; Reading many takes most of the time there is, and so does
              ;; writing them.
              (git--later (lambda () (funcall then t))))
            :most git-log--most-text :typed (gethash :only state)))))))))

(defun git-log--take (state output refs)
  "Keep in STATE the commits git log printed in OUTPUT, when the branches were
as REFS says."
  (let ((read (git-log--parse output (plist-get (gethash :what state) :path)
                              (gethash :count state))))
    (puthash :rows-read (car read) state)
    (puthash :more (cdr read) state)
    (puthash :said (unless (car read) "There are none") state)
    (puthash :refs refs state)))

;; ---------------------------------------------------------------------------
;; Writing it
;; ---------------------------------------------------------------------------

(defconst git-log--author-width 16
  "How many columns the author of a commit takes at most.")

(defun git-log--title (state)
  "Return the first line of STATE, which says what commits it has."
  (let* ((what (gethash :what state)) (path (plist-get what :path))
         (lines (plist-get what :lines)) (only (gethash :only state)))
    (concat
     (cond
      ((plist-get what :reflog) "Where HEAD has been")
      (lines (format (if (= (car lines) (cdr lines))
                         "Commits that changed line %d of %s"
                       "Commits that changed lines %d to %s")
                     (car lines)
                     (if (= (car lines) (cdr lines)) (git--printable path)
                       (format "%d of %s" (cdr lines) (git--printable path)))))
      (path (concat "Commits that changed " (git--printable path)))
      (t (concat "Commits of "
                 (or (plist-get what :of) (git-branch--current (gethash :root state))
                     "HEAD, on no branch"))))
     (cond ((null only) "")
           ((string-prefix-p "-" only) (concat ", only " only))
           (t (format ", only about \"%s\"" only))))))

(defun git-log--refs (text)
  "Return the names of TEXT, those git says a commit has, each (NAME . FACE)."
  (delq nil
        (mapcar
         (lambda (name)
           (let* ((here (string-prefix-p "HEAD -> " name))
                  (ref (string-remove-prefix "HEAD -> " name))
                  (short (lambda (kind) (substring ref (length kind)))))
             (cond
              ((string-prefix-p "refs/heads/" ref)
               (cons (concat (if here "HEAD -> " "") (funcall short "refs/heads/")) 'git-branch))
              ;; Which branch another repository begins from.
              ((string-match-p "^refs/remotes/[^/]+/HEAD$" ref) nil)
              ((string-prefix-p "refs/remotes/" ref)
               (cons (funcall short "refs/remotes/") 'git-remote))
              ((string-prefix-p "tag: refs/tags/" ref)
               (cons (concat "tag: " (funcall short "tag: refs/tags/")) 'git-tag))
              ((equal ref "HEAD") '("HEAD" . git-branch))
              ((not (equal ref "")) (cons (string-remove-prefix "refs/" ref) 'git-tag)))))
         (split-string text ", "))))

(defun git-log--rows (state)
  "Return the lines of the log STATE, each (TEXT . ITEM), and keep in it where
the names of its branches are."
  (let* ((read (gethash :rows-read state)) (marks nil) (line 2) (last nil) (rows nil)
         (hash 7) (author 0) (date 10))
    (dolist (row read)
      (when (cdr row)
        (setq hash (max hash (length (plist-get (cdr row) :name)))
              date (max date (length (plist-get (cdr row) :date)))
              author (max author (min git-log--author-width
                                      (string-width (plist-get (cdr row) :author)))))))
    ;; Before the graph: the hash, the date and the author.
    (let ((margin (string-pad "" (+ hash 1 date 1 author 2))))
      (dolist (row read)
        (setq line (+ line 1))
        (let ((graph (car row)) (commit (cdr row)))
          (if (null commit)
              (push (cons (concat margin graph) last) rows)
            (let* ((before (concat (string-pad (plist-get commit :name) hash) " "
                                   (plist-get commit :date) " "
                                   (string-pad (truncate-string-to-width
                                                (plist-get commit :author) author nil nil t)
                                               author)
                                   "  " graph))
                   (refs (git-log--refs (plist-get commit :refs))) (at (length before)))
              (dolist (ref refs)
                (push (list line (+ at 1) (+ at 1 (length (car ref))) (cdr ref)) marks)
                (setq at (+ at 2 (length (car ref)))))
              (setq last (append '(:kind commit :section log) commit))
              (push (cons (concat before
                                  (if refs (concat "(" (string-join (mapcar 'car refs) ", ") ") ")
                                    "")
                                  (plist-get commit :subject))
                          last)
                    rows))))))
    (puthash :marks marks state)
    (append (list (list (git-log--title state)) (list ""))
            (reverse rows)
            (cond ((gethash :said state) (list (list (gethash :said state))))
                  ((null (gethash :refs state)) (list (list "Git is reading them")))
                  ((null (gethash :more state)) nil)
                  ((< (gethash :count state) git-log--most)
                   '(("+ shows more of them" :kind more)))
                  (t '(("There are others: / leaves only some")))))))

(defun git-log--draw (state)
  "Write STATE in the current buffer, a log."
  (git--draw state)
  (remove-overlays 'git-log)
  (dolist (mark (gethash :marks state))
    (let ((start (line-column-to-position (nth 0 mark) 0)))
      (make-overlay (+ start (nth 1 mark)) (+ start (nth 2 mark)) (nth 3 mark) nil 'git-log)))
  (when (and (gethash :refs state) (null (gethash :shown state)))
    (puthash :shown t state)
    (goto-line 3)))

(defun git-log--reread (done)
  "Read again the commits of the current log, and call DONE as `git--refresh'
wants it called."
  (let ((state (git--state)))
    (git-log--read
     state
     (lambda (read)
       (funcall done (when read
                       ;; Something else may be shown here meanwhile.
                       (lambda () (when (eq (git--state) state) (git-log--draw state)))))))))

(defun git-log--open (root what show &optional only)
  "List the commits of the repository at ROOT that WHAT says, ONLY those it asks
for when given, in a buffer shown with SHOW, which is given its name and selects
its window. It is there at once, as in a long history git takes a while."
  (let ((name (git--buffer root "git-log" 'git-log-mode))
        (state (git--make-state root 'git-log--rows)))
    (puthash :what what state)
    (puthash :only only state)
    (puthash :count git-log-commits state)
    (with-current-buffer name
      (lambda ()
        (buffer-put 'git-state state)
        (buffer-put 'git-read 'git-log--reread)
        ;; What it was asking for is of no use any more.
        (buffer-put 'git-reading nil)
        (git-log--draw state)
        (goto-char (point-min))))
    (funcall show name)
    (git--refresh name)))

;; ---------------------------------------------------------------------------
;; What to list
;; ---------------------------------------------------------------------------

(defcommand git-log (&optional ask) ("P")
  "List the commits of the branch you are on, the last first, with how other
branches came into it. With ASK, C-u, ask for another branch, as
`git-log-revision' does."
  (if ask (git-log-revision)
    (git--with-root (lambda (root) (git-log--open root nil 'git--show)))))

(defcommand git-log-all () nil
  "List the commits of every branch, and how they part and come together."
  (git--with-root
   (lambda (root)
     (git-log--open root '(:of "every branch" :args ("--branches" "--remotes" "--tags" "HEAD"))
                    'git--show))))

(defcommand git-log-revision (&optional revision only) nil
  "List the commits of REVISION, a branch, a tag or any other commit, asked for
when it is not given: that one and those before it. A..B has those of B that A
has not. ONLY says which of them, as what is typed at `git-log-only'.

Example:
  (git-log-revision \"origin/main..main\")   ; what is not there yet
  (git-log-revision \"HEAD\" \"--since=yesterday\")"
  (git--with-root
   (lambda (root)
     (let ((show (lambda (revision)
                   (git-log--open root (list :of revision :args (list revision)) 'git--show
                                  only))))
       (if revision
           (funcall show revision)
         (git--read-revision root "Commits of:" show "HEAD"))))))

(defcommand git-reflog () nil
  "List the commits the repository has been at, the last first: also those no
branch has any more, after a rebase or a reset, until git throws them away, in
some weeks."
  (git--with-root
   (lambda (root) (git-log--open root '(:reflog t :args ("HEAD")) 'git--show))))

(defun git-log--file-here ()
  "Return (ROOT PATH) for the file this buffer visits, or is a version of, or
for that of this line in a view of git; or nil, saying why there is none."
  (let ((path (plist-get (plist-get (git--item) :file) :path)))
    (cond (path (list (buffer-get 'git-root) path))
          ((git--state) (message "No file on this line") nil)
          (t (git-diff--here)))))

(defcommand git-log-file () nil
  "List the commits that changed this file, in the window beside, also when it
had another name; with the region, those that changed the lines it is over. In
a view of git, those of the file on this line. There v shows the file as it was
in a commit, and e beside what it is now."
  (let ((here (git-log--file-here)) (view (git--state))
        (lines (when (and (use-region-p) (not (git--state))) (diff--region-lines)))
        (buffer (current-buffer)))
    (when here
      (let* ((root (nth 0 here)) (path (nth 1 here))
             (show (lambda (lines)
                     (git-log--open root (list :path path :lines lines :args '("HEAD"))
                                    (if view 'git--show 'git-diff--beside)))))
        (deactivate-mark)
        (if (null lines)
            (funcall show nil)
          ;; Git counts them in the last commit, which may have others.
          (git-diff--find-version
           root "HEAD" path "HEAD"
           (lambda (target)
             (diff--with-buffer
              target
              (lambda (old)
                (let ((place (lambda (line) (git-diff--line-in old buffer line))))
                  (funcall show (cons (funcall place (nth 0 lines))
                                      (funcall place (nth 1 lines))))))))))))))

(defun git-log--state ()
  "Return what the current log keeps, or nil, saying that this is not one."
  (if (eq (major-mode) 'git-log-mode) (git--state)
    (message "This is not a log")
    nil))

(defun git-log--ask-again (state count)
  "Read again STATE, the current log, with COUNT commits."
  (puthash :count count state)
  (puthash :refs nil state)
  (git--refresh (current-buffer)))

(defcommand git-log-more () nil
  "Show twice as many commits in this log."
  (let ((state (git-log--state)))
    (cond
     ((null state))
     ((null (gethash :more state)) (message "There are no more"))
     ((>= (gethash :count state) git-log--most)
      (message "More than %d are too many to be shown: / leaves only some" git-log--most))
     (t (git-log--ask-again state (min git-log--most (* 2 (gethash :count state))))))))

(git--on-visit 'more (lambda (item stay) (git-log-more)))

(defconst git-log--options
  '(("--author=" . "of who has this in the name or in the address")
    ("--since=" . "not before 2026-12-01, \"2 weeks ago\", yesterday")
    ("--until=" . "not after")
    ("--grep=" . "with a match of this regular expression in the message")
    ("-S" . "that add this text, or take it away")
    ("-G" . "with a match of this regular expression in what changed")
    ("--no-merges" . "without the merges")
    ("--merges" . "the merges and no other")
    ("--first-parent" . "without those that came with a merge")
    ("-- " . "that changed this file or directory"))
  "What `git-log-only' offers, and what it leaves.")

(defun git-log--complete (typed state)
  "Return what TYPED, options of git log, can go on as: with the authors of the
commits of STATE after --author=."
  (let* ((from (if (string-match "^.*\\s" typed) (match-end 0) 0))
         (before (substring typed 0 from)) (word (substring typed from))
         (offered (if (string-prefix-p "--author=" word)
                      (mapcar (lambda (name) (list (format "--author=\"%s\"" name)))
                              (seq-uniq (delq nil (mapcar (lambda (row)
                                                            (plist-get (cdr row) :author))
                                                          (gethash :rows-read state)))))
                    git-log--options)))
    (mapcar (lambda (option) (cons (concat before (car option)) (cdr option)))
            (fuzzy-filter word offered))))

(defcommand git-log-only () nil
  "Ask which of its commits this log is to show. A text is looked for in their
messages, capitals or not. What begins with - goes to git log as it is: --author=ada,
--since=\"2 weeks ago\", -S\"a text\" that they add or take away, -- core/src for
those that changed something there. An empty answer shows them all again."
  (let ((state (git-log--state)) (view (current-buffer)))
    (when state
      (minibuffer-read
       "Only the commits with:"
       (lambda (typed)
         (when (eq (git--state view) state)
           (puthash :only (unless (string-blank-p typed) (string-trim typed)) state)
           (with-current-buffer view (lambda () (git-log--ask-again state git-log-commits)))))
       (lambda (typed) (git-log--complete typed state))
       :key 'git-log-only :initial (gethash :only state)))))

;; ---------------------------------------------------------------------------
;; The file as it was
;; ---------------------------------------------------------------------------

(defun git-log--commit ()
  "Return the item of the commit on this line, or nil, saying that there is
none."
  (let ((item (git--item)))
    (if (eq (plist-get item :kind) 'commit) item
      (message "No commit on this line")
      nil)))

(defun git-log--named (root item then)
  "Call THEN with the path that the file whose history this log is had in the
commit ITEM. The history of some lines goes on under the names it had before,
and does not say them: what has renamed it since that commit does."
  (let* ((what (gethash :what (git--state))) (path (plist-get what :path)))
    (if (null (plist-get what :lines))
        (funcall then (plist-get item :path))
      (git--start
       root (list "log" "--follow" "--diff-filter=R" "--name-status" "--format="
                  "--no-show-signature" (concat (plist-get item :hash) "..HEAD") "--" path)
       (lambda (code output errors)
         ;; The last one first: each R100, the name before, and the one after.
         (let ((oldest (car (last (git--lines output)))))
           (funcall then (if oldest (diff--unquote (nth 1 (split-string oldest "\t")))
                           path))))))))

(defun git-log--with-version (then)
  "Call THEN with the file whose history this log is as it was in the commit on
this line, a side of a diff; the path it has now; and the line to go to there,
that of point where the file is open."
  (let* ((root (buffer-get 'git-root)) (item (git-log--commit)) (path (plist-get item :path)))
    (cond
     ((null item))
     ((null path) (message "This is not the history of a file: C-x v l there makes it"))
     ((plist-get item :gone)
      (message "%s was taken away by this commit" (git--printable path)))
     (t
      (let* ((now (expand-file-name (plist-get (gethash :what (git--state)) :path) root))
             (buffer (get-file-buffer now))
             (line (if buffer (with-current-buffer buffer 'line-number-at-pos) 1)))
        (git-log--named
         root item
         (lambda (path)
           (git-diff--find-version root (plist-get item :hash) path (plist-get item :name)
                                   (lambda (target) (funcall then target now line))))))))))

(defcommand git-log-version () nil
  "Show the file whose history this is as it was in the commit on this line, in
the window beside; q there closes it."
  (git-log--with-version
   (lambda (target now line)
     (git-diff--show-target target (get-file-buffer now) line))))

(defcommand git-log-compare () nil
  "Show the file whose history this is side by side with what it was in the
commit on this line, as `git-compare-file' does."
  (git-log--with-version
   (lambda (target now line)
     (if (file-exists-p now)
         (compare--targets target (cons 'file now) line)
       (message "%s is not there any more" (abbreviate-file-name now))))))

;; ---------------------------------------------------------------------------
;; Doing something of a commit
;; ---------------------------------------------------------------------------

(defun git-log--chosen ()
  "Return the names of the commits a command is about, as they are listed: those
the region is over, the one on this line, or the one this buffer shows."
  (let* ((state (git--state)) (kind (when state (gethash :kind state)))
         (lines (if (use-region-p) (diff--region-lines)
                  (list (line-number-at-point) (line-number-at-point))))
         (line (nth 0 lines)) (last nil) (names nil))
    (if (plist-get kind :commit)
        (list (plist-get kind :new))
      (while (<= line (nth 1 lines))
        (let ((item (git--item line)))
          (when (and (eq (plist-get item :kind) 'commit) (not (eq item last)))
            (push (plist-get item :name) names)
            (setq last item)))
        (setq line (+ line 1)))
      (reverse names))))

(defun git-log--on-commits (revision then)
  "Call THEN with the repository here, once its files are saved and nothing
changes it any more; the branch it is on, or HEAD; and the commit REVISION, or
those a command is about, each (HASH NAME PARENTS SUBJECT)."
  (let ((names (if revision (list revision) (git-log--chosen))))
    (if (null names)
        (message "No commit on this line")
      (git-branch--ready-here
       (lambda (root)
         (deactivate-mark)
         (let ((what (plist-get (git--doing root) :what)))
           (if what
               (message "Settle the %s first: %s gives it up" what
                        (if (eq what 'merge) "m a" "r a"))
             (let ((args (append '("log" "--no-walk=unsorted" "--no-show-signature" "--no-patch"
                                   "--format=%H%x00%h%x00%P%x00%s")
                                 names '("--"))))
               (git--start
                root args
                (lambda (code output errors)
                  (if (equal code 0)
                      (funcall then root (or (git-branch--current root) "HEAD")
                               (git-log--without-merged (git--pairs output)))
                    (git--failed root args code output errors))))))))))))

(defun git-log--without-merged (commits)
  "Return COMMITS, as `git-log--on-commits' gives them, without the merges of
others among them: what those brought is in the others."
  (seq-remove (lambda (commit)
                (seq-find (lambda (parent) (assoc parent commits))
                          (cdr (split-string (nth 2 commit) " "))))
              commits))

(defun git-log--called (commits)
  "Return how a question calls COMMITS, as `git-log--on-commits' gives them."
  (if (cdr commits)
      (format "these %d commits" (length commits))
    (format "%s \"%s\"" (nth 1 (car commits))
            (truncate-string-to-width (git--printable (nth 3 (car commits))) 40 nil nil t))))

(defun git-log--apart (root commits then)
  "Call THEN with those of COMMITS the branch of the repository at ROOT has, and
those it has not."
  (git--all
   (mapcar (lambda (commit)
             (lambda (done)
               (git--start root (list "merge-base" "--is-ancestor" (nth 0 commit) "HEAD")
                           (lambda (code output errors) (funcall done (equal code 0))))))
           commits)
   (lambda (answers)
     (let ((has nil) (lacks nil))
       (dolist (commit commits)
         (if (pop answers) (push commit has) (push commit lacks)))
       (funcall then (reverse has) (reverse lacks))))))

(defun git-log--make-again (root what commits said empty)
  "Have git make a commit from each of COMMITS at ROOT, with WHAT, cherry-pick
or revert, and say SAID; or EMPTY, when it stops at one that changes nothing."
  (git-branch--do
   root
   (append (list what)
           (when (equal what "revert") '("--no-edit"))
           ;; What a merge changed is what it brought to the branch it was made
           ;; on; it is allowed for the others too.
           (when (seq-find (lambda (commit) (string-search " " (nth 2 commit))) commits)
             '("--mainline" "1"))
           (mapcar 'car commits))
   said
   :then (lambda (well)
           (when (and (not well) (git--doing root))
             (git-branch--conflicts
              root
              (lambda (files)
                (unless files
                  (git--hide-output root)
                  (message "%s: r s leaves it out, r a gives up" empty))))))))

(defcommand git-cherry-pick (&optional revision) nil
  "Make the commit on this line again on the branch you are on, with what it
changed and its message; with the region over several, each of them, the
oldest first. REVISION is another one to make again.

Example:
  (git-cherry-pick \"topic\")   ; the last commit of topic"
  (git-log--on-commits
   revision
   (lambda (root branch commits)
     (git-log--apart
      root commits
      (lambda (has lacks)
        (if (null lacks)
            (message "%s has %s already" branch (git-log--called has))
          (y-or-n
           (format "Bring %s to %s?" (git-log--called lacks) branch)
           (lambda ()
             (git-log--make-again
              root "cherry-pick" (reverse lacks)
              (if (cdr lacks) (format "%d commits brought to %s" (length lacks) branch)
                (format "Brought to %s: %s" branch (git--printable (nth 3 (car lacks)))))
              (format "%s has what this commit changed already" branch)))
           nil)))))))

(defcommand git-revert (&optional revision) nil
  "Undo what the commit on this line changed, with another commit that says so;
with the region over several, each of them, the last first. REVISION is another
one to undo. The history stays as it is, for those who have it already.

Example:
  (git-revert \"HEAD\")"
  (git-log--on-commits
   revision
   (lambda (root branch commits)
     (git-log--apart
      root commits
      (lambda (has lacks)
        (if (null has)
            (message "%s has not %s: there is nothing to undo" branch (git-log--called lacks))
          (y-or-n
           (format "Undo %s on %s, with %s?" (git-log--called has) branch
                   (if (cdr has) (format "%d others" (length has)) "another commit"))
           (lambda ()
             (git-log--make-again
              root "revert" has
              (if (cdr has) (format "%d commits undone" (length has))
                (format "Undone: %s" (git--printable (nth 3 (car has)))))
              "What this commit changed is not there any more"))
           nil)))))))

(defcommand git-reset (&optional revision) nil
  "Have the branch you are on end at the commit on this line, or at REVISION,
and leave out of it those after that. Ask what is to be of what they changed:
staged, in the files and not staged, or gone from them. What is not committed
stays in any case, and `git-reflog' lists the commits left out.

Example:
  (git-reset \"HEAD~1\")   ; the last commit is not there any more"
  (git-log--on-commits
   revision
   (lambda (root branch commits)
     (let* ((commit (car commits)) (hash (nth 0 commit)) (name (nth 1 commit)))
       (if (cdr commits)
           (message "A branch ends at one commit: the region is over %d" (length commits))
         (git--all
          (list (git--asking root "rev-parse" "--short" "HEAD")
                (git--asking root "rev-list" "--count" (concat hash "..HEAD"))
                (git--asking root "rev-list" "--count" (concat "HEAD.." hash)))
          (lambda (answers)
            (let* ((before (string-trim (or (nth 0 answers) "")))
                   (counts (mapcar (lambda (answer)
                                     (string-to-number (string-trim (or answer "0"))))
                                   (cdr answers)))
                   (out (nth 0 counts)) (in (nth 1 counts))
                   (reset (lambda (how)
                            (git-branch--do
                             root (list "reset" "--quiet" how name "--")
                             (format "%s ends at %s now, and before at %s: l r lists it"
                                     branch name before)))))
              (cond
               ((and (= out 0) (= in 0)) (message "%s ends there already" branch))
               ((= out 0)
                (y-or-n (format "Have %s go on to %s, %s after?" branch
                                (git-log--called commits) (git-branch--count in))
                        (lambda () (funcall reset "--keep")) nil))
               (t
                (ask-buttons
                 (format "End %s at %s? %s left out of it. What %s changed:" branch
                         (git-log--called commits)
                         (concat (git-branch--count out) (if (= out 1) " is" " are"))
                         (if (= out 1) "it" "they"))
                 (list (list "Stays, staged" (lambda () (funcall reset "--soft")) "s")
                       (list "Stays, not staged" (lambda () (funcall reset "--mixed")) "u")
                       (list "Goes away" (lambda () (funcall reset "--keep")) "g")
                       (list "Cancel" nil "c")))))))))))))

(defcommand git-log-branch () nil
  "Make a branch from the commit on this line and go to it: ask its name."
  (let ((item (git-log--commit)))
    (when item (git-branch-create (plist-get item :name)))))

(defcommand git-log-diff () nil
  "Show what the files have different from the commit on this line; with the
region over several, what has changed from the first of them to the last. In
the history of a file, only that file."
  (let* ((names (git-log--chosen)) (path (plist-get (gethash :what (git--state)) :path))
         (item (git--item)) (then (plist-get item :path)))
    (if (null names)
        (message "No commit on this line")
      (deactivate-mark)
      (git-diff--all (git-diff--since (if (cdr names)
                                          (concat (car (last names)) ".." (car names))
                                        (car names)))
                     (when path (delete-dups (delq nil (list path then))))))))

(defcommand git-copy-hash (&optional reference) ("P")
  "Copy the hash of the commit on this line, all of it. With REFERENCE, C-u,
copy how a message speaks of it: a short hash, the subject and the date."
  (let ((name (car (git-log--chosen))))
    (if (null name)
        (message "No commit on this line")
      (git--start
       (buffer-get 'git-root)
       (list "log" "-1" "--no-show-signature" "--no-patch"
             (if reference "--format=%h (%s, %as)" "--format=%H") name "--")
       (lambda (code output errors)
         (when (equal code 0) (git--copy (string-trim output))))))))

;; ---------------------------------------------------------------------------
;; Keys, menus and colours
;; ---------------------------------------------------------------------------

(dolist (binding (append
                  git-diff--keys git-commit--keys git-branch--keys
                  '(("n" . git-next) ("p" . git-previous)
                    ("<ret>" . git-visit) ("o" . git-visit-beside) ("<space>" . git-visit-beside)
                    ("+" . git-log-more) ("/" . git-log-only)
                    ("v" . git-log-version) ("e" . git-log-compare)
                    ("d d" . git-log-diff) ("b c" . git-log-branch) ("c f" . git-commit-fixup)
                    ("!" . git-command) ("$" . git-show-output)
                    ("g" . git-refresh) ("?" . describe-mode) ("q" . quit-window))))
  (define-key 'git-log-mode (car binding) (cdr binding)))

(dolist (mode '(git-status-mode git-log-mode git-diff-mode))
  (dolist (binding '(("l l" . git-log) ("l a" . git-log-all) ("l o" . git-log-revision)
                     ("l f" . git-log-file) ("l r" . git-reflog)))
    (define-key mode (car binding) (cdr binding))))
(dolist (mode '(git-status-mode git-log-mode))
  (dolist (binding '(("A" . git-cherry-pick) ("V" . git-revert) ("X" . git-reset)
                     ("w" . git-copy-hash)))
    (define-key mode (car binding) (cdr binding))))

(put 'git-log-mode 'double-click-command 'git-visit)

;; The `menus' page.
(dolist (mode '(git-status-mode git-log-mode git-diff-mode))
  (dolist (entry '((("--history") . nil)
                   (("History" "This Branch") . git-log)
                   (("History" "Every Branch") . git-log-all)
                   (("History" "Another Branch...") . git-log-revision)
                   (("History" "This File") . git-log-file)
                   (("History" "Where HEAD Has Been") . git-reflog)))
    (menu-bar-add (cons "Git" (car entry)) (cdr entry) nil :mode mode)))
(dolist (entry '(("--commit" . nil) ("Show the Commit" . git-visit)
                 ("Differences From It" . git-log-diff)
                 ("The File as It Was" . git-log-version)
                 ("The File Beside What It Was" . git-log-compare)
                 ("Only Some..." . git-log-only) ("More" . git-log-more)
                 ("--do" . nil) ("New Branch From Here..." . git-log-branch)
                 ("Bring to This Branch..." . git-cherry-pick) ("Undo..." . git-revert)
                 ("End This Branch Here..." . git-reset) ("Copy the Hash" . git-copy-hash)
                 ("--git" . nil) ("Run Git..." . git-command)
                 ("What Git Said" . git-show-output) ("Refresh" . git-refresh)
                 ("Close" . quit-window)))
  (menu-bar-add (list "Git" (car entry)) (cdr entry) nil :mode 'git-log-mode))
(dolist (mode '(git-status-mode git-log-mode))
  (dolist (entry '(("Bring to This Branch..." . git-cherry-pick) ("Undo..." . git-revert)
                   ("End This Branch Here..." . git-reset) ("Copy the Hash" . git-copy-hash)))
    (context-menu-add mode (car entry) (cdr entry) '(eq (plist-get (git--item) :kind) 'commit))))
(context-menu-add 'git-log-mode "Show the Commit" 'git-visit
                  '(eq (plist-get (git--item) :kind) 'commit))
(context-menu-add 'git-log-mode "New Branch From Here..." 'git-log-branch
                  '(eq (plist-get (git--item) :kind) 'commit))

(add-syntax-rule 'git-log-mode "^(?:Commits|Where HEAD) .*$" 'git-section)
(add-syntax-rule 'git-log-mode "^[0-9a-f]{4,40} " 'git-hash)
(add-syntax-rule 'git-log-mode "^[0-9a-f]{4,40} +([0-9-]{10}(?: [0-9]{2}:[0-9]{2})?) " 'git-date 1)
(add-syntax-rule 'git-log-mode "^[0-9a-f]{4,40} +[0-9-]{10} (\\S.*?)  " 'git-author 1)

(define-face 'git-tag "yellow" nil '("bold"))
(define-face 'git-date "bright-black")
(define-face 'git-author "magenta")

(log "git-log loaded")
(provide 'git-log)
