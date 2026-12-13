# SPDX-License-Identifier: 0BSD
"""Pack four authored VBlanks and a stop record into a 128 KiB cart."""

from pathlib import Path
import struct
import sys


def patch(index, tick):
    # Alternate parts and channels every seven operator parameters.
    group, row = divmod(index, 7)
    part = group % 2
    channel = (group // 2) % 3
    operator = (group // 6) % 4
    reg = 0x30 + row * 16 + operator * 4 + channel
    value = (1 + tick, (group + tick) % 64, 31, 8, 4, 0x46, 0)[row]
    return bytes((part * 2, reg, value))


def stream(case, pal):
    for tick in range(4):
        if case == "tone" and tick == 0:
            yield bytes((1, 0, 6))  # silent tick, not a stop record
        elif case == "tone":
            # Tone 1 period, high six bits, then attenuation.
            yield bytes((3, 0, 4, 0x80 + tick, 4, 0x10, 4, 0x94))
        elif case == "plain-bank":
            yield struct.pack("<H", 83)
            for i in range(82 if tick == 0 else 83):
                yield patch(i, tick)
            if tick == 0:
                yield bytes((5, 2))
        elif case == "dense":
            count = 588 if pal else 492
            yield struct.pack("<H", count)
            for i in range(count):
                yield patch(i, tick)
        else:
            count = 226 if pal else 189
            yield struct.pack("<H", count)
            for i in range(count):
                yield bytes((32 + (tick * count + i) % 192,))  # saw
                if tick == 0 and i == 0:
                    yield bytes((0, 0x2B, 0x80))  # enable DAC on the schedule
                elif case == "dac" and tick == 1 and i == 8:
                    yield bytes((4, 0x9F))  # PSG companion at the nominal effect edge
                elif case == "bank" and tick == 0 and i == 63:
                    yield bytes((5, 2))  # $ffff holds bank number
                elif i >= count - 16:
                    yield bytes((6,))  # consecutive DAC data
                else:
                    yield patch(i, tick)
    yield bytes(2)


def pack():
    case, start = sys.argv[1:]
    for region in ("ntsc", "pal"):
        data = b"".join(stream(case, region == "pal"))
        rom = bytearray(128 * 1024)
        code = Path("cart.bin").read_bytes()
        rom[:len(code)] = code
        offset = int(start, 0)
        rom[offset:offset + len(data)] = data
        checksum = sum(word for word, in struct.iter_unpack(">H", rom[512:]))
        struct.pack_into(">H", rom, 0x18e, checksum & 0xffff)
        Path(f"{region}.bin").write_bytes(rom)


if __name__ == "__main__":
    pack()
