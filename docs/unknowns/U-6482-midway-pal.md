---
system: arcade
component: "Y and T protection PALs"
question: "What output sequences and fuse equations hold for each hardware revision?"
impact: high
filed_from: "[Midway MK hardware study](../research/midway-mk/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6482 — Y and T protection PALs

## Question

What output sequences and fuse equations hold for each hardware revision?

## Why it matters

MK1 software clocks a board-specific sequence during initialization.

## What the references say

Midway MK hardware study, lines 201–203,291–295 (single-source). The protocol and lengths are known. The study establishes no independent hardware capture of the MK1 response words.

## How it could be settled

Record all falling-edge responses on Y and all six-bit starting positions on T, including wrap.

## Current implementation choice

Accept the 23 Y output words or 56 T codes as immutable board inputs, include them in state identity and implement the clock and alignment logic. Use the documented sparse latch decode for DCS T.
