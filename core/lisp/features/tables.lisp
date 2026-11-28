;;; tables --- tables of text, kept aligned, in any buffer.
;;;
;;; `table-align', on C-c |, pads the cells of the table point is in to the
;;; width of their columns. The minor mode `table-mode' gives tables Org's keys
;;; through `table-cell-mode', on while point is on a line of one. Kept within
;;; a width, by `table-fit-width' or a <N> cookie, a table becomes a grid
;;; table, whose cells go on over several lines.
;;; User manual: the `tables' page.
;;; Design: `doc/architettura-editor.typ, <mod-tables>`.

(require 'commands)

(defvar table-number-fraction 0.5
  "A column whose non-empty cells are numbers in more than this fraction is
aligned to the right, as Org does; nil aligns every column to the left.")

(defvar table-row-separators nil
  "Whether aligning puts a separator line between every two rows of a table.")

(defvar table-fit-width nil
  "The width tables are kept within: nil for none, t for the buffer's fill
column, or a number of columns. Cells too wide for it go on over several
lines, between words, and the table becomes a grid table.")

(defvar table-wrap-min-words 2
  "How many words, at least, each line of a cell of two words or more holds on
average when `table-fit-width' wraps it, so that a short phrase stays on one
line; nil for no such limit. A table that cannot keep it within the width goes
past the width.")

(defconst tables--number-regexp
  "^[-+]?([0-9]+([.,][0-9]*)?|[.,][0-9]+)([eE][-+]?[0-9]+)?%?$"
  "What a cell holds when it is a number, for `table-number-fraction'.")

(defconst tables--cookie-regexp "^<([lrc]?)([0-9]*)>$"
  "A cookie: the alignment and the width of its column, as <r>, <10> or <l8>.")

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

(defun tables--border-p (text)
  "t if TEXT is a border of a grid table: `+' and then only `-', `=' and `+'."
  (if (string-match-p "^[ \t]*[+][-=][-=+]*[ \t]*$" text) t nil))

(defun tables--line-p (text)
  "t if TEXT, a line, belongs to a table: its first character past the blanks
is `|', or it is a border of a grid table."
  (if (or (string-match-p "^[ \t]*[|]" text) (tables--border-p text)) t nil))

(defun tables--pipes (text)
  "The columns of the `|' in TEXT, counted from 0, from the first."
  (let ((found nil)
        (at (string-match-p "[|]" text)))
    (while at
      (setq found (cons at found))
      (setq at (string-match-p "[|]" text (+ at 1))))
    (reverse found)))

(defun tables--non-blank (text)
  "How many characters of TEXT are not blanks."
  (length (string-join (split-string text))))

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
the blanks around them; or, for a separator line, sep, or hsep for a border
of `='. The `|' at the end of a row can be missing.

