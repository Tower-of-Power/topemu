# SPDX-License-Identifier: MPL-2.0
"""Expand our existing authored 5x7 font to normal and double-size tiles."""
import re
import sys
from pathlib import Path

rows = []
for line in Path(sys.argv[1]).read_text().splitlines():
    match = re.match(r"\s+glyph ([0-9,]+)", line)
    if match:
        rows.append([0] + [int(n) << 2 for n in match[1].split(",")])

# Original comma, used between the last event coordinates.
rows[ord(",") - 32] = [0, 0, 0, 0, 0, 0, 12, 8]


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
# Crosshair and trail use color 2, contrasting with the white text.
# Explicit original 8x8 patterns; the cross centre is (3,3).
cross = [0x00020000, 0x00020000, 0x00020000, 0x22222220,
         0x00020000, 0x00020000, 0x00020000, 0]
dot = [0, 0, 0x00022000, 0x00022000, 0, 0, 0, 0]
with Path(sys.argv[2]).open("w") as out:
    out.write("font_tiles:\n")
    for word in normal + big + cross + dot:
        out.write(f"    .long 0x{word:08x}\n")
    out.write("font_tiles_end:\n")
