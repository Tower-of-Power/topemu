# SPDX-License-Identifier: MPL-2.0
"""Fixture tests for tools/arch_lint.py (standard library only).

Each ADR-0003 / ADR-0004 rule gets a failing and a passing fixture tree
built in a temporary directory. Run with:
    python3 -m unittest discover -s tools/tests -v
"""

import contextlib
import importlib.util
import io
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

_SPEC = importlib.util.spec_from_file_location(
    "arch_lint", Path(__file__).resolve().parent.parent / "arch_lint.py"
)
arch_lint = importlib.util.module_from_spec(_SPEC)
sys.modules["arch_lint"] = arch_lint
_SPEC.loader.exec_module(arch_lint)


def write(root: Path, rel: str, content: str) -> None:
    path = root / rel
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(content, encoding="utf-8")


def manifest(name: str, extra: str = "") -> str:
    return f'[package]\nname = "{name}"\nversion = "0.1.0"\nedition = "2024"\n{extra}'


def top_arch(layer: str, fields: str = "") -> str:
    return f'\n[package.metadata.top-arch]\nlayer = "{layer}"\n{fields}'


CORE_LIB = "#![no_std]\n#![forbid(unsafe_code)]\n"


class StripTests(unittest.TestCase):
    def test_literals_and_comments(self) -> None:
        for source, plain, masked in [
            ("a('\"'); b", "a(   ); b", "a(0  ); b"),
            ("a('\\''); b", "a(    ); b", "a(0   ); b"),
            ("m(b'x', b\"y\")", "m(    ,     )", "m(0   , 0   )"),
            ('br#"a"b"# + r#in', " " * 9 + " + r#in", "0" + " " * 8 + " + r#in"),
            ("&'a T // x", "&'a T     ", "&'a T     "),
            ('"a\\\nb" c', "   \n   c", "0  \n   c"),
            ("/* a\n*/ b", "    \n   b", "    \n   b"),
        ]:
            with self.subTest(source=source):
                self.assertEqual(arch_lint.strip_noncode(source), plain)
                self.assertEqual(arch_lint.strip_noncode(source, keep_literal_tokens=True), masked)


class DataTableTests(unittest.TestCase):
    def load(self, files: dict[str, str]):
        with tempfile.TemporaryDirectory() as directory:
            for name, content in files.items():
                write(Path(directory), name, content)
            errors: list[str] = []
            return arch_lint.load_data_tables(Path(directory), errors), errors

    def test_checked_in_files_load(self) -> None:
        self.assertEqual(arch_lint.DATA_ERRORS, [])
        self.assertIn("top-core", arch_lint.ALLOWED_WORKSPACE_DEPS)

    def test_rows_of_all_files_merge(self) -> None:
        tables, errors = self.load({
            "top-a.toml": '[crates.top-a]\nfoundation = true\ndeps = ["top-b"]\n'
                          'test_only_deps = ["top-c"]\ntest_only_external_deps = ["tempfile"]\n',
            "nes.toml": 'reserved_chips = ["top-n"]\n[dyn_allowlist]\nSink = "why"\n'
                        '[dyn_sites."x.rs"]\nFn = "why"\n[inspect_observers]\nWatch = ["n.rs"]\n',
            "sms.toml": '[crates.top-b]\n[inspect_observers]\nMux = ["s.rs"]\n'
                        '[std_sites]\n"t.rs" = "why"\n[derived_power_on]\n"p.rs" = ["State"]\n'
                        '[island_local_cells."c.rs"]\ncell = "Cell"\nreason = "why"\n'
                        '[single_view_sinks."v.rs"]\nTap = "why"\n',
        })
        self.assertEqual(errors, [])
        self.assertEqual(tables, arch_lint.DataTables(
            reserved_chips={"top-n"},
            allowed_workspace_deps={"top-a": arch_lint.FOUNDATION | {"top-b"}, "top-b": set()},
            test_only_workspace_deps={"top-a": {"top-c"}},
            test_only_external_deps={"top-a": {"tempfile"}},
            dyn_allowlist={"Sink": "why"}, dyn_sites={"x.rs": {"Fn": "why"}},
            inspect_observers={"Watch": {"n.rs"}, "Mux": {"s.rs"}}, std_sites={"t.rs": "why"},
            island_local_cells={"c.rs": ("Cell", "why")}, derived_power_on={"p.rs": {"State"}},
            single_view_sinks={"v.rs": {"Tap": "why"}},
        ))

    def test_row_in_two_files_is_refused(self) -> None:
        for row, expected in [
            ('[dyn_sites."x.rs"]\nFn = "why"\n', "dyn_sites row 'x.rs'"),
            ("[crates.top-a]\n", "crates row 'top-a'"),
            ('reserved_chips = ["top-n"]\n', "reserved_chips row 'top-n'"),
        ]:
            with self.subTest(row=row):
                _, errors = self.load({"nes.toml": row, "sms.toml": row})
                self.assertEqual(errors, [f"tools/arch_lint.d/sms.toml: {expected} is already in "
                                          "tools/arch_lint.d/nes.toml"])

    def test_malformed_files_are_reported(self) -> None:
        for content, expected in [
            ("[typo]\n", "unknown table 'typo'"),
            ("[crates.top-a]\ntypo = []\n", "crates row 'top-a' must be"),
            ('[crates.top-a]\ndeps = "top-b"\n', "crates row 'top-a' must be"),
            ('[crates.top-a]\nfoundation = "yes"\n', "crates row 'top-a' must be"),
            ('reserved_chips = "top-n"\n', "reserved_chips must be a list"),
            ('dyn_sites = ["x.rs"]\n', "dyn_sites must be a table"),
            ('[dyn_sites."x.rs"]\nFn = ""\n', "dyn_sites row 'x.rs' must be"),
            ("[dyn_allowlist]\nSink = 1\n", "dyn_allowlist row 'Sink' must be"),
            ('[island_local_cells."c.rs"]\ncell = "Cell"\n', "island_local_cells row 'c.rs' must be"),
            ('[inspect_observers]\nWatch = "n.rs"\n', "inspect_observers row 'Watch' must be"),
            ("not toml", "nes.toml: "),
        ]:
            with self.subTest(content=content):
                _, errors = self.load({"nes.toml": content})
                self.assertEqual(len(errors), 1, errors)
                self.assertIn(expected, errors[0])
        self.assertIn("no lint data files", self.load({})[1][0])

    def test_data_errors_fail_the_lint(self) -> None:
        with (tempfile.TemporaryDirectory() as directory,
              mock.patch.object(arch_lint, "DATA_ERRORS", ["bad row"]),
              contextlib.redirect_stdout(io.StringIO()) as output):
            self.assertEqual(arch_lint.run_checks(Path(directory), None), 1)
        self.assertIn("bad row", output.getvalue())


class FixtureCase(unittest.TestCase):
    def setUp(self) -> None:
        self._tmp = tempfile.TemporaryDirectory()
        self.root = Path(self._tmp.name)

    def tearDown(self) -> None:
        self._tmp.cleanup()

    def errors_of(self, check) -> list[str]:
        errors: list[str] = []
        check(self.root, errors)
        return errors

    def add_crate(self, name: str, extra_manifest: str = "", files: dict | None = None) -> None:
        write(self.root, f"crates/{name}/Cargo.toml", manifest(name, extra_manifest))
        write(self.root, f"crates/{name}/src/lib.rs", CORE_LIB)
        for rel, content in (files or {}).items():
            write(self.root, f"crates/{name}/src/{rel}", content)


class FileNameTests(FixtureCase):
    def test_tracked_paths_can_be_checked_out_on_windows(self) -> None:
        subprocess.run(["git", "init", "-q", str(self.root)], check=True)
        for path, valid in [("src/aux.rs", False), ("src/AUX", False), ("nul/a.rs", False),
                            ("com1.tar.gz", False), ("a:b", False), ("end.", False),
                            ("src/aux_screen.rs", True), ("src/auxiliary.rs", True),
                            ("com.rs", True), ("src/x.aux", True), (".gitignore", True)]:
            with self.subTest(path=path):
                write(self.root, path, "")
                self.assertEqual(self.errors_of(arch_lint.check_file_names), [])
                subprocess.run(["git", "-C", str(self.root), "add", path], check=True)
                self.assertEqual(not self.errors_of(arch_lint.check_file_names), valid)
                subprocess.run(["git", "-C", str(self.root), "rm", "-qf", path], check=True)

    def test_paths_that_differ_only_in_case_are_reported(self) -> None:
        with mock.patch.object(arch_lint.subprocess, "run") as run:
            write(self.root, ".git/HEAD", "")
            run.return_value.stdout = "docs/A.md\0docs/a.md\0docs/b.md\0"
            self.assertEqual(self.errors_of(arch_lint.check_file_names),
                             ["docs/a.md: differs from docs/A.md only in case"])


class HackDefaultTests(FixtureCase):
    def test_registry_requires_a_boolean_default(self) -> None:
        write(self.root, "docs/hacks/HACK-0001-fixture.md", "fixture")
        for field, valid in [("default = true", True), ("default = false", True),
                             ("", False), ('default = "true"', False), ("default = 1", False)]:
            with self.subTest(field=field):
                write(self.root, "docs/hacks/REGISTRY.toml",
                      '[[hacks]]\nid = "HACK-0001"\nstatus = "active"\n' + field)
                self.assertEqual(not self.errors_of(arch_lint.check_hacks), valid)

    def test_registry_requires_a_known_status(self) -> None:
        write(self.root, "docs/hacks/HACK-0001-fixture.md", "fixture")
        for field, valid in [('status = "active"', True), ('status = "enhancement"', True),
                             ('status = "replaced-by-model"', True), ('status = "removed"', True),
                             ("", False), ('status = "option"', False), ("status = true", False)]:
            with self.subTest(field=field):
                write(self.root, "docs/hacks/REGISTRY.toml",
                      '[[hacks]]\nid = "HACK-0001"\ndefault = false\n' + field)
                self.assertEqual(not self.errors_of(arch_lint.check_hacks), valid)

    def test_an_enhancement_is_off_by_default(self) -> None:
        write(self.root, "docs/hacks/HACK-0001-fixture.md", "fixture")
        for status, default, valid in [("enhancement", "false", True), ("enhancement", "true", False),
                                       ("active", "true", True), ("active", "false", True)]:
            with self.subTest(status=status, default=default):
                write(self.root, "docs/hacks/REGISTRY.toml",
                      f'[[hacks]]\nid = "HACK-0001"\nstatus = "{status}"\ndefault = {default}\n')
                errors = self.errors_of(arch_lint.check_hacks)
                self.assertEqual(not errors, valid)
                if not valid:
                    self.assertIn("off by default", errors[0])


class IslandOwnershipTests(FixtureCase):
    def test_island_escapes_in_core_and_chips(self) -> None:
        cases = [
            ("use core::cell::{Cell as Hidden};", "interior mutability"),
            ("type Flag = core :: cell :: Cell<bool>;", "interior mutability"),
            ("use core::{cell as hidden};", "interior mutability"),
            ("use core::cell::*;", "interior mutability"),
            ("use core::cell::RefCell;", "interior mutability"),
            ("use core as c; type Flag = c::cell::Cell<bool>;", "interior mutability"),
            ("use core::*; use cell::{Cell as Hidden};", "interior mutability"),
            ("use core as c; use c::cell as hidden;", "interior mutability"),
            ("use std::sync::{Once, Condvar, mpsc};", "interior mutability"),
            ("use core::cell::SyncUnsafeCell;", "interior mutability"),
            ("use core::sync::{atomic as hidden};", "atomic state"),
            ("use core::sync::atomic::AtomicBool;", "atomic state"),
            ("fn settle() { core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst); }",
             "atomic state"),
            ("static\nmut SHARED: u8 = 0;", "mutable static"),
            ("std::thread_local!(static SHARED: u8 = 0);", "thread-local state"),
            ("use std::thread_local as hidden;", "thread-local state"),
            ("unsafe impl Send for Island {}", "unsafe escape"),
            ("type Alias = *\nmut Island;", "unsafe escape"),
            ("type Alias = *const Island;", "unsafe escape"),
        ]
        for crate, declaration in [("top-core", ""), ("top-sh7604", top_arch("chip"))]:
            for source, expected in cases:
                with self.subTest(crate=crate, source=source):
                    self.add_crate(crate, declaration, files={"island.rs": source})
                    errors = self.errors_of(arch_lint.check_island_ownership)
                    self.assertTrue(any(expected in error and crate in error for error in errors))

    def test_owned_state_and_test_only_helpers(self) -> None:
        self.add_crate("top-vdp", top_arch("chip"), files={"render.rs": """
            use core::cell::BorrowError;
            struct Cell(u16);
            struct Raster { cells: [Cell; 64] }
            static LUT: [u8; 2] = [1, 2];
            fn product(atomic: u8) -> u8 { atomic * const { 2 } }
            const DESCRIPTION: &str = "use a RefCell";
            // An unsafe escape would bypass the owner.
            #[cfg(test)]
            mod tests {
                std::thread_local!(static HITS: core::cell::Cell<u64> = core::cell::Cell::new(0));
            }
        """})
        self.assertEqual(self.errors_of(arch_lint.check_island_ownership), [])

    def test_test_attr_blanked_but_cfg_variant_keeps_production_visible(self) -> None:
        self.add_crate("top-vdp", top_arch("chip"), files={"render.rs": """
            enum Pass { Run, #[cfg(test)] Legacy, }
            struct S;
            impl S { fn f() { let _c = core::cell::RefCell::new(0); } }
            #[test]
            fn t() { let _c = core::cell::RefCell::new(0); }
        """})
        errors = self.errors_of(arch_lint.check_island_ownership)
        self.assertEqual(len(errors), 1, errors)
        self.assertIn("render.rs:4:", errors[0])

    def test_generated_ownership_paths(self) -> None:
        self.add_crate("top-state-derive", "[lib]\nproc-macro = true\n",
                       files={"emit.rs": "quote! { static mut SHARED: u8 = 0; }"})
        self.add_crate("top-state")
        write(self.root, "target/debug/build/top-state-fixture/out/schemas.rs",
              "static mut TABLE: u8 = 0;")
        errors = self.errors_of(arch_lint.check_island_ownership)
        self.assertEqual(len(errors), 2)
        self.assertTrue(any("emit.rs" in error for error in errors))
        self.assertTrue(any("schemas.rs" in error for error in errors))

    def test_span_coverage_exception_is_narrow(self) -> None:
        self.add_crate("top-vdp", top_arch("chip"), files={"span_coverage.rs": """
use core::cell::Cell;
std::thread_local!(static HITS: Cell<Hits> = Cell::default());
        """})
        lib = self.root / "crates/top-vdp/src/lib.rs"
        self.assertTrue(self.errors_of(arch_lint.check_island_ownership))
        lib.write_text(CORE_LIB + arch_lint.VDP_SPAN_MODULE)
        self.assertEqual(self.errors_of(arch_lint.check_island_ownership), [])
        path = self.root / arch_lint.VDP_SPAN_COVERAGE
        path.write_text(path.read_text() + "\nstatic mut STATE: u8 = 0;\n")
        errors = self.errors_of(arch_lint.check_island_ownership)
        self.assertEqual(len(errors), 1)
        self.assertIn("mutable static", errors[0])

    def test_span_coverage_exception_covers_one_file_and_one_counter(self) -> None:
        counter = "\n".join(arch_lint.VDP_SPAN_COUNTER) + "\n"
        self.add_crate("top-vdp", top_arch("chip"), files={"span_coverage.rs": "\n" + counter,
                                         "render.rs": "\n" + counter})
        lib = self.root / "crates/top-vdp/src/lib.rs"
        lib.write_text(CORE_LIB + arch_lint.VDP_SPAN_MODULE)
        errors = self.errors_of(arch_lint.check_island_ownership)
        self.assertEqual(len(errors), 2)
        self.assertTrue(all("render.rs" in error for error in errors))
        (self.root / "crates/top-vdp/src/render.rs").write_text("")
        path = self.root / arch_lint.VDP_SPAN_COVERAGE
        path.write_text(path.read_text() + arch_lint.VDP_SPAN_COUNTER[1] + "\n")
        errors = self.errors_of(arch_lint.check_island_ownership)
        self.assertEqual(len(errors), 1)
        self.assertIn("thread-local state", errors[0])

    def test_listed_cell_allows_only_that_cell(self) -> None:
        cells = {"crates/top-core/src/memo.rs": ("Cell", "fixture")}
        with mock.patch.object(arch_lint, "ISLAND_LOCAL_CELLS", cells):
            for source, reason in [
                ("use core::cell::Cell;", None),
                ("use core::{cell::Cell, ops::Deref};", None),
                ("use core::cell::Cell; use core::cell::RefCell;", "interior mutability"),
                ("struct Memo(core::cell::Cell<u8>); static mut HITS: u8 = 0;", "mutable static"),
                ("struct Memo(u8);", "unused"),
            ]:
                with self.subTest(source=source):
                    self.add_crate("top-core", files={"memo.rs": source})
                    errors = self.errors_of(arch_lint.check_island_ownership)
                    self.assertEqual(len(errors), 0 if reason is None else 1, errors)
                    if reason:
                        self.assertIn(reason, errors[0])

    def test_main_runs_the_ownership_check(self) -> None:
        self.add_crate("top-core", files={"island.rs": "static mut SHARED: u8 = 0;"})
        out = io.StringIO()
        with mock.patch.object(sys, "argv", ["arch_lint.py", "--root", str(self.root)]), \
                contextlib.redirect_stdout(out):
            self.assertEqual(arch_lint.main(), 1)
        self.assertIn("island.rs:1: mutable static violates island ownership", out.getvalue())

    def test_main_runs_the_unknowns_ledger_check(self) -> None:
        for slug in ("a", "b"):
            write(self.root, f"docs/unknowns/U-0100-{slug}.md", "# no header\n")
        out = io.StringIO()
        with mock.patch.object(sys, "argv", ["arch_lint.py", "--root", str(self.root)]), \
                contextlib.redirect_stdout(out):
            self.assertEqual(arch_lint.main(), 1)
        self.assertIn("claimed by both U-0100-a.md and U-0100-b.md", out.getvalue())


