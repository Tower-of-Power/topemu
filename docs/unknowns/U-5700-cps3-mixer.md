---
system: arcade
component: "CPS-3 PCM clock and mixer"
question: "Which divider, fetch order, gain law, speaker routes and saturation limits apply to the SSU?"
impact: high
impact_note: "A wrong divider accumulates drift. Wrong lane order or gain changes every sample."
filed_from: "[CPS-3 research](../research/cps3/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5700 — CPS-3 PCM clock and mixer

## Question

Which divider, fetch order, gain law, speaker routes and saturation limits apply to the SSU?

## Why it matters

A wrong divider accumulates drift. Wrong lane order or gain changes every sample.

## What the references say

See the [CPS-3 source key](../research/cps3/README.md#references).
[D 285–286] reports a measured DAC input. [D 345–346, 885, 2350–2379, 2507–2512] and [A 39–46, 90–128] (single-source) model a divider and reverse the stream routing.

## How it could be settled

Measure DAC frame sync against H sync. Play distinct signed ramps on one side at a time, then sum sixteen voices. Compare pins, RCA and JAMMA while the PPU also reads flash.

## Current implementation choice

No driver yet. Retain exact nominal phase and separate signed sums. Keep output calibration provisional.
