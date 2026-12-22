# SPDX-License-Identifier: MPL-2.0
"""Fixture tests for tools/unknowns_index.py (standard library only).

Run with: python3 -m unittest discover -s tools/tests -v
"""

import contextlib
import importlib.util
import io
import sys
import tempfile
import unittest
from pathlib import Path

_SPEC = importlib.util.spec_from_file_location(
    "unknowns_index", Path(__file__).resolve().parent.parent / "unknowns_index.py"
)
unknowns_index = importlib.util.module_from_spec(_SPEC)
sys.modules["unknowns_index"] = unknowns_index
_SPEC.loader.exec_module(unknowns_index)

RANGES = """\
| Range | Plan | Epic | Systems | Sub-ranges |
|---|---|---|---|---|
| U-0001..U-0009 | Shared | — | any | |
| U-0100..U-0109 | M-FOO, Foo | #7 | foo, bar | CPU U-0100..U-0104; spare U-0109 |
"""


def header(**changes: str | None) -> str:
    fields = {
        "system": "foo",
        "component": "CPU",
        "question": '"What happens: a or b?"',
        "impact": "low",
    } | changes
    lines = [f"{key}: {value}" for key, value in fields.items() if value is not None]
    return "\n".join(["---", *lines, "---", "# U — title", ""])


class UnknownsCase(unittest.TestCase):
    def setUp(self) -> None:
        self._tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self._tmp.cleanup)
        self.root = Path(self._tmp.name)
        self.ledger = self.root / "docs" / "unknowns"
        self.ledger.mkdir(parents=True)
        self.write("RANGES.md", RANGES)

    def write(self, name: str, text: str) -> None:
        (self.ledger / name).write_text(text, encoding="utf-8")

    def errors(self) -> list[str]:
        errors: list[str] = []
        unknowns_index.check(self.root, errors)
        return errors

    def assert_error(self, *fragments: str) -> None:
        errors = self.errors()
        self.assertEqual(len(errors), 1, errors)
        for fragment in fragments:
            self.assertIn(fragment, errors[0])

    def render(self) -> str:
        errors: list[str] = []
        text = unknowns_index.render(*unknowns_index.load_ledger(self.root, errors))
        self.assertEqual(errors, [])
        return text

    def run_main(self, *args: str) -> tuple[int, str, str]:
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = unknowns_index.main(["--root", str(self.root), *args])
        return code, out.getvalue(), err.getvalue()


