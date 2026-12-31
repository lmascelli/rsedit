;;; gruvbox-light --- morhetz's retro groove: warm, low-contrast, light.
;;;
;;; The light side of gruvbox, which is not the dark side inverted: it uses the
;;; *faded* accents (#9d0006 rather than #fb4934) because a saturated red that
;;; reads well on brown-black is unreadable on cream.
;;;
;;; That asymmetry is the honest part of the design, and the reason both
;;; variants ship as separate files rather than one with a flag.
;;;
;;; Entry format: (FACE FOREGROUND BACKGROUND ATTRIBUTES) -- the same four
;;; arguments `set-face' takes, so a theme is written the way a face is set.

(put 'gruvbox-light-theme 'faces
     '(;; The page itself
       (default             "#3c3836" "#fbf1c7" nil)
       (region              nil       "#d5c4a1" nil)
       (hl-line             nil       "#ebdbb2" nil)

       ;; Furniture: the gutter, the status line, the rule between windows
       (line-number         "#786b5f" nil       nil)
       (line-number-current "#282828" nil       ("bold"))
       (mode-line           "#3c3836" "#ebdbb2" ("bold"))
       (mode-line-inactive  "#665542" "#ebdbb2" nil)
       (window-separator    "#bdae93" nil       nil)

       ;; The menus a terminal draws: the bar and its boxes as the status
       ;; line, the entry the keys are on in the accent, one greyed out dim
       (menu                "#3c3836" "#ebdbb2" nil)
       (menu-selected       "#fbf1c7" "#076678" ("bold"))
       (menu-disabled       "#928374" "#ebdbb2" nil)

       ;; The buttons of a question, in the colours of the menus.
       (dialog-button "#3c3836" "#ebdbb2" nil)
       (dialog-button-selected "#fbf1c7" "#076678" ("bold"))

       ;; The grammar
       (keyword             "#9d0006" nil       ("bold"))
       (type                "#b57614" nil       nil)
       (function            "#79740e" nil       nil)
       (builtin             "#427b58" nil       nil)
       (string              "#79740e" nil       nil)
       (comment             "#786b5f" nil       ("italic"))
       (doc-comment         "#776b60" nil       ("italic"))
       (attribute           "#8f3f71" nil       nil)
       (preprocessor        "#af3a03" nil       nil)
       (error               "#9d0006" nil       ("bold"))

       ;; Marks: search and replace, result listings, inline previews
       (replace-match       "#1d2021" "#d79921" ("bold"))
       (lazy-highlight      "#fbf1c7" "#076678" nil)
       (show-paren-match    "#fbf1c7" "#427b58" ("bold"))
       (show-paren-mismatch "#fbf1c7" "#9d0006" ("bold"))
       (trailing-whitespace nil       "#cc241d" nil)
       (results-here        nil       "#d5c4a1" nil)
       (results-target      nil       "#ebdbb2" nil)
       ;; Findings: the spans a tool reported, and their signs in the gutter
       (finding-error       "#9d0006" nil       ("underline"))
       (finding-error-sign  "#9d0006" nil       ("bold"))
       (finding-warning     "#af3a03" nil       ("underline"))
       (finding-warning-sign "#af3a03" nil       ("bold"))
       (finding-info        "#076678" nil       ("underline"))
       (finding-info-sign   "#076678" nil       ("bold"))
       (finding-hint        "#928374" nil       ("underline"))
       (finding-hint-sign   "#928374" nil       ("bold"))
       (preview             "#928374" nil       ("italic"))
       (completion-annotation "#665542" nil       ("italic"))

       ;; `man' pages, which have no grammar -- only emphasis
       (manpage-bold        "#282828" nil       ("bold"))
       (manpage-underline   "#427b58" nil       ("underline"))

       ;; Diffs: lines added and removed, the words changed in them, the headers
       (diff-added           "#79740e" nil       nil)
       (diff-removed         "#9d0006" nil       nil)
       (diff-changed         "#b57614" nil       nil)
       (diff-refine-added    "#fbf1c7" "#79740e" nil)
       (diff-refine-removed  "#fbf1c7" "#9d0006" nil)
       (diff-header          "#786b5f" nil       nil)
       (diff-file-header     "#3c3836" nil       ("bold"))
       (diff-hunk-header     "#427b58" nil       nil)
       (diff-function        "#076678" nil       nil)

       ;; Two texts side by side: a tint of the page under the lines that differ,
       ;; a stronger one under their words
       (compare-removed      nil       "#eccaa8" nil)
       (compare-added        nil       "#e6dda9" nil)
       (compare-removed-word nil       "#d99a82" nil)
       (compare-added-word   nil       "#ccc484" nil)
       (compare-filler       "#aca189" nil       nil)

       ;; A repository: titles, the branch, the one it follows, hashes
       (git-section          "#3c3836" nil       ("bold"))
       (git-branch           "#427b58" nil       ("bold"))
       (git-remote           "#79740e" nil       nil)
       (git-hash             "#b57614" nil       nil)
       (git-commit-long      "#b57614" nil       ("underline"))

       ;; The history of a repository: tags, and when and by whom a commit was made
       (git-tag              "#b57614" nil       ("bold"))
       (git-date             "#786b5f" nil       nil)
       (git-author           "#076678" nil       nil)

       ;; The heading over the lines a commit has written
       (git-blame            "#655b52" "#d4dbba" nil)

       ;; A conflict: the lines around its two versions, a tint of the page under each
       ;; and a stronger one under their words, and what was there before them
       (conflict-mark        "#3c3836" "#cec3a4" ("bold"))
       (conflict-upper       nil       "#d4dbba" nil)
       (conflict-lower       nil       "#f0ddaa" nil)
       (conflict-base        nil       "#ebe1bb" nil)
       (conflict-upper-word  nil       "#a3bfab" nil)
       (conflict-lower-word  nil       "#e2c587" nil)))
