---
system: arcade
component: "CPS-3 PPU transfers and IRQs"
question: "When do list, character and palette transfers take effect and which interrupts can coincide with VBlank?"
impact: high
impact_note: "Polling loops, raster changes and one-frame list latency depend on these edges."
filed_from: "[CPS-3 research](../research/cps3/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5691 — CPS-3 PPU transfers and IRQs

## Question

When do list, character and palette transfers take effect and which interrupts can coincide with VBlank?

## Why it matters

Polling loops, raster changes and one-frame list latency depend on these edges.

## What the references say

See the [CPS-3 source key](../research/cps3/README.md#references).
[D 22–23, 481–483, 529–537, 1384–1406, 1832–1834, 2060–2062, 2159–2163, 2248–2264] (single-source) uses fixed delays and one completion source for two engines. Clear ports exist for two further levels.

## How it could be settled

Sweep list writes and transfer sizes across blanking. Compare busy bits,
RAM strobes, IRL and acknowledges for single and simultaneous operations.
Look for an independent line compare and trace initial writes to +84 and
+8E against transfer enable and interrupt changes.

## Current implementation choice

No driver yet. Retain separate requests and busy flags. Treat the observed model edges as comparison points only.
