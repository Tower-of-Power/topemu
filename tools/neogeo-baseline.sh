#!/bin/sh
# SPDX-License-Identifier: MPL-2.0
# I-NG-BOOT1: run Neo Geo AES/MVS stock firmware qualification (docs/process/NEOGEO-QUALIFICATION.md).
#
#   tools/neogeo-baseline.sh public
#       Synthetic checks only: no firmware, cartridge or game data. Set CARGO to
#       a wrapper (for example `top-cargo`) to share a target directory.
#
#   tools/neogeo-baseline.sh private [--print]
#       Runs `top-run --neogeo-qualify` across docs/process/neogeo-boot-matrix.tsv.
#       With --print it emits fresh TSV rows instead of comparing against pinned
#       digests. Files are matched strictly by SHA-1. Environment:
#         TOP_RUN              path to a release top-run (default: target/release/top-run)
#         TOP_CORPUS_DIR       root directory holding Neo Geo firmware sets or loose files
#         TOP_NEOGEO_BIOS_DIR  optional override for firmware directory
#         TOP_NEOGEO_CART      optional path to an unprotected cartridge (.zip/.neo/prepared)
#         TOP_NEOGEO_BIOS_ZIP  optional BIOS zip for split cartridge archives
#         TOP_NEOGEO_MATRIX    matrix TSV path override
#
# Nothing is copied or committed; private media is read in place only.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
matrix=${TOP_NEOGEO_MATRIX:-$root/docs/process/neogeo-boot-matrix.tsv}
cargo=${CARGO:-cargo}

public() {
    cd "$root"
    "$cargo" test -p top-content --lib neogeo::qualify
    "$cargo" test -p top-content --test neogeo_boot
    "$cargo" test -p top-content --test neogeo_qual
    "$cargo" test -p top-run neogeo_qualify
}

qual_public() {
    cd "$root"
    "$cargo" test -p top-content --test neogeo_qual
    "$cargo" test -p top-run neogeo_qualify
}

qual_private() {
    mode=${1:-check}
    run=${TOP_RUN:-$root/target/release/top-run}
    bios_dir=${TOP_NEOGEO_BIOS_DIR:-${TOP_CORPUS_DIR:-}}
    sets_dir=${TOP_NEOGEO_SETS_DIR:-}
    oracle_dir=${TOP_NEOGEO_ORACLE_DIR:-}
    qual_matrix=${TOP_NEOGEO_QUAL_MATRIX:-$root/docs/process/neogeo-qual-matrix.tsv}
    [ -x "$run" ] || { echo "top-run not found: set TOP_RUN to a release build" >&2; exit 2; }
    [ -n "$bios_dir" ] && [ -d "$bios_dir" ] || {
        echo "set TOP_CORPUS_DIR or TOP_NEOGEO_BIOS_DIR to a directory holding firmware" >&2
        exit 2
    }
    [ -n "$sets_dir" ] && [ -d "$sets_dir" ] || {
        echo "set TOP_NEOGEO_SETS_DIR to a directory holding cartridge set archives" >&2
        exit 2
    }
    work=$(mktemp -d "${TMPDIR:-.}/neogeo-qual.XXXXXX")
    trap 'rm -rf "$work"' EXIT
    grep -v '^#' "$qual_matrix" | grep -v '^$' >"$work/rows"
    tab=$(printf '\t')
    status=0
    while IFS="$tab" read -r recipe_id set_name source_rev oracle_rev content_check boot_check device_check row_status evidence_sha256 region_hashes detail; do
        set -- --neogeo-qualify --qual-rows --set "$set_name" --sets-dir "$sets_dir" --bios-dir "$bios_dir"
        if [ -n "${TOP_NEOGEO_BIOS_ZIP:-}" ]; then
            set -- "$@" --bios-zip "$TOP_NEOGEO_BIOS_ZIP"
        fi
        if [ -n "$oracle_dir" ] && [ -f "$oracle_dir/$set_name.manifest" ]; then
            set -- "$@" --oracle-manifest "$oracle_dir/$set_name.manifest"
        fi
        if [ -n "${TOP_NEOGEO_ORACLE_REV:-}" ]; then
            set -- "$@" --oracle-rev "$TOP_NEOGEO_ORACLE_REV"
        fi
        if ! "$run" "$@" >"$work/out" 2>"$work/err"; then
            if [ "$row_status" = supported ]; then
                echo "FAIL  $recipe_id $set_name ($(tr '\n' ' ' <"$work/err"))" >&2
                status=1
            else
                echo "SKIP  $recipe_id $set_name ($(tr '\n' ' ' <"$work/err"))" >&2
            fi
            continue
        fi
        if [ "$mode" = --print ]; then
            cat "$work/out"
            continue
        fi
        if [ "$row_status" != supported ]; then
            echo "SKIP  $recipe_id $set_name (matrix status: $row_status)" >&2
            continue
        fi
        got_status=$(tail -n 1 "$work/out" | cut -f8)
        got_evidence=$(tail -n 1 "$work/out" | cut -f9)
        if [ "$got_status" != supported ]; then
            echo "DIFF  $recipe_id $set_name status want=supported got=$got_status"
            status=1
        elif [ "$evidence_sha256" != - ] && [ "$got_evidence" != "$evidence_sha256" ]; then
            echo "DIFF  $recipe_id $set_name evidence want=$evidence_sha256 got=$got_evidence"
            status=1
        else
            echo "OK    $recipe_id $set_name"
        fi
    done <"$work/rows"
    exit $status
}

