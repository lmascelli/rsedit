;;; tables --- tables of text, kept aligned, in any buffer.
;;;
;;; `table-align', on C-c |, pads the cells of the table point is in to the
;;; width of their columns. The minor mode `table-mode' gives tables Org's keys
;;; through `table-cell-mode', on while point is on a line of one. Kept within
;;; a width, by `table-fit-width' or a <N> cookie, or with a line broken in a
;;; cell, a table becomes a grid table, whose cells go on over several lines.
;;; `table-sort' sorts its rows, and `table-recalculate' fills its cells with
;;; the Lisp formulas of the #+TBLFM lines below it.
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

(defvar table-hide-line-breaks nil
  "Whether the \\ that ends a line broken by hand in a cell of a grid table is
drawn in the face `table-line-break', which hides it, in the buffers with
`table-mode' on. The \\ stays in the text, and its place in the cell.")

(defvar table-sort-criteria
  '(("number" . tables--number-key)
    ("text" . tables--text-key)
    ("date" . tables--date-key))
  "The criteria `table-sort' offers, each (NAME . FUNCTION): FUNCTION is called
with the text of a cell and returns what to sort its row by, a number or a
string, or nil for a row that goes last.")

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
;; Line breaks
;; ---------------------------------------------------------------------------

;; A line broken by hand ends in a `\', as in pandoc. The text of a cell is one
;; string, its lines joined by a space, so a break in it is a `\' that ends a
;; word: only wrapping reads it, and an Org table keeps it as any other text.

(defconst tables--break-regexp "(^|[^\\\\])(\\\\\\\\)*\\\\$"
  "What text ends in when it ends in a line break: an odd number of `\\'.")

(defun tables--parts (cell)
  "CELL cut after each of its line breaks, the last part empty when it ends in
one; (CELL) when it has none."
  (if (not (string-match-p "\\\\([ \t]|$)" cell))
      (list cell)
      (let ((parts nil)
            (words nil)
            (broken nil))
        (dolist (word (split-string cell))
          (setq words (cons word words))
          (setq broken (string-match-p tables--break-regexp word))
          (when broken
            (setq parts (cons (string-join (reverse words) " ") parts))
            (setq words nil)))
        (when (or words broken)
          (setq parts (cons (string-join (reverse words) " ") parts)))
        (reverse parts))))

(defun tables--broken-p (rows)
  "t if a cell of ROWS has a line break."
  ;; Row by row and not cell by cell: every alignment asks.
  (let ((found nil))
    (dolist (row rows)
      (when (and (not found) (cdr (tables--parts (string-join row " | "))))
        (setq found t)))
    found))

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
         (last-pipe (car (last pipes))))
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

(defun tables--cell-width (cell broken)
  "The columns of the screen CELL takes: with BROKEN, the widest of its parts
between line breaks."
  (if (not broken)
      (string-width cell)
      (let ((width 0))
        (dolist (part (tables--parts cell))
          (setq width (max width (string-width part))))
        width)))

