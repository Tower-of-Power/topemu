#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Check the cartridge-visible layout of an assembled TopEmu 5200 monitor."""

import argparse
from pathlib import Path

ROM_BASE = 0xF800
ROM_SIZE = 0x0800


def check(image: bytes) -> None:
    if len(image) != ROM_SIZE:
        raise ValueError(f"expected {ROM_SIZE} bytes, got {len(image)}")

    def read(address: int, length: int) -> bytes:
        offset = address - ROM_BASE
        return image[offset:offset + length]

    def word(address: int) -> int:
        return int.from_bytes(read(address, 2), "little")

    def expect(address: int, hex_bytes: str, meaning: str) -> None:
        expected = bytes.fromhex(hex_bytes)
        actual = read(address, len(expected))
        if actual != expected:
            raise ValueError(
                f"${address:04X} ({meaning}) expected {expected.hex(' ')}, "
                f"got {actual.hex(' ')}"
            )

    expect(ROM_BASE, "00 00 00 00 00 00 00 00", "blank glyph")
    for code in range(1, 128):
        if not any(read(ROM_BASE + 8 * code, 8)):
            raise ValueError(f"glyph ${code:02X} is blank")

    expect(0xFC00, "6C 00 02", "IRQ vector trampoline")
    expect(0xFC03, "48", "IRQ dispatch saves A")
    expect(0xFCB2, "68 A8 68 AA 68 40", "four interrupt exit entries")
    expect(0xFCB8, "48 8A 48 98 48", "VBI saves A, X, Y")
    expect(0xFCBD, "E6 02", "VBI entry after saving registers")
    expect(0xFD02, "8A 48 98 48", "keypad entry saves X and Y")
    expect(0xFD13, "FF 0B 00 0A 0E 09 08 07 0D 06 05 04 0C 03 02 01",
           "keypad translations")
    expect(0xFD23, "78 D8 A2 FF 9A AD FD BF C9 FF", "reset setup and trailer check")
    expect(0xFD2F, "6C FE BF", "diagnostic handoff")

    expect(0xFD32, "E8", "C019156 clear entry")
    expect(0xFD42, "A9 F8", "standalone prepare and screen entry")
    expect(0xFD32 + 0x20, "A9 3C 85 12 A9 00 85 11 A2 0C A8",
           "patchable page bounds, zero fill value and zero starting offset")
    expect(0xFD32 + 0x35, "D8", "instruction boundary for the RTS patch")
    expect(0xFD42 + 0x123, "BD", "patchable caption source operand")
    caption = word(0xFD42 + 0x124)
    if not ROM_BASE <= caption <= 0xFFF9 - 20:
        raise ValueError(f"caption at ${caption:04X} must be 20 bytes in ROM")
    expect(0xFD42 + 0x126, "9D 94 3C", "caption row destination")
    expect(0xFD42 + 0x132, "AD FC BF 8D A0 3C AD FD BF 8D A1 3C",
           "12-byte patchable year copy")
    expect(0xFD42 + 0x150, "6C FE BF", "patchable cartridge handoff")
    expect(0xFE95, "03 FC B8 FC B2 FC A1 FE 02 FD B2 FC", "default RAM vectors")
    expect(0xFEA1, "48 8A 48 98 48", "DLI saves A, X, Y")
    expect(0xFFF9, "00", "diagnostic checksum base selector")
    nmi = word(0xFFFA)
    if not 0xFC00 <= nmi <= 0xFFF9 - 8:
        raise ValueError(f"NMI vector target ${nmi:04X} is outside monitor code")
    expect(nmi, "2C 0F D4 8D 0F D4", "NMI reads and acknowledges ANTIC status")
    expect(0xFFFC, "23 FD 00 FC", "hardware reset and IRQ vectors")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("image", type=Path)
    args = parser.parse_args()
    try:
        check(args.image.read_bytes())
    except (OSError, ValueError) as error:
        parser.exit(1, f"{args.image}: {error}\n")
    print(f"{args.image}: 2048 bytes, cartridge ABI layout verified")


if __name__ == "__main__":
    main()
