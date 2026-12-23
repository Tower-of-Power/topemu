#!/bin/sh
# SPDX-License-Identifier: MPL-2.0
# Count the Mega Drive scheduler specialisations in a release binary
# (invariant I-1, docs/adr/0041-pluggable-connections-mega-drive.md §2.3.1).
#
#   tools/md-tower-specialisations.sh PATH_TO_RELEASE_BINARY
#   tools/md-tower-specialisations.sh --names PATH_TO_RELEASE_BINARY
#
# The binary must keep its symbol table (the release profile does) and use
# rustc's v0 symbol names, which nm -C demangles (Binutils 2.44 or later was
# used). NM overrides the nm program.
#
# One specialisation is one distinct argument list of the scheduler type:
#
#   nm -C BINARY | grep -oE '<top_core::md::scheduler::Runtime<ARGUMENTS>>::'
#
# where ARGUMENTS are the wrapper, the execution type, the master count and,
# when set, the Power Base Converter flag. Every method of the type counts as
# evidence, because the optimizer can inline the loop itself (`run_window`)
# into its only caller while other methods of the same copy remain. The
# surviving `run_window` symbols are printed separately. They also carry the
# LOOKAHEAD parameter, which is not part of the type. `symbols` counts every
# machine-code copy, `distinct` every different name.
#
# --names prints the sorted argument lists instead, to diff two binaries.
set -eu

names=0
if [ "${1:-}" = --names ]; then
    names=1
    shift
fi
if [ $# -ne 1 ] || [ ! -f "$1" ]; then
    echo "Usage: $0 [--names] PATH_TO_RELEASE_BINARY" >&2
    exit 2
fi

# Only the type's own methods: a symbol which merely mentions the scheduler
# in its generic arguments (a closure adapter, for example) starts otherwise.
symbols=$("${NM:-nm}" -C "$1" | sed -n 's/^[0-9a-f]* *[tTwW] \(<top_core::md::scheduler::Runtime<.*\)$/\1/p')
if [ -z "$symbols" ]; then
    echo "no Mega Drive scheduler symbol in $1 (stripped, or not v0 names?)" >&2
    exit 1
fi

printf '%s\n' "$symbols" | awk -v names="$names" '
    BEGIN { prefix = length("<top_core::md::scheduler::Runtime<") }
    {
        # Walk the brackets: the arguments nest, so no pattern can match them.
        depth = 1
        wrapper = ""
        for (i = prefix + 1; i <= length($0) && depth > 0; i++) {
            c = substr($0, i, 1)
            if (c == "<" || c == "(") depth++
            else if ((c == ">" && substr($0, i - 1, 1) != "-") || c == ")") depth--
            else if (c == "," && depth == 1 && wrapper == "")
                wrapper = substr($0, prefix + 1, i - prefix - 1)
        }
        arguments = substr($0, prefix + 1, i - prefix - 2)
        if (!(arguments in seen)) {
            seen[arguments] = 1
            count++
            per[wrapper]++
        }
        if ($0 ~ /::run_window::<(true|false)>$/) {
            copies++
            if (!($0 in windows)) {
                windows[$0] = 1
                loops++
            }
        }
    }
    END {
        if (names) {
            for (arguments in seen) print arguments | "sort"
            exit
        }
        printf "N %d\n", count
        printf "run_window distinct %d symbols %d\n", loops, copies
        fflush()
        for (wrapper in per) printf "%5d %s\n", per[wrapper], wrapper | "sort -k2"
    }
'
