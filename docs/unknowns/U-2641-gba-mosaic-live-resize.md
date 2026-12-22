---
system: gba
component: "What happens when a midline or midframe MOSAIC write shrinks a dimension below the current counter"
question: "What happens when a midline or midframe MOSAIC write shrinks a dimension below the current counter?"
impact: unrated
filed_from: "S-GBA-PPU (#468)"
---
# U-2641 — What happens when a midline or midframe MOSAIC write shrinks a dimension below the current counter

- System: `gba`
- Component: PPU

## Question

What happens when a midline or midframe MOSAIC write shrinks a dimension below the current counter?

## Why it matters

Mosaic raster effects and counters that bypass equality.

## What the references say

NanoBoyAdvance hw/ppu/registers.cc:272-292, background.cc:116-128 and merge.cc:254-260 retain the counters and test equality. A horizontal counter can exceed the old source extent in the reference after changes. Confidence: single-source for each model's behavior, unknown for the hardware question. Reference pins are in the [PPU header](../../crates/top-agb-ppu/src/lib.rs).

## How it could be settled

Sweep writes to smaller and larger dimensions for each counter position and record the next group origin.

## Current implementation choice

Use the stable schedule and equality rule. For an unresolved horizontal phase that would address before x=0, avoid an invalid buffer read and treat that sample as transparent.
