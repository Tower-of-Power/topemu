---
system: nes
component: "UNL-158B (mapper 258)"
question: "What do the protection registers of UNL-158B return, and how do they change PRG banking?"
impact: low
impact_note: "three cartridge images do not load"
filed_from: "[Refused boards](../../crates/top-cart/src/nes/loader/families.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3917 — UNL-158B protection reads and banking

## Question

What do reads from the protection registers at $5000-$5007 return? Which writes set PRG banking
modes, and where are they decoded? Is the assignment of mapper 258 to this board final?

## Why it matters

Three database entries use this board. A wrong reply sends the program to a wrong bank or stops
it.

## What the references say

- The [NESdev page](https://www.nesdev.org/wiki/NES_2.0_Mapper_258) calls the number a tentative
  reservation for UNIF board 158B (single-source). It gives no register map.
- The page of the related [mapper 215](https://www.nesdev.org/wiki/INES_Mapper_215) says that
  mapper 258 adds readable protection registers at $5000-$5007 (single-source). It gives no
  values.
- The [NES 2.0
  database](https://github.com/Eggmansworld/Eggmans_NRSVault_Mini/blob/main/files/nes20db.xml)
  lists 128 KiB PRG-ROM with 64 or 128 KiB CHR-ROM, and 256 + 256 KiB (header evidence only).
- Searches on 2026-12-31 found no register description in public documentation. Emulator source
  code is not evidence here (see [CLEAN-ROOM.md](../process/CLEAN-ROOM.md)).

## How it could be settled

Read $5000-$5007 on a cartridge for each value of the bank registers, with several values on the
open bus. Then map the PRG banks for each mode bit.

## Current implementation choice

The loader refuses mapper 258 and names the board.
