#!/usr/bin/env bash
# SPDX-License-Identifier: MPL-2.0
set -euo pipefail

out=$(realpath -m -- "${1:?usage: build.sh OUTPUT.bin}")
src=$(realpath "$(dirname "$0")")
sdk=${TOP_X32_SDK:-$HOME/.local/opt/top-x32-binutils-2.44}
export PATH="$sdk/bin:$PATH"
for tool in z80-elf-as z80-elf-ld; do
    if ! "$tool" --version | grep -Eq ' 2\.44$'; then
        echo "need $tool 2.44 (tools/build-x32-binutils.sh --z80)" >&2
        exit 1
    fi
done
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT

z80-elf-as -o "$scratch/diag.o" "$src/diag.s"
z80-elf-ld -Ttext=0 -e 0 --oformat=binary -o "$scratch/diag.bin" "$scratch/diag.o"
(cd "$scratch" && sha256sum -c "$src/sha256")
cp -- "$scratch/diag.bin" "$out"
