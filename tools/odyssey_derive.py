#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Derive the timing of the Magnavox Odyssey modules from the printed parts.

Writes crates/top-odyssey/src/derived.rs. With --check it compares instead
and fails on a difference. With --spread it prints what the part tolerances
and the junction voltages do to the results.

Netlists, in our own notation, for the BLAK board, run 2 (service manual
6500-9 and 6500-10). `A` is the side of the timing capacitor that the sync
pulse drives, `B` the transistor base.

Delay stage of module 703493 (horizontal: D1 R1 C1 R2 Q1; vertical: D2 R8 C3
R6 Q3):
    D: sync -> A;  R_IN: control -> A;  C: A - B;  R_BASE: supply -> B
    Q: base B, emitter ground
  While the pulse is high, A sits one diode below it and B one junction above
  ground. When it falls, A is left to the control voltage. The loop
  supply - R_BASE - C - R_IN - control then carries a current that decays
  with (R_IN + R_BASE) C, and Q conducts again when what is left through
  R_BASE brings B back to one junction.

Size stage (width: C2, R27 + R26; height: C4 with C5, R29 + R28):
    C: collector of the delay transistor - B2;  R: supply -> B2
  The collector falls from the supply to saturation when the delay ends and
  takes B2 with it; B2 comes back through R.

Trigger window of the rifle (board 703520, sheet 6500-16):
    C3 with R10 across it: trigger - B3;  R9: supply -> B3;  Q3: base B3
  Q3 holds the output down. The trigger grounds the discharged C3 and takes
  B3 with it; B3 comes back through R9 and Q3 ends the window. Between shots
  C3 empties through R10 alone.

Input load: once per sync the module charges its capacitor from the pulse and
gives that charge back to the control node. On average that is a resistor
from the control node to the voltage of A during the pulse.
"""
import sys
from dataclasses import dataclass, replace
from math import exp, log
from pathlib import Path

TICKS_PER_SECOND = 161_079_525
LINE = 10_238 / TICKS_PER_SECOND
FIELD = 262 * LINE
STEP_MV = 100
LAST_MV = 4_200


@dataclass(frozen=True)
class Parts:
    supply: float = 5.6
    junction: float = 0.65   # base to emitter, silicon
    diode: float = 0.60      # D1, D2
    saturation: float = 0.10
    capacitors: float = 1.0  # tolerance factor
    resistors: float = 1.0   # tolerance factor
    # Mean voltage of the sync lines, printed at module pins 10 and 1.
    h_mean: float = 0.3
    v_mean: float = 0.1

    @property
    def pulse(self) -> float:
        """Top of a sync pulse: supply, less Q2 saturated and Q3's junction."""
        return self.supply - self.saturation - self.junction

    @property
    def driven(self) -> float:
        """Voltage of A while the pulse is high."""
        return self.pulse - self.diode

    def delay(self, r_in: float, r_base: float, cap: float, control: float) -> float:
        """Seconds from the end of the sync pulse; negative: no pulse."""
        start = (self.supply + self.driven - self.junction - control) / (r_in + r_base)
        end = (self.supply - self.junction) / r_base
        tau = (r_in + r_base) * self.resistors * cap * self.capacitors
        return tau * log(start / end)

    def horizontal(self, control: float) -> float:
        return self.delay(10e3, 100e3, 1500e-12, control)

    def vertical(self, control: float) -> float:
        return self.delay(10e3, 270e3, 0.15e-6, control)

    def size(self, r: float, cap: float, beside: float = 0.0) -> float:
        """Length of a size pulse; `beside` is a capacitor from B2 to a
        steady node, which takes a share of the step."""
        step = (self.supply - self.saturation) * cap / (cap + beside)
        tau = r * self.resistors * (cap + beside) * self.capacitors
        return tau * log((self.supply - self.junction + step) / (self.supply - self.junction))

    def width(self, r: float) -> float:
        return self.size(r, 120e-12)

    def height(self, r: float) -> float:
        return self.size(r, 0.1e-6, 0.01e-6)

    def rifle_window(self, seconds_since_shot: float = 1e9) -> float:
        """Length of the window for a trigger pull this long after the last."""
        r9, r10, c3 = 27e3 * self.resistors, 100e3 * self.resistors, 4.7e-6 * self.capacitors
        end = self.supply * r10 / (r9 + r10)
        left = self.junction * exp(-seconds_since_shot / (r10 * c3))
        return beside(r9, r10) * c3 * log((end - left) / (end - self.junction))

    def h_sync(self) -> float:
        return self.h_mean / self.pulse * LINE

    def v_sync(self) -> float:
        return self.v_mean / self.pulse * FIELD

    def load(self, r_in: float, cap: float, sync: float, period: float) -> float:
        """Resistance the control node sees toward `driven`."""
        return period / (cap + sync / r_in)

    def h_load(self) -> float:
        return self.load(10e3, 1500e-12, self.h_sync(), LINE)

    def v_load(self) -> float:
        return self.load(10e3, 0.16e-6, self.v_sync(), FIELD)


def beside(a: float, b: float) -> float:
    return a * b / (a + b)


NOMINAL = Parts()
# Trimmers at the middle of their travel: 27k + 50k/2 and 10k + 15k/2.
WIDTH_OHMS = 27e3 + 25e3
HEIGHT_OHMS = 10e3 + 7.5e3


def ticks(seconds: float) -> int:
    return round(seconds * TICKS_PER_SECOND)