class FrontendRulesTests(FixtureCase):
    LINTS = "[lints]\nworkspace = true\n"

    def workspace(self, members: list[str], exclude: list[str] | None = None) -> None:
        write(self.root, "Cargo.toml",
              f'[workspace]\nresolver = "3"\nmembers = {members!r}\n'
              f'exclude = {(exclude or [])!r}\n'
              '[workspace.lints.rust]\nunsafe_code = "forbid"\n')

    def lock(self) -> None:
        subprocess.run(["cargo", "generate-lockfile", "--offline"],
                       cwd=self.root, check=True, capture_output=True)

    def test_font_and_code_license_policies(self) -> None:
        for expression, code, font in [
            ("OFL-1.1", False, True),
            ("ISC", True, False),
            ("BSL-1.0", True, False),
            ("LicenseRef-Ubuntu-Font-Licence-1.0", False, False),
            ("(MIT OR Apache-2.0) AND Unicode-3.0", True, False),
            ("MIT AND (OFL-1.1 OR Zlib)", True, True),
            ("MIT AND (Zlib OR GPL-3.0-only", False, False),
            ("MIT OR AND", False, False),
            ("MIT/Apache-2.0", True, True),
        ]:
            with self.subTest(expression=expression):
                self.assertEqual(arch_lint.license_allowed(expression, arch_lint.CODE_LICENSES), code)
                self.assertEqual(arch_lint.license_allowed(expression, arch_lint.FONT_LICENSES), font)

    def test_shipped_graph_path_fixtures(self) -> None:
        self.workspace(["app"], ["wrapper", "leaf"])
        write(self.root, "app/Cargo.toml", manifest(
            "app", 'license = "MIT"\n[build-dependencies]\nwrapper = {path="../wrapper"}'))
        for directory in ("app", "wrapper", "leaf"):
            write(self.root, directory + "/src/lib.rs", "")
        for name, license, expected in [
            ("leaf", "(MIT OR Apache-2.0) AND Unicode-3.0", []),
            ("leaf", "MPL-2.0+", []),
            ("leaf", "GPL-2.0+", ["leaf: disallowed code licence GPL-2.0+"]),
            ("leaf", "GPL-3.0-only", ["leaf: disallowed code licence GPL-3.0-only"]),
            ("leaf", None, ["leaf: missing code licence"]),
            ("leaf", "MIT AND OFL-1.1", ["leaf: disallowed code licence MIT AND OFL-1.1"]),
            ("winit", "MIT", ["banned resolved package: winit"]),
            ("epaint_default_fonts", "MIT", ["banned resolved package: epaint_default_fonts"]),
        ]:
            with self.subTest(name=name, license=license):
                write(self.root, "wrapper/Cargo.toml", manifest("wrapper",
                      'license = "MIT"\n[dependencies]\n'
                      f'alias = {{ package = "{name}", path = "../leaf" }}'))
                write(self.root, "leaf/Cargo.toml", manifest(name, f'license = "{license}"' if license else ""))
                self.lock()
                shipped: set = set()
                self.assertEqual(arch_lint.check_shipped_graph(
                    self.root, "x86_64-unknown-linux-gnu", ["--offline"], shipped), expected)
                if license == "MPL-2.0+":
                    self.assertIn(("leaf", "0.1.0", "MPL-2.0"), shipped)

    def test_native_licence_exception_is_package_and_version_specific(self) -> None:
        package = "glslang-sys"
        version = "0.8.1+275822a"
        declared = "MIT OR Apache-2.0"
        native = arch_lint.NATIVE_CODE_LICENSES[package]
        self.assertTrue(arch_lint.code_license_allowed(package, version, declared))
        for name, release, expression in [
            (package, "0.8.1+abcdef0", declared),
            (package, version, "Apache-2.0"),
            (package, version, "GPL-3.0-or-later"),
            ("other-sys", version, f"({declared}) AND {native}"),
        ]:
            with self.subTest(name=name, release=release, expression=expression):
                self.assertFalse(arch_lint.code_license_allowed(name, release, expression))

    def test_rust_version_follows_the_ui_closure(self) -> None:
        self.workspace(["top-ui", "panel", "core"])
        for directory in ("top-ui", "panel", "core"):
            write(self.root, directory + "/src/lib.rs", "")
        write(self.root, "top-ui/Cargo.toml", manifest(
            "top-ui", 'license = "MIT"\nrust-version = "1.95"\n'
            '[dependencies]\nunicode-properties = {path="../unicode-properties"}'))
        write(self.root, "unicode-properties/Cargo.toml", manifest("unicode-properties", 'license = "MIT"'))
        write(self.root, "unicode-properties/src/lib.rs", "")
        for panel, core, expected in [
            ("1.95", "1.85.0", []),
            ("1.95", None, []),
            ("1.85", "1.85", ["panel: UI closure requires rust-version 1.95"]),
            (None, "1.85", ["panel: UI closure requires rust-version 1.95"]),
            ("1.95", "1.86", ["core: outside UI closure rust-version exceeds 1.85"]),
            ("1.95", "1.85.1", ["core: outside UI closure rust-version exceeds 1.85"]),
        ]:
            with self.subTest(panel=panel, core=core):
                version = lambda v: f'rust-version = "{v}"\n' if v else ""
                write(self.root, "panel/Cargo.toml", manifest(
                    "panel", 'license = "MIT"\n' + version(panel)
                    + '[dependencies]\ntop-ui = {path="../top-ui"}'))
                write(self.root, "core/Cargo.toml", manifest("core", 'license = "MIT"\n' + version(core)))
                self.lock()
                self.assertEqual(arch_lint.check_shipped_graph(
                    self.root, "x86_64-unknown-linux-gnu", ["--offline"]), expected)

    def test_notice_inventory_covers_the_shipped_graph(self) -> None:
        self.workspace(["app"], ["leaf"])
        write(self.root, "app/Cargo.toml", manifest(
            "app", 'license = "MIT"\n[dependencies]\nleaf = {path="../leaf"}'))
        write(self.root, "leaf/Cargo.toml", manifest("leaf", 'license = "MIT OR Apache-2.0"'))
        for directory in ("app", "leaf"):
            write(self.root, directory + "/src/lib.rs", "")
        self.lock()
        shipped: set = set()
        self.assertEqual(arch_lint.check_shipped_graph(
            self.root, "x86_64-unknown-linux-gnu", ["--offline"], shipped), [])
        # The workspace's own crates are not third-party notices.
        self.assertEqual(shipped, {("leaf", "0.1.0", "MIT OR Apache-2.0")})
        missing = ["NOTICE: inventory lacks 'leaf 0.1.0  |  MIT OR Apache-2.0'"]
        self.assertEqual(self.errors_of(lambda r, e: arch_lint.check_notice(r, shipped, e)), missing)
        for inventory, expected in [
            ("leaf 0.1.0  |  MIT OR Apache-2.0\n", []),
            ("other 1.0.0  |  MIT\nleaf 0.1.0  |  MIT OR Apache-2.0\n", []),
            ("leaf 0.0.9  |  MIT OR Apache-2.0\n", missing),
            ("leaf 0.1.0  |  MIT\n", missing),
        ]:
            with self.subTest(inventory=inventory):
                write(self.root, "NOTICE", "Rust package inventory\n\n" + inventory)
                self.assertEqual(
                    self.errors_of(lambda r, e: arch_lint.check_notice(r, shipped, e)), expected)

    def test_embedded_fonts_match_their_manifest(self) -> None:
        import hashlib
        data = b"synthetic font bytes"

        def entry(file="A.ttf", license="OFL-1.1", digest=hashlib.sha256(data).hexdigest()) -> str:
            return f'[[font]]\nfile = "{file}"\nlicense = "{license}"\nsha256 = "{digest}"\n'

        fonts = self.root / "crates/top-ui/fonts"
        fonts.mkdir(parents=True)
        (fonts / "A.ttf").write_bytes(data)
        for manifest_text, extra, expected in [
            (entry(), None, []),
            (entry(digest="0" * 64), None, ["A.ttf: font SHA-256 mismatch"]),
            (entry(license="LicenseRef-Ubuntu-Font-Licence-1.0"), None,
             ["A.ttf: disallowed font licence LicenseRef-Ubuntu-Font-Licence-1.0"]),
            (entry(), "src/Stray.otf", ["embedded font inventory differs from manifest"]),
            (entry() + entry(file="Gone.ttf"), None, ["embedded font inventory differs from manifest"]),
        ]:
            with self.subTest(manifest=manifest_text, extra=extra):
                write(self.root, "crates/top-ui/fonts/manifest.toml", manifest_text)
                stray = self.root / "crates/top-ui" / extra if extra else None
                if stray:
                    stray.parent.mkdir(parents=True, exist_ok=True)
                    stray.write_bytes(data)
                self.assertEqual(self.errors_of(arch_lint.check_fonts), expected)
                if stray:
                    stray.unlink()

    def test_paint_callbacks_are_banned_from_the_ui(self) -> None:
        write(self.root, "crates/top-ui/src/lib.rs",
              '// A PaintCallback in a comment or a "PaintCallback" string is not code.\n')
        write(self.root, "crates/top-gfx/src/lib.rs", "use egui::PaintCallback;\n")
        self.assertEqual(self.errors_of(arch_lint.check_paint_callbacks), [])
        write(self.root, "crates/top-devtools/src/vram.rs", "use egui::epaint::PaintCallback;\n")
        self.assertEqual(self.errors_of(arch_lint.check_paint_callbacks),
                         ["crates/top-devtools/src/vram.rs: paint callbacks are forbidden"])

    def test_pure_frontend_requires_no_std_and_float_lint(self) -> None:
        self.workspace(["crates/top-host-api"])
        self.add_crate("top-host-api", self.LINTS)
        path = self.root / "crates/top-host-api/src/lib.rs"
        for source, expected in [
            (CORE_LIB, "must deny clippy::float_arithmetic"),
            ("#![deny(clippy::float_arithmetic)]\n", "must declare #![no_std]"),
            (CORE_LIB + "#![deny(clippy::float_arithmetic)]\nextern crate std as host;\n",
             "may not import std"),
            (CORE_LIB + "#![deny(clippy::float_arithmetic)]\n", None),
        ]:
            with self.subTest(expected=expected):
                path.write_text(source)
                errors = self.errors_of(arch_lint.check_frontend_sources)
                if expected:
                    self.assertEqual(len(errors), 1)
                    self.assertIn(expected, errors[0])
                else:
                    self.assertEqual(errors, [])

    def test_std_exemption_covers_one_exact_path(self) -> None:
        self.workspace(["crates/top-session"])
        self.add_crate("top-session", self.LINTS)
        lib = CORE_LIB + "#![deny(clippy::float_arithmetic)]\n"
        write(self.root, "crates/top-session/src/lib.rs", lib)
        site = "crates/top-session/src/gba/link/tests.rs"
        self.assertIn(site, arch_lint.STD_SITES)
        write(self.root, site, "extern crate std;\n")
        self.assertEqual(self.errors_of(arch_lint.check_frontend_sources), [])
        other = "crates/top-session/src/gba/link/netplay/tests.rs"
        write(self.root, other, "extern crate std;\n")
        errors = self.errors_of(arch_lint.check_frontend_sources)
        self.assertEqual(errors, [f"{other}: 'top-session' may not import std"])

    def test_only_allowlisted_crates_can_drop_workspace_lints(self) -> None:
        self.workspace(["crates/top-libretro", "apps/top-app"])
        self.add_crate("top-libretro")
        write(self.root, "tools/join-bench/Cargo.toml", manifest("join-bench", "[workspace]\n"))
        app = "apps/top-app/Cargo.toml"
        write(self.root, app, manifest("top-app"))
        errors = self.errors_of(arch_lint.check_frontend_sources)
        self.assertEqual(len(errors), 2)
        self.assertIn("must inherit workspace lints", errors[0])
        self.assertIn("must declare #![deny(unsafe_code)]", errors[1])
        write(self.root, "crates/top-libretro/src/lib.rs", "#![deny(unsafe_code)]\n")
        write(self.root, app, manifest("top-app", self.LINTS))
        self.assertEqual(self.errors_of(arch_lint.check_frontend_sources), [])

    def test_workspace_must_forbid_unsafe(self) -> None:
        write(self.root, "Cargo.toml", '[workspace.lints.rust]\nunsafe_code = "allow"\n')
        self.assertIn("workspace must forbid unsafe_code",
                      self.errors_of(arch_lint.check_frontend_sources)[0])
        self.workspace([])
        self.assertEqual(self.errors_of(arch_lint.check_frontend_sources), [])

    def test_direction_for_frontend_crates(self) -> None:
        for package, dep in [
            ("top-host-api", "top-time"),
            ("top-host-api", "top-core"),
            ("top-probe", "top-gfx"),
            ("top-session", "top-libretro-abi"),
            ("top-session", "top-runtime"),
            ("top-core", "top-probe"),
            ("top-libretro", "top-runtime"),
            ("top-ui", "top-gfx"),
            ("top-ui", "top-gfx-gl"),
        ]:
            with self.subTest(package=package, dep=dep):
                self.add_crate(package, f'[dependencies]\nrenamed = {{ package = "{dep}", path = "../{dep}" }}\n')
                errors = self.errors_of(arch_lint.check_crates)
                if (package, dep) in {("top-host-api", "top-time"), ("top-ui", "top-gfx")}:
                    self.assertEqual(errors, [])
                else:
                    self.assertTrue(any(f"'{package}'" in error and f"'{dep}'" in error
                                        for error in errors))
                (self.root / f"crates/{package}/Cargo.toml").unlink()

    def test_a_backend_may_reach_the_painter_from_its_tests_only(self) -> None:
        ui = 'top-ui = { path = "../top-ui" }\n'
        for package in ("top-gfx-sdl", "top-gfx-gl"):
            for section, allowed in [
                ("[dev-dependencies]\n", True),
                ("[target.'cfg(unix)'.dev-dependencies]\n", True),
                ("[dependencies]\n", False),
                ("[build-dependencies]\n", False),
                ("[target.'cfg(unix)'.dependencies]\n", False),
                # The shipped edge fails even beside a test-only one.
                ("[dependencies]\n" + ui + "[dev-dependencies]\n", False),
            ]:
                with self.subTest(package=package, section=section):
                    self.add_crate(package, section + ui)
                    errors = self.errors_of(arch_lint.check_crates)
                    self.assertEqual(not errors, allowed, errors)
                    if not allowed:
                        self.assertIn(f"'{package}' may not depend on 'top-ui'", errors[0])
                    (self.root / f"crates/{package}/Cargo.toml").unlink()
        # No other crate has the exemption.
        self.add_crate("top-gfx", "[dev-dependencies]\n" + ui)
        self.assertIn("'top-gfx' may not depend on 'top-ui'",
                      self.errors_of(arch_lint.check_crates)[0])

    def test_direction_holds_through_an_edge_the_table_allows(self) -> None:
        # The table refuses these edges today. If a later change allowed
        # the middle one, the transitive rules must still fail.
        for package, middle, dep, expected in [
            ("top-session", "top-media", "top-gfx",
             "'top-session' must not depend on 'top-gfx' below the frontend boundary"),
            ("top-core", "top-audio", "top-probe",
             "'top-core' must not depend on 'top-probe' (transitively)"),
        ]:
            with self.subTest(package=package):
                allowed = arch_lint.ALLOWED_WORKSPACE_DEPS[middle] | {dep}
                self.add_crate(package, f'[dependencies]\n{middle} = {{ path = "../{middle}" }}\n')
                self.add_crate(middle, f'[dependencies]\n{dep} = {{ path = "../{dep}" }}\n')
                self.add_crate(dep)
                with mock.patch.dict(arch_lint.ALLOWED_WORKSPACE_DEPS, {middle: allowed}):
                    errors = self.errors_of(arch_lint.check_crates)
                self.assertTrue(any(error.startswith(expected) for error in errors), errors)
                for name in (package, middle, dep):
                    (self.root / f"crates/{name}/Cargo.toml").unlink()

    def test_resolved_transitive_dependency_and_default_std_feature(self) -> None:
        self.workspace(["crates/top-host-api", "crates/top-time"], ["external"])
        self.add_crate("top-host-api", '[dependencies]\ntop-time = { path = "../top-time" }')
        self.add_crate("top-time")
        write(self.root, "external/Cargo.toml",
              manifest("renamed-leaf", '[features]\ndefault = ["std"]\nstd = []\n'))
        write(self.root, "external/src/lib.rs", CORE_LIB)
        self.lock()
        self.assertEqual(self.errors_of(arch_lint.check_frontend_resolve), [])
        for default in ("true", "false"):
            with self.subTest(default=default):
                self.add_crate("top-time", '[dependencies]\nother = { package = "renamed-leaf", '
                               f'path = "../../external", default-features = {default} }}')
                self.lock()
                errors = self.errors_of(arch_lint.check_frontend_resolve)
                self.assertIn("'top-host-api' may not resolve external dependency 'renamed-leaf'",
                              errors)
                with mock.patch.object(arch_lint, "PURE_FRONTEND_EXTERNAL_ALLOWLIST", {"renamed-leaf"}):
                    errors = self.errors_of(arch_lint.check_frontend_resolve)
                expected = ["'top-host-api' resolves 'renamed-leaf' with the std feature"]
                self.assertEqual(errors, expected if default == "true" else [])

    def test_libc_std_exception_is_pinned_to_the_reviewed_build(self) -> None:
        self.workspace(["crates/top-probe"], ["external"])
        write(self.root, "external/src/lib.rs", CORE_LIB)
        # The last row is an allowlisted package other than libc at the same pin.
        for name, version, features, permitted in [
            ("libc", "0.2.191", '"std"', True),
            ("libc", "0.2.192", '"std"', False),
            ("libc", "0.2.191", '"std", "extra_traits"', True),
            ("libc", "0.2.191", '"std", "align"', False),
            ("cfg-if", "0.2.191", '"std"', False),
        ]:
            with self.subTest(name=name, version=version, features=features):
                self.add_crate("top-probe", '[dependencies]\n'
                               f'libc = {{ path = "../../external", package = "{name}" }}')
                cargo = manifest(name, f'[features]\ndefault = [{features}]\nstd = []\nextra_traits = []\nalign = []')
                write(self.root, "external/Cargo.toml", cargo.replace('version = "0.1.0"',
                                                                       f'version = "{version}"'))
                self.lock()
                expected = [] if permitted else [f"'top-probe' resolves '{name}' with the std feature"]
                self.assertEqual(self.errors_of(arch_lint.check_frontend_resolve), expected)

    def test_history_codec_is_for_the_session_and_its_reviewed_build(self) -> None:
        self.workspace(["crates/top-session", "crates/top-probe"], ["external"])
        write(self.root, "external/src/lib.rs", CORE_LIB)
        for user, name, version, permitted in [
            ("top-session", "lz4_flex", "0.14.2", True),
            ("top-session", "twox-hash", "2.1.5", True),
            ("top-session", "lz4_flex", "0.14.3", False),
            ("top-probe", "lz4_flex", "0.14.2", False),
            ("top-probe", "twox-hash", "2.1.5", False),
        ]:
            with self.subTest(user=user, name=name, version=version):
                for crate in ("top-session", "top-probe"):
                    self.add_crate(crate, f'[dependencies]\n{name} = {{ path = "../../external" }}'
                                   if crate == user else "")
                cargo = manifest(name, '[features]\ndefault = ["std"]\nstd = []')
                write(self.root, "external/Cargo.toml",
                      cargo.replace('version = "0.1.0"', f'version = "{version}"'))
                self.lock()
                expected = [] if permitted else [
                    f"'{user}' resolves '{name}' with the std feature",
                    f"'{user}' may not resolve external dependency '{name}'"]
                self.assertEqual(self.errors_of(arch_lint.check_frontend_resolve), expected)

    def test_pure_closure_stops_at_host_only_edges(self) -> None:
        self.workspace(["crates/top-host-api"], ["external", "derive"])
        write(self.root, "external/Cargo.toml",
              manifest("std-leaf", '[features]\ndefault = ["std"]\nstd = []\n'))
        write(self.root, "external/src/lib.rs", CORE_LIB)
        write(self.root, "derive/Cargo.toml", manifest(
            "derive", '[lib]\nproc-macro = true\n[dependencies]\nstd-leaf = { path = "../external" }'))
        write(self.root, "derive/src/lib.rs", "")
        leaf = "std-leaf = { path = \"../../external\" }"
        for section, expected in [
            ("[build-dependencies]\n" + leaf, []),
            # A dev-dependency never links into the shipped pure crate.
            ("[dev-dependencies]\n" + leaf, []),
            ('[dependencies]\nderive = { path = "../../derive" }',
             ["'top-host-api' may not resolve external dependency 'derive'"]),
            ("[dependencies]\n" + leaf,
             ["'top-host-api' resolves 'std-leaf' with the std feature",
              "'top-host-api' may not resolve external dependency 'std-leaf'"]),
        ]:
            with self.subTest(section=section):
                self.add_crate("top-host-api", section)
                self.lock()
                self.assertEqual(self.errors_of(arch_lint.check_frontend_resolve), expected)

    def test_only_binding_crates_may_name_system_bindings(self) -> None:
        write(self.root, "external/Cargo.toml", manifest("native", 'links = "native"\n'))
        write(self.root, "external/src/lib.rs", CORE_LIB)
        write(self.root, "external/build.rs", "fn main() {}")
        write(self.root, "wrapper/Cargo.toml",
              manifest("wrapper", '[dependencies]\nnative = { path = "../external" }'))
        write(self.root, "wrapper/src/lib.rs", CORE_LIB)
        for package in ("top-runtime", "top-gfx-gl", "top-gfx-metal"):
            with self.subTest(package=package):
                self.workspace([f"crates/{package}"], ["external", "wrapper"])
                self.add_crate(package, '[dependencies]\nwrapper = { path = "../../wrapper" }')
                self.lock()
                errors = self.errors_of(arch_lint.check_frontend_resolve)
                self.assertEqual(errors, ["'top-runtime' may not depend on system binding 'native'"]
                                 if package == "top-runtime" else [])

    def test_sdl_linking_only_in_the_two_crates_named_by_adr_0014(self) -> None:
        write(self.root, "external/Cargo.toml", manifest("sdl3"))
        write(self.root, "external/src/lib.rs", CORE_LIB)
        for package in ("top-platform-sdl", "top-gfx-sdl", "top-app"):
            with self.subTest(package=package):
                directory = "apps" if package == "top-app" else "crates"
                member = f"{directory}/{package}"
                self.workspace([member], ["external"])
                write(self.root, f"{member}/Cargo.toml", manifest(
                    package, '[dependencies]\nsdl3 = { path = "../../external" }'))
                write(self.root, f"{member}/src/lib.rs", CORE_LIB)
                self.lock()
                errors = self.errors_of(arch_lint.check_frontend_resolve)
                self.assertEqual(errors, ["'top-app' may not link SDL through 'sdl3' (ADR-0014 §2)"]
                                 if package == "top-app" else [])


