#!/usr/bin/env bash
# SPDX-License-Identifier: 0BSD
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
sdk=${TOP_X32_SDK:-$HOME/.local/opt/top-x32-binutils-2.44}
export PATH="$sdk/bin:$PATH"
for tool in z80-elf-as z80-elf-ld; do
    if ! "$tool" --version | grep -Eq ' 2\.44$'; then
        echo "need $tool 2.44 (tools/build-x32-binutils.sh --z80)" >&2
        exit 1
    fi
done
mkdir -p "$out"
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
z80-elf-as -o "$scratch/player.o" "$src/player.s"
z80-elf-ld -Ttext=0 -e 0 --oformat=binary -o "$out/sms-player.bin" "$scratch/player.o"
cd "$out"
sha256sum -c "$src/runtime.sha256"
