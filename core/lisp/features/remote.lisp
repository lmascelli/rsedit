;;; remote --- the connections to other machines, in a buffer.
;;;
;;; M-x remote-list shows the connections the editor has opened, one per line:
;;; the prefix of the names they serve, their state, the delay of the last
;;; heartbeat, the bytes read and written, the processes that run there; d
;;; closes the one on the cursor's line. User manual: the `remote' page.
;;; Design: `doc/architettura-editor.typ, <remoto-connessione>`.

(require 'commands)
(require 'debug)

(make-mode 'remote-list-mode)

(defconst remote-list-buffer-name "*Remote Connections*"
  "The buffer `remote-list' shows the connections in.")

(defconst remote-list-prefix-width 28
  "How many columns the prefixes take. A longer one pushes the rest of its
line along rather than being cut.")

;; ---------------------------------------------------------------------------
;; Drawing
;; ---------------------------------------------------------------------------

(defun remote-list--pad (text width)
  "TEXT followed by enough spaces to reach WIDTH, or TEXT if it is longer."
  (if (>= (length text) width)
      (concat text " ")
      (concat text (make-string (- width (length text)) " "))))

(defun remote-list--bytes (bytes)
  "BYTES, a count, as a person reads it: B, KiB or MiB."
  (cond ((< bytes 1024) (format "%d B" bytes))
        ((< bytes (* 1024 1024)) (format "%d KiB" (/ bytes 1024)))
        (t (format "%d MiB" (/ bytes (* 1024 1024))))))

(defun remote-list--line (connection)
  "The listing line for CONNECTION, as `remote-connections' gives it."
  (let ((delay (nth 2 connection)))
    (concat (remote-list--pad (nth 0 connection) remote-list-prefix-width)
            (remote-list--pad (symbol-name (nth 1 connection)) 14)
            (remote-list--pad (if delay (format "%d ms" (* delay 1000)) "-") 10)
            (remote-list--pad (remote-list--bytes (nth 3 connection)) 12)
            (remote-list--pad (remote-list--bytes (nth 4 connection)) 12)
            (number-to-string (nth 5 connection)))))

(defun remote-list--draw ()
  "Fill the listing buffer with a heading and one line per connection."
  ;; The lines worked out before the listing is written: written, it would
  ;; look modified to itself.
  (let ((lines (mapcar 'remote-list--line (remote-connections))))
    (set-buffer-read-only nil)
    (clear-buffer)
    (insert (remote-list--pad "Prefix" remote-list-prefix-width)
            (remote-list--pad "State" 14)
            (remote-list--pad "Delay" 10)
            (remote-list--pad "Received" 12)
            (remote-list--pad "Sent" 12)
            "Processes\n")
    (mapc (lambda (line) (insert line "\n")) lines))
  (set-buffer-modified-p nil)
  (set-buffer-read-only t))

(defun remote-list--prefix-here ()
  "The prefix of the connection on the cursor's line, or nil."
  (let ((line (current-line))
        (found nil))
    (mapc (lambda (connection)
            (if (string-prefix-p (concat (car connection) " ") line)
                (setq found (car connection))))
          (remote-connections))
    found))

;; ---------------------------------------------------------------------------
;; The commands
;; ---------------------------------------------------------------------------

(defcommand remote-list () nil
  "Show the connections to other machines, with d to close one."
  (buffer-create remote-list-buffer-name :mode 'remote-list-mode :role 'view)
  (switch-to-buffer remote-list-buffer-name)
  (remote-list--draw)
  (goto-line 2))

(defcommand remote-list-refresh () nil
  "List the connections again, keeping the cursor on the same line."
  (let ((here (line-number-at-point)))
    (remote-list--draw)
    (goto-line here)))

(defcommand remote-list-disconnect () nil
  "Close the connection on the cursor's line; the next operation there opens
it again."
  (let ((prefix (remote-list--prefix-here)))
    (if (null prefix)
        (message "No connection on this line")
        (progn
          (unless (remote-disconnect prefix)
            (message "%s is not open" prefix))
          (remote-list-refresh)))))

(define-key 'remote-list-mode "d" 'remote-list-disconnect)
(define-key 'remote-list-mode "g" 'remote-list-refresh)
(define-key 'remote-list-mode "n" 'next-line)
(define-key 'remote-list-mode "p" 'previous-line)
(define-key 'remote-list-mode "q" '(close-buffer remote-list-buffer-name))

(log "remote loaded")
(provide 'remote)
