;;; studio-light --- Studio workbench for rsedit
;;; (FACE FOREGROUND BACKGROUND ATTRIBUTES)

(put 'studio-light-theme 'faces
     '(;; Editor
       (default                 "#242424" "#ffffff" nil)
       (region                  nil       "#add6ff" nil)
       (hl-line                 nil       "#f1f3f5" nil)
       (minibuffer-prompt       "#005fb8" nil       ("bold"))
       (fill-column-indicator   "#d4d4d4" nil       nil)
       (truncation-indicator    "#666666" nil       nil)

       ;; Gutter, status line and tabs
       (line-number             "#646e78" nil       nil)
       (line-number-current     "#202020" nil       nil)
       (mode-line               "#ffffff" "#006fba" nil)
       (mode-line-inactive      "#454545" "#e5e5e5" nil)
       (mode-line-buffer        "#ffffff" nil       ("bold"))
       (mode-line-mode          "#ffffff" nil       nil)
       (mode-line-position      "#ffffff" nil       nil)
       (mode-line-project       "#ffffff" nil       nil)
       (mode-line-findings      "#ffffff" nil       nil)
       (window-separator        "#c8c8c8" nil       nil)
       (tab-bar                 "#505050" "#f3f3f3" nil)
       (tab-bar-tab             "#202020" "#ffffff" ("bold"))
       (tab-bar-tab-inactive    "#555555" "#ececec" nil)

       ;; Menus
       (menu                    "#333333" "#f3f3f3" nil)
       (menu-selected           "#ffffff" "#0060a8" nil)
       (menu-disabled           "#696969" "#f3f3f3" nil)

       ;; Syntax
       (keyword                 "#0000ff" nil       nil)
       (type                    "#006f68" nil       nil)
       (function                "#795e26" nil       nil)
       (builtin                 "#812b91" nil       nil)
       (string                  "#a31515" nil       nil)
       (comment                 "#008000" nil       nil)
       (doc-comment             "#008000" nil       nil)
       (attribute               "#001080" nil       nil)
       (preprocessor            "#af00db" nil       nil)
       (error                   "#bf1616" nil       ("bold"))

       ;; Search, diagnostics and previews
       (replace-match           "#282000" "#ffcf66" nil)
       (lazy-highlight          nil       "#ffedb5" nil)
       (isearch-current         "#282000" "#ffcf66" ("bold"))
       (show-paren-match        nil       "#d8edd6" ("bold"))
       (show-paren-mismatch     "#ffffff" "#bf2626" ("bold"))
       (trailing-whitespace     nil       "#ffd6d6" nil)
       (results-here            nil       "#d6ebff" nil)
       (results-target          nil       "#f1f3f5" nil)
       (finding-error           "#bf1616" nil       ("underline"))
       (finding-error-sign      "#bf1616" nil       ("bold"))
       (finding-warning         "#865800" nil       ("underline"))
       (finding-warning-sign    "#865800" nil       ("bold"))
       (finding-info            "#005fb8" nil       ("underline"))
       (finding-info-sign       "#005fb8" nil       ("bold"))
       (finding-hint            "#646e78" nil       ("underline"))
       (finding-hint-sign       "#646e78" nil       ("bold"))
       (preview                 "#666666" nil       ("italic"))
       (completion-match        "#005fb8" nil       ("bold"))
       (completion-annotation   "#666666" nil       nil)
       (manpage-bold            "#795e26" nil       ("bold"))
       (manpage-underline       "#006f68" nil       ("underline"))

       ;; Diffs: lines added and removed, the words changed in them, the headers
       (diff-added              "#008000" nil       nil)
       (diff-removed            "#bf1616" nil       nil)
       (diff-changed            "#865800" nil       nil)
       (diff-refine-added       "#ffffff" "#008000" nil)
       (diff-refine-removed     "#ffffff" "#bf1616" nil)
       (diff-header             "#646e78" nil       nil)
       (diff-file-header        "#242424" nil       ("bold"))
       (diff-hunk-header        "#006f68" nil       nil)
       (diff-function           "#005fb8" nil       nil)

       ;; Two texts side by side: a tint of the page under the lines that differ,
       ;; a stronger one under their words
       (compare-removed         nil       "#f5dada" nil)
       (compare-added           nil       "#d6ebd6" nil)
       (compare-removed-word    nil       "#e8abab" nil)
       (compare-added-word      nil       "#a3d1a3" nil)
       (compare-filler          "#a2a8ae" nil       nil)

       ;; A repository: titles, the branch, the one it follows, hashes
       (git-section             "#242424" nil       ("bold"))
       (git-branch              "#006f68" nil       ("bold"))
       (git-remote              "#008000" nil       nil)
       (git-hash                "#865800" nil       nil)
       (git-commit-long         "#865800" nil       ("underline"))

       ;; The history of a repository: tags, and when and by whom a commit was made
       (git-tag                 "#865800" nil       ("bold"))
       (git-date                "#646e78" nil       nil)
       (git-author              "#005fb8" nil       nil)

       ;; The heading over the lines a commit has written
       (git-blame               "#5c656e" "#d6e5f4" nil)

       ;; A conflict: the lines around its two versions, a tint of the page under each
       ;; and a stronger one under their words, and what was there before them
       (conflict-mark           "#242424" "#caced1" ("bold"))
       (conflict-upper          nil       "#d6e5f4" nil)
       (conflict-lower          nil       "#ece4d6" nil)
       (conflict-base           nil       "#eceeef" nil)
       (conflict-upper-word     nil       "#a3c5e5" nil)
       (conflict-lower-word     nil       "#d3c3a3" nil)))
