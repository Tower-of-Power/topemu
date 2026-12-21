#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Sign and verify Atari 7800 cartridge images for project-authored test ROMs.

Written from the "Cartridge signature (NTSC)" section of
crates/top-core/src/a7800/board.rs. No vendor value lives here: the modulus and
the substitution table are read from the user's NTSC BIOS, and the two factors
from the user's key file. The key is never printed.
"""

import argparse
import hashlib
import os
from pathlib import Path
import sys
import tempfile

BIOS_ENV = "TOP_A7800_BIOS"
KEY_ENV = "TOP_A7800_SIGNING_KEY"

BIOS_SHA1 = "d9d134bb6b36907c615a594cc7688f7bfcef5b43"
BIOS_BASE = 0xF000
TABLE_ADDRESS = 0xF52E
TABLE_LENGTH = 264
MODULUS_ADDRESS = 0xFED5

SIGNATURE_LENGTH = 120
HEADER_LENGTH = 128
HEADER_MAGIC = b"ATARI7800"


class SignError(Exception):
    """A problem with the image, the BIOS or the key."""


def read_public(bios):
    """Return (modulus, table) from the bytes of the NTSC BIOS."""
    if hashlib.sha1(bios).hexdigest() != BIOS_SHA1:
        raise SignError(f"not the NTSC 7800 BIOS with SHA-1 {BIOS_SHA1}")
    table = bios[TABLE_ADDRESS - BIOS_BASE :][:TABLE_LENGTH]
    modulus = bios[MODULUS_ADDRESS - BIOS_BASE :][:SIGNATURE_LENGTH]
    return int.from_bytes(modulus, "big"), bytes(table)


def parse_key(text):
    """Return (p, q) from `p=<hex>` and `q=<hex>` lines; `#` starts a comment."""
    values = {}
    for line in text.splitlines():
        line = line.split("#", 1)[0].strip()
        if not line:
            continue
        name, separator, digits = line.partition("=")
        name = name.strip().lower()
        # Errors never quote the line: it holds key material.
        if not separator or name not in ("p", "q") or name in values:
            raise SignError("key file: expected one `p=<hex>` and one `q=<hex>` line")
        try:
            values[name] = int(digits.strip(), 16)
        except ValueError:
            raise SignError(f"key file: `{name}` is not hexadecimal") from None
    if set(values) != {"p", "q"}:
        raise SignError("key file: expected one `p=<hex>` and one `q=<hex>` line")
    p, q = values["p"], values["q"]
    if p == q or p < 3 or q < 3 or not p & q & 1:
        raise SignError("key file: `p` and `q` must be two different odd primes")
    return p, q


class Image:
    """A cartridge image, with an optional 128-byte .a78 header kept as is.

    Images up to 48 KiB end at $FFFF. Of a larger image only the last 16 KiB
    is taken to be visible to the BIOS, at $C000.
    """

    def __init__(self, data):
        headered = data[1 : 1 + len(HEADER_MAGIC)] == HEADER_MAGIC
        self.header = bytes(data[:HEADER_LENGTH]) if headered else b""
        self.body = bytearray(data[len(self.header) :])
        if not self.body or len(self.body) % 0x1000:
            raise SignError("cartridge body must be a non-zero multiple of 4 KiB")
        self.base = 0x10000 - len(self.body) if len(self.body) <= 0xC000 else 0xC000

    def offset(self, address):
        return len(self.body) - (0x10000 - address)

    def read(self, address, length=1):
        start = self.offset(address)
        return self.body[start : start + length]

    def first_page(self):
        """Check the footer as the BIOS does and return the first covered page."""
        low_key, start = self.read(0xFFF8, 2)
        first = start & 0xF0
        reset = int.from_bytes(self.read(0xFFFC, 2), "little")
        if low_key & 0xF1 != 0xF1:
            raise SignError("footer: $FFF8 needs high nibble F and bit 0 set")
        if start & 0x0F not in (3, 7):
            raise SignError("footer: $FFF9 low nibble must be 3 or 7")
        if first < 0x40 or first << 8 < self.base:
            raise SignError("footer: $FFF9 names a page outside the image")
        if reset < first << 8:
            raise SignError("footer: reset vector is below the first covered page")
        return first

    def signature(self):
        return int.from_bytes(self.read(0xFF80, SIGNATURE_LENGTH), "big")

    def set_signature(self, value):
        start = self.offset(0xFF80)
        self.body[start : start + SIGNATURE_LENGTH] = value.to_bytes(
            SIGNATURE_LENGTH, "big"
        )

    def invalidate(self):
        """Flip the lowest signature bit; the footer stays valid."""
        self.body[self.offset(0xFFF7)] ^= 1

    def data(self):
        return self.header + bytes(self.body)


def cartridge_hash(image, table):
    """Return H, the 120-byte value the signature has to square to."""
    if len(table) != TABLE_LENGTH:
        raise SignError(f"substitution table must be {TABLE_LENGTH} bytes")
    first = image.first_page()
    work = bytearray(image.read(0xFF00, 0x100))
    work[0x80:0xF8] = bytes(0x78)
    work[0xF8] = 0xFF
    accumulator, carry = 0, 1

    def page_step(page, table_offset):
        nonlocal accumulator, carry
        data = image.read(page << 8, 0x100)
        for i in range(0x100):
            total = accumulator + work[i] + carry
            total = (total & 0xFF) + data[i] + (total >> 8)
            carry = total >> 8
            accumulator = table[table_offset + (total & 0xFF)]
            work[i] = accumulator

    for page in range(first, 0xFF):
        page_step(page, 0)
        carry = 0
    carry = 1
    for _ in range(2):
        for i in range(0x100):
            total = work[i] << 1 | carry
            work[i] = total & 0xFF
            carry = total >> 8
    for page in range(0xFE, first - 1, -1):
        page_step(page, 8)
        carry = 1

    digest = bytearray(
        work[i] ^ work[i + 0x50] ^ work[i + 0x88] for i in range(SIGNATURE_LENGTH)
    )
    digest[0] &= 0x07
    digest[4] = 0
    return bytes(digest)


def verify(image, modulus, table):
    """True when the image's signature is good under (modulus, table)."""
    expected = cartridge_hash(image, table)
    square = bytearray(
        pow(image.signature(), 2, modulus).to_bytes(SIGNATURE_LENGTH, "big")
    )
    square[0] &= 0x07
    square[4] = 0
    return bytes(square) == expected


