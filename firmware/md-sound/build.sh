#!/usr/bin/env bash
# SPDX-License-Identifier: MPL-2.0
set -euo pipefail
# macOS ships shasum instead.
command -v sha256sum >/dev/null || sha256sum() { shasum -a 256 "$@"; }
abs_path() (
    [ -n "$1" ] || return 1
    p=$1; tail=
    while [ ! -d "$p" ]; do
        [ "$p" = / ] && break
        b=$(basename -- "$p"); [ "$b" = . ] || tail="/$b$tail"
        p=$(dirname -- "$p")
    done
    p=$(CDPATH= cd -- "$p" && pwd -P); [ "$p" = / ] && p=
    printf '%s%s\n' "$p" "$tail"
)
out=$(abs_path "${1:?usage: build.sh OUTPUT_DIR}")
src=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd -P)
sdk=${TOP_X32_SDK:-$HOME/.local/opt/top-x32-binutils-2.44}
export PATH="$sdk/bin:$PATH"
for tool in z80-elf-as z80-elf-ld m68k-elf-as m68k-elf-ld; do
    if ! "$tool" --version | grep -Eq ' 2\.44$'; then
        echo "need $tool 2.44 (tools/build-x32-binutils.sh --z80)" >&2
        exit 1
    fi
done
mkdir -p "$out"
scratch=$(mktemp -d "$out/build.XXXXXX")
trap 'rm -rf "$scratch"' EXIT
cd "$scratch"
for case in tone dense dac bank plain-bank; do
    start=0x8000
    dac=0
    if [[ $case == dac || $case == bank ]]; then dac=1; fi
    if [[ $case == plain-bank ]]; then start=0xff06; fi
    if [[ $case == bank ]]; then start=0xfeff; fi
    z80-elf-as --defsym DAC="$dac" --defsym STREAM="$start" -o player.o "$src/player.s"
    z80-elf-ld -Ttext=0 -e 0 --oformat=binary -o player.bin player.o
    [[ $(wc -c <player.bin) -le 8176 ]]
    for load in 0 1; do
        m68k-elf-as -m68000 --defsym LOAD="$load" -o cart.o "$src/cart.s"
        m68k-elf-ld -Ttext=0 -e 0 --oformat=binary -o cart.bin cart.o
        python3 "$src/fixtures.py" "$case" "$start"
        for region in ntsc pal; do
            mv "$region.bin" "$out/$case-$region-$load.bin"
        done
    done
done
cd "$out"
sha256sum -c "$src/sha256"
