---
system: snes
component: "S-PPU1/S-PPU2"
question: "When are Mode 7 offsets, center, matrix, flip and mosaic controls sampled, and can active affine fetches affect $2134–36?"
impact: medium
impact_note: "affine seams and product reads."
---
# U-1526 — Mode 7 live transform, mosaic and multiplier reuse

Confidence: unknown. Filed from [S-SNES-PPU #808](https://github.com/Tower-of-Power/topemu/issues/808). Source pins and confidence for the baseline are in the [S-PPU specification](../../crates/top-sppu/src/lib.rs).

## Question

When are Mode 7 offsets, center, matrix, flip and mosaic controls sampled, and can active affine fetches affect $2134–36?

## Why it matters

A mid-line transform cut affects rotation seams. Software can also use the multiplier results for computation.

## What the references say

Mesen2 latches scroll at first composition of the line, derives an H-flip start from the current span end and always reads the A×B-high product (`Core/SNES/SnesPpu.cpp:1142–1227,1730–1739`). ares uses a full-line H-flip origin and per-sample affine inputs, and uses BG1 for EXTBG vertical mosaic (`ares/sfc/ppu/mode7.cpp:1–42`). [SNESdev](https://snes.nesdev.org/wiki/PPU_registers) flags the active Mode 7 multiply caveat.

## How it could be settled

Sweep individual coefficient, offset and flip writes over raster stripes, including a cut in a mosaic block, and cross-check repeated product reads while Mode 7 is producing output.

## Current implementation choice

Stage 1 has no logic. Use Mesen2’s line scroll latch and product baseline. Use the full-line geometric flip for invariant cuts.
