;;; tomorrow-night --- Chris Kempson's restrained dark theme.
;;;
;;; The scheme Base16 grew out of: eight greys and eight accents, specified as
;;; a *structure* rather than as a list, so the same design could be rebuilt
;;; for any editor. Most schemes with sixteen slots inherit that idea from
;;; here.
;;;
;;; Muted throughout -- no accent exceeds about 70% saturation -- which makes
;;; it the quietest of the three near-black themes in this bundle.
;;;
;;; Entry format: (FACE FOREGROUND BACKGROUND ATTRIBUTES) -- the same four
;;; arguments `set-face' takes, so a theme is written the way a face is set.

(put 'tomorrow-night-theme 'faces
     '(;; The page itself
       (default             "#c5c8c6" "#1d1f21" nil)
       (region              nil       "#373b41" nil)
       (hl-line             nil       "#282a2e" nil)

       ;; Furniture: the gutter, the status line, the rule between windows
       (line-number         "#969896" nil       nil)
       (line-number-current "#e0e0e0" nil       ("bold"))
       (mode-line           "#c5c8c6" "#282a2e" ("bold"))
       (mode-line-inactive  "#969896" "#282a2e" nil)
       (window-separator    "#373b41" nil       nil)

       ;; The menus a terminal draws: the bar and its boxes as the status
       ;; line, the entry the keys are on in the accent, one greyed out dim
       (menu                "#c5c8c6" "#282a2e" nil)
       (menu-selected       "#1d1f21" "#81a2be" ("bold"))
       (menu-disabled       "#969896" "#282a2e" nil)

       ;; The buttons of a question, in the colours of the menus.
       (dialog-button "#c5c8c6" "#282a2e" nil)
       (dialog-button-selected "#1d1f21" "#81a2be" ("bold"))

       ;; The grammar
       (keyword             "#b294bb" nil       nil)
       (type                "#f0c674" nil       nil)
       (function            "#81a2be" nil       nil)
       (builtin             "#8abeb7" nil       nil)
       (string              "#b5bd68" nil       nil)
       (comment             "#969896" nil       ("italic"))
       (doc-comment         "#b4b7b4" nil       ("italic"))
       (attribute           "#de935f" nil       nil)
       (preprocessor        "#de935f" nil       nil)
       (error               "#cc6666" nil       ("bold"))

       ;; Marks: search and replace, result listings, inline previews
       (replace-match       "#1d1f21" "#f0c674" ("bold"))
       (lazy-highlight      "#1d1f21" "#81a2be" nil)
       (show-paren-match    "#1d1f21" "#b5bd68" ("bold"))
       (show-paren-mismatch "#c5c8c6" "#cc6666" ("bold"))
       (trailing-whitespace nil       "#cc6666" nil)
       (results-here        nil       "#373b41" nil)
       (results-target      nil       "#282a2e" nil)
       ;; Findings: the spans a tool reported, and their signs in the gutter
       (finding-error       "#cc6666" nil       ("underline"))
       (finding-error-sign  "#cc6666" nil       ("bold"))
       (finding-warning     "#de935f" nil       ("underline"))
       (finding-warning-sign "#de935f" nil       ("bold"))
       (finding-info        "#81a2be" nil       ("underline"))
       (finding-info-sign   "#81a2be" nil       ("bold"))
       (finding-hint        "#969896" nil       ("underline"))
       (finding-hint-sign   "#969896" nil       ("bold"))
       (preview             "#969896" nil       ("italic"))
       (completion-annotation "#969896" nil       ("italic"))

       ;; `man' pages, which have no grammar -- only emphasis
       (manpage-bold        "#e0e0e0" nil       ("bold"))
       (manpage-underline   "#8abeb7" nil       ("underline"))))
