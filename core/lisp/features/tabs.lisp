;;; tabs --- the commands and the keys of the tabs.
;;;
;;; The core makes, selects, renames, moves and closes a tab, and draws the
;;; bar; this module is the commands made of those, and the keys, C-x t,
;;; C-<tab> and C-S-<tab>, as Emacs has them. User manual: the `tabs' page.
;;; Design: `doc/architettura-editor.typ, <mod-tabs>`.

(require 'commands)

;; ---------------------------------------------------------------------------
;; Going along the tabs
;; ---------------------------------------------------------------------------

(defun tabs--position (tab tabs)
  "The place of TAB in TABS, from 0, or nil."
  (let ((at 0) (found nil))
    (dolist (each tabs)
      (when (and (null found) (equal each tab)) (setq found at))
      (setq at (+ at 1)))
    found))

(defun tabs--beside (count)
  "The number of the tab COUNT places after the selected one along the bar,
round its ends; before it when COUNT is negative."
  (let* ((tabs (tab-list))
         (at (tabs--position (selected-tab) tabs)))
    (nth (mod (+ at count) (length tabs)) tabs)))

(defcommand tab-next (&optional count) ("p")
  "Select the tab after the selected one, round the end of the bar; with
COUNT, the one COUNT places after, or before when COUNT is negative.

Example:
  (tab-next 2)"
  (tab-select (tabs--beside (or count 1))))

(defcommand tab-previous (&optional count) ("p")
  "Select the tab before the selected one, round the start of the bar; with
COUNT, the one COUNT places before.

Example:
  (tab-previous)"
  (tab-select (tabs--beside (- 0 (or count 1)))))

(defcommand tab-close-other () nil
  "Close every tab but the selected one. Their buffers stay."
  (let ((here (selected-tab)))
    (dolist (tab (tab-list))
      (unless (equal tab here) (tab-close tab)))))

;; ---------------------------------------------------------------------------
;; A tab by name
;; ---------------------------------------------------------------------------

(defun tabs--names-but-selected ()
  "The names of the tabs but the selected one, the most recently selected
first."
  (let ((here (selected-tab)) (names nil))
    (dolist (tab (tab-list t))
      (unless (equal tab here) (setq names (cons (tab-name tab) names))))
    (reverse names)))

(defcommand tab-switch () nil
  "Ask for a tab by name, completing over the others, the most recently
selected first, and select it: a name no tab has makes a tab of that name.
With nothing typed, the tab selected before this one."
  (let ((names (tabs--names-but-selected)))
    (minibuffer-read "Switch to tab:"
                     (lambda (name)
                       (cond ((string= name "") nil)
                             ((member name (mapcar 'tab-name (tab-list)))
                              (tab-select name))
                             (t (tab-new name))))
                     (lambda (input) (fuzzy-filter input names))
                     nil
                     :default (car names))))

;; ---------------------------------------------------------------------------
;; In a new tab
;; ---------------------------------------------------------------------------

(defcommand switch-to-buffer-other-tab (&optional arg) ("P")
  "Ask for a buffer as C-x b does, and show it in a new tab: one of those
`listed-buffer-names' gives, or with a prefix argument any; a name no
buffer has makes one."
  (let ((names (if arg (all-buffer-names) (listed-buffer-names))))
    (minibuffer-read "Switch to buffer in other tab:"
                     (lambda (name)
                       (unless (string= name "")
                         (unless (member name (all-buffer-names)) (buffer-create name))
                         (when (tab-new) (switch-to-buffer name))))
                     (lambda (input) (fuzzy-filter input names))
                     nil
                     :default (if arg (other-buffer) (listed-other-buffer names)))))

(defcommand find-file-other-tab (file) ("fFind file in other tab: ")
  "Visit FILE in a new tab.

Example:
  (find-file-other-tab \"~/notes.org\")"
  (when (tab-new) (find-file file)))

(defcommand dired-other-tab (directory) ("fDired in other tab: ")
  "List DIRECTORY in a new tab, as `dired' does."
  (require 'dired)
  (when (tab-new) (dired directory)))

;; ---------------------------------------------------------------------------
;; Keys
;; ---------------------------------------------------------------------------

(define-key nil "C-x t 2" 'tab-new)
(define-key nil "C-x t 0" 'tab-close)
(define-key nil "C-x t 1" 'tab-close-other)
(define-key nil "C-x t o" 'tab-next)
(define-key nil "C-x t O" 'tab-previous)
(define-key nil "C-<tab>" 'tab-next)
(define-key nil "C-S-<tab>" 'tab-previous)
(define-key nil "C-x t <ret>" 'tab-switch)
(define-key nil "C-x t r" 'tab-rename)
(define-key nil "C-x t m" 'tab-move)
(define-key nil "C-x t b" 'switch-to-buffer-other-tab)
(define-key nil "C-x t f" 'find-file-other-tab)
(define-key nil "C-x t d" 'dired-other-tab)

(log "End of the tabs.lisp")
(provide 'tabs)
