;;; buffer-list --- the buffers you have, in a buffer.
;;;
;;; C-x b completes a name. C-x C-b and M-x ibuffer open the same listing.
;;; Filtering, grouping and marking leave the names offered by C-x b alone.
;;; User manual: the `buffers' page.
;;; Design: `doc/architettura-editor.typ, <mod-buffer-list>`.

(require 'commands)
(require 'debug)

(make-mode 'buffer-list-mode)

(defconst buffer-list-buffer-name "*Buffer List*"
  "The buffer the listing is shown in, which lists itself too.")

(defconst buffer-list-name-column 4
  "The column the names start at, after the mark, the save flag, the modified
flag and a space.")

(defvar buffer-list-name-width 24
  "Screen columns for Buffer, including one space. Minimum 7. Refresh with g.")

(defvar buffer-list-mode-width 20
  "Screen columns for Mode, including one space. Minimum 5. Refresh with g.")

(defvar buffer-list-sort-key nil
  "Order by name, size, mode, file or recent. With nil keep the supplied order.")
(defvar buffer-list-reverse-sort nil "Reverse the order of the listing.")
(defvar buffer-list-group-by nil
  "Group by mode, directory or project, or nil for a flat list.
A function of a buffer name may also return its group label.")

;; Marks live with their target, so neither a rename nor reuse of an old
;; name can transfer a pending operation to a different buffer.
(defvar buffer-list--serial 0 "Last identity assigned to a listed buffer.")

(defun buffer-list--token (name)
  "Identify the live buffer NAME across redraws."
  (or (buffer-get 'buffer-list--token name)
      (buffer-put 'buffer-list--token (setq buffer-list--serial (+ 1 buffer-list--serial)) name)))

(defun buffer-list--live (row)
  "Return the name for a live (NAME . TOKEN) row, skipping headings and stale rows."
  (and (consp row) (equal (cdr row) (buffer-get 'buffer-list--token (car row))) (car row)))

(defun buffer-list--mark-of (name)
  "Return the selection or deletion mark on NAME."
  (buffer-get 'buffer-list--mark name))

(defun buffer-list--forget (name)
  "Remove both marks from NAME."
  (buffer-put 'buffer-list--mark nil name)
  (buffer-put 'buffer-list--save nil name))

(defun buffer-list--one-line (text)
  "Keep TEXT on one line and prevent tabs from moving the next column."
  (when (string-match-p "[\n\r\t]" text)
    (dolist (sep '("\n" "\r" "\t"))
      (setq text (string-join (split-string text sep) " "))))
  text)

(defun buffer-list--shorten (text limit)
  "Fit TEXT in LIMIT cells, keeping both ends around a middle ellipsis."
  (if (<= (string-width text) limit) text
    (let ((left 0) (right (length text)) (room (floor (/ (- limit 1) 2))))
      ;; Count whole characters, giving any unused cell to the suffix.
      (while (<= (string-width (elt text left)) room)
        (setq room (- room (string-width (elt text left))) left (+ left 1)))
      (setq room (- limit 1 (string-width (substring text 0 left))))
      (while (<= (string-width (elt text (- right 1))) room)
        (setq right (- right 1) room (- room (string-width (elt text right)))))
      ;; A combining mark belongs to the omitted base, not to the ellipsis.
      (while (and (< right (length text)) (= 0 (string-width (elt text right))))
        (setq right (+ right 1)))
      (concat (substring text 0 left) "…" (substring text right)))))

(defun buffer-list--field (text width)
  "Fit TEXT to WIDTH screen cells including a final separator."
  (string-pad (buffer-list--shorten (buffer-list--one-line text) (- width 1)) width))

(defun buffer-list--size (name)
  "Count characters, excluding the listing's own changing text."
  (if (equal name buffer-list-buffer-name) 0 (buffer-size name)))

(defun buffer-list--marks (name)
  "Return the two editable flags for NAME."
  (concat (or (buffer-list--mark-of name) " ")
          (if (buffer-get 'buffer-list--save name) "S" " ")))

(defun buffer-list--columns (name size access mode file size-width)
  "Lay out both the header and the rows with a common SIZE-WIDTH."
  (concat (buffer-list--field name (max 7 (floor buffer-list-name-width)))
          (string-pad size size-width) access
          (buffer-list--field mode (max 5 (floor buffer-list-mode-width)))
          (buffer-list--one-line file)))

(defun buffer-list--line (name size size-width)
  "Format NAME with its SIZE label in the listing's SIZE-WIDTH cells."
  (concat (buffer-list--marks name)
          (if (buffer-modified-p name) "* " "  ")
          (buffer-list--columns name size
                                (if (buffer-read-only-p name) "RO  " "    ")
                                (symbol-name (major-mode name))
                                (or (buffer-file-name name) "") size-width)))

(defun buffer-list--matches (name kind pattern)
  "Test NAME against one filter or mark criterion."
  (cond ((eq kind 'name) (string-match-p pattern name))
        ((eq kind 'mode) (string-match-p pattern (symbol-name (major-mode name))))
        ((eq kind 'file) (let ((file (buffer-file-name name)))
                           (and file (string-match-p pattern file))))
        ((eq kind 'modified) (buffer-modified-p name))
        ((eq kind 'files) (buffer-file-name name))
        ((eq kind 'unsaved) (and (buffer-file-name name) (buffer-modified-p name)))
        ((eq kind 'special) (string-prefix-p "*" name))
        ((eq kind 'read-only) (buffer-read-only-p name))
        ((eq kind 'larger) (> (buffer-list--size name) pattern))
        ((eq kind 'smaller) (< (buffer-list--size name) pattern))
        ((eq kind 'all) t)))

(defun buffer-list--accept (name filters)
  "Apply FILTERS together, most recent first."
  (while (and filters (buffer-list--matches name (car (car filters)) (cdr (car filters))))
    (setq filters (cdr filters)))
  (null filters))

(defun buffer-list--group (name)
  "Return what identifies NAME's group, or nil in a flat listing: the root for
a project, which two of the same name do not share, and the label otherwise."
  (cond ((null buffer-list-group-by) nil)
        ((eq buffer-list-group-by 'mode) (symbol-name (major-mode name)))
        ((eq buffer-list-group-by 'directory)
         (let ((file (buffer-file-name name)))
           (or (and file (file-name-directory file)) "No file")))
        ((eq buffer-list-group-by 'project)
         (let ((root (and (functionp 'project-of-buffer) (project-of-buffer name))))
           (cond ((stringp root) root) ((eq root 'timeout) "Pending") (t "No project"))))
        (t (or (funcall buffer-list-group-by name) "Other"))))

(defun buffer-list--title (group groups)
  "The title of GROUP's heading, GROUPS being all those listed: for a project
its name, with the root after it when another one listed has the same name."
  (if (or (not (eq buffer-list-group-by 'project))
          (member group '("No project" "Pending")))
      group
    (let ((name (project-name group)))
      (cond ((string-empty-p name) group)
            ((= 1 (seq-count (lambda (other) (equal (project-name other) name)) groups)) name)
            (t (concat name " <" group ">"))))))

(defun buffer-list--key (name size)
  "Compute the sort key once for NAME, reusing its SIZE."
  (cond ((eq buffer-list-sort-key 'size) (- 0 size))
        ((eq buffer-list-sort-key 'mode) (symbol-name (major-mode name)))
        ((eq buffer-list-sort-key 'file) (or (buffer-file-name name) ""))
        ((eq buffer-list-sort-key 'name) (downcase name))
        (t 0)))

(defun buffer-list--before (left right)
  "Compare decorated rows by group first, then by the requested key."
  (if (equal (car left) (car right))
      (let ((a (nth 1 left)) (b (nth 1 right)))
        (if (numberp a) (< a b) (string< a b)))
      (string< (car left) (car right))))

(defun buffer-list--entries (names filters)
  "Filter and order NAMES into rows of (GROUP KEY NAME SIZE-LABEL)."
  (let ((items nil))
    (when (eq buffer-list-sort-key 'recent)
      (let ((allowed (listed--map names)))
        (setq names nil)
        (dolist (name (recent-buffer-names))
          (when (map-elt allowed name) (setq names (cons name names))))
        (setq names (reverse names))))
    (dolist (name names)
      (when (and (major-mode name) (buffer-list--accept name filters))
        (let* ((size (buffer-list--size name))
               (label (if (equal name buffer-list-buffer-name) "-" (format "%d" size))))
          (setq items (cons (list (buffer-list--group name) (buffer-list--key name size)
                                  name label) items)))))
    (setq items (reverse items))
    (when (or buffer-list-group-by (memq buffer-list-sort-key '(size mode file name)))
      (setq items (sort items 'buffer-list--before)))
    (if buffer-list-reverse-sort (reverse items) items)))

(defun buffer-list--summary (count filters)
  "Summarize the active view and its filters."
  (let ((text (format "Buffers: %d   Sort: %s%s" count (or buffer-list-sort-key 'default)
                      (if buffer-list-reverse-sort " (reversed)" ""))))
    (when buffer-list-group-by
      (setq text (concat text "   Group: "
                         (if (symbolp buffer-list-group-by)
                             (symbol-name buffer-list-group-by) "custom"))))
    (dolist (rule (reverse filters))
      (setq text (concat text "   " (symbol-name (car rule))
                         (if (cdr rule) (format "=%s" (cdr rule)) ""))))
    (buffer-list--one-line text)))

(defun buffer-list--draw (anchor)
  "Draw the visible rows. Follow ANCHOR across changes in order."
  (let* ((filters (buffer-get 'buffer-list--filters))
         (closed (buffer-get 'buffer-list--closed))
         (items (buffer-list--entries (listed-buffer-names) filters)) (size-width 9)
         (groups (seq-uniq (mapcar 'car items)))
         (total (length items)) (lines nil) (rows nil) (at 2) (first nil) (found nil))
    ;; Never abbreviate a count. Widen Size for the whole table if needed.
    (dolist (item items)
      (setq size-width (max size-width (+ 1 (length (nth 3 item))))))
    (while items
      (let* ((group (car (car items))) (hidden (and group (member group closed)))
             (members nil))
        (while (and items (equal group (car (car items))))
          (setq members (cons (car items) members) items (cdr items)))
        (when group
          (setq at (+ at 1) rows (cons group rows))
          (when (equal anchor group) (setq found at))
          (setq lines (cons (format "[%s] %s (%d)" (if hidden "+" "-")
                                    (buffer-list--one-line (buffer-list--title group groups))
                                    (length members)) lines)))
        (unless hidden
          (dolist (item (reverse members))
            (let* ((name (nth 2 item)) (row (cons name (buffer-list--token name))))
              (setq at (+ at 1) rows (cons row rows)
                    lines (cons (buffer-list--line name (nth 3 item) size-width) lines))
              (unless first (setq first at))
              (when (equal anchor row) (setq found at)))))))
    (let ((text (concat (buffer-list--summary total filters) "\n"
                        (make-string buffer-list-name-column " ")
                        (buffer-list--columns "Buffer" "Size" "RO  " "Mode" "File" size-width) "\n"
                        (if lines (string-join (reverse lines) "\n")
                            "No matching buffers. Use / / to clear filters."))))
      (set-buffer-read-only nil)
      (unwind-protect
          (progn (clear-buffer) (insert text)
                 (buffer-put 'buffer-list--rows (cons nil (cons nil (reverse rows))))
                 (buffer-put 'buffer-list--tick (buffer-modified-tick))
                 (set-buffer-modified-p nil))
        (set-buffer-read-only t)))
    (goto-line (or found first 3))))

(defun buffer-list--here ()
  "Whether the listing is current."
  (and (equal (current-buffer) buffer-list-buffer-name) (eq (major-mode) 'buffer-list-mode)))

(defun buffer-list--rows ()
  "Rows of the last drawing. Refuse an edited or unrelated listing."
  (and (buffer-list--here) (equal (buffer-get 'buffer-list--tick) (buffer-modified-tick))
       (buffer-get 'buffer-list--rows)))

(defun buffer-list--row ()
  "The row at point, including a group heading when on one."
  (nth (- (line-number-at-point) 1) (buffer-list--rows)))

(defun buffer-list--name-here ()
  "The live buffer on this line or nil."
  (buffer-list--live (buffer-list--row)))

(defcommand buffer-list () nil
  "Show the buffers offered in this tab, with marks, filters and grouping."
  (buffer-create buffer-list-buffer-name :mode 'buffer-list-mode :role 'view)
  (switch-to-buffer buffer-list-buffer-name)
  (set-buffer-read-only t)
  (buffer-list--draw nil))

(defcommand ibuffer () nil
  "Open the standard buffer list with its current filters and marks."
  (buffer-list))

(defcommand buffer-list-refresh () nil
  "Refresh the listing and keep the same buffer under point if visible."
  (when (buffer-list--here) (buffer-list--draw (buffer-list--row))))

(defcommand buffer-list-show-name () nil
  "Show the complete buffer name and major mode for the row at point."
  (let ((name (buffer-list--name-here)))
    (if name (message "%s  (%s)" name (major-mode name))
        (message "No buffer on this line"))))

(defcommand buffer-list-select () nil
  "Visit the buffer here, or fold or unfold a group heading."
  (let ((row (buffer-list--row)))
    (cond ((stringp row) (buffer-list-toggle-group))
          ((buffer-list--live row) (switch-to-buffer (car row)))
          (t (message "No buffer on this line")))))

(defcommand buffer-list-jump () nil
  "Move to a visible buffer by name, with completion."
  (when (buffer-list--here)
    (let ((names nil))
      (dolist (row (buffer-list--rows))
        (when (buffer-list--live row) (setq names (cons (car row) names))))
      (if (null names) (message "No visible buffers")
          (minibuffer-read "Jump to buffer:"
            (lambda (target)
              (let ((line 0) (found nil))
                (dolist (row (buffer-list--rows))
                  (setq line (+ line 1))
                  (when (equal target (buffer-list--live row)) (setq found line)))
                (if found (goto-line found) (message "No such visible buffer"))))
            (lambda (input) (fuzzy-filter input names)) nil)))))

(defcommand buffer-list-other-window () nil
  "Visit this buffer in another tiled window."
  (let ((name (buffer-list--name-here)))
    (when name
      (when (= 1 (length (window-list))) (split-window-right))
      (when (> (length (window-list)) 1) (other-window) (switch-to-buffer name)))))

(defun buffer-list--update-line (name)
  "Update only the flags so the row keeps the widths of its header."
  (let ((text (buffer-list--marks name)))
    (beginning-of-line)
    (let ((start (point)))
      (set-buffer-read-only nil)
      (unwind-protect
          (progn (delete-region start (+ start (length text)))
                 (insert text)
                 (goto-char start)
                 (buffer-put 'buffer-list--tick (buffer-modified-tick))
                 (set-buffer-modified-p nil))
        (set-buffer-read-only t)))))

(defun buffer-list--change-mark (change)
  "Apply CHANGE to the buffer here and move to the next visible buffer."
  (let ((name (buffer-list--name-here)))
    (if (not name) (message "No buffer on this line")
        (let ((at (line-number-at-point)))
          (funcall change name)
          (buffer-list--update-line name)
          (let ((rest (nthcdr at (buffer-list--rows))))
            (while (and rest (not (buffer-list--live (car rest))))
              (setq rest (cdr rest) at (+ at 1)))
            (when rest (goto-line (+ at 1))))))))

(defcommand buffer-list-mark () nil
  "Select the current row for D or S."
  (buffer-list--change-mark (lambda (name) (buffer-put 'buffer-list--mark ">" name))))

(defcommand buffer-list-flag-kill () nil
  "Flag the current row for deletion by x."
  (buffer-list--change-mark (lambda (name) (buffer-put 'buffer-list--mark "D" name))))

(defcommand buffer-list-flag-save () nil
  "Flag the current file buffer to be saved by x."
  (buffer-list--change-mark
    (lambda (name)
      (if (buffer-file-name name) (buffer-put 'buffer-list--save t name)
          (message "%s visits no file" name)))))

(defcommand buffer-list-unmark () nil
  "Remove both marks here and go to the next visible buffer."
  (buffer-list--change-mark 'buffer-list--forget))

(defcommand buffer-list-unmark-backward () nil
  "Move to the preceding buffer and remove its marks."
  (when (buffer-list--here)
    (let ((at (- (line-number-at-point) 1)) (rows (buffer-list--rows)))
      (while (and (> at 0) (not (buffer-list--live (nth (- at 1) rows))))
        (setq at (- at 1)))
      (when (> at 0)
        (goto-line at)
        (buffer-list--forget (buffer-list--name-here))
        (buffer-list--update-line (buffer-list--name-here))))))

(defcommand buffer-list-unmark-all () nil
  "Clear all marks, even on hidden buffers."
  (when (buffer-list--here)
    (dolist (name (all-buffer-names)) (buffer-list--forget name))
    (buffer-list-refresh)
    (message "All marks removed")))

(defun buffer-list--marked (mark)
  "Visible live buffers carrying MARK, in display order."
  (let ((out nil))
    (dolist (row (buffer-list--rows))
      (let ((name (buffer-list--live row)))
        (when (and name (if (equal mark "S") (buffer-get 'buffer-list--save name)
                            (equal (buffer-list--mark-of name) mark)))
          (setq out (cons row out)))))
    (reverse out)))

(defun buffer-list--targets ()
  "Use visible selections, falling back to point only when no selection exists."
  (or (buffer-list--marked ">")
      (unless (catch 'hidden
                (dolist (name (all-buffer-names))
                  (when (equal (buffer-list--mark-of name) ">") (throw 'hidden t)))
                nil)
        (when (buffer-list--name-here) (list (buffer-list--row))))))

;; Filters and groups are properties of the listing. The same names remain
;; available to C-x b, independent of the current view.

(defun buffer-list--valid-p (pattern)
  "Validate a regular expression before changing any marks or filters."
  (condition-case nil (progn (string-match-p pattern "") t)
    (invalid-regexp (message "Invalid regular expression: %s" pattern) nil)))

(defun buffer-list--filter (kind &optional value)
  "Add a criterion and redraw the listing."
  (when (and (buffer-list--here)
             (or (not (stringp value)) (buffer-list--valid-p value)))
    (buffer-put 'buffer-list--filters (cons (cons kind value) (buffer-get 'buffer-list--filters)))
    (buffer-list-refresh)))

(defcommand buffer-list-filter-by-name (regexp) ("sBuffer name regexp: ")
  "Keep buffers whose names match REGEXP."
  (buffer-list--filter 'name regexp))

(defcommand buffer-list-filter-by-mode (regexp) ("sMajor mode regexp: ")
  "Keep buffers whose major modes match REGEXP."
  (buffer-list--filter 'mode regexp))

(defcommand buffer-list-filter-by-file (regexp) ("sFile path regexp: ")
  "Keep buffers visiting a path matching REGEXP."
  (buffer-list--filter 'file regexp))

(defcommand buffer-list-filter-modified () nil
  "Keep buffers with unsaved changes."
  (buffer-list--filter 'modified))

(defcommand buffer-list-filter-files () nil
  "Keep buffers visiting a file."
  (buffer-list--filter 'files))

(defcommand buffer-list-filter-read-only () nil
  "Keep read-only buffers."
  (buffer-list--filter 'read-only))

(defcommand buffer-list-filter-special () nil
  "Keep buffers whose name begins with an asterisk."
  (buffer-list--filter 'special))

(defcommand buffer-list-filter-larger (size) ("nMore characters than: ")
  "Keep buffers larger than SIZE characters."
  (buffer-list--filter 'larger size))

(defcommand buffer-list-filter-smaller (size) ("nFewer characters than: ")
  "Keep buffers smaller than SIZE characters."
  (buffer-list--filter 'smaller size))

(defcommand buffer-list-pop-filter () nil
  "Remove the most recent filter."
  (when (buffer-list--here)
    (buffer-put 'buffer-list--filters (cdr (buffer-get 'buffer-list--filters)))
    (buffer-list-refresh)))

(defcommand buffer-list-clear-filters () nil
  "Remove all filters and expand folded groups."
  (when (buffer-list--here)
    (buffer-put 'buffer-list--filters nil)
    (buffer-put 'buffer-list--closed nil)
    (buffer-list-refresh)))

(defcommand buffer-list-cycle-sort () nil
  "Cycle through name, size, mode, file, recent and the supplied order."
  (when (buffer-list--here)
    (setq buffer-list-sort-key
          (nth 1 (memq buffer-list-sort-key '(nil name size mode file recent))))
    (buffer-list-refresh)))

(defcommand buffer-list-invert-sort () nil
  "Reverse the order of the listing."
  (when (buffer-list--here)
    (setq buffer-list-reverse-sort (not buffer-list-reverse-sort))
    (buffer-list-refresh)))

(defcommand buffer-list-cycle-group () nil
  "Group by major mode, directory, project or return to a flat list."
  (when (buffer-list--here)
    (setq buffer-list-group-by (nth 1 (memq buffer-list-group-by '(nil mode directory project))))
    (buffer-put 'buffer-list--closed nil)
    (buffer-list-refresh)))

(defcommand buffer-list-toggle-group () nil
  "Fold or unfold the group at point."
  (when (buffer-list--here)
    (let ((group nil) (at (line-number-at-point)) (closed (buffer-get 'buffer-list--closed)))
      (dolist (row (buffer-list--rows))
        (when (and (> at 0) (stringp row)) (setq group row))
        (setq at (- at 1)))
      (if (not group) (message "Use G to group buffers")
          (if (member group closed)
              (let ((kept nil))
                (dolist (item closed)
                  (unless (equal item group) (setq kept (cons item kept))))
                (buffer-put 'buffer-list--closed kept))
              (buffer-put 'buffer-list--closed (cons group closed)))
          (buffer-list--draw group)))))

(defun buffer-list--bulk (kind &optional pattern)
  "Select matching visible rows. Preserve save flags and leave deletion flags alone."
  (when (and (buffer-list--here) (or (not pattern) (buffer-list--valid-p pattern)))
    (dolist (row (buffer-list--rows))
      (let ((name (buffer-list--live row)))
        (when (and name (not (equal name buffer-list-buffer-name))
                   (not (equal (buffer-list--mark-of name) "D")))
          (cond ((eq kind 'invert)
                 (buffer-put 'buffer-list--mark (if (buffer-list--mark-of name) nil ">") name))
                ((buffer-list--matches name kind pattern)
                 (buffer-put 'buffer-list--mark ">" name))))))
    (buffer-list-refresh)))

(defcommand buffer-list-mark-all () nil
  "Select all visible buffers except the listing and deletion flags."
  (buffer-list--bulk 'all))

(defcommand buffer-list-toggle-marks () nil
  "Invert visible selections, leaving deletion and save flags alone."
  (buffer-list--bulk 'invert))

(defcommand buffer-list-mark-modified () nil
  "Select visible buffers with unsaved changes."
  (buffer-list--bulk 'modified))

(defcommand buffer-list-mark-unsaved () nil
  "Select visible modified file buffers."
  (buffer-list--bulk 'unsaved))

(defcommand buffer-list-mark-read-only () nil
  "Select visible read-only buffers."
  (buffer-list--bulk 'read-only))

(defcommand buffer-list-mark-special () nil
  "Select visible buffers whose names begin with an asterisk."
  (buffer-list--bulk 'special))

(defcommand buffer-list-mark-by-name (regexp) ("sMark buffer names matching: ")
  "Select visible buffers with names matching REGEXP."
  (buffer-list--bulk 'name regexp))

(defcommand buffer-list-mark-by-mode (regexp) ("sMark major modes matching: ")
  "Select visible buffers with major modes matching REGEXP."
  (buffer-list--bulk 'mode regexp))

(defcommand buffer-list-mark-by-file (regexp) ("sMark paths matching: ")
  "Select visible file buffers with paths matching REGEXP."
  (buffer-list--bulk 'file regexp))

;; ---------------------------------------------------------------------------
;; Saving and killing
;; ---------------------------------------------------------------------------

(defun buffer-list--save (rows &optional after)
  "Save live file buffers in order. Call AFTER only after all saves succeed."
  ;; A selection can contain hundreds of non-file buffers. Skip them
  ;; iteratively, only continuing from a callback when a write was started.
  (let ((name nil) (skipped 0))
    (while (and rows (not (and (setq name (buffer-list--live (car rows)))
                               (buffer-file-name name))))
      (when name (setq skipped (+ skipped 1)))
      (setq rows (cdr rows)))
    (when (> skipped 0) (message "Skipped %d buffers without files" skipped))
    (if (null rows)
        (when after (funcall after))
        (let ((row (car rows)) (rest (cdr rows)))
          (with-current-buffer name
            (lambda ()
              (save-buffer-async
                (lambda (ok)
                  (when (and ok (buffer-list--live row))
                    (buffer-put 'buffer-list--save nil name))
                  (when (member buffer-list-buffer-name (all-buffer-names))
                    (with-current-buffer buffer-list-buffer-name
                      (lambda () (buffer-list-refresh))))
                  (when ok (buffer-list--save rest after))))))))))

(defun buffer-list--kill (rows)
  "Ask once about modified buffers and keep the original targets across prompts."
  (let ((wanted nil) (modified nil))
    (dolist (row rows)
      (let ((name (buffer-list--live row)))
        (when (and name (not (equal name buffer-list-buffer-name)))
          (setq wanted (cons row wanted))
          (when (buffer-modified-p name) (setq modified (cons name modified))))))
    (setq wanted (reverse wanted))
    (cond
     ((null wanted) (message (if rows "Use q to put the listing away" "No visible target")))
     ((null modified) (buffer-list--killed wanted nil))
     (t (yes-or-no
         (if (= (length modified) 1)
             (format "%s has unsaved changes. Kill anyway?" (car modified))
             (format "%s buffers have unsaved changes. Kill them anyway?"
                     (length modified)))
         (lambda () (buffer-list--killed wanted nil modified))
         (lambda () (buffer-list--killed wanted modified)))))))

(defun buffer-list--close (name given-up)
  "Close the buffer NAME, and return t when it has gone. When GIVEN-UP, its
unsaved changes were asked about already, and are given up without a second
question. nil when it is still there: a module kept it open, perhaps asking a
question of its own, or could not ask one, another being up."
  (condition-case nil
      (if given-up (kill-buffer-without-saving name) (close-buffer name))
    (error nil)))

(defun buffer-list--killed (rows kept &optional given-up)
  "Close live ROWS except KEPT. GIVEN-UP names were confirmed by the user."
  (let ((killed nil) (open 0))
    (dolist (row rows)
      (let ((name (buffer-list--live row)))
        (when (and name (not (member name kept)))
          (if (buffer-list--close name (member name given-up))
              (setq killed (cons name killed))
              (setq open (+ open 1))))))
    ;; Back to the listing first: `close-buffer' may have shown another buffer
    ;; in the window. But not over a question a module asked on closing one:
    ;; its prompt is current then, and keeps the focus to be answered. The
    ;; redraw goes to the listing's own buffer either way, never to the
    ;; current one, which would be the prompt's.
    (unless (buffer-role-derived-p (buffer-role) 'prompt)
      (switch-to-buffer buffer-list-buffer-name))
    (with-current-buffer buffer-list-buffer-name (lambda () (buffer-list-refresh)))
    (let ((count (length killed)))
      (cond
       (kept (message "Killed %s, kept %s with unsaved changes" count (length kept)))
       ((> open 0) (message "Killed %s, %s still open" count open))
       ((= count 1) (message "Killed %s" (car killed)))
       (t (message "Killed %s buffers" count))))))

