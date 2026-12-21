#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Verify project-authored PC Engine fixtures from their linked images."""

import argparse
from pathlib import Path


def verify_hucard(image: bytes) -> None:
    if len(image) != 0x2000:
        raise ValueError("HuCard fixture must be exactly one bank")
    reset = int.from_bytes(image[-2:], "little")
    if reset != 0xE005 or image[reset - 0xE000] != 0x78:  # SEI
        raise ValueError("HuCard reset vector must point to the mailbox routine")
    if image[:5] != b"TOP\x01\x42":
        raise ValueError("HuCard mailbox result bytes differ from TOP 01 42")


def verify_cd(image: bytes) -> None:
    sector_size = 2048
    if len(image) != 3 * sector_size:
        raise ValueError("CD skeleton must have three cooked sectors")
    if any(image[:sector_size]):
        raise ValueError("CD skeleton must leave the IPL sector zero-filled")
    record = image[sector_size : 2 * sector_size]
    if record[:8] != bytes.fromhex("00 00 02 01 00 40 05 40"):
        raise ValueError("CD boot record must load sector 2 at $4000 and enter at $4005")
    if record[0x20:0x38] != b"PC Engine CD-ROM SYSTEM\0":
        raise ValueError("CD boot record is missing the system identifier")
    boot = image[2 * sector_size :]
    if boot[:5] != b"TOP\x01\x43" or boot[5] != 0x78:  # SEI
        raise ValueError("CD mailbox fixture must contain TOP 01 43 followed by its entry")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path)
    args = parser.parse_args()
    verify_hucard((args.out / "mailbox.pce").read_bytes())
    verify_cd((args.out / "cd-boot.bin").read_bytes())
