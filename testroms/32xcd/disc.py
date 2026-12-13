#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Build a one-track authored raw Mode 1 disc with the Mega CD sector encoder."""
from pathlib import Path
import runpy
from struct import pack_into
import sys

mcd = runpy.run_path(str(Path(__file__).resolve().parent.parent / "mcd" / "disc.py"))
SECTOR_SIZE = 2048


def raw_sector(lba, payload):
    if len(payload) != SECTOR_SIZE:
        raise ValueError(f"incorrect payload size at LBA {lba}")
    sector = bytearray(2352)
    sector[1:11] = b"\xff" * 10
    sector[12:16] = mcd["msf"](150 + lba) + b"\x01"
    sector[16:2064] = payload
    sector[2064:2068] = mcd["edc"](sector[:2064])
    mcd["ecc"](sector)
    return sector


def generate(work, out, *, pure_only=False):
    header = bytearray(SECTOR_SIZE)
    header[:16] = b"SEGADISCSYSTEM  "
    header[0x10:0x1b] = b"TOP C2 DISC"
    header[0x20:0x2a] = b"TOP32XCD  "
    pack_into(">4I", header, 0x30, 0x2000, SECTOR_SIZE, 0, 0)
    pack_into(">4I", header, 0x40, 0x2800, SECTOR_SIZE, 0, 0)
    header[0x100:0x110] = b"SEGA 32X        "
    header[0x150:0x168] = b"TOWER OF POWER C2 DISC  "
    header[0x190] = ord("J")
    header[0x1f0] = ord("U")
    ip = (work / "ip.bin").read_bytes()
    sp = (work / "sp.bin").read_bytes()
    sh = (work / "sh-payload.bin").read_bytes()
    if len(ip) != SECTOR_SIZE or len(sp) > SECTOR_SIZE or len(sh) != 2 * SECTOR_SIZE:
        raise ValueError("IP, SP or SH payload does not fit its disc extent")

    blank = bytes(SECTOR_SIZE)
    sectors = [header, blank, blank, blank, ip, sp.ljust(SECTOR_SIZE, b"\0"),
               sh[:SECTOR_SIZE], sh[SECTOR_SIZE:]]
    sectors.extend([blank] * 8)  # let the bootstrap pause before lead-out
    write_disc(out, "pure-disc", sectors)
    if pure_only:
        return
    header = bytearray(header)
    header[0x150:0x168] = b"TOWER OF POWER C9A DISC "
    sectors[0] = header
    sectors[4] = (work / "pcb-ip.bin").read_bytes()
    write_disc(out, "pcb-boot-stack", sectors)


def write_disc(out, name, sectors):
    (out / f"{name}.bin").write_bytes(
        b"".join(raw_sector(lba, payload) for lba, payload in enumerate(sectors))
    )
    (out / f"{name}.cue").write_bytes(
        f'FILE "{name}.bin" BINARY\n'.encode("ascii")
        + b'  TRACK 01 MODE1/2352\n'
        + b'    INDEX 01 00:00:00\n'
    )


if __name__ == "__main__":
    generate(Path(sys.argv[1]), Path(sys.argv[2]), pure_only="--pure-only" in sys.argv[3:])
