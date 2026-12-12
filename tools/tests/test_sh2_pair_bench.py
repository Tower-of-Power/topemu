# SPDX-License-Identifier: MPL-2.0
"""Check row identity and the repeat boundary without a hardware counter."""
from contextlib import redirect_stdout
import importlib.util
from io import StringIO
from pathlib import Path
import unittest
from unittest.mock import patch

spec = importlib.util.spec_from_file_location(
    "pair_gate", Path(__file__).resolve().parents[1] / "sh2-pair-bench.py"
)
gate = importlib.util.module_from_spec(spec)
spec.loader.exec_module(gate)


class PairGateTests(unittest.TestCase):
    def test_only_the_same_row_and_profile_can_fail_twice(self):
        rows = {name: {"cost": {"unwired": 100, "wired": 200}} for name in gate.WORKLOADS}
        # +1% is allowed. Mixed exceeds twice on wired. Both-uncached
        # exceeds once per profile, on different passes.
        first = [102, 101, 101, 101, 101, 202, 202, 203, 202, 202]
        second = [101, 101, 101, 101, 101, 203, 202, 203, 202, 202]
        with redirect_stdout(StringIO()), patch.object(gate, "measure", side_effect=first + second):
            self.assertEqual(gate.repeated_excess([], {"workloads": rows}, 9),
                             {"wired/uncached-cached"})
