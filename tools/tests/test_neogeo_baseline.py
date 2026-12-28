# SPDX-License-Identifier: MPL-2.0
"""Exercise the BOOT1 shell runner with a synthetic top-run report."""

import os
from pathlib import Path
import subprocess
import tempfile
import unittest


RUNNER = Path(__file__).resolve().parents[1] / "neogeo-baseline.sh"
CART = ["mvs-game-boot", "mvs:mv-1fz", "a" * 40, "b" * 64, "310",
        "qualified", "1" * 16, "2" * 16, "-", "diagnostic"]
EMPTY = ["aes-empty", "aes:aes-pal", "c" * 40, "-", "3600",
         "unqualified", "-", "-", "-", "awaiting-stock-firmware-run"]


class NeoGeoBaselineTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.matrix = self.root / "matrix.tsv"
        self.calls = self.root / "args"
        self.stub = self.root / "top-run"
        self.stub.write_text(
            '#!/bin/sh\n'
            'printf "%s\\n" "$@" >> "$CALLS"\n'
            'printf "%s\\n" "$REPORT"\n'
            'exit "$RESULT"\n',
            encoding="utf-8",
        )
        self.stub.chmod(0o700)

    def invoke(self, rows, report, *args, result=0):
        self.matrix.write_text("".join("\t".join(row) + "\n" for row in rows), encoding="utf-8")
        return subprocess.run(
            ["sh", str(RUNNER), "private", *args],
            env={
                "PATH": os.environ["PATH"], "TMPDIR": str(self.root),
                "TOP_RUN": str(self.stub), "TOP_NEOGEO_MATRIX": str(self.matrix),
                "TOP_NEOGEO_BIOS_DIR": str(self.root), "TOP_NEOGEO_CART": "test cart.zip",
                "CALLS": str(self.calls), "REPORT": "\t".join(report), "RESULT": str(result),
            },
            capture_output=True, text=True, check=False,
        )

    def test_check_runs_only_pinned_rows_and_splits_variant(self):
        proc = self.invoke([EMPTY, CART], [*CART[:-1], "new diagnostic"])
        self.assertEqual(proc.returncode, 0, proc.stderr)
        self.assertIn("OK    mvs-game-boot mvs:mv-1fz", proc.stdout)
        self.assertIn("SKIP  aes-empty aes:aes-pal", proc.stderr)
        args = self.calls.read_text().splitlines()
        self.assertEqual(args.count("--gate"), 1)
        self.assertEqual(args[args.index("--row") + 1], "mvs")
        self.assertEqual(args[args.index("--variant") + 1], "mv-1fz")
        self.assertEqual(args[args.index("--cart") + 1], "test cart.zip")
        self.assertEqual(args[args.index("--fields") + 1], CART[4])

    def test_print_uses_default_timeout_instead_of_previous_field_count(self):
        later = [*CART[:4], "311", *CART[5:]]
        proc = self.invoke([CART], later, "--print")
        self.assertEqual(proc.returncode, 0, proc.stderr)
        self.assertEqual(proc.stdout, "\t".join(later) + "\n")
        self.assertNotIn("--fields", self.calls.read_text().splitlines())

    def test_check_rejects_a_different_identity_or_result(self):
        for index in range(9):
            with self.subTest(column=index + 1):
                changed = CART.copy()
                changed[index] = "different"
                proc = self.invoke([CART], changed)
                self.assertEqual(proc.returncode, 1, proc.stderr)
                self.assertIn("DIFF", proc.stdout)

    def test_print_probes_available_unqualified_boards_only(self):
        unavailable = ["mvs-empty-crosshatch", "mvs:mv-1t", *EMPTY[2:-1],
                       "TODO:unavailable:mv-1t(U-2440)"]
        proc = self.invoke([unavailable, EMPTY], EMPTY, "--print", result=1)
        self.assertEqual(proc.returncode, 0, proc.stderr)
        self.assertEqual(proc.stdout, "\t".join(EMPTY) + "\n")
        args = self.calls.read_text().splitlines()
        self.assertEqual(args.count("--gate"), 1)
        self.assertEqual(args[args.index("--row") + 1], "aes")
        self.assertEqual(args[args.index("--variant") + 1], "aes-pal")

    def test_pinned_base_row_still_fails_when_the_gate_fails(self):
        base = [CART[0], "mvs", *CART[2:]]
        proc = self.invoke([base], base, result=1)
        self.assertEqual(proc.returncode, 1)
        self.assertIn("UNQUALIFIED", proc.stderr)
        self.assertNotIn("--variant", self.calls.read_text().splitlines())
