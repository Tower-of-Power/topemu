---
system: gba
component: "Does a BGxX write reload BGxY or vice versa, and when do the origin and matrix writes take effect"
question: "Does a BGxX write reload BGxY or vice versa, and when do the origin and matrix writes take effect?"
impact: unrated
filed_from: "S-GBA-PPU (#468)"
---
# U-2630 — Does a BGxX write reload BGxY or vice versa, and when do the origin and matrix writes take effect

- System: `gba`
- Component: PPU

## Question

Does a BGxX write reload BGxY or vice versa, and when do the origin and matrix writes take effect?

## Why it matters

Affine raster splits and effects that write individual bytes.

## What the references say

NanoBoyAdvance hw/ppu/background.cc:8-37,116-159 reloads only the written origin at line start. Mesen2 Core/GBA/GbaPpu.cpp:149-153,1140-1166 uses first-enabled-line initialization. Confidence: single-source for each model's behavior, unknown for the hardware question. Reference pins are in the [PPU header](../../crates/top-agb-ppu/src/lib.rs).

## How it could be settled

Sweep high and low byte writes on each side of line, map and pixel samples while displaying a coordinate grid.

## Current implementation choice

Reload axes independently at the next visible line and use the scheduled transform stages.
