# SPDX-License-Identifier: MPL-2.0
import importlib.util
from pathlib import Path
import subprocess
import tempfile
import unittest

CI = Path(__file__).resolve().parents[1] / "ci"
spec = importlib.util.spec_from_file_location("ci_tests", CI / "tests.py")
ci = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ci)


class Quarantine(unittest.TestCase):
    def test_the_repository_list_is_valid(self):
        ci.quarantine(ci.LIST.read_text(encoding="utf-8"))

    def test_a_row_needs_an_issue_and_appears_once(self):
        for text in ("top-a a::b\n", "top-a a::b 12\n", "top-a a::b #1\ntop-a a::b #2\n",
                     "top-a a::b))or(all() #1\n"):
            with self.assertRaises(ValueError):
                ci.quarantine(text)

    def test_the_two_filters_split_the_tests(self):
        rows = ci.quarantine("# why\ntop-a a::b #1\n")
        held = "(package(=top-a) and test(=a::b))"
        self.assertEqual(ci.filter_for("quarantine", rows), held)
        self.assertTrue(ci.filter_for("blocking", rows).endswith(f" and not ({held})"))
        self.assertEqual(ci.filter_for("quarantine", []), "none()")


class Report(unittest.TestCase):
    def test_a_test_that_skipped_itself_is_listed(self):
        text = ci.report(
            "<testsuites><testsuite>"
            "<testcase classname='c' name='ran'><system-out>1 passed; 0 ignored</system-out></testcase>"
            "<testcase classname='c' name='left'><system-err>skipped: no file</system-err></testcase>"
            "<testcase classname='c' name='broke'><failure/></testcase>"
            "</testsuite></testsuites>"
        )
        self.assertIn("2 passed, 1 failed, 1 of the passed skipped themselves.", text)
        self.assertIn("- `c left`: skipped: no file", text)
        self.assertIn("- `c broke`", text)


class NeedsCode(unittest.TestCase):
    def answer(self, *changed):
        with tempfile.TemporaryDirectory() as folder:
            def git(*args):
                subprocess.run(
                    ["git", "-c", "user.name=t", "-c", "user.email=t@example.invalid", *args],
                    cwd=folder, check=True, stdout=subprocess.DEVNULL,
                )

            root = Path(folder)
            (root / "src").mkdir()
            (root / "src/lib.rs").write_text(
                '//! See docs/spec.md\nconst A: &str = include_str!("../docs/data.md");\n'
            )
            git("init", "-q")
            git("add", ".")
            git("commit", "-qm", "base")
            for name in changed:
                (root / name).parent.mkdir(parents=True, exist_ok=True)
                (root / name).write_text("changed\n")
            git("add", ".")
            git("commit", "-qm", "change")
            return subprocess.check_output(
                [CI / "needs-code.sh", "HEAD^"], cwd=folder, text=True
            ).strip()

    def test_text_alone_needs_no_code(self):
        self.assertEqual(self.answer("README.md", "docs/spec.md", "locales/pt-BR/a.ftl"), "false")

    def test_code_and_text_that_code_reads_need_it(self):
        for name in ("src/new.rs", "Cargo.toml", "docs/data.md", "locales/en-US/a.ftl"):
            self.assertEqual(self.answer("README.md", name), "true", name)


if __name__ == "__main__":
    unittest.main()
