#!/usr/bin/env bash
# SPDX-License-Identifier: MPL-2.0
# Usage: tools/test-compressed-dwarf.sh [<folder>]
# With a folder, only assemble the fixtures there: the pull request checks run
# the test from a build they already have.
set -euo pipefail
export TOP_DWARF_FIXTURES
if (($#)); then
    mkdir -p "$1"
    TOP_DWARF_FIXTURES=$(cd "$1" && pwd)
else
    TOP_DWARF_FIXTURES=$(mktemp -d)
    trap 'rm -rf "$TOP_DWARF_FIXTURES"' EXIT
fi
(
    cd "$TOP_DWARF_FIXTURES"
    # Distinct source lines make .debug_line large enough for objcopy to compress.
    {
        echo '.text'
        echo '.global entry'
        echo 'entry:'
        for ((i=0; i<128; ++i)); do echo '    nop'; done
        echo '    rts'
    } > entry.s
    m68k-elf-as --gdwarf-4 -o entry.o entry.s
    m68k-elf-ld -e entry -Ttext=0x200 -o plain entry.o
    for fmt in zlib zlib-gnu; do
        m68k-elf-objcopy --compress-debug-sections="$fmt" plain "$fmt"
    done
)
(($#)) || cargo test --locked -p top-probe --test symbols compressed_dwarf_preserves_symtab -- --ignored --exact
