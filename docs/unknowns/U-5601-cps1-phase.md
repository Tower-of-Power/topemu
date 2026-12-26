---
system: arcade / cps_changer
component: "CPS-1 Raster timing"
question: "When do IRQ, OBJ capture and palette writes take effect against CPU cycles?"
impact: high
impact_note: "One-frame errors and mid-display effects"
filed_from: "[CPS-1 research](../research/cps1/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5601 — CPS-1 Raster timing

## Question

When do IRQ, OBJ capture and palette writes take effect against CPU cycles?

## Why it matters

A late OBJ capture shifts a whole frame. Palette changes can move to the wrong scanline.

## What the references say

See the [CPS-1 source key](../research/cps1/README.md#references).
Section 2, [D 11–14, 345–420, 3941–3961] and [V 2142–2151, 3117–3124] (single-source), give
nominal clocks, line 240 and a write-triggered palette copy. They leave the oscillator fitted
to each revision, sub-line phase, arbitration and transfer duration unsettled.

## How it could be settled

Record board markings and probe CPU clock, sync, interrupt pins, acknowledge, RAM strobes and
palette writes. Sweep a colour and OBJ change across the last visible line on both clock
variants.

## Current implementation choice

No driver yet. Use the reference edges as provisional tests. Do not assign a measured bus stall
or raster IRQ to all sets.
