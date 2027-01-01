;;; default-configuration --- the editor as it comes.
;;;
;;; Set up the editor and load optional modules at their first use.
;;; User manual: the `configuration' page.
;;; Design: `doc/architettura-editor.typ, <mod-default-configuration>`.

(when (eq uniquify-buffer-name-style 'default)
  (setq uniquify-buffer-name-style 'post-forward-angle-brackets))

(defvar default-configuration-skip nil
  "The module declarations to omit. Set this before requiring
`default-configuration'. Its bootstrap and dependencies still load as needed.")

(defmacro default-configuration--load (bootstrap &rest declarations)
  "Require BOOTSTRAP and set up DECLARATIONS in order."
  (let ((names (append bootstrap
                       (mapcar (lambda (declaration) (nth 1 declaration)) declarations))))
    `(progn
       (defconst default-configuration-modules ',names
         "The modules set up by `default-configuration', in source order.")
       ,@(mapcar
          (lambda (feature)
            `(unless (require ',feature)
               (signal 'error (list (format "default-configuration needs %s" ',feature)))))
          bootstrap)
       ,@(mapcar
          (lambda (declaration)
            (let ((name (nth 1 declaration)))
              `(unless (memq ',name default-configuration-skip)
                 ;; Read the declaration as source to keep its dotted pairs.
                 (let ((result (eval-string-top-level ,(prin1-to-string declaration))))
                   (unless (car result) (signal 'error (cdr result)))))))
          declarations))))

(defun default-configuration--load-language ()
  "Load the language of a buffer that entered its major mode explicitly."
  (let ((mode (major-mode)))
    (when (require (get mode 'default-configuration--language))
      (remove-hook mode "major-mode-hook" 'default-configuration--load-language))))

(defun default-configuration--language (feature &rest modes)
  "Register MODES so that `set-major-mode' can enter them before FEATURE loads."
  (unless (featurep feature)
    (dolist (mode (or modes (list feature)))
      (make-mode mode)
      (put mode 'default-configuration--language feature)
      (add-hook mode "major-mode-hook" 'default-configuration--load-language))))

(defun default-configuration--bind-help (key)
  "Install the help shortcuts under KEY before the help commands load."
  (dolist (binding '(("f" . describe-function) ("v" . describe-variable)
                     ("k" . describe-key) ("w" . where-is-command)
                     ("b" . describe-bindings) ("M" . describe-mode)
                     ("a" . apropos) ("e" . switch-to-messages)
                     ("?" . help-for-help)))
    (define-key nil (concat key " " (car binding)) (cdr binding)))
  (define-key nil (concat key " " key) 'help-for-help)
  key)

(defvar default-configuration--with-git nil
  "The modules that give the status of a repository more keys, the last one first.")

(defun default-configuration--load-with-git ()
  "Load the modules of `default-configuration--with-git', now that git is there.
When one of them is what has asked for git they come after it: some need it."
  (let ((asking (seq-find (lambda (module) (and (eq (feature-status module) 'loading)
                                                (not (featurep module))))
                          default-configuration--with-git)))
    (if asking
        (eval-after-load asking 'default-configuration--load-with-git)
      (mapc 'require (reverse default-configuration--with-git)))))

(defun default-configuration--in-repository ()
  "Load git-changes in a moment, once a file that is in a repository is opened:
the file is shown first, and then the signs in its margin."
  (when (stringp (locate-dominating-file (buffer-directory) ".git"))
    (remove-hook nil "find-file-hook" 'default-configuration--in-repository)
    (run-with-timer 0 nil (lambda () (require 'git-changes)))))

(defun default-configuration--with-conflicts ()
  "Load conflicts with a file, opened or read again, that has a conflict."
  (when (save-excursion
          (goto-char (point-min))
          (or (looking-at-p "<<<<<<<") (search-forward "\n<<<<<<<" nil t)))
    (conflicts-detect)))

(defun default-configuration--settled ()
  "Offer to stage a file whose conflicts are settled, when it is in a repository."
  (when (stringp (locate-dominating-file (buffer-directory) ".git"))
    '("s" git-stage-file "stages it")))

(defun default-configuration--vim-policy ()
  "Load Vim if its global or major-mode setting asks for it."
  (when (and (not (featurep 'vim))
             (or (and (boundp 'global-vim-mode) global-vim-mode)
                 (and (boundp 'vim-mode-modes) (memq (major-mode) vim-mode-modes))))
    (vim--apply-policy)))

(default-configuration--load
  (commands use-package)
  (use-package debug)
  (use-package risp)
  (use-package common-keymaps)
  (use-package indent)
  (use-package minibuffer
    :commands toggle-floating-minibuffer
    :autoload floating-minibuffer-prompt
    :init (put 'floating-minibuffer-prompt 'minibuffer-reader-role t))

  ;; Match the same paths when these modules are loaded individually.
  (use-package rust-mode
    :mode "\\.rs$"
    :init (default-configuration--language 'rust-mode))
  (use-package risp-mode
    :mode "\\.(lisp|risp)$"
    :commands risp-refresh-vocabulary
    :init (default-configuration--language 'risp-mode))
  (use-package cc-mode
    :mode (("\\.(c|h)$" . c-mode)
           ("\\.(cpp|hpp|cc|hh|cxx|hxx|c\\+\\+|h\\+\\+|C|H|ipp|tpp|ixx|cppm)$" . cpp-mode))
    :autoload cpp-add-raw-string-delimiter
    :init (default-configuration--language 'cc-mode 'c-mode 'cpp-mode))
  (use-package python-mode
    :mode "\\.(py|pyw|pyi)$"
    :init (default-configuration--language 'python-mode))
  (use-package toml-mode
    :mode ("\\.toml$" "(^|[/\\\\])Cargo\\.lock$")
    :init (default-configuration--language 'toml-mode))
  (use-package bash-mode
    :mode ("\\.(sh|bash)$" "(^|[/\\\\])\\.?(bashrc|bash_profile|bash_login|bash_logout|profile)$")
    :autoload bash-add-heredoc-delimiter
    :init (default-configuration--language 'bash-mode))
  (use-package cmake-mode
    :mode ("(^|[/\\\\])CMakeLists\\.txt$" "\\.cmake$")
    :init (default-configuration--language 'cmake-mode))
  (use-package markdown-mode
    :mode "\\.(md|markdown|mdown|mkd)$"
    :init (default-configuration--language 'markdown-mode))
  (use-package json-mode
    :mode "\\.(json|geojson)$"
    :init (default-configuration--language 'json-mode))
  (use-package yaml-mode
    :mode "\\.ya?ml$"
    :init (default-configuration--language 'yaml-mode))
  (use-package zig-mode
    :mode "\\.(zig|zon)$"
    :init (default-configuration--language 'zig-mode))
  (use-package matlab-mode
    :mode "\\.m$"
    :init (default-configuration--language 'matlab-mode))

  (use-package dired
    :bind (("C-x d" . dired) ("C-x C-r" . dired-find-recursive)
           ("C-x C-d" . dired-sidebar))
    :commands (dired-sidebar-left dired-sidebar-right)
    :init (setq *open-directory-callback* 'dired))

  (use-package dired-details :defer t)
  (use-package dired-icons :defer t)
  (use-package wdired :defer t)

  ;; Install the behaviors the editor applies from the first keystroke.
  (use-package completion)
  (use-package preview)
  (use-package clipboard)
  (use-package parens)
  (use-package hl-line)
  (use-package subword)
  (use-package whitespace)
  (use-package overwrite)
  (use-package text-scale)
  (use-package display-line-numbers)
  (use-package auto-revert)
  (use-package fill)
  (use-package visual-line)
  ;; Loaded as soon as there is time, so that `mc/mark-pop' finds the marks set
  ;; before the first command of it.
  (use-package multiple-cursors
    :defer 1
    :bind (("C-c m n" . mc/mark-next-like-this-symbol)
           ("C-c m p" . mc/mark-previous-like-this-symbol)
           ("C-c m C-n" . mc/mark-next-lines)
           ("C-c m C-p" . mc/mark-previous-lines)
           ("C-c m m" . mc/mark-more-like-this-extended)
           ("C-c m a" . mc/mark-all-like-this)
           ("C-c m d" . mc/mark-all-dwim)
           ("C-c m N" . mc/skip-to-next-like-this)
           ("C-c m P" . mc/skip-to-previous-like-this)
           ("C-c m u" . mc/unmark-next-like-this)
           ("C-c m U" . mc/unmark-previous-like-this)
           ("C-c m r" . mc/mark-all-in-region)
           ("C-c m C-r" . mc/mark-all-in-region-regexp)
           ("C-c m l" . mc/edit-lines)
           ("C-c m C-a" . mc/edit-beginnings-of-lines)
           ("C-c m C-e" . mc/edit-ends-of-lines)
           ("C-c m <space>" . set-rectangular-region-anchor)
           ("C-c m C-<space>" . mc/mark-pop)
           ("C-c m t" . mc/mark-sgml-tag-pair)
           ("C-c m i" . mc/insert-numbers)
           ("C-c m I" . mc/insert-letters)
           ("C-c m s" . mc/sort-regions)
           ("C-c m R" . mc/reverse-regions)
           ("C-c m |" . mc/vertical-align-with-space)
           ("C-c m e" . mc/clear)
           ("M-<mouse-1>" . mc/add-cursor-on-click))
    :commands (mc/mark-next-like-this mc/mark-previous-like-this
               mc/mark-next-like-this-word mc/mark-previous-like-this-word
               mc/mark-next-word-like-this mc/mark-previous-word-like-this
               mc/mark-next-symbol-like-this mc/mark-previous-symbol-like-this
               mc/mark-all-words-like-this mc/mark-all-symbols-like-this
               mc/mark-all-like-this-in-defun mc/mark-all-words-like-this-in-defun
               mc/mark-all-symbols-like-this-in-defun
               mc/mark-all-like-this-dwim mc/vertical-align))

  ;; Folding, on hideshow's keys: the `folding' manual page. Loaded at once,
  ;; so that a file opened gets back the folds the session kept for it.
  (use-package folding
    :demand t
    :bind (("C-c @ C-c" . fold-toggle)
           ("C-c @ C-h" . fold-close)
           ("C-c @ C-s" . fold-open)
           ("C-c @ C-M-h" . fold-all)
           ("C-c @ C-M-s" . unfold-all))
    :commands (fold-region))

  (use-package tables
    :bind ("C-c |" . table-align)
    :commands (table-mode global-table-mode table-to-org table-next-field
               table-previous-field table-next-row table-insert-separator)
    :autoload tables--update-keys
    :init (unless (featurep 'tables)
            (make-minor-mode 'table-mode "Tbl")
            (add-hook 'table-mode "post-command-hook" 'tables--update-keys)))
  (use-package buffer-list
    :commands ibuffer
    :bind (("C-x b" . switch-to-buffer-prompt) ("C-x C-b" . buffer-list)
           ("C-x <left>" . previous-buffer) ("C-x <right>" . next-buffer)
           ("C-x C-<left>" . previous-buffer) ("C-x C-<right>" . next-buffer)))
  (use-package tabs
    :bind (("C-x t 2" . tab-new) ("C-x t 0" . tab-close)
           ("C-x t 1" . tab-close-other) ("C-x t o" . tab-next)
           ("C-x t O" . tab-previous) ("C-<tab>" . tab-next)
           ("C-S-<tab>" . tab-previous) ("C-x t <ret>" . tab-switch)
           ("C-x t r" . tab-rename) ("C-x t m" . tab-move)
           ("C-x t b" . switch-to-buffer-other-tab)
           ("C-x t f" . find-file-other-tab) ("C-x t d" . dired-other-tab)))
  (use-package winner)
  (use-package registers)
  (use-package characters)
  (use-package desktop)
  (use-package recent-files
    :bind ("M-g r" . find-recent-file))
  (use-package shell
    :bind (("M-!" . shell-command) ("M-|" . shell-command-on-region)
           ("C-c !" . shell-command-on-region))
    :commands (shell-execute-region shell-command-kill))
  ;; Loaded at once: without it a terminal's keys, C-x and M-x too, all go
  ;; to its program.
  (use-package term)
  (use-package eshell
    :commands (eshell eshell-remote)
    :autoload eshell-start)
  (use-package remote
    :commands remote-list
    :autoload remote-hosts)
  (use-package manpage
    :commands (manpage manpage-rsedit manpage-system manpage-prompt
               manpage-system-prompt manpage-at-point manpage-back
               manpage-reindex)
    :autoload (manpage-home manpage-candidates)
    :init (define-key nil (concat (if (boundp 'help-key) help-key "C-h") " m")
                      'manpage-prompt))
  (use-package help
    :commands (describe-function describe-variable describe-key where-is-command
               describe-bindings describe-mode apropos help-for-help)
    :autoload (describe-prefix-keys install-help-keys help-function
               help-variable help-apropos help-where-is)
    :init (unless (featurep 'help)
            (setq help--installed-key
                  (default-configuration--bind-help
                   (if (boundp 'help-key) help-key "C-h")))))
  ;; On, and loaded the first time a key sequence typed part-way waits.
  (use-package which-key
    :commands which-key-mode
    :autoload which-key-hint
    :init (setq prefix-hint-function 'which-key-hint))
  (use-package risp-repl
    :commands (risp-repl risp-repl-mode risp-repl-eval-print-block))
  (use-package occur
    :bind (("M-s o" . occur) ("M-s g" . grep))
    :commands (occur-regexp grep-regexp grep-in grep-kill))
  (use-package compile
    :bind ("C-c c" . compile)
    :commands compilation-recompile
    :autoload compile-buffer-file)
  (use-package diff
    :mode ("\\.(diff|patch|rej)$" . diff-mode)
    :bind (("C-c = f" . diff) ("C-c = b" . diff-buffers)
           ("C-c = s" . diff-buffer-with-file) ("C-c = d" . diff-directories))
    :autoload (diff-view diff-draw diff-text diff-replacements diff-colour-lines)
    :init (default-configuration--language 'diff 'diff-mode))
  (use-package compare
    :bind (("C-c = F" . compare-files) ("C-c = B" . compare-buffers)
           ("C-c = S" . compare-buffer-with-file))
    :commands compare-diff-file
    :autoload compare-version
    :init (with-eval-after-load 'diff
            (define-key 'diff-view-mode "e" 'compare-diff-file)
            (define-key 'diff-directories-mode "e" 'compare-diff-file)
            (dolist (mode '(diff-mode diff-view-mode))
              (define-key mode "C-c C-e" 'compare-diff-file))
            (dolist (mode '(diff-mode diff-view-mode diff-directories-mode))
              (menu-bar-add '("Diff" "Side by Side") 'compare-diff-file nil :mode mode))))
  (use-package conflicts
    :commands (conflicts-mode conflicts-next conflicts-previous conflicts-first
               conflicts-keep-upper conflicts-keep-lower conflicts-keep-both
               conflicts-keep-base conflicts-keep-this conflicts-compare)
    :autoload conflicts-detect
    ;; Loaded with the first file that has a conflict, opened with it or read
    ;; again after a merge.
    :init (dolist (hook '("find-file-hook" "after-revert-hook"))
            (add-hook nil hook 'default-configuration--with-conflicts))
    :config (progn
              (add-hook nil "conflicts-settled-functions" 'default-configuration--settled)
              (dolist (entry '(("--git" . nil) ("Stage This File" . git-stage-file)
                               ("Next File in Conflict" . git-next-conflict)))
                (menu-bar-add (list "Conflicts" (car entry)) (cdr entry)
                              'default-configuration--settled :mode 'conflicts-mode))))
  (use-package git
    :bind ("C-x g" . git-status)
    :commands (git-command git-show-output)
    :autoload git-root
    :config (default-configuration--load-with-git))
  (use-package git-diff
    :bind (("C-x v =" . git-diff-file) ("C-x v e" . git-compare-file)
           ("C-x v D" . git-diff-head) ("C-x v ~" . git-show-version))
    :commands (git-diff-revision git-diff-staged git-diff-unstaged git-show)
    :init (push 'git-diff default-configuration--with-git))
  (use-package git-commit
    :bind ("C-x v c" . git-commit)
    :mode ("(^|/)(COMMIT_EDITMSG|MERGE_MSG|SQUASH_MSG|TAG_EDITMSG)$" . git-commit-mode)
    :commands (git-commit-amend git-commit-reword git-commit-extend)
    :init (push 'git-commit default-configuration--with-git))
  (use-package git-branch
    :bind (("C-x v b" . git-switch) ("C-x v z" . git-stash)
           ("C-x v +" . git-pull) ("C-x v P" . git-push)
           ("C-x v S" . git-stage-file) ("C-x v ^" . git-next-conflict))
    :commands (git-branch-create git-fetch git-merge git-rebase git-continue git-abort)
    :init (push 'git-branch default-configuration--with-git))
  (use-package git-log
    :bind (("C-x v l" . git-log-file) ("C-x v L" . git-log))
    :commands (git-log-all git-log-revision git-reflog git-cherry-pick git-revert git-reset)
    :init (push 'git-log default-configuration--with-git))
  (use-package git-blame
    :bind (("C-x v g" . git-blame)))
  (use-package git-changes
    :bind (("C-x v n" . git-changes-next) ("C-x v p" . git-changes-previous)
           ("C-x v h" . git-changes-show) ("C-x v k" . git-changes-revert)
           ("C-x v s" . git-changes-stage))
    :commands (git-changes-mode global-git-changes-mode git-changes-set-since)
    ;; Loaded with the first file opened that is in a repository.
    :init (add-hook nil "find-file-hook" 'default-configuration--in-repository)
    :config (dolist (entry '(("--file" . nil) ("Differences of This File" . git-diff-file)
                             ("Side by Side" . git-compare-file)
                             ("As It Was..." . git-show-version)
                             ("History of This File" . git-log-file)
                             ("Who Wrote Each Line" . git-blame)
                             ("--repository" . nil) ("Status" . git-status)
                             ("Commit..." . git-commit)))
              (menu-bar-add (list "Git" (car entry)) (cdr entry) nil
                            :mode 'git-changes-mode)))
  (use-package project
    :defer 0.1
    :bind (("C-x p f" . project-find-file) ("C-x p g" . project-grep)
           ("C-x p G" . project-grep-regexp) ("C-x p r" . project-find-recent-file)
           ("C-x p l" . project-findings) ("C-x p c" . project-compile)
           ("C-x p !" . project-shell-command) ("C-x p p" . project-switch)
           ("C-x p b" . project-switch-to-buffer) ("C-x p e" . project-eshell)
           ("C-x p d" . project-dired) ("C-x p k" . project-kill-buffers)
           ("C-x p v" . project-git-status))
    :commands (project-claim-mode project-tab-mode project-lsp-mode
               project-declare-root project-forget project-show-root project-recompute-root)
    :autoload (project-root project-name project-buffers project-with-root
               project-buffer-p project-claim-buffer project-known-projects
               project-compile-command project-tab-root project-of-buffer
               project-file-p project--announce)
    ;; Loaded with the first file opened, so that `project-file-functions'
    ;; hears of every file.
    :init (add-hook nil "find-file-hook" 'project--announce))
  (use-package findings)
  (use-package code-inspection
    :bind (("M-g i" . imenu) ("M-g I" . imenu-list))
    :commands (which-function-mode eldoc-mode eldoc-doc-buffer)
    :autoload which-function)
  (use-package lsp
    :commands (lsp-mode lsp-shutdown lsp-restart lsp-find-definition
               lsp-find-declaration lsp-find-type-definition lsp-find-implementation
               lsp-find-references lsp-go-back lsp-code-action lsp-complete
               lsp-format-buffer lsp-format-region lsp-hover lsp-signature-help
               lsp-document-symbols lsp-workspace-symbols lsp-rename
               lsp-highlight-symbol lsp-inlay-hints lsp-semantic-tokens
               lsp-clear-decorations lsp-incoming-calls lsp-outgoing-calls
               lsp-pull-diagnostics)
    :autoload (lsp--toggled lsp-server-available-p)
    :init (unless (featurep 'lsp)
            (make-minor-mode 'lsp-mode "LSP")
            (add-hook 'lsp-mode "minor-mode-hook" 'lsp--toggled)))
  (use-package theme
    :bind ("C-c t" . theme-list)
    :commands reset-theme
    :autoload (available-themes select-theme))
  (use-package menus)
  ;; The pickers are commands from the start; their keys, C-c f and those of
  ;; the commands they stand for, are `spyglass-mode''s, off until asked for.
  (use-package spyglass-core :defer t)
  (use-package spyglass-sources :defer t)
  (use-package spyglass-search :defer t)
  (use-package spyglass-dashboard :defer t)
  (use-package spyglass
    :commands (spyglass spyglass-mode spyglass-find-files spyglass-recent-files
               spyglass-buffers spyglass-lines spyglass-grep spyglass-occur
               spyglass-results spyglass-definitions spyglass-commands
               spyglass-help spyglass-describe-function
               spyglass-describe-variable spyglass-manuals spyglass-themes
               spyglass-dashboard)
    :autoload (spyglass-pick spyglass-define-source spyglass-source
               spyglass-setup-keys spyglass-dashboard-at-startup
               spyglass-adapt-faces))
  (use-package vim
    :commands (vim-mode global-vim-mode vim-mode-enable vim-mode-disable
               vim-mode-refresh vim-mode-auto vim-normal-state)
    :autoload (vim--toggled vim--apply-policy)
    :init (unless (featurep 'vim)
            (make-minor-mode 'vim-mode)
            (minor-mode--distributed-policy 'vim-mode 'allow 'view)
            (add-hook 'vim-mode "minor-mode-hook" 'vim--toggled)
            (add-hook nil "after-change-major-mode-hook" 'default-configuration--vim-policy)
            (add-hook nil "after-set-visited-file-name-hook" 'default-configuration--vim-policy)))
  (use-package completion-at-point))

(setq dired-sort 'type)
(setq mouse-mode t)
(setq menu-bar-mode t)

(log "default-configuration loaded")
(provide 'default-configuration)
