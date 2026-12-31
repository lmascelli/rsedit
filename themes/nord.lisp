;;; nord --- Arctic, north-bluish: sixteen tones, four groups.
;;;
;;; Four polar-night greys for the page, three snow-storm whites for the text,
;;; four frost blues for everything structural, and five aurora colours for
;;; everything that needs to stand out. The grouping is the design: a face
;;; belongs to one of the four, and which one says how loud it is.
;;;
;;; The result is the least shouty of the dark schemes here -- the accents are
;;; all low-saturation, so a screen of code reads as blue-grey with occasional
;;; colour rather than as a colour wheel.
;;;
;;; Entry format: (FACE FOREGROUND BACKGROUND ATTRIBUTES) -- the same four
;;; arguments `set-face' takes, so a theme is written the way a face is set.

(put 'nord-theme 'faces
     '(;; The page itself
       (default             "#d8dee9" "#2e3440" nil)
       (region              "#eceff4" "#475873" nil)
       (hl-line             nil       "#3b4252" nil)

       ;; Furniture: the gutter, the status line, the rule between windows
       (line-number         "#979da9" nil       nil)
       (line-number-current "#eceff4" nil       ("bold"))
       (mode-line           "#e5e9f0" "#3b4252" ("bold"))
       (mode-line-inactive  "#a7b3c9" "#3b4252" nil)
       (window-separator    "#4c566a" nil       nil)

       ;; The menus a terminal draws: the bar and its boxes as the status
       ;; line, the entry the keys are on in the accent, one greyed out dim
       (menu                "#e5e9f0" "#3b4252" nil)
       (menu-selected       "#2e3440" "#88c0d0" ("bold"))
       (menu-disabled       "#616e88" "#3b4252" nil)

       ;; The buttons of a question, in the colours of the menus.
       (dialog-button "#e5e9f0" "#3b4252" nil)
       (dialog-button-selected "#2e3440" "#88c0d0" ("bold"))

       ;; The grammar
       (keyword             "#81a1c1" nil       nil)
       (type                "#8fbcbb" nil       nil)
       (function            "#88c0d0" nil       nil)
       (builtin             "#81a1c1" nil       nil)
       (string              "#a3be8c" nil       nil)
       (comment             "#959eaf" nil       ("italic"))
       (doc-comment         "#939db2" nil       ("italic"))
       (attribute           "#b48ead" nil       nil)
       (preprocessor        "#5e81ac" nil       nil)
       (error               "#bf616a" nil       ("bold"))

       ;; Marks: search and replace, result listings, inline previews
       (replace-match       "#2e3440" "#ebcb8b" ("bold"))
       (lazy-highlight      "#2e3440" "#88c0d0" nil)
       (show-paren-match    "#2e3440" "#a3be8c" ("bold"))
       (show-paren-mismatch "#eceff4" "#bf616a" ("bold"))
       (trailing-whitespace nil       "#bf616a" nil)
       (results-here        nil       "#434c5e" nil)
       (results-target      nil       "#3b4252" nil)
       ;; Findings: the spans a tool reported, and their signs in the gutter
       (finding-error       "#bf616a" nil       ("underline"))
       (finding-error-sign  "#bf616a" nil       ("bold"))
       (finding-warning     "#d08770" nil       ("underline"))
       (finding-warning-sign "#d08770" nil       ("bold"))
       (finding-info        "#88c0d0" nil       ("underline"))
       (finding-info-sign   "#88c0d0" nil       ("bold"))
       (finding-hint        "#616e88" nil       ("underline"))
       (finding-hint-sign   "#616e88" nil       ("bold"))
       (preview             "#4c566a" nil       ("italic"))
       (completion-annotation "#a7b3c9" nil       ("italic"))

       ;; `man' pages, which have no grammar -- only emphasis
       (manpage-bold        "#eceff4" nil       ("bold"))
       (manpage-underline   "#81a1c1" nil       ("underline"))

       ;; Diffs: lines added and removed, the words changed in them, the headers
       (diff-added           "#a3be8c" nil       nil)
       (diff-removed         "#bf616a" nil       nil)
       (diff-changed         "#ebcb8b" nil       nil)
       (diff-refine-added    "#2e3440" "#a3be8c" nil)
       (diff-refine-removed  "#2e3440" "#bf616a" nil)
       (diff-header          "#959eaf" nil       nil)
       (diff-file-header     "#d8dee9" nil       ("bold"))
       (diff-hunk-header     "#88c0d0" nil       nil)
       (diff-function        "#81a1c1" nil       nil)

       ;; Two texts side by side: a tint of the page under the lines that differ,
       ;; a stronger one under their words
       (compare-removed      nil       "#453b47" nil)
       (compare-added        nil       "#414a4c" nil)
       (compare-removed-word nil       "#62444f" nil)
       (compare-added-word   nil       "#57645b" nil)
       (compare-filler       "#6c7483" nil       nil)

       ;; A repository: titles, the branch, the one it follows, hashes
       (git-section          "#d8dee9" nil       ("bold"))
       (git-branch           "#88c0d0" nil       ("bold"))
       (git-remote           "#a3be8c" nil       nil)
       (git-hash             "#ebcb8b" nil       nil)
       (git-commit-long      "#ebcb8b" nil       ("underline"))

       ;; The history of a repository: tags, and when and by whom a commit was made
       (git-tag              "#ebcb8b" nil       ("bold"))
       (git-date             "#959eaf" nil       nil)
       (git-author           "#81a1c1" nil       nil)

       ;; The heading over the lines a commit has written
       (git-blame            "#acb4c3" "#3b4555" nil)

       ;; A conflict: the lines around its two versions, a tint of the page under each
       ;; and a stronger one under their words, and what was there before them
       (conflict-mark        "#d8dee9" "#515866" ("bold"))
       (conflict-upper       nil       "#3b4555" nil)
       (conflict-lower       nil       "#4c4c4c" nil)
       (conflict-base        nil       "#3a414d" nil)
       (conflict-upper-word  nil       "#4c5b6e" nil)
       (conflict-lower-word  nil       "#676156" nil)))
