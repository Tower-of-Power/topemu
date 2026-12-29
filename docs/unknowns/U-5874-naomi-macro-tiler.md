---
system: arcade
component: "NAOMI NAOMI 2 video combiner"
question: "What selects the output CLX2 for overlap, empty tiles and changes to the macro tiler during display?"
impact: high
impact_note: "Missing regions, seams and incorrect readback"
filed_from: "[NAOMI hardware research](../research/naomi/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5874 — NAOMI NAOMI 2 video combiner

## Question

What selects the output CLX2 for overlap, empty tiles and changes to the macro
tiler during display?

## Why it matters

Identical pictures from both chips conceal source selection. Software that
clears only one store can expose stale pixels along a tile boundary.

## What the references say

Each source is `single-source`. Letters and line numbers refer to the
[pinned references](../research/naomi/README.md#references).

[N 1439–1461] favours A on overlap. [E 222–232,534–544] identifies the
rectangle but can submit to both chips. [F 519–526] models one VRAM image.

## How it could be settled

Clear A red and B green. Exercise horizontal, vertical and disabled tiling
with moving rectangle boundaries. Draw neither, one or both across a boundary.
Change the register mid-line and compare captured RGB against both framebuffer
hashes.

## Current implementation choice

No NAOMI driver exists at filing. Preserve both stores and source selection.
Compare the coverage rule separately until source timing is measured.
