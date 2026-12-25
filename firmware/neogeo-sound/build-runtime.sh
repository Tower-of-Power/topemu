#!/usr/bin/env bash
# SPDX-License-Identifier: 0BSD
# Assemble the TopSound Neo Geo cartridge runtime (68000 P + Z80 M1) using
# the pinned ngdevkit toolchain (see testroms/neogeo/README.md).
# usage: build-runtime.sh OUTPUT_DIR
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
pin=5479fbf10bfb
cache=${TOPEMU_NGDEVKIT_CACHE:-$HOME/.cache/topemu/ngdevkit}
toolchain=${NGDEVKIT_TOOLCHAIN:-$cache/ngdevkit-toolchain-$pin}

m68k="$toolchain/bin/m68k-neogeo-elf-"
sdas="$toolchain/bin/z80-neogeo-ihx-sdasz80"
sdld="$toolchain/bin/z80-neogeo-ihx-sdld"

for tool in "${m68k}as" "${m68k}ld" "${m68k}objcopy" "$sdas" "$sdld"; do
    if [[ ! -x "$tool" ]]; then
        echo "need pinned ngdevkit toolchain at $toolchain (run tools/build-ngdevkit-toolchain.sh)" >&2
        exit 1
    fi
done

mkdir -p "$out"
scratch=$(mktemp -d "${out}/.build.XXXXXX")
trap 'rm -rf "$scratch"' EXIT

"${m68k}as" -m68000 --register-prefix-optional -o "$scratch/cart.o" "$src/cart.s"
"${m68k}ld" -Ttext=0 -e start -o "$scratch/cart.elf" "$scratch/cart.o"
"${m68k}objcopy" -O binary -j .text "$scratch/cart.elf" "$out/neogeo-cart.bin"

cp "$src/player.s" "$scratch/player.s"
(cd "$scratch" && "$sdas" -los player.s && "$sdld" -i player.ihx player.rel)
"${m68k}objcopy" -I ihex -O binary "$scratch/player.ihx" "$out/neogeo-player.bin"

if [[ -f "$src/runtime.sha256" ]]; then
    (cd "$out" && sha256sum -c "$src/runtime.sha256")
fi
