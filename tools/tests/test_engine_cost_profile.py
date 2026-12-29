# SPDX-License-Identifier: MPL-2.0
"""Offline coverage for engine_cost_profile, including the perf subprocess protocol."""

from contextlib import redirect_stderr, redirect_stdout
import importlib.util
import io
import json
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

SPEC = importlib.util.spec_from_file_location(
    "engine_cost_profile", Path(__file__).resolve().parents[1] / "engine_cost_profile.py"
)
cost = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(cost)
WORKSPACE = cost.Taxonomy()


def report(*rows, **options):
    return cost.analyze(cost.folded(rows), taxonomy=WORKSPACE, **options)


class Attribution(unittest.TestCase):
    def test_workspace_layers_and_targets(self):
        for bucket, crates in {
            "engine.kernel": "core time",
            "engine.bus_state": "bus state probe io content",
            "engine.block_jit": "block jit",
            "engine.runtime_host": "session runtime host_api audio gfx gfx_gl gfx_sdl platform_sdl ui bench",
            "system.cpu": "sh7750 sh7604 m68000 r3000 vr4300 arm z80 6502",
            "system.video": "pvr2 pvr2_format psx_gpu rdp rsp vdp vdp1 vdp2 ppu sppu agb_ppu",
            "system.audio": "aica psx_spu scsp opn2 opnb ym2151 spc700 qsound",
            "system.board_io": "dc holly maple gdrom machine_n64 arcade_cps1 disc symbian",
        }.items():
            for crate in crates.split():
                with self.subTest(crate=crate):
                    self.assertEqual(WORKSPACE.crates["top_" + crate], bucket)
        self.assertEqual(WORKSPACE.classify("topemu::main"), "engine.runtime_host")
        self.assertEqual(WORKSPACE.classify("x32_bench::run"), "engine.runtime_host")

    def test_new_crates_from_metadata(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            for name, layer, description in (
                ("core", "foundation", ""), ("other", "family", ""), ("machine-other", "machine", ""),
                ("another", "chip", "MIPS III CPU"), ("blitter", "chip", "Graphics chip"),
                ("waves", "chip", "Audio processor"), ("shared", "foundation", ""),
            ):
                path = root / "crates" / name
                path.mkdir(parents=True)
                (path / "Cargo.toml").write_text(
                    f'[package]\nname = "top-{name}"\ndescription = "{description}"\n'
                    f'[package.metadata.top-arch]\nlayer = "{layer}"\n'
                )
            taxonomy = cost.Taxonomy(root)
            self.assertEqual(taxonomy.crates["top_another"], "system.cpu")
            self.assertEqual(taxonomy.crates["top_blitter"], "system.video")
            self.assertEqual(taxonomy.crates["top_waves"], "system.audio")
            self.assertEqual(taxonomy.crates["top_machine_other"], "system.board_io")
            self.assertEqual(taxonomy.crates["top_shared"], "engine.bus_state")
            self.assertEqual(taxonomy.classify("top_core::other::run"), "system.board_io")

    def test_module_and_trait_ownership(self):
        for symbol, bucket in (
            ("top_core::kernel::run::<top_md::Board>", "engine.kernel"),
            ("top_core::exec::deadline", "engine.kernel"),
            ("top_core::scheduler::tick", "engine.kernel"),
            ("top_core::md::scheduler::tick", "system.board_io"),
            ("top_core::md::scheduler::Port<E,X,3,0>::trace_inline", "engine.instrumentation"),
            ("top_core::md::Port<Vec<top_bus::trace::Event>>::run", "system.board_io"),
            ("<top_core::md::Port<fn() -> ()> as top_bus::Port<T>>::trace_inline",
             "engine.instrumentation"),
            ("top_core::x32::run", "system.board_io"),
            ("top_core::x32cd::run", "system.board_io"),
            ("top_core::ngcd::dma::transfer", "system.board_io"),
            ("top_core::neogeo::audio::mix", "system.audio"),
            ("top_core::psx::cpu::step", "system.cpu"),
            ("top_core::pce::video::draw", "system.video"),
            ("top_core::jag::board::run", "system.board_io"),
            ("top_gfx::pvr2::draw", "system.video"),
            ("top_gfx::draw3d::draw", "engine.runtime_host"),
            ("<top_pvr2::Renderer as top_host_api::Sink>::draw", "system.video"),
            ("<top_sh7750::Cpu<T> as top_bus::Port>::step", "system.cpu"),
            ("<alloc::vec::Vec<top_vdp::Dot> as core::fmt::Debug>::fmt", cost.RUNTIME),
            ("top_runtime::performance::mark", "engine.instrumentation"),
            ("top_session::debug::access_observer::push", "engine.instrumentation"),
            ("top_core::profile::Hooks::enter", "engine.instrumentation"),
            ("top_core::md::cdl::observe", "engine.instrumentation"),
            ("top_bus::trace::record", "engine.instrumentation"),
            ("top_tms34010::step", "system.cpu"), ("top_r4600::step", "system.cpu"),
            ("top_tms320c3x::run", "system.cpu"), ("top_arcade_midway::run", "system.board_io"),
            ("top_dcs::decode", "system.audio"), ("top_adsp21xx::step", "system.audio"),
            ("other::call::<top_core::Kernel>", cost.UNKNOWN),
        ):
            with self.subTest(symbol=symbol):
                self.assertEqual(WORKSPACE.classify(symbol), bucket)

    def test_demangling_offsets_hashes_and_inline_marker(self):
        for symbol in (
            "top_core::kernel::run::h1234567890abcdef+0x24/0x80",
            "top_core[abcdef123]::kernel::run_[i]",
            "__ZN8top_core6kernel3run17h1234567890abcdefE",
            "_RNvNtCsabc_8top_core6kernel3run",
        ):
            with self.subTest(symbol=symbol):
                self.assertEqual(cost.normalize(symbol), "top_core::kernel::run")
        self.assertEqual(cost.normalize("_ZN99brokenE"), "_ZN99brokenE")

    def test_runtime_rollup_conserves_both_totals(self):
        data = report(
            "top_core::kernel::tick;top_vdp::draw;alloc::vec::Vec::push;__memcpy_avx_unaligned 4",
            "top_sh7750::cpu;top_core::kernel::tick;other;libc::malloc 2",
            "top-bench;malloc 1", "top_jit::run;[unknown] 3",
            "top_core::kernel::tick;top_vdp::draw;top_vdp::draw;core::ptr::copy 5",
            "top_core::kernel::tick;top_vdp::draw;top_bus::cycle 1",
        )
        buckets = data["buckets"]
        self.assertEqual(data["samples"], 16)
        self.assertEqual(buckets[cost.RUNTIME], {"self": 12, "caller": 1})
        self.assertEqual(buckets[cost.UNKNOWN], {"self": 3, "caller": 3})
        self.assertEqual(buckets["system.video"], {"self": 0, "caller": 9})
        self.assertEqual(buckets["engine.kernel"], {"self": 0, "caller": 2})
        self.assertEqual(buckets["engine.bus_state"], {"self": 1, "caller": 1})
        self.assertEqual(data["functions"]["top_vdp::draw"]["caller"], 9)
        for view in ("self", "caller"):
            self.assertEqual(sum(buckets[name][view] for name in cost.BUCKETS[:4]), 16)
            self.assertEqual(sum(row[view] for row in data["functions"].values()), 16)

    def test_no_samples_or_bad_weights(self):
        for rows in ([], ["# header", ""], ["main 0"], ["main -1"], ["main"]):
            with self.subTest(rows=rows), self.assertRaises(ValueError):
                report(*rows)


PERF = """\
# perf script
top-bench 218/220 [002] 123.000001:  2000 cycles:u:
        7ff00 __memcpy_avx_unaligned+0x44 (/usr/lib/libc.so.6)
        02100 <top_pvr2::Renderer as top_gfx::Draw>::draw+0x8 (/bin/top-bench)
        01000 top_core::kernel::run (/bin/top-bench)

top-bench 218 [002] 123.000110: cpu-clock:u:
        01000 top_core::kernel::run (/bin/top-bench)
top-bench 218 [002] 123.000120: 42 cycles:u: 000ff top_vdp::render+0x1 (/bin/top-bench)
"""


class Parsers(unittest.TestCase):
    def test_perf_parentheses_in_symbol_and_image(self):
        symbol = "<fn(&str) -> () as top_gfx::Draw>::draw"
        stacks = cost.perf_script([
            f"  02100 {symbol}+0x8 (/bin/top-bench)", "",
            "  02101 top_core::exec::run+0x9 (/tmp/bin (deleted))", "",
            f"  02102 {symbol}+0xa (/tmp/libc.so.6 (deleted))",
        ])
        self.assertEqual(list(stacks), [
            ([symbol], 1), (["top_core::exec::run"], 1), ([symbol + " [runtime]"], 1),
        ])

    def test_perf_leaf_first_adjacent_headers_single_line_eof(self):
        stacks = list(cost.perf_script(PERF.splitlines()))
        self.assertEqual(len(stacks), 3)
        self.assertEqual(stacks[0], (["top_core::kernel::run",
                                      "<top_pvr2::Renderer as top_gfx::Draw>::draw",
                                      "__memcpy_avx_unaligned"], 1))
        self.assertEqual(stacks[1], (["top_core::kernel::run"], 1))
        self.assertEqual(stacks[2], (["top_vdp::render"], 1))
        data = cost.analyze(stacks, taxonomy=WORKSPACE)
        self.assertEqual(data["buckets"]["system.video"], {"self": 1, "caller": 2})

    def test_runtime_images_kernel_and_missing_chain(self):
        stacks = cost.perf_script([
            "app 1 1.0: cycles:", "  0000 do_syscall_64 ([kernel.kallsyms])", "",
            "app 1 2.0: cycles:", "  0001 cos (/lib/libm.so.6)", "",
            "app 1 3.0: cycles:", "  0000 [unknown] ([unknown])", "",
            "app 1 4.0: cycles:",
        ])
        data = cost.analyze(stacks, taxonomy=WORKSPACE)
        self.assertEqual(data["buckets"][cost.RUNTIME]["self"], 2)
        self.assertEqual(data["buckets"][cost.UNKNOWN]["self"], 2)

    def test_folded_spaces_and_inline_markers(self):
        stacks = list(cost.folded(["# heading", "", "proc;<top_arm::A as Foo>::bar_[i];foo_[k] 17"]))
        self.assertEqual(stacks, [(["proc", "<top_arm::A as Foo>::bar", "foo [kernel]"], 17)])

    def test_mac_tree_subtracts_immediate_children_only(self):
        data = """Sampling process 17
Call graph:
    12 Thread_abc DispatchQueue_1
    + 12 top_core::exec::run  (in top-bench) + 10 [0x123]
    +   8 top_vdp::draw  (in top-bench) + 4
    +   ! 3 malloc  (in libsystem_malloc.dylib) + 22
    +   ! 4 top_opn2::step  (in top-bench) + 2
    +   2 top_bus::tick (in top-bench)
    6 Thread_def
      6 wait (in libsystem_kernel.dylib) + 1
Total number in stack (recursive counted multiple, when >=5):
    1000 top_vdp::draw
"""
        result = cost.analyze(cost.mac_sample(data.splitlines()), taxonomy=WORKSPACE)
        self.assertEqual(result["samples"], 18)
        self.assertEqual(result["buckets"]["engine.kernel"]["self"], 2)
        self.assertEqual(result["buckets"]["system.audio"]["self"], 4)
        self.assertEqual(result["buckets"]["system.video"], {"self": 1, "caller": 4})
        self.assertEqual(result["buckets"][cost.RUNTIME], {"self": 9, "caller": 6})
        self.assertEqual(result["buckets"]["engine.bus_state"]["self"], 2)

    def test_inconsistent_mac_counts(self):
        with self.assertRaisesRegex(ValueError, "exceed"):
            list(cost.mac_sample(["Call graph:", "  1 Thread_1", "    2 a"]))

    def test_equivalent_formats_give_the_same_split(self):
        examples = (
            cost.folded(["top_core::run;top_vdp::draw;malloc 1"]),
            cost.perf_script(["p 123 1.0: cycles:u:", "  a malloc (libc.so.6)",
                              "  b top_vdp::draw (p)", "  c top_core::run (p)"]),
            cost.mac_sample(["Call graph:", "    1 Thread_123", "    + 1 top_core::run (in p)",
                             "    +   1 top_vdp::draw (in p)",
                             "    +     1 malloc (in libsystem_malloc.dylib)"]),
        )
        a, b, c = [cost.analyze(stacks, taxonomy=WORKSPACE) for stacks in examples]
        self.assertEqual(a, b)
        self.assertEqual(b, c)


class Reports(unittest.TestCase):
    def test_comparison_normalizes_weights_and_uses_absolute_time(self):
        before = report("top_core::run 6", "top_sh7750::old 4", frames=100, wall_seconds=1)
        after = report("top_core::run 12", "top_sh7750::new 8", frames=200, wall_seconds=1)
        diff = cost.compare(before, after)
        self.assertEqual(diff["ms_per_frame"], -5)
        self.assertEqual(diff["buckets"]["engine"]["caller_pp"], 0)
        self.assertEqual(diff["buckets"]["engine"]["caller_ms"], -3)
        self.assertEqual(diff["functions"]["top_sh7750::old"]["self_ms"], -4)
        self.assertEqual(diff["functions"]["top_sh7750::new"]["caller_ms"], 2)
        text = cost.render(diff, 1)
        self.assertIn("Frame time change -5.000 ms", text)
        self.assertIn("top_sh7750::old", text)
        self.assertNotIn("top_sh7750::new", text)

    def test_untimed_delta_and_incompatible_reports(self):
        before = report("top_core::run 1", "top_vdp::run 3")
        after = report("top_core::run 2", "top_vdp::run 2", frames=20, wall_seconds=1)
        diff = cost.compare(before, after)
        self.assertEqual(diff["buckets"]["engine.kernel"]["caller_pp"], 25)
        self.assertNotIn("caller_ms", diff["buckets"]["engine.kernel"])
        self.assertIn("Share changes only", cost.render(diff, 3))
        for bad in (dict(before, schema="old"), dict(before, samples=0)):
            with self.assertRaises(ValueError):
                cost.compare(bad, after)
        for key in ("system", "workload", "event"):
            with self.assertRaisesRegex(ValueError, key):
                cost.compare({**before, key: "a"}, {**after, key: "b"})

    def test_stable_markdown_and_json_cli(self):
        with tempfile.TemporaryDirectory() as directory, patch.object(cost, "Taxonomy", return_value=WORKSPACE):
            source = Path(directory) / "in"
            result = Path(directory) / "out.json"
            args = ["--folded", str(source), "--frames", "60", "--wall-seconds", "1",
                    "--json", str(result), "--top", "1"]
            rows = ["top_time::b 1", "top_time::a 1", "top_vdp::render;malloc 2"]
            source.write_text("\n".join(rows))
            with redirect_stdout(io.StringIO()) as first:
                cost.main(["analyze", *args])
            data = result.read_text()
            self.assertEqual(json.loads(data)["schema"], "engine_cost_profile_v1")
            self.assertEqual(data, json.dumps(json.loads(data), indent=2, sort_keys=True) + "\n")
            self.assertIn("16.667 ms/frame (100.0%", first.getvalue())
            self.assertIn("top_time::a", first.getvalue())
            self.assertNotIn("top_time::b", first.getvalue())
            self.assertIn("top_vdp::render", first.getvalue())
            self.assertIn("top_time::b", data)
            source.write_text("\n".join(reversed(rows)))
            with redirect_stdout(io.StringIO()) as second:
                cost.main(["profile", *args])
            self.assertEqual(second.getvalue(), first.getvalue())
            self.assertEqual(result.read_text(), data)
            with redirect_stdout(io.StringIO()) as comparison:
                cost.main(["compare", str(result), str(result), "--json", str(source)])
            self.assertEqual(json.loads(source.read_text())["functions"], {})
            self.assertIn("Candidate minus baseline", comparison.getvalue())

    def test_offline_profile_retains_workload_for_comparison(self):
        with tempfile.TemporaryDirectory() as directory, redirect_stdout(io.StringIO()), \
                patch.object(cost, "Taxonomy", return_value=WORKSPACE):
            source = Path(directory) / "stacks"
            source.write_text("top_arm::step 1\n")
            output = Path(directory) / "report.json"
            reports = []
            for workload in ("gba-light", "gba-heavy"):
                cost.main(["profile", "--folded", str(source), "--workload", workload,
                           "--json", str(output)])
                reports.append(json.loads(output.read_text()))
                self.assertEqual(reports[-1]["workload"], workload)
            with self.assertRaisesRegex(ValueError, "incompatible workload"):
                cost.compare(*reports)

    def test_missing_time_and_invalid_cli(self):
        self.assertIn("ms/frame unavailable", cost.render(report("foo 1", frames=60), 2))
        for argv in (["analyze"], ["analyze", "--folded", "a", "--frames", "0"],
                     ["analyze", "--sample", "a", "--wall-seconds", "nan"],
                     ["profile", "--perf-script", "a", "--", "command"],
                     ["profile", "--wall-seconds", "2"]):
            with self.subTest(argv=argv), redirect_stderr(io.StringIO()), self.assertRaises(SystemExit):
                cost.main(argv)


STAT = """\
1234;;instructions:u;100;100.00;2.00;insn per cycle
617;;cycles:u;100;100.00;;
300;;branches:u;100;100.00;;
8;;branch-misses:u;100;100.00;;
<not supported>;;cache-misses:u;0;0.00;;
2000000000;ns;duration_time;100;100.00;;
"""


class LiveProtocol(unittest.TestCase):
    def test_stat_parsing(self):
        self.assertEqual(cost.parse_stat(STAT.splitlines()), {
            "instructions": 1234, "cycles": 617, "branches": 300, "branch-misses": 8,
            "wall_seconds": 2.0, "IPC": 2.0,
        })
        self.assertNotIn("IPC", cost.parse_stat(["0;;cycles:u;", "20;;instructions:u;"]))

    def test_probe_fallback_or_error(self):
        denied = subprocess.CompletedProcess([], 1, stderr="perf_event_paranoid")
        clock = subprocess.CompletedProcess([], 0, stderr="12.34;msec;cpu-clock:u;12;100;;")
        with patch.object(subprocess, "run", side_effect=[denied, clock]) as run, \
                redirect_stderr(io.StringIO()) as errors:
            self.assertEqual(cost.choose_event("auto", {}), "cpu-clock")
            self.assertIn("perf_event_paranoid", errors.getvalue())
            self.assertTrue(all(call.args[0][-1] == "true" for call in run.call_args_list))
        with patch.object(subprocess, "run", return_value=denied), redirect_stderr(io.StringIO()), \
                self.assertRaisesRegex(ValueError, "perf_event_paranoid"):
            cost.choose_event("auto", {})

    def test_bench_invocations(self):
        def command(system, workload=None, frames=None):
            args = cost.argparse.Namespace(system=system, workload=workload, frames=frames,
                                           binary="top-bench", bios_dir=None)
            return cost.bench_command(args, "out")

        self.assertEqual(command("md", frames=180),
                         ["top-bench", "dual", "--fields", "180", "--json", "out", "--wall-only"])
        self.assertEqual(command("ngcd")[3], "1200")
        self.assertNotIn("--wall-only", command("snes"))
        self.assertEqual(command("arcade", "a" * 40)[-2:], ["--family", "arcade"])
        with self.assertRaisesRegex(ValueError, "1200"):
            command("ngcd", frames=60)
        with self.assertRaisesRegex(ValueError, "COMMAND"):
            command("dc")

    def test_capture_commands_and_distinct_frame_timing(self):
        calls = []

        def fake(argv, **kwargs):
            calls.append(argv)
            if argv[1] == "stat" and "-o" in argv:
                Path(argv[argv.index("-o") + 1]).write_text(STAT)
            if "--json" in argv:
                # The record run overwrites the same file after stat.
                state = 0 if argv[1] == "stat" else 42
                Path(argv[argv.index("--json") + 1]).write_text(json.dumps(
                    {"fields": 200, "plain_ms_per_field": 6.5, "state": state}
                ))
            if argv[1] == "script":
                kwargs["stdout"].write(PERF)
            return subprocess.CompletedProcess(argv, 0, stderr=STAT)

        with patch.object(cost.sys, "platform", "linux"), patch.object(cost.shutil, "which", return_value="perf"), \
                patch.object(cost, "Taxonomy", return_value=WORKSPACE), patch.object(subprocess, "run", fake), \
                tempfile.TemporaryDirectory() as directory, redirect_stderr(io.StringIO()), redirect_stdout(io.StringIO()):
            path = Path(directory) / "live.json"
            base = ["profile", "--frames", "200", "--json", str(path), "--call-graph", "fp"]
            cost.main([*base, "--system", "md"])
            data = json.loads(path.read_text())
            self.assertEqual(data["ms_per_frame"], 6.5)
            self.assertEqual(data["state"], 0)
            self.assertEqual(data["counters"]["IPC"], 2)
            self.assertEqual(data["samples"], 3)
            self.assertEqual([cmd[1] for cmd in calls], ["stat", "stat", "record", "script"])
            self.assertIn("fp", calls[2])
            self.assertIn("cycles:u", calls[2])
            cost.main([*base, "--", "/path with spaces", "-v"])
            self.assertEqual(calls[-2][-2:], ["/path with spaces", "-v"])
            self.assertEqual(json.loads(path.read_text())["ms_per_frame"], 10)
            self.assertNotIn("state", json.loads(path.read_text()))

    def test_failed_workload_never_retried(self):
        with patch.object(cost.sys, "platform", "linux"), patch.object(cost.shutil, "which", return_value="perf"), \
                patch.object(cost, "choose_event", return_value="cycles"), redirect_stderr(io.StringIO()), \
                patch.object(subprocess, "run", return_value=subprocess.CompletedProcess([], 3)) as run, \
                self.assertRaises(SystemExit):
            cost.main(["profile", "--", "failing-workload"])
        self.assertEqual(run.call_count, 1)

    def test_missing_perf_points_to_offline_mode(self):
        with patch.object(cost.shutil, "which", return_value=None), \
                redirect_stderr(io.StringIO()) as errors, self.assertRaises(SystemExit):
            cost.main(["profile", "--system", "md"])
        self.assertIn("analyze", errors.getvalue())


if __name__ == "__main__":
    unittest.main()
