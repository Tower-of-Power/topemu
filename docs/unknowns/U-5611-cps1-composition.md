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
list does not resolve a claimed 256-tile budget, block overflow, bit 7, sprite overlap or star
precedence and phase.

## How it could be settled

Cross the tile budget with few large groups, then with single cells. Reverse overlapping
records, toggle bit 7 and align distinct star colours at the same dot. Count frames from reset.

## Current implementation choice

No driver yet. Keep list length separate from a tile budget. Use the cited star model for
provisional tests.
