#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Write the six normalized regions of the synthetic Neo Geo cartridge.

usage: mkregions.py P_RAW M1_RAW OUT_DIR [--adpcm-b]

P_RAW and M1_RAW are the assembled programs. The script pads them with 0xFF
and generates the data-only regions with fixed formulas, so the output depends
on nothing but the two inputs. C, V-A and V-B carry layout-agnostic test
patterns: later cuts that define the normalized C and V layouts regenerate them.

With --adpcm-b (recipe synthetic-adpcmb-v1) the first 256-byte block of V-B is a
tone instead of the pattern: a triangle wave of 32 nibbles per period and
amplitude 8,000, encoded with the ADPCM-B decoder of OPNB section 8.3 (high
nibble first, accumulator clamped to 16 bits, step 127 to 24,576). The encoder is
integer-only and picks the nearest decoded value for each nibble, so the bytes
are the same on every platform. Every other region is the same as without it.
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


STEP_SCALE = (57, 57, 57, 57, 77, 102, 128, 153)


def adpcm_b_decode(nibble: int, acc: int, step: int) -> tuple:
    """One ADPCM-B nibble: the accumulator and step after it (OPNB 8.3)."""
    magnitude = nibble & 7
    delta = (2 * magnitude + 1) * step // 8
    acc = max(-32768, min(32767, acc + (-delta if nibble & 8 else delta)))
    step = max(127, min(24576, step * STEP_SCALE[magnitude] // 64))
    return acc, step


def triangle(n: int) -> int:
    phase = n % 32
    return -8000 + 1000 * phase if phase < 16 else 8000 - 1000 * (phase - 16)


def adpcm_b_tone(blocks: int = 1) -> bytes:
    """A triangle tone as ADPCM-B bytes, 256 bytes per block."""
    acc, step, nibbles = 0, 127, []
    for n in range(512 * blocks):
        best = min(range(16), key=lambda c: (abs(triangle(n) - adpcm_b_decode(c, acc, step)[0]), c))
        acc, step = adpcm_b_decode(best, acc, step)
        nibbles.append(best)
    return bytes(hi << 4 | lo for hi, lo in zip(nibbles[0::2], nibbles[1::2]))


def main() -> None:
    args = sys.argv[1:]
    with_b = "--adpcm-b" in args
    args = [a for a in args if a != "--adpcm-b"]
    if len(args) != 3:
        sys.exit(__doc__)
    p_raw, m1_raw, out = (Path(a) for a in args)
    out.mkdir(parents=True, exist_ok=True)
    regions = {
        "P": padded(p_raw.read_bytes(), SIZES["P"], "P"),
        "S": fix_rom(),
        "M1": padded(m1_raw.read_bytes(), SIZES["M1"], "M1"),
        "VA": pattern(SIZES["VA"], 13, 5),
        "VB": pattern(SIZES["VB"], 7, 11),
        "C": pattern(SIZES["C"], 11, 3),
    }
    if with_b:
        tone = adpcm_b_tone()
        regions["VB"] = tone + regions["VB"][len(tone):]
    for name, data in regions.items():
        assert len(data) == SIZES[name]
        (out / f"{name}.bin").write_bytes(data)


main()
