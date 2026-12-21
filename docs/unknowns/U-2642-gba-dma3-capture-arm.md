# U-2642 — Which cycle latches DMA3 special mode, which writes cancel an armed frame, and does frame parity matter

- System: `gba`
- Component: PPU

## Question

Which cycle latches DMA3 special mode, which writes cancel an armed frame, and does frame parity matter?

## Why it matters

Video capture transfer count and ordering versus ordinary HBlank/VBlank DMA.

## What the references say

NanoBoyAdvance hw/ppu/ppu.cc:149-190,236-246 latches around entry to line 163 and requests at c=3. Mesen2 Core/GBA/GbaPpu.cpp:115-120 checks one line earlier and marks line 161 final. Confidence: single-source for each model's behavior, unknown for the hardware question. Reference pins are in the [PPU header](../../crates/top-agb-ppu/src/lib.rs).

## How it could be settled

Sweep enable, timing and repeat writes around lines 161..163 over consecutive frames, logging DMA memory effects.

## Current implementation choice

Use the NanoBoyAdvance capture schedule, without a parity filter.
