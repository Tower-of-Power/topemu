---
system: arcade / cps_changer
component: "CPS-1 OBJ and stars"
question: "How do expanded objects and colliding stars compete for display?"
impact: medium
impact_note: "Busy scenes, clipping and twinkle"
filed_from: "[CPS-1 research](../research/cps1/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5611 — CPS-1 OBJ and stars

## Question

How do expanded objects and colliding stars compete for display?

## Why it matters

Dense scenes can lose the wrong objects or flicker differently after restoring a state.

## What the references say

See the [CPS-1 source key](../research/cps1/README.md#references).
Section 8, [B 1250–1258, 1610–1617] and [V 2690–2908, 2910–2973] (single-source). A 256-record
list leaves the claimed 256-tile budget, block overflow, bit 7 and star precedence and phase
unresolved.

On the standard boards [V 1780, 1821, 1889, 2015, 2718–2799, 2902] the countdown bounds
the number of records, while the address advances from record zero. Only certain bootlegs
reverse that address progression. At the same MAME revision, [R 877–888, 910–937] and
`src/emu/drawgfxt.ipp:166–172,216–226` show that an opaque dot excludes subsequent OBJ
pixels at that position. This is single-source evidence for overlap, pending a board capture.

## How it could be settled

Cross the tile budget with few large groups, then with single cells. Reverse overlapping
records, toggle bit 7 and align distinct star colours at the same dot. Count frames from reset.

## Current implementation choice

The standard board keeps the first opaque OBJ pixel in ascending record order, including
expanded groups. The 256-record latch has no separate expanded-tile limit. Star planes
remain unimplemented.
