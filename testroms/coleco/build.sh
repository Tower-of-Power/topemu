#!/usr/bin/env bash
# SPDX-License-Identifier: MPL-2.0
# Build the test cartridges and check images.txt, which the machine's tests read.
# Usage: build.sh [--update] OUTPUT_DIR
set -euo pipefail
update=
if [[ ${1:-} == --update ]]; then update=--update; shift; fi
out=${1:?usage: build.sh [--update] OUTPUT_DIR}
src=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$out"
out=$(cd "$out" && pwd)
prefix=${TOP_X32_SDK:-$HOME/.local/opt/top-x32-binutils-2.44}/bin/z80-elf
version=$("$prefix-as" --version | head -n 1)
[[ $version == *" 2.44" ]] || {
    echo "need z80-elf-as 2.44 (tools/build-x32-binutils.sh --z80)" >&2
    exit 1
}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
for name in decode controls spinner banks activision module stall; do
    printf '        .include "macros.inc"\n        HEADER\n        .include "%s.s"\n' "$name" >"$work/$name.s"
    "$prefix-as" -I "$src" -o "$work/$name.o" "$work/$name.s"
    "$prefix-ld" -e 0x8000 -Ttext=0x8000 --oformat=binary -o "$work/$name.bin" "$work/$name.o"
done
python3 "$src/images.py" $update "$work" "$out"
