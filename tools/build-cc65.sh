#!/usr/bin/env bash
# SPDX-License-Identifier: MPL-2.0
# Install the pinned cc65 tools and Lynx/PCE target files. See docs/tools/CC65-LYNX.md.
set -euo pipefail

commit=555282497c3ecf8b313d87d5973093af19c35bd5
short=${commit:0:7}
archive=cc65-$commit.tar.gz
sha256=62c77f00ef4141153a0ddecef06ca086c11c68f14d022beadeaf353d1d833ff1
url=https://codeload.github.com/cc65/cc65/tar.gz/$commit
prefix=${1:-${TOP_LYNX_CC65:-$HOME/.local/opt/top-cc65-$short}}
[[ $prefix == /* ]] || prefix=$PWD/$prefix
data=$prefix/share/cc65

for need in gcc ar make curl tar sha256sum; do
    command -v "$need" >/dev/null || { echo "Missing build requirement: $need" >&2; exit 1; }
done

work=$(mktemp -d "${TMPDIR:-/tmp}/top-cc65.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT
cd "$work"

curl --fail --location --retry 3 "$url" -o "$archive"
printf '%s  %s\n' "$sha256" "$archive" | sha256sum --strict --check
mkdir src
tar -xzf "$archive" -C src --strip-components=1

# Keep cc65's built-in search paths independent of the temporary source tree.
make -s -C src/src -j "${CC65_JOBS:-4}" PREFIX=/usr/local \
    "BUILD_ID=Git $short" ar65 ca65 cc65 ld65
make -s -C src/libsrc -j "${CC65_JOBS:-4}" TARGET=lynx QUIET=1 lynx
make -s -C src/libsrc -j "${CC65_JOBS:-4}" TARGET=pce QUIET=1 pce

install -d "$prefix/bin" "$data/lib" "$data/cfg" "$prefix/share/doc/cc65"
install -m 755 src/bin/{ar65,ca65,cc65,ld65} "$prefix/bin/"
cp -R src/asminc src/include "$data/"
install -m 644 src/cfg/lynx*.cfg src/cfg/pce*.cfg "$data/cfg/"
install -m 644 src/lib/{lynx,pce}.lib "$data/lib/"
install -m 644 src/LICENSE "$prefix/share/doc/cc65/LICENSE"
printf '%s\n' "$commit" > "$prefix/share/doc/cc65/PIN"

for tool in cc65 ca65 ld65; do
    "$prefix/bin/$tool" --version
done
