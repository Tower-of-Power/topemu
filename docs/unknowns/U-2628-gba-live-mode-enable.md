---
system: gba
component: "How do live mode changes and enable transitions affect already fetched indices and the enable latch at cycle 40"
question: "How do live mode changes and enable transitions affect already fetched indices and the enable latch at cycle 40?"
impact: unrated
filed_from: "S-GBA-PPU (#468)"
---
# U-2628 — How do live mode changes and enable transitions affect already fetched indices and the enable latch at cycle 40

- System: `gba`
- Component: PPU

## Question

How do live mode changes and enable transitions affect already fetched indices and the enable latch at cycle 40?

## Why it matters

Midline mode transitions and deliberate stale pixel effects.

## What the references say

NanoBoyAdvance hw/ppu/ppu.cc:103-135,149-192,249-253 and background.cc:40-114 model live mode with delayed enables. Mesen2 Core/GBA/GbaPpu.cpp:1240-1335 uses separate enable delays. Confidence: single-source for each model's behavior, unknown for the hardware question. Reference pins are in the [PPU header](../../crates/top-agb-ppu/src/lib.rs).

## How it could be settled

Change mode and layer enables on each side of the latch and fetch boundaries while giving each layer a unique repeating pattern.

## Current implementation choice

Use the live-mode and two-latch contract, preserving in-flight samples until consumed.
