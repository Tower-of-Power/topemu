#!/usr/bin/env bash
# SPDX-License-Identifier: MPL-2.0
# Usage: firmware/gb-gbs/build.sh OUTPUT
set -euo pipefail

out=${1:?usage: build.sh OUTPUT}
dir=$(cd "$(dirname "$0")" && pwd)
sdk=${TOP_RGBDS:-$HOME/.local/opt/top-rgbds-1.0.4}
if [[ -x "$sdk/bin/rgbasm" ]]; then
    export PATH="$sdk/bin:$PATH"
fi

for tool in rgbasm rgblink; do
    if [[ $("$tool" --version) != "$tool v1.0.4" ]]; then
        echo "error: $tool must be RGBDS 1.0.4" >&2
        exit 1
    fi
done

scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
rgbasm -Wall -Wextra -Werror -o "$scratch/player.o" "$dir/player.asm"
rgblink -x -p 0 -o "$scratch/player.bin" "$scratch/player.o"
[[ $(wc -c < "$scratch/player.bin") -eq 1024 ]]
cp "$scratch/player.bin" "$out"
