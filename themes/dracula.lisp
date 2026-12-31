;;; dracula --- Zeno Rocha's purple-forward dark theme.
;;;
;;; A violet-grey page (#282a36) with six pastel accents, every one of them
;;; pale enough to sit on it without glare. Where Monokai is saturated and
;;; Zenburn desaturated, this is light: the accents are high-value rather
;;; than high-chroma.
;;;
;;; The comment colour is the unusual decision -- #8591b8, a blue, rather than
;;; a grey. Comments read as a different *kind* of text rather than as quieter
;;; text.
;;;
;;; Entry format: (FACE FOREGROUND BACKGROUND ATTRIBUTES) -- the same four
;;; arguments `set-face' takes, so a theme is written the way a face is set.

(put 'dracula-theme 'faces
     '(;; The page itself
       (default             "#f8f8f2" "#282a36" nil)
       (region              nil       "#44475a" nil)
       (hl-line             nil       "#343746" nil)

       ;; Furniture: the gutter, the status line, the rule between windows
       (line-number         "#8591b8" nil       nil)
       (line-number-current "#ffffff" nil       ("bold"))
       (mode-line           "#f8f8f2" "#44475a" ("bold"))
       (mode-line-inactive  "#9ba8d4" "#343746" nil)
       (window-separator    "#44475a" nil       nil)

       ;; The menus a terminal draws: the bar and its boxes as the status
       ;; line, the entry the keys are on in the accent, one greyed out dim
       (menu                "#f8f8f2" "#44475a" nil)
       (menu-selected       "#282a36" "#bd93f9" ("bold"))
       (menu-disabled       "#6272a4" "#44475a" nil)

       ;; The buttons of a question, in the colours of the menus.
       (dialog-button "#f8f8f2" "#44475a" nil)
       (dialog-button-selected "#282a36" "#bd93f9" ("bold"))

       ;; The grammar
       (keyword             "#ff79c6" nil       nil)
       (type                "#8be9fd" nil       nil)
       (function            "#50fa7b" nil       nil)
       (builtin             "#bd93f9" nil       nil)
       (string              "#f1fa8c" nil       nil)
       (comment             "#8591b8" nil       ("italic"))
       (doc-comment         "#8f9bc4" nil       ("italic"))
       (attribute           "#bd93f9" nil       nil)
       (preprocessor        "#ffb86c" nil       nil)
       (error               "#ff5555" nil       ("bold"))

       ;; Marks: search and replace, result listings, inline previews
       (replace-match       "#282a36" "#ffb86c" ("bold"))
       (lazy-highlight      "#282a36" "#8be9fd" nil)
       (show-paren-match    "#282a36" "#bd93f9" ("bold"))
       (show-paren-mismatch "#f8f8f2" "#ff5555" ("bold"))
       (trailing-whitespace nil       "#ff5555" nil)
       (results-here        nil       "#44475a" nil)
       (results-target      nil       "#343746" nil)
       ;; Findings: the spans a tool reported, and their signs in the gutter
       (finding-error       "#ff5555" nil       ("underline"))
       (finding-error-sign  "#ff5555" nil       ("bold"))
       (finding-warning     "#ffb86c" nil       ("underline"))
       (finding-warning-sign "#ffb86c" nil       ("bold"))
       (finding-info        "#8be9fd" nil       ("underline"))
       (finding-info-sign   "#8be9fd" nil       ("bold"))
       (finding-hint        "#6272a4" nil       ("underline"))
       (finding-hint-sign   "#6272a4" nil       ("bold"))
       (preview             "#6272a4" nil       ("italic"))
       (completion-annotation "#9ba8d4" nil       ("italic"))

       ;; `man' pages, which have no grammar -- only emphasis
       (manpage-bold        "#ffffff" nil       ("bold"))
       (manpage-underline   "#bd93f9" nil       ("underline"))

       ;; Diffs: lines added and removed, the words changed in them, the headers
       (diff-added           "#50fa7b" nil       nil)
       (diff-removed         "#ff5555" nil       nil)
       (diff-changed         "#f1fa8c" nil       nil)
       (diff-refine-added    "#282a36" "#50fa7b" nil)
       (diff-refine-removed  "#282a36" "#ff5555" nil)
       (diff-header          "#8591b8" nil       nil)
       (diff-file-header     "#f8f8f2" nil       ("bold"))
       (diff-hunk-header     "#8be9fd" nil       nil)
       (diff-function        "#bd93f9" nil       nil)

       ;; Two texts side by side: a tint of the page under the lines that differ,
       ;; a stronger one under their words
       (compare-removed      nil       "#4a313b" nil)
       (compare-added        nil       "#2e4b41" nil)
       (compare-removed-word nil       "#753941" nil)
       (compare-added-word   nil       "#36754f" nil)
       (compare-filler       "#606884" nil       nil)

       ;; A repository: titles, the branch, the one it follows, hashes
       (git-section          "#f8f8f2" nil       ("bold"))
       (git-branch           "#8be9fd" nil       ("bold"))
       (git-remote           "#50fa7b" nil       nil)
       (git-hash             "#f1fa8c" nil       nil)
       (git-commit-long      "#f1fa8c" nil       ("underline"))

       ;; The history of a repository: tags, and when and by whom a commit was made
       (git-tag              "#f1fa8c" nil       ("bold"))
       (git-date             "#8591b8" nil       nil)
       (git-author           "#bd93f9" nil       nil)

       ;; The heading over the lines a commit has written
       (git-blame            "#a3acc7" "#403b55" nil)

       ;; A conflict: the lines around its two versions, a tint of the page under each
       ;; and a stronger one under their words, and what was there before them
       (conflict-mark        "#f8f8f2" "#484d62" ("bold"))
       (conflict-upper       nil       "#403b55" nil)
       (conflict-lower       nil       "#484b44" nil)
       (conflict-base        nil       "#333646" nil)
       (conflict-upper-word  nil       "#5e507c" nil)
       (conflict-lower-word  nil       "#707555" nil)))