def render() -> str:
    p = NOMINAL
    out = [
        "// SPDX-License-Identifier: MPL-2.0",
        "//! Timing derived from the printed parts of the BLAK board, run 2.",
        "//!",
        "//! Generated by `tools/odyssey_derive.py`, which holds the netlists and the",
        "//! formulas. Do not edit. Lengths are in reference ticks.",
        "",
        "/// Step of the delay tables, in millivolts of control voltage. The first",
        "/// entry is for 0 V.",
        f"pub const STEP_MV: u16 = {STEP_MV};",
    ]
    count = LAST_MV // STEP_MV + 1
    for name, doc, curve in (
        ("HORIZONTAL_DELAY", "D1, R1 10 kΩ, C1 1500 pF, R2 100 kΩ, Q1", p.horizontal),
        ("VERTICAL_DELAY", "D2, R8 10 kΩ, C3 0.15 µF, R6 270 kΩ, Q3", p.vertical),
    ):
        values = [ticks(curve(mv / 1000)) for mv in range(0, LAST_MV + 1, STEP_MV)]
        out += [
            "",
            f"/// Delay after the end of the sync pulse: {doc}.",
            "/// Zero or less: the stage makes no pulse.",
            "#[rustfmt::skip]",
            f"pub const {name}: [i32; {count}] = [",
        ]
        for i in range(0, count, 8):
            out.append("    " + ", ".join(f"{v:_}" if abs(v) > 9999 else str(v) for v in values[i:i + 8]) + ",")
        out.append("];")
    width = p.width(WIDTH_OHMS)
    scalars = [
        ("H_SYNC", "u64", "Horizontal sync: 0.3 V printed as the mean of a 4.85 V pulse", ticks(p.h_sync())),
        ("V_SYNC", "u64", "Vertical sync: 0.1 V printed as the mean of a 4.85 V pulse", ticks(p.v_sync())),
        ("WIDTH", "u64", "Spot width: C2 120 pF, 27 kΩ and half of a 50 kΩ trimmer", ticks(width)),
        ("HEIGHT", "u64", "Spot height: C4 0.1 µF, C5 0.01 µF, 10 kΩ and half of a 15 kΩ trimmer", ticks(p.height(HEIGHT_OHMS))),
        ("WALL_THIN_WIDTH", "u64", "Wall width with R20 820 kΩ beside the width resistors (card pin 16)", ticks(p.width(beside(WIDTH_OHMS, 820e3)))),
        ("WALL_SHORT_HEIGHT", "u64", "Wall height with R21 120 kΩ (card pin 10)", ticks(p.height(120e3))),
        ("LOAD_MV", "u16", "Voltage the inputs of a module pull their control nodes to, in millivolts", round(p.driven * 1000)),
        ("HORIZONTAL_LOAD_OHMS", "u32", "Resistance of that pull on HORIZ IN", round(p.h_load() / 100) * 100),
        ("VERTICAL_LOAD_OHMS", "u32", "Resistance of that pull on VERT IN", round(p.v_load() / 100) * 100),
    ]
    for name, kind, doc, value in scalars:
        shown = f"{value:_}" if value > 9999 else str(value)
        out += ["", f"/// {doc}.", f"pub const {name}: {kind} = {shown};"]
    return "\n".join(out) + "\n"


def spread() -> None:
    corners = [
        replace(NOMINAL, junction=j, diode=d, capacitors=c, resistors=r)
        for j in (0.6, 0.7) for d in (0.5, 0.7) for c in (0.9, 1.1) for r in (0.95, 1.05)
    ]
    rows = [
        ("left edge, 3.6 V, us", 1e6, lambda p: p.h_sync() + p.horizontal(3.6)),
        ("right edge, 1.8 V, us", 1e6, lambda p: p.h_sync() + p.horizontal(1.8)),
        ("top, 4.0 V, ms", 1e3, lambda p: p.v_sync() + p.vertical(4.0)),
        ("bottom, 2.0 V, ms", 1e3, lambda p: p.v_sync() + p.vertical(2.0)),
        ("width, trimmer low, us", 1e6, lambda p: p.width(27e3)),
        ("width, trimmer high, us", 1e6, lambda p: p.width(77e3)),
        ("height, trimmer low, ms", 1e3, lambda p: p.height(10e3)),
        ("height, trimmer high, ms", 1e3, lambda p: p.height(25e3)),
        ("short wall, ms", 1e3, lambda p: p.height(120e3)),
        ("rifle window, ms", 1e3, lambda p: p.rifle_window()),
        ("  0.5 s after a shot, ms", 1e3, lambda p: p.rifle_window(0.5)),
        ("  2 s after a shot, ms", 1e3, lambda p: p.rifle_window(2.0)),
    ]
    for name, scale, f in rows:
        values = [f(p) * scale for p in corners]
        print(f"{name:26} {f(NOMINAL) * scale:7.2f}   {min(values):7.2f} to {max(values):7.2f}")
    low, high = 0.05, 0.15
    print(f"{'vertical sync, ms':26} {NOMINAL.v_sync() * 1e3:7.2f}   {low / NOMINAL.pulse * FIELD * 1e3:7.2f} to {high / NOMINAL.pulse * FIELD * 1e3:7.2f}")
    low, high = 0.25, 0.35
    print(f"{'horizontal sync, us':26} {NOMINAL.h_sync() * 1e6:7.2f}   {low / NOMINAL.pulse * LINE * 1e6:7.2f} to {high / NOMINAL.pulse * LINE * 1e6:7.2f}")


def main() -> int:
    target = Path(__file__).resolve().parents[1] / "crates/top-odyssey/src/derived.rs"
    if "--spread" in sys.argv[1:]:
        spread()
    elif "--check" in sys.argv[1:]:
        if target.read_text() != render():
            print(f"{target} is stale: run tools/odyssey_derive.py")
            return 1
    else:
        target.write_text(render())
    return 0


if __name__ == "__main__":
    sys.exit(main())
