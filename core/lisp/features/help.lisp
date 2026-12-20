;;; help --- what the editor can tell you about itself.
;;;
;;; C-h f a function, C-h v a variable or a hook, C-h k a key, C-h b the
;;; bindings, C-h a the names that match, C-h ? the help keys. User manual:
;;; the `getting-help' page.
;;; Design: `doc/architettura-editor.typ, <mod-help>`.

(require 'commands)
(require 'debug)
(require 'visual-line)
;; Not `manpage': the manual's key and links are used when it is loaded.

(make-mode 'help-mode)

(defconst help-buffer-name "*Help*"
  "The buffer help pages are shown in, one for them all.")

(defvar help-key "C-h"
  "The key the help keys follow, written as `define-key' writes keys. Its last
key, after a prefix, lists where the prefix goes. After changing it,
`install-help-keys' binds the help keys under it.")

(defvar help--history nil
  "The pages visited before this one, most recent first, each as what builds
it again: (KIND ARGUMENTS...).")

(defvar help--current nil
  "The page being shown, in the same form as an entry of `help--history'.")

(defvar help-history-length 50
  "How many pages back `help-back' can go.")

;; ---------------------------------------------------------------------------
;; Building a page
;; ---------------------------------------------------------------------------

(defun help--pad (text width)
  "TEXT with spaces added until it is WIDTH wide. Longer text is left alone."
  (let ((out text))
    (while (< (length out) width)
      (setq out (concat out " ")))
    out))

(defun help--lines (text)
  "TEXT split into its lines."
  (split-string text "\n"))

(defun help--first-line (text)
  "The first line of TEXT, or an empty string when there is none."
  (if (or (null text) (string= text ""))
      ""
      (car (help--lines text))))

(defun help--join (lines)
  "LINES as one string, one per line."
  (let ((out ""))
    (mapc (lambda (line)
            (setq out (if (string= out "") line (concat out "\n" line))))
          lines)
    out))

(defun help--last-key (sequence)
  "The last key of SEQUENCE."
  ;; The key that asks a prefix where it goes, as the editor reads `help-key'.
  (let ((parts (split-string sequence " ")))
    (car (last parts))))

(defun help--symbol (name)
  "NAME as a symbol, whether it arrived as one or as a string."
  (if (stringp name) (intern name) name))

(defun help--name (thing)
  "THING as a string, whether it arrived as a symbol, a string, or a form."
  (cond ((null thing) "nil")
        ((stringp thing) thing)
        ((symbolp thing) (symbol-name thing))
        ((listp thing) (help--name (car thing)))
        (t (format "%s" thing))))

;; ---------------------------------------------------------------------------
;; The pages themselves
;;
;; Each returns a list of lines and touches no buffer.
;; ---------------------------------------------------------------------------

(defun help--signature (name)
  "How NAME is called, as a line, or nil."
  ;; A primitive has no parameter list to read; the first line of its
  ;; documentation is its call.
  (let ((arglist (function-arglist (help--symbol name))))
    (if arglist
        (concat "(" name " " (help--join-words arglist) ")")
        (help--call name (function-doc (help--symbol name))))))

(defun help--call (name doc)
  "The call DOC, what the function NAME says, begins with, as a primitive's
does: `(NAME ARGS)', up to the colon after it. nil when it begins otherwise."
  ;; Up to the first parenthesis followed by a colon, not the first colon: a
  ;; keyword among the arguments, as in `&key :mode', has one of its own.
  (if (and doc
           (string-prefix-p (concat "(" name) doc)
           (string-match "^\\([^\n]*?\\):" doc))
      (substring doc 0 (- (match-end 0) 1))
      nil))

(defun help--doc-body (name doc)
  "DOC, what the function NAME says, without the call it begins with, which
its page shows on a line of its own: see `help--call'."
  (let ((call (help--call name doc)))
    (if call
        (string-trim (substring doc (+ (length call) 1)))
        doc)))

(defun help--argument (argument)
  "ARGUMENT, a (KIND PROMPT) of `command-args', in words."
  (let ((kind (symbol-name (car argument)))
        (prompt (help--trim (nth 1 argument))))
    (cond ((string= kind "count") "the prefix count")
          ((string= kind "raw-count") "the raw prefix argument")
          ((string= kind "region") "the region")
          (t (concat (cond ((string= kind "string") "a string")
                           ((string= kind "number") "a number")
                           ((string= kind "buffer") "a buffer name")
                           ((string= kind "file") "a file name")
                           (t kind))
                     " (" prompt ")")))))

(defun help--trim (text)
  "TEXT without the spaces at its end."
  (if (string-match " +$" text)
      (substring text 0 (match-beginning 0))
      text))

(defun help--join-list (items)
  "ITEMS joined with commas."
  (let ((out ""))
    (mapc (lambda (item)
            (setq out (if (string= out "") item (concat out ", " item))))
          items)
    out))

(defun help--join-words (words)
  "WORDS joined with single spaces."
  (let ((out ""))
    (mapc (lambda (word)
            (setq out (if (string= out "") word (concat out " " word))))
          words)
    out))

(defun help--manual-lines (name)
  "The lines naming the manual page of NAME, or nil."
  (let ((page (and (functionp 'manpage-home) (manpage-home name))))
    (if page (list "" (concat "Manual: " page)) nil)))

(defun help--source-line (source)
  "How a (FILE LINE COLUMN) source appears in a help page."
  (format "Defined in: %s:%d:%d" (car source) (nth 1 source) (nth 2 source)))

(defun help--function-heading (name)
  "The heading for NAME, with a link when its definition has a source file."
  (let ((source (function-source name)))
    (if source
        (list name (help--source-line source) "")
        (list name ""))))

(defun help--macro-lines (name found)
  "The page for the macro NAME, FOUND being what `help--macro-doc' says of it."
  (append
   (help--function-heading name)
   (list (if (car found)
             (concat "(" name " " (help--join-words (car found)) ")")
             (concat "(" name ")"))
         ""
         "A macro: its arguments are not evaluated before it runs."
         "")
   (help--lines (or (nth 1 found) "Undocumented macro."))
   (help--manual-lines name)))

(defun help--function-lines (name)
  "The page for the function NAME, or for the macro of that name."
  (let* ((symbol (help--symbol name))
         (found (help--macro-doc symbol))
         (doc (if found nil (function-doc symbol))))
    (cond (found (help--macro-lines name found))
          ((null doc)
           (list (concat name " is not a function.")
                 ""
                 (concat "Nothing is bound to that name. `" help-key
                         " a' searches every name there is.")))
          (t
           (append
            (help--function-heading name)
            (let ((signature (help--signature name)))
              (if signature (list signature "") nil))
            (let ((keys (where-is symbol)))
              (if keys
                  (list (concat "Bound to: " (help--join-words keys)) "")
                  nil))
            (if (commandp symbol)
                (let ((arguments (command-args symbol)))
                  (list (if arguments
                            (concat "A command. Its arguments: "
                                    (help--join-list
                                     (mapcar 'help--argument arguments))
                                    ".")
                            "A command. It takes no arguments.")
                        ""))
                nil)
            (help--lines (help--doc-body name doc))
            (help--manual-lines name))))))

(defun help--hook-lines (name declared)
  "The page for the hook NAME, DECLARED as `hook-info' gives it."
  (let ((arguments (nth 1 declared))
        (on (hook-functions name)))
    (append
     (list name
           ""
           (if arguments
               (concat "A hook. Its functions are called with "
                       (help--join-words (mapcar 'help--name arguments)) ".")
               "A hook. Its functions are called with no arguments.")
           (if (eq (nth 2 declared) 'global)
               "It runs only the functions added for every mode, with nil."
               "It runs those of the buffer's modes, then those for every mode.")
           "")
     (help--lines (nth 0 declared))
     (if on
         (append (list "" "On it:")
                 (mapcar (lambda (entry)
                           (concat "  " (help--pad (if (car entry)
                                                       (help--name (car entry))
                                                       "every mode")
                                                   24)
                                   (help--join-words
                                    (mapcar 'help--name (cdr entry)))))
                         on))
         (list "" "Nothing is on it."))
     ;; A hook is in no SYNOPSIS: its page is the one of the hooks.
     (or (help--manual-lines name) (help--manual-lines "add-hook")))))

(defun help--variable-lines (name)
  "The page for the variable NAME, or for the hook of that name."
  (let* ((symbol (help--symbol name))
         (doc (variable-doc symbol))
         (hook (if doc nil (hook-info name))))
    (cond
     (hook (help--hook-lines name hook))
     ((null doc)
        (list (concat name " is not a variable.")
              ""
              (concat "It is neither bound nor documented. `" help-key
                      " a' searches every name there is.")))
     (t
        (append
         (list name
               ""
               ;; Documented but unbound is a state of its own, not a nil.
               (if (boundp symbol)
                   (format "Value: %s" (symbol-value symbol))
                   "Not set. Whatever reads it will fail until something does.")
               "")
         (help--lines doc)
         (help--manual-lines name))))))

(defun help--key-lines (keys target source)
  "The page for KEYS, which run TARGET from the keymap SOURCE."
  ;; Given, not looked up again: they come from the editor's own lookup.
  (append
   (list (concat "Key: " keys) "")
   ;; `null' first: a key bound to nothing has no source.
   (cond ((null source)
          (list (concat keys " is not bound to anything.")
                ""
                (if (keys-with-prefix keys)
                    (concat "It is a prefix, though -- press "
                            (help--last-key help-key)
                            " after it to see what it continues with.")
                    "Nothing continues it either.")))
         ((string= source "prefix-argument")
          (list (concat keys " is read as a prefix argument.")
                ""
                "It never reaches a keymap: the digits after it build a count"
                "that the next command receives. `C-u 4 C-n' moves down four"
                "lines."))
         (t
          (append
           (list (concat keys " runs " (help--name target)
                         "  (from the " source " keymap)")
                 "")
           (help--function-lines (help--name target)))))))

(defun help--bindings-lines (buffer)
  "Every binding in effect in BUFFER, grouped by the keymap it comes from."
  ;; Named, not assumed: going back to the page, the help buffer is current.
  (let ((transient nil)
        (local nil)
        (minor nil)
        (mode nil)
        (global nil))
    (mapc (lambda (binding)
            (let ((line (concat "  " (help--pad (nth 0 binding) 14)
                                (help--name (nth 1 binding))))
                  (source (nth 2 binding)))
              (cond ((string= source "transient") (setq transient (append transient (list line))))
                    ((string= source "local") (setq local (append local (list line))))
                    ((string= source "minor") (setq minor (append minor (list line))))
                    ((string= source "mode") (setq mode (append mode (list line))))
                    (t (setq global (append global (list line)))))))
          (with-current-buffer buffer 'keymap-bindings))
    (let ((mode-name (with-current-buffer buffer (lambda () (help--name (major-mode)))))
          (local-name (with-current-buffer buffer
                        (lambda () (help--name (buffer-get 'local-keymap))))))
      (append
       (list (concat "Bindings in effect in " buffer " (" mode-name ")") "")
       (if transient
           (append (list "Transient -- until the question is answered") transient (list ""))
           nil)
       (if local
           (append (list (concat "Local -- " local-name ", this buffer only")) local (list ""))
           nil)
       (if minor
           (append (list (concat "Minor modes --"
                                 (help--minor-names buffer)))
                   minor (list ""))
           nil)
       (if mode (append (list (concat "Mode -- " mode-name)) mode (list "")) nil)
       (if global (append (list "Global -- everywhere") global) nil)))))

(defun help--named-keymap-lines (prefix)
  "Describe the named keymaps reached through PREFIX."
  (apply 'append
         (mapcar (lambda (name)
                   (list (concat "  Named keymap: " (help--name name))
                         (concat "  Prefixes: "
                                 (string-join (keymap-prefixes name) ", "))
                         ""))
                 (prefix-keymaps prefix))))

(defun help--prefix-lines (prefix)
  "What PREFIX continues with and which named keymaps it reaches."
  (let ((onwards (keys-with-prefix prefix))
        (maps (help--named-keymap-lines prefix)))
    (if (null onwards)
        (cons (concat prefix " leads nowhere.") maps)
        (append
         (list (concat prefix " continues with:") "")
         maps
         (mapcar (lambda (binding)
                   (concat "  " (help--pad (nth 0 binding) 14)
                           (help--name (nth 1 binding))))
                 onwards)))))

(defun help--minor-names (buffer)
  "The names of the minor modes on in BUFFER, each after a space."
  (let ((names ""))
    (mapc (lambda (minor) (setq names (concat names " " (help--name minor))))
          (minor-modes buffer))
    names))

(defun help--mode-lines (buffer)
  "The page for the major mode BUFFER is in, and the minor modes on in it."
  (let* ((name (with-current-buffer buffer (lambda () (help--name (major-mode)))))
         (doc (variable-doc (help--symbol name)))
         (minors (minor-modes buffer)))
    (append
     (list (concat "Mode: " name) "")
     (if doc (append (help--lines doc) (list "")) nil)
     (if minors
         (append (list "Minor modes on:")
                 (mapcar (lambda (minor)
                           (concat "  " (help--pad (help--name minor) 24)
                                   ;; A mode made with `make-minor-mode' alone
                                   ;; has no command to document it.
                                   (help--first-line
                                    (condition-case error (function-doc minor)
                                      (error nil)))))
                         minors)
                 (list ""))
         nil)
     (help--bindings-lines buffer))))

(defun help--apropos-lines (pattern)
  "Every name matching PATTERN, with the first line of what it says."
  (let ((functions nil)
        (variables nil)
        (hooks nil))
    (mapc (lambda (name)
            (when (string-match-p pattern name)
              (setq functions
                    (append functions
                            (list (concat "  " (help--pad name 28)
                                          (help--first-line
                                           (help--doc-body
                                            name
                                            (function-doc (help--symbol name))))))))))
          (all-functions))
    (mapc (lambda (name)
            (when (string-match-p pattern name)
              (setq variables
                    (append variables
                            (list (concat "  " (help--pad name 28)
                                          (help--first-line
                                           (variable-doc (help--symbol name)))))))))
          (all-variables))
    (mapc (lambda (name)
            (when (string-match-p pattern name)
              (setq hooks
                    (append hooks
                            (list (concat "  " (help--pad name 28)
                                          (help--first-line
                                           (car (hook-info name)))))))))
          (all-hooks))
    (if (and (null functions) (null variables) (null hooks))
        (list (concat "Nothing matches " pattern "."))
        (append
         (list (concat "Names matching " pattern) "")
         (if functions (append (list "Functions") functions (list "")) nil)
         (if variables (append (list "Variables") variables (list "")) nil)
         (if hooks (append (list "Hooks") hooks) nil)))))

(defun help--where-is-lines (name)
  "Where the command NAME can be reached from."
  (let ((keys (where-is (help--symbol name))))
    (if (null keys)
        (list (concat name " has no binding.")
              ""
              (concat "Run it by name with `M-x " name "'."))
        (list (concat name " is on " (help--join-words keys))))))

(defun help--for-help-lines ()
  "The help keys, read off `help-key' so they cannot go stale."
  (list
   "Help"
   ""
   (concat "  " (help--pad (concat help-key " f") 10) "describe a function")
   (concat "  " (help--pad (concat help-key " v") 10) "describe a variable or a hook")
   (concat "  " (help--pad (concat help-key " k") 10) "describe a key -- press it and be told")
   (concat "  " (help--pad (concat help-key " w") 10) "where a command is bound")
   (concat "  " (help--pad (concat help-key " b") 10) "every binding in effect")
   (concat "  " (help--pad (concat help-key " M") 10) "this buffer's mode")
   (concat "  " (help--pad (concat help-key " a") 10) "search every name")
   (concat "  " (help--pad (concat help-key " m") 10) "a manual page")
   (concat "  " (help--pad (concat help-key " e") 10) "the message log")
   ""
   "Half-way through a prefix, the help key says what it continues with:"
   (concat "  C-x " (help--last-key help-key)
           "   lists everything `C-x' leads to.")
   ""
   "In this buffer: RET or K follows the name under the cursor, l goes back,"
   "q closes it."))

;; ---------------------------------------------------------------------------
;; Showing one
;; ---------------------------------------------------------------------------

(defun help--build (page)
  "The lines of PAGE, which is (KIND . ARGUMENTS)."
  (let ((kind (car page))
        (rest (cdr page)))
    (cond ((string= kind "lines") rest)
          ((string= kind "function") (help--function-lines (nth 0 rest)))
          ((string= kind "variable") (help--variable-lines (nth 0 rest)))
          ((string= kind "key") (help--key-lines (nth 0 rest) (nth 1 rest) (nth 2 rest)))
          ((string= kind "bindings") (help--bindings-lines (nth 0 rest)))
          ((string= kind "prefix") (help--prefix-lines (nth 0 rest)))
          ((string= kind "mode") (help--mode-lines (nth 0 rest)))
          ((string= kind "apropos") (help--apropos-lines (nth 0 rest)))
          ((string= kind "where-is") (help--where-is-lines (nth 0 rest)))
          ((string= kind "help") (help--for-help-lines))
          (t (list (concat "No such help page: " (help--name kind)))))))

(defun help--draw (page)
  "Put PAGE in the help buffer, leaving the history alone."
  ;; Built before the help buffer is shown, from the editor as it was left.
  (let ((lines (help--build page))
        (fresh (not (member help-buffer-name (all-buffer-names)))))
    (buffer-create help-buffer-name :mode 'help-mode :role 'document-view)
    (switch-to-buffer help-buffer-name)
    ;; A docstring longer than the window wraps; turned off, it stays off.
    ;; Turned on as the global mode does, without saying so in the echo area:
    ;; nobody asked for it.
    (when fresh (minor-mode-on 'visual-line-mode))
    (set-buffer-read-only nil)
    (clear-buffer)
    (insert (help--join lines))
    ;; Written by the editor, not by you: nothing to save.
    (set-buffer-modified-p nil)
    (set-buffer-read-only t)
    (goto-char 0)
    (setq help--current page)))

(defun help--goto (page)
  "Show PAGE, remembering the one being left."
  (when help--current
    (setq help--history (cons help--current help--history))
    ;; Trimmed here, so that the stack does not grow for a whole session.
    (when (> (length help--history) help-history-length)
      (setq help--history (help--take help--history help-history-length))))
  (help--draw page))

(defun help--take (items count)
  "The first COUNT of ITEMS."
  (let ((out nil)
        (left count))
    (mapc (lambda (item)
            (when (> left 0)
              (setq out (append out (list item)))
              (setq left (- left 1))))
          items)
    out))

(defcommand help-back () nil
  "Go back to the page before this one. Bound to `l' in a help buffer."
  (if (null help--history)
      (message "No earlier help page")
      (let ((previous (car help--history)))
        (setq help--history (cdr help--history))
        ;; `help--draw', not `help--goto': going back does not push the page
        ;; left, or `l' would only swap the last two.
        (help--draw previous))))

;; ---------------------------------------------------------------------------
;; The commands
;; ---------------------------------------------------------------------------

(defun help-display-lines (lines)
  "Show LINES as a page in the help buffer and remember it in help history."
  (help--goto (cons "lines" lines)))

(defun help-function (name)
  "Show what the function NAME is and does."
  (help--goto (list "function" (help--name name))))

(defun help-variable (name)
  "Show what the variable NAME is for."
  (help--goto (list "variable" (help--name name))))

(defun help-apropos (pattern)
  "Show every name matching PATTERN, a regular expression."
  (help--goto (list "apropos" pattern)))

(defun help-where-is (name)
  "Show where the command NAME is bound."
  (help--goto (list "where-is" (help--name name))))

(defun help--function-candidates (input)
  "Function and macro names matching INPUT, best first."
  (let ((names (all-functions)))
    (dolist (name (all-macros))
      (unless (functionp (intern name)) (setq names (cons name names))))
    (fuzzy-filter input names)))

(defun help--variable-candidates (input)
  "Variable and hook names matching INPUT, best first."
  (fuzzy-filter input (append (all-variables) (all-hooks))))

(defun help--command-candidates (input)
  "Command names matching INPUT, best first."
  (fuzzy-filter input (all-commands)))

(defcommand describe-function () nil
  "Ask for a function or macro, starting with the name at point if known."
  (minibuffer-read "Describe function:"
                   (lambda (name) (unless (string= name "") (help-function name)))
                   'help--function-candidates
                   :initial (help--initial-name 'function (help--symbol-at-point))))

(defcommand describe-variable () nil
  "Ask for a variable or hook, starting with the name at point if known."
  (minibuffer-read "Describe variable:"
                   (lambda (name) (unless (string= name "") (help-variable name)))
                   'help--variable-candidates
                   :initial (help--initial-name 'variable (help--symbol-at-point))))

(defcommand where-is-command () nil
  "Ask which command to locate, and say which keys reach it."
  (minibuffer-read "Where is command:"
                   (lambda (name) (unless (string= name "") (help-where-is name)))
                   'help--command-candidates
                   nil))

(defcommand apropos () nil
  "Ask for a regular expression and list every name that matches it."
  (minibuffer-read "Apropos (regexp):"
                   (lambda (pattern) (unless (string= pattern "") (help-apropos pattern)))
                   nil
                   nil))

(defcommand describe-key () nil
  "Press a key sequence and be told what it runs, and from which keymap.
Nothing is run."
  ;; Through `read-key-sequence': the editor's own lookup.
  (message "Describe key: press a key sequence")
  (read-key-sequence 'help--describe-key-answer))

(defun help--describe-key-answer (keys target source)
  "Show the page for KEYS, which the editor says runs TARGET from SOURCE."
  (help--goto (list "key" keys (help--name target) source)))

(defun describe-prefix-keys (prefix)
  "Show what PREFIX continues with. Run by the editor when the help key follows
a prefix."
  (help--goto (list "prefix" prefix)))

(defcommand describe-bindings () nil
  "Show every binding in effect in this buffer."
  (help--goto (list "bindings" (current-buffer))))

(defcommand describe-mode () nil
  "Show this buffer's mode and the keys it binds."
  (help--goto (list "mode" (current-buffer))))

(defcommand help-for-help () nil
  "Show what the help keys are."
  (help--goto (list "help")))

;; ---------------------------------------------------------------------------
;; Following a name
;; ---------------------------------------------------------------------------

(defun help--symbol-at-point ()
  "The name under the cursor, or nil."
  (let ((bounds (bounds-of-thing-at-point 'symbol)))
    (if (null bounds)
        nil
        (buffer-substring (nth 0 bounds) (nth 1 bounds)))))

(defun help--follow-source (line)
  "Visit the definition shown on LINE if it still belongs to the current page."
  ;; Resolve the binding again. Never read a file name out of a docstring or
  ;; split the printed path at colons (a drive letter can contain one).
  (let* ((kind (car help--current))
         (name (cond ((string= kind "function") (nth 1 help--current))
                     ((string= kind "key") (nth 2 help--current))))
         (source (and name (function-source name))))
    (if (and source (string= line (help--source-line source))
             (find-file (car source)))
        (goto-char (line-column-to-position (nth 1 source) (- (nth 2 source) 1)))
        (message "Definition source unavailable or changed"))))

(defcommand help-follow () nil
  "Follow a definition or manual link, or describe the name under the cursor."
  (let ((line (current-line))
        (prefix "Manual: "))
    (cond ((string-prefix-p "Defined in: " line) (help--follow-source line))
          ((and (functionp 'manpage-rsedit) (string-prefix-p prefix line))
           (manpage-rsedit (substring line (length prefix))))
          (t
           (let ((name (help--symbol-at-point)))
             (cond ((null name) (message "Nothing under the cursor"))
                   ((or (functionp (intern name)) (help--macro-doc name))
                    (help-function name))
                   ((or (boundp (intern name)) (variable-doc (intern name)) (hook-info name))
                    (help-variable name))
                   (t (message "Nothing known about %s" name))))))))

;; ---------------------------------------------------------------------------
;; Keys
;; ---------------------------------------------------------------------------

(defvar help--installed-key nil
  "The key the help keys were last bound under, or nil before they were.")

(defun help--key-bindings (key)
  "The help keys under KEY, as (KEY-AFTER-IT . COMMAND)."
  ;; `m' is the manual's, and goes with the rest when the manual is there.
  (append (list (cons "f" 'describe-function)
                (cons "v" 'describe-variable)
                (cons "k" 'describe-key)
                (cons "w" 'where-is-command)
                (cons "b" 'describe-bindings)
                (cons "M" 'describe-mode)
                (cons "a" 'apropos)
                (cons "e" 'switch-to-messages)
                (cons "?" 'help-for-help)
                (cons key 'help-for-help))
          (if (functionp 'manpage-prompt) (list (cons "m" 'manpage-prompt)) nil)))

(defun install-help-keys ()
  "Bind the help keys under `help-key', the manual's among them, and take away
those still bound under the key they were under before."
  (if (and help--installed-key (not (string= help--installed-key help-key)))
      (mapc (lambda (binding)
              (let* ((keys (concat help--installed-key " " (car binding)))
                     (found (key-binding keys)))
                ;; Only while it is still ours: a key you rebound stays.
                (if (and found (string= (help--name (nth 1 found))
                                        (symbol-name (cdr binding))))
                    (define-key nil keys nil))))
            (help--key-bindings help--installed-key)))
  (mapc (lambda (binding)
          (define-key nil (concat help-key " " (car binding)) (cdr binding)))
        (help--key-bindings help-key))
  (setq help--installed-key help-key)
  t)

(install-help-keys)

;; `M' is the mode's page: `m' is the manual's.

(define-key 'help-mode "q" '(close-buffer help-buffer-name))
(define-key 'help-mode "l" 'help-back)
(define-key 'help-mode "n" 'next-line)
(define-key 'help-mode "p" 'previous-line)
(define-key 'help-mode "K" 'help-follow)
(define-key 'help-mode "<ret>" 'help-follow)
;; A double click on a line chooses it, as Return does: the `mouse' page.
(put 'help-mode 'double-click-command 'help-follow)

;; The Page menu, on the bar of a help page: the `menus' page.
(menu-bar-add '("Page" "Follow") 'help-follow nil :mode 'help-mode)
(menu-bar-add '("Page" "Back") 'help-back nil :mode 'help-mode)
(menu-bar-add '("Page" "--close") nil nil :mode 'help-mode)
(menu-bar-add '("Page" "Close") '(close-buffer help-buffer-name) nil :mode 'help-mode)

;; The shape of a page, recovered from the structure: a heading is a word
;; alone at the left margin, and everything a page quotes is `like this'.
(add-syntax-rule 'help-mode "^[A-Za-z][A-Za-z0-9 -]*$" 'keyword)
(add-syntax-rule 'help-mode "`([^']+)'" 'type 1)
(add-syntax-rule 'help-mode "^  ([^ ]+)" 'function 1)
(add-syntax-rule 'help-mode "^Defined in: (.+)$" 'type 1)

(log "End of the help.lisp")
(provide 'help)
