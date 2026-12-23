;;; gruvbox-dark --- morhetz's retro groove: warm, low-contrast, dark.
;;;
;;; Built the other way round from Solarized: the backgrounds are warm brown-grey
;;; rather than neutral, and every accent is offered in a faded and a bright
;;; version. The bright ones are used here, on bg0 -- the pairing the author
;;; calls `dark medium'.
;;;
;;; The warmth is the point. A long session on #282828 is easier than on a
;;; neutral #1e1e1e at the same lightness, which is a claim about eyes rather
;;; than about colour theory.
;;;
;;; Entry format: (FACE FOREGROUND BACKGROUND ATTRIBUTES) -- the same four
;;; arguments `set-face' takes, so a theme is written the way a face is set.

(put 'gruvbox-dark-theme 'faces
     '(;; The page itself
       (default             "#ebdbb2" "#282828" nil)
       (region              nil       "#504945" nil)
       (hl-line             nil       "#3c3836" nil)

       ;; Furniture: the gutter, the status line, the rule between windows
       (line-number         "#9b8d7f" nil       nil)
       (line-number-current "#fbf1c7" nil       ("bold"))
       (mode-line           "#ebdbb2" "#3c3836" ("bold"))
       (mode-line-inactive  "#bdae93" "#3c3836" nil)
       (window-separator    "#665c54" nil       nil)

       ;; The menus a terminal draws: the bar and its boxes as the status
       ;; line, the entry the keys are on in the accent, one greyed out dim
       (menu                "#ebdbb2" "#3c3836" nil)
       (menu-selected       "#282828" "#83a598" ("bold"))
       (menu-disabled       "#928374" "#3c3836" nil)

       ;; The buttons of a question, in the colours of the menus.
       (dialog-button "#ebdbb2" "#3c3836" nil)
       (dialog-button-selected "#282828" "#83a598" ("bold"))

       ;; The grammar
       (keyword             "#fb4934" nil       ("bold"))
       (type                "#fabd2f" nil       nil)
       (function            "#b8bb26" nil       nil)
       (builtin             "#8ec07c" nil       nil)
       (string              "#b8bb26" nil       nil)
       (comment             "#9b8d7f" nil       ("italic"))
       (doc-comment         "#a89984" nil       ("italic"))
       (attribute           "#d3869b" nil       nil)
       (preprocessor        "#fe8019" nil       nil)
       (error               "#fb4934" nil       ("bold"))

       ;; Marks: search and replace, result listings, inline previews
       (replace-match       "#282828" "#d79921" ("bold"))
       (lazy-highlight      "#282828" "#83a598" nil)
       (show-paren-match    "#282828" "#8ec07c" ("bold"))
       (show-paren-mismatch "#ebdbb2" "#cc241d" ("bold"))
       (trailing-whitespace nil       "#cc241d" nil)
       (results-here        nil       "#504945" nil)
       (results-target      nil       "#3c3836" nil)
       ;; Findings: the spans a tool reported, and their signs in the gutter
       (finding-error       "#fb4934" nil       ("underline"))
       (finding-error-sign  "#fb4934" nil       ("bold"))
       (finding-warning     "#fe8019" nil       ("underline"))
       (finding-warning-sign "#fe8019" nil       ("bold"))
       (finding-info        "#83a598" nil       ("underline"))
       (finding-info-sign   "#83a598" nil       ("bold"))
       (finding-hint        "#928374" nil       ("underline"))
       (finding-hint-sign   "#928374" nil       ("bold"))
       (preview             "#928374" nil       ("italic"))
       (completion-annotation "#bdae93" nil       ("italic"))

       ;; `man' pages, which have no grammar -- only emphasis
       (manpage-bold        "#fbf1c7" nil       ("bold"))
       (manpage-underline   "#8ec07c" nil       ("underline"))))
