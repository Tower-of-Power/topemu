---
system: arcade
component: "Atomiswave expansion ID and control reports"
question: "How do extension ID lines, analogue axes, optical pulses and relative motion select and update the extra ports?"
impact: high
filed_from: "[Sammy Atomiswave hardware research](../research/atomiswave/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5922 — Expansion ID and control reports

## Question

How do extension ID lines, analogue axes, optical pulses and relative motion
select and update the extra ports?

## Why it matters

A plausible digital panel can coexist with completely missing steering or gun
coordinates.

## What the references say

M 398–416,458–492,760–819 and F8, F12 disagree on wheel port assignment and ID
readback. The gun sub-board inventory gives connectors only.

See the [source key](../research/atomiswave/README.md#9-references).
M, C, G, F and W are `single-source` where cited.

## How it could be settled

Compare empty, four-player, wheel, gun and trackball modules under identical
polls. Record ID levels, all axis bytes, optical edge relative to sync and the
next two reports after a single movement.

## Current implementation choice

No driver yet. Use F12 topology for planning. Keep per-module calibration, reported ID and
output wiring independent and mark each combination unverified.
