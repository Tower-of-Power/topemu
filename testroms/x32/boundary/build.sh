#!/usr/bin/env bash
# SPDX-License-Identifier: MPL-2.0
set -euo pipefail
out=${1:?pass a scratch directory}
[[ $out == /* ]] || out=$PWD/$out
cd "$(dirname "$0")"
md=${CROSS:-m68k-elf-}
sh=${SH_CROSS:-sh-elf-}
for case in ${BOUNDARY_CASES:-access rv fifo palette irq cut ways code patch pipeline charge restart block}; do
    source=sh.s
    case $case in ways|code|patch|pipeline|charge|block) source=timing.s ;; esac
    pads=(0 9)
    if [[ $case == access ]]; then pads=({0..49}); fi
    if [[ $source == timing.s ]]; then pads=(0 1); fi
    if [[ $case == charge ]]; then pads=({0..19}); fi
    if [[ $case == restart ]]; then pads=(0 1); fi
    for pad in "${pads[@]}"; do
        dir="$out/$case-$pad"
        mkdir -p "$dir"
        "${md}as" -m68000 --register-prefix-optional --defsym "$case=1" --defsym "pad=$pad" md.s -o "$dir/md.o"
        "${md}ld" -T ../peer/image.ld -e 0 "$dir/md.o" -o "$dir/md.elf"
        "${md}objcopy" -O binary -j .text "$dir/md.elf" "$dir/probe.32x"
        for cpu in master slave; do
            size=2048
            if [[ $cpu == slave ]]; then size=1024; fi
            "${sh}as" -big --isa=sh2 --defsym "$cpu=1" --defsym "$case=1" --defsym "pad=$pad" "$source" -o "$dir/$cpu.o"
            "${sh}ld" -EB -T ../peer/image.ld -e 0 "$dir/$cpu.o" -o "$dir/$cpu.elf"
            "${sh}objcopy" -O binary -j .text "$dir/$cpu.elf" "$dir/$cpu.bin"
            test "$(wc -c < "$dir/$cpu.bin")" -le "$size"
            truncate -s "$size" "$dir/$cpu.bin"
        done
    done
done
