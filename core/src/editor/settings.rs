//! The Lisp variables the editor reads: their names, their first values, what
//! `C-h v` says of them, and a reader for each that copes with one unset or
//! set to the wrong shape. A reader takes an `Env` and nothing of the editor,
//! and is called before any of the editor's locks is taken.
//!
//! Design: `doc/architettura-editor.typ, <avvio>`.

use super::*;
use crate::editor::frame::HIGHLIGHT_ALL_MATCHES;
use crate::editor::session::{SAVE_HISTORY, SAVE_RECENT, SESSION_SAVE_INTERVAL};
use crate::editor::visits::{RECENT_FILES_LENGTH, SAVE_PLACE};
use crate::feature::isearch::{CASE_FOLD, ISEARCH_LAZY_COUNT};
use crate::feature::minibuffer::{HISTORY_LENGTH, MINIBUFFER_COMPLETION_START};
use crate::feature::password::{PASSWORD_CACHE, PASSWORD_CACHE_EXPIRY, READ_HIDE_CHAR};
use crate::host::remote::bootstrap::{Remember, Settings};
use crate::jobs::autosave::{AUTO_SAVE, AUTO_SAVE_DIRECTORY, AUTO_SAVE_INTERVAL};
use crate::jobs::watcher::WATCH_FILE_INTERVAL;
use crate::primitives::fill::{
    FILL_COLUMN, FILL_COMMENTS, FILL_SEPARATE_COMMENTS, FILL_SEPARATE_LIST_ITEMS,
};
use crate::primitives::narrowing::{NARROW_TO_DEFUN_INCLUDE_COMMENTS, PAGE_DELIMITER};
use crate::primitives::terminals::{TERM_NAME, TERM_PALETTE, TERM_SCROLLBACK_LINES};
use crate::primitives::verbs::DELETE_TRAILING_LINES;
use risp::VARIABLE_DOCUMENTATION;

/// A Lisp variable the editor reads, and what `C-h v` says about it.
pub struct Setting {
    /// The variable's name.
    pub name: &'static str,
    /// What `C-h v` shows for it.
    pub doc: &'static str,
}

