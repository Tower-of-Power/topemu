#!/usr/bin/env bash
# SPDX-License-Identifier: MPL-2.0
set -euo pipefail
out=${1:?pass an output directory}
[[ $out == /* ]] || out=$PWD/$out
cd "$(dirname "$0")"
mkdir -p "$out"
md=${CROSS:-m68k-elf-}
sh=${SH_CROSS:-sh-elf-}
for prefix in "$md" "$sh"; do
    for tool in as ld objcopy; do
        version=$("${prefix}${tool}" --version)
        [[ ${version%%$'\n'*} == *' 2.44' ]] || { echo "expected Binutils 2.44 for ${prefix}${tool}" >&2; exit 1; }
    done
done
"${md}as" -m68000 --register-prefix-optional -I .. md.s -o "$out/md.o"
"${md}ld" -T md.ld "$out/md.o" -o "$out/md.elf"
for section in overlay writer cart; do
    "${md}objcopy" -O binary -j ".$section" "$out/md.elf" "$out/md-$section.bin"
done
for chip in master slave; do
    flags=()
    payload=0x06001000
    vectors=0x06000000
    if [[ $chip == slave ]]; then
        flags=(--defsym SLAVE=1)
        payload=0x06002000
        vectors=0x06000400
    fi
    "${sh}as" -big --isa=sh2 "${flags[@]}" sh.s -o "$out/$chip.o"
    "${sh}ld" -EB -T sh.ld --defsym "payload_address=$payload" --defsym "vector_base_address=$vectors" "$out/$chip.o" -o "$out/$chip.elf"
    for section in boot vectors payload; do
        "${sh}objcopy" -O binary -j ".$section" "$out/$chip.elf" "$out/$chip-$section.bin"
    done
done
(cd "$out" && sha256sum --check -) < SHA256SUMS
