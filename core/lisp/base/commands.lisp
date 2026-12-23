;;; commands --- a shorter way to define a command, and a few macros.
;;;
;;; `defcommand', `define-minor-mode', `define-globalized-minor-mode',
;;; `string-prefix-p', `string-suffix-p', `push', `pop', `incf', `decf',
;;; `save-match-data' and `with-eval-after-load'; and which buffers are
;;; offered to a person, `listed-buffer-names'. User manual: the
;;; `writing-commands' page, the `modes' page for the minor modes, and the
;;; `buffers' page for the buffers offered.
;;; Design: `doc/architettura-editor.typ, <mod-commands>`.

(defmacro defcommand (name params specs &rest body)
  "Define NAME as a function of PARAMS that runs BODY, and make it a command
whose arguments the editor collects as SPECS says: a list with a code for each
parameter, or nil for none. \"sPROMPT\" asks for a string, \"nPROMPT\" a
number, \"bPROMPT\" the name of a buffer and \"fPROMPT\" that of a file; \"p\"
is the prefix argument as a count, \"P\" as it was typed, and \"r\" the
region, as two arguments. A string at the head of BODY documents the command.

Called from Lisp, NAME is a function like any other, and asks for nothing.

Example:
  (defcommand greet (who) (\"sGreet whom: \")
    \"Say hello to WHO.\"
    (message \"hello %s\" who))"
  ;; The name as a string, the specs through `list': an unquote inside a quote,
  ;; `',name', is data before the backquote is expanded.
  `(progn
     (defun ,name ,params ,@body)
     (register-command ,(symbol-name name) (list ,@specs))))

