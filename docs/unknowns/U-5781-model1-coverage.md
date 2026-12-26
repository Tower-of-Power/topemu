---
system: arcade
component: "Model 1 Polygon coverage and depth"
question: "How are depth ties, limits, near clipping, wires and shared edges resolved?"
impact: high
filed_from: "[Sega Model 1 hardware research](../research/model1/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5781 — Polygon coverage and depth

## Question

How are depth ties, limits, near clipping, wires and shared edges resolved?

## Why it matters

A depth reset can uncover NetMerc scenery. A near-plane error can erase Star Wars ships.

## What the references say

**Documented**, `single-source` [references](../research/model1/README.md#references).
[D 5–9, 287–290] names a sorter and renderer stages. [V 118–457, 535–559, 627–798,
850–856] models fixed-point spans and depth reuse across objects.

## How it could be settled

Compare equal-depth intersecting strips, reversed winding, repeated endpoints and Z
crossing zero. Sweep half-pixel translations, held depth across viewports and polygon load
through overflow.

## Current implementation choice

No driver yet. Use bounded software spans and stable submission order. Record coverage and
sort keys before colour.
