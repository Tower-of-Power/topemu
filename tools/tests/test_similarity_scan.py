# SPDX-License-Identifier: MPL-2.0
"""Tests for tools/similarity_scan.py (standard library only).

Every input is synthetic and written for this file: a made-up "mixer" device
that exists in no console and no emulator.

Run with: python3 -m unittest tools/tests/test_similarity_scan.py -v
"""

import contextlib
import importlib.util
import io
import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

_SPEC = importlib.util.spec_from_file_location(
    "similarity_scan", Path(__file__).resolve().parent.parent / "similarity_scan.py"
)
scan = importlib.util.module_from_spec(_SPEC)
sys.modules["similarity_scan"] = scan
_SPEC.loader.exec_module(scan)

# The "reference": C, with comments, casts, a switch and pointer members.
MIXER_C = """\
#include <stdint.h>
/* A comment { with a brace and "quotes". */
static void mixer_tick(mixer_t *mixer, uint32_t cycles)
{
    uint32_t left = 0, right = 0;
    mixer->phase = (mixer->phase + cycles * mixer->rate) & 0xffff;
    if (mixer->phase >= mixer->limit) {
        mixer->phase -= mixer->limit;
        mixer->toggle = !mixer->toggle; // flip
    }
    for (int i = 0; i < 6; i++) {
        uint16_t sample = mixer->ram[(mixer->base + i * 4) & 0x1ff];
        if (sample & 0x8000)
            left += (sample & 0x7fff) >> mixer->shift[i];
        else
            right += sample << 2;
    }
    switch (mixer->mode) {
    case 0: mixer->out = left + right; break;
    case 1: mixer->out = (left ^ right) | 0x40; break;
    case 2: mixer->out = left - (right >> 1); break;
    default: mixer->out = 0;
    }
    mixer->status = (mixer->status & ~0x0c) | ((mixer->out >> 12) & 0x0c);
}
"""

# The same function transliterated to Rust with every name changed.
COPIED_RS = """\
//! Our device.
use core::fmt;

impl Blender {
    /// Advances the device.
    pub fn advance(&mut self, elapsed: u32) {
        let mut l: u32 = 0;
        let mut r: u32 = 0;
        self.acc = (self.acc + elapsed * self.speed) & 0xFFFF;
        if self.acc >= self.top {
            self.acc -= self.top;
            self.flag = !self.flag;
        }
        for n in 0..6 {
            let word: u16 = self.memory[(self.start + n * 4) & 0x1FF];
            if word & 0x8000 != 0 {
                l += u32::from(word & 0x7FFF) >> self.scale[n];
            } else {
                r += u32::from(word) << 2;
            }
        }
        match self.kind {
            0 => self.result = l.wrapping_add(r),
            1 => self.result = (l ^ r) | 0x40,
            2 => self.result = l - (r >> 1),
            _ => self.result = 0,
        }
        self.flags = (self.flags & !0x0C) | ((self.result >> 12) & 0x0C);
    }
}
"""

# The same statements, with the three blocks in another order.
REORDERED_RS = """\
impl Blender {
    pub fn advance(&mut self, elapsed: u32) {
        let mut l: u32 = 0;
        let mut r: u32 = 0;
        match self.kind {
            0 => self.result = l + r,
            1 => self.result = (l ^ r) | 0x40,
            2 => self.result = l - (r >> 1),
            _ => self.result = 0,
        }
        self.flags = (self.flags & !0x0C) | ((self.result >> 12) & 0x0C);
        for n in 0..6 {
            let word: u16 = self.memory[(self.start + n * 4) & 0x1FF];
            if word & 0x8000 != 0 {
                l += u32::from(word & 0x7FFF) >> self.scale[n];
            } else {
                r += u32::from(word) << 2;
            }
        }
        self.acc = (self.acc + elapsed * self.speed) & 0xFFFF;
        if self.acc >= self.top {
            self.acc -= self.top;
            self.flag = !self.flag;
        }
    }
}
"""

# Another device of the same kind, written on its own.
UNRELATED_RS = """\
pub struct Timer { count: u16, reload: u16, irq: bool }

impl Timer {
    pub fn step(&mut self, bus: &mut Bus, now: u64) -> Option<Event> {
        let elapsed = now.checked_sub(self.last)?;
        self.last = now;
        while let Some(edge) = self.edges.pop_front() {
            if edge.at > now { self.edges.push_front(edge); return None; }
            match edge.kind {
                EdgeKind::Rise if self.armed => self.start(edge.at),
                EdgeKind::Fall => { self.armed = false; bus.release(self.line); }
                _ => {}
            }
        }
        let ticks = elapsed / u64::from(self.divider.max(1));
        let (count, wrapped) = self.count.overflowing_sub(ticks as u16);
        self.count = if wrapped { self.reload } else { count };
        if wrapped && self.enabled { bus.raise(self.line, now); }
        let due = now + u64::from(self.count) * u64::from(self.divider);
        self.irq.then(|| Event::new(due, self.line))
    }
}
"""

