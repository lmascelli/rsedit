;;; markdown-mode --- Markdown headings, links, lists and code.
;;;
;;; User manual: `languages', `indentation' and `lsp'.
;;; Design: `doc/architettura-editor.typ, <mod-linguaggi>`.

(require 'indent)

(make-mode 'markdown-mode)
(put 'markdown-mode 'imenu-generic-expression
     '((nil "^#{1,6}[ \\t]+(.+?)\\s*$" 1)))

;; Group lengths six and above under the longest rule. The longest rule
;; comes first when several can open at the same column.
(dolist (marker '("`" "~"))
  (dolist (size '(6 5 4 3))
    (let ((fence (make-string size marker)))
      (add-syntax-region
       'markdown-mode
       (concat "^ {0,3}" fence marker "*" (if (string= marker "`") "[^`]*$" ".*$"))
       (concat "^ {0,3}" fence marker "*[ \t]*$") 'string))))

(add-syntax-region 'markdown-mode "<!--" "-->" 'comment)
(add-syntax-rule 'markdown-mode "\\\\[[:punct:]]" 'default)
(add-syntax-rule 'markdown-mode "^ {0,3}(?:#{1,6}(?:[ \t]+.*|$)|=+[ \t]*$|-+[ \t]*$)" 'type)
(add-syntax-rule 'markdown-mode "``[^`]*(?:`[^`]+)*``|`[^`]+`" 'string)
(add-syntax-rule 'markdown-mode "!?\\[[^]]*\\](?:\\([^)]*\\)|\\[[^]]*\\])" 'function)
(add-syntax-rule 'markdown-mode "^ {0,3}\\[[^]]+\\]:" 'function)
(add-syntax-rule 'markdown-mode "\\*\\*[^*]+\\*\\*|__[^_]+__|~~[^~]+~~" 'keyword)
(add-syntax-rule 'markdown-mode "\\*[^*]+\\*|\\b_[^_]+_\\b" 'keyword)
(add-syntax-rule 'markdown-mode "^[ \t]*(>|[-+*]|[0-9]{1,9}[.)])(?:[ \t]+|$)" 'builtin 1)

(set-syntax-pairs 'markdown-mode "()[]")
(set-syntax-entry 'markdown-mode "{}\"" 'punctuation)
(set-comment-syntax 'markdown-mode '(("<!--" "-->")))
(put 'markdown-mode 'tab-width 4)
(put 'markdown-mode 'indent-function 'markdown-indent-line)
;; Its blocks are its sections, for folding and `narrow-to-defun', which
;; narrows to the innermost one.
(put 'markdown-mode 'fold-method "#+ ")
(put 'markdown-mode 'defun-start "#+ ")
(put 'markdown-mode 'electric-indent-inhibit t)
(put 'markdown-mode 'electric-indent-keep-trailing-space t)
(put 'markdown-mode 'lsp-server-default '("marksman" ("marksman" "server")))

(defun markdown-indent-line ()
  "Keep written Markdown indentation, and continue a list item's body on a new line."
  (beginning-of-line)
  (let ((column (current-indentation)))
    (if (and (string-empty-p (prog-indent--trim (current-line)))
             (> (point) (point-min)))
        (progn
          (backward-char)
          (beginning-of-line)
          (if (string-match "^[ \t]*(?:[-+*]|[0-9]{1,9}[.)])[ \t]{1,4}\\S" (current-line))
              (progn (goto-char (+ (point) (- (match-end 0) 1))) (current-column))
              (current-indentation)))
        column)))

(add-auto-mode "\\.(md|markdown|mdown|mkd)$" 'markdown-mode)

(menu-bar-add '("Markdown" "Comment Region") 'comment-region 'use-region-p :mode 'markdown-mode)
(menu-bar-add '("Markdown" "Uncomment Region") 'uncomment-region 'use-region-p :mode 'markdown-mode)
(menu-bar-add '("Markdown" "--server") nil nil :mode 'markdown-mode)
(menu-bar-add '("Markdown" "Start Language Server") 'lsp-mode
              '(not (minor-mode-p 'lsp-mode)) :mode 'markdown-mode)

(log "markdown-mode loaded")
(provide 'markdown-mode)
