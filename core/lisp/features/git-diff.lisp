;;; git-diff --- what is different between a file and any commit, between two
;;; commits, and in one.
;;;
;;; `git-diff-file' shows what this file has different from the last commit,
;;; `git-diff-head' what the whole repository has, `git-diff-revision' what is
;;; different since any commit or between two, and `git-show' a commit. What
;;; they show is a view of the diff module whose files, hunks and lines are
;;; staged, unstaged and thrown away as in the status. `git-compare-file' puts
;;; a file beside what it was, and `git-show-version' shows what it was by
;;; itself. User manual: the `git-diff' page. Design:
;;; `doc/architettura-editor.typ, <mod-git-diff>`.

(require 'commands)
(require 'debug)
(require 'diff)
(require 'compare)
(require 'git)

(make-minor-mode 'git-diff-mode "Git")
(minor-mode--distributed-policy 'git-diff-mode 'allow 'view)
(make-minor-mode 'git-version-mode "Git")

;; ---------------------------------------------------------------------------
;; A file as it was
;; ---------------------------------------------------------------------------
;;
;; A VERSION is the text a file has in a commit, or in the index: a blob, for
;; git, which writes it as it would write the file, with its ends of line and
;; the filters of the repository. It is a list (ROOT HASH PATH REVISION), kept
;; under git-version in the buffer that shows it, for the same one to be shown
;; in the same buffer. REVISION is what a commit that has it was called when it
;; was asked for, or nil when that is no commit.

(defconst git-diff--longest 1000000
  "How many characters the version of a file has at most, for it to be shown.")

(defun git-diff--target (version said)
  "Return VERSION as a side of a diff, as the diff module has them: a buffer
called as the file is and SAID, what the version is of."
  (cons 'version
        (cons (format "%s (%s)" (git--printable (file-name-nondirectory (nth 2 version))) said)
              (lambda (then) (git-diff--with-version version said then)))))

(defun git-diff--same-p (version buffer)
  "Whether BUFFER shows VERSION, whose hash may be cut shorter or longer."
  (let ((other (buffer-get 'git-version buffer)))
    (and other (equal (nth 0 other) (nth 0 version)) (equal (nth 2 other) (nth 2 version))
         (or (string-prefix-p (nth 1 other) (nth 1 version))
             (string-prefix-p (nth 1 version) (nth 1 other))))))

(defun git-diff--with-version (version said then)
  "Call THEN with the buffer that has VERSION, made when it is not there yet
and called as the file is and SAID; or say why there is nothing to show."
  (let ((there (seq-find (lambda (buffer) (git-diff--same-p version buffer))
                         (all-buffer-names))))
    (if there
        (progn
          (unless (nth 3 (buffer-get 'git-version there)) (buffer-put 'git-version version there))
          (funcall then there))
      (git-diff--read-version
       version (lambda (text) (funcall then (git-diff--make-buffer version said text)))))))

(defun git-diff--make-buffer (version said text)
  "Make the buffer of VERSION, which has TEXT, called as the file is and SAID,
and return its name."
  (let* ((path (expand-file-name (nth 2 version) (nth 0 version)))
         (directory (file-name-directory path))
         (file (git--printable (file-name-nondirectory path)))
         (name (format "%s (%s)" file said)))
    ;; What HEAD or the index was when an older one was made it is no longer.
    (when (and (member name (all-buffer-names)) (buffer-get 'git-version name))
      (with-current-buffer name
        (lambda ()
          (rename-buffer (format "%s (%s)" file
                                 (truncate-string-to-width (nth 1 (buffer-get 'git-version)) 7))
                         t))))
    (let ((buffer (compare-version name text (git-diff--mode-of path)
                                   (if (file-directory-p directory) directory (nth 0 version)))))
      ;; It goes when it is closed, unless what shows it is a comparison.
      (buffer-put 'compare-version nil buffer)
      (buffer-put 'git-version version buffer)
      (with-current-buffer buffer (lambda () (minor-mode-on 'git-version-mode)))
      buffer)))

(defun git-diff--mode-of (path)
  "Return the major mode of the file PATH: that of its buffer, or the one it
would open in."
  (let ((buffer (get-file-buffer path)) (rule (auto-mode-for path)))
    (cond (buffer (with-current-buffer buffer 'major-mode))
          (rule (when (nth 1 rule) (require (nth 1 rule)))
                (nth 0 rule))
          (t 'fundamental-mode))))

(defun git-diff--read-version (version then &optional otherwise)
  "Call THEN with the text of VERSION, or say why it cannot be shown: call
OTHERWISE, when given, with what would be said."
  (let* ((root (nth 0 version)) (path (nth 2 version)) (name (git--printable path))
         (args (list "cat-file" "--filters" (concat "--path=" path) (nth 1 version)))
         (refuse (or otherwise (lambda (why) (message "%s" why)))))
    (git--start
     root args
     (lambda (code output errors)
       (cond
        ((eq code 'long) (funcall refuse (format "%s is too long to be shown" name)))
        ((and otherwise (not (equal code 0))) (funcall otherwise "Git cannot read it"))
        ((not (equal code 0)) (git--failed root args code output errors))
        ((string-search git--nul output) (funcall refuse (format "%s is not a text" name)))
        ((not (string-search git--unreadable output)) (funcall then (git-diff--plain output)))
        (t
         (git--start
          root args
          (lambda (code other errors)
            (funcall then
                     (git-diff--plain
                      ;; The character that stands for what is not UTF-8 may be
                      ;; the file's own.
                      (if (or (not (equal code 0))
                              (= (git--count git--unreadable output)
                                 (git--count git--unreadable-bytes other)))
                          output
                        other))))
          :coding 'windows-1252 :most git-diff--longest))))
     :most git-diff--longest)))

(defun git-diff--plain (text)
  "Return TEXT as a buffer has it: without the signature a file may begin with,
and the CR of one all of whose lines end with CR LF."
  (let* ((text (string-remove-prefix diff--signature text)) (ends (git--count "\r\n" text)))
    (if (and (> ends 0) (= ends (git--count "\n" text)))
        (string-join (split-string text "\r\n") "\n")
      text)))

(defun git-diff--find-version (root revision path said then)
  "Call THEN with the file PATH of the repository at ROOT as it is in REVISION,
as `git-diff--target' gives it, called SAID; say so when it is not there.
REVISION is a commit, \"\" for the index, or :1, :2 or :3 for the versions of
a file in conflict."
  (git--start root (list "rev-parse" "--verify" "--quiet" (concat revision ":" path))
              (lambda (code output errors)
                (cond
                 ((equal code 0)
                  (let ((hash (string-trim output)))
                    ;; It may be a directory there, or a submodule.
                    (git--start
                     root (list "cat-file" "-t" hash)
                     (lambda (code output errors)
                       (if (not (equal (string-trim output) "blob"))
                           (when code
                             (message "There is no text of %s to show" (git--printable path)))
                         (funcall then (git-diff--target
                                        (list root hash path
                                              (unless (string-match-p "^(?::|$)" revision)
                                                revision))
                                        said)))))))
                 (code (message "%s has no %s" (if (equal revision "") "The index" said)
                                (git--printable path)))))))

(defcommand git-quit-version () nil
  "Close this version of a file, or the comparison it is part of."
  (let ((buffer (current-buffer)))
    (if (compare--state)
        (compare-quit)
      (quit-window)
      (when (member buffer (all-buffer-names)) (kill-buffer buffer)))))

(define-key 'git-version-mode "q" 'git-quit-version)

;; ---------------------------------------------------------------------------
;; Two states of the repository
;; ---------------------------------------------------------------------------
;;
;; What a view of differences shows, its KIND, is a plist: :args, what git is
;; given for it; :old and :new, what its two sides are called, :new nil when
;; it is the files as they are now; :from and :to, the commits they are of, nil
;; when they are of none; :revision, the commit the files are compared
;; with; :title; :commit, the hash of the one whose changes they are, and
;; :untracked, that of the one a stash keeps the files not tracked in; and
;; :section, that of its changes, which says what can be done with them:
;; unstaged and staged as in the status, head and since for the files compared
;; with the last commit and with another one, and commit for what is between
;; two.

(defconst git-diff--unstaged '(:section unstaged :old "index" :title "Changes not staged")
  "What the files have different from the index.")

(defconst git-diff--staged
  '(:section staged :args ("--cached") :old "HEAD" :from "HEAD" :new "index"
    :title "Changes staged")
  "What the index has different from the last commit.")

(defun git-diff--since (revision)
  "Return the kind that is what the files have different from REVISION, a
commit; or, when it is A..B, what is between the two; or, when it is A...B,
in B since it left A."
  (if (string-match "^(.*?)(\\.\\.\\.?)(.*)$" revision)
      (let* ((fork (equal (match-string 2 revision) "..."))
             (named (lambda (name) (if (equal name "") "HEAD" name)))
             (old (match-string 1 revision)) (new (match-string 3 revision))
             (old (funcall named old)) (new (funcall named new)))
        (list :section 'commit :args (list revision) :new new :to new
              :old (if fork (concat "before " new) old) :from (unless fork old)
              :title (format (if fork "Changes since %s in %s" "Changes from %s to %s") old new)))
    (list :section (if (equal revision "HEAD") 'head 'since) :args (list revision)
          :old revision :from revision :revision revision
          :title (concat "Changes since " revision))))

(defun git-diff--commit (hash short untracked)
  "Return the kind that is what the commit HASH, called SHORT, changed: a merge
from its first parent. When it is a stash, UNTRACKED is the commit that has the
files that were not tracked, or nil."
  (list :section 'commit :commit hash :old (concat "before " short) :from (concat hash "^")
        :new short :to hash :untracked untracked))

(defun git-diff--args (state form &optional commit)
  "Return what git is given to print what STATE shows in FORM, options of git
diff, or what COMMIT changed, which is part of it."
  (let ((kind (gethash :kind state)))
    (append (if commit (list "show" "-m" "--first-parent" commit) '("diff"))
            git--diff-options form '("--find-renames")
            (cdr (assq (gethash :blanks state) '((trailing . ("--ignore-space-at-eol"))
                                                 (change . ("--ignore-space-change"))
                                                 (all . ("--ignore-all-space")))))
            (unless commit (plist-get kind :args))
            '("--") (gethash :paths state))))

;; ---------------------------------------------------------------------------
;; Reading it
;; ---------------------------------------------------------------------------
;;
;; A view of differences is one of the git module whose text is a diff, as git
;; writes it: the commands of the diff module read it from the buffer, and
;; those of git from the items of its lines. Its state also has :kind; :paths,
;; the files it is about, or nil for all; :over, the lines git writes over
;; them, which list the files; :diffs, the files as `git--parse-diff' has them;
;; :long, whether there were more; and :blanks, those that make no difference.
;; The line of a file in the list has an item of kind stat, whose :name is its
;; path.

(defun git-diff--read (state then)
  "Ask git for the differences STATE shows and call THEN with t once it has
them, or with nil when git could not say."
  (let* ((root (gethash :root state)) (kind (gethash :kind state))
         (commit (plist-get kind :commit)) (untracked (plist-get kind :untracked))
         (settled (memq (plist-get kind :section) '(staged since commit)))
         (bare '("--format="))
         (over (lambda (form commit)
                 (apply 'git--insisting root
                        (git-diff--args state (append form '("--stat")) commit))))
         (diffs (lambda (form commit)
                  (lambda (done)
                    (git--read-diff
                     root
                     (git-diff--args
                      state (append form (list (format "-U%d" (gethash :context state)) "--patch"))
                      commit)
                     (lambda (diffs code errors) (funcall done (cons code diffs))))))))
    (git--all
     (append (list (funcall over (when commit '("--format=fuller" "--decorate=short")) commit)
                   (funcall diffs (when commit bare) commit))
             (when untracked
               (list (funcall over bare untracked) (funcall diffs bare untracked)))
             ;; A diff of the files does not say which of them are in conflict.
             (unless settled
               (list (apply 'git--asking root "status" "--porcelain=v2" "-z"
                            "--untracked-files=no" "--ignore-submodules=dirty" "--"
                            (gethash :paths state)))))
     (lambda (answers)
       (let ((parts (delq nil (list (nth 1 answers) (when untracked (nth 3 answers)))))
             (conflicts (make-hash-table :test 'equal)))
         (if (or (null (nth 0 answers))
                 (seq-find (lambda (part) (not (git--read-p (car part)))) parts))
             (funcall then nil)
           (puthash :over (append (git-diff--lines (nth 0 answers))
                                  (when untracked
                                    (append (list "" "Untracked files kept with it:")
                                            (git-diff--lines (nth 2 answers)))))
                    state)
           (puthash :long (and (assq 'long parts) t) state)
           (puthash :diffs (git-diff--fit (mapcan (lambda (part)
                                                    (if (eq (car part) 'long)
                                                        (git-diff--cut (cdr part))
                                                      (cdr part)))
                                                  parts))
                    state)
           (unless settled
             (dolist (file (cdr (git--read-status (or (nth 2 answers) ""))))
               (when (plist-get file :state) (puthash (plist-get file :path) file conflicts))))
           (puthash :files (git-diff--entries (gethash :diffs state) conflicts) state)
           (funcall then t)))))))

(defun git-diff--lines (text)
  "Return the lines of TEXT, but for those empty at its two ends."
  (let ((text (replace-regexp-in-string "^\n+|\n+$" "" text)))
    (unless (equal text "") (split-string text "\n"))))

(defun git-diff--cut (diffs)
  "Return DIFFS, the files of a diff that was cut short, without what may not
be whole: the last hunk, or the last file when it has no hunks yet."
  (let* ((last (car (last diffs))) (hunks (plist-get last :hunks)))
    (append (butlast diffs) (when hunks (list (git-diff--first last (butlast hunks)))))))

(defun git-diff--first (diff hunks)
  "Return DIFF, a file of a diff, with only HUNKS, the first of its own, and
:long, which says that there are more."
  (plist-put
   (plist-put (plist-put diff :hunks hunks)
              :body (if hunks
                        (string-join (append (seq-take (split-string (plist-get diff :body) "\n")
                                                       (plist-get (car (last hunks)) :limit))
                                             '(""))
                                     "\n")
                      ""))
   :long t))

(defconst git-diff--most-lines 20000
  "How many lines of hunks a view shows: what writes them has only so long.")

(defun git-diff--fit (diffs)
  "Return DIFFS, the files of a diff, each with the hunks a view has room for."
  (let ((left git-diff--most-lines))
    (mapcar (lambda (diff)
              (let* ((hunks (plist-get diff :hunks))
                     (some (seq-filter (lambda (hunk) (<= (plist-get hunk :limit) left)) hunks)))
                (when some (setq left (- left (plist-get (car (last some)) :limit))))
                (if (= (length some) (length hunks)) diff (git-diff--first diff some))))
            diffs)))

(defun git-diff--entries (diffs conflicts)
  "Return the files DIFFS are about, one for each, as the status has its files:
that of its path in CONFLICTS, a table of those in conflict, when it has one."
  (let ((entries nil))
    (dolist (diff diffs)
      (let ((entry (git-diff--entry diff conflicts)) (last (car entries)))
        ;; One that is now a link, or was one, is there twice: gone, and made.
        (when (and (plist-get entry :made)
                   (equal (plist-get entry :path) (plist-get last :path)))
          (setq entry (append (list :index "T" :tree "T" :made nil
                                    :modes (append (plist-get last :modes)
                                                   (plist-get entry :modes)))
                              (if (git--module-p last) last entry))
                entries (cons entry (cdr entries))))
        (push entry entries)))
    (reverse entries)))

(defun git-diff--entry (diff conflicts)
  "Return the file DIFF is about, for `git-diff--entries' with CONFLICTS."
  (let* ((old (plist-get diff :old)) (new (plist-get diff :new)) (head (plist-get diff :head))
         (modes (seq-filter (lambda (mode) (string-search (concat " " mode "\n") head))
                            '("120000" "160000")))
         (became (cond ((null old) "A") ((null new) "D") ((equal old new) "M") (t "R"))))
    (cond
     ((gethash (or new old) conflicts))
     ((git--combined-p diff) (list :path (or new old) :state "UU"))
     (t (list :path (or new old) :from (when (equal became "R") old) :made (null old)
              :index became :tree became :modes modes
              :module (cond ((not (member "160000" modes)) "N...")
                            ((git-diff--inside-p diff) "S.M.")
                            (t "SC..")))))))

(defun git-diff--inside-p (diff)
  "Whether DIFF, of a submodule, says only that it has changes of its own."
  (let ((commit (lambda (sign)
                  (when (string-match (concat "(?m)^\\" sign "Subproject commit (.*)$")
                                      (plist-get diff :body))
                    (match-string 1 (plist-get diff :body))))))
    (equal (funcall commit "+") (concat (or (funcall commit "-") "") "-dirty"))))

;; ---------------------------------------------------------------------------
;; Writing it
;; ---------------------------------------------------------------------------

(defun git-diff--rows (state)
  "Return the lines of STATE, a view of differences, each (TEXT . ITEM)."
  (let* ((section (plist-get (gethash :kind state) :section)) (files (gethash :files state))
         (rows (reverse (git-diff--top-rows state))) (count (length rows)))
    (dolist (diff (gethash :diffs state))
      (let* ((file (pop files))
             (about (list :section (if (plist-get file :state) 'conflicts section)
                          :file file :diff diff))
             (item (append '(:kind file) about)))
        (dolist (line (split-string (string-remove-suffix "\n" (plist-get diff :head)) "\n"))
          (push (cons line item) rows)
          (setq count (+ count 1)))
        (when (plist-get diff :hunks)
          (dolist (row (git--diff-rows diff about count git-diff--most-lines))
            (push row rows)
            (setq count (+ count 1))))
        (when (plist-get diff :long)
          (push (cons "@@ the rest of this file is too long to be shown @@" item) rows)
          (setq count (+ count 1)))))
    (cond ((gethash :long state) (push (list "What comes next is too long to be shown") rows))
          ((not (or (gethash :diffs state) (plist-get (gethash :kind state) :commit)))
           (push (list "No differences") rows)))
    (reverse rows)))

(defun git-diff--top-rows (state)
  "Return the lines over the first file of STATE: what it shows, or what git
says of the commit, and the list of the files."
  (let ((title (plist-get (gethash :kind state) :title)) (paths (gethash :paths state))
        (files (gethash :files state)) (rows nil))
    (when title
      (push (list (concat title (if paths
                                    (concat " in " (git--printable (string-join paths ", ")))
                                  "")))
            rows)
      (push (list "") rows))
    (dolist (line (gethash :over state))
      (let* ((name (when (string-match "^ (\\S.*?) +\\| +(?:[0-9]+|Bin|Unmerged)" line)
                     (diff--unquote (match-string 1 line))))
             ;; The list is in the order of the diff, but may have others.
             (there (when name
                      (memq (seq-find (lambda (file) (git-diff--listed-p name file)) files)
                            files))))
        (when there (setq files there))
        (push (if there (list line :kind 'stat :name (plist-get (car there) :path)) (list line))
              rows)))
    (when (gethash :over state) (push (list "") rows))
    (reverse rows)))

(defun git-diff--listed-p (name file)
  "Whether NAME, in a list of files as git writes it, is that of FILE: cut at
its start when it is long, and both names of one that was renamed."
  (let ((path (plist-get file :path)))
    (cond ((string-search " => " name) (plist-get file :from))
          ((string-prefix-p ".../" name) (string-suffix-p (substring name 3) path))
          (t (equal name path)))))

(defun git-diff--hashes (diff)
  "Return the hashes of the old text and of the new one of DIFF, a file of a
diff, or nil when it says none: a submodule, or a file whose text is the same.
The old one of a file in conflict is yours."
  (let ((head (plist-get diff :head)))
    (when (and (not (string-search " 160000\n" head))
               (string-match "(?m)^index ([0-9a-f]+)(?:,[0-9a-f]+)*\\.\\.([0-9a-f]+)" head))
      (list (match-string 1 head) (match-string 2 head)))))

(defun git-diff--version (root diff new said revision)
  "Return the old text of DIFF, or the NEW one, as `git-diff--target' does,
called SAID, in the repository at ROOT; its hash is looked for when it is
shown. REVISION is the commit it is of, or nil."
  (let ((path (or (plist-get diff (if new :new :old)) (plist-get diff :new))))
    (cons 'version
          (cons (format "%s (%s)" (git--printable (file-name-nondirectory path)) said)
                (lambda (then)
                  (let ((hash (nth (if new 1 0) (git-diff--hashes diff))))
                    (if hash
                        (git-diff--with-version (list root hash path revision) said then)
                      (message "There is no text of %s to show" (git--printable path)))))))))

(defun git-diff--sides (state)
  "Return the function that says what a name in the headers of STATE stands
for, as `diff--known-side' asks: a version of the file, or the file as it is now,
which is also what it stands for where the file is not there."
  (let ((kind (gethash :kind state)) (root (gethash :root state))
        (names (make-hash-table :test 'equal)))
    (dolist (diff (gethash :diffs state))
      (let* ((old (plist-get diff :old)) (new (plist-get diff :new))
             (now (cons 'file (expand-file-name (or new old) root))))
        (if old
            (puthash (concat "a/" old)
                     (if (git--combined-p diff) (git-diff--version root diff nil "ours" nil)
                       (git-diff--version root diff nil (plist-get kind :old)
                                          (plist-get kind :from)))
                     names)
          (puthash (cons nil (concat "b/" new)) now names))
        (cond ((null new) (puthash (cons nil (concat "a/" old)) now names))
              ((plist-get kind :new)
               (puthash (concat "b/" new)
                        (git-diff--version root diff t (plist-get kind :new) (plist-get kind :to))
                        names))
              (t (puthash (concat "b/" new) now names)))))
    (lambda (name) (gethash name names))))

(defun git-diff--draw (state)
  "Write STATE in the current buffer, a view of differences."
  (git--draw state)
  (buffer-put 'diff-sides (git-diff--sides state))
  (let ((view (current-buffer)))
    (git--later (lambda ()
                  (when (and (member view (all-buffer-names)) (eq (git--state view) state))
                    (with-current-buffer view 'diff--put-places))))))

;; ---------------------------------------------------------------------------
;; Showing it
;; ---------------------------------------------------------------------------

(defun git-diff--reread (done)
  "Read again what the current view shows, and call DONE as `git--refresh'
wants it called."
  (let ((state (git--state)))
    (git-diff--read
     state
     (lambda (read)
       (funcall done
                ;; Something else may be shown here meanwhile.
                (when read (lambda () (when (eq (git--state) state) (git-diff--draw state)))))))))

(defun git-diff--open (root what kind paths show &optional then none)
  "Ask git for the differences of KIND in the repository at ROOT, only in PATHS
when given; show them in the buffer of WHAT with SHOW, which is given its name
and selects its window; and call THEN there, if given. When there are none call
NONE instead, or say so when it is not given."
  (let ((state (git--make-state root 'git-diff--rows)))
    (puthash :kind kind state)
    (puthash :paths paths state)
    (puthash :revision (plist-get kind :revision) state)
    (when (eq (plist-get kind :section) 'head) (puthash :apply 'git-diff--apply state))
    (git-diff--read
     state
     (lambda (read)
       (cond
        ((null read))
        ((not (or (gethash :diffs state) (gethash :long state) (plist-get kind :commit)))
         (if none (funcall none) (git-diff--say-none root paths)))
        (t
         (let ((name (git--buffer root what 'diff-view-mode)))
           (with-current-buffer name (lambda () (git-diff--fill state)))
           (funcall show name)
           (goto-char (point-min))
           (when then (funcall then)))))))))

(defun git-diff--fill (state)
  "Make the current buffer the view of differences that STATE is."
  (minor-mode-on 'git-diff-mode)
  (goto-char (point-min))
  (buffer-put 'git-state state)
  (buffer-put 'git-read 'git-diff--reread)
  (buffer-put 'git-stale nil)
  (buffer-put 'diff-fixed t)
  (buffer-put 'diff-directory (gethash :root state))
  ;; Every blank counts until w is typed: what is seen is what is staged.
  (buffer-put 'diff-space (list nil))
  (buffer-put 'diff-refresh (lambda ()
                              (puthash :blanks (diff--space) (git--state))
                              (git--refresh (current-buffer))))
  (git-diff--draw state))

(defun git-diff--say-none (root paths)
  "Say that nothing is different in the repository at ROOT, or in PATHS, or
that git has nothing to compare those with."
  (if (null paths)
      (message "No differences")
    (git--start root (append '("ls-files" "--") paths)
                (lambda (code output errors)
                  (message (if (and (equal code 0) (equal output ""))
                               "%s is not tracked: git has nothing to compare it with"
                             "No differences in %s")
                           (git--printable (string-join paths ", ")))))))

(defun git-diff--beside (name)
  "Show the buffer NAME in the window beside this one, and go there."
  (display-buffer-beside name t))

(defun git-diff--go-to-file (path)
  "Go to the first line that is about the file PATH in the current view, and
return t, or nil when it has none."
  (let* ((state (git--state))
         (item (seq-find (lambda (item)
                           (and (eq (plist-get item :kind) 'file)
                                (equal (plist-get (plist-get item :file) :path) path)))
                         (gethash :items state))))
    (when item
      (goto-line (gethash (git--place-key item) (gethash :places state)))
      t)))

(defun git-diff--go-to-text (path line)
  "Go to what the current view has of the file PATH: to its LINE as it is on the
new side, when a hunk has it."
  (when (git-diff--go-to-file path)
    (let ((hunk (seq-find (lambda (hunk)
                            (let ((from (or (plist-get hunk :new-line) 0)))
                              (and (<= from line)
                                   (< line (+ from (or (plist-get hunk :new-count) 0))))))
                          (diff--hunks (diff--item-at 0 (line-number-at-point))))))
      (when hunk
        (let ((row (+ (plist-get hunk :line) 1)) (left (- line (plist-get hunk :new-line)))
              (entries (nth 0 (diff--body hunk))))
          (while (and entries (or (> left 0) (equal (car (car entries)) "-")))
            (unless (equal (car (car entries)) "-") (setq left (- left 1)))
            (setq row (+ row 1) entries (cdr entries)))
          (goto-line row)
          (recenter 0.5))))))

(defun git-diff--go-to-line (line)
  "Go to the hunk of the current view that has LINE of the file on its new
side, or to the first after it, or to the last."
  (let* ((hunks (diff--hunks))
         (hunk (or (seq-find (lambda (hunk)
                               (> (+ (or (plist-get hunk :new-line) 0)
                                     (or (plist-get hunk :new-count) 0))
                                  line))
                             hunks)
                   (car (last hunks)))))
    (when hunk (goto-line (plist-get hunk :line)))))

;; ---------------------------------------------------------------------------
;; Staging what is different from the last commit
;; ---------------------------------------------------------------------------
;;
;; The index is a third text there, with some of these changes and perhaps
;; others: where a hunk goes in it cannot be told from the hunk. But it has a
;; side in common with each of the two diffs of the index: with what is not
;; staged, the files; with what is, the last commit. So what is staged is what
;; is not staged yet in those lines of the file, and what is unstaged is what
;; is staged in those lines of the last commit: both are exact.

(defun git-diff--placed (pair new)
  "Return the lines of PAIR, a hunk with its lines as `diff--entries' gives it,
each (ENTRY PLACE ROW): the line on the side NEW, or else on the old one, it
is at, or comes before when it is not on that side; and its line in the diff."
  (let* ((hunk (car pair)) (row (+ (plist-get hunk :line) 1)) (away (if new "-" "+"))
         (place (if new
                    (diff--begins hunk :new-line :new-count)
                  (diff--begins hunk :old-line :old-count))))
    (mapcar (lambda (entry)
              (let ((placed (list entry place row)))
                (unless (equal (nth 0 entry) away) (setq place (+ place 1)))
                (setq row (+ row (diff--rows entry)))
                placed))
            (cdr pair))))

(defun git-diff--wanted (pairs from to new)
  "Return a function that says whether a changed line of another diff, which has
the same side NEW as PAIRS, or the same old one, is wanted, as
`git-diff--placed' gives it: one within the lines of PAIRS, hunks of the
current view with their lines; or, with FROM and TO, one of the changes that
are on those lines of the view, or in place of them."
  (let ((away (if new "-" "+")))
    (if (null from)
        (let ((ranges (mapcar (lambda (pair)
                                (let ((placed (git-diff--placed pair new)))
                                  (cons (nth 1 (car placed))
                                        (seq-count (lambda (one)
                                                     (not (equal (nth 0 (car one)) away)))
                                                   placed))))
                              pairs)))
          (lambda (one)
            (let ((place (nth 1 one)) (more (if (equal (nth 0 (car one)) away) 1 0)))
              (seq-find (lambda (range)
                          (and (>= place (car range))
                               (< place (+ (car range) (cdr range) more))))
                        ranges))))
      (let* ((key (lambda (one) (list (nth 0 (car one)) (nth 1 (car one)) (nth 1 one))))
             (changes (seq-remove (lambda (one) (equal (nth 0 (car one)) " "))
                                  (git-diff--placed (car pairs) new)))
             (chosen (seq-filter (lambda (one)
                                   (and (<= (nth 2 one) to)
                                        (> (+ (nth 2 one) (diff--rows (car one))) from)))
                                 changes))
             (places (mapcar (lambda (one) (nth 1 one)) chosen))
             (chosen (mapcar key chosen)) (changes (mapcar key changes)))
        (lambda (one)
          (cond ((member (funcall key one) chosen) t)
                ((member (funcall key one) changes) nil)
                ;; What only the index has goes with what was chosen there.
                (t (member (nth 1 one) places))))))))

(defun git-diff--only (wanted reverse)
  "Return a function that, given a hunk with its lines, returns those of a patch
with only the changes that WANTED wants: they go into the index, or out of it
with REVERSE."
  (let ((away (if reverse "+" "-")))
    (lambda (pair)
      (mapcan (lambda (one)
                (let ((entry (car one)))
                  (cond ((or (equal (nth 0 entry) " ") (funcall wanted one)) (list entry))
                        ((equal (nth 0 entry) away) (list (cons " " (cdr entry)))))))
              (git-diff--placed pair (not reverse))))))

(defun git-diff--index-patch (diff choose reverse)
  "Return the patch that puts into the index what CHOOSE leaves of the lines of
each hunk of DIFF, what it has different from the file, or, with REVERSE, takes
them out, DIFF being what it has different from the last commit; nil when that
is nothing."
  (let ((name " *git-index*"))
    (unwind-protect
        (with-current-buffer (diff--fill name (plist-get diff :body))
          (lambda ()
            (git--patch
             diff
             (mapcar (lambda (pair) (cons (car pair) (funcall choose pair)))
                     (diff--entries (mapcar (lambda (hunk) (git--hunk-down hunk 1))
                                            (plist-get diff :hunks))))
             nil nil reverse)))
      (kill-buffer name))))

(defun git-diff--apply (root group from to reverse &optional quiet)
  "Stage the hunks of GROUP, as `git--parts' has them, which are different from
the last commit, only the lines FROM to TO when given; or unstage them with
REVERSE. Say so when there is nothing to do, but not when QUIET."
  (git-diff--put root (plist-get (car group) :file)
                 (git-diff--only (git-diff--wanted (cdr group) from to (not reverse)) reverse)
                 reverse
                 (lambda (done) (when (and (stringp done) (not quiet)) (message "%s" done)))))

(defconst git-diff--in-conflict "This file is in conflict: C-x v S stages it whole"
  "What is said of a file no change of which can be staged by itself.")

(defun git-diff--put (root file choose reverse then)
  "Stage what CHOOSE leaves of the hunks of FILE, one of a status, as
`git-diff--index-patch' has it, or unstage it with REVERSE. Then call THEN: with
t when it is done, with a sentence that says why there is nothing to do, or with
nil when git has failed, which has been said."
  (let ((read (car (git--diff-tasks root (list file) (if reverse 'staged 'unstaged) 3))))
    (git--queue
     root
     (lambda (done)
       (funcall
        read
        (lambda (diffs)
          ;; Of a link that is a file now git gives two: one gone, and one new.
          (let ((diff (cdr (car diffs))) (another (cdr diffs))
                (patch nil) (combined nil) (put nil))
            (unwind-protect
                (progn (setq combined (git--combined-p diff))
                       (when (and (plist-get diff :hunks) (not (or combined another)))
                         (setq patch (git-diff--index-patch diff choose reverse))))
              (if patch
                  (git--change root (git--apply-args reverse)
                               (lambda (output) (setq put t))
                               (lambda () (unwind-protect (funcall then put) (funcall done)))
                               :input patch :coding (plist-get diff :coding))
                (unwind-protect
                    (funcall then
                             (cond ((plist-get diff :long)
                                    "Too many changes in this file for that")
                                   (combined git-diff--in-conflict)
                                   (another
                                    "It was a link, or is one now: C-x v S stages it whole")
                                   (reverse "This is not staged")
                                   (t "This is staged already")))
                  (funcall done)))))))))))

;; ---------------------------------------------------------------------------
;; Asking for a commit
;; ---------------------------------------------------------------------------

(defun git--read-revision (root prompt then &optional default)
  "Ask for a commit of the repository at ROOT with PROMPT, completing the names
of its branches and tags, and call THEN with the answer: with that of the commit
on this line, or else with DEFAULT, when given, for an empty one. The names are
there as soon as git has said them, and the prompt at once, for what is typed
meanwhile to go in it."
  (let ((names '(("HEAD" . "the last commit")))
        (default (or (git--commit-here) default)))
    (git--start
     root '("for-each-ref" "--sort=-creatordate" "--count=2000"
            "--format=%(refname:short)%00%(contents:subject)"
            "refs/heads" "refs/tags" "refs/remotes")
     (lambda (code output errors)
       (when (git--said-p output)
         (setq names (append names
                             (mapcar (lambda (pair)
                                       (cons (nth 0 pair) (git--printable (or (nth 1 pair) ""))))
                                     (git--pairs output)))))))
    (minibuffer-read
     prompt
     (lambda (typed)
       (let ((name (string-trim typed)))
         (cond ((equal name ""))
               ((string-prefix-p "-" name) (message "%s names no commit" name))
               (t (funcall then name)))))
     (lambda (typed)
       ;; What is typed after the dots of A..B is B.
       (let* ((from (if (string-match "^.*\\.\\.\\.?" typed) (match-end 0) 0))
              (before (substring typed 0 from)))
         (mapcar (lambda (name) (cons (concat before (car name)) (cdr name)))
                 (fuzzy-filter (substring typed from) names))))
     :key 'git-revision :default default)))

;; ---------------------------------------------------------------------------
;; The commands
;; ---------------------------------------------------------------------------

(defun git-diff--here ()
  "Return (ROOT PATH), the repository of the file this buffer visits, or is a
version of, and its path from the top of it; or nil, saying why."
  (let* ((version (buffer-get 'git-version)) (file (buffer-file-name))
         (root (when file (git-root (file-name-directory file)))))
    (cond (version (list (nth 0 version) (nth 2 version)))
          ((null file) (message "This buffer visits no file") nil)
          ((null root) (message "%s is in no repository" (abbreviate-file-name file)) nil)
          (t (list root (file-relative-name file root))))))

(defun git-diff--saved (then)
  "Call THEN, after offering to save this buffer when it has changes that are
not: git reads the file."
  (git--saving (when (and (buffer-file-name) (buffer-modified-p)) (list (current-buffer))) then))

(defcommand git-diff-file (&optional ask) ("P")
  "Show what this file has different from the last commit in the window beside,
with point at the change nearest to where you are. With ASK, C-u, ask for the
commit, as `git-diff-revision' does. There s stages a change, u unstages it
and k throws it away."
  (let ((here (git-diff--here)) (line (line-number-at-pos (point) t)))
    (when here
      (let ((show (lambda (revision)
                    (git-diff--open (nth 0 here) "git-diff" (git-diff--since revision)
                                    (list (nth 1 here)) 'git-diff--beside
                                    (lambda () (git-diff--go-to-line line))))))
        (git-diff--saved
         (lambda ()
           (if ask
               (git--read-revision (nth 0 here) "Compare with:" show "HEAD")
             (funcall show "HEAD"))))))))

(defun git-diff--all (kind &optional paths)
  "Show the differences of KIND in the repository of this buffer, only in PATHS
when given, once what was asked of git before is done."
  (git--with-root
   (lambda (root)
     (git--when-ready (lambda () (git-diff--open root "git-diff" kind paths 'git--show))))))

(defcommand git-diff-head (&optional ask) ("P")
  "Show everything the files of the repository have different from the last
commit, staged or not. With ASK, C-u, ask for another commit, as
`git-diff-revision' does."
  (if ask (git-diff-revision) (git-diff--all (git-diff--since "HEAD"))))

(defcommand git-diff-unstaged () nil
  "Show everything that is not staged: what the files of the repository have
different from the index."
  (git-diff--all git-diff--unstaged))

(defcommand git-diff-staged () nil
  "Show everything that is staged: what the next commit is to change."
  (git-diff--all git-diff--staged))

(defcommand git-diff-revision (&optional revision) nil
  "Show what the files have different from REVISION, a commit, a branch or a
tag, asked for when it is not given. A..B shows what is different between two
of them, and A...B what B has changed since it left A.

Example:
  (git-diff-revision \"main...\")   ; the work of this branch"
  (git--with-root
   (lambda (root)
     (let ((show (lambda (revision)
                   (git-diff--open root "git-diff" (git-diff--since revision) nil 'git--show))))
       (if revision
           (funcall show revision)
         (git--read-revision root "Compare with:" show "HEAD"))))))

(defcommand git-diff-this () nil
  "Show the differences of what this line of the status is about in a buffer of
their own: a file, every file of a section on its title, or a commit or a
stash, as `git-show'. Anywhere else, everything that is not staged."
  (let* ((item (git--item)) (section (plist-get item :section)) (file (plist-get item :file)))
    (cond
     ((memq (plist-get item :kind) '(commit stash)) (git--visit nil))
     ((eq section 'untracked) (message "Not tracked: git has nothing to compare it with"))
     (t (git-diff--all (if (eq section 'staged) git-diff--staged git-diff--unstaged)
                       (when file (git--paths (list file) section)))))))

(defun git-diff--show-commit (root revision show &optional stash then)
  "Show the commit REVISION of the repository at ROOT, which is a stash when
STASH is non-nil, with SHOW and THEN as `git-diff--open' takes them."
  (git--start root (list "log" "-1" "--format=%H %h %P" revision "--")
              (lambda (code output errors)
                (let ((names (split-string (string-trim output) " ")))
                  (if (and (equal code 0) (cdr names))
                      (git-diff--open root "git-show"
                                      ;; The files a stash has that were not
                                      ;; tracked are its third parent.
                                      (git-diff--commit (nth 0 names) (nth 1 names)
                                                        (when stash (nth 4 names)))
                                      nil show then)
                    (when code (message "%s names no commit" revision)))))))

(defcommand git-show (&optional revision) nil
  "Show the commit REVISION, asked for when it is not given: who made it, why,
and what it changed, a merge from its first parent. There a puts a change into
the files as they are now, and v takes it out of them.

Example:
  (git-show \"v1.0\")"
  (git--with-root
   (lambda (root)
     (let ((show (lambda (revision)
                   (git-diff--show-commit root revision 'git--show
                                          (string-match-p "^stash(?:@|$)" revision)))))
       (if revision
           (funcall show revision)
         (git--read-revision root "Show the commit:" show "HEAD"))))))

(defcommand git-show-version () nil
  "Ask for a commit and show this file as it was there, in the window beside,
at the line that is where you are here; q closes it."
  (let ((here (git-diff--here)) (line (line-number-at-pos (point) t)) (from (current-buffer)))
    (when here
      (git--read-revision
       (nth 0 here) "Show this file as it was in:"
       (lambda (revision)
         (git-diff--find-version
          (nth 0 here) revision (nth 1 here) revision
          (lambda (target) (git-diff--show-target target from line))))
       "HEAD"))))

(defun git-diff--show-target (target from line)
  "Show the version of a file that TARGET is in the window beside, at the line
that is where LINE is in the buffer FROM, its first when FROM is nil."
  (diff--with-buffer
   target
   (lambda (buffer)
     (let ((line (if from (git-diff--line-in buffer from line) 1)))
       (display-buffer-beside buffer t)
       (goto-line line)
       (recenter 0.5)))))

(defun git-diff--line-in (old new line)
  "Return the line of the buffer OLD that is where LINE is in the buffer NEW."
  (max 1 (compare--line-across (apply 'vector (compare-texts (list old) (list new)))
                               :new line)))

(defcommand git-compare-file (&optional ask) ("P")
  "Show this file side by side with what it was in the last commit, as
`compare-buffers' does: what is on the right is the file itself, to go on
editing, and any part of what it was can be copied over. With ASK, C-u, ask
for the commit."
  (let ((here (git-diff--here)) (line (line-number-at-pos (point) t))
        (now (when (buffer-file-name) (cons 'buffer (current-buffer)))))
    (when here
      (let ((show (lambda (revision)
                    (git-diff--find-version
                     (nth 0 here) revision (nth 1 here) revision
                     (lambda (old)
                       (compare--targets
                        old
                        (or now (cons 'file (expand-file-name (nth 1 here) (nth 0 here))))
                        line))))))
        (if ask
            (git--read-revision (nth 0 here) "Compare with:" show "HEAD")
          (funcall show "HEAD"))))))

(defcommand git-compare-this () nil
  "Show side by side the two versions of the file this line of the status is
about: what is staged and the file, for what is not staged; the last commit and
what is staged, for what is; and your side and the file, for one in conflict."
  (let* ((item (git--item)) (file (plist-get item :file)) (section (plist-get item :section))
         (path (plist-get file :path)) (hunk (plist-get item :hunk))
         (was (plist-get file (if (eq section 'staged) :index :tree)))
         (from (or (when (member was '("R" "C")) (plist-get file :from)) path))
         (line (or (plist-get hunk :new-line) 1)) (root (buffer-get 'git-root))
         (now (when file (expand-file-name path root))))
    (cond
     ((null file) (message "No file here"))
     ((eq section 'untracked) (message "Not tracked: git has nothing to compare it with"))
     ((git--module-p file) (message "There is no text of %s to show" (git--printable path)))
     ((eq section 'staged)
      (git-diff--find-version
       root "HEAD" from "HEAD"
       (lambda (old)
         (git-diff--find-version
          root "" path "index" (lambda (new) (compare--targets old new line))))))
     ((or (not (file-exists-p now)) (file-directory-p now))
      (message "%s is not there any more" (git--printable path)))
     (t
      (git-diff--find-version
       root (if (eq section 'conflicts) ":2" "") from (if (eq section 'conflicts) "ours" "index")
       (lambda (old)
         (compare--targets old (cons 'file now) line)))))))

;; ---------------------------------------------------------------------------
;; Going to what a line is about
;; ---------------------------------------------------------------------------

(defun git-diff--hash-here ()
  "Return the name of the commit on point's line, the one point is on or the
first after it, or nil."
  (let ((line (buffer-substring (line-beginning-position) (line-end-position)))
        (column (- (point) (line-beginning-position))) (at 0) (found nil))
    (while (and (null found) (string-match "\\b[0-9a-f]{7,40}\\b" line at))
      (setq at (match-end 0))
      (when (>= at column) (setq found (match-string 0 line))))
    found))

(defcommand git-diff-visit (&optional other) ("P")
  "Go to what this line is about. On a line of a file, to its place in the
version it is of, which for a new line is the file itself unless a commit is
shown; with OTHER, C-u, in the version it is not of. On the list at the top, to
that file further down. On the name of a commit, to that commit."
  (let* ((item (git--item)) (hash (unless item (git-diff--hash-here))))
    (cond
     ((eq (plist-get item :kind) 'stat)
      (git-diff--go-to-file (plist-get item :name))
      (recenter 0))
     (item (diff-goto-source other))
     (hash (git-show hash))
     (t (message "Nothing to go to here")))))

(defun git-diff--visit-commit (item stay)
  "Show the commit or the stash ITEM is about, with point at the file it is
about when it says one; STAY is as `git--visit' has it."
  (let ((window (selected-window)) (path (plist-get item :path)))
    (git-diff--show-commit (buffer-get 'git-root)
                           (or (plist-get item :hash) (plist-get item :name))
                           (if stay 'git-diff--beside 'git--show)
                           (eq (plist-get item :kind) 'stash)
                           (lambda ()
                             (when path (git-diff--go-to-file path))
                             (when stay (select-window window))))))

(defconst git-diff--sides-left
  '(("DU" ":3" "theirs") ("UA" ":3" "theirs") ("UD" ":2" "ours") ("AU" ":2" "ours"))
  "The version there is of a file in conflict that one side has deleted, by
what git status says of it.")

(defun git-diff--visit-gone (item stay)
  "Show the last version of the file ITEM is about, which is not there any
more; STAY is as `git--visit' has it."
  (let* ((window (selected-window)) (file (plist-get item :file)))
    (if (gethash :kind (git--state))
        (diff--visit nil (not stay))
      (let ((version (cond ((eq (plist-get item :section) 'staged) '("HEAD" "HEAD"))
                           ((plist-get file :state)
                            (or (cdr (assoc (plist-get file :state) git-diff--sides-left))
                                '(":1" "before")))
                           (t '("" "index")))))
        (git-diff--find-version
         (buffer-get 'git-root) (nth 0 version) (plist-get file :path) (nth 1 version)
         (lambda (target)
           (diff--with-buffer
            target
            (lambda (buffer)
              (if stay (git-diff--beside buffer) (git--show buffer))
              (when stay (select-window window))))))))))

(git--on-visit 'commit 'git-diff--visit-commit)
(git--on-visit 'stash 'git-diff--visit-commit)
(git--on-visit 'gone 'git-diff--visit-gone)

;; ---------------------------------------------------------------------------
;; Keys, menus and colours
;; ---------------------------------------------------------------------------

;; Over those of the diff module, but for the ones that edit a diff: this one
;; is as git writes it.
(dolist (binding '(("<ret>" . git-diff-visit) ("f" . git-visit)
                   ("s" . git-stage) ("u" . git-unstage) ("k" . git-discard)
                   ("v" . diff-revert-hunk)
                   ("+" . git-more-context) ("-" . git-less-context)
                   ("!" . git-command) ("$" . git-show-output) ("g" . git-refresh)
                   ("?" . describe-mode)))
  (define-key 'git-diff-mode (car binding) (cdr binding)))

(defconst git-diff--keys
  '(("d u" . git-diff-unstaged) ("d s" . git-diff-staged)
    ("d h" . git-diff-head) ("d r" . git-diff-revision) ("d c" . git-show))
  "The keys that show differences in every view of a repository.")

(define-key 'git-status-mode "e" 'git-compare-this)
(define-key 'git-status-mode "d d" 'git-diff-this)
(dolist (mode '(git-status-mode git-diff-mode))
  (dolist (binding git-diff--keys)
    (define-key mode (car binding) (cdr binding))))

;; The `menus' page.
(dolist (entry '(("--differences" . nil) ("Differences of This" . git-diff-this)
                 ("Everything Not Staged" . git-diff-unstaged)
                 ("Everything Staged" . git-diff-staged)
                 ("Compare With..." . git-diff-revision) ("Side by Side" . git-compare-this)
                 ("Show a Commit..." . git-show)))
  (menu-bar-add (list "Git" (car entry)) (cdr entry) nil :mode 'git-status-mode))
(dolist (entry '(("Stage" . git-stage) ("Unstage" . git-unstage) ("Throw Away" . git-discard)
                 ("--go" . nil) ("Go to the File" . git-visit)
                 ("Compare With..." . git-diff-revision) ("Show a Commit..." . git-show)
                 ("--git" . nil) ("Run Git..." . git-command)
                 ("What Git Said" . git-show-output)))
  (menu-bar-add (list "Git" (car entry)) (cdr entry) nil :mode 'git-diff-mode))

(context-menu-add 'git-status-mode "Differences" 'git-diff-this '(plist-get (git--item) :kind))
(context-menu-add 'git-status-mode "Side by Side" 'git-compare-this
                  '(git--here-p 'unstaged 'staged 'conflicts))

(add-syntax-rule 'diff-view-mode "^commit ([0-9a-f]{7,40})" 'git-hash 1)
(add-syntax-rule 'diff-view-mode "^(?:Merge|Author|AuthorDate|Commit|CommitDate): .*"
                 'diff-header)
(add-syntax-rule 'diff-view-mode "^(?:Changes (?:not staged|staged|since|from)|Untracked files).*$"
                 'git-section)

(log "git-diff loaded")
(provide 'git-diff)
