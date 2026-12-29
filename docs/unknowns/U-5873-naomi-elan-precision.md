---
system: arcade
component: "NAOMI ELAN arithmetic"
question: "Where do transformation, near clipping, attenuation and colour routing round, clamp or discard a primitive?"
impact: high
impact_note: "Geometry seams, lighting and modifier masks"
filed_from: "[NAOMI hardware research](../research/naomi/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5873 — NAOMI ELAN arithmetic

## Question

Where do transformation, near clipping, attenuation and colour routing round,
clamp or discard a primitive?

## Why it matters

An extra clipped vertex or a different light clamp changes the parameters that
the tile accelerator stores, even when the displayed colours nearly match.

## What the references say

Each source is `single-source`. Letters and line numbers refer to the
[pinned references](../research/naomi/README.md#references).

[E 7–17,754–848,858–1104] has incomplete clipping and lighting paths. [FE
1174–1225] describes light state for a renderer. Neither establishes
intermediate precision.

## How it could be settled

Draw basis vectors and single triangles just inside, on and outside the near
plane. Vary one normal, light mask, gloss and halfway colour at a time.
Compare TA counts, parameter hashes and flat-shaded pixel hashes per chip.

## Current implementation choice

No NAOMI driver exists at filing. Use deterministic arithmetic and separate
stage outputs for comparison. Keep the shared rasterizer independent of ELAN
rounding.
