;;; which-key --- what a key sequence typed part-way goes on with.
;;;
;;; Stop part-way through a key sequence, after C-x say, and the echo area
;;; lists the keys that can come next and what each runs, in columns; the help
;;; key then lists them all in *Help*. The editor asks `which-key-hint', named
;;; by `prefix-hint-function', once the sequence has waited.
;;; User manual: the `which-key' page.
;;; Design: `doc/architettura-editor.typ, <mod-which-key>`.

(require 'commands)

(defvar which-key-max-description-length 27
  "How many columns the name of a command takes at most in the list; a longer
one is cut, and ends in an ellipsis.")

(defconst which-key--gap 3
  "The spaces between two columns of the list.")

(defun which-key--name (target)
  "TARGET, what a binding runs, as the list names it: a command's name, the
name at the head of a form, lambda for a function with no name."
  (cond ((null target) "nil")
        ((stringp target) target)
        ((symbolp target) (symbol-name target))
        ((listp target) (which-key--name (car target)))
        ((functionp target) "lambda")
        (t (format "%s" target))))

(defun which-key--entries (keys)
  "The keys that can follow KEYS, each once and in the order of
`keys-with-prefix', as (KEY . WHAT): the command KEY runs, or +prefix when
more keys follow it and no map names them."
  (let ((depth (length (split-string keys " ")))
        (seen nil)
        (entries nil))
    (dolist (binding (keys-with-prefix keys))
      (let* ((parts (split-string (nth 0 binding) " "))
             (next (nth depth parts)))
        (unless (member next seen)
          (setq seen (cons next seen))
          (setq entries
                (cons (cons next (if (> (length parts) (+ depth 1))
                                     (let ((maps (prefix-keymaps (concat keys " " next))))
                                       (if maps
                                           (concat "+" (string-join (mapcar 'symbol-name maps) "/"))
                                           "+prefix"))
                                     (which-key--name (nth 1 binding))))
                      entries)))))
    (reverse entries)))

(defun which-key--cut (text width)
  "TEXT, cut to WIDTH columns, the last of them an ellipsis when it was
longer."
  (if (<= (string-width text) width)
      text
      (concat (substring text 0 (max 0 (- width 1))) "…")))

(defun which-key--widest (texts)
  "How many columns the widest of TEXTS takes."
  (let ((widest 0))
    (dolist (text texts)
      (setq widest (max widest (string-width text))))
    widest))

(defun which-key--more (keys left)
  "The last row of a list that LEFT of the keys after KEYS did not fit in."
  (let ((help (split-string (if (boundp 'help-key) help-key "C-h") " ")))
    (if (and (functionp 'describe-prefix-keys) (not (prefix-hint-entries keys)))
        ;; The last key of the help key: what the editor reads after a prefix.
        (format "… and %s more: %s %s lists them all" left keys
                (car (last help)))
        (format "… and %s more" left))))

(defun which-key--columns (entries down)
  "ENTRIES cut into columns of DOWN, each as (KEY-WIDTH NAME-WIDTH ENTRIES):
the widest key of the column, and the widest name, no wider than
`which-key-max-description-length'."
  (let ((columns nil))
    (while entries
      (let ((column nil))
        (while (and entries (< (length column) down))
          (setq column (cons (car entries) column))
          (setq entries (cdr entries)))
        (setq column (reverse column))
        (setq columns
              (cons (list (which-key--widest (mapcar 'car column))
                          (min which-key-max-description-length
                               (which-key--widest (mapcar 'cdr column)))
                          column)
                    columns))))
    (reverse columns)))

(defun which-key--fitting (columns width)
  "The first of COLUMNS, as `which-key--columns' makes them, that fit side by
side in WIDTH columns of the screen; the first one always."
  (let ((used 0)
        (kept nil))
    (while (and columns
                (or (null kept)
                    (<= (+ used which-key--gap (nth 0 (car columns)) 3 (nth 1 (car columns)))
                        width)))
      (let ((column (car columns)))
        (setq used (+ used (if kept which-key--gap 0) (nth 0 column) 3 (nth 1 column)))
        (setq kept (cons column kept))
        (setq columns (cdr columns))))
    (reverse kept)))

(defun which-key--rows (columns down)
  "COLUMNS, as `which-key--columns' makes them, as DOWN lines of text."
  (let ((lines nil))
    (dotimes (row down)
      (let ((line "")
            (rest columns))
        (while rest
          (let* ((column (car rest))
                 (entry (nth row (nth 2 column))))
            (when entry
              (let ((cell (concat (string-pad (car entry) (nth 0 column)) " → "
                                  (which-key--cut (cdr entry) (nth 1 column)))))
                ;; Padded while another column follows, so that the next one
                ;; starts where it does in every row.
                (setq line (concat line
                                   (if (cdr rest)
                                       (string-pad cell (+ (nth 0 column) 3 (nth 1 column)
                                                           which-key--gap))
                                       cell))))))
          (setq rest (cdr rest)))
        (setq lines (cons line lines))))
    (reverse lines)))

(defun which-key-hint (keys columns rows)
  "Return what KEYS, a key sequence typed part-way, goes on with, laid out in
COLUMNS columns and ROWS rows at most: each key that can come next and the
command it runs, +MAP for a named prefix or +prefix for an unnamed one.
Return nil when nothing follows. A list too long for ROWS ends with how
many keys were left out. What
`which-key-mode' puts in `prefix-hint-function'.

Example:
  (which-key-hint \"C-x r\" 80 6)"
  (let ((entries (or (prefix-hint-entries keys) (which-key--entries keys))))
    (if (null entries)
        nil
        ;; As few rows as the columns side by side fit in; past ROWS, the
        ;; columns that fit in one row less, and the row that says what is
        ;; missing.
        (let* ((count (length entries))
               (down 1)
               (fitting nil))
          (while (and (null fitting) (<= down rows))
            (let ((all (which-key--columns entries down)))
              (if (= (length (which-key--fitting all columns)) (length all))
                  (setq fitting all)
                  (setq down (+ down 1)))))
          (if fitting
              (string-join (which-key--rows fitting down) "\n")
              (let* ((down (- rows 1))
                     (shown (if (> down 0)
                                (which-key--fitting (which-key--columns entries down) columns)
                                nil))
                     (left (- count (apply '+ (mapcar (lambda (column)
                                                        (length (nth 2 column)))
                                                      shown)))))
                (string-join (append (which-key--rows shown down)
                                     (list (which-key--more keys left)))
                             "\n")))))))

(defcommand which-key-mode (&optional arg) ("P")
  "Turn on, or off, the list of the keys that can come next, shown in the echo
area when a key sequence typed part-way waits `prefix-hint-delay' seconds.
With no argument the other way from how it is, with a positive one on, with
zero or a negative one off. On when the editor starts; off, it leaves a
function of yours in `prefix-hint-function' where it is.

Example:
  (which-key-mode -1)"
  (let ((on (cond ((null arg) (not (eq prefix-hint-function 'which-key-hint)))
                  ((and (numberp arg) (<= arg 0)) nil)
                  (t t))))
    (cond (on (setq prefix-hint-function 'which-key-hint))
          ((eq prefix-hint-function 'which-key-hint) (setq prefix-hint-function nil)))
    (message "which-key-mode %s" (if on "on" "off"))
    on))

(provide 'which-key)
