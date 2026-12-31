---
system: nes
component: "Subor Sanguo Zhi II (mapper 559)"
question: "Which registers and IRQ source does mapper 559 have?"
impact: low
impact_note: "one cartridge does not load"
filed_from: "[Refused boards](../../crates/top-cart/src/nes/loader/families.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3922 — Mapper 559 register map

## Question

Which PRG, CHR and nametable registers does this board have, at which addresses, and does it raise
IRQs?

## Why it matters

One database entry uses it. The game has 256 KiB PRG-ROM and 256 KiB CHR-ROM and cannot run
without the bank registers.

## What the references say

- The NESdev Wiki has no page for this number. Checked on 2026-12-31: [NES 2.0 Mapper
  559](https://www.nesdev.org/wiki/NES_2.0_Mapper_559).
- The [NES 2.0
  database](https://github.com/Eggmansworld/Eggmans_NRSVault_Mini/blob/main/files/nes20db.xml)
  assigns the number to one Subor cartridge with 256 + 256 KiB ROM and 8 KiB battery RAM (header
  evidence only).
- Searches on 2026-12-31 found no register description in public documentation. Emulator source
  code is not evidence here (see [CLEAN-ROOM.md](../process/CLEAN-ROOM.md)).

## How it could be settled

A documented register map, or a bus record of the cartridge with each register written alone.

## Current implementation choice

The loader refuses mapper 559 and names the board.
