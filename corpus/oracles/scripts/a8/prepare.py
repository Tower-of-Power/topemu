#!/usr/bin/env python3
"""Verify the supplied raw firmware and prepare private emulator paths."""

import hashlib
import sys
from pathlib import Path


def checked(path, expected):
    data = path.read_bytes()
    if hashlib.sha1(data).hexdigest() != expected:
        raise SystemExit(f"Unexpected firmware SHA-1: {path.name}")
    return data


def main():
    os_a, xl_os, basic_c = (Path(arg).resolve() for arg in sys.argv[1:])
    pal_rom = checked(os_a, "6dd53356159a129ed12367beb3b24a771d41adb0")
    xl_rom = checked(xl_os, "ae4f523ba08b6fd59f3cae515a2b2410bbd98f55")
    basic = checked(basic_c, "3693c9cb9bf3b41bae1150f7a8264992468fc8c0")

    pal = Path("roms/a800pal")
    pal.mkdir(parents=True)
    (pal / "co12399b.rom").write_bytes(pal_rom[:0x800])
    (pal / "co15199.rom").write_bytes(pal_rom[0x800:0x1800])
    (pal / "co15299.rom").write_bytes(pal_rom[0x1800:])

    xl = Path("roms/a800xl")
    xl.mkdir()
    (xl / "co61598b.rom").write_bytes(xl_rom)
    xe = Path("roms/a130xe")
    xe.mkdir()
    (xe / "co24947a.rom").write_bytes(basic)
    (xe / "co61598b.rom").write_bytes(xl_rom)

    Path("atari800.cfg").write_text(
        f"Atari800 configuration file\nROM_OS_A_PAL={os_a}\n"
        f"ROM_OS_BB01R2={xl_os}\nROM_BASIC_C={basic_c}\n",
        encoding="utf-8",
    )


if __name__ == "__main__":
    main()
