---
system: nes
component: "PPUDATA and palette access collisions"
question: "Which byte and address reach the PPU bus on coincident CPU $2007 accesses and fetch strobes, and which CPU/PPU alignments corrupt palette reads or palette RAM?"
impact: high
impact_note: "DMA-induced reads and raster effects can change buffered data, mapper traffic and palette contents"
filed_from: "NES PPU research (#499)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1113 — PPUDATA and palette access collisions

- System — `nes`
- Impact — high
- Source keys and contract — [Ricoh PPU specification](../../crates/top-ppu/src/lib.rs), S-NES-PPU #499, M-NES epic #353

## Question

Which byte and address reach the PPU bus on coincident CPU $2007 accesses and fetch strobes, and which CPU/PPU alignments corrupt palette reads or palette RAM?

## Why it matters

DMA-induced reads and raster effects can change buffered data, mapper traffic and palette contents.

## What the references say

[PPU registers](https://www.nesdev.org/wiki/PPU_registers) and [Errata](https://www.nesdev.org/wiki/Errata) describe the normal refill, readback alignment and palette hazards. Mesen2 (`b9fa69ddc6d0a331fb103fdb5eef6904305703c2`, `Core/NES/NesPpu.cpp:371–399,487–502,1498–1510`) uses an approximate read dead time and low-address-byte data for rendering writes. ares (`f14ca4059b788e1f8e57ccafa98d70b0bdfcb558`, `ares/fc/ppu/memory.cpp:48–73,171–186`) also inhibits close reads and uses CPU data on writes.

## How it could be settled

Capture AD0–AD7, ALE, the read and write strobes and CPU port selects while sweeping phase with patterned VRAM. Exercise consecutive writes, DMC read overlap and mask transitions near palette addresses.

## Current implementation choice

Apply the ordinary debounced read, buffered data and scroll rules first. For rendering writes use Mesen2’s bus-address data behavior as a provisional model.
