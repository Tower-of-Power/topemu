---
system: pcfx
component: "HuC6273 lighting and raster rules"
question: "What exact arithmetic and coverage match hardware at lighting, projection, clipping, rasterization, fog, and sprite edges?"
impact: medium
impact_note: "picture fidelity in the card composition."
filed_from: "[PC-FXGA feasibility](../research/pcfx-fxga-feasibility.md) report (S-FX-GA #668) on 2026-12-21"
---
# U-1757 — HuC6273 lighting and raster rules

## Question

What exact arithmetic and coverage match hardware at lighting, projection, clipping, rasterization, fog, and sprite edges?

## Why it matters

These details affect both the visible image and pixel readback.

## What the references say

The manual specifies matrix truncation, transform and reject intervals, front-face rules, nominal depth mapping, depth equality pass, texture zero rejection, and the light model. It leaves light dot clamping, specular curve, intensity rounding, accumulator/divider overflow edges, interpolation precision, primitive and line coverage, texture wrapping stages and combined effect saturation unresolved. Sprite clip and sample edges, parameter-address units and collision updates when depth fails also need verification. The reference uses fitted lighting and some title-specific geometry paths.

The [Aurora specification](../../crates/top-huc6273/src/lib.rs) identifies the sources and confidence levels.

## How it could be settled

Use synthetic primitive and sprite commands, register readback and framebuffer pixels to isolate tie cases, sampling and each numeric stage.

## Current implementation choice

The front end uses a signed 32-bit wrapping matrix accumulator and retains
its fractional bits through projection. It uses 16 fractional bits for the
divide and clip intersections, truncates when handing off 8-fraction window
coordinates, and truncates/clamps intensity to six bits. It clips normalized
Z to the first representable point above −1 through zero. Lighting uses
positive normal/light dots, the optional eighth-power half-vector specular
term, and material intensity multiplied by the accumulated contributions.
The view-directed model applies the same arithmetic to all commands.
A texel modulated by a lit vertex uses the reference's capture-fitted
response instead, `0.34 + 0.86 × level` bounded to 0.34–1.16, without the
default color's intensity. The plain product drew the letters of Same Game FX
clearly darker than the reference and its S-Video captures. The reference
also applies the response to untextured primitives, with an exception for
bright neutral colors. That part is not adopted because the exception shows
the fit is not the hardware rule there.
Matrix-to-light copies take the first three destination-vector words.

The drawing engine uses Q8 window coordinates, inclusive pixel-center triangle coverage, affine screen-space UVs, and inclusive line endpoints. Effects use six-bit saturated I, unsigned destination dither, and the upper six bits of inverted depth for fog. Shadow preserves Z. Sprite clips use half-open intervals, sample coordinates wrap within a bank, and depth rejection suppresses collision. Per-line parameter offsets use packed words.
