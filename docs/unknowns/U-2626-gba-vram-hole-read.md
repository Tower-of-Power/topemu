---
system: gba
component: "What bus data is returned for bitmap-mode offsets 0x18000..0x1BFFF"
question: "What bus data is returned for bitmap-mode offsets 0x18000..0x1BFFF?"
impact: unrated
filed_from: "S-GBA-PPU (#468)"
---
# U-2626 — What bus data is returned for bitmap-mode offsets 0x18000..0x1BFFF

- System: `gba`
- Component: PPU

## Question

What bus data is returned for bitmap-mode offsets 0x18000..0x1BFFF? Does the OBJ fetch address wrap within the 32 KiB OBJ aperture when 1D 8bpp starts at tile 1023 and samples the lower half of that tile?

## Why it matters

Open-bus probes, DMA from the invalid VRAM mirror, and the pixels and reservations of a 1D 8bpp OBJ at the top of VRAM.

## What the references say

NanoBoyAdvance hw/ppu/ppu.hh:59-79 returns zero and explicitly leaves open bus uncertain. Confidence: single-source for each model's behavior, unknown for the hardware question. The PPU spec fixes the 1D tile-number wrap and retains odd base tiles, and leaves the carry from the intra-tile byte offset unspecified. Reference pins are in the [PPU header](../../crates/top-agb-ppu/src/lib.rs).

## How it could be settled

Prime the CPU fetch and DMA data latches with different values, then probe the hole at both widths. Give tile 1023 and the start of OBJ VRAM different pixel values and sample rows 4–7 of a 1D 8bpp object based at tile 1023.

## Current implementation choice

Return zero and discard writes under the reference alias rule. Wrap the OBJ fetch byte address within its 32 KiB aperture before checking the live bank boundary.
