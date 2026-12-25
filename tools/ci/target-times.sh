#!/usr/bin/env bash
# SPDX-License-Identifier: MPL-2.0
# Let Cargo reuse a target directory from another checkout.
#   save     record the content of every tracked file beside the build
#   restore  give files with the same content as in the record an old time
# Cargo compares file times, and a checkout writes every file now. After
# `restore`, only files that differ from the recorded build look new.
set -euo pipefail
record=target/ci-tree
case "$1" in
    save) git ls-files -s | sort >"$record" ;;
    restore)
        if [[ ! -f $record ]]; then
            echo "no recorded build: everything compiles"
            exit
        fi
        git ls-files -s | sort >"$record.now"
        comm -12 "$record" "$record.now" | cut -f2- | tr '\n' '\0' | xargs -0 -r touch -h -t 200001010000
        echo "files that differ from the recorded build: $(comm -13 "$record" "$record.now" | wc -l)"
        rm "$record.now"
        ;;
    *) echo "usage: $0 save|restore" >&2; exit 2 ;;
esac
