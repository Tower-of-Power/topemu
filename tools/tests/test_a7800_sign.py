# SPDX-License-Identifier: MPL-2.0
"""Round trips with throwaway keys and tables; vendor tests are env-gated."""

import contextlib
import io
import os
from pathlib import Path
import random
import tempfile
import unittest

from tools import a7800_sign as signer


def probable_prime(value):
    if any(value % small == 0 for small in (2, 3, 5, 7, 11, 13)):
        return False
    odd, twos = value - 1, 0
    while not odd & 1:
        odd //= 2
        twos += 1
    for base in (2, 3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37):
        x = pow(base, odd, value)
        if x in (1, value - 1):
            continue
        for _ in range(twos - 1):
            x = x * x % value
            if x == value - 1:
                break
        else:
            return False
    return True


def throwaway_prime(rng, mod_four):
    while True:
        # Top two bits set, so that p * q is a full 960-bit modulus.
        value = rng.getrandbits(480) | 3 << 478
        value = value - value % 4 + mod_four
        if probable_prime(value):
            return value


def synthetic_image(size=0x4000, first=0xC0, header=b""):
    body = bytearray(random.Random(size).randbytes(size))
    body[-0x80:-8] = bytes(0x78)
    body[-8] = 0xFF
    body[-7] = first | 7
    body[-6:] = (first << 8).to_bytes(2, "little") * 3
    return signer.Image(header + bytes(body))


class RoundTrip(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        rng = random.Random(7800)
        # One prime of each class, to cover both square-root paths.
        cls.p = throwaway_prime(rng, 1)
        cls.q = throwaway_prime(rng, 3)
        cls.modulus = cls.p * cls.q
        cls.table = rng.randbytes(signer.TABLE_LENGTH)

    def signed(self, **shape):
        image = synthetic_image(**shape)
        signer.sign(image, self.p, self.q, self.table)
        return image

    def good(self, image):
        return signer.verify(image, self.modulus, self.table)

    def test_signed_images_verify(self):
        header = b"\x01ATARI7800".ljust(signer.HEADER_LENGTH, b"\0")
        for shape in (
            {},
            {"size": 0x8000, "first": 0x80},
            {"size": 0xC000, "first": 0x40},
            {"size": 0x20000, "header": header},
        ):
            with self.subTest(size=shape.get("size", 0x4000)):
                image = self.signed(**shape)
                self.assertTrue(self.good(image))
                self.assertTrue(self.good(signer.Image(image.data())))
                self.assertEqual(image.header, shape.get("header", b""))

    def test_signing_is_deterministic(self):
        self.assertEqual(self.signed().data(), self.signed().data())

    def test_corruption_fails(self):
        # First covered byte, last hashed page, page $FF, signature.
        for address in (0xC000, 0xFE80, 0xFF10, 0xFFF7):
            with self.subTest(address=hex(address)):
                image = self.signed()
                image.body[image.offset(address)] ^= 1
                self.assertFalse(self.good(image))

    def test_invalidate_fails_signed_and_unsigned(self):
        for image in (self.signed(), synthetic_image()):
            image.invalidate()
            image.first_page()
            self.assertFalse(self.good(image))

    def test_bad_footers_are_rejected(self):
        for address, value in ((0xFFF8, 0xF0), (0xFFF9, 0xC5), (0xFFF9, 0x37)):
            with self.subTest(address=hex(address), value=hex(value)):
                image = synthetic_image()
                image.body[image.offset(address)] = value
                with self.assertRaises(signer.SignError):
                    image.first_page()


class Inputs(unittest.TestCase):
    def test_key_errors_do_not_quote_the_key(self):
        for text in ("p=beefzz\nq=7", "p=beef", "beef=beef", "p=8\nq=beef"):
            with self.subTest(text=text):
                with self.assertRaises(signer.SignError) as caught:
                    signer.parse_key(text)
                self.assertNotIn("beef", str(caught.exception))
        self.assertEqual(signer.parse_key("# test\np = b\nQ=d\n"), (11, 13))

    def test_wrong_bios_is_refused(self):
        with self.assertRaises(signer.SignError):
            signer.read_public(bytes(0x1000))

    def test_missing_bios_is_named(self):
        with tempfile.TemporaryDirectory() as directory:
            rom = Path(directory) / "rom.bin"
            rom.write_bytes(synthetic_image().data())
            saved = os.environ.pop(signer.BIOS_ENV, None)
            errors = io.StringIO()
            try:
                with contextlib.redirect_stderr(errors):
                    status = signer.main(["sign", str(rom), str(rom) + ".out"])
            finally:
                if saved is not None:
                    os.environ[signer.BIOS_ENV] = saved
            self.assertEqual(status, 2)
            self.assertIn(signer.BIOS_ENV, errors.getvalue())


BIOS = os.environ.get(signer.BIOS_ENV)
KEY = os.environ.get(signer.KEY_ENV)
RETAIL = os.environ.get("TOP_A7800_RETAIL_ROM")


class Vendor(unittest.TestCase):
    @unittest.skipUnless(BIOS and RETAIL, "set TOP_A7800_BIOS and TOP_A7800_RETAIL_ROM")
    def test_retail_cartridge_verifies(self):
        modulus, table = signer.read_public(Path(BIOS).read_bytes())
        image = signer.Image(Path(RETAIL).read_bytes())
        self.assertTrue(signer.verify(image, modulus, table))

    @unittest.skipUnless(BIOS and KEY, "set TOP_A7800_BIOS and TOP_A7800_SIGNING_KEY")
    def test_vendor_key_round_trip(self):
        modulus, table = signer.read_public(Path(BIOS).read_bytes())
        p, q = signer.parse_key(Path(KEY).read_text())
        self.assertTrue(p * q == modulus, "key does not match the BIOS")
        image = synthetic_image()
        signer.sign(image, p, q, table)
        self.assertTrue(signer.verify(image, modulus, table))


if __name__ == "__main__":
    unittest.main()
