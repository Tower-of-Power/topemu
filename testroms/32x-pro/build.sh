#!/usr/bin/env bash
# SPDX-License-Identifier: MPL-2.0
set -euo pipefail

src=$(cd "$(dirname "$0")" && pwd)
out=$(realpath "${1:?output directory required}")
cross=${CROSS:-m68k-elf-}
test -d "$out"
test -z "$(ls -A "$out")"
trap 'rm -f -- "$out/boot.o"' EXIT
"${cross}as" -m68000 -o "$out/boot.o" "$src/boot.s"
"${cross}ld" -Ttext=0 -e 0 --oformat=binary -o "$out/pro.32x" "$out/boot.o"
if test -f "$src/SHA1SUMS"; then
    (cd "$out" && sha1sum -c "$src/SHA1SUMS")
fi
