;;; registers --- named text, rectangles, numbers, positions and bookmarks.
;;;
;;; User manual: the `registers' page.
;;; Design: `doc/architettura-editor.typ, <mod-registers>`.

(require 'commands)
(require 'debug)

(defvar save-bookmarks t
  "Keep file bookmarks across runs. With nil, keep them only in memory.")

;; Entries are (NAME KIND VALUE) or (NAME position BUFFER MARKER FILE OFFSET).
;; Only bookmark names, file names and character offsets go to disk.
(defvar registers--slots nil "Single-character registers for this run.")
(defvar registers--bookmarks nil "Named places, most recent first.")
(defvar registers--loaded nil "Whether saved places have been read.")

(defun registers--load ()
  "Read the session on demand, after startup has restored it."
  (unless registers--loaded
    (let ((saved (and save-bookmarks (session-value 'registers-bookmarks))))
      (dolist (entry saved)
        (when (and (consp entry) (stringp (car entry))
                   (stringp (nth 1 entry)) (numberp (nth 2 entry)))
          (setq registers--bookmarks
                (cons (list (car entry) 'position nil nil
                            (nth 1 entry) (nth 2 entry))
                      registers--bookmarks))))
      (setq registers--bookmarks (reverse registers--bookmarks))
      (setq registers--loaded t))))

(defun registers--live (entry)
  "The marker offset of ENTRY or nil, even if a buffer name was reused."
  (let ((buffer (nth 2 entry)) (marker (nth 3 entry)))
    (and buffer marker (member buffer (all-buffer-names))
         (with-current-buffer buffer (lambda () (marker-position marker))))))

(defun registers--discard (entry)
  "Release the marker held by ENTRY, if it has one."
  (when (and (eq (nth 1 entry) 'position) (registers--live entry))
    (with-current-buffer (nth 2 entry)
      (lambda () (delete-marker (nth 3 entry))))))

(defun registers--without (key entries)
  "Remove KEY from ENTRIES without changing their order."
  (let ((kept nil))
    (dolist (entry entries)
      (unless (equal key (car entry)) (setq kept (cons entry kept))))
    (reverse kept)))

(defun registers--store (entry)
  "Replace the register named in ENTRY, releasing its old position."
  (let ((key (car entry)))
    (registers--discard (assoc key registers--slots))
    (setq registers--slots
          (cons entry (registers--without key registers--slots)))
    (message "Stored %s in register %s" (nth 1 entry) key)))

(defun registers--read (key prompt action)
  "Run ACTION with KEY, or read the next character without a Return."
  (cond (key
         (if (and (stringp key) (= (length key) 1))
             (funcall action key)
             (message "A register name is one character")))
        (t
         (message "%s" prompt)
         (read-key-sequence
          (lambda (keys target source)
            (cond ((member keys '("C-g" "<esc>")) (message "Quit"))
                  ((equal keys "<space>") (funcall action " "))
                  (t (registers--read keys prompt action))))))))

(defun registers--position (name)
  "Make a live position at point."
  (list name 'position (current-buffer) (make-marker (point))
        (buffer-file-name) (point)))

(defun registers--capture (key kind)
  "Copy a block or the region to KEY without touching the kill ring."
  (cond ((buffer-role-derived-p (buffer-role) 'prompt)
         (message "Cannot copy from a prompt"))
        ((not (use-region-p)) (message "No active region"))
        (t (let ((value (if (eq kind 'rectangle) (extract-rectangle)
                            (buffer-substring (region-beginning) (region-end)))))
             (when value
               (registers--store (list key kind value))
               (deactivate-mark))))))

(defcommand copy-to-register (&optional key) nil
  "Copy the region to register KEY, reading one character if omitted."
  (registers--read key "Copy to register:"
                   (lambda (k) (registers--capture k 'text))))

(defcommand copy-rectangle-to-register (&optional key) nil
  "Copy the rectangle between point and mark to register KEY."
  (registers--read key "Copy rectangle to register:"
                   (lambda (k) (registers--capture k 'rectangle))))

(defcommand point-to-register (&optional key) nil
  "Save point in register KEY. The position follows edits in this buffer."
  (registers--read key "Point to register:"
                   (lambda (k) (registers--store (registers--position k)))))

(defcommand number-to-register (number &optional key) ("p")
  "Store NUMBER, the prefix argument or one, in register KEY."
  (registers--read key "Number to register:"
                   (lambda (k) (registers--store (list k 'number number)))))

(defcommand increment-register (amount &optional key) ("p")
  "Add AMOUNT, the prefix argument or one, to numeric register KEY."
  (registers--read key "Increment register:"
    (lambda (k)
      (let ((entry (assoc k registers--slots)))
        (if (eq (nth 1 entry) 'number)
            (registers--store (list k 'number (+ amount (nth 2 entry))))
            (message "Register %s does not hold a number" k))))))

(defcommand insert-register (&optional key) nil
  "Insert the text, rectangle or number saved in register KEY."
  (registers--read key "Insert register:"
    (lambda (k)
      (let* ((entry (assoc k registers--slots))
             (kind (nth 1 entry)) (value (nth 2 entry)))
        (cond ((null entry) (message "Empty register %s" k))
              ((eq kind 'text) (insert-pasted-text value))
              ((eq kind 'number) (insert-pasted-text (format "%s" value)))
              ((eq kind 'rectangle) (insert-rectangle value))
              (t (message "Use jump-to-register for a position")))))))

(defun registers--goto (entry)
  "Visit ENTRY's live marker or reopen its file at the saved offset."
  (let ((file (nth 4 entry))
        (offset (nth 5 entry))
        (live (registers--live entry)))
    (cond (live (switch-to-buffer (nth 2 entry)) (goto-char live))
          ((null file) (message "The buffer is no longer open"))
          ((and (not (file-remote-p file)) (not (file-exists-p file)))
           (message "File no longer exists: %s" file))
          (t (find-file-async file
               (lambda (buffer)
                 ;; Async I/O may finish after the user has moved on.
                 (when (and buffer (equal buffer (current-buffer)))
                   (goto-char (min offset (point-max))))))))))

(defcommand window-configuration-to-register (&optional key) nil
  "Keep the selected tab's window configuration in register KEY."
  (registers--read key "Window configuration to register:"
    (lambda (k)
      (let ((cfg (current-window-configuration)))
        (when cfg (registers--store (list k 'windows cfg)))))))

(defcommand jump-to-register (&optional key) nil
  "Go to the position saved in register KEY."
  (registers--read key "Jump to register:"
    (lambda (k)
      (let ((entry (assoc k registers--slots)))
        (cond ((eq (nth 1 entry) 'position) (registers--goto entry))
              ((eq (nth 1 entry) 'windows)
               (unless (set-window-configuration (nth 2 entry))
                 (message "Window configuration unavailable")))
              (t (message "Register %s does not hold a position" k)))))))

(defun registers--description (entry)
  "Describe ENTRY on one line."
  (let ((kind (nth 1 entry)) (value (nth 2 entry)))
    (cond ((eq kind 'position)
           (format "%s  @%s" (or (nth 4 entry) value "closed")
                   (or (registers--live entry) (nth 5 entry))))
          ((eq kind 'windows) "window configuration")
          ((eq kind 'rectangle) (format "rectangle, %d rows" (length value)))
          ((eq kind 'text)
           (let ((preview (substring value 0 (min 56 (length value)))))
             (concat (prin1-to-string preview)
                     (if (< 56 (length value)) "…" ""))))
          (t (format "%s" value)))))

(defcommand view-register (&optional key) nil
  "Describe the contents of register KEY in the echo area."
  (registers--read key "View register:"
    (lambda (k)
      (let ((entry (assoc k registers--slots)))
        (message "%s: %s" k (if entry (registers--description entry) "empty"))))))

;; Only the serializable part of a file position belongs in the session.
(defun registers--save ()
  "Refresh the saved file locations before the session is written."
  (session-set-transient 'registers-bookmarks (not save-bookmarks))
  (when (and save-bookmarks registers--loaded)
    (let ((saved nil))
      (dolist (entry registers--bookmarks)
        (when (nth 4 entry)
          (setq saved (cons (list (car entry) (nth 4 entry)
                                  (or (registers--live entry) (nth 5 entry)))
                            saved))))
      (setq saved (reverse saved))
      (unless (equal saved (session-value 'registers-bookmarks))
        (set-session-value 'registers-bookmarks saved)))))

(defun registers--update (old closing)
  "Follow a buffer rename or save, or detach markers just before closing."
  (let ((update
         (lambda (entry)
           (if (and (eq (nth 1 entry) 'position)
                    (equal old (nth 2 entry)) (marker-position (nth 3 entry)))
               (list (car entry) 'position (unless closing (current-buffer))
                     (unless closing (nth 3 entry)) (buffer-file-name)
                     (marker-position (nth 3 entry)))
               entry))))
    (setq registers--slots (mapcar update registers--slots))
    (setq registers--bookmarks (mapcar update registers--bookmarks)))
  (registers--save))

(defun registers--close ()
  "Remember moved offsets while the buffer still owns its markers."
  (unless (or (buffer-role-derived-p (buffer-role) 'prompt)
              (buffer-role-derived-p (buffer-role) 'completion))
    (registers--update (current-buffer) t)))

(defun registers--rename ()
  "Keep live places under the new buffer name."
  (registers--update renamed-buffer-old-name nil))

(defun registers--written ()
  "Update the path after write-file, even if the buffer name stayed."
  (registers--update (current-buffer) nil))

(defun registers--opened ()
  "Reattach stored positions when their file is visited again."
  (registers--load)
  (let* ((file (buffer-file-name))
         (attach (lambda (entry)
                   (if (and file (eq (nth 1 entry) 'position)
                            (null (nth 3 entry)) (equal file (nth 4 entry)))
                       (list (car entry) 'position (current-buffer)
                             (make-marker (nth 5 entry)) file (nth 5 entry))
                       entry))))
    (setq registers--slots (mapcar attach registers--slots))
    (setq registers--bookmarks (mapcar attach registers--bookmarks))))

(add-hook nil "before-close-hook" 'registers--close)
(add-hook nil "after-rename-buffer-hook" 'registers--rename)
(add-hook nil "after-set-visited-file-name-hook" 'registers--written)
(add-hook nil "find-file-hook" 'registers--opened)
(add-hook nil "before-session-save-hook" 'registers--save)

(defun registers--valid-name (name)
  "Whether NAME can appear as one line in the bookmark list."
  (and (stringp name) (not (equal (string-trim name) ""))
       (not (string-match-p "[\r\n]" name))))

(defcommand bookmark-set (name) ("sSet bookmark: ")
  "Remember point as NAME, replacing a bookmark with that name.
A place in a file is kept across sessions."
  (registers--load)
  (if (not (registers--valid-name name))
      (message "Choose a nonempty bookmark name")
      (registers--discard (assoc name registers--bookmarks))
      (setq registers--bookmarks
            (cons (registers--position name)
                  (registers--without name registers--bookmarks)))
      (registers--save)
      (message "Bookmark set: %s" name)))

(defun registers--choose (prompt action)
  "Read an existing bookmark, completing by name with the path beside it."
  (registers--load)
  (if (null registers--bookmarks) (message "No bookmarks")
      (minibuffer-read prompt action
        (lambda (input)
          (fuzzy-filter input
            (mapcar (lambda (entry) (cons (car entry) (registers--description entry)))
                    registers--bookmarks)))
        nil :require-match t)))

(defcommand bookmark-jump (&optional name) nil
  "Jump to bookmark NAME, reading it with completion when omitted."
  (registers--load)
  (if name
      (let ((entry (assoc name registers--bookmarks)))
        (if entry (registers--goto entry) (message "No such bookmark: %s" name)))
      (registers--choose "Jump to bookmark:" 'bookmark-jump)))

(defcommand bookmark-delete (&optional name) nil
  "Forget bookmark NAME."
  (registers--load)
  (if name
      (let ((entry (assoc name registers--bookmarks)))
        (when entry
          (registers--discard entry)
          (setq registers--bookmarks (registers--without name registers--bookmarks))
          (registers--save)
          (message "Deleted bookmark %s" name)))
      (registers--choose "Delete bookmark:" 'bookmark-delete)))

(defcommand bookmark-rename (&optional old new) nil
  "Change bookmark OLD to NEW without replacing another bookmark."
  (registers--load)
  (cond ((null old) (registers--choose "Rename bookmark:" 'bookmark-rename))
        ((null (assoc old registers--bookmarks)) (message "No such bookmark: %s" old))
        ((null new) (minibuffer-read "New name:"
                     (lambda (name) (bookmark-rename old name)) nil nil))
        ((or (not (registers--valid-name new)) (assoc new registers--bookmarks))
         (message "Choose a new, nonempty bookmark name"))
        (t (setq registers--bookmarks
                 (cons (cons new (cdr (assoc old registers--bookmarks)))
                       (registers--without old registers--bookmarks)))
           (registers--save)
           (message "Renamed bookmark to %s" new))))

(make-mode 'bookmark-list-mode)

(defun registers--list (name entries bookmarks)
  "Show ENTRIES as a read-only list, keeping keys separate from labels."
  (when (and (member name (all-buffer-names))
             (not (eq (major-mode name) 'bookmark-list-mode)))
    (signal 'error (list (format "Buffer %s is already in use" name))))
  (buffer-create name :mode 'bookmark-list-mode :role 'view)
  (switch-to-buffer name)
  (set-buffer-read-only nil)
  (clear-buffer)
  (buffer-put 'registers--names (mapcar 'car entries))
  (buffer-put 'registers--named bookmarks)
  (dolist (entry entries)
    (insert (string-pad (car entry) 20) "  " (registers--description entry) "\n"))
  (goto-char 0)
  (set-buffer-modified-p nil)
  (set-buffer-read-only t))

(defcommand list-bookmarks () nil
  "List bookmarks. Return visits one, d deletes it and q closes the list."
  (registers--load)
  (registers--list "*Bookmarks*" registers--bookmarks t))

(defcommand list-registers () nil
  "Show a description of each register in a read-only buffer."
  (registers--list "*Registers*" registers--slots nil))

(defun registers--here ()
  "Return the key on this line of the listing."
  (nth (- (line-number-at-point) 1) (buffer-get 'registers--names)))

(defun registers--visit ()
  "Visit a position or describe a register on the current line."
  (let ((key (registers--here)))
    (when key
      (cond ((buffer-get 'registers--named) (bookmark-jump key))
            ((member (nth 1 (assoc key registers--slots)) '(position windows))
             (jump-to-register key))
            (t (view-register key))))))

(defun registers--refresh ()
  "Regenerate this listing."
  (if (buffer-get 'registers--named) (list-bookmarks) (list-registers)))

(defun registers--delete ()
  "Release the item on the current line and redraw the listing."
  (let ((key (registers--here)))
    (when key
      (if (buffer-get 'registers--named)
          (bookmark-delete key)
          (progn (registers--discard (assoc key registers--slots))
                 (setq registers--slots (registers--without key registers--slots))))
      (registers--refresh))))

(define-key 'bookmark-list-mode "<ret>" 'registers--visit)
(define-key 'bookmark-list-mode "d" 'registers--delete)
(define-key 'bookmark-list-mode "g" 'registers--refresh)
(define-key 'bookmark-list-mode "n" 'next-line)
(define-key 'bookmark-list-mode "p" 'previous-line)
(define-key 'bookmark-list-mode "q" '(close-buffer (current-buffer)))
(define-key nil "C-x r s" 'copy-to-register)
(define-key nil "C-x r r" 'copy-rectangle-to-register)
(define-key nil "C-x r i" 'insert-register)
(define-key nil "C-x r <space>" 'point-to-register)
(define-key nil "C-x r w" 'window-configuration-to-register)
(define-key nil "C-x r j" 'jump-to-register)
(define-key nil "C-x r n" 'number-to-register)
(define-key nil "C-x r +" 'increment-register)
(define-key nil "C-x r m" 'bookmark-set)
(define-key nil "C-x r b" 'bookmark-jump)
(define-key nil "C-x r l" 'list-bookmarks)

(provide 'registers)
