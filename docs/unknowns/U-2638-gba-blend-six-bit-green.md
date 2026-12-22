---
system: gba
component: "Does retail hardware include bit 15 as the low green bit and use the stated rounding for alpha and brightness"
question: "Does retail hardware include bit 15 as the low green bit and use the stated rounding for alpha and brightness?"
impact: unrated
filed_from: "S-GBA-PPU (#468)"
---
# U-2638 — Does retail hardware include bit 15 as the low green bit and use the stated rounding for alpha and brightness

- System: `gba`
- Component: PPU

## Question

Does retail hardware include bit 15 as the low green bit and use the stated rounding for alpha and brightness?

## Why it matters

One-component pixel discrepancies in composited and direct bitmap scenes.

## What the references say

NanoBoyAdvance hw/ppu/merge.cc:269-317 uses six-bit green and bias. Mesen2 Core/GBA/GbaPpu.cpp:361-386 masks bit 15 and truncates. Confidence: single-source for each model's behavior, unknown for the hardware question. Reference pins are in the [PPU header](../../crates/top-agb-ppu/src/lib.rs).

## How it could be settled

Use direct and palette source words differing in bit 15 and coefficients chosen around rounding ties. Capture digital output or use calibrated color patches.

## Current implementation choice

Use the NanoBoyAdvance formulas.