/// The settings the editor reads, with their documentation. Each starts with
/// a value, set in `create_global_env`, so `C-h v` also shows what it is.
pub const SETTINGS: &[Setting] = &[
    Setting {
        name: uniquify::BUFFER_NAME_STYLE,
        doc: "How visiting buffers distinguish files with the same name. The initial symbol \
              'default uses numbered names in the bare editor and lets the standard configuration \
              choose 'post-forward-angle-brackets (name<dir>). Use 'forward for dir/name, or nil \
              to keep numbered names in either profile. Set it before opening files.\n\n\
              Example:\n\
              (setq uniquify-buffer-name-style 'forward)",
    },
    Setting {
        name: ECHO_MESSAGE_TIMEOUT,
        doc: "How many seconds a message stays in the echo area. Each new message starts the \
              count again; nil, or anything but a number, keeps a message until another \
              replaces it.\n\n\
              Example:\n\
              \x20 (setq echo-message-timeout nil)",
    },
    Setting {
        name: MAX_ECHO_AREA_HEIGHT,
        doc: "How many rows the echo area may grow to, for a message of more than one line: \
              a number under 1 is that part of the frame's height, one of 1 or more that many \
              rows, as Emacs' `max-mini-window-height'. The windows above give the rows up \
              while the message is shown. A message with more lines shows its first ones, the \
              last row saying how many are left out; 1 keeps every message on one row. 0.25 \
              unless you change it; anything else but a positive number counts as 0.25.\n\n\
              Example:\n\
              \x20 (setq max-echo-area-height 10)",
    },
    Setting {
        name: PREFIX_HINT_FUNCTION,
        doc: "The function asked what to show of a key sequence typed part-way, once it has \
              waited `prefix-hint-delay' seconds for its next key: called with the keys so far, \
              written as `define-key' writes keys, and the columns and rows the echo area has, \
              it returns the text the echo area shows until the sequence ends, or nil. Asked \
              again at once as the sequence grows while there is something on screen. nil asks \
              nothing; `which-key-mode' sets it.\n\n\
              Example:\n\
              \x20 (setq prefix-hint-function 'which-key-hint)",
    },
    Setting {
        name: PREFIX_HINT_DELAY,
        doc: "How many seconds a key sequence typed part-way waits for its next key before \
              `prefix-hint-function' is asked about it. Anything but a number that is not \
              negative counts as 1.\n\n\
              Example:\n\
              \x20 (setq prefix-hint-delay 0.4)",
    },
    Setting {
        name: MODE_LINE_FORMAT,
        doc: "Format of each window's status line. A string expands literally. A list \
              holds (FORMAT PRIORITY FACE [SHORT]) segments, with the symbol \
              mode-line-format-right-align before the right group. FACE can be nil. \
              Lower priorities shorten first, then disappear first. Invalid formats \
              use the adaptive default.\n\n\
              %b buffer, %f file or buffer, %d directory, %* modified and line endings, \
              %i I/O and auto-save, %m major mode (%M without -mode), %n minor modes \
              (%N initials), scale and narrowing, %s local state, %C context at point, %P project, %e file coding, %! findings, \
              %l line from 1, %c column from 0, %p All, Top, Bot or percentage, %% per cent.\n\n\
              Example:\n\
              (setq mode-line-format \" %b  L%l C%c \")",
    },
    Setting {
        name: TAB_BAR_SHOW,
        doc: "When the tab bar is shown, on the first row of the frame: a number N while there \
              are more than N tabs, so 1 only with a second tab; t always; nil never. The \
              windows give the row up while the bar has it.\n\n\
              Example:\n\
              \x20 (setq tab-bar-show t)",
    },
    Setting {
        name: TAB_BAR_LABEL_FORMAT,
        doc: "What each tab's label on the tab bar says: this text, with each escape replaced.\n\n\
              \x20 %n  the tab's name        %i  its place on the bar, from 1\n\
              \x20 %b  the buffer of the tab's window with focus\n\
              \x20 %%  a per cent sign\n\n\
              An unknown escape is shown as written; anything but a string shows the \
              default, \"%b\" or \"%n · %b\" for a repeated buffer. The front end puts the room around a label: spaces at its \
              ends do not show.\n\n\
              Example:\n\
              \x20 (setq tab-bar-label-format \"%n\")",
    },
    Setting {
        name: MODE_LINE_DIRECTORY_STYLE,
        doc: "How `%d' in `mode-line-format' writes the buffer's directory: 'abbreviated, the \
              default, for the whole path with the home directory as ~; 'full for the whole \
              path as it is; a number N for its last N directories only, after .../ when some \
              are left out. The status line shows no directory unless the format has %d.\n\n\
              Example:\n\
              \x20 (setq mode-line-directory-style 2)\n\
              \x20 (setq mode-line-format \" %*%i %b  %d   %m%n %s%!  L%l C%c   %p \")",
    },
    Setting {
        name: DISPLAY_LINE_NUMBERS_TYPE,
        doc: "Which numbers `display-line-numbers-mode' draws left of a window's text: \
              'relative for how far each line is from point's, which shows its own number, and \
              anything else for each line's own. A window too narrow to spare the columns \
              shows none.\n\n\
              Example:\n\
              \x20 (setq display-line-numbers-type 'relative)",
    },
    Setting {
        name: crate::primitives::quit::CONFIRM_KILL_PROCESSES,
        doc: "Whether leaving the editor with C-x C-c asks, by typing yes, before stopping the \
              processes still running -- a shell, a build, a program started with \
              `process-start' -- but those started with :query nil, as the language servers \
              are. t unless you set it, as in Emacs.\n\n\
              Example:\n\
              \x20 (setq confirm-kill-processes nil)",
    },
    Setting {
        name: crate::primitives::ask::USE_SHORT_ANSWERS,
        doc: "Whether a question asked with `yes-or-no' -- quitting with unsaved changes, \
              overwriting a file changed on disk, deleting in dired -- is answered with one \
              key, y or n, as `y-or-n' is, rather than by typing yes or no and Return. nil \
              unless you set it, as in Emacs.\n\n\
              Example:\n\
              \x20 (setq use-short-answers t)",
    },
    Setting {
        name: crate::primitives::ask::USE_DIALOG_BOX,
        doc: "Whether a question is asked in a window of its own, with a button to press for \
              each answer, while `mouse-mode' is on; the keys that answer it are the same. nil \
              asks in the echo area and in the minibuffer, as with no mouse. t unless you set \
              it, as in Emacs.\n\n\
              Example:\n\
              \x20 (setq use-dialog-box nil)",
    },
    Setting {
        name: THIS_COMMAND,
        doc: "The command being run, as a symbol, while it runs and while the hooks after it \
              do, `post-self-insert-hook' and `post-command-hook' among them; nil before the \
              first. A hook that must tell Return's `newline' from a typed character reads it. \
              Set by the editor: setting it changes nothing.\n\n\
              Example:\n\
              \x20 (eq this-command 'newline)",
    },
    Setting {
        name: THIS_ORIGINAL_COMMAND,
        doc: "The command the key pressed is bound to, as a symbol: the same as `this-command', \
              but where the buffer's property command-remapping put another in its place. One \
              command can then stand for many and know which. Set by the editor: setting it \
              changes nothing.\n\n\
              Example:\n\
              \x20 (message \"in place of %s\" this-original-command)",
    },
    Setting {
        name: CLOSED_BUFFER_NAME,
        doc: "The name of the buffer just closed, while `after-close-hook' runs; nil \
              otherwise. Set by the editor: setting it changes nothing.\n\n\
              Example:\n\
              \x20 (message \"closed %s\" closed-buffer-name)",
    },
    Setting {
        name: PREVIOUS_TAB,
        doc: "The number of the tab left, while `after-select-tab-hook' runs, and of the tab \
              a new one was made from, while `after-make-tab-hook' runs; nil otherwise. Set by \
              the editor: setting it changes nothing.\n\n\
              Example:\n\
              \x20 (message \"from %s\" (tab-name previous-tab))",
    },
    Setting {
        name: CLOSING_TAB,
        doc: "The number of the tab about to close, while `before-close-tab-hook' runs; nil \
              otherwise. It may not be the selected tab. Set by the editor: setting it changes \
              nothing.\n\n\
              Example:\n\
              \x20 (tab-get 'project-root closing-tab)",
    },
    Setting {
        name: RENAMED_BUFFER_OLD_NAME,
        doc: "The name the buffer had before it was renamed, while `after-rename-buffer-hook' \
              runs with the buffer current under its new name; nil otherwise. Set by the \
              editor: setting it changes nothing.\n\n\
              Example:\n\
              \x20 (message \"%s is now %s\" renamed-buffer-old-name (current-buffer))",
    },
    Setting {
        name: CLOSED_BUFFER_FILE,
        doc: "The file the buffer just closed was visiting, while `after-close-hook' runs; \
              nil when it visited none, and otherwise. Set by the editor: setting it \
              changes nothing.",
    },
    Setting {
        name: SCROLL_CONSERVATIVELY,
        doc: "How many lines a window scrolls to bring point back into view when it has \
              moved off the top or the bottom, as C-n on the last row does. When point went \
              further -- a search, `goto-line', a jump to an error -- its line is put in the \
              middle of the window instead, as C-l puts it. 0 always centres, as Emacs does \
              by default; above 100 never centres.\n\n\
              Example:\n\
              \x20 (setq scroll-conservatively 101)",
    },
    Setting {
        name: TEXT_SCALE_MODE_STEP,
        doc: "How much larger each step of `text-scale-increase' makes a buffer's text, and \
              smaller each step of `text-scale-decrease', as Emacs' `text-scale-mode-step': \
              the text of a buffer scaled by N steps is drawn this to the power N times the \
              frame's size, between a quarter and four times. 1.2 unless you change it; \
              anything else but a number above 1 and at most 4 counts as 1.2. Seen only in a \
              front end that draws text at any size, the GUI: in a terminal the text keeps the \
              terminal's size.\n\n\
              Example:\n\
              \x20 (setq text-scale-mode-step 1.1)",
    },
    Setting {
        name: GUI_FONT_FAMILY,
        doc: "The font the window draws its text with: the name of a family the system has, as \
              `font-family-list' gives them, in any case, or the path of a font's file; or a \
              list of either, the first there is being the one used. nil, the default, is the \
              editor's own font. A change is seen at once. The window is a grid of cells, so \
              take a monospaced family. The option --font of the command line comes before \
              this; a terminal draws with its own font.\n\n\
              Example:\n\
              \x20 (setq gui-font-family '(\"JetBrains Mono\" \"DejaVu Sans Mono\"))",
    },
    Setting {
        name: GUI_FONT_SIZE,
        doc: "How large the window's text is, in points: from 8 to 40, a number past either \
              counting as that one, and anything but a number as 16, the default. A change is \
              seen at once. The - and + buttons of the menu bar change the size from here, until \
              this changes again; `text-scale-increase' scales one buffer. A terminal keeps \
              its size.\n\n\
              Example:\n\
              \x20 (setq gui-font-size 14)",
    },
    Setting {
        name: GUI_LINE_SPACING,
        doc: "How much room the window leaves between two rows of text, in points: from 0 to \
              40, a number past either counting as that one, and anything but a number as 2, \
              the default. A change is seen at once.\n\n\
              Example:\n\
              \x20 (setq gui-line-spacing 6)",
    },
    Setting {
        name: DISPLAY_LINE_NUMBERS_WIDTH,
        doc: "The fewest digits the line numbers take room for, so that the text does not \
              shift sideways as the file grows. More are used when a number needs them.",
    },
    Setting {
        name: LISP_PATH,
        doc: "The directories `require' and `eval-file' search, in order, for a module named \
              without a directory or an extension: (require 'dired) loads dired.lisp from the \
              first one that has it. It starts as the lisp folder of the configuration \
              directory, then each plugin's directory, then the base, features and languages \
              folders of the editor's data directory.\n\n\
              Example:\n\
              \x20 (setq lisp-path (cons (expand-file-name \"~/lisp\") lisp-path))",
    },
    Setting {
        name: THEME_PATH,
        doc: "The directories the themes are looked for in, in order: a theme in one shadows \
              a theme of the same name in the ones after it. It starts as the themes folder of \
              the configuration directory, then each plugin's, then the editor's own.\n\n\
              Example:\n\
              \x20 (setq theme-path (cons (expand-file-name \"~/themes\") theme-path))",
    },
    Setting {
        name: MODULE_PATH,
        doc: "The directories where `module-load' looks first for a module written in C, in \
              order, each an absolute path: such as the one you compile it in. After them it \
              looks, always, in the modules folder of the data directory and in that of each \
              plugin. It starts as nil.\n\n\
              Example:\n\
              \x20 (setq module-path (list (expand-file-name \"~/src/my-add\")))",
    },
    Setting {
        name: KERNEL_COMPILATION,
        doc: "What becomes of a kernel, a function made with `defkernel', when it is called: \
              'aot, the default, compiles it into machine code the first time, and keeps the \
              code in `kernel-cache-directory' for the next run of the editor; 'jit compiles it \
              and keeps the code only while the editor runs; nil interprets it like any other \
              function. What it answers is the same. A change counts from the next call; one \
              from 'jit to 'aot, for the kernels not compiled yet. `kernel-status' says what \
              became of one. See the `kernels' page.\n\n\
              Example:\n\
              \x20 (setq kernel-compilation nil)",
    },
    Setting {
        name: KERNEL_CACHE_DIRECTORY,
        doc: "The directory of the machine code that `kernel-compilation' keeps, made when the \
              first is written. nil, the default, is the folder kernels of the cache directory. \
              Deleting the files does no harm. They are run, so on Linux and macOS a directory \
              or a file that belongs to another user, or that others can write, is refused: the \
              log says why, and the kernels work all the same, compiled in every run. A leading \
              ~ is the home directory. See the `kernels' page.\n\n\
              Example:\n\
              \x20 (setq kernel-cache-directory \"~/.local/share/kernels\")",
    },
    Setting {
        name: AUTO_SAVE,
        doc: "Whether the editor keeps a copy of each file buffer with unsaved changes, for \
              `recover-file' to bring back after a crash: nil turns it off. The copy is #name# \
              in `auto-save-directory', the local cache by default.",
    },
    Setting {
        name: AUTO_SAVE_INTERVAL,
        doc: "How many seconds pass between one round of `auto-save' copies and the next, one at \
              least. A change counts from the next round.",
    },
    Setting {
        name: AUTO_SAVE_DIRECTORY,
        doc: "The directory every `auto-save' copy goes in, with the file's whole path in its \
              name. The default is the platform cache, in its autosave subdirectory; \
              nil explicitly keeps copies beside their files. Cache errors are reported, with \
              no fallback to the file directory. A leading ~ is the home directory, and \
              the directory is made when the first copy is written.\n\n\
              Example:\n\
              \x20 (setq auto-save-directory \"~/.cache/rsedit\")",
    },
    Setting {
        name: crate::editor::file_io::TIMEOUT,
        doc: "Seconds before a pending file operation is reported as slow: 10 by default, a \
              tenth at least, or nil for no warning. This does not cancel a system call. A \
              pending save keeps its reservation until it finishes, preventing overlapping \
              writes; four saves, two reads, two watcher checks and one recovery job may run \
              at once. Synchronous Lisp calls remain synchronous.",
    },
    Setting {
        name: crate::editor::locate::TIMEOUT,
        doc: "How many seconds `locate-dominating-file' waits for the disk before it answers \
              'timeout, a hundredth at least. The search goes on after that, and its answer is \
              remembered for the next call.\n\n\
              Example:\n\
              \x20 (setq locate-dominating-file-timeout 1)",
    },
    Setting {
        name: crate::editor::file_index::MAX_AGE,
        doc: "How many seconds after its walk began `file-index' walks a directory again when \
              asked for it; until the new walk ends, the old list is the answer. 0 walks again \
              at every question, and nil never does.\n\n\
              Example:\n\
              \x20 (setq file-index-max-age 60)",
    },
    Setting {
        name: WATCH_FILE_INTERVAL,
        doc: "How many seconds pass between looks at the open files, a tenth at least; each look \
              takes eight of the buffers, in turn. A change counts from the next look.",
    },
    Setting {
        name: OPEN_DIRECTORY_CALLBACK,
        doc: "The function `find-file' hands a directory to, with its path; nil makes find-file \
              say that the path is a directory. Loading dired sets it to `dired'.",
    },
    Setting {
        name: MOUSE_MODE,
        doc: "Whether the editor reads the mouse. While it does, the terminal's own selection is \
              not there; most terminals give it back while Shift is held. `mouse-mode-toggle' \
              turns it on and off.",
    },
    Setting {
        name: MENU_BAR_MODE,
        doc: "Whether the front end shows the menu bar: in the terminal, a row above the \
              windows; in a window, a bar of its own. F10, `menu-bar-open', opens it either \
              way.",
    },
    Setting {
        name: MENU_BAR_FINAL_ITEMS,
        doc: "The labels of the editor's menus the menu bar puts at its end, in this order, \
              after the menus of the modes of the buffer: a list of strings, (\"Help\") to \
              begin with.",
    },
    Setting {
        name: WINDOW_SEPARATOR,
        doc: "The character drawn between windows side by side, as a string; nil draws a \
              space.\n\n\
              Example:\n\
              \x20 (setq window-separator \"|\")",
    },
    Setting {
        name: HIGHLIGHT_ALL_MATCHES,
        doc: "Whether a search, and a replace, draw every match on screen in lazy-highlight \
              besides the one they are at. nil draws that one only.",
    },
    Setting {
        name: ISEARCH_LAZY_COUNT,
        doc: "Whether a search counts its matches, and shows before its prompt which of them \
              it is at and how many there are, as 3/17. In a large buffer the count arrives a \
              moment after the key. nil counts nothing.",
    },
    Setting {
        name: CASE_FOLD,
        doc: "Whether searching ignores case. C-s, the replace commands, `occur', `grep' and \
              `scan-buffer' read it; nil makes them match case exactly. `string-match' does \
              not read it.",
    },
    Setting {
        name: CASE_REPLACE,
        doc: "Whether a replacement takes the case of what it replaces, so that replacing \
              colour with color turns Colour into Color and COLOUR into COLOR. nil puts it in \
              as typed.",
    },
    Setting {
        name: REPLACE_READ_FUNCTION,
        doc: "The function the replace commands call, with no arguments, to offer each match, \
              or nil for their own question. It answers by calling `replace-this', \
              `replace-skip', `replace-rest', `replace-back', `replace-done' or \
              `replace-abandon'.",
    },
    Setting {
        name: HISTORY_LENGTH,
        doc: "How many answers each prompt remembers, the oldest going first; 0 remembers \
              none.",
    },
    Setting {
        name: SAVE_HISTORY,
        doc: "Whether the answers given at the prompts are written to the session file when \
              the editor quits, and read back when it starts: nil keeps them for one run \
              only.",
    },
    Setting {
        name: RECENT_FILES_LENGTH,
        doc: "How many files `recent-files' lists, the oldest going first; 0 lists none.\n\n\
              Example:\n\
              \x20 (setq recent-files-length 200)",
    },
    Setting {
        name: SAVE_PLACE,
        doc: "Whether point is remembered in each file when its buffer is closed or the editor \
              quits, and put back there when the file is opened again: nil opens every file \
              at its start.",
    },
    Setting {
        name: SAVE_RECENT,
        doc: "Whether recent files are read and written between runs. With nil the list lives for this run only.",
    },
    Setting {
        name: "editor-exiting",
        doc: "Non-nil while the editor is exiting normally, including during kill-editor-hook.",
    },
    Setting {
        name: "startup-files",
        doc: "The files named on the command line, as absolute names, for the startup hooks to \
              read; nil when none was.",
    },
    Setting {
        name: SESSION_SAVE_INTERVAL,
        doc: "How many seconds pass between one writing of the session file and the next \
              while the editor runs, when there is something new to write; nil, or a number \
              under 1, writes it only when the editor quits.\n\n\
              Example:\n\
              \x20 (setq session-save-interval 300)",
    },
    Setting {
        name: MINIBUFFER_LINES,
        doc: "How many rows the minibuffer's window takes at the bottom of the frame, above \
              the echo area: 1 unless you change it.",
    },
    Setting {
        name: READ_HIDE_CHAR,
        doc: "What is drawn for each character of a password typed at `read-passwd', as a \
              one-character string: \"*\" unless you change it. nil, or the empty string, \
              draws nothing, as a terminal does. Unlike Emacs' it is a string, not a \
              character.\n\n\
              Example:\n\
              \x20 (setq read-hide-char \"\u{2022}\")",
    },
    Setting {
        name: PASSWORD_CACHE,
        doc: "Whether `password-cache-add' and `password-read-and-add' keep a password for \
              `password-read' to find again: t unless you change it. nil keeps none, and \
              finds none of those kept before.",
    },
    Setting {
        name: PASSWORD_CACHE_EXPIRY,
        doc: "How many seconds a password stays in the cache once it is added, 16 unless you \
              change it; nil keeps it until it is removed or `password-reset' runs.\n\n\
              Example:\n\
              \x20 (setq password-cache-expiry 300)",
    },
    Setting {
        name: MINIBUFFER_READ_FUNCTION,
        doc: "The function that opens a prompt, called with the arguments of \
              `minibuffer-read'. Every prompt goes through it, so one of your own replaces \
              them all; `default-minibuffer-prompt' is the editor's.",
    },
    Setting {
        name: MINIBUFFER_COMPLETION_START,
        doc: "Where in the open prompt's text the candidates `minibuffer-candidates' gave last \
              go, counted in characters from its start: 0, the whole text, unless ON-CHANGE \
              answered (START CANDIDATES). The prompt sets it.",
    },
    Setting {
        name: COMPLETION_READ_FUNCTION,
        doc: "The function that shows completion candidates, called with the list and a \
              function to call with the one chosen; nil puts them in the prompt one Tab at a \
              time. The completion module sets it to its strip.",
    },
    Setting {
        name: COMPLETION_FILTER_FUNCTION,
        doc: "The function that matches completion candidates against what is typed, called \
              with the text and the candidates and returning those that match; nil matches \
              the start. The completion module sets it to `fuzzy-filter'.",
    },
    Setting {
        name: COMPLETION_INVALIDATED_FUNCTION,
        doc: "The function `completion-invalidate' calls, with no arguments, so that \
              candidates on screen are shown again, and `completion-at-point' calls with the \
              candidates found so far while it still asks its sources; nil for none. The \
              completion module sets it.",
    },
    Setting {
        name: COMPLETION_AT_POINT_WAIT,
        doc: "How many milliseconds `completion-at-point' asks its sources itself before it \
              leaves those still to be asked to a job, which asks one between each command and \
              the next while the candidates found so far are on show; anything but a number \
              from 0 up counts as 30.\n\n\
              Example:\n\
              \x20 (setq completion-at-point-wait 100)",
    },
    Setting {
        name: COMMAND_COMPLETION_FUNCTION,
        doc: "The function M-x asks for candidates, with what is typed; nil asks \
              `command-completions'. The completion module sets it to one matching anywhere \
              in a name.",
    },
    Setting {
        name: COMMAND_ARG_COMPLETION_FUNCTION,
        doc: "A function that completes every argument a command asks for, called with the \
              kind of argument -- file, buffer, string or number -- and what is typed; nil \
              leaves each kind to the editor.",
    },
    Setting {
        name: COMMAND_FUEL,
        doc: "How much Lisp one command may evaluate before it is stopped, as running too \
              long: a loop that never ends is stopped by it if C-g does not stop it first. It \
              is read as each command starts, and hooks and timers keep the value the last \
              command read; anything but a number from 1 up counts as 10000000.\n\n\
              Example:\n\
              \x20 (setq command-fuel 50000000)",
    },
    Setting {
        name: WORKER_FUEL,
        doc: "How much Lisp one step of background work may evaluate, apart from what commands \
              are given: a step of a `define-worker' worker or of a `background-call' job that \
              spends it all is stopped, and its job fails. It is read when a job starts; \
              anything but a number from 1 up counts as 200000.\n\n\
              Example:\n\
              \x20 (setq worker-fuel 400000)",
    },
    Setting {
        name: KEY_CAPTURE_FUNCTION,
        doc: "The function the next key sequence is handed to instead of being run, or nil. \
              `read-key-sequence' sets it, and it is nil again once the keys have been handed \
              over.",
    },
    Setting {
        name: RESULTS_VISIT_SAME_WINDOW,
        doc: "Whether result visits replace the selected window's buffer. \
              With nil, prefer the source window or open another window.",
    },
    Setting {
        name: RESULTS_REUSE_BUFFER,
        doc: "Whether a new run replaces the newest output of the same producer. \
              Replacement stops its previous job.",
    },
    Setting {
        name: RESULTS_DISPLAY_LOCATION,
        doc: "Where output is displayed: same-window or bottom. \
              An invalid value uses bottom.",
    },
    Setting {
        name: RESULTS_PATH_STYLE,
        doc: "How a list of places -- grep's, the findings', a language server's -- names \
              the files in it: 'relative, the default, from the working directory the list \
              was made in, or 'absolute. A file that shares no directory with it but the \
              root is named in full either way; an invalid value uses relative. The list's \
              entries keep the absolute path, so visiting a place does not depend on it.\n\n\
              Example:\n\
              \x20 (setq results-path-style 'absolute)",
    },
    Setting {
        name: FILL_COLUMN,
        doc: "The column `fill-paragraph' and `auto-fill-mode' keep lines to, 70 unless you \
              change it. A mode's own fill-column property wins over this in its buffers, and \
              a buffer's own, set by `set-fill-column', over both.\n\n\
              Example:\n\
              \x20 (setq fill-column 78)\n\
              \x20 (put 'rust-mode 'fill-column 100)",
    },
    Setting {
        name: FILL_SEPARATE_LIST_ITEMS,
        doc: "Whether filling treats each bullet or numbered item as a separate paragraph. \
              Non-nil by default: continuation lines hang under the item's text, including \
              inside comments. nil treats markers as ordinary words.\n\n\
              Example:\n\
              \x20 (setq fill-separate-list-items t)",
    },
    Setting {
        name: FILL_SEPARATE_COMMENTS,
        doc: "Whether each line comment is filled separately, instead of joining consecutive \
              lines with the same opener. nil by default. Independent of \
              `fill-separate-list-items'; `fill-comments' must be non-nil.\n\n\
              Example:\n\
              \x20 (setq fill-separate-comments t)",
    },
    Setting {
        name: FILL_COMMENTS,
        doc: "Whether filling and automatic filling may change line comments in modes \
              that declare comment syntax. Non-nil by default; nil leaves them alone. \
              Code is always left alone.\n\n\
              Example:\n\
              \x20 (setq fill-comments nil)",
    },
    Setting {
        name: crate::ui::fill_column::SHOW_GUIDE,
        doc: "Whether buffers with `auto-fill-mode' or `auto-fill-column' enabled show a \
              vertical guide at their effective `fill-column'. Non-nil by default. \
              Only empty display cells are replaced; the buffer text is unchanged.\n\n\
              Example:\n\
              \x20 (setq auto-fill-column-show-guide nil)",
    },
    Setting {
        name: crate::ui::fill_column::GUIDE_CHARACTER,
        doc: "The vertical fill guide's character, as a one-character string. The default \
              is \"│\". Control characters, whitespace, combining characters, wide characters \
              and other values fall back to the default. Its face is `fill-column-indicator'.\n\n\
              Example:\n\
              \x20 (setq auto-fill-column-character \"|\")",
    },
    Setting {
        name: DELETE_TRAILING_LINES,
        doc: "Whether `delete-trailing-whitespace', on a whole buffer, and \
              `whitespace-cleanup-mode', on a save, also delete the blank lines at the buffer's \
              end, all but the newline that ends the last line of text.",
    },
    Setting {
        name: crate::primitives::lines::SORT_FOLD_CASE,
        doc: "Whether `sort-lines' ignores case. nil, as in Emacs, sorts by the codes of the \
              characters, capitals before small letters; t sorts \"apple\" and \"Apple\" \
              together, in the order they had.\n\n\
              Example:\n\
              \x20 (setq sort-fold-case t)",
    },
    Setting {
        name: TAB_WIDTH,
        doc: "How many columns a Tab is worth: how far Tab indents, and how far a Tab in the \
              text reaches when it is drawn, to the next multiple of it. A mode can have its \
              own, as a tab-width property, which wins over this in its buffers. Drawn, a Tab \
              is between 1 and 64 columns wide, and anything but a number counts as 4.\n\n\
              Example:\n\
              \x20 (setq tab-width 8)\n\
              \x20 (put 'makefile-mode 'tab-width 8)",
    },
    Setting {
        name: NARROW_TO_DEFUN_INCLUDE_COMMENTS,
        doc: "Whether `narrow-to-defun', given no argument, takes the comments right above a \
              definition with it, as it always takes the attributes and decorators there. nil \
              unless you set it, as in Emacs; a blank line ends what is taken.\n\n\
              Example:\n\
              \x20 (setq narrow-to-defun-include-comments t)",
    },
    Setting {
        name: PAGE_DELIMITER,
        doc: "The regexp a page of a buffer ends at, for `narrow-to-page': a line that starts \
              with a Control-L, \"^\\\\x0c\", unless you change it, as in Emacs. Its `^' is the \
              start of any line. A mode can have its own, as a page-delimiter property, which \
              wins over this in its buffers; anything but a string counts as the default.\n\n\
              Example:\n\
              \x20 (setq page-delimiter \"^(\\\\x0c|;;; )\")",
    },
    Setting {
        name: REMOTE_SSH_PROGRAM,
        doc: "The program that opens the connections of remote names, /ssh:HOST:PATH: \
              OpenSSH's ssh, or one that takes its options. \"ssh\", from the PATH, unless you \
              change it; anything but a string counts as \"ssh\". Read at each connection \
              opened. See the `remote' page.\n\n\
              Example:\n\
              \x20 (setq remote-ssh-program \"/usr/local/bin/ssh\")",
    },
    Setting {
        name: REMOTE_SSH_OPTIONS,
        doc: "A list of strings, the options `remote-ssh-program' is given after the editor's \
              own and before the host: what ~/.ssh/config would say, for the editor's \
              connections alone. nil unless you change it; anything but a list of strings counts \
              as nil. Read at each connection opened.\n\n\
              Example:\n\
              \x20 (setq remote-ssh-options '(\"-o\" \"ConnectTimeout=5\"))",
    },
    Setting {
        name: REMOTE_AGENT_DIRECTORY,
        doc: "Where the editor looks for the agents it sends to other machines: a directory \
              with one for each system, as linux-x86_64/rsedit-agent. agents in the editor's data \
              directory unless you change it; nil, or anything but a string, looks only next to \
              the editor's executable, for its own system. See the `remote' page.\n\n\
              Example:\n\
              \x20 (setq remote-agent-directory \"~/rsedit-agents\")",
    },
    Setting {
        name: REMOTE_IDLE_TIMEOUT,
        doc: "How many seconds a connection to another machine may go unused -- no request, \
              no process, no watch -- before it is closed: 600 unless you change it; nil never \
              closes one. Anything but a positive number or nil counts as 600. Read at each \
              connection opened; the next operation there opens it again. See the `remote' \
              page.\n\n\
              Example:\n\
              \x20 (setq remote-idle-timeout 3600)",
    },
    Setting {
        name: REMOTE_TIMEOUT,
        doc: "How many seconds a question to another machine asked while you type waits for its \
              answer -- `file-directory-p', `list-dir', the completion of a name -- before it \
              fails: 2 unless you change it. Anything but a positive number counts as 2. Read \
              at each connection opened. See the `remote' page.\n\n\
              Example:\n\
              \x20 (setq remote-timeout 5)",
    },
    Setting {
        name: REMOTE_CACHE_TTL,
        doc: "How many seconds a connection to another machine keeps what it was told of a \
              file or a directory, and answers again without asking: 2 unless you change it; 0 \
              or nil keeps nothing. Anything else counts as 2. What the editor itself changes \
              is forgotten at once, the rest by `remote-forget-cache'. Read at each connection \
              opened. See the `remote' page.\n\n\
              Example:\n\
              \x20 (setq remote-cache-ttl 10)",
    },
    Setting {
        name: REMOTE_BATCH,
        doc: "Whether ssh must ask nothing when it opens a connection: no password, no \
              passphrase, no host key to accept. Not nil, it runs with BatchMode=yes, and a \
              connection that would have asked fails, and the log says why; nil, the default, \
              its questions come to the editor's prompt. Read at each connection opened. See \
              the `remote' page.\n\n\
              Example:\n\
              \x20 (setq remote-batch t)",
    },
    Setting {
        name: REMOTE_HOST_SYSTEMS,
        doc: "An alist of (HOST . SYSTEM): windows for cmd, powershell for PowerShell on Windows, \
              and posix for the POSIX script. HOST is the host of a remote name, or \
              [USER@]HOST[#PORT]. If the POSIX script fails with a recognized Windows shell error, \
              rsedit retries and remembers the shell in the session. nil unless you \
              change it. Read at each connection opened. See the `remote' page.\n\n\
              Example:\n\
              \x20 (setq remote-host-systems '((\"winbox\" . windows)))",
    },
    Setting {
        name: REMOTE_HOST_AGENT_DIRECTORIES,
        doc: "An alist of (HOST . DIRECTORY): the directory of a machine that runs the POSIX \
              script in which its agent is kept, as DIRECTORY/rsedit/agent/VERSION/, in place \
              of its cache directory: for a machine whose home may not run programs, mounted \
              noexec. DIRECTORY is the machine's, absolute or from ~/, its home. HOST is the \
              host of a remote name, or [USER@]HOST[#PORT]. A Windows machine keeps its agent \
              in %LOCALAPPDATA% all the same. nil unless you change it. Read at each \
              connection opened. See the `remote' page.\n\n\
              Example:\n\
              \x20 (setq remote-host-agent-directories '((\"lab\" . \"/opt/me\")))",
    },    Setting {
        name: TERM_SCROLLBACK_LINES,
        doc: "How many lines that scroll off the top of a terminal's screen it keeps, for the \
              window and the copy to go back to: 10000 unless you change it. Read when a \
              terminal starts. See the `term' page.\n\n\
              Example:\n\
              \x20 (setq term-scrollback-lines 50000)",
    },
    Setting {
        name: TERM_NAME,
        doc: "What a terminal's program is told the terminal is, in TERM: \"xterm-256color\" \
              unless you change it. Read when a terminal starts. See the `term' page.\n\n\
              Example:\n\
              \x20 (setq term-name \"xterm\")",
    },
    Setting {
        name: TERM_PALETTE,
        doc: "The 16 colours a terminal tells its program when it asks for them with OSC 4, a \
              list of colours written as faces write them, by index; a colour left out, or \
              not a colour, is the theme's, and nil, the default, gives all the theme's. \
              Colour 7 is the foreground the program is told, colour 0 the background. Read \
              when a terminal starts. See the `term' page.\n\n\
              Example:\n\
              \x20 (setq term-palette '(\"#1d1f21\" \"#cc6666\" \"#b5bd68\"))",
    },
];

