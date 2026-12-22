---
system: snes
component: "S-PPU1/S-PPU2"
question: "What value actually enters the VRAM read buffer during display, and on which clocks around V=0, VBlank and force blank can writes reach VRAM?"
impact: medium
impact_note: "VRAM edge accesses and diagnostics."
---
# U-1522 — VRAM blocked read fill and blanking grants

Confidence: unknown. Filed from [S-SNES-PPU #808](https://github.com/Tower-of-Power/topemu/issues/808). Source pins and confidence for the baseline are in the [S-PPU specification](../../crates/top-sppu/src/lib.rs).

## Question

What value actually enters the VRAM read buffer during display, and on which clocks around V=0, VBlank and force blank can writes reach VRAM?

## Why it matters

Probe software distinguishes a zero or stale value from a value read at the PPU’s current address. Edge writes can change visible tile data.

## What the references say

Mesen2 and ares refill with zero when denied and restrict CPU access to force blank or VBlank (`Core/SNES/SnesPpu.cpp:1646–1652,1704–1709,1769–1789,2056–2093`, `ares/sfc/ppu/io.cpp:19–29`). MAME models special clocks around the first and last display lines (`src/devices/video/snes_ppu.cpp:1471–1547`).

## How it could be settled

Probe with disjoint CPU and PPU addresses containing distinct patterns. Record returned bytes and later inspect memory after moving the strobe across both VBlank edges and an INIDISP transition.

## Current implementation choice

Stage 1 has no logic. Use the Mesen2 gate and zero-fill model for the reference fixtures.