Example:
  (tables--parse-line \"  | a |  b |\")   ; (\"a\" \"b\")
  (tables--parse-line \"|---+---|\")      ; sep"
  (let ((line (string-trim text)))
    (cond
     ((string-prefix-p "|-" line) 'sep)
     ((tables--border-p line) (if (string-match-p "=" line) 'hsep 'sep))
     (t
      (let ((inside (substring line 1)))
        (when (string-suffix-p "|" inside)
          (setq inside (substring inside 0 (- (length inside) 1))))
        (mapcar 'string-trim (split-string inside "|")))))))

(defun tables--merge (lines)
  "One row from LINES, the rows of a grid table between two borders: each
cell the text of its column on all of them, one line after another."
  (let ((columns 0)
        (cells nil)
        (column 0))
    (dolist (line lines)
      (setq columns (max columns (length line))))
    (while (< column columns)
      (let ((parts nil))
        (dolist (line lines)
          (let ((cell (nth column line)))
            (when (and cell (not (string= cell "")))
              (setq parts (cons cell parts)))))
        (setq cells (cons (string-join (reverse parts) " ") cells)))
      (setq column (+ column 1)))
    (reverse cells)))

(defun tables--place-in (text column item before)
  "Where COLUMN of TEXT, a line of the row ITEM, is: (ITEM FIELD COUNT AFTER),
in the cell FIELD after COUNT characters that are no blank, AFTER t when a
blank is just before; or (ITEM end LINE) past the last `|' of the row's LINE.
BEFORE are the lines of the row above TEXT, parsed."
  (let* ((pipes (tables--pipes text))
         (last-pipe (nth (- (length pipes) 1) pipes)))
    (if (and last-pipe
             (> column last-pipe)
             (string= (string-trim (substring text (+ last-pipe 1))) ""))
        (list item 'end (length before))
        (let ((count 0)
              (opened nil))
          (dolist (at pipes)
            (when (< at column)
              (setq count (+ count 1))
              (setq opened at)))
          (if (null opened)
              (list item 0 0 nil)
              (let* ((field (- count 1))
                     (typed (substring text (+ opened 1) column))
                     (here (tables--non-blank typed))
                     (earlier 0))
                (dolist (line before)
                  (setq earlier (+ earlier (tables--non-blank (or (nth field line) "")))))
                (list item field (+ earlier here)
                      (if (> here 0)
                          (if (string-match-p "[ \t]$" typed) t nil)
                          (> earlier 0)))))))))

(defun tables--read (first last here column)
  "Read lines FIRST to LAST, a table, with point at COLUMN of line HERE.
Return (KIND ITEMS PLACE TEXTS): KIND grid when a line is a border of `+', org
otherwise; ITEMS the separators, sep or hsep, and the rows, each a list of
cells, a row of a grid table merged from the lines between two borders; PLACE
where point is, as `tables--place-in' says, or (ITEM nil COLUMN) on a
separator; TEXTS the lines as they are."
  (let ((texts (split-string (buffer-substring (tables--line-start first)
                                                (tables--line-end last))
                              "\n"))
        (line first))
    (let ((grid nil))
      (dolist (text texts)
        (when (tables--border-p text) (setq grid t)))
      (let ((items nil)
            (count 0)
            (lines nil)
            (place nil))
        (setq line first)
        (dolist (text texts)
          (let ((parsed (tables--parse-line text)))
            (cond
             ((symbolp parsed)
              (when lines
                (setq items (cons (tables--merge (reverse lines)) items))
                (setq count (+ count 1))
                (setq lines nil))
              (when (= line here) (setq place (list count nil column)))
              (setq items (cons parsed items))
              (setq count (+ count 1)))
             (grid
              (when (= line here)
                (setq place (tables--place-in text column count (reverse lines))))
              (setq lines (cons parsed lines)))
             (t
              (when (= line here)
                (setq place (tables--place-in text column count nil)))
              (setq items (cons parsed items))
              (setq count (+ count 1)))))
          (setq line (+ line 1)))
        (when lines
          (setq items (cons (tables--merge (reverse lines)) items)))
        (list (if grid 'grid 'org) (reverse items) place texts)))))

(defun tables--rows (items)
  "The rows of ITEMS, without the separators."
  (let ((rows nil))
    (dolist (item items)
      (unless (symbolp item) (setq rows (cons item rows))))
    (reverse rows)))

(defun tables--columns (items)
  "How many columns ITEMS have: as many as the cells of the longest row."
  (let ((columns 1))
    (dolist (row (tables--rows items))
      (setq columns (max columns (length row))))
    columns))

(defun tables--indentation (text)
  "The blanks before the first `|' or `+' of TEXT."
  (substring text 0 (or (string-match-p "[|+]" text) 0)))

;; ---------------------------------------------------------------------------
;; Widths and alignment
;; ---------------------------------------------------------------------------

(defun tables--widths (rows)
  "Return a list with the widths of each column of ROWS, as many as the cells
of the longest row: the columns of the screen its widest cell takes, and at
least 1. Separators do not count."
  (let ((widths nil))
    (dolist (row rows)
      (unless (symbolp row)
        (let ((old widths)
              (new nil))
          (dolist (cell row)
            (setq new (cons (max (string-width cell) (or (car old) 1)) new))
            (setq old (cdr old)))
          ;; The columns this row is too short to reach.
          (dolist (width old)
            (setq new (cons width new)))
          (setq widths (reverse new)))))
    (or widths (list 1))))

(defun tables--cookie-row-p (row)
  "t if ROW holds cookies, and nothing else but empty cells."
  (let ((cookies 0)
        (other nil))
    ;; A row of text is told by its first cell that is not empty.
    (while (and row (not other))
      (let ((cell (car row)))
        (cond ((string= cell "") nil)
              ((and (string-match-p tables--cookie-regexp cell)
                    (not (string= cell "<>")))
               (setq cookies (+ cookies 1)))
              (t (setq other t))))
      (setq row (cdr row)))
    (and (> cookies 0) (not other))))

(defun tables--cookie-row (rows)
  "The first row of ROWS that holds cookies, or nil."
  (let ((found nil))
    (while (and rows (null found))
      (when (tables--cookie-row-p (car rows))
        (setq found (car rows)))
      (setq rows (cdr rows)))
    found))

(defun tables--cookies (found columns)
  "For each of the COLUMNS columns, (ALIGN . WIDTH) from FOUND, the row of
cookies, or nil: ALIGN left, right, center or nil, WIDTH a number or nil."
  (let ((cookies nil)
        (column 0))
    (while (< column columns)
      (let ((cell (or (nth column found) "")))
        (setq cookies
              (cons (if (string= cell "")
                        (cons nil nil)
                        (save-match-data
                          (if (string-match tables--cookie-regexp cell)
                              (let ((align (match-string 1 cell))
                                    (width (match-string 2 cell)))
                                (cons (cond ((string= align "l") 'left)
                                            ((string= align "r") 'right)
                                            ((string= align "c") 'center)
                                            (t nil))
                                      (if (string= width "") nil (string-to-number width))))
                              (cons nil nil))))
                    cookies)))
      (setq column (+ column 1)))
    (reverse cookies)))

(defun tables--number-p (cell)
  "t if CELL holds a number."
  (if (string-match-p tables--number-regexp cell) t nil))

(defun tables--aligns (rows columns cookies cookie-row)
  "For each of the COLUMNS columns of ROWS, left, right or center: as its
cookie in COOKIES, from COOKIE-ROW, says, or right where
`table-number-fraction' of its cells are numbers."
  ;; Counted a row at a time, for every column at once.
  (let ((cells nil)
        (numbers nil)
        (column 0))
    (while (< column columns)
      (setq cells (cons 0 cells))
      (setq numbers (cons 0 numbers))
      (setq column (+ column 1)))
    (dolist (row rows)
      (unless (eq row cookie-row)
        (let ((counted nil)
              (found nil)
              (rest row))
          (while cells
            (let ((cell (car rest)))
              (if (and cell (not (string= cell "")))
                  (progn
                    (setq counted (cons (+ (car cells) 1) counted))
                    (setq found (cons (if (tables--number-p cell) (+ (car numbers) 1) (car numbers))
                                      found)))
                  (progn
                    (setq counted (cons (car cells) counted))
                    (setq found (cons (car numbers) found)))))
            (setq cells (cdr cells))
            (setq numbers (cdr numbers))
            (setq rest (cdr rest)))
          (setq cells (reverse counted))
          (setq numbers (reverse found)))))
    (let ((aligns nil))
      (dolist (cookie cookies)
        (setq aligns
              (cons (or (car cookie)
                        (if (and table-number-fraction
                                 (> (car cells) 0)
                                 (> (/ (car numbers) (car cells)) table-number-fraction))
                            'right
                            'left))
                    aligns))
        (setq cells (cdr cells))
        (setq numbers (cdr numbers)))
      (reverse aligns))))

;; ---------------------------------------------------------------------------
;; Wrapping
;; ---------------------------------------------------------------------------

(defun tables--wrap (cell width)
  "CELL as lines no wider than WIDTH, broken between words, a word wider than
WIDTH on a line of its own; CELL as it is when it fits."
  (if (<= (string-width cell) width)
      (list cell)
      (split-string (string-fill cell width) "\n")))

(defun tables--measure (text)
  "(TEXT SIZE WORDS LONGEST) for the cell TEXT: its width, how many words it
has, and the width of the widest."
  (let ((words (split-string text))
        (longest 0))
    (dolist (word words)
      (setq longest (max longest (string-width word))))
    (list text (string-width text) (length words) longest)))

(defun tables--line-count (cell width)
  "How many lines CELL, as `tables--measure' gives it, takes at WIDTH."
  (if (<= (nth 1 cell) width)
      1
      (length (split-string (string-fill (car cell) width) "\n"))))

(defun tables--stacked-p (cell width)
  "t if CELL, of two words or more, has fewer than `table-wrap-min-words' on a
line, on average, at WIDTH."
  (and table-wrap-min-words
       (>= (nth 2 cell) 2)
       (> (tables--line-count cell width) (/ (nth 2 cell) table-wrap-min-words))))

(defun tables--narrowest (low high fits)
  "The narrowest width from LOW to HIGH at which FITS, a function of a width,
says t; FITS is t at HIGH, and from the first width it is t at on."
  ;; Halving: a cell wider takes no more lines.
  (while (< low high)
    (let ((middle (floor (/ (+ low high) 2))))
      (if (funcall fits middle)
          (setq high middle)
          (setq low (+ middle 1)))))
  low)

(defun tables--minimum (cells natural)
  "The narrowest a column of CELLS can be, up to NATURAL: as wide as its widest
word, and wide enough that none of them stacks, as `tables--stacked-p' says."
  (let ((longest 1))
    (dolist (cell cells)
      (setq longest (max longest (nth 3 cell))))
    (tables--narrowest longest natural
                       (lambda (width)
                         (let ((fits t))
                           (dolist (cell cells)
                             (when (tables--stacked-p cell width) (setq fits nil)))
                           fits)))))

(defun tables--pairwise-max (a b)
  "The greater of each pair of numbers of A and B."
  (let ((out nil))
    (while a
      (setq out (cons (max (car a) (car b)) out))
      (setq a (cdr a))
      (setq b (cdr b)))
    (reverse out)))

(defun tables--heights (columns widths)
  "For each row, how many lines its tallest cell takes at WIDTHS; COLUMNS are
the cells of each column, as `tables--measure' gives them."
  (let ((heights nil)
        (column 0))
    (dolist (cells columns)
      (let ((width (nth column widths))
            (counts nil))
        (dolist (cell cells)
          (setq counts (cons (tables--line-count cell width) counts)))
        (setq counts (reverse counts))
        (setq heights (if heights (tables--pairwise-max heights counts) counts)))
      (setq column (+ column 1)))
    heights))

(defun tables--within (cells width heights)
  "t if no cell of CELLS takes more lines at WIDTH than HEIGHTS gives its row."
  (let ((fits t))
    (while (and fits cells)
      (when (> (tables--line-count (car cells) width) (car heights))
        (setq fits nil))
      (setq cells (cdr cells))
      (setq heights (cdr heights)))
    fits))

(defun tables--excess (cells width)
  "How many columns of the screen CELLS go past WIDTH, in all."
  (let ((excess 0))
    (dolist (cell cells)
      (setq excess (+ excess (max 0 (- (nth 1 cell) width)))))
    excess))

(defun tables--set (elements index value)
  "A copy of ELEMENTS with VALUE at INDEX."
  (let ((out nil)
        (at 0))
    (dolist (element elements)
      (setq out (cons (if (= at index) value element) out))
      (setq at (+ at 1)))
    (reverse out)))

(defun tables--share (columns widths naturals open spare)
  "Give SPARE columns of the screen to the OPEN columns of WIDTHS, each in
proportion to how far its cells, COLUMNS says, go past its width, and up to
its width in NATURALS. Return (WIDTHS . SPARE), with what is left over."
  (let ((going t))
    (while (and going (> spare 0))
      (let ((weights nil)
            (total 0))
        (dolist (column open)
          (let ((weight (if (< (nth column widths) (nth column naturals))
                            (tables--excess (nth column columns) (nth column widths))
                            0)))
            (setq weights (cons weight weights))
            (setq total (+ total weight))))
        (setq weights (reverse weights))
        (if (= total 0)
            (setq going nil)
            (let ((given 0)
                  (heaviest nil)
                  (most 0))
              (dolist (column open)
                (let* ((weight (car weights))
                       (room (- (nth column naturals) (nth column widths)))
                       (give (min room (floor (/ (* spare weight) total)))))
                  (when (> give 0)
                    (setq widths (tables--set widths column (+ (nth column widths) give)))
                    (setq given (+ given give)))
                  (when (and (> weight most) (> room give))
                    (setq heaviest column)
                    (setq most weight)))
                (setq weights (cdr weights)))
              ;; Too little for any to have a whole column: one, to the column
              ;; with the most past its width.
              (when (= given 0)
                (setq widths (tables--set widths heaviest (+ (nth heaviest widths) 1)))
                (setq given 1))
              (setq spare (- spare given))))))
    (cons widths spare)))

(defun tables--spread (columns minimums naturals spare)
  "Widen the columns from their MINIMUMS towards their NATURALS by up to SPARE
in all: in proportion to how far their cells go past their width, then each
back to the narrowest that makes no row taller, and what that frees to the
others, as long as it saves lines. COLUMNS are the cells of each column, as
`tables--measure' gives them. Return the widths."
  (let ((widths minimums)
        (open nil)
        (index 0))
    (dolist (minimum minimums)
      (when (< minimum (nth index naturals))
        (setq open (cons index open)))
      (setq index (+ index 1)))
    (setq open (reverse open))
    (while (and open (> spare 0))
      (let* ((shared (tables--share columns widths naturals open spare))
             (heights nil)
             (freed 0)
             (kept nil))
        (setq widths (car shared))
        (setq spare (cdr shared))
        (setq heights (tables--heights columns widths))
        (dolist (column open)
          (let* ((cells (nth column columns))
                 (width (nth column widths))
                 (narrow (tables--narrowest (nth column minimums) width
                                            (lambda (try)
                                              (tables--within cells try heights)))))
            (if (< narrow width)
                (progn
                  (setq freed (+ freed (- width narrow)))
                  (setq widths (tables--set widths column narrow)))
                (when (< width (nth column naturals))
                  (setq kept (cons column kept))))))
        ;; A column narrowed back has all the room that is any use to it: the
        ;; others share what it gave up.
        (setq open (if (> freed 0) (reverse kept) nil))
        (setq spare (+ spare freed))))
    widths))

(defun tables--fit-width ()
  "The width `table-fit-width' asks for here, or nil."
  (cond ((numberp table-fit-width) table-fit-width)
        (table-fit-width (current-fill-column))
        (t nil)))

(defun tables--layout (items indentation flat)
  "Return (WIDTHS ALIGNS WRAP OVER) for ITEMS, after INDENTATION: the width of
each column, its alignment, whether a cell goes past its width and must wrap,
and how far past `table-fit-width' the table goes, 0 when within it. FLAT
non-nil keeps every cell on one line, with no limit."
  (let* ((rows (tables--rows items))
         (count (tables--columns items))
         (naturals (tables--widths rows))
         (cookie-row (tables--cookie-row rows))
         (cookies (tables--cookies cookie-row count))
         (aligns (tables--aligns rows count cookies cookie-row))
         (limit (if flat nil (tables--fit-width)))
         (sized nil))
    ;; Rows shorter than the others: their cells to come are empty.
    (while (< (length naturals) count)
      (setq naturals (append naturals (list 1))))
    (dolist (cookie cookies)
      (when (cdr cookie) (setq sized t)))
    (if (or flat (not (or limit sized)))
        (list naturals aligns nil 0)
        (let* ((measured (mapcar (lambda (row) (mapcar 'tables--measure row)) rows))
               (empty (tables--measure ""))
               (columns nil)
               (widths nil)
               (column 0))
          (while (< column count)
            (let ((cells (mapcar (lambda (row) (or (nth column row) empty)) measured))
                  (cookie (cdr (nth column cookies)))
                  (natural (nth column naturals)))
              (setq columns (cons cells columns))
              ;; A cookie's width, no narrower than the widest word.
              (setq widths
                    (cons (if cookie
                              (let ((longest 1))
                                (dolist (cell cells)
                                  (setq longest (max longest (nth 3 cell))))
                                (min natural (max cookie longest)))
                              natural)
                          widths)))
            (setq column (+ column 1)))
          (setq columns (reverse columns))
          (setq widths (reverse widths))
          (let ((over 0))
            (when limit
              (let ((frame (+ (string-width indentation) (* 3 count) 1)))
                (when (> (+ frame (apply '+ widths)) limit)
                  ;; The columns a cookie sizes stay as they are; the others go
                  ;; no narrower than their widest word, nor than keeps their
                  ;; cells from stacking.
                  (let ((minimums nil)
                        (column 0))
                    (while (< column count)
                      (setq minimums
                            (cons (if (cdr (nth column cookies))
                                      (nth column widths)
                                      (tables--minimum (nth column columns)
                                                       (nth column widths)))
                                  minimums))
                      (setq column (+ column 1)))
                    (setq minimums (reverse minimums))
                    (let ((least (+ frame (apply '+ minimums))))
                      (if (>= least limit)
                          (progn
                            (setq widths minimums)
                            (setq over (- least limit)))
                          (setq widths (tables--spread columns minimums widths
                                                       (- limit least)))))))))
            (let ((wrap nil))
              (dolist (row rows)
                (let ((column 0))
                  (dolist (cell row)
                    (when (> (string-width cell) (nth column widths))
                      (setq wrap t))
                    (setq column (+ column 1)))))
              (list widths aligns wrap over)))))))

;; ---------------------------------------------------------------------------
;; Writing a table
;; ---------------------------------------------------------------------------

(defun tables--pad (cell width align)
  "CELL padded with spaces to WIDTH columns of the screen: on its left when
ALIGN is right, on both sides when center, on its right otherwise."
  (cond ((eq align 'right) (string-pad cell width nil t))
        ((eq align 'center)
         (let ((size (string-width cell)))
           (string-pad (string-pad cell (+ size (floor (/ (max 0 (- width size)) 2))) nil t)
                       width)))
        (t (string-pad cell width))))

(defun tables--render-line (row widths indentation &optional aligns grid)
  "Return a formatted line of the table: ROW, a list of cells or a separator,
after INDENTATION, each cell padded to its width in WIDTHS as ALIGNS says, left,
right or center for each column. A row shorter than WIDTHS is completed with
empty cells. A separator is as wide as the rows; with GRID non-nil it is a
border of `+', of `=' for hsep.

Example:
  (tables--render-line '(\"a\" \"7\") '(3 2) \"  \" '(left right))
  ; \"  | a   |  7 |\""
  (if (and row (symbolp row))
      (let ((rule (if (and grid (eq row 'hsep)) "=" "-"))
            (end (if grid "+" "|")))
        (concat indentation end
                (string-join (mapcar (lambda (width) (make-string (+ width 2) rule))
                                      widths)
                              "+")
                end))
      (let ((cells nil)
            (rest row)
            (align aligns))
        (dolist (width widths)
          (setq cells (cons (tables--pad (or (car rest) "") width (car align)) cells))
          (setq rest (cdr rest))
          (setq align (cdr align)))
        (concat indentation "| " (string-join (reverse cells) " | ") " |"))))

(defun tables--row-lines (row widths)
  "The lines ROW takes at WIDTHS: for each, the part of each cell on it."
  (let ((parts nil)
        (height 1)
        (column 0))
    (dolist (width widths)
      (let ((lines (tables--wrap (or (nth column row) "") width)))
        (setq height (max height (length lines)))
        (setq parts (cons lines parts)))
      (setq column (+ column 1)))
    (setq parts (reverse parts))
    (let ((lines nil)
          (line 0))
      (when (= height 1) (setq lines (list row)) (setq line 1))
      (while (< line height)
        (setq lines (cons (mapcar (lambda (cell-lines) (or (nth line cell-lines) "")) parts)
                          lines))
        (setq line (+ line 1)))
      (reverse lines))))

(defun tables--after (text count after)
  "Where in TEXT the COUNT characters that are no blank end; past the blanks
after them too when AFTER is non-nil."
  (let ((at 0)
        (seen 0)
        (size (length text)))
    (while (and (< seen count) (< at size))
      (unless (string-match-p "^[ \t]" (substring text at (+ at 1)))
        (setq seen (+ seen 1)))
      (setq at (+ at 1)))
    (when (and after (> count 0))
      (while (and (< at size) (string-match-p "^[ \t]" (substring text at (+ at 1))))
        (setq at (+ at 1))))
    at))

(defun tables--content-start (text field)
  "Where in TEXT, a line of a row, the text of cell FIELD begins: past its
`|' and the blanks after it, or past the one space of an empty cell."
  (let* ((pipes (tables--pipes text))
         (open (nth field pipes)))
    (if (null open)
        (length text)
        (let* ((close (or (nth (+ field 1) pipes) (length text)))
               (raw (substring text (+ open 1) close)))
          (+ open 1
             (if (string= (string-trim raw) "")
                 (min 1 (length raw))
                 (- (length raw) (length (string-trim-left raw)))))))))

(defun tables--target (lines place columns)
  "(LINE COLUMN) of PLACE, a place in a row, among LINES, the row's lines as
(TEXT . PARTS), PARTS the part of each cell on TEXT."
  (let ((field (nth 1 place)))
    (if (eq field 'end)
        (let ((line (min (nth 2 place) (- (length lines) 1))))
          (list line (length (car (nth line lines)))))
        (let* ((field (min field (- columns 1)))
               (left (nth 2 place))
               (after (nth 3 place))
               (line 0)
               (found nil))
          (while (null found)
            (let* ((part (or (nth field (cdr (nth line lines))) ""))
                   (here (tables--non-blank part))
                   (last (= line (- (length lines) 1))))
              (if (or last
                      (< left here)
                      (and (= left here) (not (and after (> left 0)))))
                  (setq found
                        (list line
                              (+ (tables--content-start (car (nth line lines)) field)
                                 (tables--after part left after))))
                  (progn
                    (setq left (- left here))
                    (setq line (+ line 1))))))
          found))))

(defun tables--render (kind items layout indentation place)
  "Return (LINES LINE COLUMN): the lines of the table of KIND and ITEMS, laid
out as LAYOUT, from `tables--layout', says, after INDENTATION, and where
PLACE, from `tables--read', is among them, counted from 0.

A grid table puts a border between every two rows; so does an Org one where
`table-row-separators' is t. An Org table with a cell to wrap becomes a grid
table: its separators become borders of `=', between rows of `-'."
  (let* ((widths (nth 0 layout))
         (aligns (nth 1 layout))
         (wrapping (nth 2 layout))
         (converting (and wrapping (eq kind 'org)))
         (grid (or (eq kind 'grid) converting))
         (between (or grid table-row-separators))
         (columns (length widths))
         (lines nil)
         (count 0)
         (target nil)
         (index 0)
         (previous-row nil)
         (first-separator t))
    (when (and converting (not (symbolp (car items))))
      (setq lines (list (tables--render-line 'sep widths indentation aligns t)))
      (setq count 1))
    (dolist (item items)
      (if (symbolp item)
          (let ((rule (cond ((not converting) item)
                            ((not table-row-separators) 'hsep)
                            (first-separator 'hsep)
                            (t 'sep))))
            (setq first-separator nil)
            (when (and place (= (car place) index))
              (setq target (list count (nth 2 place))))
            (setq lines (cons (tables--render-line rule widths indentation aligns grid) lines))
            (setq count (+ count 1))
            (setq previous-row nil))
          (progn
            (when (and previous-row between)
              (setq lines (cons (tables--render-line 'sep widths indentation aligns grid) lines))
              (setq count (+ count 1)))
            (let ((row-lines (mapcar (lambda (parts)
                                       (cons (tables--render-line parts widths indentation aligns)
                                             parts))
                                     (if wrapping
                                         (tables--row-lines item widths)
                                         (list item)))))
              (when (and place (= (car place) index))
                (let ((at (tables--target row-lines place columns)))
                  (setq target (list (+ count (car at)) (nth 1 at)))))
              (dolist (line row-lines)
                (setq lines (cons (car line) lines)))
              (setq count (+ count (length row-lines))))
            (setq previous-row t)))
      (setq index (+ index 1)))
    (when (and converting previous-row)
      (setq lines (cons (tables--render-line 'sep widths indentation aligns t) lines)))
    (setq lines (reverse lines))
    ;; Point on a separator: as far along as it was, no further than its end.
    (when (and target (null (nth 1 place)))
      (setq target (list (car target)
                         (min (nth 2 place) (length (nth (car target) lines))))))
    (list lines (if target (car target) 0) (if target (nth 1 target) 0))))

(defun tables--write (first old new)
  "Put NEW, a list of lines, where OLD, the lines from line FIRST, are,
changing only the lines between the first and the last that differ."
  (let ((same 0))
    (while (and old new (string= (car old) (car new)))
      (setq old (cdr old))
      (setq new (cdr new))
      (setq same (+ same 1)))
    ;; What is left of each, from its end.
    (let ((old (reverse old))
          (new (reverse new)))
      (while (and old new (string= (car old) (car new)))
        (setq old (cdr old))
        (setq new (cdr new)))
      (let ((gone (length old))
            (middle (reverse new)))
        (cond
         ((and (= gone 0) (null middle)) nil)
         ((= gone 0)
          ;; Lines added: after the line before them, or before the first.
          (if (> same 0)
              (progn (goto-char (tables--line-end (+ first same -1)))
                     (insert "\n" (string-join middle "\n")))
              (progn (goto-char (tables--line-start first))
                     (insert (string-join middle "\n") "\n"))))
         ((null middle)
          ;; Lines taken away, with the newline before them, or after.
          (if (> same 0)
              (delete-region (tables--line-end (+ first same -1))
                             (tables--line-end (+ first same gone -1)))
              (delete-region (tables--line-start first)
                             (tables--line-start (+ first gone)))))
         (t
          (delete-region (tables--line-start (+ first same))
                         (tables--line-end (+ first same gone -1)))
          (goto-char (tables--line-start (+ first same)))
          (insert (string-join middle "\n"))))))))

;; ---------------------------------------------------------------------------
;; Changing a table
;; ---------------------------------------------------------------------------

(defun tables--update (&optional change flat)
  "Align the table point is in, after CHANGE, if given, has changed it, and
leave point where CHANGE says, or in the cell it was in. Return how many
columns the table goes past `table-fit-width', or nil when point is in no
table.

CHANGE is called with the KIND, the ITEMS and the PLACE `tables--read' gives
and the number of columns, and returns them, as (KIND ITEMS PLACE), changed as
it likes. FLAT non-nil keeps every cell on one line."
  (let ((bounds (tables--bounds)))
    (when bounds
      (let* ((first (car bounds))
             (read (tables--read first (nth 1 bounds)
                                 (line-number-at-point) (current-column)))
             (kind (nth 0 read))
             (items (nth 1 read))
             (place (nth 2 read))
             (texts (nth 3 read))
             (indentation (tables--indentation (car texts))))
        (when change
          (let ((changed (funcall change kind items place (tables--columns items))))
            (setq kind (nth 0 changed))
            (setq items (nth 1 changed))
            (setq place (nth 2 changed))))
        (let* ((layout (tables--layout items indentation flat))
               (rendered (tables--render kind items layout indentation place)))
          (tables--write first texts (car rendered))
          (goto-char (min (+ (tables--line-start (+ first (nth 1 rendered)))
                             (nth 2 rendered))
                          (tables--line-end (+ first (nth 1 rendered)))))
          (nth 3 layout))))))

(defun tables--insert (items index item)
  "A copy of ITEMS with ITEM at INDEX, before the one that was there."
  (let ((out nil)
        (at 0))
    (dolist (element items)
      (when (= at index) (setq out (cons item out)))
      (setq out (cons element out))
      (setq at (+ at 1)))
    (when (>= index at) (setq out (cons item out)))
    (reverse out)))

(defun tables--next-row (items from skip)
  "The index of the first row of ITEMS after FROM, or nil. Past separators
when SKIP is t; past separators of `-' only when SKIP is sep, and nil
otherwise; with SKIP nil, the next item only."
  (let ((at (+ from 1))
        (found nil)
        (going t))
    (while (and going (null found) (< at (length items)))
      (let ((item (nth at items)))
        (cond ((not (symbolp item)) (setq found at))
              ((eq skip t) nil)
              ((and (eq skip 'sep) (eq item 'sep)) nil)
              (t (setq going nil))))
      (setq at (+ at 1)))
    found))

(defun tables--previous-row (items from)
  "The index of the last row of ITEMS before FROM, past separators, or nil."
  (let ((at (- from 1))
        (found nil))
    (while (and (null found) (>= at 0))
      (unless (symbolp (nth at items)) (setq found at))
      (setq at (- at 1)))
    found))

(defun tables--field (place columns)
  "The cell PLACE is in, counted from 0: the last of COLUMNS past the end of
a row, the first on a separator."
  (let ((field (nth 1 place)))
    (cond ((null field) 0)
          ((eq field 'end) (- columns 1))
          (t field))))

;; ---------------------------------------------------------------------------
;; Commands
;; ---------------------------------------------------------------------------

(defcommand table-align () nil
  "Align the table where the cursor is: every cell padded to the width of its
column, numbers to the right, the rows completed to as many cells as the
longest, and each line that begins with `|-' drawn as a separator, kept within
`table-fit-width' where it is set. Point stays in its cell."
  (let ((over (tables--update)))
    (cond ((null over) (message "Not in a table"))
          ((> over 0)
           (message "The table is %d columns wider than %d" over (tables--fit-width))))))

(defcommand table-next-field () nil
  "Align the table, then move to the next cell: the one to the right, or the
first of the next row, past separators. Past the last cell of the table, add
a row below the last, or below the separator point is on, and move into it."
  (unless (tables--update
           (lambda (kind items place columns)
             (let* ((index (car place))
                    (field (nth 1 place))
                    (next (tables--next-row items index t)))
               (cond
                ((and (numberp field) (< (+ field 1) columns))
                 (list kind items (list index (+ field 1) 0 nil)))
                (next (list kind items (list next 0 0 nil)))
                (t
                 ;; Below the separator point is on, as after typing |- under
                 ;; the first row; else below the last row, above the
                 ;; separators that end the table, as a grid table's border.
                 (let ((after (if (and (null field) (eq kind 'org))
                                  (+ index 1)
                                  (+ (or (tables--previous-row items (length items)) -1) 1))))
                   (list kind
                         (tables--insert items after (list ""))
                         (list after 0 0 nil))))))))
    (message "Not in a table")))

(defcommand table-previous-field () nil
  "Align the table, then move to the previous cell: the one to the left, or
the last of the row before, past separators."
  (unless (tables--update
           (lambda (kind items place columns)
             (let* ((index (car place))
                    (field (nth 1 place))
                    (previous (tables--previous-row items index)))
               (cond
                ((eq field 'end) (list kind items (list index (- columns 1) 0 nil)))
                ((and (numberp field) (> field 0))
                 (list kind items (list index (- field 1) 0 nil)))
                (previous (list kind items (list previous (- columns 1) 0 nil)))
                (t
                 (message "Beginning of table")
                 (list kind items (if field (list index 0 0 nil) place)))))))
    (message "Not in a table")))

(defcommand table-next-row () nil
  "Align the table, then move to the same cell of the row below. Where a
separator comes first, or no row, add one there first; in a grid table, and
where `table-row-separators' is t, past one separator of `-'."
  (unless (tables--update
           (lambda (kind items place columns)
             (let* ((index (car place))
                    (field (tables--field place columns))
                    (strict (and (eq kind 'org) (not table-row-separators)))
                    (next (tables--next-row items index (if strict nil 'sep))))
               (if next
                   (list kind items (list next field 0 nil))
                   (list kind
                         (tables--insert items (+ index 1) (list ""))
                         (list (+ index 1) field 0 nil))))))
    (message "Not in a table")))

(defcommand table-insert-separator () nil
  "Put a separator below the row the cursor is on, and align the table: a
line of `-', or a border of `=' in a grid table, which marks a group of rows
there."
  (unless (tables--update
           (lambda (kind items place columns)
             (let ((index (car place))
                   (separator (if (eq kind 'grid) 'hsep 'sep)))
               (if (eq (nth (+ index 1) items) separator)
                   (list kind items place)
                   (list kind (tables--insert items (+ index 1) separator) place)))))
    (message "Not in a table")))

(defcommand table-to-org () nil
  "Make the grid table the cursor is in an Org table again: each row on one
line, its borders of `=' separators, those of `-' gone, unless
`table-row-separators' puts them back. Aligned this way once: a table that
`table-fit-width' or a cookie must wrap is a grid table again at the next
alignment."
  (unless (tables--update
           (lambda (kind items place columns)
             (let ((kept nil)
                   (index 0)
                   (moved nil))
               (dolist (item items)
                 (when (= index (car place))
                   (setq moved (if (eq item 'sep)
                                   (list (length kept) 0 0 nil)
                                   (cons (length kept) (cdr place)))))
                 (cond ((eq item 'sep) nil)
                       ((eq item 'hsep) (setq kept (cons 'sep kept)))
                       (t (setq kept (cons item kept))))
                 (setq index (+ index 1)))
               (setq kept (reverse kept))
               ;; Point was on the last border: on the row before it.
               (when (>= (car moved) (length kept))
                 (setq moved (list (- (length kept) 1) 0 0 nil)))
               (list 'org kept moved)))
           t)
    (message "Not in a table")))

;; ---------------------------------------------------------------------------
;; The minor modes
;; ---------------------------------------------------------------------------

;; Org's keys are in a minor mode of their own, turned on while point is on a
;; line of a table and off as soon as it leaves: outside a table Tab, S-Tab
;; and Return are then found where they always are, and run as themselves --
;; Return as `newline', with the hooks that follow it.
(make-minor-mode 'table-cell-mode)

(define-key 'table-cell-mode "<tab>" 'table-next-field)
(define-key 'table-cell-mode "S-<tab>" 'table-previous-field)
(define-key 'table-cell-mode "<ret>" 'table-next-row)
(define-key 'table-cell-mode "C-c C-c" 'table-align)
(define-key 'table-cell-mode "C-c -" 'table-insert-separator)

(defun tables--update-keys ()
  "Turn `table-cell-mode' on while `table-mode' is on and point is on a line
of a table, and off otherwise. On `post-command-hook' where `table-mode' is
on."
  (let ((wanted (and (minor-mode-p 'table-mode)
                     (tables--line-p (current-line))))
        (on (minor-mode-p 'table-cell-mode)))
    (cond ((and wanted (not on)) (minor-mode-on 'table-cell-mode))
          ((and on (not wanted)) (minor-mode-off 'table-cell-mode)))))

(define-minor-mode table-mode "Tbl"
  "Org's keys for the tables of the current buffer, in `table-cell-mode',
live while point is on a line of one: Tab and S-Tab move from cell to cell
and Return to the cell below, each aligning the table first. Elsewhere the
keys do what they always do. On, off, or the other way with no argument."
  (tables--update-keys))

(add-hook 'table-mode "post-command-hook" 'tables--update-keys)

(define-globalized-minor-mode global-table-mode table-mode nil
  "Turn `table-mode' on in every buffer, or off in all of them.")

(define-key nil "C-c |" 'table-align)

(provide 'tables)
