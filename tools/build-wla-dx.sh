#!/usr/bin/env bash
# SPDX-License-Identifier: MPL-2.0
# Build the pinned WLA-DX SPC700 tools (wla-spc700, wlalink) from source.
# They are build tools for testroms/snes, never linked into TopEmu.
# See testroms/README.md ("SNES (ca65 + wla-spc700)") for the pin and licence.
# Usage: tools/build-wla-dx.sh [prefix]
#   default prefix: ${TOP_SNES_WLA_DX:-$HOME/.local/opt/top-wla-dx-a8880e7}
# Scratch lives under ${TOP_SCRATCH:-$HOME/.cache/topemu-scratch}/wla-dx-build.*
# and is removed on exit.
set -euo pipefail

commit=a8880e7427b7ca5e58f1c780d9fce209dc8edc72
short=${commit:0:7}
archive=wla-dx-$commit.tar.gz
sha256=fdf5eedfcd61d2e8f67d96c0c69439efc3d82ce2a4d03063612c333515f81795
url=https://codeload.github.com/vhelin/wla-dx/tar.gz/$commit

prefix=${1:-${TOP_SNES_WLA_DX:-$HOME/.local/opt/top-wla-dx-$short}}
[[ $prefix == /* ]] || prefix=$PWD/$prefix
tools=(wla-spc700 wlalink)

installed() {
    local tool
    for tool in "${tools[@]}"; do
        [[ -x "$prefix/bin/$tool" ]] || return 1
    done
    [[ -f "$prefix/share/doc/wla-dx/PIN" ]] || return 1
    [[ $(<"$prefix/share/doc/wla-dx/PIN") == "$commit" ]]
}

if installed; then
    echo "WLA-DX $short already in $prefix"
    exit 0
fi

for need in cmake make cc curl tar sha256sum; do
    command -v "$need" >/dev/null || { echo "missing build requirement: $need" >&2; exit 1; }
done

scratch=${TOP_SCRATCH:-$HOME/.cache/topemu-scratch}
mkdir -p "$scratch"
work=$(mktemp -d "$scratch/wla-dx-build.XXXXXX")
trap 'rm -rf -- "$work"' EXIT
cd "$work"

curl --fail --location --retry 3 "$url" -o "$archive"
printf '%s  %s\n' "$sha256" "$archive" | sha256sum --strict --check
mkdir src
tar -xzf "$archive" -C src --strip-components=1

cmake -S src -B build -DCMAKE_BUILD_TYPE=Release >/dev/null
cmake --build build --target wla-spc700 wlalink --parallel "${WLA_DX_JOBS:-4}"

install -d "$prefix/bin" "$prefix/share/doc/wla-dx"
for tool in "${tools[@]}"; do
    install -m 755 "build/binaries/$tool" "$prefix/bin/$tool"
done
install -m 644 src/LICENSE "$prefix/share/doc/wla-dx/LICENSE"
printf '%s\n' "$commit" >"$prefix/share/doc/wla-dx/PIN"

installed
echo "WLA-DX $short installed in $prefix"
