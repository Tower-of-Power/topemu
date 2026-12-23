#!/usr/bin/env bash
# SPDX-License-Identifier: MPL-2.0
# Build the pinned GNU Binutils 2.44 for arm-none-eabi, used by the Game Boy
# Advance test fixtures and project firmware. No C compiler for the target is
# built or needed.
#
# Usage: tools/build-gba-binutils.sh
#   cache and install root: ${TOPEMU_GBA_CACHE:-$HOME/.cache/topemu/gba}
#   install prefix:         $cache/binutils-2.44
#   parallel jobs:          ${TOPEMU_GBA_JOBS:-nproc}
set -euo pipefail

version=2.44
sha256=ce2017e059d63e67ddb9240e9d4ec49c2893605035cd60e92ad53177f4377237

cache=${TOPEMU_GBA_CACHE:-$HOME/.cache/topemu/gba}
[[ $cache == /* ]] || cache=$PWD/$cache
prefix="$cache/binutils-$version"
tools=(as ld objcopy objdump nm)
missing=0
for tool in "${tools[@]}"; do
    [[ -x "$prefix/bin/arm-none-eabi-$tool" ]] || missing=1
done
if (( ! missing )); then
    echo "binutils $version already in $prefix"
    exit 0
fi

mkdir -p "$cache"
work=$(mktemp -d "$cache/.build.XXXXXX")
trap 'rm -rf -- "$work"' EXIT
cd "$work"
curl --fail --location --retry 3 \
    "https://ftp.gnu.org/gnu/binutils/binutils-$version.tar.xz" -o binutils.tar.xz
printf '%s  binutils.tar.xz\n' "$sha256" | sha256sum --check --quiet
tar -xf binutils.tar.xz
mkdir build
cd build
"../binutils-$version/configure" --target=arm-none-eabi --prefix="$prefix" \
    --disable-nls --disable-gdb --disable-gprofng --disable-werror >/dev/null
make -j"${TOPEMU_GBA_JOBS:-$(nproc)}" all-gas all-ld all-binutils MAKEINFO=true >/dev/null
make install-gas install-ld install-binutils MAKEINFO=true >/dev/null
echo "binutils $version installed in $prefix"
