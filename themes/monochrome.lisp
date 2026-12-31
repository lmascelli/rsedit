;;; monochrome --- no colour at all, only emphasis.
;;;
;;; Every face is given an attribute and no colour, so the editor reads the
;;; same on a white terminal, a black one, a projector and a printout. It is
;;; also the strongest test of the theme system: a theme must be able to say
;;; \"bold\" where it cannot say \"blue\".
;;;
;;; A theme file is data. Loading it defines a symbol and changes nothing;
;;; `select-theme' is what applies it.

(put 'monochrome-theme 'faces
     ;; Each entry is (FACE FOREGROUND BACKGROUND ATTRIBUTES), which is what
     ;; `set-face' takes -- so a theme is written the way a face is set, and
     ;; there is no second vocabulary to learn.
     '((keyword     nil nil ("bold"))
       (type        nil nil ("underline"))
       (function    nil nil ("bold"))
       (builtin     nil nil ("bold"))
       (comment     nil nil ("italic"))
       (doc-comment nil nil ("italic"))
       (string      nil nil ("italic"))
       (attribute   nil nil ("italic"))
       (preprocessor nil nil ("bold"))
       (error       nil nil ("bold" "underline"))

       ;; The editor's own furniture. Reverse video rather than an attribute:
       ;; these are areas rather than words, and an area has to be visible as
       ;; a shape.
       (region             nil nil ("reverse"))
       ;; Bold, not reverse: the line point is on is where the text is read,
       ;; and the words coloured in it are drawn over it.
       (hl-line            nil nil ("underline"))
       (mode-line          nil nil ("reverse"))
       (mode-line-inactive nil nil ("bold"))
       (window-separator   nil nil ("bold"))

       ;; The menus a terminal draws. Reverse for the bar and the boxes,
       ;; which are areas; the entry the keys are on stands out of them
       ;; by not being reversed.
       (menu               nil nil ("reverse"))
       (menu-selected      nil nil ("bold"))
       (menu-disabled      nil nil ("reverse" "italic"))

       ;; The marks other modules make. Reverse, for the same reason.
       (manpage-bold       nil nil ("bold"))
       (manpage-underline  nil nil ("underline"))
       (results-here       nil nil ("reverse"))
       (results-target     nil nil ("reverse"))
       ;; Findings: the spans a tool reported, and their signs in the gutter
       (finding-error      nil nil ("bold" "underline"))
       (finding-error-sign nil nil ("bold"))
       (finding-warning    nil nil ("underline"))
       (finding-warning-sign nil nil ("bold"))
       (finding-info       nil nil ("underline"))
       (finding-info-sign  nil nil ("bold"))
       (finding-hint       nil nil ("underline"))
       (finding-hint-sign  nil nil ("bold"))
       (replace-match      nil nil ("bold" "reverse"))
       (lazy-highlight     nil nil ("bold" "underline"))
       (show-paren-match   nil nil ("bold" "reverse"))
       (show-paren-mismatch nil nil ("bold" "underline" "reverse"))
       (trailing-whitespace nil nil ("reverse"))
       (preview            nil nil ("italic"))
       (completion-annotation nil nil ("italic"))

       ;; Diffs: the sign before each line says what was added and what removed
       (diff-added         nil nil ("bold"))
       (diff-removed       nil nil ("italic"))
       (diff-changed       nil nil ("underline"))
       (diff-refine-added  nil nil ("bold" "reverse"))
       (diff-refine-removed nil nil ("reverse"))
       (diff-header        nil nil ("italic"))
       (diff-file-header   nil nil ("bold"))
       (diff-hunk-header   nil nil ("underline"))
       (diff-function      nil nil ("italic"))

       ;; Two texts side by side: the sign in the margin says which lines differ
       (compare-removed    nil nil nil)
       (compare-added      nil nil nil)
       (compare-removed-word nil nil ("underline" "bold"))
       (compare-added-word nil nil ("underline" "bold"))
       (compare-filler     nil nil nil)

       ;; A repository: titles, the branch, the one it follows, hashes
       (git-section        nil nil ("bold"))
       (git-branch         nil nil ("bold"))
       (git-remote         nil nil ("italic"))
       (git-hash           nil nil ("underline"))
       (git-commit-long    nil nil ("underline"))

       ;; The history of a repository: tags, and when and by whom a commit was made
       (git-tag            nil nil ("bold" "underline"))
       (git-date           nil nil ("italic"))
       (git-author         nil nil nil)

       ;; The heading over the lines a commit has written
       (git-blame          nil nil ("italic" "underline"))

       ;; A conflict: the lines around its two versions, the two, what was there before
       (conflict-mark      nil nil ("bold" "underline"))
       (conflict-upper     nil nil nil)
       (conflict-lower     nil nil nil)
       (conflict-base      nil nil ("italic"))
       (conflict-upper-word nil nil ("bold" "reverse"))
       (conflict-lower-word nil nil ("bold" "reverse"))))
