# SPDX-License-Identifier: MPL-2.0
import contextlib
import importlib.util
import io
import os
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest import mock

CI = Path(__file__).resolve().parents[1] / "ci"


def load(name):
    spec = importlib.util.spec_from_file_location(f"ci_{name}", CI / f"{name}.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


ci = load("tests")
affected = load("affected")
times = load("target_times")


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


class Shards(unittest.TestCase):
    def test_only_kept_tests_count(self):
        def suite(package, *statuses):
            cases = {str(n): {"filter-match": {"status": status}} for n, status in enumerate(statuses)}
            return {"package-name": package, "testcases": cases}

        listing = {"rust-suites": {
            "a": suite("top-a", "matches", "mismatch"), "a::t": suite("top-a", "matches"), "b": suite("top-b", "mismatch"),
        }}
        self.assertEqual(ci.count(listing), {"top-a": 2})

    def test_the_number_of_shards_follows_the_tests(self):
        self.assertEqual([ci.shards(n) for n in (0, 1, 3000, 3001, 17521, 99999)], [1, 1, 1, 2, 6, 6])


class Affected(unittest.TestCase):
    """base <- user <- app; checker only tests with user; reader includes a file of base."""

    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        root = Path(folder.name)
        (root / "Cargo.toml").write_text('[workspace]\nmembers = ["crates/*"]\nexclude = ["crates/out"]\n')
        for name, table in {
            "base": "", "out": "",
            "user": "[target.'cfg(unix)'.dependencies]\nbase = { workspace = true }\n",
            "app": '[build-dependencies]\nrenamed = { package = "user", path = "../user" }\n',
            "checker": '[dev-dependencies]\nuser = { path = "../user" }\n',
            "after": '[dependencies]\nchecker = { path = "../checker" }\n',
            "reader": "",
        }.items():
            (root / "crates" / name / "tests").mkdir(parents=True)
            (root / "crates" / name / "Cargo.toml").write_text(f'[package]\nname = "{name}"\n{table}')
        (root / "crates/reader/tests/a.rs").write_text('include!("../../base/tests/a.rs");\n')
        self.workspace = affected.Workspace(root)
        self.workspace.read_sources(["crates/reader/tests/a.rs"])

    def crates(self, *changed, named=False):
        return affected.select(self.workspace, changed, lambda path: named)[0]

    def test_a_crate_selects_what_can_see_it(self):
        self.assertEqual(self.crates("crates/base/src/lib.rs"), {"base", "user", "app", "checker", "reader"})
        self.assertEqual(self.crates("crates/user/src/lib.rs"), {"user", "app", "checker"})
        self.assertEqual(self.crates("crates/app/a.txt", "crates/reader/b.rs"), {"app", "reader"})

    def test_anything_else_selects_every_test(self):
        for path in ("Cargo.lock", "crates/app/Cargo.toml", "crates/app/build.rs", "schemas/a.lock", "locales/pt-BR/a.ftl",
                     ".github/workflows/ci.yml", "testroms/a.s", "crates/out/src/lib.rs", "crates/gone/src/lib.rs"):
            self.assertIsNone(self.crates("crates/app/src/lib.rs", path), path)

    def test_text_selects_nothing_unless_a_source_names_it(self):
        self.assertEqual(self.crates("docs/a.md", "crates/app/src/lib.rs"), {"app"})
        self.assertIsNone(self.crates("docs/a.md", "crates/app/src/lib.rs", named=True))
        self.assertIsNone(self.crates("docs/a.md"))

    def test_the_explanation_names_the_crates_and_the_reason(self):
        text = affected.explain(*affected.select(self.workspace, ["crates/user/src/lib.rs"], lambda path: False))
        self.assertIn("The tests of 3 crates: `app`, `checker`, `user`", text)
        self.assertIn("| `crates/user/src/lib.rs` | `user` and 2 crates that depend on it |", text)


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


class TargetTimes(unittest.TestCase):
    """A small repository with a recorded build."""

    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.addCleanup(os.chdir, os.getcwd())
        os.chdir(folder.name)
        for path in ("schemas/a.lock", "schemas/deep/b.lock", "locales/en/a.ftl", "src/lib.rs"):
            self.write(path, "one")
        subprocess.run(["git", "init", "-q"], check=True)
        self.stage()
        Path("target").mkdir()
        self.version = mock.patch.object(times, "tools", lambda: "1 | rustc 1")
        self.version.start()
        self.addCleanup(mock.patch.stopall)
        times.save()

    def write(self, path, text):
        Path(path).parent.mkdir(parents=True, exist_ok=True)
        Path(path).write_text(text, encoding="utf-8")

    def stage(self):
        subprocess.run(["git", "add", "-A", "--", ".", ":!target"], check=True)

    def old(self):
        with contextlib.redirect_stdout(io.StringIO()):
            times.restore()
        return {path for path in ("schemas", "schemas/deep", "schemas/a.lock", "locales", "locales/en", "src", "src/lib.rs")
                if Path(path).stat().st_mtime == times.OLD}

    def faults(self, log):
        with contextlib.redirect_stdout(io.StringIO()):
            return " ".join(times.check(log)[0])

    def test_an_unchanged_tree_is_old(self):
        self.assertEqual(self.old(), {"schemas", "schemas/deep", "schemas/a.lock", "locales", "locales/en", "src/lib.rs"})
        self.assertNotIn("schemas", self.faults(""))

    def test_a_changed_new_or_deleted_file_leaves_its_watched_folder_new(self):
        for change in (lambda: self.write("schemas/deep/b.lock", "two"), lambda: self.write("schemas/c.lock", "one"),
                       lambda: Path("schemas/deep/b.lock").unlink(),
                       lambda: Path("schemas/deep/b.lock").rename("schemas/deep/c.lock")):
            with self.subTest():
                self.setUp()
                change()
                self.stage()
                self.assertEqual(self.old(), {"schemas/a.lock", "locales", "locales/en", "src/lib.rs"})
                self.assertIn("top-state watches schemas", self.faults("   Compiling top-core v0.1.0 (/x)"))
                self.assertNotIn("schemas", self.faults("\x1b[1m\x1b[92m   Compiling\x1b[0m top-state v0.1.0 (/x)"))

    def test_a_doubtful_record_leaves_everything_new(self):
        def other_tools():
            mock.patch.object(times, "tools", lambda: "1 | rustc 2").start()
        for damage in (other_tools, times.RECORD.unlink, lambda: times.RECORD.write_text("1 | rustc 1\0broken"),
                       lambda: times.RECORD.write_bytes(b"\xff")):
            with self.subTest():
                self.setUp()
                damage()
                self.assertEqual(self.old(), set())
                self.assertIn("top-state watches schemas", self.faults(""))

    def test_a_folder_that_only_a_build_script_names_is_a_fault(self):
        self.write("crates/top-new/data/a", "")
        output = Path("target/debug/build/top-new-0123/output")
        self.write(output, "cargo:rerun-if-changed=build.rs\ncargo:rerun-if-changed=data\n")
        os.utime(times.RECORD, (1, 1))
        self.assertIn("top-new watches crates/top-new/data", self.faults(""))
        os.utime(output, (0, 0))
        self.assertNotIn("top-new", self.faults(""))

    def test_the_document_lists_the_watched_folders(self):
        text = (CI.parents[1] / "docs/process/MERGE-GATE.md").read_text(encoding="utf-8")
        for crate, folders in times.WATCHED.items():
            self.assertIn(f"| `{crate}` | {', '.join(f'`{folder}`' for folder in folders)} |", text)
            for folder in folders:
                self.assertTrue((CI.parents[1] / folder).is_dir(), folder)


if __name__ == "__main__":
    unittest.main()
