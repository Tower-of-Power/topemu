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

Each choice is a numbered quirk of a module of `crates/top-pvr2/src`:

- `number.rs`: single precision, rounded to nearest, for planes, depths and texture positions, through `top-hostfloat`. A narrower rule of the chip would replace this type with integers.
- `shade.rs`: interpolated colours are rounded to the nearest whole number; a factor `f` counts as `f + (f >> 7)` parts of 256 in products, blending and fog, so that 255 is exactly one.
- `texture.rs`: positions are cut to 1/256 of a texel; the bilinear weights add up to one; YUV fractions are cut off.

`refsw-offline`, a software renderer for this chip, uses `f` parts of 256 and bilinear weights that lose up to two steps. That contradicts the document, which needs an alpha of exactly 255 after filtering and shading for punch-through polygons.
