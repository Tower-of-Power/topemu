#!/usr/bin/env bash
# SPDX-License-Identifier: MPL-2.0
set -euo pipefail
src=$(cd "$(dirname "$0")" && pwd)
out=${1:?pass a private output directory}
mkdir -p "$out"
out=$(cd "$out" && pwd)
# Intermediates are private and removed even when assembly fails.
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
prefix=${TOP_X32_SDK:-$HOME/.local/opt/top-x32-binutils-2.44}/bin/m68k-elf
version=$("$prefix-as" --version)
[[ ${version%%$'\n'*} == *" 2.44" ]]
python3 "$src/../gun/font.py" "$src/../font.inc" "$work/font.inc"
for name in megasd playback; do
  binary=megasd-test
  [[ $name != playback ]] || binary=megasd-playback
  "$prefix-as" -m68000 --register-prefix-optional -I "$work" -o "$work/$name.o" "$src/$name.s"
  "$prefix-ld" -e reset -Ttext=0 --oformat=binary -o "$out/$binary.md" "$work/$name.o"
  python3 "$src/../fix_checksum.py" "$out/$binary.md"
done
(cd "$out" && sha256sum -c "$src/SHA256SUMS")
sha256sum "$out/"*.md
