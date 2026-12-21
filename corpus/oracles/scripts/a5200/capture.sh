#!/usr/bin/env bash
set -euo pipefail

scripts=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
"$scripts/bounded-mame.sh" a5200 -rompath "$1" -cart "$2" \
    -nothrottle -skip_gameinfo -debug -debugger none -autoboot_delay 0 \
    -autoboot_script "$scripts/capture.lua" -samplerate 48000 -wavwrite tone.wav
python3 -B "$scripts/normalize.py"