class CrateRegistrationTests(FixtureCase):
    def test_top_vectors_may_depend_on_chip_crates(self) -> None:
        self.add_crate(
            "top-vectors",
            '[dependencies]\ntop-m68000 = { path = "../top-m68000" }\n',
        )
        self.add_crate("top-m68000", top_arch("chip"))
        self.assertEqual(self.errors_of(arch_lint.check_crates), [])

    def test_top_vectors_may_not_depend_on_top_core(self) -> None:
        self.add_crate(
            "top-vectors",
            '[dependencies]\ntop-core = { path = "../top-core" }\n',
        )
        self.assertTrue(self.errors_of(arch_lint.check_crates))

    def test_tablegen_depends_on_no_top_crate(self) -> None:
        write(self.root, "tools/tablegen/Cargo.toml", manifest("tablegen"))
        write(self.root, "tools/tablegen/src/main.rs", "fn main() {}\n")
        self.assertEqual(self.errors_of(arch_lint.check_crates), [])
        write(
            self.root,
            "tools/tablegen/Cargo.toml",
            manifest("tablegen", '[dependencies]\ntop-time = { path = "../../crates/top-time" }\n'),
        )
        self.assertTrue(self.errors_of(arch_lint.check_crates))

    def test_unregistered_crate_fails(self) -> None:
        self.add_crate("top-surprise")
        errors = self.errors_of(arch_lint.check_crates)
        self.assertEqual(len(errors), 1)
        self.assertIn("crate 'top-surprise' is not registered", errors[0])
        self.assertIn("[package.metadata.top-arch] in its Cargo.toml", errors[0])

    def test_family_declaration_registers_edges_and_core_membership(self) -> None:
        self.add_crate("top-device", top_arch("chip"))
        self.add_crate(
            "top-family",
            '[dependencies]\ntop-device = { path = "../top-device" }\n'
            + top_arch("family", 'deps = ["top-device"]\n'),
        )
        self.add_crate("top-core", '[dependencies]\ntop-family = { path = "../top-family" }\n')
        self.assertEqual(self.errors_of(arch_lint.check_crates), [])
        write(self.root, "crates/top-family/src/lib.rs", CORE_LIB + "fn f() -> f32 { 0.0 }")
        self.assertTrue(self.errors_of(arch_lint.check_core_source_rules))

    def test_chip_declaration_registers_edges_and_chip_checks(self) -> None:
        self.add_crate("top-device", top_arch("chip"))
        write(self.root, "crates/top-device/src/lib.rs", "//! Specification only.\n")
        self.add_crate("top-vectors", '[dependencies]\ntop-device = { path = "../top-device" }\n')
        self.assertEqual(self.errors_of(arch_lint.check_crates), [])
        self.assertTrue(self.errors_of(arch_lint.check_locks))

    def test_machine_declaration_registers_edges_and_core_membership(self) -> None:
        self.add_crate("top-device", top_arch("chip"))
        self.add_crate("top-family", top_arch("family"))
        for dep in ("top-core", "top-audio", "top-time"):
            self.add_crate(dep)
        machine_deps = ["top-core", "top-device", "top-family", "top-audio"]
        self.add_crate(
            "top-machine-test",
            "[dependencies]\n"
            + "".join(f'{dep} = {{ path = "../{dep}" }}\n' for dep in machine_deps + ["top-time"])
            + top_arch("machine", "deps = [" + ", ".join(f'"{dep}"' for dep in machine_deps) + "]\n"),
        )
        self.add_crate(
            "top-systems",
            '[dependencies]\ntop-core = { path = "../top-core" }\n'
            'top-machine-test = { path = "../top-machine-test" }\n',
        )
        errors = []
        rules = arch_lint.architecture_rules(self.root, errors)
        self.assertEqual(errors, [])
        self.assertTrue({"top-systems", "top-machine-test"} <= rules.core_layer)
        self.assertEqual(self.errors_of(arch_lint.check_crates), [])

    def test_machine_declaration_rejects_host_and_other_machine(self) -> None:
        self.add_crate("top-session")
        self.add_crate("top-machine-other", top_arch("machine"))
        for dep in ("top-session", "top-machine-other"):
            with self.subTest(dep=dep):
                self.add_crate("top-machine-test", top_arch("machine", f'deps = ["{dep}"]\n'))
                errors = self.errors_of(arch_lint.check_crates)
                self.assertEqual(len(errors), 1)
                self.assertIn(f"machine crate 'top-machine-test' top-arch deps edge '{dep}' is forbidden",
                              errors[0])

    def test_core_may_not_depend_on_machine_or_facade(self) -> None:
        self.add_crate("top-machine-test", top_arch("machine"))
        self.add_crate("top-systems")
        for dep in ("top-machine-test", "top-systems"):
            with self.subTest(dep=dep):
                self.add_crate("top-core", f'[dependencies]\n{dep} = {{ path = "../{dep}" }}\n')
                errors = self.errors_of(arch_lint.check_crates)
                self.assertEqual(len(errors), 1)
                self.assertIn(f"'top-core' may not depend on '{dep}'", errors[0])

    def test_consumers_reach_the_core_through_the_facade_only(self) -> None:
        for package, section in (
            ("top-content", "dependencies"), ("top-probe", "dependencies"),
            ("top-session", "dependencies"), ("top-runtime", "dependencies"),
            ("top-libretro", "dependencies"), ("top-ui", "dev-dependencies"),
            ("top-libretro-host", "dev-dependencies"),
        ):
            for dep, expected in (("top-systems", 0), ("top-core", 1)):
                with self.subTest(package=package, dep=dep):
                    self.add_crate(
                        package,
                        f'[{section}]\ntop-core = {{ package = "{dep}", path = "../{dep}" }}\n',
                    )
                    errors = self.errors_of(arch_lint.check_crates)
                    self.assertEqual(len(errors), expected, errors)
                    if errors:
                        self.assertIn(f"'{package}' may not depend on 'top-core'", errors[0])
            (self.root / f"crates/{package}/Cargo.toml").unlink()

    def test_family_declaration_rejects_forbidden_edges_without_dependencies(self) -> None:
        self.add_crate("top-core")
        self.add_crate("top-other-family", top_arch("family"))
        for dep in ("top-core", "top-other-family"):
            with self.subTest(dep=dep):
                self.add_crate("top-family", top_arch("family", f'deps = ["{dep}"]\n'))
                errors = self.errors_of(arch_lint.check_crates)
                self.assertEqual(len(errors), 1)
                self.assertIn(f"family crate 'top-family' top-arch deps edge '{dep}' is forbidden",
                              errors[0])
                # Only a family target points to the containment key.
                self.assertEqual("physically contains another family's hardware declares it "
                                 "under `contains`" in errors[0], dep == "top-other-family")

    def test_family_may_contain_another_family(self) -> None:
        self.add_crate("top-inner", top_arch("family"))
        dependency = '[dependencies]\ntop-inner = { path = "../top-inner" }\n'
        self.add_crate("top-outer", dependency + top_arch("family", 'contains = ["top-inner"]\n'))
        self.assertEqual(self.errors_of(arch_lint.check_crates), [])
        # The declaration is what allows the edge.
        self.add_crate("top-outer", dependency + top_arch("family"))
        errors = self.errors_of(arch_lint.check_crates)
        self.assertEqual(len(errors), 1)
        self.assertIn("'top-outer' may not depend on 'top-inner'", errors[0])

    def test_contains_rejects_invalid_targets(self) -> None:
        self.add_crate("top-core")
        self.add_crate("top-time")
        self.add_crate("top-session")
        self.add_crate("top-device", top_arch("chip"))
        self.add_crate("top-machine-test", top_arch("machine"))
        forbidden = "contains edge '{}' is forbidden; contains may name only other family crates"
        for target, expected in [
            *((dep, forbidden.format(dep)) for dep in
              ("top-core", "top-time", "top-session", "top-device", "top-machine-test")),
            ("top-family", "family crate 'top-family' top-arch contains itself"),
            ("top-missing", "contains edge 'top-missing' is not a workspace crate"),
        ]:
            with self.subTest(target=target):
                self.add_crate("top-family", top_arch("family", f'contains = ["{target}"]\n'))
                errors: list[str] = []
                rules = arch_lint.architecture_rules(self.root, errors)
                self.assertEqual(len(errors), 1)
                self.assertIn(expected, errors[0])
                self.assertEqual(rules.allowed_workspace_deps["top-family"], arch_lint.FOUNDATION)

    def test_contains_must_be_a_list_of_names(self) -> None:
        for value in ('"top-inner"', "[8]"):
            with self.subTest(value=value):
                self.add_crate("top-family", top_arch("family", f"contains = {value}\n"))
                errors = self.errors_of(arch_lint.check_crates)
                self.assertEqual(len(errors), 1)
                self.assertIn("contains must be a list of family crate names", errors[0])

    def test_contains_cycles_are_rejected_by_name(self) -> None:
        for crates in (["top-a", "top-b"], ["top-a", "top-b", "top-c"]):
            with self.subTest(crates=crates):
                for name, dep in zip(crates, crates[1:] + crates[:1]):
                    self.add_crate(name, top_arch("family", f'contains = ["{dep}"]\n'))
                self.assertEqual(self.errors_of(arch_lint.check_crates),
                                 ["top-arch contains cycle: " + " -> ".join(crates + crates[:1])])

    def test_contains_accepts_a_shared_inner_family(self) -> None:
        self.add_crate("top-d", top_arch("family"))
        self.add_crate("top-b", top_arch("family", 'contains = ["top-d"]\n'))
        self.add_crate("top-c", top_arch("family", 'contains = ["top-d"]\n'))
        self.add_crate("top-a", top_arch("family", 'contains = ["top-b", "top-c"]\n'))
        self.assertEqual(self.errors_of(arch_lint.check_crates), [])

    def test_contains_is_a_family_key(self) -> None:
        self.add_crate("top-inner", top_arch("family"))
        for layer in ("chip", "machine"):
            with self.subTest(layer=layer):
                self.add_crate("top-fixture", top_arch(layer, 'contains = ["top-inner"]\n'))
                errors = self.errors_of(arch_lint.check_crates)
                self.assertEqual(len(errors), 1)
                self.assertIn(f"unknown key 'contains' for layer '{layer}'", errors[0])

    def test_transitive_rules_hold_through_a_contains_edge(self) -> None:
        dependency = '[dependencies]\n{0} = {{ path = "../{0}" }}\n'
        self.add_crate("top-runtime")
        self.add_crate("top-inner", dependency.format("top-runtime") + top_arch("family"))
        self.add_crate("top-outer", dependency.format("top-inner")
                       + top_arch("family", 'contains = ["top-inner"]\n'))
        self.assertIn("'top-outer' must not depend on 'top-runtime' below the frontend boundary",
                      self.errors_of(arch_lint.check_crates))

    def test_chip_declaration_rejects_chip_edges_without_dependencies(self) -> None:
        self.add_crate("top-other-chip", top_arch("chip"))
        self.add_crate("top-chip", top_arch("chip", 'deps = ["top-other-chip"]\n'))
        errors = self.errors_of(arch_lint.check_crates)
        self.assertEqual(len(errors), 1)
        self.assertIn("chip crate 'top-chip' top-arch deps edge 'top-other-chip' is forbidden",
                      errors[0])

    def add_dependent(self, name: str, layer: str, dep: str, fields: str | None = None) -> None:
        fields = f'deps = ["{dep}"]\n' if fields is None else fields
        self.add_crate(name, f'[dependencies]\n{dep} = {{ path = "../{dep}" }}\n' + top_arch(layer, fields))

    def test_library_is_usable_from_every_hardware_layer(self) -> None:
        self.add_crate("top-time")
        self.add_dependent("top-format", "library", "top-time", "")
        self.add_dependent("top-parser", "library", "top-format")
        for layer in ("chip", "family", "machine"):
            self.add_dependent(f"top-{layer}-user", layer, "top-format")
        self.add_crate("top-core", '[dependencies]\ntop-format = { path = "../top-format" }\n')
        self.assertEqual(self.errors_of(arch_lint.check_crates), [])

    def test_library_edge_must_be_declared(self) -> None:
        self.add_crate("top-format", top_arch("library"))
        for layer in ("library", "chip", "family", "machine"):
            with self.subTest(layer=layer):
                self.add_dependent("top-user", layer, "top-format", "")
                errors = self.errors_of(arch_lint.check_crates)
                self.assertEqual(len(errors), 1)
                self.assertIn("'top-user' may not depend on 'top-format'", errors[0])

    def test_only_top_cart_of_the_core_layer_reads_the_families(self) -> None:
        def families(root, errors):
            rules = arch_lint.architecture_rules(root, errors)
            arch_lint.check_families(root, errors, arch_lint.check_crates(root, errors, rules), rules)

        self.add_crate("top-families", top_arch("library"), {"family/one.rs": "pub const A: u8 = 1;\n"})
        self.add_dependent("top-cart", "chip", "top-families")
        self.assertEqual(self.errors_of(families), [])
        for layer in ("library", "chip", "family", "machine"):
            with self.subTest(layer=layer):
                self.add_dependent("top-user", layer, "top-families")
                self.assertEqual(len(errors := self.errors_of(families)), 1)
                self.assertIn("'top-user' must not depend on 'top-families'", errors[0])
        self.add_crate("top-user", top_arch("library"))
        self.add_dependent("top-families", "library", "top-user")
        self.assertIn("it depends on no workspace crate", self.errors_of(families)[0])

    def test_family_files_are_formatted(self) -> None:
        self.add_crate("top-families", top_arch("library"), {"family/one.rs": "pub  const A:u8=1;\n"})
        rules = arch_lint.architecture_rules(self.root, [])
        errors = self.errors_of(lambda root, errors: arch_lint.check_families(
            root, errors, {"top-families": set()}, rules))
        self.assertEqual(len(errors), 1)
        self.assertIn("not formatted", errors[0])

    def test_library_rejects_every_edge_above_it(self) -> None:
        self.add_crate("top-device", top_arch("chip"))
        self.add_crate("top-family", top_arch("family"))
        self.add_crate("top-machine-test", top_arch("machine"))
        for dep in ("top-core", "top-audio", "top-session"):
            self.add_crate(dep)
        for dep in ("top-device", "top-family", "top-machine-test", "top-core", "top-audio", "top-session"):
            with self.subTest(dep=dep):
                self.add_crate("top-format", top_arch("library", f'deps = ["{dep}"]\n'))
                errors = self.errors_of(arch_lint.check_crates)
                self.assertEqual(len(errors), 1)
                self.assertIn(f"library crate 'top-format' top-arch deps edge '{dep}' is forbidden", errors[0])
                # Declared or not, the Cargo dependency itself is refused.
                self.add_dependent("top-format", "library", dep)
                self.assertTrue(any(f"'top-format' may not depend on '{dep}'" in error
                                    for error in self.errors_of(arch_lint.check_crates)))

    def test_library_rejects_unknown_and_family_keys(self) -> None:
        self.add_crate("top-family", top_arch("family"))
        for key, value in (("typo", "[]"), ("contains", '["top-family"]'), ("foundation", '["top-time"]')):
            with self.subTest(key=key):
                self.add_crate("top-format", top_arch("library", f"{key} = {value}\n"))
                errors = self.errors_of(arch_lint.check_crates)
                self.assertEqual(len(errors), 1)
                self.assertIn(f"unknown key '{key}' for layer 'library'", errors[0])

    def test_library_follows_the_core_layer_rules(self) -> None:
        self.add_crate("top-format", top_arch("library"))
        self.assertEqual(self.errors_of(arch_lint.check_crates), [])
        self.assertEqual(self.errors_of(arch_lint.check_core_source_rules), [])
        write(self.root, "crates/top-format/src/lib.rs", "use std::vec::Vec;\n")
        errors = self.errors_of(arch_lint.check_crates)
        self.assertEqual(len(errors), 2)
        self.assertIn("'top-format' must declare #![no_std]", errors[0])
        self.assertIn("'top-format' must declare #![forbid(unsafe_code)]", errors[1])
        write(self.root, "crates/top-format/src/lib.rs", CORE_LIB + "fn f() -> f32 { 0.0 }")
        self.assertTrue(self.errors_of(arch_lint.check_core_source_rules))
        for section in ("dependencies", "dev-dependencies"):
            with self.subTest(section=section):
                self.add_crate("top-format", f'[{section}]\nserde_json = "1"\n' + top_arch("library"))
                errors = self.errors_of(arch_lint.check_crates)
                self.assertEqual(len(errors), 1)
                self.assertIn("may not depend on external crate 'serde_json'", errors[0])

    def test_os_names_foundation_library_and_declared_os_crates(self) -> None:
        self.add_crate("top-time")
        self.add_crate("top-format", top_arch("library"))
        self.add_dependent("top-env", "os", "top-time", "")
        self.add_dependent("top-env-format", "os", "top-format")
        self.add_dependent("top-env-outer", "os", "top-env", 'contains = ["top-env"]\n')
        self.assertEqual(self.errors_of(arch_lint.check_crates), [])

    def test_os_edges_must_be_declared(self) -> None:
        self.add_crate("top-format", top_arch("library"))
        self.add_crate("top-env", top_arch("os"))
        for layer, dep in (("os", "top-format"), ("os", "top-env"), ("machine", "top-env")):
            with self.subTest(layer=layer, dep=dep):
                self.add_dependent("top-user", layer, dep, "")
                errors = self.errors_of(arch_lint.check_crates)
                self.assertEqual(len(errors), 1)
                self.assertIn(f"'top-user' may not depend on '{dep}'", errors[0])

    def test_os_rejects_every_edge_to_hardware_and_above(self) -> None:
        self.add_crate("top-device", top_arch("chip"))
        self.add_crate("top-family", top_arch("family"))
        self.add_crate("top-machine-test", top_arch("machine"))
        for dep in ("top-core", "top-audio", "top-systems", "top-session"):
            self.add_crate(dep)
        for dep in ("top-device", "top-family", "top-machine-test", "top-core", "top-audio",
                    "top-systems", "top-session"):
            for key, expected in (
                ("deps", f"os crate 'top-env' top-arch deps edge '{dep}' is forbidden; "
                         "os declarations may name only foundation crates or libraries"),
                ("contains", f"os crate 'top-env' top-arch contains edge '{dep}' is forbidden; "
                             "contains may name only other os crates"),
            ):
                with self.subTest(dep=dep, key=key):
                    self.add_crate("top-env", top_arch("os", f'{key} = ["{dep}"]\n'))
                    errors = self.errors_of(arch_lint.check_crates)
                    self.assertEqual(len(errors), 1)
                    self.assertTrue(errors[0].endswith(expected), errors[0])
                    # Declared or not, the Cargo dependency itself is refused.
                    for fields in (f'{key} = ["{dep}"]\n', ""):
                        self.add_dependent("top-env", "os", dep, fields)
                        self.assertTrue(any(f"'top-env' may not depend on '{dep}'" in error
                                            for error in self.errors_of(arch_lint.check_crates)))

    def test_only_a_machine_may_name_an_os_crate(self) -> None:
        self.add_crate("top-env", top_arch("os"))
        self.add_dependent("top-machine-test", "machine", "top-env")
        self.assertEqual(self.errors_of(arch_lint.check_crates), [])
        for layer in ("library", "chip", "family"):
            with self.subTest(layer=layer):
                self.add_dependent("top-user", layer, "top-env")
                errors = self.errors_of(arch_lint.check_crates)
                self.assertEqual(len(errors), 2)
                self.assertIn(f"{layer} crate 'top-user' top-arch deps edge 'top-env' is forbidden", errors[0])
                self.assertIn("'top-user' may not depend on 'top-env'", errors[1])
        (self.root / "crates/top-user/Cargo.toml").unlink()
        self.add_crate("top-family", top_arch("family", 'contains = ["top-env"]\n'))
        errors = self.errors_of(arch_lint.check_crates)
        self.assertEqual(len(errors), 1)
        self.assertIn("contains may name only other family crates", errors[0])
        (self.root / "crates/top-family/Cargo.toml").unlink()
        # The layers around the machine keep their own rules.
        for package in ("top-core", "top-systems", "top-vectors", "top-session"):
            with self.subTest(package=package):
                self.add_crate(package, '[dependencies]\ntop-env = { path = "../top-env" }\n')
                errors = self.errors_of(arch_lint.check_crates)
                self.assertEqual(len(errors), 1)
                self.assertIn(f"'{package}' may not depend on 'top-env'", errors[0])
                (self.root / f"crates/{package}/Cargo.toml").unlink()

    def test_os_to_os_edge_uses_contains(self) -> None:
        self.add_crate("top-image", top_arch("os"))
        self.add_crate("top-env", top_arch("os", 'deps = ["top-image"]\n'))
        errors = self.errors_of(arch_lint.check_crates)
        self.assertEqual(len(errors), 1)
        self.assertIn("an os crate that uses another os crate declares it under `contains`", errors[0])
        for fields, expected in (
            ('contains = ["top-env"]\n', "os crate 'top-env' top-arch contains itself"),
            ('contains = ["top-missing"]\n', "contains edge 'top-missing' is not a workspace crate"),
            ('contains = "top-image"\n', "contains must be a list of os crate names"),
            ('foundation = ["top-time"]\n', "unknown key 'foundation' for layer 'os'"),
        ):
            with self.subTest(fields=fields):
                self.add_crate("top-env", top_arch("os", fields))
                errors = self.errors_of(arch_lint.check_crates)
                self.assertEqual(len(errors), 1)
                self.assertIn(expected, errors[0])
        self.add_crate("top-env", top_arch("os", 'contains = ["top-image"]\n'))
        self.add_crate("top-image", top_arch("os", 'contains = ["top-env"]\n'))
        self.assertEqual(self.errors_of(arch_lint.check_crates),
                         ["top-arch contains cycle: top-env -> top-image -> top-env"])

    def test_os_follows_the_core_layer_rules(self) -> None:
        self.add_crate("top-env", top_arch("os"))
        self.assertEqual(self.errors_of(arch_lint.check_crates), [])
        self.assertEqual(self.errors_of(arch_lint.check_core_source_rules), [])
        write(self.root, "crates/top-env/src/lib.rs", "use std::time::Instant;\n")
        errors = self.errors_of(arch_lint.check_crates)
        self.assertEqual(len(errors), 2)
        self.assertIn("'top-env' must declare #![no_std]", errors[0])
        self.assertIn("'top-env' must declare #![forbid(unsafe_code)]", errors[1])
        for code, expected in (("fn f() -> f32 { 0.0 }", "no f32/f64 in core-layer crate 'top-env'"),
                               ("fn f(x: &dyn Unlisted) {}", "'dyn Unlisted' is not on the core-layer allowlist")):
            with self.subTest(code=code):
                write(self.root, "crates/top-env/src/lib.rs", CORE_LIB + code)
                errors = self.errors_of(arch_lint.check_core_source_rules)
                self.assertEqual(len(errors), 1)
                self.assertIn(expected, errors[0])
        for section in ("dependencies", "dev-dependencies"):
            with self.subTest(section=section):
                self.add_crate("top-env", f'[{section}]\nserde_json = "1"\n' + top_arch("os"))
                errors = self.errors_of(arch_lint.check_crates)
                self.assertEqual(len(errors), 1)
                self.assertIn("may not depend on external crate 'serde_json'", errors[0])

    def test_family_can_narrow_its_foundation_edges(self) -> None:
        self.add_crate(
            "top-family",
            '[dependencies]\ntop-time = { path = "../top-time" }\n'
            + top_arch("family", 'foundation = ["top-state", "top-bus"]\n'),
        )
        errors = self.errors_of(arch_lint.check_crates)
        self.assertEqual(len(errors), 1)
        self.assertIn("'top-family' may not depend on 'top-time'", errors[0])

    def test_duplicate_registration_fails(self) -> None:
        self.add_crate("top-core", top_arch("family"))
        errors = self.errors_of(arch_lint.check_crates)
        self.assertEqual(len(errors), 1)
        self.assertIn("crate 'top-core' [package.metadata.top-arch] is registered in both", errors[0])

    def test_invalid_declarations_fail(self) -> None:
        for declaration, expected in [
            (top_arch("frontend"), "unknown layer 'frontend'"),
            (top_arch("family", 'typo = []\n'), "unknown key 'typo'"),
            (top_arch("family", 'deps = "top-time"\n'), "deps must be a list"),
            (top_arch("family", 'deps = [8]\n'), "deps must be a list"),
            (top_arch("family", 'deps = ["top-missing"]\n'),
             "edge 'top-missing' is not a workspace crate"),
        ]:
            with self.subTest(declaration=declaration):
                self.add_crate("top-fixture", declaration)
                self.assertTrue(any("crate 'top-fixture'" in error and expected in error
                                    for error in self.errors_of(arch_lint.check_crates)))

    def test_derive_crate_requires_proc_macro(self) -> None:
        self.add_crate("top-state-derive", "[lib]\nproc-macro = true\n")
        self.assertEqual(self.errors_of(arch_lint.check_crates), [])
        write(self.root, "crates/top-state-derive/Cargo.toml", manifest("top-state-derive"))
        self.assertTrue(self.errors_of(arch_lint.check_crates))

    def test_only_derive_crate_may_use_syn(self) -> None:
        self.add_crate(
            "top-state-derive",
            '[lib]\nproc-macro = true\n\n[dependencies]\nsyn = "2"\n',
        )
        self.assertEqual(self.errors_of(arch_lint.check_crates), [])
        self.add_crate("top-probe", '[dependencies]\nsyn = "2"\n')
        self.assertTrue(self.errors_of(arch_lint.check_crates))

    def test_top_state_may_depend_on_derive(self) -> None:
        write(
            self.root,
            "crates/top-state/Cargo.toml",
            manifest("top-state", '[dependencies]\ntop-state-derive = { path = "../top-state-derive" }\n'),
        )
        write(self.root, "crates/top-state/src/lib.rs", CORE_LIB)
        self.add_crate("top-state-derive", "[lib]\nproc-macro = true\n")
        self.assertEqual(self.errors_of(arch_lint.check_crates), [])

    def test_stage_reference_and_fold_do_not_depend_on_each_other(self) -> None:
        self.add_crate("top-sh2-reference")
        self.add_crate("top-sh7604", top_arch("chip"))
        self.assertEqual(self.errors_of(arch_lint.check_crates), [])
        write(
            self.root,
            "crates/top-sh2-reference/Cargo.toml",
            manifest("top-sh2-reference", '[dependencies]\ntop-sh7604 = { path = "../top-sh7604" }\n'),
        )
        self.assertTrue(self.errors_of(arch_lint.check_crates))
        write(self.root, "crates/top-sh2-reference/Cargo.toml", manifest("top-sh2-reference"))
        write(
            self.root,
            "crates/top-sh7604/Cargo.toml",
            manifest("top-sh7604", '[dependencies]\ntop-sh2-reference = { path = "../top-sh2-reference" }\n' + top_arch("chip")),
        )
        self.assertTrue(self.errors_of(arch_lint.check_crates))

    def test_chip_dev_dependencies_count(self) -> None:
        # ADR-0004 section 11: a JSON dev-dependency in a chip crate fails.
        self.add_crate("top-m68000", '[dev-dependencies]\nserde_json = "1"\n' + top_arch("chip"))
        self.assertTrue(self.errors_of(arch_lint.check_crates))
        write(
            self.root,
            "crates/top-m68000/Cargo.toml",
            manifest("top-m68000", '[dev-dependencies]\ntop-time = { path = "../top-time" }\n' + top_arch("chip")),
        )
        self.assertEqual(self.errors_of(arch_lint.check_crates), [])
        write(
            self.root,
            "crates/top-m68000/Cargo.toml",
            manifest("top-m68000", '[dev-dependencies]\ntop-z80 = { path = "../top-z80" }\n' + top_arch("chip")),
        )
        self.assertTrue(self.errors_of(arch_lint.check_crates))

    def test_test_only_external_deps_are_explicit_and_dev_only(self) -> None:
        for section, dep, allowed in [
            ("[dev-dependencies]\n", 'tempfile = "3"\n', True),
            ("[target.'cfg(unix)'.dev-dependencies]\n", 'tempfile = "3"\n', True),
            ("[dependencies]\n", 'tempfile = "3"\n', False),
            ("[build-dependencies]\n", 'tempfile = "3"\n', False),
            ("[dependencies]\ntempfile = \"3\"\n[dev-dependencies]\n", 'tempfile = "3"\n', False),
            ("[dev-dependencies]\n", 'serde_json = "1"\n', False),
        ]:
            with self.subTest(section=section, dep=dep):
                self.add_crate("top-core", section + dep)
                errors = self.errors_of(arch_lint.check_crates)
                self.assertEqual(not errors, allowed, errors)
                (self.root / "crates/top-core/Cargo.toml").unlink()
        # DERIVE_ALLOWED_EXTERNAL still catches proc-macro crates in dev-dependencies.
        self.add_crate("top-core", '[dev-dependencies]\nsyn = "2"\n')
        errors = self.errors_of(arch_lint.check_crates)
        self.assertTrue(any("only 'top-state-derive' may" in e for e in errors), errors)


