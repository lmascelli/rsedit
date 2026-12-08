#!/usr/bin/env bash
# Records what bash, vim, less, htop and tmux write to a terminal of 80 by
# 24, xterm-256color, with `script`, into core/src/tests/term_golden/NAME.bytes:
# the golden tests of the terminal read them. The keys go to each program from
# a pipe, with pauses. A program that draws on the alternate screen is cut
# just before it leaves it, so that its screen is what the test checks; tmux,
# which clears the screen before it leaves, just before it clears it.
# Then write the grids, and read them before they are committed:
#     TERM_GOLDEN_BLESS=1 cargo test -p rsedit_core term_golden_recorded
set -euo pipefail
out="$(cd "$(dirname "$0")/.." && pwd)/core/src/tests/term_golden"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
cd "$work"

for n in $(seq 1 12); do echo "line $n of the notes"; done > notes.txt
for n in $(seq 1 100); do echo "row $n: the quick brown fox"; done > rows.txt
printf 'set -g status-left "[golden] "\nset -g status-right ""\n' > tmux.conf

# record NAME KEYS COMMAND [CUT]: runs COMMAND on a pty of 80 by 24, KEYS a
# shell command whose output is what is typed, and keeps what COMMAND wrote up
# to the last CUT, by default the sequence that leaves the alternate screen.
record() {
    local name=$1 keys=$2 command=$3 cut=${4:-'\x1b[?1049l'}
    (eval "$keys"; sleep 1) | env TERM=xterm-256color \
        script -q --log-out "$name.raw" -c "stty cols 80 rows 24; exec $command" >/dev/null
    python3 - "$name.raw" "$out/$name.bytes" "$cut" <<'EOF'
import codecs, sys
data = open(sys.argv[1], 'rb').read()
data = data[data.index(b'\n') + 1:]          # "Script started on ..."
data = data[:data.rindex(b'\nScript done')]  # "Script done on ..."
cut = data.rfind(codecs.decode(sys.argv[3], 'unicode_escape').encode('latin-1'))
if cut >= 0:
    data = data[:cut]
open(sys.argv[2], 'wb').write(data)
EOF
}

record bash \
    "sleep 1; printf 'echo helo\033[D\033[Dl\r'; sleep 0.5
     printf 'printf \"\\\\e[1;31mred\\\\e[0m \\\\e[42mgreen\\\\e[0m\\\\n\"\r'; sleep 0.5
     printf 'seq 1 30\r'; sleep 0.5; printf 'exit\r'" \
    "bash --norc --noprofile -i"
record vim \
    "sleep 1; printf 'jjdd'; sleep 0.3; printf ':set number\r'; sleep 0.3
     printf 'Goa new last line\033'; sleep 0.5; printf ':q!\r'" \
    "vim -u NONE -i NONE -N notes.txt"
record less \
    "sleep 1; printf ' '; sleep 0.3; printf '/row 3\r'; sleep 0.5; printf 'q'" \
    "less rows.txt"
record htop \
    "sleep 2; printf 'q'" \
    "htop --filter=htop"
record tmux \
    "sleep 3" \
    "tmux -L rsedit-golden -f tmux.conf new-session 'printf \"inside tmux\\n\"; seq 1 3; sleep 2'" \
    '\x1b[H\x1b[2J'
