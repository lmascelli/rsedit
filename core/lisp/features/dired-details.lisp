;;; dired-details --- display and edit file attributes in Dired.
;;; User manual: the `dired' page.
;;; Design: `doc/architettura-editor.typ, <mod-dired>`.

(defvar dired-human-readable t "Show sizes in powers of 1024.")
(defvar dired-show-owner t "Show the user of each file in long listings when available.")
(defvar dired-show-group t "Show the group of each file in long listings when available.")
(defvar dired-show-link-target t "Show known link destinations in detailed listings.")

(defun dired--triplet (mode unit special letters)
  "Format a class of three bits, including the special execute character."
  (let ((bits (mod (floor (/ mode unit)) 8)))
    (concat (if (>= bits 4) "r" "-")
            (if (>= (mod bits 4) 2) "w" "-")
            (elt (if (= (mod (floor (/ mode special)) 2) 1) letters "-x")
                 (mod bits 2)))))

(defun dired--type-char (type)
  "Return the single listing character for entry TYPE."
  (cond ((eq type 'directory) "d") ((eq type 'link) "l")
        ((eq type 'file) "-") (t "?")))

(defun dired--format-permissions (type mode)
  "Format TYPE and MODE as ten ls-style characters."
  (concat (dired--type-char type)
          (dired--triplet mode 64 2048 "Ss")
          (dired--triplet mode 8 1024 "Ss")
          (dired--triplet mode 1 512 "Tt")))

(defun dired--parse-permissions (text)
  "Read exactly nine permission characters, or return nil."
  (when (and (= (length text) 9)
             (string-match-p "^[r-][w-][xsS-][r-][w-][xsS-][r-][w-][xtT-]$" text))
    (let ((value 0) (special 2048))
      (dolist (c (split-string text ""))
        (setq value (+ (* 2 value) (if (member c '("-" "S" "T")) 0 1))))
      (dolist (i '(2 5 8))
        (when (member (elt text i) '("s" "S" "t" "T")) (setq value (+ value special)))
        (setq special (/ special 2)))
      value)))

(defun dired--octal-mode (text)
  "Read three or four octal digits, or nine symbolic characters."
  (if (string-match-p "^[0-7]{3,4}$" text)
      (let ((mode 0))
        (dolist (c (split-string text ""))
          (setq mode (+ (* 8 mode) (string-to-number c))))
        mode)
      (dired--parse-permissions text)))

(defun dired--format-size (bytes)
  "Show BYTES in decimal or with one fractional binary unit."
  (if (or (not dired-human-readable) (< bytes 1024)) (format "%d" bytes)
      (let ((units '("K" "M" "G" "T" "P" "E")))
        (setq bytes (/ bytes 1024))
        (while (and (>= bytes 1024) (cdr units))
          (setq bytes (/ bytes 1024) units (cdr units)))
        (format "%s%s" (/ (floor (+ 0.5 (* bytes 10))) 10) (car units)))))

(defun dired--column (text width)
  "Right-align TEXT in WIDTH display columns and leave a space."
  (concat (make-string (max 0 (- width (string-width text))) " ") text " "))

(defun dired--owner (attrs name id)
  "The field NAME of ATTRS, or the number in ID when it has no name, or nil."
  (or (cdr (assoc name attrs))
      (let ((number (cdr (assoc id attrs)))) (and number (format "%d" number)))))

(defun dired--owner-widths (entries)
  "The width of the longest user and of the longest group of ENTRIES, a pair."
  (let ((users 0) (groups 0))
    (dolist (entry entries)
      (setq users (max users (string-width (or (dired--owner (cdr entry) 'user 'uid) "")))
            groups (max groups (string-width (or (dired--owner (cdr entry) 'group 'gid) "")))))
    (cons users groups)))

(defun dired--owner-column (attrs name id width)
  "The owner of ATTRS in WIDTH columns: as in ls, a name begins the column and
a number ends it. Nothing without either."
  (let ((shown (cdr (assoc name attrs))) (number nil))
    (cond (shown (concat shown (make-string (- width (string-width shown)) " ") " "))
          ((setq number (cdr (assoc id attrs))) (dired--column (format "%d" number) width))
          (t ""))))

(defun dired--details (entry widths)
  "All columns between the mark and the optional icon, beginning with type.
WIDTHS, for a long listing, is the answer of `dired--owner-widths'."
  (let* ((a (cdr entry))
         (time (cdr (assoc 'modified a))) (long (eq dired-listing-style 'long)))
    (concat (let ((type (cdr (assoc 'type a))) (win (assoc 'windows-read-only a)))
              (if win (concat (dired--type-char type) (if (cdr win) "R" "-"))
                  (dired--format-permissions type (cdr (assoc 'mode a))))) " "
            (if (and long dired-show-owner)
                (dired--owner-column a 'user 'uid (car widths)) "")
            (if (and long dired-show-group)
                (dired--owner-column a 'group 'gid (cdr widths)) "")
            (dired--column (dired--format-size (cdr (assoc 'size a))) 8)
            (if long (if time (concat (substring (format-time-utc time) 0 16) "Z ")
                         "                 - ") ""))))

(provide 'dired-details)
