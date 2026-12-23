#!/usr/bin/env bash
# SPDX-License-Identifier: MPL-2.0
# Build the 128 KiB image and compare it with the checked-in hash.
set -euo pipefail
out=${1:?usage: build.sh OUTPUT.bin}
here=$(cd "$(dirname "$0")" && pwd)
sdk=${TOP_X32_SDK:-$HOME/.local/opt/top-x32-binutils-2.44}
if [[ -x "$sdk/bin/m68k-elf-as" ]]; then export PATH="$sdk/bin:$PATH"; fi
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
m68k-elf-as -m68000 -I "$here" -o "$scratch/boot.o" "$here/boot.s"
m68k-elf-ld -Ttext=0xE00000 -e 0xE00000 --oformat=binary -o "$scratch/boot.bin" "$scratch/boot.o"
python3 - "$scratch/boot.bin" "$out" <<'PY'
import sys
data = open(sys.argv[1], "rb").read()
assert len(data) <= 0x20000
open(sys.argv[2], "wb").write(data.ljust(0x20000, b"\xff"))
PY
if [[ $(sha256sum < "$out" | cut -d' ' -f1) != $(cut -d' ' -f1 "$here/sha256") ]]; then
    echo "image differs from sha256; update that file after a deliberate change" >&2
    exit 1
fi