def square_root(value, prime):
    """A square root of value modulo an odd prime, or None (Tonelli-Shanks)."""
    value %= prime
    if value == 0:
        return 0
    if pow(value, (prime - 1) // 2, prime) != 1:
        return None
    if prime % 4 == 3:
        return pow(value, (prime + 1) // 4, prime)
    odd, twos = prime - 1, 0
    while not odd & 1:
        odd //= 2
        twos += 1
    non_residue = 2
    while pow(non_residue, (prime - 1) // 2, prime) != prime - 1:
        non_residue += 1
    factor = pow(non_residue, odd, prime)
    root = pow(value, (odd + 1) // 2, prime)
    error = pow(value, odd, prime)
    while error != 1:
        order, power = 0, error
        while power != 1:
            power = power * power % prime
            order += 1
        step = pow(factor, 1 << (twos - order - 1), prime)
        twos, factor = order, step * step % prime
        root = root * step % prime
        error = error * factor % prime
    return root


def sign(image, p, q, table):
    """Store a signature in the image, for the modulus p * q.

    The result depends only on the arguments: publishing two different roots
    of one value would give the factors away.
    """
    modulus = p * q
    if modulus.bit_length() > SIGNATURE_LENGTH * 8:
        raise SignError("modulus is wider than the signature field")
    digest = bytearray(cartridge_hash(image, table))
    for filler in range(0x100):
        digest[4] = filler
        value = int.from_bytes(digest, "big")
        root_p = square_root(value, p)
        root_q = square_root(value, q)
        if root_p is None or root_q is None:
            continue
        inverse = pow(p, -1, q)
        root = min(
            a + p * ((b - a) * inverse % q)
            for a in (root_p, p - root_p)
            for b in (root_q, q - root_q)
        )
        image.set_signature(root)
        if not verify(image, modulus, table):
            raise SignError("the new signature does not verify; check the key")
        return
    raise SignError("no square found for this image; change a covered byte")


def required_file(argument, variable, what):
    path = argument or os.environ.get(variable)
    if not path:
        raise SignError(f"{what} missing: set {variable} or pass the option")
    try:
        return Path(path).read_bytes()
    except OSError as error:
        raise SignError(f"cannot read the {what}: {error.strerror}") from None


def write_atomic(path, data):
    path = Path(path)
    descriptor, temporary = tempfile.mkstemp(dir=path.parent, prefix=".a7800-")
    try:
        os.fchmod(descriptor, 0o644)
        with os.fdopen(descriptor, "wb") as stream:
            stream.write(data)
        os.replace(temporary, path)
    finally:
        Path(temporary).unlink(missing_ok=True)


def run(arguments):
    image = Image(Path(arguments.input).read_bytes())
    if arguments.command == "invalidate":
        image.first_page()
        image.invalidate()
        write_atomic(arguments.output, image.data())
        return 0
    modulus, table = read_public(
        required_file(arguments.bios, BIOS_ENV, "NTSC BIOS")
    )
    if arguments.command == "verify":
        good = verify(image, modulus, table)
        print("signature good" if good else "signature BAD")
        return 0 if good else 1
    key = required_file(arguments.key, KEY_ENV, "signing key")
    p, q = parse_key(key.decode("ascii", "replace"))
    if p * q != modulus:
        raise SignError("the signing key does not match the BIOS modulus")
    sign(image, p, q, table)
    write_atomic(arguments.output, image.data())
    return 0


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    commands = parser.add_subparsers(dest="command", required=True)
    for name, text in (
        ("sign", "write a signed copy of an image"),
        ("verify", "check the signature of an image"),
        ("invalidate", "write a copy with a bad signature (needs no key or BIOS)"),
    ):
        command = commands.add_parser(name, help=text)
        command.add_argument("input")
        if name != "verify":
            command.add_argument("output")
        if name != "invalidate":
            command.add_argument("--bios", help=f"NTSC BIOS (default: ${BIOS_ENV})")
        if name == "sign":
            command.add_argument("--key", help=f"key file (default: ${KEY_ENV})")
    try:
        return run(parser.parse_args(argv))
    except (SignError, OSError) as error:
        print(f"a7800_sign: {error}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())
