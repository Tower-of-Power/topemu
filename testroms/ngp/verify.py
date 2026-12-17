#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Check AS output against the manual-derived vectors and the test boot ABI."""

import re
import subprocess
import sys
from pathlib import Path


def check_bytes(label, actual, expected):
    if actual == expected:
        return
    offset = next(
        (i for i, (a, b) in enumerate(zip(actual, expected)) if a != b),
        min(len(actual), len(expected)),
    )
    raise SystemExit(
        f"{label} at +0x{offset:x}: expected {expected[offset:offset + 8].hex(' ')!r}, "
        f"got {actual[offset:offset + 8].hex(' ')!r}"
    )


def check_coverage(source, image):
    offset = 0
    count = 0
    for line in source.read_text().splitlines():
        instruction, marker, encoded = line.partition("; bytes:")
        if marker:
            expected = bytes.fromhex(encoded)
            check_bytes(instruction.strip(), image[offset:offset + len(expected)], expected)
            offset += len(expected)
            count += 1
    check_bytes("coverage tail", image[offset:], b"")
    print(f"Matched {count} instruction vectors ({offset} bytes)")


def check_rejections(asl, source, output):
    result = subprocess.run(
        [asl, "-q", "-o", output, source], capture_output=True, text=True, check=False
    )
    # Each diagnostic must belong to its own instruction.
    expected = [
        (str(number), line.partition("; AS: ")[2])
        for number, line in enumerate(source.read_text().splitlines(), 1)
        if "; AS: " in line
    ]
    actual = re.findall(r"unsupported\.asm\((\d+)\)(?::\d+)?: error: (.+)", result.stderr)
    if result.returncode == 0 or actual != expected:
        raise SystemExit(f"Unexpected AS rejection result ({result.returncode}):\n{result.stderr}")
    print(f"Confirmed {len(actual)} AS rejections")


def main():
    out = Path(sys.argv[1])
    source = Path(__file__).resolve().parent
    check_coverage(source / "coverage.asm", (out / "coverage.bin").read_bytes())
    check_rejections(sys.argv[2], source / "unsupported.asm", out / "unsupported.p")

    # SNK header fields and Toshiba-implied boot instructions. Validate image
    # size, fill, and the linkage from reset vector through the cart pointer.
    header = (
        b" LICENSED BY SNK CORPORATION"
        + bytes.fromhex("40 00 20 00 00 00 00 10")
        + b"TOPEMU HELLO"
        + bytes(16)
    )
    hello = header + bytes.fromhex("F1 00 40 00 A5 68 FE")
    check_bytes("hello.ngc", (out / "hello.ngc").read_bytes(), hello.ljust(0x80000, b"\xff"))

    reset = bytes.fromhex(
        "06 07 47 00 6C 00 00 "
        "08 3C 20 08 3D FF 08 3E 80 08 3F 7F 08 5C FF 08 5D FF "
        "08 68 17 08 69 17 08 6A 10 "
        "F1 00 40 00 00 E2 1C 00 20 20 B0 D8"
    )
    reset = reset.ljust(0xFF00, b"\xff") + bytes.fromhex("00 00 FF 00")
    check_bytes("reset.bin", (out / "reset.bin").read_bytes(), reset.ljust(0x10000, b"\xff"))
    print("Matched the complete hello cartridge and reset images")


if __name__ == "__main__":
    main()
