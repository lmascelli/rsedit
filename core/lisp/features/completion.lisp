;;; completion --- the strip that shows every candidate at once.
;;;
;;; Tab at a prompt, and C-M-i in a buffer, show the candidates in a strip
;;; along the bottom of the frame, which typing narrows. Without this module
;;; Tab cycles through them in the prompt. User manual: the `completion' page.
;;; Design: `doc/architettura-editor.typ, <mod-completion>`.

(require 'debug)

(make-mode 'completion-mode)

;; The strip's own text is nothing to complete: without the global sources,
;; C-M-i with the focus in it would offer the words of the candidates.
(set-completion-functions 'completion-mode nil :global nil)

(defconst completion-buffer-name "*Completions*"
  "The buffer the strip shows.")

(defvar completion-window-height 6
  "Maximum rows of candidates, limited to a third of the frame.")

(defvar completion-columns 3
  "Maximum number of candidates side by side.")

(defvar completion-command-list t
  "Show M-x commands one per row with shortcuts on the right.
Set to nil for the usual multi-column grid.")

(defvar completion-min-column-width 20
  "Target minimum width in screen cells. One column always fits.")

;; The candidates, the one selected, what to call with the answer and the
;; strip's window. Cleared when the strip closes.
(setq *completion--items* nil)
(setq *completion--spans* nil)
(setq *completion--page* nil)
(setq *completion--kind* nil)
(setq *completion--columns* 1)
(setq *completion--rows* 1)
(setq *completion--index* 0)
(setq *completion--on-choose* nil)
(setq *completion--window* nil)

;; The window focused when the strip opened, which gets the focus back when
;; the strip closes with the focus in it, given by C-x o.
(setq *completion--origin* nil)

;; The buffer current then, and how many windows the frame held with the strip
;; open: another buffer, or a window closed, and the strip closes.
(setq *completion--origin-buffer* nil)
(setq *completion--window-count* 0)

;; Whether the strip's keys are installed: a prompt's strip stays up while the
;; focus is in another window, as in Emacs, but without them.
(setq *completion--keys* nil)

;; The candidates as offered, before any narrowing, so that backspace can
;; widen the list again.
(setq *completion--all-items* nil)

;; Where the text being completed begins in a buffer, or nil for a prompt:
;; which of the two texts the strip narrows by.
(setq *completion--anchor* nil)

;; What was typed when the strip was last narrowed: the refresh runs after the
;; strip's own C-n too, and must not reset the selection then.
(setq *completion--pattern* nil)

;; Set by `completion-at-point' while it calls a presenter, nil otherwise;
;; bound here, since reading an unbound variable is an error.
(setq *completion-at-point-start* nil)

