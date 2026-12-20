#!/usr/bin/env bash
# SPDX-License-Identifier: MPL-2.0
set -euo pipefail

out=${1:?usage: build.sh OUTPUT.bin}
sdk=${TOP_WLA_DX_SDK:-$HOME/.local/opt/top-wla-dx-a8880e7}
scratch_root=${TOP_SNES_IPL_SCRATCH:-$HOME/.cache/topemu-scratch}
mkdir -p "$scratch_root"
scratch=$(mktemp -d "$scratch_root/snes-ipl.XXXXXXXX")
trap 'rm -rf "$scratch"' EXIT

"$sdk/bin/wla-spc700" -o "$scratch/ipl.o" "$(dirname "$0")/ipl.s"
printf '[objects]\n%s\n' "$scratch/ipl.o" > "$scratch/link"
"$sdk/bin/wlalink" -b "$scratch/link" "$scratch/ipl.bin"
[[ $(wc -c < "$scratch/ipl.bin") -eq 64 ]]
cp "$scratch/ipl.bin" "$out"