VALUES = [(n * n * 7 + 3 * n + 11) % 251 for n in range(40)]
TABLE_C = "static const uint8_t curve[40] = {\n" + ",\n".join(f"  0x{v:02X}" for v in VALUES) + "\n};\n"
TABLE_RS = (
    "const LEVELS: [u16; 40] = [\n"
    + "".join(f"    {v}, // step {n}\n" for n, v in enumerate(VALUES))
    + "];\n"
)


def compare(ours: str, theirs: str, our_name="ours.rs", their_name="ref.c", report=0.3):
    index = scan.Index()
    index.add(our_name, *scan.analyse(ours, our_name.endswith(".rs")))
    index.finish()
    return index.compare("ref", their_name, *scan.analyse(theirs, their_name.endswith(".rs")), report)


def score(ours: str, theirs: str, **names) -> float:
    return max((m.score for m in compare(ours, theirs, **names) if m.kind == "code"), default=0.0)


class CodePass(unittest.TestCase):
    def test_transliteration_with_renamed_identifiers(self) -> None:
        self.assertGreaterEqual(score(COPIED_RS, MIXER_C), 0.7)

    def test_rust_to_rust_copy(self) -> None:
        renamed = COPIED_RS.replace("self.acc", "this_one.position").replace("elapsed", "dt")
        self.assertEqual(score(COPIED_RS, renamed, their_name="ref.rs"), 1.0)

    def test_reordered_blocks(self) -> None:
        self.assertGreaterEqual(score(REORDERED_RS, MIXER_C), scan.THRESHOLD)

    def test_unrelated_code(self) -> None:
        self.assertLess(score(UNRELATED_RS, MIXER_C), 0.3)
        self.assertLess(score(UNRELATED_RS, COPIED_RS, their_name="ref.rs"), 0.3)

    def test_copy_inside_a_much_larger_function(self) -> None:
        body = MIXER_C.split("{\n", 1)[1]
        filler = "".join(f"  if (a{n} > b[{n}]) q = f(a{n}, {n}) * 3 - r;\n" for n in range(300))
        large = "void run(void)\n{\n" + filler + body.rstrip()[:-1] + filler + "}\n"
        self.assertGreaterEqual(score(COPIED_RS, large), 0.6)

    def test_line_ranges(self) -> None:
        (match,) = [m for m in compare(COPIED_RS, MIXER_C) if m.kind == "code"]
        self.assertTrue(6 <= match.our_lines[0] <= 8 and match.our_lines[1] == 28, match)
        self.assertTrue(4 <= match.lines[0] <= 6 and match.lines[1] == 24, match)

    def test_multi_line_macro(self) -> None:
        lines = MIXER_C.split("{\n", 1)[1].rstrip()[:-1].replace("// flip", "").splitlines()
        macro = "int x;\n#define TICK(mixer, cycles) \\\n" + " \\\n".join(lines) + "\nint y;\n"
        (match,) = [m for m in compare(COPIED_RS, macro) if m.kind == "code"]
        self.assertGreaterEqual(match.score, scan.THRESHOLD)
        self.assertTrue(2 <= match.lines[0] <= 5, match)

    def test_definition_shapes(self) -> None:
        head, body = MIXER_C[MIXER_C.index("static") :].split("\n{\n", 1)
        for shape in (
            f"{head}\n{{\n{body}",
            f"{head} const noexcept\n{{\n{body}",
            f"auto tick(int *in, int off) -> int {{\n{body}",
            f"int tick(T *a, int n) requires HasSize<T> {{\n{body}",
            f"int tick(int a) try {{\n{body} catch (...) {{ }}\n",
            f"Mixer() : x{{1}}, y(2), z{{{{3}}}} {{\n{body}",
            f"Mixer() : base<T>{{}} {{\n{body}",
            f"struct alignas(16) Mixer {{ int x; void tick(int a = f(1)) {{\n{body} int y; }};\n",
            f"namespace a {{ struct S : B {{ static mixer *tick(int a) {{\n{body} }}; }}\n",
        ):
            windows, _ = scan.analyse("DECLARE(x)\nint t[] = {1, 2};\n" + shape, False)
            self.assertEqual(len(windows), 1, shape[:60])
            self.assertGreaterEqual(score(COPIED_RS, shape), 0.7, shape[:60])

    def test_nested_rust_function(self) -> None:
        nested = COPIED_RS.replace("let mut l:", "fn inner(a: u32) -> u32 { a }\n        let mut l:")
        windows, _ = scan.analyse(nested + "struct S { a: u32 }\n" + COPIED_RS, True)
        self.assertEqual(len({w.function for w in windows}), 2)

    def test_unbalanced_conditional_does_not_swallow_the_file(self) -> None:
        broken = "void a(void)\n{\n#ifdef X\n  if (q) {\n#else\n  if (r) {\n#endif\n  }\n}\n"
        windows, _ = scan.analyse(broken + MIXER_C, False)
        self.assertEqual(len({w.function for w in windows}), 1)
        self.assertGreater(windows[0].first, broken.count("\n"))