class FeatureRuleTests(FixtureCase):
    def test_bench_nostamp_only_in_benchmark_manifest(self) -> None:
        self.add_crate(
            "top-state",
            '[dependencies]\ntop-time = { path = "../top-time", features = ["bench-nostamp"] }\n',
        )
        self.assertTrue(self.errors_of(arch_lint.check_features))
        write(
            self.root,
            "benches/bench/Cargo.toml",
            manifest("bench", '[dependencies]\ntop-state = { path = "../../crates/top-state", features = ["bench-nostamp"] }\n'),
        )
        write(
            self.root,
            "crates/top-state/Cargo.toml",
            manifest("top-state", '[dependencies]\ntop-time = { path = "../top-time" }\n'),
        )
        self.assertEqual(self.errors_of(arch_lint.check_features), [])

    def test_hooks_removed_enabled_nowhere(self) -> None:
        self.add_crate(
            "top-core",
            '[dependencies]\ntop-bus = { path = "../top-bus", features = ["hooks-removed"] }\n',
        )
        self.assertTrue(self.errors_of(arch_lint.check_features))
        write(self.root, "crates/top-core/Cargo.toml", manifest("top-core"))
        self.assertEqual(self.errors_of(arch_lint.check_features), [])


class LockFileTests(FixtureCase):
    def test_locks_required_once_a_chip_crate_exists(self) -> None:
        self.add_crate("top-m68000", top_arch("chip"))
        self.assertTrue(self.errors_of(arch_lint.check_locks))
        for name in arch_lint.LOCK_FILES:
            write(self.root, name, "# lock\n")
        self.assertTrue(self.errors_of(arch_lint.check_locks))
        write(self.root, "schemas/shared.lock", "4d36384b 3 df5c05ab9d7055fe\n")
        self.assertEqual(self.errors_of(arch_lint.check_locks), [])
        write(self.root, "schema.lock", "# obsolete\n")
        self.assertTrue(self.errors_of(arch_lint.check_locks))

    def test_locks_vacuous_without_chip_or_tablegen(self) -> None:
        self.add_crate("top-time")
        self.assertEqual(self.errors_of(arch_lint.check_locks), [])


