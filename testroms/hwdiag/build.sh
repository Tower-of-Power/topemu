#!/usr/bin/env bash
# SPDX-License-Identifier: MPL-2.0
set -euo pipefail
src=$(cd "$(dirname "$0")" && pwd)
out=${1:?pass a private output directory}
mkdir -p "$out"
out=$(cd "$out" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
prefix=${TOP_X32_SDK:-$HOME/.local/opt/top-x32-binutils-2.44}/bin/m68k-elf
version=$("$prefix-as" --version)
[[ ${version%%$'\n'*} == *" 2.44" ]]
python3 "$src/assets.py" "$src/../font.inc" "$work/assets.inc"
# This variant exists ONLY to validate later screens in our emulator before
# reference 364 lands. Never give it to the hardware operator as the diagnostic ROM.
flags=()
name=vdp-diagnostic.md
if [[ ${TOP_HWDIAG_SKIP_PLANE:-0} == 1 ]]; then
    flags+=(--defsym HEADLESS_SKIP_PLANE=1)
    name=validation-without-plane.md
fi
"$prefix-as" -m68000 --register-prefix-optional -I "$work" "${flags[@]}" \
    -o "$work/diag.o" "$src/diagnostic.s"
"$prefix-ld" -e reset -Ttext=0 --oformat=binary -o "$out/$name" "$work/diag.o"
python3 "$src/../fix_checksum.py" "$out/$name"
"$prefix-nm" -n "$work/diag.o" | \
    awk '$2 == "t" || $2 == "T" { print "m68k " $1 " " $3 }' > "$out/${name%.md}.map"
if [[ ${TOP_HWDIAG_SKIP_PLANE:-0} != 1 ]]; then
    # No validation-only copy may leak into the flashcart artifact, even if
    # the corresponding code path is unreachable.
    python3 - "$out/$name" <<'PY'
import sys
from pathlib import Path
image = Path(sys.argv[1]).read_bytes()
assert b"VALIDATION" not in image and b"PENDING" not in image
PY
    (cd "$out" && sha256sum -c "$src/SHA256SUMS")
fi
sha256sum "$out/$name"
