;;; git-blame --- which commit each line of a file is from.
;;;
;;; `git-blame' puts a heading over the lines that are from one commit: its
;;; hash, when it was made and by whom, and its subject. The text stays as it
;;; is, and cannot be changed meanwhile, so that the keys are commands:
;;; `git-blame-show' shows the commit of a line, and `git-blame-before' the
;;; file as it was before it, with headings of its own.
;;;
;;; User manual: the `git-blame' page.
;;; Design: `doc/architettura-editor.typ, <mod-git-blame>`.

(require 'commands)
(require 'debug)
(require 'diff)
(require 'compare)
(require 'git)
(require 'git-diff)

(make-minor-mode 'git-blame-mode "Blame")

(defvar git-blame-options nil
  "What git blame is given besides the file, a list of strings: with \"-w\" a
commit that changed only the blanks of a line is passed over, with \"-M\" one
that moved it from elsewhere in the file, with \"-C\" from another one too.

Example:
  (setq git-blame-options '(\"-w\" \"-M\"))")

;; ---------------------------------------------------------------------------
;; Asking git
;; ---------------------------------------------------------------------------
;;
;; What is kept in a buffer, under git-blame, is a hash table, another one each
;; time git is asked: :root and :path, of its file; :range, (FROM . TO), the
;; lines asked about, or nil for all of them; :coding, that of the file;
;; :read-only and :vim, whether the buffer was, and whether it had `vim-mode',
;; before; :head, the commit git began from, and
;; :short, how long it writes a hash cut short; :process, the name of the one
;; that looks for them; :commits, what git said of each commit, by its hash: a
;; hash table of its own, under the words git uses; and :chunks, a vector that
;; has at the index of a line the CHUNK that begins there, or nil. A CHUNK is a
;; vector, [HASH COUNT THERE PATH PREVIOUS HEADED]: COUNT lines that are from
;; the commit HASH, where they begin at the line THERE of the file PATH;
;; PREVIOUS, the commit before it and the name the file had there, as git writes
;; the two, or nil; and whether a heading is over them.

(defconst git-blame--most-text 2500000
  "How many characters are read of what git blame prints.")

(defconst git-blame--dose 2000
  "How many chunks are read, or drawn, at once: each time takes a while.")

