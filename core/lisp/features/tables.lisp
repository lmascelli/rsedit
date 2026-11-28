;;; tables --- tables of text, kept aligned, in any buffer.
;;;
;;; A table is a run of lines that begin with `|', after any indentation, as
;;; Org writes them:
;;;
;;;   | Name  | Qty |
;;;   |-------+-----|
;;;   | apple |   3 |
;;;
;;; `table-align', on C-c | in every buffer, pads each cell to the width of
;;; its column and draws the separator lines again, which can be typed as just
;;; `|-'. The minor mode `table-mode' adds Org's keys, live only while point is
;;; on a line of a table: Tab and S-Tab go from cell to cell, Return to the
;;; cell below, each aligning the table first and adding a row past the last.
;;; Elsewhere the keys do what they always do. `global-table-mode' turns it on
;;; in every buffer.

(require 'commands)

(defvar table-number-fraction 0.5
  "A column whose non-empty cells are numbers in more than this fraction is
aligned to the right, as Org does. nil aligns every column to the left.")

(defconst tables--number-regexp
  "^[-+]?([0-9]+([.,][0-9]*)?|[.,][0-9]+)([eE][-+]?[0-9]+)?%?$"
  "What a cell holds when it is a number, for `table-number-fraction'.")

;; ---------------------------------------------------------------------------
;; Lines
;; ---------------------------------------------------------------------------

(defun tables--line-start (line)
  "The position where LINE, counted from 1, begins."
  (line-column-to-position line 0))

(defun tables--line-end (line)
  "The position where LINE, counted from 1, ends, before its newline."
  ;; A column past the end of its line is the line's end.
  (line-column-to-position line 1000000000))

(defun tables--line-text (line)
  "The text of LINE, counted from 1, without its newline."
  (buffer-substring (tables--line-start line) (tables--line-end line)))

(defun tables--last-line ()
  "The number of the last line of the buffer."
  (car (position-to-line-column (point-max))))

(defun tables--line-p (text)
  "t if TEXT, a line, belongs to a table: its first character past the blanks
is `|'."
  (if (string-match-p "^[ \t]*[|]" text) t nil))

(defun tables--pipes (text)
  "The columns of the `|' in TEXT, counted from 0, from the first."
  (let ((found nil)
        (at (string-match-p "[|]" text)))
    (while at
      (setq found (cons at found))
      (setq at (string-match-p "[|]" text (+ at 1))))
    (reverse found)))

(defun tables--join (strings separator)
  "STRINGS one after another, with SEPARATOR between each two."
  (let ((joined (or (car strings) "")))
    (dolist (s (cdr strings))
      (setq joined (concat joined separator s)))
    joined))

;; ---------------------------------------------------------------------------
;; Reading a table
;; ---------------------------------------------------------------------------

(defun tables--bounds ()
  "Return (FIRST-ROW LAST-ROW), the numbers of the first and the last line of
the table point is in, or nil when point is not on a line of a table."
  (let ((here (line-number-at-point)))
    (when (tables--line-p (current-line))
      (let ((first here)
            (last here)
            (end (tables--last-line)))
        (while (and (> first 1)
                    (tables--line-p (tables--line-text (- first 1))))
          (setq first (- first 1)))
        (while (and (< last end)
                    (tables--line-p (tables--line-text (+ last 1))))
          (setq last (+ last 1)))
        (list first last)))))

