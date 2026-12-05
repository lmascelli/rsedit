#!/bin/sh
# Builds rsedit-agent for the systems the editor works on, each into
# target/agents/SYSTEM-ARCH/rsedit-agent, or under RSEDIT_AGENTS_DIR, with
# SHA256SUMS beside them; then
#     cargo build --release --features embedded-agents
# puts them into the editor's executable.
#
#     scripts/build-agents.sh [AGENT...]
#
# AGENT is linux-x86_64, linux-aarch64, macos-universal or windows-x86_64;
# all four when none is named. Linux, static with musl: the rust-lld that
# Rust carries, given here and not in .cargo/config.toml, where it would
# link the editor's own musl build too, which needs the system's -ldl.
# macOS and Windows: cargo-zigbuild, at the versions of
# scripts/agents-requirements.txt. Each needs its Rust target:
#     rustup target add x86_64-unknown-linux-musl aarch64-unknown-linux-musl \
#         aarch64-apple-darwin x86_64-apple-darwin x86_64-pc-windows-gnu
#
# Design: doc/architettura-editor.typ, <remoto-distribuzione>.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
out=${RSEDIT_AGENTS_DIR:-$root/target/agents}
built=${CARGO_TARGET_DIR:-$root/target}

[ $# -gt 0 ] || set -- linux-x86_64 linux-aarch64 macos-universal windows-x86_64

# Every name and every tool checked before anything is built.
for agent in "$@"; do
    case $agent in
    linux-x86_64 | linux-aarch64) ;;
    macos-universal | windows-x86_64)
        if ! cargo-zigbuild --version >/dev/null 2>&1; then
            echo "build-agents: $agent needs cargo-zigbuild:" \
                "pip install -r scripts/agents-requirements.txt" >&2
            exit 1
        fi
        ;;
    *)
        echo "build-agents: no agent $agent: linux-x86_64, linux-aarch64," \
            "macos-universal or windows-x86_64" >&2
        exit 2
        ;;
    esac
done

cd "$root"
for agent in "$@"; do
    case $agent in
    linux-x86_64) target=x86_64-unknown-linux-musl build=build file=rsedit-agent ;;
    linux-aarch64) target=aarch64-unknown-linux-musl build=build file=rsedit-agent ;;
    macos-universal) target=universal2-apple-darwin build=zigbuild file=rsedit-agent ;;
    windows-x86_64) target=x86_64-pc-windows-gnu build=zigbuild file=rsedit-agent.exe ;;
    esac
    echo "build-agents: $agent ($target)" >&2
    if [ "$build" = build ]; then
        cargo build --locked --release -p rsedit-agent --target "$target" \
            --config "target.$target.linker=\"rust-lld\""
    else
        cargo zigbuild --locked --release -p rsedit-agent --target "$target"
    fi
    mkdir -p "$out/$agent"
    cp "$built/$target/release/$file" "$out/$agent/rsedit-agent"
done

# Of every agent there, those built before included: build.rs takes them all.
cd "$out"
if command -v sha256sum >/dev/null 2>&1; then
    sha256sum */rsedit-agent >SHA256SUMS
else
    shasum -a 256 */rsedit-agent >SHA256SUMS
fi
cat SHA256SUMS
