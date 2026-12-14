;;; characters --- Unicode names, insertion and inspection at point.
;;; User manual: the completion page.
;;; Design: doc/architettura-editor.typ, <mod-characters>.

(require 'commands)
(require 'debug)

(defun char-to-name (char)
  "Return the Unicode name of CHAR, a code or a one-character string.
Return nil for unnamed or invalid characters. BEL is named BELL (BEL)."
  (unicode-character-name
    (if (and (stringp char) (= (length char) 1)) (string-to-char char) char)))

(defun characters--candidates (prefix)
  "Offer the first 256 names starting with PREFIX, ignoring case."
  (unicode-name-candidates (upcase prefix) 256))

(defun char-from-name (&rest args)
  "Return the numeric code of NAME, or nil if unknown.
Use (char-from-name NAME IGNORE-CASE) to accept lowercase names when
IGNORE-CASE is non-nil. With no arguments return a completion function
for minibuffer-read."
  (if args (apply 'unicode-character-code args)
      (lambda (prefix) (characters--candidates prefix))))

(defun characters--parse (input)
  "Read a Unicode name or up to six hex digits with an optional U+ prefix."
  (let* ((name (upcase (string-trim input)))
         (hex (if (string-prefix-p "U+" name) (substring name 2) name)))
    (if (save-match-data (string-match-p "^[0-9A-F]{1,6}$" hex))
        (let ((code 0) (i 0))
          (while (< i (length hex))
            (let ((digit (string-to-char (elt hex i))))
              (setq code (+ (* code 16) (- digit (if (< digit 65) 48 55)))))
            (setq i (+ i 1)))
          (and (char-to-string code) code))
        (char-from-name name))))

(defun read-char-by-name (prompt callback)
  "Ask for a Unicode name or hexadecimal code and call CALLBACK with its code.
Cancelling or entering an invalid value leaves the buffer unchanged."
  (minibuffer-read prompt
    (lambda (input)
      (let ((code (characters--parse input)))
        (if code (funcall callback code)
            (message "Unknown character: %s" input))))
    (char-from-name) nil))

(defun characters--insert (count)
  "Read the character interactively, preserving the prefix COUNT."
  (let ((buffer (current-buffer)))
    (read-char-by-name "Insert character (Unicode name or hex):"
      (lambda (code)
        (if (equal buffer (current-buffer))
            (insert-char code count)
            (message "Buffer changed, insertion cancelled"))))))

(defcommand insert-char (code &optional count) ("p")
  "Insert the Unicode character CODE COUNT times, once by default.
Interactively read a name or hex code. The prefix gives the repeat count."
  (let ((text (char-to-string code)) (n (or count 1)))
    (cond ((null text) (message "Invalid Unicode code: %s" code))
          ((or (not (numberp n)) (< n 0) (> n 1000000) (not (= n (floor n))))
           (message "Invalid repeat count: %s" n))
          ((> n 0) (insert (make-string n text))))))
(put 'insert-char 'interactive-function 'characters--insert)

(defun characters--hex (number width)
  "Write NUMBER in uppercase hexadecimal with at least WIDTH digits."
  (let ((result ""))
    (while (or (> number 0) (< (length result) width))
      (setq result (concat (elt "0123456789ABCDEF" (mod number 16)) result))
      (setq number (floor (/ number 16))))
    result))

(defun characters--describe (full)
  "Describe the scalar at point, in the help buffer when FULL is non-nil."
  (if (>= (point) (point-max))
      (message "End of buffer at point %d" (point))
      (let* ((text (buffer-substring (point) (+ (point) 1)))
             (code (string-to-char text))
             (name (or (char-to-name code) "unnamed"))
             (hex (concat "U+" (characters--hex code 4)))
             (shown (if (or (< code 32) (and (>= code 127) (< code 160))) hex text)))
        (if full
            (progn
              (require 'help)
              (help-display-lines
                (list (concat "Character:  " shown)
                      (concat "Name:       " name)
                      (concat "Code point: " hex)
                      (format "Decimal:    %d" code)
                      (concat "UTF-8:      "
                        (string-join (mapcar (lambda (b) (characters--hex b 2))
                                             (utf8-bytes text)) " "))
                      (format "Position:   %d" (point)))))
            (message "Char: %s (%d, %s) %s  point=%d" shown code hex name (point))))))

(defcommand describe-char () nil
  "Show the character at point, its Unicode name, code and UTF-8 bytes in Help."
  (characters--describe t))

(defcommand what-cursor-position (&optional full) ("P")
  "Show point and the character there. With a prefix show full details in Help."
  (characters--describe full))

(define-key nil "C-x 8 <ret>" 'insert-char)
(define-key nil "C-x =" 'what-cursor-position)
(provide 'characters)
