#!/usr/bin/env bash
# SPDX-License-Identifier: MPL-2.0
# Build the project-owned open 3DO boot ROM with the pinned GNU Binutils 2.44
# that the open GBA BIOS already uses (tools/build-gba-binutils.sh). The ARM60
# image is big-endian ARMv3, 1 MiB, linked at 0x03000000.
#
# Usage: firmware/tdo-open/build.sh [--rust] OUTPUT
#   toolchain prefix: ${TOP_GBA_BINUTILS:-$cache/binutils-2.44} where
#                     cache=${TOPEMU_GBA_CACHE:-$HOME/.cache/topemu/gba}
#   scratch root:     ${TOP_TDO_ROM_SCRATCH:-$HOME/.cache/topemu-scratch}
# --rust checks the image against the pinned sha256 file and writes
# crates/top-tdo/src/open_rom.rs content to OUTPUT.
set -euo pipefail

rust=false
if [[ ${1:-} == --rust ]]; then
    rust=true
    shift
fi
out=${1:?usage: build.sh [--rust] OUTPUT}
dir=$(cd "$(dirname "$0")" && pwd)
sdk=${TOP_GBA_BINUTILS:-${TOPEMU_GBA_CACHE:-$HOME/.cache/topemu/gba}/binutils-2.44}
scratch_root=${TOP_TDO_ROM_SCRATCH:-$HOME/.cache/topemu-scratch}
[[ -x "$sdk/bin/arm-none-eabi-as" ]] || {
    echo "no Binutils 2.44 in $sdk; run tools/build-gba-binutils.sh" >&2
    exit 1
}
mkdir -p "$scratch_root"
scratch=$(mktemp -d "$scratch_root/tdo-open.XXXXXXXX")
trap 'rm -rf -- "$scratch"' EXIT

"$sdk/bin/arm-none-eabi-as" -march=armv3 -EB --fatal-warnings -I "$dir" \
    -o "$scratch/boot.o" "$dir/boot.s"
"$sdk/bin/arm-none-eabi-ld" -EB -Ttext=0x03000000 -e _start \
    -o "$scratch/boot.elf" "$scratch/boot.o"
"$sdk/bin/arm-none-eabi-objcopy" -O binary "$scratch/boot.elf" "$scratch/payload.bin"
python3 - "$scratch/payload.bin" "$scratch/rom.bin" <<'PYCODE'
import sys
from pathlib import Path

payload = Path(sys.argv[1]).read_bytes()
assert len(payload) <= 1 << 20, "the image overruns the 1 MiB ROM"
Path(sys.argv[2]).write_bytes(payload.ljust(1 << 20, b"\0"))
PYCODE
if [[ $rust == false ]]; then
    cp "$scratch/rom.bin" "$out"
    exit
fi
digest=$(sha256sum "$scratch/rom.bin" | cut -d' ' -f1)
[[ $digest == "$(cat "$dir/sha256")" ]] || {
    echo "image digest $digest differs from $dir/sha256" >&2
    exit 1
}
python3 - "$scratch/rom.bin" "$out" "$digest" <<'PYCODE'
import sys
from pathlib import Path

payload = Path(sys.argv[1]).read_bytes().rstrip(b"\0")
digest = bytes.fromhex(sys.argv[3])
lines = [
    "// SPDX-License-Identifier: MPL-2.0",
    "//! The project's open 3DO boot ROM, as bytes.",
    "//!",
    "//! Generated from firmware/tdo-open/boot.s by build.sh --rust. See its README.",
    "",
    "use alloc::{boxed::Box, vec};",
    "",
    "/// SHA-256 of the 1 MiB guest image. The label of this ROM is bound to it.",
    "pub const SHA256: [u8; 32] = [",
]
for start in range(0, 32, 16):
    lines.append("    " + ", ".join(f"0x{byte:02x}" for byte in digest[start:start + 16]) + ",")
lines.extend([
    "];",
    "",
    f"const PAYLOAD: [u8; {len(payload)}] = [",
])
for start in range(0, len(payload), 16):
    lines.append("    " + ", ".join(f"0x{byte:02x}" for byte in payload[start:start + 16]) + ",")
lines.extend([
    "];",
    "",
    "/// The 1 MiB big-endian guest image: the payload, then zero fill.",
    "#[must_use]",
    "pub fn image() -> Box<[u8]> {",
    "    let mut image = vec![0; crate::config::ROM_LEN].into_boxed_slice();",
    "    image[..PAYLOAD.len()].copy_from_slice(&PAYLOAD);",
    "    image",
    "}",
])
Path(sys.argv[2]).write_text("\n".join(lines) + "\n")
PYCODE
