#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Writes the Mode 2 sector vectors of crates/top-disc.

Usage: tools/disc_mode2_vectors.py [--check]

Works from the published definitions only (Green Book II.4.2, II.4.7 and
II.4.8) and shares no method with the Rust code. The detection code is a long
division of the whole message as one polynomial. The two parity symbols of a
code word come from solving the parity check equations by trying every first
symbol. The data bytes are a linear congruential sequence, not disc contents.
"""

import hashlib
import pathlib
import sys

OUT = pathlib.Path(__file__).parent.parent / "crates/top-disc/src/vectors.rs"
SYNC = [0] + [255] * 10 + [0]


def data(count):
    x, out = 1, []
    for _ in range(count):
        x = (x * 25173 + 13849) % 65536
        out.append(x >> 8)
    return out


def carryless(a, b):
    product = 0
    while b:
        if b & 1:
            product ^= a
        a, b = a << 1, b >> 1
    return product


GENERATOR = carryless(0x18005, 0x10007)


def detection(message):
    """The remainder; the first bit on the disc is the highest power."""
    bits = "".join(f"{byte:08b}"[::-1] for byte in message) + "0" * 32
    value, length = int(bits, 2), len(bits)
    for top in range(length - 1, 31, -1):
        if value >> top & 1:
            value ^= GENERATOR << (top - 32)
    bits = f"{value:032b}"
    return [int(bits[i : i + 8][::-1], 2) for i in range(0, 32, 8)]


def times(a, b):
    product = carryless(a, b)
    for top in range(15, 7, -1):
        if product >> top & 1:
            product ^= 0x11D << (top - 8)
    return product


PRODUCT = [[times(a, b) for b in range(256)] for a in range(256)]
POWER = [1]
while len(POWER) < 45:
    POWER.append(PRODUCT[POWER[-1]][2])


def parity(word):
    """Two symbols that satisfy both rows of the parity check matrix."""
    size = len(word) + 2
    plain = weighted = 0
    for i, symbol in enumerate(word):
        plain ^= symbol
        weighted ^= PRODUCT[POWER[size - 1 - i]][symbol]
    found = [a for a in range(256) if PRODUCT[2][a] ^ plain ^ a == weighted]
    assert len(found) == 1
    return found[0], plain ^ found[0]


def form1(header, subheader):
    sector = SYNC + [0] * 4 + subheader * 2 + data(2048)
    sector += detection(sector[16:]) + [0] * 276
    for lane in range(2):
        plane = [sector[12 + lane + 2 * n] for n in range(1170)]
        for n in range(43):
            word = [plane[43 * m + n] for m in range(24)]
            plane[1032 + n], plane[1075 + n] = parity(word)
        for n in range(26):
            word = [plane[(44 * m + 43 * n) % 1118] for m in range(43)]
            plane[1118 + n], plane[1144 + n] = parity(word)
        for n in range(1170):
            sector[12 + lane + 2 * n] = plane[n]
    sector[12:16] = header
    return sector


def form2(header, subheader):
    sector = SYNC + header + subheader * 2 + data(2324)
    return sector + detection(sector[16:])


def scrambled(sector):
    """The register as a sequence: s(n + 15) = s(n + 1) + s(n)."""
    bits = [1] + [0] * 14
    while len(bits) < 2340 * 8:
        bits.append(bits[-15] ^ bits[-14])
    out = list(sector)
    for i, bit in enumerate(bits):
        out[12 + i // 8] ^= bit << (i % 8)
    return out


def rows(values):
    text = [f"0x{value:02x}," for value in values]
    return "\n".join("    " + " ".join(text[i : i + 16]) for i in range(0, len(text), 16))


def array(name, values):
    if len(values) <= 4:
        text = ", ".join(f"0x{value:02x}" for value in values)
        return f"pub const {name}: [u8; {len(values)}] = [{text}];\n"
    return f"pub const {name}: [u8; {len(values)}] = [\n{rows(values)}\n];\n"


def main():
    one = form1([0x00, 0x02, 0x16, 2], [1, 5, 0x08, 0])
    two = form2([0x12, 0x34, 0x56, 2], [1, 5, 0x64, 1])
    parts = [
        ("FORM1_EDC", one[2072:2076]),
        ("FORM1_SHA256", list(hashlib.sha256(bytes(one)).digest())),
        ("FORM2_EDC", two[2348:]),
        ("SCRAMBLED_SHA256", list(hashlib.sha256(bytes(scrambled(one))).digest())),
    ]
    text = "// SPDX-License-Identifier: MPL-2.0\n"
    text += "//! Written by `tools/disc_mode2_vectors.py`; do not edit.\n\n"
    text += "\n".join(array(name, values) for name, values in parts)
    if "--check" in sys.argv[1:]:
        if OUT.read_text() != text:
            sys.exit(f"{OUT} is out of date")
    else:
        OUT.write_text(text)


main()
