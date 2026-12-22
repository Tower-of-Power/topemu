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

The `Layer toggle` and `Layer toggle 2` pictures of mgba-emu's suite differ from us only in the
first eight pixels of the line where a text layer comes on. The suite shows its first tile. Our
enable takes effect at cycle 40, after that tile's map slot, so the backdrop shows. The other
five pictures match exactly.

## How it could be settled

Change mode and layer enables on each side of the latch and fetch boundaries while giving each layer a unique repeating pattern.

## Current implementation choice

Use the live-mode and two-latch contract, preserving in-flight samples until consumed.
