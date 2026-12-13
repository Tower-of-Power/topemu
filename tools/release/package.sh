#!/usr/bin/env bash
# SPDX-License-Identifier: MPL-2.0
# Package a release build of the desktop app.
# Usage: package.sh OS ARCH VERSION PATH_TO_TOPEMU_BINARY OUTPUT_DIR
#   OS is windows, macos or linux; ARCH is x86_64 or arm64.
set -euo pipefail

if [[ $# != 5 || ! -f $4 ]]; then
    echo "Usage: $0 OS ARCH VERSION PATH_TO_TOPEMU_BINARY OUTPUT_DIR" >&2
    exit 2
fi
os=$1 arch=$2 version=$3 binary=$4
mkdir -p -- "$5"
output_dir=$(cd -- "$5" && pwd)
script_dir=$(cd -- "$(dirname -- "$0")" && pwd)
cd -- "$script_dir/../.."
commit=$(git rev-parse HEAD)
name="TopEmu-$version-$os-$arch"
staging=$(mktemp -d)
trap 'rm -rf -- "$staging"' EXIT

readme() {
    sed -e "s/@VERSION@/$version/g" -e "s/@COMMIT@/$commit/g" \
        -e "s/@PLATFORM@/$os $arch/g" tools/release/README.txt > "$1"
}

case $os in
windows)
    mkdir -- "$staging/$name"
    cp -- "$binary" "$staging/$name/TopEmu.exe"
    cp -- LICENSE NOTICE "$staging/$name/"
    readme "$staging/$name/README.txt"
    # Windows runners have no zip; PowerShell ships everywhere.
    (cd -- "$staging/$name" && pwsh -NoProfile -Command \
        "Compress-Archive -Path * -DestinationPath '$(cygpath -w "$output_dir/$name.zip")' -Force")
    ;;
macos)
    tools/macos/bundle.sh "$binary" "$staging/TopEmu.app" "$version"
    cp -- LICENSE NOTICE "$staging/"
    readme "$staging/README.txt"
    (cd -- "$staging" && ditto -c -k --sequesterRsrc --keepParent "TopEmu.app" "$output_dir/$name.zip" \
        && zip -q "$output_dir/$name.zip" LICENSE NOTICE README.txt)
    ;;
linux)
    mkdir -- "$staging/$name"
    install -m 755 -- "$binary" "$staging/$name/topemu"
    install -m 644 -- assets/icon/topemu-256.png "$staging/$name/topemu.png"
    install -m 644 -- LICENSE NOTICE "$staging/$name/"
    readme "$staging/$name/README.txt"
    tar -C "$staging" -czf "$output_dir/$name.tar.gz" "$name"
    ;;
*)
    echo "Unknown OS: $os" >&2
    exit 2
    ;;
esac
ls -l -- "$output_dir"