/// Gives every setting in [`SETTINGS`] its documentation, where `defvar` puts
/// a variable's.
pub fn document_settings<B: BufferTrait>(env: &Arc<Env<EditorState<B>>>) {
    for setting in SETTINGS {
        env.put_property(
            setting.name,
            VARIABLE_DOCUMENTATION,
            ELispExp::string(setting.doc.to_string()),
        );
    }
}

/// The name of the Lisp variable listing where `require` and `eval-file` look
/// for a module.
pub const LISP_PATH: &str = "lisp-path";

/// The name of the Lisp variable listing where the themes are looked for.
pub const THEME_PATH: &str = "theme-path";

/// The name of the Lisp variable listing where `module-load` looks for a
/// module written in C before the folders it always looks in.
pub const MODULE_PATH: &str = "module-path";

/// The name of the Lisp variable that says whether the kernels are compiled,
/// and whether their code is kept. Read by Risp, at each call.
pub const KERNEL_COMPILATION: &str = "kernel-compilation";

/// The name of the Lisp variable holding the directory the code of the
/// kernels is kept in, or nil for the editor's own.
pub const KERNEL_CACHE_DIRECTORY: &str = "kernel-cache-directory";

/// The name of the Lisp variable that arms the echo area's timeout.
pub const ECHO_MESSAGE_TIMEOUT: &str = "echo-message-timeout";

