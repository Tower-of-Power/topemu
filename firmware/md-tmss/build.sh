#!/usr/bin/env bash
# SPDX-License-Identifier: MPL-2.0
# Build the project-owned image. Cargo also uses this entry point.
set -euo pipefail
out=${1:?usage: build.sh OUTPUT.bin}
sdk=${TOP_X32_SDK:-$HOME/.local/opt/top-x32-binutils-2.44}
if [[ -x "$sdk/bin/m68k-elf-as" ]]; then export PATH="$sdk/bin:$PATH"; fi
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
m68k-elf-as -m68000 -o "$scratch/boot.o" "$(dirname "$0")/boot.s"
m68k-elf-ld -Ttext=0 -e 0 --oformat=binary -o "$scratch/boot.bin" "$scratch/boot.o"
[[ $(wc -c < "$scratch/boot.bin") -eq 2048 ]]
cp "$scratch/boot.bin" "$out"
