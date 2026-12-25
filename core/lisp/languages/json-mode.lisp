;;; json-mode --- JSON strings, object keys and delimiter indentation.
;;;
;;; User manual: `languages', `indentation' and `lsp'.
;;; Design: `doc/architettura-editor.typ, <mod-linguaggi>`.

(require 'indent)

(make-mode 'json-mode)
(put 'json-mode 'imenu-generic-expression
     '((nil "^[ \\t]*\"([^\"]+)\"[ \\t]*:" 1)))

;; JSON strings end on the same line. Match keys first so the colon can
;; distinguish them from string values, while escaping quotes in both.
(add-syntax-rule 'json-mode "(\"(?:\\\\.|[^\"\\\\])*\")[ \t]*:" 'variable 1)
(add-syntax-rule 'json-mode "\"(?:\\\\.|[^\"\\\\])*\"?" 'string)
(defconst json-constants '("true" "false" "null")
  "The literal names JSON offers for completion.")
(put 'json-mode 'keywords json-constants)
(add-syntax-rule 'json-mode (concat "\\b" (regexp-opt json-constants) "\\b") 'builtin)
(add-syntax-rule 'json-mode "-?\\b(?:0|[1-9][0-9]*)(?:[.][0-9]+)?(?:[eE][+-]?[0-9]+)?\\b" 'builtin)

(set-syntax-pairs 'json-mode "[]{}")
(set-syntax-entry 'json-mode "()" 'punctuation)
(put 'json-mode 'tab-width 2)
(put 'json-mode 'indent-function 'json-indent-line)
(put 'json-mode 'electric-indent-chars '("]" "}"))
(put 'json-mode 'lsp-server-default
     '("vscode-json-language-server" ("vscode-json-language-server" "--stdio")))

(defun json-indent-line ()
  "Return the indentation of the current line inside its JSON array or object."
  (beginning-of-line)
  (let* ((state (syntax-ppss)) (open (nth 4 state)))
    (cond
     ((nth 2 state) (current-indentation))
     (open
      (let ((closing (string-match-p "^[ \t]*[\\]}]" (current-line))))
        (goto-char open)
        (+ (current-indentation) (if closing 0 (indent-width)))))
     (t 0))))

(add-auto-mode "\\.(json|geojson)$" 'json-mode)

(menu-bar-add '("JSON" "Start Language Server") 'lsp-mode
              '(not (minor-mode-p 'lsp-mode)) :mode 'json-mode)

(log "json-mode loaded")
(provide 'json-mode)
