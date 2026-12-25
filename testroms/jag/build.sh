#!/usr/bin/env bash
# SPDX-License-Identifier: MPL-2.0
# Build the boot test cartridges and compare them with the checked-in hashes.
set -euo pipefail
out=${1:?usage: build.sh OUTPUT_DIRECTORY}
here=$(cd "$(dirname "$0")" && pwd)
sdk=${TOP_X32_SDK:-$HOME/.local/opt/top-x32-binutils-2.44}
if [[ -x "$sdk/bin/m68k-elf-as" ]]; then export PATH="$sdk/bin:$PATH"; fi
mkdir -p "$out"
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT

# name, header width byte, flags, entry, interrupt test
while read -r name width flags entry irq; do
    m68k-elf-as -m68000 --defsym WIDTH="$width" --defsym FLAGS="$flags" \
        --defsym ENTRY="$entry" --defsym IRQ="$irq" -o "$scratch/$name.o" "$here/boot.s"
    m68k-elf-ld -Ttext=0x800000 -e 0x800000 --oformat=binary \
        -o "$scratch/$name.bin" "$scratch/$name.o"
    python3 - "$scratch/$name.bin" "$out/$name.j64" <<'PY'
import sys
data = open(sys.argv[1], "rb").read()
open(sys.argv[2], "wb").write(data.ljust(0x20000, b"\xff"))
PY
done <<'LIST'
handoff 4 0 0x802000 0
flag 4 1 0x802000 0
entry 4 0 0x812340 0
width8 0 0 0x802000 0
width16 2 0 0x802000 0
irq 4 0 0x802000 1
irq-default 4 0 0x802000 2
LIST

for name in raster tone; do
    m68k-elf-as -m68000 -o "$scratch/$name.o" "$here/$name.s"
    m68k-elf-ld -Ttext=0x800000 -e 0x800000 --oformat=binary \
        -o "$scratch/$name.bin" "$scratch/$name.o"
    python3 - "$scratch/$name.bin" "$out/$name.j64" <<'PY'
import sys
data = open(sys.argv[1], "rb").read()
open(sys.argv[2], "wb").write(data.ljust(0x20000, b"\xff"))
PY
done

python3 - "$out" <<'PY'
import pathlib, sys
out = pathlib.Path(sys.argv[1])
good = bytearray((out / "handoff.j64").read_bytes())
def refuse(name, entry):
    good[0x404:0x408] = entry.to_bytes(4, "big")
    (out / f"{name}.j64").write_bytes(good)
refuse("refuse-odd", 0x802001)
refuse("refuse-below", 0x7FFFFE)
refuse("refuse-above", 0xE00000)
refuse("refuse-empty", 0x810000)
(out / "refuse-blank.j64").write_bytes(b"\xff" * 0x20000)
PY
(cd "$out" && sha256sum -c --quiet "$here/sha256")