/// How long an echo message stays on screen when nothing sets
/// [`ECHO_MESSAGE_TIMEOUT`] to something else.
pub const DEFAULT_ECHO_MESSAGE_TIMEOUT: f64 = 5.0;

/// The name of the Lisp variable holding how far the echo area may grow for a
/// message of more than one line.
pub const MAX_ECHO_AREA_HEIGHT: &str = "max-echo-area-height";

/// How far the echo area may grow when nothing says otherwise: a quarter of
/// the frame, as Emacs' `max-mini-window-height`.
pub const DEFAULT_MAX_ECHO_AREA_HEIGHT: f64 = 0.25;

/// The name of the Lisp variable naming the function asked what to show of a
/// key sequence typed part-way.
pub const PREFIX_HINT_FUNCTION: &str = "prefix-hint-function";

/// The name of the Lisp variable holding how long a key sequence typed
/// part-way waits before [`PREFIX_HINT_FUNCTION`] is asked about it.
pub const PREFIX_HINT_DELAY: &str = "prefix-hint-delay";

/// How long a sequence waits when nothing says otherwise, in seconds: as
/// Emacs' `which-key-idle-delay`.
pub const DEFAULT_PREFIX_HINT_DELAY: f64 = 1.0;

/// The name of the Lisp variable holding how many rows the minibuffer's
/// window takes.
pub const MINIBUFFER_LINES: &str = "minibuffer-lines";

