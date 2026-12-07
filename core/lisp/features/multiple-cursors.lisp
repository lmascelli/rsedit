;;; multiple-cursors --- edit several ranges in one buffer.
;;; User manual: the `multiple-cursors' page.
;;; Design: `doc/architettura-editor.typ, <modifiche-multiple>`.

(require 'commands)

(make-minor-mode 'multiple-cursors-mode "MC")

(defconst mc--limit 256 "Maximum number of cursors in one buffer.")

;; Ranges are (START END PRIMARY), in buffer order. The primary range is
;; also the real selection. Positions are valid for one buffer revision.
(defun mc--primary (ranges)
  "Return the primary range in RANGES."
  (let ((primary nil))
    (dolist (range ranges)
      (when (nth 2 range) (setq primary range)))
    primary))

(defun mc--valid-p ()
  "Return t when the saved ranges still agree with the buffer and point."
  (let ((primary (mc--primary (buffer-get 'mc--ranges))))
    (and primary
         (= (buffer-get 'mc--tick) (buffer-modified-tick))
         (= (point) (nth 1 primary))
         (if (< (car primary) (nth 1 primary))
             (and (use-region-p)
                  (= (region-beginning) (car primary))
                  (= (region-end) (nth 1 primary)))
             (or (not (use-region-p))
                 (= (region-beginning) (region-end)))))))

(defun mc--erase ()
  "Remove secondary cursor decorations and state from the buffer."
  (when (buffer-get 'mc--ranges)
    (buffer-put 'command-remapping (buffer-get 'mc--previous-remapping)))
  (buffer-put 'mc--ranges nil)
  (buffer-put 'mc--tick nil)
  (buffer-put 'mc--previous-remapping nil)
  (remove-overlays 'multiple-cursors)
  (clear-virtual-text 'multiple-cursors))

(defun mc--mode-changed ()
  "Restore the buffer's former command mappings when the mode goes off."
  (unless (minor-mode-p 'multiple-cursors-mode) (mc--erase)))

(defun mc--check ()
  "End the session if another command or a reload changed its positions."
  (unless (mc--valid-p) (minor-mode-off 'multiple-cursors-mode)))

(add-hook 'multiple-cursors-mode "minor-mode-hook" 'mc--mode-changed)
(add-hook 'multiple-cursors-mode "post-command-hook" 'mc--check)
(add-hook 'multiple-cursors-mode "after-revert-hook" 'mc--check)

(defun mc--show (ranges)
  "Install RANGES and draw the secondary selections and cursors."
  (let* ((primary (mc--primary ranges))
         (start (car primary))
         (end (nth 1 primary)))
    (goto-char end)
    (if (< start end) (set-mark start) (deactivate-mark))
    (if (not (cdr ranges))
        (minor-mode-off 'multiple-cursors-mode)
      (unless (minor-mode-p 'multiple-cursors-mode)
        (buffer-put 'mc--previous-remapping (buffer-get 'command-remapping))
        (minor-mode-on 'multiple-cursors-mode)
        (buffer-put 'command-remapping
                    (append mc--remapping (buffer-get 'mc--previous-remapping))))
      (buffer-put 'mc--ranges ranges)
      (buffer-put 'mc--tick (buffer-modified-tick))
      (remove-overlays 'multiple-cursors)
      (clear-virtual-text 'multiple-cursors)
      (dolist (range ranges)
        (unless (nth 2 range)
          (let ((start (car range)) (end (nth 1 range)))
            (if (< start end)
                (make-overlay start end 'region 100 'multiple-cursors)
              (if (or (= end (point-max))
                      (string= (buffer-substring end (+ end 1)) "\n"))
                  (make-virtual-text end " " 'region 100 'multiple-cursors)
                (make-overlay end (+ end 1) 'region 100 'multiple-cursors)))))))))

(defun mc--ready-p ()
  "Return t when cursors can be set in this buffer."
  (let ((why (minor-mode-refusal 'multiple-cursors-mode)))
    (cond (why (message "%s" why) nil)
          ((buffer-read-only-p) (message "Buffer is read-only") nil)
          (t t))))

(defun mc--seed ()
  "Return the primary selection, or the symbol at point."
  (if (and (use-region-p) (< (region-beginning) (region-end)))
      (list (region-beginning) (region-end) t)
    (let ((bounds (bounds-of-thing-at-point 'symbol)))
      (when bounds (list (car bounds) (nth 1 bounds) t)))))

(defun mc--report (ranges)
  "Show and count RANGES, keeping the previous set if there are too many."
  (if (> (length ranges) mc--limit)
      (message "Multiple cursors are limited to %d positions" mc--limit)
    (mc--show ranges)
    (message "%d cursor(s)" (length ranges))))

(defun mc--mark (direction)
  "Mark occurrences of the seed in DIRECTION: next, previous or all."
  (when (mc--ready-p)
    (let ((seed (mc--seed)))
      (if (not seed)
          (message "Select text or place point on a symbol first")
        (let* ((start (car seed))
               (end (nth 1 seed))
               (width (- end start))
               (ranges (if (and (mc--valid-p) (use-region-p))
                           (buffer-get 'mc--ranges)
                         (list seed)))
               (first (car (car ranges)))
               (last-end (nth 1 (car (reverse ranges))))
               (scan (scan-buffer (buffer-substring start end) nil
                                  (if (eq direction 'all) (+ mc--limit 1) 10000)))
               (before nil) (after nil))
          (if (car scan)
              (message "Too many matches for multiple cursors")
            (progn
              (dolist (entry (nth 1 scan))
                (let* ((from (nth 4 entry))
                       (to (+ from width))
                       (range (list from to nil)))
                  (cond ((<= to (if (eq direction 'all) start first))
                         (setq before (cons range before)))
                        ((>= from (if (eq direction 'all) end last-end))
                         (setq after (cons range after))))))
              (cond ((eq direction 'all)
                     (mc--report (append (reverse before) (list seed)
                                         (reverse after))))
                    ((and (eq direction 'previous) before)
                     (mc--report (cons (car before) ranges)))
                    ((and (eq direction 'next) after)
                     (mc--report (append ranges (list (car (reverse after))))))
                    (t
                     (unless (cdr ranges) (mc--show ranges))
                     (message "No %s occurrence" direction))))))))))

(defcommand mc/mark-next-like-this nil nil
  "Add a cursor at the next occurrence of the region or symbol at point."
  (mc--mark 'next))

(defcommand mc/mark-previous-like-this nil nil
  "Add a cursor at the previous occurrence of the region or symbol at point."
  (mc--mark 'previous))

(defcommand mc/mark-all-like-this nil nil
  "Add cursors at all non-overlapping occurrences of the region or symbol."
  (mc--mark 'all))

(defcommand mc/edit-lines nil nil
  "Put a cursor on each line reached by the region, at point's column."
  (cond ((not (mc--ready-p)) nil)
        ((or (not (use-region-p)) (= (region-beginning) (region-end)))
         (message "Select a region across lines first"))
        (t
         (let* ((place (position-to-line-column (point)))
                (line (car (position-to-line-column (region-beginning))))
                (last-line (car (position-to-line-column (- (region-end) 1))))
                (primary-line (min (car place) last-line))
                (column (nth 1 place))
                (ranges nil))
           (if (> (+ (- last-line line) 1) mc--limit)
               (message "Multiple cursors are limited to %d positions" mc--limit)
             (while (<= line last-line)
               (let ((at (line-column-to-position line column)))
                 (setq ranges (cons (list at at (= line primary-line)) ranges)))
               (setq line (+ line 1)))
             (mc--report (reverse ranges)))))))

(defcommand mc/clear nil nil
  "End multiple-cursor editing in the current buffer."
  (minor-mode-off 'multiple-cursors-mode)
  (deactivate-mark))

(defun mc--quit ()
  "End the cursor session and run the usual keyboard quit."
  (mc/clear)
  (keyboard-quit))

(defun mc--coalesce (range reversed)
  "Push RANGE onto REVERSED, merging overlaps and coincident cursors."
  (let ((start (car range)) (previous (car reversed)))
    (if (and previous (or (= start (car previous)) (< start (nth 1 previous))))
        (cons (list (car previous)
                    (max (nth 1 range) (nth 1 previous))
                    (or (nth 2 range) (nth 2 previous)))
              (cdr reversed))
      (cons range reversed))))

(defun mc--place-caret (at primary reversed)
  "Insert a caret at AT into REVERSED, keeping it in descending order."
  ;; A vertical motion can send cursors from different lines to the same
  ;; boundary line, where their columns may put them back in another order.
  (let ((later nil))
    (while (and reversed (> (car (car reversed)) at))
      (setq later (cons (car reversed) later))
      (setq reversed (cdr reversed)))
    (setq reversed (mc--coalesce (list at at primary) reversed))
    (dolist (range later) (setq reversed (cons range reversed)))
    reversed))

(defun mc--edit (text reach)
  "Replace each selection with TEXT, or delete REACH at empty cursors."
  (if (not (mc--valid-p))
      (progn (mc--check) (message "Multiple cursor positions changed"))
    (let ((ranges nil) (edits nil) (landings nil)
          (delta 0) (width (length text)) (limit (point-max)))
      (dolist (range (buffer-get 'mc--ranges))
        (let ((start (car range)) (end (nth 1 range)))
          (when (= start end)
            (setq start (max 0 (+ start (min reach 0))))
            (setq end (min limit (+ end (max reach 0)))))
          (setq ranges (mc--coalesce (list start end (nth 2 range)) ranges))))
      (dolist (range (reverse ranges))
        (let* ((start (car range)) (end (nth 1 range))
               (at (+ start delta width)))
          (when (or (< start end) (> width 0))
            (setq edits (cons (list start end text) edits)))
          (setq landings (mc--coalesce (list at at (nth 2 range)) landings))
          (setq delta (+ delta width (- start end)))))
      (when edits
        (replace-regions (reverse edits))
        (mc--show (reverse landings))))))

(defun mc--self-insert (text &optional n)
  "Type TEXT N times at all cursors."
  (when (> (or n 1) 0)
    (mc--edit (make-string (or n 1) text) 0)))

(defun mc--paste (text)
  "Paste TEXT at all cursors."
  (unless (string= text "") (mc--edit text 0)))

(defcommand mc--yank nil nil
  "Insert the most recent kill at all cursors."
  (let ((text (current-kill)))
    (if text (mc--paste text) (message "Kill ring is empty"))))

(defcommand mc--newline (&optional n) ("p")
  "Insert N newlines at all cursors."
  (when (> (or n 1) 0)
    (mc--edit (make-string (or n 1) "\n") 0)))

(defcommand mc--delete-forward (&optional n) ("p")
  "Delete N characters forward or delete each selection."
  (unless (= (or n 1) 0) (mc--edit "" (or n 1))))

(defcommand mc--delete-backward (&optional n) ("p")
  "Delete N characters backward or delete each selection."
  (unless (= (or n 1) 0) (mc--edit "" (- 0 (or n 1)))))

(defun mc--move (motion count)
  "Apply MOTION with COUNT to each cursor."
  (if (not (mc--valid-p))
      (progn (mc--check) (message "Multiple cursor positions changed"))
    (let ((moved nil))
      (save-excursion
        (dolist (range (buffer-get 'mc--ranges))
          (goto-char (nth 1 range))
          (funcall motion (or count 1))
          (setq moved (mc--place-caret (point) (nth 2 range) moved))))
      (mc--show (reverse moved)))))

(defmacro mc--motion (name motion)
  "Define NAME to apply MOTION at all cursors."
  (list 'defcommand name '(&optional n) '("p") "Move all cursors N times."
        (list 'mc--move (list 'quote motion) 'n)))

(mc--motion mc--forward-char forward-char)
(mc--motion mc--backward-char backward-char)
(mc--motion mc--forward-word forward-word)
(mc--motion mc--backward-word backward-word)
(mc--motion mc--next-line next-line)
(mc--motion mc--previous-line previous-line)
(mc--motion mc--beginning-of-line beginning-of-line)
(mc--motion mc--end-of-line end-of-line)

(defconst mc--remapping
  '((self-insert . mc--self-insert)
    (insert-pasted-text . mc--paste)
    (yank . mc--yank)
    (newline . mc--newline)
    (insert-newline . mc--newline)
    (delete-char . mc--delete-forward)
    (delete-backward-char . mc--delete-backward)
    (electric-pair-delete-char . mc--delete-forward)
    (electric-pair-delete-forward . mc--delete-forward)
    (electric-pair-delete-backward . mc--delete-backward)
    (forward-char . mc--forward-char)
    (backward-char . mc--backward-char)
    (forward-word . mc--forward-word)
    (backward-word . mc--backward-word)
    (next-line . mc--next-line)
    (move-next-line . mc--next-line)
    (previous-line . mc--previous-line)
    (move-previous-line . mc--previous-line)
    (beginning-of-line . mc--beginning-of-line)
    (move-beginning-of-line . mc--beginning-of-line)
    (end-of-line . mc--end-of-line)
    (move-end-of-line . mc--end-of-line)
    (keyboard-quit . mc--quit))
  "Commands that operate on the full cursor set while the mode is active.")

(provide 'multiple-cursors)
