;;; zig-mode --- Zig source, ZON data and delimiter indentation.
;;;
;;; User manual: `languages', `indentation' and `lsp'.
;;; Design: `doc/architettura-editor.typ, <mod-linguaggi>`.

(require 'indent)

(make-mode 'zig-mode)
(put 'zig-mode 'imenu-generic-expression
     '((nil "^[ \\t]*(?:(?:pub|export|inline|extern|noinline)[ \\t]+)*(?:fn|const|var)[ \\t]+(\\w+)" 1)))
(put 'zig-mode 'imenu-body-start "^[ \\t]*\\{")

(add-syntax-region 'zig-mode "@?\"" "\"" 'string "\\\\.")
(add-syntax-rule 'zig-mode "\\\\\\\\.*" 'string)
(add-syntax-rule 'zig-mode "'(?:\\\\(?:x[0-9a-fA-F]{2}|u\\{[0-9a-fA-F]+\\}|.)|[^'\\\\])'" 'string)
(add-syntax-rule 'zig-mode "//[/!].*" 'doc-comment)
(add-syntax-rule 'zig-mode "//.*" 'comment)
(add-syntax-rule 'zig-mode "@[A-Za-z_][A-Za-z0-9_]*" 'builtin)
(define-face 'doc-comment "bright-cyan" nil '("italic"))

(defconst zig-keywords
  '("addrspace" "align" "allowzero" "and" "anyframe" "anytype" "asm" "async"
    "await" "break" "callconv" "catch" "comptime" "const" "continue" "defer"
    "else" "enum" "errdefer" "error" "export" "extern" "fn" "for" "if"
    "inline" "linksection" "noalias" "noinline" "nosuspend" "opaque" "or"
    "orelse" "packed" "pub" "resume" "return" "struct" "suspend" "switch"
    "test" "threadlocal" "try" "union" "unreachable" "usingnamespace"
    "var" "volatile" "while")
  "Zig keywords offered for completion.")
(defconst zig-constants '("true" "false" "null" "undefined")
  "Zig literal names offered for completion.")
(defconst zig-types
  '("bool" "void" "type" "noreturn" "anyopaque" "anyerror" "comptime_int"
    "comptime_float" "isize" "usize" "i8" "i16" "i32" "i64" "i128"
    "u8" "u16" "u32" "u64" "u128" "f16" "f32" "f64" "f80" "f128"
    "c_char" "c_short" "c_ushort" "c_int" "c_uint" "c_long" "c_ulong"
    "c_longlong" "c_ulonglong" "c_longdouble")
  "Common Zig primitive types offered for completion.")
(put 'zig-mode 'keywords (append zig-keywords (append zig-constants zig-types)))
(add-syntax-rule 'zig-mode (concat "\\b" (regexp-opt zig-keywords) "\\b") 'keyword)
(add-syntax-rule 'zig-mode (concat "\\b" (regexp-opt zig-constants) "\\b") 'builtin)
(add-syntax-rule 'zig-mode (concat "\\b(?:" (regexp-opt zig-types) "|[iu][0-9]+)\\b") 'type)
(add-syntax-rule 'zig-mode "\\b([A-Za-z_][A-Za-z0-9_]*)[ \t]*\\(" 'function 1)
(add-syntax-rule 'zig-mode "\\b(?:0x[0-9a-fA-F_]+(?:[.][0-9a-fA-F_]+)?(?:[pP][+-]?[0-9_]+)?|0o[0-7_]+|0b[01_]+|[0-9][0-9_]*(?:[.][0-9_]+)?(?:[eE][+-]?[0-9_]+)?)\\b" 'builtin)

(set-syntax-pairs 'zig-mode "()[]{}")
(set-char-quote 'zig-mode "'")
(set-string-syntax 'zig-mode '(("\\\\" "\n")))
(set-comment-syntax 'zig-mode '(("//")))
(put 'zig-mode 'tab-width 4)
(put 'zig-mode 'indent-function 'zig-indent-line)
(put 'zig-mode 'electric-indent-chars '("}" "]" ")"))
(put 'zig-mode 'electric-indent-keep-trailing-space t)
(put 'zig-mode 'lsp-server-default '("zls" ("zls")))

(defun zig-indent-line ()
  "Return the current line's indentation inside a Zig block or delimiter."
  (beginning-of-line)
  (let* ((state (syntax-ppss)) (open (nth 4 state))
         (code (prog-indent--trim (current-line))))
    (cond
     ((nth 2 state) (current-indentation))
     ((and open (string= (prog-indent--char open) "{"))
      (goto-char open)
      (+ (current-indentation) (if (string-prefix-p "}" code) 0 (indent-width))))
     (open (prog-indent--under open (string-match-p "^[)\\]]" code)))
     (t 0))))

;; ZON uses Zig's literal syntax and is handled by ZLS as Zig.
(add-auto-mode "\\.(zig|zon)$" 'zig-mode)

(menu-bar-add '("Zig" "Comment Line") 'comment-line nil :mode 'zig-mode)
(menu-bar-add '("Zig" "Comment Region") 'comment-region 'use-region-p :mode 'zig-mode)
(menu-bar-add '("Zig" "Uncomment Region") 'uncomment-region 'use-region-p :mode 'zig-mode)
(menu-bar-add '("Zig" "--server") nil nil :mode 'zig-mode)
(menu-bar-add '("Zig" "Start Language Server") 'lsp-mode
              '(not (minor-mode-p 'lsp-mode)) :mode 'zig-mode)

(log "zig-mode loaded")
(provide 'zig-mode)
