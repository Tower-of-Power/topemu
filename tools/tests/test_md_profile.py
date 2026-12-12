# SPDX-License-Identifier: MPL-2.0
"""Checks of tools/md-profile.py that need no PMU (standard library only).

The counter, the READY/DONE protocol and the option checks must fail
loudly: the 4c-0 gate consumes these counts. Run with:
    python3 -m unittest discover -s tools/tests -v
"""

import importlib.util
import os
import stat
import struct
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

_SPEC = importlib.util.spec_from_file_location(
    "md_profile", Path(__file__).resolve().parent.parent / "md-profile.py"
)
md_profile = importlib.util.module_from_spec(_SPEC)
sys.modules["md_profile"] = md_profile
_SPEC.loader.exec_module(md_profile)
ProfileError = md_profile.ProfileError


def fake_bench(directory, body):
    """A stand-in `md-bench hold` written as a shell script."""
    path = Path(directory) / "md-bench"
    path.write_text("#!/bin/sh\n" + body)
    path.chmod(path.stat().st_mode | stat.S_IXUSR)
    return str(path)


class CounterRead(unittest.TestCase):
    def test_exact_count(self):
        self.assertEqual(md_profile.parse_count(struct.pack("=QQQ", 42, 9, 9)), 42)

    def test_rejects_short_read(self):
        with self.assertRaisesRegex(ProfileError, "short"):
            md_profile.parse_count(struct.pack("=QQ", 42, 9))
        with self.assertRaisesRegex(ProfileError, "short"):
            md_profile.parse_count(b"")

    def test_rejects_multiplexed_counter(self):
        with self.assertRaisesRegex(ProfileError, "multiplexed"):
            md_profile.parse_count(struct.pack("=QQQ", 42, 10, 9))

    def test_rejects_counter_that_never_ran(self):
        with self.assertRaisesRegex(ProfileError, "never enabled"):
            md_profile.parse_count(struct.pack("=QQQ", 0, 0, 0))
        with self.assertRaisesRegex(ProfileError, "empty"):
            md_profile.parse_count(struct.pack("=QQQ", 0, 9, 9))


class Options(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.TemporaryDirectory()
        self.binary = fake_bench(self.dir.name, "exit 0\n")

    def tearDown(self):
        self.dir.cleanup()

    def check(self, **options):
        defaults = {"binary": self.binary, "workload": "full", "seconds": 3}
        defaults.update(options)
        md_profile.check_options(defaults.pop("binary"), defaults.pop("workload"),
                                 defaults.pop("seconds"), **defaults)

    def test_accepts_gate_protocol(self):
        self.check(seconds=md_profile.GATE_SECONDS, repeat=md_profile.GATE_RUNS)

    def test_rejects_bad_options_before_spawn(self):
        for options, message in (
            ({"workload": "missing"}, "unknown workload"),
            ({"seconds": 0}, "seconds"),
            ({"repeat": 0}, "repeat"),
            ({"sample": 100}, "below"),
            ({"callchain": True}, "needs --sample"),
            ({"sample": 200003, "repeat": 9}, "runs once"),
            ({"binary": os.path.join(self.dir.name, "missing")}, "not an executable"),
            ({"cpu": 1 << 20}, "not available"),
        ):
            with self.subTest(options=options), self.assertRaisesRegex(ProfileError, message):
                self.check(**options)


class Protocol(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.TemporaryDirectory()

    def tearDown(self):
        self.dir.cleanup()

    def hold(self, body):
        return md_profile.Hold(fake_bench(self.dir.name, body), "full", 3)

    def test_well_behaved_child(self):
        with self.hold('echo "READY $$"; read a; echo DONE; read b\n') as hold:
            hold.ready()
            hold.run()
            hold.finish()

    def test_header_control_uses_same_bench_entry_with_its_own_rom(self):
        body = (
            '[ "$*" = "hold game 3" ] && [ -f "$TOP_MD_TESTROM_DIR/game.bin" ] || exit 1\n'
            'echo "READY $$"; read a; echo DONE; read b\n'
        )
        control = Path(self.dir.name, "game-nosram")
        control.mkdir()
        (control / "game.bin").touch()
        binary = fake_bench(self.dir.name, body)
        with patch.dict(os.environ, TOP_MD_TESTROM_DIR=self.dir.name), \
                md_profile.Hold(binary, "game-nosram", 3) as hold:
            hold.ready()
            hold.run()
            hold.finish()

    def test_ready_must_name_the_child(self):
        with self.assertRaisesRegex(ProfileError, "expected"), \
                self.hold('echo "READY 1"; read a\n') as hold:
            hold.ready()
        with self.assertRaisesRegex(ProfileError, "did not start"), \
                self.hold('echo "READY $$ extra"; read a\n') as hold:
            hold.ready()

    def test_done_must_be_exact(self):
        with self.assertRaisesRegex(ProfileError, "did not finish"), \
                self.hold('echo "READY $$"; read a; echo DONE.; read b\n') as hold:
            hold.ready()
            hold.run()

    def test_child_must_exit_zero(self):
        with self.assertRaisesRegex(ProfileError, "status 3"), \
                self.hold('echo "READY $$"; read a; echo DONE; read b; exit 3\n') as hold:
            hold.ready()
            hold.run()
            hold.finish()

    def test_failed_child_is_reaped(self):
        hold = self.hold('echo "READY $$"; sleep 60\n')
        with self.assertRaises(ProfileError), hold:
            hold.ready()
            raise ProfileError("simulated counter failure")
        self.assertIsNotNone(hold.child.returncode)
        self.assertTrue(hold.child.stdout.closed)


class Attribution(unittest.TestCase):
    def test_chain_without_core_frame_is_unattributed(self):
        self.assertEqual(md_profile.context([[("/usr/lib/libc.so", "memcpy", 0)]]),
                         md_profile.UNATTRIBUTED)
        self.assertEqual(md_profile.context([]), md_profile.UNATTRIBUTED)

    def test_core_frame_without_engine_is_scheduler(self):
        frames = [[("/x/crates/top-core/src/md/scheduler.rs", "Runtime::run", 1)]]
        self.assertEqual(md_profile.context(frames), "scheduler")

    def test_engine_frame_wins(self):
        frames = [[("/x/crates/top-core/src/md/scheduler.rs", "Port::cycle", 1)],
                  [("/x/crates/top-m68000/src/engine.rs", "M68000::run", 1)]]
        self.assertEqual(md_profile.context(frames), "68000")

    def test_rollup_charges_chip_leaves_to_the_chip(self):
        component = md_profile.component
        self.assertEqual(component("[scheduler] VDP: slots, FIFO, DMA, ports"), "VDP")
        self.assertEqual(component("[Z80] sound: OPN2"), "sound")
        self.assertEqual(component("[68000] bus: port, cycle, effect"), "68000")
        self.assertEqual(component("[scheduler] scheduler: Runtime loop"), "scheduler")
        self.assertEqual(component("[unattributed] " + md_profile.OUTSIDE),
                         md_profile.UNATTRIBUTED)

    def test_leaf_without_repository_frame_is_visible(self):
        self.assertEqual(md_profile.bucket([("/rustc/library/core/src/slice.rs", "core::x", 1)]),
                         md_profile.NO_REPO_FRAME)


if __name__ == "__main__":
    unittest.main()
