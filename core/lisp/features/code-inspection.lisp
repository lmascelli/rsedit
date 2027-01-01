;;; code-inspection --- navigation, context and documentation for source buffers.
;;; User manual: the code-inspection page.
;;; Design: doc/architettura-editor.typ, <mod-code-inspection>.

(require 'commands)
(require 'debug)

(defvar eldoc-idle-delay 0.4
  "Seconds of idle time before showing documentation at point.")

;; Each entry is (NAME LABEL TARGET START END DETAIL). TARGET selects the
;; name. START and END enclose the definition, including nested definitions.
;; Positions use buffer characters, never bytes or protocol columns.

(defun code-inspection--key ()
  "Identify both the text and the providers of the accessible part."
  (list (buffer-modified-tick) (major-mode) (point-min) (point-max)
        (get (major-mode) 'imenu-generic-expression)
        (and (featurep 'lsp) (lsp--supports-p "documentSymbolProvider")
             (buffer-get 'lsp-server))
        (buffer-get 'lsp-uri) (get (major-mode) 'fold-method)
        (get (major-mode) 'imenu-body-start) (get (major-mode) 'imenu-body-end)))

(defun code-inspection--end (end blocks)
  "Extend the header ending at END through its outermost body in BLOCKS."
  (let ((body (get (major-mode) 'imenu-body-start))
        (limit end) (last end))
    (when (and body (< end (point-max)))
      (let ((next (buffer-substring (+ end 1) (min (point-max) (+ end 256)))))
        (when (string-match body next)
          (setq limit (+ end (match-end 0))))))
    (while (and blocks (<= (caar blocks) limit))
      (setq last (max last (cdar blocks)))
      (setq blocks (cdr blocks)))
    (min (+ (point-max) 1) (+ last 1))))

(defun code-inspection--local ()
  "Build the language's index with one scan per rule and a shared block list."
  (save-match-data
    (let* ((rules (get (major-mode) 'imenu-generic-expression))
           (blocks (and rules (fold-blocks (get (major-mode) 'fold-method) t)))
           (closing (get (major-mode) 'imenu-body-end))
           (ends (and closing (nth 1 (scan-buffer closing t (point-max)))))
           (entries nil))
      (dolist (rule rules)
        (let ((pattern (nth 1 rule)) (group (nth 2 rule)) (rest blocks))
          (dolist (hit (nth 1 (scan-buffer pattern t (point-max))))
            (let* ((line (nth 5 hit))
                   (start (- (nth 4 hit) (nth 6 hit)))
                   (end (+ start (length line)))
                   (state (syntax-ppss (nth 4 hit))))
              (when (and (not (nth 2 state)) (not (nth 3 state))
                         (string-match pattern line) (match-beginning group))
                (let* ((name (match-string group line))
                       (target (+ start (match-beginning group)))
                       (label (if (car rule) (concat (car rule) " / " name) name)))
                  (while (and rest (< (caar rest) start)) (setq rest (cdr rest)))
                  (while (and ends (< (nth 4 (car ends)) end)) (setq ends (cdr ends)))
                  (when ends (setq end (+ (nth 4 (car ends)) (length (nth 5 (car ends))))))
                  (setq entries
                        (cons (list name label target start
                                    (code-inspection--end end rest)
                                    (string-trim line))
                              entries))))))))
      (reverse entries))))

(defun code-inspection--position (position unit)
  "Read a valid LSP POSITION in UNIT, or nil for an incomplete reply."
  (when (and (numberp (lsp--field position "line"))
             (numberp (lsp--field position "character"))
             (>= (map-elt position "line") 0)
             (>= (map-elt position "character") 0))
    (lsp--position position unit)))

(defun code-inspection--symbols (items unit uri parent)
  "Read flat and nested ITEMS belonging to URI in UNIT under PARENT."
  (let ((result nil))
    (dolist (item (lsp--list items))
      (let* ((name (lsp--field item "name"))
             (location (lsp--field item "location"))
             (range (or (lsp--field location "range") (lsp--field item "range")))
             (selection (lsp--field item "selectionRange"))
             (start (code-inspection--position (lsp--field range "start") unit))
             (end (code-inspection--position (lsp--field range "end") unit))
             (target (or (code-inspection--position (lsp--field selection "start") unit) start))
             (owner (or parent (lsp--field item "containerName"))))
        (when (and (stringp name) (not (equal name ""))
                   (equal uri (lsp--field location "uri" uri)))
          (let ((label (if (and (stringp owner) (> (length owner) 0))
                           (concat owner " / " name) name)))
            (when (and start end (<= start target) (<= target end)
                       (<= (point-min) target) (<= target (point-max)))
              ;; A field or local variable is a jump target, not a scope.
              (let ((kind (lsp--field item "kind"))
                    (detail (lsp--field item "detail")))
                (setq result
                      (cons (list name label target start
                                  (if (or (not kind) (member kind '(2 3 4 5 6 9 10 11 12 23)))
                                      end start)
                                  (and (stringp detail) (> (length detail) 0) detail))
                            result))))
            (dolist (child (code-inspection--symbols (lsp--field item "children") unit uri label))
              (setq result (cons child result)))))))
    (reverse result)))

(defun code-inspection--publish (entries)
  "Give each window the labels for its point when the mode is enabled."
  (when (minor-mode-p 'which-function-mode)
    (let* ((labels (mapcar (lambda (item)
                             (vector (nth 3 item) (nth 4 item) (nth 1 item)))
                           entries))
           (context (cons (buffer-modified-tick) (apply 'vector labels)))
           (old (buffer-get 'code-inspection--context))
           (current (buffer-get 'mode-line-context)))
      (buffer-put 'code-inspection--context
                  (cons context (if (and old (eq current (car old))) (cdr old) current)))
      (buffer-put 'mode-line-context context))))

(defun code-inspection--withdraw ()
  "Restore the previous context only while our labels are still installed."
  (let ((old (buffer-get 'code-inspection--context)))
    (when (and old (eq (buffer-get 'mode-line-context) (car old)))
      (buffer-put 'mode-line-context (cdr old)))
    (buffer-put 'code-inspection--context nil)))

(defun code-inspection--store (key entries)
  "Cache ENTRIES under KEY, including an empty index."
  (buffer-put 'code-inspection--cache (cons key entries))
  (code-inspection--publish entries)
  entries)

(defun code-inspection--received (buffer key server result)
  "Install RESULT for BUFFER if KEY still identifies the requested document."
  (when (member buffer (all-buffer-names))
    (let ((callback nil) (entries nil))
      (with-current-buffer buffer
        (lambda ()
          (let ((pending (buffer-get 'code-inspection--request)))
            (when (and (equal key (car pending)) (equal key (code-inspection--key)))
              (setq callback (nth 2 pending))
              (buffer-put 'code-inspection--request nil)
              (setq entries
                    (code-inspection--store
                     key (or (code-inspection--symbols result (get server 'unit) (nth 6 key) nil)
                             (code-inspection--local))))))))
      ;; The list can have the focus while the answer arrives. It need
      ;; not take the callback away from a prompt or from Eldoc.
      (when (and (tab-get 'imenu-list--window)
                 (eq key (car (buffer-get 'code-inspection--cache buffer))))
        (imenu-list--received buffer))
      (when (and callback (equal buffer (current-buffer)))
        (funcall callback entries key)))))

(defun code-inspection--index (&optional callback)
  "Return the index now, or nil while LSP works. A foreground CALLBACK
receives entries and a key, immediately or when the shared request finishes."
  (let* ((key (code-inspection--key))
         (cached (buffer-get 'code-inspection--cache))
         (server (nth 5 key))
         (pending (buffer-get 'code-inspection--request))
         (buffer (current-buffer)))
    (if (or (equal key (car cached)) (not server))
        (let ((entries (if (equal key (car cached)) (cdr cached)
                           (code-inspection--store key (code-inspection--local)))))
          (when callback (funcall callback entries key))
          entries)
        (let* ((waiting (and (equal key (car pending))
                             (assoc (nth 1 pending) (get server 'requests))))
               (id (if waiting (nth 1 pending)
                       (lsp--request
                        server "textDocument/documentSymbol" (lsp--document-params)
                        (lambda (source result)
                          (code-inspection--received buffer key source result))
                        :buffer buffer :timed t
                        :on-error (lambda (source why)
                                    (code-inspection--received buffer key source nil))))))
          ;; An explicit jump takes precedence over an automatic hint.
          (when (or (not waiting)
                    (and callback (not (eq (nth 2 pending) 'code-inspection--choose))))
            (buffer-put 'code-inspection--request (list key id callback)))
          nil))))

(defun code-inspection--choose (entries key)
  "Complete a definition in ENTRIES, keeping duplicate labels selectable."
  (if (null entries)
      (message "No definitions in this buffer")
      (let ((choices nil) (buffer (current-buffer)) (pairs nil))
        ;; Build one lookup table, even for thousands of unique labels.
        (dolist (item entries)
          (setq pairs (cons (nth 1 item) (cons (nth 2 item) pairs))))
        (let ((first (apply 'make-map pairs)))
          (dolist (item entries)
            (let ((label (nth 1 item)) (target (nth 2 item)))
              (unless (= target (map-elt first label))
                (let ((place (position-to-line-column target)))
                  (setq label (format "%s (line %d, col %d)" label (car place) (nth 1 place)))))
              (setq choices (cons (cons label target) choices)))))
        (let ((labels (reverse (mapcar 'car choices))))
          (minibuffer-read "Go to definition:"
            (lambda (answer)
              (if (and (equal buffer (current-buffer)) (equal key (code-inspection--key)))
                  (goto-char (cdr (assoc answer choices)))
                  (message "Definitions changed. Run imenu again.")))
            (lambda (input) (fuzzy-filter input labels))
            :key 'imenu :category 'definition :require-match t)))))

(defcommand imenu (&optional sidebar) ("P")
  "Choose a definition in this buffer and jump to its name.
With a prefix argument SIDEBAR, toggle `imenu-list' instead."
  (if sidebar (imenu-list) (code-inspection--index 'code-inspection--choose))
  nil)

(defun code-inspection--enclosing (entries)
  "Return the innermost of ENTRIES enclosing point, or nil."
  (let ((best nil) (at (point)))
    (dolist (item entries)
      (when (and (<= (nth 3 item) at) (< at (nth 4 item))
                 (or (not best) (< (- (nth 4 item) (nth 3 item))
                                   (- (nth 4 best) (nth 3 best)))))
        (setq best item)))
    best))

(defun which-function ()
  "Return the innermost definition enclosing point, or nil."
  (nth 1 (code-inspection--enclosing (code-inspection--index))))

;; The list of definitions beside the source.

(defvar imenu-list-width 32
  "Width in columns of a newly opened Imenu list.")

(make-mode 'imenu-list-mode)
(put 'imenu-list-mode 'fold-method 'indentation)
(add-syntax-rule 'imenu-list-mode "^# .*" 'keyword)
(add-syntax-rule 'imenu-list-mode "  [0-9]+$" 'comment)
(tab-set-transient 'imenu-list--window t)

(defun imenu-list--name (&optional tab)
  "Name the list of TAB, the selected one by default."
  (let ((id (or tab (selected-tab))))
    (if (= id 0) "*Imenu*" (format "*Imenu<%d>*" id))))

(defun imenu-list--tab-closing ()
  "Release the list and its index when its tab goes away."
  (let ((name (imenu-list--name closing-tab)))
    (when (eq (major-mode name) 'imenu-list-mode) (close-buffer name))))

(defun imenu-list--window ()
  "Return the window still showing this tab's list, if any."
  (let ((side (tab-get 'imenu-list--window)))
    (when (and side (equal (window-buffer side) (imenu-list--name))
               (eq (major-mode (window-buffer side)) 'imenu-list-mode))
      side)))

(defun imenu-list--before (a b)
  "Order definitions A and B by position, enclosing definitions first."
  (if (= (nth 3 a) (nth 3 b)) (> (nth 4 a) (nth 4 b)) (< (nth 3 a) (nth 3 b))))

(defun imenu-list--contains (outer inner)
  "Whether INNER is strictly inside OUTER in source order."
  (and (< (nth 3 inner) (nth 4 outer))
       (<= (nth 4 inner) (nth 4 outer))
       (or (< (nth 3 outer) (nth 3 inner)) (< (nth 4 inner) (nth 4 outer)))))

(defun imenu-list--text (rows waiting)
  "Format ROWS in their source buffer. With WAITING the server has yet to reply."
  (let ((parents nil) (lines nil))
    (dolist (item rows)
      (while (and parents (not (imenu-list--contains (car parents) item)))
        (setq parents (cdr parents)))
      ;; Keep a group or a flat symbol's container when it has no row.
      (let ((label (nth 1 item)))
        (when (and parents (equal label (concat (nth 1 (car parents)) " / " (car item))))
          (setq label (car item)))
        (setq lines (cons (format "%s%s  %d" (make-string (* 2 (length parents)) " ")
                                  label (line-number-at-pos (nth 2 item) t))
                          lines)))
      (setq parents (cons item parents)))
    ;; Even a name with a newline occupies exactly one row.
    (string-join
     (mapcar (lambda (line) (replace-regexp-in-string "[\r\n\t]" " " line))
             (cons (concat "# " (current-buffer))
                   (cond (lines (reverse lines)) (waiting '("Finding definitions..."))
                         (t '("No definitions")))))
     "\n")))

(defun imenu-list--draw (text rows cache source)
  "Replace the list with TEXT and remember the ROWS of CACHE from SOURCE."
  (set-buffer-read-only nil)
  (unwind-protect
      (progn
        (remove-folds 'folding)
        (clear-buffer)
        (insert text)
        (set-buffer-modified-p nil)
        (buffer-put 'imenu-list--source source)
        (buffer-put 'imenu-list--cache cache)
        (buffer-put 'imenu-list--rows rows))
    (set-buffer-read-only t)))

(defun imenu-list--update (side)
  "Show this window's index in SIDE. Only move the highlight on a change of scope."
  (let* ((source (current-buffer)) (window (selected-window)) (list-name (window-buffer side))
         (entries (code-inspection--index))
         (cached (buffer-get 'code-inspection--cache))
         (cache (and (equal (car cached) (code-inspection--key)) cached))
         (redraw (or (not (eq cache (buffer-get 'imenu-list--cache list-name)))
                     (not (equal source (buffer-get 'imenu-list--source list-name)))))
         (old (buffer-get 'imenu-list--here list-name))
         (here (if (and (not redraw) (equal (point) (buffer-get 'imenu-list--point list-name)))
                   old (code-inspection--enclosing entries))))
    (buffer-put 'imenu-list--origin window list-name)
    (buffer-put 'imenu-list--point (point) list-name)
    (when (or redraw (not (eq here old)))
      (let* ((rows (if redraw (sort entries 'imenu-list--before)
                       (buffer-get 'imenu-list--rows list-name)))
             (text (and redraw (imenu-list--text rows (not cache))))
             (row (and here (seq-position rows here))))
        ;; Only the selected window records where it left point.
        (select-window side)
        (unwind-protect
            (progn
              (when redraw (imenu-list--draw text rows cache source))
              (remove-overlays 'imenu-list)
              (buffer-put 'imenu-list--here here)
              (when (or redraw row)
                (goto-char (line-column-to-position (+ 2 (or row 0)) 0))
                (when row
                  (mapc 'open-fold (folds-at (point)))
                  (make-overlay (point) (line-end-position) 'region 1 'imenu-list :extend t))
                (recenter 0.5)))
          (select-window window))))))

(defun imenu-list--source-p ()
  "Whether the selected window shows a buffer to follow."
  (and (buffer-role-derived-p (buffer-role) 'editing)
       (equal (current-buffer) (window-buffer))
       (member (selected-window) (window-list))))

(defcommand imenu-list-refresh () nil
  "Refresh the list from its source window, leaving the focus in the list."
  (let ((side (imenu-list--window)) (origin (buffer-get 'imenu-list--origin)))
    (when (equal side (selected-window))
      (unwind-protect
          (if (and origin (select-window origin) (imenu-list--source-p))
              (imenu-list--update side)
              (message "Source window closed"))
        (select-window side)))))

(defun imenu-list--received (buffer)
  "Update a visible list waiting for BUFFER, without moving to another source."
  (let ((side (imenu-list--window)))
    (when (and side (equal buffer (buffer-get 'imenu-list--source (window-buffer side))))
      (cond ((equal side (selected-window)) (imenu-list-refresh))
            ((and (equal (current-buffer) buffer) (imenu-list--source-p))
             (imenu-list--update side))))))

(defun imenu-list--selected (selected previous)
  "Catch up when switching to the list from PREVIOUS before the idle timer runs."
  (when (and (equal selected (imenu-list--window)) previous
             (window-buffer previous)
             (buffer-role-derived-p (buffer-role (window-buffer previous)) 'editing))
    (buffer-put 'imenu-list--origin previous)
    (imenu-list-refresh)))

(defcommand imenu-list-visit () nil
  "Go to the definition on this line in its source window, keeping the list open."
  (let* ((side (selected-window)) (origin (buffer-get 'imenu-list--origin))
         (source (buffer-get 'imenu-list--source)) (cache (buffer-get 'imenu-list--cache))
         (line (line-number-at-point))
         (item (and (> line 1) (nth (- line 2) (buffer-get 'imenu-list--rows)))))
    (cond ((not item) (message "No definition on this line"))
          ((not (and origin (select-window origin))) (message "Source window closed"))
          ((and (equal source (current-buffer)) (eq cache (buffer-get 'code-inspection--cache))
                (equal (car cache) (code-inspection--key)))
           (goto-char (nth 2 item))
           (imenu-list--update side))
          (t (select-window side) (imenu-list-refresh)
             (message "Definitions changed. Choose again.")))))

(defcommand imenu-list () nil
  "Toggle this tab's list of definitions to the right of the source window.
Return visits a name, Tab folds a subtree, g refreshes and q closes the list."
  (let ((side (imenu-list--window)) (name (imenu-list--name)) (from (selected-window)))
    (cond
     (side
      (tab-put 'imenu-list--window nil)
      (let ((origin (buffer-get 'imenu-list--origin name)))
        (when (and (equal side from) origin) (select-window origin)))
      (if (> (count-windows) 1) (delete-window side) (quit-window)))
     ((not (imenu-list--source-p)) (message "Select a source window first"))
     ((and (get-buffer name) (not (eq (major-mode name) 'imenu-list-mode)))
      (message "Buffer %s is already in use" name))
     (t
      (buffer-create name :mode 'imenu-list-mode :role 'view)
      (let ((width (max 1 (min imenu-list-width (floor (/ frame-width 2))))))
        (when (split-window-right (- 0 width))
          (other-window 1)
          (switch-to-buffer name)
          (setq side (selected-window))
          (tab-put 'imenu-list--window side)
          (select-window from)
          (imenu-list--update side)
          (select-window side)))))))

(define-key 'imenu-list-mode "<ret>" 'imenu-list-visit)
(put 'imenu-list-mode 'double-click-command 'imenu-list-visit)
(define-key 'imenu-list-mode "n" 'next-line)
(define-key 'imenu-list-mode "j" 'next-line)
(define-key 'imenu-list-mode "p" 'previous-line)
(define-key 'imenu-list-mode "k" 'previous-line)
(define-key 'imenu-list-mode "g" 'imenu-list-refresh)
(define-key 'imenu-list-mode "q" 'imenu-list)
(with-eval-after-load 'folding
  (define-key 'imenu-list-mode "<tab>" 'fold-toggle))

(define-minor-mode which-function-mode nil
  "Show the definition at each window's point in the mode line of this buffer.")

(defun code-inspection--context ()
  "Refresh labels on activation and remove them on deactivation."
  (if (minor-mode-p 'which-function-mode)
      (if (equal (code-inspection--key) (car (buffer-get 'code-inspection--cache)))
          (code-inspection--publish (cdr (buffer-get 'code-inspection--cache)))
          (code-inspection--index))
      (code-inspection--withdraw)))

;; Contextual documentation.

(defun code-inspection--names ()
  "The symbol at point and the name of the enclosing call, if any."
  (let* ((state (syntax-ppss))
         (bounds (bounds-of-thing-at-point 'symbol))
         (symbol (and bounds (buffer-substring (car bounds) (nth 1 bounds))))
         (open (nth 4 state))
         (operator (get (major-mode) 'eldoc-operator-regexp))
         (callee nil))
    (when (and open (>= open (point-min)) (equal (buffer-substring open (+ 1 open)) "("))
      (let ((text (if operator (buffer-substring (+ open 1) (min (+ open 257) (point-max)))
                      (buffer-substring (max (point-min) (- open 256)) open))))
        (when (string-match (or operator "([\\w-]+)[ \t]*$") text)
          (setq callee (match-string 1 text)))))
    (list symbol callee)))

(defun code-inspection--local-doc (names entries)
  "Look up NAMES in the mode's documentation source and the shared ENTRIES."
  (let ((provider (get (major-mode) 'eldoc-documentation-function))
        (doc nil))
    (dolist (name names)
      (when (and name (not doc))
        (when provider
          (setq doc (condition-case error (funcall provider (intern name)) (error nil))))
        (unless doc
          (let ((item (assoc name entries)))
            (when item (setq doc (or (nth 5 item) (nth 1 item))))))))
    doc))

(make-mode 'eldoc-documentation-mode)
(define-key 'eldoc-documentation-mode "q" 'quit-window)

(defun code-inspection--display (doc full)
  "Show DOC briefly in the echo area, or in a read-only buffer for FULL."
  (cond ((or (not (stringp doc)) (equal (string-trim doc) ""))
         (when full (message "No documentation here")))
        (full
         (buffer-create "*eldoc*" :mode 'eldoc-documentation-mode :role 'document-view)
         (with-current-buffer "*eldoc*"
           (lambda ()
             (set-buffer-read-only nil)
             (clear-buffer)
             (insert doc)
             (goto-char (point-min))
             (set-buffer-modified-p nil)
             (set-buffer-read-only t)))
         (display-buffer-in-strip "*eldoc*" (min 12 (+ 1 (length (split-string doc "\n"))))))
        ((not (current-message))
         (set-echo-message (car (split-string (string-trim doc) "\n"))))))

(defun code-inspection--documentation (full)
  "Show a signature in a call, hover information or a local declaration."
  (save-match-data
    (let* ((names (code-inspection--names))
           (server (and (featurep 'lsp) (buffer-get 'lsp-server)))
           (signature (and (nth 1 names) server (lsp--provider server "signatureHelpProvider")))
           (buffer (current-buffer)) (at (point))
           (mode (major-mode))
           (wanted (lambda ()
                     (and (equal buffer (current-buffer)) (= (point) at)
                          (eq mode (major-mode))
                          (or full (and (minor-mode-p 'eldoc-mode) (not (current-message)))))))
           (answer (lambda (doc)
                     (when (funcall wanted)
                       (if (and (stringp doc) (> (length (string-trim doc)) 0))
                           (code-inspection--display doc full)
                           (code-inspection--index
                            (lambda (entries key)
                              (when (funcall wanted)
                                (code-inspection--display
                                 (code-inspection--local-doc names entries) full)))))))))
      (if (or signature (and (car names) server (lsp--provider server "hoverProvider")))
          (lsp--request server
            (if signature "textDocument/signatureHelp" "textDocument/hover")
            (lsp--point-params server)
            (lambda (source result)
              (if signature
                  (let* ((items (lsp--list (lsp--field result "signatures")))
                         (item (or (lsp--at-index items (lsp--field result "activeSignature"))
                                   (car items))))
                    (funcall answer
                             (and item (concat (lsp--field item "label" "") "\n"
                                               (lsp--documentation (lsp--field item "documentation"))))))
                  (funcall answer (lsp--documentation (lsp--field result "contents")))))
            :buffer buffer :timed t :on-error (lambda (source why) (funcall answer nil)))
          (funcall answer nil)))))

(defcommand eldoc-doc-buffer () nil
  "Show documentation at point in a read-only buffer. Close it with q."
  (code-inspection--documentation t))

(define-minor-mode eldoc-mode nil
  "Show documentation for this buffer in the echo area after a pause.")

(defvar code-inspection--scheduled nil
  "Non-nil while a single idle callback is waiting for input to stop.")

(defun code-inspection--idle ()
  "Refresh the selected source buffer after a pause."
  (setq code-inspection--scheduled nil)
  (let ((side (imenu-list--window)))
    (cond ((and side (imenu-list--source-p)) (imenu-list--update side))
          ((and (equal side (selected-window)) (buffer-get 'imenu-list--origin))
           (imenu-list-refresh))
          ((minor-mode-p 'which-function-mode) (code-inspection--index))))
  (when (and (minor-mode-p 'eldoc-mode) (not (current-message)))
    (code-inspection--documentation nil)))

(defun code-inspection--schedule ()
  "Use one idle timer for the entire burst of commands."
  (unless code-inspection--scheduled
    (run-with-idle-timer eldoc-idle-delay nil 'code-inspection--idle)
    (setq code-inspection--scheduled t)))

(defun imenu-list--schedule ()
  "Follow edits and movement only while the list is visible."
  (when (and (tab-get 'imenu-list--window) (not (eq (major-mode) 'imenu-list-mode)))
    (code-inspection--schedule)))

(defun imenu-list--windows-changed (&rest ignored)
  "Find the list again after a layout change, including one made by Winner."
  (let* ((name (imenu-list--name))
         (side (and (eq (major-mode name) 'imenu-list-mode)
                    (seq-find (lambda (id) (equal (window-buffer id) name)) (window-list)))))
    (tab-put 'imenu-list--window side)
    (when side
      (unless (member (buffer-get 'imenu-list--origin name) (window-list))
        (let ((source (buffer-get 'imenu-list--source name)))
          (buffer-put 'imenu-list--origin
                      (seq-find (lambda (id) (equal (window-buffer id) source)) (window-list))
                      name)))
      (code-inspection--schedule))))

(defun code-inspection--reset ()
  "Discard context owned by the previous major mode."
  (unless (minor-mode-p 'which-function-mode)
    (when (buffer-get 'code-inspection--context) (code-inspection--withdraw)))
  (let ((cache (buffer-get 'code-inspection--cache)))
    (when (and cache (not (eq (nth 1 (car cache)) (major-mode))))
      (buffer-put 'code-inspection--cache nil))))

(add-hook 'which-function-mode "minor-mode-hook" 'code-inspection--context)
(add-hook 'which-function-mode "after-revert-hook" 'code-inspection--index)
(add-hook 'which-function-mode "post-command-hook" 'code-inspection--schedule)
(add-hook 'eldoc-mode "post-command-hook" 'code-inspection--schedule)
(add-hook nil "post-command-hook" 'imenu-list--schedule)
(add-hook nil "window-configuration-change-hook" 'imenu-list--windows-changed)
(add-hook nil "window-buffer-change-functions" 'imenu-list--windows-changed)
(add-hook nil "window-selection-change-functions" 'imenu-list--selected)
(add-hook nil "after-select-tab-hook" 'imenu-list--windows-changed)
(add-hook nil "before-close-tab-hook" 'imenu-list--tab-closing)
(add-hook nil "after-revert-hook" 'imenu-list--schedule)
(add-hook nil "after-change-major-mode-hook" 'code-inspection--reset)
(provide 'code-inspection)
