;;; soft-contrast-gray --- refined mid-contrast grayscale theme.
;;;
;;; Enhances readability by spreading the brightness spectrum while 
;;; maintaining a clean, pure grayscale aesthetic without harsh saturated colors.

(put 'soft-contrast-gray-theme 'faces
     ;; Entry format: (FACE FOREGROUND BACKGROUND ATTRIBUTES)
     '((default          "#eeeeee" "#1e1e1e" nil)
       (keyword          "#e0e0e0" nil       ("bold"))
       (type             "#cccccc" nil       nil)
       (function         "#ffffff" nil       ("bold"))
       (builtin          "#e0e0e0" nil       nil)
       (comment          "#888888" nil       ("italic"))
       (doc-comment      "#a0a0a0" nil       ("italic"))
       (string           "#bbbbbb" nil       nil)
       (attribute        "#cccccc" nil       nil)
       (preprocessor     "#cccccc" nil       ("bold"))
       (error            "#ffffff" "#4a2828" ("bold" "underline"))

       ;; Editor UI furniture
       (region           nil       "#444444" nil)
       (line-number      "#888888" nil       nil)
       (hl-line          nil       "#2a2a2a" nil)
       (mode-line        "#ffffff" "#333333" ("bold"))
       (mode-line-inactive "#aaaaaa" "#222222" nil)
       (window-separator "#555555" nil       nil)

       ;; The menus a terminal draws: the bar and its boxes as the status
       ;; line, the entry the keys are on in the accent, one greyed out dim
       (menu             "#ffffff" "#333333" nil)
       (menu-selected    "#ffffff" "#555555" ("bold"))
       (menu-disabled    "#888888" "#333333" nil)

       ;; The buttons of a question, in the colours of the menus.
       (dialog-button "#ffffff" "#333333" nil)
       (dialog-button-selected "#ffffff" "#555555" ("bold"))

       ;; Module & tool marks
       (manpage-bold     "#ffffff" nil       ("bold"))
       (manpage-underline "#cccccc" nil       ("underline"))
       (results-here     "#ffffff" "#3a3a3a" nil)
       (results-target   "#ffffff" "#3a3a3a" nil)
       ;; Findings: the spans a tool reported, and their signs in the gutter
       (finding-error    "#ffffff" nil       ("underline"))
       (finding-error-sign "#ffffff" nil       ("bold"))
       (finding-warning  "#dddddd" nil       ("underline"))
       (finding-warning-sign "#dddddd" nil       ("bold"))
       (finding-info     "#bbbbbb" nil       ("underline"))
       (finding-info-sign "#bbbbbb" nil       ("bold"))
       (finding-hint     "#888888" nil       ("underline"))
       (finding-hint-sign "#888888" nil       ("bold"))
       (replace-match    "#1e1e1e" "#eeeeee" ("bold"))
       (lazy-highlight   "#ffffff" "#555555" nil)
       (show-paren-match "#000000" "#cccccc" ("bold"))
       (show-paren-mismatch "#ffffff" "#4a2828" ("bold" "underline"))
       (trailing-whitespace nil "#4a2828" nil)
       (preview          "#888888" nil       ("italic"))
       (completion-annotation "#aaaaaa" nil       ("italic"))

       ;; Diffs: lines added and removed, the words changed in them, the headers
       (diff-added           "#b4cdb4" nil       nil)
       (diff-removed         "#d8a8a8" nil       nil)
       (diff-changed         "#d2c79c" nil       nil)
       (diff-refine-added    "#1e1e1e" "#b4cdb4" nil)
       (diff-refine-removed  "#1e1e1e" "#d8a8a8" nil)
       (diff-header          "#888888" nil       nil)
       (diff-file-header     "#eeeeee" nil       ("bold"))
       (diff-hunk-header     "#bbbbbb" nil       nil)
       (diff-function        "#dddddd" nil       nil)

       ;; Two texts side by side: a tint of the page under the lines that differ,
       ;; a stronger one under their words
       (compare-removed      nil       "#3c3434" nil)
       (compare-added        nil       "#363a36" nil)
       (compare-removed-word nil       "#615050" nil)
       (compare-added-word   nil       "#545d54" nil)
       (compare-filler       "#5e5e5e" nil       nil)

       ;; A repository: titles, the branch, the one it follows, hashes
       (git-section          "#eeeeee" nil       ("bold"))
       (git-branch           "#bbbbbb" nil       ("bold"))
       (git-remote           "#b4cdb4" nil       nil)
       (git-hash             "#d2c79c" nil       nil)
       (git-commit-long      "#d2c79c" nil       ("underline"))

       ;; The history of a repository: tags, and when and by whom a commit was made
       (git-tag              "#d2c79c" nil       ("bold"))
       (git-date             "#888888" nil       nil)
       (git-author           "#dddddd" nil       nil)

       ;; The heading over the lines a commit has written
       (git-blame            "#a9a9a9" "#3d3d3d" nil)

       ;; A conflict: the lines around its two versions, a tint of the page under each
       ;; and a stronger one under their words, and what was there before them
       (conflict-mark        "#eeeeee" "#424242" ("bold"))
       (conflict-upper       nil       "#363a36" nil)
       (conflict-lower       nil       "#3c3434" nil)
       (conflict-base        nil       "#2b2b2b" nil)
       (conflict-upper-word  nil       "#545d54" nil)
       (conflict-lower-word  nil       "#615050" nil)))