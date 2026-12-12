#!/usr/bin/env bash
# SPDX-License-Identifier: MPL-2.0
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"

if (($# > 1)); then
    echo "usage: tools/shader-corpus.sh [/dev/dri/renderDn]" >&2
    exit 2
fi
unset DISPLAY WAYLAND_DISPLAY
export SDL_VIDEO_DRIVER=dummy SDL_AUDIO_DRIVER=dummy MESA_GL_VERSION_OVERRIDE=3.3
if (($# == 0)); then
    unset TOP_GL_RENDER_NODE
    export LIBGL_ALWAYS_SOFTWARE=1
else
    unset LIBGL_ALWAYS_SOFTWARE
    export TOP_GL_RENDER_NODE=$1
fi

cargo test --locked -p top-gfx-gl shader_corpus -- --ignored --nocapture

sdk=${TOP_X32_SDK:-$HOME/.local/opt/top-x32-binutils-2.44}
export TOP_F18_FIXTURE
TOP_F18_FIXTURE=$(mktemp -d "${TMPDIR:-/tmp}/top-f18-fixture.XXXXXX")
trap 'rm -rf "$TOP_F18_FIXTURE"' EXIT
make -C testroms CROSS="$sdk/bin/m68k-elf-" OUT="$TOP_F18_FIXTURE" "$TOP_F18_FIXTURE/frontend.bin"
cargo test --locked -p top-app --test mf1 shader_vid2 -- --ignored --nocapture
