#!/usr/bin/env bash
# SPDX-License-Identifier: MPL-2.0
# Assembles the top-cortexm test programs (issue #1147) into raw instruction bytes.
#
#   build.sh            assemble into this directory and rewrite SHA256SUMS
#   build.sh --check    assemble into scratch and compare with SHA256SUMS
#
# Needs llvm-mc and llvm-objcopy (LLVM 23.1.5 produced the committed images). The programs
# are position independent: the test bus loads each image at 0x1000 and starts at its first
# byte. Scratch goes under ~/.cache/topemu-scratch and is removed on exit.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
scratch=${HOME}/.cache/topemu-scratch/core-build.$$
mkdir -p "$scratch"
trap 'rm -rf "$scratch"' EXIT

mode=write
out=$here
if [[ ${1:-} == --check ]]; then
    mode=check
    out=$scratch
fi

cd "$here"
for src in t0_*.s t1_*.s x_*.s; do
    name=${src%.s}
    case $name in
        t0_*) triple=thumbv6m-none-eabi; attr=() ;;
        t1_dp) triple=thumbv7m-none-eabi; attr=(-mattr=+dsp) ;;
        *) triple=thumbv7m-none-eabi; attr=() ;;
    esac
    llvm-mc -triple="$triple" "${attr[@]}" -filetype=obj -I "$here" "$src" -o "$scratch/$name.o"
    llvm-objcopy -O binary --only-section=.text "$scratch/$name.o" "$out/$name.thumb"
done

if [[ $mode == write ]]; then
    sha256sum ./*.thumb | sed 's| \./| |' > SHA256SUMS
    echo "wrote $(wc -l < SHA256SUMS) images and SHA256SUMS"
else
    (cd "$scratch" && sha256sum -c "$here/SHA256SUMS")
fi
