---
system: gba
component: "How do prohibited OBJ mode 3 and shape 3 affect draw and evaluation"
question: "How do prohibited OBJ mode 3 and shape 3 affect draw and evaluation?"
impact: unrated
filed_from: "S-GBA-PPU (#468)"
---
# U-2635 — How do prohibited OBJ mode 3 and shape 3 affect draw and evaluation

- System: `gba`
- Component: PPU

## Question

How do prohibited OBJ mode 3 and shape 3 affect draw and evaluation?

## Why it matters

Unused OAM records and software relying on invalid field behavior.

## What the references say

NanoBoyAdvance hw/ppu/sprite.cc:81-87,124-137 rejects mode 3 and uses 8×8 for shape 3. Mesen2 Core/GBA/GbaPpu.cpp:766-774 has the same unverified shape size. Confidence: single-source for each model's behavior, unknown for the hardware question. Reference pins are in the [PPU header](../../crates/top-agb-ppu/src/lib.rs).

## How it could be settled

Vary each prohibited value independently in otherwise visible objects and check pixels, reservations and timing.

## Current implementation choice

Use reference rejection and size behavior.
