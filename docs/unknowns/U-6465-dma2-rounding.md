---
system: arcade
component: "DMA2 fractional steps"
question: "Where is the sampling origin relative to pre-skip and the two clip edges?"
impact: medium
filed_from: "[Midway MK hardware study](../research/midway-mk/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6465 — DMA2 fractional steps

## Question

Where is the sampling origin relative to pre-skip and the two clip edges?

## Why it matters

Odd widths and nonintegral steps may add or remove a boundary pixel.

## What the references say

Midway MK hardware study, lines 271–289 (single-source). The steps are unsigned 8.8 values. Rounding at clipped edges remains uncertain.

## How it could be settled

Read back a numbered ramp at fractional steps in both directions.

## Current implementation choice

Start phase at zero. Emit while phase is below the source extent, floor the source coordinate, then apply inclusive destination clips.
