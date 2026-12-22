---
system: nes
component: "Dendy-family composite border and phase"
question: "Which Dendy-family revisions match RP2C07 border gates and carrier polarity, and where do their picture, burst and sync edges fall relative to PPU dot coordinates?"
impact: medium
impact_note: "per-dot full-raster output and PAL decoding depend on the distinction between driven palette data and encoder blanking"
filed_from: "NES PPU research (#499)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1117 — Dendy-family composite border and phase

- System — `nes`
- Impact — medium
- Source keys and contract — [Ricoh PPU specification](../../crates/top-ppu/src/lib.rs), S-NES-PPU #499, M-NES epic #353

## Question

Which Dendy-family revisions match RP2C07 border gates and carrier polarity, and where do their picture, burst and sync edges fall relative to PPU dot coordinates?

## Why it matters

Per-dot full-raster output and PAL decoding depend on the distinction between driven palette data and encoder blanking.

## What the references say

[PAL video](https://www.nesdev.org/wiki/PAL_video) gives the RP2C07-0 decoder timing and points to a 6538 waveform capture. [Colour emphasis](https://www.nesdev.org/wiki/Colour_emphasis) documents the PAL and Dendy red/green swap. Mesen2 (`b9fa69ddc6d0a331fb103fdb5eef6904305703c2`, `Core/NES/NesPpu.cpp:564–573,1184–1198`) applies that swap and publishes an active frame with a two-phase PAL/Dendy approximation.

ares (`f14ca4059b788e1f8e57ccafa98d70b0bdfcb558`, `ares/fc/ppu/memory.cpp:99–107`, `ares/fc/ppu/render.cpp:19–29,68–85`, `ares/fc/ppu/color.cpp:21–29`) applies a separate picture crop only to its PAL profile and feeds the same register-order emphasis bits to its colour decoder across all regions.

## How it could be settled

Compare terminated composite captures from known PPU revisions, aligned to master clock and PPU reads or pattern transitions. Identify fixed border levels and burst polarity at line and frame boundaries.

## Current implementation choice

Use the PAL carrier ratio and a provisional RP2C07 encoder geometry. Keep Dendy raster, register and mapper timing independent of scanout geometry.
