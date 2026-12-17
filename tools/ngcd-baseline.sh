#!/bin/sh
# SPDX-License-Identifier: MPL-2.0
# NGCD-BASE0: rerun the Neo Geo CD baselines (docs/process/NGCD-BASELINES.md).
#
#   tools/ngcd-baseline.sh public
#       Synthetic fixtures only: no firmware, disc or game data. Set CARGO to
#       a wrapper (for example `top-cargo`) to share a target directory.
#
#   tools/ngcd-baseline.sh private [--print]
#       Reruns the private media matrix with the release `top-run` and compares
#       it with docs/process/ngcd-private-matrix.tsv. With --print it emits the
#       rows it measured instead of comparing. Files are found by SHA-1, so the
#       directories may hold any file names. Environment:
#         TOP_RUN            path to a release top-run (default: target/release/top-run)
#         TOP_NGCD_BIOS_DIR  directory holding the NGCD system and zoom ROMs
#         TOP_NGCD_DISC_DIR  directory holding the Puzzle Bobble CHD and the FMV CUE/BIN
#         TOP_NGCD_MATRIX    matrix file to use instead of the committed one
#
# Nothing is copied: the script only reads the directories you name, and it
# keeps its scratch listings under $TMPDIR or the current directory.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
matrix=${TOP_NGCD_MATRIX:-$root/docs/process/ngcd-private-matrix.tsv}
cargo=${CARGO:-cargo}

public() {
    cd "$root"
    "$cargo" test -p top-core --lib ngcd::
    "$cargo" test -p top-core --test standalone_ids
    "$cargo" test -p top-core --test ngcd_music_l2
    "$cargo" test -p top-content ngcd
}

private() {
    mode=${1:-check}
    run=${TOP_RUN:-$root/target/release/top-run}
    [ -x "$run" ] || { echo "top-run not found: set TOP_RUN to a release build" >&2; exit 2; }
    work=$(mktemp -d "${TMPDIR:-.}/ngcd-baseline.XXXXXX")
    trap 'rm -rf "$work"' EXIT
    index() { # dir -> "sha1 path" lines
        [ -n "$1" ] && [ -d "$1" ] || return 0
        find -L "$1" -type f -size +100k -exec sha1sum {} + 2>/dev/null
        find -L "$1" -type f -name '*.cue' -exec sha1sum {} + 2>/dev/null
    }
    { index "${TOP_NGCD_BIOS_DIR:-}"; index "${TOP_NGCD_DISC_DIR:-}"; } >"$work/index"
    find_path() { # sha1 -> path or empty
        awk -v h="$1" '$1 == h { sub(/^[^ ]+ +/, ""); print; exit }' "$work/index"
    }
    zoom=$(find_path 5992277debadeb64d1c1c64b0a92d9293eaf7e4a)
    status=0
    grep -v '^#' "$matrix" >"$work/rows"
    tab=$(printf '\t')
    while IFS="$tab" read -r kind image bios board fields output last; do
        # bios rows boot the empty player from the system ROM `image`.
        # disc rows boot the disc `image` through the system ROM `bios`.
        if [ "$kind" = bios ]; then
            target=--empty
            bios_path=$(find_path "$image")
        else
            target=$(find_path "$image")
            bios_path=$(find_path "$bios")
        fi
        if [ -z "$bios_path" ] || [ -z "$target" ] || [ -z "$zoom" ]; then
            echo "SKIP  $kind $image $board (image not found by SHA-1)" >&2
            continue
        fi
        if [ "$mode" != --print ] && [ "$output" = - ]; then
            echo "SKIP  $kind $image $board (no baseline captured)" >&2
            continue
        fi
        "$run" --ngcd "$target" "$fields" --bios "$bios_path" --zoom "$zoom" \
            --board "$board" >"$work/out" 2>/dev/null || true
        got_output=$(sha1sum <"$work/out" | cut -d' ' -f1)
        got_last=$(tail -n 1 "$work/out")
        if [ "$mode" = --print ]; then
            printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\n' \
                "$kind" "$image" "$bios" "$board" "$fields" "$got_output" "$got_last"
        elif [ "$got_output" = "$output" ] && [ "$got_last" = "$last" ]; then
            echo "OK    $kind $image $board"
        else
            echo "DIFF  $kind $image $board (got $got_output / $got_last)"
            status=1
        fi
    done <"$work/rows"
    exit $status
}

case "${1:-}" in
public) public ;;
private) shift; private "${1:-check}" ;;
*) echo "usage: $0 public | private [--print]" >&2; exit 2 ;;
esac
