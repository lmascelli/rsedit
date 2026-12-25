;;; yaml-mode --- YAML mappings, scalars and indentation.
;;;
;;; User manual: `languages', `indentation' and `lsp'.
;;; Design: `doc/architettura-editor.typ, <mod-linguaggi>`.

(require 'indent)

(make-mode 'yaml-mode)
(put 'yaml-mode 'imenu-generic-expression
     '((nil "^[ \\t]*([\\w.-]+):(?:[ \\t]|$)" 1)))

(add-syntax-region 'yaml-mode "\"" "\"" 'string "\\\\.")
(add-syntax-region 'yaml-mode "(?:^|[ \t,:\\[{])'" "'" 'string "''")
(add-syntax-rule 'yaml-mode "(?:^|[ \t])(#.*)" 'comment 1)
(add-syntax-rule 'yaml-mode "^(?:---|[.][.][.])(?:[ \t]|$)" 'preprocessor)
(add-syntax-rule 'yaml-mode "^%[A-Za-z]+\\b" 'preprocessor)
(add-syntax-rule 'yaml-mode "(?:^[ \t]*(?:-[ \t]+)?|[,\\{][ \t]*)([\\p{L}\\p{N}_][\\p{L}\\p{N}_. -]*?)[ \t]*:" 'variable 1)
(add-syntax-rule 'yaml-mode "\\B([&*!][^ \t,\\[\\]{}]+|!)(?:[ \t,\\]}]|$)" 'attribute 1)
(add-syntax-rule 'yaml-mode "\\B([|>](?:[1-9][+-]?|[+-][1-9]?)?)(?:[ \t]|$)" 'string 1)

(defconst yaml-constants '("true" "false" "null" ".inf" ".nan" "~")
  "YAML core schema literal names offered for completion.")
(put 'yaml-mode 'keywords yaml-constants)
(add-syntax-rule 'yaml-mode "\\b(?:true|True|TRUE|false|False|FALSE|null|Null|NULL)\\b|[+-]?[.](?:inf|Inf|INF)\\b|[.](?:nan|NaN|NAN)\\b" 'builtin)
(add-syntax-rule 'yaml-mode "[+-]?\\b(?:0x[0-9a-fA-F]+|0o[0-7]+|[0-9]+(?:[.][0-9]*)?(?:[eE][+-]?[0-9]+)?)\\b" 'builtin)

(set-syntax-pairs 'yaml-mode "[]{}")
(set-syntax-entry 'yaml-mode "()" 'punctuation)
(set-string-syntax 'yaml-mode '(("'" "'")))
(set-comment-syntax 'yaml-mode '(("#")))
(put 'yaml-mode 'tab-width 2)
(put 'yaml-mode 'indent-function 'yaml-indent-line)
;; Its blocks are its indentation, for folding and `narrow-to-defun'.
(put 'yaml-mode 'fold-method 'indentation)
(put 'yaml-mode 'electric-indent-inhibit t)
(put 'yaml-mode 'electric-indent-keep-trailing-space t)
(put 'yaml-mode 'lsp-server-default '("yaml-language-server" ("yaml-language-server" "--stdio")))

(defun yaml--after-line (code base)
  "Suggest a new YAML indentation column after CODE at column BASE."
  (let* ((item (if (string-match "^-[ \t]+\\S" code) (- (match-end 0) 1) 0))
         (code (substring code item)))
    (cond
     ;; A mapping value or sequence item with a block scalar.
     ((string-match "(?:^|:[ \t]+)[|>](?:([1-9])[+-]?|[+-]([1-9])?)?$" code)
      (let ((digit (or (match-string 1 code) (match-string 2 code)))
            (key (not (string-match-p "^[|>]" code))))
        (+ base (if key item 0) (if digit (string-to-number digit) (indent-width)))))
     ((string-match-p "^-$|:$" code) (+ base item (indent-width)))
     ((string-match-p ":[ \t]+" code) (+ base item))
     (t base))))

(defun yaml-indent-line ()
  "Keep written YAML block indentation and suggest a column for a new line."
  (beginning-of-line)
  (let* ((column (current-indentation)) (state (syntax-ppss))
         (open (nth 4 state)) (line (current-line))
         (blank (string-empty-p (prog-indent--trim line)))
         (closing (string-match-p "^[ \t]*[\\]}]" line)))
    (cond
     ((or (nth 2 state) (> column 0)) column)
     ((and open (or blank closing)) (prog-indent--under open closing))
     ((not blank) column)
     ((> (point) (point-min))
      (backward-char)
      (yaml--after-line (prog-indent--trim (prog-indent--code)) (current-indentation)))
     (t column))))

(add-auto-mode "\\.ya?ml$" 'yaml-mode)

(menu-bar-add '("YAML" "Comment Line") 'comment-line nil :mode 'yaml-mode)
(menu-bar-add '("YAML" "Comment Region") 'comment-region 'use-region-p :mode 'yaml-mode)
(menu-bar-add '("YAML" "Uncomment Region") 'uncomment-region 'use-region-p :mode 'yaml-mode)
(menu-bar-add '("YAML" "--server") nil nil :mode 'yaml-mode)
(menu-bar-add '("YAML" "Start Language Server") 'lsp-mode
              '(not (minor-mode-p 'lsp-mode)) :mode 'yaml-mode)

(log "yaml-mode loaded")
(provide 'yaml-mode)
