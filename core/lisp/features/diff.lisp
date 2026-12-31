;;; diff --- what files, buffers and directories have different, and patches
;;; applied one change at a time.
;;;
;;; `diff-mode' is the mode of a patch file: it walks the hunks, marks the
;;; words that changed inside a line, goes to the place in the file, and puts
;;; one hunk, or the lines selected, into the file or takes it out. `diff',
;;; `diff-buffers', `diff-buffer-with-file' and `diff-directories' write such
;;; a text, in `diff-view-mode', of what two files, buffers or directories
;;; have different, and the same keys change either side. User manual: the
;;; `diff' page. Design: `doc/architettura-editor.typ, <mod-diff>`.

(require 'commands)
(require 'debug)

(make-mode 'diff-mode)
(make-mode 'diff-view-mode)
(make-mode 'diff-directories-mode)

(defvar diff-context-lines 3
  "How many unchanged lines a comparison shows around each change. The keys
+ and - change it for the comparison they are typed in.")

(defvar diff-ignore-space nil
  "Which blanks make no difference to a comparison: nil for none of them,
trailing for those at the end of a line, change for those and for how many
there are elsewhere, all for every blank.")

(defvar diff-refine t
  "Whether the words that changed inside the lines are marked as soon as a
diff is shown. `diff-refine-hunk' marks those of one hunk whatever it says.")

(defvar diff-excluded-directories '(".git" ".hg" ".svn")
  "The names of the directories `diff-directories' does not go into.")

(defconst diff--refine-limit 400
  "How many hunks have their words marked as a diff is shown; those further
on are marked as they are reached.")

;; ---------------------------------------------------------------------------
;; Reading a diff
;; ---------------------------------------------------------------------------
;;
;; A diff is read from its buffer, the text being the only truth: one written
;; by hand, cut in the middle or edited is read as it stands. A FILE is
;; (:line :old :new :limit) and a HUNK (:line :limit :file :old-line
;; :old-count :new-line :new-count), where :limit is the line after the last
;; and :file the index of its file. The diff of a merge has :sides, how many
;; old sides there are, each with a column of signs, and :old-line is nil.

(defconst diff--headers
  "^(?:diff |Index: |--- |\\+\\+\\+ |@@+ )"
  "What a line begins with that may head a file or a hunk.")

(defun diff--read-hunk-header (text)
  "Return what TEXT, the header of a hunk, says as a plist, or nil when it is
not one."
  (let ((number (lambda (group)
                  (let ((digits (match-string group text)))
                    (if digits (string-to-number digits) 1)))))
    (cond
     ((string-match "^@@ -([0-9]+)(?:,([0-9]+))? \\+([0-9]+)(?:,([0-9]+))? @@" text)
      (list :old-line (funcall number 1) :old-count (funcall number 2)
            :new-line (funcall number 3) :new-count (funcall number 4)))
     ((string-match "^@@@+ (?:-[0-9,]+ )+\\+([0-9]+)(?:,([0-9]+))? @@@+" text)
      (list :sides (- (string-search " " text) 1) :old-line nil :old-count 0
            :new-line (funcall number 1) :new-count (funcall number 2))))))

(defun diff--from-bytes (bytes)
  "Return the text whose UTF-8 is BYTES, a list of numbers."
  (let ((text ""))
    (while bytes
      (let* ((byte (pop bytes))
             (more (cond ((< byte 192) 0) ((< byte 224) 1) ((< byte 240) 2) (t 3)))
             (code (- byte (nth more '(0 192 224 240)))))
        (dotimes (_ more)
          (setq code (+ (* code 64) (- (or (pop bytes) 128) 128))))
        (setq text (concat text (char-to-string code)))))
    text))

(defun diff--unquote (text)
  "Return the name git writes as TEXT, between quotes when it has a character
that is not ASCII, whose bytes are then in octal."
  (if (not (string-prefix-p "\"" text))
      text
    (let ((name "") (bytes nil) (at 1) (end (length text)))
      (while (< at end)
        (let ((char (substring text at (+ at 1))))
          (cond
           ((equal char "\"") (setq end at))
           ((and (equal char "\\") (string-match "^[0-3][0-7][0-7]" (substring text (+ at 1))))
            (push (+ (* 64 (- (aref text (+ at 1)) 48)) (* 8 (- (aref text (+ at 2)) 48))
                     (- (aref text (+ at 3)) 48))
                  bytes)
            (setq at (+ at 4)))
           (t
            (let ((written (equal char "\\")))
              (when written
                (setq at (+ at 1) char (substring text at (+ at 1)))
                (setq char (or (cdr (assoc char '(("t" . "\t") ("n" . "\n")))) char)))
              (setq name (concat name (diff--from-bytes (reverse bytes)) char)
                    bytes nil at (+ at 1)))))))
      (concat name (diff--from-bytes (reverse bytes))))))

(defun diff--header-name (text)
  "Return the name in TEXT, a line that begins with --- or +++: /dev/null, as
git writes it, for a file that is not there, which other programs say with
the time 0."
  (let ((name (substring text 4)))
    (cond ((string-prefix-p "\"" name) (diff--unquote name))
          ((string-match-p "\t(?:1970-01-01|1969-12-31) [0-9:.]+ [-+][0-9]+$" name) "/dev/null")
          (t (car (split-string name "\t"))))))

(defun diff--heads-file-p (entries hunk)
  "Whether the first of ENTRIES, a --- line, heads a file and is not a line
taken away: a +++ line and a hunk follow it, and HUNK, the one before if any,
does not still want a line of each side, as its header counts them."
  (let ((line (nth 2 (car entries))) (second (nth 1 entries)) (third (nth 2 entries)))
    (and second third
         (= (nth 2 second) (+ line 1)) (string-prefix-p "+++ " (nth 5 second))
         (= (nth 2 third) (+ line 2)) (string-prefix-p "@@ " (nth 5 third))
         (or (null hunk)
             (let ((body (diff--body (plist-put hunk :limit line))))
               (or (<= (nth 2 body) 0) (<= (nth 3 body) 0)))))))

(defun diff--parse ()
  "Read the diff in the current buffer: return (FILES HUNKS), two vectors."
  (let ((entries (nth 1 (let ((case-fold-search nil))
                          (scan-buffer diff--headers t 1000000))))
        (files nil) (hunks nil) (index -1) (file nil) (hunk nil))
    (let ((close-hunk (lambda (line)
                        (when hunk (push (plist-put hunk :limit line) hunks))
                        (setq hunk nil)))
          (close-file (lambda (line)
                        (when file (push (plist-put file :limit line) files))
                        (setq file nil))))
      (let ((begin (lambda (line kind)
                     (funcall close-hunk line)
                     (funcall close-file line)
                     (setq index (+ index 1)
                           file (list :line line :index index :kind kind)))))
        (while entries
          (let* ((entry (car entries)) (line (nth 2 entry)) (text (nth 5 entry))
                 (heading (and file (null (plist-get file :hunk)))))
            (cond
             ((string-prefix-p "@@" text)
              (let ((said (diff--read-hunk-header text)))
                (when said
                  (unless file (funcall begin line 'none))
                  (funcall close-hunk line)
                  (unless (plist-get file :hunk) (setq file (plist-put file :hunk line)))
                  (setq hunk (append (list :line line :file index) said)))))
             ((string-prefix-p "Index: " text) (funcall begin line 'index))
             ((string-prefix-p "diff " text)
              ;; Under an Index: line it is the same file's header.
              (if (and heading (eq (plist-get file :kind) 'index))
                  (setq file (plist-put file :kind 'diff))
                (funcall begin line 'diff)))
             ((and heading (not (plist-get file :new)))
              (setq file (plist-put file (if (string-prefix-p "---" text) :old :new)
                                    (diff--header-name text))))
             ((and (string-prefix-p "--- " text) (diff--heads-file-p entries hunk))
              (funcall begin line 'plain)
              (setq file (plist-put file :old (diff--header-name text)))))
            (setq entries (cdr entries))))
        (let ((end (+ (line-number-at-pos (point-max)) 1)))
          (funcall close-hunk end)
          (funcall close-file end))))
    (list (apply 'vector (reverse files)) (apply 'vector (reverse hunks)))))

(defun diff--contents ()
  "Return (FILES HUNKS) of the diff in the current buffer, read again only
once its text has changed."
  (let ((kept (buffer-get 'diff--contents)) (tick (buffer-modified-tick)))
    (if (and kept (= (car kept) tick))
        (cdr kept)
      (cdr (buffer-put 'diff--contents
                       (cons tick (save-restriction (widen) (diff--parse))))))))

(defun diff--last-at (items line)
  "Return the index of the last of ITEMS, a vector, that begins at LINE or
above it, or nil."
  (let ((low 0) (high (length items)))
    (while (< low high)
      (let ((middle (floor (/ (+ low high) 2))))
        (if (<= (plist-get (aref items middle) :line) line)
            (setq low (+ middle 1))
          (setq high middle))))
    (when (> low 0) (- low 1))))

(defun diff--item-at (which line)
  "Return the file, when WHICH is 0, or the hunk, when it is 1, that LINE is
in, or nil."
  (let* ((items (nth which (diff--contents))) (index (diff--last-at items line)))
    (when (and index (< line (plist-get (aref items index) :limit)))
      (aref items index))))

(defun diff--hunk-at (line)
  "Return the hunk LINE is in, its header included, or nil."
  (diff--item-at 1 line))

(defun diff--file-of (hunk)
  "Return the file HUNK is of."
  (aref (nth 0 (diff--contents)) (plist-get hunk :file)))

(defun diff--hunks (&optional file)
  "Return the hunks of FILE, or of every file, in order."
  (seq-filter (lambda (hunk)
                (or (null file) (= (plist-get hunk :file) (plist-get file :index))))
              (nth 1 (diff--contents))))

(defun diff--line-start (line)
  "Return the position LINE, counted from 1, starts at."
  (line-column-to-position line 0))

(defun diff--body (hunk)
  "Return (ENTRIES END OLD NEW) for HUNK: a list with (SIGN TEXT BARE) for
each line, where SIGN is one of \" \", \"-\" and \"+\" and BARE is t for a line
with no newline; the line after the last; and how many more lines of each
side its header counts. It ends where they do when a mail's signature
follows, and goes on past them for a hunk edited by hand."
  (let* ((from (+ (plist-get hunk :line) 1)) (line from)
         (old (plist-get hunk :old-count)) (new (plist-get hunk :new-count))
         (end (diff--line-start (plist-get hunk :limit)))
         (start (diff--line-start from))
         (text (if (< start end) (buffer-substring start end) ""))
         (sides (plist-get hunk :sides)) (entries nil))
    (unless (equal text "")
      (when sides (setq text (diff--one-column text sides)))
      (catch 'over
        (dolist (row (split-string (if (string-suffix-p "\n" text)
                                       (substring text 0 (- (length text) 1))
                                     text)
                                   "\n"))
          (let ((sign (if (equal row "") "" (substring row 0 1))))
            (cond
             ((equal sign " ")
              (setq old (- old 1) new (- new 1))
              (push (list " " (substring row 1) nil) entries))
             ((equal sign "+")
              (setq new (- new 1))
              (push (list "+" (substring row 1) nil) entries))
             ((equal sign "-")
              (when (and (equal row "-- ") (<= old 0) (<= new 0)) (throw 'over nil))
              (setq old (- old 1))
              (push (list "-" (substring row 1) nil) entries))
             ((and (equal sign "\\") entries)
              (setq entries (cons (list (nth 0 (car entries)) (nth 1 (car entries)) t)
                                  (cdr entries))))
             ;; An editor or a mailer that takes trailing blanks away leaves
             ;; an unchanged empty line with nothing on it.
             ((and (equal sign "") (or (> old 0) (> new 0)))
              (setq old (- old 1) new (- new 1))
              (push (list " " "" nil) entries))
             (t (throw 'over nil))))
          (setq line (+ line 1)))))
    (list (reverse entries) line old new)))

(defun diff--rows (entry)
  "Return how many lines of the diff ENTRY, a line of a hunk, takes: two when
it has no newline, with the note that says so."
  (if (nth 2 entry) 2 1))

(defun diff--above (entries count)
  "Return those of ENTRIES, the lines of a hunk, that take its first COUNT
lines in the diff: on a line's note, not the line it is about."
  (let ((above nil) (rest entries))
    (while (and rest (<= (diff--rows (car rest)) count))
      (setq count (- count (diff--rows (car rest))))
      (push (pop rest) above))
    (reverse above)))

(defun diff--one-column (text sides)
  "Return TEXT, the lines of a hunk of a merge, with one sign before each in
place of SIDES: the line is on the new side unless one of them is -."
  (mapconcat (lambda (row)
               (let ((signs (truncate-string-to-width row sides)))
                 (cond ((equal row "") "")
                       ((string-prefix-p "\\" row) row)
                       (t (concat (cond ((string-search "-" signs) "-")
                                        ((string-search "+" signs) "+")
                                        (t " "))
                                  (substring row (length signs)))))))
             (split-string text "\n") "\n"))

(defun diff--named-in (file)
  "Return (OLD NEW), the names FILE's header gives, for one with no --- and
+++ lines: renamed, emptied or binary."
  (let* ((end (or (plist-get file :hunk) (plist-get file :limit)))
         (header (buffer-substring (diff--line-start (plist-get file :line))
                                   (diff--line-start end)))
         (first (car (split-string header "\n")))
         (named (lambda (pattern)
                  (when (string-match pattern header)
                    (diff--unquote (match-string 1 header)))))
         (old (funcall named "(?m)^(?:rename|copy) from (.*)$"))
         (new (funcall named "(?m)^(?:rename|copy) to (.*)$")))
    (cond
     ((and old new) (list old new))
     ((string-match "^diff --git (\".*\") (\".*\")$" first)
      (let ((second (match-string 2 first)))
        (list (diff--unquote (match-string 1 first)) (diff--unquote second))))
     ((string-prefix-p "diff --git " first)
      ;; The two names are the same but for their first directory, a/ and b/:
      ;; the middle is found from the length, whatever blanks they have.
      (let* ((names (substring first 11)) (half (floor (/ (length names) 2))))
        (list (substring names 0 half) (substring names (+ half 1)))))
     ((string-prefix-p "Index: " first)
      (let ((name (substring first 7))) (list name name)))
     (t (list nil nil)))))

(defun diff--names (file)
  "Return (OLD NEW), the names of FILE on the two sides."
  (if (plist-get file :new)
      (list (plist-get file :old) (plist-get file :new))
    (diff--named-in file)))

;; ---------------------------------------------------------------------------
;; Moving over it
;; ---------------------------------------------------------------------------

(defun diff--goto-item (which count what)
  "Go COUNT files or hunks forward, or backward when it is negative, in the
items WHICH, 0 or 1, of the diff; say there are no more WHAT at either end."
  (let* ((items (nth which (diff--contents)))
         (line (line-number-at-point))
         (here (diff--last-at items line))
         (next (cond ((> count 0) (+ (if here here -1) count))
                     ((null here) -1)
                     ;; From inside one, its own header is the first.
                     ((< (plist-get (aref items here) :line) line) (+ here count 1))
                     (t (+ here count)))))
    (if (or (< next 0) (>= next (length items)))
        (progn (message "No %s %s" (if (> count 0) "more" "earlier") what) nil)
      (goto-line (plist-get (aref items next) :line))
      (when (= which 1) (diff--refine-reached (aref items next)))
      t)))

(defcommand diff-hunk-next (&optional n) ("p")
  "Go to the next hunk of the diff, or N hunks on."
  (diff--goto-item 1 (or n 1) "hunks"))

(defcommand diff-hunk-prev (&optional n) ("p")
  "Go to the header of this hunk, or of the one before when point is on it."
  (diff--goto-item 1 (- (or n 1)) "hunks"))

(defcommand diff-file-next (&optional n) ("p")
  "Go to the next file of the diff, or N files on."
  (diff--goto-item 0 (or n 1) "files"))

(defcommand diff-file-prev (&optional n) ("p")
  "Go to the header of this file, or of the one before when point is on it."
  (diff--goto-item 0 (- (or n 1)) "files"))

;; ---------------------------------------------------------------------------
;; The words that changed
;; ---------------------------------------------------------------------------

(defun diff--runs (entries line)
  "Return the places in ENTRIES, the lines of a hunk from LINE on, where lines
taken away are followed by lines added: a list of (OLD-LINE REMOVED NEW-LINE
ADDED), where each of the two begins in the diff and its text, a list of
lines."
  (let ((runs nil) (removed nil) (added nil) (from line) (to line))
    (let ((close (lambda ()
                   (when (and removed added)
                     (push (list from (reverse removed) to (reverse added)) runs))
                   (setq removed nil added nil))))
      (dolist (entry entries)
        (let ((sign (nth 0 entry)))
          (cond
           ((equal sign "-")
            (when added (funcall close))
            (when (null removed) (setq from line))
            (push (nth 1 entry) removed))
           ((equal sign "+")
            (when removed
              (when (null added) (setq to line))
              (push (nth 1 entry) added)))
           (t (funcall close))))
        (setq line (+ line (diff--rows entry))))
      (funcall close))
    (reverse runs)))

(defun diff--spans (text blocks at)
  "Return where the string TEXT has what BLOCKS say, blocks of words with TEXT
at their index AT: a list of (START END ROW), each inside one line of TEXT,
ROW from 0, and without the blanks at its ends unless a block has no more."
  (let ((spans nil) (row 0) (done 0))
    (dolist (block blocks)
      (let* ((start (nth at block)) (end (nth (+ at 1) block))
             (blank (string-blank-p (substring text start end))))
        (setq row (+ row (length (split-string (substring text done start) "\n")) -1))
        (dolist (piece (split-string (substring text start end) "\n"))
          (let* ((bare (if blank piece (string-trim piece)))
                 (from (if blank start
                         (+ start (- (length piece) (length (string-trim-left piece)))))))
            (unless (equal bare "") (push (list from (+ from (length bare)) row) spans))
            (setq start (+ start (length piece) 1) row (+ row 1))))
        (setq row (- row 1) done end)))
    (reverse spans)))

(defun diff--words (old new space)
  "Return (OLD-SPANS NEW-SPANS), as `diff--spans' gives them: the words of the
strings OLD and NEW the other has not, but for the blanks SPACE says. Nil when
the two have so little in common that nearly every word would be marked."
  (let ((size (+ (length old) (length new))) (changed 0))
    (when (< size 40000)
      (let ((blocks (compare-texts old new 'word :ignore-space space)))
        (dolist (block blocks)
          (setq changed (+ changed (- (nth 1 block) (nth 0 block))
                           (- (nth 3 block) (nth 2 block)))))
        (when (< (* 3 changed) (* 2 size))
          (list (diff--spans old blocks 0) (diff--spans new blocks 2)))))))

(defun diff--mark-words (line spans face)
  "Mark in FACE each of SPANS, as `diff--spans' gives them, in the lines of the
diff from LINE on, one sign before each."
  (let ((start (diff--line-start line)))
    (dolist (span spans)
      (let ((signs (+ start (nth 2 span) 1)))
        (make-overlay (+ signs (nth 0 span)) (+ signs (nth 1 span)) face 5 'diff-refine)))))

(defun diff--refine (hunk)
  "Mark the words that changed inside the lines of HUNK. Lines with little in
common are left as they are: every word of theirs would be marked."
  (let ((from (+ (plist-get hunk :line) 1)))
    (remove-overlays 'diff-refine (diff--line-start from)
                     (diff--line-start (plist-get hunk :limit)))
    (dolist (run (diff--runs (nth 0 (diff--body hunk)) from))
      (let ((words (diff--words (string-join (nth 1 run) "\n") (string-join (nth 3 run) "\n")
                                (diff--space))))
        (diff--mark-words (nth 0 run) (nth 0 words) 'diff-refine-removed)
        (diff--mark-words (nth 2 run) (nth 1 words) 'diff-refine-added)))))

(defun diff--refine-reached (hunk)
  "Mark the words that changed in HUNK, reached by a command, if it is one of
those left out as the diff was shown."
  (when (and diff-refine
             (>= (or (diff--last-at (nth 1 (diff--contents)) (plist-get hunk :line)) 0)
                 diff--refine-limit))
    (diff--refine hunk)))

(defun diff--refine-shown ()
  "Mark the words that changed in the diff of the current buffer, in as many
hunks as `diff--refine-limit' says, when `diff-refine' is on."
  (when diff-refine
    (let* ((hunks (nth 1 (diff--contents))) (count (min diff--refine-limit (length hunks))))
      (dotimes (index count)
        (diff--refine (aref hunks index))))))

(defcommand diff-refine-hunk () nil
  "Mark the words that changed inside the lines of this hunk."
  (let ((hunk (diff--hunk-at (line-number-at-point))))
    (if hunk (diff--refine hunk) (message "No hunk here"))))

;; ---------------------------------------------------------------------------
;; What a hunk is the diff of
;; ---------------------------------------------------------------------------
;;
;; A side of a diff is a TARGET: (file . PATH), (buffer . NAME), (saved .
;; PATH) for a file as it is on disk while its buffer is the other side, (none
;; . WHY) for one that cannot be changed, or (version NAME . READ) for one of
;; the past: READ, given a function, calls it with a buffer that has the text.
;; What changes for a version is the file as it is now. The diffs made here
;; know their sides, kept under diff-sides as an alist from the names in the
;; headers, or a function of one of them; in a patch the names are looked for
;; under the directories it may have been made in.

(defun diff--known-side (name)
  "Return the target NAME, one of the names in the headers of this diff, is
known to be, or nil; (nil . NAME) stands for the side where the file NAME is
not there."
  (let ((sides (buffer-get 'diff-sides)))
    (if (or (null sides) (consp sides)) (cdr (assoc name sides)) (funcall sides name))))

(defun diff--name-choices (name)
  "Return the paths NAME may stand for: without the a/ or b/ git puts first,
whole, and then with one directory after another taken off."
  (let ((parts (split-string name "/")) (choices nil))
    (while parts
      (push (string-join parts "/") choices)
      (setq parts (cdr parts)))
    (setq choices (reverse choices))
    (if (and (cdr choices) (string-match-p "^[abciow]/" name))
        (append (list (nth 1 choices) (nth 0 choices)) (nthcdr 2 choices))
      choices)))

(defun diff--directories ()
  "Return the directories the names of this diff may be under: the one that
answered before, the buffer's own, and the root of its project."
  (let ((found nil))
    (dolist (directory (list (buffer-get 'diff-directory) (buffer-directory)
                             (ignore-errors (project-root (buffer-directory)))))
      (when (and directory (not (member directory found))) (push directory found)))
    (reverse found)))

(defun diff--find-named (names)
  "Return the path of the file one of NAMES stands for, or nil. The directory
it was found under is remembered, for the files after it."
  (let ((directories (diff--directories))
        (choices (mapcar 'diff--name-choices names)))
    (catch 'found
      (dotimes (depth (apply 'max 0 (mapcar 'length choices)))
        (dolist (directory directories)
          (dolist (list choices)
            (let* ((name (nth depth list)) (path (and name (expand-file-name name directory))))
              (when (and path (not (equal name "")) (file-exists-p path)
                         (not (file-directory-p path)))
                (buffer-put 'diff-directory directory)
                (throw 'found path)))))))))

(defun diff--target (file reverse &optional look)
  "Return what the hunks of FILE change: its new side when REVERSE, to take a
change out of it, and otherwise its old one, to put the change in; nil when
the file is not found. With LOOK, what that side is, which may be a version of
the past."
  (let* ((names (diff--names file))
         (order (if reverse (reverse names) names))
         (real (seq-remove (lambda (name) (or (null name) (equal name "/dev/null"))) order))
         ;; The side a file is not on goes by the name it has on the other.
         (known (diff--known-side (if (equal (car order) "/dev/null")
                                      (cons nil (car real))
                                    (car order)))))
    (cond
     ((and known (or look (not (eq (car known) 'version)))) known)
     ((null real) nil)
     (t
      (let ((path (diff--find-named real)))
        (cond
         (path (cons 'file path))
         ;; A file the change makes is not there yet.
         ((equal (car order) "/dev/null")
          (cons 'file (expand-file-name (car (diff--name-choices (car real)))
                                        (car (diff--directories)))))))))))

;; What is done with the file the user names, while it is asked for.
(setq diff--on-answer nil)

(defun diff--answer-file (path)
  "Go on with PATH, the file a name in a patch stands for."
  (let ((then diff--on-answer))
    (setq diff--on-answer nil)
    (when then (funcall then (expand-file-name path)))))

(defun diff--ask-file (file then)
  "Ask which file FILE of the diff is, and call THEN with (file . PATH). The
directory it is under is remembered, for the files after it."
  (let ((buffer (current-buffer))
        (name (car (seq-remove (lambda (name) (or (null name) (equal name "/dev/null")))
                               (reverse (diff--names file))))))
    (setq diff--on-answer
          (lambda (path)
            (with-current-buffer buffer
              (lambda ()
                (dolist (choice (diff--name-choices (or name "")))
                  (when (and (not (equal choice "")) (string-suffix-p (concat "/" choice) path))
                    (buffer-put 'diff-directory
                                (substring path 0 (- (length path) (length choice))))))
                (funcall then (cons 'file path))))))
    (register-command "diff--answer-file" (list (format "fWhich file is %s: " (or name "this"))))
    (call-interactively 'diff--answer-file)))

(defun diff--with-target (file reverse then &optional look)
  "Call THEN with the target of FILE, as `diff--target' finds it with REVERSE
and LOOK, or else as the user answers; not at all for a side that cannot be
changed, which is said."
  (let ((target (diff--target file reverse look)))
    (cond
     ((null target) (diff--ask-file file then))
     ((eq (car target) 'none) (message "%s" (cdr target)))
     ((eq (car target) 'saved)
      (message "Save the buffer to put its changes in %s" (abbreviate-file-name (cdr target))))
     (t (funcall then target)))))

(defun diff--target-name (target)
  "Return the name a message gives TARGET: a file's from the directory of the
current buffer when it is under it."
  (cond
   ((eq (car target) 'version) (nth 1 target))
   ((not (eq (car target) 'file)) (cdr target))
   (t
    (let ((name (file-relative-name (cdr target) (buffer-directory))))
      (if (or (string-prefix-p ".." name) (file-name-absolute-p name))
          (abbreviate-file-name (cdr target))
        name)))))

(defun diff--with-buffer (target then)
  "Call THEN with the name of the buffer that has the text of TARGET, opening
its file without showing it when no buffer visits it."
  (let ((name (diff--target-name target)))
    (cond
     ((eq (car target) 'version) (funcall (cdr (cdr target)) then))
     ((eq (car target) 'buffer)
      (if (member (cdr target) (all-buffer-names))
          (funcall then (cdr target))
        (message "No buffer %s any more" name)))
     ((get-file-buffer (cdr target)) (funcall then (get-file-buffer (cdr target))))
     ((file-exists-p (cdr target))
      (find-file-noselect-async
       (cdr target)
       (lambda (buffer)
         (if buffer (funcall then buffer) (message "%s cannot be read" name)))))
     (t
      ;; A file still to be made only opens in a window: the one beside, which
      ;; is then as it was.
      (let* ((from (selected-window)) (count (count-windows))
             (window (select-window-beside)) (before (window-buffer window))
             (split (> (count-windows) count)))
        (make-directory (file-name-directory (cdr target)) t)
        (find-file-async (cdr target)
                         (lambda (buffer)
                           (if split
                               (delete-window window)
                             (select-window window)
                             (switch-to-buffer before))
                           (select-window from)
                           (when buffer (funcall then buffer)))))))))

;; ---------------------------------------------------------------------------
;; Finding a hunk in a text, and changing it
;; ---------------------------------------------------------------------------

(defun diff--side (entries without)
  "Return the text of ENTRIES but for those whose sign is WITHOUT: the old
side without \"+\", the new one without \"-\"."
  (let ((rows nil) (bare nil))
    (dolist (entry entries)
      (unless (equal (nth 0 entry) without)
        (push (nth 1 entry) rows)
        (setq bare (nth 2 entry))))
    (if rows (concat (string-join (reverse rows) "\n") (if bare "" "\n")) "")))

(defun diff--whole-lines-p (start end)
  "Whether START and END are where lines start and end in the current buffer."
  (and (or (= start (point-min)) (equal (char-before start) 10))
       (or (= end (point-max)) (equal (char-after end) 10))))

(defun diff--search-line (text from back)
  "Return where TEXT, whole lines without the last newline, starts nearest to
FROM going forward, or before it with BACK, or nil."
  (let ((case-fold-search nil))
    (save-excursion
      (goto-char (if back (min (point-max) (+ from (length text))) from))
      (catch 'found
        (while (if back (search-backward text nil t) (search-forward text nil t))
          (let ((start (match-beginning 0)))
            (cond ((diff--whole-lines-p start (match-end 0)) (throw 'found start))
                  (back nil)
                  ((= start (point-max)) (throw 'found nil))
                  (t (goto-char (+ start 1))))))
        nil))))

(defun diff--ends-changed-p (entries)
  "Whether ENTRIES change the newline at the end of the file: the last line of
one side has none, and that of the other does."
  (when (seq-find (lambda (entry) (nth 2 entry)) entries)
    (let ((bare (lambda (without)
                  (nth 2 (car (last (seq-remove (lambda (entry) (equal (nth 0 entry) without))
                                                entries)))))))
      (not (eq (funcall bare "+") (funcall bare "-"))))))

(defun diff--end-fits-p (entries text end)
  "Whether TEXT, one side of ENTRIES, found up to END in the current buffer, is
there with its last newline, or its want of one, when ENTRIES change that."
  (or (not (diff--ends-changed-p entries))
      (if (string-suffix-p "\n" text)
          (equal (char-before end) 10)
        (and (= end (point-max))
             (or (equal text "") (not (equal (char-before end) 10)))))))

(defun diff--find-text (text line after)
  "Return (START . END), where TEXT, whole lines, is in the current buffer
nearest to LINE, and not before the position AFTER; nil when it is nowhere.
Whether its last line has a newline is not looked at."
  (let ((from (max after (diff--line-start line)))
        (needle (if (string-suffix-p "\n" text) (substring text 0 (- (length text) 1)) text)))
    (if (equal text "")
        (cons from from)
      (let* ((down (diff--search-line needle from nil))
             (up (diff--search-line needle from t))
             (up (if (and up (< up after)) nil up))
             (far (lambda (at) (abs (- (line-number-at-pos at) line))))
             (start (cond ((null down) up)
                          ((null up) down)
                          ((< (funcall far up) (funcall far down)) up)
                          (t down))))
        (when start
          (let ((end (+ start (length needle))))
            (cons start (if (and (< end (point-max)) (string-suffix-p "\n" text))
                            (+ end 1)
                          end))))))))

(defun diff--trim (entries fuzz)
  "Return (DROPPED . ENTRIES), ENTRIES without up to FUZZ of the unchanged
lines at each end, and how many went from the first."
  (let ((dropped 0) (last 0) (rest entries))
    (while (and (< dropped fuzz) rest (equal (nth 0 (car rest)) " "))
      (setq rest (cdr rest) dropped (+ dropped 1)))
    (setq rest (reverse rest))
    (while (and (< last fuzz) rest (equal (nth 0 (car rest)) " "))
      (setq rest (cdr rest) last (+ last 1)))
    (cons dropped (reverse rest))))

(defun diff--find-blank-blind (entries text line)
  "Return (START . END), the lines of the current buffer from LINE on that are
TEXT, one side of ENTRIES, but for their blanks, or nil."
  (let* ((count (length (split-string (if (string-suffix-p "\n" text)
                                          (substring text 0 (- (length text) 1))
                                        text)
                                      "\n")))
         (start (diff--line-start line)) (end (diff--line-start (+ line count))))
    (when (and (not (equal text "")) (< start end)
               (null (compare-texts (list (current-buffer) start end) text nil
                                    :ignore-space 'all)))
      (cons start end))))

(defun diff--locate (entries line gone after)
  "Return where the lines of ENTRIES but those signed GONE are in the current
buffer, nearest to LINE and not before the position AFTER, as (START END
ENTRIES FUZZ TEXT): the entries that are there, without those of FUZZ
unchanged lines at each end when they are not, or with FUZZ the symbol blanks
when only the blanks are different; and their text, as the diff has it.
Return nil when they are nowhere."
  (let ((side (diff--side entries gone)) (start (diff--line-start line)) (before nil))
    ;; Where it is said to be, as a rule: looked at without moving point.
    (if (and (>= start after)
             (equal (buffer-substring start (min (point-max) (+ start (length side)))) side)
             (or (equal side "") (string-suffix-p "\n" side)
                 (diff--whole-lines-p start (+ start (length side))))
             (diff--end-fits-p entries side (+ start (length side))))
        (list start (+ start (length side)) entries 0 side)
      (catch 'found
        (dotimes (fuzz 3)
          (let* ((trimmed (diff--trim entries fuzz)) (rest (cdr trimmed)))
            (unless (equal rest before)
              (setq before rest)
              (let* ((text (diff--side rest gone))
                     (place (diff--find-text text (+ line (car trimmed)) after)))
                (when (and place (diff--end-fits-p rest text (cdr place)))
                  (throw 'found (list (car place) (cdr place) rest fuzz text)))))))
        (let ((place (diff--find-blank-blind entries side line)))
          (when (and place (>= (car place) after) (diff--end-fits-p entries side (cdr place)))
            (list (car place) (cdr place) entries 'blanks side)))))))

(defun diff--changed-text (entries gone text side)
  "Return what TEXT, where the lines of ENTRIES but those signed GONE are,
becomes: the lines signed GONE put in, the others signed taken out, and the
unchanged ones as they are there. SIDE is how the diff has TEXT, which may
have other blanks, or no newline at its end where SIDE does."
  (let ((made (diff--side entries (if (equal gone "+") "-" "+"))))
    (if (equal text side)
        made
      (let ((there (split-string (string-remove-suffix "\n" text) "\n")) (rows nil))
        (dolist (entry entries)
          (cond ((equal (nth 0 entry) gone) (push (nth 1 entry) rows))
                (t (when (equal (nth 0 entry) " ") (push (car there) rows))
                   (setq there (cdr there)))))
        (if (null rows)
            ""
          ;; The end is the diff's when it changes it, and otherwise stays.
          (concat (string-join (reverse rows) "\n")
                  (if (string-suffix-p "\n" (if (diff--ends-changed-p entries) made text))
                      "\n"
                    "")))))))

(defun diff-replacements (start end text)
  "Return what `replace-regions' takes to make the text from START to END of
the current buffer TEXT: only the lines that are not the same, so that
point, marks and overlays on the others stay where they are.

Example:
  (replace-regions (diff-replacements (point-min) (point-max) text))"
  (mapcar (lambda (block)
            (list (nth 0 block) (nth 1 block)
                  (substring text (nth 2 block) (nth 3 block))))
          (compare-texts (list (current-buffer) start end) text)))

;; ---------------------------------------------------------------------------
;; Putting changes in, and taking them out
;; ---------------------------------------------------------------------------

(defun diff--only (entries line from to reverse)
  "Return ENTRIES, the lines of a hunk from LINE on, with only the changes on
the lines FROM to TO: an added line left out is not put in, and a removed one
left out stays; with REVERSE, for a change to be taken out, the other way."
  (let ((stays (if reverse "+" "-")) (kept nil))
    (dolist (entry entries)
      (let ((sign (nth 0 entry)) (next (+ line (diff--rows entry))))
        (cond ((or (equal sign " ") (and (> next from) (<= line to))) (push entry kept))
              ((equal sign stays) (push (cons " " (cdr entry)) kept)))
        (setq line next)))
    (reverse kept)))

(defun diff--region-lines ()
  "Return (FROM TO), the first line of the region and its last: one that ends
where a line starts has none of it."
  (let* ((from (line-number-at-pos (region-beginning))) (end (region-end))
         (to (line-number-at-pos end)))
    (list from (if (and (> to from) (= end (diff--line-start to))) (- to 1) to))))

(defun diff--chosen ()
  "Return (HUNKS FROM TO), what a command that changes something is about:
the hunk point is in; every hunk of the file when it is on the file's header;
and with a region, the lines of the hunk it is inside, FROM to TO, or all the
hunks it touches when it touches more than one."
  (let* ((hunks (diff--hunks))
         (line (line-number-at-point)))
    (if (use-region-p)
        (let* ((lines (diff--region-lines)) (from (nth 0 lines)) (to (nth 1 lines))
               (touched (seq-filter (lambda (hunk) (and (<= (plist-get hunk :line) to)
                                                        (> (plist-get hunk :limit) from)))
                                    hunks)))
          (if (cdr touched) (list touched nil nil) (list touched from to)))
      (let ((hunk (diff--hunk-at line)) (file (diff--item-at 0 line)))
        (list (cond (hunk (list hunk)) (file (diff--hunks file))) nil nil)))))

(defconst diff--signature (char-to-string 65279)
  "What a file whose coding is utf-8-with-signature begins with.")

(defun diff--as-here (hunk entries)
  "Return ENTRIES, the lines of HUNK, as they are in the current buffer. Those of
a patch have what a buffer does not: the CR of a file whose lines all end with
CR LF, and the signature a file may begin with."
  (let ((returns (and entries (string-suffix-p "\r" (nth 1 (car entries)))
                      (null (nth 1 (scan-buffer "\r$" t 1)))))
        (signed (and (<= (min (or (plist-get hunk :old-line) 1) (or (plist-get hunk :new-line) 1))
                         1)
                     (not (equal (char-after (point-min)) 65279))
                     (seq-find (lambda (entry) (string-prefix-p diff--signature (nth 1 entry)))
                               entries))))
    (if (not (or returns signed))
        entries
      (mapcar (lambda (entry)
                (let* ((text (nth 1 entry))
                       (text (if returns (string-remove-suffix "\r" text) text))
                       (text (if signed (string-remove-prefix diff--signature text) text)))
                  (cons (nth 0 entry) (cons text (nthcdr 2 entry)))))
              entries))))

(defun diff--plan (hunks from to reverse)
  "Return what putting HUNKS into the current buffer comes to, or taking them
out of it with REVERSE, only the lines FROM to TO when given: (t REPLACEMENTS
PLACE NOTES), what `replace-regions' takes, where the last change is and what
is to be said, or (nil HUNK) with the one that is not there. Each of HUNKS is
as `diff--entries' gives it."
  (let ((gone (if reverse "-" "+")) (after (point-min)) (shift 0)
        (regions nil) (place nil) (notes nil))
    (catch 'missing
      (dolist (pair hunks)
        (let* ((hunk (car pair)) (entries (diff--as-here hunk (cdr pair)))
               (line (+ shift (if reverse
                                  (diff--begins hunk :new-line :new-count)
                                (diff--begins hunk :old-line :old-count))))
               (chosen (if from
                           (diff--only entries (+ (plist-get hunk :line) 1) from to reverse)
                         entries))
               (found (diff--locate chosen line gone after)))
          (unless found (throw 'missing (list nil hunk)))
          (let* ((start (nth 0 found)) (end (nth 1 found)) (fuzz (nth 3 found))
                 (at (- (line-number-at-pos start)
                        (if (numberp fuzz) (car (diff--trim chosen fuzz)) 0))))
            (unless (= at line)
              (push (format "%d line%s %s" (abs (- at line)) (if (= (abs (- at line)) 1) "" "s")
                            (if (> at line) "down" "up"))
                    notes))
            (cond ((eq fuzz 'blanks) (push "other blanks" notes))
                  ((> fuzz 0) (push (format "fuzz %d" fuzz) notes)))
            (setq shift (+ shift (- at line)) after end)
            (let ((these (diff-replacements
                          start end (diff--changed-text (nth 2 found) gone
                                                        (buffer-substring start end)
                                                        (nth 4 found)))))
              (when these (setq place (caar these)))
              (push these regions)))))
      (list t (apply 'append (reverse regions)) place (reverse notes)))))

(defun diff--entries (hunks)
  "Return HUNKS each with its lines, (HUNK . ENTRIES), as the diff in the
current buffer has them."
  (mapcar (lambda (hunk) (cons hunk (nth 0 (diff--body hunk)))) hunks))

(defun diff--by-file (hunks)
  "Return HUNKS in groups, those of each file together, in order."
  (let ((groups nil) (group nil))
    (dolist (hunk hunks)
      (when (and group (not (= (plist-get (car group) :file) (plist-get hunk :file))))
        (push (reverse group) groups)
        (setq group nil))
      (push hunk group))
    (when group (push (reverse group) groups))
    (reverse groups)))

(defun diff--gather (groups reverse then)
  "Call THEN with a list of (TARGET BUFFER . PAIRS) for GROUPS of hunks, each
of one file, once every file is open; PAIRS is what `diff--entries' gives."
  (let ((diff (current-buffer)) (gathered nil))
    (let ((step nil))
      (setq step
            (lambda ()
              (if (null groups)
                  (funcall then (reverse gathered))
                (let ((group (pop groups)))
                  (with-current-buffer diff
                    (lambda ()
                      (let ((pairs (diff--entries group)))
                        (diff--with-target
                         (diff--file-of (car group)) reverse
                         (lambda (target)
                           (diff--with-buffer
                            target
                            (lambda (buffer)
                              (push (cons target (cons buffer pairs)) gathered)
                              (funcall step))))))))))))
      (funcall step))))

(defun diff--change (hunks from to reverse)
  "Put HUNKS of the diff in the current buffer into the files they are about,
or take them out with REVERSE, only the lines FROM to TO when given: all of
them, or none when one is not where it should be."
  (let ((diff (current-buffer)) (window (selected-window)))
    (cond
     ((null hunks) (message "No hunk here"))
     ((seq-find (lambda (hunk) (null (plist-get hunk :old-line))) hunks)
      (message "The diff of a merge has more than one old side: change the file itself"))
     (t
      (diff--gather
       (diff--by-file hunks) reverse
       (lambda (gathered)
         (let ((plans nil) (missing nil))
           (dolist (one gathered)
             (unless missing
               (let ((plan (with-current-buffer (nth 1 one)
                             (lambda ()
                               (save-restriction
                                 (widen)
                                 (diff--plan (nthcdr 2 one) from to reverse))))))
                 (if (car plan)
                     (push (cons one (cdr plan)) plans)
                   (setq missing (cons (nth 1 plan) one))))))
           (when (equal (window-buffer window) diff) (select-window window))
           (if missing
               (with-current-buffer diff
                 (lambda () (diff--not-there (car missing) (cdr missing) hunks from to reverse)))
             (diff--change-all diff (reverse plans) hunks from to reverse)))))))))

(defun diff--not-there (hunk one hunks from to reverse)
  "Say that HUNK is not in the text of ONE, (TARGET BUFFER . PAIRS), so that
none of HUNKS was changed; offer to do the opposite when that is what the
text has, for a hunk by itself."
  (let* ((name (diff--target-name (car one)))
         (other (with-current-buffer (nth 1 one)
                  (lambda ()
                    (save-restriction
                      (widen)
                      (car (diff--plan (list (assoc hunk (nthcdr 2 one)))
                                       from to (not reverse)))))))
         (diff (current-buffer)))
    (goto-line (plist-get hunk :line))
    (cond
     ((and other (null (cdr hunks)))
      (y-or-n (format (if reverse "%s does not have this change: put it in?"
                        "%s has this change already: take it out?")
                      name)
              (lambda ()
                (with-current-buffer diff
                  (lambda () (diff--change hunks from to (not reverse)))))
              nil))
     (other (message (if reverse "%s does not have this change: nothing was changed"
                       "%s has this change already: nothing was changed")
                     name))
     (t (message "%s does not have these lines as the diff does: nothing was changed" name)))))

(defun diff--change-all (diff plans hunks from to reverse)
  "Make the changes of PLANS, a list of ((TARGET BUFFER . PAIRS) . PLAN), show
the last, and bring the buffer DIFF up to date; none of them when one of the
buffers cannot be changed."
  (let ((refused (seq-find (lambda (one)
                             (with-current-buffer (nth 1 (car one)) 'buffer-read-only-p))
                           plans))
        (last nil) (emptied nil))
    (if refused
        (message "%s is read-only: nothing was changed" (nth 1 (car refused)))
      (dolist (one plans)
        (let* ((target (nth 0 (car one))) (buffer (nth 1 (car one))) (plan (cdr one)))
          (with-current-buffer buffer
            (lambda ()
              (save-restriction
                (widen)
                (replace-regions (nth 0 plan))
                (when (nth 1 plan) (goto-char (nth 1 plan)))
                (setq last (list target buffer (nth 2 plan)))
                (when (= (point-max) (point-min)) (push target emptied)))))))
      (with-current-buffer diff
        (lambda () (deactivate-mark) (diff--show-changed (nth 1 last))))
      (message "%s %s %s%s; not saved yet"
               (cond (from "Lines")
                     ((cdr hunks) (format "%d hunks" (length hunks)))
                     (t "Hunk"))
               (if reverse "taken out of" "put in")
               (if (cdr plans)
                   (format "%d files" (length plans))
                 (with-current-buffer diff (lambda () (diff--target-name (nth 0 last)))))
               (if (nth 2 last) (concat " (" (string-join (nth 2 last) ", ") ")") ""))
      (with-current-buffer diff (lambda () (diff--after-change hunks from)))
      (diff--offer-deletion diff emptied hunks reverse))))

(defun diff--show-changed (buffer)
  "Show BUFFER, whose text has just changed, beside this window, point in the
middle, without going there; from a comparison, which shows by itself what
changed, only if a window has it already."
  (let ((window (selected-window)))
    (when (or (not (buffer-get 'diff-refresh))
              (seq-find (lambda (one) (equal (window-buffer one) buffer)) (window-list)))
      (display-buffer-beside buffer t)
      (recenter 0.5)
      (select-window window))))

(defun diff--after-change (hunks from)
  "Bring the diff in the current buffer up to date after HUNKS were put in or
taken out: a comparison is made again, and in a patch point goes on to the
next hunk, unless FROM says that only some lines were."
  (let ((refresh (buffer-get 'diff-refresh)))
    (cond (refresh (funcall refresh))
          (from nil)
          (t
           (let* ((items (nth 1 (diff--contents)))
                  (next (diff--last-at items (plist-get (car (last hunks)) :line))))
             (when (and next (< (+ next 1) (length items)))
               (goto-line (plist-get (aref items (+ next 1)) :line))))))))

(defun diff--offer-deletion (diff emptied hunks reverse)
  "Offer to delete each of EMPTIED, the targets with no text left, that HUNKS
say is not there on the other side."
  (dolist (target emptied)
    (let ((gone (with-current-buffer diff
                  (lambda ()
                    (seq-find (lambda (hunk)
                                (equal (nth (if reverse 0 1) (diff--names (diff--file-of hunk)))
                                       "/dev/null"))
                              hunks)))))
      (when (and gone (eq (car target) 'file) (file-exists-p (cdr target)))
        (y-or-n (format "Delete %s, which has nothing left in it?" (diff--target-name target))
                (lambda ()
                  (when (delete-file (cdr target))
                    (let ((buffer (get-file-buffer (cdr target))))
                      (when buffer
                        (with-current-buffer buffer (lambda () (set-buffer-modified-p nil)))
                        (kill-buffer buffer)))
                    (message "Deleted %s" (diff--target-name target))))
                nil)))))

(defcommand diff-apply-hunk (&optional reverse) ("P")
  "Put this hunk's change into the file it is about, wherever its lines are
now, and show the file, changed and not saved. With a region inside the hunk,
only the changes on its lines; on a file's header, or with a region over more
than one hunk, all those hunks, or none when one is not in the file. With
REVERSE, C-u, take the change out instead, as `diff-revert-hunk'."
  (let ((chosen (diff--chosen)))
    (diff--change (nth 0 chosen) (nth 1 chosen) (nth 2 chosen) reverse)))

(defcommand diff-revert-hunk () nil
  "Take this hunk's change out of the file it is about: what
`diff-apply-hunk' puts in, for the same hunks or lines."
  (diff-apply-hunk t))

(defcommand diff-apply-buffer (&optional reverse) ("P")
  "Put every change of the diff into the files it is about, or none when one
of its hunks is not where it should be. With REVERSE, C-u, take them all
out. The files are left open and not saved."
  (diff--change (diff--hunks) nil nil reverse))

(defcommand diff-test-hunk (&optional reverse) ("P")
  "Say whether this hunk's change can be put into its file, and where, or
taken out of it with REVERSE, C-u, without changing anything."
  (let ((chosen (diff--chosen)))
    (if (null (nth 0 chosen))
        (message "No hunk here")
      (diff--gather
       (diff--by-file (nth 0 chosen)) reverse
       (lambda (gathered)
         (dolist (one gathered)
           (let ((plan (with-current-buffer (nth 1 one)
                         (lambda ()
                           (save-restriction
                             (widen)
                             (diff--plan (nthcdr 2 one) (nth 1 chosen) (nth 2 chosen)
                                         reverse)))))
                 (name (diff--target-name (nth 0 one))))
             (if (null (car plan))
                 (message "%s does not have these lines as the diff does" name)
               (message "%s %s%s" (if reverse "Can be taken out of" "Can be put in") name
                        (if (nth 3 plan)
                            (concat " (" (string-join (nth 3 plan) ", ") ")")
                          ""))))))))))

;; ---------------------------------------------------------------------------
;; Going to the file
;; ---------------------------------------------------------------------------

(defun diff--place (hunk line new)
  "Return (ENTRIES . OFFSET) for LINE of the diff, in HUNK: its lines, and how
many of the side NEW come before that one."
  (let ((entries (nth 0 (diff--body hunk)))
        (index (max 0 (- line (plist-get hunk :line) 1))))
    (cons entries (diff--count (diff--above entries index) (if new "-" "+")))))

(defun diff--shown-p (file new)
  "Whether the side NEW of FILE has something to go to: not one where the file
is not there, nor one that is only read."
  (let ((name (nth (if new 1 0) (diff--names file))))
    (not (or (equal name "/dev/null")
             (memq (car (diff--known-side name)) '(saved none))))))

(defun diff--visit (other select)
  "Show the place in the file that point's line is about, on the new side but
for a line taken away, or the other way round with OTHER, and go there when
SELECT."
  (let* ((line (line-number-at-point)) (column (max 0 (- (current-column) 1)))
         (hunk (diff--hunk-at line)) (file (diff--item-at 0 line)))
    (if (null file)
        (message "No file here")
      (let* ((removed (and hunk (equal (char-after (diff--line-start line)) 45)))
             (new (if other removed (not removed)))
             (new (if (and (not (diff--shown-p file new)) (diff--shown-p file (not new)))
                      (not new)
                    new))
             (place (when hunk (diff--place hunk line new)))
             (window (selected-window)))
        (diff--with-target
         file new
         (lambda (target)
           (diff--with-buffer
            target
            (lambda (buffer)
              (when (display-buffer-beside buffer t)
                (widen)
                (goto-char (if place
                               (diff--source-position hunk place new column)
                             (point-min)))
                (recenter 0.5)
                (unless select (select-window window))))))
         t)))))

(defun diff--source-position (hunk place new column)
  "Return where the line PLACE names is in the current buffer, at COLUMN: in
HUNK as it is found there, on the side NEW or on the other when only that is
there, or else where its header says."
  (let* ((entries (diff--as-here hunk (car place))) (offset (cdr place))
         (said (plist-get hunk (if new :new-line :old-line)))
         (found (or (diff--locate entries (or said 1) (if new "-" "+") (point-min))
                    (diff--locate entries (or said 1) (if new "+" "-") (point-min))))
         (first (if (and found (numberp (nth 3 found)))
                    (- (line-number-at-pos (nth 0 found))
                       (car (diff--trim entries (nth 3 found))))
                  (or said 1))))
    (line-column-to-position (+ first offset) column)))

(defcommand diff-goto-source (&optional other) ("P")
  "Go to the place in the file that this line of the diff is about, in the
window beside: the new side, or the old one for a line taken away. With
OTHER, C-u, the other side."
  (diff--visit other t))

(defcommand diff-show-source (&optional other) ("P")
  "Show the place in the file that this line of the diff is about in the
window beside, as `diff-goto-source', and stay here."
  (diff--visit other nil))

;; ---------------------------------------------------------------------------
;; Changing the diff itself
;; ---------------------------------------------------------------------------

(defun diff--edit (function)
  "Call FUNCTION, which edits the diff in the current buffer, read-only or
not, and leave it as it was. A view with diff-fixed knows its lines by their
numbers, and is not edited, which is said."
  (let ((locked (buffer-read-only-p)))
    (if (buffer-get 'diff-fixed)
        (message "This diff is not to be edited: C-x C-w writes it to a file that is")
      (set-buffer-read-only nil)
      (unwind-protect (funcall function)
        (when locked
          (set-buffer-modified-p nil)
          (set-buffer-read-only t))))))

(defun diff--delete-lines (from to)
  "Delete the lines FROM up to TO, which stays."
  (delete-region (diff--line-start from) (diff--line-start to)))

(defcommand diff-hunk-kill () nil
  "Take this hunk out of the diff, not out of the file, and its file's header
too when it was the last."
  (let ((hunk (diff--hunk-at (line-number-at-point))))
    (if (null hunk)
        (message "No hunk here")
      (let* ((file (diff--file-of hunk)) (alone (null (cdr (diff--hunks file)))))
        (diff--edit
         (lambda ()
           (if alone
               (diff--delete-lines (plist-get file :line) (plist-get file :limit))
             (diff--delete-lines (plist-get hunk :line) (nth 1 (diff--body hunk))))))))))

(defcommand diff-file-kill () nil
  "Take this file out of the diff, with all its hunks; the file itself is not
touched."
  (let ((file (diff--item-at 0 (line-number-at-point))))
    (if (null file)
        (message "No file here")
      (diff--edit
       (lambda () (diff--delete-lines (plist-get file :line) (plist-get file :limit)))))))

(defun diff--range (line count)
  "Return LINE and COUNT as the header of a hunk writes them."
  (if (= count 1) (number-to-string line) (format "%d,%d" line count)))

(defun diff--begins (hunk line count)
  "Return the line the side of HUNK whose LINE and COUNT are kept under those
names begins at: with no lines there, its header names the one before."
  (+ (plist-get hunk line) (if (= (plist-get hunk count) 0) 1 0)))

(defun diff--named (line count)
  "Return the line a header names for COUNT lines from LINE on: the one before
when there are none."
  (if (= count 0) (- line 1) line))

(defun diff--ranges (old-line old-count new-line new-count)
  "Return the header of a hunk of OLD-COUNT lines from OLD-LINE on, which are
NEW-COUNT from NEW-LINE on in the new file."
  (format "@@ -%s +%s @@" (diff--range old-line old-count) (diff--range new-line new-count)))

(defun diff--ranges-region (hunk old-line old-count new-line new-count)
  "Return what `replace-regions' takes to have the header of HUNK say OLD-LINE,
OLD-COUNT, NEW-LINE and NEW-COUNT, and stay as it is after them."
  (let* ((start (diff--line-start (plist-get hunk :line)))
         (header (buffer-substring start (diff--line-start (+ (plist-get hunk :line) 1)))))
    (string-match "^@@.*?@@" header)
    (list start (+ start (match-end 0))
          (diff--ranges old-line old-count new-line new-count))))

(defun diff--count (entries without)
  "Return how many of ENTRIES are on the side without the sign WITHOUT."
  (seq-count (lambda (entry) (not (equal (nth 0 entry) without))) entries))

(defcommand diff-split-hunk () nil
  "Split this hunk in two at point's line, which becomes the first of the
second, for each to be put in, taken out or killed by itself."
  (let* ((line (line-number-at-point)) (hunk (diff--hunk-at line)))
    (if (or (null hunk) (null (plist-get hunk :old-line))
            (<= line (+ (plist-get hunk :line) 1))
            (>= line (nth 1 (diff--body hunk)))
            ;; The note under a line with no newline stays with it.
            (equal (char-after (diff--line-start line)) 92))
        (message "Put point on a line inside a hunk, after its first")
      (let* ((entries (nth 0 (diff--body hunk)))
             (first (diff--above entries (- line (plist-get hunk :line) 1)))
             (second (nthcdr (length first) entries))
             (old (diff--count first "+")) (new (diff--count first "-"))
             (old-after (diff--count second "+")) (new-after (diff--count second "-"))
             (old-line (diff--begins hunk :old-line :old-count))
             (new-line (diff--begins hunk :new-line :new-count))
             (at (diff--line-start line)))
        (diff--edit
         (lambda ()
           (replace-regions
            (list (diff--ranges-region hunk (diff--named old-line old) old
                                       (diff--named new-line new) new)
                  (list at at
                        (concat (diff--ranges (diff--named (+ old-line old) old-after)
                                              old-after
                                              (diff--named (+ new-line new) new-after)
                                              new-after)
                                "\n"))))))
        (goto-line (+ line 1))))))

(defun diff--reversed-body (entries)
  "Return the text of ENTRIES, the lines of a hunk, with what was added taken
away and the other way round, the lines taken away first."
  (let ((text nil) (added nil) (removed nil))
    (let* ((row (lambda (sign entry)
                  (concat sign (nth 1 entry) "\n"
                          (if (nth 2 entry) "\\ No newline at end of file\n" ""))))
           (close (lambda ()
                    (setq text (append added (append removed text)) added nil removed nil))))
      (dolist (entry entries)
        (cond ((equal (nth 0 entry) "-") (push (funcall row "+" entry) added))
              ((equal (nth 0 entry) "+") (push (funcall row "-" entry) removed))
              (t (funcall close) (push (funcall row " " entry) text))))
      (funcall close))
    (apply 'concat (reverse text))))

(defun diff--reversed-header (text)
  "Return TEXT, a line of a file's header, for the diff the other way round."
  (cond
   ((string-prefix-p "--- " text) (concat "+++ " (substring text 4)))
   ((string-prefix-p "+++ " text) (concat "--- " (substring text 4)))
   ((string-match "^index ([0-9a-f]+)\\.\\.([0-9a-f]+)(.*)$" text)
    (let ((from (match-string 1 text)) (to (match-string 2 text)))
      (concat "index " to ".." from (or (match-string 3 text) ""))))
   (t
    (let ((found (seq-find (lambda (pair) (string-prefix-p (car pair) text))
                           '(("new file mode " . "deleted file mode ")
                             ("deleted file mode " . "new file mode ")
                             ("old mode " . "new mode ") ("new mode " . "old mode ")
                             ("rename from " . "rename to ") ("rename to " . "rename from ")
                             ("copy from " . "copy to ") ("copy to " . "copy from ")))))
      (if found
          (concat (cdr found) (substring text (length (car found))))
        text)))))

(defcommand diff-reverse-direction () nil
  "Turn the diff the other way round, from the new side to the old one: what
was added is taken away, and what was taken away is added."
  (let ((files (mapcar 'identity (nth 0 (diff--contents))))
        (hunks (diff--hunks))
        (line (line-number-at-point)) (regions nil))
    (if (seq-find (lambda (hunk) (null (plist-get hunk :old-line))) hunks)
        (message "The diff of a merge has more than one old side")
      (dolist (file files)
        (let* ((start (diff--line-start (plist-get file :line)))
               (end (diff--line-start (or (plist-get file :hunk) (plist-get file :limit))))
               (rows (mapcar 'diff--reversed-header
                             (split-string (buffer-substring start end) "\n")))
               ;; The two names in their order again.
               (old (seq-find (lambda (row) (string-prefix-p "+++ " row)) rows))
               (new (seq-find (lambda (row) (string-prefix-p "--- " row)) rows)))
          (when (and old new)
            (setq rows (mapcar (lambda (row) (cond ((equal row old) new) ((equal row new) old)
                                                   (t row)))
                               rows)))
          (push (list start end (string-join rows "\n")) regions)))
      (dolist (hunk hunks)
        (let* ((body (diff--body hunk))
               (line (plist-get hunk :line))
               (start (diff--line-start line))
               (header (car (split-string
                             (buffer-substring start (diff--line-start (+ line 1))) "\n")))
               (tail (progn (string-match "^@@.*?@@(.*)$" header) (match-string 1 header))))
          (push (list start (diff--line-start (nth 1 body))
                      (concat (diff--ranges (plist-get hunk :new-line) (plist-get hunk :new-count)
                                            (plist-get hunk :old-line) (plist-get hunk :old-count))
                              tail "\n"
                              (diff--reversed-body (nth 0 body))))
                regions)))
      (diff--edit (lambda () (replace-regions regions)))
      (goto-line line)
      (diff--refine-shown))))

(defcommand diff-ignore-whitespace-hunk () nil
  "Compare the two sides of this hunk again, taking no account of blanks:
what is left is what changes besides them."
  (let ((hunk (diff--hunk-at (line-number-at-point))))
    (if (or (null hunk) (null (plist-get hunk :old-line)))
        (message "No hunk here")
      (let* ((body (diff--body hunk))
             (text (diff--with-texts
                    (diff--side (nth 0 body) "+") (diff--side (nth 0 body) "-")
                    (lambda (old new)
                      (diff--hunks-text old new 1000000 'all
                                        (- (plist-get hunk :old-line) 1)
                                        (- (plist-get hunk :new-line) 1))))))
        (if (null text)
            (message "Only blanks are different in this hunk")
          (diff--edit
           (lambda ()
             (replace-regions (list (list (diff--line-start (plist-get hunk :line))
                                          (diff--line-start (nth 1 body))
                                          text)))))
          (diff--refine (diff--hunk-at (plist-get hunk :line))))))))

;; ---------------------------------------------------------------------------
;; Writing a diff
;; ---------------------------------------------------------------------------

(defun diff--write-lines (source line count sign)
  "Write at the end of the current buffer COUNT lines of the buffer SOURCE from
LINE on, as a diff has them: with SIGN before each, and a note after a last
one with no newline."
  (when (> count 0)
    (let* ((start (point-max)) (first (line-number-at-pos start)))
      (goto-char start)
      (insert (with-current-buffer source
                (lambda ()
                  (buffer-substring (diff--line-start line) (diff--line-start (+ line count))))))
      (let ((bare (not (equal (char-before (point-max)) 10))))
        (when bare (insert "\n"))
        ;; A block of no width at the margin: SIGN goes in front of each line.
        (set-mark start)
        (goto-char (diff--line-start (+ first count -1)))
        (string-rectangle sign)
        (goto-char (point-max))
        (when bare (insert "\\ No newline at end of file\n"))))))

(defun diff--groups (blocks context)
  "Return BLOCKS, as `compare-texts' gives them, in groups: those with no more
than twice CONTEXT lines between them, which share a hunk, together."
  (let ((groups nil) (group nil) (end 0))
    (dolist (block blocks)
      (when (and group (> (- (nth 4 block) end) (* 2 context)))
        (push (reverse group) groups)
        (setq group nil))
      (push block group)
      (setq end (+ (nth 4 block) (nth 5 block))))
    (when group (push (reverse group) groups))
    (reverse groups)))

(defun diff--write-hunk (old new total group context down-old down-new heading)
  "Write at the end of the current buffer the hunk that shows GROUP, blocks by
which the buffer NEW, of TOTAL lines, differs from OLD, with CONTEXT lines
around them. Its header counts the lines from DOWN-OLD and DOWN-NEW lines
further down, and ends with what HEADING returns for the first line."
  (let* ((head (car group)) (tail (car (last group)))
         (before (min context (- (nth 6 head) 1)))
         (first-old (- (nth 4 head) before)) (first-new (- (nth 6 head) before))
         (rest (+ (nth 6 tail) (nth 7 tail)))
         (after (max 0 (min context (- (+ total 1) rest))))
         (count-old (- (+ (nth 4 tail) (nth 5 tail) after) first-old))
         (count-new (- (+ rest after) first-new))
         (at first-new))
    (goto-char (point-max))
    (insert (diff--ranges (diff--named (+ down-old first-old) count-old) count-old
                          (diff--named (+ down-new first-new) count-new) count-new)
            (funcall heading first-new) "\n")
    (dolist (block group)
      (diff--write-lines new at (- (nth 6 block) at) " ")
      (diff--write-lines old (nth 4 block) (nth 5 block) "-")
      (diff--write-lines new (nth 6 block) (nth 7 block) "+")
      (setq at (+ (nth 6 block) (nth 7 block))))
    (diff--write-lines new at after " ")))

(defun diff--hunks-text (old new context space down-old down-new)
  "Return the hunks by which the text of the buffer NEW differs from OLD's,
or nil when they are the same but for the blanks SPACE says: see
`diff--write-hunk'."
  (let ((made nil) (out " *diff-text*"))
    (with-current-buffer old
      (lambda ()
        (save-restriction
          (widen)
          (with-current-buffer new
            (lambda ()
              (save-restriction
                (widen)
                (let ((blocks (compare-texts (list old) (list new) nil :ignore-space space))
                      (total (count-lines (point-min) (point-max)))
                      (heading (diff--headings)))
                  (when blocks
                    (unwind-protect
                        (setq made
                              (with-current-buffer (diff--fill out "")
                                (lambda ()
                                  (dolist (group (diff--groups blocks context))
                                    (diff--write-hunk old new total group context
                                                      down-old down-new heading))
                                  (buffer-substring (point-min) (point-max)))))
                      (kill-buffer out))))))))))
    made))

(defun diff--headings ()
  "Return a function that says, for a line of the current buffer after those
asked before, what a hunk that starts there is in: the last line above that
begins at the margin with a letter, a function as a rule, after a blank, or
\"\". They are looked for once, for every hunk."
  (let ((left (nth 1 (scan-buffer "^[A-Za-z_$(]" t 1000000))) (last ""))
    (lambda (line)
      (while (and left (< (nth 2 (car left)) line))
        (setq last (nth 5 (car left)) left (cdr left)))
      (if (equal last "")
          ""
        (concat " " (truncate-string-to-width (string-trim-right last) 60))))))

(defun diff--binary-p (buffer)
  "Whether BUFFER holds the text of a binary file: one with a NUL."
  (with-current-buffer buffer
    (lambda ()
      (save-excursion
        (save-restriction
          (widen)
          (goto-char (point-min))
          (search-forward (char-to-string 0) nil t))))))

(defun diff--name-written (name)
  "Return NAME as the header of a diff has it: with a tab after it, where
other programs write the time, unless it is as git writes one."
  (if (string-match-p "^(?:[ab]/[^ ]*|/dev/null)$" name) name (concat name "\t")))

(defun diff-text (old new old-name new-name)
  "Return the patch that makes the text of the buffer OLD that of NEW, with
OLD-NAME and NEW-NAME as the names in its header, or nil when they are the
same: see `diff-context-lines' and `diff-ignore-space'.

Example:
  (diff-text \"notes.txt\" \"copy.txt\" \"a/notes.txt\" \"b/notes.txt\")"
  (diff--text old new old-name new-name diff-context-lines diff-ignore-space))

(defun diff--text (old new old-name new-name context space)
  "Return what `diff-text' does, with CONTEXT lines around each change and the
blanks SPACE says of no account."
  (let ((hunks (diff--hunks-text old new context space 0 0)))
    (cond ((null hunks) nil)
          ((or (diff--binary-p old) (diff--binary-p new))
           (format "Binary files %s and %s differ\n" old-name new-name))
          (t (concat "--- " (diff--name-written old-name) "\n"
                     "+++ " (diff--name-written new-name) "\n" hunks)))))

(defun diff--fill (name text)
  "Make a buffer called NAME that nobody lists, with TEXT in it, and return
NAME."
  (buffer-create name :mode 'fundamental-mode :role 'view)
  (with-current-buffer name
    (lambda ()
      (set-buffer-read-only nil)
      (clear-buffer)
      (insert text)
      (goto-char (point-min))
      (set-buffer-modified-p nil)))
  name)

(defun diff--with-texts (old new function)
  "Return what FUNCTION returns called with the names of two buffers that hold
the texts OLD and NEW and are gone once it does."
  (let ((names (list (diff--fill " *diff-old*" old) (diff--fill " *diff-new*" new))))
    (unwind-protect (apply function names)
      (mapc 'kill-buffer names))))

;; ---------------------------------------------------------------------------
;; Comparing files and buffers
;; ---------------------------------------------------------------------------
;;
;; A SIDE is (TARGET . LABEL): what is compared and the name its header gives
;; it. TARGET is what a hunk may change, or nil for a file that is not there.

(defun diff--holding (side name)
  "Return the name of a buffer with the text of SIDE: the one it is open in,
or NAME, made for it; nil, saying so, when it cannot be read."
  (let ((kind (car (car side))) (what (cdr (car side))))
    (cond
     ((null kind) (diff--fill name ""))
     ((eq kind 'buffer)
      (if (member what (all-buffer-names)) what (message "No buffer %s any more" what) nil))
     ((and (eq kind 'file) (get-file-buffer what)) (get-file-buffer what))
     (t
      (let ((text (read-file-to-string what)))
        (if text (diff--fill name text) (message "Cannot read %s" what) nil))))))

(defun diff--between (old new context space)
  "Return the patch from the side OLD to the side NEW, \"\" when they are the
same, or nil when one cannot be read: see `diff--text'."
  (let ((made (list " *diff-old*" " *diff-new*")) (text nil))
    (unwind-protect
        (let* ((from (diff--holding old (nth 0 made)))
               (to (and from (diff--holding new (nth 1 made)))))
          (when to
            (setq text (or (diff--text from to (cdr old) (cdr new) context space) ""))))
      (dolist (name made)
        (when (member name (all-buffer-names)) (kill-buffer name))))
    text))

(defun diff--here ()
  "Return where point is in the diff, for `diff--back' to find once the diff
is written again: (NAMES LINE DOWN), the file, the first line of the hunk on
its new side, and how many lines under its header."
  (let* ((line (line-number-at-point)) (file (diff--item-at 0 line))
         (hunk (diff--hunk-at line)))
    (when file
      (list (diff--names file)
            (if hunk (or (plist-get hunk :new-line) 0) 0)
            (if hunk (- line (plist-get hunk :line)) 0)))))

(defun diff--back (here)
  "Go to the place HERE, as `diff--here' gave it: the same hunk, or the one
after it when it is gone."
  (let* ((file (seq-find (lambda (file) (equal (diff--names file) (nth 0 here)))
                         (nth 0 (diff--contents))))
         (hunk (when file
                 (seq-find (lambda (hunk) (>= (+ (plist-get hunk :new-line)
                                                 (plist-get hunk :new-count))
                                              (nth 1 here)))
                           (diff--hunks file)))))
    (cond ((null file) (goto-line 1))
          ((null hunk) (goto-line (plist-get file :line)))
          ((= (plist-get hunk :new-line) (nth 1 here))
           (goto-line (min (+ (plist-get hunk :line) (nth 2 here))
                           (- (plist-get hunk :limit) 1))))
          (t (goto-line (plist-get hunk :line))))))

(defun diff-draw (text &optional sides)
  "Show TEXT, a diff, in the current buffer, a view of diffs, in place of the
one there, with point at the same hunk. SIDES says what its hunks change: an
alist from the names in its headers to (file . PATH), (buffer . NAME), or
(none . WHY) for a side that cannot be changed; (nil . NAME) in place of a
name is the side where the file NAME is not there. Without it a name is
looked for as a file under the view's directory.

Example:
  (diff-draw patch '((\"b/notes\" . (buffer . \"notes\"))))"
  (let ((here (diff--here)))
    (buffer-put 'diff-sides sides)
    (diff--edit (lambda ()
                  (remove-overlays 'diff-refine)
                  (clear-buffer)
                  (insert text)))
    (set-buffer-modified-p nil)
    (set-buffer-read-only t)
    (diff--put-places)
    (diff--refine-shown)
    (diff--back here)))

(defun diff--put-places ()
  "Give `next-error' the place in the file of each hunk in the current view,
of those whose names say it."
  (let* ((entries nil) (known nil))
    (dolist (hunk (diff--hunks))
      (let* ((index (plist-get hunk :file))
             (target (cdr (or (assoc index known)
                              (let ((found (cons index (diff--known-target (diff--file-of hunk)))))
                                (push found known)
                                found)))))
        (when target
          (push (list (symbol-name (car target)) (cdr target) (diff--first-change hunk) 0 0
                      "" 0 0 (plist-get hunk :line))
                entries))))
    (when entries
      (results-put "diff" (current-buffer) (reverse entries) (current-buffer) nil))))

(defun diff--known-target (file)
  "Return the new side of FILE when it can be told without looking for it, or
the old one of a file that is no more: a file or a buffer, or nil."
  (let* ((names (reverse (diff--names file)))
         (name (car (remove "/dev/null" names)))
         (side (when name (diff--known-side name))))
    (cond ((null name) nil)
          (side (when (memq (car side) '(file buffer)) side))
          ((buffer-get 'diff-directory)
           (cons 'file (expand-file-name (car (diff--name-choices name))
                                         (buffer-get 'diff-directory)))))))

(defun diff--first-change (hunk)
  "Return the line of the new side where the first change of HUNK is."
  (let ((line (plist-get hunk :new-line)) (at (+ (plist-get hunk :line) 1)))
    (while (equal (char-after (diff--line-start at)) 32)
      (setq line (+ line 1) at (+ at 1)))
    (max 1 line)))

(defun diff-view (name directory refresh)
  "Make the buffer NAME a view of a diff, if it is not one already, and call
REFRESH in it, now and whenever the diff is asked for again: a function of no
arguments that gives the text to `diff-draw', at once or later. DIRECTORY is
where the names in the diff are looked for. Return NAME; the view is not
shown: see `display-buffer-beside'.

Example:
  (diff-view \"*my diff*\" \"~/src\" (lambda () (diff-draw (my-diff))))"
  (buffer-create name :mode 'diff-view-mode :role 'view)
  (with-current-buffer name
    (lambda ()
      (set-buffer-directory directory)
      (buffer-put 'diff-directory directory)
      (buffer-put 'diff-refresh refresh)
      (funcall refresh)))
  name)

(defun diff--space ()
  "Return the blanks that make no difference in this view."
  (let ((mine (buffer-get 'diff-space))) (if mine (car mine) diff-ignore-space)))

(defun diff--context ()
  "Return how many unchanged lines this view shows around a change."
  (or (buffer-get 'diff-context) diff-context-lines))

(defun diff--compare (old new directory)
  "Show what the side NEW has different from the side OLD beside this window,
named from DIRECTORY, or say that they are the same."
  (let ((name "*diff*")
        (text (diff--between old new diff-context-lines diff-ignore-space)))
    (cond
     ((null text) nil)
     ((equal text "") (message "No differences between %s and %s" (cdr old) (cdr new)))
     (t
      (when (member name (all-buffer-names))
        (with-current-buffer name
          (lambda () (buffer-put 'diff-context nil) (buffer-put 'diff-space nil))))
      (diff-view name directory
                 (lambda ()
                   ;; The text already made is what is shown first.
                   (let ((text (or text (diff--between old new (diff--context) (diff--space)))))
                     (when text
                       (diff-draw text (list (cons (cdr old) (car old))
                                             (cons (cdr new) (car new))))
                       (when (equal text "") (message "No differences left"))))
                   (setq text nil)))
      (display-buffer-beside name t)))))

(defun diff--buffer-side (buffer)
  "Return the side that is BUFFER, named by its file when it visits one."
  (let ((file (with-current-buffer buffer 'buffer-file-name)))
    (cons (cons 'buffer buffer) (or file buffer))))

(defcommand diff (old new) ("fOld file: " "fNew file: ")
  "Show what the file NEW has different from the file OLD: a patch that makes
one the other, whose changes can be put into OLD or taken out of NEW one at a
time. A file that is open is compared as it is in its buffer, saved or not.
Two directories are compared as `diff-directories' does."
  (let ((old (expand-file-name old)) (new (expand-file-name new)))
    (cond
     ((and (file-directory-p old) (file-directory-p new)) (diff-directories old new))
     ;; As `diff' does: a directory stands for the file of that name in it.
     ((file-directory-p old) (diff (file-name-concat old (file-name-nondirectory new)) new))
     ((file-directory-p new) (diff old (file-name-concat new (file-name-nondirectory old))))
     (t (diff--compare (cons (cons 'file old) old) (cons (cons 'file new) new)
                       (file-name-directory new))))))

(defcommand diff-buffers (old new) ("bOld buffer: " "bNew buffer: ")
  "Show what the buffer NEW has different from the buffer OLD, as they are,
and let either be changed, a change at a time: see `diff'."
  (cond ((not (member old (all-buffer-names))) (message "No buffer %s" old))
        ((not (member new (all-buffer-names))) (message "No buffer %s" new))
        (t (diff--compare (diff--buffer-side old) (diff--buffer-side new)
                          (with-current-buffer new 'buffer-directory)))))

(defcommand diff-buffer-with-file () nil
  "Show what this buffer has different from its file on disk: what saving it
would change. `diff-revert-hunk' takes a change out of the buffer."
  (let ((file (buffer-file-name)))
    (cond
     ((null file) (message "This buffer visits no file"))
     ((not (file-exists-p file)) (message "%s is not on disk yet" (abbreviate-file-name file)))
     (t
      (let* ((root (or (ignore-errors (project-root (file-name-directory file)))
                       (file-name-directory file)))
             (name (file-relative-name file root)))
        (diff--compare (cons (cons 'saved file) (concat "a/" name))
                       (cons (cons 'buffer (current-buffer)) (concat "b/" name))
                       root))))))

(defcommand diff-refresh () nil
  "Make this comparison again: what its files and buffers have now."
  (let ((refresh (buffer-get 'diff-refresh)))
    (if refresh (funcall refresh) (message "This diff was read, not made here"))))

(defun diff--set-context (change)
  "Show CHANGE lines more, or fewer, around each change in this view."
  (if (null (buffer-get 'diff-refresh))
      (message "This diff was read, not made here")
    (buffer-put 'diff-context (max 0 (+ (diff--context) change)))
    (diff-refresh)
    (message "%d unchanged lines around each change" (diff--context))))

(defcommand diff-more-context (&optional n) ("p")
  "Show one more unchanged line around each change, or N more."
  (diff--set-context (or n 1)))

(defcommand diff-less-context (&optional n) ("p")
  "Show one unchanged line fewer around each change, or N fewer."
  (diff--set-context (- (or n 1))))

(defun diff--next-space (space)
  "Return the blanks that make no difference after SPACE does, round the four
`diff-ignore-space' can be."
  (nth 1 (memq space '(nil trailing change all))))

(defun diff--space-said (space)
  "Return what is said of a comparison in which SPACE makes no difference."
  (cond ((null space) "Every blank counts")
        ((eq space 'trailing) "Blanks at the end of a line do not count")
        ((eq space 'change) "How many blanks there are does not count")
        (t "No blank counts")))

(defcommand diff-cycle-space () nil
  "Take no account of the blanks at the end of a line in this comparison,
then of how many blanks there are, then of any blank, then of none again."
  (if (null (buffer-get 'diff-refresh))
      (message "This diff was read, not made here")
    (let ((next (diff--next-space (diff--space))))
      (buffer-put 'diff-space (list next))
      (diff-refresh)
      (message (diff--space-said next)))))

(defcommand diff-save-patch (path) ("fSave the patch in: ")
  "Write the diff as it is shown to the file PATH, for diff-mode, git apply
or patch to read."
  (write-region (point-min) (point-max) path))

(defcommand diff-recount-hunks () nil
  "Make the header of every hunk count the lines it has, and those after it in
the file start as many lines down as it grew, once a diff has been edited by
hand. Saving a patch does so."
  (let ((regions nil) (file nil) (shift 0))
    (dolist (hunk (diff--hunks))
      (unless (equal (plist-get hunk :file) file)
        (setq file (plist-get hunk :file) shift 0))
      (when (plist-get hunk :old-line)
        (let* ((entries (nth 0 (diff--body hunk)))
               (old (diff--count entries "+")) (new (diff--count entries "-"))
               (grown (- (- new (plist-get hunk :new-count))
                         (- old (plist-get hunk :old-count)))))
          (unless (and (= shift 0) (= old (plist-get hunk :old-count))
                       (= new (plist-get hunk :new-count)))
            (push (diff--ranges-region
                   hunk (diff--named (diff--begins hunk :old-line :old-count) old) old
                   (diff--named (+ (diff--begins hunk :new-line :new-count) shift) new) new)
                  regions))
          (setq shift (+ shift grown)))))
    (when regions
      (replace-regions regions)
      (message "%d hunk header%s counted again" (length regions)
               (if (cdr regions) "s" "")))))

;; ---------------------------------------------------------------------------
;; Comparing directories
;; ---------------------------------------------------------------------------
;;
;; The files under both are listed and those with the same name compared, in
;; the background; the list says ~ for one that is not the same, - for one
;; only the old directory has, + for one only the new has. It is kept under
;; diff-rows, (SIGN . NAME) in order, drawn from line `diff--first-row' on.

(defconst diff-directories-buffer-name "*diff directories*"
  "The name of the buffer `diff-directories' lists in.")

(defconst diff--first-row 5
  "The line the first file of the list of `diff-directories' is on.")

;; What the comparison in the background has found so far: (DONE . ROWS).
(setq diff--walked nil)

(defun diff--same-file-p (old new)
  "Whether the files OLD and NEW have the same text: not when they are not as
long, and otherwise as they read."
  (let ((size (lambda (path)
                (let ((found (file-attributes path)))
                  (and (eq (car found) 'ok) (alist-get 'size (nth 1 found)))))))
    (and (equal (funcall size old) (funcall size new))
         (equal (read-file-to-string old) (read-file-to-string new)))))

(defun diff--walk (old new)
  "Return a job for `background-call' that lists what is different under the
directories OLD and NEW in `diff--walked'."
  (fiber
   (let* ((found-old (nth 1 (directory-files-recursive old 1000000 diff-excluded-directories)))
          (found-new (nth 1 (directory-files-recursive new 1000000 diff-excluded-directories)))
          (there (make-hash-table :test 'equal))
          (rows nil))
     (mapc (lambda (name) (puthash name t there)) found-new)
     (while found-old
       (let ((name (car found-old)))
         (cond ((null (gethash name there)) (push (cons "-" name) rows))
               ((not (diff--same-file-p (expand-file-name name old) (expand-file-name name new)))
                (push (cons "~" name) rows)))
         (remhash name there)
         (setq found-old (cdr found-old)))
       (yield 'continue))
     (while found-new
       (when (gethash (car found-new) there) (push (cons "+" (car found-new)) rows))
       (setq found-new (cdr found-new)))
     (setq diff--walked (sort rows (lambda (a b) (string< (cdr a) (cdr b))))))))

(defun diff--draw-directories (rows note)
  "Write the list of ROWS in the current buffer, under a first line that says
NOTE, with point on the file it was on."
  (let* ((roots (buffer-get 'diff-roots)) (here (diff--row)) (line (line-number-at-point)))
    (buffer-put 'diff-rows rows)
    (diff--edit
     (lambda ()
       (clear-buffer)
       (insert "--- " note " ---\n"
               "- " (abbreviate-file-name (car roots)) "\n"
               "+ " (abbreviate-file-name (cdr roots)) "\n\n")
       (insert (mapconcat (lambda (row) (concat (car row) " " (cdr row) "\n")) rows ""))))
    (set-buffer-modified-p nil)
    (set-buffer-read-only t)
    (let ((again (and here (cl-position here rows :test 'equal))))
      (goto-line (cond (again (+ diff--first-row again))
                       (rows (max diff--first-row
                                  (min line (+ diff--first-row (length rows) -1))))
                       (t 1))))))

(defun diff--row (&optional line)
  "Return the file on LINE of the list, or on point's, as (SIGN . NAME), or
nil."
  (let ((index (- (or line (line-number-at-point)) diff--first-row)))
    (when (>= index 0) (nth index (buffer-get 'diff-rows)))))

(defun diff--directories-note (rows)
  "Return what the first line of the list says of ROWS."
  (let ((count (length rows)))
    (cond ((= count 0) "no differences")
          ((= count 1) "1 file different")
          (t (format "%d files different" count)))))

(defcommand diff-directories (old new) ("fOld directory: " "fNew directory: ")
  "List the files that are not the same under the directories OLD and NEW: ~
for one that changed, - for one only OLD has, + for one only NEW has. Return
shows what changed in the one on point's line. The directories named in
`diff-excluded-directories' are left out."
  (let ((old (file-name-as-directory (expand-file-name old)))
        (new (file-name-as-directory (expand-file-name new)))
        (missing (seq-find (lambda (path) (not (file-directory-p (expand-file-name path))))
                           (list old new))))
    (if missing
        (message "%s is not a directory" missing)
      (buffer-create diff-directories-buffer-name :mode 'diff-directories-mode :role 'view)
      (with-current-buffer diff-directories-buffer-name
        (lambda ()
          (buffer-put 'diff-roots (cons old new))
          (set-buffer-directory new)
          (diff--draw-directories nil "comparing")
          (diff-directories-refresh)))
      (display-buffer-beside diff-directories-buffer-name t))))

(defun diff--walk-done (name ok)
  "Show what the job NAME found, or that it failed when OK is nil."
  (when (member diff-directories-buffer-name (all-buffer-names))
    (with-current-buffer diff-directories-buffer-name
      (lambda ()
        (diff--draw-directories (and ok diff--walked)
                                (if ok (diff--directories-note diff--walked)
                                  "the comparison failed: M-x switch-to-messages"))))))

(defcommand diff-directories-refresh () nil
  "Compare the two directories of this list again."
  (let ((roots (buffer-get 'diff-roots)))
    (if (null roots)
        (message "No directories are compared here")
      (background-call "diff-directories" (diff--walk (car roots) (cdr roots))
                       nil 'diff--walk-done))))

(defun diff--row-sides (row)
  "Return the two sides of ROW, a file of the list, named as in a patch: one
only a side had may have been made on the other since, in a buffer if not on
disk."
  (let* ((roots (buffer-get 'diff-roots)) (name (cdr row))
         (side (lambda (root first)
                 (let ((path (expand-file-name name root)))
                   (if (or (get-file-buffer path) (file-exists-p path))
                       (cons (cons 'file path) (concat first name))
                     (cons nil "/dev/null"))))))
    (list (funcall side (car roots) "a/") (funcall side (cdr roots) "b/"))))

(defcommand diff-directories-goto () nil
  "Show what changed in the file on point's line, or the file itself when only
one of the directories has it."
  (let ((row (diff--row)))
    (if (null row)
        (message "No file on this line")
      (let* ((sides (diff--row-sides row)) (roots (buffer-get 'diff-roots))
             (only (seq-remove (lambda (side) (null (car side))) sides)))
        (if (cdr only)
            (diff--compare (nth 0 sides) (nth 1 sides) (cdr roots))
          (diff--with-buffer (car (car only))
                             (lambda (buffer) (display-buffer-beside buffer t))))))))

(defcommand diff-directories-patch () nil
  "Show what changed in every file of the list, as one patch."
  (let ((rows (buffer-get 'diff-rows)) (list (current-buffer))
        (roots (buffer-get 'diff-roots)))
    (if (null rows)
        (message "No differences")
      (diff-view
       "*diff*" (cdr roots)
       (lambda ()
         (let ((parts nil) (sides nil) (context (diff--context)) (space (diff--space)))
           (with-current-buffer list
             (lambda ()
               (dolist (row rows)
                 (let* ((both (diff--row-sides row))
                        (text (diff--between (nth 0 both) (nth 1 both) context space)))
                   (when text (push text parts))
                   (dolist (side both)
                     (when (car side) (push (cons (cdr side) (car side)) sides)))
                   (when (null (car (nth 0 both)))
                     (push (cons (cons nil (cdr (nth 1 both)))
                                 (cons 'file (expand-file-name (cdr row) (car roots))))
                           sides))
                   (when (null (car (nth 1 both)))
                     (push (cons (cons nil (cdr (nth 0 both)))
                                 (cons 'file (expand-file-name (cdr row) (cdr roots))))
                           sides))))))
           (diff-draw (apply 'concat (reverse parts)) sides))))
      (display-buffer-beside "*diff*" t))))

(defun diff--copy-over (from to)
  "Copy the file FROM to TO, in place of the one there, which stays when the
copy fails; make the directory it goes in. Return whether it was done."
  (make-directory (file-name-directory to) t)
  (if (not (file-exists-p to))
      (copy-file from to)
    (let ((aside (concat to ".replaced")))
      (when (rename-file to aside)
        (if (copy-file from to)
            (progn (delete-file aside) t)
          (rename-file aside to)
          nil)))))

(defun diff--copy-rows (back)
  "Copy the files of the lines selected, or the one on point's line, from the
old directory to the new, or the other way with BACK, after a question when
it replaces one."
  (let* ((roots (buffer-get 'diff-roots)) (list (current-buffer))
         (from (if back (cdr roots) (car roots))) (to (if back (car roots) (cdr roots)))
         (missing (if back "-" "+"))
         (lines (if (use-region-p)
                    (number-sequence (line-number-at-pos (region-beginning))
                                     (line-number-at-pos (region-end)))
                  (list (line-number-at-point))))
         (named (seq-remove 'null (mapcar 'diff--row lines)))
         (rows (seq-remove (lambda (row) (equal (car row) missing)) named))
         (replaced (seq-filter (lambda (row) (equal (car row) "~")) rows))
         (copy (lambda ()
                 (let ((done (seq-filter
                              (lambda (row)
                                (diff--copy-over (expand-file-name (cdr row) from)
                                                 (expand-file-name (cdr row) to)))
                              rows)))
                   (with-current-buffer list
                     (lambda ()
                       (let ((left (seq-remove (lambda (row) (member row done))
                                               (buffer-get 'diff-rows))))
                         (deactivate-mark)
                         (diff--draw-directories left (diff--directories-note left)))))
                   (message (if (= (length done) (length rows))
                                "Copied %d of %d" "Copied %d of %d -- see M-x switch-to-messages")
                            (length done) (length rows))))))
    (cond ((null named) (message "No file on this line"))
          ((null rows) (message "Not under %s: nothing to copy" (abbreviate-file-name from)))
          (replaced
           (y-or-n (if (cdr replaced)
                       (format "Replace %d files in %s?" (length replaced)
                               (abbreviate-file-name to))
                     (format "Replace %s?"
                             (abbreviate-file-name (expand-file-name (cdr (car replaced)) to))))
                   copy nil))
          (t (funcall copy)))))

(defcommand diff-directories-copy-to-new () nil
  "Copy the file on point's line, or those of the lines selected, from the old
directory to the new one, so that they are the same; one that replaces a file
asks first."
  (diff--copy-rows nil))

(defcommand diff-directories-copy-to-old () nil
  "Copy the file on point's line, or those of the lines selected, from the new
directory to the old one: see `diff-directories-copy-to-new'."
  (diff--copy-rows t))

;; ---------------------------------------------------------------------------
;; Keys, menus and faces
;; ---------------------------------------------------------------------------

(dolist (binding '(("M-n" . diff-hunk-next) ("M-p" . diff-hunk-prev)
                   ("M-N" . diff-file-next) ("M-P" . diff-file-prev)
                   ("M-k" . diff-hunk-kill) ("M-K" . diff-file-kill)
                   ("C-c C-c" . diff-goto-source) ("C-c C-a" . diff-apply-hunk)
                   ("C-c C-u" . diff-revert-hunk) ("C-c <ret> a" . diff-apply-buffer)
                   ("C-c C-t" . diff-test-hunk) ("C-c C-b" . diff-refine-hunk)
                   ("C-c C-s" . diff-split-hunk) ("C-c C-r" . diff-reverse-direction)
                   ("C-c C-w" . diff-ignore-whitespace-hunk)))
  (define-key 'diff-mode (car binding) (cdr binding))
  (define-key 'diff-view-mode (car binding) (cdr binding)))

(dolist (binding '(("n" . diff-hunk-next) ("p" . diff-hunk-prev)
                   ("N" . diff-file-next) ("P" . diff-file-prev)
                   ("<ret>" . diff-goto-source) ("o" . diff-show-source)
                   ("<space>" . diff-show-source)
                   ("a" . diff-apply-hunk) ("u" . diff-revert-hunk) ("A" . diff-apply-buffer)
                   ("t" . diff-test-hunk) ("k" . diff-hunk-kill) ("K" . diff-file-kill)
                   ("s" . diff-split-hunk) ("R" . diff-reverse-direction)
                   ("g" . diff-refresh) ("w" . diff-cycle-space)
                   ("+" . diff-more-context) ("-" . diff-less-context)
                   ("W" . diff-save-patch) ("q" . quit-window)))
  (define-key 'diff-view-mode (car binding) (cdr binding)))

(dolist (binding '(("<ret>" . diff-directories-goto) ("=" . diff-directories-goto)
                   ("n" . next-line) ("p" . previous-line)
                   (">" . diff-directories-copy-to-new) ("<" . diff-directories-copy-to-old)
                   ("D" . diff-directories-patch) ("g" . diff-directories-refresh)
                   ("q" . quit-window)))
  (define-key 'diff-directories-mode (car binding) (cdr binding)))

;; A double click on a line chooses it, as Return does: the `mouse' page.
(put 'diff-view-mode 'double-click-command 'diff-goto-source)
(put 'diff-directories-mode 'double-click-command 'diff-directories-goto)

(defun diff--opened ()
  "Get a patch just read ready to be looked at. Every unchanged line of it
begins with a blank, and is only that when it is empty: neither is a blank at
the end of a line to be drawn, or taken away as the patch is saved."
  ;; An error is a mode that is not there: its module is not loaded.
  (dolist (mode '(whitespace-mode whitespace-cleanup-mode))
    (ignore-errors (minor-mode-off mode)))
  (diff--refine-shown))

(add-hook 'diff-mode "after-change-major-mode-hook" 'diff--opened)
(add-hook 'diff-mode "before-save-hook" 'diff-recount-hunks)

(defun diff-colour-lines (mode)
  "Give the major mode MODE the colours of the lines of a diff: what
diff-mode has, for a mode whose buffers show diffs among other things.

Example:
  (diff-colour-lines 'my-review-mode)"
  ;; A header is told from a line taken away that begins with two dashes by
  ;; its name: under a/ or b/, quoted, or with a tab after it.
  (add-syntax-rule mode "^(?:---|\\+\\+\\+) (?:[abciow]/|/dev/null|\"|.*\\t).*$" 'diff-file-header)
  (add-syntax-rule mode "^@@+ .*? @@+" 'diff-hunk-header)
  (add-syntax-rule mode "^@@+ .*? @@+(.*)$" 'diff-function 1)
  (add-syntax-rule mode "^\\+.*$" 'diff-added)
  (add-syntax-rule mode "^-.*$" 'diff-removed)
  (add-syntax-rule mode "^\\\\.*$" 'comment)
  (add-syntax-rule
   mode
   (concat "^(?:diff |index |Index: |new file |deleted file |old mode |new mode |similarity "
           "|dissimilarity |rename |copy |Binary files |Only in |GIT binary ).*$")
   'diff-header))

(diff-colour-lines 'diff-mode)
(diff-colour-lines 'diff-view-mode)

(add-syntax-rule 'diff-directories-mode "^--- .* ---$" 'comment)
(add-syntax-rule 'diff-directories-mode "^~.*$" 'diff-changed)
(add-syntax-rule 'diff-directories-mode "^\\+.*$" 'diff-added)
(add-syntax-rule 'diff-directories-mode "^-.*$" 'diff-removed)

;; The sign at the start of each line says what the colour does.
(define-face 'diff-added "green")
(define-face 'diff-removed "red")
(define-face 'diff-changed "yellow")
(define-face 'diff-refine-added "green" nil '("reverse"))
(define-face 'diff-refine-removed "red" nil '("reverse"))
(define-face 'diff-header "bright-black")
(define-face 'diff-file-header nil nil '("bold"))
(define-face 'diff-hunk-header "cyan")
(define-face 'diff-function "blue")

;; The Diff menu, on the bar of a diff: the `menus' page.
(dolist (mode '(diff-mode diff-view-mode))
  (menu-bar-add '("Diff" "Next Hunk") 'diff-hunk-next nil :mode mode)
  (menu-bar-add '("Diff" "Previous Hunk") 'diff-hunk-prev nil :mode mode)
  (menu-bar-add '("Diff" "Next File") 'diff-file-next nil :mode mode)
  (menu-bar-add '("Diff" "Go to Source") 'diff-goto-source nil :mode mode)
  (menu-bar-add '("Diff" "--apply") nil nil :mode mode)
  (menu-bar-add '("Diff" "Put Hunk In") 'diff-apply-hunk nil :mode mode)
  (menu-bar-add '("Diff" "Take Hunk Out") 'diff-revert-hunk nil :mode mode)
  (menu-bar-add '("Diff" "Put Every Hunk In") 'diff-apply-buffer nil :mode mode)
  (menu-bar-add '("Diff" "Test Hunk") 'diff-test-hunk nil :mode mode)
  (menu-bar-add '("Diff" "--edit") nil nil :mode mode)
  (menu-bar-add '("Diff" "Split Hunk") 'diff-split-hunk nil :mode mode)
  (menu-bar-add '("Diff" "Remove Hunk") 'diff-hunk-kill nil :mode mode)
  (menu-bar-add '("Diff" "Reverse Direction") 'diff-reverse-direction nil :mode mode))
(menu-bar-add '("Diff" "--view") nil nil :mode 'diff-view-mode)
(menu-bar-add '("Diff" "Refresh") 'diff-refresh nil :mode 'diff-view-mode)
(menu-bar-add '("Diff" "Cycle Blanks Ignored") 'diff-cycle-space nil :mode 'diff-view-mode)
(menu-bar-add '("Diff" "Save Patch...") 'diff-save-patch nil :mode 'diff-view-mode)
(menu-bar-add '("Diff" "Close") 'quit-window nil :mode 'diff-view-mode)

(menu-bar-add '("Diff" "Show Differences") 'diff-directories-goto nil
              :mode 'diff-directories-mode)
(menu-bar-add '("Diff" "Show All as a Patch") 'diff-directories-patch nil
              :mode 'diff-directories-mode)
(menu-bar-add '("Diff" "Copy to New Directory") 'diff-directories-copy-to-new nil
              :mode 'diff-directories-mode)
(menu-bar-add '("Diff" "Copy to Old Directory") 'diff-directories-copy-to-old nil
              :mode 'diff-directories-mode)
(menu-bar-add '("Diff" "Refresh") 'diff-directories-refresh nil :mode 'diff-directories-mode)
(menu-bar-add '("Diff" "Close") 'quit-window nil :mode 'diff-directories-mode)

(log "diff loaded")
(provide 'diff)
