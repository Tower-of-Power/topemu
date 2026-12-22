#!/usr/bin/env bash
# SPDX-License-Identifier: MPL-2.0
set -euo pipefail

out=$(realpath -m "${1:?usage: build.sh OUTPUT.bin}")
src=$(realpath "$(dirname "$0")")
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT

ca65 -o "$scratch/monitor.o" "$src/monitor.s"
ld65 -C "$src/monitor.cfg" -o "$scratch/monitor.bin" "$scratch/monitor.o"
python3 "$src/check.py" "$scratch/monitor.bin"
(cd "$scratch" && sha256sum -c "$src/sha256")
cp "$scratch/monitor.bin" "$out"
