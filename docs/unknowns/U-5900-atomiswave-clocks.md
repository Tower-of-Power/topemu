---
system: arcade
component: "Atomiswave clock generator ratios"
question: "What core and pixel rates does each motherboard derive from 13.5 MHz?"
impact: medium
filed_from: "[Sammy Atomiswave hardware research](../research/atomiswave/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5900 — Clock generator ratios

## Question

What core and pixel rates does each motherboard derive from 13.5 MHz?

## Why it matters

Timer readings drift against blanking and the sound clock even when the memory
map agrees.

## What the references say

M 22–82 identifies W129AG on Sammy. F7 assumes 200 MHz. The DC measurements in
ADR-0060 §2 apply to another board.

See the [source key](../research/atomiswave/README.md#9-references).
M, C, G, F and W are `single-source` where cited.

## How it could be settled

Count bus and video edges against audio over many fields on both revisions.
Cross-check TMU deltas with refresh and DMA idle.

## Current implementation choice

No driver yet. Use nominal 200/100/50 MHz and independent 27 MHz video until measured.
