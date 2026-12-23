# SPDX-License-Identifier: MPL-2.0
"""Exercise the census using synthetic headers and zero-filled payloads."""

import io
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

from tools import nes_census as census


SCRIPT = Path(census.__file__).resolve()
CORE = (0, 1, 2, 3, 4, 7, 9, 10, 11, 21, 22, 23, 25, 34, 66, 69, 71, 155, 206)
EXPANSION = (5, 19, 24, 26, 85)


def ines(mapper=0, submapper=0, *, nes2=False, console=0, timing=0):
    header = bytearray(b"NES\x1a" + bytes(12))
    header[4] = 1
    header[6] = (mapper & 15) << 4
    header[7] = (mapper & 0xF0) | console
    if nes2:
        header[7] |= 8
        header[8] = (submapper << 4) | (mapper >> 8)
        header[12] = timing
    else:
        header[9] = timing
    return header


def chunk(kind, data):
    return kind + len(data).to_bytes(4, "little") + data


def unif(board=b"NES-NROM-128\0", *, extra=b""):
    return b"UNIF" + bytes(28) + chunk(b"MAPR", board) + extra + chunk(b"PRG0", bytes(16))


def disk(side_size, block_offset):
    data = bytearray(side_size)
    data[:15] = b"\x01*NINTENDO-HVC*"
    data[block_offset] = 2
    return data


