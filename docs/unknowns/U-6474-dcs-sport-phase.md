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

The ADSP-2100 Family User's Manual (3rd ed., 1995) §5.11 and §5.13.4
settles the request: it falls due on the falling SCLK edge inside the
second bit, and the wrap interrupt comes with the fetch of the last word.
The Midway MK study §4.4 and [U-6331](U-6331-ki-sport.md) give the
divider (single-source, D 1960–2094). None of them ties the first frame
to the write of TX1 on these boards. §5.13.2 and §5.13.3 give up to a few
SCLK cycles for the port enable and the TX write to synchronise.

## How it could be settled

Run a distinguishable seed followed by a ramp on both board revisions.
Capture frame sync, data, SCLK and an output flag set by the handler.

## Current implementation choice

Start the TX1 seed on the write, without the synchroniser. Fetch its
successor one and a half bits later and request IRQ1 on the fetch that
wraps the index. Keep fractional word progress across snapshots. A divider
write inside a word moves the later bit positions at once, so `sport_tx_bit`
can skip edges of that word. `sport_tx` still delivers it whole. External
DCS timing uses 320 DSP cycles.
