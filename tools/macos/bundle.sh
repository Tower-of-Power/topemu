#!/usr/bin/env bash
# SPDX-License-Identifier: MPL-2.0
# Build a signed (ad hoc) TopEmu.app from a release `topemu` binary.
# Usage: bundle.sh PATH_TO_TOPEMU_BINARY BUNDLE.app VERSION
# The bundle is assembled next to the target and moved into place, replacing
# an existing copy. Quit the app before running this.
set -euo pipefail

if [[ $# != 3 || ! -f $1 || $2 != *.app || -z $3 ]]; then
    echo "Usage: $0 PATH_TO_TOPEMU_BINARY BUNDLE.app VERSION" >&2
    exit 2
fi

if [[ $(uname -s) != Darwin ]]; then
    echo "Build the application bundle on macOS." >&2
    exit 1
fi

script_dir=$(cd -- "$(dirname -- "$0")" && pwd)
bundle=$2
version=$3
parent=$(dirname -- "$bundle")
mkdir -p -- "$parent"
staging=$(mktemp -d "$parent/.top-bundle.XXXXXX")
trap 'rm -rf -- "$staging"' EXIT
app="$staging/$(basename -- "$bundle")"

mkdir -p -- "$app/Contents/MacOS" "$app/Contents/Resources"
install -m 644 -- "$script_dir/../../assets/icon/topemu.icns" "$app/Contents/Resources/topemu.icns"
install -m 755 -- "$1" "$app/Contents/MacOS/topemu"
install -m 644 -- "$script_dir/Info.plist" "$app/Contents/Info.plist"
plutil -insert CFBundleShortVersionString -string "$version" -- "$app/Contents/Info.plist"
plutil -insert CFBundleVersion -string "$version" -- "$app/Contents/Info.plist"
plutil -lint -- "$app/Contents/Info.plist"
codesign --force --sign - -- "$app"
codesign --verify --strict -- "$app"

rm -rf -- "$bundle"
mv -- "$app" "$bundle"
printf 'Built %s (%s)\n' "$bundle" "$version"
