#!/usr/bin/env bash
# SPDX-License-Identifier: 0BSD
# Assemble the Atari 2600 TopSound player with cc65 (ca65 and ld65).
# usage: build-runtime.sh OUTPUT_DIR   writes OUTPUT_DIR/a2600-player.bin
set -euo pipefail
# macOS ships shasum instead.
command -v sha256sum >/dev/null || sha256sum() { shasum -a 256 "$@"; }
abs_path() (
    [ -n "$1" ] || return 1
    p=$1; tail=
    while [ ! -d "$p" ]; do
        [ "$p" = / ] && break
        b=$(basename -- "$p"); [ "$b" = . ] || tail="/$b$tail"
        p=$(dirname -- "$p")
    done
    p=$(CDPATH= cd -- "$p" && pwd -P); [ "$p" = / ] && p=
    printf '%s%s\n' "$p" "$tail"
)
out=$(abs_path "${1:?usage: build-runtime.sh OUTPUT_DIR}")
src=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd -P)
export PATH="$HOME/.local/bin:$PATH"
for tool in ca65 ld65; do
    command -v "$tool" >/dev/null || { echo "need $tool (cc65, install into ~/.local)" >&2; exit 1; }
done
mkdir -p "$out"
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
ca65 -o "$scratch/player.o" "$src/player.s"
ld65 -C "$src/player.cfg" -o "$out/a2600-player.bin" "$scratch/player.o"
cd "$out"
sha256sum -c "$src/runtime.sha256"
