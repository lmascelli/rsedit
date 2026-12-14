;;; cc-mode --- colouring and indentation for C and C++ source.
;;;
;;; c-mode is for the files whose names end in .c and .h, cpp-mode for .cpp,
;;; .hpp, .cc, .hh, .cxx, .hxx, .c++, .h++, .C, .H, .ipp, .tpp, .ixx and
;;; .cppm. User manual: the `modes' page, and `indentation' for how they
;;; indent.
;;; Design: `doc/architettura-editor.typ, <mod-linguaggi>`.

(require 'commands)
(require 'indent)

(make-mode 'c-mode)
(put 'c-mode 'imenu-generic-expression
     '((nil "^[ \\t]*(?:(?:[a-zA-Z_]\\w*(?:::\\w+)*(?:<[^;{}()]+>)?[ \\t*&]+)+)([~\\w:]+)[ \\t]*\\([^;{}]*\\)[ \\t]*(?:const[ \\t]*)?(?:noexcept[ \\t]*)?(?:\\{|$)" 1)
       (nil "^[ \\t]*(?:class|struct|union|enum|namespace)[ \\t]+(\\w+)[ \\t]*(?:[:{]|$)" 1)))
(put 'c-mode 'imenu-body-start "^[ \\t]*\\{")
(make-mode 'cpp-mode)
(put 'cpp-mode 'imenu-generic-expression (get 'c-mode 'imenu-generic-expression))
(put 'cpp-mode 'imenu-body-start (get 'c-mode 'imenu-body-start))

(put 'cpp-mode 'raw-string-styles nil)
;; The template line and the attributes above a definition go with it, for
;; `narrow-to-defun'.
(put 'cpp-mode 'defun-prefix "\\s*(template\\b|\\[\\[)")

(defconst c-keywords
  '("auto" "break" "case" "const" "continue" "default" "do" "else" "enum"
    "extern" "for" "goto" "if" "inline" "register" "restrict" "return"
    "sizeof" "static" "struct" "switch" "typedef" "union" "volatile" "while"
    "_Alignas" "_Alignof" "_Atomic" "_Generic" "_Noreturn" "_Static_assert"
    "_Thread_local" "alignas" "alignof" "constexpr" "static_assert"
    "thread_local" "typeof" "typeof_unqual")
  "C keywords, including the C11 and C23 additions.")

(defconst cpp-keywords
  (append (let ((shared nil))
            (dolist (word c-keywords)
              (unless (member word '("restrict" "_Alignas" "_Alignof" "_Atomic" "_Generic"
                                     "_Noreturn" "_Static_assert" "_Thread_local" "typeof" "typeof_unqual"))
                (setq shared (append shared (list word)))))
            shared)
    '("and" "and_eq" "asm" "bitand" "bitor" "catch" "class" "co_await"
      "co_return" "co_yield" "compl" "concept" "const_cast" "consteval"
      "constinit" "decltype" "delete" "dynamic_cast" "explicit" "export"
      "friend" "mutable" "namespace" "new" "noexcept" "not" "not_eq"
      "operator" "or" "or_eq" "private" "protected" "public"
      "reinterpret_cast" "requires" "static_cast" "template" "this" "throw"
      "try" "typeid" "typename" "using" "virtual" "xor" "xor_eq"))
  "C-family keywords plus C++ casts, alternative operators and modern keywords.")

(defconst c-constants '("true" "false" "NULL" "nullptr" "stdin" "stdout" "stderr")
  "Named values offered by the C-family modes.")

(defconst cpp-constants c-constants
  "Named values offered in C++ buffers.")

(defconst c-types
  '("void" "bool" "char" "short" "int" "long" "float" "double" "signed"
    "unsigned" "_Bool" "_Complex" "_Imaginary" "size_t" "ssize_t"
    "intptr_t" "uintptr_t" "ptrdiff_t" "int8_t" "int16_t" "int32_t" "int64_t"
    "uint8_t" "uint16_t" "uint32_t" "uint64_t" "wchar_t" "char16_t" "char32_t")
  "C primitive types and common standard-library typedefs.")

(defconst cpp-types
  (append (let ((shared nil))
            (dolist (word c-types)
              (unless (member word '("_Bool" "_Complex" "_Imaginary"))
                (setq shared (append shared (list word)))))
            shared)
          '("char8_t"))
  "Primitive and standard types offered in C++ buffers.")

(dolist (mode '(c-mode cpp-mode))
  (add-syntax-region mode "/\\*" "\\*/" 'comment nil nil)
  (add-syntax-rule mode "(?:u8|u|U|L)?'(\\\\.|[^'\\\\])+'" 'string)
  (add-syntax-region mode "\"" "\"" 'string "\\\\.")
  (add-syntax-rule mode "///.*|//!.*" 'doc-comment)
  (add-syntax-rule mode "//.*" 'comment)
  (add-syntax-rule mode "^[ \t]*#[ \t]*[A-Za-z_]+" 'preprocessor)
  (let ((words (if (eq mode 'c-mode) c-keywords cpp-keywords))
        (types (if (eq mode 'c-mode) c-types cpp-types)))
    (put mode 'keywords (append words (append c-constants types)))
    (add-syntax-rule mode (concat "\\b" (regexp-opt words) "\\b") 'keyword)
    (add-syntax-rule mode (concat "\\b" (regexp-opt c-constants) "\\b") 'builtin)
    (add-syntax-rule mode (concat "\\b" (regexp-opt types) "\\b") 'type))
  (add-syntax-rule mode "\\b[A-Za-z_][A-Za-z0-9_]*_t\\b" 'type)
  (add-syntax-rule mode "\\b[A-Z][A-Z0-9_]*\\b" 'builtin)
  (add-syntax-rule mode "\\b[A-Z][A-Za-z0-9_]*\\b" 'type)
  (add-syntax-rule mode "\\b([A-Za-z_][A-Za-z0-9_]*)[ \t]*\\(" 'function 1)
  (add-syntax-rule mode "\\b(?:0[xX][0-9a-fA-F']+(?:\\.[0-9a-fA-F']*)?(?:[pP][+-]?[0-9']+)?|0[bB][01']+|[0-9][0-9']*(?:\\.[0-9']*)?(?:[eE][+-]?[0-9']+)?)(?:[uUlLfFzZ]*|_[A-Za-z_][A-Za-z0-9_]*)\\b|\\.[0-9][0-9']*(?:[eE][+-]?[0-9']+)?[fFlL]?\\b" 'builtin)
  (set-syntax-pairs mode "()[]{}")
  (set-char-quote mode "'")
  (set-comment-syntax mode '(("//") ("/*" "*/" nil)))
  (put mode 'indent-char-literals t)
  (put mode 'tab-width 4)
  (put mode 'indent-function 'cc-indent-line)
  ;; A brace typed first on its line puts it in its place at once.
  (put mode 'electric-indent-chars '("{" "}")))

(add-syntax-rule 'cpp-mode "\\[\\[[^]]*\\]\\]" 'attribute)

(define-face 'doc-comment "bright-cyan" nil '("italic"))
(define-face 'attribute "bright-yellow" nil)
(define-face 'preprocessor "bright-magenta" nil)

(defun cpp-add-raw-string-delimiter (delimiter)
  "Make R\"DELIMITER(...)DELIMITER\" a raw string in C++, with or without u8, u,
U or L before it, for the colouring and for the brackets alike. DELIMITER is
at most 16 characters, none a space, a parenthesis or a backslash."
  ;; One delimiter at a time, to both lexicons: a regexp cannot use a tag
  ;; captured at the opener as a backreference at the closer.
  (when (or (> (length delimiter) 16) (string-match-p "[ ()\\\\\t\r\n]" delimiter))
    (error "A C++ raw-string delimiter must have at most 16 non-space characters, excluding () and backslash"))
  (let ((styles (get 'cpp-mode 'raw-string-styles)))
    (dolist (prefix '("" "u8" "u" "U" "L"))
      (let* ((open (concat prefix "R\"" delimiter "("))
             (close (concat ")" delimiter "\"")))
        (unless (member (list open close) styles)
          (add-syntax-region 'cpp-mode (regexp-opt (list open)) (regexp-opt (list close)) 'string)
          (setq styles (append styles (list (list open close)))))))
    (put 'cpp-mode 'raw-string-styles styles)
    (set-string-syntax 'cpp-mode styles))
  t)

(dolist (tag '("" "raw" "tag" "json" "xml" "sql" "glsl"))
  (cpp-add-raw-string-delimiter tag))

(defun cc--switch-brace-p (open)
  "Return t if the brace at OPEN starts a switch body."
  (goto-char open)
  (beginning-of-line)
  (let ((code (prog-indent--trim (prog-indent--code))))
    (when (string= code "{")
      (let ((previous (prog-indent--previous)))
        (when previous
          (setq code (nth 2 previous))
          (let ((outer (nth 4 (syntax-ppss (nth 0 previous)))))
            (while (and outer (string= (prog-indent--char outer) "("))
              (goto-char outer)
              (beginning-of-line)
              (setq code (prog-indent--trim (prog-indent--code))
                    outer (nth 4 (syntax-ppss))))))))
    (string-match-p "\\bswitch\\b" code)))

(defun cc--case-before (open start)
  "Return t if START follows a case label directly inside the brace at OPEN."
  (goto-char start)
  (let ((line (prog-indent--previous)) (found nil))
    (while (and line (> (nth 0 line) open) (not found))
      (when (and (equal (nth 4 (syntax-ppss (nth 0 line))) open)
                 (string-match-p "^(case\\b.*|default)[ \t]*:" (nth 2 line)))
        (setq found t))
      (unless found (setq line (prog-indent--previous))))
    found))

(defun cc--control-column (start open)
  "Return the nearest unbraced if header's column before START within OPEN."
  (goto-char start)
  (let ((line (prog-indent--previous)) (column nil))
    (while (and line (null column) (or (null open) (> (nth 0 line) open)))
      (when (and (equal (nth 4 (syntax-ppss (nth 0 line))) open)
                 (string-match-p "^(if|else[ \t]+if)\\b" (nth 2 line)))
        (setq column (nth 1 line)))
      (unless column (setq line (prog-indent--previous))))
    column))

(defun cc--without-decltype (text)
  "Return TEXT with what is inside each decltype(...) in it taken out, nested
parentheses included, leaving the word: a type that holds one is a type all
the same."
  (let ((out "") (rest text))
    (while (string-match "\\bdecltype[ \\t]*\\(" rest)
      (let ((start (match-beginning 0))
            (at (match-end 0))
            (depth 1)
            (size (length rest)))
        ;; To the parenthesis that closes the one decltype opened.
        (while (and (> depth 0) (< at size))
          (let ((c (substring rest at (+ at 1))))
            (cond ((string= c "(") (setq depth (+ depth 1)))
                  ((string= c ")") (setq depth (- depth 1)))))
          (setq at (+ at 1)))
        (setq out (concat out (substring rest 0 start) "decltype"))
        (setq rest (substring rest at))))
    (concat out rest)))

(defun cc--cpp-brace-init-p (before)
  "Return t if BEFORE, the code a brace follows in C++, names what the brace
initializes -- Foo f{, std::vector<int> v{, std::pair<int, int>{ -- rather
than heading a block, as class Widget {, namespace ns {, void f() const {,
auto f() -> int {, -> std::decay_t<decltype(t)> {, a lambda's [] -> int {, a
requires clause and else { do, though they also end in a name."
  (and (eq (major-mode) 'cpp-mode)
       (string-match-p "([A-Za-z0-9_]|>)$" before)
       ;; A class's head: the keyword, its name, final, its bases.
       (not (string-match-p
             "\\b(struct|class|union)([ \t]+[A-Za-z_][A-Za-z0-9_:<>]*)?([ \t]+final)?[ \t]*(:.*)?$"
             before))
       ;; namespace a::b {, extern "C" {, whose string reads as a name here,
       ;; and a requires clause or expression: f(T x) requires C<T> {,
       ;; requires {.
       (not (string-match-p "\\b(namespace|extern|requires)\\b" before))
       ;; else {, do {, try {, and a function's qualifiers before its body.
       (not (string-match-p
             "\\b(else|do|try|const|noexcept|override|final|mutable|volatile)$"
             before))
       ;; A trailing return type, a function's or a lambda's, with or without
       ;; its parameters: auto f() -> int {, [] -> int {,
       ;; [x] mutable -> std::vector<T> {, -> std::decay_t<decltype(t)> {.
       ;; Nothing but a type after the arrow; a member, as in a->b + Foo{, is
       ;; followed by more.
       (not (string-match-p "->[ \\t]*[A-Za-z0-9_:<>,*& \\t]*$"
                            (cc--without-decltype before)))))

(defun cc--brace-list-p (open)
  "Return t if the brace at OPEN opens a list of values -- an enum's
enumerators, an initializer's elements, C++'s Foo f{ -- where a comma ends an
item rather than going on with a statement."
  (goto-char open)
  (beginning-of-line)
  (let* ((line-start (point))
         (code (prog-indent--code))
         (before (prog-indent--trim (substring code 0 (- open line-start)))))
    ;; A brace alone on its line: what it follows is the line above.
    (when (string= before "")
      (let ((previous (prog-indent--previous)))
        (setq before (if previous (nth 2 previous) ""))))
    (if (or (string-match-p "\\benum\\b" before)
            ;; = { an initializer, , { and { { an element of one, ( { and
            ;; [ { a compound literal, return { a value in C++.
            (string-match-p "(=|,|\\{|\\(|\\[|\\breturn)$" before)
            (cc--cpp-brace-init-p before))
        t
        nil)))

(defun cc-indent-line ()
  "Return the column the line point is on should start at, in C or C++."
  (beginning-of-line)
  (let* ((start (point)) (existing (current-indentation)) (state (syntax-ppss))
         (code (prog-indent--trim (prog-indent--code))) (open (nth 4 state))
         (previous (progn (goto-char start) (prog-indent--previous)))
         (before (if previous (nth 2 previous) ""))
         (header before) (header-column (if previous (nth 1 previous) 0))
         (width (indent-width)))
    (when previous
      (let ((outer (nth 4 (syntax-ppss (nth 0 previous)))))
        (while (and outer (member (prog-indent--char outer) '("(" "[")))
          (goto-char outer)
          (setq header-column (current-indentation))
          (beginning-of-line)
          (setq header (prog-indent--trim (prog-indent--code))
                outer (nth 4 (syntax-ppss))))))
    (cond
     ((nth 2 state) existing)
     ((nth 3 state)
      (goto-char start)
      (setq code (prog-indent--trim (current-line)))
      (goto-char (nth 3 state))
      (if (string-match-p "^\\*" code) (+ (current-column) 1) existing))
     ((string-prefix-p "#" code) 0)
     ((and previous (string-match-p "^#.*\\\\[ \t]*$" before)) width)
     ((and open (member (prog-indent--char open) '("(" "[")))
      (prog-indent--under open (string-match-p "^[)\\]]" code)))
     (t
      (let* ((base (if open (progn (goto-char open) (current-indentation)) 0))
             (body (+ base (if open width 0)))
             (case-body (and open (cc--switch-brace-p open) (cc--case-before open start))))
        (cond
         ((string-prefix-p "}" code) base)
         ((and (eq (major-mode) 'cpp-mode) (string-match-p "^(public|protected|private)[ \t]*:" code)) base)
         ((string-match-p "^(case\\b.*|default)[ \t]*:" code) body)
         ((string-match-p "^else\\b" code) (or (cc--control-column start open) body))
         ((string-match-p "^[A-Za-z_][A-Za-z0-9_]*[ \t]*:[ \t]*$" code) base)
         ((and previous (not (string-match-p "[;{}][ \t]*$" before))
               (string-match-p "^(if|for|while|else|do)\\b" header))
          (+ header-column (if (string-prefix-p "{" code) 0 width)))
         ;; A line the one above did not finish goes one level further; but
         ;; in a list of values a comma finishes an item, and the next one
         ;; lines up with it.
         ((and previous (string-match-p "[=,+*/&|?\\\\-][ \t]*$" before)
               (not (and open
                         (string-match-p ",[ \t]*$" before)
                         (cc--brace-list-p open))))
          (+ body width))
         (t (+ body (if case-body width 0)))))))))

(add-auto-mode "\\.(c|h)$" 'c-mode)
(add-auto-mode "\\.(cpp|hpp|cc|hh|cxx|hxx|c\\+\\+|h\\+\\+|C|H|ipp|tpp|ixx|cppm)$" 'cpp-mode)

;; The C and C++ menus, on the bar of their buffers: a build at the
;; project's root, and the comments. The `menus' page.
(menu-bar-add '("C" "Make") '(project-compile-command "make") nil :mode 'c-mode)
(menu-bar-add '("C" "CMake Build") '(project-compile-command "cmake --build build")
              nil :mode 'c-mode)
(menu-bar-add '("C" "Build...") 'project-compile nil :mode 'c-mode)
(menu-bar-add '("C" "--comment") nil nil :mode 'c-mode)
(menu-bar-add '("C" "Comment Line") 'comment-line nil :mode 'c-mode)
(menu-bar-add '("C" "Comment Region") 'comment-region 'use-region-p :mode 'c-mode)
(menu-bar-add '("C" "Uncomment Region") 'uncomment-region 'use-region-p
              :mode 'c-mode)
(menu-bar-add '("C" "--server") nil nil :mode 'c-mode)
(menu-bar-add '("C" "Start Language Server") 'lsp-mode
              '(not (minor-mode-p 'lsp-mode)) :mode 'c-mode)
(menu-bar-add '("C++" "Make") '(project-compile-command "make") nil :mode 'cpp-mode)
(menu-bar-add '("C++" "CMake Build") '(project-compile-command "cmake --build build")
              nil :mode 'cpp-mode)
(menu-bar-add '("C++" "Build...") 'project-compile nil :mode 'cpp-mode)
(menu-bar-add '("C++" "--comment") nil nil :mode 'cpp-mode)
(menu-bar-add '("C++" "Comment Line") 'comment-line nil :mode 'cpp-mode)
(menu-bar-add '("C++" "Comment Region") 'comment-region 'use-region-p :mode 'cpp-mode)
(menu-bar-add '("C++" "Uncomment Region") 'uncomment-region 'use-region-p
              :mode 'cpp-mode)
(menu-bar-add '("C++" "--server") nil nil :mode 'cpp-mode)
(menu-bar-add '("C++" "Start Language Server") 'lsp-mode
              '(not (minor-mode-p 'lsp-mode)) :mode 'cpp-mode)

(log "cc-mode loaded")
(provide 'cc-mode)
