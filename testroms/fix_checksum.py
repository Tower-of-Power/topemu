# SPDX-License-Identifier: MPL-2.0
"""Set the Sega cartridge header checksum after linking."""
import struct
import sys
from pathlib import Path

path = Path(sys.argv[1])
image = bytearray(path.read_bytes())
checksum = sum(word for (word,) in struct.iter_unpack(">H", image[0x200:]))
struct.pack_into(">H", image, 0x18E, checksum & 0xFFFF)
path.write_bytes(image)
