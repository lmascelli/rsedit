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
       (manpage-underline   "#81a1c1" nil       ("underline"))))