class CoreSourceRuleTests(FixtureCase):
    def test_float_rejected_in_core_layer(self) -> None:
        self.add_crate("top-time", files={"calc.rs": "pub fn f(x: f32) -> f64 { 0.0 }\n"})
        self.assertTrue(self.errors_of(arch_lint.check_core_source_rules))
        write(self.root, "crates/top-time/src/calc.rs", "// f32 in a comment is fine\npub fn f(x: u32) -> u64 { 0 }\n")
        self.assertEqual(self.errors_of(arch_lint.check_core_source_rules), [])

    def test_float_allowed_above_core_layer(self) -> None:
        self.add_crate("top-probe", files={"calc.rs": "pub fn f(x: f32) {}\n"})
        self.assertEqual(self.errors_of(arch_lint.check_core_source_rules), [])

    def test_shipped_foo_tests_module_without_cfg_test_is_still_linted(self) -> None:
        self.add_crate(
            "top-audio",
            files={
                "lib.rs": CORE_LIB + "mod foo_tests;\n",
                "foo_tests.rs": "pub fn oracle(x: f32) -> f64 { x as f64 }\n",
            },
        )
        errors = self.errors_of(arch_lint.check_core_source_rules)
        self.assertEqual(len(errors), 1, errors)
        self.assertIn("foo_tests.rs:1:", errors[0])

        # Gating the mod declaration with #[cfg(test)] exempts it.
        write(self.root, "crates/top-audio/src/lib.rs", CORE_LIB + "#[cfg(test)]\nmod foo_tests;\n")
        self.assertEqual(self.errors_of(arch_lint.check_core_source_rules), [])

        # Starting the file itself with #![cfg(test)] also exempts it.
        write(self.root, "crates/top-audio/src/lib.rs", CORE_LIB + "mod foo_tests;\n")
        write(
            self.root,
            "crates/top-audio/src/foo_tests.rs",
            "#![cfg(test)]\npub fn oracle(x: f32) -> f64 { x as f64 }\n",
        )
        self.assertEqual(self.errors_of(arch_lint.check_core_source_rules), [])

    @mock.patch.object(arch_lint, "DYN_SITES", {})
    def test_dyn_allowlist(self) -> None:
        self.add_crate("top-bus", files={"sink.rs": "pub fn f(s: &mut dyn LineSink) {}\n"})
        self.assertEqual(self.errors_of(arch_lint.check_core_source_rules), [])
        write(self.root, "crates/top-bus/src/sink.rs", "pub fn f(s: &mut dyn Bus) {}\n")
        self.assertTrue(self.errors_of(arch_lint.check_core_source_rules))

    def test_dyn_site_is_one_file_and_must_be_used(self) -> None:
        sites = {"crates/top-core/src/a.rs": {"FnMut": "fixture"}}
        with mock.patch.object(arch_lint, "DYN_SITES", sites):
            self.add_crate("top-core", files={"a.rs": "fn f(_: &mut dyn FnMut(u8)) {}"})
            self.assertEqual(self.errors_of(arch_lint.check_core_source_rules), [])
            self.add_crate("top-core", files={"b.rs": "fn f(_: &mut dyn FnMut(u8)) {}"})
            errors = self.errors_of(arch_lint.check_core_source_rules)
            self.assertEqual(len(errors), 1, errors)
            self.assertIn("b.rs", errors[0])
            self.add_crate("top-core", files={"a.rs": "", "b.rs": ""})
            errors = self.errors_of(arch_lint.check_core_source_rules)
            self.assertEqual(len(errors), 1, errors)
            self.assertIn("unused", errors[0])

    def test_memblock_pointer_rejected(self) -> None:
        self.add_crate("top-state", files={"mem.rs": "pub fn f(p: *mut u8) {}\n"})
        self.assertTrue(self.errors_of(arch_lint.check_core_source_rules))
        write(self.root, "crates/top-state/src/mem.rs", "pub fn f(b: &[u8]) -> &[u8] { b }\n")
        self.assertEqual(self.errors_of(arch_lint.check_core_source_rules), [])
        write(self.root, "crates/top-state/src/mem.rs", "pub fn f() { let _ = v.as_mut_ptr(); }\n")
        self.assertTrue(self.errors_of(arch_lint.check_core_source_rules))


