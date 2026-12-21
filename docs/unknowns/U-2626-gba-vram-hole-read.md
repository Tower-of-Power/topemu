# U-2626 — What bus data is returned for bitmap-mode offsets 0x18000..0x1BFFF

- System: `gba`
- Component: PPU

## Question

What bus data is returned for bitmap-mode offsets 0x18000..0x1BFFF?

## Why it matters

Open-bus probes and DMA from the invalid VRAM mirror.

## What the references say

NanoBoyAdvance hw/ppu/ppu.hh:59-79 returns zero and explicitly leaves open bus uncertain. Confidence: single-source for each model's behavior, unknown for the hardware question. Reference pins are in the [PPU header](../../crates/top-agb-ppu/src/lib.rs).

## How it could be settled

Prime the CPU fetch and DMA data latches with different values, then probe the hole at both widths.

## Current implementation choice

Return zero and discard writes under the reference alias rule.
