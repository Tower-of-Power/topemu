#!/usr/bin/env bash
# Run in a fresh private directory. Pass frontend, config, profile and image.
set -euo pipefail

scripts=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
case "$3" in
    ntsc) profile=(-xl -ntsc) ;;
    pal) profile=(-atari -pal) ;;
    *) echo "Use profile ntsc or pal" >&2; exit 2 ;;
esac
timeout -k 2s 30s nice -n 15 "$1" -config "$2" "${profile[@]}" \
    -nobasic -nopatchall -no-autosave-config -sound -audio16 -dsprate 48000 "$4"
test -s frame.u8 && test -s audio-1ch.s16le || exit 1
python3 -B "$scripts/normalize.py" atari800