@mock.patch.object(arch_lint, "HOST_FLOAT", {"crates/top-hf/src/host.rs": {"top-user"}})
class HostFloatTests(FixtureCase):
    GOOD = ("#![allow(clippy::cast_lossless)]\nuse super::{A, B};\n#[derive(PartialOrd)]\npub(super) struct S(f32);\nimpl S {\n"
            "    pub(super) const fn from_bits(bits: u32) -> Self { Self(f32::from_bits(bits)) }\n"
            "    pub(super) fn add(self, other: Self) -> Self { Self(self.0 + other.0) }\n"
            "    pub(super) fn whole(self) -> i32 { self.0 as i32 }\n}\n")

    def errors_with(self, code: str) -> list[str]:
        self.add_crate("top-hf", top_arch("library"), files={"host.rs": code})
        return self.errors_of(arch_lint.check_host_float) + self.errors_of(arch_lint.check_core_source_rules)

    def test_closed_operations_pass(self) -> None:
        self.assertEqual(self.errors_with(self.GOOD), [])

    def test_the_file_next_to_it_may_not_name_a_float(self) -> None:
        self.add_crate("top-hf", files={"other.rs": "fn f(x: f32) {}\n"})
        errors = self.errors_with(self.GOOD)
        self.assertEqual(len(errors), 1, errors)
        self.assertIn("other.rs:1: no f32/f64", errors[0])

    def test_library_functions_are_refused_by_name(self) -> None:
        for name in ("mul_add sqrt powi powf exp exp2 exp_m1 ln ln_1p log log2 log10 cbrt hypot sin cos tan "
                     "asin acos atan atan2 sinh cosh tanh asinh acosh atanh sin_cos min max minimum maximum clamp "
                     "floor ceil trunc fract round round_ties_even rem_euclid div_euclid recip midpoint copysign "
                     "signum is_sign_positive is_sign_negative total_cmp to_int_unchecked algebraic_add").split():
            for code in (f"fn f(a: f32) {{ a.{name}(a); }}\n", f"fn f(a: f32) {{ f32::{name}(a); }}\n"):
                with self.subTest(code=code):
                    errors = self.errors_with(code)
                    self.assertEqual(len(errors), 1, errors)
                    self.assertIn(f"host.rs:1: '{name}' is not in the closed list", errors[0])

    def test_other_ways_out_are_refused(self) -> None:
        for code in ("fn f(a: f32) -> f32 { a % a }\n",
                     "use core::arch::x86_64;\n",
                     "use core::{intrinsics};\n",
                     "use core::f32::*;\n",
                     "fn f(a: f32) { <f32>::from_bits(1); }\n",
                     "macro_rules! m { () => {} }\n",
                     "type Hidden = f32;\n",
                     "extern crate std;\n",
                     "const T: &str = include_str!(\"x\");\n",
                     "fn f(a: f32) -> u32 { a as u32 }\n",
                     "fn f(a: f32) -> u8 { a as\n    u8 }\n",
                     "fn f(a: f32) { a as <u8 as X>::Y; }\n",
                     "pub struct S(u8);\n",
                     "pub(super) struct S(pub(super) f32);\n",
                     "pub(super) fn f() -> f32 { 0.0 }\n",
                     "impl From<f32> for S {}\n"):
            with self.subTest(code=code):
                self.assertTrue(self.errors_with(code))

    def test_users_are_listed(self) -> None:
        dependency = '[dependencies]\ntop-hf = { path = "../top-hf" }\n'
        self.add_crate("top-user", dependency)
        self.assertEqual(self.errors_with(self.GOOD), [])
        self.add_crate("top-cpu", dependency)
        errors = self.errors_with(self.GOOD)
        self.assertEqual(len(errors), 1, errors)
        self.assertIn("'top-cpu' may not depend on 'top-hf'", errors[0])

    def test_llvm_arguments_are_refused(self) -> None:
        write(self.root, ".cargo/config.toml", '[build]\nrustflags = ["-Cllvm-args=-fp-contract=fast"]\n')
        errors = self.errors_with(self.GOOD)
        self.assertEqual(len(errors), 1, errors)
        self.assertIn(".cargo/config.toml: llvm-args", errors[0])

    def test_a_row_without_its_file_is_refused(self) -> None:
        self.add_crate("top-hf")
        self.assertIn("does not exist", self.errors_of(arch_lint.check_host_float)[0])


class FrameSinkViewTests(FixtureCase):
    PATH = "crates/top-core/src/a.rs"

    def check(self, code: str, rows: dict | None = None) -> list[str]:
        self.add_crate("top-core", files={"a.rs": code})
        with mock.patch.object(arch_lint, "SINGLE_VIEW_SINKS", rows or {}):
            return self.errors_of(arch_lint.check_frame_sink_views)

    def test_sink_forwards_views_or_is_listed(self) -> None:
        drops = "impl<S: av::FrameSink> av::FrameSink for Tap<'_, S> { fn span(&mut self) { {} } }\n"
        errors = self.check(drops)
        self.assertEqual(len(errors), 1, errors)
        self.assertIn(f"{self.PATH}:1: FrameSink 'Tap'", errors[0])
        self.assertEqual(self.check(drops, {self.PATH: {"Tap": "one picture"}}), [])
        # A definition in another impl does not count.
        self.assertTrue(self.check(drops + "impl Other { fn view_span(&mut self) {} }\n"))
        forwards = "impl FrameSink for Tap { fn span(&mut self) {} fn view_span(&mut self) {} }\n"
        self.assertEqual(self.check(forwards), [])
        self.assertIn("remove the row", self.check(forwards, {self.PATH: {"Tap": "why"}})[0])

    def test_unit_sink_test_code_and_unused_row(self) -> None:
        unit = "impl FrameSink for () { fn span(&mut self) {} }\n"
        self.assertIn("FrameSink '()'", self.check(unit)[0])
        self.assertEqual(self.check(unit, {self.PATH: {"()": "discards"}}), [])
        self.assertEqual(self.check("#[cfg(test)]\nmod t { impl FrameSink for T { } }\n"), [])
        self.assertIn("unused", self.check("", {self.PATH: {"Tap": "why"}})[0])


class HookGuardTests(FixtureCase):
    def test_unguarded_probe_rejected_guarded_accepted(self) -> None:
        self.add_crate(
            "top-m68000", top_arch("chip"),
            files={"engine.rs": "fn run(b: &mut B) { b.probe(ev); }\n"},
        )
        self.assertTrue(self.errors_of(arch_lint.check_hook_guards))
        write(
            self.root,
            "crates/top-m68000/src/engine.rs",
            "fn run(b: &mut B) {\n    if B::OBSERVED {\n        b.probe(ev);\n    }\n}\n",
        )
        self.assertEqual(self.errors_of(arch_lint.check_hook_guards), [])

    def test_access_probes_and_early_return_guards_accepted(self) -> None:
        self.add_crate(
            "top-m68000", top_arch("chip"),
            files={"engine.rs": "fn run(b: &mut B) {\n    if B::ACCESS_PROBES {\n        b.probe(ev);\n    }\n}\n"},
        )
        self.assertEqual(self.errors_of(arch_lint.check_hook_guards), [])
        write(
            self.root,
            "crates/top-m68000/src/engine.rs",
            "fn run(b: &mut B) {\n    if !B::OBSERVED {\n        return;\n    }\n    b.probe(ev);\n}\n",
        )
        self.assertEqual(self.errors_of(arch_lint.check_hook_guards), [])

    def test_positive_guard_must_be_an_exact_path_or_required_conjunct(self) -> None:
        cases = [
            ("!(X::OBSERVED)", False),
            ("X::OBSERVED == false", False),
            ("!X::OBSERVED && ready", False),
            ("(X::OBSERVED && ready) != true", False),
            ("ready && X::OBSERVED || fallback", False),
            ("fallback || X::OBSERVED && ready", False),
            ("ready && (X::OBSERVED || fallback)", False),
            ("enabled(X::OBSERVED)", False),
            ("config.OBSERVED", False),
            ("let _ = &&X::OBSERVED", False),
            ("let _ = &mut &&X::OBSERVED", False),
            ("let _ = |ready| ready && X::OBSERVED", False),
            ("let _ = move |ready| ready && X::OBSERVED", False),
            ("X::OBSERVED || X::STEPPED && ready || fallback", False),
            ("X::OBSERVED || X::STEPPED", True),
            ("ready && (X::OBSERVED || X::STEPPED && valid)", True),
            ("(X::OBSERVED)", True),
            ("ready && (X::OBSERVED && valid)", True),
            ("(ready || fallback) && (X::ACCESS_PROBES)", True),
            ("X::Obs::ENABLED && ready != fallback", True),
            ('mode == "trace" && X::OBSERVED', True),
            ("!X::OBSERVED && Y::ENABLED", True),
            ("X::OBSERVED && let Some(event) = next()", True),
            ("let Some(event) = next() && X::OBSERVED", True),
            ("X::OBSERVED && let _ = || ready", True),
        ]
        for condition, guarded in cases:
            with self.subTest(condition=condition):
                self.add_crate("top-m68000", top_arch("chip"), files={"engine.rs": (
                    "fn run(b: &mut B) {\n"
                    f"    if {condition} {{\n"
                    "        b.probe(event);\n"
                    "    }\n"
                    "}\n"
                )})
                errors = self.errors_of(arch_lint.check_hook_guards)
                self.assertEqual(len(errors), 0 if guarded else 1, errors)
                if not guarded:
                    self.assertIn("engine.rs:3:", errors[0])

    def test_multiline_match_pattern_is_not_a_hook_call(self) -> None:
        self.add_crate(
            "top-core",
            files={"sys.rs": (
                "fn f(e: &ProbeEvent) -> u64 {\n"
                "    let _ = matches!(e, ProbeEvent::Insn { .. } | ProbeEvent::Before { .. });\n"
                "    match e {\n"
                "        ProbeEvent::Insn { at }\n"
                "        | ProbeEvent::Before { at } => *at,\n"
                "    }\n"
                "}\n"
            )},
        )
        self.assertEqual(self.errors_of(arch_lint.check_hook_guards), [])

    def test_multiline_probe_event_construction_is_still_reported(self) -> None:
        self.add_crate(
            "top-core",
            files={"sys.rs": (
                "fn f() {\n"
                "    let _ev =\n"
                "        ProbeEvent::Insn { at: 0 };\n"
                "}\n"
            )},
        )
        errors = self.errors_of(arch_lint.check_hook_guards)
        self.assertEqual(len(errors), 1, errors)
        self.assertIn("sys.rs:3:", errors[0])

    def test_probe_event_construction_on_match_arm_rhs_is_reported(self) -> None:
        self.add_crate(
            "top-core",
            files={"sys.rs": (
                "fn f(step: Step) {\n"
                "    send(match step {\n"
                "        Step::Insn { .. } => ProbeEvent::Insn { at: 0 },\n"
                "    });\n"
                "}\n"
            )},
        )
        errors = self.errors_of(arch_lint.check_hook_guards)
        self.assertEqual(len(errors), 1, errors)
        self.assertIn("sys.rs:3:", errors[0])

    def test_event_converters_are_exempt_and_their_callers_are_not(self) -> None:
        for source, count in [
            ("fn renumber(e: ProbeEvent) -> ProbeEvent { ProbeEvent::Insn { at: 0 } }\n", 0),
            ("fn event(self) -> ProbeEvent { ProbeEvent::Insn { at: 0 } }\n", 0),
            ("fn probe(&mut self, e: &ProbeEvent) { self.port.probe(e); }\n", 0),
            ("fn step(b: &mut B) { b.probe(&event()); }\n", 1),
            ("fn step(b: &mut B) { forward(b, &ProbeEvent::Insn { at: 0 }); }\n", 1),
            ("fn step() { let f: fn(ProbeEvent) = g; b.probe(e); }\n", 1),
        ]:
            with self.subTest(source=source):
                self.add_crate("top-core", files={"sys.rs": source})
                errors = self.errors_of(arch_lint.check_hook_guards)
                self.assertEqual(len(errors), count, errors)

    def test_module_enabled_in_tests_or_by_feature_is_linted(self) -> None:
        self.add_crate(
            "top-m68000", extra_manifest='\n[features]\ntrace = []\n' + top_arch("chip"),
            files={"engine.rs": "fn run(b: &mut B) { b.probe(event); }\n"},
        )
        write(self.root, "crates/top-m68000/src/lib.rs",
              CORE_LIB + '#[cfg(any(test, feature = "trace"))]\nmod engine;\n')
        errors = self.errors_of(arch_lint.check_hook_guards)
        self.assertEqual(len(errors), 1, errors)
        self.assertIn("engine.rs:1:", errors[0])

    def test_early_return_guard_requires_exact_negation_and_unconditional_exit(self) -> None:
        for label, source in [
            ("compound_condition", (
                "fn run(b: &mut B, cond: bool) {\n"
                "    if !X::OBSERVED && cond {\n"
                "        return;\n"
                "    }\n"
                "    b.probe(ev);\n"
                "}\n"
            )),
            ("conditional_return", (
                "fn run(b: &mut B, cond: bool) {\n"
                "    if !X::OBSERVED {\n"
                "        if cond {\n"
                "            return;\n"
                "        }\n"
                "    }\n"
                "    b.probe(ev);\n"
                "}\n"
            )),
            ("call_inside_negated_branch", (
                "fn run(b: &mut B) {\n"
                "    if !X::OBSERVED {\n"
                "        b.probe(ev);\n"
                "        return;\n"
                "    }\n"
                "}\n"
            )),
        ]:
            with self.subTest(case=label):
                self.add_crate("top-m68000", top_arch("chip"), files={"engine.rs": source})
                errors = self.errors_of(arch_lint.check_hook_guards)
                self.assertEqual(len(errors), 1, errors)

    def test_layer_fetch_requires_enabled_guard(self):
        self.add_crate("top-vdp", top_arch("chip"), files={"video.rs": "fn run() { tap.fetch(f, bytes); }"})
        self.assertTrue(self.errors_of(arch_lint.check_hook_guards))
        write(self.root, "crates/top-vdp/src/video.rs",
              "fn run() { if T::ENABLED { tap.fetch(f, bytes); } }")
        self.assertEqual(self.errors_of(arch_lint.check_hook_guards), [])

    def test_probe_event_construction_needs_guard(self) -> None:
        self.add_crate(
            "top-core",
            files={"sys.rs": "fn f() { let _e = ProbeEvent::Insn { at: 0 }; }\n"},
        )
        self.assertTrue(self.errors_of(arch_lint.check_hook_guards))
        write(
            self.root,
            "crates/top-core/src/sys.rs",
            "fn f() { if X::Obs::ENABLED { let _e = ProbeEvent::Insn { at: 0 }; } }\n",
        )
        self.assertEqual(self.errors_of(arch_lint.check_hook_guards), [])


    def test_probe_api_declarations_are_not_calls(self) -> None:
        self.add_crate(
            "top-bus",
            files={
                "probe.rs": (
                    "use crate::Edge;\n"
                    "pub enum ProbeEvent { Insn { at: u64 } }\n"
                    "pub trait Bus { fn probe(&mut self, e: ProbeEvent); }\n"
                    "fn at(e: &ProbeEvent) -> u64 {\n"
                    "    match e {\n"
                    "        ProbeEvent::Insn { at } => *at,\n"
                    "    }\n"
                    "}\n"
                )
            },
        )
        self.assertEqual(self.errors_of(arch_lint.check_hook_guards), [])

