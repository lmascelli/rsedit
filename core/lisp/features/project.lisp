;;; project --- the directory a file belongs to, and commands that work there.
;;;
;;; A project is a root directory, found above the current file by the names
;;; of `project-markers' or declared by hand; C-x p finds a file, a recent
;;; file, searches, lists the findings, builds and runs a command there, and
;;; C-x p p goes to a project known from an earlier run and runs one of them
;;; in it, chosen with a key. It knows its buffers -- its files, what was
;;; started in it, its shell, its build and its commands' output -- and
;;; C-x p b, e, k and d work on them; `project-claim-mode', off unless turned
;;; on, also gives a project the buffers `project-buffer-name-rules' names.
;;; With `project-tab-mode', off unless turned on, C-x p p opens each project
;;; in a tab of its own, where C-x b, M-x eshell, C-c c, M-! and M-g n stay in
;;; the project. The modules it drives are required here, so that C-x p works
;;; whichever of them init.lisp loads.
;;; User manual: the `project' page.
;;; Design: `doc/architettura-editor.typ, <mod-project>`.

(require 'commands)
(require 'debug)
(require 'dired)
(require 'occur)
(require 'shell)
(require 'compile)
(require 'eshell)
(require 'findings)

;; ---------------------------------------------------------------------------
;; Settings
;; ---------------------------------------------------------------------------

(defvar project-markers
  '(".git"
    (".hg" ".jj" ".svn")
    ("Cargo.toml" "package.json" "pyproject.toml" "go.mod"
     "CMakeLists.txt" "Makefile" ".project"))
  "The names that make the directory holding one a project root: a list of
entries, each a name or a list of names. The first entry found above a
directory decides, and within an entry the nearest directory wins, so a
repository's .git wins over a nearer Cargo.toml.")

(defvar project-root-strategy 'inherit
  "How to choose among nested projects. With inherit, a file opened by
C-x p f, C-x p r or in a project tab keeps the opening root within its tree,
up to a nested Git repository. Otherwise use the nearest marker in the first
matching group. With nearest always use that marker. With topmost use the
outermost match in the group. Declared roots take priority in all cases.")

(defvar project-roots nil
  "Directories that are project roots whatever they hold, as
`project-declare-root' declares them. The nearest above a directory wins over
every marker.")

