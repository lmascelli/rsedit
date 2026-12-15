;;; dired-icons --- optional text icons. Each pair is (Unicode Nerd-Font).
;;; User manual: the `dired' page.
;;; Design: `doc/architettura-editor.typ, <mod-dired>`.

(defvar dired-icon-theme 'unicode "Use unicode or nerd-font icons.")
(defvar dired-icon-alist
  '(("Makefile" "⚙" "") ("Cargo.toml" "⚙" "")
    (directory "📁" "") (link "🔗" "") (executable "▶" "")
    ("rs" "⚙" "") ("lisp" "λ" "") ("org" "☷" "") ("md" "¶" "")
    ("pdf" "📕" "") ("png" "▧" "") ("jpg" "▧" "") (file "📄" ""))
  "Rows of (KEY UNICODE NERD). Look up exact name, kind, extension, executable, file.")

(defun dired--icon (entry)
  "Return a padded icon. Width in cells is independent of buffer offsets."
  (let* ((kind (cdr (assoc 'type (cdr entry))))
         (mode (cdr (assoc 'mode (cdr entry))))
         (row (or (assoc (car entry) dired-icon-alist)
                  (and (not (eq kind 'file)) (assoc kind dired-icon-alist))
                  (assoc (dired--extension (car entry)) dired-icon-alist)
                  (and (eq kind 'file)
                       (or (= (mod mode 2) 1) (>= (mod mode 16) 8) (>= (mod mode 128) 64))
                       (assoc 'executable dired-icon-alist))
                  (assoc 'file dired-icon-alist)))
         (icon (or (and (eq dired-icon-theme 'nerd-font) (nth 2 row)) (nth 1 row) "")))
    (concat icon (make-string (max 1 (- 3 (string-width icon))) " "))))

(provide 'dired-icons)
