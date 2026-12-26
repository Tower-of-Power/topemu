# SPDX-License-Identifier: MPL-2.0
import contextlib
import importlib.util
import io
import json
import os
from pathlib import Path
import shutil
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

    def crates(self, *changed, readers=()):
        return affected.select(self.workspace, changed, lambda path: readers)[0]

    def test_a_crate_selects_what_can_see_it(self):
        self.assertEqual(self.crates("crates/base/src/lib.rs"), {"base", "user", "app", "checker", "reader"})
        self.assertEqual(self.crates("crates/user/src/lib.rs"), {"user", "app", "checker"})
        self.assertEqual(self.crates("crates/app/a.txt", "crates/reader/b.rs"), {"app", "reader"})

    def test_anything_else_selects_every_test(self):
        for path in ("Cargo.lock", "Cargo.toml", "rust-toolchain.toml", ".cargo/config.toml", "tools/ci/test-build.toml",
                     ".github/workflows/ci.yml", "testroms/a.s", "firmware/a.s", "crates/out/src/lib.rs",
                     "crates/gone/src/lib.rs", "unrecognized", "crates/app/Cargo.lock"):
            self.assertIsNone(self.crates("crates/app/src/lib.rs", path), path)

    def test_manifests_and_build_scripts_follow_reverse_dependencies(self):
        for path in ("crates/user/Cargo.toml", "crates/user/build.rs"):
            self.assertEqual(self.crates(path), {"user", "app", "checker"})
        root = self.workspace.root
        (root / "apps/frontend").mkdir(parents=True)
        (root / "apps/frontend/Cargo.toml").write_text('[package]\nname = "desktop"\n')
        (root / "Cargo.toml").write_text('[workspace]\nmembers = ["apps/*"]\n')
        self.workspace = affected.Workspace(root)
        self.assertEqual(self.crates("apps/frontend/Cargo.toml"), {"desktop"})

    def test_schema_witnesses_do_not_pull_in_consumers(self):
        witnesses = self.workspace.root / "crates/top-systems/tests/standalone_ids"
        witnesses.mkdir(parents=True)
        (witnesses / "saturn.rs").touch()
        self.assertEqual(self.crates("schemas/saturn.lock"), {"top-systems"})
        self.assertEqual(self.crates("schemas/md.lock"), {"top-core"})
        self.assertEqual(self.crates("schemas/shared.lock", "crates/app/a.rs"), {"top-core", "top-systems", "app"})
        self.assertEqual(self.crates("schemas/format.lock"), {"top-state", "top-core", "top-systems"})

    def test_translations(self):
        self.assertEqual(self.crates("locales/pt-BR/a.ftl"), {"top-i18n"})
        for path in ("locales/en-US/shell.ftl", "locales/sources.lock"):
            self.assertEqual(self.crates(path), {"top-i18n", "top-ui"})

    def test_text_selects_nothing_unless_a_source_names_it(self):
        self.assertEqual(self.crates("docs/a.md", "crates/app/src/lib.rs"), {"app"})
        self.assertIsNone(self.crates("docs/a.md", "crates/app/src/lib.rs", readers={None}))
        self.assertIsNone(self.crates("docs/a.md"))
        self.assertEqual(self.crates("docs/a.md", readers={"user"}), {"user", "app", "checker"})

    def test_the_explanation_names_the_crates_and_the_reason(self):
        text = affected.explain(*affected.select(self.workspace, ["crates/user/src/lib.rs"], lambda path: ()))
        self.assertIn("The tests of 3 crates: `app`, `checker`, `user`", text)
        self.assertIn("| `crates/user/src/lib.rs` | `user` and 2 crates that depend on it |", text)


