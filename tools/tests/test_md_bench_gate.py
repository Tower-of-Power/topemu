# SPDX-License-Identifier: MPL-2.0
"""Exercise the MD gate without requiring a hardware perf counter."""
from contextlib import redirect_stdout
from io import StringIO
from pathlib import Path
import runpy
import sys
import unittest
from unittest.mock import Mock, patch

TOOLS = Path(__file__).resolve().parents[1]
with patch.object(sys, "path", [str(TOOLS), *sys.path]):
    gate = runpy.run_path(str(TOOLS / "md-bench-gate.py"))["gate"]

REFERENCE = {"full": 1_000, "ordinary": 2_000, "both": 3_000,
             "game": 4_000, "game-nosram": 5_000, "full-sinks": 6_000, "game-sinks": 7_000}
PASSING = dict(REFERENCE, **{
    "full-session": 6_120, "game-session": 7_140, "h40-resolver": 3_000_000 * 180,
    "h32-resolver": 1_850_000 * 180,
})


class MdBenchGateTests(unittest.TestCase):
    def check_gate(self, expected, *rounds):
        measure = Mock(side_effect=[dict(PASSING, **result) for result in rounds])
        with redirect_stdout(StringIO()):
            self.assertEqual(gate(measure, REFERENCE, 3), expected)
        self.assertEqual(measure.call_count, len(rounds))

    def test_exactly_one_percent_passes_without_rerun(self):
        self.check_gate(True, {name: 101 * value // 100 for name, value in REFERENCE.items()})

    def test_transient_excess_passes_on_rerun(self):
        self.check_gate(True, dict(REFERENCE, full=1_011), REFERENCE)

    def test_repeated_excess_fails_even_as_other_workloads_improve(self):
        self.check_gate(False, dict(REFERENCE, both=3_031),
                        dict(REFERENCE, full=900, ordinary=1_900, both=3_032))

    def test_different_workloads_over_on_each_run_pass(self):
        self.check_gate(True, dict(REFERENCE, full=1_011), dict(REFERENCE, ordinary=2_021))

    def test_sink_regression_fails_even_as_headless_improves(self):
        regress = dict(REFERENCE, full=900, **{"full-sinks": 6_061})
        self.check_gate(False, regress, regress)

    def test_resolver_over_budget_fails_on_repeat(self):
        for row in ("h40-resolver", "h32-resolver"):
            regress = {row: PASSING[row] + 1}
            self.check_gate(False, regress, regress)

    def test_session_over_budget_uses_current_sink_count(self):
        regress = {"full-sinks": 5_999}
        self.check_gate(False, regress, regress)
