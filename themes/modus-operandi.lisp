;;; modus-operandi --- high contrast on a light page, inspired by Emacs Modus.

(put 'modus-operandi-theme 'faces
     '((default               "#151722" "#ffffff" nil)
       (region                "#101628" "#b5d8ff" nil)
       (hl-line               nil       "#f0f3f9" nil)

       (line-number           "#536078" nil       nil)
       (line-number-current   "#00376a" nil       ("bold"))
       (mode-line             "#ffffff" "#263556" ("bold"))
       (mode-line-inactive    "#424e64" "#e2e7ef" nil)
       (window-separator      "#737c90" nil       nil)

       (menu                  "#16213a" "#e2e7ef" nil)
       (menu-selected         "#ffffff" "#003e85" ("bold"))
       (menu-disabled         "#586174" "#e2e7ef" ("italic"))

       ;; The buttons of a question, in the colours of the menus.
       (dialog-button "#16213a" "#e2e7ef" nil)
       (dialog-button-selected "#ffffff" "#003e85" ("bold"))

       (keyword               "#6f087a" nil       ("bold"))
       (type                  "#004c69" nil       nil)
       (function              "#003d94" nil       nil)
       (builtin               "#643398" nil       nil)
       (string                "#005c42" nil       nil)
       (comment               "#515b70" nil       ("italic"))
       (doc-comment           "#3c506f" nil       ("italic"))
       (attribute             "#713776" nil       nil)
       (preprocessor          "#843707" nil       nil)
       (error                 "#9e1120" nil       ("bold"))

       (replace-match         "#291600" "#ffda58" ("bold"))
       (lazy-highlight        "#002822" "#82edda" nil)
       (show-paren-match      "#08390c" "#b2f1ac" ("bold"))
       (show-paren-mismatch   "#830017" "#ffd7df" ("bold" "underline"))
       (trailing-whitespace   nil       "#ffa8b6" nil)
       (results-here          "#001e47" "#b5d8ff" ("bold"))
       (results-target        "#151722" "#e1edff" nil)

       (finding-error         "#9e1120" nil       ("underline"))
       (finding-error-sign    "#9e1120" nil       ("bold"))
       (finding-warning       "#804200" nil       ("underline"))
       (finding-warning-sign  "#804200" nil       ("bold"))
       (finding-info          "#003d94" nil       ("underline"))
       (finding-info-sign     "#003d94" nil       ("bold"))
       (finding-hint          "#005c42" nil       ("underline"))
       (finding-hint-sign     "#005c42" nil       ("bold"))

       (preview               "#515b70" nil       ("italic"))
       (completion-annotation "#475574" nil       ("italic"))
       (manpage-bold          "#121727" nil       ("bold"))
       (manpage-underline     "#003d94" nil       ("underline"))

       ;; Diffs: lines added and removed, the words changed in them, the headers
       (diff-added           "#005c42" nil       nil)
       (diff-removed         "#9e1120" nil       nil)
       (diff-changed         "#804200" nil       nil)
       (diff-refine-added    "#ffffff" "#005c42" nil)
       (diff-refine-removed  "#ffffff" "#9e1120" nil)
       (diff-header          "#515b70" nil       nil)
       (diff-file-header     "#151722" nil       ("bold"))
       (diff-hunk-header     "#004c69" nil       nil)
       (diff-function        "#003d94" nil       nil)

       ;; Two texts side by side: a tint of the page under the lines that differ,
       ;; a stronger one under their words
       (compare-removed      nil       "#efd9db" nil)
       (compare-added        nil       "#d6e5e1" nil)
       (compare-removed-word nil       "#dca9af" nil)
       (compare-added-word   nil       "#a3c4bb" nil)
       (compare-filler       "#979da9" nil       nil)

       ;; A repository: titles, the branch, the one it follows, hashes
       (git-section          "#151722" nil       ("bold"))
       (git-branch           "#004c69" nil       ("bold"))
       (git-remote           "#005c42" nil       nil)
       (git-hash             "#804200" nil       nil)
       (git-commit-long      "#804200" nil       ("underline"))

       ;; The history of a repository: tags, and when and by whom a commit was made
       (git-tag              "#804200" nil       ("bold"))
       (git-date             "#515b70" nil       nil)
       (git-author           "#003d94" nil       nil)

       ;; The heading over the lines a commit has written
       (git-blame            "#515b70" "#d6e0ee" nil)

       ;; A conflict: the lines around its two versions, a tint of the page under each
       ;; and a stronger one under their words, and what was there before them
       (conflict-mark        "#151722" "#c4c7ce" ("bold"))
       (conflict-upper       nil       "#d6e0ee" nil)
       (conflict-lower       nil       "#ebe1d6" nil)
       (conflict-base        nil       "#eaebee" nil)
       (conflict-upper-word  nil       "#a3b9d8" nil)
       (conflict-lower-word  nil       "#d1bba3" nil)))
