#!/usr/bin/env bash
# SPDX-License-Identifier: MPL-2.0
set -euo pipefail

out=${1:?usage: build.sh OUTPUT.bin}
source_dir=$(dirname "$0")
scratch=$(mktemp -d "${TMPDIR:-/tmp}/a8-xex-loader.XXXXXXXX")
trap 'rm -rf "$scratch"' EXIT

ca65 -o "$scratch/loader.o" "$source_dir/loader.s"
ld65 -C "$source_dir/loader.cfg" -o "$out" "$scratch/loader.o"