(defun minor-mode-wanted-p (mode arg)
  "t if ARG, a raw prefix argument, asks for the minor mode MODE on: nil for
the other way from how it is in this buffer, a positive number or a C-u for
on, zero, a negative number or a lone - for off."
  (cond ((null arg) (not (minor-mode-p mode)))
        ((numberp arg) (> arg 0))
        ((eq arg '-) nil)
        (t t)))

(defmacro define-minor-mode (name lighter doc &rest body)
  "Define NAME as a minor mode the status line shows as LIGHTER while it is
on, and as a command of the same name, documented by DOC, that turns it on or
off in the current buffer and then runs BODY: with no argument the other way
from how it is, with a positive one on, with zero or a negative one off.
Where the buffer's role does not admit NAME, the command says why, and
neither turns it on nor runs BODY.

Example:
  (define-minor-mode shout-mode \"Shout\"
    \"Upcase the words typed in this buffer.\")
  (add-hook 'shout-mode \"post-self-insert-hook\" 'my-upcase-last-word)"
  ;; The symbol through `list': an unquote inside a quote is data before the
  ;; backquote is expanded, as in `defcommand'. The two locals have names of
  ;; their own, so that BODY cannot mean a variable of its own by them.
  `(progn
     (make-minor-mode ,(list 'quote name) ,lighter)
     (defun ,name (&optional arg)
       ,doc
       (let ((minor-mode--wanted (minor-mode-wanted-p ,(list 'quote name) arg)))
         (let ((minor-mode--refusal
                (if minor-mode--wanted (minor-mode-refusal ,(list 'quote name)))))
           (if minor-mode--refusal
               (progn (message "%s" minor-mode--refusal) nil)
               (progn
                 (if minor-mode--wanted
                     (minor-mode-on ,(list 'quote name))
                     (minor-mode-off ,(list 'quote name)))
                 (message "%s %s" ,(symbol-name name)
                          (if (minor-mode-p ,(list 'quote name)) "on" "off"))
                 ,@body)))))
     (register-command ,(symbol-name name) (list "P"))))

(defmacro define-globalized-minor-mode (global mode turn-on doc &optional on)
  "Define GLOBAL as a command, documented by DOC, that turns the minor mode
MODE on in every buffer, those open and those to come, or off in all of them:
with no argument the other way from how it is, with a positive one on, with
zero or a negative one off. TURN-ON names a function of no arguments, called
with a buffer current, that turns MODE on there or leaves it off; nil is for
every buffer. A buffer whose role does not admit MODE is passed over, without
a word and without calling TURN-ON. The variable GLOBAL says whether it is
on; ON non-nil starts it on, without a message.

Example:
  (define-globalized-minor-mode global-auto-fill-mode auto-fill-mode nil
    \"Break lines as you type in every buffer.\")"
  ;; No `()' in the expansion: the empty list a backquote builds is nil, which
  ;; `defun' and `lambda' do not take for a parameter list.
  (let ((enter (intern (concat (symbol-name global) "--enter-buffer")))
        (apply-all (intern (concat (symbol-name global) "--apply")))
        (quoted (list 'quote mode))
        ;; Asked of the buffer's role first, as the rules are: a buffer that
        ;; does not admit MODE is passed over without a word, and TURN-ON,
        ;; which may call MODE's command, is not called there.
        (turn (list 'if (list 'minor-mode-refusal (list 'quote mode))
                    nil
                    (if turn-on
                        (list 'funcall (list 'quote turn-on))
                        (list 'minor-mode-on (list 'quote mode))))))
    `(progn
       ;; Through `list', so that the tests that read this file for the
       ;; variables it defines do not take the unquote for a name.
       ,(list 'defvar global on doc)
       ;; With TURN-ON, each buffer is asked once it has its major mode, and
       ;; again at each new one, which takes the minor modes away. Without,
       ;; MODE is asked for with `minor-mode-enable', which turns it on before
       ;; the major mode's after-change-major-mode-hook: a hook there can still
       ;; turn it off, and `minor-mode-disable' still takes it back.
       ,(if turn-on
            (list 'progn
                  (list 'defun enter (list '&rest 'ignored)
                        (concat "Turn " (symbol-name mode)
                                " on in the current buffer, where "
                                (symbol-name global) " is on and wants it.")
                        (list 'if global turn))
                  (list 'add-hook nil "after-change-major-mode-hook"
                        (list 'quote enter))))
       (defun ,apply-all (&rest ignored)
         ,(concat "Turn " (symbol-name mode) " on or off in every buffer, as "
                  (symbol-name global) " says.")
         ,(if turn-on
              nil
              (list 'if global
                    (list 'minor-mode-enable quoted)
                    (list 'minor-mode-disable quoted)))
         (dolist (name (all-buffer-names))
           (with-current-buffer name
             (lambda (&rest ignored)
               (if ,global
                   ,turn
                   (minor-mode-off ,quoted))))))
       (defun ,global (&optional arg)
         ,doc
         ;; ARG as `minor-mode-wanted-p' reads it, for a mode that is not one
         ;; buffer's.
         (setq ,global (cond ((null arg) (not ,global))
                             ((numberp arg) (> arg 0))
                             ((eq arg '-) nil)
                             (t t)))
         (,apply-all)
         (message "%s %s" ,(symbol-name global) (if ,global "on" "off"))
         ,global)
       ;; Defined again, as when its module is loaded again, a global mode
       ;; that starts on is on again.
       ,(if on (list 'if global (list apply-all)))
       (register-command ,(symbol-name global) (list "P")))))

;; risp has these two as well, but its own signal an error for an S that is
;; nil, as (buffer-file-name) is in a buffer visiting no file. Here the answer
;; is nil, as the `writing-commands' page says.

(defun string-prefix-p (prefix s)
  "t if S begins with PREFIX, nil if it does not.

Example:
  (string-prefix-p \"*Shell\" (current-buffer))"
  (and (<= (length prefix) (length s))
       (string= prefix (substring s 0 (length prefix)))))

(defun string-suffix-p (suffix s)
  "t if S ends with SUFFIX, nil if it does not.

Example:
  (string-suffix-p \".rs\" (buffer-file-name))"
  ;; The length test is the precondition: that `substring' clamps a range out
  ;; of bounds is not relied on.
  (and (<= (length suffix) (length s))
       (string= suffix (substring s (- (length s) (length suffix))))))

;; The macros of Emacs that change a variable. Emacs's take any place `setf'
;; can set; this Lisp has no `setf', and they take a variable, which is what
;; most code hands them. Anything else is refused when the macro is expanded,
;; rather than by a `setq' that would name the place in its error.

(defmacro push (newelt place)
  "Put NEWELT in front of the list in PLACE, a variable, and answer the new
list. NEWELT is evaluated first.

Example:
  (push buffer seen)"
  (unless (symbolp place)
    (signal 'wrong-type-argument (list 'symbolp place)))
  `(setq ,place (cons ,newelt ,place)))

(defmacro pop (place)
  "Take the first element off the list in PLACE, a variable, and answer it:
nil when the list is empty.

Example:
  (while queue
    (message \"%s\" (pop queue)))"
  (unless (symbolp place)
    (signal 'wrong-type-argument (list 'symbolp place)))
  `(prog1 (car ,place) (setq ,place (cdr ,place))))

(defmacro incf (place &optional delta)
  "Add DELTA, 1 when it is not given, to the number in PLACE, a variable, and
answer the sum.

Example:
  (incf count)
  (incf total (length line))"
  (unless (symbolp place)
    (signal 'wrong-type-argument (list 'symbolp place)))
  `(setq ,place (+ ,place ,(or delta 1))))

(defmacro decf (place &optional delta)
  "Take DELTA, 1 when it is not given, from the number in PLACE, a variable,
and answer the difference.

Example:
  (decf remaining)"
  (unless (symbolp place)
    (signal 'wrong-type-argument (list 'symbolp place)))
  `(setq ,place (- ,place ,(or delta 1))))

(defmacro save-match-data (&rest body)
  "Run BODY, then put the match data back the way it was.

For a function that matches on somebody else's behalf. `string-match' records
where its groups landed for `match-string' to read later, and a caller holding
a match it has not read yet loses it to any function in between that matches
too -- with no sign at the point it reads the wrong groups. Wrapping the inner
matching in this is the convention, in Emacs and here.

The match data is put back however BODY ends, an error included.

Example:
  (defun name-of (file)
    (save-match-data
      (when (string-match \"([^/]+)$\" file)
        (match-string 1 file))))"
  ;; No gensym in this Lisp, so the saved data lives under a name nobody's BODY
  ;; is going to use. BODY could only see it by naming it.
  `(let ((save-match-data--saved (match-data)))
     (unwind-protect
         (progn ,@body)
       (set-match-data save-match-data--saved))))

(defmacro save-excursion (&rest body)
  "Run BODY, then put point back where it was in the buffer that was current,
and answer what BODY answers.

For a function that moves point to read or change the text somewhere else,
and should leave the cursor where the person typing left it. Point is kept as
a marker, so it moves with the text BODY edits: text inserted or deleted
before it carries it along, and it comes back to the same character, not to
the same number. Text inserted exactly at point goes after it.

Point is put back however BODY ends, an error included. Only point is: a
buffer BODY switches to stays the one shown, and the mark stays where BODY
left it. In a buffer BODY kills or renames, nothing is put back.

Example:
  (save-excursion
    (goto-char (point-min))
    (insert \";; Generated, do not edit.\\n\"))"
  ;; No gensym in this Lisp, as for `save-match-data': the buffer and the
  ;; marker live under names nobody's BODY is going to use. A marker is looked
  ;; for in the current buffer, hence `with-current-buffer'. The buffer is
  ;; looked for first: a BODY that kills its own buffer has done nothing
  ;; wrong, and an error on the way out would make one of it. (When BODY
  ;; fails, `unwind-protect' keeps BODY's error and only logs the other.) A
  ;; buffer made again under the same name does not hold the marker, and
  ;; `marker-position' says nil there. `(&rest ignored)', not `()': the empty
  ;; list a backquote builds is nil.
  `(let ((save-excursion--buffer (current-buffer))
         (save-excursion--marker (make-marker (point))))
     (unwind-protect
         (progn ,@body)
       (when (member save-excursion--buffer (all-buffer-names))
         (with-current-buffer save-excursion--buffer
           (lambda (&rest ignored)
             (let ((save-excursion--at
                    (marker-position save-excursion--marker)))
               (when save-excursion--at
                 (goto-char save-excursion--at)
                 (delete-marker save-excursion--marker)))))))))

(defmacro save-restriction (&rest body)
  "Run BODY, then put back the narrowing of the buffer that was current, and
answer what BODY answers.

For a function that widens or narrows to do its work, and should leave the
buffer showing what the person had narrowed it to. The ends are kept as
markers, so they move with the text BODY edits; text BODY inserts at the end
stays inside. A buffer that was not narrowed is widened again.

The narrowing is put back however BODY ends, an error included, and point
inside it. Only the narrowing is: wrap BODY in `save-excursion' too to have
point back where it was. In a buffer BODY kills or renames, nothing is put
back.

Example:
  (save-restriction
    (widen)
    (buffer-string))"
  ;; No gensym in this Lisp, as for `save-excursion': the buffer and the
  ;; markers live under names nobody's BODY is going to use. The start does
  ;; not advance and the end does, as the restriction's own ends: text
  ;; inserted at either stays inside.
  `(let ((save-restriction--buffer (current-buffer))
         (save-restriction--ends
          (if (buffer-narrowed-p)
              (list (make-marker (point-min)) (make-marker (point-max) t))
            nil)))
     (unwind-protect
         (progn ,@body)
       (when (member save-restriction--buffer (all-buffer-names))
         (with-current-buffer save-restriction--buffer
           (lambda (&rest ignored)
             (if save-restriction--ends
                 (let ((save-restriction--start
                        (marker-position (car save-restriction--ends)))
                       (save-restriction--end
                        (marker-position (car (cdr save-restriction--ends)))))
                   (delete-marker (car save-restriction--ends))
                   (delete-marker (car (cdr save-restriction--ends)))
                   (if (and save-restriction--start save-restriction--end)
                       (narrow-to-region save-restriction--start
                                         save-restriction--end)
                     (widen)))
               (widen))))))))

(defmacro with-eval-after-load (feature &rest body)
  "Run BODY once FEATURE is loaded: now, if it is already, or else when it is
provided. FEATURE is evaluated, so a symbol is quoted. `eval-after-load' is
the same with a function in place of BODY.

Example:
  (with-eval-after-load 'dired
    (setq dired-sort 'type))"
  ;; Not `(lambda () ...)': the empty list a backquote builds is nil, which
  ;; `lambda' does not take for a parameter list. It is called with none.
  `(eval-after-load ,feature (lambda (&rest with-eval-after-load--none) ,@body)))

;; ---------------------------------------------------------------------------
;; The buffers offered to a person
;; ---------------------------------------------------------------------------
;;
;; Here, in the base, loaded first, because buffer-list, completion-at-point
;; and menus ask it and none of them depends on another.

(define-hook "listed-buffers-functions"
  "Asked, with no arguments, for the names of the buffers to offer a person --
C-x b, C-x C-b, the Buffers menu, the completion of buffer names and words --
until a function answers a list; when none does, all of them are offered. A
module adds one, as one that gives each tab buffers of its own does;
`listed-buffer-names' runs it."
  :scope 'global)

(defun listed-buffer-names ()
  "The names of the buffers to offer a person: the first answer of the
functions on listed-buffers-functions, or `all-buffer-names' when none
answers.

Example:
  (member \"*scratch*\" (listed-buffer-names))"
  (or (run-hook-with-args-until-success "listed-buffers-functions")
      (all-buffer-names)))

(defun listed-other-buffer (&optional listed)
  "The name of the buffer most recently current among `listed-buffer-names',
or among LISTED when given, but the current one and the minibuffer's; nil
when there is none. What C-x b offers when nothing is typed, as
`other-buffer' is when nothing is on listed-buffers-functions.

Example:
  (switch-to-buffer (listed-other-buffer))"
  ;; Usually one of the first recent names is listed, and `member' finds it
  ;; at once. But the recent names a tab does not list -- those of another
  ;; tab's project -- may come first, and `member' for each of them would
  ;; cost the product of the two lists: after a few names not listed, the
  ;; names listed are put in a map, which answers at once.
  (if (null (hook-functions "listed-buffers-functions"))
      (other-buffer)
      (let ((listed (or listed (listed-buffer-names)))
            (here (current-buffer))
            (missed 0)
            (map nil))
        (catch 'found
          (dolist (name (recent-buffer-names))
            (unless (string= name here)
              (if (if map (map-elt map name) (member name listed))
                  (throw 'found name))
              (setq missed (+ missed 1))
              (if (and (null map) (= missed 8))
                  (setq map (listed--map listed)))))
          nil))))

(defun listed--map (names)
  "A map with t for each of NAMES."
  (let ((pairs nil))
    (dolist (name names)
      (setq pairs (cons name (cons t pairs))))
    (apply 'make-map pairs)))

(log "End of the commands.lisp")
(provide 'commands)
