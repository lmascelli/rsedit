;;; zenburn --- Jani Nurminen's low-contrast dark theme.
;;;
;;; Older than most of the others -- Vim, 2003 -- and the first scheme written
;;; against a stated goal: nothing on the screen should be bright. Everything
;;; sits in a narrow band around #3f3f3f, and the accents are desaturated
;;; almost to grey.
;;;
;;; It reads as washed out beside Monokai, which is exactly what it was for.
;;; The faded olive-green comment (#99b299) and the dusty red string (#cc9393)
;;; are the two colours everyone recognises it by.
;;;
;;; Entry format: (FACE FOREGROUND BACKGROUND ATTRIBUTES) -- the same four
;;; arguments `set-face' takes, so a theme is written the way a face is set.

(put 'zenburn-theme 'faces
     '(;; The page itself
       (default             "#dcdccc" "#3f3f3f" nil)
       (region              nil       "#555565" nil)
       (hl-line             nil       "#383838" nil)

       ;; Furniture: the gutter, the status line, the rule between windows
       (line-number         "#ababab" nil       nil)
       (line-number-current "#ffffef" nil       ("bold"))
       (mode-line           "#8fb28f" "#2b2b2b" ("bold"))
       (mode-line-inactive  "#b5b5a5" "#383838" nil)
       (window-separator    "#6f6f6f" nil       nil)

       ;; The menus a terminal draws: the bar and its boxes as the status
       ;; line, the entry the keys are on in the accent, one greyed out dim
       (menu                "#dcdccc" "#2b2b2b" nil)
       (menu-selected       "#3f3f3f" "#8cd0d3" ("bold"))
       (menu-disabled       "#8f8f8f" "#2b2b2b" nil)

       ;; The buttons of a question, in the colours of the menus.
       (dialog-button "#dcdccc" "#2b2b2b" nil)
       (dialog-button-selected "#3f3f3f" "#8cd0d3" ("bold"))

       ;; The grammar
       (keyword             "#f0dfaf" nil       ("bold"))
       (type                "#dfdfbf" nil       nil)
       (function            "#efef8f" nil       nil)
       (builtin             "#dca3a3" nil       nil)
       (string              "#cc9393" nil       nil)
       (comment             "#99b299" nil       ("italic"))
       (doc-comment         "#9fc59f" nil       ("italic"))
       (attribute           "#dfaf8f" nil       nil)
       (preprocessor        "#ffcfaf" nil       nil)
       (error               "#e37170" nil       ("bold"))

       ;; Marks: search and replace, result listings, inline previews
       (replace-match       "#2b2b2b" "#dfaf8f" ("bold"))
       (lazy-highlight      "#3f3f3f" "#8cd0d3" nil)
       (show-paren-match    "#3f3f3f" "#7f9f7f" ("bold"))
       (show-paren-mismatch "#dcdccc" "#cc9393" ("bold"))
       (trailing-whitespace nil       "#cc9393" nil)
       (results-here        nil       "#2f2f2f" nil)
       (results-target      nil       "#4f4f4f" nil)
       ;; Findings: the spans a tool reported, and their signs in the gutter
       (finding-error       "#e37170" nil       ("underline"))
       (finding-error-sign  "#e37170" nil       ("bold"))
       (finding-warning     "#ffcfaf" nil       ("underline"))
       (finding-warning-sign "#ffcfaf" nil       ("bold"))
       (finding-info        "#8cd0d3" nil       ("underline"))
       (finding-info-sign   "#8cd0d3" nil       ("bold"))
       (finding-hint        "#7f9f7f" nil       ("underline"))
       (finding-hint-sign   "#7f9f7f" nil       ("bold"))
       (preview             "#8f8f8f" nil       ("italic"))
       (completion-annotation "#b5b5a5" nil       ("italic"))

       ;; `man' pages, which have no grammar -- only emphasis
       (manpage-bold        "#ffffef" nil       ("bold"))
       (manpage-underline   "#dca3a3" nil       ("underline"))

       ;; Diffs: lines added and removed, the words changed in them, the headers
       (diff-added           "#afd8af" nil       nil)
       (diff-removed         "#e37170" nil       nil)
       (diff-changed         "#f0dfaf" nil       nil)
       (diff-refine-added    "#3f3f3f" "#afd8af" nil)
       (diff-refine-removed  "#3f3f3f" "#e37170" nil)
       (diff-header          "#99b299" nil       nil)
       (diff-file-header     "#dcdccc" nil       ("bold"))
       (diff-hunk-header     "#93e0e3" nil       nil)
       (diff-function        "#8cd0d3" nil       nil)

       ;; Two texts side by side: a tint of the page under the lines that differ,
       ;; a stronger one under their words
       (compare-removed      nil       "#594747" nil)
       (compare-added        nil       "#4e534e" nil)
       (compare-removed-word nil       "#7a5151" nil)
       (compare-added-word   nil       "#596259" nil)
       (compare-filler       "#758475" nil       nil)

       ;; A repository: titles, the branch, the one it follows, hashes
       (git-section          "#dcdccc" nil       ("bold"))
       (git-branch           "#93e0e3" nil       ("bold"))
       (git-remote           "#afd8af" nil       nil)
       (git-hash             "#f0dfaf" nil       nil)
       (git-commit-long      "#f0dfaf" nil       ("underline"))

       ;; The history of a repository: tags, and when and by whom a commit was made
       (git-tag              "#f0dfaf" nil       ("bold"))
       (git-date             "#99b299" nil       nil)
       (git-author           "#8cd0d3" nil       nil)

       ;; The heading over the lines a commit has written
       (git-blame            "#c4cdba" "#4b5657" nil)

       ;; A conflict: the lines around its two versions, a tint of the page under each
       ;; and a stronger one under their words, and what was there before them
       (conflict-mark        "#dcdccc" "#596059" ("bold"))
       (conflict-upper       nil       "#4a5354" nil)
       (conflict-lower       nil       "#54524c" nil)
       (conflict-base        nil       "#4a4d4a" nil)
       (conflict-upper-word  nil       "#526364" nil)
       (conflict-lower-word  nil       "#625f55" nil)))
