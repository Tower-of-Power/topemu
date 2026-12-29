---
system: arcade
component: "System C/C2 clocks and interrupt routing"
question: "What are the measured clock dividers and VDP/YM3438 interrupt acknowledgement rules on System C and C2 boards?"
impact: high
impact_note: "VDP V-INT/H-INT timing and 68000 interrupt latency"
filed_from: "[Sega Mega Drive-based arcade boards hardware research](../research/md-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6080 — System C/C2 clock dividers and VDP/YM3438 interrupt wiring

## Question

What exact clock dividers drive the MC68000, `315-5296`, YM3438, and `315-5313` from `XL2` (`53.693175 MHz`, or `52.867 MHz` on Print Club), and how are the VDP Z80-INT, V-INT, H-INT, IE2/IPL0, and YM3438 `/IRQ` lines wired and acknowledged on System C and System C2 PCBs?

## Why it matters

System C/C2 clocks the MC68000 faster than a retail Mega Drive (`XL2 / 6` instead of `XL2 / 7`) and wires VDP vertical blanking to IPL6 through the VDP's Z80-INT output rather than its normal 68000 V-INT pin. Wrong dividers or IACK clear behavior alter raster-split stability, sound timer pacing (IPL2), and frame-lock polling.

## What the references say

MAME `segac2.cpp` (`7713cf7196a5f412c206117ce2c0d01320e5379f`, lines 1882–1995, 2029, `single-source`) clocks the 68000 at `XL2 / 6`, YM3438 at `XL2 / 7`, marks the `315-5296` `XL2 / 6` divider as guessed, routes VDP `snd_irq` (Z80-INT) to 68000 IPL6 with `HOLD_LINE`, leaves the normal V-INT callback empty, routes H-INT to IPL4 with `irq_ack()` on IACK vector 28, routes YM3438 `/IRQ` to IPL2, and notes unresolved `TODO`s on IPL0/IE2 and vector 30 VDP acknowledgement. No PCB schematic or logic-analyzer capture was reviewed to confirm these points.

## How it could be settled

Probe `XL2`, 68000 `CLK`, `315-5296` `CLK`, YM3438 `ΦM`, and `/IPL2–/IPL0` + `/VPA` on real System C (`171-5880B`), System C2 (`171-5992A`), and Print Club PCBs with a logic analyzer while triggering V-INT, H-INT, IE2, and YM3438 Timer A/B overflows.

## Current implementation choice

No driver yet. Adopt `XL2 / 6` for 68000, `XL2 / 7` for YM3438, `XL2` for `315-5313`, Z80-INT → IPL6, H-INT → IPL4 (ack on vector 28), and YM3438 → IPL2 as provisional baseline until measured.
