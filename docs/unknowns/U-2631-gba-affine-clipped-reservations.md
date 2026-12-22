---
system: gba
component: "Do clipped, non-wrapping affine tile samples reserve both VRAM slots, and what addresses appear"
question: "Do clipped, non-wrapping affine tile samples reserve both VRAM slots, and what addresses appear?"
impact: unrated
filed_from: "S-GBA-PPU (#468)"
---
# U-2631 — Do clipped, non-wrapping affine tile samples reserve both VRAM slots, and what addresses appear

- System: `gba`
- Component: PPU

## Question

Do clipped, non-wrapping affine tile samples reserve both VRAM slots, and what addresses appear?

## Why it matters

CPU/DMA throughput when affine BGs move off the map.

## What the references say

NanoBoyAdvance hw/ppu/background.inl:129-173 attempts both fetches for clipped samples and masks their visible output. Its comment suggests fetch suppression instead. Confidence: single-source for each model's behavior, unknown for the hardware question. Reference pins are in the [PPU header](../../crates/top-agb-ppu/src/lib.rs).

## How it could be settled

Probe waits at expected affine slots using negative and oversized coordinates, with and without wrap.

## Current implementation choice

Attempt both fetches and suppress the resulting texel.
