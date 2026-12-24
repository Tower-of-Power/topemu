#!/usr/bin/env bash
# SPDX-License-Identifier: MPL-2.0
# Build the pinned GNU Binutils 2.44 for m68k-elf and sh-elf, optionally z80-elf.
# testroms/x32/build.sh needs exactly this version for both prefixes.
# Usage: tools/build-x32-binutils.sh [--z80] [prefix]
#   default prefix: ${TOP_X32_SDK:-$HOME/.local/opt/top-x32-binutils-2.44}
set -euo pipefail
targets=(m68k sh)
if [[ ${1:-} == --z80 ]]; then
    targets+=(z80)
    shift
fi
prefix=${1:-${TOP_X32_SDK:-$HOME/.local/opt/top-x32-binutils-2.44}}
[[ $prefix == /* ]] || prefix=$PWD/$prefix
missing=()
for arch in "${targets[@]}"; do
    if [[ ! -x "$prefix/bin/$arch-elf-as" || ! -x "$prefix/bin/$arch-elf-ld" || ! -x "$prefix/bin/$arch-elf-objcopy" ]]; then
        missing+=("$arch")
    fi
done
if (( ! ${#missing[@]} )); then
    echo "binutils 2.44 already in $prefix"
    exit 0
fi
# macOS ships shasum instead.
command -v sha256sum >/dev/null || sha256sum() { shasum -a 256 "$@"; }
work=$(mktemp -d "${TMPDIR:-/tmp}/top-binutils.XXXXXX")
trap 'rm -rf "$work"' EXIT
cd "$work"
curl --fail --location --retry 3 https://ftp.gnu.org/gnu/binutils/binutils-2.44.tar.xz -o binutils.tar.xz
echo 'ce2017e059d63e67ddb9240e9d4ec49c2893605035cd60e92ad53177f4377237  binutils.tar.xz' | sha256sum -c -
tar -xf binutils.tar.xz
# The zlib in the tarball does not compile with the macOS SDK. The system's zlib
# and its headers are needed instead.
for arch in "${missing[@]}"; do
    mkdir "$arch-build"
    (cd "$arch-build" && ../binutils-2.44/configure --target="$arch-elf" --prefix="$prefix" \
        --disable-nls --disable-gdb --disable-gprofng --disable-werror \
        --with-system-zlib >/dev/null \
        && make -j"$(getconf _NPROCESSORS_ONLN)" all-gas all-ld all-binutils >/dev/null \
        && make install-gas install-ld install-binutils >/dev/null)
    rm -rf "$arch-build"
done
echo "binutils 2.44 installed in $prefix"