/// How many rows the minibuffer's window takes when nothing says otherwise:
/// one, as in Emacs.
pub const DEFAULT_MINIBUFFER_LINES: f64 = 1.0;

/// The name of the Lisp variable naming the function that opens a prompt.
pub const MINIBUFFER_READ_FUNCTION: &str = "*minibuffer-read-function*";

/// The name of the Lisp variable naming the function that shows completion
/// candidates.
pub const COMPLETION_READ_FUNCTION: &str = "*completion-read-function*";

/// The name of the Lisp variable naming the function that matches completion
/// candidates against what is typed.
pub const COMPLETION_FILTER_FUNCTION: &str = "*completion-filter-function*";

/// The name of the Lisp variable naming the function told that completion
/// candidates have changed.
pub const COMPLETION_INVALIDATED_FUNCTION: &str = "*completion-invalidated-function*";

/// The name of the Lisp variable holding how many milliseconds
/// `completion-at-point` asks its sources itself, and how many it does when
/// that is not a number from 0 up.
pub const COMPLETION_AT_POINT_WAIT: &str = "completion-at-point-wait";
pub const DEFAULT_COMPLETION_AT_POINT_WAIT: f64 = 30.0;

/// The name of the Lisp variable holding how much one step of background work
/// may evaluate.
pub const WORKER_FUEL: &str = "worker-fuel";
/// How much Lisp one command may evaluate.
pub const COMMAND_FUEL: &str = "command-fuel";

/// The name of the Lisp variable naming the function M-x completes with.
pub const COMMAND_COMPLETION_FUNCTION: &str = "*command-completion-function*";

/// The name of the Lisp variable naming the function that completes every
/// argument a command asks for.
pub const COMMAND_ARG_COMPLETION_FUNCTION: &str = "*command-arg-completion-function*";

/// The name of the Lisp variable holding the mode-line format.
pub const MODE_LINE_FORMAT: &str = "mode-line-format";

/// The name of the Lisp variable saying when the tab bar is shown.
pub const TAB_BAR_SHOW: &str = "tab-bar-show";

/// The name of the Lisp variable holding the format of a tab's label.
pub const TAB_BAR_LABEL_FORMAT: &str = "tab-bar-label-format";

/// The name of the Lisp variable saying how `%d` writes a directory.
pub const MODE_LINE_DIRECTORY_STYLE: &str = "mode-line-directory-style";

/// What a window's status line says when nothing sets [`MODE_LINE_FORMAT`].
pub(super) fn default_mode_line_format<B: BufferTrait>() -> ELispExp<B> {
    let segment = |text: &str, priority: u32, face: Option<&str>, short: Option<&str>| {
        let mut fields = vec![
            ELispExp::string(text.into()),
            ELispExp::Number(priority as f64),
            face.map_or_else(ELispExp::nil, |name| ELispExp::symbol(name.into())),
        ];
        if let Some(short) = short {
            fields.push(ELispExp::string(short.into()));
        }
        ELispExp::proper_list(fields)
    };
    ELispExp::proper_list(vec![
        segment(" %*", 90, None, None),
        segment("%i", 75, None, None),
        segment(" %b", 100, Some("mode-line-buffer"), None),
        segment("  %P", 55, Some("mode-line-project"), Some(" %P")),
        segment(" │ ", 95, None, None),
        segment("%M", 40, Some("mode-line-mode"), None),
        segment("%n", 30, None, Some("%N")),
        segment(" %s", 50, None, None),
        segment(" %C", 35, None, None),
        ELispExp::symbol("mode-line-format-right-align".into()),
        segment("%!", 65, Some("mode-line-findings"), None),
        segment(" %e", 15, None, None),
        segment(
            " │ L%l C%c",
            95,
            Some("mode-line-position"),
            Some(" L%l C%c"),
        ),
        segment("   %p ", 10, None, None),
    ])
}

/// The name of the Lisp variable that turns the mouse on.
pub const MOUSE_MODE: &str = "mouse-mode";

/// The name of the Lisp variable that shows the menu bar.
pub const MENU_BAR_MODE: &str = "menu-bar-mode";

/// The name of the Lisp variable listing the editor's menus the menu bar ends
/// with, after those of the modes.
pub const MENU_BAR_FINAL_ITEMS: &str = "menu-bar-final-items";

/// What [`MENU_BAR_FINAL_ITEMS`] holds until something changes it.
pub const DEFAULT_MENU_BAR_FINAL_ITEMS: &[&str] = &["Help"];

/// The name of the property of a mode naming the command a double click on
/// a line of its buffers runs.
pub const DOUBLE_CLICK_COMMAND: &str = "double-click-command";

/// The name of the property of a mode naming the function the wheel calls
/// over a window of its buffers, in place of `mouse-scroll`.
pub const WHEEL_COMMAND: &str = "wheel-command";

/// The name of the Lisp variable holding the function `find-file` hands a
/// directory to.
pub const OPEN_DIRECTORY_CALLBACK: &str = "*open-directory-callback*";

/// The name of the Lisp variable that turns case-preserving replacement off.
pub const CASE_REPLACE: &str = "case-replace";

/// The name of the Lisp variable naming the function that offers each match
/// of a replace.
pub const REPLACE_READ_FUNCTION: &str = "*replace-read-function*";

/// The name of the Lisp variable holding the character the separators between
/// windows are drawn with.
pub const WINDOW_SEPARATOR: &str = "window-separator";

/// The name of the Lisp variable, and of the property of a mode, that says
/// how many columns a Tab is worth.
pub const TAB_WIDTH: &str = "tab-width";

/// The name of the Lisp variable that says which numbers the gutter shows
/// where `display-line-numbers-mode` is on.
///
/// `'relative` counts from point, and anything else is ordinary absolute
/// numbering -- the answers Emacs gives to the same name, so somebody who
/// already knows one does not have to learn the other.
pub const DISPLAY_LINE_NUMBERS_TYPE: &str = "display-line-numbers-type";

/// The name of the Lisp variable holding the command being run, which the
/// hooks after it read.
pub const THIS_COMMAND: &str = "this-command";

/// The name of the Lisp variable holding the command a key named, before
/// `command-remapping` put another in its place.
pub const THIS_ORIGINAL_COMMAND: &str = "this-original-command";

/// The name of the Lisp variable holding the name of the buffer whose
/// `after-close-hook` is running.
pub const CLOSED_BUFFER_NAME: &str = "closed-buffer-name";

