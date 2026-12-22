---
system: gba
component: "Does the OBJ vertical mosaic phase keep advancing when HBlank-free shortens the evaluator run, including across line 227"
question: "Does the OBJ vertical mosaic phase keep advancing when HBlank-free shortens the evaluator run, including across line 227?"
impact: unrated
filed_from: "S-GBA-PPU (#468)"
---
# U-2640 — Does the OBJ vertical mosaic phase keep advancing when HBlank-free shortens the evaluator run, including across line 227

- System: `gba`
- Component: PPU

## Question

Does the OBJ vertical mosaic phase keep advancing when HBlank-free shortens the evaluator run, including across line 227?

## Why it matters

Shape and repeat height of mosaicked sprites when OAM HBlank access is enabled.

## What the references say

NanoBoyAdvance hw/ppu/sprite.cc:10-31,49-78 places phase advancement beyond the short limit. Mesen2 Core/GBA/GbaPpu.cpp:787-802 advances during setup. Confidence: single-source for each model's behavior, unknown for the hardware question. Reference pins are in the [PPU header](../../crates/top-agb-ppu/src/lib.rs).

## How it could be settled

Display alternating OBJ texture lines with height four mosaic and toggle HBlank-free before and during a frame.

## Current implementation choice

Use reference phase advancement subject to evaluator limit.
