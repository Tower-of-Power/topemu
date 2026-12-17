#!/usr/bin/env bash
# SPDX-License-Identifier: MPL-2.0
set -euo pipefail
src=$(cd "$(dirname "$0")" && pwd)
out=${1:?pass a private output directory}
mkdir -p "$out"
out=$(cd "$out" && pwd)
cd "$out"
prefix=${TOP_X32_SDK:-$HOME/.local/opt/top-x32-binutils-2.44}/bin/m68k-elf
version=$("$prefix-as" --version)
[[ ${version%%$'\n'*} == *" 2.44" ]]
for cpu in sub main word-sub word-main drive-sub drive-main pad-sub pad-main palette-main active-sub active-main; do
    "$prefix-as" -m68000 -o "$cpu.o" "$src/$cpu.s"
    "$prefix-ld" -e 0 -Ttext=0 --oformat=binary -o "$cpu.bin" "$cpu.o"
done
sha256sum -c "$src/SHA256SUMS"
python3 "$src/disc.py" "$out/disc"
(cd "$out/disc" && sha256sum -c "$src/disc.sha256")
python3 "$src/check-disc.py" "$out/disc"
cp "$src/bench.cue.in" "$out/disc/bench.cue"
