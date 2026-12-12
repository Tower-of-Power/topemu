#!/usr/bin/env bash
# SPDX-License-Identifier: MPL-2.0
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"

sdk=${TOP_X32_SDK:-$HOME/.local/opt/top-x32-binutils-2.44}
export SDL_VIDEO_DRIVER=dummy SDL_AUDIO_DRIVER=dummy
export TOP_MF1_FIXTURE
TOP_MF1_FIXTURE=$(mktemp -d "${TMPDIR:-/tmp}/top-mf1.XXXXXX")
trap 'rm -rf "$TOP_MF1_FIXTURE"' EXIT
make -C testroms CROSS="$sdk/bin/m68k-elf-" OUT="$TOP_MF1_FIXTURE" \
    "$TOP_MF1_FIXTURE/frontend.bin" "$TOP_MF1_FIXTURE/frontend.elf" "$TOP_MF1_FIXTURE/frontend-sweep.bin"
cargo test --locked -p top-app --test mf1 mf1 -- --exact --ignored --nocapture
cargo test --locked -p compat-sweep --test cli mf1 -- --exact --ignored
