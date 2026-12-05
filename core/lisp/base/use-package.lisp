;;; use-package --- declare how to load and configure a module.
;;;
;;; User manual: the `use-package' page.
;;; Design: `doc/architettura-editor.typ, <mod-use-package>`.

(require 'commands)

(defun use-package--error (template &rest args)
  "Signal an error in a `use-package' declaration."
  (signal 'error (list (concat "use-package: " (apply 'format template args)))))

(defun use-package--keyword-p (value)
  "Whether VALUE is a keyword symbol."
  (and (symbolp value) (string-prefix-p ":" (symbol-name value))))

(defun use-package--name-p (value)
  "Whether VALUE can name a feature, function or variable in a declaration."
  (and (symbolp value) value (not (eq value t))
       (not (use-package--keyword-p value))))

(defun use-package--parse (forms)
  "Group FORMS into a list of clauses, each starting with its keyword."
  (let ((clauses nil))
    (while forms
      (let ((keyword (car forms))
            (args nil))
        (unless (memq keyword '(:disabled :load-path :requires :preface
                                :if :when :unless :after :custom :bind :hook :mode
                                :commands :autoload :init :defer :demand :config))
          (use-package--error "unknown keyword %s" keyword))
        (setq forms (cdr forms))
        (while (and forms (not (use-package--keyword-p (car forms))))
          (setq args (cons (car forms) args)
                forms (cdr forms)))
        (setq clauses (cons (cons keyword (reverse args)) clauses))))
    (reverse clauses)))

(defun use-package--args (keyword clauses)
  "Collect the arguments of KEYWORD, in their order across CLAUSES."
  (let ((args nil))
    (dolist (clause clauses)
      (when (eq (car clause) keyword)
        (setq args (append args (cdr clause)))))
    args))

