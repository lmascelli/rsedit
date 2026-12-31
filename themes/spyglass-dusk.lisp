;;; spyglass-dusk --- the evening sky the pickers of spyglass were drawn for.
;;;
;;; A deep indigo page, text the colour of moonlit paper, and six accents
;;; that keep their distance from each other on the wheel: violet for what
;;; the language says, blue for what you call, amber for what things are,
;;; green for what is quoted, rose for what is built in and teal for what
;;; the compiler is told. The frames of the pickers are a dim blue-grey, so
;;; that the coloured labels on them carry the eye.
;;;
;;; Entry format: (FACE FOREGROUND BACKGROUND ATTRIBUTES) -- the same four
;;; arguments `set-face' takes, so a theme is written the way a face is set.

(put 'spyglass-dusk-theme 'faces
     '(;; The page itself
       (default             "#d6d8ef" "#191a2c" nil)
       (region              nil       "#34375a" nil)
       (hl-line             nil       "#222439" nil)

       ;; Furniture: the gutter, the status line, the rule between windows
       (line-number         "#7d81a6" nil       nil)
       (line-number-current "#f2c879" nil       ("bold"))
       (mode-line           "#d6d8ef" "#2a2c47" ("bold"))
       (mode-line-inactive  "#8a90bc" "#202238" nil)
       (mode-line-buffer    "#c49bf5" nil       ("bold"))
       (mode-line-mode      "#7ab0f8" nil       nil)
       (mode-line-position  "#8a90bc" nil       nil)
       (mode-line-project   "#9fd99a" nil       ("bold"))
       (window-separator    "#34375a" nil       nil)
       (tab-bar             "#8a90bc" "#151626" nil)
       (tab-bar-tab         "#191a2c" "#c49bf5" ("bold"))
       (tab-bar-tab-inactive "#8a90bc" "#202238" nil)

       ;; The menus a terminal draws
       (menu                "#d6d8ef" "#202238" nil)
       (menu-selected       "#191a2c" "#7ab0f8" ("bold"))
       (menu-disabled       "#565a7e" "#202238" nil)

       ;; The grammar
       (keyword             "#c49bf5" nil       nil)
       (type                "#f2c879" nil       nil)
       (function            "#7ab0f8" nil       nil)
       (builtin             "#f28fad" nil       nil)
       (string              "#9fd99a" nil       nil)
       (comment             "#7d81a6" nil       ("italic"))
       (doc-comment         "#8a90bc" nil       ("italic"))
       (attribute           "#7fd8d4" nil       nil)
       (preprocessor        "#7fd8d4" nil       nil)
       (error               "#f2787f" nil       ("bold"))

       ;; Marks: search and replace, result listings, inline previews
       (replace-match       "#191a2c" "#f2c879" ("bold"))
       (lazy-highlight      "#191a2c" "#7ab0f8" nil)
       (isearch-current     "#191a2c" "#f28fad" ("bold"))
       (show-paren-match    "#191a2c" "#9fd99a" ("bold"))
       (show-paren-mismatch "#d6d8ef" "#f2787f" ("bold"))
       (trailing-whitespace nil       "#f2787f" nil)
       (results-here        nil       "#34375a" nil)
       (results-target      nil       "#222439" nil)
       (finding-error       "#f2787f" nil       ("underline"))
       (finding-error-sign  "#f2787f" nil       ("bold"))
       (finding-warning     "#f2c879" nil       ("underline"))
       (finding-warning-sign "#f2c879" nil      ("bold"))
       (finding-info        "#7ab0f8" nil       ("underline"))
       (finding-info-sign   "#7ab0f8" nil       ("bold"))
       (finding-hint        "#6f749d" nil       ("underline"))
       (finding-hint-sign   "#6f749d" nil       ("bold"))
       (preview             "#8a90bc" nil       ("italic"))
       (completion-match    "#f2c879" nil       ("bold"))
       (completion-annotation "#7d81a6" nil     ("italic"))
       (manpage-bold        "#f2c879" nil       ("bold"))
       (manpage-underline   "#7fd8d4" nil       ("underline"))

       ;; The pickers
       (spyglass-border        "#3d4066" nil       nil)
       (spyglass-prompt-border "#7ab0f8" nil       nil)
       (spyglass-title         "#191a2c" "#7ab0f8" ("bold"))
       (spyglass-results-title "#191a2c" "#c49bf5" ("bold"))
       (spyglass-preview-title "#191a2c" "#9fd99a" ("bold"))
       (spyglass-prompt-prefix "#f28fad" nil       ("bold"))
       (spyglass-counter       "#7d81a6" nil       nil)
       (spyglass-hint          "#565a7e" nil       nil)
       (spyglass-selection     "#eef0ff" "#2c2e4c" ("bold"))
       (spyglass-caret         "#f28fad" "#2c2e4c" ("bold"))
       (spyglass-match         "#f2c879" nil       ("bold"))
       (spyglass-mark          "#f28fad" nil       ("bold"))
       (spyglass-annotation    "#7d81a6" nil       nil)
       (spyglass-preview-line  nil       "#34375a" nil)
       (spyglass-line-number   "#7d81a6" nil       nil)
       (spyglass-empty         "#7d81a6" nil       ("italic"))
       (spyglass-icon          "#7ab0f8" nil       nil)
       (spyglass-icon-directory "#7ab0f8" nil      nil)
       (spyglass-icon-code     "#f2a375" nil       nil)
       (spyglass-icon-lisp     "#c49bf5" nil       nil)
       (spyglass-icon-text     "#9fd99a" nil       nil)
       (spyglass-icon-config   "#f2c879" nil       nil)
       (spyglass-icon-script   "#7fd8d4" nil       nil)
       (spyglass-icon-media    "#f28fad" nil       nil)
       (spyglass-icon-special  "#6f749d" nil       nil)
       (spyglass-logo-1        "#c49bf5" nil       ("bold"))
       (spyglass-logo-2        "#a9a5f7" nil       ("bold"))
       (spyglass-logo-3        "#8eaaf8" nil       ("bold"))
       (spyglass-logo-4        "#7ab0f8" nil       ("bold"))
       (spyglass-logo-5        "#7cc4e6" nil       ("bold"))
       (spyglass-logo-6        "#7fd8d4" nil       ("bold"))
       (spyglass-dashboard-key "#191a2c" "#f28fad" ("bold"))
       (spyglass-dashboard-heading "#c49bf5" nil   ("bold"))

       ;; Diffs: lines added and removed, the words changed in them, the headers
       (diff-added           "#9fd99a" nil       nil)
       (diff-removed         "#f2787f" nil       nil)
       (diff-changed         "#f2c879" nil       nil)
       (diff-refine-added    "#191a2c" "#9fd99a" nil)
       (diff-refine-removed  "#191a2c" "#f2787f" nil)
       (diff-header          "#7d81a6" nil       nil)
       (diff-file-header     "#d6d8ef" nil       ("bold"))
       (diff-hunk-header     "#7fd8d4" nil       nil)
       (diff-function        "#7ab0f8" nil       nil)

       ;; Two texts side by side: a tint of the page under the lines that differ,
       ;; a stronger one under their words
       (compare-removed      nil       "#3c2939" nil)
       (compare-added        nil       "#2e393e" nil)
       (compare-removed-word nil       "#673c4a" nil)
       (compare-added-word   nil       "#495f54" nil)
       (compare-filler       "#555875" nil       nil)

       ;; A repository: titles, the branch, the one it follows, hashes
       (git-section          "#d6d8ef" nil       ("bold"))
       (git-branch           "#7fd8d4" nil       ("bold"))
       (git-remote           "#9fd99a" nil       nil)
       (git-hash             "#f2c879" nil       nil)
       (git-commit-long      "#f2c879" nil       ("underline"))

       ;; The history of a repository: tags, and when and by whom a commit was made
       (git-tag              "#f2c879" nil       ("bold"))
       (git-date             "#7d81a6" nil       nil)
       (git-author           "#7ab0f8" nil       nil)

       ;; The heading over the lines a commit has written
       (git-blame            "#989bbc" "#29324d" nil)

       ;; A conflict: the lines around its two versions, a tint of the page under each
       ;; and a stronger one under their words, and what was there before them
       (conflict-mark        "#d6d8ef" "#3b3d55" ("bold"))
       (conflict-upper       nil       "#29324d" nil)
       (conflict-lower       nil       "#3c3638" nil)
       (conflict-base        nil       "#25263b" nil)
       (conflict-upper-word  nil       "#3c5075" nil)
       (conflict-lower-word  nil       "#675948" nil)))
