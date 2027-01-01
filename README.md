# rsedit

A text editor written in Rust and programmed in its own embedded Lisp. It
runs in a terminal or in a window.

rsedit follows the design of Emacs. A core in Rust provides the mechanisms:
buffers, windows, the display, the Lisp interpreter and the scheduling of
background work. Everything above them is written in Lisp modules that ship
with the editor and can be read, changed and reloaded while it runs. The keys
are Emacs's, and an optional module provides Vim-style modal editing.

Status: work in progress. The editor is usable; its interfaces may still
change.

## Features

- Emacs editing: the kill ring, keyboard macros, rectangles, incremental
  search that counts its matches and query-replace, with every match on
  screen drawn, undo with redo,
  and the bracket at the cursor drawn with the one it pairs with.
- Syntax colouring for Rust, C, C++, Python, TOML, Bash, CMake and the
  editor's own Lisp, computed in the background as the text changes;
  indentation rules for C/C++, Python, TOML, Bash, CMake and Lisp.
- Paragraphs and comments filled to a column, with M-q or as you type.
- Minor modes, turned on and off in one buffer, with keys and hooks of their
  own.
- Completion in every prompt (`M-x`, files, buffers) and at point.
- A directory editor, a buffer list, occur and project-wide grep, a
  compilation buffer that jumps to errors, shell commands with their
  output in a buffer, and a shell in a buffer -- bash, sh, cmd or
  PowerShell -- with Lisp at its prompt.
- Help that describes the running editor (`C-h f`, `C-h v`, `C-h k`,
  `C-h b`), and manual pages read inside it.
- Auto-save with recovery, reloading of files changed on disk, themes, mouse
  support, line numbers, the spaces left at the ends of lines shown and, on
  request, taken away at every save.
- Prompt history, recent files and the place in each file, kept from one run
  to the next.
- Vim emulation, turned on with `M-x vim-mode`.
- Fuzzy pickers with a preview, for files, buffers, commands, themes and a
  search as you type, and a start page: `M-x spyglass`.
- A core library, `rsedit_core`, that knows nothing of terminals: it describes
  the screen and a front end draws it. This repository has two: one for the
  terminal, built on crossterm, and one for a window, built on eframe
  (`--gui`).

## Getting started

You need a recent stable Rust toolchain, 1.95 or later: the window's
library, egui, asks for it.

```sh
git clone https://github.com/lmascelli/rsedit.git
cd rsedit
cargo run --release -- path/to/file
```

The Lisp modules, the manual pages and the themes are built into the
executable, so the executable is all there is to copy. At its start the editor
writes them out into its data directory (`~/.local/share/rsedit` on Linux and
macOS, `%LOCALAPPDATA%\rsedit\data` on Windows) when they are missing or come
from another version; `rsedit --restore-data` writes them out again and exits.
The `configuration` manual page has the details.

On its first start the editor writes a commented `init.lisp` into its
configuration directory. Inside the editor, `C-h m` opens the manual: followed
by `tutorial`, an introduction to try at the keyboard; followed by `index`, or
by nothing, the list of its pages by subject. The `configuration` page says
where the configuration directory is and what to put in the file.

Lisp can load functions written in C, compiled into a shared library, while the
editor runs: the `c-modules` manual page says where the library goes, and
`risp-modules` how to write one.

### With the agents

To work on another machine through ssh, the editor sends it `rsedit-agent`,
built for that machine's system. The release archives carry the agents for
Linux on x86_64 and aarch64, macOS and Windows inside the executable. To build
one like them, first the agents, into `target/agents`, then the editor with
the feature `embedded-agents`:

```sh
scripts/build-agents.sh
cargo build --release --features embedded-agents
target/release/rsedit --agents
```

The script links the Linux agents, static with musl, with the `rust-lld` that
Rust carries, given to them alone; it needs their targets (`rustup target add
x86_64-unknown-linux-musl aarch64-unknown-linux-musl`). The agents for macOS
and Windows need cargo-zigbuild too (`pip install -r
scripts/agents-requirements.txt`, and the targets `aarch64-apple-darwin`,
`x86_64-apple-darwin` and `x86_64-pc-windows-gnu`); `scripts/build-agents.sh
linux-x86_64 linux-aarch64` builds only the Linux ones. With the feature and
no agents, the build fails and says so. Without the feature the editor looks
for the agents outside itself: the `remote` manual page says where.

### With compiled kernels

A Lisp function that only computes can be written with `defkernel`, and run
hundreds of times faster as machine code. The compiler,
[Cranelift](https://cranelift.dev), comes with the feature `native-kernels`,
which adds about 5 MB to the executable:

```sh
cargo build --release --features native-kernels
```

Without it a kernel is interpreted, and returns the same. The `kernels` manual
page says how to write one. The release archives have both features:
`--features embedded-agents,native-kernels`.

### With mimalloc

Lines, names and the lists of the Lisp are many small pieces of memory. With
the feature `mimalloc` they come from
[mimalloc](https://github.com/microsoft/mimalloc), and not from the system's
own allocator:

```sh
cargo build --release --features mimalloc
```

On Linux, building lists takes from a fifth to a third less time, and the
static executable gains the most. An editor that does nothing takes from 2 to
3 MB more; one with a large file open takes no more. mimalloc is written in C:
the build needs a C compiler, and for the static executable `musl-gcc`, of the
package `musl-tools`. The release archives for Linux have this feature too.
Those for macOS and Windows, where nobody has measured it, have the system's
allocator.

## Documentation

| Document | For | Where |
|---|---|---|
| Manual pages | users: an introduction, how to use each feature, with examples, and how to write Lisp for the editor | `man/`, read in the editor with `C-h m` |
| Built-in help | users and authors of Lisp: every function, variable and key, from the running editor | `C-h f`, `C-h v`, `C-h k`, `C-h b` |
| Developer manual | Rust developers: architecture, threads, locks and design decisions | [`doc/architettura-editor.typ`](doc/architettura-editor.typ) |
| Documentation rules | contributors: where each kind of information goes, how it is written and how it is checked | [`doc/documentazione.typ`](doc/documentazione.typ) |
| Problem report | maintainers: the known defects, each with an ID | [`doc/rapporto-problemi.typ`](doc/rapporto-problemi.typ) |
| Performance checks | developers: running the performance suite | [`PERFORMANCE.md`](PERFORMANCE.md) |
| The Lisp | the interpreter itself, in its own repository | [lmascelli/risp](https://github.com/lmascelli/risp) |

The documents in `doc/` are in Italian, written in Typst, and each has its PDF
beside it.

## Layout

```text
core/          rsedit_core: the editor as a library, with no terminal code
  src/         the Rust: state, buffers, windows, commands, primitives
  lisp/        the Lisp modules the default init.lisp loads, by kind:
    base/      what the other modules are written with
    features/  one for each thing the editor does
    languages/ one for each language it colours
src/           the editor's two front ends: the terminal and a window
agent/         rsedit-agent, which the editor runs on another machine
scripts/       building the agents the executable carries
man/           the manual pages, a directory for each category
themes/        the colour themes
fonts/         the font of symbols the window falls back on
doc/           the documents for developers
```

## Development

```sh
cargo test --workspace
```

Before changing documentation, read `doc/documentazione.typ`: every fact has
one home, and the tests check the copies against it.

## License

MIT; see [LICENSE](LICENSE). The font in `fonts/`, Noto Sans Symbols 2, which
the executable carries, is under the SIL Open Font License 1.1; see
[its licence](fonts/NotoSansSymbols2-OFL.txt).