/// The name of the Lisp variable holding the tab left, while
/// `after-select-tab-hook` and `after-make-tab-hook` run.
pub const PREVIOUS_TAB: &str = "previous-tab";

/// The name of the Lisp variable holding the tab about to close, while
/// `before-close-tab-hook` runs.
pub const CLOSING_TAB: &str = "closing-tab";

/// The name of the Lisp variable holding the name a buffer had before it was
/// renamed, while its `after-rename-buffer-hook` runs.
pub const RENAMED_BUFFER_OLD_NAME: &str = "renamed-buffer-old-name";

/// The name of the Lisp variable holding the file of the buffer whose
/// `after-close-hook` is running, or nil.
pub const CLOSED_BUFFER_FILE: &str = "closed-buffer-file";

/// The name of the Lisp variable holding how far point may leave a window
/// and have it scroll just enough, rather than centre point's line.
pub const SCROLL_CONSERVATIVELY: &str = "scroll-conservatively";

/// How far point may leave a window before its line is centred, when nothing
/// says otherwise: one line, so that `C-n` and `C-p` at an edge scroll line by
/// line, and anything that jumps further centres.
pub const DEFAULT_SCROLL_CONSERVATIVELY: f64 = 1.0;

/// Returns how far point may leave a window before its line is centred, as
/// Lisp has it now: `scroll-conservatively` when it is a number of at least
/// zero, the default otherwise. Read before composition takes any lock, as
/// the gutter's settings are.
pub(super) fn scroll_conservatively<B: BufferTrait>(env: &Arc<Env<EditorState<B>>>) -> usize {
    match env.get_variable(SCROLL_CONSERVATIVELY) {
        // Capped: anything past the threshold means the same, never centre.
        Some(ELispExp::Number(n)) if n.is_finite() && n >= 0.0 => {
            (n as usize).min(crate::ui::NEVER_RECENTER + 1)
        }
        _ => DEFAULT_SCROLL_CONSERVATIVELY as usize,
    }
}

/// The name of the Lisp variable holding how much larger each step of a
/// buffer's text scale makes its text.
pub const TEXT_SCALE_MODE_STEP: &str = "text-scale-mode-step";

/// Returns how much larger each step of a buffer's text scale makes its
/// text, as Lisp has it now: `text-scale-mode-step` when it is a number
/// above 1 and at most [`crate::ui::MAX_TEXT_SCALE_STEP`], the default
/// otherwise. Read before composition takes any lock, as the gutter's
/// settings are, and by the commands that change a scale.
pub(crate) fn text_scale_step<B: BufferTrait>(env: &Arc<Env<EditorState<B>>>) -> f32 {
    match env.get_variable(TEXT_SCALE_MODE_STEP) {
        Some(ELispExp::Number(n)) if n > 1.0 && n <= f64::from(crate::ui::MAX_TEXT_SCALE_STEP) => {
            n as f32
        }
        _ => crate::ui::DEFAULT_TEXT_SCALE_STEP,
    }
}

/// The names of the Lisp variables holding the font a window draws in, its
/// size, and the room between two rows.
pub const GUI_FONT_FAMILY: &str = "gui-font-family";
pub const GUI_FONT_SIZE: &str = "gui-font-size";
pub const GUI_LINE_SPACING: &str = "gui-line-spacing";

/// Returns the font a window draws in, as Lisp has it now: `gui-font-family`,
/// a string or a list of them, whose other elements are passed over;
/// `gui-font-size` and `gui-line-spacing`, kept within their limits, the
/// default for what is no number. A window asks at every update.
pub fn window_font<B: BufferTrait>(env: &Arc<Env<EditorState<B>>>) -> crate::ui::WindowFont {
    let default = crate::ui::WindowFont::default();
    let within = |name: &str, least: f32, most: f32, default: f32| match env.get_variable(name) {
        Some(ELispExp::Number(n)) if n.is_finite() => (n as f32).clamp(least, most),
        _ => default,
    };
    let families = match env.get_variable(GUI_FONT_FAMILY) {
        Some(ELispExp::String(name)) => vec![name.to_string()],
        Some(names) => names
            .iter()
            .filter_map(|name| match name {
                ELispExp::String(name) => Some(name.to_string()),
                _ => None,
            })
            .collect(),
        None => Vec::new(),
    };
    crate::ui::WindowFont {
        families: families
            .into_iter()
            .filter(|name| !name.trim().is_empty())
            .collect(),
        size: within(
            GUI_FONT_SIZE,
            crate::ui::MIN_FONT_SIZE,
            crate::ui::MAX_FONT_SIZE,
            default.size,
        ),
        line_spacing: within(
            GUI_LINE_SPACING,
            0.0,
            crate::ui::MAX_LINE_SPACING,
            default.line_spacing,
        ),
    }
}

/// The name of the Lisp variable holding the gutter's minimum width, in
/// digits.
pub const DISPLAY_LINE_NUMBERS_WIDTH: &str = "display-line-numbers-width";

/// How many digits the gutter reserves when nothing sets
/// [`DISPLAY_LINE_NUMBERS_WIDTH`].
///
/// Three, which covers most of what anybody reads at once. The point of a
/// minimum is that the text does not shuffle sideways as a file grows past
/// its ninth line and then its ninety-ninth; the point of it being small is
/// that a three-line buffer does not lose six columns to whitespace.
pub const DEFAULT_LINE_NUMBER_DIGITS: usize = 3;

/// What the separators are drawn with when nothing sets [`WINDOW_SEPARATOR`]:
/// a line, `│`.
pub const DEFAULT_WINDOW_SEPARATOR: char = '\u{2502}';

/// Returns VALUE as a Tab's width, or `None` when it is not a number of
/// columns: what a mode's property and the variable are both read with.
fn tab_width_value<B: BufferTrait>(value: Option<ELispExp<B>>) -> Option<usize> {
    match value {
        Some(ELispExp::Number(n)) if n.is_finite() && n >= 1.0 => {
            Some((n as usize).min(crate::ui::layout::MAX_TAB_WIDTH))
        }
        _ => None,
    }
}

/// Returns how many columns a Tab reaches across in each of MODES, as Lisp
/// defines it now: the mode's own `tab-width` property, or the variable, or
/// [`DEFAULT_TAB_WIDTH`](crate::ui::layout::DEFAULT_TAB_WIDTH).
pub(crate) fn tab_widths<B: BufferTrait>(
    env: &Arc<Env<EditorState<B>>>,
    modes: impl IntoIterator<Item = String>,
) -> crate::ui::layout::TabWidths {
    let default = tab_width_value(env.get_variable(TAB_WIDTH))
        .unwrap_or(crate::ui::layout::DEFAULT_TAB_WIDTH);
    let by_mode = modes
        .into_iter()
        .filter_map(|mode| {
            let width = tab_width_value(env.get_property(&mode, TAB_WIDTH))?;
            Some((mode, width))
        })
        .collect();
    crate::ui::layout::TabWidths { default, by_mode }
}

/// Returns how `%d` writes a directory, as `mode-line-directory-style` says:
/// `full`, a number of directories, or else the path with `~` for home.
pub(super) fn mode_line_directory_style<B: BufferTrait>(
    env: &Arc<Env<EditorState<B>>>,
) -> crate::ui::DirectoryStyle {
    use crate::ui::DirectoryStyle;
    match env.get_variable(MODE_LINE_DIRECTORY_STYLE) {
        Some(ELispExp::Symbol(name)) if &*name == "full" => DirectoryStyle::Full,
        Some(ELispExp::Number(n)) if n.is_finite() && n >= 1.0 => DirectoryStyle::Last(n as usize),
        _ => DirectoryStyle::Abbreviated,
    }
}

/// Parse the segments once per frame, before taking any buffer locks.
pub(super) fn mode_line_format<B: BufferTrait>(
    env: &Arc<Env<EditorState<B>>>,
) -> crate::ui::ModeLineFormat {
    use crate::ui::ModeLineFormat;
    match env.get_variable(MODE_LINE_FORMAT) {
        Some(ELispExp::String(format)) => ModeLineFormat::Plain(format.to_string()),
        value => {
            ModeLineFormat::Segments(value.as_ref().and_then(parse_segments).unwrap_or_else(|| {
                parse_segments(&default_mode_line_format::<B>()).expect("built-in mode line")
            }))
        }
    }
}

/// Reject a malformed list as a whole, including dotted tails and duplicate dividers.
fn parse_segments<B: BufferTrait>(format: &ELispExp<B>) -> Option<Vec<crate::ui::ModeLineSegment>> {
    use crate::ui::{Face, ModeLineSegment};
    let (items, tail) = format.split_list();
    if !tail.is_nil() {
        return None;
    }
    let mut right = false;
    let mut segments = Vec::new();
    for item in items {
        if matches!(&item, ELispExp::Symbol(name) if &**name == "mode-line-format-right-align") {
            if right {
                return None;
            }
            right = true;
            continue;
        }
        let (fields, tail) = item.split_list();
        let [
            ELispExp::String(text),
            ELispExp::Number(priority),
            face,
            rest @ ..,
        ] = fields.as_slice()
        else {
            return None;
        };
        if !tail.is_nil() || !priority.is_finite() {
            return None;
        }
        let short = match rest {
            [] => None,
            [ELispExp::String(s)] => Some(s.to_string()),
            _ => return None,
        };
        let face = match face {
            f if f.is_nil() => None,
            ELispExp::Symbol(name) => Some(Face::named(name)?),
            _ => return None,
        };
        segments.push(ModeLineSegment {
            text: text.to_string(),
            priority: *priority,
            face,
            short,
            right,
        });
    }
    (!segments.is_empty()).then_some(segments)
}

