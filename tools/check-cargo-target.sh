#!/usr/bin/env bash
# SPDX-License-Identifier: MPL-2.0
# Type-check with rustup's target stdlib and no target SDK.
set -euo pipefail

target=$1
shift
compiler=()
# libzstd-rs-sys builds one assembly file on an x86-64 Unix build host.
# Clang can assemble it for other targets without their SDKs.
if [[ $(uname -sm) == "Linux x86_64" && $target != x86_64-unknown-linux-gnu ]]; then
    cc_var="CC_${target//-/_}"
    ar_var="AR_${target//-/_}"
    archiver=llvm-ar
    if [[ $target == *-msvc ]]; then
        archiver=llvm-lib
    fi
    compiler=("$cc_var=${!cc_var:-clang}" "$ar_var=${!ar_var:-$archiver}")
    if [[ $target == *-apple-ios ]]; then
        # The assembly has no SDK headers. Supplying the target directly
        # keeps cc-rs from invoking Xcode's SDK lookup on Linux.
        flags_var="CFLAGS_${target//-/_}"
        compiler+=(CRATE_CC_NO_DEFAULTS=1 "$flags_var=--target=$target ${!flags_var:-}")
    fi
fi
exec env "${compiler[@]}" cargo check --locked --target "$target" "$@"
