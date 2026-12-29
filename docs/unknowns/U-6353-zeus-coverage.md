---
system: arcade
component: "Midway Zeus — Zeus 1 edge and blend rules"
question: "What precision, edge inclusion, keying, blend and Z commit rules govern overlapping quads?"
impact: high
filed_from: "[Midway Zeus hardware study](../research/midway-zeus/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-6353 — Zeus 1 edge and blend rules

## Question

What precision, edge inclusion, keying, blend and Z commit rules govern
overlapping quads?

## Why it matters

One extra covered pixel can alter a later equal-depth blend or a framebuffer
read.

## What the references say

V 1090–1215,1237–1283,1300–1485 uses geometric adjustments, a nearest-key rule
and selected blend signatures. The arithmetic widths are unmeasured.

[Source key](../research/midway-zeus/README.md#references). TI and Midway
manuals are `official` for their stated scope. MAME is `single-source`.

## How it could be settled

Tile a rectangle with opposite windings, vary near-plane intersections, step
UV fractions through 127–129 and draw equal-depth translucent pairs. Read both
lanes after each pass.

## Current implementation choice

No Zeus driver yet. Keep software coverage and colour/Z decisions observable
separately. Use the cited rules as labelled comparisons.