class ActionMatchTests(FixtureCase):
    def test_wildcard_in_action_match_rejected(self) -> None:
        self.add_crate(
            "top-m68000", top_arch("chip"),
            files={"actions.rs": "fn run(act: Act) -> Cond {\n    match act {\n        Act::A => Cond::Next,\n        _ => Cond::Stay,\n    }\n}\n"},
        )
        self.assertTrue(self.errors_of(arch_lint.check_action_matches))
        write(
            self.root,
            "crates/top-m68000/src/actions.rs",
            "fn run(act: Act) -> Cond {\n    match act {\n        Act::A => Cond::Next,\n        Act::B => Cond::Stay,\n    }\n}\n",
        )
        self.assertEqual(self.errors_of(arch_lint.check_action_matches), [])

    def test_wildcard_in_non_action_match_allowed(self) -> None:
        self.add_crate(
            "top-m68000", top_arch("chip"),
            files={"decode.rs": "fn f(x: u8) -> u8 {\n    match x {\n        0 => 1,\n        _ => 2,\n    }\n}\n"},
        )
        self.assertEqual(self.errors_of(arch_lint.check_action_matches), [])


class ScalarDefaultsTests(FixtureCase):
    def test_bound_defaults_and_struct_update(self):
        cases = [
            ("#[derive(Default)] struct State { register: u8 }", "derives Default"),
            ("struct State { register: Register } #[derive(Default)] struct Register(u8);",
             "derives Default"),
            ("struct State { io: Io<Port> } struct Io<P> { port: P } "
             "#[derive(Default)] struct Port(u8);", "derives Default"),
            ("struct State([(u8, Alias); 4]); type Alias = Register; "
             "#[derive(Default)] struct Register(u8);", "derives Default"),
            ("struct State { register: Unknown }", "unresolved scalar field type"),
            ("use alloc::vec::Vec; struct State { frames: Vec<Frame> } "
             "#[derive(Default)] struct Frame(u8);", "derives Default"),
            ("use alloc::vec::Vec; struct State { frames: Vec<Option<Unknown>> }",
             "unresolved scalar field type 'Unknown'"),
            ("struct State { register: u8 } fn power_on() -> State { State { ..seed() } }",
             "struct update base"),
        ]
        for source, reason in cases:
            with self.subTest(reason=reason, source=source):
                self.add_crate("top-z80", top_arch("chip"), files={
                    "state.rs": source + "\nimpl Stateful for Z80 { type Scalars = State; }",
                })
                self.assertTrue(any(reason in error for error in
                                    self.errors_of(arch_lint.check_scalar_defaults)))
                self.add_crate("top-z80", top_arch("chip"), files={
                    "state.rs": "struct State { register: u8 } "
                    "impl Stateful for Z80 { type Scalars = State; } "
                    "fn power_on() -> State { State { register: 0 } }",
                })
                self.assertEqual(self.errors_of(arch_lint.check_scalar_defaults), [])

    def test_written_defaults_and_marked_variants_state_their_values(self):
        for source in (
            "use alloc::vec::Vec; struct State { frames: Vec<Option<Frame>> } struct Frame(u8);",
            "struct State { register: u8 } "
            "impl Default for State { fn default() -> Self { Self { register: 0xff } } }",
            "struct State { phase: Phase } "
            "#[derive(Default)] enum Phase { #[default] Idle, Run }",
        ):
            with self.subTest(source=source):
                self.add_crate("top-z80", top_arch("chip"), files={
                    "state.rs": source + "\nimpl Stateful for Z80 { type Scalars = State; }",
                })
                self.assertEqual(self.errors_of(arch_lint.check_scalar_defaults), [])

    def test_self_and_macro_declared_state(self):
        for source in (
            "#[derive(Default)] struct Z80(u8); impl Stateful for Z80 { type Scalars = Self; }",
            """
            macro_rules! state { ($($id:literal => $name:ident: $ty:ty),+ $(,)?) => {
                struct State { $($name: $ty),+, fixed: u8 }
            } }
            state! { 1 => pc: u16, 2 => regs: [File; 2], }
            #[derive(Default)] struct File(u8);
            impl Stateful for Z80 { type Scalars = State; }
            """,
            """
            macro_rules! state { ($name:ident, $port:ty) => { struct $name { port: $port } } }
            state!(State, File);
            #[derive(Default)] struct File(u8);
            impl Stateful for Z80 { type Scalars = State; }
            """,
        ):
            with self.subTest(source=source):
                self.add_crate("top-z80", top_arch("chip"), files={"state.rs": source})
                errors = self.errors_of(arch_lint.check_scalar_defaults)
                self.assertEqual(len(errors), 1, errors)
                self.assertIn("derives Default", errors[0])

    def test_a_name_is_resolved_from_the_module_that_uses_it(self):
        self.add_crate("top-core", files={
            "one/mod.rs": "mod state; mod port;",
            "one/port.rs": "pub struct Port(u8);",
            "one/state.rs": "use super::port::Port; pub struct State { port: Port } "
                            "impl Stateful for One { type Scalars = State; }",
            "two/port.rs": "#[derive(Default)] pub struct Port(u8);",
        })
        self.assertEqual(self.errors_of(arch_lint.check_scalar_defaults), [])

    def test_listed_derives_pass_and_stale_entries_fail(self):
        path = "crates/top-z80/src/state.rs"
        source = "struct State(u8); impl Stateful for Z80 { type Scalars = State; }"
        with mock.patch.object(arch_lint, "DERIVED_POWER_ON", {path: {"State"}}):
            self.add_crate("top-z80", top_arch("chip"), files={"state.rs": "#[derive(Default)] " + source})
            self.assertEqual(self.errors_of(arch_lint.check_scalar_defaults), [])
            self.add_crate("top-z80", top_arch("chip"), files={"state.rs": source})
            errors = self.errors_of(arch_lint.check_scalar_defaults)
            self.assertEqual(len(errors), 1, errors)
            self.assertIn("unused", errors[0])

    def test_only_optional_or_contract_positions_are_exempt(self):
        self.add_crate("top-bus", files={"sample.rs": """
            #[derive(Default)] pub struct Value(u8);
            #[derive(Default)] pub struct Sampled<I>(I);
        """})
        source = """
            use top_bus::{Sampled as Sample, Value};
            type MaybeLatch = Option<Latch>;
            #[derive(Default)] struct Latch(u8);
            #[derive(Default)] struct Inputs(u8);
            struct State { bus: Value, latch: MaybeLatch, input: Sample<Inputs> }
            impl top_state::Stateful for Cpu { type Scalars = State; }
        """
        self.add_crate("top-z80", top_arch("chip"), files={"state.rs": source})
        self.assertEqual(self.errors_of(arch_lint.check_scalar_defaults), [])
        for name in ("Latch", "Inputs"):
            with self.subTest(name=name):
                self.add_crate("top-z80", top_arch("chip"), files={
                    "state.rs": source.replace("bus: Value", f"bus: {name}"),
                })
                self.assertTrue(any(f"{name} derives Default" in error for error in
                                    self.errors_of(arch_lint.check_scalar_defaults)))

    def test_resolves_nested_aliases_across_modules(self):
        self.add_crate("top-core", files={
            "state.rs": """
                use crate::register::{File as RegFile};
                type Image = (u8, [[RegFile; 2]; 3]);
                struct State { regs: Image }
                impl Stateful for Board { type Scalars = State; }
            """,
            "register.rs": "pub struct File { flags: Flags } "
                           "#[derive(Default)] struct Flags(u8);",
        })
        self.assertTrue(any("Flags derives Default" in error for error in
                            self.errors_of(arch_lint.check_scalar_defaults)))


