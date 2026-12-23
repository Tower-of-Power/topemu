#!/usr/bin/env bash
# SPDX-License-Identifier: MPL-2.0
# Build the pinned RGBDS 1.0.4 (rgbasm, rgblink, rgbfix, rgbgfx) from source.
# It is a build tool for testroms/gb and firmware/gb-boot, never linked into
# TopEmu. See docs/tools/RGBDS.md for the pin and the licence.
# Usage: tools/build-rgbds.sh [prefix]
#   default prefix: ${TOP_GB_RGBDS:-$HOME/.local/opt/top-rgbds-1.0.4}
# Scratch lives under ${TOP_SCRATCH:-$HOME/.cache/topemu-scratch}/rgbds-build
# and is removed on exit.
set -euo pipefail

version=1.0.4
tag=v$version
commit=f7b8207322aa9e3714ef0d98d01989f320103026
archive=rgbds-source.tar.gz
sha256=17a92be6ef6b3c15b90ef01808359d981c5399b19d7ba17aa36e676aa0911e04
url=https://github.com/gbdev/rgbds/releases/download/$tag/$archive

prefix=${1:-${TOP_GB_RGBDS:-$HOME/.local/opt/top-rgbds-$version}}
[[ $prefix == /* ]] || prefix=$PWD/$prefix
tools=(rgbasm rgblink rgbfix rgbgfx)

installed() {
    local tool
    for tool in "${tools[@]}"; do
        [[ -x "$prefix/bin/$tool" ]] || return 1
    done
    # The version banner is "rgbasm v1.0.4"; any other build is replaced.
    [[ $("$prefix/bin/rgbasm" --version) == "rgbasm $tag" ]]
}

if installed; then
    echo "RGBDS $version already in $prefix"
    exit 0
fi

for need in cmake make c++ bison flex pkg-config curl tar sha256sum; do
    command -v "$need" >/dev/null || { echo "missing build requirement: $need" >&2; exit 1; }
done
pkg-config --exists libpng || { echo "missing build requirement: libpng development files" >&2; exit 1; }

scratch=${TOP_SCRATCH:-$HOME/.cache/topemu-scratch}
mkdir -p "$scratch"
work=$(mktemp -d "$scratch/rgbds-build.XXXXXX")
trap 'rm -rf -- "$work"' EXIT
cd "$work"

curl --fail --location --retry 3 "$url" -o "$archive"
printf '%s  %s\n' "$sha256" "$archive" | sha256sum --check
mkdir src
tar -xf "$archive" -C src --strip-components=1

cmake -S src -B build -DCMAKE_BUILD_TYPE=Release \
    -DCMAKE_INSTALL_PREFIX="$prefix" -DSANITIZERS=OFF >/dev/null
cmake --build build --parallel "${RGBDS_JOBS:-4}"
cmake --install build

install -Dm644 src/LICENSE "$prefix/share/doc/rgbds/LICENSE"
printf '%s\n' "$tag" "$commit" >"$prefix/share/doc/rgbds/PIN"
installed
echo "RGBDS $version installed in $prefix"
