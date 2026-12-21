#!/usr/bin/env bash
# SPDX-License-Identifier: MPL-2.0
set -euo pipefail

if [[ $# != 1 ]]; then
    echo "Usage: V810_GCC=/path/to/install $0 OUTPUT_DIR" >&2
    exit 2
fi
: "${V810_GCC:?Set V810_GCC to the pinned GNU toolchain prefix}"

tools="$(cd -- "$V810_GCC/bin" && pwd -P)"
source_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)"
mkdir -p -- "$1"
out="$(cd -- "$1" && pwd -P)"
work="$(mktemp -d "$out/.pcfx-build.XXXXXXXX")"
trap 'rm -rf -- "$work"' EXIT

cd -- "$source_dir"
"$tools/v810-as" -mv810 --gdwarf-2 --debug-prefix-map="$source_dir"=testroms/pcfx \
    -o "$work/mailbox.o" mailbox.s
"$tools/v810-ld" -T mailbox.ld -o "$work/mailbox.elf" "$work/mailbox.o"
"$tools/v810-objcopy" -O binary --gap-fill=0 "$work/mailbox.elf" "$work/mailbox.bin"

if [[ $(wc -c < "$work/mailbox.bin") -ne 1048576 ]]; then
    echo "mailbox.bin does not fill the 1 MiB PC-FX boot ROM window" >&2
    exit 1
fi

mv -- "$work/mailbox.elf" "$work/mailbox.bin" "$out/"
