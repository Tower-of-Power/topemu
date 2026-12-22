#!/usr/bin/env bash
# Run in a fresh private directory. Pass driver, private rompath and probe ATR.
set -euo pipefail

scripts=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
timeout -k 2s 55s env -u DISPLAY -u WAYLAND_DISPLAY \
    SDL_VIDEODRIVER=dummy SDL_AUDIODRIVER=dummy "${MAME_BIN:-mame}" "$1" -rompath "$2" -flop1 "$3" -sio fdc \
    -video none -sound none -str 3 -noreadconfig -noplugins -nocheat \
    -nothrottle -skip_gameinfo -debug -debugger none -autoboot_delay 0 \
    -autoboot_script "$scripts/mame.lua" -samplerate 48000 -wavwrite tone.wav
test -s frame.rgb
python3 -B "$scripts/normalize.py" mame
