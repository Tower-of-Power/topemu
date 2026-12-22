---
system: gba
component: "Which cycle latches DMA3 special mode, which writes cancel an armed frame, and does frame parity matter"
question: "Which cycle latches DMA3 special mode, which writes cancel an armed frame, and does frame parity matter?"
impact: unrated
filed_from: "S-GBA-PPU (#468)"
---
# U-2642 — Which cycle latches DMA3 special mode, which writes cancel an armed frame, and does frame parity matter

- System: `gba`
- Component: PPU

## Question

Which cycle latches DMA3 special mode, which writes cancel an armed frame, and does frame parity matter?

## Why it matters

Video capture transfer count and ordering versus ordinary HBlank/VBlank DMA.

## What the references say

NanoBoyAdvance `hw/ppu/ppu.cc:149-190,236-246` checks the outgoing VCOUNT for the arming latch before incrementing it. It latches at the 162-to-163 boundary for the next frame and requests at c=3. Its stop check runs after incrementing VCOUNT, so it stops the outgoing capture at entry to line 162. Mesen2 `Core/GBA/GbaPpu.cpp:103-120` checks the incremented scanline, arming at entry to line 162. It marks the line 161 request as final. Confidence is single-source for each model's behavior and unknown for hardware. Reference pins are in the [PPU header](../../crates/top-agb-ppu/src/lib.rs).

## How it could be settled

Sweep enable, timing and repeat writes around lines 161..163 over consecutive frames, logging DMA memory effects.

## Current implementation choice

Use the NanoBoyAdvance capture schedule, without a parity filter.
