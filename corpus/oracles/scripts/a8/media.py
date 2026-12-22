#!/usr/bin/env python3
"""Build original single-density probe images in the caller's scratch directory."""

import struct
import sys
from pathlib import Path


SECTOR_SIZE = 128
SECTORS_PER_TRACK = 18
TRACKS = 40


def atx_track(number, data):
    list_size = 8 + SECTORS_PER_TRACK * 8
    # Track header, sector list, data chunk, end marker.
    payload_start = 32 + list_size + 8
    track_size = payload_start + len(data) + 8
    header = struct.pack("<IHHBBH8xI8x", track_size, 0, 0, number,
                         0, SECTORS_PER_TRACK, 32)
    entries = b"".join(
        struct.pack("<BBHI", index + 1, 0, index * 1400,
                    payload_start + index * SECTOR_SIZE)
        for index in range(SECTORS_PER_TRACK)
    )
    return (header + struct.pack("<IB3x", list_size, 1) + entries
            + struct.pack("<IB3x", len(data) + 8, 0) + data + bytes(8))


def main():
    boot = Path(sys.argv[1]).read_bytes()
    if len(boot) > SECTOR_SIZE:
        raise SystemExit("Boot program exceeds one sector")
    sector_two = bytes((0x1B + index * 13) & 0xFF for index in range(SECTOR_SIZE))
    disk_size = SECTOR_SIZE * SECTORS_PER_TRACK * TRACKS
    disk = (boot.ljust(SECTOR_SIZE, b"\0") + sector_two).ljust(disk_size, b"\0")
    Path("probe.atr").write_bytes(struct.pack("<HHH10x", 0x0296, disk_size // 16,
                                              SECTOR_SIZE) + disk)
    track_size = SECTOR_SIZE * SECTORS_PER_TRACK
    tracks = b"".join(atx_track(index, disk[index * track_size:(index + 1) * track_size])
                      for index in range(TRACKS))
    Path("probe.atx").write_bytes(
        struct.pack("<4sHH20xII12x", b"AT8X", 1, 1, 48, 48 + len(tracks)) + tracks
    )


if __name__ == "__main__":
    main()
