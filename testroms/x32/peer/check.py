#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Check the MD's SRAM receipt from the two authored SH programs."""
import argparse
from pathlib import Path
import struct


def check(data, mode):
    if len(data) < 65 or data[64] != 0xa5:
        raise ValueError("missing final MD acknowledgement")
    words = struct.unpack_from(">16I", data)
    expected = (0, 0, 0x11223344, 0x11223344,
                0x80, 0x5a35, 2, 0, 0, 0x11223344, 0xeeddccbb, 0x11223344)
    if words[:4] + words[6:14] != expected:
        raise ValueError(f"cache, lane or DMA signature mismatch: {words}")
    if words[4:6] not in ((0, 1), (1, 0)):
        raise ValueError(f"TAS did not have exactly one winner: {words[4:6]}")
    hot, direct = words[14:]
    if mode == "interpreter" and (min(hot, direct) == 0 or abs(hot - direct) > 1):
        raise ValueError(f"extra direct SDRAM latency: hot={hot}, direct={direct}")
    print(f"TAS master/slave={words[4:6]}, FRC hot/direct={words[14:]}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=["interpreter", "recompiler"])
    parser.add_argument("save", type=Path)
    args = parser.parse_args()
    check(args.save.read_bytes(), args.mode)
