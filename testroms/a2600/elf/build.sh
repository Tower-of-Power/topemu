#!/usr/bin/env bash
# SPDX-License-Identifier: MPL-2.0
# Assembles the ELF cartridge fixtures (issue #425) into relocatable Arm objects (*.eo) and the
# console-side routine into raw bytes (overblank.ovb), then rewrites SHA256SUMS.
#
#   build.sh            assemble here and rewrite SHA256SUMS
#   build.sh --check    assemble into scratch and compare with SHA256SUMS
#
# Needs llvm-mc (LLVM 23.1.5 produced the committed objects), ca65 and ld65 (cc65 V2.19). The
# objects are partially linked ET_REL files exactly as a compiler produces them; the tests read
# the committed files, so they need no toolchain. Scratch goes under ~/.cache/topemu-scratch
# and is removed on exit.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
scratch=${HOME}/.cache/topemu-scratch/elf-build.$$
mkdir -p "$scratch"
trap 'rm -rf "$scratch"' EXIT

mode=write
out=$here
if [[ ${1:-} == --check ]]; then
    mode=check
    out=$scratch
fi

cd "$here"
for src in *.s; do
    name=${src%.s}
    [[ $name == overblank ]] && continue
    case $name in
        *_t1) triple=thumbv7m-none-eabi ;;
        *) triple=thumbv6m-none-eabi ;;
    esac
    llvm-mc -triple="$triple" -filetype=obj "$src" -o "$out/$name.eo"
done
ca65 -o "$scratch/overblank.o" overblank.s
ld65 -C overblank.cfg -o "$out/overblank.ovb" "$scratch/overblank.o"

if [[ $mode == write ]]; then
    sha256sum ./*.eo ./overblank.ovb | sed 's| \./| |' > SHA256SUMS
    echo "wrote $(wc -l < SHA256SUMS) images and SHA256SUMS"
else
    (cd "$scratch" && sha256sum -c "$here/SHA256SUMS")
fi
