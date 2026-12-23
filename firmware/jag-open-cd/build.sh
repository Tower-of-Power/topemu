#!/usr/bin/env bash
# SPDX-License-Identifier: MPL-2.0
# Assemble the resident CD BIOS. It is linked at $3000 and must end below $3A00,
# where the last stage of the loader goes.
set -euo pipefail
out=${1:?usage: build.sh OUTPUT.bin}
src=$(realpath "$(dirname "$0")")
sdk=${TOP_X32_SDK:-$HOME/.local/opt/top-x32-binutils-2.44}
if [[ -x "$sdk/bin/m68k-elf-as" ]]; then export PATH="$sdk/bin:$PATH"; fi
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
m68k-elf-as -m68000 -o "$scratch/bios.o" "$src/bios.s"
m68k-elf-ld -Ttext=0x3000 -e 0x3000 --oformat=binary -o "$scratch/bios.bin" "$scratch/bios.o"
[[ $(wc -c < "$scratch/bios.bin") -le $((0xa00)) ]]
(cd "$scratch" && sha256sum -c "$src/sha256")
cp "$scratch/bios.bin" "$out"
