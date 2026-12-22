---
system: gba
component: "What are the first VCOUNT/flag values and palette/VRAM/OAM contents on retail revisions before firmware initialization"
question: "What are the first VCOUNT/flag values and palette/VRAM/OAM contents on retail revisions before firmware initialization?"
impact: unrated
filed_from: "S-GBA-PPU (#468)"
---
# U-2644 — What are the first VCOUNT/flag values and palette/VRAM/OAM contents on retail revisions before firmware initialization

- System: `gba`
- Component: PPU

## Question

What are the first VCOUNT/flag values and palette/VRAM/OAM contents on retail revisions before firmware initialization?

## Why it matters

Deterministic cycle boot and power-on test fixtures.

## What the references say

NanoBoyAdvance hw/ppu/ppu.cc:37-100 zeroes video memories and uses line 225 with both flags set from a reported 3DS GBA-mode observation. Confidence: single-source for each model's behavior, unknown for the hardware question. Reference pins are in the [PPU header](../../crates/top-agb-ppu/src/lib.rs).

## How it could be settled

Use trace hardware on retail variants at cold power-on and reset, distinguishing firmware writes from actual power-on state.

## Current implementation choice

Use the reference reset baseline, with boot-skip initialized by its system profile.
