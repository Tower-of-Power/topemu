---
system: arcade
component: "CPS-2 Raster and latch timing"
question: "When do line counter writes, palette transfers, OBJ capture and priority changes reach the display?"
impact: high
impact_note: "Mid-frame effects and one-frame errors"
filed_from: "[CPS-2 research](../research/cps2/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5650 — CPS-2 Raster and latch timing

## Question

When do line counter writes, palette transfers, OBJ capture and priority changes reach the
display?

## Why it matters

A one-line error shifts a split. A late capture can shift a moving object by a frame.

## What the references say

See the [CPS-2 source key](../research/cps2/README.md#references).
[C 370–415] and [V 2141–2151, 2187–2228] model a delayed interrupt and immediate palette
copy. [D 1107–1125, 1839–1843] samples priority at blank and screen updates. [M 54–63]
latches it at blank. These are divergent single-source choices.

## How it could be settled

Sweep a counter reload and contrasting palette, threshold and bank writes by one CPU cycle
across the comparison dot and line 240. Capture sync, interrupt, acknowledge and first
changed pixel. Repeat with both counters matching.

## Current implementation choice

Proposed for the first driver. Use §2's counter model and §6's display snapshot. Use
immediate palette copy and resample thresholds at display updates as provisional MAME
comparisons. Preserve pending edges across state restore.
