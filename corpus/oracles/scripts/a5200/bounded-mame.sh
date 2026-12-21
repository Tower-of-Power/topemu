#!/usr/bin/env bash
set -euo pipefail

exec timeout -k 2s 20s "${MAME_BIN:-/usr/bin/mame}" "$@" \
    -video none -sound none -str 1 -noreadconfig -noplugins -nocheat
