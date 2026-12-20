#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Compute and patch the SNES internal header checksum and complement."""
import argparse
import struct
import sys
from pathlib import Path

HEADER_CHECKSUM_OFFSET = {
    "lorom": 0x7FDC,
    "hirom": 0xFFDC,
}

MIN_ROM_SIZE = {
    "lorom": 0x8000,
    "hirom": 0x10000,
}


def compute_snes_checksum(image: bytearray, checksum_offset: int) -> tuple[int, int]:
    """Return (complement, checksum) for a SNES ROM image."""
    # Prefill complement=$FFFF and checksum=$0000 so the 4 checksum bytes
    # contribute their invariant sum 0x01FE.
    struct.pack_into("<HH", image, checksum_offset, 0xFFFF, 0x0000)

    size = len(image)
    pow2 = 1 << (size.bit_length() - 1)
    if pow2 == size:
        total = sum(image)
    else:
        rem = image[pow2:]
        rem_len = len(rem)
        full_copies, tail = divmod(pow2, rem_len)
        total = sum(image[:pow2]) + sum(rem) * full_copies + sum(rem[:tail])

    checksum = total & 0xFFFF
    complement = checksum ^ 0xFFFF
    return complement, checksum


def main() -> int:
    parser = argparse.ArgumentParser(
        description="Patch SNES internal header checksum and complement."
    )
    parser.add_argument(
        "--map",
        choices=sorted(HEADER_CHECKSUM_OFFSET),
        required=True,
        help="SNES cartridge mapping (lorom or hirom).",
    )
    parser.add_argument("rom", type=Path, help="Path to the linked .sfc image.")
    args = parser.parse_args()

    image = bytearray(args.rom.read_bytes())
    min_size = MIN_ROM_SIZE[args.map]
    if len(image) < min_size:
        print(
            f"error: {args.rom} is {len(image)} bytes, expected at least {min_size} for {args.map}",
            file=sys.stderr,
        )
        return 1

    offset = HEADER_CHECKSUM_OFFSET[args.map]
    complement, checksum = compute_snes_checksum(image, offset)
    struct.pack_into("<HH", image, offset, complement, checksum)

    # Sanity check invariant for power-of-two images.
    if (len(image) & (len(image) - 1)) == 0:
        assert (sum(image) & 0xFFFF) == checksum
    assert (complement ^ checksum) == 0xFFFF

    args.rom.write_bytes(image)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
