# SPDX-License-Identifier: MPL-2.0
"""Exercise the gate against real legacy and partitioned Git trees."""

import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

CHECK = Path(__file__).resolve().parents[1] / "check_schema_history.py"
FIRST = "4d36384b 3 df5c05ab9d7055fe\n"
SECOND = "53483220 1 6ad2328a358e3768\n"


class History(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        self.git("init", "-q")
        self.legacy = self.root / "schema.lock"
        self.schemas = self.root / "schemas"
        self.schemas.mkdir()
        self.a = self.schemas / "a.lock"
        self.b = self.schemas / "b.lock"

    def git(self, *args):
        return subprocess.check_output(["git", *args], cwd=self.root, text=True).strip()

    def commit(self):
        self.git("add", ".")
        tree = self.git("write-tree")
        return self.git("-c", "user.name=Test", "-c", "user.email=test@example.org",
                        "commit-tree", tree, "-m", "base")

    def check(self, revision, error=None):
        result = subprocess.run([sys.executable, CHECK, "--base", revision],
                                cwd=self.root, capture_output=True, text=True)
        if error is None:
            self.assertEqual(result.returncode, 0, result.stderr)
        else:
            self.assertNotEqual(result.returncode, 0)
            self.assertIn(error, result.stderr)

    def test_legacy_split_and_new_version(self):
        self.legacy.write_text(FIRST + SECOND)
        base = self.commit()
        self.legacy.unlink()
        self.a.write_text(SECOND)
        self.b.write_text(FIRST + FIRST.replace(" 3 ", " 4 "))
        self.check(base)
        self.a.unlink()
        self.check(base, "removed or changed")

    def test_partitioned_history_is_global(self):
        self.a.write_text(FIRST)
        self.b.write_text(SECOND)
        base = self.commit()
        self.a.write_text("# moved\n")
        self.b.write_text(SECOND + FIRST)
        self.check(base)
        self.b.write_text(SECOND + FIRST.replace("55fe", "55ff"))
        self.check(base, "removed or changed")
        self.b.write_text(FIRST)
        self.check(base, "removed or changed")

    def test_duplicates_in_either_tree(self):
        self.a.write_text(FIRST)
        base = self.commit()
        self.b.write_text(FIRST.upper())
        self.check(base, "duplicate")
        bad = self.commit()
        self.b.unlink()
        self.check(bad, "duplicate")

    def test_missing_mixed_or_invalid_history(self):
        empty = self.commit()
        self.a.write_text(FIRST)
        self.check(empty, "no File schema")
        self.check("no-such-revision", "git")
        self.legacy.write_text(SECOND)
        mixed = self.commit()
        self.check(mixed, "move legacy")
        self.legacy.unlink()
        self.check(mixed, "mixed legacy")

    def test_condition_ids_are_append_only(self):
        self.a.write_text(FIRST)
        no_register = self.commit()
        program = self.root / "crates/top-cpu/microprogram.json"
        program.parent.mkdir(parents=True)

        def ids(**conditions):
            program.write_text(json.dumps({"condition_ids": conditions}))

        # Retired stays in the map after its last use.
        ids(Next=0, Retired=1, Taken=2)
        self.check(no_register)
        base = self.commit()
        self.check(base)
        ids(New=3, Next=0, Retired=1, Taken=2)
        self.check(base)

        for changed, error in (
            (dict(Next=2, Retired=1, Taken=0), "Next must keep id 0"),  # swap
            (dict(Next=0, Retired=1, Taken=3), "Taken must keep id 2"),  # renumber
            (dict(Next=0, Retired=1), "Taken must keep id 2"),  # removal
            (dict(Next=0, Retired=1, Branch=2), "Taken must keep id 2"),  # rename
            (dict(Next=0, New=1, Taken=2), "Retired must keep id 1"),  # reuse, name dropped
            (dict(Next=0, Retired=1, New=1, Taken=2), "duplicate condition id"),  # reuse
        ):
            with self.subTest(changed):
                ids(**changed)
                self.check(base, error)
        program.write_text("{}")
        self.check(base, "append-only")
        program.unlink()
        self.check(base, "append-only")

    def test_only_direct_visible_regular_files_count(self):
        self.a.write_text(FIRST)
        for name in (".swap.lock", "other.lock.bak", "nested/sub.lock"):
            path = self.schemas / name
            path.parent.mkdir(exist_ok=True)
            path.write_text(FIRST)
        self.b.symlink_to(self.a.name)
        base = self.commit()
        self.check(base)
        self.a.write_text("# empty\n")
        self.check(base, "no File schema")
        for bad in (
            "not a row", FIRST[1:], FIRST.strip()[:-1], FIRST + "extra",
            FIRST.replace(" 3 ", " 65536 "), FIRST.replace(" 3 ", " -1 "),
            FIRST.replace(" 3 ", " +3 "), FIRST.strip() + " extra",
        ):
            self.a.write_text(bad)
            self.check(base, "invalid schema")
