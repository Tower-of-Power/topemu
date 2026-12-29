---
system: arcade
component: "Super Famicom Box HD64180 clock"
question: "Is the Super Famicom Box HD64180RF6X clocked from a 9.216 MHz crystal (PHI 4.608 MHz) or 12 MHz?"
impact: high
impact_note: "Changes timer0/timer1, ASCI baud rate, CSI/O OSD transfer speed and pay-per-play timing by ~30%."
filed_from: "[SNES arcade hardware study](../research/snes-arcade/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6200 — Super Famicom Box HD64180 clock

## Question

What input crystal drives the Hitachi `HD64180RF6X` supervisor CPU on
`MAIN 0871-100A`: `9.216 MHz` (`PHI = 4.608 MHz`), or `12.000 MHz`
(`PHI = 6.000 MHz`)?

## Why it matters

`timer1` reload `3840` at `PHI/20` equals exactly `60.0 Hz` only when
`PHI = 4.608 MHz` (`9.216 MHz / 2`), and `CSI/O`/`ASCI` prescalers yield exact
standard rates (`230.4 kbit/s` and `28.8 kbit/s`). A `12 MHz` clock breaks
both timer cadence and serial timing.

## What the references say

- `single-source` (`fullsnes.htm:24344–24369,24976–24978`): PCB component list
  records oscillator `X3` stamped `D921B4` (`9.216 MHz`) driving `IC30`
  (`HD64180RF6X`), yielding `PHI = 4.608 MHz`, `timer0 = 1772.3 Hz`,
  `timer1 = 60.0 Hz`, `ASCI = 28.8 kbit/s`, `CSI/O = 230.4 kbit/s`.
- `single-source` (MAME `sfcbox.cpp:477`): configures `Z80180` at
  `XTAL(12'000'000)` with no PCB crystal entry in its header.

## How it could be settled

Inspect oscillator `X3` and measure `PHI` (pin `E`/clock out) on a real
`MAIN 0871-100A` board with an oscilloscope or frequency counter.

## Current implementation choice

No SFC Box driver yet. Adopt `9.216 MHz` (`PHI = 4.608 MHz`) provisionally per
the PCB marking and exact `60.0 Hz` `timer1` match, and confirm on hardware.
