;;; solarized-light --- Ethan Schoonover's 1:16 palette, light.
;;;
;;; The same sixteen tones as `solarized-dark', with the base ramp reversed:
;;; the accents are *identical* hex values in both, which is the whole claim
;;; of the design. Switching between the two changes the page and not the
;;; code's colours.
;;;
;;; The paper tone is #fdf6e3 rather than white on purpose -- a warm ground
;;; at 97% lightness rather than 100%.
;;;
;;; Entry format: (FACE FOREGROUND BACKGROUND ATTRIBUTES) -- the same four
;;; arguments `set-face' takes, so a theme is written the way a face is set.

(put 'solarized-light-theme 'faces
     '(;; The page itself
       (default             "#485c63" "#fdf6e3" nil)
       (region              "#002b36" "#c6dce1" nil)
       (hl-line             nil       "#f5efdc" nil)

       ;; Furniture: the gutter, the status line, the rule between windows
       (line-number         "#687272" nil       nil)
       (line-number-current "#586e75" nil       ("bold"))
       (mode-line           "#073642" "#eee8d5" ("bold"))
       (mode-line-inactive  "#485c63" "#eee8d5" nil)
       (window-separator    "#93a1a1" nil       nil)

       ;; The menus a terminal draws: the bar and its boxes as the status
       ;; line, the entry the keys are on in the accent, one greyed out dim
       (menu                "#586e75" "#eee8d5" nil)
       (menu-selected       "#fdf6e3" "#268bd2" ("bold"))
       (menu-disabled       "#93a1a1" "#eee8d5" nil)

       ;; The buttons of a question, in the colours of the menus.
       (dialog-button "#586e75" "#eee8d5" nil)
       (dialog-button-selected "#fdf6e3" "#268bd2" ("bold"))

       ;; The grammar
       (keyword             "#859900" nil       nil)
       (type                "#b58900" nil       nil)
       (function            "#268bd2" nil       nil)
       (builtin             "#2aa198" nil       nil)
       (string              "#2aa198" nil       nil)
       (comment             "#687272" nil       ("italic"))
       (doc-comment         "#667375" nil       ("italic"))
       (attribute           "#6c71c4" nil       nil)
       (preprocessor        "#cb4b16" nil       nil)
       (error               "#dc322f" nil       ("bold"))

       ;; Marks: search and replace, result listings, inline previews
       (replace-match       "#001b22" "#b58900" ("bold"))
       (lazy-highlight      "#001b22" "#2aa198" nil)
       (show-paren-match    "#fdf6e3" "#859900" ("bold"))
       (show-paren-mismatch "#fdf6e3" "#dc322f" ("bold"))
       (trailing-whitespace nil       "#dc322f" nil)
       (results-here        nil       "#eee8d5" nil)
       (results-target      nil       "#eee8d5" nil)
       ;; Findings: the spans a tool reported, and their signs in the gutter
       (finding-error       "#dc322f" nil       ("underline"))
       (finding-error-sign  "#dc322f" nil       ("bold"))
       (finding-warning     "#cb4b16" nil       ("underline"))
       (finding-warning-sign "#cb4b16" nil       ("bold"))
       (finding-info        "#268bd2" nil       ("underline"))
       (finding-info-sign   "#268bd2" nil       ("bold"))
       (finding-hint        "#93a1a1" nil       ("underline"))
       (finding-hint-sign   "#93a1a1" nil       ("bold"))
       (preview             "#93a1a1" nil       ("italic"))
       (completion-annotation "#485c63" nil       ("italic"))

       ;; `man' pages, which have no grammar -- only emphasis
       (manpage-bold        "#586e75" nil       ("bold"))
       (manpage-underline   "#2aa198" nil       ("underline"))

       ;; Diffs: lines added and removed, the words changed in them, the headers
       (diff-added           "#859900" nil       nil)
       (diff-removed         "#dc322f" nil       nil)
       (diff-changed         "#b58900" nil       nil)
       (diff-refine-added    "#fdf6e3" "#859900" nil)
       (diff-refine-removed  "#fdf6e3" "#dc322f" nil)
       (diff-header          "#687272" nil       nil)
       (diff-file-header     "#485c63" nil       ("bold"))
       (diff-hunk-header     "#2aa198" nil       nil)
       (diff-function        "#268bd2" nil       nil)

       ;; Two texts side by side: a tint of the page under the lines that differ,
       ;; a stronger one under their words
       (compare-removed      nil       "#f8d9c8" nil)
       (compare-added        nil       "#eae7bf" nil)
       (compare-removed-word nil       "#f4c3b4" nil)
       (compare-added-word   nil       "#d2d591" nil)
       (compare-filler       "#a4a79f" nil       nil)

       ;; A repository: titles, the branch, the one it follows, hashes
       (git-section          "#485c63" nil       ("bold"))
       (git-branch           "#2aa198" nil       ("bold"))
       (git-remote           "#859900" nil       nil)
       (git-hash             "#b58900" nil       nil)
       (git-commit-long      "#b58900" nil       ("underline"))

       ;; The history of a repository: tags, and when and by whom a commit was made
       (git-tag              "#b58900" nil       ("bold"))
       (git-date             "#687272" nil       nil)
       (git-author           "#268bd2" nil       nil)

       ;; The heading over the lines a commit has written
       (git-blame            "#57666a" "#dbe5e0" nil)

       ;; A conflict: the lines around its two versions, a tint of the page under each
       ;; and a stronger one under their words, and what was there before them
       (conflict-mark        "#485c63" "#d5d2c4" ("bold"))
       (conflict-upper       nil       "#dbe5e0" nil)
       (conflict-lower       nil       "#f1e5bf" nil)
       (conflict-base        nil       "#ebe6d5" nil)
       (conflict-upper-word  nil       "#b8d4de" nil)
       (conflict-lower-word  nil       "#e3cf91" nil)))
