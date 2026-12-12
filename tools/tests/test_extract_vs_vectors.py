# SPDX-License-Identifier: MPL-2.0
"""Equal totals should still detect reversed longs and shifted Z80 strobes."""
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from extract_vs_vectors import mcheck, zcheck
from extract_vs_vectors_m68k import Registers


class ExtractComparison(unittest.TestCase):
    def test_long_write_order(self):
        regs = Registers((0,) * 8, (100,) + (0,) * 6, 0, 0, 0, 4, 0, 0)
        spec = {"forms": {"MOVE.L.Dn-ind": {"ea": "Dn", "dst": "ind", "size": "L",
                                           "paths": {"normal": "wh wl !p"}}}}
        table = {("base", 0): "MOVE.L.Dn-ind"}
        rows = [(1, 4, 1, 100, 3), (1, 4, 1, 102, 3), (2, 4, 2, 4, 3)]
        self.assertIsNone(mcheck((regs, {}, rows), spec, table)[1])
        rows[0], rows[1] = rows[1], rows[0]
        self.assertEqual(mcheck((regs, {}, rows), spec, table)[1][0], 0)

    def test_m1_strobe_position(self):
        spec = {"forms": {"base.00": {"paths": {"normal": "m4"}}}}
        table = {("base", 0): "base.00"}
        rows = [[1, None, "----"], [1, None, "r-m-"], [0, 0, "----"], [0, None, "----"]]
        case = {"initial": {"ram": [(1, 0)], "pc": 1, "i": 0, "r": 0}, "cycles": rows}
        self.assertIsNone(zcheck(case, spec, table)[1])
        rows[0], rows[1] = rows[1], rows[0]
        self.assertEqual(zcheck(case, spec, table)[1][0], 0)
