---
system: nes
component: "Tier-1 NES boards"
question: "What cold power-on latch and RAM patterns occur across tier-1 boards, and which cartridge latches survive soft console reset (`M2`-only)?"
impact: medium
impact_note: "deterministic cold-boot policy vs retail/homebrew boot assumptions"
filed_from: "NES tier-1 and tier-2 board research (#513)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-1147 — Tier-1 board power-on latch, RAM fill, and soft-reset retention policy

- System — `nes`
- Impact — medium
- Source keys and contract — NES / Famicom cartridge images, board contract and tier-1 boards (`crates/top-cart/src/nes/mod.rs`), S-NES-BOARD #513, M-NES epic #353

## Question

Across tier-1 discrete (`NROM`, `UxROM`, `CNROM`, `AxROM`, `Color Dreams`, `BNROM`, `NINA-001`, `GxROM`, `BF909x`) and ASIC (`MMC1`, `MMC2`, `MMC3`/`MMC6`, `MMC4`, `DxROM`, `FME-7`, `VRC2`/`VRC4`) boards, what exact cold power-on states do uninitialized bank latches, volatile PRG-RAM, CHR-RAM, and newly created virgin battery-backed PRG-NVRAM exhibit on real silicon, and which cartridge latches reset versus survive a console soft reset (where `/RST` is not routed to the cartridge connector and only `M2` pauses)?

## Why it matters

`top-core` must be strictly deterministic (no host randomness or wall-clock seeding), yet homebrew suites and occasional retail titles depend on power-on bank defaults (e.g., `MMC1` mode 3 `$8000 |= $0C`, `MMC2`/`MMC4` fixed last banks, `FME-7` fixed last bank, `NROM` optional Family BASIC WRAM) and on whether soft reset preserves cartridge mapper latches.

## What the references say

Mesen2 (`b9fa69dd`: `Core/NES/BaseMapper.cpp:436-444`, `Core/NES/Mappers/Nintendo/MMC1.h:186-194`, `MMC3.h:50-73`, `CNROM.h:11-14`, `AXROM.h:12-16`, `GxRom.h:11-15`) defaults uninitialized latches and RAM to deterministic `0x00` (with an optional host-RNG `RandomizeMapperPowerOnState` / RAM fill setting), initializes `MMC1` control bits 2..3 to `1` (`$0C`), `MMC2`/`MMC4` latches to `1` (`$FE`), and preserves most cartridge registers across soft reset because the NES/Famicom 72-pin/60-pin connector carries no `/RST` line (only `M2`). ares (`f14ca405`: `ares/fc/cartridge/board/*.cpp`) zero-initializes RAM and most registers at `power()`, sets `AxROM` `programBank = 0x0F`, `MMC1` `programMode = 1, programSize = 1, characterBank[1] = 1`, `MMC3` `ramEnable = 1, ramWritable = 1`, and `NINA-001` `characterBank = {0, 1}`.

## How it could be settled

Cold power-on and soft-reset captures across representative discrete and ASIC cartridges on both Famicom (CPU-only reset) and front-loader NES (CPU+PPU reset).

## Current implementation choice

Use a versioned, deterministic cold-boot policy recorded in machine identity (zero-filled volatile PRG-RAM, CHR-RAM, and virgin PRG-NVRAM; deterministic board-specific register defaults matching Mesen2's non-randomized defaults, with `MMC1` control bits 2..3 set, `MMC1B` WRAM disabled by default, `MMC3` IRQ disabled, and fixed-last-bank windows mapped from cycle 0). Preserve cartridge latches across soft console reset unless a board has documented `M2`-loss reset hardware.
