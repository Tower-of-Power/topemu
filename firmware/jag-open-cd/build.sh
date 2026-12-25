#!/usr/bin/env bash
# SPDX-License-Identifier: MPL-2.0
# Build the 256 KiB open Jaguar CD expansion ROM (default) or the standalone
# resident CD BIOS at $3000 (--bios), and compare with the checked-in hashes.
set -euo pipefail
mode=rom
if [[ "${1:-}" == "--bios" ]]; then
    mode=bios
    shift
fi
out=${1:?usage: build.sh [--bios] OUTPUT.bin}
src=$(realpath "$(dirname "$0")")
sdk=${TOP_X32_SDK:-$HOME/.local/opt/top-x32-binutils-2.44}
if [[ -x "$sdk/bin/m68k-elf-as" ]]; then export PATH="$sdk/bin:$PATH"; fi
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT

python3 "$src/jrisc_asm.py" --self-test >/dev/null
python3 "$src/jrisc_asm.py" "$src/gpu_init.s"  -o "$scratch/gpu_init.inc"  --gas-label gpu_init  --max-bytes 224
python3 "$src/jrisc_asm.py" "$src/gpu_initf.s" -o "$scratch/gpu_initf.inc" --gas-label gpu_initf --max-bytes 216
python3 "$src/jrisc_asm.py" "$src/gpu_initm.s" -o "$scratch/gpu_initm.inc" --gas-label gpu_initm --max-bytes 336
python3 "$src/jrisc_asm.py" "$src/gpu_idle.s"  -o "$scratch/gpu_idle.inc"  --gas-label gpu_idle  --max-bytes 16

m68k-elf-as -m68000 -I "$scratch" -o "$scratch/bios.o" "$src/bios.s"
m68k-elf-ld -Ttext=0x3000 -e 0x3000 --oformat=binary -o "$scratch/bios.bin" "$scratch/bios.o"
[[ $(wc -c < "$scratch/bios.bin") -le $((0x9f0)) ]]

m68k-elf-as -m68000 -o "$scratch/stage2.o" "$src/stage2.s"
m68k-elf-ld -Ttext=0x3a00 -e 0x3a00 --oformat=binary -o "$scratch/stage2.bin" "$scratch/stage2.o"
[[ $(wc -c < "$scratch/stage2.bin") -le $((0x400)) ]]

m68k-elf-as -m68000 -I "$src" -I "$scratch" -o "$scratch/loader.o" "$src/loader.s"
m68k-elf-ld -Ttext=0x800000 -e 0x802000 --oformat=binary -o "$scratch/rom_raw.bin" "$scratch/loader.o"
python3 - "$scratch/rom_raw.bin" "$scratch/rom.bin" <<'PY'
import sys
data = open(sys.argv[1], "rb").read()
assert len(data) <= 0x40000
open(sys.argv[2], "wb").write(data.ljust(0x40000, b"\xff"))
PY

(cd "$scratch" && sha256sum -c "$src/sha256")
if [[ "$mode" == "bios" ]]; then
    cp "$scratch/bios.bin" "$out"
else
    cp "$scratch/rom.bin" "$out"
fi
