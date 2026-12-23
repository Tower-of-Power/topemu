#!/usr/bin/env bash
# SPDX-License-Identifier: MPL-2.0
set -euo pipefail
out=${1:?pass a scratch directory}
[[ $out == /* ]] || out=$PWD/$out
mkdir -p "$out"
cd "$(dirname "$0")"
md=${CROSS:-m68k-elf-}
sh=${SH_CROSS:-sh-elf-}
"${md}as" -m68000 --register-prefix-optional md.s -o "$out/md.o"
"${md}ld" -T image.ld -e 0 "$out/md.o" -o "$out/md.elf"
"${md}objcopy" -O binary -j .text "$out/md.elf" "$out/peer.32x"
for chip in master slave; do
    flags=()
    size=2048
    if [[ $chip == slave ]]; then flags=(--defsym SLAVE=1); size=1024; fi
    for source in sh tas; do
        name=$chip
        if [[ $source == tas ]]; then name=tas-$chip; fi
        "${sh}as" -big --isa=sh2 "${flags[@]}" "$source.s" -o "$out/$name.o"
        "${sh}ld" -EB -T image.ld -e 0 "$out/$name.o" -o "$out/$name.elf"
        "${sh}objcopy" -O binary -j .text "$out/$name.elf" "$out/$name.bin"
        [[ $(wc -c < "$out/$name.bin") -le $size ]]
        truncate -s "$size" "$out/$name.bin"
    done
done
