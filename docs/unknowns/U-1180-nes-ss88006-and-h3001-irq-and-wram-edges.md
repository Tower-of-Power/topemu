---
system: nes
component: "Jaleco `SS 88006` (`18`) & Irem `H3001` (`65`)"
question: "Does `SS 88006` wrap or reload on IRQ underflow and gate WRAM on `$9002`, and does `H3001` implement `$9000.7` PRG swap, `$9001.6` 1-screen mirroring, and halt-at-zero?"
impact: medium
impact_note: "cycle-IRQ raster effects and PRG/WRAM gating across Jaleco and Irem titles"
filed_from: "NES tier-1 and tier-2 board research (#805)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1180 — Jaleco SS 88006 (Mapper 18) and Irem H3001 (Mapper 65) IRQ, WRAM, and mode register edges

- System — `nes`
- Impact — medium
- Source keys and contract — NES / Famicom tier-2 cartridge boards (`crates/top-cart/src/nes/tier2.rs`), S-NES-BOARD2 #805, M-NES epic #353

## Question

(1) On Jaleco `SS 88006` (Mapper `18`), when the active `4`/`8`/`12`/`16`-bit `M2` down-counter underflows, does it wrap in place while preserving upper bits without reloading (triggering on `1 -> 0`) or reload from `$E000–$E003` on `0 -> $FFFF`, and does `$9002` gate PRG-RAM read/write enable (`D0`/`D1`) on retail boards? (2) On Irem `H3001` (Mapper `65`), do retail chips implement `$9000` bit `7` PRG swap mode and `$9001` bit `6` 1-screen mirroring alongside `$C000` PRG bank `2`, and does hitting `0` clear `irq_enabled` or simply halt decrementing at `0`?

## Why it matters

*Pizza Pop!*, *Magic John*, *Toukon Club* (Mapper `18`), *Daiku no Gen-san 2*, *Kaiketsu Yanchamaru 3*, and *Spartan X 2* (Mapper `65`) use `M2` cycle IRQs for split-screen raster effects and banked PRG layouts.

## What the references say

Mesen2 (`b9fa69dd`: `Core/NES/Mappers/Jaleco/JalecoSs88006.h:14,94-153`, `Core/NES/Mappers/Irem/IremH3001.h:39-78`) decrements `SS 88006`'s active masked field on every `M2` cycle, triggers `/IRQ` when `--counter == 0` without reloading, preserves upper counter bits, ignores `$9002`, and on `H3001` maps `$8000`/`$A000`/`$C000` as three independent 8 KiB PRG banks, ignores `$9000` and `$9001.6`, and sets `_irqEnabled = false` when `--_irqCounter == 0`. ares (`f14ca405`: `ares/fc/cartridge/board/jaleco-jf23.cpp:33-42,68-105`, `irem-h3001.cpp:15-70`) triggers `SS 88006` on `!irqCounter--` and reloads `irqReload` masked to width (with a bit-decoding bug on `$F001.3`), ignores `$9002`, and on `H3001` omits `$C000` entirely while implementing `$9000.7` PRG swap, `$9001.6` 1-screen mirroring, and `if (irqCounter && --irqCounter == 0)` halt-at-zero. NESdev (`INES_Mapper_018`, `INES_Mapper_065`) documents `$9002` WRAM protection on `SS 88006` and `$9000`/`$9001`/`$C000` on `H3001`.

## How it could be settled

Test-ROM probes on retail `JALECO-JF-23A`/`JF-27B` (`SS 88006`) and `IREM-H3001` (*Daiku no Gen-san 2* / *Spartan X 2*) cartridges measuring back-to-back IRQ intervals without `$F000` writes, `$9002` RAM gating, `$9000.7` PRG swap, and `$9001.6` mirroring.

## Current implementation choice

Adopt Mesen2's baseline for both boards: `SS 88006` masked decrement-and-wrap triggering on `1 -> 0` (preserving upper bits, no auto-reload) with PRG-RAM R/W when present; `H3001` three independent 8 KiB PRG banks (`$8000`/`$A000`/`$C000`), `$9001.7` V/H mirroring, and one-shot `1 -> 0` IRQ auto-disable.
