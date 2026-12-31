;;; tango-dark --- The GNOME Tango palette, as a dark theme.
;;;
;;; Not an editor theme to begin with: Tango was the 2005 icon palette for the
;;; free desktop, nine hues in three tints each, drawn up so that artwork from
;;; different hands would look like one set. Terminals adopted the twelve
;;; brightest as their sixteen-colour defaults, which is why this looks
;;; familiar on a machine you have never configured.
;;;
;;; The oldest palette here, and the only one in the bundle that was designed
;;; for something other than reading code.
;;;
;;; Entry format: (FACE FOREGROUND BACKGROUND ATTRIBUTES) -- the same four
;;; arguments `set-face' takes, so a theme is written the way a face is set.

(put 'tango-dark-theme 'faces
     '(;; The page itself
       (default             "#d3d7cf" "#2e3436" nil)
       (region              nil       "#204a87" nil)
       (hl-line             nil       "#3b4245" nil)

       ;; Furniture: the gutter, the status line, the rule between windows
       (line-number         "#9a9c97" nil       nil)
       (line-number-current "#eeeeec" nil       ("bold"))
       (mode-line           "#eeeeec" "#555753" ("bold"))
       (mode-line-inactive  "#babdb6" "#3b4245" nil)
       (window-separator    "#555753" nil       nil)

       ;; The menus a terminal draws: the bar and its boxes as the status
       ;; line, the entry the keys are on in the accent, one greyed out dim
       (menu                "#eeeeec" "#555753" nil)
       (menu-selected       "#2e3436" "#729fcf" ("bold"))
       (menu-disabled       "#888a85" "#555753" nil)

       ;; The buttons of a question, in the colours of the menus.
       (dialog-button "#eeeeec" "#555753" nil)
       (dialog-button-selected "#2e3436" "#729fcf" ("bold"))

       ;; The grammar
       (keyword             "#729fcf" nil       ("bold"))
       (type                "#8ae234" nil       nil)
       (function            "#fce94f" nil       nil)
       (builtin             "#ad7fa8" nil       nil)
       (string              "#e9b96e" nil       nil)
       (comment             "#9a9c97" nil       ("italic"))
       (doc-comment         "#babdb6" nil       ("italic"))
       (attribute           "#ad7fa8" nil       nil)
       (preprocessor        "#fcaf3e" nil       nil)
       (error               "#ef2929" nil       ("bold"))

       ;; Marks: search and replace, result listings, inline previews
       (replace-match       "#191c1e" "#c4a000" ("bold"))
       (lazy-highlight      "#191c1e" "#729fcf" nil)
       (show-paren-match    "#2e3436" "#8ae234" ("bold"))
       (show-paren-mismatch "#eeeeec" "#a40000" ("bold"))
       (trailing-whitespace nil       "#a40000" nil)
       (results-here        nil       "#204a87" nil)
       (results-target      nil       "#555753" nil)
       ;; Findings: the spans a tool reported, and their signs in the gutter
       (finding-error       "#ef2929" nil       ("underline"))
       (finding-error-sign  "#ef2929" nil       ("bold"))
       (finding-warning     "#fcaf3e" nil       ("underline"))
       (finding-warning-sign "#fcaf3e" nil       ("bold"))
       (finding-info        "#729fcf" nil       ("underline"))
       (finding-info-sign   "#729fcf" nil       ("bold"))
       (finding-hint        "#888a85" nil       ("underline"))
       (finding-hint-sign   "#888a85" nil       ("bold"))
       (preview             "#888a85" nil       ("italic"))
       (completion-annotation "#babdb6" nil       ("italic"))

       ;; `man' pages, which have no grammar -- only emphasis
       (manpage-bold        "#eeeeec" nil       ("bold"))
       (manpage-underline   "#ad7fa8" nil       ("underline"))

       ;; Diffs: lines added and removed, the words changed in them, the headers
       (diff-added           "#8ae234" nil       nil)
       (diff-removed         "#ef2929" nil       nil)
       (diff-changed         "#fce94f" nil       nil)
       (diff-refine-added    "#2e3436" "#8ae234" nil)
       (diff-refine-removed  "#2e3436" "#ef2929" nil)
       (diff-header          "#9a9c97" nil       nil)
       (diff-file-header     "#d3d7cf" nil       ("bold"))
       (diff-hunk-header     "#ad7fa8" nil       nil)
       (diff-function        "#729fcf" nil       nil)

       ;; Two texts side by side: a tint of the page under the lines that differ,
       ;; a stronger one under their words
       (compare-removed      nil       "#4d3234" nil)
       (compare-added        nil       "#3d5036" nil)
       (compare-removed-word nil       "#733031" nil)
       (compare-added-word   nil       "#486535" nil)
       (compare-filler       "#6f7270" nil       nil)

       ;; A repository: titles, the branch, the one it follows, hashes
       (git-section          "#d3d7cf" nil       ("bold"))
       (git-branch           "#ad7fa8" nil       ("bold"))
       (git-remote           "#8ae234" nil       nil)
       (git-hash             "#fce94f" nil       nil)
       (git-commit-long      "#fce94f" nil       ("underline"))

       ;; The history of a repository: tags, and when and by whom a commit was made
       (git-tag              "#fce94f" nil       ("bold"))
       (git-date             "#9a9c97" nil       nil)
       (git-author           "#729fcf" nil       nil)

       ;; The heading over the lines a commit has written
       (git-blame            "#b1b4ad" "#39454e" nil)

       ;; A conflict: the lines around its two versions, a tint of the page under each
       ;; and a stronger one under their words, and what was there before them
       (conflict-mark        "#d3d7cf" "#535757" ("bold"))
       (conflict-upper       nil       "#39454e" nil)
       (conflict-lower       nil       "#494c39" nil)
       (conflict-base        nil       "#3b4042" nil)
       (conflict-upper-word  nil       "#465b6d" nil)
       (conflict-lower-word  nil       "#5f5f3c" nil)))
