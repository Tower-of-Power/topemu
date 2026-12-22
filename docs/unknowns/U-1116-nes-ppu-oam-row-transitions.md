---
system: nes
component: "OAM row corruption and misaligned evaluation"
question: "Which source/destination row and byte select are active on each enable or disable phase, and when does a misaligned evaluation preserve sprite-zero identity?"
impact: medium
impact_note: "raster multiplexing and nonaligned OAMADDR can change evaluated sprite identity and contents"
filed_from: "NES PPU research (#499)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1116 — OAM row corruption and misaligned evaluation

- System — `nes`
- Impact — medium
- Source keys and contract — [Ricoh PPU specification](../../crates/top-ppu/src/lib.rs), S-NES-PPU #499, M-NES epic #353

## Question

Which source/destination row and byte select are active on each enable or disable phase, and when does a misaligned evaluation preserve sprite-zero identity?

## Why it matters

Raster multiplexing and nonaligned OAMADDR can change evaluated sprite identity and contents.

## What the references say

[PPU sprite evaluation](https://www.nesdev.org/wiki/PPU_sprite_evaluation) and [Errata](https://www.nesdev.org/wiki/Errata) document the aligned pre-render row copy and reports of phase-dependent corruption. Mesen2 (`b9fa69ddc6d0a331fb103fdb5eef6904305703c2`, `Core/NES/NesPpu.cpp:887–897,959–1126,1288–1330,1425–1453`) tracks pending row effects and models changes during evaluation. ares (`f14ca4059b788e1f8e57ccafa98d70b0bdfcb558`, `ares/fc/ppu/sprite.cpp:1–93`) tracks evaluation and pre-render row copy with different phase handling.

## How it could be settled

Fill primary and secondary row origins with disjoint markers, sweep $2001 toggles and $2003 writes and read back OAM between controlled scanlines. Compare selected pixels, overflow and sprite-zero flags.

## Current implementation choice

Follow the aligned pre-render row-copy rule and the Mesen2 transition behavior where measurements are incomplete.