class BuildPlan(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        self.before = {
            "Cargo.toml": '[workspace]\nmembers = ["crates/old"]\n',
            "Cargo.lock": self.row("old") + self.row("external", source=True),
        }
        self.write("Cargo.toml", '[workspace]\nmembers = ["crates/old", "crates/chip"]\n')
        for name in ("old", "chip"):
            self.write(f"crates/{name}/Cargo.toml", f'[package]\nname = "{name}"\n')
        self.workspace = affected.Workspace(self.root)
        self.manifest = "crates/chip/Cargo.toml"

    def write(self, path, text):
        (self.root / path).parent.mkdir(parents=True, exist_ok=True)
        (self.root / path).write_text(text, encoding="utf-8")

    @staticmethod
    def row(name, *deps, version="1", source=False):
        extra = 'source = "registry+test"\n' if source else ""
        return f'[[package]]\nname = "{name}"\nversion = "{version}"\n{extra}dependencies = {json.dumps(deps)}\n'

    def select(self, *paths):
        def show(command, ref):
            self.assertEqual(command, "show")
            return self.before[ref.removeprefix("base:")]

        with mock.patch.object(affected, "git", show):
            return affected.select(self.workspace, paths, lambda _: (), "base")[0]

    def test_github_outputs_use_the_git_base_and_the_crate_reading_a_document(self):
        def commit():
            subprocess.run(["git", "add", "."], cwd=self.root, check=True)
            subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@example.invalid",
                            "commit", "-qm", "snapshot"], cwd=self.root, check=True)

        subprocess.run(["git", "init", "-q"], cwd=self.root, check=True)
        self.write("docs/input.md", "old")
        self.write("crates/chip/src/lib.rs", 'const A: &str = include_str!("../../../docs/input.md");\n')
        self.write("crates/old/src/lib.rs", '//! See docs/input.md\n')
        self.write("Cargo.lock", self.before["Cargo.lock"] + self.row("chip"))
        commit()
        self.write("docs/input.md", "new")
        self.write("Cargo.lock", self.before["Cargo.lock"] + self.row("chip", "external"))
        commit()
        output = self.root / "output"
        summary = self.root / "summary"
        with mock.patch.object(affected, "ROOT", self.root), contextlib.redirect_stdout(io.StringIO()), \
                mock.patch.dict(os.environ, GITHUB_OUTPUT=str(output), GITHUB_STEP_SUMMARY=str(summary)):
            affected.main(["HEAD^"])
        self.assertEqual(dict(line.split("=", 1) for line in output.read_text().splitlines()),
                         affected.outputs(self.workspace, {"chip"}))
        self.assertIn("docs/input.md", summary.read_text())

    def test_isolated_new_chip_with_shared_schema_and_lock_first(self):
        self.write("Cargo.lock", self.before["Cargo.lock"] + self.row("chip"))
        for manifest in ([], ["Cargo.toml"]):
            self.assertEqual(self.select("Cargo.lock", *manifest, self.manifest, "schemas/shared.lock"),
                             {"chip", "top-core", "top-systems"})
        self.assertEqual(self.select("Cargo.toml"), {"chip"})
        self.assertIsNone(self.select("Cargo.lock", "crates/old/src/lib.rs"))

    def test_membership_removal_does_not_build_unrelated_packages(self):
        self.before["Cargo.toml"] = '[workspace]\nmembers = ["crates/old", "crates/chip", "crates/gone"]\n'
        self.assertEqual(self.select("Cargo.toml", "crates/old/src/lib.rs"), {"old"})
        empty = self.select("Cargo.toml")
        self.assertEqual(empty, set())
        self.assertEqual(affected.outputs(self.workspace, empty)["selection"], "none()")

    def test_only_members_may_change_in_root(self):
        for table in ("workspace.dependencies", "workspace.package", "workspace.lints.rust",
                      "profile.dev", "patch.crates-io"):
            with self.subTest(table=table):
                self.write("Cargo.toml", self.before["Cargo.toml"] + f'[{table}]\nitem = "new"\n')
                self.assertIsNone(self.select(self.manifest, "Cargo.toml"))
        self.write("Cargo.toml", self.before["Cargo.toml"] + 'exclude = ["crates/out"]\n')
        self.assertIsNone(self.select(self.manifest, "Cargo.toml"))

    def test_changed_local_dependencies_and_private_new_dependency_tree(self):
        self.before["Cargo.lock"] += self.row("chip")
        local = self.before["Cargo.lock"].replace(self.row("chip"), self.row("chip", "external"))
        self.write("Cargo.lock", local)
        self.assertEqual(self.select(self.manifest, "Cargo.lock"), {"chip"})
        private = (local.replace(self.row("chip", "external"), self.row("chip", "added 1")) +
                   self.row("added", "nested", source=True) + self.row("nested", source=True))
        self.write("Cargo.lock", private)
        self.assertEqual(self.select(self.manifest, "Cargo.lock"), {"chip"})
        self.assertIsNone(self.select("crates/chip/src/lib.rs", "Cargo.lock"))
        self.write("Cargo.lock", private.replace(self.row("old"), self.row("old", "nested")))
        self.assertIsNone(self.select(self.manifest, "crates/old/src/lib.rs", "Cargo.lock"))

    def test_lock_falls_back_on_version_source_checksum_removal_or_unrelated_changes(self):
        old = self.before["Cargo.lock"]
        external = self.row("external", source=True)
        for text in (old.replace(external, self.row("external", version="2", source=True)),
                     old.replace("registry+test", "registry+other"), old + 'checksum = "changed"\n',
                     old.replace(external, ""), old + self.row("external", version="2", source=True),
                     old + self.row("unrelated", source=True), old.replace(self.row("old"), self.row("old", "external")),
                     "version = 4\n" + old):
            with self.subTest(text=text):
                self.write("Cargo.lock", text)
                self.assertIsNone(self.select(self.manifest, "Cargo.lock"))

    def test_outputs_and_qualified_features(self):
        plan = affected.outputs(self.workspace, {"old", "chip"})
        self.assertEqual(plan, {
            "scope": "targeted", "selection": "package(=chip) or package(=old)", "packages": "-p chip -p old",
            "features": "", "needs_sdk": "false", "needs_programs": "false", "needs_sdl_tests": "false",
            "needs_doc_tests": "false",
        })
        full, _ = affected.plan("--full")
        self.assertEqual((full["scope"], full["packages"], full["selection"]), ("full", "", "all()"))
        self.assertTrue(all(v == "true" for k, v in full.items() if k.startswith("needs_")))
        core = affected.outputs(self.workspace, {"top-core"})
        self.assertIn("top-core/span-coverage", core["features"])
        self.assertNotIn("top-sh7604/", core["features"])
        sh = affected.outputs(self.workspace, {"top-sh7604"})
        self.assertEqual(sh["features"], "--features top-sh7604/fold-coverage")
        self.assertEqual(full["features"], core["features"] + ",top-sh7604/fold-coverage")

    def test_special_jobs_and_transitive_firmware(self):
        for package in ("top-app", "top-core", "compat-sweep", "top-probe", "top-gfx-gl"):
            plan = affected.outputs(self.workspace, {package})
            self.assertEqual((plan["needs_sdk"], plan["needs_programs"]), ("true", "true"))
        for package in ("top-gfx-sdl", "top-platform-sdl"):
            self.assertEqual(affected.outputs(self.workspace, {package})["needs_sdl_tests"], "true")
        self.assertEqual(affected.outputs(self.workspace, {"top-state"})["needs_doc_tests"], "true")
        self.workspace.users["top-music"].add("ui")
        self.workspace.testers["ui"].add("viewer")
        for package in ("top-md", "top-music", "top-session", "top-systems", "top-machine-sega", "viewer"):
            plan = affected.outputs(self.workspace, {package})
            self.assertEqual((plan["needs_sdk"], plan["needs_programs"]), ("true", "false"))


