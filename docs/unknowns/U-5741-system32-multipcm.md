---
system: arcade
component: "System 32 MultiPCM bus and voices"
question: "Which bank strobes affect active voices and what happens on reserved selectors, flags and envelope boundaries?"
impact: high
impact_note: "A wrong page or sample boundary changes playback for an entire cabinet."
filed_from: "[System 32 research](../research/system32/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5741 — System 32 MultiPCM bus and voices

## Question

Which bank strobes affect active voices and what happens on reserved selectors, flags and
envelope boundaries?

## Why it matters

A wrong page or sample boundary changes playback for an entire cabinet.

## What the references say

See the [source key](../research/system32/README.md#references).
Documented (single-source). [D 989–1000, 1249–1254, 5874–5882] and [D2 1254–1272,
5963–5969] map a special write in memory while retaining I/O banking. [M 20–35, 41–173] and
[P 53–77, 548–631] leave unused flags, holes and precise interpolation timing unmeasured.

## How it could be settled

Use distinct synthetic samples in each page. Vary memory and I/O writes independently
during a sustained note and loop. Capture address pins and stereo output for reserved
voices, key edges, pitch and level ramps.

## Current implementation choice

The [shared chip](../../crates/top-multipcm/src/lib.rs) resolves each 22-bit fetch through
the board, ignores writes through slot holes and keeps invalid loops silent. It uses
the provisional extended register map in [U-5792](U-5792-model1-multipcm.md).
Board page strobes and the precise rate curves still need measurement.
