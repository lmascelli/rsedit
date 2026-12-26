;;; spyglass-core --- fuzzy pickers in framed floating windows, with a preview.
;;;
;;; A picker is three panes drawn over the frame: a prompt, the candidates
;;; that match what is typed in it, best first, and a preview of the one
;;; selected. Every pane has a rounded frame of its own, drawn here, with its
;;; title in a coloured label: the windows themselves are borderless
;;; (`make-floating-window' with :border nil), laid over one backdrop window
;;; that holds the frames.
;;;
;;; What a picker lists, how it shows each entry and what Return does with it
;;; is a source, defined with `spyglass-define-source'; spyglass-sources.lisp
;;; defines the ones that ship. One picker is open at a time.
;;; User manual: the `spyglass' page.
;;; Design: `doc/architettura-editor.typ, <mod-spyglass>`.

(require 'commands)
(require 'debug)

;; ---------------------------------------------------------------------------
;; Settings
;; ---------------------------------------------------------------------------

(defvar spyglass-layout 'horizontal
  "How a picker lays its panes out: horizontal, the prompt and the candidates
on the left and the preview on the right; vertical, the preview above them;
dropdown, a narrow column near the top of the frame with no preview. A frame
too narrow for the preview beside the list gets it above instead, and one too
small for it at all gets none.")

(defvar spyglass-width 0.9
  "How much of the frame's width a picker takes: a fraction, or a number of
columns from 2 up.")

(defvar spyglass-height 0.85
  "How much of the frame's height a picker takes: a fraction, or a number of
rows from 2 up.")

(defvar spyglass-preview-width 0.55
  "The share of a horizontal picker's width its preview takes.")

(defvar spyglass-prompt-position 'top
  "Where the prompt goes in its column: top, with the best candidate just
under it, or bottom, with the list upside down so that the best candidate
is still next to it.")

(defvar spyglass-border-style 'rounded
  "The frame drawn around each pane: rounded, square, double, heavy or none.")

(defvar spyglass-prompt-prefix "❯ "
  "What is drawn in front of the text typed at the prompt.")

(defvar spyglass-selection-caret "▌"
  "What marks the selected candidate, at the left edge of its row.")

(defvar spyglass-mark-sign "●"
  "What marks a candidate marked with Tab, for Return to act on them all.")

(defvar spyglass-icons 'unicode
  "The icons drawn before the candidates: unicode, glyphs every font has;
nerd, those of a Nerd Font, which the terminal or --font must have; nil, none.")

(defvar spyglass-preview-line-numbers t
  "Whether the preview of a file numbers its lines.")

(defvar spyglass-preview-max-size 1048576
  "The largest file, in bytes, the preview reads; a larger one says its size
instead.")

(defvar spyglass-preview-delay 0.05
  "Seconds without a key after which the preview, the frames and the
source follow a selection moved; 0 makes them follow at every move. While
a key is held down only the list moves, and the rest catches up when it is
let go.")

(defvar spyglass-show-hints t
  "Whether the frame of the list shows the keys that open the selection.")

(defvar spyglass-adapt-to-theme t
  "Whether the spyglass faces take their colours from the theme in force each
time one is applied, unless the theme names them itself.")

;; ---------------------------------------------------------------------------
;; Faces
;; ---------------------------------------------------------------------------
;;
;; Defaults for a dark page; `spyglass-adapt-faces' redraws them from the
;; theme in force.

(define-face 'spyglass-border "#585b70" nil)
(define-face 'spyglass-prompt-border "#89b4fa" nil)
(define-face 'spyglass-title "#1e1e2e" "#89b4fa" '("bold"))
(define-face 'spyglass-results-title "#1e1e2e" "#cba6f7" '("bold"))
(define-face 'spyglass-preview-title "#1e1e2e" "#a6e3a1" '("bold"))
(define-face 'spyglass-prompt-prefix "#f38ba8" nil '("bold"))
(define-face 'spyglass-counter "#7f849c" nil)
(define-face 'spyglass-hint "#7f849c" nil)
(define-face 'spyglass-selection "#cdd6f4" "#313244" '("bold"))
(define-face 'spyglass-caret "#f38ba8" "#313244" '("bold"))
(define-face 'spyglass-match "#f9e2af" nil '("bold"))
(define-face 'spyglass-mark "#fab387" nil '("bold"))
(define-face 'spyglass-annotation "#7f849c" nil)
(define-face 'spyglass-preview-line nil "#45475a")
(define-face 'spyglass-line-number "#585b70" nil)
(define-face 'spyglass-empty "#7f849c" nil '("italic"))
(define-face 'spyglass-icon "#89b4fa" nil)
(define-face 'spyglass-icon-directory "#89b4fa" nil)
(define-face 'spyglass-icon-code "#fab387" nil)
(define-face 'spyglass-icon-lisp "#cba6f7" nil)
(define-face 'spyglass-icon-text "#a6e3a1" nil)
(define-face 'spyglass-icon-config "#f9e2af" nil)
(define-face 'spyglass-icon-script "#94e2d5" nil)
(define-face 'spyglass-icon-media "#f5c2e7" nil)
(define-face 'spyglass-icon-special "#7f849c" nil)

(defun spyglass--colour (face side)
  "The colour FACE is drawn in now, its foreground when SIDE is 0 and its
background when 1, or nil when it leaves it to the terminal."
  (let ((colour (nth side (face-style face))))
    (if (and (stringp colour) (string-prefix-p "#" colour)) colour nil)))

(defun spyglass--theme-names-faces-p (theme)
  "Whether THEME, a theme's name, gives the spyglass faces styles of its own."
  (and theme
       (assq 'spyglass-border (get (intern (concat (format "%s" theme) "-theme")) 'faces))))

(defun spyglass-adapt-faces (&optional theme)
  "Draw the spyglass faces in the colours of the theme in force: the frames
in the colour of its line numbers, the prompt's in that of its functions,
the titles as labels in its keywords, strings and functions, the selection
on its current line. THEME, the theme in force by default, is left alone
when it names the faces itself, as is a page with no colours of its own. On
`enable-theme-functions'."
  (setq spyglass--selected-faces nil)
  (when (and spyglass-adapt-to-theme
             (not (spyglass--theme-names-faces-p
                   (or theme (if (boundp 'current-theme) current-theme nil)))))
    (let* ((page (spyglass--colour 'default 1))
           (text (spyglass--colour 'default 0))
           (accent (or (spyglass--colour 'function 0) (spyglass--colour 'keyword 0)))
           (keyword (or (spyglass--colour 'keyword 0) accent))
           (string (or (spyglass--colour 'string 0) accent))
           (warm (or (spyglass--colour 'builtin 0) (spyglass--colour 'type 0) keyword))
           (dim (or (spyglass--colour 'line-number 0) (spyglass--colour 'comment 0)))
           (comment (or (spyglass--colour 'comment 0) dim))
           (line (or (spyglass--colour 'hl-line 1) (spyglass--colour 'region 1)))
           (region (or (spyglass--colour 'region 1) line)))
      (when (and page accent)
        (set-face 'spyglass-border dim nil)
        (set-face 'spyglass-prompt-border accent nil)
        (set-face 'spyglass-title page accent '("bold"))
        (set-face 'spyglass-results-title page keyword '("bold"))
        (set-face 'spyglass-preview-title page string '("bold"))
        (set-face 'spyglass-prompt-prefix warm nil '("bold"))
        (set-face 'spyglass-counter comment nil)
        (set-face 'spyglass-hint comment nil)
        (set-face 'spyglass-annotation comment nil)
        (set-face 'spyglass-empty comment nil '("italic"))
        (set-face 'spyglass-line-number dim nil)
        (when line
          (set-face 'spyglass-selection text line '("bold"))
          (set-face 'spyglass-caret warm line '("bold")))
        (when region (set-face 'spyglass-preview-line nil region))
        (set-face 'spyglass-match (or (spyglass--colour 'type 0) warm) nil '("bold"))
        (set-face 'spyglass-mark warm nil '("bold"))
        (set-face 'spyglass-icon accent nil)
        (set-face 'spyglass-icon-directory accent nil)
        (set-face 'spyglass-icon-code warm nil)
        (set-face 'spyglass-icon-lisp keyword nil)
        (set-face 'spyglass-icon-text string nil)
        (set-face 'spyglass-icon-config (or (spyglass--colour 'type 0) warm) nil)
        (set-face 'spyglass-icon-script string nil)
        (set-face 'spyglass-icon-media keyword nil)
        (set-face 'spyglass-icon-special comment nil))))
  nil)

(add-hook nil "enable-theme-functions" 'spyglass-adapt-faces)

;; An overlay's face replaces the one under it, background and all: a matched
;; letter or an icon on the selected row is drawn in a face of its own, its
;; colour on the selection's background, made the first time it is needed.
(setq spyglass--selected-faces nil)

(defun spyglass--on-selection (face)
  "A face drawn as FACE is, on the background of spyglass-selection."
  (let ((known (assq face spyglass--selected-faces)))
    (if known
        (cdr known)
        (let* ((name (intern (concat (symbol-name face) "-on-selection")))
               (style (face-style face))
               (under (face-style 'spyglass-selection)))
          (set-face name (or (car style) (car under)) (nth 1 under)
                    (append (cdr (cdr style)) (cdr (cdr under))))
          (setq spyglass--selected-faces (cons (cons face name) spyglass--selected-faces))
          name))))

(defun spyglass--forget-selected-faces (&optional theme)
  "Make the faces of the selected row again from the faces as they are now."
  (setq spyglass--selected-faces nil))

(add-hook nil "enable-theme-functions" 'spyglass--forget-selected-faces)

;; ---------------------------------------------------------------------------
;; Icons
;; ---------------------------------------------------------------------------

(defvar spyglass-file-icons
  '(("Cargo.toml" "⚙" "" spyglass-icon-config)
    ("Makefile" "⚙" "" spyglass-icon-config)
    ("CMakeLists.txt" "⚙" "" spyglass-icon-config)
    ("LICENSE" "§" "" spyglass-icon-text)
    (directory "▸" "" spyglass-icon-directory)
    ("rs" "◆" "" spyglass-icon-code)
    ("c" "◆" "" spyglass-icon-code)
    ("h" "◆" "" spyglass-icon-code)
    ("cpp" "◆" "" spyglass-icon-code)
    ("hpp" "◆" "" spyglass-icon-code)
    ("zig" "◆" "" spyglass-icon-code)
    ("go" "◆" "" spyglass-icon-code)
    ("py" "◆" "" spyglass-icon-script)
    ("js" "◆" "" spyglass-icon-config)
    ("ts" "◆" "" spyglass-icon-directory)
    ("m" "◆" "" spyglass-icon-code)
    ("lisp" "λ" "" spyglass-icon-lisp)
    ("el" "λ" "" spyglass-icon-lisp)
    ("risp" "λ" "" spyglass-icon-lisp)
    ("md" "¶" "" spyglass-icon-text)
    ("org" "¶" "" spyglass-icon-text)
    ("txt" "≡" "" spyglass-icon-text)
    ("typ" "¶" "" spyglass-icon-text)
    ("pdf" "▤" "" spyglass-icon-media)
    ("toml" "◇" "" spyglass-icon-config)
    ("yaml" "◇" "" spyglass-icon-config)
    ("yml" "◇" "" spyglass-icon-config)
    ("json" "◇" "" spyglass-icon-config)
    ("lock" "◇" "" spyglass-icon-special)
    ("sh" "$" "" spyglass-icon-script)
    ("bash" "$" "" spyglass-icon-script)
    ("png" "▣" "" spyglass-icon-media)
    ("jpg" "▣" "" spyglass-icon-media)
    ("svg" "▣" "" spyglass-icon-media)
    (file "•" "" spyglass-icon))
  "The icon of a file, as rows of (KEY UNICODE NERD FACE): KEY a whole file
name, an extension, or directory or file for what no other row names.")

(defun spyglass--extension (name)
  "The extension of the file NAME, without its dot, or nil."
  (if (string-match "\\.([^./\\\\]+)$" name) (match-string 1 name) nil))

(defun spyglass--icon-row (row)
  "ROW of `spyglass-file-icons' as (GLYPH . FACE), for `spyglass-icons'."
  (if (null row)
      nil
      (cons (if (eq spyglass-icons 'nerd) (nth 2 row) (nth 1 row)) (nth 3 row))))

(defun spyglass-file-icon (path)
  "The icon of the file at PATH, as (GLYPH . FACE): a path that ends in a
separator is a directory."
  (if (or (string-suffix-p "/" path) (string-suffix-p "\\" path))
      (spyglass--icon-row (assq 'directory spyglass-file-icons))
      (let ((name (file-name-nondirectory path)))
        (spyglass--icon-row
         (or (assoc name spyglass-file-icons)
             (let ((extension (spyglass--extension name)))
               (and extension (assoc (downcase extension) spyglass-file-icons)))
             (assq 'file spyglass-file-icons))))))

(defun spyglass-mode-name (mode)
  "MODE, a major mode, as a list names it: rust-mode is rust."
  (let ((name (format "%s" mode)))
    (if (string-suffix-p "-mode" name) (substring name 0 (- (length name) 5)) name)))

(defun spyglass-icon (unicode nerd &optional face)
  "An icon for a source to give its candidates: UNICODE or NERD, as
`spyglass-icons' says, in FACE or spyglass-icon."
  (cons (if (eq spyglass-icons 'nerd) nerd unicode) (or face 'spyglass-icon)))

;; ---------------------------------------------------------------------------
;; Sources
;; ---------------------------------------------------------------------------

(defvar spyglass--sources nil
  "Every source defined, as (NAME . OPTIONS), newest first.")

(defun spyglass--option (options key &optional default)
  "The value after KEY in the property list OPTIONS, or DEFAULT."
  (let ((found nil) (value default))
    (while (and options (not found))
      (if (eq (car options) key)
          (progn (setq found t) (setq value (nth 1 options)))
          (setq options (cdr (cdr options)))))
    value))

(defun spyglass-define-source (name &rest options)
  "Define the source NAME, a symbol, for `spyglass-pick'. OPTIONS is a property
list; the manual page spyglass, WRITING A PICKER, says what each one does:

  :items     a function returning the candidates: strings or (TEXT . DATA)
  :live      t: :items takes what is typed, and its answer is shown unfiltered
  :title :annotate :icon :preview :action :on-move :on-cancel
  :truncate :opens :empty :highlight :prefixes

Defining a source again replaces it."
  (setq spyglass--sources
        (cons (cons name options)
              (let ((kept nil))
                (dolist (entry spyglass--sources)
                  (unless (eq (car entry) name) (setq kept (cons entry kept))))
                (reverse kept))))
  name)

(defun spyglass-source (name)
  "The options the source NAME was defined with, a property list, or nil:
what a source of your own can start from.

Example:
  (apply 'spyglass-define-source 'mine
         (append '(:title \"Mine\") (spyglass-source 'files)))"
  (cdr (assq name spyglass--sources)))

(defun spyglass-sources ()
  "The names of the sources defined, oldest first."
  (reverse (mapcar 'car spyglass--sources)))

;; ---------------------------------------------------------------------------
;; The state of the open picker
;; ---------------------------------------------------------------------------

(defconst spyglass--prompt-buffer "*Minibuffer*"
  "The prompt's buffer: the editor's own, so that its keys and history work.")
(defconst spyglass--backdrop-buffer " *spyglass-frame*"
  "The buffer the frames of the panes are drawn in.")
(defconst spyglass--results-buffer " *spyglass-results*"
  "The buffer of the candidates.")
(defconst spyglass--preview-buffer " *spyglass-preview*"
  "The buffer of the preview.")

(setq spyglass--active nil)          ; whether a picker is open
(setq spyglass--source nil)          ; its source's options, or those a prefix chose
(setq spyglass--picked nil)          ; the options of the source opened
(setq spyglass--query "")            ; what is typed, but the prefix that chose a source
(setq spyglass--source-name nil)
(setq spyglass--items nil)           ; every candidate
(setq spyglass--total 0)
(setq spyglass--matches nil)         ; those matching, best first
(setq spyglass--count 0)
(setq spyglass--input nil)           ; what was typed when they were matched
(setq spyglass--selected 0)          ; the index of the selection in matches
(setq spyglass--offset 0)            ; the index of the first row shown
(setq spyglass--marks nil)           ; the candidates marked with Tab
(setq spyglass--preview-shift 0)     ; lines the preview is scrolled by
(setq spyglass--previewed 'none)     ; the candidate the preview shows
(setq spyglass--geometry nil)        ; the layout, from `spyglass--layout'
(setq spyglass--opened nil)          ; the buffers opened, oldest first
(setq spyglass--file-cache nil)      ; (PATH . LINES) of the last file read
(setq spyglass--origin nil)          ; the buffer the picker was opened from
(setq spyglass--rows nil)            ; (INDEX START END HANDLES) of each row drawn
(setq spyglass--drawn nil)           ; (OFFSET COUNT) of the rows drawn
(setq spyglass--handles nil)         ; the overlays made for the row being drawn
(setq spyglass--generation 0)        ; counts the moves, for `spyglass--settle-if'

(defun spyglass-origin ()
  "The buffer the open picker, or the last one, was opened from."
  spyglass--origin)

(defun spyglass--opt (key &optional default)
  "The open source's option KEY."
  (spyglass--option spyglass--source key default))

;; ---------------------------------------------------------------------------
;; Text in cells
;; ---------------------------------------------------------------------------

(defun spyglass--spaces (n)
  "N spaces, none for N below 1."
  (if (> n 0) (make-string n " ") ""))

(defun spyglass--repeat (text n)
  "TEXT, one character, N times."
  (if (> n 0) (make-string n text) ""))

(defun spyglass--take (text width)
  "The longest start of TEXT that fits in WIDTH cells."
  (if (<= (string-width text) width)
      text
      (let ((at 0) (used 0) (stop nil) (count (length text)))
        (while (and (not stop) (< at count))
          (let ((cell (string-width (substring text at (+ at 1)))))
            (if (> (+ used cell) width)
                (setq stop t)
                (progn (setq used (+ used cell)) (setq at (+ at 1))))))
        (substring text 0 at))))

(defun spyglass--take-end (text width)
  "The longest end of TEXT that fits in WIDTH cells."
  (if (<= (string-width text) width)
      text
      (let ((at (length text)) (used 0) (stop nil))
        (while (and (not stop) (> at 0))
          (let ((cell (string-width (substring text (- at 1) at))))
            (if (> (+ used cell) width)
                (setq stop t)
                (progn (setq used (+ used cell)) (setq at (- at 1))))))
        (substring text at))))

(defun spyglass--pad-left (text width)
  "TEXT with spaces before it, to WIDTH cells."
  (concat (spyglass--spaces (- width (string-width text))) text))

(defun spyglass--fit (text width)
  "TEXT cut to WIDTH cells, ending in an ellipsis when it was longer."
  (cond ((<= width 0) "")
        ((<= (string-width text) width) text)
        (t (concat (spyglass--take text (- width 1)) "…"))))

(defun spyglass--overlay (start end face priority)
  "Draw START to END in FACE, and remember the overlay in `spyglass--handles',
so that a row can be drawn again on its own."
  (let ((handle (make-overlay start end face priority 'spyglass)))
    (if handle (setq spyglass--handles (cons handle spyglass--handles)))
    handle))

(defun spyglass--emit (text face &optional priority)
  "Insert TEXT at point, drawn in FACE when FACE is not nil."
  (let ((start (point)))
    (insert text)
    (if (and face (> (point) start))
        (spyglass--overlay start (point) face (or priority 10)))))

;; ---------------------------------------------------------------------------
;; Layout
;; ---------------------------------------------------------------------------

(defun spyglass--size (value whole)
  "VALUE, a fraction of WHOLE or a number of cells, as cells within WHOLE."
  (let ((cells (if (and (numberp value) (> value 0) (<= value 1))
                   (floor (* value whole))
                   (if (numberp value) (floor value) whole))))
    (max 1 (min whole cells))))

(defun spyglass--box (x y w h title title-face border-face &optional footer kind)
  "A pane's frame, as the backdrop draws it."
  (list x y w h title title-face border-face footer kind))

(defun spyglass--layout ()
  "Where the panes go in this frame, as a list of (KEY . VALUE): the backdrop
rectangle (x y w h), the frames in it, and the rectangles of the prompt, the
list and the preview, in the frame's cells."
  (let* ((top 1)
         (rows (max 6 (- frame-height 2)))
         (dropdown (eq spyglass-layout 'dropdown))
         (w (if dropdown
                (min (spyglass--size spyglass-width frame-width) 90)
                (spyglass--size spyglass-width frame-width)))
         (h (if dropdown
                (min (spyglass--size spyglass-height rows) 20)
                (spyglass--size spyglass-height rows)))
         (x (floor (/ (- frame-width w) 2)))
         (y (if dropdown (+ top 1) (+ top (floor (/ (- rows h) 2)))))
         (preview (and (not dropdown) (spyglass--opt :preview) (>= h 10)))
         (side (and preview (eq spyglass-layout 'horizontal) (>= w 90)))
         (above (and preview (not side) (>= h 18)))
         (pw (if side (spyglass--size spyglass-preview-width w) 0))
         (lw (- w pw))
         (ph (if above (floor (* 0.45 h)) 0))
         (ly ph)
         (lh (- h ph))
         (prompt-top (eq spyglass-prompt-position 'top))
         (py (if prompt-top ly (+ ly lh -3)))
         (ry (if prompt-top (+ ly 3) ly))
         (rh (- lh 3))
         (title (spyglass--opt :title "Spyglass"))
         (boxes (list (spyglass--box 0 py lw 3 title 'spyglass-title
                                     'spyglass-prompt-border nil 'prompt)
                      (spyglass--box 0 ry lw rh "Results" 'spyglass-results-title
                                     'spyglass-border 'hints 'results))))
    (when (or side above)
      (setq boxes (append boxes
                          (list (if side
                                    (spyglass--box lw 0 pw h "Preview"
                                                   'spyglass-preview-title
                                                   'spyglass-border nil 'preview)
                                    (spyglass--box 0 0 w ph "Preview"
                                                   'spyglass-preview-title
                                                   'spyglass-border nil 'preview))))))
    (let* ((prefix (string-width spyglass-prompt-prefix))
           (counter 14))
      (list (cons 'backdrop (list x y w h))
            (cons 'boxes boxes)
            (cons 'prefix-at (list 1 (+ py 1)))
            (cons 'counter-width counter)
            (cons 'prompt (list (+ x 1 1 prefix) (+ y py 1)
                                (max 4 (- lw 2 1 prefix counter)) 1))
            (cons 'results (list (+ x 1) (+ y ry 1) (- lw 2) (max 1 (- rh 2))))
            (cons 'preview (cond (side (list (+ x lw 1) (+ y 1) (- pw 2) (- h 2)))
                                 (above (list (+ x 1) (+ y 1) (- w 2) (- ph 2)))
                                 (t nil)))))))

(defun spyglass--geo (key)
  "The part KEY of the layout in force."
  (cdr (assq key spyglass--geometry)))

;; ---------------------------------------------------------------------------
;; The frames
;; ---------------------------------------------------------------------------

(defun spyglass--border-chars ()
  "The frame's characters, as (TOP-LEFT TOP-RIGHT BOTTOM-LEFT BOTTOM-RIGHT
HORIZONTAL VERTICAL)."
  (cond ((eq spyglass-border-style 'square) '("┌" "┐" "└" "┘" "─" "│"))
        ((eq spyglass-border-style 'double) '("╔" "╗" "╚" "╝" "═" "║"))
        ((eq spyglass-border-style 'heavy) '("┏" "┓" "┗" "┛" "━" "┃"))
        ((eq spyglass-border-style 'none) '(" " " " " " " " " " " "))
        (t '("╭" "╮" "╰" "╯" "─" "│"))))

(defun spyglass--hints (room)
  "The keys that do something with the selection, as the frame of the list
shows them in ROOM cells: the longest way of saying them that fits."
  (let ((found ""))
    (when (spyglass--opt :action)
      (dolist (hint (if (spyglass--opt :opens)
                        '(" ↵ open · C-v vsplit · C-s split · C-t tab · Tab mark "
                          " ↵ open · C-v vsplit · C-s split · C-t tab "
                          " ↵ · C-v vsplit · C-s split · C-t tab "
                          " ↵ · C-v · C-s · C-t ")
                        '(" ↵ choose · Esc cancel " " ↵ · Esc ")))
        (if (and (string= found "") (<= (string-width hint) room))
            (setq found hint))))
    found))

(defun spyglass--counter ()
  "How many candidates match, of how many."
  (if (spyglass--opt :live)
      (format "%d" spyglass--count)
      (format "%d/%d" spyglass--count spyglass--total)))

(defun spyglass--draw-edge (box top)
  "Insert the top edge of BOX when TOP, its bottom edge otherwise."
  (let* ((chars (spyglass--border-chars))
         (w (nth 2 box))
         (face (nth 6 box))
         (inner (- w 2))
         (title (if (eq (nth 8 box) 'preview) spyglass--preview-title (nth 4 box)))
         (label (if top
                    (if title (concat " " title " ") "")
                    (if (and (eq (nth 7 box) 'hints) spyglass-show-hints)
                        (spyglass--hints (- inner 2))
                        "")))
         (label (if (> (string-width label) (- inner 2)) "" label))
         (left (if top
                   (floor (/ (- inner (string-width label)) 2))
                   (max 0 (- inner (string-width label) 1))))
         (right (- inner left (string-width label))))
    (spyglass--emit (nth (if top 0 2) chars) face)
    (spyglass--emit (spyglass--repeat (nth 4 chars) left) face)
    (spyglass--emit label (if top (nth 5 box) 'spyglass-hint) 20)
    (spyglass--emit (spyglass--repeat (nth 4 chars) right) face)
    (spyglass--emit (nth (if top 1 3) chars) face)))

(defun spyglass--draw-side (box)
  "Insert a row of BOX between its edges: the prompt's holds its prefix and
the counter, which its window leaves room for."
  (let* ((chars (spyglass--border-chars))
         (w (nth 2 box))
         (face (nth 6 box))
         (inner (- w 2)))
    (spyglass--emit (nth 5 chars) face)
    (if (eq (nth 8 box) 'prompt)
        (let* ((counter (spyglass--counter))
               (prefix spyglass-prompt-prefix)
               (gap (- inner 1 (string-width prefix) (string-width counter) 1)))
          (spyglass--emit " " nil)
          (spyglass--emit prefix 'spyglass-prompt-prefix 20)
          (spyglass--emit (spyglass--spaces gap) nil)
          (spyglass--emit counter 'spyglass-counter 20)
          (spyglass--emit " " nil))
        (spyglass--emit (spyglass--spaces inner) nil))
    (spyglass--emit (nth 5 chars) face)))

(defun spyglass--draw-backdrop ()
  "Draw every pane's frame in the backdrop window."
  (with-current-buffer spyglass--backdrop-buffer
    (lambda ()
      (set-buffer-read-only nil)
      (remove-overlays 'spyglass)
      (clear-buffer)
      (let* ((rect (spyglass--geo 'backdrop))
             (w (nth 2 rect))
             (h (nth 3 rect))
             (boxes (spyglass--geo 'boxes)))
        (dotimes (row h)
          (let ((column 0))
            (dolist (box (sort (let ((here nil))
                                 (dolist (box boxes)
                                   (if (and (>= row (nth 1 box))
                                            (< row (+ (nth 1 box) (nth 3 box))))
                                       (setq here (cons box here))))
                                 here)
                               (lambda (a b) (< (car a) (car b)))))
              (spyglass--emit (spyglass--spaces (- (car box) column)) nil)
              (cond ((= row (nth 1 box)) (spyglass--draw-edge box t))
                    ((= row (+ (nth 1 box) (nth 3 box) -1)) (spyglass--draw-edge box nil))
                    (t (spyglass--draw-side box)))
              (setq column (+ (car box) (nth 2 box))))
            (spyglass--emit (spyglass--spaces (- w column)) nil))
          (if (< row (- h 1)) (insert "\n"))))
      (set-buffer-modified-p nil)
      (set-buffer-read-only t))))

(setq spyglass--preview-title "Preview") ; the title of the preview's frame

;; ---------------------------------------------------------------------------
;; The list
;; ---------------------------------------------------------------------------

(defun spyglass--text (item)
  "The text of the candidate ITEM, what is matched and shown."
  (if (consp item) (car item) item))

(defun spyglass--call (key item &optional default)
  "Call the source's function KEY on ITEM, or return DEFAULT when it has none
or it fails."
  (let ((function (spyglass--opt key)))
    (if (null function)
        default
        (condition-case err
            (funcall function item)
          (error (log (format "spyglass: %s failed: %s" key err)) default)))))

(defun spyglass--row (item width selected)
  "Insert the row of ITEM, WIDTH cells wide, highlighted when SELECTED."
  (let* ((start (point))
         (marked (memq item spyglass--marks))
         (icon (if spyglass-icons (spyglass--call :icon item) nil))
         (text (spyglass--text item))
         (note (or (spyglass--call :annotate item) ""))
         (lead (+ 2 (if icon 2 0)))
         (room (- width lead 1))
         (note (if (> (string-width note) (floor (/ room 2)))
                   (spyglass--fit note (floor (/ room 2)))
                   note))
         (room (- room (if (string= note "") 0 (+ 2 (string-width note)))))
         (left (eq (spyglass--opt :truncate) 'left))
         (shown (cond ((<= (string-width text) room) text)
                      (left (concat "…" (spyglass--take-end text (- room 1))))
                      (t (spyglass--fit text room))))
         ;; Where character I of TEXT is in SHOWN, for the matched letters.
         (shift (if (and left (not (eq shown text)))
                    (- (+ 1 (length shown)) (length text) 1)
                    0)))
    (spyglass--emit (if selected spyglass-selection-caret " ") (if selected 'spyglass-caret nil) 30)
    (spyglass--emit (if marked spyglass-mark-sign " ")
                    (if marked (if selected (spyglass--on-selection 'spyglass-mark) 'spyglass-mark) nil)
                    30)
    (when icon
      (spyglass--emit (car icon) (if selected (spyglass--on-selection (cdr icon)) (cdr icon)) 30)
      (spyglass--emit (spyglass--spaces (- 2 (string-width (car icon)))) nil))
    (let ((text-start (point)))
      (insert shown)
      (dolist (at (spyglass--matched item text))
        (let ((on (+ at shift)))
          (if (and (>= on (if (eq shift 0) 0 1)) (< on (length shown)))
              (spyglass--overlay (+ text-start on) (+ text-start on 1)
                                 (if selected (spyglass--on-selection 'spyglass-match) 'spyglass-match)
                                 40)))))
    ;; Cells, not characters, are what is padded: wide letters count two.
    (insert (spyglass--spaces (- width lead (string-width shown) (string-width note) 1)))
    (spyglass--emit note (if selected (spyglass--on-selection 'spyglass-annotation) 'spyglass-annotation) 30)
    (insert " ")
    (if selected (spyglass--overlay start (point) 'spyglass-selection 20))))

(defun spyglass--clamp ()
  "Keep the selection on a candidate, and the rows shown around it."
  (let ((rows (nth 3 (spyglass--geo 'results))))
    (setq spyglass--selected (max 0 (min spyglass--selected (- spyglass--count 1))))
    (if (< spyglass--selected spyglass--offset) (setq spyglass--offset spyglass--selected))
    (if (>= spyglass--selected (+ spyglass--offset rows))
        (setq spyglass--offset (+ (- spyglass--selected rows) 1)))
    (setq spyglass--offset (max 0 spyglass--offset))))

(defun spyglass--draw-results ()
  "Draw the rows of candidates in view, the selection among them."
  (spyglass--clamp)
  (with-current-buffer spyglass--results-buffer
    (lambda ()
      (set-buffer-read-only nil)
      (remove-overlays 'spyglass)
      (clear-buffer)
      (setq spyglass--rows nil)
      (setq spyglass--drawn (list spyglass--offset spyglass--count))
      (let* ((rect (spyglass--geo 'results))
             (width (nth 2 rect))
             (rows (nth 3 rect))
             (upside-down (eq spyglass-prompt-position 'bottom))
             (shown (min rows (- spyglass--count spyglass--offset))))
        (if (= spyglass--count 0)
            (let ((empty (let ((said (spyglass--opt :empty "No matches")))
                           (if (stringp said) said (or (funcall said) "No matches")))))
              (dotimes (row (floor (/ rows 2))) (insert "\n"))
              (insert (spyglass--spaces (floor (/ (- width (string-width empty)) 2))))
              (spyglass--emit empty 'spyglass-empty))
            (let ((visible (nthcdr spyglass--offset spyglass--matches))
                  (lines nil))
              ;; Upside down, the best candidate is on the last row, next to
              ;; the prompt, and the empty rows are at the top.
              (when upside-down
                (dotimes (row (- rows shown)) (insert "\n")))
              (dotimes (row shown)
                (let* ((index (if upside-down
                                  (+ spyglass--offset (- shown 1 row))
                                  (+ spyglass--offset row)))
                       (item (nth (- index spyglass--offset) visible))
                       (start (point)))
                  (setq spyglass--handles nil)
                  (spyglass--row item width (= index spyglass--selected))
                  (setq spyglass--rows
                        (cons (list index start (point) spyglass--handles) spyglass--rows))
                  (if (< row (- shown 1)) (insert "\n")))))))
      (set-buffer-modified-p nil)
      (set-buffer-read-only t))))

(defun spyglass--draw-row (index)
  "Draw the row of the candidate INDEX again, as it is now, selected or
not; nil when it is not on screen or no longer fits its place."
  (let ((row (assoc index spyglass--rows)))
    (when row
      (with-current-buffer spyglass--results-buffer
        (lambda ()
          (set-buffer-read-only nil)
          (dolist (handle (nth 3 row)) (delete-overlay handle))
          (delete-region (nth 1 row) (nth 2 row))
          (goto-char (nth 1 row))
          (setq spyglass--handles nil)
          (spyglass--row (nth index spyglass--matches) (nth 2 (spyglass--geo 'results))
                         (= index spyglass--selected))
          (let ((fits (= (point) (nth 2 row)))
                (drawn (list index (nth 1 row) (point) spyglass--handles)))
            (setq spyglass--rows
                  (mapcar (lambda (other) (if (equal (car other) index) drawn other))
                          spyglass--rows))
            (set-buffer-modified-p nil)
            (set-buffer-read-only t)
            fits))))))

(defun spyglass--show-selection (old)
  "Show the selection moved from the candidate OLD: its row and the new one
drawn again when the same rows are in view, the whole list otherwise. OLD's
row is drawn even when the selection stayed, for a mark put on it."
  (spyglass--clamp)
  (unless (and (equal spyglass--drawn (list spyglass--offset spyglass--count))
               (spyglass--draw-row old)
               (or (= old spyglass--selected) (spyglass--draw-row spyglass--selected)))
    (spyglass--draw-results)))

(defun spyglass--settle ()
  "Bring the preview, the frames and the source up to the selection."
  (when spyglass--active
    (spyglass--draw-preview)
    (spyglass--draw-backdrop)
    (spyglass--moved)))

(defun spyglass--settle-if (generation)
  "`spyglass--settle', unless the selection moved again since GENERATION."
  (if (= generation spyglass--generation) (spyglass--settle)))

(defun spyglass--settle-later ()
  "Settle once no key has come for `spyglass-preview-delay' seconds, so that
the moves of a key held down do not wait for a preview each."
  (setq spyglass--generation (+ spyglass--generation 1))
  (if (and (numberp spyglass-preview-delay) (> spyglass-preview-delay 0))
      (run-with-idle-timer spyglass-preview-delay nil 'spyglass--settle-if spyglass--generation)
      (spyglass--settle)))

(defun spyglass-selected ()
  "The candidate selected in the open picker, or nil."
  (if (and spyglass--active (> spyglass--count 0))
      (nth spyglass--selected spyglass--matches)
      nil))

;; ---------------------------------------------------------------------------
;; The preview
;; ---------------------------------------------------------------------------

(defun spyglass--lines (text)
  "The lines of TEXT, without the empty one after its last newline."
  (let ((lines (split-string text "\n")))
    (if (and (cdr lines) (string= (car (last lines)) ""))
        (reverse (cdr (reverse lines)))
        lines)))

(defun spyglass--file-lines (path)
  "The lines of the file at PATH, or a list of one line saying why not."
  (if (equal (car spyglass--file-cache) path)
      (cdr spyglass--file-cache)
      (let* ((attributes (file-attributes path))
             (fields (if (eq (car attributes) 'ok) (nth 1 attributes) nil))
             (kind (cdr (assq 'type fields)))
             (size (or (cdr (assq 'size fields)) 0))
             (lines (cond ((null fields) (list "Cannot read this file"))
                          ((eq kind 'directory)
                           (mapcar (lambda (name)
                                     (concat (car (spyglass-file-icon name)) " " name))
                                   (list-dir path)))
                          ((> size spyglass-preview-max-size)
                           (list (format "%d bytes: too large to preview" size)))
                          (t (let ((text (or (read-file-to-string path) "")))
                               (if (string-match-p "\\x00" (substring text 0 (min 4096 (length text))))
                                   (list (format "Binary file, %d bytes" size))
                                   (spyglass--lines text)))))))
        (setq spyglass--file-cache (cons path lines))
        lines)))

(defun spyglass--preview-content (spec)
  "What SPEC, a source's answer for the preview, shows, as (LINES MODE LINE
NUMBERED), LINE the line to point at, from 1, or nil."
  (let ((kind (car spec)))
    (cond ((eq kind 'file)
           (let ((path (nth 1 spec)))
             (list (spyglass--file-lines path)
                   (if (file-directory-p path) nil (auto-mode-for path))
                   (nth 2 spec)
                   (not (file-directory-p path)))))
          ((eq kind 'buffer)
           (let ((name (nth 1 spec)))
             (if (member name (all-buffer-names))
                 (list (split-string (with-current-buffer name
                                       (lambda ()
                                         (if (> (buffer-size) spyglass-preview-max-size)
                                             (buffer-substring (point-min)
                                                               (+ (point-min) spyglass-preview-max-size))
                                             (buffer-string))))
                                     "\n")
                       (list (major-mode name) nil)
                       (nth 2 spec)
                       t)
                 (list (list "No such buffer") nil nil nil))))
          ((eq kind 'text)
           (list (split-string (or (nth 1 spec) "") "\n")
                 (let ((mode (nth 2 spec)))
                   (cond ((null mode) nil)
                         ((consp mode) mode)
                         (t (list mode nil))))
                 nil nil))
          (t (list nil nil nil nil)))))

(defun spyglass--preview-text (line numbered width)
  "LINE as the preview shows it in WIDTH cells: its Tabs as spaces, cut where
the pane ends, and a space for an empty line when NUMBERED, for its number
to stand in front of."
  (let ((line (if (string-match-p "\t" line)
                  (string-join (split-string line "\t") "    ")
                  line)))
    (cond ((and numbered (string= line "")) " ")
          ((> (string-width line) width) (spyglass--take line (max 0 width)))
          (t line))))

(defun spyglass--set-preview-mode (mode)
  "Put the preview's buffer in MODE, (MODE FEATURE) as `auto-mode-for' says,
or in fundamental-mode when it is nil or fails."
  (condition-case nil
      (progn
        (if (nth 1 mode) (require (nth 1 mode)))
        (set-major-mode (if mode (car mode) 'fundamental-mode)))
    (error (condition-case nil (set-major-mode 'fundamental-mode) (error nil)))))

(defun spyglass--preview-title (spec)
  "The title of the preview of SPEC."
  (cond ((eq (car spec) 'file)
         (let ((name (file-name-nondirectory (directory-file-name (nth 1 spec)))))
           (if (nth 2 spec) (format "%s:%d" name (nth 2 spec)) name)))
        ((eq (car spec) 'buffer)
         (if (nth 2 spec) (format "%s:%d" (nth 1 spec) (nth 2 spec)) (nth 1 spec)))
        ((and (eq (car spec) 'text) (nth 3 spec)) (nth 3 spec))
        (t "Preview")))

(defun spyglass--draw-preview (&optional force)
  "Show the selection in the preview, unless it shows it already or FORCE."
  (let ((rect (spyglass--geo 'preview))
        (item (spyglass-selected)))
    (when (and rect (or force (not (eq item spyglass--previewed))))
      (unless (eq item spyglass--previewed) (setq spyglass--preview-shift 0))
      (setq spyglass--previewed item)
      (let* ((spec (if item (spyglass--call :preview item) nil))
             (content (spyglass--preview-content spec))
             (lines (nth 0 content))
             (target (nth 2 content))
             (numbered (and spyglass-preview-line-numbers (nth 3 content)))
             (rows (nth 3 rect))
             (width (nth 2 rect))
             (count (length lines))
             (first (max 1 (min (+ (if target (- target (floor (/ rows 3))) 1)
                                   spyglass--preview-shift)
                                (max 1 (+ (- count rows) 1)))))
             (digits (length (number-to-string (min count (+ first rows))))))
        (setq spyglass--preview-shift (- first (if target (max 1 (- target (floor (/ rows 3)))) 1)))
        (setq spyglass--preview-title (if spec (spyglass--preview-title spec) "Preview"))
        (with-current-buffer spyglass--preview-buffer
          (lambda ()
            (set-buffer-read-only nil)
            (remove-overlays 'spyglass)
            (clear-virtual-text 'spyglass)
            (clear-buffer)
            (spyglass--set-preview-mode (nth 1 content))
            (if (null lines)
                (progn
                  (dotimes (row (floor (/ rows 2))) (insert "\n"))
                  (insert (spyglass--spaces (floor (/ (- width 10) 2))))
                  (spyglass--emit "No preview" 'spyglass-empty))
                (let ((number first)
                      (rest (nthcdr (- first 1) lines))
                      (left rows))
                  (while (and rest (> left 0))
                    (let ((start (point)))
                      ;; A space on an empty line: virtual text needs a
                      ;; character to stand in front of.
                      (insert (spyglass--preview-text (car rest) numbered
                                                      (- width (if numbered (+ digits 2) 0))))
                      (when numbered
                        (make-virtual-text start (concat (spyglass--pad-left
                                                          (number-to-string number) digits)
                                                         "  ")
                                           (if (eq number target) 'spyglass-caret 'spyglass-line-number)
                                           10 'spyglass))
                      (when (eq number target)
                        (insert (spyglass--spaces (- width (string-width (buffer-substring start (point)))
                                                     (if numbered (+ digits 2) 0))))
                        (make-overlay start (point) 'spyglass-preview-line 5 'spyglass)))
                    (setq rest (cdr rest))
                    (setq number (+ number 1))
                    (setq left (- left 1))
                    (if (and rest (> left 0)) (insert "\n")))))
            (goto-char (point-min))
            (set-buffer-modified-p nil)
            (set-buffer-read-only t)))
        t))))

;; ---------------------------------------------------------------------------
;; Matching and drawing
;; ---------------------------------------------------------------------------

(defun spyglass--typed ()
  "What is typed at the prompt."
  (if (member spyglass--prompt-buffer (all-buffer-names))
      (with-current-buffer spyglass--prompt-buffer (lambda () (buffer-string)))
      ""))

(defun spyglass--terms (input)
  "The words of INPUT, what is typed, each matched on its own."
  (let ((terms nil))
    (dolist (term (split-string input " "))
      (unless (string= term "") (setq terms (cons term terms))))
    (reverse terms)))

(defun spyglass--filter (input items)
  "ITEMS that match every word of INPUT, in any order, ranked by the first."
  (let ((terms (reverse (spyglass--terms input))))
    ;; The last word first, so that the first ranks what is left.
    (dolist (term terms)
      (setq items (fuzzy-filter term items)))
    items))

(defun spyglass--positions (text)
  "Where the letters of TEXT matched by the words typed are, each once."
  (let ((found nil))
    (dolist (term (spyglass--terms (or spyglass--query "")))
      (dolist (at (fuzzy-match-positions term text))
        (unless (memq at found) (setq found (cons at found)))))
    found))

(defun spyglass--matched (item text)
  "Where the letters of TEXT, ITEM's, to draw as matched are: the letters
the words typed matched, or, where they match nothing -- a live source, or
nothing typed -- the spans the source's :highlight gives."
  (let ((found (if (and (not (spyglass--opt :live))
                        (not (string= (or spyglass--query "") "")))
                   (spyglass--positions text)
                   nil)))
    (when (and (null found) (spyglass--opt :highlight))
      (dolist (span (spyglass--call :highlight item))
        (let ((at (car span)))
          (while (< at (min (cdr span) (length text)))
            (setq found (cons at found))
            (setq at (+ at 1))))))
    found))

(defun spyglass--prefix-of (input)
  "The (PREFIX . SOURCE) of the source opened that INPUT begins with, or nil."
  (let ((found nil))
    (dolist (entry (spyglass--option spyglass--picked :prefixes))
      (if (and (not found) (string-prefix-p (car entry) input)
               (assq (cdr entry) spyglass--sources))
          (setq found entry)))
    found))

(defun spyglass--choose-source (input)
  "Make the source INPUT's prefix chooses the picker's, or the one opened
when it begins with none, and return what is left of INPUT to match."
  (let* ((found (spyglass--prefix-of input))
         (wanted (if found (spyglass-source (cdr found)) spyglass--picked)))
    (unless (eq wanted spyglass--source)
      (setq spyglass--source wanted)
      (setq spyglass--marks nil)
      (setq spyglass--previewed 'none)
      (spyglass--load-items))
    (if found (substring input (length (car found))) input)))

(defun spyglass--match (input)
  "Match the candidates against INPUT, the selection back on the best."
  (setq spyglass--input input)
  (setq spyglass--query (spyglass--choose-source input))
  (setq spyglass--matches
        (cond ((spyglass--opt :live)
               (condition-case err
                   (funcall (spyglass--opt :items) spyglass--query)
                 (error (log (format "spyglass: items failed: %s" err)) nil)))
              (t (spyglass--filter spyglass--query spyglass--items))))
  (setq spyglass--count (length spyglass--matches))
  (setq spyglass--selected 0)
  (setq spyglass--offset 0))

(defun spyglass--moved ()
  "Tell the source the selection moved."
  (if (spyglass--opt :on-move) (spyglass--call :on-move (spyglass-selected))))

(defun spyglass--redraw ()
  "Draw the list, the preview and the frames, the counter in them."
  (spyglass--draw-results)
  (spyglass--draw-preview)
  (spyglass--draw-backdrop))

(defun spyglass--load-items ()
  "Ask the source for its candidates again."
  (unless (spyglass--opt :live)
    (setq spyglass--items
          (condition-case err
              (funcall (spyglass--opt :items))
            (error (message "spyglass: %s" err) nil)))
    (setq spyglass--total (length spyglass--items))))

(defun spyglass-refresh ()
  "Ask the open picker's source for its candidates again and match them, for
a source whose candidates come in the background."
  (when spyglass--active
    (let ((selected spyglass--selected)
          (offset spyglass--offset))
      (spyglass--load-items)
      (spyglass--match (spyglass--typed))
      (setq spyglass--selected selected)
      ;; The rows the wheel brought into view stay there too.
      (setq spyglass--offset
            (max 0 (min offset (- spyglass--count (nth 3 (spyglass--geo 'results))))))
      (spyglass--redraw))))

;; ---------------------------------------------------------------------------
;; Opening and closing
;; ---------------------------------------------------------------------------

(make-mode 'spyglass-prompt-mode)
(make-mode 'spyglass-results-mode)

(defun spyglass--open-window (name rect &optional mode)
  "Open the borderless floating window of NAME at RECT, (X Y W H), in MODE,
a string, or in fundamental-mode."
  (if (member name (all-buffer-names)) (kill-buffer name))
  (make-floating-window name (nth 0 rect) (nth 1 rect) (nth 2 rect) (nth 3 rect)
                        :border nil :mode (or mode "fundamental-mode") :role 'view)
  (setq spyglass--opened (append spyglass--opened (list name))))

(defun spyglass--open-prompt (rect initial)
  "Open the prompt at RECT, with INITIAL typed in it, as the editor's floating
prompt opens, but borderless: the backdrop frames it."
  ;; The buffer the picker is for: the menu bar follows it while the prompt
  ;; is open, and it is current again when the prompt closes.
  (setq *minibuffer-previous-buffer* spyglass--origin)
  (setq *minibuffer-on-confirm* (lambda (text) nil))
  (setq *minibuffer-on-change* nil)
  (setq *minibuffer-on-cancel* nil)
  (setq *minibuffer-completions* nil)
  (setq *minibuffer-completions-for* nil)
  (setq *minibuffer-completion-start* 0)
  (setq *minibuffer-completion-index* 0)
  (setq *minibuffer-default* nil)
  (setq *minibuffer-require-match* nil)
  (setq *minibuffer-history-key* (format "spyglass-%s" spyglass--source-name))
  (make-floating-window spyglass--prompt-buffer (nth 0 rect) (nth 1 rect) (nth 2 rect) 1
                        :border nil :mode "minibuffer-mode" :role 'prompt)
  (set-local-keymap 'spyglass-prompt-mode)
  (if (and initial (not (string= initial ""))) (insert initial)))

(defun spyglass--kill (name)
  "Close the buffer NAME, when there is one."
  (if (member name (all-buffer-names))
      (condition-case err
          (kill-buffer name)
        (error (log (format "spyglass: closing %s: %s" name err))))))

(defun spyglass--close (&optional cancelled)
  "Close the open picker; CANCELLED says it closed unanswered."
  (when spyglass--active
    (let ((source spyglass--source))
      (setq spyglass--active nil)
      ;; Newest first: each window gives the focus back to the one opened
      ;; before it, and the oldest to the window the picker was opened from.
      (spyglass--kill spyglass--prompt-buffer)
      (dolist (name (reverse spyglass--opened)) (spyglass--kill name))
      (setq spyglass--opened nil)
      (setq spyglass--file-cache nil)
      (setq spyglass--marks nil)
      (setq spyglass--previewed 'none)
      (setq spyglass--rows nil)
      (setq spyglass--drawn nil)
      (setq spyglass--generation (+ spyglass--generation 1))
      (if (and cancelled (spyglass--option source :on-cancel))
          (condition-case err
              (funcall (spyglass--option source :on-cancel))
            (error (log (format "spyglass: on-cancel failed: %s" err))))))))

(defun spyglass-pick (source &optional initial)
  "Open a picker on SOURCE, the name of a source `spyglass-define-source'
defined, or a property list of the same options, with INITIAL typed at its
prompt.

Example:
  (spyglass-pick 'buffers)"
  (let ((options (if (symbolp source) (cdr (assq source spyglass--sources)) source)))
    (cond ((null options) (message "No spyglass source called %s" source))
          ((and (not spyglass--active)
                (member spyglass--prompt-buffer (all-buffer-names)))
           (message "A prompt is open already"))
          (t
           (if spyglass--active (spyglass--close t))
           (setq spyglass--source options)
           (setq spyglass--picked options)
           (setq spyglass--origin (current-buffer))
           (setq spyglass--source-name (if (symbolp source) source 'custom))
           (setq spyglass--marks nil)
           (setq spyglass--previewed 'none)
           (setq spyglass--preview-shift 0)
           (setq spyglass--geometry (spyglass--layout))
           (spyglass--load-items)
           (setq spyglass--opened nil)
           (setq spyglass--active t)
           (spyglass--open-window spyglass--backdrop-buffer (spyglass--geo 'backdrop))
           (spyglass--open-window spyglass--results-buffer (spyglass--geo 'results)
                                  "spyglass-results-mode")
           (if (spyglass--geo 'preview)
               (spyglass--open-window spyglass--preview-buffer (spyglass--geo 'preview)))
           (spyglass--open-prompt (spyglass--geo 'prompt) initial)
           (spyglass--match (or initial ""))
           (spyglass--redraw)
           (spyglass--moved)
           t))))

;; ---------------------------------------------------------------------------
;; Following what is typed
;; ---------------------------------------------------------------------------

(defun spyglass--watch ()
  "After every command: match again when what is typed changed, and close
the picker when the focus left it."
  (when spyglass--active
    (condition-case err
        (let ((here (current-buffer)))
          (cond ((equal here spyglass--prompt-buffer)
                 (let ((typed (spyglass--typed)))
                   (unless (equal typed spyglass--input)
                     (spyglass--match typed)
                     (spyglass--draw-results)
                     (spyglass--settle-later))))
                ((not (member here spyglass--opened))
                 (spyglass--close t))
                (t nil)))
      (error (log (format "spyglass: %s" err))))))

(add-hook nil "post-command-hook" 'spyglass--watch)

(defun spyglass--resized (width height)
  "Lay an open picker out again for the frame's new size, keeping what is
typed."
  (when spyglass--active
    (let ((source spyglass--picked)
          (name spyglass--source-name)
          (typed (spyglass--typed)))
      (spyglass--close nil)
      (spyglass-pick (if (eq name 'custom) source name) typed))))

(add-hook nil "window-size-change-functions" 'spyglass--resized)

;; ---------------------------------------------------------------------------
;; The keys of the prompt
;; ---------------------------------------------------------------------------

(defun spyglass--move (delta)
  "Move the selection DELTA candidates down the list, from the best."
  (when (> spyglass--count 0)
    (let ((old spyglass--selected))
      (setq spyglass--selected (max 0 (min (- spyglass--count 1) (+ spyglass--selected delta))))
      (spyglass--show-selection old)
      (spyglass--settle-later))))

(defun spyglass--visual (delta)
  "DELTA as the rows on screen go: upside down, down is towards the best."
  (if (eq spyglass-prompt-position 'bottom) (- delta) delta))

(defcommand spyglass-next () nil
  "Select the candidate below the selection."
  (spyglass--move (spyglass--visual 1)))

(defcommand spyglass-previous () nil
  "Select the candidate above the selection."
  (spyglass--move (spyglass--visual -1)))

(defcommand spyglass-page-down () nil
  "Select the candidate a page of the list further down."
  (spyglass--move (spyglass--visual (nth 3 (spyglass--geo 'results)))))

(defcommand spyglass-page-up () nil
  "Select the candidate a page of the list further up."
  (spyglass--move (spyglass--visual (- (nth 3 (spyglass--geo 'results))))))

(defcommand spyglass-first () nil
  "Select the best candidate."
  (spyglass--move (- spyglass--count)))

(defcommand spyglass-last () nil
  "Select the last candidate."
  (spyglass--move spyglass--count))

(defconst spyglass--wheel-rows 3
  "How many rows a notch of the wheel scrolls the list, as many as it scrolls
a window.")

(defun spyglass--wheel (window notches)
  "Scroll the list by NOTCHES of the wheel, towards the end of what WINDOW
shows when positive. The selection stays on its candidate while it is in
view, and goes along at the edge otherwise, as point does in a window."
  (when spyglass--active
    (let* ((rows (nth 3 (spyglass--geo 'results)))
           (last (max 0 (- spyglass--count rows)))
           (delta (spyglass--visual (* notches spyglass--wheel-rows)))
           (offset (max 0 (min last (+ spyglass--offset delta))))
           (selected (max offset (min (+ offset rows -1) spyglass--selected))))
      (unless (= offset spyglass--offset)
        (let ((moved (not (= selected spyglass--selected))))
          (setq spyglass--offset offset)
          (setq spyglass--selected selected)
          (spyglass--draw-results)
          (if moved (spyglass--settle-later)))))))

(put 'spyglass-results-mode 'wheel-command 'spyglass--wheel)

(defun spyglass--scroll-preview (delta)
  "Scroll the preview DELTA lines."
  (setq spyglass--preview-shift (+ spyglass--preview-shift delta))
  (spyglass--draw-preview t)
  (spyglass--draw-backdrop))

(defcommand spyglass-preview-down () nil
  "Scroll the preview half a pane down."
  (if (spyglass--geo 'preview)
      (spyglass--scroll-preview (max 1 (floor (/ (nth 3 (spyglass--geo 'preview)) 2))))))

(defcommand spyglass-preview-up () nil
  "Scroll the preview half a pane up."
  (if (spyglass--geo 'preview)
      (spyglass--scroll-preview (- (max 1 (floor (/ (nth 3 (spyglass--geo 'preview)) 2)))))))

(defcommand spyglass-toggle-mark () nil
  "Mark the selection, or unmark it, and select the next candidate: Return
then acts on every candidate marked."
  (let ((item (spyglass-selected)))
    (when item
      (setq spyglass--marks (if (memq item spyglass--marks)
                                (let ((kept nil))
                                  (dolist (mark spyglass--marks)
                                    (unless (eq mark item) (setq kept (cons mark kept))))
                                  kept)
                                (cons item spyglass--marks)))
      (spyglass--move 1))))

(defun spyglass--act (how)
  "Close the picker and do what its source does with the selection, or with
every candidate marked, HOW: default, below, right or tab."
  (let* ((action (spyglass--opt :action))
         (items (if spyglass--marks (reverse spyglass--marks)
                    (if (spyglass-selected) (list (spyglass-selected)) nil)))
         (typed (spyglass--typed)))
    (cond ((null items) (message "Nothing selected"))
          (t (spyglass--close nil)
             (when action
               (dolist (item items)
                 (condition-case err
                     (funcall action item how)
                   (error (message "spyglass: %s" err)))))))))

(defcommand spyglass-select () nil
  "Do what the picker is for with the selection: open it, go to it, run it."
  (spyglass--act 'default))

(defcommand spyglass-select-below () nil
  "Open the selection in a new window below this one."
  (spyglass--act 'below))

(defcommand spyglass-select-right () nil
  "Open the selection in a new window right of this one."
  (spyglass--act 'right))

(defcommand spyglass-select-tab () nil
  "Open the selection in a new tab."
  (spyglass--act 'tab))

(defcommand spyglass-quit () nil
  "Close the picker without choosing anything."
  (spyglass--close t))

(dolist (binding '(("<down>" spyglass-next) ("C-n" spyglass-next) ("C-j" spyglass-next)
                   ("<up>" spyglass-previous) ("C-p" spyglass-previous) ("C-k" spyglass-previous)
                   ("<next>" spyglass-page-down) ("<prior>" spyglass-page-up)
                   ("M-<" spyglass-first) ("M->" spyglass-last)
                   ("C-d" spyglass-preview-down) ("C-u" spyglass-preview-up)
                   ("<tab>" spyglass-toggle-mark)
                   ("<ret>" spyglass-select)
                   ("C-s" spyglass-select-below) ("C-v" spyglass-select-right)
                   ("C-t" spyglass-select-tab)
                   ("<esc>" spyglass-quit) ("C-g" spyglass-quit)))
  (define-key 'spyglass-prompt-mode (car binding) (nth 1 binding)))

;; ---------------------------------------------------------------------------
;; Opening what is chosen
;; ---------------------------------------------------------------------------

(defun spyglass--place (how)
  "Make the window HOW names the selected one: a new one below or right of
this one, or a new tab; for default, this one."
  (cond ((eq how 'below) (split-window-below) (other-window 1))
        ((eq how 'right) (split-window-right) (other-window 1))
        ((eq how 'tab) (tab-new))
        (t nil)))

(defun spyglass-open-file (path &optional line how)
  "Open the file at PATH where HOW says, as `spyglass--place', and go to its
LINE when it is given."
  (spyglass--place how)
  (find-file-async path (if line (lambda (buffer) (when buffer (goto-line line))) nil)))

(defun spyglass-open-buffer (name &optional line how)
  "Show the buffer NAME where HOW says, and go to its LINE when it is given."
  (spyglass--place how)
  (switch-to-buffer name)
  (if line (goto-line line)))

(spyglass-adapt-faces)

(log "spyglass loaded")
(provide 'spyglass-core)
