#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Generate the authored mixed-mode fixture in an empty private directory."""
from binascii import crc_hqx
from pathlib import Path
from struct import pack
import sys


def bcd(n):
    return (n // 10) * 16 + n % 10


def msf(frames):
    return bytes(map(bcd, (frames // 4500, frames // 75 % 60, frames % 75)))


def twice(x):
    return (x << 1) ^ (0x11d if x & 128 else 0)


# Annex A uses the null syndromes at 1 and alpha. For a message
# followed by parity a,b, a+b=S and alpha*a+b=T*alpha^2.
DIV_THREE = {x ^ twice(x): x for x in range(256)}


def parity(message):
    s = t = 0
    for byte in message:
        s ^= byte
        t = twice(t) ^ byte
    a = DIV_THREE[s ^ twice(twice(t))]
    return a, s ^ a


def ecc(sector):
    for lane in (0, 1):
        for col in range(43):
            a, b = parity(sector[12 + lane + 2 * col:2076:86])
            sector[2076 + 2 * col + lane] = a
            sector[2162 + 2 * col + lane] = b
        for row in range(26):
            a, b = parity(sector[12 + lane + 2 * ((44*i + 43*row) % 1118)]
                          for i in range(43))
            sector[2248 + 2 * row + lane] = a
            sector[2300 + 2 * row + lane] = b


def edc(data):
    crc = 0
    for byte in data:
        crc ^= byte
        for _ in range(8):
            crc = (crc >> 1) ^ (0xd8018001 if crc & 1 else 0)
    return pack('<I', crc)


def data_sector(lba, mode, form2=False):
    sec = bytearray(2352)
    sec[1:11] = bytes([255]) * 10
    header = msf(150 + lba) + bytes([mode])
    sec[12:16] = header
    start, end = 16, 2064
    if mode == 2:
        sec[16:24] = bytes([1, 0, 0x28 if form2 else 8, 0]) * 2
        start, end = 24, 2348 if form2 else 2072
    sec[start:end] = bytes((lba + i) % 256 for i in range(end-start))
    sec[start:start+4] = pack('>I', lba)
    if lba == 0:
        sec[start:start+16] = b'SEGADISCSYSTEM  '
        # Authored stand-in entry at payload offset 0x40: MOVEQ #42,D0; RTS.
        sec[start+64:start+68] = bytes.fromhex('702a 4e75')
    sec[end:end+4] = edc(sec[0 if mode == 1 else 16:end])
    if not form2:
        if mode == 2:
            sec[12:16] = bytes(4)
        ecc(sec)
        sec[12:16] = header
    return sec


def subchannel(lba, track, index, origin):
    control = 0x01 if track == 3 else 0x41
    q = bytes([control, bcd(track), bcd(index)]) + msf(abs(lba-origin))
    q += bytes(1) + msf(lba+150)
    q += pack('>H', crc_hqx(q, 0) ^ 0xffff)
    return bytes(((index == 0) << 7) | (((q[i//8] >> (7-i%8)) & 1) << 6)
                 | (1 << ((lba+i) % 6)) for i in range(96))


def generate(out):
    # Stored gap at 8, virtual gap at 16. The audio file starts at LBA 19.
    out.mkdir(parents=True, exist_ok=True)
    if any(out.iterdir()):
        raise ValueError('output directory must be empty')
    cue = """FILE "mode1.bin" BINARY
  TRACK 01 MODE1/2352
    INDEX 01 00:00:00
FILE "xa.bin" BINARY
  TRACK 02 MODE2/2352
    INDEX 00 00:00:00
    INDEX 01 00:00:02
FILE "audio.bin" BINARY
  TRACK 03 AUDIO
    PREGAP 00:00:03
    INDEX 01 00:00:00
"""
    (out/'fixture.cue').write_bytes(cue.encode('ascii'))
    for name, mode, start in [('mode1.bin', 1, 0), ('xa.bin', 2, 8)]:
        with (out/name).open('wb') as data:
            for lba in range(start, start + 8):
                data.write(data_sector(lba, mode, lba >= 12))
    with (out/'audio.bin').open('wb') as audio:
        for lba in range(19, 27):
            for i in range(588):
                sample = (lba-18)*1024 + i
                audio.write(pack('<hh', sample, -sample))
    # Packed P-W sidecar is indexed by logical sector, including virtual gaps.
    with (out/'fixture.sub').open('wb') as sub:
        for lba in range(27):
            track = 1 if lba < 8 else 2 if lba < 16 else 3
            origin = [0, 10, 19][track-1]
            index = 0 if lba < origin else 1
            sub.write(subchannel(lba, track, index, origin))


if __name__ == '__main__':
    generate(Path(sys.argv[1]))
