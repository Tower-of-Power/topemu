#!/usr/bin/env bash
# SPDX-License-Identifier: MPL-2.0
# Print the trusted commit that this workflow run is compared with, and fetch it.
# GitHub Actions only. EVENT_BASE is the base of a merge group or the previous
# tip of a pushed branch. Empty or all zeros means there is none.
set -euo pipefail
base=${EVENT_BASE:-}
if [[ -z $base || $base =~ ^0+$ ]]; then
    # A pull request is checked as a merge commit: its first parent is the tip of main.
    git rev-parse --verify --end-of-options 'HEAD^1^{commit}'
    exit
fi
if ! git cat-file -e "$base^{commit}" 2>/dev/null; then
    git fetch --quiet --no-tags --depth=1 origin "$base"
fi
git rev-parse --verify --end-of-options "$base^{commit}"
