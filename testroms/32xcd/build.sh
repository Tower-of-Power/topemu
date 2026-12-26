#!/usr/bin/env bash
# SPDX-License-Identifier: MPL-2.0
set -euo pipefail
out=${1:?pass an empty output directory}
mode=${2:-}
[[ -z $mode || $mode == --same-only ]] || { echo "unknown option: $mode" >&2; exit 1; }
[[ $out == /* ]] || out=$PWD/$out
cd "$(dirname "$0")"
mkdir -p "$out"
if [[ -n $(ls -A "$out") ]]; then
    echo "output directory must be empty: $out" >&2
    exit 1
fi

# Match testroms/x32/build.sh for both targets and the SH byte order.
md=${CROSS:-m68k-elf-}
sh=${SH_CROSS:-sh-elf-}
for prefix in "$md" "$sh"; do
    for tool in as ld objcopy; do
        version=$("${prefix}${tool}" --version)
        [[ ${version%%$'\n'*} == *' 2.44' ]] || { echo "expected Binutils 2.44 for ${prefix}${tool}" >&2; exit 1; }
    done
done
work=$(mktemp -d "${TMPDIR:-/tmp}/top-32xcd-build.XXXXXX")
trap 'rm -rf "$work"' EXIT
mkdir "$out/doubles"

assemble_md() {
    local source=$1 output=$2
    shift 2
    "${md}as" -m68000 --register-prefix-optional -I "$work" "$@" "$source" -o "$work/md.o"
    "${md}ld" -e 0 -Ttext=0 "$work/md.o" -o "$work/md.elf"
    "${md}objcopy" -O binary -j .text "$work/md.elf" "$output"
}
assemble_sh() {
    local source=$1 output=$2 address=$3
    shift 3
    "${sh}as" -big --isa=sh2 "$@" "$source" -o "$work/sh.o"
    "${sh}ld" -EB -e "$address" -Ttext="$address" "$work/sh.o" -o "$work/sh.elf"
    "${sh}objcopy" -O binary -j .text "$work/sh.elf" "$output"
}

assemble_sh firmware/sh-boot.s "$out/doubles/sh-master.bin" 0
assemble_sh firmware/sh-boot.s "$out/doubles/sh-slave.bin" 0 --defsym SLAVE=1
assemble_md firmware/x32-vectors.s "$out/doubles/x32-vectors.bin"
assemble_md firmware/cd-sub.s "$work/cd-sub.bin"
assemble_md firmware/cd-main.s "$out/doubles/cd-bios.bin"
if [[ -z $mode ]]; then
    assemble_sh sh-payload.s "$work/sh-payload.bin" 0x06000000
    assemble_md sub.s "$work/sp.bin"
    assemble_md main.s "$work/ip.bin"
    assemble_md pcb-main.s "$work/pcb-ip.bin"
    assemble_sh firmware/pcb-sh.s "$out/doubles/pcb-master.bin" 0
    assemble_sh firmware/pcb-sh.s "$out/doubles/pcb-slave.bin" 0 --defsym SLAVE=1
    assemble_md main.s "$work/mode1-main.bin" --defsym MODE1=1
    assemble_md cart.s "$out/mode1.32x"
    python3 -B disc.py "$work" "$out"

    python3 -B check.py "$out"
fi

# Same firmware and track geometry as C2. Only the IP, SP and SH program vary.
assemble_sh sh-payload.s "$work/sh-payload.bin" 0x06000000 --defsym DIFFERENTIAL=1
variant() {
    local dir="$out/$1"
    shift
    mkdir "$dir"
    assemble_md sub.s "$work/sp.bin" "$@"
    assemble_md main.s "$work/ip.bin" --defsym DIFFERENTIAL=1 "$@"
    python3 -B disc.py "$work" "$dir" --pure-only
}
variant same
if [[ $mode == --same-only ]]; then
    # The fixture reader also requires all five inputs by name and digest.
    (cd "$out" && sha1sum --check --ignore-missing -) < SHA1SUMS
    exit 0
fi
variant blocked --defsym BLOCKED=1
variant hold --defsym VDP_HOLD=1
# Choose the command phase, then the first poll. The test checks the
# resulting edge against the timer on the 12.5 MHz Sub grid.
variant line --defsym LINE_PAD=285 --defsym PREFIX_NOPS=2
variant early --defsym LINE_PAD=47 --defsym PREFIX_NOPS=0 --defsym TIMER_PAD=45 --defsym POLL_NOPS=1
variant tie --defsym LINE_PAD=8 --defsym PREFIX_NOPS=1 --defsym TIMER_PAD=45 --defsym POLL_NOPS=1
variant late --defsym LINE_PAD=40 --defsym PREFIX_NOPS=4 --defsym TIMER_PAD=45 --defsym POLL_NOPS=1

(cd "$out" && sha1sum --check -) < SHA1SUMS
