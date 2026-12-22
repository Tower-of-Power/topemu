---
system: gba
component: "Which final OBJ fetches reserve OAM/VRAM, and which of their pixels reach the buffer in free and normal modes"
question: "Which final OBJ fetches reserve OAM/VRAM, and which of their pixels reach the buffer in free and normal modes?"
impact: unrated
filed_from: "S-GBA-PPU (#468)"
---
# U-2634 — Which final OBJ fetches reserve OAM/VRAM, and which of their pixels reach the buffer in free and normal modes

- System: `gba`
- Component: PPU

## Question

Which final OBJ fetches reserve OAM/VRAM, and which of their pixels reach the buffer in free and normal modes?

## Why it matters

Number of sprites shown and DMA grant latency at the engine cutoff.

## What the references say

NanoBoyAdvance hw/ppu/sprite.cc:28-31,49-78 uses 964/1232 relative cycle limits. Mesen2 Core/GBA/GbaPpu.cpp:912-977 distinguishes the last reservation from the last produced pixel. Confidence: single-source for each model's behavior, unknown for the hardware question. Reference pins are in the [PPU header](../../crates/top-agb-ppu/src/lib.rs).

## How it could be settled

Fill evaluation with opaque affine objects and sweep the acceptance of an OAM/VRAM access and the color at the last texel.

## Current implementation choice

Use NanoBoyAdvance limits and scheduled plot behavior.