(defvar project-buffer-name-rules '("^\\*%p-")
  "Regular expressions naming the buffers a project claims while
`project-claim-mode' is on, in which %p stands for the project's name, the
last directory of its root. A buffer with no file, made or renamed in a
buffer of a project, whose name one of them matches, belongs to that project
and has its root as directory, wherever it was made from: by default every
buffer whose name starts with *NAME-, as *NAME-notes*.")

(defvar project-switch-commands
  '(("f" project-find-file "find file")
    ("g" project-grep "grep")
    ("d" project-dired "dired")
    ("e" project-eshell "eshell")
    ("b" project-switch-to-buffer "buffer")
    ("r" project-find-recent-file "recent file")
    ("c" project-compile "compile")
    ("!" project-shell-command "shell command")
    ("l" project-findings "findings")
    ("k" project-kill-buffers "kill buffers"))
  "What C-x p p does in the project chosen: a list of (KEY COMMAND LABEL),
offered all together in the echo area, KEY running COMMAND as if the project
were the current one, or a command to run there without asking, as
'project-find-file. C-g and Escape do nothing.")

(defvar project-claim-mode nil
  "Whether the projects claim the buffers `project-buffer-name-rules' names,
as they are made or renamed. Off unless `project-claim-mode' turns it on.")

(defvar project-tab-mode nil
  "Whether C-x p p opens a project in a tab of its own, which belongs to the
project: there the other project-tab- settings hold, and `project-root' falls
back on the tab's project. Off unless `project-tab-mode' turns it on; off, the
tabs of the projects are tabs like the others, until it is on again.")

(defvar project-tab-buffers t
  "Whether, in a tab of a project, C-x b, C-x C-b, the Buffers menu and the
completion offer only the project's buffers, as `project-buffers' finds them,
and after them those the tab's windows show or have shown. C-u C-x b offers
every buffer all the same.")

(defvar project-tab-shells t
  "Whether, in a tab of a project, M-x eshell does what C-x p e does, C-c c
what C-x p c does and M-! what C-x p ! does, for the tab's project, whatever
the current buffer: its shell *NAME-eshell*, its build *NAME-compile*, its
commands' output *NAME-shell*.")

(defvar project-tab-results t
  "Whether each tab of a project has a list of its own for M-g n, kept when
another tab is selected and put back when it comes back; the other tabs share
one.")

(defvar project-tab-new-tab 'project
  "What a tab made from a tab of a project is, as C-x t 2 makes one: with
project, another tab of the same project, called after it with a number
unless it was made with a name; with nil, a tab of no project.")

(defvar project-tab-kill-buffers 'ask
  "What closing the last tab of a project does with its buffers: with ask, it
asks once whether to kill them too, as C-x p k does; with nil, it keeps them
without asking.")

(defvar project-buffer-ignore
  '("^ " "^\\*Minibuffer\\*$" "^\\*Completions\\*$" "^\\*scratch\\*$"
    "^\\*log\\*$" "^\\*Help\\*$" "^\\*Manual\\*$" "^\\*Buffer List\\*$"
    "^\\*Themes\\*$")
  "Regular expressions naming buffers that belong to no project, whatever
their directory: the editor's own, shared by every project.")

;; ---------------------------------------------------------------------------
;; Finding the root
;; ---------------------------------------------------------------------------

(defun project--directory (path)
  "PATH, absolute, ending in a separator."
  (file-name-as-directory (expand-file-name path)))

(defun project--start (directory)
  "Where the search for a root starts: DIRECTORY, the current buffer's file,
or the working directory."
  (cond (directory (expand-file-name directory))
        ((buffer-file-name) (buffer-file-name))
        (t (working-directory))))

(defun project--declared ()
  "Every root declared by hand: `project-roots', then those of the session."
  (append (mapcar 'project--directory project-roots)
          (session-value 'project-declared-roots)))

(defun project--declared-above (start)
  "The nearest declared root that START is in, or nil."
  (let ((inside (file-name-as-directory start))
        (best nil))
    (dolist (root (project--declared))
      (if (and (string-prefix-p root inside)
               (or (null best) (> (length root) (length best))))
          (setq best root)))
    best))

(defun project--marked-above (start)
  "The root the first entry of `project-markers' found above START gives, nil
when none is found, or timeout while the disk has not answered."
  (catch 'found
    (dolist (entry project-markers)
      (let ((root (locate-dominating-file start entry
                      (if (eq project-root-strategy 'topmost) 'topmost 'nearest))))
        (if root (throw 'found root))))
    nil))

(defun project--resolve (start origin)
  "Resolve START using a declared root, the opening project or the markers."
  (or (project--declared-above start)
      (and (eq project-root-strategy 'inherit)
           origin (string-prefix-p origin start)
           (let ((git (locate-dominating-file start ".git")))
             (cond ((eq git 'timeout) 'timeout)
                   ((and git (string-prefix-p origin git)) git)
                   (t origin))))
      (project--marked-above start)))

(defun project-root (&optional directory)
  "Return the root of the project DIRECTORY is in, ending in a separator: the
nearest root declared in `project-roots' or with `project-declare-root', or
else the root chosen by `project-root-strategy'. For an open file this
includes its opening project. nil when there is none, and the symbol
timeout when the disk has not answered yet. DIRECTORY is by default the
current buffer's: the project the buffer was claimed by, when it was, as the
project's shell is wherever it has gone; else its file, or its directory;
else, with `project-tab-mode', the project of the selected tab.

Example:
  (project-root \"~/src/app/src/main.rs\")"
  (let ((claimed (and (null directory)
                      (or project--forced-root (buffer-get 'project-root)))))
    (or claimed
        (let* ((start (project--start directory))
               (buffer (and (eq project-root-strategy 'inherit)
                            (if (or (null directory) (equal start (buffer-file-name)))
                                (current-buffer)
                                (get-file-buffer start)))))
          (project--resolve start (and buffer (buffer-get 'project--origin buffer))))
        (and (null directory) (project-tab-root)))))

;; The root `project-with-root' makes the current project's while it runs a
;; function, nil the rest of the time.
(setq project--forced-root nil)

(defun project-with-root (root function)
  "Call FUNCTION with no arguments as if the project at ROOT were the current
one, whatever the current buffer: `project-root' with no argument answers
ROOT, and ROOT is the directory, as `with-directory' makes it. Return what
FUNCTION returns. A prompt FUNCTION opens is answered after it has returned:
the C-x p commands keep ROOT for their answer, other commands do not.

Example:
  (project-with-root \"~/src/app/\" 'project-dired)"
  (let ((root (project--directory root))
        (previous project--forced-root))
    (setq project--forced-root root)
    (unwind-protect
        (with-directory root
                        (lambda ()
                          (if (and (symbolp function) (commandp function))
                              (call-interactively function)
                              (funcall function))))
      (setq project--forced-root previous))))

;; ---------------------------------------------------------------------------
;; The projects known
;; ---------------------------------------------------------------------------

(defun project--without (item list)
  "LIST without the elements equal to ITEM."
  (let ((kept nil))
    (dolist (element list)
      (unless (equal element item)
        (setq kept (cons element kept))))
    (reverse kept)))

(defun project--drop (root name)
  "Take ROOT out of the list the session keeps under NAME."
  (set-session-value name (project--without root (session-value name))))

(defun project--remember (root)
  "Put ROOT at the front of the projects known, and return it."
  (let ((known (session-value 'project-known)))
    (unless (equal root (car known))
      (set-session-value 'project-known
                         (cons root (project--without root known)))))
  root)

(defun project-known-projects ()
  "Return the roots of the projects known, newest first: those a project
command ran in, in this run or an earlier one, then those declared by hand."
  (let ((all (session-value 'project-known)))
    (dolist (root (project--declared))
      (unless (member root all)
        (setq all (append all (list root)))))
    all))

(defun project--current ()
  "The current project's root, remembered as known, or nil after saying why
there is none."
  (let ((root (project-root)))
    (cond ((stringp root) (project--remember root))
          ((eq root 'timeout)
           (message "The disk has not said yet where the project is: try again")
           nil)
          (t (message "Not in a project: M-x project-declare-root declares one")
             nil))))

(defun project--abbreviate (root)
  "ROOT as a prompt shows it: its last directory's name."
  (file-name-nondirectory (directory-file-name root)))

;; ---------------------------------------------------------------------------
;; The buffers of a project
;; ---------------------------------------------------------------------------
;;
;; A buffer belongs to the project its directory is in, as in Emacs: a file's
;; buffer to its file's, a listing or an output to the one it was made in. A
;; buffer claimed by a project -- its shell, one named by a rule -- keeps
;; `project-root' and belongs to it wherever its directory goes.

(defun project--quote (text)
  "TEXT with every character a regular expression gives a meaning to escaped."
  (let ((answer ""))
    (dotimes (i (length text))
      (let ((c (substring text i (+ i 1))))
        (setq answer (concat answer
                             (if (member c '("\\" "." "+" "*" "?" "(" ")" "["
                                             "]" "{" "}" "^" "$" "|"))
                                 "\\" "")
                             c))))
    answer))

(defun project-name (&optional root)
  "Return the name of the project at ROOT, the current one by default: the
last directory of its root. nil outside a project.

Example:
  (project-name \"~/src/rsedit/\")   ; => \"rsedit\""
  (let ((root (or root (project-root))))
    (if (stringp root) (project--abbreviate root) nil)))

(defun project--rule (rule name)
  "RULE, a pattern of `project-buffer-name-rules', with each %p made NAME."
  (let ((answer "")
        (at 0))
    (while (< at (length rule))
      (if (and (< (+ at 1) (length rule))
               (string= (substring rule at (+ at 2)) "%p"))
          (progn (setq answer (concat answer (project--quote name)))
                 (setq at (+ at 2)))
          (progn (setq answer (concat answer (substring rule at (+ at 1))))
                 (setq at (+ at 1)))))
    answer))

(defun project--rules-of (root)
  "The rules of `project-buffer-name-rules' made for the project at ROOT, each
%p its name."
  (let ((name (project--abbreviate root)))
    (mapcar (lambda (rule) (project--rule rule name)) project-buffer-name-rules)))

(defun project--named-by-rule-p (buffer root &optional rules)
  "Whether one of `project-buffer-name-rules' gives BUFFER to ROOT. RULES,
when given, are those rules made for ROOT already, as `project--rules-of'
makes them."
  (catch 'found
    (dolist (rule (or rules (project--rules-of root)))
      (if (string-match-p rule buffer)
          (throw 'found t)))
    nil))

(defun project--ignored-p (buffer)
  "Whether BUFFER belongs to no project: an editor's own, or a prompt's."
  (or (memq (buffer-role buffer) '(prompt completion))
      (catch 'found
        (dolist (pattern project-buffer-ignore)
          (if (string-match-p pattern buffer) (throw 'found t)))
        nil)))

;; What a buffer is to the projects is kept in its data, under project--found,
;; as ((GENERATION NAME PLACE) ANSWER), and asked again only when one of the
;; three has changed: a list of the buffers of a project reads one datum for
;; each buffer, rather than the climb and the rules each time. PLACE is the
;; root that claimed the buffer, or else its file or its directory; NAME is
;; what `project-buffer-ignore' reads; GENERATION moves with everything else
;; the answer depends on, the settings and what the disk said.

(defun project--place (buffer)
  "Where the root of BUFFER is looked for: its file, or else its directory."
  (or (buffer-file-name buffer)
      (file-name-as-directory (buffer-directory buffer))))

;; The settings and the disk's answers the kept answers were found with, and
;; the number that names them.
(setq project--found-with nil)
(setq project--generation 0)

(defun project--generation ()
  "The number the answers kept in the buffers' data are good for: it moves
when `project-root-strategy', `project-markers', `project-roots',
the roots declared in the session or
`project-buffer-ignore' change, and when `locate-dominating-file-forget'
forgets what the disk said."
  (let ((now (list project-root-strategy project-markers project-roots
                   (session-value 'project-declared-roots)
                   project-buffer-ignore
                   (locate-dominating-file-generation))))
    (unless (equal now project--found-with)
      (setq project--found-with now)
      (setq project--generation (+ project--generation 1)))
    project--generation))

(defun project--label (root buffer)
  "Short project label for BUFFER, marking a retained opening root."
  (when (stringp root)
    (let ((inherited (and (eq project-root-strategy 'inherit)
                          (not (buffer-get 'project-root buffer))
                          (equal root (buffer-get 'project--origin buffer)))))
      (concat "[" (project--abbreviate root) (if inherited " ↑]" "]")))))

(defun project--found (buffer &optional generation)
  "What BUFFER is to the projects: ignored when it belongs to none, as
`project-buffer-ignore' or its role say; else the root that claimed it, or
else the root its file or its directory is in, or nil. Kept in its data while
GENERATION, by default `project--generation', its name and its place stay the
same; timeout, and not kept, while the disk has not answered."
  (let* ((claimed (buffer-get 'project-root buffer))
         (origin (buffer-get 'project--origin buffer))
         (key (list (or generation (project--generation))
                    buffer (or claimed (project--place buffer)) origin))
         (kept (buffer-get 'project--found buffer)))
    (if (equal (car kept) key)
        (nth 1 kept)
        (let ((answer (cond ((project--ignored-p buffer) 'ignored)
                            (claimed claimed)
                            (t (project--resolve (nth 2 key) origin)))))
          ;; Publish when resolving, not on cache hits or on each redisplay.
          (buffer-put 'mode-line-project (project--label answer buffer) buffer)
          (if (eq answer 'timeout)
              'timeout
              (progn (buffer-put 'project--found (list key answer) buffer)
                     answer))))))

(defun project--belongs-p (buffer root &optional generation rules)
  "Whether BUFFER, the name of a buffer there is, belongs to the project at
ROOT, as `project-buffer-p' decides: for whoever has the names already.
GENERATION and RULES, when given, are `project--generation' and
`project--rules-of' ROOT, found once for a whole list."
  (let ((found (project--found buffer generation)))
    (cond ((eq found 'ignored) nil)
          ((equal found root) t)
          ((and project-claim-mode
                (null (buffer-get 'project-root buffer))
                (project--named-by-rule-p buffer root rules))
           t)
          (t nil))))

(defun project-buffer-p (buffer &optional root)
  "Return t when the buffer BUFFER belongs to the project at ROOT, the
current one by default: claimed by it, named by one of
`project-buffer-name-rules', or with its file or its directory in it, and not
named by `project-buffer-ignore'.

Example:
  (project-buffer-p \"*rsedit-eshell*\")"
  (let ((root (or root (project-root))))
    (and (stringp root)
         (member buffer (all-buffer-names))
         (project--belongs-p buffer root))))

;; Each name is asked about once, with no look at whether it is there: asking
;; `project-buffer-p', which looks, would make the list cost the square of the
;; number of buffers. What the list depends on but the buffer -- the
;; generation, the rules made for the root -- is found once for all of them.
(defun project--collect (root &optional shown)
  "The names of the buffers of the project at ROOT, as `project-buffer-p'
decides; then, when SHOWN is a map, the other buffers it holds, but a
prompt's."
  (let ((generation (project--generation))
        (rules (and project-claim-mode (project--rules-of root)))
        (mine nil)
        (others nil))
    (dolist (buffer (all-buffer-names))
      (cond ((project--belongs-p buffer root generation rules)
             (setq mine (cons buffer mine)))
            ((and shown
                  (map-elt shown buffer)
                  (not (memq (buffer-role buffer) '(prompt completion))))
             (setq others (cons buffer others)))))
    (append (reverse mine) (reverse others))))

(defun project-buffers (&optional root)
  "Return the names of the buffers of the project at ROOT, the current one by
default, as `project-buffer-p' decides; nil outside a project.

Example:
  (length (project-buffers))"
  (let ((root (or root (project-root))))
    (if (stringp root) (project--collect root) nil)))

(defun project-claim-buffer (root &optional buffer)
  "Make BUFFER, the current one by default, a buffer of the project at ROOT
wherever its directory goes, and give it ROOT as directory when it has no
file. Return ROOT.

Example:
  (project-claim-buffer (project-root) \"*notes*\")"
  (let ((root (project--directory root))
        (buffer (or buffer (current-buffer))))
    (buffer-put 'project-root root buffer)
    (buffer-put 'mode-line-project (project--label root buffer) buffer)
    (unless (buffer-file-name buffer)
      (with-current-buffer buffer
                           (lambda () (set-buffer-directory root))))
    root))

;; ---------------------------------------------------------------------------
;; Which project a file is in, and when that is known
;; ---------------------------------------------------------------------------
;;
;; Asked of the answers kept in the buffers' data, so asking costs a datum.
;; Told through two hooks, so that a module that cares -- a language server,
;; settings of a project's own -- does not have to know when to ask, nor wait
;; for a slow disk itself: the files whose answer has not come are kept here
;; and asked again after each command.

(define-hook "project-file-functions"
  "Called in a buffer visiting a file with the root of the project the file is
in, or nil when it is in none, once that is known: when the file is opened,
when the buffer comes to visit another file, and, when the disk was slow to
answer, after a command that follows. See the `project' page."
  :arguments '(root))

(define-hook "project-change-functions"
  "Called with ROOT and PREVIOUS, each the root of a project or nil, when the
selected window comes to show a buffer of another project than the one it
showed at the last look: after a command that switched buffer or window.
Buffers of no project, as `project-buffer-ignore' names them, leave the
project where it was. See the `project' page."
  :arguments '(root previous)
  :scope 'global)

(defun project-of-buffer (&optional buffer)
  "Return the root of the project the buffer BUFFER belongs to, the current one
by default: the project that claimed it, or else the one its file or its
directory is in. nil when it belongs to none, `project-buffer-ignore' naming
it or no root being found; timeout while the disk has not answered. The
answer is kept with the buffer until its file, its name or the settings
change.

Example:
  (project-of-buffer \"main.rs\")"
  (let ((buffer (or buffer (current-buffer))))
    (if (member buffer (all-buffer-names))
        (let ((found (project--found buffer)))
          (if (eq found 'ignored) nil found))
        nil)))

(defun project-file-p (file &optional root)
  "Return t when the file FILE is in the project at ROOT, the current one by
default, as `project-root' decides for FILE, including the opening project
of a visited file. nil outside it, and while
the disk has not answered.

Example:
  (project-file-p \"~/src/app/src/main.rs\" \"~/src/app/\")"
  (let ((root (or root (project-root))))
    (and (stringp root)
         (equal (project-root file) (project--directory root)))))

(defvar project--waiting nil
  "The buffers visiting a file whose project the disk has not said yet.")

(defvar project--shown nil
  "The root of the project of the buffer the selected window showed at the
last look, or nil.")

(defvar project--shown-waiting nil
  "t while the project of the buffer the selected window shows waits for the
disk.")

(defun project--announce (&optional buffer)
  "nil, after running `project-file-functions' in BUFFER, the current one by
default, when it visits a file, with its project; or after leaving it to wait
when the disk has not answered."
  (let ((buffer (or buffer (current-buffer))))
    (when (buffer-file-name buffer)
      (let ((root (project-of-buffer buffer)))
        (if (eq root 'timeout)
            (unless (member buffer project--waiting)
              (setq project--waiting (cons buffer project--waiting)))
            (progn
              (setq project--waiting (project--without buffer project--waiting))
              (with-current-buffer buffer
                                   (lambda ()
                                     (run-hook-with-args "project-file-functions" root))))))))
  nil)

(defun project--follow ()
  "nil, after running `project-change-functions' when the selected window
shows a buffer of another project than at the last look."
  (let* ((buffer (window-buffer))
         (found (if buffer (project--found buffer) 'ignored)))
    (setq project--shown-waiting (eq found 'timeout))
    (unless (or (memq found '(ignored timeout)) (equal found project--shown))
      (let ((previous project--shown))
        (setq project--shown found)
        (run-hook-with-args "project-change-functions" found previous))))
  nil)

(defun project--window-shown (window)
  "nil, after following the project shown, WINDOW showing another buffer. On
`window-buffer-change-functions'."
  (project--follow))

(defun project--window-selected (window previous)
  "nil, after following the project shown, WINDOW being selected after
PREVIOUS. On `window-selection-change-functions'."
  (project--follow))

(defun project--after-command ()
  "nil, after asking again about the files and the window whose project the
disk had not said. On `post-command-hook'."
  (dolist (buffer project--waiting)
    (if (member buffer (all-buffer-names))
        (project--announce buffer)
        (setq project--waiting (project--without buffer project--waiting))))
  (if project--shown-waiting (project--follow))
  nil)

(defun project--closed ()
  "nil, after forgetting the buffer `closed-buffer-name' if it was waiting. On
`after-close-hook'."
  (setq project--waiting (project--without closed-buffer-name project--waiting))
  nil)

(defun project--tab-origin ()
  "Remember a new file's project tab before the mode and file hooks run."
  (when (and project-tab-mode (eq project-root-strategy 'inherit)
             (buffer-file-name) (null (buffer-get 'project--origin)))
    (let ((root (project-tab-root (buffer-get 'find-file-tab))))
      (when (and root (string-prefix-p root (buffer-file-name)))
        (buffer-put 'project--origin root)))))

(defun project--set-origin (root)
  "Change the current file's opening root and notify users of its project."
  (let ((previous (project-of-buffer)))
    (buffer-put 'project--origin root)
    (unless (equal previous (project-of-buffer))
      (project--announce)
      (project--follow))))

(defcommand project-show-root () nil
  "Show the effective project directory without changing the opening root."
  (let ((root (project--current)))
    (when root
      (message "Project root: %s" root))))

(defcommand project-recompute-root () nil
  "Forget the current file's inherited root and check the disk again.
Keep explicit claims and declared roots."
  (if (buffer-file-name)
      (progn
        (locate-dominating-file-forget)
        (buffer-put 'project--origin nil)
        (project--announce)
        (project--follow)
        (message "Project root: %s" (project-root)))
      (message "This buffer visits no file")))

(defun project--open (path root)
  "Visit PATH relative to ROOT, passing the origin to the new buffer before
its hooks. An existing buffer has already run those hooks."
  (let ((file (expand-file-name path root)))
    (if (and (eq project-root-strategy 'inherit) (string-prefix-p root file))
        (find-file-async file
          (lambda (buffer)
            (when (and buffer (not (equal root (buffer-get 'project--origin buffer))))
              (with-current-buffer buffer (lambda () (project--set-origin root)))))
          (cons 'project--origin root))
        (find-file-async file))))

(add-hook nil "buffer-created-hook" 'project--tab-origin)
(add-hook nil "find-file-hook" 'project--announce)
(add-hook nil "after-set-visited-file-name-hook" 'project--announce)
(add-hook nil "window-buffer-change-functions" 'project--window-shown)
(add-hook nil "window-selection-change-functions" 'project--window-selected)
(add-hook nil "post-command-hook" 'project--after-command)
(add-hook nil "after-close-hook" 'project--closed)

;; Claiming by name. The question is first asked of the name alone, each %p
;; standing for any name: only a buffer whose name could be a project's makes
;; the disk be asked where it is, so the prompts, the lists and the help
;; buffers, made at every turn, cost a few regular expressions and nothing
;; else.

(defun project--could-be-named-p (buffer)
  "Whether a rule of `project-buffer-name-rules' could give BUFFER to some
project, whatever its name."
  (catch 'found
    (dolist (rule project-buffer-name-rules)
      (if (string-match-p (project--rule-any rule) buffer)
          (throw 'found t)))
    nil))

(defun project--rule-any (rule)
  "RULE with each %p made a pattern any project's name matches."
  (let ((answer "")
        (at 0))
    (while (< at (length rule))
      (if (and (< (+ at 1) (length rule))
               (string= (substring rule at (+ at 2)) "%p"))
          (progn (setq answer (concat answer ".+"))
                 (setq at (+ at 2)))
          (progn (setq answer (concat answer (substring rule at (+ at 1))))
                 (setq at (+ at 1)))))
    answer))

(defun project--claim-by-name ()
  "Claim the current buffer, which has no file, for the project it is in,
when one of `project-buffer-name-rules' names it. Run when a buffer is made
or renamed, while `project-claim-mode' is on."
  (let ((buffer (current-buffer)))
    (when (and project-buffer-name-rules
               (null (buffer-file-name))
               (null (buffer-get 'project-root))
               (not (project--ignored-p buffer))
               (project--could-be-named-p buffer))
      (let ((root (project-root)))
        (when (and (stringp root) (project--named-by-rule-p buffer root))
          (project-claim-buffer root buffer))))))

(defcommand project-claim-mode (&optional arg) ("P")
  "Turn on, or off, the claiming of buffers by name: while it is on, a buffer
with no file made or renamed in a project, whose name one of
`project-buffer-name-rules' matches, belongs to that project and starts at
its root. With no argument the other way from how it is, with a positive one
on, with zero or a negative one off. Off when the editor starts.

Example:
  (project-claim-mode 1)"
  (let ((on (cond ((null arg) (not project-claim-mode))
                  ((and (numberp arg) (<= arg 0)) nil)
                  (t t))))
    (setq project-claim-mode on)
    (if on
        (progn (add-hook nil "buffer-created-hook" 'project--claim-by-name)
               (add-hook nil "after-rename-buffer-hook" 'project--claim-by-name))
        (progn (remove-hook nil "buffer-created-hook" 'project--claim-by-name)
               (remove-hook nil "after-rename-buffer-hook" 'project--claim-by-name)))
    (message "project-claim-mode %s" (if on "on" "off"))
    on))

(defun project--other-buffers (root)
  "The buffers of ROOT but the current one, best first."
  (let ((here (current-buffer))
        (found nil))
    (dolist (buffer (project-buffers root))
      (unless (equal buffer here)
        (setq found (cons buffer found))))
    (reverse found)))

;; The buffers the open buffer prompt offers, found when it opened: while it
;; is open the prompt is the current buffer.
(setq project--offered-buffers nil)

(defun project-switch-to-buffer--candidates (input)
  "The buffers of the prompt's project that match INPUT, best first."
  (fuzzy-filter input project--offered-buffers))

(defcommand project-switch-to-buffer () nil
  "Ask for one of the buffers of the current project, by any part of its name,
and switch to it."
  (let ((root (project--current)))
    (when root
      (setq project--offered-buffers (project--other-buffers root))
      (if (null project--offered-buffers)
          (message "No other buffer in %s" (project--abbreviate root))
          (progn
            (minibuffer-read (format "Switch to buffer in %s:"
                                     (project--abbreviate root))
                             (lambda (buffer)
                               (cond ((string= buffer "") nil)
                                     ((member buffer (all-buffer-names))
                                      (switch-to-buffer buffer))
                                     (t (message "No buffer %s" buffer))))
                             'project-switch-to-buffer--candidates
                             nil nil "project-switch-to-buffer"))))))

(defun project-eshell-buffer-name (&optional root)
  "Return the name of the shell buffer of the project at ROOT, the current one
by default: *NAME-eshell*."
  (format "*%s-eshell*" (project-name root)))

(defun project-compile-buffer-name (&optional root)
  "Return the name of the build output of the project at ROOT, the current one
by default: *NAME-compile*."
  (format "*%s-compile*" (project-name root)))

(defun project-shell-buffer-name (&optional root)
  "Return the name of the output of the shell commands of the project at
ROOT, the current one by default: *NAME-shell*."
  (format "*%s-shell*" (project-name root)))

(defun project--shell-at (root command)
  "Run COMMAND at ROOT, as `shell-command' does, into ROOT's own output,
which the project claims."
  (with-directory root
                  (lambda ()
                    (let ((output (shell-command command
                                                 (project-shell-buffer-name root))))
                      (if (stringp output)
                          (project-claim-buffer root output))
                      output))))

(defun project--compile-at (root command)
  "Run COMMAND at ROOT, as `compile' does, into ROOT's own output, which the
project claims."
  (with-directory root
                  (lambda ()
                    (let ((output (compile command
                                           (project-compile-buffer-name root))))
                      (if (stringp output)
                          (project-claim-buffer root output))
                      output))))

(defcommand project-eshell () nil
  "Switch to the shell of the current project, *NAME-eshell*, starting one at
the root when none is running. The shell stays a buffer of the project after a
cd in it elsewhere."
  (let ((root (project--current)))
    (when root
      (let ((buffer (project-eshell-buffer-name root)))
        (if (eshell-process buffer)
            (switch-to-buffer buffer)
            (with-directory root
                            (lambda ()
                              (unless (member buffer (all-buffer-names))
                                (buffer-create buffer :mode 'eshell-mode
                                               :role 'editing))
                              (project-claim-buffer root buffer)
                              (eshell--open nil buffer))))))))

(defcommand project-dired () nil
  "List the root of the current project, as `dired' does."
  (let ((root (project--current)))
    (if root (dired root))))

(defun project--kill (buffers)
  "Kill BUFFERS, asked about already, saying how many."
  (let ((count 0))
    (dolist (buffer buffers)
      (when (member buffer (all-buffer-names))
        (kill-buffer-without-saving buffer)
        (setq count (+ count 1))))
    (message "Killed %s buffers" count)))

(defun project--ask-kill (root)
  "Ask whether to kill the buffers of the project at ROOT, and kill them; the
buffers with unsaved changes are asked about once more, all together."
  (let ((buffers (project-buffers root)))
    (if (null buffers)
        (message "No buffers in %s" (project--abbreviate root))
        (y-or-n
         (format "Kill %s buffers of %s?" (length buffers)
                 (project--abbreviate root))
         (lambda ()
           (let ((modified nil))
             (dolist (buffer buffers)
               (if (and (buffer-file-name buffer) (buffer-modified-p buffer))
                   (setq modified (cons buffer modified))))
             (if (null modified)
                 (project--kill buffers)
                 (yes-or-no
                  (format "%s of them have unsaved changes. Kill those too?"
                          (length modified))
                  (lambda () (project--kill buffers))
                  (lambda ()
                    (project--kill
                     (project--without-all modified buffers)))))))))))

(defcommand project-kill-buffers () nil
  "Kill every buffer of the current project, after asking; the buffers with
unsaved changes are asked about once more, all together."
  (let ((root (project--current)))
    (if root (project--ask-kill root))))

(defun project--without-all (items list)
  "LIST without the elements in ITEMS."
  (let ((kept nil))
    (dolist (element list)
      (unless (member element items)
        (setq kept (cons element kept))))
    (reverse kept)))

;; ---------------------------------------------------------------------------
;; Finding a file
;; ---------------------------------------------------------------------------
;;
;; The index is asked again at each Tab, as `dired-find-recursive' asks it,
;; and leaves out what that one leaves out.

;; The root the open prompt finds files under.
(setq project--find-root nil)

(defun project--index (root)
  "The index of the files under ROOT worth offering, as (STATE PATHS)."
  (file-index root
              (mapcar (lambda (name) (concat name "/"))
                      find-file-recursive-ignore)
              find-file-recursive-ignore-files
              find-file-recursive-limit))

(defun project-find-file--candidates (input)
  "The files of the prompt's project that match INPUT, best first."
  (fuzzy-filter input (nth 1 (project--index project--find-root))))

(defun project--find-file-in (root)
  "Ask for a file under ROOT, by any part of its path, and open it."
  (let* ((index (project--index root))
         (state (car index))
         (found (length (nth 1 index))))
    (if (and (eq state 'complete) (= found 0))
        (message "No files in %s" root)
        (progn
          (setq project--find-root root)
          (cond ((eq state 'truncated)
                 (message (concat "%s files (truncated at %s -- raise "
                                  "find-file-recursive-limit)")
                          found find-file-recursive-limit))
                ((eq state 'walking)
                 (message "Still listing the files of %s: %s so far" root found)))
          (minibuffer-read (format "Find file in %s:" (project--abbreviate root))
                           (lambda (path)
                             (unless (string= path "")
                               (project--open path root)))
                           'project-find-file--candidates
                           nil nil "project-find-file")))))

(defcommand project-find-file () nil
  "Open a file of the current project, choosing it by any part of its path
relative to the root."
  (let ((root (project--current)))
    (if root (project--find-file-in root))))

;; ---------------------------------------------------------------------------
;; Searching, building and running a command at the root
;; ---------------------------------------------------------------------------
;;
;; The question is asked first, and the answer handed to the command inside
;; `with-directory': a prompt answered after the call has returned would run
;; in the working directory.

(defun project--ask-and-run (root prompt key command)
  "Ask PROMPT about ROOT, and call COMMAND with the answer, at ROOT."
  (minibuffer-read (format "%s (%s):" prompt (project--abbreviate root))
                   (lambda (answer)
                     (unless (string= answer "")
                       (with-directory root
                                       (lambda () (funcall command answer)))))
                   nil nil nil key))

(defcommand project-grep () nil
  "Ask for a text and list every line containing it in the files under the
current project's root, as `grep' does."
  (let ((root (project--current)))
    (if root
        (project--ask-and-run root "Search project for" "project-grep" 'grep))))

(defcommand project-compile () nil
  "Ask for a command and run it at the current project's root, as `compile'
does, into the project's own output, *NAME-compile*: it keeps the root, so g
runs it there again, and the build of another project goes elsewhere."
  (let ((root (project--current)))
    (if root
        (project--ask-and-run root "Compile project" "project-compile"
                              (lambda (command) (project--compile-at root command))))))

(defcommand project-shell-command () nil
  "Ask for a shell command and run it at the current project's root, as
`shell-command' does, into the project's own output, *NAME-shell*: the
command of another project goes elsewhere."
  (let ((root (project--current)))
    (if root
        (project--ask-and-run root "Shell command in project"
                              "project-shell-command"
                              (lambda (command) (project--shell-at root command))))))

(defun project-compile-command (command)
  "Run COMMAND, a string, at the current project's root, as `project-compile'
runs what it asks for, and return t; nil, after saying why, outside a
project. What the menus of the languages run to build and test.

Example:
  (project-compile-command \"cargo test\")"
  (let ((root (project--current)))
    (if root
        (progn (project--compile-at root command)
               t)
        nil)))

(defcommand project-grep-regexp () nil
  "Ask for a regular expression and list every line matching it in the files
under the current project's root, as `grep-regexp' does."
  (let ((root (project--current)))
    (if root
        (project--ask-and-run root "Search project for regexp"
                              "project-grep-regexp" 'grep-regexp))))

(defcommand project-findings () nil
  "List the findings about the files under the current project's root, as
`findings-list-under' does, named from the root, for M-g n to walk."
  (let ((root (project--current)))
    (if root
        (with-directory root (lambda () (findings-list-under root))))))

;; ---------------------------------------------------------------------------
;; A recent file of the project
;; ---------------------------------------------------------------------------

;; The recent files the open prompt offers, relative to its root, found when
;; it opened.
(setq project--offered-recent nil)

(defun project-find-recent-file--candidates (input)
  "The recent files of the prompt's project that match INPUT, best first."
  (fuzzy-filter input project--offered-recent))

(defun project--recent-files (root)
  "The files of `recent-files' under ROOT, newest first, relative to it."
  (let ((found nil))
    (dolist (path (recent-files))
      (if (string-prefix-p root path)
          (setq found (cons (substring path (length root)) found))))
    (reverse found)))

(defcommand project-find-recent-file () nil
  "Ask for one of the recent files under the current project's root, by any
part of its path relative to the root, and open it."
  (let ((root (project--current)))
    (when root
      (setq project--offered-recent (project--recent-files root))
      (if (null project--offered-recent)
          (message "No recent files in %s" (project--abbreviate root))
          (minibuffer-read (format "Recent file in %s:"
                                   (project--abbreviate root))
                           (lambda (path)
                             (unless (string= path "")
                               (project--open path root)))
                           'project-find-recent-file--candidates
                           nil nil "project-find-recent-file")))))

;; ---------------------------------------------------------------------------
;; Going to another project, declaring one, forgetting one
;; ---------------------------------------------------------------------------

(defun project--known-candidates (input)
  "The projects known that match INPUT, best first."
  (fuzzy-filter input (project-known-projects)))

;; The project C-x p p asks a key about, while it asks.
(setq project--switch-root nil)

(defun project--switch-offer (root)
  "The echo area's line while C-x p p asks what to do in ROOT."
  (let ((line (format "%s:" (project--abbreviate root))))
    (dolist (entry project-switch-commands)
      (setq line (concat line " " (car entry) " " (nth 2 entry))))
    (concat line "  (C-g to cancel)")))

(defun project--switch-answer (key)
  "Run, in the project C-x p p asks about, the command of
`project-switch-commands' KEY names; nothing for nil."
  (clear-transient-keymap)
  (let ((root project--switch-root)
        (entry (assoc key project-switch-commands)))
    (setq project--switch-root nil)
    (if (and root entry)
        (project-with-root root (nth 1 entry))
        (message "Quit"))))

(defun project--switch-to (root)
  "Go to ROOT: with `project-tab-mode', to its tab when it has one; else do
there what `project-switch-commands' says."
  (project--remember root)
  (if project-tab-mode
      (let ((tab (project--tab-of root)))
        (cond (tab (tab-select tab))
              ((project--make-tab root) (project--switch-run root))))
      (project--switch-run root)))

(defun project--switch-run (root)
  "Do in ROOT what `project-switch-commands' says: run its command, or ask
for a key."
  (if (and project-switch-commands (symbolp project-switch-commands))
      (project-with-root root project-switch-commands)
      (progn
        (setq project--switch-root root)
        (set-transient-keymap
         (append (mapcar (lambda (entry)
                           (cons (car entry)
                                 (list 'project--switch-answer (car entry))))
                         project-switch-commands)
                 (list (cons "C-g" '(project--switch-answer nil))
                       (cons "<esc>" '(project--switch-answer nil))))
         (project--switch-offer root)))))

(defcommand project-switch () nil
  "Ask for one of the projects known, or any directory, then for a key of
`project-switch-commands', and run its command there, as if the project were
the current one: f finds a file, g searches, e goes to its shell. With
`project-tab-mode', select the project's tab when it has one, and ask nothing
more; else make it one, named after it, and ask the key there."
  (if (null (project-known-projects))
      (message "No projects known yet: a C-x p command in one makes it known")
      (minibuffer-read "Switch to project:"
                       (lambda (answer)
                         (unless (string= answer "")
                           (let ((root (project--directory answer)))
                             (if (file-directory-p root)
                                 (project--switch-to root)
                                 (message "%s is not a directory" root)))))
                       'project--known-candidates
                       nil nil "project-switch")))

(defcommand project-declare-root (directory) ("fDeclare project root: ")
  "Make DIRECTORY a project root whatever it holds, from now on and in the
next runs, and make it known."
  (let ((root (project--directory directory)))
    (if (not (file-directory-p root))
        (message "%s is not a directory" root)
        (let ((declared (session-value 'project-declared-roots)))
          (unless (member root declared)
            (set-session-value 'project-declared-roots (cons root declared)))
          (project--remember root)
          (project--follow)
          (message "Project root: %s" root)))))

(defcommand project-forget () nil
  "Ask for one of the projects known and forget it: it is no longer offered,
and no longer a root if it was declared with `project-declare-root'."
  (if (null (project-known-projects))
      (message "No projects known")
      (minibuffer-read "Forget project:"
                       (lambda (answer)
                         (unless (string= answer "")
                           (let ((root (project--directory answer)))
                             (project--drop root 'project-known)
                             (project--drop root 'project-declared-roots)
                             (project--follow)
                             (message "Forgot %s" root))))
                       'project--known-candidates
                       nil nil "project-forget")))

;; ---------------------------------------------------------------------------
;; The tabs of the projects
;; ---------------------------------------------------------------------------
;;
;; A tab belongs to a project when its data hold the root under
;; project-root. What follows is installed when the module loads and reads
;; the settings at every use: with `project-tab-mode' off it does nothing, and
;; the tabs of the projects are tabs like the others.

(defun project-tab-root (&optional tab)
  "Return the root of the project TAB, the selected tab by default, belongs
to, or nil: always nil while `project-tab-mode' is off.

Example:
  (project-tab-root)"
  (and project-tab-mode (tab-get 'project-root tab)))

(defun project--tab-of (root)
  "The most recently selected tab of the project at ROOT, or nil."
  (let ((found nil))
    (dolist (tab (tab-list t))
      (if (and (null found) (equal (tab-get 'project-root tab) root))
          (setq found tab)))
    found))

(defun project--tab-name (root)
  "A name no tab has for a tab of the project at ROOT: its name, or that with
<2>, <3> and on."
  (let* ((name (project--abbreviate root))
         (names (mapcar 'tab-name (tab-list)))
         (answer name)
         (count 1))
    (while (member answer names)
      (setq count (+ count 1))
      (setq answer (format "%s<%s>" name count)))
    answer))

;; The root C-x p p is making a tab for, while it makes it: the tab is its
;; project's, not that of the tab it is made from.
(setq project--tab-for nil)

(defun project--make-tab (root)
  "Make a tab of the project at ROOT, named after it, and select it, with no
list for M-g n; return its number, or nil when none could be made."
  (let ((tab nil))
    (setq project--tab-for root)
    (unwind-protect
        (setq tab (tab-new (project--tab-name root)))
      (setq project--tab-for nil))
    (when tab
      (tab-put 'project-root root tab)
      (tab-put 'project-tab-start (window-buffer) tab)
      (if project-tab-results (set-results-buffer nil)))
    tab))

;; The buffers offered, the shell and the build: what the hooks of the other
;; modules ask. In a tab of no project these answer nil, and the next
;; function on the hook, or the module's own way, answers.
(add-hook nil "listed-buffers-functions" 'project--listed-buffers)
(add-hook nil "eshell-open-functions" 'project--tab-eshell)
(add-hook nil "compile-run-functions" 'project--tab-compile)
(add-hook nil "shell-command-run-functions" 'project--tab-shell)

(defun project--tab-shown ()
  "A map with t for each buffer the windows of the selected tab show, or
have shown, as `window-history' remembers them: but the buffer the tab was
made showing, at the end of a history, which the tab took from the one it
was made from, until it is shown there again."
  (let ((pairs nil)
        (start (tab-get 'project-tab-start)))
    (dolist (window (window-list))
      (let* ((history (window-history window))
             (oldest (car (last history))))
        (if (and start (equal oldest start))
            (setq history (reverse (cdr (reverse history)))))
        (dolist (buffer (cons (window-buffer window) history))
          (setq pairs (cons buffer (cons t pairs))))))
    (apply 'make-map pairs)))

(defun project--listed-buffers ()
  "The buffers to offer: in a tab of a project, the project's, then the
others the tab's windows show or have shown -- *Help*, a file of another
project -- so that what was seen there can be gone back to; nil in a tab of
no project. On listed-buffers-functions."
  (let ((root (and project-tab-buffers (project-tab-root))))
    (if root (project--collect root (project--tab-shown)))))

(defun project--tab-eshell ()
  "In a tab of a project, its shell, as C-x p e opens it; else nil. On
eshell-open-functions."
  (let ((root (and project-tab-shells (project-tab-root))))
    (when root
      (project-with-root root 'project-eshell)
      (or (eshell-process (project-eshell-buffer-name root)) t))))

(defun project--tab-compile (command)
  "In a tab of a project, run COMMAND as C-x p c runs it, and return the
output's name; else nil. On compile-run-functions."
  (let ((root (and project-tab-shells (project-tab-root))))
    (if root
        (project-with-root root
                           (lambda () (project--compile-at root command))))))

(defun project--tab-shell (command)
  "In a tab of a project, run COMMAND as C-x p ! runs it, and return the
output's name; else nil. On shell-command-run-functions."
  (let ((root (and project-tab-shells (project-tab-root))))
    (if root
        (project-with-root root
                           (lambda () (project--shell-at root command))))))

;; The list M-g n walks in the tabs of no project, kept while a tab of a
;; project is selected; each tab of a project keeps its own in its data.
(setq project--shared-results nil)

(defun project--put-results (buffer)
  "Make the list in BUFFER the one M-g n walks, or none when BUFFER is nil or
holds none any more."
  (unless (and buffer (set-results-buffer buffer))
    (set-results-buffer nil)))

(defun project--tab-selected ()
  "Keep the list M-g n walks with the tab left, and put back the one of the
tab selected, when either is a project's. On `after-select-tab-hook'."
  (when project-tab-results
    (let ((left (project-tab-root previous-tab))
          (here (project-tab-root)))
      (when (or left here)
        (if left
            (tab-put 'project-results (results-buffer) previous-tab)
            (setq project--shared-results (results-buffer)))
        (project--put-results (if here
                                  (tab-get 'project-results)
                                  project--shared-results))))))

(defun project--tab-made ()
  "Make a tab made from a tab of a project, as C-x t 2 makes one, a tab of the
same project, as `project-tab-new-tab' says: called after it with a number,
unless it was made with a name, and with its list for M-g n. On
`after-make-tab-hook'."
  (let ((root (project-tab-root previous-tab)))
    (when (and root (null project--tab-for) (eq project-tab-new-tab 'project))
      (if (string-match-p "^[0-9]+$" (tab-name))
          (tab-rename (project--tab-name root)))
      (tab-put 'project-root root)
      (tab-put 'project-tab-start (window-buffer))
      (if project-tab-results
          (project--put-results (tab-get 'project-results previous-tab))))))

(defun project--tab-closing ()
  "Ask whether to kill the buffers of the project of the tab closing, when it
is the project's last, as `project-tab-kill-buffers' says. On
`before-close-tab-hook'."
  (let ((root (project-tab-root closing-tab)))
    (when (and root (eq project-tab-kill-buffers 'ask))
      (let ((other nil))
        (dolist (tab (tab-list))
          (if (and (not (equal tab closing-tab))
                   (equal (tab-get 'project-root tab) root))
              (setq other t)))
        (unless other (project--ask-kill root))))))

(add-hook nil "after-select-tab-hook" 'project--tab-selected)
(add-hook nil "after-make-tab-hook" 'project--tab-made)
(add-hook nil "before-close-tab-hook" 'project--tab-closing)

(defcommand project-tab-mode (&optional arg) ("P")
  "Turn on, or off, the tabs of the projects: while it is on, C-x p p opens a
project in a tab of its own, where C-x b, M-x eshell, C-c c, M-! and M-g n
stay in the project, as the project-tab- settings say. With no argument the
other way from how it is, with a positive one on, with zero or a negative one
off. Off when the editor starts; turned off, the tabs of the projects are
tabs like the others, and are the projects' again when it is turned on.

Example:
  (project-tab-mode 1)"
  (let ((on (cond ((null arg) (not project-tab-mode))
                  ((and (numberp arg) (<= arg 0)) nil)
                  (t t))))
    (setq project-tab-mode on)
    (message "project-tab-mode %s" (if on "on" "off"))
    on))

;; ---------------------------------------------------------------------------
;; Language servers in the files of projects
;; ---------------------------------------------------------------------------
;;
;; The lsp module requires this one, so this one cannot require it: it is
;; asked whether it is there, loaded or to be loaded at its first use, and
;; `lsp-mode' does the rest, the server of a project and language started once
;; and shared by its files.

(defvar project-lsp-mode nil
  "Whether a file of a project gets `lsp-mode' as it is opened, when its major
mode has a server in `lsp-servers' that is installed. Off unless
`project-lsp-mode' turns it on.")

(defun project--lsp-there-p ()
  "Whether the lsp module is there, loaded or to be loaded at its first use."
  (functionp 'lsp-server-available-p))

(defun project--lsp-file (root)
  "nil, after turning `lsp-mode' on in the current buffer, a file of the
project at ROOT, when its major mode has a server that is installed. On
`project-file-functions' while `project-lsp-mode' is on."
  (when (and (stringp root)
             (buffer-file-name)
             (not (minor-mode-p 'lsp-mode))
             (lsp-server-available-p)
             (minor-mode-on 'lsp-mode))
    (buffer-put 'project--lsp t))
  nil)

(defun project--lsp-mode-changed ()
  "nil, after giving `lsp-mode' to the current buffer, a file of a project
whose major mode has just changed, as `project--lsp-file' does. On
`after-change-major-mode-hook' while `project-lsp-mode' is on."
  (if (buffer-file-name)
      (project--lsp-file (project-of-buffer)))
  nil)

(defcommand project-lsp-mode (&optional arg) ("P")
  "Turn on, or off, language servers in the files of projects: while it is on,
a file of a project, as it is opened, gets `lsp-mode' when its major mode has
a server in `lsp-servers' whose program `executable-find' finds; the server of
the project and language starts with the first of its files, and the others
share it. Turned on, it gives `lsp-mode' to the files already open too;
turned off, it takes it from the buffers it gave it to. With no argument the
other way from how it is, with a positive one on, with zero or a negative one
off. Off when the editor starts; refused without the lsp module.

Example:
  (project-lsp-mode 1)"
  (let ((on (cond ((null arg) (not project-lsp-mode))
                  ((and (numberp arg) (<= arg 0)) nil)
                  (t t))))
    (if (and on (not (project--lsp-there-p)))
        (progn (message "project-lsp-mode: the lsp module is not loaded")
               nil)
        (progn
          (setq project-lsp-mode on)
          (if on
              (progn
                (add-hook nil "project-file-functions" 'project--lsp-file)
                (add-hook nil "after-change-major-mode-hook" 'project--lsp-mode-changed)
                (dolist (buffer (all-buffer-names))
                  (if (buffer-file-name buffer)
                      (with-current-buffer buffer
                                           (lambda ()
                                             (project--lsp-file (project-of-buffer)))))))
              (progn
                (remove-hook nil "project-file-functions" 'project--lsp-file)
                (remove-hook nil "after-change-major-mode-hook" 'project--lsp-mode-changed)
                (dolist (buffer (all-buffer-names))
                  (when (buffer-get 'project--lsp buffer)
                    (buffer-put 'project--lsp nil buffer)
                    (minor-mode-off 'lsp-mode buffer)))))
          (message "project-lsp-mode %s" (if on "on" "off"))
          on))))

;; ---------------------------------------------------------------------------
;; Keys
;; ---------------------------------------------------------------------------

(define-key nil "C-x p f" 'project-find-file)
(define-key nil "C-x p g" 'project-grep)
(define-key nil "C-x p G" 'project-grep-regexp)
(define-key nil "C-x p r" 'project-find-recent-file)
(define-key nil "C-x p l" 'project-findings)
(define-key nil "C-x p c" 'project-compile)
(define-key nil "C-x p !" 'project-shell-command)
(define-key nil "C-x p p" 'project-switch)
(define-key nil "C-x p b" 'project-switch-to-buffer)
(define-key nil "C-x p e" 'project-eshell)
(define-key nil "C-x p d" 'project-dired)
(define-key nil "C-x p k" 'project-kill-buffers)

(log "project loaded")
(provide 'project)
