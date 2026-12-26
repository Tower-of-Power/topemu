---
system: arcade
component: "CPS-3 PCM voice control"
question: "What distinguishes the two end fields and what happens on live updates, invalid loops or a natural stop?"
impact: medium
impact_note: "Release tails, retriggering and polling can disagree even with correct pitch."
filed_from: "[CPS-3 research](../research/cps3/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5701 — CPS-3 PCM voice control

## Question

What distinguishes the two end fields and what happens on live updates, invalid loops or a natural stop?

## Why it matters

Release tails, retriggering and polling can disagree even with correct pitch.

## What the references say

See the [CPS-3 source key](../research/cps3/README.md#references).
[A 64–120, 137–185] (single-source) observes equal end fields and a boot write outside the gate register. It keeps the gate set at a natural end.

## How it could be settled

Use an asymmetric ramp, unequal ends, sub-unit and multi-byte steps, loop overshoot and repeated gate writes. Correlate output and readback with writes to previously unused fields.

## Current implementation choice

No driver yet. Use +14 for provisional exclusive end. Preserve +18, the gate and fractional position separately.
