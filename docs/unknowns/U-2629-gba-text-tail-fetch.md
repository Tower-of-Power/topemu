---
system: gba
component: "Which text map and pattern fetches occur in the late visible pipeline, and how do live HOFS changes affect in-flight data"
question: "Which text map and pattern fetches occur in the late visible pipeline, and how do live HOFS changes affect in-flight data?"
impact: unrated
filed_from: "S-GBA-PPU (#468)"
---
# U-2629 — Which text map and pattern fetches occur in the late visible pipeline, and how do live HOFS changes affect in-flight data

- System: `gba`
- Component: PPU

## Question

Which text map and pattern fetches occur in the late visible pipeline, and how do live HOFS changes affect in-flight data?

## Why it matters

Late HBlank DMA waits and raster split effects.

## What the references say

NanoBoyAdvance hw/ppu/background.inl:4-126 models map fetches through 1006 and new pattern packets only before 1004. Its source flags the boundary as uncertain. Confidence: single-source for each model's behavior, unknown for the hardware question. Reference pins are in the [PPU header](../../crates/top-agb-ppu/src/lib.rs).

## How it could be settled

Sweep fine scroll, BG number and depth while timing halfword accesses around c=1003..1032.

## Current implementation choice

Follow the documented late map and pattern schedule.