(defcommand buffer-list-kill () nil
  "Kill visible selections, asking once about unsaved changes.
With no selections anywhere, use the buffer at point."
  (buffer-list--kill (buffer-list--targets)))

(defcommand buffer-list-save () nil
  "Save visible selections, or the buffer at point if no buffers are selected."
  (let ((rows (buffer-list--targets)))
    (if rows (buffer-list--save rows) (message "No visible target"))))

(defcommand buffer-list-execute () nil
  "Save visible S flags, then kill visible D flags, asking about unsaved changes."
  (let ((saves (buffer-list--marked "S"))
        (kills (buffer-list--marked "D")))
    (cond ((and (null saves) (null kills)) (message "No visible S or D flags"))
          (saves (buffer-list--save saves (lambda () (when kills (buffer-list--kill kills)))))
          (t (buffer-list--kill kills)))))

;; ---------------------------------------------------------------------------
;; C-x b
;; ---------------------------------------------------------------------------

(defun switch-to-buffer-candidates (input &optional names)
  "The names among NAMES, or those `listed-buffer-names' gives, that match
INPUT, best first."
  (fuzzy-filter input (or names (listed-buffer-names))))

(defcommand switch-to-buffer-prompt (&optional arg) ("P")
  "Ask for a buffer by name, completing over those `listed-buffer-names'
gives, or with a prefix argument over every buffer, and switch to it: the one
used before this among them, with nothing typed, and a new one, made, for a
name no buffer has."
  ;; The names asked for once, as the prompt opens, and each key filters
  ;; them: a module's function may cost more than a key should.
  (let ((names (if arg (all-buffer-names) (listed-buffer-names))))
    (minibuffer-read "Switch to buffer:"
                     (lambda (name)
                       (cond ((string= name "") nil)
                             ((member name (all-buffer-names)) (switch-to-buffer name))
                             (t (buffer-create name)
                                (switch-to-buffer name))))
                     (lambda (input) (switch-to-buffer-candidates input names))
                     nil
                     :category 'buffer
                     :default (if arg (other-buffer) (listed-other-buffer names)))))

