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

The drawing engine uses Q8 window coordinates, inclusive pixel-center triangle coverage, affine screen-space UVs, and inclusive line endpoints. Effects use six-bit saturated I, unsigned destination dither, and the upper six bits of inverted depth for fog. Shadow preserves Z. Sprite clips use half-open intervals, sample coordinates wrap within a bank, and depth rejection suppresses collision. Per-line parameter offsets use packed words.
