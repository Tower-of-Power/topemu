#!/usr/bin/env bash
# SPDX-License-Identifier: MPL-2.0
# Print `true` when the changes since <base> need the jobs that compile code,
# `false` when they touch only text.
# Text is a Markdown file, a file under docs/, or a translation (the i18n lint
# and the top-i18n tests always run). A text file that a source or a script names
# outside a comment is an input of a build or a test, so it counts as code.
set -euo pipefail
base=$1
files=$(git diff --name-only --no-renames "$base" HEAD --)
if [[ -z $files ]]; then
    echo true
    exit
fi
while IFS= read -r path; do
    case "$path" in
        locales/en-US/*) echo true; exit ;;
        docs/* | *.md | locales/*) ;;
        *) echo true; exit ;;
    esac
    if git grep -hF -e "$path" -- '*.rs' '*.py' '*.sh' ':!tools/tests' | grep -qvE '^[[:space:]]*(//|#)'; then
        echo true
        exit
    fi
done <<<"$files"
echo false
