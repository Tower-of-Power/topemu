---
system: nes
component: "Dongda Sonic REC-9388 (mapper 440)"
question: "Which registers does the REC-9388 educational computer have?"
impact: low
impact_note: "one educational computer does not load"
filed_from: "[Refused boards](../../crates/top-cart/src/nes/loader/families.rs) (issue #2131)"
---
<!-- SPDX-License-Identifier: MPL-2.0 -->
# U-3919 — Dongda REC-9388 chipset

## Question

Which registers select the PRG banks, the pattern mode and the mirroring of this computer? How are
its keyboard and other devices connected?

## Why it matters

The software starts from a bank that the chipset selects, so a guess changes the reset vector.

## What the references say

- The [NESdev page](https://www.nesdev.org/wiki/NES_2.0_Mapper_440) says only that the number
  stands for the built-in chipset (single-source).
- The [NES 2.0
  database](https://github.com/Eggmansworld/Eggmans_NRSVault_Mini/blob/main/files/nes20db.xml)
  lists 96 or 128 KiB PRG-ROM, 8 KiB PRG-RAM and 8 KiB CHR-RAM (header evidence only).
- Other Dongda computers have documented registers (mappers 164 and 257.2). Nothing says that this
  one is compatible with them.
- Searches on 2026-12-31 found no register description in public documentation. Emulator source
  code is not evidence here (see [CLEAN-ROOM.md](../process/CLEAN-ROOM.md)).

## How it could be settled

Dump the ROM through each register value, and record the bus during the start of the machine. A
service manual with a schematic is also enough.

## Current implementation choice

The loader refuses mapper 440 and names the board.
