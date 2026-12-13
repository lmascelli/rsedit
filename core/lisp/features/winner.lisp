;;; winner --- per-tab undo and redo of tiled window configurations.
;;; User manual: the `windows' page.
;;; Design: `doc/architettura-editor.typ, <primitive-finestre>`.

(require 'commands)
(require 'debug)

(defvar winner-mode t "Whether to keep layout changes in each tab.")
(defvar winner-history-size 32 "Maximum number of layouts to remember per tab.")

(defun winner--push (key config)
  "Keep CONFIG at the front of the current tab's KEY stack."
  (let ((left (max 0 winner-history-size)) (kept nil))
    (dolist (item (cons config (tab-get key)))
      (when (> left 0)
        (setq kept (cons item kept))
        (setq left (- left 1))))
    (tab-put key (reverse kept))))

(defun winner--record (config)
  "Queue the previous CONFIG before the window change hook runs."
  (when (and winner-mode (not (tab-get 'winner--restoring)))
    (winner--flush)
    (tab-put 'winner--pending config)
    (tab-put 'winner--redo nil)))

(defun winner--flush ()
  "Commit a pending change once, including before another Lisp operation."
  (let ((config (tab-get 'winner--pending)))
    (when config
      (tab-put 'winner--pending nil)
      (winner--push 'winner--undo config))))

(defun winner--step (from to)
  "Restore a live configuration from FROM and push the current one on TO."
  (when (and winner-mode (window-configuration-ready-p))
    (winner--flush)
    (let ((current (current-window-configuration)) (done nil))
      (tab-put 'winner--restoring t)
      (unwind-protect
          (while (and (not done) (tab-get from))
            (let ((next (car (tab-get from))))
              (tab-put from (cdr (tab-get from)))
              (setq done (set-window-configuration next))))
        (tab-put 'winner--restoring nil))
      (if done (winner--push to current) (message "No more window layouts"))
      done)))

(defcommand winner-undo () nil
  "Undo a window layout change in this tab, skipping closed buffers."
  (winner--step 'winner--undo 'winner--redo))

(defcommand winner-redo () nil
  "Redo a window layout change in this tab."
  (winner--step 'winner--redo 'winner--undo))

(defcommand winner-mode (&optional arg) ("P")
  "Toggle window history. A positive ARG enables it, zero or negative disables it."
  (setq winner-mode (cond ((null arg) (not winner-mode))
                          ((numberp arg) (> arg 0)) (t t)))
  (unless winner-mode
    (dolist (tab (tab-list))
      (dolist (key '(winner--undo winner--redo winner--pending))
        (tab-put key nil tab))))
  winner-mode)

(dolist (key '(winner--undo winner--redo winner--pending winner--restoring))
  (tab-set-transient key t))

(define-key nil "C-c <left>" 'winner-undo)
(define-key nil "C-c <right>" 'winner-redo)
(add-hook nil "window-layout-change-functions" 'winner--record)
(add-hook nil "window-configuration-change-hook" 'winner--flush)
(provide 'winner)
