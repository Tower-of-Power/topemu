---
system: jag
component: "Firmware handoff"
question: "Does any cartridge depend on the video registers that differ between the two retail ROMs at handoff: `VI`, `VDE` and PAL `HEQ`?"
impact: low
impact_note: "both sets of values are stock, so an open ROM can use either"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3808 — Video and interrupt registers at handoff

- System — `jaguar`
- Impact — low
- Source and contract — [Tom video specification](../../crates/top-tom/src/op.rs), [design note](../research/jag-open-firmware.md), #791, M-JAG epic #523

## Question

Does any cartridge depend on the video registers that differ between the two retail ROMs at handoff: `VI`, `VDE` and PAL `HEQ`?

The first question filed here, which values the ROMs leave, is answered.

## Why it matters

Registers that a cartridge does not write keep the firmware's values. The Object Processor also follows any list address that is still set.

## What the references say

The [hand-over specification](../specs/jag/cartridge-handoff.md) lists every register for both ROMs and both regions, observed in an emulator; a second emulator gives the same values for Series K in NTSC. `VMODE` is `$06C1`, the object list holds only a STOP object, and all `INT1` enables are off. Atari's Technical Reference Manual V10, p. 4, promises the running display and the STOP list (official).

`VI` matters: a cartridge that enables the video interrupt without writing `VI` needs a line that occurs (single-source, Virtual Jaguar `src/core/jaguar.c`, the `VI` comment in the start without a console ROM).

## How it could be settled

Run a cartridge library with each ROM's values under the open ROM and compare the start.

## Current implementation choice

None. Stock firmware decides. The open ROM leaves the stock values.
