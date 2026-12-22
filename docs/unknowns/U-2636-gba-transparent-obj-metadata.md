---
system: gba
component: "Can transparent or OBJ-window texels change saved OBJ priority or mosaic metadata, and does that change the horizontal mosaic latch"
question: "Can transparent or OBJ-window texels change saved OBJ priority or mosaic metadata, and does that change the horizontal mosaic latch?"
impact: unrated
filed_from: "S-GBA-PPU (#468)"
---
# U-2636 — Can transparent or OBJ-window texels change saved OBJ priority or mosaic metadata, and does that change the horizontal mosaic latch

- System: `gba`
- Component: PPU

## Question

Can transparent or OBJ-window texels change saved OBJ priority or mosaic metadata, and does that change the horizontal mosaic latch?

## Why it matters

Overlap glitches that a scanline renderer can hide.

## What the references say

NanoBoyAdvance hw/ppu/sprite.cc:305-329 and merge.cc:149-176 update priority and mosaic even through an index-zero sample under the update test. Confidence: single-source for each model's behavior, unknown for the hardware question. Reference pins are in the [PPU header](../../crates/top-agb-ppu/src/lib.rs).

## How it could be settled

Use three overlapping OBJs, contrasting priorities, transparent holes and a shifted mosaic origin. Check whether a later color can replace the earlier one.

## Current implementation choice

Apply the documented metadata update and mosaic winner rule.