class CheckTests(UnknownsCase):
    def test_valid_ledger_passes(self) -> None:
        self.write("U-0001-a.md", header(system="anything"))
        self.write("U-0100-b.md", header(system="foo / bar"))
        self.write("U-0109-c.md", header(system="foo, bar"))
        self.assertEqual(self.errors(), [])

    def test_duplicate_number_names_both_files(self) -> None:
        self.write("U-0100-a.md", header())
        self.write("U-0100-b.md", header())
        self.assert_error("U-0100", "U-0100-a.md", "U-0100-b.md")

    def test_number_outside_every_range(self) -> None:
        self.write("U-0050-a.md", header())
        self.assert_error("U-0050-a.md", "outside every range")

    def test_system_foreign_to_the_range(self) -> None:
        self.write("U-0100-a.md", header(system="foo / baz"))
        self.assert_error("'baz'", "M-FOO")

    def test_bad_file_name(self) -> None:
        self.write("U-100-a.md", header())
        self.assert_error("name must be")

    def test_missing_header(self) -> None:
        for text in ("# U-0100 — title\n", "---\nsystem: foo\n", "\n" + header()):
            with self.subTest(text=text):
                self.write("U-0100-a.md", text)
                self.assert_error("no metadata header")

    def test_bad_fields(self) -> None:
        cases = {
            "'question' is missing": header(question=None),
            "unknown header field 'severity'": header(severity="low"),
            "impact 'huge'": header(impact="huge"),
            "'component': is empty": header(component='""'),
            "'system' has an empty entry": header(system="foo /"),
            "bad double-quoted string": header(question='"half'),
            "put this value in double quotes": header(question="What: this?"),
            "single line": header(question='"a\\nb"'),
            "'system' is repeated": header().replace("system: foo", "system: foo\nsystem: foo"),
            "not 'field: value'": header().replace("---\n#", "loose text\n---\n#"),
        }
        for fragment, text in cases.items():
            with self.subTest(fragment=fragment):
                self.write("U-0100-a.md", text)
                self.assert_error(fragment)

    def test_ambiguous_plain_values_need_quotes(self) -> None:
        for raw in ("a #b", "[link](x)", "`code`", "yes", "12", "'x'", "*x", "- x", "tail:"):
            with self.subTest(raw=raw), self.assertRaises(ValueError):
                unknowns_index.parse_value(raw)
        self.assertEqual(unknowns_index.parse_value("What is (a) b/c?"), "What is (a) b/c?")

    def test_range_table_errors(self) -> None:
        row = "| {} | M-BAR | #8 | bar | {} |\n"
        cases = {
            "overlaps U-0100..U-0109 (M-FOO, Foo)": row.format("U-0105..U-0120", ""),
            "reversed": row.format("U-0220..U-0210", ""),
            "sub-range U-0230 is not inside": row.format("U-0210..U-0220", "CPU U-0230"),
            "want '| U-a..U-b": "| U-0210..U-0220 | M-BAR |\n",
            "needs a plan": "| U-0210..U-0220 | | | bar | |\n",
        }
        for fragment, extra in cases.items():
            with self.subTest(fragment=fragment):
                self.write("RANGES.md", RANGES + extra)
                self.assert_error("RANGES.md:5", fragment)

    def test_missing_range_table(self) -> None:
        (self.ledger / "RANGES.md").unlink()
        self.write("U-0100-a.md", header())
        self.assert_error("missing range table")

    def test_index_snapshot_is_not_checked(self) -> None:
        self.write("INDEX.md", "| [U-0999](U-0999-gone.md) | stale |\n")
        self.assertEqual(self.errors(), [])


class RenderTests(UnknownsCase):
    def test_groups_by_range_and_sorts(self) -> None:
        self.write("U-0109-c.md", header(impact_note="rare", filed_from='"spec (#1)"'))
        self.write("U-0101-b.md", header(filed_from='"spec (#1)"'))
        self.write("U-0100-a.md", header(filed_from='"spec (#1)"'))
        text = self.render()
        self.assertNotIn("Shared", text)
        self.assertIn("**3 unknowns.**", text)
        self.assertIn("## U-0100..U-0109: M-FOO, Foo (#7)", text)
        self.assertIn("- U-0100..U-0101, U-0109: filed from spec (#1)", text)
        self.assertLess(text.index("[U-0100]"), text.index("[U-0101]"))
        self.assertIn(
            "| [U-0109](U-0109-c.md) | foo | CPU | What happens: a or b? | low — rare |\n", text
        )

    def test_escapes_pipes_and_shows_unrated_note_alone(self) -> None:
        self.write("U-0100-a.md", header(question='"`H|4`?"', impact="unrated", impact_note="boot"))
        self.assertIn("| `H\\|4`? | boot |\n", self.render())


class MainTests(UnknownsCase):
    def test_write_free_and_check(self) -> None:
        self.write("U-0102-a.md", header())
        target = self.root / "out.md"
        self.assertEqual(self.run_main("--write", str(target))[0], 0)
        self.assertEqual(self.run_main("--write", "-")[1], target.read_text(encoding="utf-8"))
        self.assertIn("U-0100..U-0109 M-FOO, Foo: U-0100..U-0101, U-0103..U-0109",
                      self.run_main("--free")[1])
        self.assertEqual(self.run_main("--check")[0], 0)

    def test_errors_stop_every_mode(self) -> None:
        self.write("U-0100-a.md", "no header\n")
        target = self.root / "out.md"
        code, _, err = self.run_main("--write", str(target))
        self.assertEqual(code, 1)
        self.assertIn("no metadata header", err)
        self.assertFalse(target.exists())


if __name__ == "__main__":
    unittest.main()
