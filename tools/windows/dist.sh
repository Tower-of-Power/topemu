#!/usr/bin/env bash
# SPDX-License-Identifier: MPL-2.0
# Build a Windows x86-64 ZIP on Linux using MinGW-w64 and the pinned Rust toolchain.
# Requires cmake, zip and `rustup target add x86_64-pc-windows-gnu`.
# Usage: dist.sh OUTPUT_DIR VERSION
set -euo pipefail

if [[ $# != 2 || -z $1 || ! $2 =~ ^[0-9][0-9A-Za-z.+-]*$ ]]; then
    echo "Usage: $0 OUTPUT_DIR VERSION" >&2
    exit 2
fi

output_dir=$1
[[ $output_dir == /* ]] || output_dir=$PWD/$output_dir
version=$2
script_dir=$(cd -- "$(dirname -- "$0")" && pwd)
if [[ -n ${CARGO_TARGET_DIR:-} && $CARGO_TARGET_DIR != /* ]]; then
    CARGO_TARGET_DIR=$PWD/$CARGO_TARGET_DIR
fi
cd -- "$script_dir/../.."

workspace_version=$(awk -F '"' '
    /^\[workspace\.package\]$/ { package = 1; next }
    /^\[/ { package = 0 }
    package && /^version[[:space:]]*=/ { print $2; exit }
' Cargo.toml)
if [[ $version != "$workspace_version" ]]; then
    printf 'Version must match Cargo.toml (%s).\n' "$workspace_version" >&2
    exit 2
fi

commit=$(git rev-parse HEAD)
target=x86_64-pc-windows-gnu
archive="TopEmu-$version-windows-x86_64.zip"
staging=$(mktemp -d "${TMPDIR:-/tmp}/top-windows.XXXXXX")
trap 'rm -rf -- "$staging"' EXIT
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-${XDG_CACHE_HOME:-$HOME/.cache}/tower-windows-target}

# cmake-rs selects CMAKE_SYSTEM_NAME=Windows from Cargo's target. SDL and
# the other native dependencies use these target-specific MinGW tools.
export CC_x86_64_pc_windows_gnu=x86_64-w64-mingw32-gcc
export CXX_x86_64_pc_windows_gnu=x86_64-w64-mingw32-g++
export AR_x86_64_pc_windows_gnu=x86_64-w64-mingw32-ar
export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=$CC_x86_64_pc_windows_gnu
export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUSTFLAGS='-C link-arg=-static'
cargo build --locked --release --target "$target" -p top-app --bin topemu

install -m 755 -- "$CARGO_TARGET_DIR/$target/release/topemu.exe" "$staging/TopEmu.exe"
install -m 644 -- LICENSE NOTICE "$staging"
sed -e "s/@VERSION@/$version/g" -e "s/@COMMIT@/$commit/g" \
    "$script_dir/README.txt" > "$staging/README.txt"
(cd -- "$staging" && zip -q "$archive" 'TopEmu.exe' LICENSE NOTICE README.txt)
mkdir -p -- "$output_dir"
mv -f -- "$staging/$archive" "$output_dir/$archive"
printf 'Built %s\n' "$output_dir/$archive"
