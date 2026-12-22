#!/usr/bin/env bash
# SPDX-License-Identifier: MPL-2.0
# Build the project-owned open GBA BIOS with the pinned GNU Binutils 2.44
# (tools/build-gba-binutils.sh).
#
# Usage: firmware/gba-openbios/build.sh [--rust | --sender] OUTPUT
#   toolchain prefix: ${TOP_GBA_BINUTILS:-$cache/binutils-2.44} where
#                     cache=${TOPEMU_GBA_CACHE:-$HOME/.cache/topemu/gba}
#   scratch root:     ${TOP_GBA_BIOS_SCRATCH:-$HOME/.cache/topemu-scratch}
set -euo pipefail

rust=false
if [[ ${1:-} == --rust ]]; then
    rust=true
    shift
fi
# The synthetic MultiBoot sender, as Rust bytes for top-core.
sender=false
if [[ ${1:-} == --sender ]]; then
    sender=true
    shift
fi
out=${1:?usage: build.sh [--rust | --sender] OUTPUT}
dir=$(cd "$(dirname "$0")" && pwd)
sdk=${TOP_GBA_BINUTILS:-${TOPEMU_GBA_CACHE:-$HOME/.cache/topemu/gba}/binutils-2.44}
scratch_root=${TOP_GBA_BIOS_SCRATCH:-$HOME/.cache/topemu-scratch}
[[ -x "$sdk/bin/arm-none-eabi-as" ]] || {
    echo "no Binutils 2.44 in $sdk; run tools/build-gba-binutils.sh" >&2
    exit 1
}
mkdir -p "$scratch_root"
scratch=$(mktemp -d "$scratch_root/gba-openbios.XXXXXXXX")
trap 'rm -rf -- "$scratch"' EXIT

if [[ $sender == true ]]; then
    "$sdk/bin/arm-none-eabi-as" -mcpu=arm7tdmi -EL --fatal-warnings \
        -o "$scratch/mbsender.o" "$dir/mbsender.s"
    "$sdk/bin/arm-none-eabi-ld" -EL -Ttext=0x08000000 -e _start \
        -o "$scratch/mbsender.elf" "$scratch/mbsender.o"
    "$sdk/bin/arm-none-eabi-objcopy" -O binary "$scratch/mbsender.elf" "$scratch/mbsender.bin"
    python3 - "$scratch/mbsender.bin" "$out" <<'PYCODE'
import sys
from pathlib import Path

code = Path(sys.argv[1]).read_bytes()
assert len(code) <= 0x2F8, "sender code overruns its slots"
lines = [
    "// SPDX-License-Identifier: MPL-2.0",
    "//! Generated from firmware/gba-openbios/mbsender.s by build.sh --sender.",
    "",
    f"pub(super) const CODE: [u8; {len(code)}] = [",
]
for start in range(0, len(code), 16):
    lines.append("    " + ", ".join(f"0x{byte:02x}" for byte in code[start:start + 16]) + ",")
lines.append("];")
Path(sys.argv[2]).write_text("\n".join(lines) + "\n")
PYCODE
    exit
fi

"$sdk/bin/arm-none-eabi-as" -mcpu=arm7tdmi -EL --fatal-warnings -I "$dir" \
    -o "$scratch/openbios.o" "$dir/openbios.s"
"$sdk/bin/arm-none-eabi-ld" -EL -Ttext=0 -e _start \
    -o "$scratch/openbios.elf" "$scratch/openbios.o"
"$sdk/bin/arm-none-eabi-objcopy" -O binary "$scratch/openbios.elf" "$scratch/openbios.bin"
[[ $(wc -c < "$scratch/openbios.bin") -eq 16384 ]]
if [[ $rust == false ]]; then
    cp "$scratch/openbios.bin" "$out"
    exit
fi
[[ $(sha256sum "$scratch/openbios.bin" | cut -d' ' -f1) == "$(cat "$dir/sha256")" ]]
python3 - "$scratch/openbios.bin" "$out" <<'PYCODE'
import sys
from pathlib import Path

payload = Path(sys.argv[1]).read_bytes().rstrip(b"\0")
lines = [
    "// SPDX-License-Identifier: MPL-2.0",
    "//! Generated from firmware/gba-openbios/openbios.s. See its README.",
    "",
    f"const PAYLOAD: [u8; {len(payload)}] = [",
]
for start in range(0, len(payload), 16):
    lines.append("    " + ", ".join(f"0x{byte:02x}" for byte in payload[start:start + 16]) + ",")
lines.extend([
    "];",
    "",
    "pub(super) static IMAGE: [u8; super::firmware::BIOS_LEN] = {",
    "    let mut image = [0; super::firmware::BIOS_LEN];",
    "    let mut i = 0;",
    "    while i < PAYLOAD.len() {",
    "        image[i] = PAYLOAD[i];",
    "        i += 1;",
    "    }",
    "    image",
    "};",
])
Path(sys.argv[2]).write_text("\n".join(lines) + "\n")
PYCODE
