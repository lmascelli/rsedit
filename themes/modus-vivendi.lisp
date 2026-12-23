;;; modus-vivendi --- high contrast on a dark page, inspired by Emacs Modus.

(put 'modus-vivendi-theme 'faces
     '((default               "#eceff6" "#10131a" nil)
       (region                "#ffffff" "#334e79" nil)
       (hl-line               nil       "#202635" nil)

       (line-number           "#a1aec3" nil       nil)
       (line-number-current   "#cce6ff" nil       ("bold"))
       (mode-line             "#091629" "#b9d8ff" ("bold"))
       (mode-line-inactive    "#c1cadd" "#2e3648" nil)
       (window-separator      "#8190a8" nil       nil)

       (menu                  "#eceff6" "#2e3648" nil)
       (menu-selected         "#091629" "#b9d8ff" ("bold"))
       (menu-disabled         "#adb4c6" "#2e3648" ("italic"))

       ;; The buttons of a question, in the colours of the menus.
       (dialog-button "#eceff6" "#2e3648" nil)
       (dialog-button-selected "#091629" "#b9d8ff" ("bold"))

       (keyword               "#eba6ff" nil       ("bold"))
       (type                  "#79e0f6" nil       nil)
       (function              "#96bdff" nil       nil)
       (builtin               "#d3afff" nil       nil)
       (string                "#88e6bd" nil       nil)
       (comment               "#a9b5cb" nil       ("italic"))
       (doc-comment           "#bdcee6" nil       ("italic"))
       (attribute             "#f4b3ef" nil       nil)
       (preprocessor          "#ffc698" nil       nil)
       (error                 "#ffadba" nil       ("bold"))

       (replace-match         "#261500" "#ffde76" ("bold"))
       (lazy-highlight        "#001c20" "#7be4dc" nil)
       (show-paren-match      "#082805" "#a0efb1" ("bold"))
       (show-paren-mismatch   "#48000e" "#ffadba" ("bold" "underline"))
       (trailing-whitespace   nil       "#842c42" nil)
       (results-here          "#ffffff" "#334e79" ("bold"))
       (results-target        "#eceff6" "#2a3a53" nil)

       (finding-error         "#ffadba" nil       ("underline"))
       (finding-error-sign    "#ffadba" nil       ("bold"))
       (finding-warning       "#ffd282" nil       ("underline"))
       (finding-warning-sign  "#ffd282" nil       ("bold"))
       (finding-info          "#96bdff" nil       ("underline"))
       (finding-info-sign     "#96bdff" nil       ("bold"))
       (finding-hint          "#88e6bd" nil       ("underline"))
       (finding-hint-sign     "#88e6bd" nil       ("bold"))

       (preview               "#a9b5cb" nil       ("italic"))
       (completion-annotation "#b9c6e0" nil       ("italic"))
       (manpage-bold          "#ffffff" nil       ("bold"))
       (manpage-underline     "#96bdff" nil       ("underline"))))
