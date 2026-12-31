;;; git --- what a repository has changed, staged a file, a hunk or a line at
;;; a time.
;;;
;;; `git-status' lists what a repository has changed since the last commit.
;;; Each file opens into its hunks, and files, hunks and lines are staged,
;;; unstaged and thrown away there; `git-command' runs any other command. Git
;;; runs beside the editor: `git--start' asks it for something, `git--do' has
;;; it change something, and a view, a buffer that `git--refresh' reads and
;;; writes again, shows what it answered. User manual: the `git' page. Design:
;;; `doc/architettura-editor.typ, <mod-git>`.

(require 'commands)
(require 'debug)
(require 'diff)

(make-mode 'git-status-mode)
(make-mode 'git-output-mode)

(defvar git-program "git"
  "The program run for every command of git: a name looked for in PATH, or a
path.")

(defvar git-recent-commits 10
  "How many commits `git-status' lists when there are none to push; 0 for
none.")

(define-hook "git-change-functions"
  "Run once commands of git asked for here have changed a repository, with its
top directory, for what shows something of it to be brought up to date."
  :arguments '(root)
  :scope 'global)

;; ---------------------------------------------------------------------------
;; Running git
;; ---------------------------------------------------------------------------
;;
;; Git runs beside the editor and answers when it has done. What only reads
;; runs as it is asked for; what changes a repository waits its turn, in the
;; order of the keys, since git locks the index while it writes it.

(defconst git--options
  '("--no-pager" "-c" "core.quotePath=false" "-c" "color.ui=false"
    "-c" "log.showSignature=false" "-c" "diff.suppressBlankEmpty=false")
  "What every command of git is given before its name.")

(defconst git--environment
  '("GIT_OPTIONAL_LOCKS=0" "GIT_TERMINAL_PROMPT=0" "GIT_EDITOR=:" "GIT_SEQUENCE_EDITOR=:"
    "GIT_DIR" "GIT_WORK_TREE" "GIT_INDEX_FILE" "GIT_PREFIX")
  "The environment of every git: it asks nothing at a terminal and opens no
editor, and the repository is that of the directory it runs in, also when
this editor was started by git itself.")

;; How many have been started, to give each a name, and how many run now, or
;; have an answer that `git--later' is to read.
(setq git--count 0 git--running 0)

;; What is changing a repository, or waits to, by its directory: see
;; `git--queue'.
(setq git--waiting (make-hash-table :test 'equal))

(defconst git--most-text 500000
  "How many characters are read of what a command prints: what reads them has
only so long.")

(defun git--start (root args then &rest options)
  "Run git with ARGS in ROOT, and call THEN with its exit code, what it printed
and the lines of its errors once it has ended: in place of the code killed,
lost, nil when it could not be started, or long when it printed more than is
read and was stopped there. Return the name of its process, or nil when there
is none. OPTIONS are :input, a string for it to read;
:coding, that of what it reads and prints, UTF-8 unless given; :most, how much
is read, `git--most-text' unless given; :askpass, for it to ask for a password;
:typed, when ARGS were, and * in a path stands for any text; and :changes, when
it changes something: it is not stopped then, and leaving the editor asks about
it. Any other path, after --, stands for itself."
  (let ((name (format "git-%s-%d" (car args) (setq git--count (+ git--count 1))))
        (input (plist-get options :input)) (changes (plist-get options :changes))
        (most (or (plist-get options :most) git--most-text))
        ;; Only with paths: what git runs itself, a hook as well as the parts
        ;; of stash, is told the same, and has patterns of its own.
        (paths (and (member "--" args) (not (plist-get options :typed))))
        (output nil) (errors nil) (started nil) (size 0) (long nil))
    (setq git--running (+ git--running 1))
    (with-directory root
      (lambda ()
        (setq started
              (process-start
               name git-program
               (append git--options (when paths '("--literal-pathspecs")) args)
               (lambda (_ kind value)
                 (cond
                  ((eq kind 'output)
                   (setq size (+ size (length value)))
                   (cond ((<= size most) (push value output))
                         ((not (or long changes)) (setq long t) (process-stop name))))
                  ((eq kind 'error) (push value errors))
                  (t
                   (setq git--running (- git--running 1))
                   (when changes (git--forget root))
                   (funcall then (cond (long 'long) ((consp value) (nth 1 value)) (t value))
                            (string-join (reverse output)) (reverse errors)))))
               'chunks :environment git--environment
               :coding (or (plist-get options :coding) 'utf-8)
               :askpass (plist-get options :askpass) :query changes))))
    (cond
     (started
      (when input (process-send name input))
      (process-close-input name)
      name)
     (t
      (setq git--running (- git--running 1))
      (funcall then nil "" nil)
      nil))))

(defun git--forget (path)
  "Have what another machine has said of PATH, and of what is under it, asked there
again: the answers are kept for a moment, and git changes the files there."
  (when (file-remote-p path) (remote-forget-cache path)))

(defun git--later (function)
  "Call FUNCTION in a moment, with all the time a command has: what was spent to
read an answer does not count."
  (setq git--running (+ git--running 1))
  (run-with-timer 0 nil (lambda ()
                          (setq git--running (- git--running 1))
                          (funcall function))))

(defun git--do (root args &optional then &rest options)
  "Run git with ARGS, which change the repository at ROOT, once what was asked
for before is done, with OPTIONS as `git--start' takes them. Then call THEN,
if given, with what it printed, or show what went wrong."
  (git--queue root (lambda (done) (apply 'git--change root args then done options))))

(defun git--queue (root job)
  "Call JOB once nothing that was asked for before is changing the repository at
ROOT, with a function it calls when it is done itself. When no more of them
wait, run `git-change-functions'."
  (let ((waiting (gethash root git--waiting)))
    (puthash root (append waiting (list job)) git--waiting)
    (unless waiting (git--next root))))

(defun git--next (root)
  "Call the first of the jobs that wait for the repository at ROOT."
  (funcall (car (gethash root git--waiting))
           (lambda ()
             (puthash root (cdr (gethash root git--waiting)) git--waiting)
             (if (gethash root git--waiting)
                 (git--next root)
               (run-hook-with-args "git-change-functions" root)))))

(defun git--after (root then)
  "Call THEN once nothing that was asked for before is changing the repository at
ROOT: now, when nothing is."
  (if (gethash root git--waiting)
      (git--queue root (lambda (done) (unwind-protect (funcall then) (funcall done))))
    (funcall then)))

(defun git--change (root args then done &rest options)
  "Run git with ARGS, which change the repository at ROOT, as `git--do' does but
at once: what calls it is a job, whose DONE is called after THEN."
  (apply 'git--start root args
         (lambda (code output errors)
           (unwind-protect (git--ended root args code output errors then)
             (funcall done)))
         :changes t options))

(defun git--ended (root args code output errors then)
  "Keep what git said, run with ARGS at ROOT, in the buffer of its output, and
call THEN with it, or show it when CODE says that it failed."
  (let ((line (git--log root args code output errors)))
    (cond
     ((equal code 0)
      (git--hide-output root)
      (when then (funcall then output)))
     ((eq code 'killed) (message "git %s was stopped" (car args)))
     (code (git--show-failure root args line output errors)))))

(defun git--lines (text)
  "Return the lines of TEXT that have something on them, without the codes that
erase in a terminal what git has written before."
  (seq-remove (lambda (line) (string-blank-p line))
              (split-string (replace-regexp-in-string "\r|\x1b\\[K" "\n" text) "\n")))

(defconst git--failure "^(?i:fatale?|errore?|erreur|erro|fehler|schwerwiegend) ?: "
  "What begins the line where git says what went wrong, in the languages it
speaks.")

(defun git--failed (root args code output errors)
  "Keep what git said, run with ARGS at ROOT, which ended with CODE, and say
why it failed: nothing when it was not even started, which has been said."
  (when code
    (git--show-failure root args (git--log root args code output errors) output errors)))

(defun git--show-failure (root args line output errors)
  "Say why git, run with ARGS at ROOT, failed, and show all it said, which is
from LINE on in the buffer of its output, when that is more than a line."
  (let* ((said (git--lines (string-join (append errors (list output)) "\n")))
         (why (or (seq-find (lambda (row) (string-match-p git--failure row)) said)
                  (car (last said)) "it did not say why")))
    (message "git %s: %s" (car args)
             ;; Whatever the language: HEAD is always there but before the first.
             (if (string-match-p "('HEAD'|: HEAD)$" why) "there is no commit yet"
               (replace-regexp-in-string git--failure "" why)))
    (when (cdr said) (git--show-output root line))))

;; ---------------------------------------------------------------------------
;; What git said
;; ---------------------------------------------------------------------------

(defun git--name (root)
  "Return the name of the repository at ROOT: that of its directory."
  (file-name-nondirectory (directory-file-name root)))

(defun git--buffer-name (root what)
  "Return the name of the buffer that shows WHAT of the repository at ROOT:
*NAME-WHAT*, or with a number when another repository of that name has it."
  (let* ((names (all-buffer-names)) (number 1)
         (name (format "*%s-%s*" (git--name root) what)) (found name))
    (while (and (member found names) (not (equal (buffer-get 'git-root found) root)))
      (setq number (+ number 1) found (format "%s<%d>" name number)))
    found))

(defun git--buffer (root what mode)
  "Make the buffer that shows WHAT of the repository at ROOT, in MODE, if it is
not there yet, and return its name."
  (let ((name (git--buffer-name root what)))
    (unless (member name (all-buffer-names))
      (buffer-create name :mode mode :role 'view)
      (with-current-buffer name
        (lambda ()
          (set-buffer-directory root)
          (buffer-put 'git-root root)
          (set-buffer-read-only t))))
    name))

(defun git--edit (function)
  "Call FUNCTION, which writes in the current buffer, one that is only read."
  (set-buffer-read-only nil)
  (unwind-protect (funcall function)
    (set-buffer-modified-p nil)
    (set-buffer-read-only t)))

(defun git--log (root args code output errors)
  "Add to the buffer of the output of git at ROOT the command with ARGS, which
ended with CODE, and what it said; return the line it begins at. Only the
last thousand lines are kept."
  (with-current-buffer (git--buffer root "git-output" 'git-output-mode)
    (lambda ()
      (let ((said (git--lines (string-join (append errors (list output)) "\n"))) (line nil))
        (git--edit
         (lambda ()
           (let ((extra (- (line-number-at-pos (point-max)) 1000)))
             (when (> extra 0)
               (delete-region (point-min) (line-column-to-position (+ extra 1) 0))))
           (goto-char (point-max))
           (setq line (buffer-put 'git-last-line (line-number-at-point)))
           (insert (string-join
                    (append (list (concat "$ git " (string-join (mapcar 'git--quoted args) " ")))
                            said
                            (unless (equal code 0)
                              (list (if (numberp code)
                                        (format "-- ended with code %d" code)
                                      (format "-- %s" (or code "not started")))))
                            '("" ""))
                    "\n"))))
        line))))

(defun git--quoted (arg)
  "Return ARG as it would be typed to a shell."
  (cond ((string-match-p "^[-A-Za-z0-9_./:=@^~%+,]+$" arg) arg)
        ((< (length arg) 60) (concat "'" arg "'"))
        (t (concat "'" (substring arg 0 56) "...'"))))

(defun git--output-window (root)
  "Return the window that shows the output of git at ROOT, or nil."
  (let ((name (git--buffer-name root "git-output")))
    (seq-find (lambda (window) (equal (window-buffer window) name)) (window-list))))

(defun git--show-output (root line)
  "Show the output of git at ROOT from LINE on, in a strip along the bottom."
  (let* ((from (selected-window)) (name (git--buffer root "git-output" 'git-output-mode))
         (lines (with-current-buffer name (lambda () (line-number-at-pos (point-max)))))
         (window (display-buffer-in-strip name (max 5 (min 14 (+ (- lines line) 1))))))
    (when window
      (select-window window)
      (goto-line line)
      (recenter 0)
      (select-window from))))

(defun git--hide-output (root)
  "Close the strip `git--show-failure' opened for the repository at ROOT, once
something has gone well."
  (let ((window (git--output-window root)))
    (when (and window (cdr (window-list)) (not (equal window (selected-window))))
      (delete-window window))))

(defcommand git-show-output () nil
  "Show what git said of the commands run here, the last one at the bottom, or
close the strip that shows it."
  (git--with-root
   (lambda (root)
     (if (git--output-window root)
         (git--hide-output root)
       (let ((name (git--buffer root "git-output" 'git-output-mode)))
         (git--show-output
          root (with-current-buffer name
                 (lambda () (max 1 (- (line-number-at-pos (point-max)) 12))))))))))

;; ---------------------------------------------------------------------------
;; The repository
;; ---------------------------------------------------------------------------

(defun git-root (&optional directory)
  "Return the top directory of the repository DIRECTORY is in, the working
directory when it is not given, or nil when it is in none.

Example:
  (git-root \"~/src/rsedit/core\")"
  (let ((found (locate-dominating-file (or directory (working-directory)) ".git")))
    (when (stringp found) found)))

(defun git--with-root (then)
  "Call THEN with the top directory of the repository the working directory is
in, or offer to make one when it is in none."
  (let ((root (git-root)) (directory (working-directory)))
    (if root
        (funcall then root)
      (y-or-n (format "There is no repository here: make one in %s?"
                      (abbreviate-file-name directory))
              (lambda ()
                (git--do directory '("init")
                         (lambda (output)
                           (locate-dominating-file-forget directory)
                           (funcall then (or (git-root directory) directory)))))
              nil))))

(defun git--directory (root)
  "Return the directory git keeps the repository at ROOT in: .git, or what the
file of that name says in a worktree and in a submodule."
  (let* ((dot (file-name-concat root ".git"))
         (said (unless (file-directory-p dot) (read-file-to-string dot))))
    (file-name-as-directory
     (if (and said (string-match "^gitdir: (.*)" said))
         (expand-file-name (match-string 1 said) root)
       dot))))

(defconst git--nul (char-to-string 0) "What git ends each part with, given -z.")

;; What a file of the status is: a plist with :path and, for one renamed,
;; :from, its names from the top of the repository; :index and :tree, the
;; letters that say what became of it from HEAD to the index and from there
;; to the working tree, "." for nothing; :modes, the three it has in them;
;; :module, what a submodule has different. :state is given instead for one
;; in conflict, with both letters, and for one git does not know, "?"; one in
;; conflict has the :modes of its three versions, and :hashes, those they have.

(defconst git--changed-entry
  (concat "^[12] (.)(.) (....) ([0-7]+) ([0-7]+) ([0-7]+) [0-9a-f]+ [0-9a-f]+ "
          "(?:[RC][0-9]+ )?(?s:(.*))$")
  "What git status says of a file it keeps: the two letters, what a submodule
has, the three modes, two hashes, how much of one renamed is the same, and the
path.")

(defconst git--conflict-entry
  (concat "^u (..) .... ([0-7]+) ([0-7]+) ([0-7]+) [0-7]+ ([0-9a-f]+) ([0-9a-f]+) "
          "([0-9a-f]+) (?s:(.*))$")
  "What git status says of a file in conflict: the two letters, the modes of its
three versions, their hashes, and the path.")

(defun git--read-entry (field)
  "Return the file that FIELD, one of those of git status, is about, but for
the name it was renamed from, or nil."
  (cond
   ((string-match git--changed-entry field)
    (list :path (match-string 7 field) :index (match-string 1 field)
          :tree (match-string 2 field)
          :modes (mapcar (lambda (group) (match-string group field)) '(4 5 6))
          :module (match-string 3 field)))
   ((string-match git--conflict-entry field)
    (let ((modes (mapcar (lambda (group) (match-string group field)) '(2 3 4))))
      (list :path (match-string 8 field) :state (match-string 1 field) :modes modes
            :hashes (mapcar (lambda (group) (match-string group field)) '(5 6 7))
            :module (if (member "160000" modes) "S..." "N..."))))
   ((string-prefix-p "? " field) (list :path (substring field 2) :state "?"))))

(defconst git--most-files 4000
  "How many files a status lists: what writes it has only so long.")

(defun git--read-status (text)
  "Return (HEAD . FILES), what TEXT, printed by git status, says: a plist with
:commit, :branch, :upstream, :ahead and :behind, and :more when there are more
files than are read; and the files."
  (let ((head nil) (files nil) (left git--most-files) (fields (split-string text git--nul)))
    (while fields
      ;; After the last NUL there is nothing, or an entry cut short.
      (when (or (= left 0) (and (null (cdr fields)) (not (equal (car fields) ""))))
        (setq fields nil head (plist-put head :more t)))
      (let ((field (pop fields)))
        (cond
         ((null field))
         ((string-match "^# ([a-z.]+) (?s:(.*))$" field)
          (let ((name (match-string 1 field)) (value (match-string 2 field)))
            (cond
             ((equal name "branch.oid")
              (unless (equal value "(initial)") (setq head (plist-put head :commit value))))
             ((equal name "branch.head")
              (unless (equal value "(detached)") (setq head (plist-put head :branch value))))
             ((equal name "branch.upstream") (setq head (plist-put head :upstream value)))
             ((and (equal name "branch.ab") (string-match "^\\+([0-9]+) -([0-9]+)$" value))
              (setq head (plist-put (plist-put head :ahead (string-to-number
                                                            (match-string 1 value)))
                                    :behind (string-to-number (match-string 2 value))))))))
         (t
          (let ((file (git--read-entry field)))
            (when file
              (setq left (- left 1))
              (push (if (string-prefix-p "2 " field) (plist-put file :from (pop fields)) file)
                    files)))))))
    (cons head (reverse files))))

(defun git--file-text (path)
  "Return the text of the file PATH, or nil when there is none."
  (when (file-exists-p path) (read-file-to-string path)))

(defun git--read-first (path)
  "Return the first line of the file PATH, or nil."
  (let ((text (git--file-text path)))
    (when text (car (split-string text "\n")))))

(defun git--doing (root)
  "Return what the repository at ROOT is in the middle of, or nil: a plist with
:what, one of merge, rebase, cherry-pick, revert and am, and :said, what is
said of it."
  (let* ((git (git--directory root)) (names (progn (git--forget git) (list-dir git)))
         (short (lambda (name)
                  (truncate-string-to-width
                   (or (git--read-first (file-name-concat git name)) "") 9)))
         (branch (lambda (name)
                   (string-remove-prefix
                    "refs/heads/" (or (git--read-first (file-name-concat git name)) "")))))
    (cond
     ((member "rebase-merge/" names)
      (list :what 'rebase
            :said (format "%s onto %s, %s of %s" (funcall branch "rebase-merge/head-name")
                          (funcall short "rebase-merge/onto")
                          (or (git--read-first (file-name-concat git "rebase-merge/msgnum")) "?")
                          (or (git--read-first (file-name-concat git "rebase-merge/end")) "?"))))
     ((member "rebase-apply/" names)
      (list :what (if (file-exists-p (file-name-concat git "rebase-apply/applying")) 'am 'rebase)
            :said (format "%s of %s"
                          (or (git--read-first (file-name-concat git "rebase-apply/next")) "?")
                          (or (git--read-first (file-name-concat git "rebase-apply/last")) "?"))))
     ((member "MERGE_HEAD" names)
      (list :what 'merge
            :said (or (git--read-first (file-name-concat git "MERGE_MSG"))
                      (funcall short "MERGE_HEAD"))))
     ((member "CHERRY_PICK_HEAD" names)
      (list :what 'cherry-pick :said (funcall short "CHERRY_PICK_HEAD")))
     ((member "REVERT_HEAD" names)
      (list :what 'revert :said (funcall short "REVERT_HEAD"))))))

;; ---------------------------------------------------------------------------
;; Reading a diff of git's
;; ---------------------------------------------------------------------------
;;
;; A diff is read as UTF-8 and, when it has bytes that are not, again as
;; windows-1252, which has a character for each byte: each file is then shown
;; in the coding that can read it, and what is sent back to git for it, in
;; that coding, is the same bytes.

(defconst git--diff-options
  '("--no-ext-diff" "--no-textconv" "--no-color" "--submodule=short" "--src-prefix=a/"
    "--dst-prefix=b/")
  "What git is given to write a diff that the diff module and git apply read,
whatever its settings are.")

(defconst git--unreadable (char-to-string 65533)
  "What stands for bytes that are not UTF-8.")

(defconst git--unreadable-bytes (mapconcat 'char-to-string '(239 191 189) "")
  "`git--unreadable' itself, in UTF-8, read as windows-1252.")

(defun git--parse-diff (text)
  "Return the files of the diff TEXT in order, each (:old OLD :new NEW :mode
MODE :head HEAD :body BODY :hunks HUNKS): its names without a/ and b/, nil
for one that is not there; its mode, when it is made or goes away; the text
over the first hunk and that from it on; and the hunks as the diff module has
them, the line of each counted in BODY from 0."
  (let ((name " *git-diff-text*") (files nil)
        ;; What it says between two files of one in conflict that has no lines
        ;; to show would be taken for a line of the first.
        (text (if (string-match-p "(?m)^\\* Unmerged path " text)
                  (replace-regexp-in-string "(?m)^\\* Unmerged path .*\n?" "" text)
                text)))
    (unwind-protect
        ;; Without its last newline, for a last hunk to end where it does.
        (with-current-buffer (diff--fill name (string-remove-suffix "\n" text))
          (lambda ()
            (let* ((contents (diff--contents)) (groups (diff--by-file (diff--hunks)))
                   (between (lambda (from to)
                              (buffer-substring (diff--line-start from) (diff--line-start to)))))
              (dolist (file (mapcar 'identity (nth 0 contents)))
                (let* ((first (plist-get file :hunk))
                       (hunks (when (and groups (= (plist-get (car (car groups)) :file)
                                                   (plist-get file :index)))
                                (pop groups)))
                       (head (funcall between (plist-get file :line)
                                      (or first (plist-get file :limit))))
                       (names (diff--names file))
                       ;; What a line of a renaming names is bare already.
                       (names (if (and (null (plist-get file :new))
                                       (string-match-p "(?m)^(?:rename|copy) from " head))
                                  names
                                (mapcar 'git--bare-name names)))
                       ;; One with no lines to show names both sides all the same.
                       (made (string-match-p "(?m)^new file mode " head))
                       (gone (string-match-p "(?m)^deleted file mode " head)))
                  (push (list :old (unless made (nth 0 names)) :new (unless gone (nth 1 names))
                              :mode (when (string-match "(?m)^(?:new|deleted) file mode ([0-7]+)$"
                                                        head)
                                      (match-string 1 head))
                              :head head
                              :body (if first (funcall between first (plist-get file :limit)) "")
                              :hunks (mapcar (lambda (hunk)
                                               (git--hunk-down hunk (- first)))
                                             hunks))
                        files))))))
      (when (member name (all-buffer-names)) (kill-buffer name)))
    (reverse files)))

(defun git--bare-name (name)
  "Return NAME, from the header of a diff, without the a/ or b/ before it, or
nil for that of a file that is not there."
  (unless (or (null name) (equal name "/dev/null")) (substring name 2)))

(defun git--hunk-down (hunk count)
  "Return HUNK as it is COUNT lines further down."
  (plist-put (plist-put hunk :line (+ (plist-get hunk :line) count))
             :limit (+ (plist-get hunk :limit) count)))

(defun git--count (needle text)
  "Return how many times NEEDLE is in TEXT."
  (- (length (split-string text needle)) 1))

(defun git--read-diff (root args then)
  "Call THEN with the files of the diff git prints given ARGS at ROOT, as
`git--parse-diff' has them, each with :coding, the one it is shown in, and
with how git ended, as `git--start' says it: long when it was stopped in the
middle of the last."
  (git--start
   root args
   (lambda (code output errors)
     (let ((files (git--parse-diff output)))
       (if (not (string-search git--unreadable output))
           (git--later (lambda () (funcall then files code errors)))
         (git--start
          root args
          (lambda (code other errors)
            (let ((others (git--parse-diff other)))
              (git--later
               (lambda ()
                 (funcall then
                          (if (= (length others) (length files))
                              (mapcar (lambda (file) (git--readable file (pop others))) files)
                            files)
                          code errors)))))
          :coding 'windows-1252))))))

(defun git--readable (file other)
  "Return FILE, of a diff read as UTF-8, or OTHER, the same read as
windows-1252, with the names of FILE, when it has bytes that are not UTF-8: a
character that says so may be the file's own, and is then three in OTHER."
  (if (= (git--count git--unreadable (plist-get file :body))
         (git--count git--unreadable-bytes (plist-get other :body)))
      file
    (let ((read other))
      (dolist (key '(:old :new :head))
        (setq read (plist-put read key (plist-get file key))))
      (plist-put read :coding 'windows-1252))))

;; ---------------------------------------------------------------------------
;; Making a patch for the index
;; ---------------------------------------------------------------------------

(defun git--quote-name (name)
  "Return NAME as git writes a name in the header of a patch, with its bytes in
octal where they are not ASCII, so that no coding changes them."
  (concat "\""
          (mapconcat
           (lambda (char)
             (let ((code (aref char 0)))
               (cond ((or (= code 34) (= code 92)) (concat "\\" char))
                     ((and (>= code 32) (< code 127)) char)
                     (t (mapconcat (lambda (byte) (concat "\\" (git--octal byte)))
                                   (git--utf-8 code) "")))))
           (split-string name "") "")
          "\""))

(defun git--octal (byte)
  "Return BYTE as three octal digits."
  (format "%d%d%d" (floor (/ byte 64)) (floor (/ (% byte 64) 8)) (% byte 8)))

(defun git--utf-8 (code)
  "Return the bytes of the character CODE in UTF-8."
  (let ((more (lambda (shift) (+ 128 (% (floor (/ code shift)) 64)))))
    (cond ((< code 128) (list code))
          ((< code 2048) (list (+ 192 (floor (/ code 64))) (funcall more 1)))
          ((< code 65536) (list (+ 224 (floor (/ code 4096))) (funcall more 64) (funcall more 1)))
          (t (list (+ 240 (floor (/ code 262144))) (funcall more 4096) (funcall more 64)
                   (funcall more 1))))))

(defun git--header (old new mode)
  "Return the header of the patch that makes the file OLD the file NEW, names
from the top of the repository, nil for one that is not there, and MODE that
of a file made or taken away."
  (let ((from (git--quote-name (concat "a/" (or old new))))
        (to (git--quote-name (concat "b/" (or new old)))))
    (concat "diff --git " from " " to "\n"
            (cond ((null old) (concat "new file mode " (or mode "100644") "\n"))
                  ((null new) (concat "deleted file mode " (or mode "100644") "\n"))
                  (t ""))
            "--- " (if old from "/dev/null") "\n"
            "+++ " (if new to "/dev/null") "\n")))

(defun git--end-lines (entries reverse)
  "Return ENTRIES, lines of a hunk some of whose changes were left out, with a
newline for each that had none, being the last, and has others after it on the
side the patch makes, the new one or the old one with REVERSE: one that was
there already is taken away and put back with it."
  (let ((there (if reverse "+" "-")) (rest entries) (ended nil))
    (while rest
      (let* ((entry (pop rest)) (sign (nth 0 entry)))
        (cond
         ((not (and (nth 2 entry) (not (equal sign there))
                    (seq-find (lambda (other) (not (equal (nth 0 other) there))) rest)))
          (push entry ended))
         ((equal sign " ")
          (push (list "-" (nth 1 entry) (not reverse)) ended)
          (push (list "+" (nth 1 entry) reverse) ended))
         (t (push (list sign (nth 1 entry) nil) ended)))))
    (reverse ended)))

(defun git--patch (file pairs from to reverse)
  "Return the patch that puts into the index the changes of PAIRS, hunks of
FILE with their lines as `diff--entries' gives them, or takes them out of it
with REVERSE; with FROM and TO, only those on these lines. FILE is as
`git--parse-diff' has it. Return nil when that changes nothing."
  (let ((shift 0) (kept 0) (texts nil))
    (dolist (pair pairs)
      (let* ((hunk (car pair))
             (entries (git--end-lines
                       (if from
                           (diff--only (cdr pair) (+ (plist-get hunk :line) 1) from to reverse)
                         (cdr pair))
                       reverse))
             (old (diff--count entries "+")) (new (diff--count entries "-"))
             ;; The side the index has: its lines are where the hunk says. The
             ;; other is as far from them as the hunks before have put it.
             (said (plist-get hunk (if reverse :new-line :old-line)))
             (there (if reverse new old)) (made (if reverse old new))
             (line (+ said (if (= (plist-get hunk (if reverse :new-count :old-count)) 0) 1 0)))
             (there-line (- line (if (= there 0) 1 0)))
             (made-line (- (+ line shift) (if (= made 0) 1 0))))
        (when (seq-find (lambda (entry) (not (equal (nth 0 entry) " "))) entries)
          (push (concat (if reverse
                            (diff--ranges made-line old there-line new)
                          (diff--ranges there-line old made-line new))
                        "\n"
                        (mapconcat (lambda (entry)
                                     (concat (nth 0 entry) (nth 1 entry) "\n"
                                             (if (nth 2 entry)
                                                 "\\ No newline at end of file\n"
                                               "")))
                                   entries ""))
                texts)
          (setq shift (+ shift (- made there))))
        (setq kept (+ kept made))))
    (when texts
      (let* ((old (plist-get file :old)) (new (plist-get file :new))
             (there (if reverse new old)) (made (if reverse old new)))
        ;; A file goes away only when nothing of it is left, and one that is
        ;; renamed is, for the index, the one of the name it has there.
        (concat (cond ((null there) (git--header old new (plist-get file :mode)))
                      ((and (null made) (= kept 0)) (git--header old new (plist-get file :mode)))
                      (t (git--header there there nil)))
                (string-join (reverse texts)))))))

;; ---------------------------------------------------------------------------
;; Buffers that show something of a repository
;; ---------------------------------------------------------------------------
;;
;; A view is a buffer with git-root, the top directory of its repository, and
;; git-read, which asks git for what it shows: a function of one argument,
;; itself a function to be called, once git has answered, with one of none
;; that writes the answer. A view is read once at a time: what changes
;; meanwhile is read once more after. A view no window shows is read when one
;; does. What is done from a view needs it to be as git left things, and
;; waits, under git-waiting, for the commands asked for before to have ended
;; and for the view to be written after them.

(defun git--refresh (view &optional then)
  "Read again and write what VIEW shows, and call THEN there once it is."
  (when then
    (buffer-put 'git-waiting (append (buffer-get 'git-waiting view) (list then)) view))
  (buffer-put 'git-stale nil view)
  (if (buffer-get 'git-reading view)
      (buffer-put 'git-again t view)
    (buffer-put 'git-reading t view)
    (with-current-buffer view
      (lambda ()
        (funcall (buffer-get 'git-read)
                 (lambda (write)
                   (when (member view (all-buffer-names))
                     (buffer-put 'git-reading nil view)
                     (if (buffer-get 'git-again view)
                         (progn (buffer-put 'git-again nil view)
                                (git--refresh view))
                       (with-current-buffer view
                         (lambda ()
                           (when write (funcall write))
                           (git--go-on)))))))))))

(defun git--busy-p ()
  "Whether what the current view shows may not be so any more: it is being read,
a command that changes its repository has not ended, or changes are being taken
out of files."
  (or (buffer-get 'git-reading) (buffer-get 'git-taking)
      (gethash (buffer-get 'git-root) git--waiting)))

(defun git--go-on ()
  "Do what waits for the current view, one thing after the other, until one of
them has git at work again."
  (while (and (buffer-get 'git-waiting) (not (git--busy-p)))
    (let ((waiting (buffer-get 'git-waiting)))
      (buffer-put 'git-waiting (cdr waiting))
      (funcall (car waiting)))))

(defun git--read-again (&optional root)
  "Read again the views of the repository at ROOT, or of every one: those on
the screen now, and the others as they are shown."
  (let ((shown (mapcar 'window-buffer (window-list))))
    (dolist (buffer (all-buffer-names))
      (when (and (buffer-get 'git-read buffer)
                 (or (null root) (equal (buffer-get 'git-root buffer) root)))
        (if (member buffer shown)
            (git--refresh buffer)
          (buffer-put 'git-stale t buffer))))))

;; What else shows something git has said: functions of the directory of a
;; repository, or of nil for every one.
(setq git--followers nil)

(defun git--on-outdated (function)
  "Call FUNCTION too each time what is shown of a repository may not be so any
more, with its directory, or with nil when it may be any."
  (unless (memq function git--followers) (setq git--followers (cons function git--followers))))

(defun git--outdated (&optional root)
  "Read again all that is shown of the repository at ROOT, or of every one: it may
have changed."
  (git--read-again root)
  (dolist (function git--followers) (funcall function root)))

(defun git--window-shown (window)
  "Read what WINDOW shows, when it is a view out of date."
  (let ((buffer (window-buffer window)))
    (when (and buffer (buffer-get 'git-stale buffer)) (git--refresh buffer))))

(defun git--tab-shown ()
  "Read the views out of date in the windows of the tab just selected."
  (mapc 'git--window-shown (window-list)))

(defun git--file-saved ()
  "Read again the views of the repository the file just saved is in."
  (when (seq-find (lambda (buffer) (buffer-get 'git-read buffer)) (all-buffer-names))
    (let ((root (git-root))) (when root (git--read-again root)))))

(defun git--came-back (focused)
  "Read again every view once the editor is FOCUSED: what was done elsewhere
meanwhile may have changed any repository."
  (when focused (git--outdated)))

(defun git--command-ended (buffer status)
  "Read again every view: the command whose output is in BUFFER may have
changed any repository, whatever its STATUS."
  (git--outdated))

;; Whether the selected window has a terminal or a shell, where any command may
;; be run and nothing says that it has ended.
(setq git--in-shell nil)

(defun git--shell-left (&rest ignored)
  "Read again every view once the selected window has something else than a
terminal or a shell, which it had."
  (let ((shell (memq (major-mode (window-buffer)) '(term-mode term-copy-mode eshell-mode))))
    (when (and git--in-shell (not shell)) (git--outdated))
    (setq git--in-shell shell)))

(add-hook nil "git-change-functions" 'git--outdated)
(add-hook nil "window-buffer-change-functions" 'git--window-shown)
(add-hook nil "window-buffer-change-functions" 'git--shell-left)
(add-hook nil "window-selection-change-functions" 'git--shell-left)
(add-hook nil "after-select-tab-hook" 'git--tab-shown)
(add-hook nil "after-save-hook" 'git--file-saved)
(add-hook nil "after-focus-change-functions" 'git--came-back)
(add-hook nil "shell-command-end-functions" 'git--command-ended)

;; ---------------------------------------------------------------------------
;; What the status is made of
;; ---------------------------------------------------------------------------
;;
;; A view whose lines are about something keeps what git answered last in a
;; hash table, under git-state. Every one has :root; :files, those it lists;
;; :context, how many unchanged lines are around a change, one at least for
;; git to know the place by; :rows, the function that gives its lines; and,
;; once they are written, :items, a vector with what each line is, and
;; :places, the line each of them begins at. One whose changes are not from the
;; index, or to it, has :apply, what stages them in place of `git--apply', and
;; :revision, the commit they are from. A status also has :head and :files, as
;; `git--read-status' gives them; :doing, as `git--doing' does;
;; :recent, :unpushed and :unpulled, lists of (HASH SUBJECT); :stashes, of
;; (NAME SUBJECT HASH); :open, the keys of the files whose differences are
;; shown, and :diffs, those differences; and :closed, the sections closed.

(defun git--make-state (root rows)
  "Return what a view of the repository at ROOT keeps, before git has answered:
ROWS, given it, returns its lines, each (TEXT . ITEM)."
  (let ((state (make-hash-table)))
    (puthash :root root state)
    (puthash :rows rows state)
    (puthash :context (max 1 diff-context-lines) state)
    (puthash :items [] state)
    state))

(defconst git--sections
  '((conflicts . "Conflicts") (untracked . "Untracked") (unstaged . "Unstaged")
    (staged . "Staged") (stashes . "Stashes") (unpulled . "Unpulled")
    (unpushed . "Unpushed") (recent . "Recent commits"))
  "The sections of a status, in order, and their titles.")

(defun git--state (&optional buffer)
  "Return what the view BUFFER, the current one unless given, keeps, or nil."
  (buffer-get 'git-state (or buffer (current-buffer))))

(defun git--in-section (files section)
  "Return those of FILES that SECTION lists."
  (seq-filter
   (lambda (file)
     (let ((state (plist-get file :state)))
       (cond ((eq section 'untracked) (equal state "?"))
             ((eq section 'conflicts) (and state (not (equal state "?"))))
             (state nil)
             ((eq section 'staged) (not (equal (plist-get file :index) ".")))
             (t (not (equal (plist-get file :tree) "."))))))
   files))

(defun git--key (section path)
  "Return what the file PATH of SECTION is kept under."
  (format "%s %s" section path))

(defun git--all (tasks then)
  "Call each of TASKS with a function that takes its answer, eight at a time,
and THEN with the list of the answers, in order, once the last has come."
  (let* ((answers (make-vector (length tasks) nil)) (left (length tasks)) (index 0)
         (next nil))
    (setq next (lambda ()
                 (when tasks
                   (let ((at index))
                     (setq index (+ index 1))
                     (funcall (pop tasks)
                              (lambda (answer)
                                (aset answers at answer)
                                (setq left (- left 1))
                                (if (= left 0)
                                    (funcall then (mapcar 'identity answers))
                                  (funcall next))))))))
    (if (null tasks)
        (funcall then nil)
      (dotimes (_ 8) (funcall next)))))

(defun git--read-p (code)
  "Whether git, which ended with CODE, as `git--start' gives it, printed what it
was asked for: all of it, or as much as is read."
  (or (equal code 0) (eq code 'long)))

(defun git--asking (root &rest args)
  "Return a task for `git--all': git run with ARGS at ROOT, whose answer is
what it printed, or nil when it failed."
  (lambda (done)
    (git--start root args (lambda (code output errors)
                            (funcall done (when (git--read-p code) output))))))

(defun git--insisting (root &rest args)
  "Return a task as `git--asking' does, which also says why git failed."
  (lambda (done)
    (git--start root args
                (lambda (code output errors)
                  (unless (git--read-p code) (git--failed root args code output errors))
                  (funcall done (when (git--read-p code) output))))))

(defun git--pairs (text)
  "Return the lines of TEXT as lists of the parts git put a NUL between."
  (mapcar (lambda (line) (split-string line git--nul))
          (split-string (string-remove-suffix "\n" (or text "")) "\n")))

(defun git--module-p (file)
  "Whether FILE, one of a status, is a submodule."
  (string-prefix-p "S" (or (plist-get file :module) "")))

(defun git--names (files)
  "Return the path of each of FILES, of a status."
  (mapcar (lambda (file) (plist-get file :path)) files))

(defun git--paths (files section)
  "Return the paths of what SECTION says of FILES, of a status: of one that was
renamed there, the name it had too."
  (mapcan (lambda (file)
            (if (equal (plist-get file (if (eq section 'staged) :index :tree)) "R")
                (list (plist-get file :from) (plist-get file :path))
              (list (plist-get file :path))))
          files))

(defun git--batches (things paths)
  "Return THINGS in lists none of which is too long for a command line: PATHS
returns the paths of a list of them."
  (let ((batches nil) (batch nil) (size 0))
    (dolist (thing things)
      (let ((long (apply '+ (mapcar (lambda (path) (+ (length path) 3))
                                    (funcall paths (list thing))))))
        (when (and batch (> (+ size long) 8000))
          (push (reverse batch) batches)
          (setq batch nil size 0))
        (push thing batch)
        (setq size (+ size long))))
    (when batch (push (reverse batch) batches))
    (reverse batches)))

(defun git--diff-tasks (root files section context)
  "Return the tasks that read the differences of FILES, of SECTION, for
`git--all', with CONTEXT lines around each: the answer of each is what
`git--read-diffs' gives."
  (let ((paths (lambda (files) (git--paths files section)))
        (read (lambda (args files)
                (lambda (done)
                  (git--read-diffs root (append '("diff") git--diff-options args) files
                                   section 8 done)))))
    (if (eq section 'untracked)
        (mapcar (lambda (file) (funcall read '("--no-index" "--" "/dev/null") (list file)))
                files)
      (mapcan
       ;; Those renamed by themselves, for no other to be taken for one.
       (lambda (renamed)
         (mapcar (lambda (batch)
                   (funcall read (append (when (eq section 'staged) '("--cached"))
                                         (list (if renamed "--find-renames" "--no-renames")
                                               (format "-U%d" context) "--"))
                            batch))
                 (git--batches (seq-filter (lambda (file)
                                             (eq (null (cdr (funcall paths (list file))))
                                                 (not renamed)))
                                           files)
                               paths)))
       '(nil t)))))

(defun git--read-diffs (root args files section times then)
  "Call THEN with the differences of FILES, of SECTION, a list of (KEY . DIFF),
DIFF as `git--parse-diff' has it: what git prints run at ROOT with ARGS and
their paths. When that is too long to be read at once the rest is asked for
again, TIMES times at most; one that is by itself too long has :long."
  (git--read-diff
   root (append args (git--paths files section))
   (lambda (diffs code errors)
     (let ((read (mapcar (lambda (diff)
                           (cons (git--key section (or (plist-get diff :new)
                                                       (plist-get diff :old)))
                                 diff))
                         diffs))
           (rest nil))
       (when (eq code 'long)
         ;; Git was stopped in the middle of the last: alone, it is too long.
         (setq read (if (cdr read)
                        (butlast read)
                      (mapcar (lambda (one) (cons (car one) (list :long t))) read))
               rest (seq-remove (lambda (file)
                                  (assoc (git--key section (plist-get file :path)) read))
                                files)))
       (cond
        ((null rest) (funcall then read))
        ((or (null read) (= times 0))
         (funcall then (append read
                               (mapcar (lambda (file)
                                         (list (git--key section (plist-get file :path)) :long t))
                                       rest))))
        (t (git--read-diffs root args rest section (- times 1)
                            (lambda (others) (funcall then (append read others))))))))))

(defun git--read-state (state then)
  "Ask git for what STATE keeps, and call THEN once it has it all; nil in
place of THEN's argument says that git could not say."
  (let ((root (gethash :root state)))
    (git--all
     (list (git--insisting root "status" "--porcelain=v2" "--branch" "--ahead-behind" "-z")
           (git--asking root "stash" "list" "--format=%gd%x00%gs%x00%H")
           (git--asking root "log" (format "-%d" (max 1 git-recent-commits))
                        "--format=%h%x00%s"))
     (lambda (answers)
       (if (null (nth 0 answers))
           (funcall then nil)
         (let* ((status (git--read-status (nth 0 answers))) (head (car status)))
           (puthash :head head state)
           (puthash :files (cdr status) state)
           (puthash :doing (git--doing root) state)
           (puthash :stashes (when (git--said-p (nth 1 answers)) (git--pairs (nth 1 answers)))
                    state)
           (puthash :recent (when (git--said-p (nth 2 answers)) (git--pairs (nth 2 answers)))
                    state)
           (git--read-rest state then)))))))

(defun git--said-p (text)
  "Whether TEXT is an answer with something in it."
  (and text (not (equal text ""))))

(defun git--read-rest (state then)
  "Ask git for what STATE keeps that depends on the status just read: the
commits to push and to pull, and the differences of the files that are open."
  (let* ((root (gethash :root state)) (head (gethash :head state)) (open (gethash :open state))
         (apart (> (+ (or (plist-get head :ahead) 0) (or (plist-get head :behind) 0)) 0))
         (still (make-hash-table :test 'equal)) (asked (make-hash-table :test 'equal))
         (tasks nil))
    (dolist (section '(conflicts untracked unstaged staged))
      (let ((files (seq-filter (lambda (file)
                                 (gethash (git--key section (plist-get file :path)) open))
                               (git--in-section (gethash :files state) section))))
        (dolist (file files)
          (let ((key (git--key section (plist-get file :path))))
            (puthash key t still)
            (puthash key t asked)))
        (setq tasks (append tasks (git--diff-tasks root files section
                                                   (gethash :context state))))))
    ;; A file that is no longer in its section is closed when it comes back.
    (puthash :open still state)
    (git--all
     (cons (if apart
               (git--asking root "log" "-200" "--left-right" "--format=%m%x00%h%x00%s"
                            "@{upstream}...HEAD")
             (lambda (done) (funcall done nil)))
           tasks)
     (lambda (answers)
       (let ((diffs (make-hash-table :test 'equal)) (commits (when (git--said-p (car answers))
                                                  (git--pairs (car answers)))))
         (dolist (answer (cdr answers))
           (dolist (diff answer) (puthash (car diff) (cdr diff) diffs)))
         ;; Those of a file opened meanwhile were asked for by what opened it.
         (dolist (key (hash-table-keys (gethash :open state)))
           (unless (gethash key asked)
             (puthash key (gethash key (gethash :diffs state)) diffs)))
         (puthash :diffs diffs state)
         (dolist (side '((:unpushed . ">") (:unpulled . "<")))
           (puthash (car side)
                    (mapcar 'cdr (seq-filter (lambda (commit) (equal (car commit) (cdr side)))
                                             commits))
                    state))
         (funcall then t))))))

;; ---------------------------------------------------------------------------
;; Writing it
;; ---------------------------------------------------------------------------
;;
;; An ITEM is what a line of a view is about, a plist: :kind, one of section,
;; file, hunk, commit, stash and unsaved; :section; and :file, one of those of
;; the status, :diff and :hunk, or :name, the hash of a commit or what a stash
;; is called, whose hash is :hash. Every line of a hunk has the same one, whose
;; hunk says the lines it is on, as the hunks of the diff module do.

(defconst git--conflict-words
  '(("DD" . "both deleted") ("AU" . "added by us") ("UD" . "deleted by them")
    ("UA" . "added by them") ("DU" . "deleted by us") ("AA" . "both added")
    ("UU" . "both modified"))
  "What is said of a file in conflict, by its two letters.")

(defconst git--change-words
  '(("M" . "modified") ("A" . "new file") ("D" . "deleted") ("R" . "renamed")
    ("C" . "copied") ("T" . "new type"))
  "What is said of a file, by the letter that says what became of it.")

(defun git--printable (text)
  "Return TEXT with no character that would break a line in two."
  (replace-regexp-in-string "[\\x00-\\x1f]" "?" text t t))

(defun git--file-row (file section)
  "Return the line of the status for FILE in SECTION."
  (let* ((letter (plist-get file (if (eq section 'staged) :index :tree)))
         (word (cond ((eq section 'untracked) "untracked")
                     ((eq section 'conflicts)
                      (cdr (assoc (plist-get file :state) git--conflict-words)))
                     (t (cdr (assoc letter git--change-words)))))
         (from (and (member letter '("R" "C")) (plist-get file :from)))
         (modes (if (eq section 'staged) (plist-get file :modes) (cdr (plist-get file :modes))))
         (module (or (plist-get file :module) "N")))
    (concat
     (string-pad (or word "changed") (if (eq section 'conflicts) 15 10)) " "
     (if from (concat (git--printable from) " -> ") "")
     (git--printable (plist-get file :path))
     (if (and (equal letter "M") (not (equal (nth 0 modes) (nth 1 modes))))
         (format " (mode %s -> %s)" (nth 0 modes) (nth 1 modes))
       "")
     (let ((inside (delq nil (list (when (string-search "C" module) "other commits")
                                   (when (string-search "M" module) "changes inside")
                                   (when (string-search "U" module) "untracked files inside")))))
       (cond ((not (git--module-p file)) "")
             ;; What it has inside says nothing of what is staged.
             ((and inside (eq section 'unstaged))
              (concat " (submodule: " (string-join inside ", ") ")"))
             (t " (submodule)"))))))

;; What says, on the line of what a repository is in the middle of, the keys
;; that go on with it: a function of what `git--doing' returns.
(setq git--doing-keys nil)

(defun git--head-rows (state)
  "Return the lines over the sections of STATE, each with its item."
  (let* ((head (gethash :head state)) (doing (gethash :doing state))
         (last (car (gethash :recent state))) (upstream (plist-get head :upstream))
         (ahead (plist-get head :ahead)) (behind (or (plist-get head :behind) 0))
         (unsaved (git--unsaved (gethash :root state))) (rows nil))
    (push (list (concat "Head:      " (or (plist-get head :branch) "no branch")
                        (if (plist-get head :commit)
                            (concat "  " (string-join last " "))
                          ", with no commit yet"))
                :kind 'commit :name (car last))
          rows)
    (when upstream
      (push (list (concat "Upstream:  " upstream
                          (cond ((null ahead) ", which is not there")
                                ((and (= ahead 0) (= behind 0)) "")
                                (t (concat (if (> ahead 0) (format ", %d to push" ahead) "")
                                           (if (> behind 0) (format ", %d to pull" behind) ""))))))
            rows))
    (when doing
      (push (list (concat (cdr (assoc (plist-get doing :what)
                                      '((merge . "Merging:   ") (rebase . "Rebasing:  ")
                                        (cherry-pick . "Picking:   ") (revert . "Reverting: ")
                                        (am . "Applying:  "))))
                          (plist-get doing :said)
                          (if git--doing-keys (concat "  " (funcall git--doing-keys doing)) ""))
                  :kind 'doing)
            rows))
    (when (plist-get head :more)
      (push (list (format "Listed:    only the first %d files" (length (gethash :files state))))
            rows))
    (when unsaved
      (push (list (concat "Not saved: "
                          (string-join (mapcar (lambda (buffer)
                                                 (git--printable (git--path-of buffer state)))
                                               unsaved)
                                       ", "))
                  :kind 'unsaved)
            rows))
    (reverse rows)))

(defun git--unsaved (root)
  "Return the buffers with unsaved changes that visit files under ROOT."
  (seq-filter (lambda (buffer)
                (let ((path (with-current-buffer buffer 'buffer-file-name)))
                  (and path (string-prefix-p root path)
                       (with-current-buffer buffer 'buffer-modified-p))))
              (all-buffer-names)))

(defun git--path-of (buffer state)
  "Return the name from the top of STATE's repository of the file BUFFER
visits."
  (file-relative-name (with-current-buffer buffer 'buffer-file-name) (gethash :root state)))

(defconst git--most-lines 8000
  "How many lines of differences a status shows, those of all its files.")

(defun git--rows (state)
  "Return the lines of the status STATE, each (TEXT . ITEM)."
  (let ((rows (reverse (git--head-rows state))) (count 0) (left git--most-lines)
        (files (gethash :files state)))
    (setq count (length rows))
    (let ((add (lambda (row) (push row rows) (setq count (+ count 1)))))
      (dolist (one git--sections)
        (let* ((section (car one)) (closed (gethash section (gethash :closed state)))
               (listed (memq section '(conflicts untracked unstaged staged)))
               (items (if listed
                          (git--in-section files section)
                        (gethash (cdr (assoc section '((stashes . :stashes) (recent . :recent)
                                                       (unpushed . :unpushed)
                                                       (unpulled . :unpulled))))
                                 state))))
          (when (and items (not (and (eq section 'recent) (or (= git-recent-commits 0)
                                                              (gethash :unpushed state)))))
            (funcall add (list ""))
            (funcall add (list (concat (cdr one)
                                       (if (eq section 'recent) ""
                                         (format " (%d)" (length items)))
                                       (if closed " ..." ""))
                               :kind 'section :section section))
            (unless closed
              (dolist (item items)
                (if (not listed)
                    (funcall add (list (concat (nth 0 item) " " (git--printable (nth 1 item)))
                                       :kind (if (eq section 'stashes) 'stash 'commit)
                                       :section section :name (nth 0 item)
                                       :hash (nth 2 item)))
                  (let* ((key (git--key section (plist-get item :path)))
                         (diff (gethash key (gethash :diffs state)))
                         (about (list :section section :file item :diff diff)))
                    (funcall add (cons (git--file-row item section)
                                       (append '(:kind file) about)))
                    (when (and diff (gethash key (gethash :open state)))
                      (let ((shown (git--diff-rows diff about count left)))
                        (setq left (- left (length shown)))
                        (dolist (row shown) (funcall add row)))))))))))
      (when (null files)
        (funcall add (list ""))
        (funcall add (list "Nothing has changed since the last commit"))))
    (reverse rows)))

(defun git--no-lines (head)
  "Return what is shown of a file in a diff with no hunks, by its HEAD there."
  (let ((has (lambda (line) (string-search line head))))
    (cond ((funcall has "\nBinary files ") "Binary files differ")
          ((and (funcall has "\nold mode ") (funcall has "\nrename from "))
           "@@ only the name and the mode @@")
          ((funcall has "\nold mode ") "@@ only the mode @@")
          ((funcall has "\nrename from ") "@@ only the name @@")
          ;; Of a file in conflict git shows what is in neither version.
          ((string-match-p "^diff --(?:cc|combined) " head)
           "@@ nothing different from both versions @@")
          (t "@@ an empty file @@"))))

(defun git--diff-rows (diff about above most)
  "Return the lines that show DIFF, of the file ABOUT says, under ABOVE lines,
each with its item; one that says so when they are more than MOST."
  (let* ((hunks (plist-get diff :hunks)) (last (car (last hunks))) (rows nil))
    (if (or (null hunks) (> (plist-get last :limit) most))
        (list (cons (if (or hunks (plist-get diff :long))
                        "@@ too long to be shown here @@"
                      (git--no-lines (plist-get diff :head)))
                    (append '(:kind file) about)))
      (let ((lines (split-string (plist-get diff :body) "\n")))
        (dolist (hunk hunks)
          (let ((item (append (list :kind 'hunk :hunk (git--hunk-down hunk (+ above 1))) about)))
            (dotimes (_ (- (plist-get hunk :limit) (plist-get hunk :line)))
              (push (cons (pop lines) item) rows)))))
      (reverse rows))))

;; Where point goes once the status is written again: to the same thing, which
;; for a line of a hunk is the same line of the file on the side that staging
;; does not change, the new one of what is not staged and the old one of what
;; is; or, when it is not there any more, to what came after it.

(defun git--steady (item)
  "Return the name of the side of the hunks of ITEM that staging leaves as it
is: :old-line or :new-line."
  (if (and (eq (plist-get item :section) 'staged)
           (plist-get (plist-get item :hunk) :old-line))
      :old-line
    :new-line))

(defun git--place-key (item)
  "Return what the place of ITEM is found by, or nil for a line about nothing."
  (let ((kind (plist-get item :kind)) (section (plist-get item :section)))
    (cond
     ((memq kind '(file hunk))
      (concat (git--key section (plist-get (plist-get item :file) :path))
              (if (eq kind 'hunk)
                  (format " @%d" (plist-get (plist-get item :hunk) (git--steady item)))
                "")))
     (kind (format "%s %s %s" kind section (plist-get item :name))))))

(defun git--spot (state)
  "Return (ITEM LINE TEXT) for point in STATE, the view in the current buffer:
what its line is about, and inside a hunk the line of the file it is, on the
side that stays as it is, and its text; LINE is nil on any other."
  (let* ((line (line-number-at-point)) (item (git--item line)) (hunk (plist-get item :hunk))
         (down (if hunk (- line (plist-get hunk :line) 1) -1)))
    (if (< down 0)
        (list item nil nil)
      (let* ((entries (nth 0 (diff--body hunk))) (side (git--steady item))
             (above (diff--above entries down)))
        (list item
              (+ (plist-get hunk side) (diff--count above (if (eq side :old-line) "+" "-")))
              (nth 1 (nth (length above) entries)))))))

(defun git--same-line (state spot)
  "Return the line of STATE, just written, that has the line of a file SPOT is
about, or the header of the first hunk after it, or nil."
  (let* ((item (nth 0 spot)) (wanted (nth 1 spot)) (items (gethash :items state))
         (path (plist-get (plist-get item :file) :path)) (section (plist-get item :section))
         (side (git--steady item)) (gone (if (eq side :old-line) "+" "-"))
         (at (gethash (git--key section path) (gethash :places state))) (found nil))
    (when at
      (while (and (null found) (< at (length items))
                  (eq (plist-get (aref items at) :section) section)
                  (equal (plist-get (plist-get (aref items at) :file) :path) path))
        (let ((hunk (plist-get (aref items at) :hunk)))
          (if (null hunk)
              (setq at (+ at 1))
            (let* ((entries (nth 0 (diff--body hunk))) (line (plist-get hunk side))
                   (row (+ (plist-get hunk :line) 1)) (end (+ line (diff--count entries gone))))
              (cond
               ((< wanted line) (setq found (plist-get hunk :line)))
               ((< wanted end)
                ;; The lines the other side has there are at the same one: the
                ;; one with the same text, or else the last.
                (dolist (entry entries)
                  (when (and (= line wanted)
                             (or (not (equal (nth 0 entry) gone))
                                 (equal (nth 1 entry) (nth 2 spot))))
                    (unless (and found (equal (nth 2 spot) (car found)))
                      (setq found (cons (nth 1 entry) row))))
                  (unless (equal (nth 0 entry) gone) (setq line (+ line 1)))
                  (setq row (+ row (diff--rows entry))))
                (setq found (cdr found))))
              (setq at (- (plist-get hunk :limit) 1)))))))
    found))

(defun git--place-again (state before here spot)
  "Return the line to go to in STATE, just written, from line HERE of what
there was, whose items were BEFORE, and of SPOT, as `git--spot' gave it."
  (let* ((places (gethash :places state)) (index (- here 1)) (count (length before))
         (section (plist-get (nth 0 spot) :section)) (at index) (found nil)
         (find (lambda (at) (gethash (or (git--place-key (aref before at)) "") places))))
    (cond
     ((null (nth 0 spot)) here)
     ((and (nth 1 spot) (git--same-line state spot)))
     (t
      (while (and (null found) (< at count)
                  (or (= at index) (eq (plist-get (aref before at) :section) section)))
        (setq found (funcall find at) at (+ at 1)))
      (setq at (- index 1))
      (while (and (null found) (>= at 0) (eq (plist-get (aref before at) :section) section))
        (setq found (funcall find at) at (- at 1)))
      (or found here)))))

(defun git--commit-here ()
  "Return the name of the commit on point's line in a view, or nil."
  (let ((item (git--item)))
    (when (eq (plist-get item :kind) 'commit) (plist-get item :name))))

(defun git--copy (text)
  "Put TEXT on the kill ring, as it is, and say so. A kill right after another is
added to it: this one takes its place."
  (kill-new text)
  (unless (equal (current-kill 0) text) (kill-new text t))
  (message "Copied %s" text))

(defun git--draw (state)
  "Write STATE in the current buffer, its view, only the lines that are not as
they were, with point where it was."
  (let* ((rows (funcall (gethash :rows state) state)) (line 0) (last nil)
         (places (make-hash-table :test 'equal))
         (before (gethash :items state)) (here (line-number-at-point))
         (column (current-column)) (spot (git--spot state)))
    (dolist (row rows)
      (setq line (+ line 1))
      ;; Every line of a hunk is about the same thing: its place is the first.
      (unless (eq (cdr row) last)
        (setq last (cdr row))
        (let ((key (git--place-key last)))
          (when (and key (null (gethash key places))) (puthash key line places)))))
    (git--edit (lambda ()
                 (remove-overlays 'diff-refine)
                 (replace-regions
                  (diff-replacements (point-min) (point-max)
                                     (concat (string-join (mapcar 'car rows) "\n") "\n")))))
    (puthash :items (apply 'vector (mapcar 'cdr rows)) state)
    (puthash :places places state)
    (git--refine state)
    (goto-char (line-column-to-position (git--place-again state before here spot) column))))

(defun git--refine (state)
  "Mark the words that changed in the hunks STATE shows, the first of them."
  (when diff-refine
    (let ((left diff--refine-limit) (last nil))
      (mapc (lambda (item)
              (let ((hunk (plist-get item :hunk)))
                (when (and hunk (> left 0) (not (eq item last)))
                  (setq last item left (- left 1))
                  (when (plist-get hunk :old-line) (diff--refine hunk)))))
            (gethash :items state)))))

(defun git--item (&optional line)
  "Return what LINE of the current view, or point's, is about, or nil."
  (let* ((state (git--state)) (items (if state (gethash :items state) []))
         (index (- (or line (line-number-at-point)) 1)))
    (when (< index (length items)) (aref items index))))

;; ---------------------------------------------------------------------------
;; Showing it
;; ---------------------------------------------------------------------------

(defun git--show (buffer)
  "Show BUFFER and go there: where it is on the screen already; in the window
beside when there is one, or when the frame has room for one side by side; and
otherwise in this window, which `quit-window' gives back what it had."
  (let* ((windows (window-list))
         (there (seq-find (lambda (window) (equal (window-buffer window) buffer)) windows)))
    (cond
     (there (select-window there))
     ((or (>= frame-width 160)
          (seq-find (lambda (window)
                      (not (or (equal window (selected-window))
                               (equal (car (buffer-get 'strip (window-buffer window))) window))))
                    windows))
      (display-buffer-beside buffer t))
     (t (switch-to-buffer buffer)))))

(defun git--status-buffer (root)
  "Make the status of the repository at ROOT, if it is not there yet, and
return the name of its buffer."
  (let ((name (git--buffer root "git" 'git-status-mode)))
    (unless (git--state name)
      (let ((state (git--make-state root 'git--rows)))
        (puthash :open (make-hash-table :test 'equal) state)
        (puthash :closed (make-hash-table) state)
        (buffer-put 'git-state state name)
        (buffer-put 'git-read
                    (lambda (done)
                      (git--read-state
                       state (lambda (read)
                               (funcall done (when read (lambda () (git--draw state)))))))
                    name)))
    name))

(defcommand git-status () nil
  "Show what has changed in the repository of the current buffer: the files
git does not track, those changed and those staged for the next commit, each
of which opens into its hunks, and what is stashed and not pushed yet. Files,
hunks and lines are staged, unstaged and thrown away there. Point goes to the
file you come from, when it is listed."
  (let ((path (buffer-file-name)))
    (git--with-root (lambda (root) (git--show-status root path)))))

(defun git--show-status (root &optional path)
  "Show the status of the repository at ROOT, read again, with point on the
file PATH when it is listed."
  (let ((name (git--status-buffer root)))
    (git--show name)
    (git--refresh name (lambda () (git--goto-path path)))))

(defun git--goto-path (path)
  "Go to the line of the file PATH in the current status, if it has one, or,
in one just made, to the first file."
  (let* ((state (git--state)) (places (gethash :places state))
         (name (when path (file-relative-name path (gethash :root state))))
         (line (or (when name
                     (seq-find 'identity
                               (mapcar (lambda (section) (gethash (git--key section name) places))
                                       '(conflicts unstaged staged untracked))))
                   (unless (gethash :shown state)
                     (let ((index 0) (items (gethash :items state)))
                       (while (and (< index (length items))
                                   (not (eq (plist-get (aref items index) :kind) 'file)))
                         (setq index (+ index 1)))
                       (when (< index (length items)) (+ index 1)))))))
    (puthash :shown t state)
    (when line (goto-line line))))

(defcommand git-refresh () nil
  "Ask git again for what this buffer shows."
  (if (null (buffer-get 'git-read))
      (message "Nothing here was asked of git")
    ;; Asked for by hand, it does not wait for an answer that may never come.
    (buffer-put 'git-reading nil)
    (buffer-put 'git-taking nil)
    (when (= git--running 0) (remhash (buffer-get 'git-root) git--waiting))
    (git--refresh (current-buffer))))

;; ---------------------------------------------------------------------------
;; Moving over it
;; ---------------------------------------------------------------------------

(defun git--move (count wanted)
  "Go to the COUNT-th line after point's, or before it when COUNT is negative,
where something begins for which WANTED returns non-nil."
  (let* ((items (gethash :items (git--state))) (step (if (< count 0) -1 1))
         (index (- (line-number-at-point) 1)) (left (abs count)) (found nil))
    (while (and (> left 0) (>= (+ index step) 0) (< (+ index step) (length items)))
      (setq index (+ index step))
      (let ((item (aref items index)))
        (when (and item (not (and (> index 0) (eq (aref items (- index 1)) item)))
                   (funcall wanted item))
          (setq found index left (- left 1)))))
    (when found (goto-line (+ found 1)))
    found))

(defcommand git-next (&optional n) ("p")
  "Go to the next file, hunk, commit or section, or N further on."
  (git--move (or n 1) 'identity))

(defcommand git-previous (&optional n) ("p")
  "Go to the file, hunk, commit or section before, or N before, and from
inside a hunk to its header."
  (git--move (- (or n 1)) 'identity))

(defun git--section-p (item)
  "Whether ITEM is the title of a section."
  (eq (plist-get item :kind) 'section))

(defcommand git-next-section (&optional n) ("p")
  "Go to the next section, or N further on."
  (git--move (or n 1) 'git--section-p))

(defcommand git-previous-section (&optional n) ("p")
  "Go to the section before, or N before, and from inside one to its title."
  (git--move (- (or n 1)) 'git--section-p))

;; ---------------------------------------------------------------------------
;; Opening files into their hunks
;; ---------------------------------------------------------------------------

(defun git--set-open (state groups open)
  "Show the differences of the files of GROUPS, each (SECTION . FILES), in
STATE, the status in the current buffer, or hide them when OPEN is nil."
  (let ((buffer (current-buffer)) (tasks nil))
    (dolist (group groups)
      (dolist (file (cdr group))
        (let ((key (git--key (car group) (plist-get file :path))))
          (if open
              (puthash key t (gethash :open state))
            (remhash key (gethash :open state)))))
      (when open
        (setq tasks (append tasks (git--diff-tasks (gethash :root state) (cdr group) (car group)
                                                   (gethash :context state))))))
    (if (null open)
        (git--draw state)
      (git--all tasks
                (lambda (answers)
                  (dolist (answer answers)
                    (dolist (diff answer)
                      (puthash (car diff) (cdr diff) (gethash :diffs state))))
                  (when (member buffer (all-buffer-names))
                    (with-current-buffer buffer (lambda () (git--draw state)))))))))

(defcommand git-toggle () nil
  "Open the file on this line into its hunks, or close it again, also from
inside them; on the title of a section, close the section, or open it."
  (let* ((state (git--state)) (item (git--item)) (section (plist-get item :section))
         (file (plist-get item :file)))
    (cond
     ((git--section-p item)
      (puthash section (not (gethash section (gethash :closed state))) (gethash :closed state))
      (git--draw state))
     ((null file) (message "Nothing opens here"))
     (t
      (let* ((key (git--key section (plist-get file :path)))
             (open (gethash key (gethash :open state))))
        (when open (goto-line (gethash key (gethash :places state))))
        (git--set-open state (list (list section file)) (not open)))))))

(defconst git--most-open 200
  "How many files `git-toggle-all' opens at once.")

(defcommand git-toggle-all () nil
  "Open every file of the section point is in, or close them when one is open.
Above the sections, those of all of them."
  (let* ((state (git--state)) (here (plist-get (git--item) :section)) (open nil) (some nil))
    (dolist (section (if here (list here) '(conflicts untracked unstaged staged)))
      (let ((files (git--in-section (gethash :files state) section)))
        (when files
          (push (cons section files) some)
          (when (seq-find (lambda (file)
                            (gethash (git--key section (plist-get file :path))
                                     (gethash :open state)))
                          files)
            (setq open t)))))
    (cond
     ((null some) (message "No files here to open"))
     ((and (not open) (> (apply '+ (mapcar (lambda (one) (length (cdr one))) some))
                         git--most-open))
      (message "More than %d files are too many to open at once" git--most-open))
     (t
      (when (and open (plist-get (git--item) :hunk))
        (goto-line (gethash (git--key (plist-get (git--item) :section)
                                      (plist-get (plist-get (git--item) :file) :path))
                            (gethash :places state))))
      (git--set-open state some (not open))))))

(defun git--set-context (change)
  "Show CHANGE lines more, or fewer, around the changes in this view."
  (let ((state (git--state)))
    (puthash :context (max 1 (+ (gethash :context state) change)) state)
    (git--refresh (current-buffer))
    (message "%d unchanged lines around each change" (gethash :context state))))

(defcommand git-more-context (&optional n) ("p")
  "Show one more unchanged line around each change here, or N more."
  (git--set-context (or n 1)))

(defcommand git-less-context (&optional n) ("p")
  "Show one unchanged line fewer around each change here, or N fewer."
  (git--set-context (- (or n 1))))

;; ---------------------------------------------------------------------------
;; Going to the files
;; ---------------------------------------------------------------------------

(defun git--path (item)
  "Return the path of the file ITEM is about."
  (expand-file-name (plist-get (plist-get item :file) :path) (gethash :root (git--state))))

;; What goes to the thing a line is about, by the :kind of its item: functions
;; of the item and of STAY, which says to show it beside and stay here. Those
;; of a file that is not there any more are under gone.
(setq git--visits nil)

(defun git--on-visit (kind function)
  "Have FUNCTION go to what a line whose item is of KIND is about."
  (setq git--visits (cons (cons kind function)
                          (seq-remove (lambda (visit) (eq (car visit) kind)) git--visits))))

(defun git--visit (stay)
  "Go to what point's line is about, or with STAY show it beside and stay."
  (let* ((item (git--item)) (visit (cdr (assq (plist-get item :kind) git--visits))))
    (if visit (funcall visit item stay) (message "Nothing to go to here"))))

(defun git--visit-file (item stay)
  "Go to the file of ITEM, at the line of the hunk point is in, on its new side
or on the old one from a line taken away; STAY is as `git--visit' has it."
  (let* ((path (git--path item)) (hunk (plist-get item :hunk)) (window (selected-window))
         (line (line-number-at-point)) (column (max 0 (- (current-column) 1)))
         (new (not (and hunk (> line (plist-get hunk :line))
                        (equal (char-after (diff--line-start line)) 45))))
         (place (when hunk (diff--place hunk line new)))
         (conflict (eq (plist-get item :section) 'conflicts)))
    (cond
     ((file-directory-p path)
      (if (file-exists-p (file-name-concat path ".git"))
          (git--show-status (file-name-as-directory path))
        (dired path)))
     ((not (file-exists-p path))
      (let ((visit (cdr (assq 'gone git--visits))))
        (if visit
            (funcall visit item stay)
          (message "%s is not there any more"
                   (git--printable (plist-get (plist-get item :file) :path))))))
     (t
      (diff--with-buffer
       (cons 'file path)
       (lambda (buffer)
         (if stay (display-buffer-beside buffer t) (git--show buffer))
         (cond
          (place (widen)
                 (goto-char (diff--source-position hunk place new column))
                 (recenter 0.5))
          (conflict (require 'conflicts)
                    (conflicts-first stay)))
         (when stay (select-window window))))))))

(git--on-visit 'file 'git--visit-file)
(git--on-visit 'hunk 'git--visit-file)
(git--on-visit 'section (lambda (item stay) (git-toggle)))
(git--on-visit 'unsaved (lambda (item stay) (save-some-buffers)))

(defcommand git-visit () nil
  "Go to what this line is about: a file, at the place of the hunk point is in;
the buffers with unsaved changes, to save them; on the title of a section,
close it or open it."
  (git--visit nil))

(defcommand git-visit-beside () nil
  "Show the file this line is about in the window beside, at the place of the
hunk point is in, and stay here."
  (git--visit t))

;; ---------------------------------------------------------------------------
;; What a command is about
;; ---------------------------------------------------------------------------

(defun git--files-of (section)
  "Return an item for each file of SECTION, one of those of files, in the
current status, also when it is closed."
  (mapcar (lambda (file) (list :kind 'file :section section :file file))
          (git--in-section (gethash :files (git--state)) section)))

(defun git--chosen ()
  "Return (ITEMS FROM TO), what a command is about: what point's line is; every
file of a section, on its title; and with a region everything it touches, FROM
and TO being its lines when it is inside one hunk."
  (let ((here (git--item)))
    (cond
     ((use-region-p)
      (let* ((lines (diff--region-lines)) (line (nth 0 lines)) (items nil) (whole nil))
        (while (<= line (nth 1 lines))
          (let* ((item (git--item line)) (kind (plist-get item :kind)))
            (when (and (memq kind '(file hunk)) (not (eq item (car items)))
                       ;; A hunk of a file that is there whole goes with it.
                       (not (and whole (equal (plist-get item :file) (plist-get whole :file))
                                 (eq (plist-get item :section) (plist-get whole :section)))))
              (when (eq kind 'file) (setq whole item))
              (push item items)))
          (setq line (+ line 1)))
        (if (and items (null (cdr items)) (eq (plist-get (car items) :kind) 'hunk))
            (cons items lines)
          (list (reverse items) nil nil))))
     ((git--section-p here) (list (git--files-of (plist-get here :section)) nil nil))
     (here (list (list here) nil nil)))))

(defun git--pass (items)
  "Go to what comes after the last of ITEMS in its section, if anything does,
for the next command to be about it before the status is written again."
  (let* ((last (car (last items))) (all (gethash :items (git--state)))
         (at (gethash (git--place-key last) (gethash :places (git--state))))
         (same (lambda (item)
                 (or (eq item last)
                     (and (eq (plist-get last :kind) 'file)
                          (equal (plist-get item :file) (plist-get last :file)))))))
    (when at
      (while (and (< at (length all)) (funcall same (aref all at))) (setq at (+ at 1)))
      (when (and (< at (length all))
                 (eq (plist-get (aref all at) :section) (plist-get last :section)))
        (goto-line (+ at 1))))))

(defun git--on-changes (sections otherwise passing then)
  "Call THEN with (ITEMS FROM TO), what `git--chosen' returns, when they are
files or hunks of one of SECTIONS, and say OTHERWISE when they are not. With
PASSING point goes on at once to what comes after them. While git is at work
on the repository THEN waits, and has the same things as they are by then."
  (let* ((chosen (git--chosen)) (items (nth 0 chosen)) (from (nth 1 chosen))
         (section (plist-get (car items) :section)) (busy (git--busy-p))
         (title (git--section-p (git--item))) (keys (mapcar 'git--place-key items))
         (line (plist-get (plist-get (car items) :hunk) :line)))
    (cond
     ((gethash :blanks (git--state))
      (message "Not with blanks that do not count: w until every one does"))
     ((or (null items) (not (memq (plist-get (car items) :kind) '(file hunk)))
          (not (memq section sections)))
      (message "%s" otherwise))
     ((seq-find (lambda (item) (not (eq (plist-get item :section) section))) items)
      (message "The region is over more than one section"))
     (t
      (deactivate-mark)
      (when (and passing (null from) (not title)) (git--pass items))
      (if (not busy)
          (funcall then chosen)
        (git--when-ready
         (lambda ()
           (let* ((found (git--found-again keys section))
                  (now (plist-get (plist-get (car found) :hunk) :line)))
             (cond ((member nil found) (message "What was chosen is not there any more"))
                   (from (funcall then (list found (+ from (- now line))
                                             (+ (nth 2 chosen) (- now line)))))
                   (t (funcall then (list found nil nil))))))))))))

(defun git--found-again (keys section)
  "Return the item each of KEYS, of SECTION, is found by in the current status,
nil for one that is no longer there."
  (let ((places (gethash :places (git--state))) (files (git--files-of section)))
    (mapcar (lambda (key)
              (let ((line (gethash key places)))
                (if line
                    (git--item line)
                  ;; A file of a section that is closed is on no line.
                  (seq-find (lambda (item) (equal (git--place-key item) key)) files))))
            keys)))

(defun git--when-ready (then)
  "Call THEN once the current view is as git left things: now, or later; at
once in a buffer that is not a view."
  (if (null (buffer-get 'git-read))
      (funcall then)
    (buffer-put 'git-waiting (append (buffer-get 'git-waiting) (list then)))
    (git--go-on)))

(defun git--special-p (item)
  "Whether the file of ITEM is not text that part of can be changed: a symbolic
link, a submodule, or one that is no longer there."
  (or (seq-find (lambda (mode) (member mode '("120000" "160000")))
                (plist-get (plist-get item :file) :modes))
      (null (plist-get (plist-get item :diff) :new))))

(defun git--combined-p (diff)
  "Whether DIFF, of one file, is one of a merge, which has more than one old
side: git has no patch to make of it."
  (string-match-p "^diff --(?:cc|combined) " (or (plist-get diff :head) "")))

(defun git--parts (items)
  "Return the hunks among ITEMS in groups, those of each file together: a list
of (ITEM . PAIRS), ITEM the first of them and PAIRS all, with their lines as
`diff--entries' gives them."
  (let ((groups nil))
    (dolist (item items)
      (when (eq (plist-get item :kind) 'hunk)
        (let ((pairs (diff--entries (list (plist-get item :hunk)))))
          (if (and groups (equal (plist-get (car (car groups)) :file) (plist-get item :file)))
              (setq groups (cons (append (car groups) pairs) (cdr groups)))
            (push (cons item pairs) groups)))))
    (reverse groups)))

(defun git--split (chosen &optional whole)
  "Return (FILES GROUPS FROM TO) for CHOSEN, as `git--on-changes' gives it: the
files a command is about whole, which those with hunks chosen that cannot be
changed in part are too, or for which the function WHOLE returns non-nil,
given an item; and the hunks of the others, in groups as `git--parts' has them.
Whatever is asked before they are changed, and written here meanwhile, they
are what was chosen."
  (let ((from (nth 1 chosen)) (groups nil)
        (files (mapcar (lambda (item) (plist-get item :file))
                       (seq-filter (lambda (item) (eq (plist-get item :kind) 'file))
                                   (nth 0 chosen)))))
    (dolist (group (git--parts (nth 0 chosen)))
      (let ((item (car group)))
        (if (or (eq (plist-get item :section) 'conflicts)
                (and (null from) (or (git--special-p item)
                                     (and whole (funcall whole item)))))
            (push (plist-get item :file) files)
          (push group groups))))
    (list files (reverse groups) from (nth 2 chosen))))

(defun git--said (files)
  "Return how a message names FILES of a status."
  (if (cdr files)
      (format "%d files" (length files))
    (git--printable (plist-get (car files) :path))))

(defun git--say-conflicts (files)
  "Say that FILES, of a status, are in conflict still, and what to do of it."
  (let ((it (if (cdr files) "them" "it")))
    (message "In conflict still: %s. Settle %s, and stage %s with s" (git--said files) it it)))

;; ---------------------------------------------------------------------------
;; Staging, and taking back out
;; ---------------------------------------------------------------------------

(defun git--do-with-paths (root args paths &optional then)
  "Run git at ROOT with ARGS and PATHS after them, in as many commands as they
need, and call THEN after the last. Without PATHS nothing is run."
  (let ((batches (git--batches paths 'identity)))
    (while batches
      (git--do root (append args '("--") (car batches)) (unless (cdr batches) then))
      (setq batches (cdr batches)))))

(defun git--gone (files)
  "Return the paths of FILES, of a status, that are not there any more: of those
deleted, and the names that those renamed had."
  (mapcan (lambda (file)
            (let ((paths (git--paths (list file) 'unstaged)))
              (if (equal (plist-get file :tree) "D") paths (butlast paths))))
          files))

(defun git--apply (root group from to reverse)
  "Put into the index of the repository at ROOT the hunks of GROUP, one of
`git--parts', only the lines FROM to TO when given; or take them out of it with
REVERSE."
  (let* ((diff (plist-get (car group) :diff))
         (patch (git--patch diff (cdr group) from to reverse)))
    (if (null patch)
        (message "Nothing changes on these lines")
      (git--do root (git--apply-args reverse) nil
               :input patch :coding (plist-get diff :coding)))))

(defun git--apply-args (reverse)
  "Return what git is given to put a patch it reads into the index, or to take
it out of it with REVERSE."
  (append '("apply" "--cached" "--whitespace=nowarn") (when reverse '("--reverse")) '("-")))

(defun git--stage (split reverse)
  "Stage what SPLIT has, as `git--split' gives it, or take it out of the index
with REVERSE."
  (let ((root (gethash :root (git--state))) (files (nth 0 split)))
    (dolist (group (nth 1 split))
      (funcall (or (gethash :apply (git--state)) 'git--apply)
               root group (nth 2 split) (nth 3 split) reverse))
    (if reverse
        (git--do-with-paths root '("reset" "-q") (git--paths files 'staged))
      ;; Git add does not know a name that the index has no more, and where that
      ;; of a file is now a directory's it adds what is in it.
      (git--do-with-paths root '("rm" "-q" "--cached" "--ignore-unmatch") (git--gone files))
      (git--do-with-paths root '("add" "-A")
                          (git--names (seq-remove (lambda (file)
                                                    (equal (plist-get file :tree) "D"))
                                                  files))))))

(defun git--module-inside (files)
  "Return the first of FILES that is a submodule at the commit the index has,
whose changes are its own, or nil."
  (seq-find (lambda (file)
              (and (equal (plist-get file :tree) "M")
                   (string-match-p "^S\\." (or (plist-get file :module) ""))))
            files))

(defun git--stage-chosen (chosen)
  "Stage CHOSEN, after asking what is to be asked: whether to save first the
files that are open and have changes the disk has not, and whether a file in
conflict is as it should be."
  (let* ((split (git--split chosen)) (files (nth 0 split)) (view (current-buffer))
         (root (gethash :root (git--state)))
         (unsaved (seq-filter
                   (lambda (buffer)
                     (member (git--path-of buffer (git--state)) (git--names files)))
                   (git--unsaved root)))
         (marked (seq-find
                  (lambda (file)
                    (and (plist-get file :state) (not (equal (plist-get file :state) "?"))
                         (git--conflict-left-p (expand-file-name (plist-get file :path) root))))
                  files))
         (stage (lambda () (with-current-buffer view (lambda () (git--stage split nil))))))
    (cond
     ((and (git--module-inside files) (null (cdr files)))
      (message "What changed inside a submodule is staged there: Return goes to it"))
     (marked (y-or-n (format "%s still has the marks of a conflict: stage it as it is?"
                             (git--printable (plist-get marked :path)))
                     stage nil))
     (t (git--saving unsaved stage)))))

(defun git--save (buffers then)
  "Save BUFFERS, one after the other, and call THEN once they all are."
  (if (null buffers)
      (funcall then)
    (with-current-buffer (car buffers)
      (lambda ()
        (git--save-this (lambda (saved)
                          (if saved
                              (git--save (cdr buffers) then)
                            (message "%s" (git--not-saved (car buffers) "nothing was done")))))))))

(defun git--saving (buffers then)
  "Call THEN, after offering to save BUFFERS, whose changes git would not see:
it reads the files."
  (if (null buffers)
      (funcall then)
    (y-or-n (format "Save %s first?" (string-join buffers ", "))
            (lambda () (git--save buffers then))
            then)))

(defun git--save-this (then)
  "Save the current buffer, and call THEN with whether it was."
  (unless (save-buffer-async then) (funcall then nil)))

(defun git--not-saved (buffer so)
  "Return what says that BUFFER was not saved, with the reason when it has just been
given, and SO, what comes of it."
  (let ((why (or (current-message) "")))
    (format "%s: %s" (if (string-prefix-p "Cannot save " why) why
                       (format "%s was not saved" buffer))
            so)))

(defun git--conflict-left-p (path)
  "Whether the file PATH still has some of the marks git leaves around a conflict."
  (let ((text (when (and (file-exists-p path) (not (file-directory-p path)))
                (read-file-to-string path))))
    (and text (string-match-p "(?m)^(?:<{7,}|>{7,}) " text) t)))

(defcommand git-stage () nil
  "Stage what this line is about for the next commit: the hunk point is in, the
file on this line or every file of a section on its title; with a region, the
lines of it inside a hunk, or all the files and hunks it touches. A file in
conflict is told to be settled."
  (git--on-changes '(untracked unstaged conflicts head)
                   (cond ((git--here-p 'staged) "This is staged already")
                         ((git--here-p 'since)
                          "Staged is what differs from the last commit: d h shows that")
                         ((git--here-p 'commit)
                          "This is in a commit: a puts it into the files")
                         (t "Nothing here to stage"))
                   t 'git--stage-chosen))

(defcommand git-unstage () nil
  "Take what this line is about out of the next commit, and leave the files as
they are: a hunk, a file, every file of a section, or the lines or all that a
region touches, as `git-stage' has it."
  (git--on-changes '(staged head) "Nothing staged here"
                   t (lambda (chosen) (git--stage (git--split chosen) t))))

(defun git--here-p (&rest sections)
  "Whether what point's line is about is of one of SECTIONS."
  (memq (plist-get (git--item) :section) sections))

(defun git--every (section otherwise question then)
  "Call THEN with every file of SECTION chosen, or say OTHERWISE when it has
none; ask QUESTION first when some of the changes are staged and some not,
since which are would not be known any more."
  (git--when-ready
   (lambda ()
     (let ((items (git--files-of section)) (view (current-buffer)))
       (cond
        ((null items) (message "%s" otherwise))
        ((git--files-of (if (eq section 'staged) 'unstaged 'staged))
         (y-or-n question
                 (lambda ()
                   (with-current-buffer view (lambda () (funcall then (list items nil nil)))))
                 nil))
        (t (funcall then (list items nil nil))))))))

(defcommand git-stage-all () nil
  "Stage every change of the files git keeps, those deleted too: not the files
it does not track, nor those in conflict. Asks first when some changes are
staged already."
  (git--every 'unstaged "Nothing to stage"
              "Stage everything? What is staged now will not be told apart."
              'git--stage-chosen))

(defcommand git-unstage-all () nil
  "Take everything staged out of the next commit, and leave the files as they
are. Asks first when some changes are not staged."
  (git--every 'staged "Nothing is staged"
              "Unstage everything? What is staged now will not be told apart."
              (lambda (chosen) (git--stage (git--split chosen) t))))

;; ---------------------------------------------------------------------------
;; Throwing away
;; ---------------------------------------------------------------------------

(defun git--take-out (view groups from to)
  "Take the hunks of GROUPS, as `git--parts' has them, only the lines FROM to TO
when given, out of the buffers of their files, one after the other. What is
asked for in VIEW meanwhile waits."
  (when (member view (all-buffer-names))
    (buffer-put 'git-taking (and groups t) view)
    (if (null groups)
        (with-current-buffer view 'git--go-on)
      (let* ((group (car groups)) (path (with-current-buffer view
                                          (lambda () (git--path (car group)))))
             (next (lambda () (git--take-out view (cdr groups) from to)))
             (take (lambda (buffer) (git--take-from buffer group from to next))))
        (cond ((get-file-buffer path) (funcall take (get-file-buffer path)))
              ((find-file-noselect-async path take))
              (t (funcall next)))))))

(defun git--take-from (buffer group from to then)
  "Take the hunks of GROUP, one of `git--parts', only the lines FROM to TO when
given, out of BUFFER, that of their file, where an undo brings them back; save
it unless it has unsaved changes of its own; and call THEN. BUFFER is nil when
the file cannot be read."
  (let ((name (git--printable (plist-get (plist-get (car group) :file) :path)))
        (pairs (cdr group)))
    (if (null buffer)
        (progn (message "%s cannot be read" name) (funcall then))
      (with-current-buffer buffer
        (lambda ()
          (save-restriction
            (widen)
            (let ((plan (diff--plan pairs from to t)) (own (buffer-modified-p)) (why nil))
              (cond
               ((buffer-read-only-p) (setq why "%s is read-only"))
               ((null (car plan)) (setq why "%s has other lines now: g reads the status again"))
               (t (replace-regions (nth 1 plan))
                  (when own (setq why "Taken out of %s, which has other changes to save"))))
              (if why
                  (progn (message why name) (funcall then))
                (git--save-this
                 (lambda (saved)
                   (when saved (message "Taken out of %s: an undo there brings it back" name))
                   (funcall then)))))))))))

(defun git--check-out (root files revision)
  "Make FILES of the repository at ROOT what the index has, or what REVISION
has, the last commit in the index too, and their buffers, whatever they have
that is not saved. One that is not there goes away."
  (let* ((new-p (lambda (file) (unless revision (git--announced-p file))))
         (back (mapcan (lambda (file)
                         (let ((paths (git--paths (list file) 'unstaged)))
                           (if (funcall new-p file) (butlast paths) paths)))
                       files)))
    (git--do-with-paths root '("rm" "-q" "-f") (git--names (seq-filter new-p files)))
    (git--do-with-paths root (append '("restore" "--quiet" "--worktree")
                                     (when revision (list (concat "--source=" revision)))
                                     (when (equal revision "HEAD") '("--staged")))
                        back (lambda (_) (git--read-files root back)))))

(defun git--read-files (root paths)
  "Have the buffers of the files PATHS of the repository at ROOT read them again,
whatever they have that is not saved."
  (dolist (name paths)
    (let* ((path (expand-file-name name root)) (buffer (get-file-buffer path)))
      (when (and buffer (file-exists-p path))
        (with-current-buffer buffer
          (lambda () (set-buffer-modified-p nil) (revert-buffer-async)))))))

(defun git--announced-p (file)
  "Whether the index has only the name of FILE, one of a status, as git add -N
leaves it: brought back from there it would have nothing in it."
  (and (member (plist-get file :tree) '("A" "C" "R")) t))

(defun git--in-the-way (root paths)
  "Return what is in the repository at ROOT where one of PATHS, which are gone,
would come back, and git would put it in place of: something of its name, or a
file that has the name of a directory it was in. Return nil for nothing."
  (let ((names (make-hash-table :test 'equal)) (read (make-hash-table :test 'equal))
        (found nil))
    (dolist (path paths)
      (let ((parts (unless found (split-string path "/"))) (at ""))
        (while parts
          (unless (gethash at read)
            (puthash at t read)
            (dolist (name (list-dir (concat root at))) (puthash (concat at name) t names)))
          (let* ((name (concat at (pop parts))) (inside (concat name "/")))
            (cond ((gethash inside names) (unless parts (setq found inside)))
                  (t (when (gethash name names) (setq found name))
                     (setq parts nil)))
            (setq at inside)))))
    found))

(defun git--discard (chosen)
  "Throw away what CHOSEN is, as `git--on-changes' gives it: hunks and lines at
once, and files once that is agreed to."
  (let* ((root (gethash :root (git--state))) (from (nth 1 chosen)) (to (nth 2 chosen))
         (untracked (eq (plist-get (car (nth 0 chosen)) :section) 'untracked))
         (revision (gethash :revision (git--state))) (apply (gethash :apply (git--state)))
         ;; What there is nothing to go back to of.
         (made-p (lambda (file) (if revision (plist-get file :made)
                                  (member (plist-get file :tree) '("A" "C")))))
         (split (git--split chosen
                            (lambda (item)
                              (or untracked (funcall made-p (plist-get item :file))))))
         (files (nth 0 split)) (groups (nth 1 split)) (view (current-buffer))
         (paths (git--paths files 'unstaged)) (way (git--in-the-way root (git--gone files)))
         (unsaved (seq-find (lambda (buffer)
                              (member (git--path-of buffer (git--state)) paths))
                            (git--unsaved root)))
         (rest (lambda ()
                 ;; What is staged of it would still be in the next commit.
                 (when apply
                   (dolist (group groups) (funcall apply root group from to t t)))
                 (git--take-out view groups from to))))
    (cond
     ((null files) (funcall rest))
     ((seq-find 'git--module-p files)
      (message "A submodule is put back by git submodule update, or from inside it"))
     (way (message "%s is in the way, and would be lost: move it first" (git--printable way)))
     (untracked
      (yes-or-no (format "Delete %s, which git has no copy of?" (git--said files))
                 (lambda ()
                   (git--do-with-paths root '("clean" "-q" "-f" "-d") (git--names files)
                                       (lambda (_) (git--say-left root files)))
                   (funcall rest))))
     ((seq-find made-p files)
      (yes-or-no (format (if (cdr files) "Throw away the changes of %s, and delete those %s?"
                           "Delete %s, which %s?")
                         (git--said files)
                         (if revision (concat revision " does not have") "git has no copy of"))
                 (lambda () (git--check-out root files revision) (funcall rest))))
     (t
      (y-or-n (format "Throw away the changes of %s%s%s?" (git--said files)
                      (if (member revision '(nil "HEAD")) "" (concat " since " revision))
                      (if unsaved ", those not saved too" ""))
              (lambda () (git--check-out root files revision) (funcall rest))
              nil)))))

(defun git--say-left (root files)
  "Say which of FILES, untracked in the repository at ROOT, git has deleted only
in part, directories, and why."
  (let ((left (seq-filter (lambda (file)
                            (and (string-suffix-p "/" (plist-get file :path))
                                 (file-exists-p (expand-file-name (plist-get file :path) root))))
                          files)))
    (when left
      (message "Still there: %s, with a repository inside, or files git leaves out"
               (git--said left)))))

;; What throws away the thing a line is about, when that is not a change of a
;; file, by the :kind of its item: functions of none.
(setq git--discards nil)

(defun git--on-discard (kind function)
  "Have FUNCTION throw away what a line whose item is of KIND is about."
  (setq git--discards (cons (cons kind function)
                            (seq-remove (lambda (one) (eq (car one) kind)) git--discards))))

(defconst git--sides
  '(("ours" "--ours" ("UU" "AA" "UD" "AU") 1) ("theirs" "--theirs" ("UU" "AA" "DU" "UA") 2))
  "The two versions of a file in conflict: what a message calls each, what has git
write it, what git status says of the files that have it, and which it is of those
the file has.")

(defun git--on-side-p (file side)
  "Whether FILE, in conflict, is there in the version SIDE, one of `git--sides': a
side may have deleted it."
  (member (plist-get file :state) (nth 2 side)))

(defun git--choose-version (chosen)
  "Ask which of the two versions of the files of CHOSEN, which are in conflict, is
to stay, all of it, or whether they are to be as git left them."
  (let* ((files (nth 0 (git--split chosen))) (one (unless (cdr files) (car files)))
         (root (gethash :root (git--state)))
         (both (seq-filter (lambda (file)
                             (and (not (git--module-p file))
                                  (seq-every-p (lambda (side) (git--on-side-p file side))
                                               git--sides)))
                           files))
         (sides (mapcar (lambda (side)
                          (list (concat (capitalize (car side))
                                        (if (or (null one) (git--on-side-p one side)) ""
                                          ", deleted"))
                                (lambda () (git--settle root files side))
                                (substring (car side) 0 1)))
                        git--sides))
         (again (lambda () (git--write-versions root both "--merge" 'git--read-files))))
    (ask-buttons (format "%s, %s: which version stays, all of it?" (git--said files)
                         (if one (cdr (assoc (plist-get one :state) git--conflict-words))
                           "in conflict"))
                 (append sides (when both (list (list "Both, in conflict again" again "b")))))))

(defun git--write-versions (root files option then)
  "Have git write FILES, in conflict in the repository at ROOT, as OPTION of git
checkout says, and call THEN with ROOT and the paths it has written, some at a
time."
  (dolist (paths (git--batches (git--names files) 'identity))
    (git--do root (append (list "checkout" "--quiet" option "--") paths)
             (lambda (_) (funcall then root paths)))))

(defun git--settle (root files side)
  "Make FILES, in conflict in the repository at ROOT, what the version SIDE, one
of `git--sides', has, and stage them; one that it has deleted goes away. Of a
submodule git writes no version: its commit is staged, and it stays as it is."
  (let* ((there-p (lambda (file) (git--on-side-p file side))) (at (nth 3 side))
         (module-p (lambda (file) (equal (nth at (plist-get file :modes)) "160000")))
         (there (seq-filter there-p files)) (gone (seq-remove there-p files))
         (said (lambda (_)
                 (message "%s %s %s, and staged" (git--said files) (if (cdr files) "are" "is")
                          (if (= (length gone) (length files)) "deleted"
                            (concat "now " (car side)))))))
    (git--write-versions root (seq-remove module-p there) (nth 1 side)
                         (lambda (root paths)
                           (git--read-files root paths)
                           (git--do-with-paths root '("add") paths said)))
    (dolist (file (seq-filter module-p there))
      (git--do root (list "update-index" "--cacheinfo"
                          (format "160000,%s,%s" (nth at (plist-get file :hashes))
                                  (plist-get file :path)))
               said))
    (git--do-with-paths root '("rm" "--quiet") (git--names gone) said)))

(defcommand git-discard () nil
  "Throw away the changes this line is about that are not staged: a hunk, a
file, every file of a section, or the lines or all that a region touches, as
`git-stage' has it. Hunks and lines are taken out of the buffer of the file,
where an undo brings them back; for a file it asks first, and an untracked one
is deleted. Of a file in conflict it asks which of the two versions stays."
  (let ((other (cdr (assq (plist-get (git--item) :kind) git--discards))))
    (if (and other (not (use-region-p)))
        (funcall other)
      (git--on-changes '(untracked unstaged conflicts head since)
                       (cond ((git--here-p 'staged)
                              "Unstage it first: only what is not staged is thrown away")
                             ((git--here-p 'commit)
                              "This is in a commit: v takes it out of the files")
                             (t "Nothing here to throw away"))
                       nil
                       (if (git--here-p 'conflicts) 'git--choose-version 'git--discard)))))

;; ---------------------------------------------------------------------------
;; Files git is not told about
;; ---------------------------------------------------------------------------

(defun git--patterns (path)
  "Return the patterns that have git leave out PATH, a file or, with a slash at
its end, a directory of a status, each (PATTERN . WHAT-IT-IS-OF): the one of
nothing else first."
  (let* ((directory (string-suffix-p "/" path)) (end (if directory "/" ""))
         ;; What stands for other characters there is said to stand for itself;
         ;; a newline has no other way than one that stands for any.
         (parts (mapcar (lambda (part)
                          (replace-regexp-in-string
                           " $" "\\\\ "
                           (replace-regexp-in-string
                            "\n" "?" (replace-regexp-in-string "[\\\\*?\\[]" "\\\\\\&" part))))
                        (split-string (string-remove-suffix "/" path) "/")))
         (name (car (last parts))) (up (butlast parts))
         (found (list (cons (concat (replace-regexp-in-string "^[#!]" "\\\\\\&" name) end)
                            (if directory "every directory of this name"
                              "every file of this name"))
                      (cons (concat "/" (string-join parts "/") end)
                            (if directory "this directory" "this file")))))
    (when (and (not directory) (string-match "^.+(\\.[^. ]+)$" name))
      (push (cons (concat "*" (match-string 1 name)) "every file that ends so") found))
    (while up
      (push (cons (concat "/" (string-join up "/") "/") "all of this directory") found)
      (setq up (butlast up)))
    (reverse found)))

(defcommand git-ignore (&optional privately) ("P")
  "Have git leave out the untracked file on this line, or every one chosen, and
list it no more: ask for the pattern, which goes in the .gitignore at the top
of the repository, for all who use it. PRIVATELY, C-u, only this copy has it."
  (git--on-changes
   '(untracked) "Only a file git does not track can be left out" nil
   (lambda (chosen)
     (let* ((root (gethash :root (git--state))) (files (nth 0 chosen))
            (patterns (mapcar (lambda (item)
                                (git--patterns (plist-get (plist-get item :file) :path)))
                              files))
            (ignore (lambda (lines) (git--ignore root lines privately))))
       (if (cdr files)
           (y-or-n (format "Have git leave out %d files, each by its name?" (length files))
                   (lambda () (funcall ignore (mapcar 'caar patterns))) nil)
         (minibuffer-read "Leave out:"
                          (lambda (typed)
                            (unless (string-blank-p typed) (funcall ignore (list typed))))
                          (lambda (typed) (fuzzy-filter typed (car patterns)))
                          :key 'git-ignore :default (caar (car patterns))))))))

(defun git--ignore (root patterns privately)
  "Have git leave out PATTERNS in the repository at ROOT: in its .gitignore, or
in a file of its own when PRIVATELY."
  (let ((write (lambda (path)
                 (git--add-lines
                  path patterns
                  (lambda (why)
                    (message "%s" (or why (format "Left out: %s, by %s" (string-join patterns ", ")
                                                  (file-relative-name path root))))
                    (run-hook-with-args "git-change-functions" root))))))
    (if (not privately)
        (funcall write (expand-file-name ".gitignore" root))
      (git--start root '("rev-parse" "--git-path" "info/exclude")
                  (lambda (code output errors)
                    (when (git--said-p output)
                      (let ((path (expand-file-name (string-trim output) root)))
                        (make-directory (file-name-directory path) t)
                        (funcall write path))))))))

(defun git--add-lines (path lines then)
  "Add LINES, but for those that are there, at the end of the file PATH, made
when it is not there, and call THEN with nil, or with why it was not saved."
  (let* ((name (file-name-nondirectory path)) (there (get-file-buffer path))
         (add (lambda (buffer)
                (if (null buffer)
                    (funcall then (format "%s cannot be read" name))
                  (with-current-buffer buffer
                    (lambda ()
                      (save-restriction
                        (widen)
                        (let* ((own (buffer-modified-p)) (text (buffer-string))
                               (old (split-string text "\n"))
                               (new (seq-remove (lambda (line) (member line old)) lines)))
                          (save-excursion
                            (goto-char (point-max))
                            (unless (or (null new) (equal text "") (string-suffix-p "\n" text))
                              (insert "\n"))
                            (dolist (line new) (insert line "\n")))
                          (cond
                           (own (funcall then (format "Written in %s, which has changes to save"
                                                      name)))
                           ((null new) (funcall then nil))
                           (t (git--save-this
                               (lambda (saved)
                                 (unless there (kill-buffer buffer))
                                 (funcall then (unless saved
                                                 (format "%s was not saved" name)))))))))))))))
    (cond (there (funcall add there))
          ((not (file-exists-p path))
           (buffer-create "*git-new*")
           (with-current-buffer "*git-new*"
             (lambda ()
               (erase-buffer)
               (insert (string-join lines "\n") "\n")
               (write-file-async
                path (lambda (saved)
                       ;; It is called as its file is once that is written.
                       (kill-buffer (or (get-file-buffer path) "*git-new*"))
                       (funcall then (unless saved (format "%s was not saved" name))))))))
          ((find-file-noselect-async path add))
          (t (funcall add nil)))))

;; ---------------------------------------------------------------------------
;; Any other command
;; ---------------------------------------------------------------------------

(defun git--words (text)
  "Return the words of TEXT, a command line: blanks part them, but not inside
quotes nor after a backslash."
  (let ((words nil) (at 0)
        (piece "\"(?:\\\\.|[^\"\\\\])*\"|'[^']*'|\\\\.|[^\\s\"'\\\\]"))
    (while (string-match (concat "(?:" piece ")+") text at)
      (let ((word (match-string 0 text)) (end (match-end 0)) (from 0) (bare ""))
        (while (string-match piece word from)
          (let ((part (match-string 0 word)))
            (setq from (match-end 0)
                  bare (concat bare
                               (cond ((string-prefix-p "'" part)
                                      (substring part 1 (- (length part) 1)))
                                     ((string-prefix-p "\"" part)
                                      (replace-regexp-in-string
                                       "\\\\([\"\\\\])" "\\1"
                                       (substring part 1 (- (length part) 1))))
                                     ((string-prefix-p "\\" part) (substring part 1))
                                     (t part))))))
        (push bare words)
        (setq at end)))
    (reverse words)))

(defcommand git-command () nil
  "Ask for the arguments of git, run it at the top of the repository and show
what it says in a strip along the bottom. It has no terminal: it opens no
editor, and asks no question."
  (git--with-root
   (lambda (root)
     (minibuffer-read
      "git "
      (lambda (text)
        (let ((args (git--words text)))
          (when (equal (car args) "git") (setq args (cdr args)))
          (when args
            (git--do root args
                     (lambda (output)
                       (git--reread root)
                       (git--show-last root))
                     :typed t))))
      :key 'git-command))))

(defun git--show-last (root)
  "Show what the last command git ran at ROOT said, or that it is done when it
said nothing."
  (let* ((name (git--buffer root "git-output" 'git-output-mode))
         (line (with-current-buffer name (lambda () (buffer-get 'git-last-line))))
         (said (with-current-buffer name
                 (lambda () (- (line-number-at-pos (point-max)) line 2)))))
    (if (< said 1)
        (message "Done: git said nothing")
      (git--show-output root line))))

(defun git--reread (root)
  "Read again the files of the repository at ROOT that the windows show, when
they are no longer as they were read: the others are as they are looked at."
  (dolist (buffer (mapcar 'window-buffer (window-list)))
    (let ((path (with-current-buffer buffer 'buffer-file-name)))
      (when (and path (string-prefix-p root path) (not (buffer-modified-p buffer))
                 (file-exists-p path))
        (with-current-buffer buffer
          (lambda ()
            (when (compare-texts (list buffer) (or (read-file-to-string path) ""))
              (revert-buffer-async))))))))

;; ---------------------------------------------------------------------------
;; Keys, menus and colours
;; ---------------------------------------------------------------------------

(dolist (binding '(("n" . git-next) ("p" . git-previous)
                   ("M-n" . git-next-section) ("M-p" . git-previous-section)
                   ("<tab>" . git-toggle) ("<backtab>" . git-toggle-all)
                   ("<ret>" . git-visit) ("o" . git-visit-beside) ("<space>" . git-visit-beside)
                   ("s" . git-stage) ("S" . git-stage-all)
                   ("u" . git-unstage) ("U" . git-unstage-all) ("k" . git-discard)
                   ("i" . git-ignore)
                   ("+" . git-more-context) ("-" . git-less-context)
                   ("!" . git-command) ("$" . git-show-output)
                   ("g" . git-refresh) ("?" . describe-mode) ("q" . quit-window)))
  (define-key 'git-status-mode (car binding) (cdr binding)))

(define-key 'git-output-mode "q" 'quit-window)
(define-key 'git-output-mode "$" 'quit-window)

;; A double click on a line goes where Return does: the `mouse' page.
(put 'git-status-mode 'double-click-command 'git-visit)

;; The Git menu, on the bar of a status, and what a right click there offers:
;; the `menus' page.
(dolist (entry '(("Stage" . git-stage) ("Unstage" . git-unstage) ("Throw Away" . git-discard)
                 ("Leave Out..." . git-ignore)
                 ("Stage Everything" . git-stage-all) ("Unstage Everything" . git-unstage-all)
                 ("--show" . nil) ("Open or Close" . git-toggle)
                 ("Open or Close All" . git-toggle-all) ("Go to the File" . git-visit)
                 ("More Unchanged Lines" . git-more-context)
                 ("Fewer Unchanged Lines" . git-less-context)
                 ("--git" . nil) ("Run Git..." . git-command)
                 ("What Git Said" . git-show-output) ("Refresh" . git-refresh)
                 ("Close" . quit-window)))
  (menu-bar-add (list "Git" (car entry)) (cdr entry) nil :mode 'git-status-mode))

(context-menu-add 'git-status-mode "Stage" 'git-stage
                  '(git--here-p 'untracked 'unstaged 'conflicts))
(context-menu-add 'git-status-mode "Unstage" 'git-unstage '(git--here-p 'staged))
(context-menu-add 'git-status-mode "Throw Away" 'git-discard '(git--here-p 'untracked 'unstaged))
(context-menu-add 'git-status-mode "Choose a Version..." 'git-discard '(git--here-p 'conflicts))
(context-menu-add 'git-status-mode "Leave Out..." 'git-ignore '(git--here-p 'untracked))
(context-menu-add 'git-status-mode "--go" nil)
(context-menu-add 'git-status-mode "Go to the File" 'git-visit '(plist-get (git--item) :file))

(add-syntax-rule 'git-status-mode
                 (concat "^(?:(?:Conflicts|Untracked|Unstaged|Staged|Stashes|Unpulled|Unpushed)"
                         " \\([0-9]+\\)|Recent commits)(?: \\.\\.\\.)?$")
                 'git-section)
(add-syntax-rule 'git-status-mode "^Head: +(\\S+(?: branch)?)" 'git-branch 1)
(add-syntax-rule 'git-status-mode "^Head: +.*?  ([0-9a-f]{4,}) " 'git-hash 1)
(add-syntax-rule 'git-status-mode "^Upstream: +([^ ,]+)" 'git-remote 1)
(add-syntax-rule 'git-status-mode "^(?:([0-9a-f]{4,40})|(stash@\\{[0-9]+\\})) " 'git-hash)
(add-syntax-rule 'git-status-mode "^(?:both|added by|deleted by) [a-z]+" 'diff-removed)
(add-syntax-rule 'git-status-mode "^new file +" 'diff-added)
(add-syntax-rule 'git-status-mode "^(?:modified|renamed|copied|new type|changed)" 'diff-changed)
(add-syntax-rule 'git-status-mode "^deleted" 'diff-removed)
(diff-colour-lines 'git-status-mode)

(define-face 'git-section nil nil '("bold"))
(define-face 'git-branch "cyan" nil '("bold"))
(define-face 'git-remote "green")
(define-face 'git-hash "yellow")

(log "git loaded")
(provide 'git)
