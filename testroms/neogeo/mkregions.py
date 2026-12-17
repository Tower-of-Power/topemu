#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Write the six normalized regions of the synthetic Neo Geo cartridge.

usage: mkregions.py P_RAW M1_RAW OUT_DIR

P_RAW and M1_RAW are the assembled programs. The script pads them with 0xFF
and generates the data-only regions with fixed formulas, so the output depends
on nothing but the two inputs. C, V-A and V-B carry layout-agnostic test
patterns: later cuts that define the normalized C and V layouts regenerate them.
"""
import sys
from pathlib import Path

SIZES = {"P": 128 * 1024, "S": 32 * 1024, "M1": 64 * 1024,
         "VA": 64 * 1024, "VB": 64 * 1024, "C": 128 * 1024}


def padded(data: bytes, size: int, name: str) -> bytes:
    if len(data) > size:
        sys.exit(f"{name}: {len(data)} bytes exceed the {size}-byte region")
    return data + b"\xff" * (size - len(data))


def fix_rom() -> bytes:
    # Tile 0 blank, tile 1 solid colour 1 (every nibble 1, so independent of
    # nibble order), the remaining tiles carry a position-dependent pattern.
    rom = bytearray(SIZES["S"])
    for tile in range(1, SIZES["S"] // 32):
        for i in range(32):
            rom[tile * 32 + i] = 0x11 if tile == 1 else (tile * 5 + i * 3) & 0xFF
    return bytes(rom)


def pattern(size: int, mul: int, add: int) -> bytes:
    return bytes((i * mul + add) & 0xFF for i in range(size))


def main() -> None:
    if len(sys.argv) != 4:
        sys.exit(__doc__)
    p_raw, m1_raw, out = (Path(a) for a in sys.argv[1:])
    out.mkdir(parents=True, exist_ok=True)
    regions = {
        "P": padded(p_raw.read_bytes(), SIZES["P"], "P"),
        "S": fix_rom(),
        "M1": padded(m1_raw.read_bytes(), SIZES["M1"], "M1"),
        "VA": pattern(SIZES["VA"], 13, 5),
        "VB": pattern(SIZES["VB"], 7, 11),
        "C": pattern(SIZES["C"], 11, 3),
    }
    for name, data in regions.items():
        assert len(data) == SIZES[name]
        (out / f"{name}.bin").write_bytes(data)


main()
