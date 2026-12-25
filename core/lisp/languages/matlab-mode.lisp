;;; matlab-mode --- MATLAB scripts, functions and classes.
;;;
;;; User manual: `languages', `indentation' and `lsp'.
;;; Design: `doc/architettura-editor.typ, <mod-linguaggi>`.

(require 'indent)

(make-mode 'matlab-mode)
(put 'matlab-mode 'imenu-generic-expression
     '((nil "^[ \\t]*(?:function[ \\t]+(?:(?:\\[[^\\]]+\\]|\\w+)[ \\t]*=[ \\t]*)?|classdef[ \\t]+)(\\w+)" 1)))

(defconst matlab--character-vector "'(?:''|[^'])*'"
  "A MATLAB character vector, including a doubled apostrophe.")
(defconst matlab--vector-start "(?:^|[ \t(\\[{,;=:+*/~&|<>-])"
  "Contexts in which an apostrophe can open a character vector.")

(add-syntax-region 'matlab-mode "^[ \t]*%\\{[ \t]*$" "^[ \t]*%\\}[ \t]*$" 'comment)
(add-syntax-region 'matlab-mode "\"" "\"" 'string "\"\"")
(add-syntax-rule 'matlab-mode (concat matlab--vector-start "(" matlab--character-vector ")") 'string 1)
(add-syntax-rule 'matlab-mode "^[ \t]*%%.*" 'doc-comment)
(add-syntax-rule 'matlab-mode "%.*" 'comment)
(add-syntax-rule 'matlab-mode "[.][.][.].*" 'comment)
(define-face 'doc-comment "bright-cyan" nil '("italic"))

(defconst matlab--block-keywords
  '("arguments" "classdef" "enumeration" "events" "for" "function" "if"
    "methods" "parfor" "properties" "spmd" "switch" "try" "while")
  "MATLAB statements that open an indented block.")
(defconst matlab-keywords
  (append matlab--block-keywords
          '("break" "case" "catch" "continue" "else" "elseif" "end"
            "global" "otherwise" "persistent" "return"))
  "MATLAB keywords and class block names offered for completion.")
(defconst matlab-constants '("true" "false" "Inf" "NaN" "pi" "eps" "i" "j")
  "Common MATLAB named values offered for completion.")
(put 'matlab-mode 'keywords (append matlab-keywords matlab-constants))
(add-syntax-rule 'matlab-mode (concat "\\b" (regexp-opt matlab-keywords) "\\b") 'keyword)
(add-syntax-rule 'matlab-mode (concat "\\b" (regexp-opt matlab-constants) "\\b") 'builtin)
(add-syntax-rule 'matlab-mode "\\b(?:0[xX][0-9a-fA-F]+|0[bB][01]+|[0-9]+(?:[.][0-9]*)?(?:[eE][+-]?[0-9]+)?)[ij]?\\b|[.][0-9]+(?:[eE][+-]?[0-9]+)?[ij]?\\b" 'builtin)
(add-syntax-rule 'matlab-mode "\\b([\\p{L}_][\\p{L}\\p{N}_]*)[ \t]*\\(" 'function 1)

(set-syntax-pairs 'matlab-mode "()[]{}")
;; A bare apostrophe may be a transpose. The grammar and the line indenter
;; recognize character vectors in context; the delimiter scanner leaves it
;; as punctuation.
(set-syntax-entry 'matlab-mode "'\\" 'punctuation)
(set-string-syntax 'matlab-mode '(("\"" "\"")))
(set-comment-syntax 'matlab-mode '(("%{" "%}") ("%")))
(put 'matlab-mode 'tab-width 4)
(put 'matlab-mode 'indent-function 'matlab-indent-line)
;; Its blocks are its indentation, for folding and `narrow-to-defun', and a
;; definition starts with function and ends with the end under it.
(put 'matlab-mode 'fold-method 'indentation)
(put 'matlab-mode 'defun-start "\\s*function\\b")
(put 'matlab-mode 'defun-end "\\s*end\\b")
(put 'matlab-mode 'electric-indent-chars '(")" "]" "}"))
(put 'matlab-mode 'lsp-server-default
     '("matlab-language-server" ("matlab-language-server" "--stdio")))

(defconst matlab--non-code
  (concat matlab--vector-start "(" matlab--character-vector
          ")|(\"(?:\"\"|[^\"])*\")|(%|[.][.][.])")
  "MATLAB character vectors, strings and the markers that end a code line.")

(defun matlab--code ()
  "Return the current MATLAB line with literals masked and comments removed."
  (beginning-of-line)
  (if (nth 3 (syntax-ppss))
      ""
    (let ((line (current-line)) (from 0) (code ""))
      (while (string-match matlab--non-code line from)
        (let ((literal (if (match-string 1 line) 1 2)))
          (if (match-string 3 line)
              (let ((marker (match-string 3 line)))
                (setq code (concat code (substring line from (match-beginning 3))
                                   (if (string= marker "%") "" marker))
                      from (length line)))
              (let ((start (match-beginning literal)) (end (match-end literal)))
                (setq code (concat code (substring line from start) "0"
                                   (make-string (- end start 1) " "))
                      from end)))))
      (concat code (substring line from)))))

(defun matlab--previous ()
  "Move to the previous nonblank MATLAB code line and return its trimmed code."
  (beginning-of-line)
  (let ((code ""))
    (while (and (string-empty-p code) (> (point) (point-min)))
      (backward-char)
      (setq code (prog-indent--trim (matlab--code))))
    code))

(defun matlab--opens-block-p (code)
  "Whether CODE opens a MATLAB block that extends past this line."
  (and (string-match-p (concat "^" (regexp-opt matlab--block-keywords) "\\b") code)
       (not (string-match-p "[;,][ \t]*end[ \t]*[;,]?$" code))))

(defun matlab--block-column (clause)
  "Return the matching block column for CLAUSE before point."
  (let ((depth 0) (code (matlab--previous)) (column nil))
    (while (and (null column) (not (string-empty-p code)))
      (cond
       ((string-match-p "^end[ \t]*[;,]?$" code) (setq depth (+ depth 1)))
       ((matlab--opens-block-p code)
        (cond
         ((> depth 0) (setq depth (- depth 1)))
         ((string= clause "end") (setq column (current-indentation)))
         ((and (member clause '("case" "otherwise")) (string-match-p "^switch\\b" code))
          (setq column (+ (current-indentation) (indent-width))))
         ((or (and (member clause '("else" "elseif")) (string-match-p "^if\\b" code))
              (and (string= clause "catch") (string-match-p "^try\\b" code)))
          (setq column (current-indentation))))))
      (unless column (setq code (matlab--previous))))
    column))

(defun matlab--under (open code)
  "Return the column inside the delimiter at OPEN for the line CODE."
  (goto-char open)
  (let ((base (current-indentation)))
    (if (string-match-p "^[)\\]}]" code)
        base
        (progn
          (beginning-of-line)
          (or (string-match-p "[^ \t]" (matlab--code) (+ 1 (- open (point))))
              (+ base (indent-width)))))))

(defun matlab-indent-line ()
  "Return the indentation of the current MATLAB block, matrix or continuation."
  (beginning-of-line)
  (let* ((column (current-indentation)) (state (syntax-ppss))
         (open (nth 4 state)) (code (prog-indent--trim (matlab--code)))
         (width (indent-width)))
    (cond
     ((or (nth 2 state) (nth 3 state)) column)
     (open (matlab--under open code))
     ((string-match "^(end[ \t]*[;,]?$|(else|elseif|case|otherwise|catch)\\b)" code)
      (or (matlab--block-column (or (match-string 2 code) "end")) column))
     (t
      (let* ((before (matlab--previous)) (base (current-indentation))
             (outside (nth 4 (syntax-ppss))))
        ;; A statement can close a matrix or argument list on another line.
        (when outside
          (goto-char outside)
          (setq before (prog-indent--trim (matlab--code))
                base (current-indentation)))
        (cond
         ((string-suffix-p "..." before)
          (let ((earlier (matlab--previous)))
            (while (string-suffix-p "..." earlier)
              (setq base (current-indentation) earlier (matlab--previous))))
          (+ base width))
         ((or (matlab--opens-block-p before)
              (string-match-p "^(else|elseif|case|otherwise|catch)\\b" before))
          (+ base width))
         ((string-empty-p before) 0)
         (t base)))))))

(add-auto-mode "\\.m$" 'matlab-mode)

(menu-bar-add '("MATLAB" "Comment Line") 'comment-line nil :mode 'matlab-mode)
(menu-bar-add '("MATLAB" "Comment Region") 'comment-region 'use-region-p :mode 'matlab-mode)
(menu-bar-add '("MATLAB" "Uncomment Region") 'uncomment-region 'use-region-p :mode 'matlab-mode)
(menu-bar-add '("MATLAB" "--server") nil nil :mode 'matlab-mode)
(menu-bar-add '("MATLAB" "Start Language Server") 'lsp-mode
              '(not (minor-mode-p 'lsp-mode)) :mode 'matlab-mode)

(log "matlab-mode loaded")
(provide 'matlab-mode)
