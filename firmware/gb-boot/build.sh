#!/usr/bin/env bash
# SPDX-License-Identifier: MPL-2.0
# Build project-owned open Game Boy boot ROM images with pinned RGBDS 1.0.4.
#
# Usage:
#   firmware/gb-boot/build.sh dmg OUTPUT.bin
#   firmware/gb-boot/build.sh mgb OUTPUT.bin
#   firmware/gb-boot/build.sh all OUTPUT_DIR
set -euo pipefail

role=${1:?usage: build.sh <dmg|mgb|all> <OUTPUT.bin|OUTPUT_DIR>}
out=${2:?usage: build.sh <dmg|mgb|all> <OUTPUT.bin|OUTPUT_DIR>}

dir=$(cd "$(dirname "$0")" && pwd)
sdk=${TOP_RGBDS:-$HOME/.local/opt/top-rgbds-1.0.4}
if [[ -x "$sdk/bin/rgbasm" ]]; then
    export PATH="$sdk/bin:$PATH"
fi

scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT

build_one() {
    local target=$1
    local dest=$2
    rgbasm -I "$dir" -o "$scratch/$target.o" "$dir/$target.asm"
    rgblink -x -o "$scratch/$target.bin" "$scratch/$target.o"
    [[ $(wc -c < "$scratch/$target.bin") -eq 256 ]]
    cp "$scratch/$target.bin" "$dest"
}

case "$role" in
    dmg|mgb)
        build_one "$role" "$out"
        ;;
    all)
        mkdir -p "$out"
        build_one dmg "$out/dmg.bin"
        build_one mgb "$out/mgb.bin"
        ;;
    *)
        echo "error: unknown role '$role' (expected dmg, mgb, or all)" >&2
        exit 2
        ;;
esac