;; ---------------------------------------------------------------------------
;; C-x <left> and C-x <right>
;; ---------------------------------------------------------------------------
;;
;; A window remembers the buffers it showed, the most recent first, and
;; showing one puts the one it leaves at the front. Going back through that
;; list would then go back and forth between the last two: a walk keeps the
;; order it started from instead, and goes on while the window is as the
;; walk left it -- the same buffer, the same history -- as Emacs' previous
;; and next buffers of a window do. Anything else shown there since, or a
;; buffer of its history closed, starts a walk anew.

;; The walk going on: (WINDOW ORDER AT HISTORY), ORDER being the buffer the
;; window showed when the walk began followed by its history, AT where in
;; ORDER it is now, HISTORY the window's history as the last step left it.
;; nil when there is none.
(setq buffer-list--walk nil)

(defun buffer-list--walk-step (count)
  "Show in the focused window the buffer COUNT places further back in its
history, forward for a negative COUNT, going round; the names of buffers gone
since are passed over. Return the name shown, or nil after saying there is
no other."
  (let* ((window (selected-window))
         (walk buffer-list--walk)
         (going (and walk
                     (equal (car walk) window)
                     (equal (window-buffer) (nth (nth 2 walk) (nth 1 walk)))
                     (equal (window-history) (nth 3 walk))))
         (order (if going
                    (nth 1 walk)
                    (cons (window-buffer) (window-history))))
         (at (if going (nth 2 walk) 0))
         (live (all-buffer-names))
         (size (length order))
         (step (if (< count 0) -1 1))
         (left (abs count))
         (tried 0))
    (while (and (> left 0) (< tried size))
      (setq at (mod (+ at step size) size))
      (setq tried (+ tried 1))
      (when (and (member (nth at order) live)
                 (not (equal (nth at order) (window-buffer))))
        (setq left (- left 1))
        (setq tried 0)))
    (if (> left 0)
        (progn (setq buffer-list--walk nil)
               (message "No other buffer in this window's history")
               nil)
        (progn (switch-to-buffer (nth at order))
               (setq buffer-list--walk (list window order at (window-history)))
               (nth at order)))))

