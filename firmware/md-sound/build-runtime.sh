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
out=$(abs_path "${1:?usage: build-runtime.sh OUTPUT_DIR}")
src=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd -P)
sdk=${TOP_X32_SDK:-$HOME/.local/opt/top-x32-binutils-2.44}
export PATH="$sdk/bin:$PATH"
for tool in z80-elf-as z80-elf-ld m68k-elf-as m68k-elf-ld sh-elf-as sh-elf-objcopy; do
    if ! "$tool" --version | grep -Eq ' 2\.44$'; then
        echo "need $tool 2.44 (tools/build-x32-binutils.sh --z80)" >&2
        exit 1
    fi
done

mkdir -p "$out"
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
cd "$scratch"
m68k-elf-as -m68000 -o shell.o "$src/shell.s"
m68k-elf-ld -Ttext=0 -e 0 --oformat=binary -o "$out/shell.bin" shell.o
m68k-elf-as -m68000 --defsym MODE1=1 -o shell.o "$src/shell.s"
m68k-elf-ld -Ttext=0 -e 0 --oformat=binary -o "$out/mode1-shell.bin" shell.o
m68k-elf-as -m68000 -o mode1-sub.o "$src/mode1-sub.s"
m68k-elf-ld -Ttext=0 -e 0 --oformat=binary -o "$out/mode1-sub.bin" mode1-sub.o
m68k-elf-as -m68000 -o pwm-host.o "$src/32x/pwm-host.s"
m68k-elf-ld -Ttext=0 -e 0 --oformat=binary -o "$out/pwm-host.bin" pwm-host.o
sh-elf-as --big --isa=sh2 -o pwm-player.o "$src/32x/pwm-player.s"
sh-elf-objcopy -j .text -O binary pwm-player.o "$out/pwm-player.bin"
for mode in plain dac; do
    dac=0
    if [[ $mode == dac ]]; then dac=1; fi
    z80-elf-as --defsym EXPORT=1 --defsym DAC="$dac" --defsym STREAM=0x8000 -o player.o "$src/player.s"
    z80-elf-ld -Ttext=0 -e 0 --oformat=binary -o "$out/player-$mode.bin" player.o
done
cd "$out"
sha256sum -c "$src/runtime.sha256"
bash "$src/../sms-sound/build-runtime.sh" "$out"
bash "$src/../ngcd-sound/build-runtime.sh" "$out"
