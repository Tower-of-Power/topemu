#!/usr/bin/env python3
# SPDX-License-Identifier: MPL-2.0
"""Derive the timing of the Magnavox Odyssey modules from the printed parts.

Writes crates/top-odyssey/src/derived.rs. With --check it compares instead
and fails on a difference. With --spread it prints what the part tolerances
and the junction voltages do to the results.

Three boards: BLAK run 2 (service manual 6500-8 to 6500-10), BLAK run 1 (the
run table on 6500-8) and BK12 (6500-11 to 6500-13).

Netlists, in our own notation, with the BLAK reference numbers. `A` is the side of the timing capacitor that the sync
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

Size stage (width: C2, R27 + R26; height: C4 with C5, R29 + R28; BK12 has no
C5):
    C: collector of the delay transistor - B2;  R: supply -> B2
  The collector falls from the supply to saturation when the delay ends and
  takes B2 with it; B2 comes back through R.

Size network of the ball on BK12:
    R7: supply -> W;  R57: W - N;  R58: N - H;  R5: supply -> H
    R6: W -> base of the width stage;  R4: H -> base of the height stage
    C21: N to ground;  Q3: N to ground, on while card pin 24 has supply
  C21 holds N still during a pulse. A rifle card turns Q3 on, which lowers W
  and H, and the ball grows in both directions: a larger target.

Sync pulse of an oscillator, when no meter reading exists: it ends when the
charge of C1 no longer gives Q1 the base current for its load.
    Q1: base B1, load R1;  C1 with R4: collector of Q2 - B1
  The current gain is an assumption, so this length is only an estimate.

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
BK12_LAST_MV = 4_900


@dataclass(frozen=True)
class Parts:
    supply: float = 5.6
    r_in: float = 10e3       # R1 and R8 of the spot module
    r_vbase: float = 270e3   # R6 of the spot module
    c5: float = 0.01e-6
    gain: float = 100.0      # current gain of a saturated transistor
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
        return self.delay(self.r_in, 100e3, 1500e-12, control)

    def vertical(self, control: float) -> float:
        return self.delay(self.r_in, self.r_vbase, 0.15e-6, control)

    def size(self, r: float, cap: float, beside: float = 0.0, source: float | None = None) -> float:
        """Length of a size pulse; `beside` is a capacitor from B2 to a
        steady node, which takes a share of the step. `source` is the voltage
        behind `r`, the supply unless given."""
        source = self.supply if source is None else source
        step = (self.supply - self.saturation) * cap / (cap + beside)
        tau = r * self.resistors * (cap + beside) * self.capacitors
        return tau * log((source - self.junction + step) / (source - self.junction))

    def width(self, r: float) -> float:
        return self.size(r, 120e-12)

    def height(self, r: float) -> float:
        return self.size(r, 0.1e-6, self.c5)

    def bk12_ball(self, rifle: bool) -> tuple[float, float]:
        """Width and height of the BK12 ball, trimmers centred."""
        r7, r57, r5, r58, r6, r4 = 12e3, 18e3, 4.7e3, 2.2e3, 25e3, 7.5e3

        def nodes(n: float) -> tuple[float, float]:
            """W and H for a voltage at N, with the bases one junction up."""
            w = (self.supply / r7 + n / r57 + self.junction / r6) / (1 / r7 + 1 / r57 + 1 / r6)
            h = (self.supply / r5 + n / r58 + self.junction / r4) / (1 / r5 + 1 / r58 + 1 / r4)
            return w, h

        n = self.saturation
        if not rifle:
            # C21 settles where no current flows into N. The balance is
            # linear in N.
            def inflow(at: float) -> float:
                w, h = nodes(at)
                return (w - at) / r57 + (h - at) / r58
            n = inflow(0.0) / (inflow(0.0) - inflow(1.0))
        w = (self.supply / r7 + n / r57) / (1 / r7 + 1 / r57)
        h = (self.supply / r5 + n / r58) / (1 / r5 + 1 / r58)
        return (
            self.size(beside(r7, r57) + r6, 120e-12, source=w),
            self.size(beside(r5, r58) + r4, 0.1e-6, self.c5, source=h),
        )

    def oscillator_pulse(self, r1: float, r4: float, cap: float) -> float:
        """Estimated length of a sync pulse."""
        start = (self.supply - self.saturation - self.junction) / r4
        end = (self.supply - self.saturation) / r1 / self.gain
        return r4 * self.resistors * cap * self.capacitors * log(start / end)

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

    def control_for(self, curve, seconds: float) -> float:
        """Control voltage that gives a delay, by bisection."""
        low, high = 0.0, self.supply
        for _ in range(60):
            middle = (low + high) / 2
            low, high = (middle, high) if curve(middle) > seconds else (low, middle)
        return low

    def load(self, r_in: float, cap: float, sync: float, period: float) -> float:
        """Resistance the control node sees toward `driven`."""
        return period / (cap + sync / r_in)

    def h_load(self) -> float:
        return self.load(self.r_in, 1500e-12, self.h_sync(), LINE)

    def v_load(self) -> float:
        return self.load(self.r_in, 0.15e-6, self.v_sync(), FIELD)


def beside(a: float, b: float) -> float:
    return a * b / (a + b)


@dataclass(frozen=True)
class Bk12(Parts):
    supply: float = 6.2
    r_in: float = 4.7e3
    r_vbase: float = 300e3
    c5: float = 0.0

    def h_sync(self) -> float:
        # The same module as BLAK run 2, 703491-3. Every current in it
        # scales with the supply, so its pulse keeps its length.
        return replace(NOMINAL, resistors=self.resistors, capacitors=self.capacitors).h_sync()

    def v_sync(self) -> float:
        return self.oscillator_pulse(1.0e3, 470.0, 0.1e-6)


def run_1_h_sync(p: Parts) -> float:
    """Module 703491 of run 1 has R4 1.5 kΩ."""
    return p.oscillator_pulse(1e3, 1.5e3, 470e-12)


NOMINAL = Parts()
BK12 = Bk12()
# Trimmers at the middle of their travel: 27k + 50k/2 and 10k + 15k/2.
WIDTH_OHMS = 27e3 + 25e3
HEIGHT_OHMS = 10e3 + 7.5e3


def ticks(seconds: float) -> int:
    return round(seconds * TICKS_PER_SECOND)


def curves(p: Parts, last_mv: int, r1: str, r6: str) -> list[str]:
    out = []
    count = last_mv // STEP_MV + 1
    for name, doc, curve in (
        ("HORIZONTAL_DELAY", f"D1, R1 {r1}, C1 1500 pF, R2 100 kΩ, Q1", p.horizontal),
        ("VERTICAL_DELAY", f"D2, R8 {r1}, C3 0.15 µF, R6 {r6}, Q3", p.vertical),
    ):
        values = [ticks(curve(mv / 1000)) for mv in range(0, last_mv + 1, STEP_MV)]
        out += [
            "",
            f"/// Delay after the end of the sync pulse: {doc}.",
            "/// Zero or less: the stage makes no pulse.",
            "#[rustfmt::skip]",
            f"pub const {name}: [i32; {count}] = [",
        ]
        for i in range(0, count, 8):
            out.append("    " + ", ".join(number(v) for v in values[i:i + 8]) + ",")
        out.append("];")
    return out


def number(value: int) -> str:
    return f"{value:_}" if abs(value) > 9999 else str(value)


def constants(rows: list[tuple[str, str, str, int]]) -> list[str]:
    out = []
    for name, kind, doc, value in rows:
        out += ["", f"/// {doc}.", f"pub const {name}: {kind} = {number(value)};"]
    return out


def load_rows(p: Parts) -> list[tuple[str, str, str, int]]:
    return [
        ("LOAD_MV", "u16", "Voltage the inputs of a module pull their control nodes to, in millivolts", round(p.driven * 1000)),
        ("HORIZONTAL_LOAD_OHMS", "u32", "Resistance of that pull on HORIZ IN", round(p.h_load() / 100) * 100),
        ("VERTICAL_LOAD_OHMS", "u32", "Resistance of that pull on VERT IN", round(p.v_load() / 100) * 100),
    ]


def bk12_controls() -> dict[str, int]:
    """Control voltages of BK12, in millivolts, rounded to ten."""
    old, new = NOMINAL, BK12
    # The knobs span the same places in the picture as on BLAK.
    volts = {
        "left": new.control_for(new.horizontal, old.horizontal(3.6)),
        "right": new.control_for(new.horizontal, old.horizontal(1.8)),
        "top": new.control_for(new.vertical, old.vertical(4.0)),
        "bottom": new.control_for(new.vertical, old.vertical(2.0)),
    }
    # ENGLISH: 100 kΩ between 10 kΩ and 10 kΩ reads 1.0 to 4.8 V on BLAK, so
    # the diodes and the flip-flop take 0.62 V below and 0.42 V above. BK12
    # has 4.7 kΩ at the low end.
    slope = (4.8 - 1.0) / 100
    below, above = 1.0 - 10 * slope, old.supply - (4.8 + 10 * slope)
    slope = (new.supply - below - above) / 114.7
    volts["english_low"] = below + 4.7 * slope
    volts["english_high"] = new.supply - above - 10 * slope
    # VERT IN of the wall: R19 to ground against the load of the module.
    volts["wall"] = new.driven * 150e3 / (150e3 + new.v_load())
    return {name: round(v * 100) * 10 for name, v in volts.items()}


def render() -> str:
    p = NOMINAL
    out = [
        "// SPDX-License-Identifier: MPL-2.0",
        "//! Timing derived from the printed parts of the boards: BLAK run 2, what",
        "//! run 1 changes, and BK12 in [`bk12`].",
        "//!",
        "//! Generated by `tools/odyssey_derive.py`, which holds the netlists and the",
        "//! formulas. Do not edit. Lengths are in reference ticks.",
        "",
        "/// Step of the delay tables, in millivolts of control voltage. The first",
        "/// entry is for 0 V.",
        f"pub const STEP_MV: u16 = {STEP_MV};",
    ]
    out += curves(p, LAST_MV, "10 kΩ", "270 kΩ")
    out += constants([
        ("H_SYNC", "u64", "Horizontal sync: 0.3 V printed as the mean of a 4.85 V pulse", ticks(p.h_sync())),
        ("RUN_1_H_SYNC", "u64", "Horizontal sync of run 1, R4 1.5 kΩ: an estimate with a current gain of 100", ticks(run_1_h_sync(p))),
        ("V_SYNC", "u64", "Vertical sync: 0.1 V printed as the mean of a 4.85 V pulse", ticks(p.v_sync())),
        ("WIDTH", "u64", "Spot width: C2 120 pF, 27 kΩ and half of a 50 kΩ trimmer", ticks(p.width(WIDTH_OHMS))),
        ("HEIGHT", "u64", "Spot height: C4 0.1 µF, C5 0.01 µF, 10 kΩ and half of a 15 kΩ trimmer", ticks(p.height(HEIGHT_OHMS))),
        ("WALL_THIN_WIDTH", "u64", "Wall width with R20 820 kΩ beside the width resistors (card pin 16)", ticks(p.width(beside(WIDTH_OHMS, 820e3)))),
        ("WALL_SHORT_HEIGHT", "u64", "Wall height with R21 120 kΩ (card pin 10)", ticks(p.height(120e3))),
        *load_rows(p),
    ])
    p = BK12
    ball, target = p.bk12_ball(False), p.bk12_ball(True)
    mv = bk12_controls()
    inner = ["//! BK12, supply 6.2 V."]
    inner += curves(p, BK12_LAST_MV, "4.7 kΩ", "300 kΩ")
    inner += constants([
        ("V_SYNC", "u64", "Vertical sync, module 703492-5: an estimate with a current gain of 100", ticks(p.v_sync())),
        ("PLAYER_1_WIDTH", "u64", "Width of player 1: 15 kΩ and half of a 50 kΩ trimmer", ticks(p.width(15e3 + 25e3))),
        ("PLAYER_2_WIDTH", "u64", "Width of player 2: 22 kΩ and half of the trimmer, with R62 220 kΩ beside", ticks(p.width(beside(22e3 + 25e3, 220e3)))),
        ("PLAYER_HEIGHT", "u64", "Height of both players: 10 kΩ and half of a 15 kΩ trimmer, no C5", ticks(p.height(HEIGHT_OHMS))),
        ("BALL_WIDTH", "u64", "Width of the ball: R7 12 kΩ, R57 18 kΩ, half of R6", ticks(ball[0])),
        ("BALL_HEIGHT", "u64", "Height of the ball: R5 4.7 kΩ, R58 2.2 kΩ, half of R4", ticks(ball[1])),
        ("TARGET_WIDTH", "u64", "Width of the ball with a rifle card, Q3 on", ticks(target[0])),
        ("TARGET_HEIGHT", "u64", "Height of the ball with a rifle card, Q3 on", ticks(target[1])),
        ("WALL_WIDTH", "u64", "Wall width: R18 15 kΩ and half of a 50 kΩ trimmer", ticks(p.width(40e3))),
        ("WALL_THIN_WIDTH", "u64", "Wall width with R20 270 kΩ beside (card pin 16)", ticks(p.width(beside(40e3, 270e3)))),
        ("WALL_SHORT_HEIGHT", "u64", "Wall height with R21 120 kΩ (card pin 10)", ticks(p.height(120e3))),
        *load_rows(p),
        ("LEFT_MV", "u16", "HORIZ IN with the delay that 3.6 V gives on BLAK, in millivolts", mv["left"]),
        ("RIGHT_MV", "u16", "HORIZ IN with the delay that 1.8 V gives on BLAK", mv["right"]),
        ("TOP_MV", "u16", "VERT IN with the delay that 4 V gives on BLAK", mv["top"]),
        ("BOTTOM_MV", "u16", "VERT IN with the delay that 2 V gives on BLAK", mv["bottom"]),
        ("ENGLISH_LOW_MV", "u16", "Low end of the ENGLISH control", mv["english_low"]),
        ("ENGLISH_HIGH_MV", "u16", "High end of the ENGLISH control", mv["english_high"]),
        ("WALL_VERTICAL_MV", "u16", "VERT IN of the wall: R19 150 kΩ to ground against the load", mv["wall"]),
    ])
    out += ["", "pub mod bk12 {"] + ["    " + line if line else "" for line in inner] + ["}"]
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
        ("run 1 h sync, gain 50, us", 1e6, lambda p: run_1_h_sync(replace(p, gain=50.0))),
        ("run 1 h sync, gain 200, us", 1e6, lambda p: run_1_h_sync(replace(p, gain=200.0))),
        ("BK12 v sync, gain 50, ms", 1e3, lambda p: replace(BK12, gain=50.0, capacitors=p.capacitors, resistors=p.resistors).v_sync()),
        ("BK12 v sync, gain 200, ms", 1e3, lambda p: replace(BK12, gain=200.0, capacitors=p.capacitors, resistors=p.resistors).v_sync()),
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
