---
system: nes
component: "PPU scroll transfer collision phases"
question: "Which bits of v and t retain, sample or combine their inputs when CPU writes coincide with either scroll increment or a staged reload?"
impact: high
impact_note: coincident transfers can alter a single line of scrolling or change downstream fetch addresses
filed_from: "NES PPU research (#499)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1114 — PPU scroll transfer collision phases

- System — `nes`
- Impact — high
- Source keys and contract — [Ricoh PPU specification](../../crates/top-ppu/src/lib.rs), S-NES-PPU #499, M-NES epic #353

## Question

Which bits of v and t retain, sample or combine their inputs when CPU writes coincide with either scroll increment or a staged reload?

## Why it matters

Coincident transfers can alter a single line of scrolling or change downstream fetch addresses.

## What the references say

[PPU scrolling](https://www.nesdev.org/wiki/PPU_scrolling) and [Errata](https://www.nesdev.org/wiki/Errata) describe the delayed copy and documented conflicts. Mesen2 (`b9fa69ddc6d0a331fb103fdb5eef6904305703c2`, `Core/NES/NesPpu.cpp:452–483,513–532,1463–1493`) has optional conflict rules. ares (`f14ca4059b788e1f8e57ccafa98d70b0bdfcb558`, `ares/fc/ppu/memory.cpp:146–168`, `ares/fc/ppu/scroll.cpp:53–79`) combines horizontal and vertical fields at their increment events.

## How it could be settled

Sweep each scroll/address write around horizontal/vertical increments and reload dots. Use distinct test bit patterns and infer the resulting v and t independently from immediate and subsequent fetches.

## Current implementation choice

Use the documented scroll schedule and three-dot address-transfer delay. Where a collision lacks better measurements, use the reference approximation and record its confidence.