/// Returns whether the tab bar is shown with COUNT tabs, as
/// `tab-bar-show` says: a number N with more than N, nil never, anything
/// else always.
pub(super) fn tab_bar_shown<B: BufferTrait>(env: &Arc<Env<EditorState<B>>>, count: usize) -> bool {
    match env.get_variable(TAB_BAR_SHOW) {
        None => count > 1,
        Some(ELispExp::Number(n)) => (count as f64) > n,
        Some(value) => !value.is_nil(),
    }
}

/// Returns the format of a tab's label, as Lisp defines it now; anything but
/// a string falls back to the default, as [`mode_line_format`] does.
pub(super) fn tab_bar_label_format<B: BufferTrait>(
    env: &Arc<Env<EditorState<B>>>,
) -> Option<String> {
    match env.get_variable(TAB_BAR_LABEL_FORMAT) {
        Some(ELispExp::String(format)) => Some(format.to_string()),
        _ => None,
    }
}

/// Returns whether the editor reads the mouse, as Lisp defines it now.
///
/// Off unless something says otherwise, and the `init.lisp` written for
/// somebody who has none says otherwise. A setting, because it costs
/// something: a terminal reporting the mouse to the editor no longer selects
/// with it, so turning it on trades the terminal's copy and paste for the
/// editor's -- the right trade for most, and a surprise for whoever was never
/// asked.
pub fn mouse_mode<B: BufferTrait>(env: &Arc<Env<EditorState<B>>>) -> bool {
    env.get_variable(MOUSE_MODE)
        .is_some_and(|value| !value.is_nil())
}

/// Returns whether the front end shows the menu bar, as Lisp defines it now.
///
/// Off unless something says otherwise, as [`mouse_mode`] is: the `init.lisp`
/// written for somebody who has none turns it on. Whether it is shown, and
/// how, is the front end's: a terminal gives it a row, a window a bar.
pub fn menu_bar_mode<B: BufferTrait>(env: &Arc<Env<EditorState<B>>>) -> bool {
    env.get_variable(MENU_BAR_MODE)
        .is_some_and(|value| !value.is_nil())
}

