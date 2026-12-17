#!/usr/bin/env bash
# SPDX-License-Identifier: MPL-2.0
# Build the pinned Macro Assembler AS and P2BIN for the NGP test fixtures.
set -euo pipefail

cache="$HOME/.cache/topemu/ngp"
destination="$cache/asl-1.42-bld318"
archive=asl-current-142-bld318.tar.gz
sha256=03fe06a69926d6b6bf629022c05202d92d15481d6a505d99153162c0b395573c
if [[ -x "$destination/asl" && -x "$destination/p2bin" ]]; then
    exit 0
fi

mkdir -p "$cache"
work=$(mktemp -d "$cache/.asl-build.XXXXXX")
trap 'rm -rf -- "$work"' EXIT
cd "$work"
curl --fail --location --retry 3 \
    "http://john.ccac.rwth-aachen.de:8000/ftp/as/source/c_version/$archive" -o "$archive"
printf '%s  %s\n' "$sha256" "$archive" | sha256sum --check
tar -xf "$archive"

cd asl-current
cp Makefile.def-samples/Makefile.def-unknown-linux Makefile.def
make -j "${ASL_JOBS:-4}" asl p2bin
install -Dm755 asl "$work/bin/asl"
install -Dm755 p2bin "$work/bin/p2bin"
install -Dm644 COPYING "$work/bin/COPYING"
# Publish only a complete installation. A concurrent build may win the rename.
if ! mv -T "$work/bin" "$destination"; then
    test -x "$destination/asl" && test -x "$destination/p2bin"
fi
