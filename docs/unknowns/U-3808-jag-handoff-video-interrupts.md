---
system: jag
component: "Firmware handoff"
question: "Which `VMODE`, raster, `OLP`, `VI`, `INT1` and `INT2` state does a retail boot ROM leave for a cartridge, in NTSC and PAL?"
impact: medium
impact_note: "a cartridge that sets only some registers would show a blank or misplaced picture"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3808 — Video and interrupt registers at handoff

- System — `jaguar`
- Impact — medium
- Source and contract — [Tom video specification](../../crates/top-tom/src/op.rs), [design note](../research/jag-open-firmware.md), #791, M-JAG epic #523

## Question

Which `VMODE`, raster, `OLP`, `VI`, `INT1` and `INT2` state does a retail boot ROM leave for a cartridge, in NTSC and PAL?

## Why it matters

Registers that a cartridge does not write keep the firmware's values. The Object Processor also follows any list address that is still set.

## What the references say

Note 9 gives reference startup values for `HP` and `VP` in each region. It gives none for the sync, blanking and display windows or for `VMODE`. The object list in use at handoff is not described.

## How it could be settled

Read the registers at the first cartridge instruction of a stock boot in each region. Compare Series K with Model M.

## Current implementation choice

None. Stock firmware decides. The open ROM design uses the reference raster and a list with only a STOP object.
