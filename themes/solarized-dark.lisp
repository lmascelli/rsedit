;;; solarized-dark --- Ethan Schoonover's 1:16 palette, dark.
;;;
;;; The one scheme designed rather than picked: sixteen tones chosen in CIELAB
;;; so that the eight accents hold the same perceived lightness, and the four
;;; background tones differ only in lightness. That is why no accent shouts
;;; over the others here, and why the light variant is this file with the two
;;; ends of the base ramp swapped.
;;;
;;; Published 2011 and still the reference point every later scheme is
;;; described against.
;;;
;;; Entry format: (FACE FOREGROUND BACKGROUND ATTRIBUTES) -- the same four
;;; arguments `set-face' takes, so a theme is written the way a face is set.

(put 'solarized-dark-theme 'faces
     '(;; The page itself
       (default             "#93a1a1" "#002b36" nil)
       (region              "#eee8d5" "#174c60" nil)
       (hl-line             nil       "#03303c" nil)

       ;; Furniture: the gutter, the status line, the rule between windows
       (line-number         "#809196" nil       nil)
       (line-number-current "#93a1a1" nil       ("bold"))
       (mode-line           "#eee8d5" "#073642" ("bold"))
       (mode-line-inactive  "#93a1a1" "#073642" nil)
       (window-separator    "#586e75" nil       nil)

       ;; The menus a terminal draws: the bar and its boxes as the status
       ;; line, the entry the keys are on in the accent, one greyed out dim
       (menu                "#eee8d5" "#073642" nil)
       (menu-selected       "#002b36" "#268bd2" ("bold"))
       (menu-disabled       "#586e75" "#073642" nil)

       ;; The buttons of a question, in the colours of the menus.
       (dialog-button "#eee8d5" "#073642" nil)
       (dialog-button-selected "#002b36" "#268bd2" ("bold"))

       ;; The grammar
       (keyword             "#859900" nil       nil)
       (type                "#b58900" nil       nil)
       (function            "#268bd2" nil       nil)
       (builtin             "#2aa198" nil       nil)
       (string              "#2aa198" nil       nil)
       (comment             "#809196" nil       ("italic"))
       (doc-comment         "#7f9198" nil       ("italic"))
       (attribute           "#6c71c4" nil       nil)
       (preprocessor        "#cb4b16" nil       nil)
       (error               "#dc322f" nil       ("bold"))

       ;; Marks: search and replace, result listings, inline previews
       (replace-match       "#001b22" "#b58900" ("bold"))
       (lazy-highlight      "#001b22" "#2aa198" nil)
       (show-paren-match    "#002b36" "#859900" ("bold"))
       (show-paren-mismatch "#fdf6e3" "#dc322f" ("bold"))
       (trailing-whitespace nil       "#dc322f" nil)
       (results-here        nil       "#073642" nil)
       (results-target      nil       "#073642" nil)
       ;; Findings: the spans a tool reported, and their signs in the gutter
       (finding-error       "#dc322f" nil       ("underline"))
       (finding-error-sign  "#dc322f" nil       ("bold"))
       (finding-warning     "#cb4b16" nil       ("underline"))
       (finding-warning-sign "#cb4b16" nil       ("bold"))
       (finding-info        "#268bd2" nil       ("underline"))
       (finding-info-sign   "#268bd2" nil       ("bold"))
       (finding-hint        "#586e75" nil       ("underline"))
       (finding-hint-sign   "#586e75" nil       ("bold"))
       (preview             "#586e75" nil       ("italic"))
       (completion-annotation "#93a1a1" nil       ("italic"))

       ;; `man' pages, which have no grammar -- only emphasis
       (manpage-bold        "#93a1a1" nil       ("bold"))
       (manpage-underline   "#2aa198" nil       ("underline"))))
