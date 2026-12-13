#!/usr/bin/env bash
# SPDX-License-Identifier: MPL-2.0
# Regenerate the release icons with rsvg-convert and Python 3 with Pillow.
set -euo pipefail

cd -- "$(dirname -- "$0")/../../assets/icon"
python3 - <<'PY'
from io import BytesIO
from subprocess import check_output

from PIL import Image

ico_sizes = (16, 24, 32, 48, 64, 128, 256)
icns_sizes = (32, 64, 128, 256, 512, 1024)
images = {}
for size in sorted(set(ico_sizes + icns_sizes)):
    source = "topemu-small.svg" if size <= 32 else "topemu.svg"
    png = check_output(["rsvg-convert", "-w", str(size), "-h", str(size), source])
    with Image.open(BytesIO(png)) as image:
        images[size] = image.convert("RGBA")

for size in (256, 512):
    images[size].save(f"topemu-{size}.png")

images[256].save(
    "topemu.ico",
    sizes=[(size, size) for size in ico_sizes],
    append_images=[images[size] for size in ico_sizes if size != 256],
)
images[1024].save("topemu.icns", append_images=[images[size] for size in icns_sizes])
PY