(defcommand previous-buffer (&optional count) ("p")
  "Show in this window the buffer it showed before, or COUNT buffers back;
again and again, further back, round to the first. The window's history is
what `window-history' gives: at most 16 buffers, the most recent first. In
Emacs, C-x <left>.

Example:
  (previous-buffer 2)"
  (buffer-list--walk-step (or count 1)))

(defcommand next-buffer (&optional count) ("p")
  "Undo `previous-buffer': show in this window the buffer the walk back came
from, or COUNT of them; with no walk going on, the oldest buffer of its
history, and round. In Emacs, C-x <right>.

Example:
  (next-buffer)"
  (buffer-list--walk-step (- (or count 1))))

(define-key nil "C-x b" 'switch-to-buffer-prompt)
(define-key nil "C-x C-b" 'buffer-list)
(define-key nil "C-x <left>" 'previous-buffer)
(define-key nil "C-x <right>" 'next-buffer)
(define-key nil "C-x C-<left>" 'previous-buffer)
(define-key nil "C-x C-<right>" 'next-buffer)

(define-key 'buffer-list-mode "<ret>" 'buffer-list-select)
;; A double click on a line chooses it, as Return does: the `mouse' page.
(put 'buffer-list-mode 'double-click-command 'buffer-list-select)
(define-key 'buffer-list-mode "m" 'buffer-list-mark)
(define-key 'buffer-list-mode "d" 'buffer-list-flag-kill)
(define-key 'buffer-list-mode "k" 'buffer-list-flag-kill)
(define-key 'buffer-list-mode "s" 'buffer-list-flag-save)
(define-key 'buffer-list-mode "u" 'buffer-list-unmark)
(define-key 'buffer-list-mode "<backspace>" 'buffer-list-unmark-backward)
(define-key 'buffer-list-mode "U" 'buffer-list-unmark-all)
(define-key 'buffer-list-mode "x" 'buffer-list-execute)
(define-key 'buffer-list-mode "D" 'buffer-list-kill)
(define-key 'buffer-list-mode "S" 'buffer-list-save)
(define-key 'buffer-list-mode "g" 'buffer-list-refresh)
(define-key 'buffer-list-mode "n" 'next-line)
(define-key 'buffer-list-mode "p" 'previous-line)
(define-key 'buffer-list-mode "q" '(close-buffer buffer-list-buffer-name))

(define-key 'buffer-list-mode "=" 'buffer-list-show-name)
(define-key 'buffer-list-mode "j" 'buffer-list-jump)
(define-key 'buffer-list-mode "o" 'buffer-list-other-window)
(define-key 'buffer-list-mode "," 'buffer-list-cycle-sort)
(define-key 'buffer-list-mode "i" 'buffer-list-invert-sort)
(define-key 'buffer-list-mode "G" 'buffer-list-cycle-group)
(define-key 'buffer-list-mode "<tab>" 'buffer-list-toggle-group)
(define-key 'buffer-list-mode "/ n" 'buffer-list-filter-by-name)
(define-key 'buffer-list-mode "/ m" 'buffer-list-filter-by-mode)
(define-key 'buffer-list-mode "/ f" 'buffer-list-filter-by-file)
(define-key 'buffer-list-mode "/ i" 'buffer-list-filter-modified)
(define-key 'buffer-list-mode "/ v" 'buffer-list-filter-files)
(define-key 'buffer-list-mode "/ r" 'buffer-list-filter-read-only)
(define-key 'buffer-list-mode "/ *" 'buffer-list-filter-special)
(define-key 'buffer-list-mode "/ >" 'buffer-list-filter-larger)
(define-key 'buffer-list-mode "/ <" 'buffer-list-filter-smaller)
(define-key 'buffer-list-mode "/ p" 'buffer-list-pop-filter)
(define-key 'buffer-list-mode "/ /" 'buffer-list-clear-filters)
(define-key 'buffer-list-mode "t" 'buffer-list-toggle-marks)
(define-key 'buffer-list-mode "* *" 'buffer-list-mark-all)
(define-key 'buffer-list-mode "* m" 'buffer-list-mark-modified)
(define-key 'buffer-list-mode "* u" 'buffer-list-mark-unsaved)
(define-key 'buffer-list-mode "* r" 'buffer-list-mark-read-only)
(define-key 'buffer-list-mode "* s" 'buffer-list-mark-special)
(define-key 'buffer-list-mode "% n" 'buffer-list-mark-by-name)
(define-key 'buffer-list-mode "% m" 'buffer-list-mark-by-mode)
(define-key 'buffer-list-mode "% f" 'buffer-list-mark-by-file)

;; The Buffer List menu, on the bar of the list: the `menus' page.
(menu-bar-add '("Buffer List" "Switch to Buffer") 'buffer-list-select nil
              :mode 'buffer-list-mode)
(menu-bar-add '("Buffer List" "Refresh") 'buffer-list-refresh nil
              :mode 'buffer-list-mode)
(menu-bar-add '("Buffer List" "Jump to Row...") 'buffer-list-jump nil
              :mode 'buffer-list-mode)
(menu-bar-add '("Buffer List" "Other Window") 'buffer-list-other-window nil
              :mode 'buffer-list-mode)
(menu-bar-add '("Buffer List" "Cycle Sort") 'buffer-list-cycle-sort nil
              :mode 'buffer-list-mode)
(menu-bar-add '("Buffer List" "Reverse Sort") 'buffer-list-invert-sort nil
              :mode 'buffer-list-mode)
(menu-bar-add '("Buffer List" "Cycle Grouping") 'buffer-list-cycle-group nil
              :mode 'buffer-list-mode)
(menu-bar-add '("Buffer List" "Fold or Unfold") 'buffer-list-toggle-group nil
              :mode 'buffer-list-mode)
(menu-bar-add '("Buffer List" "Filter" "Name...") 'buffer-list-filter-by-name nil
              :mode 'buffer-list-mode)
(menu-bar-add '("Buffer List" "Filter" "Mode...") 'buffer-list-filter-by-mode nil
              :mode 'buffer-list-mode)
(menu-bar-add '("Buffer List" "Filter" "Path...") 'buffer-list-filter-by-file nil
              :mode 'buffer-list-mode)
(menu-bar-add '("Buffer List" "Filter" "Modified") 'buffer-list-filter-modified nil
              :mode 'buffer-list-mode)
(menu-bar-add '("Buffer List" "Filter" "Visiting a File") 'buffer-list-filter-files nil
              :mode 'buffer-list-mode)
(menu-bar-add '("Buffer List" "Filter" "Read Only") 'buffer-list-filter-read-only nil
              :mode 'buffer-list-mode)
(menu-bar-add '("Buffer List" "Filter" "Special") 'buffer-list-filter-special nil
              :mode 'buffer-list-mode)
(menu-bar-add '("Buffer List" "Filter" "Larger Than...") 'buffer-list-filter-larger nil
              :mode 'buffer-list-mode)
(menu-bar-add '("Buffer List" "Filter" "Smaller Than...") 'buffer-list-filter-smaller nil
              :mode 'buffer-list-mode)
(menu-bar-add '("Buffer List" "Filter" "Remove Last") 'buffer-list-pop-filter nil
              :mode 'buffer-list-mode)
(menu-bar-add '("Buffer List" "Filter" "Clear") 'buffer-list-clear-filters nil
              :mode 'buffer-list-mode)
(menu-bar-add '("Buffer List" "Select" "All Visible") 'buffer-list-mark-all nil
              :mode 'buffer-list-mode)
(menu-bar-add '("Buffer List" "Select" "Invert") 'buffer-list-toggle-marks nil
              :mode 'buffer-list-mode)
(menu-bar-add '("Buffer List" "Select" "Modified") 'buffer-list-mark-modified nil
              :mode 'buffer-list-mode)
(menu-bar-add '("Buffer List" "Select" "Unsaved Files") 'buffer-list-mark-unsaved nil
              :mode 'buffer-list-mode)
(menu-bar-add '("Buffer List" "Select" "Read Only") 'buffer-list-mark-read-only nil
              :mode 'buffer-list-mode)
(menu-bar-add '("Buffer List" "Select" "Special") 'buffer-list-mark-special nil
              :mode 'buffer-list-mode)
(menu-bar-add '("Buffer List" "Select" "Name...") 'buffer-list-mark-by-name nil
              :mode 'buffer-list-mode)
(menu-bar-add '("Buffer List" "Select" "Mode...") 'buffer-list-mark-by-mode nil
              :mode 'buffer-list-mode)
(menu-bar-add '("Buffer List" "Select" "Path...") 'buffer-list-mark-by-file nil
              :mode 'buffer-list-mode)
(menu-bar-add '("Buffer List" "--mark") nil nil :mode 'buffer-list-mode)
(menu-bar-add '("Buffer List" "Mark") 'buffer-list-mark nil :mode 'buffer-list-mode)
(menu-bar-add '("Buffer List" "Flag to Kill") 'buffer-list-flag-kill nil
              :mode 'buffer-list-mode)
(menu-bar-add '("Buffer List" "Flag to Save") 'buffer-list-flag-save nil
              :mode 'buffer-list-mode)
(menu-bar-add '("Buffer List" "Unmark") 'buffer-list-unmark nil
              :mode 'buffer-list-mode)
(menu-bar-add '("Buffer List" "Unmark All") 'buffer-list-unmark-all nil
              :mode 'buffer-list-mode)
(menu-bar-add '("Buffer List" "--do") nil nil :mode 'buffer-list-mode)
(menu-bar-add '("Buffer List" "Save and Kill Flagged") 'buffer-list-execute nil
              :mode 'buffer-list-mode)
(menu-bar-add '("Buffer List" "Save Marked") 'buffer-list-save nil
              :mode 'buffer-list-mode)
(menu-bar-add '("Buffer List" "Kill Marked") 'buffer-list-kill nil
              :mode 'buffer-list-mode)
(menu-bar-add '("Buffer List" "Close") '(close-buffer buffer-list-buffer-name) nil
              :mode 'buffer-list-mode)

(add-syntax-rule 'buffer-list-mode "^Buffers: .*" 'keyword)
(add-syntax-rule 'buffer-list-mode "^    Buffer +Size +RO +Mode +File$" 'keyword)
(add-syntax-rule 'buffer-list-mode "^\\[[+-]\\] .*" 'function)

;; The marks, coloured as dired's are.
(define-face 'dired-marked "yellow" nil '("bold"))
(define-face 'dired-flagged "red" nil '("bold"))
(add-syntax-rule 'buffer-list-mode "^>.*$" 'dired-marked)
(add-syntax-rule 'buffer-list-mode "^D.*$" 'dired-flagged)

(log "buffer-list loaded")
(provide 'buffer-list)