;; What a choice in a buffer replaces, (START END LENGTH BUFFER ...), set by
;; `completion-at-point' too; bound here for the same reason.
(setq *completion-at-point-region* nil)

;; ---------------------------------------------------------------------------
;; Items
;; ---------------------------------------------------------------------------

(defun completion-value (item)
  "The text ITEM completes to: ITEM itself, a string, or the VALUE of a
(VALUE . DESCRIPTION) pair."
  (if (consp item) (car item) item))

(defun completion-description (item)
  "What ITEM says it is, the DESCRIPTION of a (VALUE . DESCRIPTION) pair, or
nil."
  (if (consp item) (cdr item) nil))

(defconst completion--gap 2
  "How many spaces at the least part a candidate from its description.")

(defconst completion--ellipsis "…"
  "What ends a value or a description cut short to fit its cell.")

(defun completion--fit (text width)
  "TEXT in at most WIDTH screen columns, with an ellipsis if cut short."
  (cond ((< width 1) "")
        ((<= (string-width text) width) text)
        (t
         ;; The longest fitting prefix includes any combining marks after
         ;; its last letter and never takes half of a wide character.
         (let ((low 0) (high (length text)))
           (while (> (- high low) 1)
             (let ((mid (floor (/ (+ low high) 2))))
               (if (< (string-width (substring text 0 mid)) width)
                   (setq low mid)
                   (setq high mid))))
           (concat (substring text 0 low) completion--ellipsis)))))

(defun completion--tail (text width)
  "Keep the end of TEXT in WIDTH columns, so a path still names its file."
  (cond ((< width 1) "")
        ((<= (string-width text) width) text)
        (t (let ((low 0) (high (length text)))
             (while (> (- high low) 1)
               (let ((mid (floor (/ (+ low high) 2))))
                 (if (< (string-width (substring text mid)) width)
                     (setq high mid)
                     (setq low mid))))
             (concat completion--ellipsis (substring text high))))))

(defun completion--command-list-p ()
  "Whether the strip is showing one command per row."
  (and completion-command-list (eq *completion--kind* 'command)))

(defun completion--cell (item width &optional value-width)
  "Return (TEXT VALUE-END ANNOTATION-START ANNOTATION-END) for ITEM.
TEXT fills WIDTH screen columns. Positions in it count characters."
  ;; Keep one column clear between neighbours. A value wider than the
  ;; alignment column takes its description along only when it fits whole.
  (let* ((room (max 0 (- width 1)))
         (raw (completion-value item))
         (value (if (eq *completion--kind* 'file)
                    (completion--tail raw room)
                    (completion--fit raw room)))
         (size (string-width value))
         (aligned (and value-width (<= size value-width)))
         (at (+ (if aligned value-width size) completion--gap))
         (left (- room at))
         (description (completion-description item))
         (shown (cond ((null description) nil)
                      ((<= (string-width description) left) description)
                      ((and aligned (>= left 4))
                       (completion--fit description left))
                      (t nil)))
         (prefix (cond ((null shown) value)
                       ((completion--command-list-p)
                        (string-pad value (- room (string-width shown))))
                       (t (string-pad value at))))
         (text (if shown (concat prefix shown) value)))
    (list (string-pad text width) (length value)
          (and shown (length prefix)) (and shown (length text)))))

(defun completion--value-widths (page)
  "Where the descriptions of each column of PAGE, the candidates of one
screenful in order, begin: see `completion--value-width'."
  (let ((room (max 0 (- (completion--cell-width) 1)))
        (widths nil))
    (dotimes (column *completion--columns*)
      (let ((items nil)
            (rest (nthcdr column page)))
        ;; Down the column: every `*completion--columns*'th candidate.
        (while rest
          (setq items (cons (car rest) items))
          (setq rest (nthcdr *completion--columns* rest)))
        (setq widths (cons (completion--value-width items room) widths))))
    (reverse widths)))

(defun completion--value-width (items room)
  "Where the descriptions of ITEMS, a column of candidates in cells of ROOM
screen columns, begin: after the width of one of its values, the one that lets
the most descriptions be shown whole, and of those the longest, so that as
many values as can are in line. A value longer than that goes past, its
description after it."
  ;; Not simply after the longest value, which in a narrow column would leave
  ;; every description cut short for the sake of one name.
  (let ((best 0)
        (best-count -1))
    (dolist (candidate items)
      (let ((width (min room (string-width (completion-value candidate))))
            (count 0))
        (dolist (item items)
          (let ((value (min room (string-width (completion-value item))))
                (description (completion-description item)))
            (if (and description
                     (<= (+ (max value width) completion--gap (string-width description))
                         room))
                (setq count (+ count 1)))))
        (if (or (> count best-count)
                (and (= count best-count) (> width best)))
            (progn (setq best width)
                   (setq best-count count)))))
    best))

;; ---------------------------------------------------------------------------
;; The page
;; ---------------------------------------------------------------------------

(defun completion--kind ()
  "The source of the current prompt, if it supplies extra information."
  (when (equal (current-buffer) completion-minibuffer-name)
    (or (buffer-get 'completion-category) (pending-argument-kind))))

(defun completion--annotate (item)
  "Describe ITEM without looking up any files, including remote ones."
  (cond ((consp item) item)
        ((eq *completion--kind* 'file)
         (cons item (if (string-suffix-p "/" item) "directory" "file")))
        ((and (eq *completion--kind* 'buffer) (member item (all-buffer-names)))
         (let ((mode (symbol-name (major-mode item)))
               (file (buffer-file-name item)))
           (cons item (if file
                          (concat mode "  " (completion--tail file
                            (max 8 (- (completion--cell-width) (string-width item)
                                      (string-width mode) 5))))
                          mode))))
        (t item)))

(defun completion--annotated-page ()
  "Decorate just the visible page, leaving the original candidates alone."
  (let ((items (completion--page)))
    (if (and (eq *completion--kind* 'command)
             (member *minibuffer-previous-buffer* (all-buffer-names)))
        (with-current-buffer *minibuffer-previous-buffer*
          (lambda ()
            (command-shortcuts (mapcar 'completion-value items))))
        (mapcar 'completion--annotate items))))

(defun completion--summary ()
  "Selection count and detail, with a navigation row on tall command lists."
  (let* ((total (length *completion--items*))
         (item (nth (- *completion--index* (completion--page-start))
                    *completion--page*))
         (value (and item (completion-value item)))
         (description (and item (completion-description item)))
         (doc (and value (eq *completion--kind* 'command)
                   (condition-case nil (function-doc (intern value)) (error nil))))
         (list-p (completion--command-list-p))
         (keys "↑↓ move  RET choose  ESC cancel")
         (detail (cond ((and list-p doc) doc)
                       ((and doc description) (concat description "  " doc))
                       (t (or doc description keys))))
         (line (completion--fit
                (format "[%d/%d] %s" (if item (+ *completion--index* 1) 0) total
                        (or (car (split-string detail "\n")) ""))
                frame-width)))
    (if (and list-p item (>= frame-height 18) (>= frame-width 32))
        (let* ((size (completion--per-page))
               (page (+ 1 (floor (/ *completion--index* size))))
               (pages (+ 1 (floor (/ (- total 1) size)))))
          (concat line "\n" (completion--fit
             (concat (if (> pages 1) (format "Page %d/%d  " page pages) "")
                     (if (< frame-width 48) "RET choose  ESC cancel" keys)
                     (if (> pages 1) "  C-v/M-v page" ""))
             frame-width)))
        line)))

(defun completion--rows ()
  "Leave at least two thirds of a small frame for the prompt and the text."
  (max 1 (min (floor completion-window-height) (floor (/ frame-height 3)))))

(defun completion--columns ()
  "Fit the configured columns, allowing more room for contextual details."
  (let ((width (max (max 1 completion-min-column-width)
                    (if *completion--kind* 32 1))))
    (if (completion--command-list-p) 1
        (max 1 (min (floor completion-columns) (floor (/ frame-width width)))))))

(defun completion--resize (width height)
  "Reflow the page around the selection when the frame changes size."
  (when *completion--window*
    (unless (= *completion--rows* (completion--rows))
      (let ((focused (equal (selected-window) *completion--window*)))
        (delete-window *completion--window*)
        (setq *completion--rows* (completion--rows))
        (setq *completion--window*
              (display-buffer-at-bottom completion-buffer-name *completion--rows*))
        (when focused (select-window *completion--window*))))
    (completion--draw)))

(defun completion--per-page ()
  "How many candidates one screenful of the strip holds."
  (* *completion--rows* *completion--columns*))

(defun completion--page-start ()
  "The index of the first candidate on the page the selection is on."
  ;; `floor', because `/' divides exactly.
  (* (floor (/ *completion--index* (completion--per-page))) (completion--per-page)))

(defun completion--cell-width ()
  "How many screen columns one cell occupies."
  (max 1 (floor (/ frame-width *completion--columns*))))

(defun completion--page ()
  "The candidates on the page the selection is on, in order."
  (let ((rest (nthcdr (completion--page-start) *completion--items*))
        (page nil))
    (dotimes (_ (completion--per-page))
      (when rest
        (setq page (cons (car rest) page))
        (setq rest (cdr rest))))
    (reverse page)))

(defun completion--draw ()
  "Fill the completions buffer with the page the selection is on."
  (setq *completion--columns* (completion--columns))
  (setq *completion--page* (completion--annotated-page))
  ;; A lambda: this `with-current-buffer' is a primitive, which takes a
  ;; function, since a body would be evaluated before it is called.
  (with-current-buffer completion-buffer-name
    (lambda ()
      (set-buffer-read-only nil)
      (remove-overlays 'completion)
      (clear-buffer)
      (setq *completion--spans* nil)
      ;; Nothing matches: the strip stays, so that a backspace brings the list
      ;; back.
      (if (null *completion--items*)
          (progn (insert "No matches")
                 (make-overlay 0 (point) 'completion-annotation 0 'completion)))
      (let* ((width (completion--cell-width))
             (page *completion--page*)
             (from (if (completion--prompt-open-p) *minibuffer-completion-start* 0))
             (pattern (substring *completion--pattern* from))
             (widths (completion--value-widths page)))
        (dotimes (row *completion--rows*)
          (dotimes (column *completion--columns*)
            ;; Fill even the unused cells to keep the rows equally wide.
            (if page
                (progn (completion--insert-cell (car page) width
                                                (nth column widths) pattern)
                       (setq page (cdr page)))
                (insert (make-string width " "))))
          (insert "\n")))
      (setq *completion--spans* (reverse *completion--spans*))
      ;; Written by the strip, not by you: nothing to save.
      (set-buffer-modified-p nil)
      (set-buffer-read-only t)))
  (completion--highlight))

(defun completion--insert-cell (item width value-width pattern)
  "Insert ITEM, mark PATTERN and remember the displayed value's bounds."
  ;; Equal screen widths need not mean equal numbers of buffer characters.
  (let ((start (point))
        (cell (completion--cell item width value-width)))
    (insert (car cell))
    (setq *completion--spans*
          (cons (cons start (+ start (nth 1 cell))) *completion--spans*))
    ;; Map offsets from the original candidate into the visible prefix or
    ;; suffix. Neither the ellipsis nor the annotation is a matching letter.
    (unless (equal pattern "")
      (let* ((value (completion-value item))
             (end (nth 1 cell))
             (cut (> (string-width value) (- width 1)))
             (tail (and cut (eq *completion--kind* 'file)))
             (offset (if tail (- (length value) end) 0))
             (limit (if (and cut (not tail)) (- end 1) end)))
        (dolist (pos (fuzzy-match-positions pattern value))
          (let ((at (- pos offset)))
            (when (and (>= at (if tail 1 0)) (< at limit))
              (make-overlay (+ start at) (+ start at 1)
                            'completion-match 1 'completion))))))
    (when (nth 2 cell)
      (make-overlay (+ start (nth 2 cell)) (+ start (nth 3 cell))
                    'completion-annotation 0 'completion))))

(defun completion--highlight ()
  "Select the displayed value as a region, even in an unfocused window."
  (let ((span (nth (- *completion--index* (completion--page-start))
                   *completion--spans*)))
    (when span
      (with-current-buffer completion-buffer-name
        (lambda ()
          (goto-char (car span))
          (set-mark)
          (goto-char (cdr span))))))
  (when *completion--keys* (completion--install-keys)))

;; ---------------------------------------------------------------------------
;; Opening, choosing, closing
;; ---------------------------------------------------------------------------

(defun completion--present (items on-choose)
  "Show ITEMS in the strip, and call ON-CHOOSE with the one chosen, if any.
What `*completion-read-function*' names."
  ;; A new completion takes the place of the one on show, as with C-M-i typed
  ;; twice: a second strip would leave the first one's window behind.
  (if *completion--window* (completion--close))
  (cond
   ((null items) (message "No completions"))
   ;; One candidate is not a choice: taken, without a strip.
   ((= 1 (length items)) (funcall on-choose (completion-value (car items))))
   (t (progn
        (setq *completion--items* items)
        ;; Kept unnarrowed: filtered from, never in place.
        (setq *completion--all-items* items)
        (setq *completion--index* 0)
        (setq *completion--on-choose* on-choose)
        ;; In a buffer or at a prompt: see `*completion-at-point-start*'.
        (setq *completion--anchor* *completion-at-point-start*)
        (setq *completion--pattern* (completion--current-text))
        (buffer-create completion-buffer-name :mode 'completion-mode :role 'completion)
        (setq *completion--kind* (completion--kind))
        (setq *completion--rows* (completion--rows))
        (setq *completion--origin* (selected-window))
        (setq *completion--origin-buffer* (current-buffer))
        (setq *completion--window*
              (display-buffer-at-bottom completion-buffer-name
                                        *completion--rows*))
        (setq *completion--window-count* (count-windows))
        (completion--draw)
        (completion--install-keys)))))

(defun completion--install-keys ()
  "Bind the keys that move and choose, and let every other key through."
  ;; A filter: typing reaches the text and narrows the list. C-n and C-p, since
  ;; n and p are typed; Escape and C-g close, since nothing else would.
  (setq *completion--keys* t)
  (set-transient-keymap
   (list (cons "C-n" 'completion-next)
         (cons "C-p" 'completion-previous)
         (cons "<down>" 'completion-next)
         (cons "<up>" 'completion-previous)
         ;; The strip draws one page at a time, so the scroll keys turn it,
         ;; from the prompt and from the strip itself alike.
         (cons "C-v" 'completion-next-page)
         (cons "M-v" 'completion-previous-page)
         (cons "<next>" 'completion-next-page)
         (cons "<prior>" 'completion-previous-page)
         (cons "<ret>" 'completion-choose)
         ;; Tab opened the strip, and a second Tab takes the selection.
         (cons "<tab>" 'completion-choose)
         (cons "<esc>" 'completion-abandon)
         (cons "C-g" 'completion-abandon))
   (completion--summary)
   ;; Pass unbound keys through, and stay up.
   t))

;; ---------------------------------------------------------------------------
;; Narrowing as you type
;; ---------------------------------------------------------------------------

(defun completion--minibuffer-text ()
  "What is in the minibuffer, or nil if there is no minibuffer open."
  ;; The prompt may be closed already, and `with-current-buffer' signals for a
  ;; buffer that is not there.
  (if (member completion-minibuffer-name (all-buffer-names))
      (with-current-buffer completion-minibuffer-name (lambda () (buffer-string)))
      nil))

(defun completion--current-text ()
  "The text the candidates are matched against."
  (cond
   ;; The focus in the strip: nothing is being typed, and its point is not
   ;; where the text is.
   ((equal (current-buffer) completion-buffer-name)
    (if *completion--pattern* *completion--pattern* ""))
   (*completion--anchor*
    (if (>= (point) *completion--anchor*)
        (buffer-substring *completion--anchor* (point))
        ""))
   (t (let ((text (completion--minibuffer-text)))
        (if text text "")))))

(defun completion--narrow (text)
  "Make the candidates those for TEXT."
  ;; In a buffer, filtered from the first list; a prompt is asked again, since
  ;; a `/' typed in a path means another directory's entries. Through
  ;; `minibuffer-candidates', which keeps where the prompt's answer says its
  ;; candidates go: a space typed after a command's name can move it.
  (if *completion--anchor*
      (setq *completion--items* (fuzzy-filter text *completion--all-items*))
      (let ((fresh (minibuffer-candidates text)))
        (setq *completion--all-items* fresh)
        (setq *completion--items* fresh))))

(defun completion--refresh ()
  "Narrow the strip again when what is typed has changed, and close it when
the focus or point has left what it completes. On `post-command-hook'."
  (if *completion--window*
      (cond
       ;; A window closed, the strip's own by C-x 0 among them.
       ((not (= (count-windows) *completion--window-count*))
        (completion--close))
       ;; A later completion that found nothing to show, or put in the only
       ;; candidate: a choice here would go nowhere.
       ((and *completion--anchor* (null *completion-at-point-region*))
        (completion--close))
       ;; The focus in the strip, moving the selection: nothing was typed.
       ((equal (current-buffer) completion-buffer-name) (completion--keys-on))
       ;; Another window, or another buffer in this one: a prompt's strip
       ;; waits for the prompt without its keys, any other closes.
       ((not (and (equal (selected-window) *completion--origin*)
                  (equal (current-buffer) *completion--origin-buffer*)))
        (if (completion--prompt-open-p)
            (completion--keys-off)
            (completion--close)))
       ;; Backspaced past where the completion began, or moved on past the end
       ;; of the text: nothing is being completed.
       ((and *completion--anchor*
             (or (< (point) *completion--anchor*) (completion--past-end-p)))
        (completion--close))
       ;; A strip opened by calling the presenter directly has no text to
       ;; narrow by: left as it is, not closed.
       ((and (null *completion--anchor*) (null (completion--minibuffer-text)))
        nil)
       (t (progn
            (completion--keys-on)
            (let ((text (completion--current-text)))
              (if (not (equal text *completion--pattern*))
                  (progn
                    (setq *completion--pattern* text)
                    (completion--narrow text)
                    (setq *completion--index* 0)
                    (completion--draw)))))))))

(defun completion--prompt-open-p ()
  "Whether the strip was opened at a prompt that is still open."
  (and (equal *completion--origin-buffer* completion-minibuffer-name)
       (member completion-minibuffer-name (all-buffer-names))))

(defun completion--keys-off ()
  "Take the strip's keys away, the strip staying up."
  (if *completion--keys*
      (progn
        (setq *completion--keys* nil)
        (clear-transient-keymap))))

(defun completion--keys-on ()
  "Give the strip its keys back, if they were taken away."
  (if (not *completion--keys*) (completion--install-keys)))

(defun completion--past-end-p ()
  "Whether point is past the end of the text a choice would replace, which
grows with what is typed into it."
  (let ((region *completion-at-point-region*))
    (and region
         (> (point) (+ (nth 1 region) (- (point-max) (nth 2 region)))))))

(defun completion-reconsider (&optional items)
  "Ask for the candidates again and redraw the strip, when one is open,
keeping the selection. What `completion-invalidate' reaches, through
`*completion-invalidated-function*', and `completion-at-point' too, with
ITEMS, the candidates it has found so far, while it still asks its sources."
  ;; Unlike `completion--refresh', nothing was typed: the list grew.
  (if *completion--window*
      (let ((text (completion--current-text))
            (selected (if *completion--items*
                          (completion-value
                           (nth *completion--index* *completion--items*))
                          nil)))
        ;; ITEMS are a buffer's: a prompt's strip asks its own again.
        (if (and items *completion--anchor*)
            (setq *completion--all-items* items))
        (completion--narrow text)
        (setq *completion--pattern* text)
        ;; A rebuild, not an append: the one selected may have moved, or gone,
        ;; and then the first is.
        (setq *completion--index*
              (completion--position selected *completion--items*))
        (completion--draw))))

(defun completion--position (value items)
  "Where the candidate VALUE is in ITEMS, or 0 when it is not there."
  (or (cl-position value items :key 'completion-value :test 'equal) 0))

(defun completion-next ()
  "Select the next candidate, wrapping round at the end."
  (completion--move 1))

(defun completion-previous ()
  "Select the previous candidate, wrapping round at the beginning."
  (completion--move -1))

(defun completion--move (step)
  "Move the selection by STEP, and redraw when that turns the page."
  (let* ((total (length *completion--items*))
         ;; C-n under "No matches": a modulus by zero is an error.
         (total (if (= total 0) 1 total))
         ;; `+ total', so that stepping back from the first candidate wraps
         ;; whatever sign `%' gives.
         (next (% (+ *completion--index* step total) total))
         (page (completion--page-start)))
    (setq *completion--index* next)
    (if (= page (completion--page-start))
        (completion--highlight)
        (completion--draw))))

(defun completion-next-page ()
  "Show the next page of candidates, selecting its first, wrapping round at
the end."
  (completion--move-page 1))

(defun completion-previous-page ()
  "Show the previous page of candidates, selecting its first, wrapping round
at the beginning."
  (completion--move-page -1))

(defun completion--move-page (step)
  "Turn the strip by STEP pages, and select the first candidate on the page."
  (let* ((per-page (completion--per-page))
         ;; "No matches" is one page, as one page of candidates is.
         (pages (max 1 (floor (/ (+ (length *completion--items*) per-page -1)
                                 per-page))))
         (page (floor (/ *completion--index* per-page)))
         ;; `+ pages', as in `completion--move'.
         (next (% (+ page step pages) pages)))
    (setq *completion--index* (* next per-page))
    (completion--draw)))

(defun completion-choose ()
  "Take the selected candidate and close the strip; with nothing matching, say
so and leave it open."
  (if (null *completion--items*)
      (message "No matches")
      (completion--choose-selected)))

(defun completion--choose-selected ()
  "Hand the selected candidate to whoever asked for one."
  (let ((chosen (completion-value (nth *completion--index* *completion--items*)))
        (on-choose *completion--on-choose*))
    ;; Closed before the callback, which may open another strip.
    (completion--close)
    (funcall on-choose chosen)))

(defun completion-abandon ()
  "Close the strip without taking a candidate."
  (completion--close))

(defun completion--close ()
  "Take down the strip, its buffer, its keymap and its state."
  ;; Window, state and keymap, so that no way out leaves the keys captured.
  (let ((focused (and *completion--window*
                      (equal (selected-window) *completion--window*))))
    ;; Its window may be gone already, closed by C-x 0.
    (if *completion--window*
        (condition-case nil (delete-window *completion--window*) (error nil)))
    ;; Closed from inside, the focus goes back where the completion began,
    ;; not to whichever window is first.
    (if (and focused *completion--origin*) (select-window *completion--origin*)))
  (if (member completion-buffer-name (all-buffer-names))
      (kill-buffer completion-buffer-name))
  (setq *completion--window* nil)
  (setq *completion--origin* nil)
  (setq *completion--origin-buffer* nil)
  (setq *completion--window-count* 0)
  (setq *completion--items* nil)
  (setq *completion--spans* nil)
  (setq *completion--page* nil)
  (setq *completion--kind* nil)
  (setq *completion--all-items* nil)
  (setq *completion--anchor* nil)
  (setq *completion--pattern* nil)
  (setq *completion--index* 0)
  (setq *completion--on-choose* nil)
  ;; Not when taken away already: the map there now is another's.
  (if *completion--keys* (clear-transient-keymap))
  (setq *completion--keys* nil))

;; ---------------------------------------------------------------------------
;; Taking over
;; ---------------------------------------------------------------------------
;;
;; `*completion-read-function*' set back to nil brings back the cycling the
;; editor does on its own.

(defconst completion-minibuffer-name "*Minibuffer*"
  "The buffer a prompt reads into, whose text the strip narrows by.")

(setq *completion-read-function* 'completion--present)

;; How a list built in the background tells the strip it has grown.
(setq *completion-invalidated-function* 'completion-reconsider)

;; How candidates are matched, in a buffer and as the strip narrows alike.
(setq *completion-filter-function* 'fuzzy-filter)

;; For every mode: a strip can be open in front of any buffer.
(add-hook nil "window-size-change-functions" 'completion--resize)
(add-hook nil "post-command-hook" 'completion--refresh)

;; M-x, matched as everything else is, so that M-x cap finds capitalize-word.
(defun completion-commands-fuzzy (pattern)
  "Command names matching PATTERN, best first."
  (fuzzy-filter pattern (all-commands)))

(setq *command-completion-function* 'completion-commands-fuzzy)

;; What a candidate's description is drawn in, and "No matches": quieter than
;; the candidates, as in Emacs.
(define-face 'completion-match nil nil '("bold" "underline"))
(define-face 'completion-annotation "bright-black" nil '("italic"))

(log "End of the completion.lisp")
(provide 'completion)
