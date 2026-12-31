;;; modus-vivendi --- high contrast on a dark page, inspired by Emacs Modus.

(put 'modus-vivendi-theme 'faces
     '((default               "#eceff6" "#10131a" nil)
       (region                "#ffffff" "#334e79" nil)
       (hl-line               nil       "#202635" nil)

       (line-number           "#a1aec3" nil       nil)
       (line-number-current   "#cce6ff" nil       ("bold"))
       (mode-line             "#091629" "#b9d8ff" ("bold"))
       (mode-line-inactive    "#c1cadd" "#2e3648" nil)
       (window-separator      "#8190a8" nil       nil)

       (menu                  "#eceff6" "#2e3648" nil)
       (menu-selected         "#091629" "#b9d8ff" ("bold"))
       (menu-disabled         "#adb4c6" "#2e3648" ("italic"))

       ;; The buttons of a question, in the colours of the menus.
       (dialog-button "#eceff6" "#2e3648" nil)
       (dialog-button-selected "#091629" "#b9d8ff" ("bold"))

       (keyword               "#eba6ff" nil       ("bold"))
       (type                  "#79e0f6" nil       nil)
       (function              "#96bdff" nil       nil)
       (builtin               "#d3afff" nil       nil)
       (string                "#88e6bd" nil       nil)
       (comment               "#a9b5cb" nil       ("italic"))
       (doc-comment           "#bdcee6" nil       ("italic"))
       (attribute             "#f4b3ef" nil       nil)
       (preprocessor          "#ffc698" nil       nil)
       (error                 "#ffadba" nil       ("bold"))

       (replace-match         "#261500" "#ffde76" ("bold"))
       (lazy-highlight        "#001c20" "#7be4dc" nil)
       (show-paren-match      "#082805" "#a0efb1" ("bold"))
       (show-paren-mismatch   "#48000e" "#ffadba" ("bold" "underline"))
       (trailing-whitespace   nil       "#842c42" nil)
       (results-here          "#ffffff" "#334e79" ("bold"))
       (results-target        "#eceff6" "#2a3a53" nil)

       (finding-error         "#ffadba" nil       ("underline"))
       (finding-error-sign    "#ffadba" nil       ("bold"))
       (finding-warning       "#ffd282" nil       ("underline"))
       (finding-warning-sign  "#ffd282" nil       ("bold"))
       (finding-info          "#96bdff" nil       ("underline"))
       (finding-info-sign     "#96bdff" nil       ("bold"))
       (finding-hint          "#88e6bd" nil       ("underline"))
       (finding-hint-sign     "#88e6bd" nil       ("bold"))

       (preview               "#a9b5cb" nil       ("italic"))
       (completion-annotation "#b9c6e0" nil       ("italic"))
       (manpage-bold          "#ffffff" nil       ("bold"))
       (manpage-underline     "#96bdff" nil       ("underline"))

       ;; Diffs: lines added and removed, the words changed in them, the headers
       (diff-added           "#88e6bd" nil       nil)
       (diff-removed         "#ffadba" nil       nil)
       (diff-changed         "#ffd282" nil       nil)
       (diff-refine-added    "#10131a" "#88e6bd" nil)
       (diff-refine-removed  "#10131a" "#ffadba" nil)
       (diff-header          "#a9b5cb" nil       nil)
       (diff-file-header     "#eceff6" nil       ("bold"))
       (diff-hunk-header     "#79e0f6" nil       nil)
       (diff-function        "#96bdff" nil       nil)

       ;; Two texts side by side: a tint of the page under the lines that differ,
       ;; a stronger one under their words
       (compare-removed      nil       "#362c34" nil)
       (compare-added        nil       "#233534" nil)
       (compare-removed-word nil       "#664a54" nil)
       (compare-added-word   nil       "#3b5f55" nil)
       (compare-filler       "#6c7484" nil       nil)

       ;; A repository: titles, the branch, the one it follows, hashes
       (git-section          "#eceff6" nil       ("bold"))
       (git-branch           "#79e0f6" nil       ("bold"))
       (git-remote           "#88e6bd" nil       nil)
       (git-hash             "#ffd282" nil       nil)
       (git-commit-long      "#ffd282" nil       ("underline"))

       ;; The history of a repository: tags, and when and by whom a commit was made
       (git-tag              "#ffd282" nil       ("bold"))
       (git-date             "#a9b5cb" nil       nil)
       (git-author           "#96bdff" nil       nil)

       ;; The heading over the lines a commit has written
       (git-blame            "#a9b5cb" "#252e3f" nil)

       ;; A conflict: the lines around its two versions, a tint of the page under each
       ;; and a stronger one under their words, and what was there before them
       (conflict-mark        "#eceff6" "#444a56" ("bold"))
       (conflict-upper       nil       "#252e3f" nil)
       (conflict-lower       nil       "#36322b" nil)
       (conflict-base        nil       "#22262f" nil)
       (conflict-upper-word  nil       "#40506c" nil)
       (conflict-lower-word  nil       "#66583f" nil)))
