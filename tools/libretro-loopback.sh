#!/usr/bin/env bash
# SPDX-License-Identifier: MPL-2.0
# F6a and F6b, frontend plan §3.4 L1. No graphical frontend or external content.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"

scratch=$(mktemp -d "${TMPDIR:-/tmp}/top-libretro-loopback.XXXXXX")
trap 'rm -rf "$scratch"' EXIT
# Keep the synthetic-profile build out of the shipping library's target dir.
export CARGO_TARGET_DIR="$scratch/target"
case $(uname -s) in
    Linux) suffix=so; link=-shared ;;
    Darwin) suffix=dylib; link=-dynamiclib ;;
    *) echo "L1 supports Linux and macOS hosts." >&2; exit 1 ;;
esac
export TOP_F6A_CORE="$CARGO_TARGET_DIR/release/libtop_libretro.$suffix"
export TOP_F6A_LOG="$scratch/loopback-log.$suffix"
read -r -a cc <<< "${CC:-cc}"
"${cc[@]}" -std=c11 -Wall -Wextra -Werror -fPIC "$link" \
    crates/top-libretro-host/tests/loopback_log.c -o "$TOP_F6A_LOG"
cargo build --locked --release -p top-libretro --features loopback
test -f "$TOP_F6A_CORE"
test -f "$CARGO_TARGET_DIR/release/libtop_libretro.a"
# Item 7 loads a second image of the same library: one copy per path.
export TOP_F6B_CORE_COPY="$scratch/libtop_libretro_copy.$suffix"
cp "$TOP_F6A_CORE" "$TOP_F6B_CORE_COPY"
export TOP_NES_CORE="$scratch/tower_nes_libretro.$suffix"
cargo build --locked --release -p top-libretro --features loopback,tower-nes
mv "$TOP_F6A_CORE" "$TOP_NES_CORE"
cp "$TOP_F6B_CORE_COPY" "$TOP_F6A_CORE"
cargo test --locked --release -p top-libretro-host --features loopback --test loopback
