---
system: pce
component: "VDC horizontal and raster phase"
question: "What are the exact latch and IRQ phases at each dot speed, including tiny HDW, omitted HDE and internal sync?"
impact: high
impact_note: "line splits and raster IRQ placement."
---
# U-1625 — VDC horizontal and raster phase

## Question

What are the exact latch and IRQ phases at each dot speed, including tiny HDW,
omitted HDE and internal sync?

## Why it matters

Raster splits can move by a dot or a line. IRQ timing also governs when an
interrupt handler can still change BXR or BYR.

## What the references say

The Hudson manual gives horizontal character lengths and the RCR $40 origin
(official). Mesen2 gives separate BYR/BXR/HDS events and a raster advance
approximately 14 dots ahead of display end, with a master-tick adjustment and a
line-wrap fallback (single-source). Geargrafx has similar scheduled events with
different short-HDW and non-VDW behavior (single-source). The manual describes the
sync direction, DISP mux and DRAM refresh pins, while the PCE reference uses
external sync and SRAM. [HuC6270 spec, References][HuC6270 spec]

## How it could be settled

Sweep BXR, BYR, CR and RCR stores across HDS while logging IRQ1, the VCE clock,
sync and pixel bus. Use optically distinct first/last pixels and repeat with short
HDW and all three dividers. Characterize output-mode or DRAM behavior on an
appropriate VDC board separately.

## Current implementation choice

Use the PCE timing and quirks 2–4 and 8 in the [HuC6270 spec]. Scope physical
internal sync and DRAM pin behavior to a board that needs it.

[HuC6270 spec]: ../../crates/top-huc6270/src/lib.rs
