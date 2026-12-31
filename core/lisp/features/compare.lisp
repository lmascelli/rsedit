;;; compare --- two texts side by side, compared again as either is edited.
;;;
;;; `compare-files', `compare-buffers' and `compare-buffer-with-file' open a
;;; tab with the two texts in windows that scroll together: what is different
;;; is marked in each, and rows of filler keep the rest side by side. The
;;; texts are the buffers themselves, edited, undone and saved as ever; each
;;; change is compared at once, and a key copies a difference from one to the
;;; other. User manual: the `compare' page.
;;; Design: `doc/architettura-editor.typ, <mod-compare>`.

(require 'commands)
(require 'debug)
(require 'diff)

;; On in the two buffers while their comparison is on the screen, for its keys.
(make-minor-mode 'compare-mode "Compare")
(minor-mode--distributed-policy 'compare-mode 'allow 'view)

(defvar compare-line-numbers t
  "Whether the lines of the two texts are numbered while they are compared,
each with the numbers it has in its own.")

(defvar compare-filler "╱"
  "What the rows are filled with where a text has no lines beside those of the
other: a string, written over and over to the window's edge.")

(defconst compare--slow 0.03
  "How many seconds a comparison may take to be made again at every change;
one that takes longer waits for a pause.")

;; ---------------------------------------------------------------------------
;; A comparison is a tab
;; ---------------------------------------------------------------------------
;;
;; What is known of a comparison is a hash table kept with its tab. :old and
;; :new are the names of its buffers, :old-window and :new-window the windows
;; they are in, the first on the left; :blocks, a vector, what `compare-texts'
;; last gave; :space the blanks that make no difference; :saved the file whose
;; text :old is, for a buffer beside its own file; :before how the two buffers
;; were; :shown whether they are marked, which they are only while the tab is
;; on the screen; :slow and :timer whether a change waits for a pause, and the
;; timer that waits; :points where point was last put beside point.

