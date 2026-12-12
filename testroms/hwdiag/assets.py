# SPDX-License-Identifier: MPL-2.0
"""Our shared authored font, doubled headings, and 00..FF index tiles."""
import re
import sys
from pathlib import Path

rows = []
for line in Path(sys.argv[1]).read_text().splitlines():
    match = re.match(r"\s+glyph ([0-9,]+)", line)
    if match:
        rows.append([0] + [int(n) << 2 for n in match[1].split(",")])


def tile(bitmap):
    return [sum(((row >> (7 - x)) & 1) << (28 - 4 * x) for x in range(8))
            for row in bitmap]


normal = [word for bitmap in rows for word in tile(bitmap)]
big = []
for bitmap in rows:
    expanded = []
    for row in bitmap:
        wide = sum(((row >> (7 - x)) & 1) * (3 << (14 - 2 * x)) for x in range(8))
        expanded.extend([wide, wide])
    for y, x in [(0, 8), (0, 0), (8, 8), (8, 0)]:
        big.extend(tile([(row >> x) & 255 for row in expanded[y:y + 8]]))

# Authored 3x5 hex digits. Two digits fit in one physical 8x8 name cell.
hex_rows = [
    [7, 5, 5, 5, 7], [2, 6, 2, 2, 7], [7, 1, 7, 4, 7], [7, 1, 7, 1, 7],
    [5, 5, 7, 1, 1], [7, 4, 7, 1, 7], [7, 4, 7, 5, 7], [7, 1, 1, 1, 1],
    [7, 5, 7, 5, 7], [7, 5, 7, 1, 7], [2, 5, 7, 5, 5], [6, 5, 6, 5, 6],
    [7, 4, 4, 4, 7], [6, 5, 5, 5, 6], [7, 4, 6, 4, 7], [7, 4, 6, 4, 4],
]
indices = []
for value in range(256):
    bitmap = [0] + [(a << 5) | (b << 1)
                    for a, b in zip(hex_rows[value >> 4], hex_rows[value & 15])] + [0, 0]
    indices.extend(tile(bitmap))

with Path(sys.argv[2]).open("w") as out:
    out.write("font_tiles:\n")
    for word in normal + big:
        out.write(f"    .long 0x{word:08x}\n")
    out.write("font_tiles_end:\nindex_tiles:\n")
    for word in indices:
        out.write(f"    .long 0x{word:08x}\n")
    out.write("index_tiles_end:\n")