class TrustedBase(unittest.TestCase):
    def test_only_push_uses_before_for_action_and_schema_history(self):
        workflow = (CI.parents[1] / ".github/workflows/ci.yml").read_text(encoding="utf-8")
        step = workflow.split("- name: CPU action revisions and savestate schemas against the trusted base\n")[1]
        step = step.split("\n      - ", 1)[0]
        # On pull_request synchronize, before is the previous unmerged PR tip.
        self.assertEqual(
            [line.strip() for line in step.splitlines() if line.strip().startswith("EVENT_BASE:")],
            ["EVENT_BASE: ${{ github.event.merge_group.base_sha || (github.event_name == 'push' && github.event.before) || '' }}"],
        )
        self.assertIn("base=$(tools/ci/base-commit.sh)", step)


@unittest.skipUnless(shutil.which("jq"), "the Linux gate uses jq")
class Gate(unittest.TestCase):
    def setUp(self):
        workflow = (CI.parents[1] / ".github/workflows/ci.yml").read_text(encoding="utf-8")
        gate = workflow.split("\n  gate:\n")[1]
        self.assertIn("github.event.pull_request.draft && 'draft, tests not run' || 'gate'", gate)
        self.expression = gate.split("""jq -e --arg draft "$DRAFT" '""")[1].split("'")[0]
        self.jobs = {job: {"result": "success"} for job in ("prepare", "fast", "clippy", "build-tests", "tests-1")}
        self.jobs["prepare"]["outputs"] = {"code": "true", "needs_programs": "false"}
        self.jobs["build-tests"]["outputs"] = {"shards": "1"}
        for job in ("programs", "tests-2", "tests-3", "tests-4", "tests-5", "tests-6"):
            self.jobs[job] = {"result": "skipped"}

    def passes(self, draft="false"):
        result = subprocess.run(["jq", "-e", "--arg", "draft", draft, self.expression],
                                input=json.dumps(self.jobs), text=True, capture_output=True)
        self.assertIn(result.returncode, (0, 1), result.stderr)
        return result.returncode == 0

    def test_skips_require_explicit_outputs(self):
        self.assertTrue(self.passes())
        for flag in ("true", "", None):
            self.jobs["prepare"]["outputs"]["needs_programs"] = flag
            self.assertFalse(self.passes())
        self.jobs["programs"]["result"] = "success"
        self.assertTrue(self.passes())
        for shards in ("2", "6", "", "0", "7", "1.5"):
            self.jobs["build-tests"]["outputs"]["shards"] = shards
            self.assertFalse(self.passes())

    def test_failed_or_unexpectedly_skipped_dependency_blocks(self):
        for job in self.jobs:
            for status in ("failure", "cancelled", "skipped"):
                if status == self.jobs[job]["result"]:
                    continue
                with mock.patch.dict(self.jobs[job], result=status):
                    self.assertFalse(self.passes(), (job, status))

    def test_drafts_still_need_clippy_and_text_still_needs_fast(self):
        self.jobs["build-tests"]["result"] = self.jobs["tests-1"]["result"] = "skipped"
        self.jobs["prepare"]["outputs"]["needs_programs"] = "true"
        self.assertTrue(self.passes("true"))
        self.assertFalse(self.passes())
        self.jobs["clippy"]["result"] = "skipped"
        self.assertFalse(self.passes("true"))
        self.jobs["prepare"]["outputs"]["code"] = "false"
        self.assertTrue(self.passes())
        self.jobs["fast"]["result"] = "failure"
        self.assertFalse(self.passes())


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

    def test_only_selected_watchers_must_rebuild(self):
        self.write("schemas/a.lock", "changed")
        self.stage()
        self.assertEqual(times.check("", ["top-base"])[0], [])
        self.assertEqual(len(times.check("", ["top-state"])[0]), 1)
        self.assertEqual(times.check("Checking top-state v1", ["top-state"])[0], [])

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
