;;; monokai --- Wimer Hazenberg's high-saturation classic.
;;;
;;; The scheme that made syntax colouring look deliberate rather than
;;; accidental, by way of TextMate in 2006. Its signature is the pink-green
;;; pairing: keywords in #f92672, everything declared in #a6e22e, and a
;;; yellow-olive for strings that keeps them out of the way of both.
;;;
;;; High saturation on a near-black warm ground, which is the opposite bet to
;;; Solarized's and is why the two are usually argued about together.
;;;
;;; Entry format: (FACE FOREGROUND BACKGROUND ATTRIBUTES) -- the same four
;;; arguments `set-face' takes, so a theme is written the way a face is set.

(put 'monokai-theme 'faces
     '(;; The page itself
       (default             "#f8f8f2" "#272822" nil)
       (region              nil       "#49483e" nil)
       (hl-line             nil       "#3e3d32" nil)

       ;; Furniture: the gutter, the status line, the rule between windows
       (line-number         "#928f80" nil       nil)
       (line-number-current "#ffffff" nil       ("bold"))
       (mode-line           "#f8f8f2" "#49483e" ("bold"))
       (mode-line-inactive  "#b5b197" "#3e3d32" nil)
       (window-separator    "#49483e" nil       nil)

       ;; The menus a terminal draws: the bar and its boxes as the status
       ;; line, the entry the keys are on in the accent, one greyed out dim
       (menu                "#f8f8f2" "#49483e" nil)
       (menu-selected       "#272822" "#66d9ef" ("bold"))
       (menu-disabled       "#75715e" "#49483e" nil)

       ;; The buttons of a question, in the colours of the menus.
       (dialog-button "#f8f8f2" "#49483e" nil)
       (dialog-button-selected "#272822" "#66d9ef" ("bold"))

       ;; The grammar
       (keyword             "#f92672" nil       nil)
       (type                "#66d9ef" nil       nil)
       (function            "#a6e22e" nil       nil)
       (builtin             "#ae81ff" nil       nil)
       (string              "#e6db74" nil       nil)
       (comment             "#928f80" nil       ("italic"))
       (doc-comment         "#8f908a" nil       ("italic"))
       (attribute           "#ae81ff" nil       nil)
       (preprocessor        "#fd971f" nil       nil)
       (error               "#f92672" nil       ("bold"))

       ;; Marks: search and replace, result listings, inline previews
       (replace-match       "#272822" "#fd971f" ("bold"))
       (lazy-highlight      "#272822" "#66d9ef" nil)
       (show-paren-match    "#272822" "#a6e22e" ("bold"))
       (show-paren-mismatch "#f8f8f2" "#f92672" ("bold"))
       (trailing-whitespace nil       "#f92672" nil)
       (results-here        nil       "#49483e" nil)
       (results-target      nil       "#3e3d32" nil)
       ;; Findings: the spans a tool reported, and their signs in the gutter
       (finding-error       "#f92672" nil       ("underline"))
       (finding-error-sign  "#f92672" nil       ("bold"))
       (finding-warning     "#fd971f" nil       ("underline"))
       (finding-warning-sign "#fd971f" nil       ("bold"))
       (finding-info        "#66d9ef" nil       ("underline"))
       (finding-info-sign   "#66d9ef" nil       ("bold"))
       (finding-hint        "#75715e" nil       ("underline"))
       (finding-hint-sign   "#75715e" nil       ("bold"))
       (preview             "#75715e" nil       ("italic"))
       (completion-annotation "#b5b197" nil       ("italic"))

       ;; `man' pages, which have no grammar -- only emphasis
       (manpage-bold        "#ffffff" nil       ("bold"))
       (manpage-underline   "#ae81ff" nil       ("underline"))

       ;; Diffs: lines added and removed, the words changed in them, the headers
       (diff-added           "#a6e22e" nil       nil)
       (diff-removed         "#f92672" nil       nil)
       (diff-changed         "#e6db74" nil       nil)
       (diff-refine-added    "#272822" "#a6e22e" nil)
       (diff-refine-removed  "#272822" "#f92672" nil)
       (diff-header          "#928f80" nil       nil)
       (diff-file-header     "#f8f8f2" nil       ("bold"))
       (diff-hunk-header     "#ae81ff" nil       nil)
       (diff-function        "#66d9ef" nil       nil)

       ;; Two texts side by side: a tint of the page under the lines that differ,
       ;; a stronger one under their words
       (compare-removed      nil       "#49282f" nil)
       (compare-added        nil       "#3b4624" nil)
       (compare-removed-word nil       "#73273f" nil)
       (compare-added-word   nil       "#556b26" nil)
       (compare-filler       "#67665a" nil       nil)

       ;; A repository: titles, the branch, the one it follows, hashes
       (git-section          "#f8f8f2" nil       ("bold"))
       (git-branch           "#ae81ff" nil       ("bold"))
       (git-remote           "#a6e22e" nil       nil)
       (git-hash             "#e6db74" nil       nil)
       (git-commit-long      "#e6db74" nil       ("underline"))

       ;; The history of a repository: tags, and when and by whom a commit was made
       (git-tag              "#e6db74" nil       ("bold"))
       (git-date             "#928f80" nil       nil)
       (git-author           "#66d9ef" nil       nil)

       ;; The heading over the lines a commit has written
       (git-blame            "#b1aea2" "#314443" nil)

       ;; A conflict: the lines around its two versions, a tint of the page under each
       ;; and a stronger one under their words, and what was there before them
       (conflict-mark        "#f8f8f2" "#4b4b42" ("bold"))
       (conflict-upper       nil       "#314443" nil)
       (conflict-lower       nil       "#46452f" nil)
       (conflict-base        nil       "#34342d" nil)
       (conflict-upper-word  nil       "#3e686c" nil)
       (conflict-lower-word  nil       "#6c6840" nil)))
