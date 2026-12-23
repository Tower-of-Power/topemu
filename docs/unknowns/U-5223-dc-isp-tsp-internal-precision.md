---
system: dc
component: "Holly ISP and TSP"
question: "What are the internal precision and rounding of the depth compare, the colour interpolation, the texture filter and the blend?"
impact: high
impact_note: "the exact software renderer and the GPU renderer that must equal it"
filed_from: "[Holly specification](../../crates/top-holly/src/lib.rs)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-5223 — Internal precision of the ISP and the TSP

## Question

The depth value is documented as a floating-point `1/w`, but not how many mantissa bits the compare keeps. The same holds for the fixed-point width of interpolated colours and texture coordinates, the weights of the bilinear and trilinear filters, the fog table interpolation, the blend rounding and the dither matrix.

## Why it matters

The software renderer is the reference for the GPU renderer. Depth fighting between coplanar polygons and the low bits of blended colours depend on these rules.

## What the references say

- Sega, *Dreamcast / Dev.Box System Architecture*: describes the pipeline stages and the register controls, not the arithmetic width (official).
- Imagination Technologies patents on tile-based deferred rendering describe the plane-equation method in general terms (official, not specific to this part).

## How it could be settled

Hardware test programs that render gradients and near-coplanar pairs into a texture and read the result back; until then the chosen reference emulator's behaviour is the contract.

## Current implementation choice

Nothing is implemented. The renderer work must cite this entry for each arithmetic choice.