(tab-set-transient 'compare--state t)

(defun compare--state (&optional tab)
  "Return what is known of the comparison of TAB, the selected one by default,
or nil."
  (tab-get 'compare--state tab))

(defun compare--side (state &optional buffer)
  "Return which side of STATE BUFFER is, the current one by default: :old, :new
or nil."
  (let ((buffer (or buffer (current-buffer))))
    (cond ((null state) nil)
          ((equal buffer (gethash :new state)) :new)
          ((equal buffer (gethash :old state)) :old))))

(defun compare--other (side)
  "Return the side beside SIDE."
  (if (eq side :old) :new :old))

(defun compare--part (block side)
  "Return (START END LINE COUNT), what BLOCK has on SIDE."
  (if (eq side :old)
      (list (nth 0 block) (nth 1 block) (nth 4 block) (nth 5 block))
    (list (nth 2 block) (nth 3 block) (nth 6 block) (nth 7 block))))

(defun compare--drop (buffer)
  "Kill BUFFER when it is a version made only to be compared."
  (when (with-current-buffer buffer (lambda () (buffer-get 'compare-version)))
    (kill-buffer buffer)))

;; ---------------------------------------------------------------------------
;; Drawing it
;; ---------------------------------------------------------------------------

(defun compare--blocks (old new space)
  "Return the blocks by which the buffer NEW differs from OLD, but for the
blanks SPACE says, all of each compared even when it is narrowed."
  (let ((whole (lambda (name)
                 (with-current-buffer name
                   (lambda ()
                     (save-restriction (widen) (list name (point-min) (point-max))))))))
    (compare-texts (funcall whole old) (funcall whole new) nil :ignore-space space)))

(defun compare--text (buffer part)
  "Return the text BUFFER has in PART of a difference."
  (with-current-buffer buffer
    (lambda () (save-restriction (widen) (buffer-substring (nth 0 part) (nth 1 part))))))

(defun compare--mark-spans (buffer part spans face)
  "Mark in FACE the SPANS of BUFFER that `diff--words' found in PART."
  (with-current-buffer buffer
    (lambda ()
      (remove-overlays 'compare-word (nth 0 part) (nth 1 part))
      (dolist (span spans)
        (make-overlay (+ (nth 0 part) (nth 0 span)) (+ (nth 0 part) (nth 1 span))
                      face 1 'compare-word)))))

(defun compare--mark-words (state block)
  "Mark in the two buffers of STATE the words by which the lines of BLOCK
differ, unless one side has no lines: every word would be."
  (let ((old (compare--part block :old)) (new (compare--part block :new)))
    (when (and diff-refine (> (nth 3 old) 0) (> (nth 3 new) 0))
      (let ((words (diff--words (compare--text (gethash :old state) old)
                                (compare--text (gethash :new state) new)
                                (gethash :space state))))
        (compare--mark-spans (gethash :old state) old (nth 0 words) 'compare-removed-word)
        (compare--mark-spans (gethash :new state) new (nth 1 words) 'compare-added-word)))))

(defun compare--fill (part rows)
  "Leave ROWS rows of filler where PART, what the current buffer has of a
difference, ends."
  (let* ((start (nth 0 part)) (end (nth 1 part)) (empty (= (nth 3 part) 0))
         ;; Lines missing after a last one with no newline have none to be
         ;; above of.
         (above (and empty (or (= start 0) (equal (char-before start) 10)))))
    (make-virtual-text (if empty start (- end 1)) (make-string (- rows 1) "\n")
                       'compare-filler 0 'compare
                       :rows (if above 'above 'below) :fill compare-filler)))

(defun compare--clear ()
  "Take the marks of a comparison off the current buffer."
  (remove-overlays 'compare)
  (remove-overlays 'compare-word)
  (clear-virtual-text 'compare))

(defun compare--draw-side (state side)
  "Mark the lines that are different in the buffer of SIDE of STATE."
  (let ((face (if (eq side :old) 'compare-removed 'compare-added))
        (alone (if (eq side :old) '("-" diff-removed) '("+" diff-added))))
    (with-current-buffer (gethash side state)
      (lambda ()
        (compare--clear)
        (mapc (lambda (block)
                (let* ((part (compare--part block side))
                       (across (nth 3 (compare--part block (compare--other side))))
                       (missing (- across (nth 3 part))))
                  (when (> (nth 3 part) 0)
                    (make-overlay (nth 0 part) (nth 1 part) face 0 'compare :extend t
                                  :sign (if (= across 0) alone '("~" diff-changed))))
                  (when (> missing 0) (compare--fill part missing))))
              (gethash :blocks state))))))

(defun compare--update (state)
  "Compare the two texts of STATE again, and mark what is different."
  (let ((began (float-time)) (timer (gethash :timer state))
        (blocks (compare--blocks (gethash :old state) (gethash :new state)
                                 (gethash :space state))))
    (when timer (cancel-timer timer))
    (puthash :timer nil state)
    (when (and (null blocks) (> (length (gethash :blocks state)) 0))
      (message "No differences left"))
    (puthash :blocks (apply 'vector blocks) state)
    (compare--draw-side state :old)
    (compare--draw-side state :new)
    (dolist (block (take diff--refine-limit blocks)) (compare--mark-words state block))
    (puthash :slow (> (- (float-time) began) compare--slow) state)
    (compare--follow t)))

(defun compare--up-to-date (state)
  "Compare again at once the texts of STATE, if a change waits to be."
  (when (gethash :timer state) (compare--update state)))

(defun compare--changed (buffer key)
  "Compare again, as BUFFER, watched under KEY, has changed: now, or at the
first pause when the texts take long."
  (let ((state (compare--state)))
    (when (and state (gethash :shown state) (compare--side state buffer))
      (with-current-buffer buffer (lambda () (track-changes-begin key 'compare--changed)))
      (cond ((not (gethash :slow state)) (compare--update state))
            ((null (gethash :timer state))
             (puthash :timer (run-with-idle-timer 0.3 nil 'compare--paused) state))))))

(defun compare--paused ()
  "Compare again the texts of the selected tab, which changed a moment ago."
  (let ((state (compare--state)))
    (when (and state (gethash :shown state)) (compare--up-to-date state))))

;; ---------------------------------------------------------------------------
;; Point in both
;; ---------------------------------------------------------------------------

(defun compare--last-block (blocks side line)
  "Return the index of the last of BLOCKS that begins at LINE of SIDE or above
it, or nil."
  (let ((low 0) (high (length blocks)) (at (if (eq side :old) 4 6)))
    (while (< low high)
      (let ((middle (floor (/ (+ low high) 2))))
        (if (<= (nth at (aref blocks middle)) line)
            (setq low (+ middle 1))
          (setq high middle))))
    (when (> low 0) (- low 1))))

(defun compare--line-across (blocks side line)
  "Return the line of the other text that is beside LINE of SIDE, the two being
different by BLOCKS, a vector."
  (let ((index (compare--last-block blocks side line)))
    (if (null index)
        line
      (let* ((here (compare--part (aref blocks index) side))
             (there (compare--part (aref blocks index) (compare--other side)))
             (down (- line (nth 2 here))))
        (if (< down (nth 3 here))
            (+ (nth 2 there) (min down (max 0 (- (nth 3 there) 1))))
          (+ (nth 2 there) (nth 3 there) (- down (nth 3 here))))))))

(defun compare--follow (&optional again)
  "Take point in the other window to the line beside this one's, for it to be
there when the window is changed, unless it was taken there already and point
has not moved since; AGAIN, in any case."
  (let* ((state (compare--state)) (side (compare--side state))
         (here (selected-window)) (window (and side (compare--window state side)))
         (there (and side (compare--window state (compare--other side)))))
    (when (and side (gethash :shown state) (equal here window) there
               (or again (not (equal (point) (plist-get (gethash :points state) side)))))
      (let ((line (compare--line-across (gethash :blocks state) side
                                        (line-number-at-pos (point) t)))
            (column (- (point) (line-beginning-position))) (from (point)) (to nil))
        ;; Each window keeps a point of its own, which is where point is when
        ;; the window is left.
        (select-window there)
        (unless (use-region-p) (goto-char (line-column-to-position line column)))
        (setq to (point))
        (select-window here)
        (puthash :points (list side from (compare--other side) to) state)))))

(defun compare--window (state side)
  "Return the window that has the text of SIDE of STATE, or nil when it shows
something else now."
  (let ((window (gethash (if (eq side :old) :old-window :new-window) state)))
    (when (equal (window-buffer window) (gethash side state)) window)))

(add-hook 'compare-mode "post-command-hook" 'compare--follow-point)

(defun compare--follow-point ()
  "Take point in the other text along with this one's, after a command."
  (compare--follow))

;; ---------------------------------------------------------------------------
;; On the screen, and off it
;; ---------------------------------------------------------------------------

(defun compare--turn (mode on)
  "Turn the minor mode MODE on in the current buffer, or off when ON is nil."
  (if on (minor-mode-on mode) (minor-mode-off mode)))

(defun compare--prepare (buffer)
  "Get BUFFER ready to be compared, and return how it was: whether it had the
column of the signs, its folds that were closed, and the minor modes turned on
or off, each (MODE . ON) as it was."
  (with-current-buffer buffer
    (lambda ()
      (widen)
      (let ((signs (buffer-get 'sign-column)) (modes nil)
            (folds (seq-filter 'fold-closed-p (folds-in (point-min) (point-max)))))
        (minor-mode-on 'compare-mode)
        ;; What takes no row in one text, or more than one, would leave the
        ;; other's rows beside the wrong ones.
        (mapc 'open-fold folds)
        (dolist (wanted (append (when compare-line-numbers '((display-line-numbers-mode . t)))
                                '((visual-line-mode . nil))))
          ;; An error is a mode that is not there: its module is not loaded.
          (ignore-errors
            (unless (eq (minor-mode-p (car wanted)) (cdr wanted))
              (compare--turn (car wanted) (cdr wanted))
              (push (cons (car wanted) (not (cdr wanted))) modes))))
        (buffer-put 'sign-column t)
        (track-changes-begin 'compare 'compare--changed)
        (list signs folds modes)))))

(defun compare--restore (buffer before)
  "Leave BUFFER as it was, which BEFORE says as `compare--prepare' does."
  (with-current-buffer buffer
    (lambda ()
      (track-changes-end 'compare)
      (compare--clear)
      (minor-mode-off 'compare-mode)
      (buffer-put 'sign-column (nth 0 before))
      (mapc 'close-fold (nth 1 before))
      (dolist (mode (nth 2 before)) (compare--turn (car mode) (cdr mode))))))

(defun compare--show (state)
  "Mark the two texts of STATE, whose tab is on the screen."
  (puthash :before (mapcar (lambda (side) (compare--prepare (gethash side state)))
                           '(:old :new))
           state)
  (puthash :shown t state)
  (compare--update state))

(defun compare--hide (state)
  "Leave the two buffers of STATE as they were before it was shown."
  (when (gethash :shown state)
    (puthash :shown nil state)
    (when (gethash :timer state) (cancel-timer (gethash :timer state)))
    (puthash :timer nil state)
    (let ((before (gethash :before state)))
      (dolist (side '(:old :new))
        (when (member (gethash side state) (all-buffer-names))
          (compare--restore (gethash side state) (car before)))
        (setq before (cdr before))))))

(defun compare--windows-changed ()
  "End the comparison of the selected tab when one of its two windows has been
closed; one with the same text will do in its place."
  (let ((state (compare--state)))
    (when (and state (gethash :shown state))
      (dolist (key '(:old-window :new-window))
        (unless (member (gethash key state) (window-list))
          (let* ((buffer (gethash (if (eq key :old-window) :old :new) state))
                 (window (seq-find (lambda (window) (equal (window-buffer window) buffer))
                                   (window-list))))
            (puthash key window state)
            (when window (set-window-scroll-group window 'compare)))))
      (unless (and (gethash :old-window state) (gethash :new-window state))
        (compare--end (selected-tab))))))

(add-hook nil "window-configuration-change-hook" 'compare--windows-changed)

(defun compare--end (tab &optional closing)
  "End the comparison of TAB. The versions made for it go too, but for the
buffer CLOSING, which is going already."
  (let ((state (compare--state tab)))
    (when state
      (tab-put 'compare--state nil tab)
      (compare--hide state)
      (dolist (side '(:old :new))
        (let ((buffer (gethash side state)))
          (when (and (not (equal buffer closing)) (member buffer (all-buffer-names)))
            (compare--drop buffer)))))))

(defun compare--close (tab &optional closing)
  "End the comparison of TAB, as `compare--end' does, and close the tab, or
leave one window in it when it is the last."
  (compare--end tab closing)
  (unless (tab-close tab) (delete-other-windows)))

(defun compare--tab-closing ()
  "End the comparison of a tab that is about to close."
  (compare--end closing-tab))

(defun compare--tab-selected ()
  "Mark the texts of the tab just selected, and no longer those of the one
left."
  (let ((left (and previous-tab (compare--state previous-tab))) (state (compare--state)))
    (when left (compare--hide left))
    (when state (compare--show state))))

(add-hook nil "before-close-tab-hook" 'compare--tab-closing)
(add-hook nil "after-select-tab-hook" 'compare--tab-selected)

(defun compare--tabs (buffer)
  "Return the tabs with a comparison BUFFER is a side of."
  (seq-filter (lambda (tab) (compare--side (compare--state tab) buffer)) (tab-list)))

(defun compare--buffer-closing ()
  "End the comparisons of the current buffer, which is about to close."
  (dolist (tab (compare--tabs (current-buffer))) (compare--close tab (current-buffer))))

(defun compare--buffer-renamed ()
  "Know the current buffer by its new name in the comparisons it is in."
  (dolist (tab (compare--tabs renamed-buffer-old-name))
    (let ((state (compare--state tab)))
      (puthash (compare--side state renamed-buffer-old-name) (current-buffer) state))))

(defun compare--mode-changed ()
  "Mark the current buffer again when it is compared: a new major mode has
turned its minor modes off."
  (let ((state (compare--state)))
    (when (and (compare--side state) (gethash :shown state))
      (compare--hide state)
      (compare--show state))))

(add-hook nil "before-close-hook" 'compare--buffer-closing)
(add-hook nil "after-rename-buffer-hook" 'compare--buffer-renamed)
(add-hook nil "after-change-major-mode-hook" 'compare--mode-changed)

(defcommand compare-quit () nil
  "Close this comparison and its tab. The two texts stay as they are, with
what was changed in them, saved or not."
  (if (compare--state)
      (compare--close (selected-tab))
    (message "No comparison in this tab")))

;; ---------------------------------------------------------------------------
;; Starting one
;; ---------------------------------------------------------------------------

(defun compare-version (name text mode directory)
  "Make a read-only buffer that has TEXT, a version of a file that is not a
file itself, in the major mode MODE and with DIRECTORY as its own, for
`compare-buffers' to show beside another: it goes when the comparison does.
Return its name, NAME or NAME<2> and so on when that is taken.

Example:
  (compare-buffers (compare-version \"notes (old)\" text 'markdown-mode \"~/\")
                   \"notes\")"
  (let ((names (all-buffer-names)) (free name) (number 1))
    (while (member free names)
      (setq number (+ number 1) free (format "%s<%d>" name number)))
    (buffer-create free :mode mode)
    (with-current-buffer free
      (lambda ()
        (set-buffer-directory directory)
        (insert text)
        (goto-char (point-min))
        (set-buffer-modified-p nil)
        (set-buffer-read-only t)
        (buffer-put 'compare-version t)))
    free))

(defun compare--new-tab ()
  "Make a tab for a comparison, and return its number, or nil."
  (let ((names (mapcar 'tab-name (tab-list))) (name "compare") (number 1))
    (while (member name names)
      (setq number (+ number 1) name (format "compare %d" number)))
    (tab-new name)))

(defun compare--count (state)
  "Return what is said of how many differences STATE has."
  (let ((count (length (gethash :blocks state))))
    (cond ((= count 0) "No differences left")
          ((= count 1) "1 difference")
          (t (format "%d differences" count)))))

(defun compare--refused (old new)
  "Return why the buffers OLD and NEW cannot be compared, or nil."
  (cond ((equal old new) (format "%s is the same text on both sides" old))
        ((minor-mode-refusal 'compare-mode old))
        ((minor-mode-refusal 'compare-mode new))
        ((null (compare--blocks old new diff-ignore-space))
         (format "No differences between %s and %s" old new))))

(defun compare--start (old new line saved)
  "Compare the buffers OLD and NEW side by side in a tab of their own, with
point at the first difference from LINE of NEW on; SAVED is the file OLD has
the text of. Return the tab, or nil when there is nothing to show, which is
said."
  (let* ((refusal (compare--refused old new))
         (tab (unless refusal (compare--new-tab))) (state (make-hash-table)))
    (if (null tab)
        (progn (compare--drop old)
               (compare--drop new)
               (when refusal (message "%s" refusal))
               nil)
      (puthash :old old state)
      (puthash :new new state)
      (puthash :space diff-ignore-space state)
      (puthash :saved saved state)
      (switch-to-buffer old)
      (puthash :old-window (selected-window) state)
      (split-window-right)
      (other-window 1)
      (switch-to-buffer new)
      (puthash :new-window (selected-window) state)
      (dolist (key '(:old-window :new-window))
        (set-window-scroll-group (gethash key state) 'compare))
      (tab-put 'compare--state state)
      (compare--show state)
      (compare--go-to-line state line)
      (message "%s: M-n M-p go to them, %sC-c = q closes" (compare--count state)
               (if (and (buffer-read-only-p old) (buffer-read-only-p new)) ""
                 "C-c > C-c < copy, "))
      tab)))

(defun compare--go-to-line (state line)
  "Go to the first difference of STATE from LINE of the new text on, or to the
last when there are none."
  (goto-line (max 1 (or line 1)))
  (unless (compare--at state :new) (or (compare--move 1) (compare--move -1)))
  (compare--follow))

(defun compare--select (tab line)
  "Go to TAB, whose comparison is open already, and with LINE to that line of
its new text; return TAB."
  (tab-select tab)
  (let ((window (compare--window (compare--state) :new)))
    (when (and window line)
      (select-window window)
      (compare--go-to-line (compare--state) line)))
  tab)

(defcommand compare-buffers (old new &optional line) ("bOld buffer: " "bNew buffer: ")
  "Show the buffers OLD and NEW side by side in a tab of their own, with what
is different marked in both. Either is edited there as anywhere, and compared
again as it changes; `compare-copy-right' and `compare-copy-left' copy a
difference to the other. Point goes to the first difference, or from Lisp to
the first from LINE of NEW on. Return the tab, or nil when nothing differs."
  (let ((missing (seq-find (lambda (name) (not (member name (all-buffer-names))))
                           (list old new)))
        (open (seq-find (lambda (tab) (eq (compare--side (compare--state tab) new) :new))
                        (compare--tabs old))))
    (cond (missing (message "No buffer %s" missing) nil)
          ((and open (not (equal old new))) (compare--select open line))
          (t (compare--start old new line nil)))))

(defun compare--with-text (target then)
  "Call THEN with the name of the buffer that has the text of TARGET, as
`diff--with-buffer' does; one made for it, when it is a version of the past,
goes with the comparison."
  (let ((there (all-buffer-names)))
    (diff--with-buffer
     target
     (lambda (name)
       (when (and (eq (car target) 'version) (not (member name there)))
         (buffer-put 'compare-version t name))
       (funcall then name)))))

(defun compare--with-both (old new then)
  "Call THEN with the names of the buffers that have the texts of OLD and NEW,
targets as the diff module has them, opened when no buffer has them yet."
  (compare--with-text
   old
   (lambda (name)
     (compare--with-text
      new
      (lambda (other)
        ;; The buffer of a file goes by another name once a second file of that
        ;; name is open.
        (funcall then (if (eq (car old) 'file) (get-file-buffer (cdr old)) name) other))))))

(defun compare--file-beside (path other)
  "Return PATH, or the file named as OTHER in it when it is a directory."
  (if (file-directory-p path) (file-name-concat path (file-name-nondirectory other)) path))

(defcommand compare-files (old new) ("fOld file: " "fNew file: ")
  "Open the files OLD and NEW and show them side by side, as `compare-buffers'
does. A directory stands for the file of the other's name in it."
  (let* ((old (expand-file-name old)) (new (expand-file-name new))
         (from (compare--file-beside old new)) (to (compare--file-beside new old))
         (missing (seq-find (lambda (path)
                              (not (or (get-file-buffer path) (file-exists-p path))))
                            (list from to))))
    (cond
     ((and (file-directory-p old) (file-directory-p new))
      (message "Both are directories: M-x diff-directories compares them"))
     (missing (message "%s is not there" (abbreviate-file-name missing)))
     (t (compare--with-both (cons 'file from) (cons 'file to) 'compare-buffers)))))

(defcommand compare-buffer-with-file () nil
  "Show this buffer beside its file as it was last saved, as `compare-buffers'
does: what you have changed since, any part of which `compare-copy-right'
takes back. Saving brings the other side up to date."
  (let* ((file (buffer-file-name)) (buffer (current-buffer))
         (line (line-number-at-pos (point) t))
         (open (seq-find (lambda (tab) (equal (gethash :saved (compare--state tab)) file))
                         (compare--tabs buffer))))
    (cond
     ((null file) (message "This buffer visits no file"))
     (open (compare--select open line))
     ((not (file-exists-p file)) (message "%s is not on disk yet" (abbreviate-file-name file)))
     (t
      (let ((text (read-file-to-string file)))
        (if (null text)
            (message "Cannot read %s" (abbreviate-file-name file))
          (compare--start (compare-version (concat buffer " (saved)") text (major-mode)
                                           (buffer-directory))
                          buffer line file)))))))

(defun compare--rewrite (version replacements)
  "Make REPLACEMENTS, as `replace-regions' takes them, in the text of VERSION,
which is still read-only then."
  (with-current-buffer version
    (lambda ()
      (set-buffer-read-only nil)
      (replace-regions replacements)
      (set-buffer-modified-p nil)
      (set-buffer-read-only t))))

(defun compare--file-changed ()
  "Compare again, as this buffer has just been saved in its file or has read it
again, with what the file has now when the other text is a copy of it."
  (let* ((state (compare--state)) (file (and state (gethash :saved state)))
         (text (and file (equal file (buffer-file-name)) (read-file-to-string file))))
    (when text
      (let ((saved (gethash :old state)))
        (compare--rewrite saved
                          (with-current-buffer saved
                            (lambda () (diff-replacements (point-min) (point-max) text))))))
    (when (compare--side state) (compare--update state))))

(add-hook 'compare-mode "after-save-hook" 'compare--file-changed)
(add-hook 'compare-mode "after-revert-hook" 'compare--file-changed)

;; ---------------------------------------------------------------------------
;; From a diff
;; ---------------------------------------------------------------------------

(defun compare--copy-of (buffer said replacements)
  "Return a version of the text of BUFFER, called as it is and SAID, with
REPLACEMENTS made, as `replace-regions' takes them."
  (let ((version (with-current-buffer buffer
                   (lambda ()
                     (save-restriction
                       (widen)
                       (compare-version (format "%s (%s)" buffer said)
                                        (buffer-substring (point-min) (point-max))
                                        (major-mode) (buffer-directory)))))))
    (compare--rewrite version replacements)
    version))

(defun compare--patch (file)
  "Show the file that FILE, one of a patch, is about beside what the patch
makes of it, or beside what it was when the patch is in already."
  (let ((pairs (diff--entries (diff--hunks file))))
    (cond
     ((null pairs) (message "No hunks for this file"))
     ((null (plist-get (car (car pairs)) :old-line))
      (message "The diff of a merge has more than one old side"))
     (t
      (diff--with-target
       file nil
       (lambda (target)
         (if (and (eq (car target) 'file)
                  (not (or (get-file-buffer (cdr target)) (file-exists-p (cdr target)))))
             (message "%s is not there: the patch makes it" (diff--target-name target))
           (diff--with-buffer
            target
            (lambda (buffer)
              (let* ((plan (lambda (reverse)
                             (with-current-buffer buffer
                               (lambda ()
                                 (save-restriction
                                   (widen) (diff--plan pairs nil nil reverse))))))
                     (in (funcall plan nil)) (out (if (car in) nil (funcall plan t))))
                (cond ((car in)
                       (compare-buffers buffer (compare--copy-of buffer "patched" (nth 1 in))))
                      ((car out)
                       (compare-buffers (compare--copy-of buffer "before" (nth 1 out)) buffer))
                      (t (message "%s does not have these lines as the diff does"
                                  buffer)))))))))))))

(defun compare--targets (old new line)
  "Show side by side the two sides OLD and NEW of a diff, each a target as the
diff module has them, at LINE of the new one."
  (let ((fixed (seq-find (lambda (target) (eq (car target) 'none)) (list old new))))
    (cond
     ((or (null old) (null new)) (message "Only one of the two sides has this file"))
     (fixed (message "%s" (cdr fixed)))
     ((eq (car old) 'saved)
      (diff--with-buffer
       new (lambda (buffer) (with-current-buffer buffer 'compare-buffer-with-file))))
     (t (compare--with-both old new (lambda (old new) (compare-buffers old new line)))))))

(defcommand compare-diff-file () nil
  "Show side by side the two versions of the file point is on, in a comparison
or in the list of two directories. In a patch, the file as it is and as the
patch would make it, or as it was before when the patch is in already."
  (let ((mode (major-mode)))
    (if (eq mode 'diff-directories-mode)
        (let ((row (diff--row)))
          (if row
              (apply 'compare--targets (append (mapcar 'car (diff--row-sides row)) '(1)))
            (message "No file on this line")))
      (let* ((line (line-number-at-point)) (file (diff--item-at 0 line))
             (hunk (diff--hunk-at line)))
        (cond
         ((null file) (message "No file here"))
         ((eq mode 'diff-mode) (compare--patch file))
         ((member "/dev/null" (diff--names file)) (compare--targets nil nil nil))
         (t
          (compare--targets (diff--target file nil t) (diff--target file t t)
                            (when (and hunk (plist-get hunk :new-line))
                              (+ (plist-get hunk :new-line)
                                 (cdr (diff--place hunk line t)))))))))))

;; ---------------------------------------------------------------------------
;; From one difference to the next, and from one side to the other
;; ---------------------------------------------------------------------------

(defun compare--at (state side &optional line)
  "Return the index of the difference point's line is in, on SIDE of STATE, or
LINE is, or nil: one with no lines on this side is at the line it goes before."
  (let* ((line (or line (line-number-at-pos (point) t))) (blocks (gethash :blocks state))
         (index (compare--last-block blocks side line)))
    (cond
     ((and index
           (let ((part (compare--part (aref blocks index) side)))
             (< line (+ (nth 2 part) (max 1 (nth 3 part))))))
      index)
     ;; Lines missing after a last one with no newline go before none.
     ((and (> (length blocks) 0)
           (let ((part (compare--part (aref blocks (- (length blocks) 1)) side)))
             (and (= (nth 3 part) 0) (= (nth 2 part) (+ line 1)))))
      (when (= line (line-number-at-pos (point-max) t)) (- (length blocks) 1))))))

(defun compare--go (blocks side count)
  "Go COUNT of BLOCKS on from point's line on SIDE, or back when it is negative,
and return the index of the one reached, or nil when there are not so many."
  (let* ((line (line-number-at-pos (point) t)) (at (if (eq side :old) 4 6))
         (here (compare--last-block blocks side line))
         (next (cond ((> count 0) (+ (if here here -1) count))
                     ((null here) -1)
                     ;; From inside one, its own first line comes first.
                     ((< (nth at (aref blocks here)) line) (+ here count 1))
                     (t (+ here count)))))
    (when (and (>= next 0) (< next (length blocks)))
      (goto-char (nth 0 (compare--part (aref blocks next) side)))
      next)))

(defun compare--move (count)
  "Go COUNT differences on in the current text, or back when it is negative,
and return the index of the one reached, or nil when there are not so many."
  (let* ((state (compare--state)) (side (compare--side state)))
    (when side
      (compare--up-to-date state)
      (compare--go (gethash :blocks state) side count))))

(defun compare--step (count)
  "Go COUNT differences on, or back, and say which of how many it is."
  (let ((state (compare--state)))
    (if (null (compare--side state))
        (message "No comparison here")
      (let ((index (compare--move count)) (total (length (gethash :blocks state))))
        (when (and index (>= index diff--refine-limit))
          (compare--mark-words state (aref (gethash :blocks state) index)))
        (if index
            (message "Difference %d of %d" (+ index 1) total)
          (message (cond ((= total 0) "No differences left")
                         ((> count 0) "No more differences")
                         (t "No earlier differences"))))))))

(defcommand compare-next (&optional n) ("p")
  "Go to the next difference of the two texts side by side, or N on."
  (compare--step (or n 1)))

(defcommand compare-previous (&optional n) ("p")
  "Go to the first line of this difference of the two texts side by side, or
of the one before when point is there, or N back."
  (compare--step (- (or n 1))))

(defun compare--region (&optional mark point)
  "Return (FROM . TO), the lines the region touches, or the text between the
positions MARK and POINT when they are given, whose ends reach past the buffer's
when it does."
  (let* ((start (if mark (min mark point) (region-beginning)))
         (end (if mark (max mark point) (region-end)))
         (from (line-number-at-pos start t)) (to (line-number-at-pos end t)))
    (cons (if (= start (point-min)) 0 from)
          (cond ((= end (point-max)) (+ to 1))
                ;; A region that ends where a line starts has none of it.
                ((and (> end start) (equal (char-before end) 10)) (- to 1))
                (t to)))))

(defun compare--touched (line count region)
  "Return (FIRST LAST), which of COUNT lines from LINE on are in REGION, as
`compare--region' gives it: counted from 0, LAST left out and past them all when
every one is; or nil when none is. When COUNT is 0, REGION has to be over the
place where there are none."
  (let ((first (max 0 (- (car region) line)))
        (last (min count (+ (- (cdr region) line) 1))))
    (cond ((= count 0)
           (when (and (< (car region) line) (<= line (cdr region))) '(0 1000000000)))
          ((and (= first 0) (= last count)) '(0 1000000000))
          ((< first last) (list first last)))))

(defun compare--rows (part first last)
  "Return (START END), where the lines of PART from its FIRST up to LAST, which
is left out, are in the current buffer: both counted from 0, no further than
it has."
  (let* ((count (nth 3 part))
         (at (lambda (row)
               (cond ((<= row 0) (nth 0 part))
                     ((>= row count) (nth 1 part))
                     (t (line-column-to-position (+ (nth 2 part) row) 0))))))
    (list (funcall at first) (funcall at last))))

(defun compare--replacement (part first last text)
  "Return what `replace-regions' takes to have TEXT, lines of another text, in
the current buffer in place of the lines of PART from FIRST up to LAST, or nil
when that changes nothing."
  (save-restriction
    (widen)
    (let* ((place (compare--rows part first last)) (start (nth 0 place)) (end (nth 1 place)))
      (unless (equal text (buffer-substring start end))
        ;; Lines go in whole: a last one with no newline gets one when others
        ;; follow it, on either side.
        (list start end
              (concat (if (and (> start 0) (not (equal text ""))
                               (not (equal (char-before start) 10)))
                          "\n"
                        "")
                      text
                      (if (and (< end (point-max)) (not (equal text ""))
                               (not (string-suffix-p "\n" text)))
                          "\n"
                        "")))))))

(defun compare--piece (state block to first last)
  "Return what `replace-regions' takes to have in the buffer of the side TO of
STATE what the other has of BLOCK, its lines from FIRST up to LAST, or nil when
that changes nothing."
  (let* ((from (compare--other to))
         (text (with-current-buffer (gethash from state)
                 (lambda ()
                   (save-restriction
                     (widen)
                     (apply 'buffer-substring
                            (compare--rows (compare--part block from) first last)))))))
    (with-current-buffer (gethash to state)
      (lambda () (compare--replacement (compare--part block to) first last text)))))

(defun compare--chosen (blocks side index region)
  "Return the differences a command is about, each (BLOCK FIRST LAST), the lines
of it from FIRST up to LAST: the one of BLOCKS at INDEX, if any, or, with REGION,
as `compare--region' gives it, those it touches in the text of SIDE, only the
lines in it."
  (if (null region)
      (when index (list (list (aref blocks index) 0 1000000000)))
    (let ((chosen nil))
      (mapc (lambda (block)
              (let* ((part (compare--part block side))
                     (rows (compare--touched (nth 2 part) (nth 3 part) region)))
                (when rows (push (cons block rows) chosen))))
            blocks)
      (reverse chosen))))

(defun compare--copy (to)
  "Copy the difference at point, or what the region has of them, to the side
TO, in place of what it has there."
  (let* ((state (compare--state)) (side (compare--side state)))
    (cond
     ((null side) (message "No comparison here"))
     ((buffer-read-only-p (gethash to state))
      (message "%s is read-only" (gethash to state)))
     (t
      (compare--up-to-date state)
      (let* ((chosen (compare--chosen (gethash :blocks state) side (compare--at state side)
                                      (when (use-region-p) (compare--region))))
             (pieces (seq-remove 'null
                                 (mapcar (lambda (one)
                                           (compare--piece state (nth 0 one) to
                                                           (nth 1 one) (nth 2 one)))
                                         chosen))))
        (if (null pieces)
            (message (if (= (length (gethash :blocks state)) 0)
                         "No differences left"
                       "No difference here"))
          (with-current-buffer (gethash to state) (lambda () (replace-regions pieces)))
          (deactivate-mark)
          (message "%s copied to %s"
                   (cond ((cdr chosen) (format "%d differences" (length chosen)))
                         ((= (nth 2 (car chosen)) 1000000000) "Difference")
                         (t "Lines"))
                   (gethash to state))))))))

(defcommand compare-copy-right () nil
  "Copy the difference point is at from the text on the left to the one on the
right, in place of what is there. With a region, copy every difference it
touches, and of one it only has some lines of, those lines."
  (compare--copy :new))

(defcommand compare-copy-left () nil
  "Copy the difference point is at from the text on the right to the one on
the left, in place of what is there: see `compare-copy-right'."
  (compare--copy :old))

(defcommand compare-cycle-space () nil
  "Take no account of the blanks at the end of a line in this comparison,
then of how many blanks there are, then of any blank, then of none again."
  (let ((state (compare--state)))
    (if (null state)
        (message "No comparison in this tab")
      (let ((next (diff--next-space (gethash :space state))))
        (puthash :space next state)
        (compare--update state)
        (message "%s: %s" (diff--space-said next) (downcase (compare--count state)))))))

;; ---------------------------------------------------------------------------
;; Keys, menu and faces
;; ---------------------------------------------------------------------------

(dolist (binding '(("M-n" . compare-next) ("M-p" . compare-previous)
                   ("C-c >" . compare-copy-right) ("C-c <" . compare-copy-left)
                   ("C-c = w" . compare-cycle-space) ("C-c = q" . compare-quit)))
  (define-key 'compare-mode (car binding) (cdr binding)))

;; The Compare menu, on the bar of the two texts: the `menus' page.
(menu-bar-add '("Compare" "Next Difference") 'compare-next nil :mode 'compare-mode)
(menu-bar-add '("Compare" "Previous Difference") 'compare-previous nil :mode 'compare-mode)
(menu-bar-add '("Compare" "--copy") nil nil :mode 'compare-mode)
(menu-bar-add '("Compare" "Copy to the Right") 'compare-copy-right nil :mode 'compare-mode)
(menu-bar-add '("Compare" "Copy to the Left") 'compare-copy-left nil :mode 'compare-mode)
(menu-bar-add '("Compare" "--view") nil nil :mode 'compare-mode)
(menu-bar-add '("Compare" "Cycle Blanks Ignored") 'compare-cycle-space nil
              :mode 'compare-mode)
(menu-bar-add '("Compare" "Close") 'compare-quit nil :mode 'compare-mode)

;; The sign in the margin says what the colour does: - and + for lines only
;; one text has, ~ for lines that are not the same.
(define-face 'compare-removed "red")
(define-face 'compare-added "green")
(define-face 'compare-removed-word "red" nil '("reverse"))
(define-face 'compare-added-word "green" nil '("reverse"))
(define-face 'compare-filler "bright-black")

(log "compare loaded")
(provide 'compare)
