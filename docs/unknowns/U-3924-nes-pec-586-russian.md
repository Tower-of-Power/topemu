---
system: nes
component: "Dongda PEC-586, Russian variant (mapper 257.1)"
question: "Which registers does the Russian PEC-586 have?"
impact: low
impact_note: "one educational computer does not load"
filed_from: "[Educational boards](../../crates/top-cart/src/nes/tier2/education.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3924 — Russian PEC-586 register map

## Question

Which registers does the 128 KiB Russian variant use for PRG banks, pattern mode, mirroring and
tape? How much does it share with the 512 KiB Chinese variant?

## Why it matters

The Chinese variant puts scattered 1 KiB pieces of the second 256 KiB of ROM in the CPU space at
power-on. The Russian ROM has only 128 KiB, so that layout cannot apply without changes.

## What the references say

- The [NESdev page](https://www.nesdev.org/wiki/NES_2.0_Mapper_257) names submapper 1 and says how
  to tell the variants apart by size. It describes the registers of submapper 2 only
  (single-source).
- The [NES 2.0
  database](https://github.com/Eggmansworld/Eggmans_NRSVault_Mini/blob/main/files/nes20db.xml)
  lists 128 KiB PRG-ROM, 8 KiB PRG-RAM and 8 KiB CHR-RAM (header evidence only).
- Searches on 2026-12-31 found no register description in public documentation. Emulator source
  code is not evidence here (see [CLEAN-ROOM.md](../process/CLEAN-ROOM.md)).

## How it could be settled

Record the PRG address lines of the Russian computer at power-on and after each write to
$5000-$5FFF.

## Current implementation choice

The loader refuses submapper 1, and submapper 0 with less than 512 KiB PRG-ROM, and names the
board. Submapper 2 is supported.
