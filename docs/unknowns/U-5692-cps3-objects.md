---
system: arcade
component: "CPS-3 Objects and maps"
question: "What limits list traversal and how are map strips, flips, priorities and zoom rounded at pixel boundaries?"
impact: medium
impact_note: "Gaps, misplaced effects and one-line shifts are visible during camera moves."
filed_from: "[CPS-3 research](../research/cps3/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5692 — CPS-3 Objects and maps

## Question

What limits list traversal and how are map strips, flips, priorities and zoom rounded at pixel boundaries?

## Why it matters

Gaps, misplaced effects and one-line shifts are visible during camera moves.

## What the references say

See the [CPS-3 source key](../research/cps3/README.md#references).
[D 29–48, 492–506, 1002–1051, 1100–1117, 1123–1269, 1392–1403] (single-source) disagrees on child alignment and flags uncertain origins, line zoom and overrides.

## How it could be settled

Use labelled corner cells, non-aligned children, adjacent odd widths and conflicting group attributes. Compare visible limits, wrap, overlap order, line offsets and flip combinations on a test board.

## Current implementation choice

No driver yet. Use aligned lists and the documented comparison geometry first. Keep overflow and exceptional control bits open.