class TablePass(unittest.TestCase):
    def tables(self, ours: str, theirs: str, **names):
        return [m for m in compare(ours, theirs, **names) if m.kind == "table"]

    def test_same_values_in_another_notation(self) -> None:
        (match,) = self.tables(TABLE_RS, TABLE_C)
        self.assertEqual((match.shared, match.score), (40, 1.0))
        self.assertEqual((match.our_lines, match.lines), ((2, 41), (2, 41)))

    def test_part_of_a_table(self) -> None:
        part = "int t[] = {900, 901, 907, " + ", ".join(map(str, VALUES[10:28])) + ", 5000};"
        (match,) = self.tables(TABLE_RS, part)
        self.assertEqual(match.shared, 18)
        self.assertEqual(self.tables(TABLE_RS, part.replace(f" {VALUES[20]},", " 77777,")), [])

    def test_every_run_of_the_minimum_length_is_found(self) -> None:
        for begin in range(len(VALUES) - scan.TABLE_RUN + 1):
            values = [1000 + begin, *VALUES[begin : begin + scan.TABLE_RUN], 2000]
            found = self.tables(TABLE_RS, f"int t[] = {{{', '.join(map(str, values))}}};")
            self.assertEqual([m.shared for m in found], [scan.TABLE_RUN], begin)

    def test_trivial_tables_are_ignored(self) -> None:
        for values in (range(64), [0, 1] * 40, [0] * 90, range(0, 640, 10)):
            text = ", ".join(map(str, values))
            self.assertEqual(self.tables(f"const T: [u16; 9] = [{text}];", f"int t[] = {{{text}}};"), [])

    def test_different_tables(self) -> None:
        self.assertEqual(self.tables(TABLE_RS, TABLE_C.replace("0x", "0x1")), [])

    def test_literals(self) -> None:
        for text, rust, value in (
            ("0x1F", True, 31), ("0x1Fu32", True, 31), ("1_000u16", True, 1000), ("0b101", True, 5),
            ("0o17", True, 15), ("017", False, 15), ("017", True, 17), ("10UL", False, 10),
            ("1.5e-3f", False, 0.0015), ("0xFFull", False, 255), ("08", False, None),
            ("0x1.8p1", False, 3.0), ("0x1p-1f", False, 0.5),
        ):  # fmt: skip
            self.assertEqual(scan.number_value(text, rust), value, text)

    def test_negative_values_and_arithmetic(self) -> None:
        _, (table,) = scan.analyse("int t[] = {" + "-1, +2, " * 8 + "};", False)
        self.assertEqual(table.values, (-1, 2) * 8)
        self.assertEqual(scan.analyse("int t[] = {" + "3 - 1, " * 20 + "};", False)[1], [])


