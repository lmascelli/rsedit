;;; compile --- run a build, and jump to what it complained about.
;;;
;;; C-c c runs a command and shows its output in a strip along the bottom;
;;; M-g n and M-g p walk the places it names, which are also reported as the
;;; findings of `compile'. User manual: the `compile' page.
;;; Design: `doc/architettura-editor.typ, <mod-compile>`.

(require 'commands)
(require 'debug)
(require 'shell)

(make-mode 'compilation-mode)

(defvar compilation-window-height 12
  "How tall the window showing a compilation's output is, in rows.")

;; A list, because compilers do not agree, and adding one is adding a line.
;; A path may start with a drive letter, C:\src or C:/src: its colon is the
;; one a path can hold, so the patterns let it through only there.
(defvar compilation-patterns
  '(;; gcc and clang's chain of includes, from the file that includes:
    ;;   In file included from src/a.h:3,
    ;;                    from src/main.c:1:
    ;; First, or the next two would take "In file included from src/a.h"
    ;; for the file.
    ("^(?:In file included[ \t]+|[ \t]+)from[ \t]+((?:[A-Za-z]:[\\\\/])?[^ :][^:]*):([0-9]+)(?::([0-9]+))?[:,]"
     1 2 3)
    ;; gcc, clang, rustc's main line, most linters: path:line:col:
    ("^((?:[A-Za-z]:[\\\\/])?[^ :][^:]*):([0-9]+):([0-9]+)" 1 2 3)
    ;; make, older tools, and anything that omits the column.
    ("^((?:[A-Za-z]:[\\\\/])?[^ :][^:]*):([0-9]+):" 1 2 nil)
    ;; MSVC, and the tools that write as it does: path(line): and
    ;; path(line,col):, older versions with a blank before the colon. The
    ;; path may hold parentheses, as C:\Program Files (x86) does, but does not
    ;; end with a blank: "Note (1):" names no file.
    ("^((?:[A-Za-z]:[\\\\/])?[^ :](?:[^:]*[^ :])?)\\(([0-9]+)(?:,([0-9]+))?\\) ?:" 1 2 3)
    ;; rustc's second line, which is where the useful path usually is:
    ;;   --> src/main.rs:12:9
    ("-->[ \t]+((?:[A-Za-z]:[\\\\/])?[^ :]+):([0-9]+):([0-9]+)" 1 2 3)
    ;; A Python traceback.
    ("File \"([^\"]+)\", line ([0-9]+)" 1 2 nil))
  "The patterns a line of output names a place by: a list of (REGEXP
FILE-GROUP LINE-GROUP COLUMN-GROUP), the groups numbered as `match-string'
numbers them, COLUMN-GROUP nil for a format with no column. The first that
matches a line decides.")

;; What a line says of itself, apart from where: gcc, clang and MSVC say it
;; after the place, rustc on the line before the place.
(defvar compilation-severity-patterns
  '(;; A line of a chain of includes says where the trouble came in from,
    ;; not what it is. Only such a line, the place and all: Python shows
    ;; "    from x import y" before the place of the frame after.
    ("^(In file included[ \t]+|[ \t]+)from[ \t]+[^ \t].*:[0-9]+[:,]" info nil nil)
    ;; MSVC writes a code after the word, error C2065: ahead of gcc's form,
    ;; which would read its "syntax error: ..." further on as the word.
    ("(^|[ :])(fatal error|error) ([A-Z]+[0-9]+): *(.*)" error 4 3)
    ("(^|[ :])warning ([A-Z]+[0-9]+): *(.*)" warning 3 2)
    ("(^|[ :])(fatal error|error)(\\[([A-Za-z0-9_-]+)\\])?: *(.*)" error 5 4)
    ("(^|[ :])warning(\\[([A-Za-z0-9_-]+)\\])?: *(.*)" warning 4 3)
    ("(^|[ :])note: *(.*)" info 2 nil)
    ("(^|[ :])help: *(.*)" hint 2 nil))
  "How a line of output says how bad it is: a list of (REGEXP SEVERITY
MESSAGE-GROUP CODE-GROUP), SEVERITY one of `error', `warning', `info', `hint',
the groups nil when the format has none. The first that matches decides.")

(define-hook "compile-run-functions"
  "Asked with the command by `compile' called without BUFFER, as C-c c calls
it, until a function answers: one that answers the name of an output has run
the command itself, and `compile' returns that name; when none does, the
command runs in *Shell Output* as usual. A module adds one, as one that gives
each tab a build of its own does. A call with BUFFER does not ask them."
  :arguments '(command)
  :scope 'global)

(defvar compilation-default-severity 'error
  "The severity of a place that no line before it, nor its own, says.")

;; The output of the newest build. Asked from another buffer, so it cannot be
;; read off the screen the way the command can.
(setq compilation--buffer nil)

;; What the builds have reported, kept after their output is closed, until
;; another build is asked for in the same output: a map from the output a
;; build was asked for -- BUFFER, or *Shell Output* -- to a map from a file
;; to its findings, the newest first. The output a build was asked for is in
;; its output's data under compilation--key: a build asked for *Shell Output*
;; while another runs there goes to *Shell Output*<2>, and takes its place.
;; How far an output has been read is in its data too: under
;; compilation--read, the position after the last line read, nil before the
;; first; under compilation--before, the line before it when it named no
;; place.
(setq compilation--found (make-map))
;; At most this many lines a report: a burst of output is read over several,
;; rather than holding up the keys for all of it at once.
(setq compilation--report-lines 500)

;; ---------------------------------------------------------------------------
;; Reading a line as a location
;; ---------------------------------------------------------------------------
;;
;; The thread of a running command writes its output between any two calls made
;; here, and point goes on with the output only from its end. So the lines are
;; read by their number, never by going to them: point put back where it was,
;; the end until more came, would be left behind.

(defun compilation--line (number)
  "The text of line NUMBER of this buffer."
  (buffer-substring (line-column-to-position number 0)
                    ;; A column past the end of its line is the line's end.
                    (line-column-to-position number 1000000000)))

(defun compilation--last-line ()
  "The number of this buffer's last line."
  (car (position-to-line-column (point-max))))

(defun compilation--command-in (line)
  "The command that LINE, the first of an output, says made it, or nil."
  (if (and (> (length line) 2) (string= "$ " (substring line 0 2)))
      (substring line 2)
      nil))

(defun compilation--group (line index)
  "Group INDEX of the last match against LINE, or nil."
  (if (null index) nil (match-string index line)))

(defun compilation--parse (line)
  "(FILE LINE COLUMN) for LINE, COLUMN maybe nil, or nil if it names no place."
  ;; The first pattern to match decides, so the more specific come first.
  (let ((found nil))
    (mapc (lambda (pattern)
            (if (null found)
                (if (string-match (nth 0 pattern) line)
                    (setq found
                          (list (compilation--group line (nth 1 pattern))
                                (compilation--group line (nth 2 pattern))
                                (compilation--group line (nth 3 pattern)))))))
          compilation-patterns)
    found))

(defun compilation--location (number)
  "The place line NUMBER of this buffer names, or nil; the command on the first
line names none."
  (let ((line (compilation--line number)))
    (if (and (= number 1) (compilation--command-in line))
        nil
        (compilation--parse line))))

;; ---------------------------------------------------------------------------
;; Going there
;; ---------------------------------------------------------------------------

(defun compilation--index-here ()
  "Which of this buffer's places the cursor's line names, from 0, or nil."
  (let ((here (line-number-at-point))
        (line 1)
        (count 0))
    (if (null (compilation--location here))
        nil
        (progn
          (while (< line here)
            (if (compilation--location line) (setq count (+ count 1)))
            (setq line (+ line 1)))
          count))))

(defun compilation--visit (preview)
  "Visit the location on this line, keeping focus here when PREVIEW is true."
  (let ((index (compilation--index-here))
        (output (current-buffer)))
    (if (null index)
        (message "No file and line on this line")
        (progn
          (compilation--rebuild output)
          (results-visit index output preview)))))

(defcommand compilation-goto () nil
  "Open this line's location using the shared results policy."
  (compilation--visit nil))

(defcommand compilation-show () nil
  "Show this location while keeping focus in the compilation buffer."
  (compilation--visit t))

;; ---------------------------------------------------------------------------
;; Walking the complaints
;; ---------------------------------------------------------------------------

(defun compilation--step (direction)
  "t after moving to the next line naming a place, DIRECTION 1 or -1, else nil."
  (let ((line (+ (line-number-at-point) direction))
        (limit (compilation--last-line))
        (found nil))
    (while (and (null found) (>= line 1) (<= line limit))
      (if (compilation--location line)
          (setq found t)
          (setq line (+ line direction))))
    (when found (goto-line line))
    found))

(defcommand compilation-next () nil
  "Move to the next line of the output that names a place."
  (if (not (compilation--step 1)) (message "No more")))

(defcommand compilation-previous () nil
  "Move to the previous line of the output that names a place."
  (if (not (compilation--step -1)) (message "No earlier one")))

;; ---------------------------------------------------------------------------
;; Joining the list everything else is walked with
;; ---------------------------------------------------------------------------
;;
;; The built-in walk reads a result set; the output still arrives, so
;; `compilation--rebuild' is its `results-refresh', called before each step.

(defun compilation--entries ()
  "Every place this buffer names, as entries of a result set."
  ;; Offset, text and match left empty; the ninth element is the output's line,
  ;; for the walk's mark.
  (let ((line 1)
        (last (compilation--last-line))
        (entries nil))
    (while (<= line last)
      (let ((location (compilation--location line)))
        (if location
            (setq entries
                  (cons (list "file"
                              (nth 0 location)
                              (if (nth 1 location)
                                  (string-to-number (nth 1 location))
                                  1)
                              (if (nth 2 location)
                                  (- (string-to-number (nth 2 location)) 1)
                                  0)
                              0 "" 0 0
                              line)
                        entries))))
      (setq line (+ line 1)))
    (reverse entries)))

(defun compilation--rebuild (buffer)
  "Attach the places BUFFER names to it, as its result set."
  (with-current-buffer
   buffer
   (lambda ()
     (results-put (or (compilation--command-here) "compilation")
                  buffer
                  (compilation--entries)
                  buffer))))

;; ---------------------------------------------------------------------------
;; Reporting the places as findings
;; ---------------------------------------------------------------------------
;;
;; The output only grows, so each report reads the lines that have come whole
;; since the last, and sets again only the files they name. Each output is
;; read on its own, by a job of its own: two builds running together, in two
;; outputs, both report, and what `compile' says of a file is what all the
;; outputs say of it.

(defun compilation--severity (line)
  "(SEVERITY MESSAGE CODE) for what LINE says of how bad it is, or nil."
  (let ((found nil))
    (mapc (lambda (pattern)
            (if (and (null found) (string-match (nth 0 pattern) line))
                (setq found
                      (list (nth 1 pattern)
                            (compilation--group line (nth 2 pattern))
                            (compilation--group line (nth 3 pattern))))))
          compilation-severity-patterns)
    found))

(defun compilation--trim (text)
  "TEXT without the blanks around it."
  (if (string-match "^[ \t]*(.*?)[ \t\r]*$" text) (match-string 1 text) text))

(defun compilation--finding (location text before)
  "The finding the line TEXT naming LOCATION makes, BEFORE the line above."
  (let ((said (or (compilation--severity text)
                  (and before (compilation--severity before))))
        (line (if (nth 1 location) (string-to-number (nth 1 location)) 1))
        (column (if (nth 2 location) (string-to-number (nth 2 location)) 1)))
    (list :start (cons (max 1 line) (max 0 (- column 1)))
          :severity (if said (nth 0 said) compilation-default-severity)
          :message (or (nth 1 said) (compilation--trim text))
          :code (nth 2 said))))

(defun compilation--key (buffer)
  "What the findings of the build in the output BUFFER are kept under: the
output it was asked for, or BUFFER."
  (or (buffer-get 'compilation--key buffer) buffer))

(defun compilation--publish (file)
  "Say again what `compile' finds in FILE: what every output says of it."
  (let ((all nil))
    (dolist (found (map-values compilation--found))
      (setq all (append (reverse (map-elt found file)) all)))
    (finding-set 'compile file all)))

(defun compilation--merged (found placed)
  "FOUND, a map from a file to its findings, the newest first, with what the
map PLACED holds in the same way in front. The map is built once: inserting
in FOUND at each line would copy all the files it holds for each, and a
build with warnings in thousands of files would pay for them in their
square, report after report."
  (if (= (map-length placed) 0)
      found
      (let ((args nil))
        (dolist (pair (map-pairs found))
          (setq args (cons (cdr pair) (cons (car pair) args))))
        ;; A repeated key keeps its last value: the files placed again come
        ;; after what they had.
        (dolist (pair (map-pairs placed))
          (setq args (cons (append (cdr pair) (map-elt found (car pair)))
                           (cons (car pair) args))))
        (apply 'make-map (reverse args)))))

(defun compilation--report (buffer)
  "t when BUFFER's whole lines are all reported, after reporting some more."
  (with-current-buffer
   buffer
   (lambda ()
     (let* ((end (line-column-to-position (compilation--last-line) 0))
            (from (or (buffer-get 'compilation--read) (point-min)))
            (before (buffer-get 'compilation--before))
            (key (compilation--key buffer))
            (found (or (map-elt compilation--found key) (make-map)))
            (first (= from (point-min)))
            (lines (if (> end from)
                       (split-string (buffer-substring from end) "\n")
                       nil))
            ;; The text ends with a newline, so the last piece is empty.
            (left (min (- (length lines) 1) compilation--report-lines))
            ;; What this report places, by file: at most as many files as
            ;; it reads lines, whatever the build has named so far.
            (placed (make-map)))
       (while (> left 0)
         (let* ((text (car lines))
                (location (if (and first (compilation--command-in text))
                              nil
                              (compilation--parse text))))
           (setq lines (cdr lines))
           (setq left (- left 1))
           (setq first nil)
           (setq from (+ from (length text) 1))
           (if location
               ;; Named from the directory the build ran in: a.c and ./a.c
               ;; are one file, not two whose findings replace each other.
               (let ((file (expand-file-name (nth 0 location))))
                 (setq placed
                       (map-insert placed file
                                    (cons (compilation--finding location text before)
                                          (map-elt placed file))))
                 (setq before nil))
               (setq before text))))
       (buffer-put 'compilation--read from)
       (buffer-put 'compilation--before before)
       (setq compilation--found
             (map-insert compilation--found key
                         (compilation--merged found placed)))
       (dolist (file (map-keys placed))
         (compilation--publish file))
       (>= from end)))))

(define-hook "compilation-finish-functions"
  "Run when a build of `compile' has ended and every place its output names is
reported, with the output's name and how the command ended: (exit CODE),
killed, lost or (error WHY), as shell-command-end-functions gives it."
  :arguments '(buffer status)
  :scope 'global)

(defun compilation--follow (job buffer)
  "Report more of the build in BUFFER; once it is all reported and the build
has ended, stop JOB and run compilation-finish-functions. Stop JOB too when
BUFFER is gone."
  (if (not (member buffer (all-buffer-names)))
      (stop-worker job)
      ;; How it ended, put by `compilation--ended' once the last line is in:
      ;; what is reported after holds all of it.
      (let ((ended (buffer-get 'compilation--ended buffer)))
        (when (and (compilation--report buffer) ended)
          (stop-worker job)
          (buffer-put 'compilation--ended nil buffer)
          (run-hook-with-args "compilation-finish-functions" buffer ended)))))

(defun compilation--ended (buffer status)
  "On shell-command-end-functions: when BUFFER is the output of a build, note
how it ended, STATUS, and report the rest of it now rather than at the next
step of its job."
  (when (and (member buffer (all-buffer-names))
             (buffer-get 'compilation--key buffer))
    (buffer-put 'compilation--ended status buffer)
    (compilation--follow (compilation--job buffer) buffer)))

(add-hook nil "shell-command-end-functions" 'compilation--ended)

(defun compilation--job (buffer)
  "The name of the job that reports the build in BUFFER."
  (concat "compile-findings " (compilation--key buffer)))

(defun compilation--report-anew (buffer)
  "nil, after forgetting what was reported under the key of the output
BUFFER, and making its next report read it from its start; what was reported
under the other keys stays."
  (let* ((key (compilation--key buffer))
         (files (map-keys (or (map-elt compilation--found key) (make-map)))))
    (setq compilation--found (map-delete compilation--found key))
    (dolist (file files)
      (compilation--publish file)))
  (buffer-put 'compilation--read nil buffer)
  (buffer-put 'compilation--before nil buffer)
  nil)

(defun compilation--watch (buffer)
  "Start reporting the findings of the build in the output BUFFER as its
output comes, anew: with a job named after its key, which takes the place of
the one following an earlier build asked for the same output."
  (compilation--report-anew buffer)
  (buffer-put 'compilation--ended nil buffer)
  ;; The job only keeps time; the work is in its ON-PROGRESS, between commands,
  ;; where the output can be the current buffer without taking the place of
  ;; that of a command running.
  (background-call (compilation--job buffer)
                   (fiber (while t (yield '(sleep 250))))
                   (lambda (job) (compilation--follow job buffer))))

;; ---------------------------------------------------------------------------
;; Running it
;; ---------------------------------------------------------------------------

(defun compilation--command-here ()
  "The command this buffer's output came from, read off its first line, or nil."
  (compilation--command-in (compilation--line 1)))

(defun compilation--show (name)
  "Show NAME using the shared results policy, preserving focus."
  (results-display name compilation-window-height nil))

(defcommand compile (command &optional buffer) ("sCompile command: ")
  "Run COMMAND, showing its output as it comes; `next-error' walks the places
it names, and they replace the findings of `compile'. BUFFER names the
output, *Shell Output* unless given; a build is shown again in the buffer of
the same name, as `project-compile' shows each project's in *NAME-compile*.
Without BUFFER, the functions on compile-run-functions are asked first.
Return the name of the output, or nil when the command could not start.

Example:
  (compile \"make -k\" \"*app-compile*\")"
  (or (and (null buffer)
           (run-hook-with-args-until-success "compile-run-functions" command))
      (compilation--run command buffer)))

(defun compilation--run (command buffer)
  "The name of the output COMMAND runs in, BUFFER or *Shell Output*, as
`compile' runs it; nil when it could not start."
  (let ((name (shell-command-start command 'compilation-mode 'compile buffer)))
    (if (null name)
        nil
        (progn
          (setq compilation--buffer name)
          ;; The name asked for, which g asks for again.
          (buffer-put 'compilation-buffer-name buffer name)
          ;; A build starts over in the output it was asked for: what the
          ;; last one asked for there said goes, and the other outputs'
          ;; findings stay. g in BUFFER<2> keeps the key BUFFER had.
          (buffer-put 'compilation--key
                      (or (and buffer
                               (member buffer (all-buffer-names))
                               (buffer-get 'compilation--key buffer))
                          buffer
                          "*Shell Output*")
                      name)
          (compilation--watch name)
          (remove-overlays 'results-here)
          ;; Attached empty now, with its refresher, so that `M-g n' walks
          ;; what has arrived by then.
          (results-put command name nil name)
          (buffer-put 'results-refresh 'compilation--rebuild name)
          (compilation--show name)
          name))))

(defcommand compilation-recompile () nil
  "Run this output's command again, in this output."
  (let ((command (compilation--command-here)))
    (if command
        (compile command (or (buffer-get 'compilation-buffer-name) (current-buffer)))
        (message "This buffer does not say what command it ran"))))

(defun compile-buffer-file (program)
  "Save the current buffer when it has changes, and run PROGRAM on its file,
in the file's directory, as `compile' does: what the Run File entries of the
menus of the languages run. Nothing, after saying so, where the buffer visits
no file.

Example:
  (compile-buffer-file \"python3\")"
  (let ((file (buffer-file-name)))
    (if (null file)
        (message "This buffer visits no file")
        (progn
          (if (buffer-modified-p) (save-buffer))
          (with-directory (file-name-directory file)
                          (lambda ()
                            (compile (concat program " "
                                             (shell-quote-argument file)))))))))

;; ---------------------------------------------------------------------------
;; Keys and faces
;; ---------------------------------------------------------------------------

(define-key nil "C-c c" 'compile)
;; `M-g n' and `M-g p' are bound in common-keymaps.lisp: they walk whatever
;; list was made last, by any producer.

(define-key 'compilation-mode "o" 'compilation-show)
(define-key 'compilation-mode "<space>" 'compilation-show)
(define-key 'compilation-mode "<ret>" 'compilation-goto)
;; A double click on a line chooses it, as Return does: the `mouse' page.
(put 'compilation-mode 'double-click-command 'compilation-goto)
(define-key 'compilation-mode "n" 'compilation-next)
(define-key 'compilation-mode "p" 'compilation-previous)
(define-key 'compilation-mode "g" 'compilation-recompile)
(define-key 'compilation-mode "q" 'results-quit)
;; A compilation is a shell command, and is stopped as one.
(define-key 'compilation-mode "C-c C-k" 'shell-command-kill)

;; The Compile menu, on the bar of an output: the `menus' page.
(menu-bar-add '("Compile" "Show Location") 'compilation-show nil :mode 'compilation-mode)
(menu-bar-add '("Compile" "Go to Place") 'compilation-goto nil :mode 'compilation-mode)
(menu-bar-add '("Compile" "Next Place") 'compilation-next nil :mode 'compilation-mode)
(menu-bar-add '("Compile" "Previous Place") 'compilation-previous nil
              :mode 'compilation-mode)
(menu-bar-add '("Compile" "--run") nil nil :mode 'compilation-mode)
(menu-bar-add '("Compile" "Run Again") 'compilation-recompile nil
              :mode 'compilation-mode)
(menu-bar-add '("Compile" "Stop") 'shell-command-kill nil :mode 'compilation-mode)
(menu-bar-add '("Compile" "New Build...") 'compile nil :mode 'compilation-mode)
(menu-bar-add '("Compile" "--quit") nil nil :mode 'compilation-mode)
(menu-bar-add '("Compile" "Close") 'results-quit nil :mode 'compilation-mode)

;; The exit line, as in `shell-output-mode': a failure should be visible at a
;; glance rather than read.
(add-syntax-rule 'compilation-mode "^--- exited 0 ---$" 'comment)
(add-syntax-rule 'compilation-mode "^--- exited [1-9][0-9]* ---$" 'error)
(add-syntax-rule 'compilation-mode "^--- (killed|could not be waited for).*$" 'error)
(add-syntax-rule 'compilation-mode "^\\$ .*$" 'keyword)

;; The two marks, as backgrounds: the text under them keeps its colours.
(define-face 'results-here nil "bright-black")
(define-face 'results-target nil "bright-black")

(log "compile loaded")
(provide 'compile)
