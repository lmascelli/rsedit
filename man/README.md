# Manual pages

The user's manual: one plain-text page per topic, read in the editor with
`C-h m` or `M-x manpage`. The build puts the `.txt` files of every directory
here in the executable, and the editor writes them out, in the same
directories, into the `man` folder of its data directory.

The pages are the complete reference for using the editor and for writing Lisp
for it. A docstring is the short reference for one name, and `C-h f` points
from it to the page that is the name's home. What goes where across all of the
project's documentation is in `doc/documentazione.typ`.

## The categories

A page is in the directory of its category, and is asked for by its name
alone: no two pages have the same one. `start/index.txt` says what each
category is about, and lists them in the order a reader meets them, from what
is needed first to what is only looked up.

A subject with something to say both to who edits and to who programs has two
pages, as `workspace/windows.txt` and `lisp/windows-from-lisp.txt`: the first
holds the commands and their keys, the second the functions, and each points
at the other.

Some pages are not about a topic of their own, and have rules of their own:

- `start/tutorial.txt` is for a newcomer: one thing to try at a time, from an
  empty screen on. It explains nothing in full, and each section ends with the
  page that does.
- `start/index.txt` lists every page under its category, after a table that
  goes from what one wants to do to its key and its page.
- `lisp/internals.txt` is the inside of the editor as Lisp sees it: what runs
  when, in what order, and on which thread. The Rust is in the developer
  manual.
- `reference/editing-index.txt` groups the functions on text by what they do.
- `reference/functions.txt` has every public name with a line or two on each.
  A test writes it from the SYNOPSIS of the pages and the docstrings, as the
  last section says: do not edit it by hand.

## A page

    NAME
        dired - a directory in a buffer

    SYNOPSIS
        (dired DIRECTORY)
        (dired-find-recursive)
        dired-sort

    DESCRIPTION
        What it is for, and the idea behind it, in a few paragraphs.

    OPENING A DIRECTORY
        One heading for each thing the reader wants to do.

    EXAMPLES
        A sentence saying what the example is for, then the example,
        complete and ready to paste into init.lisp or M-:.

            (setq dired-sort 'type)        ; directories first

    KEYS
        C-x d                   dired

    KEYS IN DIRED MODE
        <ret>                   dired-find-file

    SEE ALSO
        files, buffers, (list-dir)

Plain text rather than troff or Markdown, because `manpage-mode` gives a page
its faces from its structure: a heading is a line at column 0 that begins with
a capital and has no small letters or parentheses, and the body is indented
four spaces. Lines are at most 78 columns, since a page may be read in a split
window.

## The sections

- **NAME**: the page's name and its subject, in one line.
- **SYNOPSIS**: the names this page is the home of, one per line:
  `(name ARGS)` for a function or a command, `name` alone for a variable. A
  name is in the SYNOPSIS of one page only, and `C-h f` and `C-h v` show that
  page as `Manual: page`. Keys do not go here.
- **DESCRIPTION** and the sections after it: what the reader can do and how,
  in the order they would want to do it, limits included. How the Rust works
  inside belongs in the developer manual.
- **EXAMPLES**: in every page that is the home of names, complete examples,
  each introduced by a sentence that says what it is for: first what a user
  does, as the keys to press, then what goes into `init.lisp` or `M-:`, ready
  to paste, then the Lisp for who writes modules. Lisp is indented eight
  spaces, and a name the reader is to choose begins with `my-`.
- **KEYS** and **KEYS IN NAME MODE**: one binding per line: the keys, two
  spaces or more, and the command. Where the text teaches a key most terminals
  cannot send, which `customizing/keymaps.txt` lists, it gives another way to
  run the command too.
- **SEE ALSO**: other pages by name, and functions as `(name)`.

Adding a page is adding a file to the directory of its category and a line to
that category in `start/index.txt`. Two pages are not here: `risp-base-index`,
in `reference`, and `risp-modules`, in `lisp`, are Risp's, and the build takes
them from it. The tests check the second like the others, since it is the home
of `module-load` and the functions beside it.

## What the tests check

`guide_tests.rs`, `doc_faithfulness_tests.rs`, `functions_page_tests.rs` and
`manual_examples_tests.rs`, in `core/src/tests`, check that:

- every key a KEYS line teaches runs the command it names;
- every page and every function a SEE ALSO names exists;
- every name a SYNOPSIS lists exists, and no name has two homes;
- every public name has a home;
- every name quoted as `` `name' `` exists, or is listed in
  `core/src/tests/doc_exceptions/quoted_elsewhere.txt`;
- every page is in one category, and `index.txt` lists it there; the keys and
  the pages of its table of tasks are right;
- `rsedit.txt` lists the modules the default init.lisp loads, in its order;
- the Lisp of the examples reads, and what it calls exists;
- `functions.txt` says what the SYNOPSIS of the pages, the docstrings and the
  keys say;
- every page is laid out the way `manpage-mode` colours one.

After a change to a SYNOPSIS, to a docstring, to a key or to the index, write
`functions.txt` again and commit it with the rest:

```sh
MAN_BLESS=1 cargo test -p rsedit_core --lib functions_page_tests
```
