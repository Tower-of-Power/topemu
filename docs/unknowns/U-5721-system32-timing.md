---
system: arcade
component: "System 32 Main bus timing and interrupts"
question: "Which interrupt mapping, timer readback, bus stalls and raster edges occur on each processor?"
impact: high
impact_note: "A shifted vector or lost request can prevent boot. Raster effects depend on the same clock relationships."
filed_from: "[System 32 research](../research/system32/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5721 — System 32 Main bus timing and interrupts

## Question

Which interrupt mapping, timer readback, bus stalls and raster edges occur on each
processor?

## Why it matters

A shifted vector or lost request can prevent boot. Raster effects depend on the same clock
relationships.

## What the references say

See the [source key](../research/system32/README.md#references).
Documented (single-source). [D 664–779] selects sources by slot. [D2 663–812] selects
vectors by source and leaves byte 05 and timer reads unresolved. [C2 614–630] estimates
instruction cost. [D 2270–2274, 2596–2606] sets a nominal refresh.

## How it could be settled

Give each source a unique vector outside 0..4. Overlap masked requests, change vectors
before acknowledge, sweep split and zero timer writes and log reads. Probe CPU strobes,
waits, sync, IRQ and acknowledge in both widths.

## Current implementation choice

No driver yet. Use the newer source-indexed controller and rational 60 Hz raster. Keep
countdown reads at FF for comparison and distinguish model deadlines from measured
execution time.
