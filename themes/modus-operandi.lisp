;;; modus-operandi --- high contrast on a light page, inspired by Emacs Modus.

(put 'modus-operandi-theme 'faces
     '((default               "#151722" "#ffffff" nil)
       (region                "#101628" "#b5d8ff" nil)
       (hl-line               nil       "#f0f3f9" nil)

       (line-number           "#536078" nil       nil)
       (line-number-current   "#00376a" nil       ("bold"))
       (mode-line             "#ffffff" "#263556" ("bold"))
       (mode-line-inactive    "#424e64" "#e2e7ef" nil)
       (window-separator      "#737c90" nil       nil)

       (menu                  "#16213a" "#e2e7ef" nil)
       (menu-selected         "#ffffff" "#003e85" ("bold"))
       (menu-disabled         "#586174" "#e2e7ef" ("italic"))

       ;; The buttons of a question, in the colours of the menus.
       (dialog-button "#16213a" "#e2e7ef" nil)
       (dialog-button-selected "#ffffff" "#003e85" ("bold"))

       (keyword               "#6f087a" nil       ("bold"))
       (type                  "#004c69" nil       nil)
       (function              "#003d94" nil       nil)
       (builtin               "#643398" nil       nil)
       (string                "#005c42" nil       nil)
       (comment               "#515b70" nil       ("italic"))
       (doc-comment           "#3c506f" nil       ("italic"))
       (attribute             "#713776" nil       nil)
       (preprocessor          "#843707" nil       nil)
       (error                 "#9e1120" nil       ("bold"))

       (replace-match         "#291600" "#ffda58" ("bold"))
       (lazy-highlight        "#002822" "#82edda" nil)
       (show-paren-match      "#08390c" "#b2f1ac" ("bold"))
       (show-paren-mismatch   "#830017" "#ffd7df" ("bold" "underline"))
       (trailing-whitespace   nil       "#ffa8b6" nil)
       (results-here          "#001e47" "#b5d8ff" ("bold"))
       (results-target        "#151722" "#e1edff" nil)

       (finding-error         "#9e1120" nil       ("underline"))
       (finding-error-sign    "#9e1120" nil       ("bold"))
       (finding-warning       "#804200" nil       ("underline"))
       (finding-warning-sign  "#804200" nil       ("bold"))
       (finding-info          "#003d94" nil       ("underline"))
       (finding-info-sign     "#003d94" nil       ("bold"))
       (finding-hint          "#005c42" nil       ("underline"))
       (finding-hint-sign     "#005c42" nil       ("bold"))

       (preview               "#515b70" nil       ("italic"))
       (completion-annotation "#475574" nil       ("italic"))
       (manpage-bold          "#121727" nil       ("bold"))
       (manpage-underline     "#003d94" nil       ("underline"))))
