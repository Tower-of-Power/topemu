#!/usr/bin/env bash
# SPDX-License-Identifier: MPL-2.0
set -euo pipefail

here=$(cd -- "$(dirname -- "$0")" && pwd -P)
repo=$(cd -- "$here/../.." && pwd -P)
prefix=${TOP_LYNX_CC65:-$HOME/.local/opt/top-cc65-5552824}

: "${OUT_DIR:?Set OUT_DIR to a directory outside the repository}"
out=$(realpath -m -- "$OUT_DIR")
case "$out/" in
    "$repo/"*) echo "OUT_DIR must be outside the repository" >&2; exit 1 ;;
esac

if [[ $(cat "$prefix/share/doc/cc65/PIN" 2>/dev/null) != 555282497c3ecf8b313d87d5973093af19c35bd5 ]]; then
    echo "Install the pinned tools with tools/build-cc65.sh first" >&2
    exit 1
fi

mkdir -p -- "$out"
work=$(mktemp -d "$out/.lynx-mailbox.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT

"$prefix/bin/ca65" -t lynx -D CART=1 -o "$work/cart.obj" "$here/mailbox.s"
"$prefix/bin/ld65" -C "$here/cart.cfg" -o "$work/mailbox.lnx" \
    "$work/cart.obj" "$prefix/share/cc65/lib/lynx.lib"
"$prefix/bin/ca65" -t lynx -o "$work/bll.obj" "$here/mailbox.s"
"$prefix/bin/ld65" -C "$here/bll.cfg" -o "$work/mailbox.o" "$work/bll.obj"

mv -fT -- "$work/mailbox.lnx" "$out/mailbox.lnx"
mv -fT -- "$work/mailbox.o" "$out/mailbox.o"
