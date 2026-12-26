;;; spyglass-search --- pickers over the matches of grep and occur.
;;;
;;; A search of the project's files that runs as you type, the lines of this
;;; buffer that a pattern matches, and a picker over a list of places that a
;;; search, a compilation or another producer made. Each is a list the
;;; editor's own: M-g n and M-g p walk it once the picker has closed.
;;; User manual: the `spyglass' page.
;;; Design: `doc/architettura-editor.typ, <mod-spyglass>`.

(require 'spyglass-core)
(require 'spyglass-sources)
(require 'occur)
(require 'project)

(defvar spyglass-grep-delay 0.25
  "How long, in seconds, typing has to stop before `spyglass-grep' starts a
search for what is typed.")

(defvar spyglass-grep-regexp nil
  "When t, what is typed in `spyglass-grep' and `spyglass-occur' is a regular
expression, and otherwise a plain string.")

(defvar spyglass-results-limit 1000
  "How many places of a list a picker lists, at most.")

;; ---------------------------------------------------------------------------
;; The places of a list, as candidates
;; ---------------------------------------------------------------------------

;; (BUFFER ROOT COUNT CANDIDATES-NEWEST-FIRST): what was read of the list
;; shown, forgotten whenever a list is made or chosen.
(setq spyglass--converted nil)

(defun spyglass--result-label (kind source line root)
  "What a place of a list begins with: the file it is in, from ROOT when it is
under ROOT, and its LINE; for a place in a buffer the line alone."
  (if (equal kind "file")
      (format "%s:%d: "
              (if (and root (string-prefix-p root source))
                  (substring source (length root))
                  (spyglass--abbreviate source))
              line)
      (format "%d: " line)))

(defun spyglass--result-candidate (entry index buffer root)
  "The candidate of ENTRY, entry INDEX of the list in BUFFER: (TEXT KIND
SOURCE LINE INDEX BUFFER SPANS), SPANS the matches in TEXT."
  (let* ((kind (nth 0 entry))
         (source (nth 1 entry))
         (line (or (nth 2 entry) 1))
         (whole (or (nth 5 entry) ""))
         (text (string-trim-left whole))
         (lead (- (length whole) (length text)))
         (label (spyglass--result-label kind source line root))
         (start (nth 6 entry))
         (end (nth 7 entry))
         (span (if (and (numberp start) (numberp end) (> end start))
                   (cons (+ (length label) (max 0 (- start lead)))
                         (+ (length label) (max 0 (- end lead))))
                   nil)))
    (cons (concat label (string-trim-right text))
          (list kind source line index buffer (if span (list span) nil)))))

(defun spyglass--same-line-p (a b)
  "Whether the candidates A and B are places on the same line."
  (and a b
       (equal (nth 2 a) (nth 2 b))
       (equal (nth 3 a) (nth 3 b))
       (equal (nth 1 a) (nth 1 b))))

(defun spyglass--merge (first more)
  "FIRST, a candidate, with the matches of MORE, one on the same line."
  (list (nth 0 first) (nth 1 first) (nth 2 first) (nth 3 first) (nth 4 first)
        (nth 5 first) (append (nth 6 first) (nth 6 more))))

