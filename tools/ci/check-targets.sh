#!/usr/bin/env bash
# SPDX-License-Identifier: MPL-2.0
# Type-check the workspace for every target of tools/check-targets.txt.
# wasm32-unknown-unknown is also the proof that the core needs no operating
# system (ADR-0001). The excluded crates need a native SDK.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
exclusions=()
for crate in top-gfx-sdl top-gfx-gl top-shader top-platform-sdl top-app top-rcheevos top-achievements; do
    exclusions+=(--exclude "$crate")
done
while read -r target; do
    [[ -n $target ]] || continue
    echo "::group::cargo check --target $target"
    rustup target add "$target"
    extra=()
    if [[ $target == wasm32-unknown-unknown ]]; then
        extra=(--exclude top-content --exclude top-run)
    fi
    start=$SECONDS
    tools/check-cargo-target.sh "$target" --workspace "${exclusions[@]}" "${extra[@]}" </dev/null
    echo "::endgroup::"
    echo "$target: $((SECONDS - start)) s"
done <tools/check-targets.txt