(defun tables--parse-line (text)
  "Return the cells of TEXT, a line of a table, as a list of strings without
the blanks around them, or the symbol sep when it is a separator line, one that
begins with `|-'. The `|' at the end of the line can be missing.

Example:
  (tables--parse-line \"  | a |  b |\")   ; (\"a\" \"b\")
  (tables--parse-line \"|---+---|\")      ; sep"
  (let ((row (string-trim text)))
    (if (string-prefix-p "|-" row)
        'sep
        (let ((inside (substring row 1)))
          (when (string-suffix-p "|" inside)
            (setq inside (substring inside 0 (- (length inside) 1))))
          (mapcar 'string-trim (split-string inside "|"))))))

(defun tables--rows (first last)
  "The lines FIRST to LAST as `tables--parse-line' reads them."
  (let ((rows nil)
        (line last))
    (while (>= line first)
      (setq rows (cons (tables--parse-line (tables--line-text line)) rows))
      (setq line (- line 1)))
    rows))

(defun tables--indentation (text)
  "The blanks before the first `|' of TEXT."
  (substring text 0 (or (string-match-p "[|]" text) 0)))

(defun tables--widths (rows)
  "Return a list with the widths of each column of ROWS, as many as the cells
of the longest row: the length of the column's longest cell, and at least 1.
Separator lines do not count."
  (let ((widths nil))
    (dolist (row rows)
      (unless (eq row 'sep)
        (let ((old widths)
              (new nil))
          (dolist (cell row)
            (setq new (cons (max (length cell) (or (car old) 1)) new))
            (setq old (cdr old)))
          ;; The columns this row is too short to reach.
          (dolist (width old)
            (setq new (cons width new)))
          (setq widths (reverse new)))))
    (or widths (list 1))))

(defun tables--number-p (cell)
  "t if CELL holds a number."
  (if (string-match-p tables--number-regexp cell) t nil))

(defun tables--right-columns (rows columns)
  "A list with, for each of the COLUMNS columns of ROWS, t when it is aligned
to the right, as `table-number-fraction' says, and nil when to the left."
  (let ((rights nil)
        (column 0))
    (while (< column columns)
      (let ((cells 0)
            (numbers 0))
        (dolist (row rows)
          (unless (eq row 'sep)
            (let ((cell (nth column row)))
              (when (and cell (not (string= cell "")))
                (setq cells (+ cells 1))
                (when (tables--number-p cell)
                  (setq numbers (+ numbers 1)))))))
        (setq rights (cons (and table-number-fraction
                                (> cells 0)
                                (> (/ numbers cells) table-number-fraction))
                           rights)))
      (setq column (+ column 1)))
    (reverse rights)))

;; ---------------------------------------------------------------------------
;; Writing a table
;; ---------------------------------------------------------------------------

(defun tables--pad (cell width right)
  "CELL padded with spaces to WIDTH, on its left when RIGHT is non-nil."
  (let ((fill (make-string (- width (length cell)) " ")))
    (if right (concat fill cell) (concat cell fill))))

(defun tables--render-line (row widths indentation &optional rights)
  "Return a formatted row of the table: ROW, a list of cells or sep, after
INDENTATION, each cell padded to its width in WIDTHS, to the right where RIGHTS
has t for its column. A row shorter than WIDTHS is completed with empty cells;
sep is a separator line as wide as the rows.

Example:
  (tables--render-line '(\"a\" \"7\") '(3 2) \"  \" '(nil t))
  ; \"  | a   |  7 |\""
  (if (eq row 'sep)
      (concat indentation "|"
              (tables--join (mapcar (lambda (width) (make-string (+ width 2) "-"))
                                    widths)
                            "+")
              "|")
      (let ((cells nil)
            (column 0))
        (dolist (width widths)
          (setq cells (cons (tables--pad (or (nth column row) "") width
                                         (nth column rights))
                            cells))
          (setq column (+ column 1)))
        (concat indentation "| " (tables--join (reverse cells) " | ") " |"))))

;; ---------------------------------------------------------------------------
;; Cells and point
;; ---------------------------------------------------------------------------

(defun tables--field-at (text column)
  "Return (FIELD OFFSET) for COLUMN in TEXT, a row of a table: the cell COLUMN
is in, counted from 0, and how far COLUMN is into the cell's text, past the
blanks before it. Before the first `|' it is the start of the first cell."
  (let* ((pipes (tables--pipes text))
         (before 0)
         (last-pipe nil))
    (dolist (at pipes)
      (when (< at column)
        (setq before (+ before 1))
        (setq last-pipe at)))
    (if (null last-pipe)
        (list 0 0)
        (list (- before 1)
              (length (string-trim-left
                       (substring text (+ last-pipe 1) column)))))))

(defun tables--goto-field (line field &optional offset)
  "Move point to the text of cell FIELD, counted from 0, of LINE, and OFFSET
characters into it, no further than its end. An empty cell's text is past the
space after its `|'."
  (let* ((text (tables--line-text line))
         (pipes (tables--pipes text))
         (open (nth field pipes)))
    (if (null open)
        (goto-char (tables--line-end line))
        (let* ((close (or (nth (+ field 1) pipes) (length text)))
               (raw (substring text (+ open 1) close))
               (content (string-trim raw))
               (into (if (string= content "")
                         (min 1 (length raw))
                         (- (length raw) (length (string-trim-left raw))))))
          (goto-char (+ (tables--line-start line) open 1 into
                        (min (or offset 0) (length content))))))))

(defun tables--next-row (line last)
  "The first line after LINE, up to LAST, that is a row and no separator, or
nil."
  (let ((found nil)
        (at (+ line 1)))
    (while (and (null found) (<= at last))
      (unless (eq (tables--parse-line (tables--line-text at)) 'sep)
        (setq found at))
      (setq at (+ at 1)))
    found))

(defun tables--previous-row (line first)
  "The last line before LINE, down to FIRST, that is a row and no separator,
or nil."
  (let ((found nil)
        (at (- line 1)))
    (while (and (null found) (>= at first))
      (unless (eq (tables--parse-line (tables--line-text at)) 'sep)
        (setq found at))
      (setq at (- at 1)))
    found))

;; ---------------------------------------------------------------------------
;; Aligning
;; ---------------------------------------------------------------------------

(defun tables--align ()
  "Align the table point is in, leaving point in the same cell, and return
(FIRST LAST WIDTHS INDENTATION), or nil when point is in no table."
  (let ((bounds (tables--bounds)))
    (when bounds
      (let* ((first (car bounds))
             (last (nth 1 bounds))
             (here (line-number-at-point))
             (text (current-line))
             (column (current-column))
             (place (tables--field-at text column))
             (pipes (tables--pipes text))
             (last-pipe (nth (- (length pipes) 1) pipes))
             ;; Past the `|' that closes the row, with nothing typed after it.
             (at-end (and last-pipe
                          (> column last-pipe)
                          (string= (string-trim (substring text (+ last-pipe 1))) "")))
             (rows (tables--rows first last))
             (row (nth (- here first) rows))
             (indentation (tables--indentation (tables--line-text first)))
             (widths (tables--widths rows))
             (rights (tables--right-columns rows (length widths)))
             (line last)
             (pending (reverse rows)))
        ;; From the bottom up, so that the numbers of the lines still to do
        ;; stay as they were; only the lines that change are written, so an
        ;; aligned table is left alone, and not marked modified.
        (while pending
          (let ((new (tables--render-line (car pending) widths indentation rights)))
            (unless (string= new (tables--line-text line))
              (delete-region (tables--line-start line) (tables--line-end line))
              (goto-char (tables--line-start line))
              (insert new)))
          (setq pending (cdr pending))
          (setq line (- line 1)))
        ;; Point back in its cell, as far into its text as it was; at the end
        ;; of the line where it was past the row's last `|'.
        (cond
         ((eq row 'sep)
          (goto-char (min (+ (tables--line-start here) column)
                          (tables--line-end here))))
         (at-end (goto-char (tables--line-end here)))
         ((< (car place) (length row))
          (tables--goto-field here (car place) (nth 1 place)))
         (t
          (tables--goto-field here (- (length row) 1) 1000000000)))
        (list first last widths indentation)))))

(defun tables--add-row (after table)
  "Add an empty row of TABLE, as `tables--align' returns it, after line AFTER,
and return its number."
  (goto-char (tables--line-end after))
  (insert "\n" (tables--render-line nil (nth 2 table) (nth 3 table)))
  (+ after 1))

;; ---------------------------------------------------------------------------
;; Commands
;; ---------------------------------------------------------------------------

(defcommand table-align () nil
  "Align the table where the cursor is: every cell padded to the width of its
column, numbers to the right, the rows completed to as many cells as the
longest, and each line that begins with `|-' drawn as a separator. Point stays
in its cell. In any buffer, with or without `table-mode'."
  (unless (tables--align)
    (message "Not in a table")))

(defcommand table-next-field () nil
  "Align the table, then move to the next cell: the one to the right, or the
first of the next row, past separator lines. Past the last cell of the table,
add a row and move into it."
  (let ((table (tables--align)))
    (if (null table)
        (message "Not in a table")
        (let* ((line (line-number-at-point))
               (row (tables--parse-line (current-line)))
               (field (car (tables--field-at (current-line) (current-column))))
               (next (tables--next-row line (nth 1 table))))
          (cond
           ((and (not (eq row 'sep)) (< (+ field 1) (length (nth 2 table))))
            (tables--goto-field line (+ field 1)))
           (next (tables--goto-field next 0))
           (t (tables--goto-field (tables--add-row (nth 1 table) table) 0)))))))

(defcommand table-previous-field () nil
  "Align the table, then move to the previous cell: the one to the left, or
the last of the row before, past separator lines."
  (let ((table (tables--align)))
    (if (null table)
        (message "Not in a table")
        (let* ((line (line-number-at-point))
               (row (tables--parse-line (current-line)))
               (field (car (tables--field-at (current-line) (current-column))))
               (previous (tables--previous-row line (car table))))
          (cond
           ((and (not (eq row 'sep)) (> field 0))
            (tables--goto-field line (- field 1)))
           (previous
            (tables--goto-field previous (- (length (nth 2 table)) 1)))
           (t
            (unless (eq row 'sep) (tables--goto-field line 0))
            (message "Beginning of table")))))))

(defcommand table-next-row () nil
  "Align the table, then move to the same cell of the row below. Where the
next line is a separator, or there is none, add a row there first."
  (let ((table (tables--align)))
    (if (null table)
        (message "Not in a table")
        (let* ((line (line-number-at-point))
               (row (tables--parse-line (current-line)))
               (field (if (eq row 'sep)
                          0
                          (car (tables--field-at (current-line) (current-column))))))
          (if (and (< line (nth 1 table))
                   (not (eq (tables--parse-line (tables--line-text (+ line 1))) 'sep)))
              (tables--goto-field (+ line 1) field)
              (tables--goto-field (tables--add-row line table) field))))))

;; ---------------------------------------------------------------------------
;; The minor mode
;; ---------------------------------------------------------------------------

;; Org's keys are in a minor mode of their own, with no lighter, turned on
;; while point is on a line of a table and off as soon as it leaves: outside a
;; table Tab, S-Tab and Return are then found where they always are, and run
;; as themselves -- Return as `newline', with the hooks that follow it.
(make-minor-mode 'tables--keys)

(define-key 'tables--keys "<tab>" 'table-next-field)
(define-key 'tables--keys "S-<tab>" 'table-previous-field)
(define-key 'tables--keys "<ret>" 'table-next-row)
(define-key 'tables--keys "C-c C-c" 'table-align)

(defun tables--update-keys ()
  "Turn the table keys on while `table-mode' is on and point is on a line of a
table, and off otherwise. On `post-command-hook' where `table-mode' is on."
  (let ((wanted (and (minor-mode-p 'table-mode)
                     (tables--line-p (current-line))))
        (on (minor-mode-p 'tables--keys)))
    (cond ((and wanted (not on)) (minor-mode-on 'tables--keys))
          ((and on (not wanted)) (minor-mode-off 'tables--keys)))))

(define-minor-mode table-mode "Tbl"
  "Org's keys for the tables of the current buffer, live while point is on a
line of one: Tab and S-Tab move from cell to cell and Return to the cell below,
each aligning the table first, and C-c C-c aligns it. Elsewhere the keys do
what they always do. On, off, or the other way with no argument."
  (tables--update-keys))

(add-hook 'table-mode "post-command-hook" 'tables--update-keys)

(define-globalized-minor-mode global-table-mode table-mode nil
  "Turn `table-mode' on in every buffer, or off in all of them.")

(define-key nil "C-c |" 'table-align)

(provide 'tables)
