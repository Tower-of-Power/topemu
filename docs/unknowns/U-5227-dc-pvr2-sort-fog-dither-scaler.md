---
system: dc
component: "PowerVR2 renderer"
question: "What is the order of the per-pixel translucent sort for equal depths, how is the fog table interpolated, what is the dither pattern, and what filter does the scaler apply?"
impact: high
impact_note: "the exact software renderer is the picture reference"
filed_from: "[hardware research](../research/dc/README.md)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5227 — PowerVR2: sort ties, fog interpolation, dither and scaler

- **Question** — For automatic sorting, which of two translucent fragments with equal depth is blended first; how the 128-entry fog table is indexed and interpolated from depth and the density register; the ordered-dither matrix used for 16-bit frame-buffer writes; the vertical scaler's and the flicker filter's weights; the weights of bilinear and trilinear filtering.
- **Why it matters** — The plan (decision D7) makes the software renderer exact and the reference for the GPU renderer.
- **What the references say** — The system architecture document gives formulas for fog and filtering in outline and names the dither and scaler controls; it does not give matrices or weights. Flycast adds a number from a pattern of four by four pixels before it cuts a component to its 16-bit form. It does settle the ties (§3.4.2.1 and §3.4.3): of two fragments with the same depth, the one that comes first in the list is behind the other.
- **How it could be settled** — A research agent describing the reference renderer's rules in our own words (plan ticket R-03); frame captures of synthetic scenes from a console.
- **Current implementation choice** — The fog table is interpolated with the eight bits of the mantissa below the index (`crates/top-pvr2/src/shade.rs`, quirk 10) and the bilinear weights are 1/256 of a texel (`texture.rs`, quirk 7). The frame buffer write (`frame.rs`, quirk 9) dithers with Flycast's pattern, which no console has confirmed, and does not scale vertically. The sort follows the document (`passes.rs`, quirk 4).
