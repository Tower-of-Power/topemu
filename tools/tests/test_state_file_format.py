# SPDX-License-Identifier: MPL-2.0
"""docs/specs/STATE-FILE-FORMAT.md against the bytes the core writes.

`tools/state_file_format.py` is written from the document. Here it rebuilds
the frozen synthetic fixture of `crates/top-state` and the layout digests
in `schemas/*.lock`. Run with:
    python3 -m unittest discover -s tools/tests -v
"""

import importlib.util
import sys
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent.parent
_SPEC = importlib.util.spec_from_file_location(
    "state_file_format", ROOT / "tools" / "state_file_format.py"
)
fmt = importlib.util.module_from_spec(_SPEC)
sys.modules["state_file_format"] = fmt
_SPEC.loader.exec_module(fmt)

ZERO = bytes(4)
EPOCH, SCHEMA = 4, 0xCC1A5DCD11754594
V1 = [(1, "u16", None), (2, "bool", None)]
V2 = [(1, "u16", None), (3, "bool", None)]
ADDRESS = [
    (1, "u16", None),
    (2, "u64", None),
    (3, "u32", None),
    (4, "u8", None),
    (5, "u16", None),
    (6, "u8", None),
]
# The toy CPU of crates/top-state/tests/file.rs: its `pc` indexes a table.
TOY_CPU = [(1, [(1, "u16", None), (2, "u16", "index"), (3, "u16", None)], None), (2, ADDRESS, None)]


def lock():
    rows = {}
    for path in sorted((ROOT / "schemas").glob("*.lock")):
        if path.name.startswith(".") or path.is_symlink() or not path.is_file():
            continue
        for line in path.read_text(encoding="utf-8").splitlines():
            if not line.strip() or line.lstrip().startswith("#"):
                continue
            tag, version, digest = line.split()
            key = bytes.fromhex(tag), int(version)
            if key in rows:
                raise ValueError(f"duplicate layout in {path}: {line}")
            rows[key] = int(digest, 16)
    return rows


def fixture():
    path = ROOT / "crates/top-state/tests/fixtures/test-v2.hex"
    return bytes.fromhex("".join(path.read_text(encoding="utf-8").split()))


class StateFileFormat(unittest.TestCase):
    def test_xxh64_published_vectors(self):
        self.assertEqual(fmt.xxh64(b""), 0xEF46DB3751D8E999)
        self.assertEqual(fmt.xxh64(b"a"), 0xD24EC4F1A98C6E5B)
        self.assertEqual(fmt.xxh64(b"abc"), 0x44BC2CF5AD770999)
        text = b"Nobody inspects the spammish repetition"
        self.assertEqual(fmt.xxh64(text), 0xFBCEA83C8A378BF1)

    def test_layout_digests_are_the_locked_ones(self):
        rows = lock()
        self.assertEqual(rows[(b"IDEN", 1)], fmt.IDENTITY_LAYOUT)
        self.assertEqual(rows[(b"END ", 1)], fmt.END_LAYOUT)
        self.assertEqual(rows[(b"MEM ", 1)], fmt.BLOCK_LAYOUT)
        self.assertEqual(rows[(b"TEST", 1)], fmt.xxh64(fmt.descriptor(V1)))
        self.assertEqual(rows[(b"TEST", 2)], fmt.xxh64(fmt.descriptor(V2)))
        self.assertEqual(rows[(b"TCPU", 1)], fmt.xxh64(fmt.descriptor(TOY_CPU)))

    def test_the_fixture_is_what_the_document_describes(self):
        identity = fmt.identity(
            EPOCH,
            SCHEMA,
            major=1,
            release=7,
            seed=0x546F7765724F6650,
            profile=0,
            fields=[(b"region", b"PAL")],
            media=[(bytes([7] * 32), 135)],
            fingerprint=bytes([7] * 16),
            cut=(0, 0),
        )
        scalars = fmt.field(1, "u16", fmt.be(931, 2)) + fmt.field(2, "bool", fmt.be(1, 1))
        base = bytes([0xA7] * 135)
        image = (
            fmt.header(EPOCH, SCHEMA)
            + fmt.chunk(b"IDEN", ZERO, 0, 1, fmt.IDENTITY_LAYOUT, identity)
            + fmt.chunk(b"TEST", ZERO, 1, 1, fmt.xxh64(fmt.descriptor(V1)), scalars)
            + fmt.chunk(b"MEM\x01", ZERO, 2, 1, fmt.BLOCK_LAYOUT, fmt.block(1, 0, bytes(4099)))
            + fmt.chunk(b"MEM\x02", ZERO, 2, 1, fmt.BLOCK_LAYOUT, fmt.block(2, 2, base, base))
            + fmt.chunk(b"END ", ZERO, 0, 1, fmt.END_LAYOUT, fmt.be(4, 4))
        )
        self.assertEqual(image, fixture())

    def test_reading_the_fixture(self):
        image = fixture()
        rows = fmt.chunks(image)
        self.assertEqual([row[0] for row in rows], [b"IDEN", b"TEST", b"MEM\x01", b"MEM\x02"])
        self.assertEqual([row[2] for row in rows], [0, 1, 2, 2])
        for cut in (len(image) - 1, 40, 22):
            with self.assertRaises(ValueError):
                fmt.chunks(image[:cut])
        with self.assertRaises(ValueError):
            fmt.chunks(image + b"\x00")
        flipped = bytearray(image)
        flipped[60] ^= 1
        with self.assertRaises(ValueError):
            fmt.chunks(bytes(flipped))

    def test_obsolete_container_version_is_refused(self):
        image = fixture()
        with self.assertRaisesRegex(ValueError, "unsupported File version 1"):
            fmt.chunks(image[:4] + fmt.be(1, 2) + image[6:])

    def test_absent_continuation_has_one_encoding(self):
        absent = fmt.continuation()
        self.assertEqual(len(absent), 60)
        self.assertEqual(absent[42], 255)
        with self.assertRaisesRegex(ValueError, "noncanonical"):
            fmt.continuation(form=1)
        self.assertNotEqual(fmt.continuation(segment=0), absent)

    def test_blocks(self):
        # One changed byte of a patched block: a bit, a cell, and no base byte.
        base = bytes([0xA7] * 135)
        data = bytearray(base)
        data[130] ^= 0x19
        patch = fmt.block(2, 2, bytes(data), base)
        self.assertEqual(patch[:8], bytes([2, 2, 0, 0, 0, 135, 1, 0b100]))
        self.assertEqual(patch[8:], bytes([0, 0, 0x19, 0, 0, 0, 0]))
        # A page block: only the page with a non-zero byte is stored.
        ram = bytearray(4099)
        ram[4097] = 5
        pages = fmt.block(1, 0, bytes(ram))
        self.assertEqual(pages[:8], bytes([1, 0, 0, 0, 0x10, 3, 0, 0b10]))
        self.assertEqual(pages[8:], bytes([0, 5, 0]))


if __name__ == "__main__":
    unittest.main()