(defun tables--widths (rows &optional broken)
  "Return a list with the widths of each column of ROWS, as many as the cells
of the longest row: the columns of the screen its widest cell takes, its lines
broken where they say when BROKEN is non-nil, and at least 1. Separators do
not count."
  (let ((widths nil))
    (dolist (row rows)
      (unless (symbolp row)
        (let ((old widths)
              (new nil))
          (dolist (cell row)
            (setq new (cons (max (tables--cell-width cell broken) (or (car old) 1)) new))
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
  "CELL as lines no wider than WIDTH, broken at its line breaks and between
words, a word wider than WIDTH on a line of its own."
  (let ((lines nil))
    (dolist (part (tables--parts cell))
      (if (<= (string-width part) width)
          (setq lines (cons part lines))
          (dolist (line (split-string (string-fill part width) "\n"))
            (setq lines (cons line lines)))))
    (reverse lines)))

(defun tables--measure-part (text)
  "(TEXT SIZE WORDS LONGEST nil) for TEXT, with no line break in it."
  (let ((words (split-string text))
        (longest 0))
    (dolist (word words)
      (setq longest (max longest (string-width word))))
    (list text (string-width text) (length words) longest nil)))

(defun tables--measure (text)
  "(TEXT SIZE WORDS LONGEST PARTS) for the cell TEXT: its width, how many words
it has, and the width of the widest; PARTS the same for each part between its
line breaks, SIZE being the widest's, or nil when it has none."
  (let ((parts (tables--parts text)))
    (if (null (cdr parts))
        (tables--measure-part text)
        (let ((size 0)
              (words 0)
              (longest 0))
          (setq parts (mapcar 'tables--measure-part parts))
          (dolist (part parts)
            (setq size (max size (nth 1 part)))
            (setq words (+ words (nth 2 part)))
            (setq longest (max longest (nth 3 part))))
          (list text size words longest parts)))))

(defun tables--line-count (cell width)
  "How many lines CELL, as `tables--measure' gives it, takes at WIDTH."
  (cond ((nth 4 cell)
         (let ((lines 0))
           (dolist (part (nth 4 cell))
             (setq lines (+ lines (tables--line-count part width))))
           lines))
        ((<= (nth 1 cell) width) 1)
        (t (length (split-string (string-fill (car cell) width) "\n")))))

(defun tables--stacked-p (cell width)
  "t if CELL, or a part of it between two line breaks, is of two words or more
and has fewer than `table-wrap-min-words' on a line, on average, at WIDTH."
  (cond ((null table-wrap-min-words) nil)
        ((nth 4 cell)
         (let ((stacked nil))
           (dolist (part (nth 4 cell))
             (when (tables--stacked-p part width) (setq stacked t)))
           stacked))
        (t (and (>= (nth 2 cell) 2)
                (> (tables--line-count cell width)
                   (/ (nth 2 cell) table-wrap-min-words))))))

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

(defun tables--on-one-line-p (naturals cookies limit indentation)
  "t if columns as wide as NATURALS, after INDENTATION, are within LIMIT, when
there is one, and each within its cookie's width in COOKIES."
  (let ((fits (or (null limit)
                  (<= (+ (string-width indentation) (* 3 (length naturals)) 1
                         (apply '+ naturals))
                      limit))))
    (dolist (natural naturals)
      (let ((width (cdr (car cookies))))
        (when (and width (> natural width)) (setq fits nil)))
      (setq cookies (cdr cookies)))
    fits))

(defun tables--layout (kind items indentation shape)
  "Return (WIDTHS ALIGNS WRAP OVER) for ITEMS, of a table of KIND, after
INDENTATION: the width of each column, its alignment, whether its cells go on
over several lines, and how far past `table-fit-width' the table goes, 0 when
within it. SHAPE flat keeps every cell on one line, with no limit; SHAPE grid
breaks them at their line breaks in an Org table too, as in a grid table."
  (let* ((rows (tables--rows items))
         (count (tables--columns items))
         (flat (eq shape 'flat))
         (cookie-row (tables--cookie-row rows))
         (cookies (tables--cookies cookie-row count))
         (aligns (tables--aligns rows count cookies cookie-row))
         (limit (if flat nil (tables--fit-width)))
         (breaks (and (not flat) (tables--broken-p rows)))
         (broken (and breaks (or (eq kind 'grid) (eq shape 'grid))))
         (naturals (tables--widths rows broken))
         (wrap nil)
         (sized nil))
    (dolist (cookie cookies)
      (when (cdr cookie) (setq sized t)))
    ;; An Org table that does not go on one line is to be a grid table, whose
    ;; cells break where they say.
    (when (and breaks (not broken) (or limit sized)
               (not (tables--on-one-line-p naturals cookies limit indentation)))
      (setq broken t)
      (setq naturals (tables--widths rows t)))
    (when (or broken (eq shape 'grid)) (setq wrap t))
    (if (or flat (not (or limit sized)))
        (list naturals aligns wrap 0)
        (let* ((measure (if broken 'tables--measure 'tables--measure-part))
               (measured (mapcar (lambda (row) (mapcar measure row)) rows))
               (empty (tables--measure-part ""))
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
            (dolist (row rows)
              (let ((column 0))
                (dolist (cell row)
                  (when (> (string-width cell) (nth column widths))
                    (setq wrap t))
                  (setq column (+ column 1)))))
            (list widths aligns wrap over))))))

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

(defun tables--update (&optional change)
  "Align the table point is in, after CHANGE, if given, has changed it, and
leave point where CHANGE says, or in the cell it was in. Return how many
columns the table goes past `table-fit-width', or nil when point is in no
table.

CHANGE is called with the KIND, the ITEMS and the PLACE `tables--read' gives
and the number of columns, and returns (KIND ITEMS PLACE &optional SHAPE), the
first three changed as it likes, SHAPE as `tables--layout' takes it."
  (let ((bounds (tables--bounds)))
    (when bounds
      (let* ((first (car bounds))
             (read (tables--read first (nth 1 bounds)
                                 (line-number-at-point) (current-column)))
             (kind (nth 0 read))
             (items (nth 1 read))
             (place (nth 2 read))
             (texts (nth 3 read))
             (shape nil)
             (indentation (tables--indentation (car texts))))
        (when change
          (let ((changed (funcall change kind items place (tables--columns items))))
            (setq kind (nth 0 changed))
            (setq items (nth 1 changed))
            (setq place (nth 2 changed))
            (setq shape (nth 3 changed))))
        (let* ((layout (tables--layout kind items indentation shape))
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

(defun tables--put-cell (row field text)
  "A copy of ROW with TEXT in the cell FIELD, made as long as that takes."
  (while (<= (length row) field)
    (setq row (append row (list ""))))
  (tables--set row field text))

(defun tables--go-down (kind items place columns)
  "A CHANGE for `tables--update': point to the same cell of the row below,
added where a separator comes first, or no row; past one separator of `-' in
a grid table, and where `table-row-separators' is t."
  (let* ((index (car place))
         (field (tables--field place columns))
         (strict (and (eq kind 'org) (not table-row-separators)))
         (next (tables--next-row items index (if strict nil 'sep))))
    (if next
        (list kind items (list next field 0 nil))
        (list kind
              (tables--insert items (+ index 1) (list ""))
              (list (+ index 1) field 0 nil)))))

(defun tables--break-cell (kind items place columns)
  "A CHANGE for `tables--update': a line break in the cell point is in, at
point, which goes to the line it begins; the table is a grid table then."
  (if (null (nth 1 place))
      (progn (message "Not in a cell") (list kind items place))
      (let* ((index (car place))
             (row (nth index items))
             (field (tables--field place columns))
             (cell (or (nth field row) ""))
             (at (if (eq (nth 1 place) 'end)
                     (length cell)
                     (tables--after cell (nth 2 place) (nth 3 place))))
             (before (string-trim-right (substring cell 0 at)))
             (after (string-trim-left (substring cell at)))
             ;; Just past a break, another makes an empty line: a `\' of its own.
             (head (cond ((string= before "") "\\")
                         ((string-match-p tables--break-regexp before) (concat before " \\"))
                         (t (concat before "\\"))))
             (text (if (string= after "") head (concat head " " after))))
        (list kind
              (tables--set items index (tables--put-cell row field text))
              (list index field (tables--non-blank head) t)
              'grid))))

(defun tables--in-grid-cell-p (kind place)
  "t if PLACE is in a cell of a grid table, KIND being the table's."
  (and (eq kind 'grid) (numberp (nth 1 place))))

;; ---------------------------------------------------------------------------
;; Groups of rows
;; ---------------------------------------------------------------------------

(defun tables--rules (kind items)
  "The indexes in ITEMS of the separators that mark off groups of rows: the
borders of `=' of a grid table; the separators of an Org one, but only the
first below a row where `table-row-separators' puts one between every two."
  (let ((wanted (if (eq kind 'grid) 'hsep 'sep))
        (index 0)
        (rules nil))
    (dolist (item items)
      (when (and (eq item wanted)
                 (or (eq kind 'grid)
                     (not table-row-separators)
                     (and (> index 0) (null rules))))
        (setq rules (cons index rules)))
      (setq index (+ index 1)))
    (reverse rules)))

(defun tables--header-end (kind items)
  "The index in ITEMS of the separator below the header: the first that marks
off a group with rows both above and below it; nil when there is none."
  (let ((found nil))
    (dolist (rule (tables--rules kind items))
      (when (and (null found)
                 (tables--previous-row items rule)
                 (tables--next-row items rule t))
        (setq found rule)))
    found))

;; ---------------------------------------------------------------------------
;; The sheet: a table as formulas see it
;; ---------------------------------------------------------------------------

;; Rows are counted from 1, separators apart, and each cell is an atom, which a
;; formula fills. A reference is a symbol, `@ROW$COLUMN' as in Org, replaced by
;; what it stands for before the formula is evaluated. The cells a formula reads
;; are known before it runs, so those with a formula of their own are calculated
;; first, and the order the formulas are written in does not matter.
;;
;; A sum down to each row of a column reads its cells over and over: the texts of
;; the references are read once for each formula, and the value of a cell is kept
;; beside it until the cell is filled.

(defun tables--fail (text &rest arguments)
  "Signal the error TEXT, a format for ARGUMENTS."
  (signal 'error (list (apply 'format (cons text arguments)))))

(defun tables--why (error)
  "What ERROR, one that a handler caught, says."
  (cond ((and (consp error) (eq (car error) 'error) (stringp (nth 1 error)))
         (nth 1 error))
        ((and (consp error) (eq (car error) 'out-of-fuel))
         "it takes more steps than command-fuel allows")
        (t (format "%s" error))))

(defun tables--number (cell)
  "The number CELL holds, `tables--number-p' of it being t: a comma is its
point, and a % is left out."
  (string-to-number
   (string-join (split-string (string-join (split-string cell "%") "") ",") ".")))

(defun tables--column-name (text)
  "The name formulas have for a column whose header is TEXT: in lower case,
each run of what is not a letter or a digit a `-'; \"\" for none, or for a
number, which is the column of that number."
  (let ((words nil)
        (at 0))
    (save-match-data
      (while (string-match "[[:alpha:][:digit:]]+" text at)
        (setq words (cons (match-string 0 text) words))
        (setq at (match-end 0))))
    (let ((name (downcase (string-join (reverse words) "-"))))
      (if (string-match-p "^[0-9]+$" name) "" name))))

(defun tables--blanks (rows columns)
  "What an empty cell of each of the COLUMNS columns of ROWS counts as: \"\" in
a column whose other cells are not numbers in more than half of them, else 0."
  (let ((blanks nil)
        (column 0))
    (while (< column columns)
      (let ((filled 0)
            (numbers 0))
        (dolist (row rows)
          (let ((cell (or (nth column row) "")))
            (unless (string= cell "")
              (setq filled (+ filled 1))
              (when (tables--number-p cell) (setq numbers (+ numbers 1))))))
        (setq blanks (cons (if (and (> filled 0) (<= (* 2 numbers) filled)) "" 0) blanks)))
      (setq column (+ column 1)))
    (reverse blanks)))

(defun tables--sheet (kind items)
  "The sheet of ITEMS, of a table of KIND: (CELLS COLUMNS HEADER RULES NAMES
BLANKS COOKIES VALUES), and what `tables--plan' adds. CELLS is a vector of
rows, each a vector of atoms; COLUMNS how many cells a row has, HEADER how many
rows are the header's, RULES how many are above each separator between groups,
NAMES the name of each column, BLANKS what an empty cell of each counts as,
COOKIES the row of cookies, or nil, and VALUES a vector like CELLS, for
`tables--value'."
  (let* ((columns (tables--columns items))
         (end (tables--header-end kind items))
         (rules (tables--rules kind items))
         (cookie-row (tables--cookie-row (tables--rows items)))
         (cells nil)
         (body nil)
         (header 0)
         (names nil)
         (above nil)
         (cookies nil)
         (count 0)
         (index 0))
    (dolist (item items)
      (if (symbolp item)
          (when (memq index rules) (setq above (cons count above)))
          (progn
            (setq count (+ count 1))
            (let ((row (tables--put-cell item (- columns 1)
                                         (or (nth (- columns 1) item) ""))))
              (setq cells (cons (apply 'vector (mapcar 'make-atom row)) cells))
              (cond ((eq item cookie-row) (setq cookies count))
                    ((and end (< index end)) (setq names (mapcar 'tables--column-name row)))
                    (t (setq body (cons row body)))))
            (when (and end (< index end)) (setq header count))))
      (setq index (+ index 1)))
    (list (apply 'vector (reverse cells)) columns header (reverse above) names
          (tables--blanks body columns) cookies (tables--atoms count columns))))

(defun tables--atoms (rows columns)
  "A vector of ROWS vectors of COLUMNS atoms, each holding nil."
  (let ((all nil))
    (dotimes (row rows)
      (let ((cells nil))
        (dotimes (column columns) (setq cells (cons (make-atom nil) cells)))
        (setq all (cons (apply 'vector cells) all))))
    (apply 'vector all)))

(defun tables--sheet-rows (sheet)
  "How many rows SHEET has."
  (length (nth 0 sheet)))

(defun tables--cell (sheet row column)
  "The atom of the cell at ROW and COLUMN of SHEET, counted from 1."
  (if (and (>= row 1) (<= row (tables--sheet-rows sheet))
           (>= column 1) (<= column (nth 1 sheet)))
      (aref (aref (nth 0 sheet) (- row 1)) (- column 1))
      (tables--fail "no cell @%d$%d" row column)))

(defun tables--set-cell (sheet row column text)
  "Make TEXT that of the cell at ROW and COLUMN of SHEET."
  (reset (tables--cell sheet row column) text)
  (reset (aref (aref (nth 7 sheet) (- row 1)) (- column 1)) nil))

(defun tables--value (sheet row column)
  "What the cell at ROW and COLUMN of SHEET holds: a number, its text, or the
symbol empty."
  (let* ((cell (tables--cell sheet row column))
         (kept (aref (aref (nth 7 sheet) (- row 1)) (- column 1))))
    (or (deref kept)
        (let ((text (deref cell)))
          (when (string= text "#ERROR") (tables--fail "@%d$%d holds an error" row column))
          (reset kept (cond ((string= text "") 'empty)
                            ((tables--number-p text) (tables--number text))
                            (t text)))))))

(defun tables--cell-value (sheet row column)
  "What the cell at ROW and COLUMN of SHEET is to a formula: a number, or its
text; for an empty one, or a cookie, what its column says."
  (let ((value (if (equal row (nth 6 sheet)) 'empty (tables--value sheet row column))))
    (if (eq value 'empty) (nth (- column 1) (nth 5 sheet)) value)))

(defun tables--row-number (sheet spec row last)
  "The row of SHEET that SPEC, the text after the @ of a reference, names from
ROW; nil is ROW. A separator is the row below it, or above when LAST is
non-nil, for the end of a range."
  (cond
   ((or (null spec) (string= spec "0")) row)
   ((string-match-p "^[0-9]+$" spec) (string-to-number spec))
   ((string-match-p "^[-+][0-9]+$" spec) (+ row (tables--offset spec)))
   ((string-match-p "^<+$" spec) (length spec))
   ((string-match-p "^>+$" spec) (+ (- (tables--sheet-rows sheet) (length spec)) 1))
   (t (tables--row-at-rule sheet spec row last))))

(defun tables--row-at-rule (sheet spec row last)
  "What `tables--row-number' returns for a SPEC of a separator: I, II, -I, +I,
with -1 or +1 after it for a row further up or down."
  (save-match-data
    (unless (string-match "^([-+]?)(I+)([-+][0-9]+)?$" spec)
      (tables--fail "no row @%s" spec))
    (let ((from (match-string 1 spec))
          (count (length (match-string 2 spec)))
          (offset (match-string 3 spec))
          (rules (nth 3 sheet)))
      ;; Counted from ROW: up from the last above it, or down from the first
      ;; below.
      (unless (string= from "")
        (let ((over 0))
          (dolist (rule rules)
            (when (< rule row) (setq over (+ over 1))))
          (setq count (if (string= from "-") (- (+ over 1) count) (+ over count)))))
      (let ((above (if (>= count 1) (nth (- count 1) rules) nil)))
        (cond ((null above) (tables--fail "no separator @%s" spec))
              ((null offset) (if last above (+ above 1)))
              ((string-prefix-p "-" offset) (+ above 1 (tables--offset offset)))
              (t (+ above (tables--offset offset))))))))

(defun tables--offset (text)
  "The number TEXT, digits after a sign, stands for."
  (let ((size (string-to-number (substring text 1))))
    (if (string-prefix-p "-" text) (- 0 size) size)))

(defun tables--column-number (sheet spec column)
  "The column of SHEET that SPEC, the text after the $ of a reference, names
from COLUMN; nil is COLUMN."
  (cond
   ((or (null spec) (string= spec "0")) column)
   ((string-match-p "^[0-9]+$" spec) (string-to-number spec))
   ((string-match-p "^[-+][0-9]+$" spec) (+ column (tables--offset spec)))
   ((string-match-p "^<+$" spec) (length spec))
   ((string-match-p "^>+$" spec) (+ (- (nth 1 sheet) (length spec)) 1))
   (t
    (let ((wanted (downcase spec))
          (at 0)
          (found nil))
      (dolist (name (nth 4 sheet))
        (setq at (+ at 1))
        (when (and (null found) (string= name wanted)) (setq found at)))
      (or found (tables--fail "no column $%s" spec))))))

(defun tables--split-reference (text)
  "(ROW COLUMN) of TEXT, @ROW$COLUMN: the texts after the @ and the $, nil for
one left out; or nil when TEXT is no reference."
  (save-match-data
    (if (string-match "^(?:@([^@$]+))?(?:[$]([^@$]+))?$" text)
        (list (match-string 1 text) (match-string 2 text))
        nil)))

(defun tables--references (form sheet column)
  "The references in FORM, a formula for a cell of COLUMN of SHEET, each
(SYMBOL FROM) or, for a range, (SYMBOL FROM TO): FROM and TO are (ROW . COLUMN),
ROW the text after the @, as `tables--row-number' takes it, and COLUMN a
number."
  (let ((found nil)
        (left (list form)))
    (while left
      (let ((part (car left)))
        (setq left (cdr left))
        (cond ((consp part) (setq left (cons (car part) (cons (cdr part) left))))
              ((or (null part) (not (symbolp part)) (memq part '(@# $#)) (assq part found)) nil)
              ((string-match-p "^[@$]." (symbol-name part))
               (let ((ends (mapcar 'tables--split-reference
                                   (split-string (symbol-name part) ".."))))
                 (unless (or (memq nil ends) (> (length ends) 2))
                   (setq found
                         (cons (cons part
                                     (mapcar (lambda (end)
                                               (cons (car end)
                                                     (tables--column-number sheet (nth 1 end)
                                                                            column)))
                                             ends))
                               found))))))))
    (reverse found)))

(defun tables--area (sheet reference row)
  "(TOP BOTTOM LEFT RIGHT), the cells of SHEET that REFERENCE, one that
`tables--references' gave, stands for in ROW. Signal an error if there are not
such cells; a range that ends before it starts has none."
  (let* ((from (nth 1 reference))
         (to (nth 2 reference))
         (top (tables--row-number sheet (car from) row nil))
         (bottom (if to (tables--row-number sheet (car to) row t) top))
         (left (cdr from))
         (right (if to (cdr to) left)))
    (when (and (<= top bottom) (<= left right))
      (tables--cell sheet top left)
      (tables--cell sheet bottom right))
    (list top bottom left right)))

(defun tables--range (sheet area row column)
  "The values of the cells of SHEET in AREA, from `tables--area', row by row,
without the empty ones, the cookies and the cell at ROW and COLUMN, the
formula's own."
  (let ((line (nth 0 area))
        (bottom (nth 1 area))
        (left (nth 2 area))
        (right (nth 3 area))
        (values nil))
    (while (<= line bottom)
      (unless (equal line (nth 6 sheet))
        ;; What `tables--value' has kept, without a call for each cell.
        (let ((kept (aref (nth 7 sheet) (- line 1)))
              (at left))
          (while (<= at right)
            (unless (and (= line row) (= at column))
              (let ((value (or (deref (aref kept (- at 1))) (tables--value sheet line at))))
                (unless (eq value 'empty) (setq values (cons value values)))))
            (setq at (+ at 1)))))
      (setq line (+ line 1)))
    (reverse values)))

(defun tables--substitute (form references sheet row column)
  "FORM with what stands for a cell of SHEET, from ROW and COLUMN, in place of
each of its REFERENCES: a value or, for a range, the list of its values."
  (cond ((consp form)
         (cons (tables--substitute (car form) references sheet row column)
               (tables--substitute (cdr form) references sheet row column)))
        ((or (null form) (not (symbolp form))) form)
        ((eq form '@#) row)
        ((eq form '$#) column)
        (t
         (let ((reference (assq form references)))
           (if (null reference)
               form
               (let ((area (tables--area sheet reference row)))
                 (if (nth 2 reference)
                     (list 'quote (tables--range sheet area row column))
                     (tables--cell-value sheet (car area) (nth 2 area)))))))))

(defun tables--evaluate (form references sheet row column)
  "The value of FORM, a formula with REFERENCES, for the cell at ROW and COLUMN
of SHEET."
  (eval (tables--substitute form references sheet row column)))

;; ---------------------------------------------------------------------------
;; Results
;; ---------------------------------------------------------------------------

(defun tables--clean (number)
  "NUMBER to fifteen significant digits or so: 0.3 for what 0.1 and 0.2 add up
to."
  (let ((size (abs number))
        (scale 1))
    (if (or (= size (floor size)) (< size 0.000001))
        number
        (progn
          (while (and (< (* size scale) 100000000000000) (< scale 1e20))
            (setq scale (* scale 10)))
          (let ((rounded (/ (floor (+ (* size scale) 0.5)) scale)))
            (if (< number 0) (- 0 rounded) rounded))))))

(defun tables--fixed (number decimals)
  "NUMBER as text, rounded to DECIMALS digits after the point."
  (let ((scale 1)
        (digits ""))
    (dotimes (i decimals) (setq scale (* scale 10)))
    (setq digits (number-to-string (floor (+ (tables--clean (* (abs number) scale)) 0.5))))
    (let ((minus (if (and (< number 0) (not (string= digits "0"))) "-" "")))
      (while (<= (length digits) decimals)
        (setq digits (concat "0" digits)))
      (let ((point (- (length digits) decimals)))
        (concat minus (substring digits 0 point)
                (if (> decimals 0) "." "")
                (substring digits point))))))

(defun tables--result (value decimals)
  "The text of a cell for VALUE, what a formula gave: a number with DECIMALS
digits after the point, or as many as it has when nil, and nothing for nil."
  (cond ((null value) "")
        ((and (numberp value) decimals) (tables--fixed value decimals))
        ((numberp value) (number-to-string (tables--clean value)))
        (t
         (let ((text (string-join (split-string (format "%s" value)) " ")))
           (when (string-match-p "[|]" text)
             (tables--fail "a cell cannot hold a |"))
           text))))

;; ---------------------------------------------------------------------------
;; Formulas
;; ---------------------------------------------------------------------------

(defconst tables--formula-line-regexp "^[ \t]*#[+](?i:tblfm):[ \t]*(.*)$"
  "A line of formulas, below a table; group 1 is the formulas.")

(defconst tables--formula-regexp "^[ \t]*([@$][^ \t=()]*)[ \t]*=[ \t]*(.*)$"
  "One formula: group 1 is the cells it fills, group 2 how.")

(defconst tables--typed-formula-regexp "^(:?)=[ \t]*(['(@$].*)$"
  "A formula typed in a cell: group 1 is `:' when it is for that cell only.")

(defun tables--formula-line-p (text)
  "t if TEXT is a line of formulas."
  (if (string-match-p tables--formula-line-regexp text) t nil))

(defun tables--split-formulas (text)
  "The formulas of TEXT, separated by `::', each (TARGET . SOURCE)."
  (let ((formulas nil)
        (from 0)
        (at 0))
    (save-match-data
      ;; Only the :: before the cells of another formula: one in a string of a
      ;; formula is its own.
      (while (string-match "::[ \t]*[@$][^ \t=()]*[ \t]*=" text at)
        (setq formulas (cons (substring text from (match-beginning 0)) formulas))
        (setq from (+ (match-beginning 0) 2))
        (setq at from))
      (setq formulas (cons (substring text from) formulas))
      (let ((split nil))
        (dolist (formula formulas)
          (cond ((string-match tables--formula-regexp formula)
                 (setq split (cons (cons (match-string 1 formula)
                                         (string-trim (match-string 2 formula)))
                                   split)))
                ((not (string= (string-trim formula) ""))
                 (tables--fail "no formula: %s" (string-trim formula)))))
        split))))

(defun tables--formula-lines (last)
  "The lines of formulas below line LAST, where a table ends, as they are."
  (let ((lines nil)
        (line (+ last 1))
        (end (tables--last-line)))
    (while (and (<= line end) (tables--formula-line-p (tables--line-text line)))
      (setq lines (cons (tables--line-text line) lines))
      (setq line (+ line 1)))
    (reverse lines)))

(defun tables--line-formulas (text)
  "The formulas of TEXT, a line of them, each (TARGET . SOURCE)."
  (save-match-data
    (string-match tables--formula-line-regexp text)
    (tables--split-formulas (match-string 1 text))))

(defun tables--target-cells (sheet target)
  "(ROW COLUMN) for TARGET, the cells of SHEET a formula fills: ROW nil for a
column, $N, and a number for a cell, @N$N."
  (let ((reference (tables--split-reference target)))
    (unless (nth 1 reference)
      (tables--fail "%s is neither a column, $N, nor a cell, @N$N" target))
    (let ((row (if (car reference) (tables--row-number sheet (car reference) 0 nil) nil))
          (column (tables--column-number sheet (nth 1 reference) 0)))
      ;; That there is one.
      (tables--cell sheet (or row 1) column)
      (list row column))))

(defun tables--read-formula (source)
  "(FORM . DECIMALS) for SOURCE, the text of a formula: DECIMALS from the ;%.2f
it may end in, or nil. A quote before it, as Org wants one, is left out."
  (save-match-data
    (let ((decimals nil))
      (when (string-match "[ \t]*;[ \t]*%[.]([0-9]+)f[ \t]*$" source)
        (setq decimals (string-to-number (match-string 1 source)))
        (setq source (substring source 0 (match-beginning 0))))
      (let ((form (read source)))
        (cons (if (and (consp form) (eq (car form) 'quote)) (nth 1 form) form)
              decimals)))))

(defun tables--prepare (sheet formulas)
  "FORMULAS, each (TARGET . SOURCE), as (TARGET ROW COLUMN FORM DECIMALS
REFERENCES), the columns' before the cells'. Signal an error for one that
cannot be read."
  (let ((whole nil)
        (single nil))
    (dolist (formula formulas)
      (condition-case error
          (let* ((cells (tables--target-cells sheet (car formula)))
                 (read (tables--read-formula (cdr formula)))
                 (ready (list (car formula) (car cells) (nth 1 cells) (car read) (cdr read)
                              (tables--references (car read) sheet (nth 1 cells)))))
            (if (car cells)
                (setq single (cons ready single))
                (setq whole (cons ready whole))))
        (error (tables--fail "Formula %s: %s" (car formula) (tables--why error)))))
    (append (reverse whole) (reverse single))))

(defun tables--plan (sheet formulas only)
  "SHEET with (PLAN COUNT ERROR FILLED) added: PLAN a vector like its cells, each
atom holding the formula for the cell, one `tables--prepare' gave, or nil; COUNT
and ERROR atoms with how many cells have been filled, and what the first that
failed says; FILLED the columns with a formula, from the first. A column's
formula leaves the header, the cookies and the cells with a formula of their own
alone. With ONLY, (ROW COLUMN), the formulas for those cells are the only ones."
  (let ((plan (tables--atoms (tables--sheet-rows sheet) (nth 1 sheet)))
        (columns (mapcar (lambda (formula) (nth 2 formula)) formulas))
        (filled nil))
    (dotimes (column (nth 1 sheet))
      (when (member (+ column 1) columns) (setq filled (cons (+ column 1) filled))))
    (dolist (formula formulas)
      (let* ((row (or (nth 1 formula) (+ (nth 2 sheet) 1)))
             (last (or (nth 1 formula) (tables--sheet-rows sheet)))
             (wanted (or (null only)
                         (equal only (list (nth 1 formula) (nth 2 formula))))))
        ;; The columns' come first, and a cell's own takes the place of its
        ;; column's, even when that is the only one wanted.
        (while (<= row last)
          (unless (and (null (nth 1 formula)) (equal row (nth 6 sheet)))
            (reset (aref (aref plan (- row 1)) (- (nth 2 formula) 1))
                   (if wanted formula nil)))
          (setq row (+ row 1)))))
    (append sheet (list plan (make-atom 0) (make-atom nil) (reverse filled)))))

(defun tables--planned (sheet row column)
  "The atom of the plan of SHEET for the cell at ROW and COLUMN."
  (aref (aref (nth 8 sheet) (- row 1)) (- column 1)))

(defun tables--needs (references sheet row column)
  "The cells of SHEET, each (ROW COLUMN), that the formula with REFERENCES for
the one at ROW and COLUMN reads and are still to be calculated. Its own is not
one: it reads what that held."
  (let ((needs nil))
    (dolist (reference references)
      (let* ((area (tables--area sheet reference row))
             (bottom (nth 1 area)))
        (dolist (at (nth 11 sheet))
          (when (and (>= at (nth 2 area)) (<= at (nth 3 area)))
            (let ((line (car area)))
              (while (<= line bottom)
                (when (and (deref (tables--planned sheet line at))
                           (not (and (= line row) (= at column)))
                           ;; A range leaves the cookies out.
                           (not (and (nth 2 reference) (equal line (nth 6 sheet)))))
                  (setq needs (cons (list line at) needs)))
                (setq line (+ line 1))))))))
    needs))

(defun tables--fill (sheet cell formula)
  "Put what FORMULA, as `tables--prepare' gives it, says in CELL of SHEET, or
#ERROR if it fails."
  (let ((row (car cell))
        (column (nth 1 cell)))
    (tables--set-cell
     sheet row column
     (condition-case error
         (tables--result (tables--evaluate (nth 3 formula) (nth 5 formula) sheet row column)
                         (nth 4 formula))
       (error (tables--failed sheet cell formula (tables--why error)))))))

(defun tables--failed (sheet cell formula why)
  "Keep WHY FORMULA failed for CELL of SHEET, unless another did before it, and
return #ERROR."
  (unless (deref (nth 10 sheet))
    (reset (nth 10 sheet)
           (format "Formula %s at @%d$%d: %s" (car formula) (car cell) (nth 1 cell) why)))
  "#ERROR")

(defun tables--settle (sheet cell)
  "Fill CELL of SHEET with its formula, if it has one still to be calculated,
after the cells that one reads."
  ;; A stack of our own: a column of cells each read by the next would nest too
  ;; many calls. A formula whose cells are above it on the stack is waiting.
  (let ((stack (list cell)))
    (while stack
      (let* ((cell (car stack))
             (planned (tables--planned sheet (car cell) (nth 1 cell)))
             (held (deref planned))
             (formula (if (eq (car held) 'waiting) (cdr held) held))
             (needs nil)
             (why nil))
        (when formula
          (condition-case error
              (setq needs (tables--needs (nth 5 formula) sheet (car cell) (nth 1 cell)))
            (error (setq why (tables--why error))))
          (dolist (need needs)
            (when (eq (car (deref (tables--planned sheet (car need) (nth 1 need)))) 'waiting)
              (setq why (format "it is calculated from itself, through @%d$%d"
                                (car need) (nth 1 need))))))
        (cond ((null formula) (setq stack (cdr stack)))
              ((and needs (null why))
               (reset planned (cons 'waiting formula))
               (setq stack (append needs stack)))
              (t
               (if why
                   (tables--set-cell sheet (car cell) (nth 1 cell)
                                     (tables--failed sheet cell formula why))
                   (tables--fill sheet cell formula))
               (reset planned nil)
               (swap (nth 9 sheet) '+ 1)
               (setq stack (cdr stack))))))))

(defun tables--calculate (sheet formulas only)
  "Fill the cells of SHEET with FORMULAS, as `tables--prepare' gives them, or
only those that ONLY, (ROW COLUMN), names, when it is not nil. Return (COUNT
ERROR): how many cells were filled, and what the first that failed says."
  (let ((sheet (tables--plan sheet formulas only)))
    (dotimes (row (tables--sheet-rows sheet))
      (dolist (column (nth 11 sheet))
        (tables--settle sheet (list (+ row 1) column))))
    (list (deref (nth 9 sheet)) (deref (nth 10 sheet)))))

(defun tables--put-formula (sheet lines target source)
  "LINES, lists of formulas, with SOURCE in place of that of the formula for the
cells of TARGET, or a formula for them at the end of the last; without it when
SOURCE is \"\"."
  (let* ((cells (tables--target-cells sheet target))
         (found nil)
         (changed
          (mapcar
           (lambda (line)
             (let ((kept nil))
               (dolist (formula line)
                 (cond ((not (equal (tables--target-cells sheet (car formula)) cells))
                        (setq kept (cons formula kept)))
                       (found nil)
                       (t (setq found t)
                          (unless (string= source "")
                            (setq kept (cons (cons (car formula) source) kept))))))
               (reverse kept)))
           lines)))
    (if (or found (string= source ""))
        changed
        (let ((lines (reverse changed)))
          (reverse (cons (append (car lines) (list (cons target source))) (cdr lines)))))))

(defun tables--take-typed (sheet lines)
  "LINES, lists of formulas, with those typed in the cells of SHEET, which are
left empty: =FORM for the cell's column, :=FORM for the cell."
  (dotimes (row (tables--sheet-rows sheet))
    (dotimes (column (nth 1 sheet))
      (let ((text (deref (tables--cell sheet (+ row 1) (+ column 1)))))
        (when (string-match-p tables--typed-formula-regexp text)
          (save-match-data
            (string-match tables--typed-formula-regexp text)
            (setq lines
                  (tables--put-formula
                   sheet lines
                   (if (string= (match-string 1 text) ":")
                       (format "@%d$%d" (+ row 1) (+ column 1))
                       (format "$%d" (+ column 1)))
                   (match-string 2 text))))
          (tables--set-cell sheet (+ row 1) (+ column 1) "")))))
  lines)

(defun tables--sheet-items (sheet items)
  "ITEMS with the cells of SHEET, made from them."
  (let ((row 0))
    (mapcar (lambda (item)
              (if (symbolp item)
                  item
                  (let ((cells nil)
                        (column (nth 1 sheet)))
                    (setq row (+ row 1))
                    (while (> column 0)
                      (setq cells (cons (deref (tables--cell sheet row column)) cells))
                      (setq column (- column 1)))
                    cells)))
            items)))

(defun tables--write-formulas (last old new indentation)
  "Put NEW, lists of formulas, on the lines below line LAST, where OLD, lines of
them, are, after INDENTATION: a line whose formulas are the same is left as it
is, and one with none goes."
  (let ((texts nil)
        (rest old))
    (dolist (formulas new)
      (let ((text (car rest)))
        (cond ((and text (equal (tables--line-formulas text) formulas))
               (setq texts (cons text texts)))
              (formulas
               (setq texts
                     (cons (concat (if text (tables--indentation-of text) indentation)
                                   "#+TBLFM: "
                                   (string-join (mapcar (lambda (formula)
                                                          (concat (car formula) "=" (cdr formula)))
                                                        formulas)
                                                "::"))
                           texts)))))
      (setq rest (cdr rest)))
    (tables--write (+ last 1) old (reverse texts))))

(defun tables--indentation-of (text)
  "The blanks TEXT begins with."
  (substring text 0 (- (length text) (length (string-trim-left text)))))

(defun tables--recalculate (&optional cells source)
  "Fill the table point is in with its formulas, those typed in its cells
included, and return (COUNT ERROR), as `tables--calculate' does. With SOURCE,
make it the formula of CELLS, (ROW COLUMN) with ROW nil for the column, and
fill those only."
  (let* ((bounds (tables--bounds))
         (old (tables--formula-lines (nth 1 bounds)))
         (indentation (tables--indentation (tables--line-text (car bounds))))
         (lines nil)
         (outcome nil)
         (tick (buffer-modified-tick))
         (buffer (current-buffer)))
    ;; Everything a formula can fail at comes before the first change.
    (tables--update
     (lambda (kind items place columns)
       (let ((sheet (tables--sheet kind items)))
         (setq lines (mapcar 'tables--line-formulas old))
         (setq lines
               (if source
                   (tables--put-formula sheet lines
                                        (if (car cells)
                                            (format "@%d$%d" (car cells) (nth 1 cells))
                                            (format "$%d" (nth 1 cells)))
                                        source)
                   (tables--take-typed sheet lines)))
         (setq outcome
               (if (equal source "")
                   (list 0 nil)
                   (save-excursion
                     (tables--calculate sheet
                                        (tables--prepare sheet (apply 'append lines))
                                        cells))))
         (unless (and (equal buffer (current-buffer)) (= tick (buffer-modified-tick)))
           (tables--fail "A formula changed the buffer: the table is left as it was"))
         (list kind (tables--sheet-items sheet items) place))))
    (save-excursion
      (tables--write-formulas (nth 1 (tables--bounds)) old lines indentation))
    outcome))

;; ---------------------------------------------------------------------------
;; Sorting
;; ---------------------------------------------------------------------------

(defun tables--number-key (cell)
  "The first number in CELL, or nil."
  (save-match-data
    (if (string-match "[-+]?([0-9]+([.,][0-9]+)?|[.,][0-9]+)" cell)
        (tables--number (match-string 0 cell))
        nil)))

(defun tables--text-key (cell)
  "CELL in lower case, or nil for an empty one."
  (if (string= cell "") nil (downcase cell)))

(defun tables--date-key (cell)
  "A number that grows with the date in CELL, YYYY-MM-DD, or DD/MM/YYYY with /,
. or -, and with the HH:MM after it, if any; nil without a date."
  (save-match-data
    (let ((day (cond
                ((string-match "([0-9]{4})-([0-9]{1,2})-([0-9]{1,2})" cell)
                 (list (match-string 1 cell) (match-string 2 cell) (match-string 3 cell)))
                ((string-match "([0-9]{1,2})[/.-]([0-9]{1,2})[/.-]([0-9]{4})" cell)
                 (list (match-string 3 cell) (match-string 2 cell) (match-string 1 cell)))
                (t nil))))
      (if (null day)
          nil
          (let ((parts (mapcar 'string-to-number day))
                (minutes 0))
            (when (string-match "([0-9]{1,2}):([0-9]{2})" cell)
              (setq minutes (+ (* 60 (string-to-number (match-string 1 cell)))
                               (string-to-number (match-string 2 cell)))))
            (+ (* 10000 (car parts)) (* 100 (nth 1 parts)) (nth 2 parts)
               (/ minutes 1440)))))))

(defun tables--key-before-p (a b)
  "t if the key A goes before B: numbers by size, before text, by character."
  (cond ((and (numberp a) (numberp b)) (< a b))
        ((numberp a) t)
        ((numberp b) nil)
        (t (string< a b))))

(defun tables--group (kind items index)
  "The indexes in ITEMS of the rows that sorting moves: those of the group
INDEX is in, without the cookies and the separators between them. From the
header, those of the group below it."
  (let ((header (tables--header-end kind items))
        (from 0)
        (to (length items))
        (rows nil))
    (when (and header (<= index header)) (setq index (+ header 1)))
    (dolist (rule (tables--rules kind items))
      (cond ((< rule index) (setq from (+ rule 1)))
            ((< rule to) (setq to rule))))
    (while (< from to)
      (let ((item (nth from items)))
        ;; Cookies are about the table, and stay where they are.
        (unless (or (symbolp item) (tables--cookie-row-p item))
          (setq rows (cons from rows))))
      (setq from (+ from 1)))
    (reverse rows)))

(defun tables--sort-key (criterion kind items column)
  "A function of the index of a row of ITEMS, of a table of KIND, that returns
what CRITERION, as `table-sort-rows' takes it, sorts it by, COLUMN being the
one to sort by, counted from 0."
  (let ((named (if (stringp criterion) (assoc criterion table-sort-criteria) nil)))
    (when named (setq criterion (cdr named)))
    (if (not (stringp criterion))
        (lambda (index) (funcall criterion (or (nth column (nth index items)) "")))
        (progn
          (unless (string-match-p "^[ \t]*['(@$]" criterion)
            (tables--fail "No criterion %s" criterion))
          (let ((sheet (tables--sheet kind items))
                (form (car (tables--read-formula criterion)))
                (references nil)
                (rows nil)
                (row 0))
            (setq references (tables--references form sheet (+ column 1)))
            ;; The number of the row at each index.
            (dolist (item items)
              (unless (symbolp item) (setq row (+ row 1)))
              (setq rows (cons row rows)))
            (setq rows (apply 'vector (reverse rows)))
            (lambda (index)
              (let ((value (tables--evaluate form references sheet
                                             (aref rows index) (+ column 1))))
                (if (or (null value) (numberp value) (stringp value))
                    value
                    (format "%s" value)))))))))

(defun tables--sort (criterion descending kind items place columns)
  "A CHANGE for `tables--update': the rows of the group PLACE is in sorted by
CRITERION on its column, from the last to the first when DESCENDING is
non-nil. Rows with the same key keep their order, and those with none are
last."
  (let* ((rows (tables--group kind items (car place)))
         (key (tables--sort-key criterion kind items (tables--field place columns)))
         (keyed nil)
         (without nil))
    (dolist (index rows)
      (let ((value (funcall key index)))
        (if (null value)
            (setq without (cons index without))
            (setq keyed (cons (cons value index) keyed)))))
    (let ((order (append (mapcar 'cdr
                                 (sort (reverse keyed)
                                       (if descending
                                           (lambda (a b) (tables--key-before-p (car b) (car a)))
                                           (lambda (a b) (tables--key-before-p (car a) (car b))))))
                         (reverse without)))
          (sorted nil)
          (moved (car place))
          (at 0))
      (dolist (item items)
        (if (memq at rows)
            (progn
              (when (= (car order) (car place)) (setq moved at))
              (setq sorted (cons (nth (car order) items) sorted))
              (setq order (cdr order)))
            (setq sorted (cons item sorted)))
        (setq at (+ at 1)))
      (list kind (reverse sorted) (cons moved (cdr place))))))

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
  (unless (tables--update 'tables--go-down)
    (message "Not in a table")))

(defcommand table-insert-line-break () nil
  "Break the line of the cell the cursor is in at the cursor, and align the
table: a `\\' ends the line, and stays there however the cell is wrapped. An
Org table becomes a grid table, whose cells can have several lines."
  (unless (tables--update 'tables--break-cell)
    (message "Not in a table")))

(defcommand table-return () nil
  "Break the line of the cell, as `table-insert-line-break' does, in a cell of
a grid table; move to the row below, as `table-next-row' does, anywhere else in
a table. `table-other-return' does the other of the two."
  (unless (tables--update
           (lambda (kind items place columns)
             (if (tables--in-grid-cell-p kind place)
                 (tables--break-cell kind items place columns)
                 (tables--go-down kind items place columns))))
    (message "Not in a table")))

(defcommand table-other-return () nil
  "Do what `table-return' does not: move to the row below from a cell of a grid
table, break the line of the cell in an Org one, which becomes a grid table."
  (unless (tables--update
           (lambda (kind items place columns)
             (if (tables--in-grid-cell-p kind place)
                 (tables--go-down kind items place columns)
                 (tables--break-cell kind items place columns))))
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
               (list 'org kept moved 'flat))))
    (message "Not in a table")))

(defun table-sort-rows (criterion &optional descending)
  "Sort the rows of the table the cursor is in, those between the separators
around it, or below the header from there, by the column it is in, from the
last to the first when DESCENDING is non-nil. CRITERION is a name in
`table-sort-criteria', a function of the text of a cell, or a string with a
formula, whose value for each row it is sorted by.

Example:
  (table-sort-rows \"number\")
  (table-sort-rows \"(* $2 $3)\" t)"
  (condition-case error
      (unless (tables--update
               (lambda (kind items place columns)
                 (tables--sort criterion descending kind items place columns)))
        (message "Not in a table"))
    (error (message "Table not sorted: %s" (tables--why error)))))

(defun tables--likely-criterion ()
  "The name of the criterion for the cells `table-sort' would sort by: date or
number when more than half of those with text are one, else text."
  (let* ((bounds (tables--bounds))
         (read (tables--read (car bounds) (nth 1 bounds)
                             (line-number-at-point) (current-column)))
         (items (nth 1 read))
         (field (tables--field (nth 2 read) (tables--columns items)))
         (filled 0)
         (dates 0)
         (numbers 0))
    (dolist (index (tables--group (car read) items (car (nth 2 read))))
      (let ((cell (or (nth field (nth index items)) "")))
        (unless (string= cell "")
          (setq filled (+ filled 1))
          (when (tables--date-key cell) (setq dates (+ dates 1)))
          (when (tables--number-p cell) (setq numbers (+ numbers 1))))))
    (cond ((> (* 2 dates) filled) "date")
          ((> (* 2 numbers) filled) "number")
          (t "text"))))

(defcommand table-sort (&optional descending) ("P")
  "Ask for a criterion, one of `table-sort-criteria' or a formula, and sort the
rows of the table by the column the cursor is in, as `table-sort-rows' does;
with a prefix argument, from the last to the first."
  (if (null (tables--bounds))
      (message "Not in a table")
      (let ((names (mapcar 'car table-sort-criteria)))
        (minibuffer-read (if descending "Sort rows, last first, by:" "Sort rows by:")
                         (lambda (criterion) (table-sort-rows criterion descending))
                         (lambda (input) (fuzzy-filter input names))
                         nil
                         :key "table-sort"
                         :default (tables--likely-criterion)))))

(defun tables--report (outcome)
  "Say what `tables--recalculate' returned, OUTCOME."
  (message "%s" (or (nth 1 outcome)
                    (format "%d %s calculated" (car outcome)
                            (if (= (car outcome) 1) "cell" "cells")))))

(defcommand table-recalculate () nil
  "Fill the cells of the table with its formulas: those of the #+TBLFM lines
below it, where the ones typed in its cells, =FORM for a column and :=FORM for
a cell, go first. Nothing else runs them. On a line of formulas, those of the
table above it."
  (let* ((line (line-number-at-point))
         (table line))
    (while (and (> table 1) (tables--formula-line-p (tables--line-text table)))
      (setq table (- table 1)))
    (if (not (tables--line-p (tables--line-text table)))
        (message "Not in a table")
        (condition-case error
            (if (= table line)
                (tables--report (tables--recalculate))
                ;; Back to the line of formulas, wherever the table ends now.
                (let ((column (current-column))
                      (outcome nil))
                  (goto-char (tables--line-start table))
                  (setq outcome (tables--recalculate))
                  (goto-char (line-column-to-position
                              (+ (nth 1 (tables--bounds)) (- line table)) column))
                  (tables--report outcome)))
          (error
           (goto-char (line-column-to-position line (current-column)))
           (message "Table not calculated: %s" (tables--why error)))))))

(defun tables--formula-here (single)
  "((ROW COLUMN) SOURCE) for the column the cursor is in, ROW nil, or for its
cell when SINGLE is non-nil: SOURCE is its formula, \"\" when it has none."
  (let* ((bounds (tables--bounds))
         (read (tables--read (car bounds) (nth 1 bounds)
                             (line-number-at-point) (current-column)))
         (items (nth 1 read))
         (place (nth 2 read))
         (sheet (tables--sheet (car read) items))
         (row 0)
         (index 0)
         (cells nil)
         (source ""))
    (when (null (nth 1 place)) (tables--fail "Not in a cell"))
    (dolist (item items)
      (when (and (<= index (car place)) (not (symbolp item))) (setq row (+ row 1)))
      (setq index (+ index 1)))
    (setq cells (list (if single row nil) (+ (tables--field place (nth 1 sheet)) 1)))
    (dolist (text (tables--formula-lines (nth 1 bounds)))
      (dolist (formula (tables--line-formulas text))
        (when (equal (tables--target-cells sheet (car formula)) cells)
          (setq source (cdr formula)))))
    (list cells source)))

(defun table-set-formula (source &optional single)
  "Make SOURCE, a formula as text, that of the column the cursor is in, or of
its cell when SINGLE is non-nil, in the #+TBLFM line below the table, and fill
the cells it is for; \"\" takes away the formula they have.

Example:
  (table-set-formula \"(* $2 $3)\")
  (table-set-formula \"(apply '+ @I..@II);%.2f\" t)"
  (if (null (tables--bounds))
      (message "Not in a table")
      (condition-case error
          (tables--report (tables--recalculate (car (tables--formula-here single))
                                               (string-trim source)))
        (error (message "Table not calculated: %s" (tables--why error))))))

(defcommand table-formula (&optional single) ("P")
  "Ask for the formula of the column the cursor is in, or with a prefix argument
of its cell, starting from the one it has, and do as `table-set-formula'."
  (if (null (tables--bounds))
      (message "Not in a table")
      (condition-case error
          (let* ((here (tables--formula-here single))
                 (cells (car here)))
            (minibuffer-read (if single
                                 (format "Formula for the cell @%d$%d:" (car cells) (nth 1 cells))
                                 (format "Formula for column $%d:" (nth 1 cells)))
                             (lambda (source) (table-set-formula source single))
                             nil nil
                             :key "table-formula"
                             :initial (nth 1 here)))
        (error (message "%s" (tables--why error))))))

;; ---------------------------------------------------------------------------
;; Hiding the line breaks
;; ---------------------------------------------------------------------------

;; The face leaves the cell of the screen the `\' takes blank, so the columns
;; stay aligned; an overlay for each puts it there. They are made again when
;; the buffer is opened or read again, and for the table point is in after each
;; command that changed the buffer.

(define-face 'table-line-break nil nil '("hidden"))

(defun tables--cover-breaks (first last)
  "Hide the line breaks of the table on lines FIRST to LAST, and nothing else
there."
  (let ((start (tables--line-start first))
        (end (tables--line-end last)))
    (remove-overlays 'table-line-break start end)
    (let ((text (buffer-substring start end))
          (at 0))
      ;; Only a grid table breaks lines, and only at the end of a cell's line.
      (when (string-match-p "(?m)^[ \t]*[+][-=]" text)
        (save-match-data
          (while (string-match "(?m)(?:^|[^\\\\])(?:\\\\\\\\)*(\\\\)[ \t]*[|]" text at)
            (make-overlay (+ start (match-beginning 1)) (+ start (match-end 1))
                          'table-line-break 0 'table-line-break)
            ;; The `|' may be the character before the next cell's.
            (setq at (- (match-end 0) 1))))))))

(defun tables--cover-all ()
  "Hide the line breaks of every table of the buffer where
`table-hide-line-breaks' and `table-mode' say so, and show them elsewhere."
  (remove-overlays 'table-line-break)
  (buffer-put 'tables--covered (buffer-modified-tick))
  (when (and table-hide-line-breaks (minor-mode-p 'table-mode))
    (save-excursion
      (save-match-data
        (goto-char (point-min))
        (while (re-search-forward "^[ \t]*[+][-=]" nil t)
          (let ((bounds (tables--bounds)))
            (when bounds
              (tables--cover-breaks (car bounds) (nth 1 bounds))
              (goto-char (tables--line-end (nth 1 bounds))))))))))

(defun tables--cover-here ()
  "Hide the line breaks of the table point is in again, if the buffer has
changed since they were."
  (let ((tick (buffer-modified-tick)))
    (when (and table-hide-line-breaks
               (not (equal tick (buffer-get 'tables--covered))))
      (buffer-put 'tables--covered tick)
      (let ((bounds (tables--bounds)))
        (when bounds (tables--cover-breaks (car bounds) (nth 1 bounds)))))))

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
(define-key 'table-cell-mode "<ret>" 'table-return)
(define-key 'table-cell-mode "M-<ret>" 'table-other-return)
(define-key 'table-cell-mode "C-c C-c" 'table-align)
(define-key 'table-cell-mode "C-c -" 'table-insert-separator)
(define-key 'table-cell-mode "C-c ^" 'table-sort)
(define-key 'table-cell-mode "C-c =" 'table-formula)
(define-key 'table-cell-mode "C-c *" 'table-recalculate)

;; And in one more, those of the lines of formulas below a table, where Tab and
;; Return are the buffer's.
(make-minor-mode 'table-formula-mode)

(define-key 'table-formula-mode "C-c C-c" 'table-recalculate)
(define-key 'table-formula-mode "C-c *" 'table-recalculate)

(defun tables--switch (mode wanted)
  "Turn the minor mode MODE on when WANTED is non-nil and off when it is nil."
  (let ((on (minor-mode-p mode)))
    (cond ((and wanted (not on)) (minor-mode-on mode))
          ((and on (not wanted)) (minor-mode-off mode)))))

(defun tables--update-keys ()
  "Turn `table-cell-mode' on while `table-mode' is on and point is on a line
of a table, `table-formula-mode' while it is on one of formulas, and both off
otherwise. On `post-command-hook' where `table-mode' is on."
  (let ((on (minor-mode-p 'table-mode))
        (line (current-line)))
    (tables--switch 'table-cell-mode (and on (tables--line-p line)))
    (tables--switch 'table-formula-mode (and on (tables--formula-line-p line)))
    (when on (tables--cover-here))))

(define-minor-mode table-mode "Tbl"
  "Org's keys for the tables of the current buffer, in `table-cell-mode',
live while point is on a line of one: Tab and S-Tab move from cell to cell
and Return to the cell below, or to a new line of the cell in a grid table,
each aligning the table first. Elsewhere the keys do what they always do. On,
off, or the other way with no argument."
  (tables--cover-all)
  (tables--update-keys))

(add-hook 'table-mode "post-command-hook" 'tables--update-keys)
(add-hook 'table-mode "find-file-hook" 'tables--cover-all)
(add-hook 'table-mode "after-revert-hook" 'tables--cover-all)

(define-globalized-minor-mode global-table-mode table-mode nil
  "Turn `table-mode' on in every buffer, or off in all of them.")

(define-key nil "C-c |" 'table-align)

(provide 'tables)