(defun use-package--flag (keyword clauses)
  "Read KEYWORD as a switch in CLAUSES, or an idle delay for :defer."
  (let* ((clause (assq keyword clauses))
         (value (nth 1 clause)))
    (cond ((null clause) nil)
          ((null (cdr clause)) t)
          ((and (null (nthcdr 2 clause))
                (or (memq value '(nil t))
                    (and (eq keyword :defer) (numberp value) (>= value 0))))
           value)
          ((eq keyword :defer)
           (use-package--error ":defer expects t, nil or non-negative seconds"))
          (t (use-package--error "%s expects t or nil" keyword)))))

(defun use-package--names (keyword args)
  "Read one or more names from ARGS for KEYWORD."
  (let ((names (if (and (null (cdr args)) (listp (car args)))
                   (car args)
                 args)))
    (let ((tail names))
      (while (consp tail)
        (unless (use-package--name-p (car tail))
          (use-package--error "%s expects names" keyword))
        (setq tail (cdr tail)))
      (when tail (use-package--error "%s expects a proper list of names" keyword)))
    names))

(defun use-package--after-test (selector)
  "Build a test for SELECTOR and collect the feature names it uses."
  (cond
   ((use-package--name-p selector)
    (list `(featurep ',selector) selector))
   ((consp selector)
    (let* ((combiner (car selector))
           (any (memq combiner '(:any :or)))
           (children (if (or any (memq combiner '(:all :and)))
                         (cdr selector)
                       selector))
           (tests nil)
           (features nil))
      (while (consp children)
        (let ((child (use-package--after-test (car children))))
          (setq tests (cons (car child) tests)
                features (append features (cdr child))))
        (setq children (cdr children)))
      (when children (use-package--error ":after expects a proper list"))
      (cons (cons (if any 'or 'and) (reverse tests)) features)))
   (t (use-package--error ":after expects a feature or a selector"))))

(defun use-package--wait (features ready run)
  "Call RUN once READY becomes true after one of FEATURES is loaded."
  (let ((done nil))
    (let ((check (lambda ()
                   (when (and (not done) (funcall ready))
                     (setq done t)
                     (funcall run)))))
      (dolist (feature features)
        (unless done
          (eval-after-load feature check))))))

(defun use-package--define (definition)
  "Evaluate a generated function DEFINITION in the top-level namespace."
  ;; A defun evaluated in this helper would only bind its name in this call.
  (let ((result (eval-string-top-level (prin1-to-string definition))))
    (unless (car result) (use-package--error "%s" (nth 1 result)))))

(defun use-package--require-for (feature name)
  "Load FEATURE so that it can supply a callable named NAME."
  (unless (require feature)
    (use-package--error "cannot load %s for %s" feature name)))

(defun use-package--invoke (feature name args)
  "Load FEATURE and retry the call to NAME with ARGS."
  (when (featurep feature)
    (use-package--error "%s did not define %s" feature name))
  (use-package--require-for feature name)
  (apply name args))

(defun use-package--autoload (feature name interactive)
  "Load FEATURE on the first call to NAME, offering it in M-x if INTERACTIVE."
  (unless (featurep feature)
    (unless (functionp name)
      (use-package--define
       `(defun ,name (&rest args)
          ,(format "Load %s and call %s." feature name)
          (use-package--invoke ',feature ',name args)))
      (put name 'use-package--autoload feature))
    (when (and interactive (eq (get name 'use-package--autoload) feature)
               (not (get name 'interactive-function)))
      ;; Load before asking for arguments, which come from the real command.
      (let ((entry (intern (concat "use-package--interactive/" (symbol-name name)))))
        (use-package--define
         `(defun ,entry (&rest ignored)
            ,(format "Load %s before running %s interactively." feature name)
            (use-package--require-for ',feature ',name)
            (when (eq (get ',name 'interactive-function) ',entry)
              (put ',name 'interactive-function ',name))
            (call-interactively ',name)))
        (put name 'interactive-function entry)
        (unless (commandp name) (register-command name nil))
        (eval-after-load feature
          (lambda ()
            ;; Redirect to the command itself. The dispatcher reads any
            ;; symbol here as a target, including nil.
            (when (eq (get name 'interactive-function) entry)
              (put name 'interactive-function name))))))))

(defun use-package--hook-name-p (value)
  "Whether VALUE names a hook by its event string or major mode symbol."
  (or (stringp value) (use-package--name-p value)))

(defun use-package--hooks (args default)
  "Read the hook pairs in ARGS, using DEFAULT for an omitted function."
  (cond
   ((null args) nil)
   ((use-package--hook-name-p args) (list (cons args default)))
   ((and (consp args) (use-package--name-p (cdr args)))
    ;; In a dotted macro argument, the reader can leave the car as syntax.
    (let* ((target (read (prin1-to-string (car args))))
           (targets (if (consp target) target (list target)))
           (pairs nil))
      (while (consp targets)
        (unless (use-package--hook-name-p (car targets))
          (use-package--error ":hook expects a mode symbol or hook string"))
        (setq pairs (cons (cons (car targets) (cdr args)) pairs)
              targets (cdr targets)))
      (when targets (use-package--error ":hook expects a proper list of hooks"))
      (reverse pairs)))
   ((consp args) (append (use-package--hooks (car args) default)
                         (use-package--hooks (cdr args) default)))
   (t (use-package--error ":hook expects a hook or a pair with a function"))))

(defun use-package--string-pairs (keyword args &optional default)
  "Read pairs of strings and names for KEYWORD, using DEFAULT for bare strings."
  (cond
   ((null args) nil)
   ((and default (stringp args)) (list (cons args default)))
   ((and (consp args) (stringp (car args))
         (or (null (cdr args)) (use-package--name-p (cdr args))))
    (list (cons (car args) (or (cdr args) default))))
   ((consp args) (append (use-package--string-pairs keyword (car args) default)
                         (use-package--string-pairs keyword (cdr args) default)))
   (t (use-package--error "%s expects pairs of a string and a name" keyword))))

(defvar use-package--mode-hooks nil
  "Functions declared for entry into particular major modes, as mode/function pairs.")

(defun use-package--mode-hook ()
  "Run `use-package' hooks for the current major mode."
  (let ((mode (major-mode)))
    (dolist (hook use-package--mode-hooks)
      (when (eq (car hook) mode)
        (condition-case why (funcall (cdr hook))
          (error (log (format "use-package hook %s: %s" (cdr hook) why))))))))

(defun use-package--add-hook (hook function)
  "Add FUNCTION for the editor hook string or major mode symbol HOOK."
  (if (stringp hook)
      (add-hook nil hook function)
    (progn
      (append-to-list 'use-package--mode-hooks (cons hook function))
      (add-hook nil "after-change-major-mode-hook" 'use-package--mode-hook))))

(defun use-package--custom (entry)
  "Turn a customization ENTRY into a setting of a Risp variable."
  (unless (and (consp entry) (use-package--name-p (car entry)) (consp (cdr entry))
               (or (null (nthcdr 2 entry))
                   (and (consp (nthcdr 2 entry)) (stringp (nth 2 entry))
                        (null (nthcdr 3 entry)))))
    (use-package--error ":custom expects (VARIABLE VALUE [DOC])"))
  `(setq ,(car entry) ,(nth 1 entry)))

(defmacro use-package (name &rest clauses)
  "Declare when to load feature NAME and how to set it up using CLAUSES.

See the `use-package' manual page for the keywords and examples."
  (unless (use-package--name-p name)
    (use-package--error "expected a feature name"))
  (let ((options (use-package--parse clauses)))
    (unless (use-package--flag :disabled options)
      (let* ((requires (use-package--names :requires (use-package--args :requires options)))
             (paths (use-package--args :load-path options))
             (after (use-package--args :after options))
             (config (use-package--args :config options))
             (binds (use-package--string-pairs :bind (use-package--args :bind options)))
             (file-modes (use-package--string-pairs :mode (use-package--args :mode options) name))
             (mode (if (string-suffix-p "-mode" (symbol-name name)) name
                     (intern (concat (symbol-name name) "-mode"))))
             (hooks (use-package--hooks (use-package--args :hook options) mode))
             (commands (use-package--names :commands (use-package--args :commands options)))
             (autoloads (use-package--names :autoload (use-package--args :autoload options)))
             (defer (if (assq :defer options)
                        (use-package--flag :defer options)
                      (and (not (use-package--flag :demand options))
                           (or commands autoloads binds hooks file-modes))))
             (conditions nil)
             (setup nil)
             (triggers nil))
        (dolist (clause options)
          (when (memq (car clause) '(:if :when :unless))
            (unless (and (consp (cdr clause)) (null (nthcdr 2 clause)))
              (use-package--error "%s expects one form" (car clause)))
            (let ((form (nth 1 clause)))
              (setq conditions (cons (if (eq (car clause) :unless) `(not ,form) form)
                                     conditions)))))
        (when (and (null (cdr paths)) (consp (car paths))) (setq paths (car paths)))
        (dolist (path paths)
          (unless (stringp path) (use-package--error ":load-path expects directory strings")))
        (dolist (binding binds)
          (when (cdr binding) (setq commands (cons (cdr binding) commands)))
          (setq setup (cons `(define-key nil ,(car binding) ',(cdr binding)) setup)))
        (dolist (hook hooks)
          (setq autoloads (cons (cdr hook) autoloads)
                setup (cons `(use-package--add-hook ',(car hook) ',(cdr hook)) setup)))
        (when defer
          (dolist (function autoloads)
            (setq triggers (cons `(use-package--autoload ',name ',function nil) triggers)))
          (dolist (command commands)
            (setq triggers (cons `(use-package--autoload ',name ',command t) triggers))))
        (let ((body `(progn
                       ,@(mapcar 'use-package--custom (use-package--args :custom options))
                       ,@triggers
                       ,@(use-package--args :init options)
                       ,@(mapcar (lambda (entry) `(add-auto-mode ,(car entry) ',(cdr entry) ',name))
                                 file-modes)
                       ,(if defer
                            `(progn
                               ,(when config
                                  `(eval-after-load ',name (lambda (&rest ignored) ,@config)))
                               ,@(reverse setup)
                               ,(when (numberp defer)
                                  `(unless (featurep ',name)
                                     (run-with-idle-timer ,defer nil 'require ',name))))
                          `(when (require ',name) ,@config ,@(reverse setup))))))
          `(progn
             ,@(mapcar (lambda (path) `(add-to-list 'lisp-path (expand-file-name ,path)))
                       (reverse paths))
             (when (and ,@(mapcar (lambda (dep) `(featurep ',dep)) requires))
               ,@(use-package--args :preface options)
               (when (and ,@(reverse conditions))
                 ,(if (or (car after) (cdr after))
                      (let* ((selector (if (cdr after) after (car after)))
                             (gate (use-package--after-test selector))
                             (test (car gate)))
                        `(if ,test ,body
                           (use-package--wait ',(cdr gate) (lambda (&rest ignored) ,test)
                                              (lambda (&rest ignored) ,body))))
                    body)))))))))

(provide 'use-package)
