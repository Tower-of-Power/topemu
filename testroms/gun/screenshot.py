# SPDX-License-Identifier: MPL-2.0
"""Encode the headless test's RGB PPM as PNG, using only Python's stdlib."""
import struct
import sys
import zlib
from pathlib import Path

path = Path(sys.argv[1])
magic, dimensions, maximum, rgb = path.read_bytes().split(b"\n", 3)
assert magic == b"P6" and maximum == b"255"
width, height = map(int, dimensions.split())
assert len(rgb) == width * height * 3


def chunk(kind, data):
    return (struct.pack(">I", len(data)) + kind + data
            + struct.pack(">I", zlib.crc32(kind + data)))


scanlines = b"".join(b"\0" + rgb[y * width * 3:(y + 1) * width * 3]
                     for y in range(height))
header = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
path.with_suffix(".png").write_bytes(
    b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header)
    + chunk(b"IDAT", zlib.compress(scanlines)) + chunk(b"IEND", b""))