class CensusTests(unittest.TestCase):
    def setUp(self):
        scratch = tempfile.TemporaryDirectory(prefix="PRIVATE_ROOT_672_")
        self.addCleanup(scratch.cleanup)
        self.root = Path(scratch.name)

    def write(self, name, data, size=None):
        path = self.root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        with path.open("wb") as stream:
            stream.write(data)
            if size is not None:
                stream.truncate(size)
        return path

    def summary(self):
        return census.report(census.scan(self.root))

    def launch(self, *args, root=None):
        env = os.environ.copy()
        env.pop("TOP_NES_SET_DIR", None)
        if root is not None:
            env["TOP_NES_SET_DIR"] = str(root)
        return subprocess.run(
            [sys.executable, str(SCRIPT), *args],
            env=env, capture_output=True, text=True, check=False,
        )

    def assert_count(self, report, section, label, count):
        self.assertEqual(report[section][label]["count"], count)

    def test_all_tier_1_mappers_and_tier_2(self):
        for mapper in (*CORE, *EXPANSION, 8, 118, 0xABC, 0xFFF):
            self.write(f"{mapper}.NeS", ines(mapper, 15, nes2=True), 16 + 16_384)
        summary = self.summary()
        for mapper in (*CORE, *EXPANSION, 8, 118, 0xABC, 0xFFF):
            with self.subTest(mapper=mapper):
                self.assert_count(summary, "mappers", str(mapper), 1)
                self.assert_count(summary, "submappers", f"{mapper}:15", 1)
        self.assert_count(summary, "tiers", "Tier 1 Core", len(CORE))
        self.assert_count(summary, "tiers", "Tier 1 Expansion Audio", len(EXPANSION))
        self.assert_count(summary, "tiers", "Tier 2", 4)

    def test_implemented_tier_2_header_coverage(self):
        for index, mapper in enumerate(sorted(census.IMPLEMENTED_TIER_2)):
            self.write(f"board-{index}.nes", ines(mapper, nes2=mapper > 255), 16 + 16_384)
        self.write("sunsoft-4.unif", unif(b"SUNSOFT-4\0"))
        self.write("taito.unif", unif(b"TAITO-X1-005A\0"))
        self.write("unknown.nes", ines(254), 16 + 16_384)
        summary = self.summary()
        # The two UNIF boards are implemented; the last image is not.
        implemented = len(census.IMPLEMENTED_TIER_2) + 2
        tier_2 = implemented + 1
        self.assert_count(summary, "tiers", "Tier 2", tier_2)
        self.assertEqual(summary["implemented_tier_2"], {
            "count": implemented,
            "percent": round(100 * implemented / tier_2, 2),
        })
        self.assert_count(summary, "submappers", "68:0", 1)
        self.assert_count(summary, "submappers", "207:0", 1)

    def test_all_nes2_submappers_and_timing_modes(self):
        for submapper in range(16):
            raw = ines(4, submapper, nes2=True, timing=0xFC | (submapper % 4))
            self.write(f"{submapper}.nes", raw, 16 + 16_384)
        summary = self.summary()
        self.assertEqual(summary["timings"], {
            label: {"count": 4, "percent": 25.0}
            for label in ("NTSC", "PAL", "Multi-region", "Dendy")
        })
        for submapper in range(16):
            self.assert_count(summary, "submappers", f"4:{submapper}", 1)

    def test_ines_dirty_bytes_and_clean_pal(self):
        for offset in range(12, 16):
            raw = ines(0xB2, timing=1, console=3)
            raw[offset] = 0xFF
            self.write(f"dirty{offset}.nes", raw, 16 + 16_384)
        raw = ines(0xB2, timing=1)
        raw[7] |= 4
        self.write("archaic.nes", raw, 16 + 16_384)
        self.write("clean.nes", ines(0xB2, timing=1), 16 + 16_384)
        summary = self.summary()
        self.assertEqual(summary["dirty_ines"], {"count": 5, "percent": 83.33})
        self.assert_count(summary, "containers", "iNES 1.0", 6)
        self.assert_count(summary, "submappers", "2:Unspecified", 5)
        self.assert_count(summary, "submappers", "178:Unspecified", 1)
        self.assert_count(summary, "timings", "PAL", 1)
        self.assert_count(summary, "timings", "Unspecified", 5)
        self.assert_count(summary, "consoles", "NES", 6)

    def test_console_classes_and_expansion_device(self):
        for console in (1, 2):
            for nes2 in (False, True):
                self.write(f"{console}-{nes2}.nes", ines(nes2=nes2, console=console), 16 + 16_384)
        for code in range(16):
            raw = ines(nes2=True, console=3)
            raw[13] = 0xF0 | code
            self.write(f"extended{code}.nes", raw, 16 + 16_384)

        raw = ines(nes2=True, timing=3)
        raw[15] = 0x82
        self.write("nes-device.nes", raw, 16 + 16_384)
        raw[12], raw[15] = 1, 0x83
        self.write("famicom-device.nes", raw, 16 + 16_384)
        self.write("dendy.nes", ines(nes2=True, timing=3), 16 + 16_384)
        summary = self.summary()
        for code in range(1, 16):
            self.assert_count(summary, "consoles", f"Extended ({code})", 1)
        for console in ("Vs. System", "PlayChoice-10", "NES", "Famicom"):
            self.assert_count(summary, "consoles", console, 2)
        self.assert_count(summary, "tiers", "Deferred Arcade", 19)

    def test_unif_canonical_aliases_timing_and_mapper_69_audio(self):
        boards = (
            (b"\tHVC-TLROM \0\0", "4:0", 0),
            (b"NES-HKROM\0", "4:1", 1),
            (b"NES-SEROM\0", "1:5", 2),
            (b"AVE-NINA-001\0", "34:1", 0),
            (b"NES-BNROM\0", "34:2", 1),
            (b"CAMERICA-BF9097\0", "71:1", 2),
            (b"NES-TQROM\0", "119:0", 0),
            (b"SUNSOFT-5B\0", "69:0", 0),
            (b"SUNSOFT-FME-7\0", None, 1),
            (b"unmapped\0", None, 2),
        )
        for index, (board, _, tvci) in enumerate(boards):
            self.write(f"{index}.UNIF", unif(board, extra=chunk(b"TVCI", bytes([tvci]))))
        self.write("ines.nes", ines(69), 16 + 16_384)
        self.write("padded.unf", unif(b" " * 4093 + b"HVC-NROM\0" + bytes(4100)))
        summary = self.summary()
        self.assert_count(summary, "containers", "UNIF", 11)
        for _, submapper, _ in boards:
            if submapper is not None:
                self.assert_count(summary, "submappers", submapper, 2 if submapper == "69:0" else 1)
        for audio in ("Sunsoft 5B", "Sunsoft FME-7", "Unspecified"):
            self.assert_count(summary, "mapper_69_audio", audio, 1)
        for timing, count in (("NTSC", 5), ("PAL", 3), ("Multi-region", 3), ("Unspecified", 1)):
            self.assert_count(summary, "timings", timing, count)
        self.assert_count(summary, "consoles", "Famicom", 3)
        self.assert_count(summary, "tiers", "Tier 1 Core", 10)
        self.assert_count(summary, "tiers", "Tier 2", 2)

    def test_disk_music_and_unknown_routing(self):
        self.write("headered.FdS", b"FDS\x1a\x02" + bytes(11), 16 + 2 * 65_500)
        self.write("headerless.fds", disk(65_500, 56))
        self.write("quick.qD", disk(65_536, 58))
        self.write("music.NSF", b"NESM\x1a" + bytes(123))
        self.write("extended.NSFe", b"NSFE" + bytes(12))
        self.write("unknown.nes", bytes(32))
        self.write("ignored.bin", ines(), 16 + 16_384)
        # Container routing follows signatures, even for a mislabeled extension.
        self.write("mislabeled.nsf", ines(), 16 + 16_384)
        summary = self.summary()
        self.assertEqual(summary["total"], 7)
        for kind in ("FDS (headered)", "FDS (headerless)", "QD", "NSF", "NSFe", "Headerless / Unknown", "iNES 1.0"):
            self.assert_count(summary, "containers", kind, 1)
        self.assert_count(summary, "tiers", "FDS", 3)
        self.assert_count(summary, "tiers", "NSF / Music", 2)
        self.assert_count(summary, "tiers", "Unknown / Malformed", 1)

    def test_ines_size_encodings_and_trailing_bytes(self):
        raw = ines(nes2=True)
        raw[4], raw[5], raw[9] = 14 << 2, (13 << 2) | 1, 0xFF
        raw[6] |= 4
        raw[14] = 3
        self.write("exponent.nes", raw, 16 + 512 + 16_384 + 3 * 8_192 + 3)
        raw = ines(nes2=True)
        raw[9] = 1
        self.write("linear.nes", raw, 16 + 257 * 16_384)
        raw = ines()
        raw[4] = 0
        self.write("ines-zero.nes", raw, 16 + 256 * 16_384 + 1)
        summary = self.summary()
        self.assert_count(summary, "containers", "NES 2.0", 2)
        self.assert_count(summary, "containers", "iNES 1.0", 1)

    def test_malformed_envelopes(self):
        cases = [
            (b"NES\x1a", None),
            (ines(), 16 + 16_384 - 1),
            (ines(console=3), 16 + 16_384),
            (b"UNIF", None),
            (unif() + b"PART", None),
            (unif()[:-1], None),
            (unif(b"unterminated"), None),
            (unif(b"\xff\0"), None),
            (unif(b"NROM\0X"), None),
            (unif(b" \0"), None),
            (unif(extra=chunk(b"TVCI", b"\x03")), None),
            (unif(extra=chunk(b"TVCI", b"\0") * 2), None),
            (unif(extra=chunk(b"MAPR", b"NROM\0")), None),
            (unif(extra=chunk(b"PRG0", b"\0")), None),
            (unif(extra=chunk(b"CHRx", b"\0")), None),
            (unif(extra=chunk(b"BATR", b"")), None),
            (unif(extra=chunk(b"MIRR", b"\x06")), None),
            (unif(extra=chunk(b"NAME", b"title without terminator")), None),
            (unif(extra=chunk(b"DINF", b"")), None),
            (unif()[:-24] + chunk(b"PRG0", b""), None),
            (b"UNIF" + bytes(28) + chunk(b"PRG0", b"\0"), None),
            (b"FDS\x1a", None),
            (b"FDS\x1a\x01" + bytes(11), 16 + 65_499),
            (b"FDS\x1a\x01\x01" + bytes(10), 16 + 65_500),
            (disk(65_536, 56), None),
        ]
        for offset, value, size in (
            (4, 0, 16),
            (6, 4, 16 + 16_384),
            (10, 15, 16 + 16_384),
            (11, 0xF0, 16 + 16_384),
            (14, 3, 16 + 16_384 + 2),
        ):
            raw = ines(nes2=True)
            raw[offset] = value
            cases.append((raw, size))
        raw = ines(nes2=True)
        raw[4], raw[9] = 60 << 2, 15
        cases.append((raw, 16 + 16_384))
        for index, (data, size) in enumerate(cases):
            with self.subTest(case=index):
                path = self.write(f"{index}.nes", data, size)
                with path.open("rb") as stream:
                    with self.assertRaises((census.Malformed, UnicodeDecodeError)):
                        census.classify(stream, path.stat().st_size)
        self.assert_count(self.summary(), "containers", "Malformed", len(cases))

    def test_payloads_are_skipped(self):
        class HeaderOnly(io.BytesIO):
            def read(self, size=-1):
                start = self.tell()
                if any(start < end and start + size > begin for begin, end in self.payloads):
                    raise AssertionError("read into synthetic payload")
                return super().read(size)

        image = ines() + bytes(16_384)
        stream = HeaderOnly(image)
        stream.payloads = [(16, len(image))]
        self.assertEqual(census.classify(stream, len(image)).mapper, 0)
        first = b"UNIF" + bytes(28) + chunk(b"PRG0", bytes(65_536))
        image = first + chunk(b"MAPR", b"NES-NROM-128\0")
        stream = HeaderOnly(image)
        stream.payloads = [(40, len(first))]
        self.assertEqual(census.classify(stream, len(image)).mapper, 0)

    def test_cli_env_json_dir_override_and_no_private_strings(self):
        filename = "PRIVATE_FILE_672.nes"
        title = "PRIVATE_GAME_TITLE_672"
        board = "PRIVATE_UNKNOWN_BOARD_672"
        subdir = "PRIVATE_SUBDIRECTORY_672"
        self.write(f"{subdir}/{filename}", ines(), 16 + 16_384)
        self.write(f"{subdir}/also-private.UNF", unif(
            board.encode() + b"\0", extra=chunk(b"NAME", title.encode() + b"\0"),
        ))
        self.write(f"{subdir}/PRIVATE_TRUNCATION_672.nes", b"NES\x1a")
        for args in ((), ("--json",)):
            result = self.launch(*args, root=self.root)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(result.stderr, "")
            for private in (filename, Path(filename).stem, title, board, subdir, self.root,
                            "also-private", "PRIVATE_TRUNCATION_672"):
                self.assertNotIn(str(private), result.stdout)
            self.assertEqual(result.stdout, self.launch(*args, root=self.root).stdout)
            if args:
                parsed = json.loads(result.stdout)
                self.assertEqual(parsed, self.summary())
                self.assertEqual(parsed["tier_1_total"], {"count": 1, "percent": 33.33})
            else:
                self.assertIn("Total files: 3", result.stdout)

        result = self.launch("--dir", str(self.root / subdir), "--json", root=self.root / "missing")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(json.loads(result.stdout)["total"], 3)

    def test_invalid_cli_inputs_have_path_free_errors(self):
        private = self.root / "PRIVATE_MISSING_PATH"
        for result in (self.launch(), self.launch("--dir", str(private)), self.launch(str(private))):
            self.assertEqual(result.returncode, 2)
            self.assertEqual(result.stdout, "")
            self.assertNotIn(str(self.root), result.stderr)
            self.assertNotIn(private.name, result.stderr)

    def test_empty_directory_and_skipped_symlinks(self):
        nested = self.root / "nested"
        nested.mkdir()
        target = self.write("target.bin", ines(), 16 + 16_384)
        try:
            (nested / "link.nes").symlink_to(target)
            (nested / "dangling.nes").symlink_to(self.root / "absent")
            (nested / "cycle").symlink_to(self.root, target_is_directory=True)
        except (OSError, NotImplementedError):
            self.skipTest("symlinks are unavailable")
        summary = self.summary()
        self.assertEqual(summary["total"], 0)
        self.assertEqual(summary["tier_1_total"], {"count": 0, "percent": 0.0})
        if hasattr(os, "mkfifo"):
            os.mkfifo(nested / "pipe.nes")
            self.assertEqual(self.summary()["total"], 0)
        result = self.launch("--dir", str(nested / "cycle"))
        self.assertEqual(result.returncode, 2)
        self.assertEqual(result.stdout, "")


if __name__ == "__main__":
    unittest.main()
