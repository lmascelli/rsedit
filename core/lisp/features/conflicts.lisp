;;; conflicts --- which of two versions stays, where a merge has left both.
;;;
;;; What puts two versions of a file together leaves both where it cannot tell
;;; which is right, between lines of <<<<<<< and >>>>>>>. `conflicts-mode' shows
;;; them in two colours, goes from one to the next, and keeps the one you say.
;;;
;;; User manual: the `conflicts' page.
;;; Design: `doc/architettura-editor.typ, <mod-conflicts>`.

(require 'commands)
(require 'debug)
(require 'diff)
(require 'compare)

(defvar conflicts-repeat-keys
  '(("u" . conflicts-keep-upper) ("l" . conflicts-keep-lower) ("a" . conflicts-keep-both)
    ("b" . conflicts-keep-base) ("n" . conflicts-next) ("p" . conflicts-previous))
  "The keys that are commands by themselves once a command has gone to a conflict
or settled one, until any other key is pressed: a list of (KEY . COMMAND), or nil
for none.

Example:
  (setq conflicts-repeat-keys '((\"n\" . conflicts-next) (\"p\" . conflicts-previous)))")

(define-hook "conflicts-settled-functions"
  "Asked, in a buffer whose last conflict has just been settled, what can be done
with it now, until one returns (KEY COMMAND WORDS): the key offered for that, and
what the message says it does."
  :arguments nil)

;; ---------------------------------------------------------------------------
;; Reading them
;; ---------------------------------------------------------------------------
;;
;; A conflict is a plist: :start and :end, where the first of its lines begins
;; and the one after the last; :upper and :lower, the two versions, and :base,
;; what was there before them, when it has it: each (FROM . TO), the lines
;; between the marks; :names, what the marks call the two, or nil for each they
;; do not; and :text, all of it, which says whether it has to be drawn again. One
;; put right by hand may leave a mark behind, which is still to be taken out: it
;; is a conflict too, with neither version, whose :start and :end are its line's.
;;
;; What is kept of a buffer, under conflicts, is a hash table. :list is a vector
;; of its conflicts, and :tick what `buffer-modified-tick' was as they were read,
;; or nil when they are not drawn. :slow is whether that took long. :kept is the
;; tick a version was kept at last, for an undo right after it.

(defconst conflicts--mark "^(?:<{7,}|\\|{7,}|={7,}|>{7,})(?: .*)?\r?$"
  "The lines around the versions of a conflict: seven of a character, or as many
as the repository says, and what the version is called.")

(defun conflicts--read ()
  "Return the conflicts of the current buffer, a vector of them in order. The
marks of one are all of the same length: what was there before the two may have
conflicts of its own, with longer marks."
  (let* ((found nil) (begun nil) (many 0) (bar nil) (equals nil)
         (add (lambda (from to &rest options)
                (push (append (list :start from :end to :text (buffer-substring from to)) options)
                      found)))
         (alone (lambda () (when begun (funcall add (nth 0 begun) (nth 1 begun))))))
    (save-restriction
      (widen)
      (dolist (entry (nth 1 (scan-buffer conflicts--mark t)))
        (let* ((at (nth 4 entry)) (line (string-remove-suffix "\r" (nth 5 entry)))
               (sign (aref line 0)) (space (string-search " " line))
               (length (or space (length line)))
               (name (when space (string-trim (substring line space))))
               (after (min (+ at (length (nth 5 entry)) 1) (point-max))))
          (cond
           ((and begun (not (= length many))) nil)
           ((= sign 60)
            (funcall alone)
            (setq begun (list at after name) many length bar nil equals nil))
           ((= sign 61) (when (and begun (null equals)) (setq equals (cons at after))))
           ((and begun (= sign 124))
            (unless bar (setq bar (cons at after) equals nil)))
           ((and begun equals)
            (funcall add (nth 0 begun) after
                     :upper (cons (nth 1 begun) (car (or bar equals)))
                     :base (when bar (cons (cdr bar) (car equals)))
                     :lower (cons (cdr equals) at)
                     :names (list (nth 2 begun) name))
            (setq begun nil))
           ((or name (= sign 62))
            (funcall alone)
            (funcall add at after)
            (setq begun nil)))))
      (funcall alone))
    (apply 'vector (reverse found))))

(defun conflicts--state ()
  "Return what is kept of the conflicts of the current buffer, or nil."
  (buffer-get 'conflicts))

(defun conflicts--up-to-date ()
  "Return the conflicts of the current buffer, a vector, once they are read and
drawn as they are now; or an empty one when conflicts-mode is off."
  (let ((state (conflicts--state)))
    (if (null state) []
      (unless (equal (gethash :tick state) (buffer-modified-tick))
        (let ((began (float-time)) (now (conflicts--read))
              (texts (lambda (one) (plist-get one :text))))
          (unless (and (gethash :tick state)
                       (equal (mapcar texts now) (mapcar texts (gethash :list state))))
            (conflicts--draw now))
          (puthash :list now state)
          (puthash :tick (buffer-modified-tick) state)
          (puthash :slow (> (- (float-time) began) compare--slow) state)))
      (gethash :list state))))

(defun conflicts--here ()
  "Return the conflicts of the current buffer, as `conflicts--up-to-date' has
them, turning conflicts-mode on when it is not and there are any."
  (unless (conflicts--state) (conflicts-detect))
  (conflicts--up-to-date))

(defun conflicts--at (list position)
  "Return the index in LIST, the conflicts of the current buffer, of the one with
the line POSITION is on, or nil."
  (let ((line (save-excursion (goto-char position) (line-beginning-position))))
    (seq-position list line (lambda (one line) (and (<= (plist-get one :start) line)
                                                    (< line (plist-get one :end)))))))

;; ---------------------------------------------------------------------------
;; Showing them
;; ---------------------------------------------------------------------------

(defun conflicts--draw (list)
  "Give each version of the conflicts in LIST its colour in the current buffer,
and mark the words it does not have in common."
  (remove-overlays 'conflicts)
  (save-restriction
    (widen)
    (let ((count 0))
      (mapc (lambda (one)
              (let ((from (plist-get one :start)) (whole (plist-get one :upper)))
                (dolist (version '((:upper . conflict-upper) (:base . conflict-base)
                                   (:lower . conflict-lower)))
                  (let ((part (plist-get one (car version))))
                    (when part
                      (make-overlay from (car part) 'conflict-mark 0 'conflicts :extend t)
                      (make-overlay (car part) (cdr part) (cdr version) 0 'conflicts :extend t)
                      (setq from (cdr part)))))
                (make-overlay from (plist-get one :end) 'conflict-mark 0 'conflicts :extend t)
                (when (and whole diff-refine (< count diff--refine-limit))
                  (conflicts--mark-words one))
                (setq count (+ count 1))))
            list))))

(defun conflicts--mark-words (one)
  "Mark the words of the two versions of the conflict ONE that are not in what was
there before or, when it does not have it, in the other."
  (let* ((text (lambda (part) (buffer-substring (car part) (cdr part))))
         (mark (lambda (part spans face)
                 (dolist (span spans)
                   (make-overlay (+ (car part) (nth 0 span)) (+ (car part) (nth 1 span))
                                 face 1 'conflicts))))
         (upper (plist-get one :upper)) (lower (plist-get one :lower)) (base (plist-get one :base))
         (from (funcall text (or base upper))) (words (diff--words from (funcall text lower) nil)))
    (funcall mark lower (nth 1 words) 'conflict-lower-word)
    (funcall mark upper (if base (nth 1 (diff--words from (funcall text upper) nil))
                          (nth 0 words))
             'conflict-upper-word)))

;; What waits for a pause, to read again a buffer that takes long.
(setq conflicts--pause nil)

(defun conflicts--edited (buffer key)
  "Read again the conflicts of BUFFER, watched under KEY, which has changed: now,
or at the first pause when that takes long."
  (with-current-buffer buffer
    (lambda ()
      (let ((state (conflicts--state)))
        (when state
          (track-changes-begin key 'conflicts--edited)
          ;; What undoes the keeping of a version is about to keep another, with a
          ;; key that would now go in the text.
          (when (and (eq this-command 'undo) (gethash :kept state)
                     (equal (gethash :kept state) (gethash :tick state)))
            (run-with-timer 0 nil 'conflicts--offer-again))
          (cond ((not (gethash :slow state)) (conflicts--up-to-date))
                ((null conflicts--pause)
                 (setq conflicts--pause (run-with-idle-timer 0.3 nil 'conflicts--paused)))))))))

(defun conflicts--paused ()
  "Read again what the windows show, now that nothing is being typed."
  (setq conflicts--pause nil)
  (dolist (window (window-list))
    (with-current-buffer (window-buffer window) 'conflicts--up-to-date)))

;; ---------------------------------------------------------------------------
;; Turning it on and off
;; ---------------------------------------------------------------------------

(defun conflicts--turned ()
  "Begin or end following the conflicts of the current buffer, as conflicts-mode
is on there or not."
  (if (minor-mode-p 'conflicts-mode)
      (progn (unless (conflicts--state) (buffer-put 'conflicts (make-hash-table)))
             (puthash :tick nil (conflicts--state))
             (track-changes-begin 'conflicts 'conflicts--edited)
             (conflicts--up-to-date))
    (buffer-put 'conflicts nil)
    (track-changes-end 'conflicts)
    (remove-overlays 'conflicts)))

(defun conflicts--read-again ()
  "Look again at the current buffer, which has read its file again: that takes
everything off the text."
  (puthash :tick nil (conflicts--state))
  (when (= (length (conflicts--up-to-date)) 0) (minor-mode-off 'conflicts-mode)))

(defun conflicts--saved ()
  "Turn conflicts-mode off in the current buffer, which has been saved, when it
has no conflict left, and say what can be done now."
  (when (= (length (conflicts--up-to-date)) 0)
    (let ((next (run-hook-with-args-until-success "conflicts-settled-functions")))
      (minor-mode-off 'conflicts-mode)
      (message "No conflicts are left in %s%s" (current-buffer)
               (if next
                   (format ": %s %s" (or (car (where-is (nth 1 next)))
                                         (format "M-x %s" (nth 1 next)))
                           (nth 2 next))
                 "")))))

(defun conflicts--mode-changed ()
  "Keep conflicts-mode on in a buffer whose new major mode has taken it away."
  (when (and (conflicts--state) (not (minor-mode-p 'conflicts-mode)))
    (minor-mode-on 'conflicts-mode)))

(define-minor-mode conflicts-mode "Conflicts"
  "Show the conflicts a merge has left in this buffer, each version in a colour of
its own, and have the keys that keep one of them or both. The mode is on by itself
in a file that has a conflict, until it is saved with none.

Example:
  (conflicts-mode -1)"
  (when (and (minor-mode-p 'conflicts-mode) (= (length (conflicts--up-to-date)) 0))
    (minor-mode-off 'conflicts-mode)
    (message "No conflicts here")))

(add-hook 'conflicts-mode "minor-mode-hook" 'conflicts--turned)
(add-hook 'conflicts-mode "after-revert-hook" 'conflicts--read-again)
(add-hook 'conflicts-mode "after-save-hook" 'conflicts--saved)
(add-hook nil "after-change-major-mode-hook" 'conflicts--mode-changed)

(defun conflicts-detect ()
  "Turn `conflicts-mode' on in the current buffer when its text has a conflict,
saying so when it is the one on the screen, and return how many it has.

Example:
  (add-hook nil \"find-file-hook\" 'conflicts-detect)"
  (let ((count (seq-count (lambda (one) (plist-get one :upper)) (conflicts--read))))
    (when (and (> count 0) (not (minor-mode-p 'conflicts-mode)))
      (minor-mode-on 'conflicts-mode)
      (when (equal (current-buffer) (window-buffer))
        (message "%s here: M-n goes to %s" (conflicts--count count)
                 (if (= count 1) "it" "them"))))
    count))

(defun conflicts--count (count)
  "Return how a message says that there are COUNT conflicts."
  (format "%d conflict%s" count (if (= count 1) "" "s")))

;; ---------------------------------------------------------------------------
;; Going to them
;; ---------------------------------------------------------------------------

(defun conflicts--name (one version)
  "Return what a message calls VERSION, :upper or :lower, of the conflict ONE: as
its mark does, or by where it is."
  (let ((upper (eq version :upper)))
    (truncate-string-to-width (or (nth (if upper 0 1) (plist-get one :names))
                                  (if upper "the upper one" "the lower one"))
                              20 0 nil "...")))

(defun conflicts--shown (list)
  "Return the indexes in LIST, the conflicts of the current buffer, of those in the
part of it that is shown."
  (let ((at -1))
    (delq nil (mapcar (lambda (one)
                        (setq at (+ at 1))
                        (when (and (>= (plist-get one :start) (point-min))
                                   (<= (plist-get one :end) (point-max)))
                          at))
                      list))))

(defun conflicts--say (text one &optional kept)
  "Say TEXT, and offer the keys that go on from here, naming those of use: with
ONE, the conflict point is at, the ones that keep something of it; with KEPT, once
something was, the one that undoes that; and what can be done with the buffer once
it has no conflict."
  (let* ((list (conflicts--up-to-date)) (left (length (conflicts--shown list)))
         (next (when (= (length list) 0)
                 (run-hook-with-args-until-success "conflicts-settled-functions")))
         (words (append
                 (when (plist-get one :upper)
                   (list (cons 'conflicts-keep-upper (conflicts--name one :upper))
                         (cons 'conflicts-keep-lower (conflicts--name one :lower))
                         '(conflicts-keep-both . "both")
                         (when (plist-get one :base) '(conflicts-keep-base . "neither"))))
                 (when (and one (null (plist-get one :upper)))
                   '((conflicts-keep-both . "takes it out")))
                 (when (> left (if one 1 0)) '((conflicts-next . "next")))
                 (when (> left 1) '((conflicts-previous . "previous")))
                 (when next (list (cons (nth 1 next) (nth 2 next))))
                 (when kept '((undo . "undo")))))
         (keys (when conflicts-repeat-keys
                 (append (if kept
                             (seq-remove (lambda (binding) (equal (car binding) "u"))
                                         conflicts-repeat-keys)
                           conflicts-repeat-keys)
                         (when next (list (cons (nth 0 next) (nth 1 next))))
                         (when kept '(("u" . undo))))))
         (said (string-join
                (delq nil (mapcar (lambda (binding)
                                    (let ((word (assq (cdr binding) words)))
                                      (when word (format "%s %s" (car binding) (cdr word)))))
                                  keys))
                ", "))
         (offer (if (equal said "") text (format "%s  (%s)" text said))))
    (unless (and keys (set-transient-keymap keys offer 'release)) (message "%s" text))))

(defun conflicts--go-to (list index &optional quietly)
  "Go to the conflict of LIST at INDEX, showing as much of it as the window can,
and offer the keys that go on from there, unless QUIETLY."
  (let* ((one (aref list index)) (start (plist-get one :start))
         ;; The least a window shows, but for one made small on purpose.
         (rows (- (if (> (count-windows) 1) (/ frame-height 2) frame-height) 3)))
    (goto-char start)
    (when (> (count-lines (point-min) (point-max)) rows)
      (recenter (if (> (count-lines start (plist-get one :end)) (* 0.7 rows)) 0 0.25)))
    (unless quietly (conflicts--say-where list index))))

(defun conflicts--say-where (list index)
  "Say that point is at the conflict of LIST at INDEX."
  (let ((one (aref list index)))
    (conflicts--say (format (if (plist-get one :upper) "Conflict %d of %d"
                              "Conflict %d of %d, only a mark of it")
                            (+ index 1) (length list))
                    one)))

(defun conflicts--offer-again ()
  "Offer the keys that keep a version once more, when point is at a conflict."
  (let* ((list (conflicts--up-to-date)) (index (conflicts--at list (point))))
    (when index (conflicts--say-where list index))))

(defun conflicts--go (count)
  "Go COUNT conflicts on, or back when it is negative, among those in the part of
the buffer that is shown; after the last comes the first."
  (let* ((list (conflicts--here)) (shown (conflicts--shown list))
         (start (lambda (index) (plist-get (aref list index) :start)))
         (to (if (> count 0)
                 (+ (seq-count (lambda (index) (<= (funcall start index) (point))) shown)
                    count -1)
               (+ (seq-count (lambda (index) (< (funcall start index) (point))) shown) count))))
    (cond (shown (conflicts--go-to list (nth (mod to (length shown)) shown)))
          ((= (length list) 0) (conflicts--say "No conflicts here" nil))
          (t (conflicts--say "No conflicts in this part of the file" nil)))))

(defcommand conflicts-next (&optional n) ("p")
  "Go to the next conflict, or N on, and offer the keys that keep one version of
it, or both. After the last comes the first."
  (conflicts--go (or n 1)))

(defcommand conflicts-previous (&optional n) ("p")
  "Go to where this conflict begins, or to the one before when point is there, or
N back. Before the first comes the last."
  (conflicts--go (- (or n 1))))

(defcommand conflicts-first (&optional quietly) nil
  "Go to the first conflict of the buffer, and offer the keys that keep one version
of it, or both. With QUIETLY, from Lisp, only go there."
  (let ((list (conflicts--here)))
    (cond ((> (length list) 0) (widen) (conflicts--go-to list 0 quietly))
          ((not quietly) (conflicts--say "No conflicts here" nil)))))

;; ---------------------------------------------------------------------------
;; Keeping a version
;; ---------------------------------------------------------------------------

(defun conflicts--without (one versions)
  "Return what `replace-regions' takes to leave of the conflict ONE its VERSIONS
only, some of :upper, :base and :lower in this order."
  (let ((from (plist-get one :start)) (pieces nil))
    (dolist (part (delq nil (mapcar (lambda (version) (plist-get one version)) versions)))
      (push (list from (car part) "") pieces)
      (setq from (cdr part)))
    (reverse (cons (list from (plist-get one :end) "") pieces))))

(defun conflicts--chosen (list all)
  "Return the conflicts of LIST a command is about: ALL of them, those the region
touches when there is one, or the one point is at."
  (cond (all (mapcar 'identity list))
        ((use-region-p)
         (let ((from (region-beginning)) (to (region-end)))
           (seq-filter (lambda (one) (and (< (plist-get one :start) to)
                                          (> (plist-get one :end) from)))
                       list)))
        (t (let ((index (conflicts--at list (point)))) (when index (list (aref list index)))))))

(defun conflicts--able-p (one versions)
  "Whether the conflict ONE has all of VERSIONS. Of a mark left on its own both are
nothing, and what was there before is not known."
  (if (plist-get one :upper)
      (seq-every-p (lambda (version) (plist-get one version)) versions)
    (equal versions '(:upper :lower))))

(defun conflicts--keep (versions all name)
  "Leave of the conflicts a command is about, as `conflicts--chosen' has them with
ALL, only VERSIONS, some of :upper, :base and :lower in this order. NAME is what a
message calls that, or a function that gives it for a conflict."
  (let* ((list (conflicts--here)) (chosen (conflicts--chosen list all))
         (able (seq-filter (lambda (one) (conflicts--able-p one versions)) chosen)))
    (cond
     ((= (length list) 0) (conflicts--say "No conflicts here" nil))
     ((null chosen) (conflicts--say "No conflict on this line" nil))
     ((null able)
      (conflicts--say (if (seq-find (lambda (one) (plist-get one :upper)) chosen)
                          "What was there before the two is not in this file"
                        "Only a mark of a conflict is here")
                      (unless (cdr chosen) (car chosen))))
     ((buffer-read-only-p)
      (conflicts--say (format "%s is read-only" (current-buffer)) (unless (cdr able) (car able))))
     (t
      (let* ((one (car able)) (start (plist-get one :start)) (kept (plist-get one (car versions)))
             (stay (or (cdr able)
                       (and kept (>= (point) (car kept)) (< (point) (cdr kept)))))
             (name (if (or (stringp name) (null kept)) name (funcall name one))))
        (save-restriction
          (widen)
          (replace-regions (mapcan (lambda (one) (conflicts--without one versions)) able)))
        (unless stay (goto-char start))
        (deactivate-mark)
        (let* ((left (length (conflicts--up-to-date))) (state (conflicts--state)))
          (puthash :kept (gethash :tick state) state)
          (conflicts--say (concat (cond ((cdr able)
                                         (format "Kept %s in %d conflicts" name (length able)))
                                        (kept (format "Kept %s" name))
                                        (t "The mark is taken out"))
                                  (if (= left 0) ": no conflicts are left"
                                    (format ": %s left" (conflicts--count left))))
                          nil t)))))))

(defcommand conflicts-keep-upper (&optional all) ("P")
  "Keep the upper version of the conflict point is at, which git calls ours, and
take the rest of it out; with ALL, C-u, do so in every conflict of the buffer, and
with a region in those it touches. In a merge it is the branch you are on; in a
rebase, what your commits are made again on."
  (conflicts--keep '(:upper) all (lambda (one) (conflicts--name one :upper))))

(defcommand conflicts-keep-lower (&optional all) ("P")
  "Keep the lower version of the conflict point is at, which git calls theirs, and
take the rest of it out; with ALL, C-u, do so in every conflict of the buffer, and
with a region in those it touches. In a merge it is the branch that comes in; in a
rebase, the commit of yours that is made again."
  (conflicts--keep '(:lower) all (lambda (one) (conflicts--name one :lower))))

(defcommand conflicts-keep-both (&optional all) ("P")
  "Keep both versions of the conflict point is at, the upper one first, without the
lines around them; with ALL, C-u, do so in every conflict of the buffer, and with a
region in those it touches."
  (conflicts--keep '(:upper :lower) all "both"))

(defcommand conflicts-keep-base (&optional all) ("P")
  "Keep neither version of the conflict point is at, but what was there before the
two, when the file has it; with ALL, C-u, do so in every conflict of the buffer,
and with a region in those it touches."
  (conflicts--keep '(:base) all "neither"))

(defun conflicts--in (one position)
  "Return which version of the conflict ONE has POSITION, or the line that says
what it is called, one of :upper, :base and :lower; or nil between the two."
  (let ((upper (plist-get one :upper)) (base (plist-get one :base)))
    (cond ((null upper) nil)
          ((< position (cdr upper)) :upper)
          ((and base (< position (cdr base))) :base)
          ((>= position (car (plist-get one :lower))) :lower))))

(defcommand conflicts-keep-this () nil
  "Keep the version point is in, or the one named on its line: the upper one, the
lower one, or what was there before the two."
  (let* ((list (conflicts--here)) (index (conflicts--at list (point)))
         (one (when index (aref list index))) (in (when one (conflicts--in one (point)))))
    (deactivate-mark)
    (cond ((null one)
           (conflicts--say (if (= (length list) 0) "No conflicts here" "No conflict on this line")
                           nil))
          ((null in)
           (conflicts--say (if (plist-get one :upper) "Point is between the two versions"
                             "Only a mark of a conflict is here")
                           one))
          ((eq in :base) (conflicts-keep-base))
          (t (conflicts--keep (list in) nil (lambda (one) (conflicts--name one in)))))))

;; ---------------------------------------------------------------------------
;; The two side by side
;; ---------------------------------------------------------------------------

(defun conflicts--as (list version end)
  "Return the text of the current buffer up to END, with VERSION alone, :upper or
:lower, of the conflicts of LIST before it."
  (let ((from (point-min)) (pieces nil))
    (mapc (lambda (one)
            (when (and (plist-get one version) (<= (plist-get one :end) end))
              (let ((part (plist-get one version)))
                (push (buffer-substring from (plist-get one :start)) pieces)
                (push (buffer-substring (car part) (cdr part)) pieces)
                (setq from (plist-get one :end)))))
          list)
    (string-join (reverse (cons (buffer-substring from end) pieces)) "")))

(defcommand conflicts-compare () nil
  "Show this text side by side as it is with the upper version of every conflict
and with the lower one, at the conflict point is at. Both are only to be read:
closing the comparison comes back here, where one is kept."
  (let* ((list (conflicts--here)) (mode (major-mode)) (directory (buffer-directory)))
    (if (= (length list) 0) (conflicts--say "No conflicts here" nil)
      (let* ((one (aref list (or (conflicts--at list (point)) 0))) (buffer (current-buffer))
             (texts (save-restriction
                      (widen)
                      (list (conflicts--as list :upper (point-max))
                            (conflicts--as list :lower (point-max))
                            (conflicts--as list :lower (plist-get one :start)))))
             (side (lambda (version text)
                     (compare-version (format "%s (%s)" buffer (conflicts--name one version))
                                      text mode directory))))
        (when (compare-buffers (funcall side :upper (nth 0 texts))
                               (funcall side :lower (nth 1 texts))
                               (length (split-string (nth 2 texts) "\n")))
          (add-hook nil "after-select-tab-hook" 'conflicts--back))))))

(defun conflicts--back ()
  "Offer the keys that keep a version of the conflict point is at, now that another
tab has been selected: closing a comparison comes back to one."
  (remove-hook nil "after-select-tab-hook" 'conflicts--back)
  (conflicts--offer-again))

;; ---------------------------------------------------------------------------
;; Keys, menus, faces
;; ---------------------------------------------------------------------------

(dolist (binding '(("M-n" . conflicts-next) ("M-p" . conflicts-previous)
                   ("C-c ^ n" . conflicts-next) ("C-c ^ p" . conflicts-previous)
                   ("C-c ^ u" . conflicts-keep-upper) ("C-c ^ l" . conflicts-keep-lower)
                   ("C-c ^ a" . conflicts-keep-both) ("C-c ^ b" . conflicts-keep-base)
                   ("C-c ^ <ret>" . conflicts-keep-this) ("C-c ^ e" . conflicts-compare)))
  (define-key 'conflicts-mode (car binding) (cdr binding)))

(defun conflicts--here-p ()
  "Whether point is at a conflict."
  (let ((state (conflicts--state)))
    (and state (gethash :list state) (conflicts--at (gethash :list state) (point)) t)))

;; The `menus' page.
(dolist (entry '(("Next" . conflicts-next) ("Previous" . conflicts-previous) ("--keep" . nil)
                 ("Keep the Upper One" . conflicts-keep-upper)
                 ("Keep the Lower One" . conflicts-keep-lower)
                 ("Keep Both" . conflicts-keep-both) ("Keep Neither" . conflicts-keep-base)
                 ("--all" . nil) ("Side by Side" . conflicts-compare)))
  (menu-bar-add (list "Conflicts" (car entry)) (cdr entry)
                (when (string-prefix-p "Keep" (car entry)) 'conflicts--here-p)
                :mode 'conflicts-mode))
(dolist (entry '(("Keep This Version" . conflicts-keep-this)
                 ("Keep Both Versions" . conflicts-keep-both)))
  (context-menu-add 'conflicts-mode (car entry) (cdr entry) 'conflicts--here-p))

(define-face 'conflict-mark "white" "bright-black" '("bold"))
(define-face 'conflict-upper "cyan")
(define-face 'conflict-lower "yellow")
(define-face 'conflict-base nil nil '("italic"))
(define-face 'conflict-upper-word "cyan" nil '("reverse"))
(define-face 'conflict-lower-word "yellow" nil '("reverse"))

(log "conflicts loaded")
(provide 'conflicts)
