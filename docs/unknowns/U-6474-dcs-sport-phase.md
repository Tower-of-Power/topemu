---
system: arcade
component: "Midway DCS SPORT1"
question: "When do the first DAC word, autobuffer wrap and interrupt occur relative to TX1?"
impact: medium
filed_from: "[Midway MK study](../research/midway-mk/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6474 — DCS serial word phase

## Question

Which frame consumes the seed TX1 word and when does the DSP observe
wrap relative to the final DAC bit?

## Why it matters

The interrupt tells firmware when to refill a buffer. An early or late
interrupt can change a sample at each boundary.

## What the references say

The Midway MK study §4.4 and [U-6331](U-6331-ki-sport.md) give the
divider and wrap mechanism (single-source, D 1960–2094). The batch
boundaries of that implementation do not measure serial pin timing.

## How it could be settled

Run a distinguishable seed followed by a ramp on both board revisions.
Capture frame sync, data, SCLK and an output flag set by the handler.

## Current implementation choice

Complete the TX1 seed after one serial word, fetch its successor at that
edge and request IRQ1 on the fetch that wraps the index. Keep fractional
word progress across snapshots. External DCS timing uses 320 DSP cycles.