class CommandLine(unittest.TestCase):
    def setUp(self) -> None:
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        self.repo, self.references = self.root / "repo", self.root / "references"
        (self.repo / "src").mkdir(parents=True)
        (self.references / "alpha").mkdir(parents=True)
        (self.repo / "src/device.rs").write_text(COPIED_RS)
        (self.repo / "src/levels.rs").write_text(TABLE_RS)
        (self.references / "alpha/mixer.c").write_text(MIXER_C)
        (self.references / "alpha/curve.c").write_text(TABLE_C)
        self.manifest = self.root / "references.toml"
        self.manifest.write_text('[[reference]]\nname = "alpha"\nurl = "https://example.org/alpha"\n')
        self.allow = self.root / "allow.toml"
        self.allow.write_text("")

    def run_scan(self, *arguments: str) -> tuple[int, str, str]:
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            status = scan.main(
                ["--repo", str(self.repo), "--references", str(self.references), "--manifest", str(self.manifest)]
                + ["--allow", str(self.allow), "--jobs", "1", *arguments]
            )
        return status, out.getvalue(), err.getvalue()

    def test_matches_fail_and_show_positions_only(self) -> None:
        report = self.root / "report.json"
        status, out, err = self.run_scan("--json", str(report))
        self.assertEqual(status, 1)
        self.assertIn("src/device.rs:", out)
        self.assertIn("alpha:mixer.c:", out)
        self.assertIn("TABLES to review", out)
        self.assertIn("alpha: NOT PINNED", out)
        everything = out + err + report.read_text()
        for secret in ("mixer_tick", "phase", "toggle", "curve[", "0x7fff", "uint", "self", "LEVELS", str(VALUES[3:6])[1:-1]):
            self.assertNotIn(secret, everything)
        self.assertEqual({row["kind"] for row in json.loads(report.read_text())}, {"code", "table"})

    def test_clean_tree(self) -> None:
        (self.repo / "src/device.rs").write_text(UNRELATED_RS)
        (self.repo / "src/levels.rs").unlink()
        self.assertEqual(self.run_scan()[0], 0)

    def test_threshold_and_report(self) -> None:
        (self.repo / "src/levels.rs").unlink()
        (self.repo / "src/device.rs").write_text(REORDERED_RS)
        status, out, _ = self.run_scan("--threshold", "1", "--report", "0.3")
        self.assertEqual(status, 0)
        self.assertIn("Code below the threshold: 1", out)

    def allow_everything(self) -> str:
        report = self.root / "report.json"
        self.run_scan("--json", str(report))
        return "".join(
            f'[[allow]]\nid = "{r["id"]}"\nkind = "{r["kind"]}"\nours = "{r["ours"]}"\nreason = "a test"\n'
            for r in json.loads(report.read_text())
        )

    def test_allow_file(self) -> None:
        self.allow.write_text(self.allow_everything())
        status, out, _ = self.run_scan()
        self.assertEqual(status, 0, out)
        self.assertIn("0 to review, 2 accepted", out)
        # Moving our code keeps the entry; changing it asks for a new review.
        device = self.repo / "src/device.rs"
        device.write_text("// moved\n\n" + COPIED_RS)
        self.assertEqual(self.run_scan()[0], 0)
        device.write_text(COPIED_RS.replace("elapsed * self.speed", "elapsed"))
        status, out, _ = self.run_scan()
        self.assertEqual(status, 1)
        self.assertIn("allow entry without a match", out)

    def test_allow_entry_needs_a_reason(self) -> None:
        self.allow.write_text(self.allow_everything().replace("a test", " "))
        status, _, err = self.run_scan()
        self.assertEqual(status, 2)
        self.assertIn("reason", err)

    def test_missing_or_empty_reference_is_not_a_pass(self) -> None:
        with self.manifest.open("a") as manifest:
            manifest.write('[[reference]]\nname = "beta"\nurl = "https://example.org/beta"\n')
        status, _, err = self.run_scan()
        self.assertEqual(status, 2)
        self.assertIn("beta", err)
        self.assertEqual(self.run_scan("--only", "alpha")[0], 1)
        self.assertEqual(self.run_scan("--only", "gamma")[0], 2)
        (self.references / "beta").mkdir()
        self.assertEqual(self.run_scan()[0], 2)

    def test_references_inside_the_repository_are_refused(self) -> None:
        self.references = self.repo / "references"
        self.references.mkdir()
        status, _, err = self.run_scan()
        self.assertEqual(status, 2)
        self.assertIn("outside the repository", err)

    def test_pinned_commit(self) -> None:
        alpha = self.references / "alpha"
        git = ["git", "-C", str(alpha), "-c", "user.name=t", "-c", "user.email=t@example.org"]
        git += ["-c", "commit.gpgsign=false"]
        subprocess.run(["git", "init", "-q", str(alpha)], check=True)
        subprocess.run([*git, "commit", "-q", "--allow-empty", "-m", "x"], check=True)
        head = subprocess.run([*git, "rev-parse", "HEAD"], check=True, capture_output=True, text=True).stdout.strip()
        base = self.manifest.read_text()
        self.manifest.write_text(base + f'commit = "{head}"\n')
        status, out, _ = self.run_scan()
        self.assertEqual(status, 1)
        self.assertIn("alpha: pinned", out)
        self.manifest.write_text(base + f'commit = "{"0" * 40}"\n')
        status, _, err = self.run_scan()
        self.assertEqual(status, 2)
        self.assertIn("expected commit", err)

    def test_workers_do_not_change_the_result(self) -> None:
        for n in range(40):
            (self.references / f"alpha/more{n}.c").write_text(MIXER_C.replace("0x40", str(n)))
        self.assertEqual(self.run_scan()[1], self.run_scan("--jobs", "2")[1])


class ProjectFiles(unittest.TestCase):
    def test_manifest_and_allow_file_load(self) -> None:
        self.assertGreater(len(scan.load_manifest(scan.MANIFEST)), 20)
        scan.load_allow(scan.ALLOW)

    def test_excluded_paths_exist(self) -> None:
        for path in scan.OWN_EXCLUDE:
            self.assertTrue((scan.REPO / path).is_dir(), path)


if __name__ == "__main__":
    unittest.main()