(defun spyglass--result-items (buffer &optional root)
  "The candidates of the places of the list in BUFFER, its files named from
ROOT, from as many places as `spyglass-results-limit' allows, a line once
however many times it matches. A list still filling is read from where the
last call stopped."
  (if (or (null buffer) (not (member buffer (all-buffer-names))))
      nil
      (let* ((count (min (or (results-count buffer) 0) spyglass-results-limit))
             (same (and spyglass--converted
                        (equal (nth 0 spyglass--converted) buffer)
                        (equal (nth 1 spyglass--converted) root)
                        (<= (nth 2 spyglass--converted) count)))
             (index (if same (nth 2 spyglass--converted) 0))
             (found (if same (nth 3 spyglass--converted) nil)))
        (while (< index count)
          (let ((entry (results-entry index buffer)))
            (when entry
              (let ((candidate (spyglass--result-candidate entry index buffer root)))
                ;; A line that matches twice is listed once, both matches lit.
                (setq found (if (spyglass--same-line-p candidate (car found))
                                (cons (spyglass--merge (car found) candidate) (cdr found))
                                (cons candidate found))))))
          (setq index (+ index 1)))
        (setq spyglass--converted (list buffer root count found))
        (reverse found))))

(defun spyglass--result-path (item)
  "The file ITEM's place is in, in full, or nil for a place in a buffer."
  (if (equal (nth 1 item) "file") (expand-file-name (nth 2 item)) nil))

(defun spyglass--result-preview (item)
  "What the preview shows of ITEM: its file or its buffer, at its line."
  (if (equal (nth 1 item) "file")
      (list 'file (spyglass--result-path item) (nth 3 item))
      (list 'buffer (nth 2 item) (nth 3 item))))

(defun spyglass--result-icon (item)
  "The icon of ITEM's file, or of a line of a buffer."
  (if (equal (nth 1 item) "file")
      (spyglass-file-icon (nth 2 item))
      (spyglass-icon "≡" "" 'spyglass-icon)))

(defun spyglass--result-highlight (item)
  "The spans of ITEM's text that matched."
  (nth 6 item))

(defun spyglass--visit-result (item how)
  "Go to ITEM's place, where HOW says, as the list's own visit goes: the line
is marked, and M-g n goes on from it."
  (spyglass--place how)
  (let ((buffer (nth 5 item)))
    (if (and buffer (member buffer (all-buffer-names)))
        (let ((was results-visit-same-window))
          (setq results-visit-same-window t)
          (unwind-protect (results-visit (nth 4 item) buffer)
            (setq results-visit-same-window was)))
        (if (equal (nth 1 item) "file")
            (spyglass-open-file (spyglass--result-path item) (nth 3 item))
            (spyglass-open-buffer (nth 2 item) (nth 3 item))))))

(defun spyglass--result-options ()
  "The options every picker over a list shares."
  (list :opens t
        :icon 'spyglass--result-icon
        :preview 'spyglass--result-preview
        :highlight 'spyglass--result-highlight
        :action 'spyglass--visit-result))

;; ---------------------------------------------------------------------------
;; Following a list that fills in the background
;; ---------------------------------------------------------------------------

(setq spyglass--followed nil) ; the list the open picker shows while it fills

(defun spyglass--filling-p (buffer)
  "Whether a search is still filling the list in BUFFER."
  (let ((state (and buffer (results-state buffer))))
    (and state (not (nth 3 state)))))

(defun spyglass--follow (buffer)
  "Show the places found in BUFFER as they come, while its search runs."
  (unless (equal spyglass--followed buffer)
    (setq spyglass--followed buffer)
    (run-with-idle-timer 0.15 nil 'spyglass--follow-poll buffer)))

(defun spyglass--follow-poll (buffer)
  "Ask the open picker for its candidates again while BUFFER fills."
  (when (equal spyglass--followed buffer)
    (if (and spyglass--active (member buffer (all-buffer-names)))
        (let ((filling (spyglass--filling-p buffer)))
          (spyglass-refresh)
          (if filling
              (run-with-idle-timer 0.2 nil 'spyglass--follow-poll buffer)
              (setq spyglass--followed nil)))
        (setq spyglass--followed nil))))

;; ---------------------------------------------------------------------------
;; Searching the files as you type
;; ---------------------------------------------------------------------------

(setq spyglass--grep-root nil)    ; the directory searched
(setq spyglass--grep-wanted nil)  ; what is typed, waiting for the search
(setq spyglass--grep-query nil)   ; what the list shown was searched for
(setq spyglass--grep-buffer nil)  ; that list
(setq spyglass--grep-kept nil)    ; the list M-g n walked before the picker

(defun spyglass--drop-list (buffer)
  "Stop the search filling BUFFER, and close it."
  (when (and buffer (member buffer (all-buffer-names)))
    (condition-case nil (stop-worker buffer) (error nil))
    (condition-case err
        (kill-buffer-without-saving buffer)
      (error (log (format "spyglass: closing %s: %s" buffer err))))))

(defun spyglass--grep-start (query)
  "Search the files for QUERY, when it is still what is typed."
  (when (and spyglass--active
             (eq (spyglass--opt :items) spyglass--grep-items)
             (equal query spyglass--grep-wanted)
             (not (equal query spyglass--grep-query)))
    (spyglass--drop-list spyglass--grep-buffer)
    (setq spyglass--converted nil)
    (setq spyglass--grep-query query)
    (setq spyglass--grep-buffer
          (condition-case err
              (grep--scan query spyglass--grep-root spyglass-grep-regexp)
            (error (message "spyglass: %s" err) nil)))
    (spyglass-refresh)
    (if spyglass--grep-buffer (spyglass--follow spyglass--grep-buffer))))

(setq spyglass--grep-items
      (lambda (query)
        (cond ((string= query "")
               (setq spyglass--grep-wanted nil)
               nil)
              ((equal query spyglass--grep-query)
               (spyglass--result-items spyglass--grep-buffer spyglass--grep-root))
              (t
               (unless (equal query spyglass--grep-wanted)
                 (setq spyglass--grep-wanted query)
                 (run-with-idle-timer spyglass-grep-delay nil 'spyglass--grep-start query))
               ;; What the last search found, until the next one starts.
               (spyglass--result-items spyglass--grep-buffer spyglass--grep-root)))))

(defun spyglass--grep-empty ()
  "What the search's list says when it is empty."
  (cond ((string= (or spyglass--query "") "") "Type what to search the files for")
        ((or (not (equal spyglass--query spyglass--grep-query))
             (spyglass--filling-p spyglass--grep-buffer))
         "Searching…")
        (t "No line matches")))

(defun spyglass--grep-cancelled ()
  "Leave no trace of a search the picker closed on unanswered."
  (spyglass--drop-list spyglass--grep-buffer)
  (setq spyglass--grep-buffer nil)
  (if spyglass--grep-kept (set-results-buffer spyglass--grep-kept)))

(apply 'spyglass-define-source 'grep
       (append (list :title "Grep"
                     :live t
                     :items spyglass--grep-items
                     :empty 'spyglass--grep-empty
                     :on-cancel 'spyglass--grep-cancelled)
               (spyglass--result-options)))

(defun spyglass--region-text ()
  "The text of the region, when it is on one line, or nil."
  (if (use-region-p)
      (let ((text (buffer-substring (region-beginning) (region-end))))
        (if (and (not (string= text "")) (not (string-match-p "\n" text))) text nil))
      nil))

(defcommand spyglass-grep () nil
  "Search the files of the project, or of this buffer's directory, as you
type, and go to the line chosen: the places found are the list M-g n walks.
The region, on one line, is what is searched for first."
  (setq spyglass--grep-root (spyglass--files-root))
  (setq spyglass--grep-wanted nil)
  (setq spyglass--grep-query nil)
  (setq spyglass--grep-buffer nil)
  (setq spyglass--grep-kept (results-buffer))
  (spyglass-pick 'grep (spyglass--region-text)))

;; ---------------------------------------------------------------------------
;; The lines of this buffer that match
;; ---------------------------------------------------------------------------

(setq spyglass--occur-query nil)   ; what the list shown was made for
(setq spyglass--occur-buffer nil)  ; that list
(setq spyglass--occur-kept nil)    ; the list M-g n walked before the picker

(setq spyglass--occur-items
      (lambda (query)
        (unless (or (string= query "") (equal query spyglass--occur-query))
          (let ((made (condition-case err
                          (with-current-buffer (spyglass-origin)
                            (lambda () (occur--scan query spyglass-grep-regexp)))
                        (error (message "spyglass: %s" err) nil))))
            (unless (equal made spyglass--occur-buffer)
              (spyglass--drop-list spyglass--occur-buffer))
            (setq spyglass--converted nil)
            (setq spyglass--occur-buffer made)
            (setq spyglass--occur-query query)))
        (if (string= query "")
            nil
            (spyglass--result-items spyglass--occur-buffer nil))))

(defun spyglass--occur-cancelled ()
  "Leave no trace of a list the picker closed on unanswered."
  (spyglass--drop-list spyglass--occur-buffer)
  (setq spyglass--occur-buffer nil)
  (if spyglass--occur-kept (set-results-buffer spyglass--occur-kept)))

(apply 'spyglass-define-source 'occur
       (append (list :title "Occur"
                     :live t
                     :items spyglass--occur-items
                     :empty (lambda ()
                              (if (string= (or spyglass--query "") "")
                                  "Type what the lines must contain"
                                  "No line matches"))
                     :on-cancel 'spyglass--occur-cancelled)
               (spyglass--result-options)))

(defcommand spyglass-occur () nil
  "List the lines of this buffer that contain what is typed, and go to the
one chosen: the lines found are the list M-g n walks."
  (setq spyglass--occur-query nil)
  (setq spyglass--occur-buffer nil)
  (setq spyglass--occur-kept (results-buffer))
  (spyglass-pick 'occur (spyglass--region-text)))

;; ---------------------------------------------------------------------------
;; A list there is already
;; ---------------------------------------------------------------------------

(setq spyglass--results-list nil) ; the list `spyglass-results' shows
(setq spyglass--results-root nil) ; the directory its files are named from

(defun spyglass--result-lists ()
  "The buffers that hold a list of places, newest list first."
  (let ((found nil))
    (dolist (name (all-buffer-names))
      (if (results-state name) (setq found (cons name found))))
    (let ((current (results-buffer)))
      (if (and current (member current found))
          (cons current (let ((rest nil))
                          (dolist (name found)
                            (unless (equal name current) (setq rest (cons name rest))))
                          rest))
          (reverse found)))))

(defun spyglass--list-summary (buffer)
  "What the list in BUFFER is: what was looked for, where, and how many."
  (let ((state (results-state buffer)))
    (if state
        (format "%s%s  %d%s"
                (if (string= (or (nth 0 state) "") "") "" (format "\"%s\" " (nth 0 state)))
                (or (nth 1 state) "")
                (or (nth 2 state) 0)
                (if (nth 3 state) "" "…"))
        "")))

(spyglass-define-source 'result-lists
  :title "Lists"
  :items (lambda () (spyglass--result-lists))
  :icon (lambda (item) (spyglass-icon "≣" "" 'spyglass-icon))
  :annotate (lambda (item) (spyglass--list-summary item))
  :preview (lambda (item) (list 'buffer item 1))
  :action (lambda (item how)
            (results-select item)
            ;; After this picker has closed, from the buffer it came from.
            (run-with-idle-timer 0 nil 'spyglass--results-of item))
  :empty "No list of places")

(apply 'spyglass-define-source 'results
       (append (list :title "Results"
                     :items (lambda ()
                              (if (spyglass--filling-p spyglass--results-list)
                                  (spyglass--follow spyglass--results-list))
                              (spyglass--result-items spyglass--results-list
                                                      spyglass--results-root))
                     :empty "No place matches")
               (spyglass--result-options)))

(defun spyglass--results-of (buffer)
  "Open the picker over the places of the list in BUFFER."
  (setq spyglass--results-list buffer)
  (setq spyglass--converted nil)
  (setq spyglass--results-root (spyglass--files-root))
  (let ((state (results-state buffer)))
    (spyglass-pick (append (list :title (if (and state (not (string= (nth 0 state) "")))
                                            (format "Results: %s" (nth 0 state))
                                            (format "Results: %s" buffer)))
                           (spyglass-source 'results)))))

(defcommand spyglass-results (&optional prefix) ("P")
  "Go to a place of the list M-g n walks -- a search's, a compilation's --
chosen in a picker by any part of its text. With a prefix argument, or when
no list is walked, choose the list first."
  (let ((current (results-buffer))
        (lists (spyglass--result-lists)))
    (cond ((null lists) (message "No list of places"))
          ((or prefix (null current) (not (member current lists)))
           (spyglass-pick 'result-lists))
          (t (spyglass--results-of current)))))

;; ---------------------------------------------------------------------------
;; Their keys and their place among the pickers
;; ---------------------------------------------------------------------------

(dolist (binding '(("g" spyglass-grep) ("o" spyglass-occur) ("e" spyglass-results)))
  (define-map-key 'spyglass-map (car binding) (nth 1 binding)))

(dolist (row '(("Grep" spyglass-grep "search the files as you type")
               ("Occur" spyglass-occur "lines of this buffer that match")
               ("Results" spyglass-results "places of the last list")))
  (unless (assoc (car row) spyglass-builtin-pickers)
    (setq spyglass-builtin-pickers (append spyglass-builtin-pickers (list row)))))

(log "spyglass-search loaded")
(provide 'spyglass-search)
