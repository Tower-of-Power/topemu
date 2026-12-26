---
system: arcade
component: "CPS-2 Bus timing"
question: "Which clock edges release DTACK for each target, and how do refresh and sound bus grants affect them?"
impact: high
impact_note: "CPU throughput and raster alignment"
filed_from: "[CPS-2 research](../research/cps2/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5640 — CPS-2 Bus timing

## Question

Which clock edges release DTACK for each target, and how do refresh and sound bus grants
affect them?

## Why it matters

The nominal 68000 clock alone cannot predict polling loops or writes near a raster split in
`ssf2`.

## What the references say

See the [CPS-2 source key](../research/cps2/README.md#references).
[D 129–144, 10953–10968] reports board clocks but substitutes global slowdown for wait
states. [H 39–47] gives raster totals inconsistent with the horizontal frequency printed in
[D]. [B sheet 5] and its interpretation [W 4–34] describe external acknowledge sequencing.
[J 350–401] also waits for sound bus grant. These are single-source models of timing.

## How it could be settled

Capture CPU clock, both syncs, address strobes, DTACK, refresh and sound request/grant on a
named A-board. Repeat isolated and back-to-back reads and writes to each window in active
display and blank. Record edge counts by phase.

## Current implementation choice

Proposed for the first driver. Use the nominal grid and per-cycle waits. Test the [W]
handshake separately from grants. Assume no additional unmeasured delay and keep reference
speed scaling out of the oscillator.
