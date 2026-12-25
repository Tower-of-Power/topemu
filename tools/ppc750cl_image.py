#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Assemble the public test program ppc750cl.s for a PowerPC 603.

The program is not part of this repository. crates/top-ppc/tests/corpus.rs
names its source and its licence.

LLVM accepts most of the file. This script encodes the string and FPSCR bit
instructions that LLVM lacks for this processor, and replaces the
paired-single instructions, which the 603 does not have and which no enabled
test reaches, with zero words.

Usage: python3 tools/ppc750cl_image.py ppc750cl.s ppc750cl.bin
"""

import re
import subprocess
import sys
import tempfile
from pathlib import Path

INDEXED = {"lswx": 533, "stswx": 661}
FPSCR_BIT = {"mtfsb0.": 70, "mtfsb1.": 38}


def number(operand: str) -> int:
    return int(operand.strip().lstrip("%cfr"))


def encode(match: re.Match) -> str:
    name = match[1]
    operands = [number(part) for part in match[2].split(",")]
    if name in INDEXED:
        d, a, b = operands
        word = 31 << 26 | d << 21 | a << 16 | b << 11 | INDEXED[name] << 1
    elif name == "mcrxr":
        word = 31 << 26 | operands[0] << 23 | 512 << 1
    else:
        word = 63 << 26 | operands[0] << 21 | FPSCR_BIT[name] << 1 | 1
    return f"   .long {word:#x}"


def main() -> None:
    source, image = map(Path, sys.argv[1:])
    text = source.read_text()
    text = re.sub(r"^ *(lswx|stswx|mcrxr|mtfsb[01]\.) +([^#\n]*)", encode, text, flags=re.M)
    # A count of 32 is encoded as 0.
    text = re.sub(r"^( *(?:lswi|stswi) .*),32\b", r"\1,0", text, flags=re.M)
    text = re.sub(r"^ *ps_.*", "   .long 0", text, flags=re.M)
    text = re.sub(r"^ *\.machine.*", "", text, flags=re.M)
    with tempfile.TemporaryDirectory() as folder:
        unit = Path(folder, "unit.o")
        subprocess.run(
            ["llvm-mc", "-triple=powerpc", "-mcpu=750", "-filetype=obj",
             "--defsym", "TEST_PAIRED_SINGLE=0", "-o", unit, "-"],
            input=text, text=True, check=True,
        )
        subprocess.run(["llvm-objcopy", "-O", "binary", "-j", ".text", unit, image], check=True)


if __name__ == "__main__":
    main()