class SelectorTests(FixtureCase):
    PHASE = "// tablegen: selector\nenum Phase { Read, Write }\n"
    SECOND = "// tablegen: selector\nenum Kind { One, Two }\n"
    DATA = "// tablegen: data\nenum Size { Byte, Word }\n"
    EXHAUSTIVE = "match phase { Phase::Read => true, Phase::Write => false }"

    def lint(self, body, prefix=""):
        self.add_crate("top-z80", top_arch("chip"), files={
            "tables.rs": "#[derive(Eq)] enum Act { First, Second }",
            "execution.rs": self.PHASE + self.SECOND + self.DATA + prefix + "\n" + body,
            "ignored.rs": "#![cfg(test)]\nfn test() { match x { _ => () } }",
        })
        return self.errors_of(arch_lint.check_action_matches)

    def test_dispatch_patterns_and_shape(self):
        cases = [
            ("match phase { Phase::Read => true, _ => false }", "wildcard or binding"),
            ("match phase { Phase::Read => true, rest => false }", "wildcard or binding"),
            ("match phase { Phase::Read | _ if ready => true, "
             "Phase::Read | Phase::Write => false }", "wildcard or binding"),
            ("match phase { Phase::Read => true }", "dispatch omits Write"),
            ("match phase { Phase::Read if ready => true, Phase::Write => false }",
             "dispatch omits Read"),
            ("match step { s => s }", "no refutable arm"),
            ("match step { k if writes(k) => true, k => false }", "no refutable arm"),
            ("match (phase, kind) { (Phase::Read, Kind::One) => true, _ => false }",
             "tuple or multiple selectors"),
            ("match (phase, reg) { (Phase::Read, 0) => true, _ => false }",
             "tuple or multiple selectors"),
            ("matches!(phase, Phase::Read)", "matches! supplies a catch-all"),
            ("matches!{phase, Phase::Read}", "matches! supplies a catch-all"),
            ("matches!(phase.raw(), 0)", "match on a raw selector"),
            ("if let Phase::Read = phase { true } else { false }", "conditional pattern"),
            ("while let Phase::Read = phase { poll(); }", "conditional pattern"),
            ("let Phase::Read = phase else { return; };", "conditional pattern"),
            ("match phase.raw() { 0 => true, _ => false }", "match on a raw selector"),
        ]
        for body, reason in cases:
            with self.subTest(body=body):
                self.assertTrue(any(reason in error for error in self.lint(body)))
                self.assertEqual(self.lint(self.EXHAUSTIVE), [])

    def test_nested_dispatch_checks_inner_match_independently(self):
        bad = "match phase { Phase::Read => match kind { Kind::One => true, _ => false }, " \
              "Phase::Write => false }"
        self.assertTrue(any("Kind dispatch omits Two" in error for error in self.lint(bad)))
        good = bad.replace("_ => false", "Kind::Two => false")
        self.assertEqual(self.lint(good), [])

    def test_comparisons_and_casts(self):
        for body in (
            "if phase == Phase::Read { read() } else { write() }",
            "Phase::Read != phase", "phase < Phase::Read", "phase <= Phase::Read",
            "phase > Phase::Read", "phase >= Phase::Read",
            "[Phase::Read].contains(&phase)", "phase.eq(&Phase::Read)",
            "phase.ne(&Phase::Read)", "phase.cmp(&Phase::Read)",
            "PartialOrd::partial_cmp(&phase, &Phase::Read)",
            "core::mem::discriminant(&phase)", "Phase::Read as u8",
            "fn f(uop: Uop) -> usize { uop.kind as usize }",
            "fn f(phase: Phase) -> usize { phase as usize }",
            "kind.raw() == 3", "LIMIT != kind.raw()",
        ):
            with self.subTest(body=body):
                self.assertTrue(self.lint(body, "struct Uop { kind: Kind }"), body)
        for body in (
            "reg == 7", "size == Size::Byte", "a.raw() == b.raw()",
            "match reg { 0 => 0, _ => 1 }", "match size { Size::Byte => 0, _ => 1 }",
            "fn f<T: Bus>(v: T) -> Option<Phase> { Some(Phase::Read) }",
            "#[cfg(test)] fn test() { assert!(matches!(phase, Phase::Read)); }",
            "#[cfg(test)] #[allow(dead_code)] mod tests { fn f() { match x { _ => () } } }",
        ):
            with self.subTest(body=body):
                self.assertEqual(self.lint(body), [])

    def test_associated_type_may_name_a_selector(self):
        tables = "trait Tables { type Phase; }\nstruct Chip;\n"
        for prefix in (
            "impl Tables for Chip { type Phase = Phase; }",
            "impl Tables for Chip { type Phase = crate::execution::Phase; }",
            "impl<T> Tables for Wrap<T> where T: Copy { const N: u8 = 1; type Phase = Phase; }",
            # A bound on the way to the implementation's own `for`.
            "impl<F: for<'a> Fn(&'a u8)> Tables for Wrap<F> { type Phase = Phase; }",
        ):
            with self.subTest(prefix=prefix):
                self.assertEqual(self.lint(self.EXHAUSTIVE, tables + prefix), [])
                # The dispatch rules still see the selector declared beside it.
                self.assertTrue(any("wildcard" in error for error in self.lint(
                    "match phase { Phase::Read => true, _ => false }", tables + prefix)))
        for prefix in (
            "type Phase2 = Phase;",
            "pub type Route = (Phase);",
            "type Route = <Chip as Tables>::Phase;",
            "type Route<P> = <P as Tables>::Phase;",
            "impl Chip { type Phase = Phase; }",
            "impl<F> Wrap<F> where F: for<'a> Fn(&'a u8) { type Phase = Phase; }",
            "impl Tables for Chip { type Route = Phase; }",
            "impl Tables for Chip { fn f() { type Phase = crate::Phase; } }",
            "mod routes { pub type Phase = crate::Phase; }",
        ):
            with self.subTest(prefix=prefix):
                self.assertTrue(any("type alias" in error for error in
                                    self.lint(self.EXHAUSTIVE, tables + prefix)))

    def test_selector_of_another_crate_is_not_renamed(self):
        self.add_crate("top-m68000", top_arch("chip"), files={
            "tables.rs": "enum Act { Other }",
        })
        for prefix in ("impl Tables for Chip { type Act = top_m68000::Act; }",
                       "use top_m68000::Act;\nimpl Tables for Chip { type Act = Act; }",
                       "type Remote = top_m68000::Act;"):
            with self.subTest(prefix=prefix):
                self.assertTrue(any("type alias" in error for error in
                                    self.lint(self.EXHAUSTIVE, prefix)))

    def lint_two(self, body):
        """A crate of two processors, each with generated selectors."""
        self.add_crate("top-m68000", top_arch("chip"), files={
            "lib.rs": "mod tables; pub use tables::Act; mod scc68070;",
            "tables.rs": "enum Act { Next, Gone }",
            "actions.rs": "match act { Act::Next => a(), Act::Gone => b() }",
            "scc68070/tables.rs": "enum Act { Next, Own }",
            "scc68070/mod.rs": body,
        })
        return self.errors_of(arch_lint.check_action_matches)

    def test_each_processor_dispatches_on_its_own_selector(self):
        good = "match act { Act::Next => a(), Act::Own => b() }"
        for body in (good, "use tables::Act;\n" + good, "use super::scc68070::tables::Act;\n" + good,
                     good.replace("Act::", "crate::scc68070::tables::Act::"),
                     "fn shared(act: Act) -> Option<crate::Act> { act.shared() }",
                     "fn raw() -> Option<crate::Act> { crate::Act::from_raw(0) }",
                     "use tables::Act;\nimpl Tables for Chip { type Act = Act; }"):
            with self.subTest(body=body):
                self.assertEqual(self.lint_two(body), [])
        for body, reason in (
            ("match act { Act::Next => a() }", "dispatch omits Own"),
            ("match act { Act::Next => a(), Act::Gone => b() }", "dispatch omits Own"),
            ("match act { Act::Next => a(), _ => b() }", "wildcard"),
            ("fn f() { matches!(act, crate::Act::Gone) }", "another processor's selector"),
            ("fn f() { matches!(act, super::tables::Act::Gone) }", "another processor's selector"),
            ("use crate::tables;\nfn f() { matches!(act, tables::Act::Gone) }",
             "another processor's selector"),
            ("use crate::Act;", "import of another processor's selector"),
            ("use super::Act;", "import of another processor's selector"),
        ):
            with self.subTest(body=body):
                errors = self.lint_two(body)
                self.assertTrue(any(reason in error for error in errors), errors)

    def test_import_of_another_processors_selector_has_its_line(self):
        errors = self.lint_two("mod tables;\n\nuse crate::Act;")
        self.assertTrue(any("scc68070/mod.rs:3" in error for error in errors), errors)

    def test_own_actions_follow_the_action_rules(self):
        def lint(body):
            self.add_crate("top-m68000", top_arch("chip"), files={
                "tables.rs": "enum Act { Next }",
                "scc68070/tables.rs": "enum Act { Next, Own } enum OwnAct { Own, Other }",
                "scc68070/actions.rs": body,
            })
            return self.errors_of(arch_lint.check_action_matches)

        self.assertEqual(lint("match act { OwnAct::Own => a(), OwnAct::Other => b() }"), [])
        for body, reason in (
            ("match act { OwnAct::Own => a(), _ => b() }", "wildcard"),
            ("match act { OwnAct::Own => a() }", "omits Other"),
            ("match act { OwnAct::Own => a(2), OwnAct::Other => b() }", "numeric literal"),
        ):
            with self.subTest(body=body):
                self.assertTrue(any(reason in error for error in lint(body)))

    def test_only_the_crate_root_names_a_left_out_directory(self):
        def lint(body, listed="m68000 top-m68000 src/scc68070",
                 root="pub use scc68070::{Chip, State as Saved};"):
            write(self.root, arch_lint.LEFT_OUT, f"# section crate directory\n{listed}\n")
            self.add_crate("top-m68000", top_arch("chip"), files={
                "lib.rs": f"mod engine;\nmod scc68070;\n{root}\n",
                "scc68070/mod.rs": "mod tables; use crate::scc68070::tables::Act;",
                "scc68070/tables.rs": "pub enum Act { Own }",
                "engine.rs": body,
            })
            return self.errors_of(arch_lint.check_left_out_directories)

        for body in ("fn f() {}", "// scc68070\nfn f() { g(\"scc68070\") }", "use crate::State;",
                     "#[cfg(test)] mod tests { use crate::Chip; }"):
            with self.subTest(body=body):
                self.assertEqual(lint(body), [])
        for body in ("fn f() {}\nuse crate::scc68070::tables::Act;", "\nuse super::scc68070;",
                     "\nfn f(act: crate::scc68070::tables::Act) {}", "\nfn f(_: crate::Chip) {}",
                     "\nuse crate::Saved;"):
            with self.subTest(body=body):
                errors = lint(body)
                self.assertEqual(len(errors), 1, errors)
                self.assertIn("engine.rs:2", errors[0])
        # A row that names nothing would leave the rule without effect.
        self.assertTrue(lint("fn f() {}", "m68000 top-m68000 src/gone"))
        # A glob would give every item a second name that the rule cannot see.
        self.assertEqual(lint("fn f() {}", root="pub use engine::*;"), [])
        for glob in ("pub use scc68070::*;", "pub use crate::scc68070::{tables::*, Chip};",
                     "use scc68070 as other; pub use other::*;"):
            with self.subTest(glob=glob):
                errors = lint("fn f() {}", root=glob)
                self.assertEqual(len(errors), 1, errors)
                self.assertIn("lib.rs:3", errors[0])
                self.assertIn("glob import", errors[0])
        good = "m68000 top-m68000 src/scc68070"
        for bad in ("m68000 top-m68000", f"{good} more", "m68000 top-m68000 scc68070",
                    "m68000 top-m68000 tests/scc68070", "m68000 top-m68000 src"):
            with self.subTest(row=bad):
                errors = lint("\nuse crate::Chip;", f"{bad}\n{good}")
                # The row after it still counts.
                self.assertEqual(len(errors), 2, errors)
                self.assertIn("left-out.txt: line 2:", errors[0])
                self.assertIn("engine.rs:2", errors[1])

    def test_variant_through_the_associated_type(self):
        for path in ("P::Phase", "Self::Phase", "Chip::Phase", "<P::Phase>",
                     "<P as Tables>::Phase", "<<P as Tables>::Phase>", "<Phase>",
                     "P :: Phase", "p::Phase", "$t::Phase"):
            for body in (f"fn f<P: Tables>() -> P::Phase {{ {path}::Read }}",
                         f"match phase {{ {path}::Read => true, {path}::Write => false }}"):
                with self.subTest(body=body):
                    self.assertTrue(any("through a type" in error for error in self.lint(body)))
        for body in (
            "fn f<P: Tables>(raw: u8) -> Option<P::Phase> { P::Phase::from_raw(raw) }",
            "fn f() -> Phase { crate::execution::Phase::Read }",
            "match phase { crate::execution::Phase::Read => 0, self::Phase::Write => 1 }",
            "macro_rules! read { () => { $crate::Phase::Read } }",
            "use crate::execution;\nfn f() -> Phase { execution::Phase::Read }",
            "mod inner { } fn f() -> Phase { inner::Phase::Read }",
        ):
            with self.subTest(body=body):
                self.assertEqual(self.lint(body), [])
        # A module path does not hide a dispatch either.
        self.assertTrue(any("wildcard" in error for error in self.lint(
            "match phase { crate::execution::Phase::Read => true, _ => false }")))

    def test_declarations_and_action_arms(self):
        for prefix, body, reason in (
            ("use crate::Phase::*;", self.EXHAUSTIVE, "selector variant import"),
            ("use crate::{Phase as Route};", self.EXHAUSTIVE, "renamed import"),
            ("use Phase::Read;", self.EXHAUSTIVE, "selector variant import"),
            ("type Route = crate::Phase;", self.EXHAUSTIVE, "type alias"),
            ("enum Unmarked { Next }", "match act { Act::First => Unmarked::Next, "
             "Act::Second => Phase::Write }", "unclassified enum"),
            ("", "match act { Act::First => step(1), Act::Second => step(2) }", "numeric literal"),
            ("const STEP: u8 = 1;", "match act { Act::First => step(STEP), "
             "Act::Second => step(Phase::Write) }", "numeric literal"),
            ("impl core::cmp::PartialEq for Phase {}", self.EXHAUSTIVE, "implements"),
            ("// tablegen: selector\n#[derive(Clone, PartialEq)] enum Extra { A }",
             self.EXHAUSTIVE, "derives"),
        ):
            with self.subTest(reason=reason, prefix=prefix):
                self.assertTrue(any(reason in error for error in self.lint(body, prefix)))
        self.assertEqual(self.lint(
            "match act { Act::First => step(Phase::Read, Size::Byte), "
            "Act::Second => step(Phase::Write, Size::Word) }"
        ), [])


class UpcTests(FixtureCase):
    def test_upc_assignment_outside_engine_rejected(self) -> None:
        self.add_crate(
            "top-z80", top_arch("chip"),
            files={"actions.rs": "fn f(st: &mut St) { st.upc = 3; }\n"},
        )
        self.assertTrue(self.errors_of(arch_lint.check_upc_assignments))
        write(self.root, "crates/top-z80/src/actions.rs", "fn f(st: &St) -> bool { st.upc == 3 }\n")
        self.assertEqual(self.errors_of(arch_lint.check_upc_assignments), [])

    def test_upc_assignment_inside_engine_allowed(self) -> None:
        self.add_crate(
            "top-z80", top_arch("chip"),
            files={"engine.rs": "fn f(st: &mut St) { st.upc = 3; }\n"},
        )
        self.assertEqual(self.errors_of(arch_lint.check_upc_assignments), [])


class InspectMuxTests(FixtureCase):
    def test_inspect_with_other_observer_rejected_in_shipped_code(self) -> None:
        self.add_crate(
            "top-session",
            files={"run.rs": "fn f(s: &mut System<Inspect<Tracer>>) {}\n"},
        )
        self.assertTrue(self.errors_of(arch_lint.check_inspect_mux))
        write(self.root, "crates/top-session/src/run.rs", "fn f(s: &mut System<Inspect<Mux>>) {}\n")
        self.assertEqual(self.errors_of(arch_lint.check_inspect_mux), [])

    def test_inspect_with_other_observer_allowed_in_test_crate(self) -> None:
        write(self.root, "crates/top-core-tests/Cargo.toml", manifest("top-core-tests"))
        write(self.root, "crates/top-core-tests/src/lib.rs", "fn f(s: &mut System<Inspect<Tracer>>) {}\n")
        self.assertEqual(self.errors_of(arch_lint.check_inspect_mux), [])


class RenderJobsTests(FixtureCase):
    ROWS = {"crates/top-core/src/exec.rs": "defines it"}

    def findings(self, rows=ROWS) -> list[str]:
        with mock.patch.object(arch_lint, "RENDER_JOBS", rows):
            return self.errors_of(arch_lint.check_render_jobs)

    def setUp(self) -> None:
        super().setUp()
        self.add_crate("top-core", files={"exec.rs": "fn workers(&self) -> &dyn Workers { &Serial }\n"})

    def test_a_family_without_a_row_is_refused(self) -> None:
        self.assertEqual(self.findings(), [])
        for line in ("fn f(run: &R) { run.policy().workers().run(jobs); }\n",
                     "fn f(run: &R) { Exec::workers (run); }\n",
                     "fn f(run: &R) { run.policy().workers\n().run(jobs); }\n",
                     "impl Workers for Pool {}\n",
                     "use top_bus::work::Workers as Hands;\n",
                     "fn f(hands: &dyn Workers) {}\n",
                     "type Shipped<'a> = WithWorkers<'a, Play>;\n"):
            self.add_crate("top-machine-psx", files={"run.rs": line})
            errors = self.findings()
            self.assertEqual(len(errors), 1, line)
            self.assertIn("crates/top-machine-psx/src/run.rs:1", errors[0])
        rows = self.ROWS | {"crates/top-machine-psx/src/run.rs": "bands"}
        self.assertEqual(self.findings(rows), [])

    def test_a_row_without_a_use_is_refused(self) -> None:
        errors = self.findings(self.ROWS | {"crates/top-core/src/gone.rs": "why"})
        self.assertEqual(errors, ["crates/top-core/src/gone.rs: RENDER_JOBS entry is unused; remove it"])

    def test_other_workers_are_free(self) -> None:
        self.add_crate("top-runtime", files={"pool.rs": "fn f() { let workers = 3; stop(workers); }\n"})
        self.assertEqual(self.findings(), [])

    def test_only_launch_code_names_the_pool(self) -> None:
        call = "fn f() { boot(render_pool()); }\n"
        self.add_crate("top-runtime", files={"launch/dc.rs": call, "family/arcade.rs": call,
                                             "render_pool.rs": "pub fn render_pool() {}\n",
                                             "lib.rs": "mod render_pool;\n", "session.rs": "// not render_pool\n"})
        self.assertEqual(self.errors_of(arch_lint.check_render_pool), [])
        self.add_crate("top-machine-dc", files={"run.rs": "use top_runtime::render_pool as hands;\n"})
        self.add_crate("top-runtime", files={"family/dc.rs": call})
        errors = self.errors_of(arch_lint.check_render_pool)
        self.assertEqual([error.split(": ")[0] for error in errors],
                         ["crates/top-machine-dc/src/run.rs:1", "crates/top-runtime/src/family/dc.rs:1"])


if __name__ == "__main__":
    unittest.main()
