---
system: arcade
component: "Killer Instinct Raster and display-page sampling"
question: "What are the measured pixel and blanking periods, SRAM fetch lead and page-select sampling edge?"
impact: high
filed_from: "[Killer Instinct hardware study](../research/killer-instinct/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6320 — Raster and display-page sampling

## Question

What are the measured pixel and blanking periods, SRAM fetch lead and page-select
sampling edge?

## Why it matters

A frame snapshot can pass a static test while losing split frames and changing IRQ
ordering.

## What the references say

K 142–143,348–350,360–381,465–472,710–716 (single-source) reports two sync
measurements and a different computed refresh. Pointer updates and frame drawing do
not identify a physical latch.

See the [source key](../research/killer-instinct/README.md#references).

## How it could be settled

Fill both pages with diagnostic stripes. Sweep the switch by one dot across a line
and across blanking. Compare RGB, SRAM enables, sync and CPU interrupt on each board.
Repeat with an uncached pixel store near the fetch.

## Current implementation choice

No driver yet. Use the rational raster and instantaneous page selection at each
modeled fetch as a provisional experiment. Preserve the beam and partially scanned
image. Keep the edge rule revisable.