/// Returns the labels of the editor's menus the menu bar ends with, after the
/// menus of the modes of the buffer, as Lisp defines them now: a list of
/// strings, or one string; anything else in it is passed over.
pub fn menu_bar_final_items<B: BufferTrait>(env: &Arc<Env<EditorState<B>>>) -> Vec<String> {
    match env.get_variable(MENU_BAR_FINAL_ITEMS) {
        Some(ELispExp::String(label)) => vec![label.to_string()],
        Some(value @ (ELispExp::Cons(_) | ELispExp::Form(_))) => value
            .iter()
            .filter_map(|item| match item {
                ELispExp::String(label) => Some(label.to_string()),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// Returns how the gutter is set, as Lisp defines it now: the numbers of a
/// window whose buffer has `display-line-numbers-mode` on.
///
/// Read here rather than inside composition for the reason the mode-line
/// format is: the environment has locks of its own, and composition runs with
/// the window and buffer locks already held.
pub(super) fn line_numbers<B: BufferTrait>(env: &Arc<Env<EditorState<B>>>) -> GutterSpec {
    let numbers = match env.get_variable(DISPLAY_LINE_NUMBERS_TYPE) {
        // A symbol, because that is how it is written -- but a string too,
        // since `(setq display-line-numbers-type "relative")` is the mistake
        // everybody makes once and there is nothing else it could have meant.
        Some(ELispExp::Symbol(name)) if &**name == "relative" => LineNumbers::Relative,
        Some(ELispExp::String(name)) if &**name == "relative" => LineNumbers::Relative,
        // Any other value gets the ordinary kind. Guessing at a misspelt
        // `'reltaive` would be worse than showing numbers that are merely not
        // the ones asked for: the mistake is visible either way, and this way
        // the feature still works.
        _ => LineNumbers::Absolute,
    };
    let min_digits = match env.get_variable(DISPLAY_LINE_NUMBERS_WIDTH) {
        Some(ELispExp::Number(digits)) if digits.is_finite() && digits >= 1.0 => {
            // Clamped, because this is multiplied into a column of blanks on
            // every row of every window: a fat-fingered 1e9 should be a wide
            // gutter, not an allocation the size of the frame.
            (digits as usize).min(MAX_LINE_NUMBER_DIGITS)
        }
        _ => DEFAULT_LINE_NUMBER_DIGITS,
    };
    GutterSpec {
        numbers,
        min_digits,
    }
}

/// The widest a gutter's minimum may be asked to be.
///
/// Twenty digits is more than a `usize` of lines can reach, so nothing real
/// is refused by this -- it exists so that a nonsense value is a wide gutter
/// rather than a window that is all gutter.
const MAX_LINE_NUMBER_DIGITS: usize = 20;

/// Returns the character the separators are drawn with, as Lisp defines it
/// now: the first of a string, a blank for nil or an empty string, and the
/// default for anything else.
pub(super) fn window_separator<B: BufferTrait>(env: &Arc<Env<EditorState<B>>>) -> char {
    match env.get_variable(WINDOW_SEPARATOR) {
        Some(ELispExp::String(text)) => text.chars().next().unwrap_or(' '),
        Some(value) if value.is_nil() => ' ',
        _ => DEFAULT_WINDOW_SEPARATOR,
    }
}

/// Returns how long a message stays in the echo area, as Lisp defines it now,
/// or `None` for never expiring.
///
/// Only a finite, non-negative number arms the timeout. `nil` means the
/// message stays until something replaces it, and so does anything else --
/// an unbound variable, a string, a list, or an infinity. Refusing to guess
/// at a nonsensical value is the safe direction: the failure mode is a
/// message that outstays its welcome, not one that disappears before it is
/// read.
pub(super) fn echo_timeout<B: BufferTrait>(env: &Arc<Env<EditorState<B>>>) -> Option<Duration> {
    match env.get_variable(ECHO_MESSAGE_TIMEOUT) {
        Some(ELispExp::Number(seconds)) if seconds.is_finite() => {
            Some(Duration::from_secs_f64(seconds.max(0.0)))
        }
        _ => None,
    }
}

/// Returns what [`PREFIX_HINT_FUNCTION`] holds, or `None` when it is nil: a
/// sequence typed part-way is then asked about by nobody. Anything else is
/// called, and a value that cannot be is said in the log when it is.
pub(super) fn prefix_hint_function<B: BufferTrait>(
    env: &Arc<Env<EditorState<B>>>,
) -> Option<ELispExp<B>> {
    env.get_variable(PREFIX_HINT_FUNCTION)
        .filter(ELispExp::is_truthy)
}

/// Returns how long a sequence typed part-way waits before it is asked about,
/// as Lisp's [`PREFIX_HINT_DELAY`] has it now; a value that is not a number of
/// seconds is the default.
pub(super) fn prefix_hint_delay<B: BufferTrait>(env: &Arc<Env<EditorState<B>>>) -> Duration {
    match env.get_variable(PREFIX_HINT_DELAY) {
        Some(ELispExp::Number(seconds)) if seconds.is_finite() && seconds >= 0.0 => {
            Duration::try_from_secs_f64(seconds)
                .unwrap_or(Duration::from_secs_f64(DEFAULT_PREFIX_HINT_DELAY))
        }
        _ => Duration::from_secs_f64(DEFAULT_PREFIX_HINT_DELAY),
    }
}

/// Returns how many rows the echo area may take in a frame SCREEN_HEIGHT rows
/// high, as Lisp's [`MAX_ECHO_AREA_HEIGHT`] has it now: one at least, and one
/// less than the frame at most, so that a window keeps a row.
///
/// A number under 1 is a part of the frame's height, one of 1 or more a
/// number of rows; anything else -- nil, zero, a negative, a string -- is the
/// default, as a nonsensical `minibuffer-lines` is: the echo area must show
/// something.
pub(super) fn echo_area_limit<B: BufferTrait>(
    env: &Arc<Env<EditorState<B>>>,
    screen_height: usize,
) -> usize {
    let asked = match env.get_variable(MAX_ECHO_AREA_HEIGHT) {
        Some(ELispExp::Number(n)) if n.is_finite() && n > 0.0 => n,
        _ => DEFAULT_MAX_ECHO_AREA_HEIGHT,
    };
    let rows = if asked < 1.0 {
        (screen_height as f64 * asked).floor() as usize
    } else {
        // Saturating: a huge number is as many rows as there are.
        asked.floor() as usize
    };
    rows.min(screen_height.saturating_sub(1)).max(1)
}

/// The name of the Lisp variable that sends a visit to an entry of a listing
/// to the listing's own window.
pub const RESULTS_VISIT_SAME_WINDOW: &str = "results-visit-same-window";

/// The name of the Lisp variable that lets a new run take the place of the
/// newest listing of the same producer.
pub const RESULTS_REUSE_BUFFER: &str = "results-reuse-buffer";

/// The name of the Lisp variable saying where a listing is shown: `bottom` or
/// `same-window`.
pub const RESULTS_DISPLAY_LOCATION: &str = "results-display-location";

/// The name of the Lisp variable saying how a listing names its files:
/// `relative`, from the directory it was made in, or `absolute`.
pub const RESULTS_PATH_STYLE: &str = "results-path-style";

/// How a listing names the files it shows: `results-path-style`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PathStyle {
    /// From the working directory the listing was made in.
    Relative,
    /// In full.
    Absolute,
}

/// Returns how `results-path-style` says a listing names its files: absolute
/// for `absolute`, and relative for anything else, unset included.
pub(crate) fn results_path_style<B: BufferTrait>(env: &Arc<Env<EditorState<B>>>) -> PathStyle {
    match env.get_variable(RESULTS_PATH_STYLE) {
        Some(ELispExp::Symbol(value) | ELispExp::String(value)) if value.as_ref() == "absolute" => {
            PathStyle::Absolute
        }
        _ => PathStyle::Relative,
    }
}

/// Returns whether `results-visit-same-window` is set.
pub(super) fn results_visit_same_window<B: BufferTrait>(env: &Arc<Env<EditorState<B>>>) -> bool {
    env.get_variable(RESULTS_VISIT_SAME_WINDOW)
        .is_some_and(|value| value.is_truthy())
}

/// Returns whether `results-reuse-buffer` is set.
pub(super) fn results_reuse_buffer<B: BufferTrait>(env: &Arc<Env<EditorState<B>>>) -> bool {
    env.get_variable(RESULTS_REUSE_BUFFER)
        .is_some_and(|value| value.is_truthy())
}

/// Returns whether `results-display-location` is `same-window`; anything else
/// is `bottom`.
pub(super) fn results_display_same_window<B: BufferTrait>(env: &Arc<Env<EditorState<B>>>) -> bool {
    matches!(
        env.get_variable(RESULTS_DISPLAY_LOCATION),
        Some(ELispExp::Symbol(value) | ELispExp::String(value))
            if value.as_ref() == "same-window"
    )
}

/// The name of the Lisp variable naming the program that opens the
/// connections to other machines.
pub const REMOTE_SSH_PROGRAM: &str = "remote-ssh-program";

/// The name of the Lisp variable holding the options that program is given.
pub const REMOTE_SSH_OPTIONS: &str = "remote-ssh-options";

/// The name of the Lisp variable naming where the agents for other machines
/// are.
pub const REMOTE_AGENT_DIRECTORY: &str = "remote-agent-directory";

/// The name of the Lisp variable holding how many seconds a connection may go
/// unused before it is closed.
pub const REMOTE_IDLE_TIMEOUT: &str = "remote-idle-timeout";

/// The name of the Lisp variable holding how many seconds a question asked
/// on the command thread waits.
pub const REMOTE_TIMEOUT: &str = "remote-timeout";

/// The name of the Lisp variable holding how many seconds a connection keeps
/// its answers to `Stat` and `List`.
pub const REMOTE_CACHE_TTL: &str = "remote-cache-ttl";

/// The name of the Lisp variable that has ssh ask nothing.
pub const REMOTE_BATCH: &str = "remote-batch";

/// The name of the Lisp variable saying which machines are Windows, and of
/// the session value that keeps those found to be.
pub const REMOTE_HOST_SYSTEMS: &str = "remote-host-systems";

/// The name of the Lisp variable saying, for a machine, the directory in
/// which its agent is kept in place of the cache directory.
pub const REMOTE_HOST_AGENT_DIRECTORIES: &str = "remote-host-agent-directories";

/// Returns the entries of VALUE, an alist of (HOST . DIRECTORY), each a
/// string, DIRECTORY not empty: what is not is left out.
fn host_directories<B: BufferTrait>(value: Option<ELispExp<B>>) -> Vec<(String, String)> {
    let Some(value) = value else {
        return Vec::new();
    };
    value
        .iter()
        .filter_map(|entry| match entry {
            ELispExp::Cons(cell) => match (&cell.car, &cell.cdr) {
                (ELispExp::String(host), ELispExp::String(directory)) if !directory.is_empty() => {
                    Some((host.to_string(), directory.to_string()))
                }
                _ => None,
            },
            _ => None,
        })
        .collect()
}

/// Returns the entries of VALUE, an alist of (HOST . SYSTEM), each HOST a
/// string and SYSTEM a symbol: what is not is left out.
fn host_systems<B: BufferTrait>(value: Option<ELispExp<B>>) -> Vec<(String, String)> {
    let Some(value) = value else {
        return Vec::new();
    };
    value
        .iter()
        .filter_map(|entry| match entry {
            ELispExp::Cons(cell) => match (&cell.car, &cell.cdr) {
                (ELispExp::String(host), ELispExp::Symbol(system)) => {
                    Some((host.to_string(), system.to_string()))
                }
                _ => None,
            },
            _ => None,
        })
        .collect()
}

/// Returns the machines KEPT says, under `remote-host-systems`, are
/// Windows or not, as [`host_systems`] reads them.
fn kept_host_systems<B: BufferTrait>(kept: &KeptValues) -> Vec<(String, String)> {
    let Some(text) = kept.get(REMOTE_HOST_SYSTEMS) else {
        return Vec::new();
    };
    host_systems(risp::Parser::for_data(&text).next::<EditorState<B>>().ok())
}

/// Returns how a connection is opened, as `remote-ssh-program`,
/// `remote-ssh-options`, `remote-agent-directory`, `remote-idle-timeout`,
/// `remote-timeout`, `remote-cache-ttl`, `remote-batch`,
/// `remote-host-agent-directories` and `remote-host-systems`, then the
/// session value of that name in KEPT, say:
/// `ssh` for
/// anything but a string, no options for anything but a list of strings, no
/// directory for anything but a string, whose `~` is expanded, an idle
/// timeout of 600 s for anything but a positive number or nil, which never
/// closes, a timeout of 2 s for anything but a positive number, answers kept
/// 2 s for anything but a number not below 0 or nil, which keeps none, and
/// batch for anything but nil. Detected Windows shells are kept in KEPT.
pub(crate) fn remote_settings<B: BufferTrait>(
    env: &Arc<Env<EditorState<B>>>,
    kept: &Arc<RwLock<KeptValues>>,
) -> Settings {
    let mut settings = Settings::default();
    if let Some(ELispExp::String(program)) = env.get_variable(REMOTE_SSH_PROGRAM)
        && !program.is_empty()
    {
        settings.program = program.to_string();
    }
    if let Some(options) = env.get_variable(REMOTE_SSH_OPTIONS) {
        let (options, tail) = options.split_list();
        let options: Option<Vec<String>> = options
            .iter()
            .map(|option| match option {
                ELispExp::String(option) => Some(option.to_string()),
                _ => None,
            })
            .collect();
        settings.options = options.filter(|_| tail.is_nil()).unwrap_or_default();
    }
    if let Some(ELispExp::String(directory)) = env.get_variable(REMOTE_AGENT_DIRECTORY)
        && !directory.is_empty()
    {
        settings.agents = Some(crate::paths::expand_path_from_start(&directory).into());
    }
    match env.get_variable(REMOTE_IDLE_TIMEOUT) {
        Some(ELispExp::Number(seconds)) if seconds.is_finite() && seconds > 0.0 => {
            settings.idle = Some(std::time::Duration::from_secs_f64(seconds));
        }
        Some(value) if value.is_nil() => settings.idle = None,
        _ => {}
    }
    if let Some(ELispExp::Number(seconds)) = env.get_variable(REMOTE_TIMEOUT)
        && seconds.is_finite()
        && seconds > 0.0
    {
        settings.timeout = std::time::Duration::from_secs_f64(seconds);
    }
    match env.get_variable(REMOTE_CACHE_TTL) {
        Some(ELispExp::Number(seconds)) if seconds.is_finite() && seconds >= 0.0 => {
            settings.cache_ttl = std::time::Duration::from_secs_f64(seconds);
        }
        Some(value) if value.is_nil() => settings.cache_ttl = std::time::Duration::ZERO,
        _ => {}
    }
    settings.batch = env
        .get_variable(REMOTE_BATCH)
        .is_some_and(|value| value.is_truthy());
    settings.agent_directories = host_directories(env.get_variable(REMOTE_HOST_AGENT_DIRECTORIES));
    let said = host_systems(env.get_variable(REMOTE_HOST_SYSTEMS));
    let remembered = kept_host_systems::<B>(
        &kept
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner),
    );
    let unsaid = remembered
        .into_iter()
        .filter(|(host, _)| !said.iter().any(|(said, _)| said == host));
    settings.host_systems = said.iter().cloned().chain(unsaid).collect();
    let kept = Arc::clone(kept);
    settings.remember = Remember(Some(Arc::new(move |host: &str, shell: crate::wire::WindowsShell| {
        let mut kept = kept
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut systems = kept_host_systems::<B>(&kept);
        systems.retain(|(kept, _)| kept != host);
        systems.push((host.to_string(), shell.setting().into()));
        let value = ELispExp::<B>::proper_list(
            systems
                .into_iter()
                .map(|(host, system)| {
                    ELispExp::cons(ELispExp::string(host), ELispExp::symbol(system.into()))
                })
                .collect(),
        );
        if let Ok(text) = risp::write_readable(&value) {
            kept.set(REMOTE_HOST_SYSTEMS, text);
        }
    })));
    settings
}