(defun git-blame--state (&optional buffer)
  "Return what is kept of who wrote the lines of BUFFER, or of the current one."
  (buffer-get 'git-blame (or buffer (current-buffer))))

(defun git-blame--text (coding eol)
  "Return the text of the current buffer as the repository has its file: with the
signature CODING says, and lines that end as EOL, what git ls-files says of it,
has them."
  (let ((text (save-restriction (widen) (buffer-substring (point-min) (point-max)))))
    (concat (if (equal coding "utf-8-with-signature") diff--signature "")
            (if (string-match-p "^i/crlf" eol) (replace-regexp-in-string "\n" "\r\n" text)
              text))))

(defun git-blame--read (then)
  "Ask git which commit each line of the current buffer is from, keep it, put
the headings up, and call THEN. A buffer that is not what the file is now, or
what a commit has, is read by git as it is here, on top of the last commit."
  (let* ((state (git-blame--state)) (buffer (current-buffer)) (version (buffer-get 'git-version))
         (root (gethash :root state)) (path (gethash :path state)) (revision (nth 3 version))
         (here (lambda (function)
                 (lambda (&rest answers)
                   ;; It may have been asked again, or for nothing, meanwhile.
                   (when (and (member buffer (all-buffer-names))
                              (eq (git-blame--state buffer) state))
                     (with-current-buffer buffer (lambda () (apply function answers)))))))
         (none (lambda (done) (funcall done nil))))
    (git--all
     (list (git--asking root "log" "-1" "--no-show-signature" "--no-patch" "--format=%H%x00%h"
                        (or revision "HEAD") "--")
           ;; What it was called may be another commit by now.
           (if revision
               (git--asking root "rev-parse" "--verify" "--quiet" (concat revision ":" path))
             none)
           (if (or version (buffer-modified-p)) (git--asking root "ls-files" "--eol" "--" path)
             none))
     (funcall
      here
      (lambda (answers)
        (let* ((names (car (git--pairs (or (nth 0 answers) "")))) (range (gethash :range state))
               (revision (when (and revision (nth 1 answers)
                                    (string-prefix-p (nth 1 version) (nth 1 answers)))
                           revision))
               (text (when (and (null revision) (or version (buffer-modified-p)))
                       (git-blame--text (gethash :coding state) (or (nth 2 answers) ""))))
               (args (append '("blame" "--incremental") git-blame-options
                             (when range (list (format "-L%d,%d" (car range) (cdr range))))
                             (when text '("--contents" "-"))
                             (when revision (list revision))
                             (list "--" path))))
          (puthash :head (nth 0 names) state)
          (puthash :short (length (or (nth 1 names) "1234567")) state)
          (puthash
           :process
           (git--start
            root args
            (funcall
             here
             (lambda (code output errors)
               (puthash :process nil state)
               (if (equal code 0)
                   (let ((lines (split-string output "\n")))
                     (puthash :commits (make-hash-table :test 'equal) state)
                     (puthash :chunks
                              (make-vector (+ 2 (line-number-at-pos (point-max) t)) nil) state)
                     (git--later
                      (funcall here (lambda ()
                                      (git-blame--take lines state (funcall here then))))))
                 (minor-mode-off 'git-blame-mode)
                 (if (eq code 'long)
                     (message "It is too much to be read: the region asks about some lines only")
                   (git--failed root args code output errors)))))
            :input text :most git-blame--most-text)
           state)))))))

(defun git-blame--take (lines state then)
  "Keep in STATE what LINES say, those git blame --incremental prints, a part of
them at a time; then put the headings up in the current buffer, and call THEN."
  (let* ((left git-blame--dose) (commits (gethash :commits state))
         (chunks (gethash :chunks state)) (size (length chunks))
         (chunk nil) (commit nil) (previous nil))
    ;; Each chunk is a line HASH THERE HERE COUNT, others that say more of it,
    ;; and the name of the file.
    (while (and lines (or chunk (> left 0)))
      (let* ((line (pop lines)) (at (string-search " " line))
             (word (if at (substring line 0 at) line))
             (value (if at (substring line (+ at 1)) "")))
        (cond
         ((null chunk)
          (when at
            (setq chunk (mapcar 'string-to-number (split-string value " "))
                  commit (gethash word commits) previous nil)
            (unless commit
              (setq commit (make-hash-table :test 'equal))
              (puthash "hash" word commit)
              (puthash word commit commits))))
         ((equal word "filename")
          (when (< (nth 1 chunk) size)
            (aset chunks (nth 1 chunk)
                  (vector (gethash "hash" commit) (nth 2 chunk) (nth 0 chunk)
                          (diff--unquote value) previous nil)))
          (setq chunk nil left (- left 1)))
         ((equal word "previous") (setq previous value))
         (t (puthash word value commit)))))
    (puthash :chunks chunks state)
    (let ((buffer (current-buffer)))
      (git--later
       (lambda ()
         (when (and (member buffer (all-buffer-names)) (eq (git-blame--state buffer) state))
           (with-current-buffer buffer
             (lambda ()
               (if lines (git-blame--take lines state then)
                 (clear-virtual-text 'git-blame)
                 (git-blame--draw state 1 nil then))))))))))

;; ---------------------------------------------------------------------------
;; The headings
;; ---------------------------------------------------------------------------

(defun git-blame--uncommitted-p (hash)
  "Whether HASH is what git gives for a line that is in no commit."
  (string-match-p "^0+$" hash))

(defun git-blame--date (commit)
  "Return the day COMMIT was written, where its author was."
  (let ((zone (or (gethash "author-tz" commit) "+0000")))
    (format-time-string
     "%Y-%m-%d" (string-to-number (or (gethash "author-time" commit) "0"))
     (* (if (string-prefix-p "-" zone) -60 60)
        (+ (* 60 (string-to-number (substring zone 1 3)))
           (string-to-number (substring zone 3)))))))

(defun git-blame--heading (state hash)
  "Return what is written over the lines from the commit HASH in STATE."
  (let ((commit (gethash hash (gethash :commits state))))
    (or (gethash "heading" commit)
        (puthash "heading"
                 (if (git-blame--uncommitted-p hash) "Not committed yet"
                   (format "%s %s %s  %s" (substring hash 0 (gethash :short state))
                           (git-blame--date commit)
                           (git--printable (or (gethash "author" commit) ""))
                           (git--printable (or (gethash "summary" commit) ""))))
                 commit))))

(defun git-blame--draw (state line last then)
  "Put a heading over each group of lines of STATE from LINE on in the current
buffer, where those before it are from the commit LAST, a part of them at a
time, and call THEN."
  (let* ((chunks (gethash :chunks state)) (end (length chunks)) (left git-blame--dose)
         (total (save-restriction (widen) (count-lines (point-min) (point-max))))
         (write (lambda (text)
                  (make-virtual-text (line-column-to-position line 0) text 'git-blame 0 'git-blame
                                     :rows 'above :fill " "))))
    (while (and (< line end) (> left 0))
      (let ((chunk (aref chunks line)))
        (cond
         (chunk
          (unless (equal (aref chunk 0) last)
            (aset chunk 5 t)
            (aset chunks line chunk)
            (funcall write (git-blame--heading state (aref chunk 0))))
          (setq last (aref chunk 0) line (+ line (aref chunk 1)) left (- left 1)))
         ;; Here ends what was asked about, before the file does.
         ((and last (<= line total))
          (funcall write "")
          (setq line end))
         (t (setq line (+ line 1))))))
    (puthash :chunks chunks state)
    (if (>= line end) (funcall then)
      (let ((buffer (current-buffer)))
        (git--later
         (lambda ()
           (when (and (member buffer (all-buffer-names)) (eq (git-blame--state buffer) state))
             (with-current-buffer buffer
               (lambda () (git-blame--draw state line last then))))))))))

;; ---------------------------------------------------------------------------
;; Turning it on and off
;; ---------------------------------------------------------------------------

(defun git-blame--begin (root path range coding quiet)
  "Say who wrote the lines of the current buffer, which has the file PATH of the
repository at ROOT, or only those of RANGE, (FROM . TO). CODING is that of the
file. QUIET says nothing but the headings."
  (let ((before (git-blame--state)) (state (make-hash-table)))
    (puthash :root root state)
    (puthash :path path state)
    (puthash :range range state)
    (puthash :coding coding state)
    (puthash :read-only (if before (gethash :read-only before) (buffer-read-only-p)) state)
    (puthash :vim (if before (gethash :vim before)
                    (and (featurep 'vim) (minor-mode-p 'vim-mode)))
             state)
    (buffer-put 'git-blame state)
    (when (and before (gethash :process before)) (process-stop (gethash :process before)))
    (set-buffer-read-only t)
    ;; It has every letter for itself.
    (when (gethash :vim state) (minor-mode-off 'vim-mode))
    (minor-mode-on 'git-blame-mode)
    (unless quiet (message "Git is looking for who wrote each line: q gives it up"))
    (git-blame--read (lambda () (unless quiet (git-blame--say state))))))

(defun git-blame--say (state)
  "Say how many commits the lines of STATE are from, and which are the keys; for
a file with no lines, say so and end."
  (let ((commits (gethash :commits state)) (count 0))
    (maphash (lambda (hash commit)
               (unless (git-blame--uncommitted-p hash) (setq count (+ count 1))))
             commits)
    (if (= (hash-table-count commits) 0)
        (progn (minor-mode-off 'git-blame-mode)
               (message "The file is empty: nobody wrote it"))
      (message "%s: n p next and previous, <ret> shows it, b goes before it, q ends"
               (cond ((= count 0) "Not committed yet") ((= count 1) "1 commit")
                     (t (format "%d commits" count)))))))

(defun git-blame--changed ()
  "Take the headings away from the current buffer when git-blame-mode is no longer
on there, and leave it as it was before them."
  (let ((state (git-blame--state)))
    (unless (or (minor-mode-p 'git-blame-mode) (null state))
      (buffer-put 'git-blame nil)
      (clear-virtual-text 'git-blame)
      (when (gethash :process state) (process-stop (gethash :process state)))
      (unless (gethash :read-only state) (set-buffer-read-only nil))
      (when (gethash :vim state) (minor-mode-on 'vim-mode)))))

(defun git-blame--editable ()
  "End git-blame-mode in a buffer that is to be changed: its keys are letters."
  (when (and (git-blame--state) (not (buffer-read-only-p)))
    (puthash :read-only nil (git-blame--state))
    (minor-mode-off 'git-blame-mode)))

(defcommand git-blame () nil
  "Say over each group of lines of this file which commit they are from, when it
was made, by whom and why; with the region, only of the lines it is over. Until
q, or this command again, the buffer cannot be changed, and letters are commands:
C-h m lists them."
  (if (git-blame--state)
      (minor-mode-off 'git-blame-mode)
    (let ((here (git-diff--here))
          (range (when (use-region-p) (apply 'cons (diff--region-lines)))))
      (when here
        (deactivate-mark)
        (let* ((coding (when (buffer-file-name) (buffer-file-coding)))
               (begin (lambda ()
                        (git-blame--begin (nth 0 here) (nth 1 here) range coding nil))))
          ;; Git is given a text as UTF-8, which is how it says the names too.
          (if (equal coding "windows-1252")
              (git-diff--saved
               (lambda ()
                 (if (buffer-modified-p) (message "Save it first: git reads the file")
                   (funcall begin))))
            (funcall begin)))))))

(defun git-blame--again (&optional loud)
  "Ask again who wrote the lines of the current buffer, when it has headings,
and say so when LOUD."
  (let ((state (git-blame--state)))
    (when state
      (git-blame--begin (gethash :root state) (gethash :path state) (gethash :range state)
                        (gethash :coding state) (not loud)))))

(defcommand git-blame-refresh () nil
  "Ask git again who wrote the lines of this buffer."
  (git-blame--again t))

(defcommand git-blame-quit () nil
  "Take the headings away; or, where `git-blame-before' has opened this version of
the file, close it and go back to the one after."
  (if (buffer-get 'git-blame-step) (git-quit-version) (minor-mode-off 'git-blame-mode)))

;; ---------------------------------------------------------------------------
;; A line, and its commit
;; ---------------------------------------------------------------------------

(defun git-blame--chunk (&optional line)
  "Return (START . CHUNK) for the chunk that has LINE, point's by default, or
nil when it was not asked about, or git has not said it yet."
  (let* ((state (git-blame--state)) (chunks (when state (gethash :chunks state)))
         (line (or line (line-number-at-pos (point) t))) (at line))
    (when (and chunks (< line (length chunks)))
      (while (and (> at 0) (null (aref chunks at))) (setq at (- at 1)))
      (let ((chunk (when (> at 0) (aref chunks at))))
        (when (and chunk (< line (+ at (aref chunk 1)))) (cons at chunk))))))

(defun git-blame--here ()
  "Return what `git-blame--chunk' does for point's line, or say why there is
nothing."
  (or (git-blame--chunk)
      (progn
        (message (if (gethash :chunks (git-blame--state)) "It was not asked who wrote this line"
                   "Git has not said it yet"))
        nil)))

(defun git-blame--move (step hash)
  "Go to the first line of the group after point's line, or of the one before
when STEP is -1: the next with a heading, of the commit HASH when given."
  (let* ((chunks (gethash :chunks (git-blame--state))) (end (length (or chunks [])))
         (line (+ (line-number-at-pos (point) t) step)) (found nil))
    (while (and (null found) (> line 0) (< line end))
      (let ((chunk (aref chunks line)))
        (if (and chunk (aref chunk 5) (or (null hash) (equal (aref chunk 0) hash)))
            (setq found line)
          (setq line (+ line step)))))
    (if found (goto-line found)
      (message (cond ((null chunks) "Git has not said it yet")
                     (hash "This commit has no other lines that way")
                     (t "There is no other that way"))))))

(defcommand git-blame-next () nil
  "Go to the next lines that are from another commit."
  (git-blame--move 1 nil))

(defcommand git-blame-previous () nil
  "Go to where these lines begin, and from there to those before them."
  (git-blame--move -1 nil))

(defcommand git-blame-next-same () nil
  "Go to the next lines that are from the same commit as this one."
  (let ((here (git-blame--here))) (when here (git-blame--move 1 (aref (cdr here) 0)))))

(defcommand git-blame-previous-same () nil
  "Go to the lines before these that are from the same commit as this one."
  (let ((here (git-blame--here))) (when here (git-blame--move -1 (aref (cdr here) 0)))))

(defun git-blame--show (stay)
  "Show the commit point's line is from in the window beside, at that line, and
go there unless STAY."
  (let ((here (git-blame--here)) (window (selected-window)))
    (when here
      (let* ((chunk (cdr here)) (hash (aref chunk 0)))
        (if (git-blame--uncommitted-p hash)
            (git-diff-file)
          (git-diff--show-commit
           (gethash :root (git-blame--state)) hash 'git-diff--beside nil
           (let ((path (aref chunk 3))
                 (line (+ (aref chunk 2) (- (line-number-at-pos (point) t) (car here)))))
             (lambda ()
               (git-diff--go-to-text path line)
               (when stay (select-window window))))))))))

(defcommand git-blame-show () nil
  "Show the commit this line is from in the window beside, with point on this
line there; for a line not committed yet, what this file has different."
  (git-blame--show nil))

(defcommand git-blame-show-beside () nil
  "Show the commit this line is from in the window beside, and stay here."
  (git-blame--show t))

(defcommand git-blame-before () nil
  "Show the file as it was before the commit this line is from, where this line
would be, and who wrote it then. There q comes back."
  (let* ((here (git-blame--here)) (previous (when here (aref (cdr here) 4))))
    (cond
     ((null here))
     ((null previous)
      (message "This is the first commit that has the file: there is nothing before"))
     (t
      (let* ((state (git-blame--state)) (root (gethash :root state)) (from (current-buffer))
             (line (line-number-at-pos (point) t)) (at (string-search " " previous))
             (hash (substring previous 0 at)) (path (diff--unquote (substring previous (+ at 1)))))
        (git-diff--find-version
         root hash path (substring hash 0 (gethash :short state))
         (lambda (target)
           (diff--with-buffer
            target
            (lambda (buffer)
              (let ((line (git-diff--line-in buffer from line)))
                (switch-to-buffer buffer)
                (goto-line line)
                (recenter 0.5)
                (buffer-put 'git-blame-step t)
                (unless (git-blame--state)
                  (git-blame--begin root path nil nil nil))))))))))))

(defcommand git-blame-copy-hash (&optional reference) ("P")
  "Copy the hash of the commit this line is from, all of it. With REFERENCE, C-u,
copy how a message speaks of it: a short hash, the subject and the date."
  (let ((here (git-blame--here)) (state (git-blame--state)))
    (when here
      (let* ((hash (aref (cdr here) 0)) (commit (gethash hash (gethash :commits state)))
             (text (if reference
                       (format "%s (%s, %s)" (substring hash 0 (gethash :short state))
                               (gethash "summary" commit) (git-blame--date commit))
                     hash)))
        (if (git-blame--uncommitted-p hash) (message "This line is not committed yet")
          (git--copy text))))))

;; ---------------------------------------------------------------------------
;; As the repository changes
;; ---------------------------------------------------------------------------

(defun git-blame--outdated (root)
  "Ask again who wrote the lines of the files of the repository at ROOT that
have headings, when its last commit is another."
  (dolist (buffer (all-buffer-names))
    (let ((state (git-blame--state buffer)))
      (when (and state (equal (gethash :root state) root)
                 (null (buffer-get 'git-version buffer)))
        (git--start root '("rev-parse" "HEAD")
                    (lambda (code output errors)
                      (when (and (equal code 0) (eq (git-blame--state buffer) state)
                                 (not (equal (string-trim output) (gethash :head state))))
                        (with-current-buffer buffer 'git-blame--again))))))))

(add-hook 'git-blame-mode "minor-mode-hook" 'git-blame--changed)
(add-hook 'read-only-mode "minor-mode-hook" 'git-blame--editable)
(add-hook 'git-blame-mode "after-revert-hook" 'git-blame--again)
(add-hook nil "git-change-functions" 'git-blame--outdated)

;; ---------------------------------------------------------------------------
;; Keys, menus and colours
;; ---------------------------------------------------------------------------

(dolist (binding '(("n" . git-blame-next) ("p" . git-blame-previous)
                   ("N" . git-blame-next-same) ("P" . git-blame-previous-same)
                   ("<ret>" . git-blame-show) ("o" . git-blame-show-beside)
                   ("<space>" . git-blame-show-beside)
                   ("b" . git-blame-before) ("w" . git-blame-copy-hash)
                   ("g" . git-blame-refresh) ("?" . describe-mode) ("q" . git-blame-quit)))
  (define-key 'git-blame-mode (car binding) (cdr binding)))

;; The `menus' page.
(dolist (entry '(("Show the Commit" . git-blame-show)
                 ("The File Before It" . git-blame-before)
                 ("Next Lines" . git-blame-next) ("Previous Lines" . git-blame-previous)
                 ("Next of This Commit" . git-blame-next-same)
                 ("Previous of This Commit" . git-blame-previous-same)
                 ("Copy the Hash" . git-blame-copy-hash)
                 ("--blame" . nil) ("Refresh" . git-blame-refresh) ("Close" . git-blame-quit)))
  (menu-bar-add (list "Blame" (car entry)) (cdr entry) nil :mode 'git-blame-mode))
(context-menu-add 'git-blame-mode "Show the Commit" 'git-blame-show)
(context-menu-add 'git-blame-mode "The File Before It" 'git-blame-before)

(define-face 'git-blame nil "bright-black")

(log "git-blame loaded")
(provide 'git-blame)