private() {
    mode=${1:-check}
    run=${TOP_RUN:-$root/target/release/top-run}
    bios_dir=${TOP_NEOGEO_BIOS_DIR:-${TOP_CORPUS_DIR:-}}
    [ -x "$run" ] || { echo "top-run not found: set TOP_RUN to a release build" >&2; exit 2; }
    [ -n "$bios_dir" ] && [ -d "$bios_dir" ] || {
        echo "set TOP_CORPUS_DIR or TOP_NEOGEO_BIOS_DIR to a directory holding firmware" >&2
        exit 2
    }
    work=$(mktemp -d "${TMPDIR:-.}/neogeo-baseline.XXXXXX")
    trap 'rm -rf "$work"' EXIT
    grep -v '^#' "$matrix" | grep -v '^$' >"$work/rows"
    tab=$(printf '\t')
    status=0
    while IFS="$tab" read -r gate row bios_sha1 cart_sha256 fields row_status video_digest audio_digest backup_sha256 detail; do
        if [ "$row" = - ] || [ "$row_status" = unadopted ]; then
            echo "SKIP  $gate - $bios_sha1 (unadopted)" >&2
            continue
        fi
        case "$row_status:$detail" in
            unqualified:TODO:unavailable:*)
                echo "SKIP  $gate $row $bios_sha1 ($detail)" >&2
                continue ;;
            unqualified:*)
                if [ "$mode" != --print ]; then
                    echo "SKIP  $gate $row $bios_sha1 (unqualified)" >&2
                    continue
                fi ;;
            qualified:*) ;;
            *) echo "Invalid matrix status: $row_status" >&2; exit 2 ;;
        esac
        # The matrix uses row:variant. The CLI accepts two separate flags.
        set -- --neogeo-qualify --gate "$gate" --row "${row%%:*}" --bios-dir "$bios_dir" --bios-sha1 "$bios_sha1" --print
        # A fresh measurement can take longer than the previous successful run.
        if [ "$mode" != --print ]; then
            set -- "$@" --fields "$fields"
        fi
        case "$row" in
            *:*) set -- "$@" --variant "${row#*:}" ;;
        esac
        case "$gate" in
            aes-cart-title|mvs-game-boot)
                if [ -z "${TOP_NEOGEO_CART:-}" ]; then
                    echo "SKIP  $gate $row $bios_sha1 (TOP_NEOGEO_CART not set)" >&2
                    continue
                fi
                set -- "$@" --cart "$TOP_NEOGEO_CART"
                if [ -n "${TOP_NEOGEO_BIOS_ZIP:-}" ]; then
                    set -- "$@" --bios-zip "$TOP_NEOGEO_BIOS_ZIP"
                fi
                ;;
        esac
        if ! "$run" "$@" >"$work/out" 2>"$work/err"; then
            if [ "$mode" = --print ] && [ -s "$work/out" ]; then
                cat "$work/out"
            else
                echo "UNQUALIFIED  $gate $row $bios_sha1" >&2
                cat "$work/err" >&2
                status=1
            fi
            continue
        fi
        if [ "$mode" = --print ]; then
            cat "$work/out"
            continue
        fi
        # Only the last column (diagnostic text) is free to change.
        want=$(printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s' \
            "$gate" "$row" "$bios_sha1" "$cart_sha256" "$fields" "$row_status" \
            "$video_digest" "$audio_digest" "$backup_sha256")
        got=$(cut -f1-9 "$work/out")
        if [ "$got" != "$want" ]; then
            printf 'DIFF  %s %s %s\nwant  %s\ngot   %s\n' "$gate" "$row" "$bios_sha1" "$want" "$got"
            status=1
        else
            echo "OK    $gate $row $bios_sha1"
        fi
    done <"$work/rows"
    exit $status
}

case "${1:-}" in
public) public ;;
private) shift; private "${1:-check}" ;;
qual-public) qual_public ;;
qual-private) shift; qual_private "${1:-check}" ;;
*) echo "usage: $0 public | private [--print] | qual-public | qual-private [--print]" >&2; exit 2 ;;
esac
