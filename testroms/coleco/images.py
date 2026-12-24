#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Lay the assembled programs out as cartridge images.

Writes one .col file per program, and compares images.txt with them: the same
images in text, without the bytes nothing uses. --update rewrites it.
"""

import pathlib
import sys

BANK = 0x4000
# Banks of the image and the one that holds the program; none is 8 KiB.
BANKED = {"banks": (8, 7), "activision": (4, 0)}
NAMES = ("decode", "controls", "spinner", "banks", "activision", "module", "stall")


def image(name, code):
    if name not in BANKED:
        assert len(code) <= 0x2000
        return code.ljust(0x2000, b"\xff")
    count, home = BANKED[name]
    assert len(code) <= 0x3F80
    banks = [bytearray(b"\xff" * BANK) for _ in range(count)]
    banks[home][: len(code)] = code
    for number, bank in enumerate(banks):
        bank[0x3FB0:] = bytes([number]) * 0x50
    return b"".join(banks)


def text(images):
    lines = ["# Written by build.sh --update. Bytes not listed are $FF."]
    for name, data in images.items():
        lines.append(f"image {name} {len(data):x}")
        for at in range(0, len(data), 32):
            row = data[at : at + 32]
            if row.strip(b"\xff"):
                lines.append(f"{at:x} {row.hex()}")
    return "\n".join(lines) + "\n"


def main():
    args = sys.argv[1:]
    update = "--update" in args
    work, out = (pathlib.Path(arg) for arg in args if arg != "--update")
    images = {name: image(name, (work / f"{name}.bin").read_bytes()) for name in NAMES}
    for name, data in images.items():
        (out / f"{name}.col").write_bytes(data)
    listing = pathlib.Path(__file__).with_name("images.txt")
    if update:
        listing.write_text(text(images))
    elif listing.read_text() != text(images):
        sys.exit("images.txt differs from the sources: run build.sh --update")


main()
