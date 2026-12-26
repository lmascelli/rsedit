;;; spyglass --- fuzzy pickers with a preview, their keys, the start page.
;;;
;;; This module loads the picker, the sources it ships and the start page.
;;; `spyglass-mode', off until asked for, puts the pickers on keys of their
;;; own, under `spyglass-prefix', and on the keys of the editor's commands
;;; they stand for, as `spyglass-replace-commands' lists.
;;; User manual: the `spyglass' page.
;;; Design: `doc/architettura-editor.typ, <mod-spyglass>`.

(require 'spyglass-core)
(require 'spyglass-sources)
(require 'spyglass-search)
(require 'spyglass-dashboard)

(defvar spyglass-replace-commands
  '((switch-to-buffer-prompt . spyglass-buffers)
    (find-recent-file . spyglass-recent-files)
    (project-find-file . spyglass-find-files)
    (occur . spyglass-occur)
    (grep . spyglass-grep)
    (project-grep . spyglass-grep)
    (imenu . spyglass-definitions)
    (command-execute-prompt . spyglass-commands)
    (describe-function . spyglass-describe-function)
    (describe-variable . spyglass-describe-variable)
    (manpage-prompt . spyglass-manuals)
    (theme-list . spyglass-themes))
  "The editor's commands whose keys `spyglass-mode' gives to a picker, as
(COMMAND . PICKER): every key of the global keymap that runs COMMAND when
the mode is turned on runs PICKER until it is turned off. nil leaves the
editor's keys alone.")

(setq spyglass--replaced nil) ; (KEY . WHAT-IT-RAN) of the keys taken

(defun spyglass--global-binding (key)
  "What KEY runs in the global keymap: a command's name, an expression, or
nil."
  (let ((found (key-binding key)))
    (if (and found (equal (nth 2 found) "global"))
        (let ((target (nth 1 found)))
          ;; A command is answered as a form of its name alone.
          (if (and (consp target) (null (cdr target)) (symbolp (car target)))
              (car target)
              target))
        nil)))

(defun spyglass--keys-of (command)
  "The keys of the global keymap that run COMMAND, with nothing else."
  (let ((keys nil))
    (dolist (key (where-is command))
      (if (eq (spyglass--global-binding key) command)
          (setq keys (cons key keys))))
    (reverse keys)))

(defun spyglass--take-keys ()
  "Give the keys of the commands of `spyglass-replace-commands' to their
pickers, and remember what each ran."
  (dolist (pair spyglass-replace-commands)
    (dolist (key (spyglass--keys-of (car pair)))
      (unless (assoc key spyglass--replaced)
        (setq spyglass--replaced (cons (cons key (car pair)) spyglass--replaced))
        (define-key nil key (cdr pair))))))

(defun spyglass--give-keys-back ()
  "Put back what the keys taken ran, unless they were bound to something
else since."
  (dolist (old spyglass--replaced)
    (let ((now (spyglass--global-binding (car old)))
          (picker (cdr (assq (cdr old) spyglass-replace-commands))))
      (if (or (null picker) (eq now picker))
          (define-key nil (car old) (cdr old)))))
  (setq spyglass--replaced nil))

(setq spyglass--on nil)

(defcommand spyglass-mode (&optional arg) ("P")
  "Turn on, or off, the pickers' keys: the prefix `spyglass-prefix', C-c f,
and the keys of the editor's commands listed in `spyglass-replace-commands',
which run the picker that stands for each while the mode is on. With no
argument the other way from how it is, with a positive one on, with zero or
a negative one off.

Example:
  (spyglass-mode 1)"
  (let ((on (cond ((null arg) (not spyglass--on))
                  ((and (numberp arg) (<= arg 0)) nil)
                  (t t))))
    (if on
        (progn
          (spyglass-setup-keys)
          (unless spyglass--on (spyglass--take-keys)))
        (when spyglass--on
          (condition-case nil (define-key nil spyglass-prefix nil) (error nil))
          (spyglass--give-keys-back)))
    (setq spyglass--on on)
    (message "spyglass-mode %s" (if on "on" "off"))
    on))

(provide 'spyglass)
