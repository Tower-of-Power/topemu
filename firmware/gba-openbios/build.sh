#!/usr/bin/env bash
# SPDX-License-Identifier: MPL-2.0
# Build the project-owned open GBA BIOS with the pinned GNU Binutils 2.44
# (tools/build-gba-binutils.sh).
#
# Usage: firmware/gba-openbios/build.sh OUTPUT.bin
#   toolchain prefix: ${TOP_GBA_BINUTILS:-$cache/binutils-2.44} where
#                     cache=${TOPEMU_GBA_CACHE:-$HOME/.cache/topemu/gba}
#   scratch root:     ${TOP_GBA_BIOS_SCRATCH:-$HOME/.cache/topemu-scratch}
set -euo pipefail

out=${1:?usage: build.sh OUTPUT.bin}
dir=$(cd "$(dirname "$0")" && pwd)
sdk=${TOP_GBA_BINUTILS:-${TOPEMU_GBA_CACHE:-$HOME/.cache/topemu/gba}/binutils-2.44}
scratch_root=${TOP_GBA_BIOS_SCRATCH:-$HOME/.cache/topemu-scratch}
[[ -x "$sdk/bin/arm-none-eabi-as" ]] || {
    echo "no Binutils 2.44 in $sdk; run tools/build-gba-binutils.sh" >&2
    exit 1
}
mkdir -p "$scratch_root"
scratch=$(mktemp -d "$scratch_root/gba-openbios.XXXXXXXX")
trap 'rm -rf -- "$scratch"' EXIT

"$sdk/bin/arm-none-eabi-as" -mcpu=arm7tdmi -EL --fatal-warnings -I "$dir" \
    -o "$scratch/openbios.o" "$dir/openbios.s"
"$sdk/bin/arm-none-eabi-ld" -EL -Ttext=0 -e _start \
    -o "$scratch/openbios.elf" "$scratch/openbios.o"
"$sdk/bin/arm-none-eabi-objcopy" -O binary "$scratch/openbios.elf" "$scratch/openbios.bin"
[[ $(wc -c < "$scratch/openbios.bin") -eq 16384 ]]
cp "$scratch/openbios.bin" "$out"
