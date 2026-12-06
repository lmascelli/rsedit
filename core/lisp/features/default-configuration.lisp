;;; default-configuration --- the editor as it comes: its modules and settings.
;;;
;;; Loads every module the editor ships, and sets what the editor starts with,
;;; so that the init.lisp it writes is one line and what you add to it.
;;; User manual: the `configuration' page.
;;; Design: `doc/architettura-editor.typ, <mod-default-configuration>`.

(defvar default-configuration-skip nil
  "The modules `default-configuration' does not load, as a list of their
names; set it before requiring it. A module that one still loaded needs is
loaded anyway.")

(defmacro default-configuration--load (&rest declarations)
  "Load DECLARATIONS in order, honoring `default-configuration-skip'."
  (let ((names (mapcar (lambda (declaration) (nth 1 declaration)) declarations)))
    `(progn
       (defconst default-configuration-modules ',names
         "The modules `default-configuration' loads, in this order.")
       ,@(mapcar
          (lambda (declaration)
            (let ((name (nth 1 declaration)))
              `(unless (memq ',name default-configuration-skip)
                 ;; Bootstrap the macro and keep loading if it was skipped.
                 (if (featurep 'use-package)
                     ,declaration
                   (require ',name)))))
          declarations))))

(default-configuration--load
  (use-package commands)
  (use-package use-package)               ; declare how to load and configure a module
  (use-package debug)
  (use-package common-keymaps)
  (use-package indent)                    ; what Tab does; a mode plugs its own rule in
  (use-package minibuffer)                ; the prompt in a floating window, for who prefers it
  (use-package rust-mode)                 ; colouring for Rust source
  (use-package risp-mode)                 ; colouring and indentation for this editor's own Lisp
  (use-package cc-mode)                   ; colouring and indentation for C/C++ source
  (use-package python-mode)               ; colouring and indentation for Python
  (use-package toml-mode)                 ; colouring and indentation for TOML
  (use-package bash-mode)                 ; colouring and indentation for Bash
  (use-package cmake-mode)                ; colouring and indentation for CMake
  (use-package markdown-mode)             ; headings, links and code in Markdown
  (use-package json-mode)                 ; colouring and indentation for JSON
  (use-package yaml-mode)                 ; colouring and indentation for YAML
  (use-package zig-mode)                  ; colouring and indentation for Zig and ZON
  (use-package matlab-mode)               ; colouring and indentation for MATLAB
  (use-package dired)                     ; a directory in a buffer, C-x d
  (use-package completion)                ; Tab shows every candidate at once, in a strip
  (use-package preview)                   ; C-x r t shows its replacement before you commit to it
  (use-package clipboard)                 ; kills also go to the system clipboard
  (use-package electric-pair)             ; typing an opening bracket gives you the pair
  (use-package show-paren)                ; the bracket next to the cursor drawn with its partner
  (use-package hl-line)                   ; highlight the current logical line when enabled
  (use-package subword)                   ; identifier parts for word motion and killing
  (use-package whitespace)                ; the blanks at the ends of lines, drawn and cleaned
  (use-package overwrite)                 ; Insert, and what you type replaces what is there
  (use-package display-line-numbers)      ; M-x display-line-numbers-mode numbers the lines
  (use-package auto-revert)               ; a file changed on disk is read again
  (use-package fill)                      ; M-q fills a paragraph, M-x auto-fill-mode as you type
  (use-package visual-line)               ; M-x visual-line-mode wraps words on screen only
  (use-package tables)                    ; C-c | aligns a table, M-x table-mode for Org's keys
  (use-package buffer-list)               ; C-x b to switch, C-x C-b for the whole list
  (use-package tabs)                      ; C-x t: layouts of windows, one in view at a time
  (use-package recent-files)              ; M-g r to open a file opened before
  (use-package shell)                     ; M-! runs a command and shows what it said
  (use-package eshell)                    ; M-x eshell, a shell in a buffer, and Lisp at its prompt
  (use-package remote)                    ; M-x remote-list, the connections to other machines
  (use-package manpage)                   ; C-h m, and K on a word
  (use-package help)                      ; C-h f, C-h k, C-h b: the editor describing itself
  (use-package risp-repl)                 ; M-x risp-repl, a buffer where C-j evaluates Lisp
  (use-package occur)                     ; M-s o and M-s g, and the lists M-g n walks
  (use-package compile)                   ; C-c c, and M-g n to walk what it complained about
  (use-package project)                   ; C-x p: find, search, build and run in a project
  (use-package findings)                  ; what tools said about a file, drawn, and M-g f
  (use-package lsp)                       ; language servers, off until lsp-mode is asked for
  (use-package theme)                     ; C-c t to choose how faces are drawn
  (use-package menus)                     ; F10 for the menu bar, a right click for a menu
  (use-package vim)                       ; M-x vim-mode, modal editing in a buffer
  (use-package completion-at-point))      ; the sources C-M-i asks for completions

;; Directories first, then files, in a directory listing.
(setq dired-sort 'type)

;; The mouse: click to put point, wheel to scroll the window under the pointer.
;;
;; On here rather than in the editor's own defaults because it costs something.
;; While the editor is reading the mouse the terminal is not, so selecting text
;; with the mouse to paste it into another program stops working -- hold Shift
;; in most terminals to get it back for one drag.
(setq mouse-mode t)

;; The menu bar: a row above the windows in a terminal, a bar in a window.
(setq menu-bar-mode t)

(log "default-configuration loaded")
(provide 'default-configuration)
