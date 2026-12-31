;;; git-branch --- branches, stashes, and what comes from and goes to other
;;; repositories.
;;;
;;; `git-switch' goes to another branch and `git-branch-create' makes one;
;;; `git-stash' puts aside what has changed; `git-fetch', `git-pull' and
;;; `git-push' talk to the repository a branch is shared through; `git-merge'
;;; and `git-rebase' put two branches together, and `git-continue', `git-skip'
;;; and `git-abort' go on with it after a conflict.
;;;
;;; User manual: the `git-branch' page.
;;; Design: `doc/architettura-editor.typ, <mod-git-branch>`.

(require 'commands)
(require 'debug)
(require 'git)
(require 'git-diff)

;; ---------------------------------------------------------------------------
;; What a repository has
;; ---------------------------------------------------------------------------

(defun git-branch--current (root)
  "Return the name of the branch the repository at ROOT is on, or nil."
  (let ((head (or (git--read-first (file-name-concat (git--directory root) "HEAD")) "")))
    (when (string-prefix-p "ref: refs/heads/" head) (substring head 16))))

(defun git-branch--ask (root then)
  "Call THEN with what is known of the branch the repository at ROOT is on, a
plist: :branch, its name, nil on none; :upstream, what it follows, :remote, the
repository that is in, `.' for this one, and :ref, its name there; :ahead and
:behind, how many commits each has that the other has not, both nil when what
it follows is not there; :remotes, the names of the other repositories known
here; and :settings, those of git for a pull and a push, of (NAME . VALUE), the
one that counts first."
  (let ((branch (git-branch--current root)))
    (git--all
     (list (git--asking root "for-each-ref"
                        (concat "--format=%(upstream:short)%00%(upstream:remotename)%00"
                                "%(upstream:remoteref)")
                        (concat "refs/heads/" (or branch "?")))
           (git--asking root "rev-list" "--left-right" "--count" "@{upstream}...HEAD")
           (git--asking root "remote")
           (git--asking root "config" "-z" "--get-regexp"
                        (concat "^(pull\\.(rebase|ff)|branch\\..*\\.(rebase|pushremote)|"
                                "push\\.default|remote\\.(pushdefault|.*\\.push))$")))
     (lambda (answers)
       (let ((follows (when (git--said-p (nth 0 answers)) (car (git--pairs (nth 0 answers)))))
             (apart (when (nth 1 answers) (split-string (string-trim (nth 1 answers)) "\t"))))
         (funcall then
                  (list :branch branch
                        :upstream (when (git--said-p (nth 0 follows)) (nth 0 follows))
                        :remote (nth 1 follows) :ref (nth 2 follows)
                        :behind (when apart (string-to-number (nth 0 apart)))
                        :ahead (when apart (string-to-number (nth 1 apart)))
                        :remotes (git--lines (or (nth 2 answers) ""))
                        :settings
                        (reverse
                         (mapcar (lambda (entry)
                                   (let ((parts (split-string entry "\n")))
                                     (cons (nth 0 parts) (or (nth 1 parts) "true"))))
                                 (seq-remove (lambda (entry) (equal entry ""))
                                             (split-string (or (nth 3 answers) "")
                                                           git--nul)))))))))))

(defun git-branch--setting (now &rest names)
  "Return the value of the first of NAMES git has a setting for, by NOW: names
as git writes them, small but for that of a branch or a repository."
  (cdr (seq-find 'identity
                 (mapcar (lambda (name) (assoc name (plist-get now :settings))) names))))

(defun git-branch--list (root then)
  "Call THEN with the branches of the repository at ROOT and of those it knows,
each (NAME . ABOUT), the last written first: a list of two, HERE and THERE."
  (git--start
   root '("for-each-ref" "--sort=-committerdate"
          "--format=%(refname)%00%(symref)%00%(committerdate:relative)%00%(contents:subject)"
          "refs/heads" "refs/remotes")
   (lambda (code output errors)
     (let ((here nil) (there nil))
       (dolist (row (when (git--said-p output) (git--pairs output)))
         (let ((about (git--printable (concat (nth 2 row) ", " (nth 3 row)))))
           (cond ((not (equal (nth 1 row) "")))
                 ((string-prefix-p "refs/heads/" (nth 0 row))
                  (push (cons (substring (nth 0 row) 11) about) here))
                 (t (push (cons (substring (nth 0 row) 13) about) there)))))
       (funcall then (list (reverse here) (reverse there)))))))

(defun git-branch--there (name)
  "Return the name in its own repository of NAME, a branch of another one as
origin/topic."
  (replace-regexp-in-string "^[^/]*/" "" name))

(defun git-branch--choose (root prompt offered then &optional default)
  "Ask with PROMPT for a branch of the repository at ROOT, DEFAULT for an empty
answer, and call THEN with the name and, once git has said them, HERE and
THERE, as `git-branch--list' has them. The prompt opens at once, for what is
typed meanwhile to go in it. OFFERED returns those it completes, given the
two."
  (let ((branches nil) (names nil) (answered nil))
    (git-branch--list root (lambda (found)
                             (setq branches found names (apply offered found))
                             (when answered (funcall answered))))
    (minibuffer-read
     prompt
     (lambda (typed)
       (let ((name (string-trim typed)))
         (cond ((equal name ""))
               ((string-prefix-p "-" name) (message "%s names no branch" name))
               (t (setq answered (lambda () (apply then name branches)))
                  (when branches (funcall answered))))))
     (lambda (typed) (fuzzy-filter typed names))
     :key 'git-branch :default default)))

(defun git-branch--but (name branches)
  "Return BRANCHES, each (NAME . ABOUT), without that called NAME."
  (seq-remove (lambda (branch) (equal (car branch) name)) branches))

(defun git-branch--before (root)
  "Return the name of the branch the repository at ROOT was on before this one,
or nil: git writes in a file each time it goes from one to another. Those that
are no more, and a commit it was at on none, are passed over."
  (let* ((log (git-branch--short-text (file-name-concat (git--directory root) "logs/HEAD")))
         (text (substring log (max 0 (- (length log) 50000))))
         (there (git-branch--those-there root)) (current (git-branch--current root))
         (left 20) (name nil))
    (while (and (null name) (> left 0)
                (string-match "(?s)^.*\tcheckout: moving from (\\S+) to " text))
      (let ((found (match-string 1 text)))
        (setq text (substring text 0 (match-beginning 1)) left (- left 1))
        (when (and (not (equal found current)) (funcall there found)) (setq name found))))
    name))

(defun git-branch--those-there (root)
  "Return a function that says whether the repository at ROOT has a branch, by
its name: each is a file, or a line of the one git gathers them in."
  (let* ((own (git--directory root))
         ;; Those of a worktree are where the others of the repository are.
         (common (git--read-first (file-name-concat own "commondir")))
         (git (if common (expand-file-name common own) own))
         (packed (git-branch--short-text (file-name-concat git "packed-refs"))))
    (lambda (name)
      (let ((file (file-name-concat git "refs/heads" name)))
        (or (and (file-exists-p file) (not (file-directory-p file)))
            (string-search (concat " refs/heads/" name "\n") packed))))))

(defun git-branch--short-text (path)
  "Return the text of the file PATH, empty when there is none or it is too long
to be read while a key waits."
  (let ((attributes (file-attributes path)))
    (if (and (eq (car attributes) 'ok) (< (cdr (assq 'size (nth 1 attributes))) 1000000))
        (read-file-to-string path)
      "")))

(defun git-branch--name (typed)
  "Return the name of a branch for TYPED: with dashes for the blanks, which
none has."
  (replace-regexp-in-string "\\s+" "-" (string-trim typed)))

;; ---------------------------------------------------------------------------
;; Running what can stop half way
;; ---------------------------------------------------------------------------

(defun git-branch--conflicts (root then)
  "Call THEN with the names of the files in conflict in the repository at ROOT."
  (git--start root '("diff" "--name-only" "--diff-filter=U" "-z")
              (lambda (code output errors)
                (funcall then (seq-uniq (seq-remove (lambda (name) (equal name ""))
                                                    (split-string output git--nul)))))))

(defun git-branch--do (root args said &rest options)
  "Run git with ARGS, which write the files of the repository at ROOT, once what
was asked for before is done; then say SAID, a text or a function that gives
one from what git printed and the lines of its errors. When it has left files
in conflict say that instead. OPTIONS are :else, other arguments to try with
when it has done nothing, and :then, called with whether all went well."
  (git--queue root (lambda (done) (git-branch--try root args said options done))))

(defun git-branch--try (root args said options done)
  "Do what `git-branch--do' says, and call DONE."
  (git--start
   root args
   (lambda (code output errors)
     (git--reread root)
     (git-branch--conflicts
      root
      (lambda (files)
        (if (and (null files) (not (equal code 0)) (plist-get options :else))
            (git-branch--try root (plist-get options :else) said
                             (list :then (plist-get options :then)) done)
          (unwind-protect
              (progn
                (cond
                 (files
                  (git--log root args code output errors)
                  (git--hide-output root)
                  (git-branch--say-conflicts root files))
                 (t
                  (git--ended root args code output errors
                              (lambda (_)
                                (message "%s" (if (stringp said)
                                                  said
                                                (funcall said output errors)))))))
                (when (plist-get options :then)
                  (funcall (plist-get options :then) (and (null files) (equal code 0)))))
            (funcall done))))))
   :askpass t :changes t))

(defun git-branch--in-conflict (files)
  "Return how a message says that FILES are in conflict."
  (if (cdr files)
      (format "%d files are in conflict" (length files))
    (concat (git--printable (car files)) " is in conflict")))

(defun git-branch--say-conflicts (root files)
  "Say that git, at ROOT, has left FILES in conflict, and what to do of it. In a
file whose conflicts have just been settled offer to go to the next; otherwise go
to the first in the status, along the bottom when no window has it. A message
alone would be lost: the files git has written are read again in a moment, and
each says so."
  (let ((what (plist-get (git--doing root) :what)) (status (git--status-buffer root)))
    (if (and git-branch--asked (buffer-file-name))
        (git-branch--offer-next
         root (if what (format "The %s has stopped again" what) "Git has stopped") files "")
      (unless (member status (mapcar 'window-buffer (window-list)))
        (display-buffer-in-strip status (min 16 (+ 6 (length files)))))
      (git--refresh status (lambda () (git--goto-path (expand-file-name (car files) root))))
      (message "%s: settle %s, stage with s%s" (git-branch--in-conflict files)
               (if (cdr files) "them" "it")
               (cond ((eq what 'merge) ", and m c goes on with the merge")
                     (what (format ", and r c goes on with the %s" what))
                     (t ""))))))

(defun git-branch--ready (root then)
  "Call THEN with what `git-branch--ask' knows of the repository at ROOT, after
offering to save its files and once nothing changes it any more."
  (git--saving (git--unsaved root)
               (lambda () (git--after root (lambda () (git-branch--ask root then))))))

;; ---------------------------------------------------------------------------
;; Branches
;; ---------------------------------------------------------------------------

(defcommand git-switch () nil
  "Go to another branch: ask which, with those of this repository and of the
others it knows, and the one you were on before for an empty answer. What has
changed and is not committed comes along, or git says which files are in the
way. A branch of another repository is made here, to follow it; a name that is
none is that of a new one."
  (git--with-root
   (lambda (root)
     (git-branch--choose
      root "Go to branch:"
      (lambda (here there)
        (append (git-branch--but (git-branch--current root) here)
                (seq-remove (lambda (branch) (assoc (git-branch--there (car branch)) here))
                            there)))
      (lambda (name here there)
        (git--saving (git--unsaved root) (lambda () (git-branch--go root name here there))))
      (git-branch--before root)))))

(defun git-branch--leaving (root then)
  "Call THEN, which leaves the commit the repository at ROOT is at, after asking
when it is on no branch and has commits that are in none."
  ;; In the middle of a rebase git does not leave it at all, and says so.
  (if (or (git-branch--current root) (git--doing root))
      (funcall then)
    (git--start
     root '("rev-list" "--count" "HEAD" "--not" "--branches" "--remotes" "--tags")
     (lambda (code output errors)
       (let ((lost (string-to-number (string-trim output))))
         (if (= lost 0)
             (funcall then)
           (yes-or-no (format "%s here %s in no branch: leave %s? (b c makes a branch)"
                              (git-branch--count lost) (if (= lost 1) "is" "are")
                              (if (= lost 1) "it" "them"))
                      then nil)))))))

(defun git-branch--go (root name here there)
  "Go to NAME in the repository at ROOT: one of the branches HERE; one of those
THERE, made here to follow it; any other commit, on no branch; or a new one."
  (let ((go (lambda (args said)
              (git-branch--leaving root (lambda () (git-branch--do root args said))))))
    (cond
     ((assoc name here) (funcall go (list "switch" name) (format "On %s now" name)))
     ((and (assoc name there) (not (assoc (git-branch--there name) here)))
      (funcall go (list "switch" "--track" name)
               (format "On %s now, which follows %s" (git-branch--there name) name)))
     (t
      (git--start
       root (list "rev-parse" "--verify" "--quiet" (concat name "^{commit}"))
       (lambda (code output errors)
         (if (equal code 0)
             (y-or-n (format "%s is not a branch here: go to its commit, on no branch?" name)
                     (lambda ()
                       (funcall go (list "switch" "--detach" name)
                                (format "At %s now, on no branch" name)))
                     nil)
           (let ((name (git-branch--name name)))
             (y-or-n (format "There is no branch %s: make it here?" name)
                     (lambda ()
                       (git-branch--do root (list "switch" "--create" name)
                                       (format "On %s now, a new branch" name)))
                     nil)))))))))

(defcommand git-branch-create (&optional from) ("P")
  "Make a branch from the last commit and go to it: ask its name. What has
changed and is not committed comes along. FROM is another commit to make it
from; C-u asks for it."
  (git--with-root
   (lambda (root)
     (let ((make (lambda (from)
                   (minibuffer-read
                    (if from (format "New branch from %s:" from) "New branch:")
                    (lambda (typed)
                      (let ((name (git-branch--name typed)))
                        (unless (equal name "")
                          (let ((go (lambda ()
                                      (git-branch--do
                                       root (append (list "switch" "--no-track" "--create" name)
                                                    (when from (list from)))
                                       (format "On %s now, a new branch" name)))))
                            (if (null from)
                                (funcall go)
                              (git--saving (git--unsaved root)
                                           (lambda () (git-branch--leaving root go))))))))
                    :key 'git-new-branch))))
       (if (or (null from) (stringp from))
           (funcall make from)
         (git--read-revision root "New branch from:" make))))))

(defcommand git-branch-rename () nil
  "Change the name of the branch you are on. In other repositories it keeps the
one it has."
  (git--with-root
   (lambda (root)
     (let ((current (git-branch--current root)))
       (if (null current)
           (message "On no branch")
         (minibuffer-read
          (format "New name of %s:" current)
          (lambda (typed)
            (let ((name (git-branch--name typed)))
              (unless (member name (list "" current))
                (git--do root (list "branch" "--move" current name)
                         (lambda (output) (message "%s is called %s now" current name))))))
          :key 'git-new-branch :initial current))))))

(defcommand git-branch-delete () nil
  "Ask for a branch and delete it. When it has commits that are in no other say
how many first; a branch of another repository, as origin/topic, is deleted
there."
  (git--with-root
   (lambda (root)
     (git-branch--choose
      root "Delete branch:"
      (lambda (here there) (append (git-branch--but (git-branch--current root) here) there))
      (lambda (name here there)
        (cond
         ((equal name (git-branch--current root))
          (message "You are on %s: go to another branch first" name))
         ((assoc name here) (git-branch--delete root name))
         ((assoc name there)
          (let ((branch (git-branch--there name)) (remote (car (split-string name "/"))))
            (yes-or-no (format "Delete %s in %s, for all who use it?" branch remote)
                       (lambda ()
                         (git-branch--far root (list "push" "--delete" remote branch)
                                          (format "Deleting %s" name)
                                          (lambda (output errors) (message "Deleted %s" name))))
                       nil)))
         (t (message "There is no branch %s" name))))))))

(defun git-branch--delete (root name)
  "Delete the branch NAME of the repository at ROOT, after asking when it has
commits that are nowhere else."
  (git--after
   root
   (lambda ()
     (git--start
      root (list "rev-list" "--count" (concat "refs/heads/" name) "--not" "HEAD"
                 (concat "--exclude=" name) "--branches" "--remotes" "--tags")
      (lambda (code output errors)
        (let ((lost (string-to-number (string-trim output)))
              (delete (lambda ()
                        (git--do root (list "branch" "-D" name)
                                 (lambda (output)
                                   (message "%s" (car (git--lines output))))))))
          (if (= lost 0)
              (funcall delete)
            (yes-or-no (format "%s has %s that %s in no other: delete it?" name
                               (git-branch--count lost) (if (= lost 1) "is" "are"))
                       delete nil))))))))

(defun git-branch--count (count)
  "Return how a message says COUNT commits."
  (format "%d commit%s" count (if (= count 1) "" "s")))

;; ---------------------------------------------------------------------------
;; Stashes
;; ---------------------------------------------------------------------------

(defcommand git-stash (&optional untracked) ("P")
  "Put aside every change that is not committed, staged or not, and leave the
files as the last commit has them; `git-stash-pop' brings them back. Ask for a
few words to know it by. With UNTRACKED, C-u, put aside the files git does not
track too."
  (git--with-root
   (lambda (root)
     (minibuffer-read
      (if untracked "Put aside, new files too, as:" "Put aside as:")
      (lambda (typed)
        (git--saving (git--unsaved root)
                     (lambda ()
                       (git--after root (lambda ()
                                          (git-branch--put-aside root (string-trim typed)
                                                                 untracked))))))
      nil nil :key 'git-stash))))

(defun git-branch--put-aside (root said untracked)
  "Stash what has changed in the repository at ROOT, to be known by SAID unless
that is empty, and with UNTRACKED the files git does not track too."
  (git--start
   root (list "status" "--porcelain=v2" "-z")
   (lambda (code output errors)
     (let* ((files (cdr (git--read-status output))) (conflicts (git--in-section files 'conflicts))
            (new (git--in-section files 'untracked)))
       (cond
        (conflicts (git--say-conflicts conflicts))
        ((or (null files) (and (not untracked) (= (length new) (length files))))
         (message (if files
                      "Only files git does not track have changed: C-u puts them aside too"
                    "Nothing has changed since the last commit")))
        (t
         (git-branch--do
          root (append '("stash" "push") (when (and untracked new) '("--include-untracked"))
                       (unless (equal said "") (list "--message" said)))
          "Put aside: z p brings it back")))))))

(defun git-branch--on-stash (then)
  "Call THEN with the repository here, and the name and the subject of the stash
this line is about, or of the last one, once nothing changes them any more; or
say that there is none."
  (let ((hash (when (eq (plist-get (git--item) :kind) 'stash) (plist-get (git--item) :hash))))
    (git--with-root
     (lambda (root)
       (git--after
        root
        (lambda ()
          (git--start
           root '("stash" "list" "--format=%gd%x00%gs%x00%H")
           (lambda (code output errors)
             (let* ((all (when (git--said-p output) (git--pairs output)))
                    (one (if hash
                             (seq-find (lambda (stash) (equal (nth 2 stash) hash)) all)
                           (car all))))
               (if one
                   (funcall then root (nth 0 one) (git--printable (nth 1 one)))
                 (message (if hash "That stash is not there any more" "Nothing is stashed"))
                 ))))))))))

(defun git-branch--unstash (what said)
  "Bring back with WHAT, pop or apply, the stash this line is about or the last
one, and say SAID, a format for its subject."
  (git-branch--on-stash
   (lambda (root name subject)
     (git--saving
      (git--unsaved root)
      (lambda ()
        ;; What was staged is staged again, unless what is there now is in the
        ;; way of it.
        (git-branch--do root (list "stash" what "--index" name) (format said subject)
                        :else (list "stash" what name)))))))

(defcommand git-stash-pop () nil
  "Bring back what the stash on this line put aside, or the last one, and take
it off the list. When it is in conflict with what is there it stays on it."
  (git-branch--unstash "pop" "Back, and off the list: %s"))

(defcommand git-stash-apply () nil
  "Bring back what the stash on this line put aside, or the last one, and leave
it on the list, to bring it back elsewhere too."
  (git-branch--unstash "apply" "Back, and still on the list: %s"))

(defcommand git-stash-drop () nil
  "Throw away the stash on this line, or the last one, after asking."
  (git-branch--on-stash
   (lambda (root name subject)
     (y-or-n (format "Throw away %s, %s?" name subject)
             (lambda ()
               (git--do root (list "stash" "drop" name)
                        ;; What git says has its hash, to bring it back with.
                        (lambda (output) (message "%s" (car (git--lines output))))))
             nil))))

;; ---------------------------------------------------------------------------
;; Other repositories
;; ---------------------------------------------------------------------------
;;
;; What talks to another repository takes as long as the network does, and
;; changes nothing of the files here: it does not wait its turn with what
;; does, nor is it waited for. What it brings is put into the branch after.

;; The names of the processes that talk to another repository now.
(setq git-branch--talking nil)

(defun git-branch--far (root args said then &optional refused)
  "Run git with ARGS, which talk to another repository from the one at ROOT,
saying SAID meanwhile; then call THEN with what it printed and the lines of
its errors, or, when it failed, REFUSED, if given, which returns non-nil when
it has said why."
  (let ((name nil))
    (message "%s..." said)
    (setq name (git--start
                root args
                (lambda (code output errors)
                  (setq git-branch--talking (remove name git-branch--talking))
                  (unwind-protect
                      (cond
                       ((equal code 0)
                        (git--ended root args code output errors
                                    (lambda (_) (funcall then output errors))))
                       ((and refused (numberp code) (funcall refused output errors))
                        (git--log root args code output errors))
                       (t (git--ended root args code output errors nil)))
                    (run-hook-with-args "git-change-functions" root)))
                :askpass t :changes t))
    (when name (push name git-branch--talking))))

(defcommand git-stop () nil
  "Stop git, when it is talking to another repository: a fetch, a pull or a
push that gets no answer."
  (if (null git-branch--talking)
      (message "Git is talking to no other repository")
    (mapc 'process-stop git-branch--talking)))

(defun git-branch--which (root now prompt then)
  "Call THEN with the name of another repository the one at ROOT knows, which is
as NOW says: the only one, or the one asked for with PROMPT; when it knows none
ask for the address of one."
  (let ((remotes (plist-get now :remotes)))
    (cond
     ((null remotes)
      (minibuffer-read
       "No other repository is known here. The address of one, to call origin:"
       (lambda (typed)
         (let ((address (string-trim typed)))
           (unless (equal address "")
             (git--do root (list "remote" "add" "--" "origin" address)
                      (lambda (output) (funcall then "origin"))))))
       :key 'git-address))
     ((null (cdr remotes)) (funcall then (car remotes)))
     (t (minibuffer-read prompt then (lambda (typed) (fuzzy-filter typed remotes))
                         :key 'git-remote :require-match t
                         :default (or (car (member (plist-get now :remote) remotes))
                                      (car (member "origin" remotes))))))))

(defun git-branch--apart (now)
  "Return how a message says what NOW says is to be pulled and to be pushed, or
nil when the branch follows none."
  (let ((behind (plist-get now :behind)) (ahead (plist-get now :ahead))
        (upstream (plist-get now :upstream)))
    (cond ((null upstream) nil)
          ((null behind) (format "%s is not there" upstream))
          ((= behind 0) (format "nothing new in %s%s" upstream
                                (if (= ahead 0) ""
                                  (format ", %s to push" (git-branch--count ahead)))))
          (t (format "%s to pull from %s%s" (git-branch--count behind) upstream
                     (if (= ahead 0) "" (format ", and %d to push" ahead)))))))

(defun git-branch--fetched (root)
  "Say how the branch of the repository at ROOT is after a fetch."
  (git-branch--ask
   root (lambda (now)
          (message "Fetched%s" (let ((said (git-branch--apart now)))
                                 (if said (concat ": " said) ""))))))

(defcommand git-fetch (&optional ask) ("P")
  "Read what the repository this branch is shared through has that is new,
without changing any branch or file here. With ASK, C-u, ask which one."
  (git--with-root
   (lambda (root)
     (git-branch--ask
      root
      (lambda (now)
        (let ((fetch (lambda (remote)
                       (git-branch--far root (list "fetch" remote) (concat "Fetching " remote)
                                        (lambda (output errors) (git-branch--fetched root)))))
              (mine (car (member (plist-get now :remote) (plist-get now :remotes)))))
          (if (and mine (not ask))
              (funcall fetch mine)
            (git-branch--which root now "Fetch from:" fetch))))))))

(defcommand git-fetch-all () nil
  "Read what every repository known here has that is new, and forget the
branches that are not there any more."
  (git--with-root
   (lambda (root)
     (git-branch--far root '("fetch" "--all" "--prune") "Fetching"
                      (lambda (output errors) (git-branch--fetched root))))))

(defun git-branch--how (now)
  "Return how a pull puts together two branches that have both gone on, by the
settings of git in NOW: merge, rebase, rebase-merges, only, when it does not,
or nil when they do not say."
  (let ((rebase (git-branch--setting
                 now (format "branch.%s.rebase" (plist-get now :branch)) "pull.rebase")))
    (cond ((member rebase '("merges" "m")) 'rebase-merges)
          ((member rebase '("false" "no" "off" "0")) 'merge)
          (rebase 'rebase)
          ((equal (git-branch--setting now "pull.ff") "only") 'only)
          ((git-branch--setting now "pull.ff") 'merge))))

(defcommand git-pull (&optional how) nil
  "Bring here what the branch this one follows has that is new. When both have
commits the other has not, HOW is merge, for a commit that puts them together,
or rebase, to make those of here again on top of the others; unless given, it
is as the settings of git say, or asks. A branch that follows none is asked for
one."
  (git--with-root
   (lambda (root)
     (git-branch--ready
      root
      (lambda (now)
        (cond
         ((null (plist-get now :branch)) (message "On no branch: there is nothing to pull"))
         ((null (plist-get now :upstream))
          (git-branch--follow root "%s follows no branch. Pull from:"
                              (lambda () (git-pull how))))
         ((member (plist-get now :remote) (plist-get now :remotes))
          (let ((remote (plist-get now :remote)))
            (git-branch--far root (list "fetch" remote) (concat "Pulling from " remote)
                             (lambda (output errors) (git-branch--take root how)))))
         ;; It follows a branch of this repository.
         (t (git-branch--take root how))))))))

(defun git-branch--take (root how)
  "Put into the branch of the repository at ROOT what is in the one it follows,
as `git-pull' does with HOW."
  (git--after
   root
   (lambda ()
     (git-branch--ask
      root
      (lambda (now)
        (let* ((upstream (plist-get now :upstream)) (behind (plist-get now :behind))
               (said (when behind
                       (format "Pulled %s of %s" (git-branch--count behind) upstream)))
               (how (or how (git-branch--how now)))
               (merge (lambda () (git-branch--do root '("merge" "@{upstream}") said)))
               ;; Given no commit it leaves out those the other branch had once
               ;; and has made again.
               (rebase (lambda ()
                         (git-branch--do
                          root (append '("rebase" "--autostash")
                                       (when (eq how 'rebase-merges) '("--rebase-merges")))
                          said))))
          (cond
           ((null behind) (message "%s is not there" upstream))
           ((= behind 0) (message "Nothing to pull: there is %s" (git-branch--apart now)))
           ((= (plist-get now :ahead) 0)
            (git-branch--do root '("merge" "--ff-only" "@{upstream}") said))
           ((eq how 'only)
            (message "Both %s and %s have gone on: F r or F m" (plist-get now :branch) upstream))
           ((eq how 'merge) (funcall merge))
           (how (funcall rebase))
           (t
            (ask-buttons
             (format "%s and %s have both gone on, by %s and by %d: how to put them together?"
                     (plist-get now :branch) upstream
                     (git-branch--count (plist-get now :ahead)) behind)
             (list (list "Rebase mine on top" rebase "r") (list "Merge" merge "m")
                   (list "Leave them" nil "l")))))))))))

(defcommand git-pull-rebase () nil
  "Do what `git-pull' does, and make the commits that are only here again on
top of the new ones, whatever the settings of git say."
  (git-pull 'rebase))

(defcommand git-pull-merge () nil
  "Do what `git-pull' does, with a commit that puts the two branches together,
whatever the settings of git say."
  (git-pull 'merge))

(defcommand git-branch-follow () nil
  "Ask for the branch this one is to follow: what `git-pull' brings comes from
it, and the status says what is new in each of the two."
  (git--with-root
   (lambda (root)
     (git-branch--follow
      root "Branch for %s to follow:"
      (lambda ()
        (git-branch--ask
         root (lambda (now)
                (message "%s follows %s now: %s" (plist-get now :branch)
                         (plist-get now :upstream) (git-branch--apart now)))))))))

(defun git-branch--follow (root prompt then)
  "Ask for the branch the one of the repository at ROOT is to follow, with
PROMPT, a format for its name, and call THEN once it does."
  (let ((current (git-branch--current root)))
    (if (null current)
        (message "On no branch")
      (git-branch--choose
       root (format prompt current)
       ;; That of the same name first.
       (lambda (here there)
         (let ((same (lambda (branch) (equal (git-branch--there (car branch)) current))))
           (append (seq-filter same there) (seq-remove same there)
                   (git-branch--but current here))))
       (lambda (name here there)
         (if (or (assoc name there) (assoc name here))
             (git--do root (list "branch" (concat "--set-upstream-to=" name))
                      (lambda (output) (funcall then)))
           (message "There is no branch %s" name)))))))

(defun git-branch--goes (now)
  "Return where the settings of git in NOW have a push send its branch: a list
of the repository and of the name of the branch there, that one nil when the
settings of the repository say where, and t when none does; or nil when they
do not say which repository."
  (let* ((branch (plist-get now :branch)) (from (plist-get now :remote))
         (to (or (git-branch--setting now (format "branch.%s.pushremote" branch)
                                      "remote.pushdefault")
                 (when (plist-get now :upstream) from)))
         (there (string-remove-prefix "refs/heads/" (or (plist-get now :ref) "")))
         (default (git-branch--setting now "push.default")))
    (cond ((not (member to (plist-get now :remotes))) nil)
          ((git-branch--setting now (format "remote.%s.push" to)) (list to nil))
          ;; What it follows says nothing of where it goes when that is another
          ;; repository.
          ((or (equal there branch) (not (equal to from))
               (member default '("current" "matching")))
           (list to branch))
          ((member default '("upstream" "tracking")) (list to there))
          (t (list to t)))))

(defun git-branch--where (root ask then)
  "Call THEN with what `git-branch--ask' knows of the repository at ROOT, the
name of another one its branch is to be sent to, and the one it has there, or
nil when that is not known: as the settings of git say, or else, and with ASK,
asking."
  (git--after
   root
   (lambda ()
     (git-branch--ask
      root
      (lambda (now)
        (let* ((branch (plist-get now :branch)) (upstream (plist-get now :upstream))
               (goes (git-branch--goes now)) (to (nth 0 goes)) (name (nth 1 goes)))
          (cond
           ((null branch) (message "On no branch: b c makes one of what is here"))
           ((or ask (null goes))
            (git-branch--which root now (format "Push %s to:" branch)
                               (lambda (to) (funcall then now to branch))))
           ((eq name t)
            (ask-buttons
             (format "%s follows %s, which has another name. Push it where?" branch upstream)
             (list (list (concat "To " upstream)
                         (lambda ()
                           (funcall then now to (string-remove-prefix "refs/heads/"
                                                                      (plist-get now :ref))))
                         "t")
                   (list (format "As %s/%s" to branch) (lambda () (funcall then now to branch))
                         "a")
                   (list "Nowhere" nil "n"))))
           (t (funcall then now to name)))))))))

(defun git-branch--send (root now to name &optional over)
  "Push the branch NOW is about, of the repository at ROOT, to the one called TO,
as NAME there, and say how it went. With OVER, the hash of the commit that is
at NAME, put it in place of what is there."
  (let* ((branch (plist-get now :branch)) (upstream (plist-get now :upstream))
         (where (if name (concat to "/" name) to)))
    (git-branch--far
     root
     (append '("push" "--porcelain")
             (when over (list (format "--force-with-lease=refs/heads/%s:%s" name over)))
             ;; One that follows none follows this from then on, and so does one
             ;; that is to have there the name it has here.
             (when (and name (or (null upstream)
                                 (and (equal name branch) (equal to (plist-get now :remote)))))
               '("--set-upstream"))
             (list to)
             (when name (list (format "refs/heads/%s:refs/heads/%s" branch name))))
     (format "Pushing %s to %s" branch where)
     (lambda (output errors)
       ;; Each branch has a line, with what became of it at its start.
       (if (string-match-p "(?m)^=\t" output)
           (message "Nothing to push: %s has all of it" where)
         (message "Pushed %s to %s" branch where)))
     (lambda (output errors)
       (cond
        ((string-match-p "(?m)^!.*\\((?:fetch first|non-fast-forward)\\)" output)
         (message "%s has commits that are not here: %sP f puts these in their place" where
                  (if (equal where upstream) "F F brings them, " ""))
         t)
        ((string-match-p "(?m)^!.*\\(stale info\\)" output)
         (message "%s is not as it was last read: f f reads it again" where)
         t))))))

(defcommand git-push (&optional ask) ("P")
  "Send the commits of this branch to the one it follows in another repository,
or where the settings of git say. A branch that follows none goes there with
the name it has, and follows it from then on; when several repositories are
known, or with ASK, C-u, ask to which. When there are commits there that are
not here say so, and send nothing."
  (git--with-root
   (lambda (root)
     (git-branch--where root ask
                        (lambda (now to name) (git-branch--send root now to name))))))

(defcommand git-push-force () nil
  "Do what `git-push' does, and put this branch in place of the one that is
there, whose commits that are not here are lost there: after a rebase, or a
commit made again. Say how many they are and ask first; if others arrive
meanwhile nothing is sent."
  (git--with-root
   (lambda (root)
     (git-branch--where
      root nil
      (lambda (now to name)
        (let ((there (format "refs/remotes/%s/%s" to (or name "?"))))
          (git--all
           (list (git--asking root "rev-parse" "--verify" "--quiet" there)
                 (git--asking root "rev-list" "--count" (concat "HEAD.." there))
                 ;; Those that are here too, made again, are not lost.
                 (git--asking root "log" "--right-only" "--cherry-pick" "--no-merges"
                              "--format=%an%x00%s" (concat "HEAD..." there)))
           (lambda (answers)
             (let ((count (string-to-number (string-trim (or (nth 1 answers) "0")))))
               (if (= count 0)
                   ;; There is nothing there to lose, or nothing known of it.
                   (git-branch--send root now to name)
                 (git-branch--over-there
                  (concat to "/" name) count
                  (when (git--said-p (nth 2 answers)) (git--pairs (nth 2 answers)))
                  (lambda ()
                    (git-branch--send root now to name
                                      (string-trim (nth 0 answers)))))))))))))))

(defun git-branch--over-there (where count lost then)
  "Ask whether to put a branch in place of WHERE, which has COUNT commits that
are not here, and call THEN if so: LOST are those that are not in any form,
each (AUTHOR SUBJECT)."
  (if (null lost)
      (y-or-n (format "%s has %s made again here: put these in their place?" where
                      (git-branch--count count))
              then nil)
    (yes-or-no (format (if (null (cdr lost))
                           "%s has a commit that is not here, \"%s\" by %s: lose it there?"
                         (concat "%s has " (git-branch--count (length lost))
                                 " that are not here, the last \"%s\" by %s: lose them there?"))
                       where
                       (truncate-string-to-width (git--printable (nth 1 (car lost))) 40)
                       (nth 0 (car lost)))
               then nil)))

;; ---------------------------------------------------------------------------
;; Putting branches together
;; ---------------------------------------------------------------------------

(defun git-branch--other (prompt then)
  "Ask with PROMPT, a format for the name of the branch you are on, for another
one or any other commit, for an empty answer that on this line of a history;
then, after offering to save the files and once nothing changes them any more,
call THEN with the repository here and it."
  (git--with-root
   (lambda (root)
     (let ((current (git-branch--current root)))
       (git-branch--choose
        root (format prompt (or current "HEAD"))
        (lambda (here there) (append (git-branch--but current here) there))
        (lambda (name here there)
          (git--saving (git--unsaved root)
                       (lambda () (git--after root (lambda () (funcall then root name))))))
        ;; The others the status lists are in this branch already.
        (when (git--here-p 'log 'unpulled) (git--commit-here)))))))

(defun git-branch--unless-in (root name then)
  "Call THEN unless the branch of the repository at ROOT has every commit of
NAME already: then say so."
  (git--start root (list "merge-base" "--is-ancestor" name "HEAD")
              (lambda (code output errors)
                (if (equal code 0)
                    (message "Nothing to do: every commit of %s is here" name)
                  (funcall then)))))

(defcommand git-merge (&optional commit) ("P")
  "Ask for a branch and put what it has into this one. When this one has nothing
of its own it just goes on to where the other is; with COMMIT, C-u, there is a
commit that says they were put together all the same."
  (git-branch--other
   "Merge into %s:"
   (lambda (root name)
     (git-branch--unless-in
      root name
      (lambda ()
        (git-branch--do root (append '("merge") (when commit '("--no-ff")) (list name))
                        (concat "Merged " name)))))))

(defcommand git-merge-squash () nil
  "Ask for a branch and stage all that it has changed, to commit it here as one
commit: this branch does not know where it comes from."
  (git-branch--other
   "Squash into %s:"
   (lambda (root name)
     (git-branch--unless-in
      root name
      (lambda ()
        (git-branch--do root (list "merge" "--squash" name)
                        (format "What %s has changed is staged: c c commits it" name)))))))

(defun git-branch--again (root commits then)
  "Call THEN, which makes COMMITS of the repository at ROOT again, a list of
arguments of git rev-list: after asking, when some are in another repository
already."
  (git--all
   (list (apply 'git--insisting root "rev-list" "--count" commits)
         (apply 'git--asking root "rev-list" "--count" (append commits '("--not" "--remotes"))))
   (lambda (answers)
     (when (nth 0 answers)
       (let* ((all (string-to-number (string-trim (nth 0 answers))))
              (known (- all (string-to-number (string-trim (or (nth 1 answers) "0"))))))
         (if (= known 0)
             (funcall then)
           (y-or-n (format "%s to make again, %d of which in another repository already: go on?"
                           (git-branch--count all) known)
                   then nil)))))))

(defcommand git-rebase () nil
  "Ask for a branch, or any other commit, and make the commits of this one that
it has not again on top of it. What is not committed is put aside meanwhile."
  (git-branch--other
   "Rebase %s on top of:"
   (lambda (root name)
     (git-branch--again
      root (list (concat name "..HEAD"))
      (lambda ()
        (git-branch--do root (list "rebase" "--autostash" name)
                        (concat "On top of " name)))))))

(defun git-branch--corrections (commits)
  "Return (COUNT BASE), how many of COMMITS, each (HASH PARENTS SUBJECT) and the
last one first, are corrections of another among them, as `git-commit-fixup'
makes them, and the parent of the oldest they are of, nil for the first commit
of all; or nil when there are none."
  (let ((count 0) (oldest -1) (index 0) (all (apply 'vector commits)))
    (while (< index (length all))
      (let ((subject (nth 2 (aref all index))) (at (+ index 1)) (found nil))
        (when (string-match "^(?:(?:fixup|squash|amend)! )+(.+)$" subject)
          (let ((wanted (match-string 1 subject)))
            (while (and (null found) (< at (length all)))
              (let ((one (aref all at)))
                (if (or (string-prefix-p wanted (nth 2 one)) (string-prefix-p wanted (nth 0 one)))
                    (setq found at)
                  (setq at (+ at 1))))))
          (when found (setq count (+ count 1) oldest (max oldest found)))))
      (setq index (+ index 1)))
    (when (> count 0)
      (list count (car (split-string (nth 1 (aref all oldest)) " "))))))

(defcommand git-rebase-corrections () nil
  "Put each correction, a commit made with `git-commit-fixup', into the commit
it is of: every commit from the oldest of those on is made again."
  (git--with-root
   (lambda (root)
     (git-branch--ready
      root
      (lambda (now)
        (git--start
         root '("log" "-500" "--format=%H%x00%P%x00%s")
         (lambda (code output errors)
           (let* ((found (when (git--said-p output)
                           (git-branch--corrections (git--pairs output))))
                  (count (nth 0 found)) (base (nth 1 found))
                  (first (equal (or base "") "")))
             (if (null found)
                 (message "No correction to put in its place: c f on a commit makes one")
               (git-branch--again
                root (list (if first "HEAD" (concat base "..HEAD")))
                (lambda ()
                  (git-branch--do
                   root (list "rebase" "--interactive" "--autosquash" "--autostash"
                              (if first "--root" base))
                   (if (= count 1) "The correction is in its place"
                     (format "%d corrections are in their places" count))))))))))))))

;; ---------------------------------------------------------------------------
;; Going on after a conflict
;; ---------------------------------------------------------------------------

(defun git-branch--doing (then)
  "Call THEN with the repository here and what it is in the middle of: merge,
rebase, cherry-pick, revert or am, which are commands of git too; or say that
it is in the middle of nothing."
  (git-branch--ready-here
   (lambda (root)
     (let ((what (plist-get (git--doing root) :what)))
       (if what
           (funcall then root what)
         (message "No merge nor rebase is half done here"))))))

(defun git-branch--ready-here (then)
  "Call THEN with the repository here, after offering to save its files and once
nothing changes it any more."
  (git--with-root
   (lambda (root)
     (git--saving (git--unsaved root)
                  (lambda () (git--after root (lambda () (funcall then root))))))))

(defun git-branch--over (root what)
  "Return what is said once git has gone on, without a conflict, with WHAT the
repository at ROOT was in the middle of: a rebase may stop where it was told
to as well."
  (lambda (output errors)
    (if (git--doing root)
        (format "The %s has stopped where it was told to: r c goes on" what)
      (format "The %s is done" what))))

;; Whether a command was given since git was asked something: a key offered once
;; it has answered would take one that was meant for something else.
(setq git-branch--asked nil)

(defun git-branch--command-given ()
  "Know that another command is given."
  (setq git-branch--asked nil)
  (remove-hook nil "pre-command-hook" 'git-branch--command-given))

(defun git-branch--ask-to-offer ()
  "Begin a command that offers a key once git has answered."
  (clear-transient-keymap)
  (setq git-branch--asked t)
  (add-hook nil "pre-command-hook" 'git-branch--command-given))

(defun git-branch--offer (text key command words)
  "Say TEXT, and offer KEY, which gives COMMAND and does what WORDS say, unless
another command was given meanwhile."
  (unless (and git-branch--asked
               (set-transient-keymap (list (cons key command))
                                     (format "%s  (%s %s)" text key words) 'release))
    (message "%s" text)))

(defun git-branch--offer-next (root text files still)
  "Say TEXT, and that FILES are in conflict in the repository at ROOT, with STILL
after it, and offer to go to the next one; or, with none, that none is any more."
  (if files
      (git-branch--offer (concat text ": " (git-branch--in-conflict files) still)
                         "n" 'git-next-conflict (if (cdr files) "goes to the next" "goes to it"))
    (git-branch--offer-to-go-on root (concat text ": nothing is in conflict any more"))))

(defun git-branch--offer-to-go-on (root text)
  "Say TEXT, and offer to go on with what the conflicts have stopped in the
repository at ROOT."
  (let ((what (plist-get (git--doing root) :what)))
    (if what
        (git-branch--offer text "c" 'git-continue (format "goes on with the %s" what))
      (message "%s" text))))

(defcommand git-stage-file () nil
  "Save this file, and stage all of it for the next commit: what has changed in it,
or a file git did not track. One that was in conflict is settled so, and n goes on
to the next that is or, with none left, c with the merge or the rebase."
  (let ((here (when (buffer-file-name) (git-diff--here))))
    (cond
     ((null (buffer-file-name)) (message "This buffer visits no file"))
     (here
      (let* ((root (nth 0 here)) (path (nth 1 here)))
        (git-branch--ask-to-offer)
        (git-branch--save
         (lambda ()
           (git--start
            ;; Not after --: this command knows no path that stands for itself.
            root (list "check-ignore" "--quiet" (concat "./" path))
            (lambda (code output errors)
              (let* ((ignored (equal code 0))
                     (doubt (cond (ignored "is ignored by git: stage it all the same?")
                                  ((git--conflict-left-p (expand-file-name path root))
                                   "still has the marks of a conflict: stage it as it is?")))
                     (stage (lambda ()
                              (git-branch--stage root path (when ignored '("--force"))))))
                (if doubt
                    (y-or-n (format "%s %s" (git--printable path) doubt) stage nil)
                  (funcall stage))))))))))))

(defun git-branch--stage (root path options)
  "Stage all of the file PATH of the repository at ROOT, with OPTIONS of git add,
and say what is still in conflict when it was."
  (git-branch--conflicts
   root
   (lambda (files)
     (git--do root (append '("add" "--all") options (list "--" path))
              (lambda (_)
                (let ((said (concat (git--printable path) " is staged")))
                  (if (member path files)
                      (git-branch--offer-next root said (remove path files) " still")
                    (message "%s" said))))))))

(defun git-branch--save (then)
  "Save this buffer when it has changes that are not, and call THEN once it is."
  (let ((buffer (current-buffer)))
    (if (not (buffer-modified-p))
        (funcall then)
      (git--save-this (lambda (saved)
                        (if saved (funcall then)
                          (message "%s" (git--not-saved buffer "nothing was staged"))))))))

(defcommand git-next-conflict () nil
  "Go to the next file of this repository that is in conflict, after the one here,
at its first conflict; or to its line in the status when it has none in its text,
as when one side has deleted it. After the last comes the first. With no file in
conflict c is offered, to go on with the merge or the rebase."
  (let ((path (or (buffer-file-name) "")))
    (git-branch--ask-to-offer)
    (git--with-root
     (lambda (root)
       (git--after
        root
        (lambda ()
          (git-branch--conflicts
           root
           (lambda (files)
             (let ((next (or (seq-find (lambda (name) (string< path (expand-file-name name root)))
                                       files)
                             (car files))))
               (if next
                   (git-branch--visit-conflict root next)
                 (git-branch--offer-to-go-on
                  root "No file of this repository is in conflict")))))))))))

(defun git-branch--visit-conflict (root name)
  "Go to the first conflict of the file NAME of the repository at ROOT, or to its
line in the status when its text has none."
  (let ((path (expand-file-name name root)))
    (if (git--conflict-left-p path)
        (diff--with-buffer (cons 'file path)
                           (lambda (buffer)
                             (git--show buffer)
                             (require 'conflicts)
                             (conflicts-first)))
      (git--show-status root path)
      (message "%s has no conflict in its text: s stages it as it is, k asks for a version"
               (git--printable name)))))

(defcommand git-continue () nil
  "Go on with the merge, the rebase, or whatever else a conflict has stopped,
now that it is settled: with the messages the commits have."
  (git-branch--ask-to-offer)
  (git-branch--doing
   (lambda (root what)
     (git-branch--conflicts
      root
      (lambda (files)
        (if files
            (git--say-conflicts (mapcar (lambda (name) (list :path name)) files))
          (git-branch--do root (list (symbol-name what) "--continue")
                          (git-branch--over root what))))))))

(defcommand git-skip () nil
  "Leave out the commit a rebase, or whatever else, has stopped at, and go on
with the next."
  (git-branch--doing
   (lambda (root what)
     (if (eq what 'merge)
         (message "A merge has no commit to leave out: m a gives it up")
       (y-or-n "Leave this commit out, and go on with the next?"
               (lambda ()
                 (git-branch--do root (list (symbol-name what) "--skip")
                                 (git-branch--over root what)))
               nil)))))

(defcommand git-abort () nil
  "Give up the merge, the rebase, or whatever else a conflict has stopped, after
asking: everything is as it was before it."
  (git-branch--doing
   (lambda (root what)
     (y-or-n (format "Give up the %s, and have everything as it was before it?" what)
             (lambda ()
               (git-branch--do root (list (symbol-name what) "--abort")
                               (format "The %s was given up" what)))
             nil))))

(git--on-discard 'stash 'git-stash-drop)
(git--on-visit
 'doing
 (lambda (item stay)
   (ask-buttons "This was stopped half way."
                '(("Go on" git-continue "g") ("Leave this commit out" git-skip "o")
                  ("Give it up" git-abort "u") ("Leave it so" nil "l")))))

(setq git--doing-keys
      (lambda (doing)
        (if (eq (plist-get doing :what) 'merge)
            "(m c goes on, m a gives it up)"
          "(r c goes on, r s leaves a commit out, r a gives it up)")))

;; ---------------------------------------------------------------------------
;; Keys and menus
;; ---------------------------------------------------------------------------

(defconst git-branch--keys
  '(("b b" . git-switch) ("b c" . git-branch-create)
    ("b m" . git-branch-rename) ("b k" . git-branch-delete) ("b u" . git-branch-follow)
    ("z z" . git-stash) ("z p" . git-stash-pop) ("z a" . git-stash-apply)
    ("z k" . git-stash-drop)
    ("f f" . git-fetch) ("f a" . git-fetch-all)
    ("F F" . git-pull) ("F r" . git-pull-rebase) ("F m" . git-pull-merge)
    ("P P" . git-push) ("P f" . git-push-force)
    ("m m" . git-merge) ("m s" . git-merge-squash)
    ("m c" . git-continue) ("m a" . git-abort)
    ("r r" . git-rebase) ("r f" . git-rebase-corrections)
    ("r c" . git-continue) ("r s" . git-skip) ("r a" . git-abort)
    ("C-c C-k" . git-stop))
  "The keys that are about branches, stashes and other repositories.")

(dolist (binding git-branch--keys)
  (define-key 'git-status-mode (car binding) (cdr binding)))

;; The `menus' page.
(dolist (entry '((("--branches") . nil)
                 (("Branch" "Go to Branch...") . git-switch)
                 (("Branch" "New Branch...") . git-branch-create)
                 (("Branch" "Rename...") . git-branch-rename)
                 (("Branch" "Delete...") . git-branch-delete)
                 (("Branch" "Follow...") . git-branch-follow)
                 (("Branch" "--merge") . nil)
                 (("Branch" "Merge...") . git-merge)
                 (("Branch" "Merge as One Commit...") . git-merge-squash)
                 (("Branch" "Rebase...") . git-rebase)
                 (("Branch" "Put Corrections in Place") . git-rebase-corrections)
                 (("Branch" "--go-on") . nil)
                 (("Branch" "Go On") . git-continue)
                 (("Branch" "Leave This Commit Out") . git-skip)
                 (("Branch" "Give Up") . git-abort)
                 (("Stash" "Put Everything Aside...") . git-stash)
                 (("Stash" "Bring It Back") . git-stash-pop)
                 (("Stash" "Bring a Copy Back") . git-stash-apply)
                 (("Stash" "Throw It Away") . git-stash-drop)
                 (("Pull") . git-pull) (("Push") . git-push)
                 (("Push Over What Is There...") . git-push-force)
                 (("Fetch") . git-fetch) (("Stop Git") . git-stop)))
  (menu-bar-add (cons "Git" (car entry)) (cdr entry) nil :mode 'git-status-mode))
(dolist (entry '(("Bring It Back" . git-stash-pop) ("Bring a Copy Back" . git-stash-apply)
                 ("Throw It Away" . git-stash-drop)))
  (context-menu-add 'git-status-mode (car entry) (cdr entry)
                    '(eq (plist-get (git--item) :kind) 'stash)))

(log "git-branch loaded")
(provide 'git-branch)
