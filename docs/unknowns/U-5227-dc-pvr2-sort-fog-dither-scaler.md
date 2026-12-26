---
system: dc
component: "PowerVR2 renderer"
question: "How does the chip round fog and scaler results, and what dither pattern and phase does it use?"
impact: high
impact_note: "the exact software renderer is the picture reference"
filed_from: "[hardware research](../research/dc/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5227 — PowerVR2: sort ties, fog interpolation, dither and scaler

## Settled

- Sega, *Dreamcast / Dev.Box System Architecture* §§3.4.2.1 and 3.4.3
  (`official`), places the earlier fragment behind the later one at equal
  depths. [R-03](../research/dc/pvr2.md#which-fragments-contribute) explains
  why the offline renderer loses one. Depth after sorting remains U-5240.
- [PVR-22](../research/dc/README.md#frame-buffer-scaling-pvr-22) settles the
  programmable filter weights and field selection (§§3.4.11–12, 8.4.2,
  `official`). The 0x401 height follows figure 3-34 where the prose differs.

## Question and impact

Which fog fraction bits and rounding stages does the chip retain? Which
dither pattern, phase and alpha treatment apply, and where does the scaler
truncate? How does the last tile differ (§9, CORE bug 24)? These change
frame-buffer bytes visible to software and to later texture reads. Bilinear
precision is tracked in U-5223 and trilinear weights in U-5239.

## Evidence and current choice

[R-03](../research/dc/pvr2.md#fog) compares the pinned sources
(`single-source` each). TopEmu interpolates fog with eight fraction bits
and preserves both endpoints. It truncates after horizontal averaging,
vertical filtering and ten-bit interpolation. It applies the 4×4 RGB
dither in destination coordinates and leaves alpha alone. Flycast's GL
path applies the pattern before resizing and increments alpha. The offline
writer has neither filter nor dither. TopEmu omits the last-tile artefact.

## How it could be settled

Read back a texture with contrasting fog endpoints, flat colour ramps over
a 4×4 block and a single bright line crossing a tile boundary. Vary the
vertical step, field, write origin and dither enable separately.
