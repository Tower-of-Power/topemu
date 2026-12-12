#!/usr/bin/env bash
# SPDX-License-Identifier: MPL-2.0
# Build the pinned GNU Binutils 2.44 for m68k-elf and sh-elf into a prefix.
# testroms/x32/build.sh needs exactly this version for both prefixes.
# Usage: tools/build-x32-binutils.sh [prefix]
#   default prefix: ${TOP_X32_SDK:-$HOME/.local/opt/top-x32-binutils-2.44}
set -euo pipefail
prefix=$(realpath -m "${1:-${TOP_X32_SDK:-$HOME/.local/opt/top-x32-binutils-2.44}}")
if [[ -x "$prefix/bin/sh-elf-as" && -x "$prefix/bin/m68k-elf-as" ]]; then
    echo "binutils 2.44 already in $prefix"
    exit 0
fi
work=$(mktemp -d "${TMPDIR:-/tmp}/top-binutils.XXXXXX")
trap 'rm -rf "$work"' EXIT
cd "$work"
curl --fail --location --retry 3 https://ftp.gnu.org/gnu/binutils/binutils-2.44.tar.xz -o binutils.tar.xz
echo 'ce2017e059d63e67ddb9240e9d4ec49c2893605035cd60e92ad53177f4377237  binutils.tar.xz' | sha256sum -c -
tar -xf binutils.tar.xz
for arch in m68k sh; do
    mkdir "$arch-build"
    (cd "$arch-build" && ../binutils-2.44/configure --target="$arch-elf" --prefix="$prefix" \
        --disable-nls --disable-gdb --disable-gprofng --disable-werror >/dev/null \
        && make -j"$(nproc)" all-gas all-ld all-binutils >/dev/null \
        && make install-gas install-ld install-binutils >/dev/null)
    rm -rf "$arch-build"
done
echo "binutils 2.44 installed in $prefix"
