---
system: gba
component: "When an overflowing OBJ Y interval intersects both early and late visible lines, is the late part rendered"
question: "When an overflowing OBJ Y interval intersects both early and late visible lines, is the late part rendered?"
impact: unrated
filed_from: "S-GBA-PPU (#468)"
---
# U-2633 — When an overflowing OBJ Y interval intersects both early and late visible lines, is the late part rendered

- System: `gba`
- Component: PPU

## Question

When an overflowing OBJ Y interval intersects both early and late visible lines, is the late part rendered?

## Why it matters

Large double-bound affine sprites that cross the vertical coordinate wrap.

## What the references say

NanoBoyAdvance hw/ppu/sprite.cc:145-176 only accepts the low segment when Y plus box height wraps. Confidence: single-source for each model's behavior, unknown for the hardware question. Reference pins are in the [PPU header](../../crates/top-agb-ppu/src/lib.rs).

## How it could be settled

Sweep double-size 64-pixel OBJ starting positions near Y=140..159 and compare both the late and early visible lines.

## Current implementation choice

Use the documented reference membership test.
