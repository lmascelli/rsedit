;;; studio-dark --- Studio workbench for rsedit
;;; (FACE FOREGROUND BACKGROUND ATTRIBUTES)

(put 'studio-dark-theme 'faces
     '(;; Editor
       (default                 "#d4d4d4" "#1e1e1e" nil)
       (region                  nil       "#264f78" nil)
       (hl-line                 nil       "#2a2d2e" nil)
       (minibuffer-prompt       "#3794ff" nil       ("bold"))
       (fill-column-indicator   "#404040" nil       nil)
       (truncation-indicator    "#858585" nil       nil)

       ;; Gutter, status line and tabs
       (line-number             "#929aa5" nil       nil)
       (line-number-current     "#cccccc" nil       nil)
       (mode-line               "#ffffff" "#007acc" nil)
       (mode-line-inactive      "#cccccc" "#3c3c3c" nil)
       (mode-line-buffer        "#ffffff" nil       ("bold"))
       (mode-line-mode          "#ffffff" nil       nil)
       (mode-line-position      "#ffffff" nil       nil)
       (mode-line-project       "#ffffff" nil       nil)
       (mode-line-findings      "#ffffff" nil       nil)
       (window-separator        "#444444" nil       nil)
       (tab-bar                 "#969696" "#252526" nil)
       (tab-bar-tab             "#ffffff" "#1e1e1e" ("bold"))
       (tab-bar-tab-inactive    "#969696" "#2d2d2d" nil)

       ;; Menus
       (menu                    "#cccccc" "#252526" nil)
       (menu-selected           "#ffffff" "#04395e" nil)
       (menu-disabled           "#929aa5" "#252526" nil)

       ;; Syntax
       (keyword                 "#569cd6" nil       nil)
       (type                    "#4ec9b0" nil       nil)
       (function                "#dcdcaa" nil       nil)
       (builtin                 "#c586c0" nil       nil)
       (string                  "#ce9178" nil       nil)
       (comment                 "#6a9955" nil       nil)
       (doc-comment             "#6a9955" nil       nil)
       (attribute               "#9cdcfe" nil       nil)
       (preprocessor            "#c586c0" nil       nil)
       (error                   "#f14c4c" nil       ("bold"))

       ;; Search, diagnostics and previews
       (replace-match           "#ffffff" "#9e6a03" nil)
       (lazy-highlight          nil       "#623315" nil)
       (isearch-current         "#ffffff" "#9e6a03" ("bold"))
       (show-paren-match        nil       "#3a3d41" ("bold"))
       (show-paren-mismatch     "#ffffff" "#bf2626" ("bold"))
       (trailing-whitespace     nil       "#5a1d1d" nil)
       (results-here            nil       "#04395e" nil)
       (results-target          nil       "#2a2d2e" nil)
       (finding-error           "#f14c4c" nil       ("underline"))
       (finding-error-sign      "#f14c4c" nil       ("bold"))
       (finding-warning         "#cca700" nil       ("underline"))
       (finding-warning-sign    "#cca700" nil       ("bold"))
       (finding-info            "#3794ff" nil       ("underline"))
       (finding-info-sign       "#3794ff" nil       ("bold"))
       (finding-hint            "#929aa5" nil       ("underline"))
       (finding-hint-sign       "#929aa5" nil       ("bold"))
       (preview                 "#858585" nil       ("italic"))
       (completion-match        "#18a3ff" nil       ("bold"))
       (completion-annotation   "#858585" nil       nil)
       (manpage-bold            "#dcdcaa" nil       ("bold"))
       (manpage-underline       "#4ec9b0" nil       ("underline"))

       ;; Diffs: lines added and removed, the words changed in them, the headers
       (diff-added              "#73c991" nil       nil)
       (diff-removed            "#f14c4c" nil       nil)
       (diff-changed            "#cca700" nil       nil)
       (diff-refine-added       "#1e1e1e" "#73c991" nil)
       (diff-refine-removed     "#1e1e1e" "#f14c4c" nil)
       (diff-header             "#929aa5" nil       nil)
       (diff-file-header        "#d4d4d4" nil       ("bold"))
       (diff-hunk-header        "#4ec9b0" nil       nil)
       (diff-function           "#569cd6" nil       nil)

       ;; Two texts side by side: a tint of the page under the lines that differ,
       ;; a stronger one under their words
       (compare-removed         nil       "#402525" nil)
       (compare-added           nil       "#2c3930" nil)
       (compare-removed-word    nil       "#6a2f2f" nil)
       (compare-added-word      nil       "#3d5c47" nil)
       (compare-filler          "#64686f" nil       nil)

       ;; A repository: titles, the branch, the one it follows, hashes
       (git-section             "#d4d4d4" nil       ("bold"))
       (git-branch              "#4ec9b0" nil       ("bold"))
       (git-remote              "#73c991" nil       nil)
       (git-hash                "#cca700" nil       nil)
       (git-commit-long         "#cca700" nil       ("underline"))

       ;; The history of a repository: tags, and when and by whom a commit was made
       (git-tag                 "#cca700" nil       ("bold"))
       (git-date                "#929aa5" nil       nil)
       (git-author              "#569cd6" nil       nil)

       ;; The heading over the lines a commit has written
       (git-blame               "#929aa5" "#27323b" nil)

       ;; A conflict: the lines around its two versions, a tint of the page under each
       ;; and a stronger one under their words, and what was there before them
       (conflict-mark           "#d4d4d4" "#45484c" ("bold"))
       (conflict-upper          nil       "#27323b" nil)
       (conflict-lower          nil       "#3a3419" nil)
       (conflict-base           nil       "#2c2d2e" nil)
       (conflict-upper-word     nil       "#324b60" nil)
       (conflict-lower-word     nil       "#5d4f13" nil)))
